//! Calls of zero-capture local closures: directly (`f(x)`) and through a
//! closed set of closure-taking `Option` and `bool` methods.
//!
//! A closure that captures nothing is validated by the existing noncapturing
//! coercion check (`zero_closure_coercion`) against the function-pointer type
//! of its own signature, which gives it an ordinary entry in the runtime
//! function table. A direct call is then an ordinary call of that entry with the
//! untupled arguments, and the closure value itself is never materialized:
//!
//! - `Fn::call(&f, (args..))` is recognized by the actual core `Fn` trait
//!   method; its receiver is a compiler temporary with exactly one definition,
//!   a shared borrow of the closure local, and no other use.
//! - `Option::{map, map_or, and_then, unwrap_or_else, is_some_and, is_none_or}` and
//!   `bool::then` are inherent methods of the actual core `Option` and the
//!   primitive `bool`. They lower to the existing presence/payload nodes, and
//!   the closure is called only on the branch where Rust calls it.
//!
//! The FnMut/FnOnce kinds rustc infers for a closure passed to these methods
//! are admitted only on this route, since an empty environment is never read.
//! Closures with captures keep the separate move-capture route; closures
//! stored or returned, generic callbacks and other methods stay rejected.
use rustc_hir::def_id::DefId;
use rustc_middle::mir::{
    Body, BorrowKind, Local, Operand, Place, Rvalue, StatementKind, TerminatorKind, visit::Visitor,
};
use rustc_middle::ty::{self, Ty};
use rustc_span::{Span, Spanned};

use chialisp_oxide_ir::{Expr, OptionalAccess, Type};

use super::Lowerer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Method {
    /// `f(args..)` through `Fn::call`.
    Direct,
    Map,
    /// `map_or(default, f)`: the default is an already evaluated operand.
    MapOr,
    AndThen,
    UnwrapOrElse,
    IsSomeAnd,
    IsNoneOr,
    /// `bool::then`.
    Then,
}

pub(super) struct ClosureCall<'tcx> {
    pub method: Method,
    pub closure: DefId,
    pub closure_ty: Ty<'tcx>,
    /// The argument holding the receiver (`Option` or `bool`); unused for
    /// direct calls.
    pub receiver: usize,
}

impl<'tcx> Lowerer<'tcx> {
    /// A zero-capture local closure type, or None.
    fn zero_capture_closure(&self, rust_ty: Ty<'tcx>) -> Option<DefId> {
        let ty::Closure(id, args) = rust_ty.kind() else {
            return None;
        };
        let upvars = args.as_closure().tupled_upvars_ty();
        (id.is_local() && matches!(upvars.kind(), ty::Tuple(fields) if fields.is_empty()))
            .then_some(*id)
    }

    /// Validate a zero-capture closure with the reviewed coercion check against
    /// the function-pointer type of its own signature.
    pub(super) fn register_zero_closure(
        &self,
        closure_ty: Ty<'tcx>,
        span: Span,
    ) -> Result<(DefId, Type, usize), String> {
        let ty::Closure(_, args) = closure_ty.kind() else {
            return Err(self.error(span, "closure call requires an actual compiler closure"));
        };
        let signature = self
            .tcx
            .signature_unclosure(args.as_closure().sig(), rustc_hir::Safety::Safe);
        let pointer = Ty::new_fn_ptr(self.tcx, signature);
        self.zero_closure_plan(closure_ty, pointer, span, true)
    }

