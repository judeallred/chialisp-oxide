//! `for` over integer ranges and fixed arrays.
//!
//! rustc desugars the loop to standard operations on an iterator value:
//! `IntoIterator::into_iter` once, then `Iterator::next(&mut iterator)` at the
//! loop header. Each is recognized by its actual core language item and the
//! concrete receiver type, never by a display path. Three iterator states are
//! admitted, each an ordinary tuple:
//!
//! - `core::ops::Range<integer>` is `(start, end)`; `next` yields `start` and
//!   advances it while `start < end`. `start + 1` cannot overflow there.
//! - `core::ops::RangeInclusive<integer>` is `(start, end, exhausted)`, built
//!   only by the `RangeInclusive::new` language item. `next` yields `start`
//!   while it is not exhausted and `start <= end`; it advances while
//!   `start < end` and otherwise marks the range exhausted, as core does.
//! - the type core's `IntoIterator for [T; N]` returns is `(array, position)`
//!   for a drop-free element type; `next` selects the element at `position`
//!   and adds one. Its `Drop` has nothing to release for such elements.
//!
//! A finished iterator is left unchanged. The `&mut iterator` temporary exists
//! only to feed `next`, so it is never materialized: any other use of it finds
//! an uninitialized local and fails closed. `rev`, `step_by`, slice iterators,
//! `iter()` and every adapter keep their existing rejections.
use rustc_middle::mir::{Body, BorrowKind, Local, Operand, Place, Rvalue, StatementKind};
use rustc_middle::ty::{self, Ty};
use rustc_span::Span;
use rustc_span::Spanned;

use chialisp_oxide_ir::{BinaryOp, Expr, Type};

use super::Lowerer;

/// The position of an array iterator.
const POSITION: Type = Type::Int {
    bits: 64,
    signed: false,
};

