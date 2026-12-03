//! Fieldless local enums.
//!
//! An enum whose variants carry no data is a small closed set of names. It
//! lowers as its variant index in one unsigned byte: no new IR construct and
//! no new wire version. Variants are constructed as constants, a `match`
//! switches on the value, and a value arriving from the untrusted solution is
//! range-checked at the export boundary before the body runs, so every value
//! inside the program names a real variant.
//!
//! The profile is closed: a local, nongeneric declaration written by hand,
//! ordinary representation, 1 to 256 variants, no fields, no explicit
//! discriminant that differs from the declaration index, no custom `Drop`.
//! Data-carrying enums, `Result`, enums inside records or `Option`, derived
//! comparison and `as` casts keep their existing rejections.
use rustc_middle::mir::{Body, Operand, Rvalue, StatementKind};
use rustc_middle::ty::{self, Ty};
use rustc_span::Span;

use chialisp_oxide_ir::{BinaryOp, Expr, Type};

use super::Lowerer;

pub(super) const WIRE: Type = Type::Int {
    bits: 8,
    signed: false,
};

impl<'tcx> Lowerer<'tcx> {
    /// The number of variants when `rust_ty` is an admitted fieldless enum.
    pub(super) fn fieldless_enum(&self, rust_ty: Ty<'tcx>) -> Option<u128> {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return None;
        };
        let id = definition.did();
        if !definition.is_enum()
            || !id.is_local()
            || !args.is_empty()
            || self.tcx.generics_of(id).count() != 0
            || definition.has_dtor(self.tcx)
            || definition.repr().c()
            || definition.repr().int.is_some()
            || definition.repr().pack.is_some()
            || definition.repr().align.is_some()
            || definition.repr().transparent()
            || self.tcx.def_span(id).from_expansion()
        {
            return None;
        }
        let variants = definition.variants();
        if variants.is_empty()
            || variants.len() > 256
            || variants.iter().any(|variant| !variant.fields.is_empty())
        {
            return None;
        }
        // The wire value is the declaration index, which MIR also switches
        // on; an explicit discriminant must not make those differ.
        definition
            .discriminants(self.tcx)
            .all(|(index, discriminant)| discriminant.val == index.as_u32() as u128)
            .then_some(variants.len() as u128)
    }

    /// Range guards for an exported parameter list. A top-level enum parameter
    /// (possibly behind shared references) yields its variant count; an enum
    /// nested inside any other parameter type is refused, because only
    /// top-level parameters are guarded.
    pub fn exported_enum_variants(
        &self,
        rust_ty: Ty<'tcx>,
        span: Span,
    ) -> Result<Option<u128>, String> {
        let mut top = rust_ty;
        while let ty::Ref(_, inner, ty::Mutability::Not) = top.kind() {
            top = *inner;
        }
        if let Some(variants) = self.fieldless_enum(top) {
            return Ok(Some(variants));
        }
        if self.contains_fieldless_enum(top, 0) {
            return Err(self.error(
                span,
                "an enum inside another exported parameter type is unsupported; \
                 pass the enum as its own parameter",
            ));
        }
        Ok(None)
    }

    fn contains_fieldless_enum(&self, current: Ty<'tcx>, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        if self.fieldless_enum(current).is_some() {
            return true;
        }
        match current.kind() {
            ty::Tuple(items) => items
                .iter()
                .any(|item| self.contains_fieldless_enum(item, depth + 1)),
            ty::Array(element, _) | ty::Slice(element) | ty::Ref(_, element, _) => {
                self.contains_fieldless_enum(*element, depth + 1)
            }
            ty::Adt(definition, args) => definition.all_fields().any(|field| {
                self.contains_fieldless_enum(field.ty(self.tcx, args).skip_norm_wip(), depth + 1)
            }),
            _ => false,
        }
    }

    /// `body` guarded so that it runs only when argument `index` names one of
    /// `variants` variants. The typed decoder has already required a canonical
    /// unsigned byte.
    pub fn guard_exported_enum(
        &self,
        index: usize,
        variants: u128,
        body: Expr,
        span: Span,
    ) -> Expr {
        if variants >= 256 {
            return body;
        }
        Expr::If {
            condition: Box::new(Expr::Binary {
                kind: BinaryOp::Lt,
                left: Box::new(Expr::Arg { index }),
                right: Box::new(Expr::Int {
                    value: variants.to_string(),
                    ty: WIRE,
                }),
                ty: WIRE,
            }),
            then_value: Box::new(body),
            else_value: Box::new(Expr::Reject {
                message: self.error(span, "enum argument does not name a variant"),
            }),
        }
    }

    /// Whether an operand is the discriminant temporary of a fieldless enum:
    /// an `isize` local with exactly one direct definition, which is either
    /// `discriminant(place)` for a place of an admitted enum type or a plain
    /// copy of another such local (unoptimized MIR copies the temporary before
    /// comparing it). Such a local holds the already lowered variant index.
    pub(super) fn enum_discriminant_local(
        &self,
        body: &Body<'tcx>,
        operand: &Operand<'tcx>,
    ) -> bool {
        let mut current = operand.clone();
        for _ in 0..4 {
            let (Operand::Copy(place) | Operand::Move(place)) = &current else {
                return false;
            };
            if !place.projection.is_empty()
                || !matches!(
                    current.ty(&body.local_decls, self.tcx).kind(),
                    ty::Int(ty::IntTy::Isize)
                )
            {
                return false;
            }
            let mut definition = None;
            let mut definitions = 0usize;
            for block in body.basic_blocks.iter() {
                for statement in &block.statements {
                    if let StatementKind::Assign(assignment) = &statement.kind
                        && assignment.0.local == place.local
                    {
                        definitions += 1;
                        definition = assignment.0.projection.is_empty().then_some(&assignment.1);
                    }
                }
            }
            match (definitions, definition) {
                (1, Some(Rvalue::Discriminant(source))) => {
                    return self
                        .fieldless_enum(source.ty(&body.local_decls, self.tcx).ty)
                        .is_some();
                }
                (1, Some(Rvalue::Use(next, ..))) => current = next.clone(),
                _ => return false,
            }
        }
        false
    }
}
