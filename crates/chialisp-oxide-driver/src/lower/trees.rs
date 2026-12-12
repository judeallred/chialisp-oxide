//! Structural borrowed trees; no SDK symbol grants an intrinsic meaning.
use super::Lowerer;
use chialisp_oxide_ir::{BinaryOp, Expr, Type};
use rustc_hir::def_id::DefId;
use rustc_middle::{
    mir::{Body, Const, Operand, Place, Rvalue, StatementKind},
    ty::{self, Ty},
};
use rustc_span::Span;

#[derive(Clone, Copy)]
pub(super) struct TreeShape {
    pub atom: rustc_abi::VariantIdx,
    pub pair: rustc_abi::VariantIdx,
    pub ownership: Ownership,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ownership {
    BorrowedRefs,
    OwnedBoxes,
}

impl<'tcx> Lowerer<'tcx> {
    pub(super) fn lifetime_parameters_only(&self, mut id: DefId) -> bool {
        loop {
            let generics = self.tcx.generics_of(id);
            if generics
                .own_params
                .iter()
                .any(|parameter| !matches!(parameter.kind, ty::GenericParamDefKind::Lifetime))
            {
                return false;
            }
            match generics.parent {
                Some(parent) => id = parent,
                None => return true,
            }
        }
    }

    pub(super) fn tree_shape(
        &self,
        rust_ty: Ty<'tcx>,
        span: Span,
    ) -> Result<Option<TreeShape>, String> {
        let ty::Adt(definition, args) = rust_ty.kind() else {
            return Ok(None);
        };
        // Standard Option has its own closed output-list representation. It
        // must never enter structural Atom/Pair enum discovery.
        if self.optional_shape(rust_ty, span)?.is_some() {
            return Ok(None);
        }
        if !definition.is_enum() || self.fieldless_enum(rust_ty).is_some() {
            return Ok(None);
        }
        let invalid = || {
            self.error(span, "borrowed trees require exactly Atom(&[u8]) and Pair(&Self, &Self); owned trees instead require Pair(Box<Self>, Box<Self>); both require one lifetime, ordinary enum representation, and no Drop")
        };
        if (!definition.did().is_local() && !self.allowed_external(definition.did()))
            || definition.has_dtor(self.tcx)
            || definition.variants().len() != 2
            || definition.repr().c()
            || definition.repr().int.is_some()
            || self.tcx.def_span(definition.did()).from_expansion()
            || !self.lifetime_parameters_only(definition.did())
            || args.len() != 1
            || args[0].as_region().is_none()
        {
            return Err(invalid());
        }
        let mut atom = None;
        let mut pair = None;
        let mut ownership = Ownership::BorrowedRefs;
        for (index, variant) in definition.variants().iter_enumerated() {
            if !matches!(variant.fields.len(), 1 | 2) {
                return Err(invalid());
            }
            let fields = variant
                .fields
                .iter()
                .map(|field| {
                    self.tcx
                        .try_normalize_erasing_regions(
                            ty::TypingEnv::fully_monomorphized(),
                            field.ty(self.tcx, args),
                        )
                        .map_err(|_| invalid())
                })
                .collect::<Result<Vec<_>, _>>()?;
            match fields.as_slice() {
                [field] if matches!(field.kind(), ty::Ref(_, inner, ty::Mutability::Not) if matches!(inner.kind(), ty::Slice(element) if *element == self.tcx.types.u8)) => atom = Some(index),
                [first, rest] if [first, rest].into_iter().all(|field| {
                    matches!(field.kind(), ty::Ref(_, inner, ty::Mutability::Not) if self.tcx.erase_and_anonymize_regions(*inner) == self.tcx.erase_and_anonymize_regions(rust_ty))
                }) => pair = Some(index),
                [first, rest] if [first, rest].into_iter().all(|field| {
                    self.owned_box_inner(*field).is_some_and(|inner| self.tcx.erase_and_anonymize_regions(inner) == self.tcx.erase_and_anonymize_regions(rust_ty))
                }) => { pair = Some(index); ownership = Ownership::OwnedBoxes; },
                _ => return Err(invalid()),
            }
        }
        if ownership == Ownership::OwnedBoxes {
            self.check_owned_allocator(span)?;
        }
        Ok(Some(TreeShape {
            atom: atom.ok_or_else(invalid)?,
            pair: pair.ok_or_else(invalid)?,
            ownership,
        }))
    }

