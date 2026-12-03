//! A closed set of total integer helpers from core.
//!
//! `a.min(b)`, `a.max(b)`, `core::cmp::min/max`, and on unsigned integers
//! `saturating_sub`, `saturating_add` and `abs_diff` are pure functions of two
//! already evaluated fixed-width integers. Each is lowered to the comparison
//! and checked arithmetic that defines it, where the checked operation is
//! only reached on the branch on which it cannot overflow.
//!
//! Identity is never a display path: the comparison helpers are the actual
//! core diagnostic items instantiated at a primitive integer, and the
//! inherent methods are associated functions of the core inherent impl whose
//! self type is that primitive integer. Signed saturating arithmetic,
//! `checked_*`, `wrapping_*`, `overflowing_*`, `pow` and everything else keep
//! their existing rejection.
use rustc_middle::mir::{Body, Operand};
use rustc_middle::ty::{self, Ty};
use rustc_span::{Span, Spanned, Symbol};

use chialisp_oxide_ir::{BinaryOp, Expr, Type};

use super::Lowerer;

#[derive(Clone, Copy)]
enum Kind {
    Min,
    Max,
    SaturatingSub,
    SaturatingAdd,
    AbsDiff,
}

pub(super) struct IntegerMethod {
    kind: Kind,
    pub ty: Type,
    /// The type's maximum, for unsigned saturating addition.
    maximum: String,
}

impl IntegerMethod {
    pub fn expression(self, left: Expr, right: Expr) -> Expr {
        let ty = self.ty.clone();
        let binary = |kind, left: &Expr, right: &Expr| Expr::Binary {
            kind,
            left: Box::new(left.clone()),
            right: Box::new(right.clone()),
            ty: ty.clone(),
        };
        let choose = |condition: Expr, then_value: Expr, else_value: Expr| Expr::If {
            condition: Box::new(condition),
            then_value: Box::new(then_value),
            else_value: Box::new(else_value),
        };
        let literal = |value: &str| Expr::Int {
            value: value.to_owned(),
            ty: ty.clone(),
        };
        match self.kind {
            // `Ord::min` returns `other` only when it is strictly smaller.
            Kind::Min => choose(binary(BinaryOp::Lt, &right, &left), right, left),
            // `Ord::max` returns `other` unless it is strictly smaller.
            Kind::Max => choose(binary(BinaryOp::Lt, &right, &left), left, right),
            Kind::SaturatingSub => choose(
                binary(BinaryOp::Gt, &left, &right),
                binary(BinaryOp::Sub, &left, &right),
                literal("0"),
            ),
            Kind::SaturatingAdd => {
                // `max - right` cannot underflow; `left + right` is reached
                // only when it fits.
                let room = binary(BinaryOp::Sub, &literal(&self.maximum), &right);
                choose(
                    binary(BinaryOp::Gt, &left, &room),
                    literal(&self.maximum),
                    binary(BinaryOp::Add, &left, &right),
                )
            }
            Kind::AbsDiff => choose(
                binary(BinaryOp::Gt, &left, &right),
                binary(BinaryOp::Sub, &left, &right),
                binary(BinaryOp::Sub, &right, &left),
            ),
        }
    }
}

impl<'tcx> Lowerer<'tcx> {
    fn fixed_integer(&self, rust_ty: Ty<'tcx>) -> Option<(bool, u64)> {
        match rust_ty.kind() {
            ty::Int(int) => int.bit_width().map(|bits| (true, bits)),
            ty::Uint(int) => int.bit_width().map(|bits| (false, bits)),
            _ => None,
        }
    }

    pub(super) fn integer_method(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        span: Span,
    ) -> Result<Option<IntegerMethod>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        let Some(panic) = self.tcx.lang_items().panic_fn() else {
            return Ok(None);
        };
        if id.is_local() || id.krate != panic.krate || args.len() != 2 {
            return Ok(None);
        }
        let generic = generic.skip_binder();
        let diagnostic = |name: &str| self.tcx.is_diagnostic_item(Symbol::intern(name), *id);
        let (kind, integer) = if diagnostic("cmp_ord_min") || diagnostic("cmp_min") {
            (
                Kind::Min,
                generic.first().and_then(|argument| argument.as_type()),
            )
        } else if diagnostic("cmp_ord_max") || diagnostic("cmp_max") {
            (
                Kind::Max,
                generic.first().and_then(|argument| argument.as_type()),
            )
        } else if matches!(self.tcx.def_kind(*id), rustc_hir::def::DefKind::AssocFn)
            && generic.is_empty()
            && matches!(
                self.tcx.def_kind(self.tcx.parent(*id)),
                rustc_hir::def::DefKind::Impl { of_trait: false }
            )
        {
            let receiver = self.tcx.type_of(self.tcx.parent(*id)).skip_binder();
            let kind = match self.tcx.item_name(*id).as_str() {
                "saturating_sub" => Kind::SaturatingSub,
                "saturating_add" => Kind::SaturatingAdd,
                "abs_diff" => Kind::AbsDiff,
                _ => return Ok(None),
            };
            (kind, Some(receiver))
        } else {
            return Ok(None);
        };
        let Some(integer) = integer else {
            return Ok(None);
        };
        let Some((signed, bits)) = self.fixed_integer(integer) else {
            return Ok(None);
        };
        if signed && !matches!(kind, Kind::Min | Kind::Max) {
            // Signed saturation and `abs_diff` have different result rules.
            return Ok(None);
        }
        // Both operands must be exactly that integer, by value.
        for argument in args {
            if argument.node.ty(&body.local_decls, self.tcx) != integer {
                return Ok(None);
            }
        }
        let maximum = if signed {
            ((1u128 << (bits - 1)) - 1).to_string()
        } else if bits == 128 {
            u128::MAX.to_string()
        } else {
            ((1u128 << bits) - 1).to_string()
        };
        Ok(Some(IntegerMethod {
            kind,
            ty: self.ty(integer, span)?,
            maximum,
        }))
    }
}