/// An admitted iterator state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sequence<'tcx> {
    Range(Ty<'tcx>),
    Inclusive(Ty<'tcx>),
    Array { array: Ty<'tcx>, length: u64 },
}

pub(super) enum RangeCall<'tcx> {
    /// `RangeInclusive::new(start, end)`.
    Inclusive,
    /// `IntoIterator::into_iter(range)`: the argument itself.
    IntoIter,
    /// `IntoIterator::into_iter(array)`: the array at position zero.
    ArrayIntoIter,
    /// `Iterator::next(&mut iterator)` on this iterator local.
    Next {
        range: Local,
        sequence: Sequence<'tcx>,
    },
}

impl<'tcx> Lowerer<'tcx> {
    fn range_integer(&self, item: Ty<'tcx>) -> bool {
        match item.kind() {
            ty::Int(int) => int.bit_width().is_some(),
            ty::Uint(int) => {
                int.bit_width().is_some() || self.tcx.data_layout.pointer_size().bits() == 64
            }
            _ => false,
        }
    }

    /// The integer item type of `core::ops::Range<T>` for a fixed-width `T`,
    /// or `usize` where the pinned host makes it a 64-bit local.
    pub(super) fn range_item(&self, rust_ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
        match self.sequence(rust_ty) {
            Some(Sequence::Range(item)) => Some(item),
            _ => None,
        }
    }

    /// The type core's `IntoIterator for [T; N]` returns for this array.
    fn array_iterator(&self, array: Ty<'tcx>) -> Option<Ty<'tcx>> {
        let into_iter = self.tcx.lang_items().into_iter_fn()?;
        let signature = self
            .tcx
            .try_instantiate_and_normalize_erasing_regions(
                self.tcx.mk_args(&[array.into()]),
                ty::TypingEnv::fully_monomorphized(),
                self.tcx.fn_sig(into_iter),
            )
            .ok()?;
        Some(signature.skip_binder().output())
    }

    /// Classify a type as an admitted iterator state.
    pub(super) fn sequence(&self, rust_ty: Ty<'tcx>) -> Option<Sequence<'tcx>> {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return None;
        };
        let language = self.tcx.lang_items();
        let id = Some(definition.did());
        if id == language.range_struct() || id == language.range_inclusive_struct() {
            if args.len() != 1 {
                return None;
            }
            let item = args.type_at(0);
            if !self.range_integer(item) {
                return None;
            }
            return Some(if id == language.range_struct() {
                Sequence::Range(item)
            } else {
                Sequence::Inclusive(item)
            });
        }
        // The array iterator has no language item of its own: it is whatever
        // the `into_iter` language item returns for `[T; N]`.
        if definition.did().is_local() || args.len() != 2 {
            return None;
        }
        let element = args[0].as_type()?;
        let length = args[1].as_const()?;
        let count = length.try_to_target_usize(self.tcx).filter(|n| *n <= 256)?;
        let array = Ty::new_array_with_const_len(self.tcx, element, length);
        if self.array_iterator(array) != Some(rust_ty)
            || element.needs_drop(self.tcx, ty::TypingEnv::fully_monomorphized())
        {
            return None;
        }
        Some(Sequence::Array {
            array,
            length: count,
        })
    }

    /// The tuple that represents an iterator state.
    pub(super) fn sequence_type(
        &self,
        sequence: Sequence<'tcx>,
        span: Span,
    ) -> Result<Type, String> {
        Ok(Type::Tuple {
            items: match sequence {
                Sequence::Range(item) => {
                    let item = self.ty(item, span)?;
                    vec![item.clone(), item]
                }
                Sequence::Inclusive(item) => {
                    let item = self.ty(item, span)?;
                    vec![item.clone(), item, Type::Bool]
                }
                Sequence::Array { array, .. } => vec![self.ty(array, span)?, POSITION],
            },
        })
    }

    /// The type `next` yields.
    pub(super) fn sequence_item(
        &self,
        sequence: Sequence<'tcx>,
        span: Span,
    ) -> Result<Type, String> {
        match sequence {
            Sequence::Range(item) | Sequence::Inclusive(item) => self.ty(item, span),
            Sequence::Array { array, .. } => match array.kind() {
                ty::Array(element, _) => self.ty(*element, span),
                _ => Err(self.error(span, "array iterator requires a fixed array")),
            },
        }
    }

    /// Whether the evaluated state `current` has another item.
    pub(super) fn sequence_has_next(
        &self,
        sequence: Sequence<'tcx>,
        current: &Expr,
        span: Span,
    ) -> Result<Expr, String> {
        let field = |index| Expr::Field {
            value: Box::new(current.clone()),
            index,
        };
        let less = |left: Expr, right: Expr, ty: Type| Expr::Binary {
            kind: BinaryOp::Lt,
            left: Box::new(left),
            right: Box::new(right),
            ty,
        };
        Ok(match sequence {
            Sequence::Range(item) => less(field(0), field(1), self.ty(item, span)?),
            Sequence::Inclusive(item) => Expr::If {
                condition: Box::new(field(2)),
                then_value: Box::new(Expr::Bool { value: false }),
                else_value: Box::new(Expr::Not {
                    value: Box::new(less(field(1), field(0), self.ty(item, span)?)),
                }),
            },
            Sequence::Array { length, .. } => less(
                field(1),
                Expr::Int {
                    value: length.to_string(),
                    ty: POSITION,
                },
                POSITION,
            ),
        })
    }

    /// The item and the following state of `current`, which has another item.
    pub(super) fn sequence_step(
        &self,
        sequence: Sequence<'tcx>,
        current: &Expr,
        span: Span,
    ) -> Result<(Expr, Expr), String> {
        let field = |index| Expr::Field {
            value: Box::new(current.clone()),
            index,
        };
        let following = |index, ty: Type| Expr::Binary {
            kind: BinaryOp::Add,
            left: Box::new(field(index)),
            right: Box::new(Expr::Int {
                value: "1".into(),
                ty: ty.clone(),
            }),
            ty,
        };
        Ok(match sequence {
            Sequence::Range(item) => {
                let item = self.ty(item, span)?;
                (
                    field(0),
                    Expr::Tuple {
                        items: vec![following(0, item), field(1)],
                    },
                )
            }
            Sequence::Inclusive(item) => {
                let item = self.ty(item, span)?;
                (
                    field(0),
                    Expr::If {
                        condition: Box::new(Expr::Binary {
                            kind: BinaryOp::Lt,
                            left: Box::new(field(0)),
                            right: Box::new(field(1)),
                            ty: item.clone(),
                        }),
                        then_value: Box::new(Expr::Tuple {
                            items: vec![following(0, item), field(1), Expr::Bool { value: false }],
                        }),
                        else_value: Box::new(Expr::Tuple {
                            items: vec![field(0), field(1), Expr::Bool { value: true }],
                        }),
                    },
                )
            }
            Sequence::Array { length, .. } => {
                let mut selected = Expr::Reject {
                    message: self.error(span, "array iterator position is out of bounds"),
                };
                for offset in (0..length as usize).rev() {
                    selected = Expr::If {
                        condition: Box::new(Expr::Binary {
                            kind: BinaryOp::Eq,
                            left: Box::new(field(1)),
                            right: Box::new(Expr::Int {
                                value: offset.to_string(),
                                ty: POSITION,
                            }),
                            ty: POSITION,
                        }),
                        then_value: Box::new(Expr::Field {
                            value: Box::new(field(0)),
                            index: offset,
                        }),
                        else_value: Box::new(selected),
                    };
                }
                (
                    selected,
                    Expr::Tuple {
                        items: vec![field(0), following(1, POSITION)],
                    },
                )
            }
        })
    }

    /// Whether this place is an array iterator, whose drop releases nothing.
    pub(super) fn array_iterator_drop(&self, body: &Body<'tcx>, place: &Place<'tcx>) -> bool {
        place.projection.is_empty()
            && matches!(
                self.sequence(body.local_decls[place.local].ty),
                Some(Sequence::Array { .. })
            )
    }

    /// The range a mutable borrow points at: `&mut range` names it directly,
    /// and `&mut *pointer` reborrows a temporary that already does.
    fn range_borrow_target(&self, body: &Body<'tcx>, place: &Place<'tcx>) -> Option<Local> {
        match place.projection.as_slice() {
            [] => self
                .sequence(body.local_decls[place.local].ty)
                .map(|_| place.local),
            [rustc_middle::mir::ProjectionElem::Deref] => {
                matches!(body.local_decls[place.local].ty.kind(),
                    ty::Ref(_, inner, ty::Mutability::Mut) if self.sequence(*inner).is_some())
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

    /// Classify a call as one of the standard iterator operations.
    pub(super) fn range_call(
        &self,
        body: &Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        span: Span,
    ) -> Result<Option<RangeCall<'tcx>>, String> {
        let ty::FnDef(id, generic) = func.ty(&body.local_decls, self.tcx).kind() else {
            return Ok(None);
        };
        let language = self.tcx.lang_items();
        let generic = generic.skip_binder();
        if language.range_inclusive_new_method() == Some(*id) {
            let integer = generic
                .first()
                .and_then(|argument| argument.as_type())
                .is_some_and(|item| self.range_integer(item));
            return Ok((integer && args.len() == 2).then_some(RangeCall::Inclusive));
        }
        let into_iter = language.into_iter_fn() == Some(*id);
        let next = language.next_fn() == Some(*id);
        if !into_iter && !next {
            return Ok(None);
        }
        let Some(receiver) = generic.first().and_then(|argument| argument.as_type()) else {
            return Ok(None);
        };
        let sequence = if into_iter && matches!(receiver.kind(), ty::Array(..)) {
            match self
                .array_iterator(receiver)
                .and_then(|ty| self.sequence(ty))
            {
                Some(sequence) => sequence,
                None => return Ok(None),
            }
        } else {
            match self.sequence(receiver) {
                Some(sequence) => sequence,
                None => return Ok(None),
            }
        };
        if args.len() != 1 {
            return Err(self.error(span, "range iterator call has an unexpected signature"));
        }
        if into_iter {
            return Ok(Some(match (sequence, receiver.kind()) {
                (Sequence::Array { .. }, ty::Array(..)) => RangeCall::ArrayIntoIter,
                _ => RangeCall::IntoIter,
            }));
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
                    if self.sequence(body.local_decls[range].ty) == Some(sequence) =>
                {
                    return Ok(Some(RangeCall::Next { range, sequence }));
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
