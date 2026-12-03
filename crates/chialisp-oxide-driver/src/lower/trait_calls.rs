//! Statically dispatched trait methods on local and SDK types.
//!
//! MIR names a trait method call by the trait's item and its type arguments,
//! for example `<Percent as Rule>::beats` or `<Amount as PartialEq>::eq`. When
//! rustc resolves that to one concrete, nongeneric implementation written in
//! this crate or the SDK, the call is an ordinary call of that function and its
//! real MIR is lowered like any helper. Nothing is inferred from a name:
//! resolution is rustc's own instance selection.
//!
//! Left alone, and therefore still rejected: default trait methods (including
//! `PartialEq::ne`), implementations with type or const parameters, dynamic
//! dispatch, and every implementation outside this crate and the SDK. The
//! reviewed core byte-comparison rule keeps handling primitive operands.
use rustc_hir::def_id::DefId;
use rustc_middle::mir::Body;
use rustc_middle::ty::{self, Ty};

use super::Lowerer;

impl<'tcx> Lowerer<'tcx> {
    /// The concrete implementation a trait-method callee resolves to, if it is
    /// a nongeneric function of this crate or the SDK.
    pub(super) fn resolved_trait_callee(
        &self,
        body: &Body<'tcx>,
        function_ty: Ty<'tcx>,
    ) -> Option<DefId> {
        let ty::FnDef(id, args) = function_ty.kind() else {
            return None;
        };
        self.concrete_implementation(body, *id, args.skip_binder())
    }

    fn concrete_implementation(
        &self,
        body: &Body<'tcx>,
        id: DefId,
        args: ty::GenericArgsRef<'tcx>,
    ) -> Option<DefId> {
        if !matches!(self.tcx.def_kind(id), rustc_hir::def::DefKind::AssocFn)
            || self
                .tcx
                .associated_item(id)
                .trait_container(self.tcx)
                .is_none()
        {
            return None;
        }
        let typing = ty::TypingEnv::post_analysis(self.tcx, body.source.def_id());
        let instance = ty::Instance::try_resolve(self.tcx, typing, id, args).ok()??;
        let ty::InstanceKind::Item(resolved) = instance.def else {
            return None;
        };
        // A default method resolves to the trait's own item and keeps the
        // trait's type arguments; an implementation method of a nongeneric
        // impl has only lifetimes left.
        if resolved == id
            || !(resolved.is_local() || self.allowed_external(resolved))
            || instance.args.iter().any(|arg| arg.as_region().is_none())
            || !self.tcx.is_mir_available(resolved)
        {
            return None;
        }
        Some(resolved)
    }

    /// `a != b` where the type does not override `ne`: the call resolves to
    /// the core `PartialEq::ne` default method itself, whose body is
    /// `!self.eq(other)`, and `eq` for the same types resolves to a concrete
    /// implementation in this crate or the SDK. Returns that `eq`; the caller
    /// negates its result. An overriding `ne` is an ordinary resolved call
    /// and never reaches this rule.
    pub(super) fn negated_eq_callee(
        &self,
        body: &Body<'tcx>,
        function_ty: Ty<'tcx>,
    ) -> Option<DefId> {
        let ty::FnDef(id, args) = function_ty.kind() else {
            return None;
        };
        let args = args.skip_binder();
        if !self
            .tcx
            .is_diagnostic_item(rustc_span::Symbol::intern("cmp_partialeq_ne"), *id)
        {
            return None;
        }
        let typing = ty::TypingEnv::post_analysis(self.tcx, body.source.def_id());
        let instance = ty::Instance::try_resolve(self.tcx, typing, *id, args).ok()??;
        if !matches!(instance.def, ty::InstanceKind::Item(resolved) if resolved == *id) {
            return None;
        }
        let eq = self
            .tcx
            .get_diagnostic_item(rustc_span::Symbol::intern("cmp_partialeq_eq"))?;
        self.concrete_implementation(body, eq, args)
    }
}
