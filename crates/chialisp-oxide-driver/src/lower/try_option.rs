//! The `?` operator on the standard `Option`, inside a function returning
//! `Option`.
//!
//! rustc desugars `value?` into `Try::branch(value)`, a switch on the
//! discriminant of the resulting `ControlFlow<Option<Infallible>, T>`, the
//! `Continue` payload on one side and `FromResidual::from_residual(residual)`
//! returned on the other. Each step maps onto the existing optional nodes:
//!
//! - the `ControlFlow` temporary holds the same optional value it was built
//!   from, so `Continue` is present and `Break` is absent;
//! - its discriminant is `Continue`'s tag when present and `Break`'s otherwise,
//!   both read from the actual core metadata;
//! - the `Continue` payload is the optional payload, reached only on the
//!   branch where it exists;
//! - the residual, an `Option` of an uninhabited core enum, can only be
//!   `None` and carries no data. Its locals are never given a value, so any
//!   use other than `from_residual` fails closed, and `from_residual` returns
//!   the function's `None`.
//!
//! `bool::then_some(value)` is lowered here too, as `Some(value)` when the
//! flag is true and `None` otherwise; `then` with a closure is in
//! `closure_calls.rs`.
//!
//! The calls are recognized by the actual core `branch` and `from_residual`
//! language items with `Self` the standard `Option`; the enum by the actual
//! `Continue` and `Break` variant language items. `?` on `Result`, on a local
//! type implementing `Try`, and `try` blocks keep their rejections.
use rustc_abi::VariantIdx;
use rustc_hir::LangItem;
use rustc_middle::mir::{Body, Operand, Place, ProjectionElem, Rvalue};
use rustc_middle::ty::{self, Ty};
use rustc_span::{Span, Spanned};

use chialisp_oxide_ir::{Expr, OptionalAccess, Type};

use super::Lowerer;

pub(super) struct FlowShape<'tcx> {
    pub item: Ty<'tcx>,
    pub proceed: VariantIdx,
    pub exit: VariantIdx,
    pub proceed_tag: u128,
    pub exit_tag: u128,
}