    /// A shared reference to an ordinary supported value is that value.
    ///
    /// Rust guarantees the referent cannot change while a shared borrow is
    /// live unless it contains `UnsafeCell`, which `is_freeze` excludes, and
    /// no supported operation observes a reference's address. The lowered
    /// value is therefore the referent as it was when the borrow was created,
    /// exactly what every later read through the reference returns.
    ///
    /// The admitted referents are a closed structural profile: fixed-width
    /// integers, `bool`, tuples, fixed arrays, local records and transparent
    /// wrappers of those, and shared references to them. `Option`, `Cons`,
    /// trees, callables, mutable references and everything the ordinary
    /// lowering rejects keep their own reviewed rules. The reference itself is
    /// admitted only at the top of a local, parameter or tuple, never inside
    /// an array or ADT, and never in a function-pointer signature.
    pub(super) fn plain_shared_value(&self, referent: Ty<'tcx>, span: Span) -> bool {
        !self.plain_reference_closed.get()
            && !self.callable_signature_active.get()
            && self.plain_referent(referent, span, 0, false)
            && referent.is_freeze(self.tcx, ty::TypingEnv::fully_monomorphized())
            && matches!(
                self.lower_type(referent, span, 1),
                Ok((lowered, _)) if !matches!(lowered, chialisp_oxide_ir::Type::Callable { .. })
            )
    }

