//! A closed set of `Option` methods on an already evaluated optional value.
//!
//! `is_some`, `is_none`, `unwrap_or`, `unwrap` and `expect` are expressed with
//! the existing optional inspection nodes: presence, and the payload reached
//! only on the branch where it exists. `unwrap` and `expect` on `None` reject
//! the spend, as their panic does natively. The `expect` message is a
//! diagnostic: its string constant is never given a value, so any other use of
//! it still fails closed.
//!
//! The callee must be an inherent method of the actual core `Option` language
//! item. `is_some`/`is_none` take `&self`; the borrow temporary is resolved to
//! the optional place it points at and is never materialized, so references
//! to `Option` remain closed for every other use. Closure-taking methods
//! (`map`, `and_then`, `unwrap_or_else`, ...) and methods on `&Option`
//! values that are not a direct local borrow keep their existing rejection.
//! `?` is lowered separately in `try_option.rs`.
use rustc_middle::mir::{Body, BorrowKind, Operand, Place, Rvalue, StatementKind};
use rustc_middle::ty;
use rustc_span::{Span, Spanned};

use chialisp_oxide_ir::{Expr, OptionalAccess, Type};

use super::Lowerer;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OptionKind {
    IsSome,
    IsNone,
    UnwrapOr,
    Unwrap,
}

pub(super) struct OptionMethod<'tcx> {
    pub kind: OptionKind,
    /// The optional value: the by-value receiver, or the place a `&self`
    /// receiver borrows.
    pub receiver: OptionReceiver<'tcx>,
    pub result: Type,
}

pub(super) enum OptionReceiver<'tcx> {
    Operand,
    Place(Place<'tcx>),
}

impl<'tcx> OptionMethod<'tcx> {
    pub fn expression(&self, optional: Expr, fallback: Option<Expr>, rejection: String) -> Expr {
        let present = Expr::OptionalIsSome(OptionalAccess {
            value: Box::new(optional.clone()),
        });
        let payload = Expr::OptionalValue(OptionalAccess {
            value: Box::new(optional),
        });
        match self.kind {
            OptionKind::IsSome => present,
            OptionKind::IsNone => Expr::Not {
                value: Box::new(present),
            },
            OptionKind::UnwrapOr | OptionKind::Unwrap => Expr::If {
                condition: Box::new(present),
                then_value: Box::new(payload),
                else_value: Box::new(fallback.unwrap_or(Expr::Reject { message: rejection })),
            },
        }
    }
}

impl<'tcx> Lowerer<'tcx> {
    /// Whether this statement only borrows an optional place for a recognized
    /// `&self` method. The temporary is never given a value.
    pub(super) fn option_method_borrow(
        &self,
        body: &Body<'tcx>,
        rvalue: &Rvalue<'tcx>,
        span: Span,
    ) -> Result<bool, String> {
        let Rvalue::Ref(_, BorrowKind::Shared, place) = rvalue else {
            return Ok(false);
        };
        Ok(self
            .optional_shape(place.ty(&body.local_decls, self.tcx).ty, span)?
            .is_some())
    }

    /// Whether this statement only moves an `Option::expect` message: a
    /// string constant, or a copy or reborrow of another string local, placed
    /// in a `&str` local of a body that calls `expect`. No such local is ever
    /// given a value, so every use other than the unevaluated message
    /// argument fails closed.
    pub(super) fn expect_message(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        rvalue: &Rvalue<'tcx>,
        span: Span,
    ) -> Result<bool, String> {
        let string = |local: rustc_middle::mir::Local| {
            matches!(body.local_decls[local].ty.kind(),
                ty::Ref(_, inner, ty::Mutability::Not) if inner.is_str())
        };
        if !place.projection.is_empty() || !string(place.local) {
            return Ok(false);
        }
        let source = match rvalue {
            Rvalue::Use(Operand::Constant(_), ..) => true,
            Rvalue::Use(Operand::Copy(from) | Operand::Move(from), ..) => {
                from.projection.is_empty() && string(from.local)
            }
            Rvalue::Ref(_, BorrowKind::Shared, from) => {
                matches!(
                    from.projection.as_slice(),
                    [rustc_middle::mir::ProjectionElem::Deref]
                ) && string(from.local)
            }
            _ => false,
        };
        if !source {
            return Ok(false);
        }
        for block in body.basic_blocks.iter() {
            if let rustc_middle::mir::TerminatorKind::Call { func, args, .. } =
                &block.terminator().kind
                && let ty::FnDef(id, _) = func.ty(&body.local_decls, self.tcx).kind()
                && self.optional_method(*id)
                && self.tcx.item_name(*id).as_str() == "expect"
                && self.option_method(body, func, args, span)?.is_some()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn option_method(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        span: Span,
    ) -> Result<Option<OptionMethod<'tcx>>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        if !self.optional_method(*id) {
            return Ok(None);
        }
        let (kind, arity, by_reference) = match self.tcx.item_name(*id).as_str() {
            "is_some" => (OptionKind::IsSome, 1, true),
            "is_none" => (OptionKind::IsNone, 1, true),
            "unwrap_or" => (OptionKind::UnwrapOr, 2, false),
            "unwrap" => (OptionKind::Unwrap, 1, false),
            // The message is a diagnostic only and is never evaluated.
            "expect" => (OptionKind::Unwrap, 2, false),
            _ => return Ok(None),
        };
        // `Option<T>`'s own methods have exactly the payload type argument.
        let generic = generic.skip_binder();
        if args.len() != arity || generic.len() != 1 {
            return Ok(None);
        }
        let Some(payload) = generic[0].as_type() else {
            return Ok(None);
        };
        let Some(option) = self.tcx.lang_items().option_type() else {
            return Ok(None);
        };
        let optional_ty = ty::Ty::new_adt(
            self.tcx,
            self.tcx.adt_def(option),
            self.tcx.mk_args(&[payload.into()]),
        );
        if self.optional_shape(optional_ty, span)?.is_none() {
            return Ok(None);
        }
        let receiver = if by_reference {
            let (Operand::Copy(pointer) | Operand::Move(pointer)) = &args[0].node else {
                return Ok(None);
            };
            if !pointer.projection.is_empty() {
                return Ok(None);
            }
            let mut target = None;
            let mut definitions = 0usize;
            for block in body.basic_blocks.iter() {
                for statement in &block.statements {
                    if let StatementKind::Assign(assignment) = &statement.kind
                        && assignment.0.local == pointer.local
                    {
                        definitions += 1;
                        if let Rvalue::Ref(_, BorrowKind::Shared, place) = &assignment.1
                            && assignment.0.projection.is_empty()
                            && place.ty(&body.local_decls, self.tcx).ty == optional_ty
                        {
                            target = Some(*place);
                        }
                    }
                }
            }
            match (definitions, target) {
                (1, Some(place)) => OptionReceiver::Place(place),
                _ => return Ok(None),
            }
        } else {
            if args[0].node.ty(&body.local_decls, self.tcx) != optional_ty {
                return Ok(None);
            }
            OptionReceiver::Operand
        };
        let result = match kind {
            OptionKind::IsSome | OptionKind::IsNone => Type::Bool,
            OptionKind::UnwrapOr | OptionKind::Unwrap => self.ty(payload, span)?,
        };
        Ok(Some(OptionMethod {
            kind,
            receiver,
            result,
        }))
    }
}
