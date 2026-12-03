//! `for i in start..end` over fixed-width integers.
//!
//! rustc desugars the loop to three standard operations on
//! `core::ops::Range<T>`: build the range, `IntoIterator::into_iter` (the
//! identity for an iterator), and `Iterator::next(&mut range)` at the loop
//! header. Each is recognized by its actual core language item and the
//! concrete `Range<integer>` type, never by a display path:
//!
//! - the range is a pair `(start, end)`;
//! - `into_iter` returns it unchanged;
//! - `next` yields `Some(start)` and advances `start` by one while
//!   `start < end`, and yields `None` (leaving the range unchanged) otherwise.
//!   `start + 1` cannot overflow because `start < end`.
//!
//! The `&mut range` temporary exists only to feed that one call, so it is
//! never materialized: any other use of it finds an uninitialized local and
//! fails closed. Inclusive ranges, `rev`, `step_by`, array and slice iterators
//! and every other iterator keep their existing rejections.
use rustc_middle::mir::{Body, BorrowKind, Local, Operand, Place, Rvalue, StatementKind};
use rustc_middle::ty::{self, Ty};
use rustc_span::Span;
use rustc_span::Spanned;

use chialisp_oxide_ir::Type;

use super::Lowerer;

pub(super) enum RangeCall {
    /// `IntoIterator::into_iter(range)`: the argument itself.
    IntoIter,
    /// `Iterator::next(&mut range)` on this range local with this item type.
    Next { range: Local, item: Type },
}

impl<'tcx> Lowerer<'tcx> {
    /// The integer item type of `core::ops::Range<T>` for a fixed-width `T`,
    /// or `usize` where the pinned host makes it a 64-bit local.
    pub(super) fn range_item(&self, rust_ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return None;
        };
        if Some(definition.did()) != self.tcx.lang_items().range_struct() || args.len() != 1 {
            return None;
        }
        let item = args.type_at(0);
        let fixed = match item.kind() {
            ty::Int(int) => int.bit_width().is_some(),
            ty::Uint(int) => {
                int.bit_width().is_some() || self.tcx.data_layout.pointer_size().bits() == 64
            }
            _ => false,
        };
        fixed.then_some(item)
    }

    /// The range a mutable borrow points at: `&mut range` names it directly,
    /// and `&mut *pointer` reborrows a temporary that already does.
    fn range_borrow_target(&self, body: &Body<'tcx>, place: &Place<'tcx>) -> Option<Local> {
        match place.projection.as_slice() {
            [] => self
                .range_item(body.local_decls[place.local].ty)
                .map(|_| place.local),
            [rustc_middle::mir::ProjectionElem::Deref] => {
                matches!(body.local_decls[place.local].ty.kind(),
                    ty::Ref(_, inner, ty::Mutability::Mut) if self.range_item(*inner).is_some())
                .then_some(place.local)
            }
            _ => None,
        }
    }

    /// Whether this statement only creates or reborrows the `&mut range`
    /// temporary.
    pub(super) fn range_iterator_borrow(&self, body: &Body<'tcx>, rvalue: &Rvalue<'tcx>) -> bool {
        matches!(rvalue, Rvalue::Ref(_, BorrowKind::Mut { .. }, place)
            if self.range_borrow_target(body, place).is_some())
    }

    /// Classify a call as one of the two standard range-iterator operations.
    pub(super) fn range_call(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        span: Span,
    ) -> Result<Option<RangeCall>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        let language = self.tcx.lang_items();
        let into_iter = language.into_iter_fn() == Some(*id);
        let next = language.next_fn() == Some(*id);
        if !into_iter && !next {
            return Ok(None);
        }
        let generic = generic.skip_binder();
        let Some(receiver) = generic.first().and_then(|argument| argument.as_type()) else {
            return Ok(None);
        };
        let Some(item) = self.range_item(receiver) else {
            return Ok(None);
        };
        if args.len() != 1 {
            return Err(self.error(span, "range iterator call has an unexpected signature"));
        }
        if into_iter {
            return Ok(Some(RangeCall::IntoIter));
        }
        // `next` takes the `&mut range` temporary, whose one definition names
        // the range local.
        let (Operand::Copy(pointer) | Operand::Move(pointer)) = &args[0].node else {
            return Err(self.error(span, "range iterator receiver must be a local borrow"));
        };
        if !pointer.projection.is_empty() {
            return Err(self.error(span, "range iterator receiver must be a local borrow"));
        }
        // Follow `&mut range` through at most three reborrows to the range
        // local; every temporary on the way has exactly one definition.
        let mut current = pointer.local;
        for _ in 0..4 {
            let mut target = None;
            let mut definitions = 0usize;
            for block in body.basic_blocks.iter() {
                for statement in &block.statements {
                    if let StatementKind::Assign(assignment) = &statement.kind
                        && assignment.0.local == current
                    {
                        definitions += 1;
                        if let Rvalue::Ref(_, BorrowKind::Mut { .. }, place) = &assignment.1
                            && assignment.0.projection.is_empty()
                        {
                            target = self
                                .range_borrow_target(body, place)
                                .map(|local| (local, place.projection.is_empty()));
                        }
                    }
                }
            }
            match (definitions, target) {
                (1, Some((range, true)))
                    if self.range_item(body.local_decls[range].ty) == Some(item) =>
                {
                    return Ok(Some(RangeCall::Next {
                        range,
                        item: self.ty(item, span)?,
                    }));
                }
                (1, Some((next, false))) => current = next,
                _ => break,
            }
        }
        Err(self.error(
            span,
            "range iterator receiver must be a direct mutable borrow of a local range",
        ))
    }

    pub(super) fn range_place(&self, local: Local) -> Place<'tcx> {
        Place::from(local)
    }
}