    fn plain_referent(&self, current: Ty<'tcx>, span: Span, depth: usize, inside: bool) -> bool {
        if depth > 16 {
            return false;
        }
        match current.kind() {
            ty::Bool => true,
            ty::Int(int) => int.bit_width().is_some(),
            ty::Uint(int) => int.bit_width().is_some(),
            // A unit referent stays closed: zero-sized captures have their own
            // reviewed exclusions in the closure profiles.
            ty::Tuple(items) => {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| self.plain_referent(item, span, depth + 1, inside))
            }
            ty::Array(element, _) => self.plain_referent(*element, span, depth + 1, true),
            ty::Ref(_, inner, ty::Mutability::Not) => {
                !inside && self.plain_referent(*inner, span, depth + 1, false)
            }
            ty::Adt(..) => {
                if self.fieldless_enum(current).is_some() {
                    return true;
                }
                if let Ok(Some(fields)) = self.named_struct_fields(current, span) {
                    fields
                        .iter()
                        .all(|field| self.plain_referent(*field, span, depth + 1, true))
                } else if let Ok(Some(inner)) = self.transparent_inner(current, span) {
                    self.plain_referent(inner, span, depth + 1, true)
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub(super) fn shared_tree_or_bytes(
        &self,
        rust_ty: Ty<'tcx>,
        span: Span,
    ) -> Result<bool, String> {
        let mut current = rust_ty;
        for _ in 0..32 {
            match current.kind() {
                ty::Ref(_, inner, ty::Mutability::Not) => current = *inner,
                ty::Ref(..) => return Ok(false),
                ty::Slice(element) | ty::Array(element, _) if *element == self.tcx.types.u8 => {
                    return Ok(true);
                }
                _ if self.owned_tree_box(current, span)?.is_some() => {
                    current = self.owned_tree_box(current, span)?.unwrap();
                }
                _ => {
                    return Ok(self.tree_shape(current, span)?.is_some()
                        || (current != rust_ty && self.plain_shared_value(current, span)));
                }
            }
        }
        Err(self.error(span, "shared reference nesting limit"))
    }

    pub(super) fn boolean_discriminant(
        &self,
        body: &Body<'tcx>,
        operand: &Operand<'tcx>,
        locals: &super::Environment,
        span: Span,
    ) -> Result<Option<(Expr, u128, u128)>, String> {
        let (Operand::Copy(place) | Operand::Move(place)) = operand else {
            return Ok(None);
        };
        if !place.projection.is_empty()
            || !matches!(
                operand.ty(&body.local_decls, self.tcx).kind(),
                ty::Int(ty::IntTy::Isize)
            )
        {
            return Ok(None);
        }
        let headers = body.basic_blocks.len();
        let work = self.expression_work.get().saturating_add(headers);
        if work > super::MAX_EXPRESSION_WORK {
            return Err(self.error(span, "discriminant metadata work limit exceeded"));
        }
        self.expression_work.set(work);
        let statements = body
            .basic_blocks
            .iter()
            .try_fold(0usize, |count, block| {
                count.checked_add(block.statements.len())
            })
            .ok_or_else(|| self.error(span, "discriminant metadata statement overflow"))?;
        let work = self.expression_work.get().saturating_add(statements);
        if work > super::MAX_EXPRESSION_WORK {
            return Err(self.error(span, "discriminant metadata work limit exceeded"));
        }
        self.expression_work.set(work);
        let mut source = None;
        for block in body.basic_blocks.iter() {
            for statement in &block.statements {
                if let StatementKind::Assign(assignment) = &statement.kind
                    && assignment.0.local == place.local
                {
                    if source.is_some() || !assignment.0.projection.is_empty() {
                        return Err(self.error(
                            span,
                            "tree discriminant local must have one direct definition",
                        ));
                    }
                    let Rvalue::Discriminant(tree) = &assignment.1 else {
                        return Err(self.error(
                            span,
                            "isize values are supported only as direct tree discriminants",
                        ));
                    };
                    source = Some(*tree);
                }
            }
        }
        let Some(tree) = source else { return Ok(None) };
        if let Some((none, some)) =
            self.optional_tags(tree.ty(&body.local_decls, self.tcx).ty, span)?
        {
            // Rvalue::Discriminant captured this logical tag before the switch.
            // Do not inspect the source place again: its generation is not
            // justified by the tag temporary's unique-definition check.
            let tag = Type::Int {
                bits: 8,
                signed: false,
            };
            let condition = Expr::Binary {
                kind: BinaryOp::Eq,
                left: Box::new(self.operand(body, operand, locals, span)?),
                right: Box::new(self.scalar(some, &tag, span)?),
                ty: tag,
            };
            return Ok(Some((condition, none, some)));
        }
        if let Some(flow) = self.flow_shape(tree.ty(&body.local_decls, self.tcx).ty, span)? {
            // As above: the tag temporary already captured the logical tag.
            let tag = Type::Int {
                bits: 8,
                signed: false,
            };
            let condition = Expr::Binary {
                kind: BinaryOp::Eq,
                left: Box::new(self.operand(body, operand, locals, span)?),
                right: Box::new(self.scalar(flow.proceed_tag, &tag, span)?),
                ty: tag,
            };
            return Ok(Some((condition, flow.exit_tag, flow.proceed_tag)));
        }
        let shape = self
            .tree_shape(tree.ty(&body.local_decls, self.tcx).ty, span)?
            .ok_or_else(|| {
                self.error(
                    span,
                    "discriminants require a structurally validated borrowed tree",
                )
            })?;
        Ok(Some((
            Expr::TreeIsPair {
                value: Box::new(self.place(body, tree, locals, span)?),
            },
            shape.atom.index() as u128,
            shape.pair.index() as u128,
        )))
    }

    pub(super) fn borrowed_constant(
        &self,
        constant: Const<'tcx>,
        span: Span,
    ) -> Result<Expr, String> {
        let Const::Unevaluated(value, _) = constant else {
            return Err(self.error(
                span,
                "borrowed tree/atom constants require inspectable constant or promoted MIR",
            ));
        };
        if !value.def.is_local() && !self.allowed_external(value.def) {
            return Err(self.error(span, "borrowed constants must be local or chialisp_oxide"));
        }
        let closure_context = self.closure_promoted_context(value, span)?;
        if closure_context.is_none()
            && value
                .args
                .iter()
                .any(|argument| argument.as_region().is_none())
        {
            return Err(self.error(
                span,
                "borrowed constants cannot have type or const arguments",
            ));
        }
        // is_mir_available reports optimized function MIR, not constant CTFE
        // MIR. Nontrivial constants encode their CTFE bodies in metadata even
        // when no optimized body exists; trivial constants encode a value.
        let available = if value.promoted.is_some() {
            self.tcx.is_mir_available(value.def)
                || matches!(
                    self.tcx.def_kind(value.def),
                    rustc_hir::def::DefKind::Const { .. }
                )
        } else {
            matches!(
                self.tcx.def_kind(value.def),
                rustc_hir::def::DefKind::Const { .. } | rustc_hir::def::DefKind::AnonConst
            ) && self.tcx.trivial_const(value.def).is_none()
        };
        if !available {
            return Err(self.error(span, "MIR is unavailable for a borrowed constant; rebuild dependencies through cargo chialisp-oxide"));
        }
        let key = (value.def, value.promoted);
        {
            let mut stack = self.constants.borrow_mut();
            if stack.len() >= 32 || stack.contains(&key) {
                return Err(self.error(
                    span,
                    "recursive or deeply nested borrowed constants are unsupported",
                ));
            }
            stack.push(key);
        }
        let result = (|| {
            let body = if let Some(promoted) = value.promoted {
                let bodies = self.tcx.promoted_mir(value.def);
                let source = bodies.get(promoted).ok_or_else(|| {
                    self.error(
                        span,
                        "borrowed promoted index is outside its original owner",
                    )
                })?;
                if let Some(context) = closure_context {
                    self.instantiate_closure_promoted(source, promoted, context, span)?
                } else {
                    source
                }
            } else {
                self.tcx.mir_for_ctfe(value.def)
            };
            if let Some(context) = closure_context {
                self.active_zero_promoted.borrow_mut().push(context);
            }
            let result = self.lower_body(body, vec![], &mut Vec::new());
            if closure_context.is_some() {
                self.active_zero_promoted.borrow_mut().pop();
            }
            result.map_err(Into::<String>::into)
        })();
        self.constants.borrow_mut().pop();
        result
    }

    pub(super) fn tree_discriminant_value(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        locals: &super::Environment,
        span: Span,
    ) -> Result<Expr, String> {
        if let Some(value) = self.optional_discriminant_value(body, place, locals, span)? {
            return Ok(value);
        }
        if let Some(value) = self.flow_discriminant_value(body, place, locals, span)? {
            return Ok(value);
        }
        // A fieldless enum's value is its variant index.
        if self
            .fieldless_enum(place.ty(&body.local_decls, self.tcx).ty)
            .is_some()
        {
            return self.place(body, place, locals, span);
        }
        let shape = self
            .tree_shape(place.ty(&body.local_decls, self.tcx).ty, span)?
            .ok_or_else(|| self.error(span, "discriminants require a borrowed tree"))?;
        let ty = Type::Int {
            bits: 8,
            signed: false,
        };
        Ok(Expr::If {
            condition: Box::new(Expr::TreeIsPair {
                value: Box::new(self.place(body, place, locals, span)?),
            }),
            then_value: Box::new(self.scalar(shape.pair.index() as u128, &ty, span)?),
            else_value: Box::new(self.scalar(shape.atom.index() as u128, &ty, span)?),
        })
    }
}