    pub(super) fn closure_call(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        span: Span,
    ) -> Result<Option<ClosureCall<'tcx>>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        let generic = generic.skip_binder();
        let language = self.tcx.lang_items();
        // `Fn::call(&closure, (args..))`.
        if let Some(fn_trait) = language.fn_trait()
            && !id.is_local()
            && self.tcx.def_kind(*id) == rustc_hir::def::DefKind::AssocFn
            && self.tcx.associated_item(*id).trait_container(self.tcx) == Some(fn_trait)
        {
            if generic.len() != 2 || args.len() != 2 {
                return Ok(None);
            }
            let Some(closure_ty) = generic[0].as_type() else {
                return Ok(None);
            };
            let Some(closure) = self.zero_capture_closure(closure_ty) else {
                return Ok(None);
            };
            if self
                .receiver_borrow(body, &args[0].node, closure_ty)
                .is_none()
            {
                return Ok(None);
            }
            return Ok(Some(ClosureCall {
                method: Method::Direct,
                closure,
                closure_ty,
                receiver: 0,
            }));
        }
        let Some(option) = language.option_type() else {
            return Ok(None);
        };
        if id.is_local() || id.krate != option.krate {
            return Ok(None);
        }
        let Some(implementation) = self.tcx.impl_of_assoc(*id) else {
            return Ok(None);
        };
        if self.tcx.def_kind(implementation) != (rustc_hir::def::DefKind::Impl { of_trait: false })
        {
            return Ok(None);
        }
        let self_ty = self.tcx.type_of(implementation).skip_binder();
        let on_option =
            matches!(self_ty.kind(), ty::Adt(definition, _) if definition.did() == option);
        let method = match (
            on_option,
            self_ty.is_bool(),
            self.tcx.item_name(*id).as_str(),
        ) {
            (true, _, "map") => Method::Map,
            (true, _, "map_or") => Method::MapOr,
            (true, _, "and_then") => Method::AndThen,
            (true, _, "unwrap_or_else") => Method::UnwrapOrElse,
            (true, _, "is_some_and") => Method::IsSomeAnd,
            (true, _, "is_none_or") => Method::IsNoneOr,
            (_, true, "then") => Method::Then,
            _ => return Ok(None),
        };
        if args.len() != if method == Method::MapOr { 3 } else { 2 } {
            return Ok(None);
        }
        let closure_ty = args[args.len() - 1].node.ty(&body.local_decls, self.tcx);
        let Some(closure) = self.zero_capture_closure(closure_ty) else {
            return Ok(None);
        };
        if generic.last().and_then(|argument| argument.as_type()) != Some(closure_ty) {
            return Ok(None);
        }
        let receiver_ty = args[0].node.ty(&body.local_decls, self.tcx);
        let valid_receiver = if method == Method::Then {
            receiver_ty.is_bool()
        } else {
            self.optional_shape(receiver_ty, span)?.is_some()
        };
        if !valid_receiver {
            return Ok(None);
        }
        Ok(Some(ClosureCall {
            method,
            closure,
            closure_ty,
            receiver: 0,
        }))
    }

    /// The closure local a direct call's receiver borrows: a temporary with one
    /// definition, `&closure`, used by nothing else.
    fn receiver_borrow(
        &self,
        body: &Body<'tcx>,
        receiver: &Operand<'tcx>,
        closure_ty: Ty<'tcx>,
    ) -> Option<Local> {
        let (Operand::Copy(pointer) | Operand::Move(pointer)) = receiver else {
            return None;
        };
        if !pointer.projection.is_empty() {
            return None;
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
                        && place.projection.is_empty()
                        && body.local_decls[place.local].ty == closure_ty
                    {
                        target = Some(place.local);
                    }
                }
            }
        }
        if definitions != 1 {
            return None;
        }
        // The temporary is mentioned exactly twice: its definition and the call.
        let mut count = LocalUses {
            local: pointer.local,
            count: 0,
        };
        count.visit_body(body);
        (count.count == 2).then_some(target).flatten()
    }

    /// Whether this statement only borrows a closure for a recognized direct
    /// call. The temporary is never given a value.
    pub(super) fn closure_receiver_borrow(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        rvalue: &Rvalue<'tcx>,
    ) -> bool {
        let Rvalue::Ref(_, BorrowKind::Shared, borrowed) = rvalue else {
            return false;
        };
        let closure_ty = body.local_decls[borrowed.local].ty;
        if !borrowed.projection.is_empty()
            || !place.projection.is_empty()
            || self.zero_capture_closure(closure_ty).is_none()
        {
            return false;
        }
        body.basic_blocks.iter().any(|block| {
            matches!(&block.terminator().kind, TerminatorKind::Call { func, args, .. }
                if matches!(&args.first().map(|a| &a.node),
                    Some(Operand::Copy(p) | Operand::Move(p)) if p.local == place.local && p.projection.is_empty())
                && matches!(self.closure_call(body, func, args, block.terminator().source_info.span),
                    Ok(Some(ClosureCall { method: Method::Direct, .. }))))
        })
    }

    /// The recognized calls in this body, validated and registered.
    pub(super) fn closure_call_targets(
        &self,
        body: &Body<'tcx>,
    ) -> Result<Vec<(DefId, Type, usize)>, String> {
        let mut targets = Vec::new();
        for block in body.basic_blocks.iter() {
            let terminator = block.terminator();
            if let TerminatorKind::Call { func, args, .. } = &terminator.kind
                && let Some(call) =
                    self.closure_call(body, func, args, terminator.source_info.span)?
            {
                let target =
                    self.register_zero_closure(call.closure_ty, terminator.source_info.span)?;
                if !targets.iter().any(|(id, _, _)| *id == target.0) {
                    targets.push(target);
                }
            }
        }
        Ok(targets)
    }

    /// The lowered value of a recognized call, given the callee's table entry
    /// and the lowered type of the call's destination.
    pub(super) fn closure_call_value(
        &self,
        body: &Body<'tcx>,
        call: &ClosureCall<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        (function_id, ty): (usize, &Type),
        locals: &super::Environment,
        span: Span,
    ) -> Result<Expr, String> {
        let invoke = |arguments: Vec<Expr>| Expr::Call {
            function_id,
            arguments,
        };
        if call.method == Method::Direct {
            let ty::Tuple(items) = args[1].node.ty(&body.local_decls, self.tcx).kind() else {
                return Err(self.error(span, "closure call arguments must be one tuple"));
            };
            let tuple = self.operand(body, &args[1].node, locals, args[1].span)?;
            let arguments = (0..items.len())
                .map(|index| Expr::Field {
                    value: Box::new(tuple.clone()),
                    index,
                })
                .collect();
            return Ok(invoke(arguments));
        }
        let receiver = self.operand(
            body,
            &args[call.receiver].node,
            locals,
            args[call.receiver].span,
        )?;
        if call.method == Method::Then {
            let Type::Optional { item } = ty else {
                return Err(self.error(span, "bool::then must produce an Option"));
            };
            return Ok(Expr::If {
                condition: Box::new(receiver),
                then_value: Box::new(Expr::OptionalSome {
                    value: Box::new(invoke(vec![])),
                }),
                else_value: Box::new(Expr::OptionalNone {
                    item: (**item).clone(),
                }),
            });
        }
        let present = Expr::OptionalIsSome(OptionalAccess {
            value: Box::new(receiver.clone()),
        });
        let payload = Expr::OptionalValue(OptionalAccess {
            value: Box::new(receiver),
        });
        let (then_value, else_value) = match (call.method, ty) {
            (Method::Map, Type::Optional { item }) => (
                Expr::OptionalSome {
                    value: Box::new(invoke(vec![payload])),
                },
                Expr::OptionalNone {
                    item: (**item).clone(),
                },
            ),
            (Method::MapOr, _) => (
                invoke(vec![payload]),
                self.operand(body, &args[1].node, locals, args[1].span)?,
            ),
            (Method::AndThen, Type::Optional { item }) => (
                invoke(vec![payload]),
                Expr::OptionalNone {
                    item: (**item).clone(),
                },
            ),
            (Method::UnwrapOrElse, _) => (payload, invoke(vec![])),
            (Method::IsSomeAnd, Type::Bool) => (invoke(vec![payload]), Expr::Bool { value: false }),
            (Method::IsNoneOr, Type::Bool) => (invoke(vec![payload]), Expr::Bool { value: true }),
            _ => return Err(self.error(span, "closure method result type differs from core")),
        };
        Ok(Expr::If {
            condition: Box::new(present),
            then_value: Box::new(then_value),
            else_value: Box::new(else_value),
        })
    }
}

struct LocalUses {
    local: Local,
    count: usize,
}

impl<'tcx> Visitor<'tcx> for LocalUses {
    fn visit_statement(
        &mut self,
        statement: &rustc_middle::mir::Statement<'tcx>,
        location: rustc_middle::mir::Location,
    ) {
        if !matches!(
            statement.kind,
            StatementKind::StorageLive(_) | StatementKind::StorageDead(_)
        ) {
            self.super_statement(statement, location);
        }
    }

    fn visit_local(
        &mut self,
        local: Local,
        _: rustc_middle::mir::visit::PlaceContext,
        _: rustc_middle::mir::Location,
    ) {
        if local == self.local {
            self.count += 1;
        }
    }
}