pub(super) enum TryCall<'tcx> {
    /// `Try::branch(option)`: the destination holds the same optional value.
    Branch { item: Ty<'tcx> },
    /// `FromResidual::from_residual(residual)`: the destination is `None`.
    FromResidual { item: Ty<'tcx> },
    /// `bool::then_some(flag, value)`: `Some(value)` when the flag is true.
    /// The value is an ordinary argument, already evaluated either way.
    ThenSome { item: Ty<'tcx> },
}

impl<'tcx> Lowerer<'tcx> {
    /// `ControlFlow<Option<Infallible>, T>` from the actual core enum.
    pub(super) fn flow_shape(
        &self,
        rust_ty: Ty<'tcx>,
        span: Span,
    ) -> Result<Option<FlowShape<'tcx>>, String> {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return Ok(None);
        };
        let language = self.tcx.lang_items();
        let (Some(proceed_id), Some(exit_id)) = (
            language.get(LangItem::ControlFlowContinue),
            language.get(LangItem::ControlFlowBreak),
        ) else {
            return Ok(None);
        };
        if self.tcx.parent(proceed_id) != definition.did() {
            return Ok(None);
        }
        let invalid = || {
            self.error(
                span,
                "`?` requires the actual standard ControlFlow enum with Continue(C) and Break(B)",
            )
        };
        if definition.did().is_local()
            || !definition.is_enum()
            || definition.has_dtor(self.tcx)
            || definition.variants().len() != 2
            || self.tcx.parent(exit_id) != definition.did()
            || args.len() != 2
        {
            return Err(invalid());
        }
        let (Some(residual), Some(item)) = (args[0].as_type(), args[1].as_type()) else {
            return Err(invalid());
        };
        if !self.empty_residual(residual) {
            return Err(self.error(
                span,
                "`?` is supported only on Option inside a function returning Option",
            ));
        }
        let mut proceed = None;
        let mut exit = None;
        for (index, variant) in definition.variants().iter_enumerated() {
            if variant.fields.len() != 1 {
                return Err(invalid());
            }
            if variant.def_id == proceed_id {
                proceed = Some(index);
            } else if variant.def_id == exit_id {
                exit = Some(index);
            } else {
                return Err(invalid());
            }
        }
        let (proceed, exit) = (proceed.ok_or_else(invalid)?, exit.ok_or_else(invalid)?);
        let proceed_tag = definition.discriminant_for_variant(self.tcx, proceed).val;
        let exit_tag = definition.discriminant_for_variant(self.tcx, exit).val;
        if proceed_tag == exit_tag || proceed_tag > 255 || exit_tag > 255 {
            return Err(invalid());
        }
        Ok(Some(FlowShape {
            item,
            proceed,
            exit,
            proceed_tag,
            exit_tag,
        }))
    }

    /// The `Option<Infallible>` residual: the standard Option of an enum with
    /// no variants, defined beside Option in core. It can only be `None`.
    pub(super) fn empty_residual(&self, rust_ty: Ty<'tcx>) -> bool {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return false;
        };
        let Some(option) = self.tcx.lang_items().option_type() else {
            return false;
        };
        if definition.did() != option || args.len() != 1 {
            return false;
        }
        let Some(ty::Adt(never, never_args)) = args[0].as_type().map(|ty| ty.kind()) else {
            return false;
        };
        never.is_enum()
            && never.variants().is_empty()
            && never_args.is_empty()
            && !never.did().is_local()
            && never.did().krate == option.krate
    }

    /// Whether this statement only copies the residual of a `?`: a direct
    /// residual local, filled from another residual local or the `Break`
    /// payload of a recognized `ControlFlow`. It is never given a value.
    pub(super) fn residual_copy(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        rvalue: &Rvalue<'tcx>,
        span: Span,
    ) -> Result<bool, String> {
        if !place.projection.is_empty() || !self.empty_residual(body.local_decls[place.local].ty) {
            return Ok(false);
        }
        let Rvalue::Use(Operand::Copy(source) | Operand::Move(source), ..) = rvalue else {
            return Ok(false);
        };
        match source.projection.as_slice() {
            [] => Ok(self.empty_residual(body.local_decls[source.local].ty)),
            [
                ProjectionElem::Downcast(_, variant),
                ProjectionElem::Field(field, _),
            ] => Ok(field.index() == 0
                && self
                    .flow_shape(body.local_decls[source.local].ty, span)?
                    .is_some_and(|shape| shape.exit == *variant)),
            _ => Ok(false),
        }
    }

    pub(super) fn try_call(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        destination: Place<'tcx>,
        span: Span,
    ) -> Result<Option<TryCall<'tcx>>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        if let Some(item) = self.bool_then_some(*id, generic.skip_binder(), args, body, span)? {
            return Ok(Some(TryCall::ThenSome { item }));
        }
        let language = self.tcx.lang_items();
        let branch = language.get(LangItem::TryTraitBranch) == Some(*id);
        let residual = language.get(LangItem::TryTraitFromResidual) == Some(*id);
        if !branch && !residual {
            return Ok(None);
        }
        // `Self` is the first generic argument of both trait methods; core's
        // own implementation for the standard Option is the only candidate.
        let generic = generic.skip_binder();
        let Some(receiver) = generic.first().and_then(|argument| argument.as_type()) else {
            return Ok(None);
        };
        let Some(shape) = self.optional_shape(receiver, span)? else {
            return Ok(None);
        };
        if args.len() != 1 {
            return Ok(None);
        }
        let argument = args[0].node.ty(&body.local_decls, self.tcx);
        let result = destination.ty(&body.local_decls, self.tcx).ty;
        if !destination.projection.is_empty() {
            return Ok(None);
        }
        if branch {
            let flow = self.flow_shape(result, span)?;
            if argument != receiver || flow.is_none_or(|flow| flow.item != shape.item) {
                return Ok(None);
            }
            Ok(Some(TryCall::Branch { item: shape.item }))
        } else {
            if generic.len() != 2
                || result != receiver
                || !self.empty_residual(argument)
                || generic[1].as_type() != Some(argument)
            {
                return Ok(None);
            }
            Ok(Some(TryCall::FromResidual { item: shape.item }))
        }
    }

    /// The inherent `then_some` of the primitive `bool` in core, producing the
    /// standard Option of its one type argument.
    fn bool_then_some(
        &self,
        id: rustc_hir::def_id::DefId,
        generic: ty::GenericArgsRef<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        body: &Body<'tcx>,
        span: Span,
    ) -> Result<Option<Ty<'tcx>>, String> {
        let Some(option) = self.tcx.lang_items().option_type() else {
            return Ok(None);
        };
        if id.is_local()
            || id.krate != option.krate
            || self.tcx.item_name(id).as_str() != "then_some"
            || args.len() != 2
            || generic.len() != 1
        {
            return Ok(None);
        }
        let Some(implementation) = self.tcx.impl_of_assoc(id) else {
            return Ok(None);
        };
        if self.tcx.def_kind(implementation) != (rustc_hir::def::DefKind::Impl { of_trait: false })
            || !self.tcx.type_of(implementation).skip_binder().is_bool()
        {
            return Ok(None);
        }
        let Some(item) = generic[0].as_type() else {
            return Ok(None);
        };
        if !args[0].node.ty(&body.local_decls, self.tcx).is_bool()
            || args[1].node.ty(&body.local_decls, self.tcx) != item
        {
            return Ok(None);
        }
        let optional = ty::Ty::new_adt(
            self.tcx,
            self.tcx.adt_def(option),
            self.tcx.mk_args(&[item.into()]),
        );
        if self.optional_shape(optional, span)?.is_none() {
            return Ok(None);
        }
        Ok(Some(item))
    }

    /// The lowered destination type and value of a recognized call.
    pub(super) fn try_value(
        &self,
        body: &Body<'tcx>,
        call: &TryCall<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        locals: &super::Environment,
        span: Span,
    ) -> Result<(Type, Expr), String> {
        match call {
            TryCall::Branch { item } => {
                let ty = Type::Optional {
                    item: Box::new(self.ty(*item, span)?),
                };
                Ok((ty, self.operand(body, &args[0].node, locals, args[0].span)?))
            }
            TryCall::ThenSome { item } => {
                let item = self.ty(*item, span)?;
                let flag = self.operand(body, &args[0].node, locals, args[0].span)?;
                let value = self.operand(body, &args[1].node, locals, args[1].span)?;
                Ok((
                    Type::Optional {
                        item: Box::new(item.clone()),
                    },
                    Expr::If {
                        condition: Box::new(flag),
                        then_value: Box::new(Expr::OptionalSome {
                            value: Box::new(value),
                        }),
                        else_value: Box::new(Expr::OptionalNone { item }),
                    },
                ))
            }
            // The residual is never read: it can only be None.
            TryCall::FromResidual { item } => {
                let item = self.ty(*item, span)?;
                Ok((
                    Type::Optional {
                        item: Box::new(item.clone()),
                    },
                    Expr::OptionalNone { item },
                ))
            }
        }
    }

    /// `discriminant(flow)`: Continue's tag when the option is present.
    pub(super) fn flow_discriminant_value(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        locals: &super::Environment,
        span: Span,
    ) -> Result<Option<Expr>, String> {
        let Some(shape) = self.flow_shape(place.ty(&body.local_decls, self.tcx).ty, span)? else {
            return Ok(None);
        };
        let tag = Type::Int {
            bits: 8,
            signed: false,
        };
        Ok(Some(Expr::If {
            condition: Box::new(Expr::OptionalIsSome(OptionalAccess {
                value: Box::new(self.place(body, place, locals, span)?),
            })),
            then_value: Box::new(self.scalar(shape.proceed_tag, &tag, span)?),
            else_value: Box::new(self.scalar(shape.exit_tag, &tag, span)?),
        }))
    }
}
