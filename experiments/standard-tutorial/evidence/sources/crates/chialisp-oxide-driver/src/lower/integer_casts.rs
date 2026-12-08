//! Actual primitive Rust IntToInt casts, checked before logical type erasure.
//! `From::from` and `Into::into` between two primitive integers are the same
//! conversion, and from `bool` to a primitive integer they are zero or one:
//! with both types primitive, the implementation rustc selected can only be
//! core's lossless one, and losslessness is checked again here.
//! This deliberately does not authorize `bool as`, char, floats, pointers, isize,
//! wrappers, `TryFrom`, custom methods or the rest of rustc's CastKind variants.
use super::{Environment, Lowerer};
use chialisp_oxide_ir::{Expr, Type};
use rustc_middle::{
    mir::{Body, Operand},
    ty::{self, Ty},
};
use rustc_span::{Span, Spanned, Symbol};
pub(super) fn primitive_integer(ty: Ty<'_>) -> Option<Type> {
    let (bits, signed) = match ty.kind() {
        ty::Int(int) => (int.bit_width()?, true),
        // `usize` is 64 bits on every pinned host (checked where types lower).
        ty::Uint(int) => (int.bit_width().unwrap_or(64), false),
        _ => return None,
    };
    if !matches!(bits, 8 | 16 | 32 | 64 | 128) {
        return None;
    }
    Some(Type::Int {
        bits: bits as u16,
        signed,
    })
}
impl<'tcx> Lowerer<'tcx> {
    pub(super) fn integer_cast(
        &self,
        body: &Body<'tcx>,
        operand: &Operand<'tcx>,
        target: Ty<'tcx>,
        locals: &Environment,
        span: Span,
    ) -> Result<Option<Expr>, String> {
        let Some(source) = primitive_integer(operand.ty(&body.local_decls, self.tcx)) else {
            return Ok(None);
        };
        let Some(target) = primitive_integer(target) else {
            return Ok(None);
        };
        let value = self.operand(body, operand, locals, span)?;
        Ok(Some(Expr::IntCast(chialisp_oxide_ir::IntegerCast {
            value: Box::new(value),
            source,
            target,
        })))
    }

    /// A `From::from` or `Into::into` call that converts a primitive integer
    /// or `bool` to a primitive integer.
    pub(super) fn integer_conversion(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
    ) -> Option<Conversion> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return None;
        };
        let generic = generic.skip_binder();
        if args.len() != 1 || generic.len() != 2 {
            return None;
        }
        // Each trait has exactly one method, so the trait's identity names it.
        if !matches!(self.tcx.def_kind(*id), rustc_hir::def::DefKind::AssocFn) {
            return None;
        }
        let owner = self.tcx.associated_item(*id).trait_container(self.tcx)?;
        let diagnostic = |name: &str| self.tcx.is_diagnostic_item(Symbol::intern(name), owner);
        let (source, target) = if diagnostic("From") {
            (generic[1].as_type()?, generic[0].as_type()?)
        } else if diagnostic("Into") {
            (generic[0].as_type()?, generic[1].as_type()?)
        } else {
            return None;
        };
        if args[0].node.ty(&body.local_decls, self.tcx) != source {
            return None;
        }
        let target = primitive_integer(target)?;
        if source.is_bool() {
            return Some(Conversion {
                source: None,
                target,
            });
        }
        let source = primitive_integer(source)?;
        let (
            Type::Int {
                bits: from,
                signed: from_signed,
            },
            Type::Int {
                bits: to,
                signed: to_signed,
            },
        ) = (&source, &target)
        else {
            return None;
        };
        // Core implements `From` only where every source value fits.
        let lossless = match (from_signed, to_signed) {
            (false, false) | (true, true) => from <= to,
            (false, true) => from < to,
            (true, false) => false,
        };
        lossless.then_some(Conversion {
            source: Some(source),
            target,
        })
    }
}

/// A lossless conversion to a primitive integer; `source` is `None` for `bool`.
pub(super) struct Conversion {
    source: Option<Type>,
    pub target: Type,
}

impl Conversion {
    pub fn is_integer_cast(&self) -> bool {
        self.source.is_some()
    }

    pub fn expression(&self, value: Expr) -> Expr {
        match &self.source {
            Some(source) => Expr::IntCast(chialisp_oxide_ir::IntegerCast {
                value: Box::new(value),
                source: source.clone(),
                target: self.target.clone(),
            }),
            None => bool_as_integer(value, self.target.clone()),
        }
    }
}

fn bool_as_integer(value: Expr, target: Type) -> Expr {
    let literal = |value: &str| Expr::Int {
        value: value.into(),
        ty: target.clone(),
    };
    Expr::If {
        condition: Box::new(value),
        then_value: Box::new(literal("1")),
        else_value: Box::new(literal("0")),
    }
}
