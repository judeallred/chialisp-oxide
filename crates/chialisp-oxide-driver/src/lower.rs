use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use chialisp_oxide_ir::{BinaryOp, Expr, Type};
use rustc_hir::def_id::DefId;
use rustc_middle::{
    mir::{
        AggregateKind, BasicBlock, BinOp, Body, Local, Location, Operand, Place, ProjectionElem,
        Promoted, Rvalue, START_BLOCK, StatementKind, TerminatorKind, UnOp,
    },
    ty::{self, Ty, TyCtxt},
};
use rustc_span::Span;

mod applying;
mod arrays;
mod byte_comparison;
mod callables;
mod captured_closures;
mod closures;
mod cons;
mod constants;
mod empty_atoms;
mod enums;
mod hashing;
mod integer_casts;
mod integer_methods;
mod loops;
mod newtypes;
mod option_methods;
mod optional;
mod owned;
mod ranges;
mod runtime;
mod shift_guards;
mod structs;
mod survey;
mod totality;
mod trait_calls;
mod trees;
mod try_option;

pub struct Lowerer<'tcx> {
    tcx: TyCtxt<'tcx>,
    blocks: Cell<usize>,
    expression_work: Cell<usize>,
    active_blocks: Cell<usize>,
    total_functions: RefCell<HashMap<DefId, bool>>,
    constants: RefCell<Vec<(DefId, Option<Promoted>)>>,
    owned_plans: RefCell<HashMap<usize, std::rc::Rc<owned::Plan<'tcx>>>>,
    // Tcxt query bodies are immutable and arena-stable for this Lowerer lifetime.
    shift_plans: RefCell<HashMap<(usize, BasicBlock), Option<shift_guards::Plan<'tcx>>>>,
    array_plans: RefCell<HashMap<usize, std::rc::Rc<arrays::Plan>>>,
    callable_ids: RefCell<HashMap<DefId, usize>>,
    loop_infos: RefCell<HashMap<DefId, std::rc::Rc<loops::LoopInfo>>>,
    loop_table: RefCell<loops::LoopTable>,
    callable_signature_active: Cell<bool>,
    /// Set while lowering the inside of an array or ADT, where a shared
    /// reference to a plain value is not admitted.
    plain_reference_closed: Cell<bool>,
    zero_promoted: RefCell<HashMap<(DefId, ty::GenericArgsRef<'tcx>, Promoted), &'tcx Body<'tcx>>>,
    active_zero_promoted: RefCell<Vec<closures::promoted::Context<'tcx>>>,
    zero_closures: RefCell<HashMap<DefId, std::rc::Rc<closures::Plan<'tcx>>>>,
    captured_closures: RefCell<HashMap<DefId, std::rc::Rc<captured_closures::Plan<'tcx>>>>,
    captured_use_plans: RefCell<HashMap<usize, std::rc::Rc<captured_closures::Uses>>>,
    explicit_allocator: Cell<Option<bool>>,
    hash_candidates: RefCell<Option<Result<Vec<DefId>, String>>>,
    hash_primitives: RefCell<HashMap<DefId, Result<(), String>>>,
    apply_candidates: RefCell<Option<Result<Vec<DefId>, String>>>,
    apply_primitives: RefCell<HashMap<DefId, Result<(), String>>>,
}

#[derive(Clone)]
struct Environment {
    values: Vec<Option<Expr>>,
    // Compiler pointer metadata stays outside ordinary typed MIR locals.
    boxes: HashMap<Local, std::rc::Rc<Expr>>,
    captures: HashMap<Local, std::rc::Rc<captured_closures::Value>>,
}
impl Environment {
    fn new(count: usize) -> Self {
        Self {
            values: vec![None; count],
            boxes: HashMap::new(),
            captures: HashMap::new(),
        }
    }
}
impl std::ops::Deref for Environment {
    type Target = [Option<Expr>];
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}
impl std::ops::DerefMut for Environment {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

const MAX_EXPRESSION_NODES: usize = 8_192;
const MAX_EXPRESSION_DEPTH: usize = 64;
const MAX_EXPRESSION_WORK: usize = 500_000;

/// Only these legacy substitution limits may request a fresh table attempt.
/// Constants and other String-returning helpers erase this classification.
pub enum LegacyError {
    ExpressionExpansion(String),
    ExpressionWork(String),
    LocalSubstitution(String),
    HelperDepth(String),
    Other(String),
}

impl LegacyError {
    pub fn is_inlining_limit(&self) -> bool {
        matches!(
            self,
            Self::ExpressionExpansion(_)
                | Self::ExpressionWork(_)
                | Self::LocalSubstitution(_)
                | Self::HelperDepth(_)
        )
    }
}

impl From<String> for LegacyError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<LegacyError> for String {
    fn from(error: LegacyError) -> Self {
        match error {
            LegacyError::ExpressionExpansion(message)
            | LegacyError::ExpressionWork(message)
            | LegacyError::LocalSubstitution(message)
            | LegacyError::HelperDepth(message)
            | LegacyError::Other(message) => message,
        }
    }
}

struct BlockDepth<'a>(&'a Cell<usize>);
impl Drop for BlockDepth<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl<'tcx> Lowerer<'tcx> {
    fn panic_function(&self, id: DefId) -> bool {
        let language = self.tcx.lang_items();
        // Display paths are not identities: a local `core::panicking::panic`
        // is ordinary user code. Diagnostic markers must also belong to the
        // compiler's actual core crate, not a same-named SDK dependency.
        if id.is_local()
            || language
                .panic_fn()
                .is_none_or(|panic| panic.krate != id.krate)
        {
            return false;
        }
        language.panic_fn() == Some(id)
            || language.panic_fmt() == Some(id)
            || self
                .tcx
                .is_diagnostic_item(rustc_span::Symbol::intern("panic_explicit"), id)
            || self.diverging_core_panicking_function(id)
    }

    /// A block that ends by calling `assert_failed` (from `assert_eq!` or
    /// `assert_ne!`) only prepares that call's diagnostic arguments. Every
    /// outcome of the block is rejection: its statements contain no calls, so
    /// they cannot diverge, and a failing statement rejects as the call does.
    /// The block therefore lowers to one rejection without lowering those
    /// statements. This applies only to callees that were never admitted
    /// before, so no previously compiled program changes.
    pub(crate) fn assertion_failure_block(&self, body: &Body<'tcx>, block: BasicBlock) -> bool {
        // With a literal message the block first builds that message (a total
        // constructor call) and reaches `assert_failed` in a following block.
        let mut current = block;
        for _ in 0..4 {
            let TerminatorKind::Call { func, target, .. } =
                &body.basic_blocks[current].terminator().kind
            else {
                return false;
            };
            let ty::FnDef(id, _) = func.ty(&body.local_decls, self.tcx).kind() else {
                return false;
            };
            match target {
                None => return self.diverging_core_panicking_function(*id),
                Some(next) if self.panic_message_literal(*id) => current = *next,
                Some(_) => return false,
            }
        }
        false
    }

    /// The other entry points of the actual core panicking module, such as the
    /// `assert_failed` that `assert_eq!` and `assert_ne!` call. Identity is the
    /// module that owns the `panic_fmt` language item in the real core crate
    /// plus a never-returning signature; a display path is not consulted.
    fn diverging_core_panicking_function(&self, id: DefId) -> bool {
        let Some(panic_fmt) = self.tcx.lang_items().panic_fmt() else {
            return false;
        };
        !id.is_local()
            && id.krate == panic_fmt.krate
            && matches!(self.tcx.def_kind(id), rustc_hir::def::DefKind::Fn)
            && self.tcx.parent(id) == self.tcx.parent(panic_fmt)
            && self
                .tcx
                .fn_sig(id)
                .skip_binder()
                .output()
                .skip_binder()
                .is_never()
    }

    /// `core::fmt::Arguments::from_str`, the total constructor rustc emits for
    /// a literal `assert!`/`panic!` message. Recognized by the actual core
    /// `format_arguments` language item, never by a display path. Its result
    /// can only feed a panic entry point, which already rejects without
    /// reading its arguments, so lowering skips the call and leaves the
    /// destination uninitialized: any other read of it fails closed.
    fn panic_message_literal(&self, id: DefId) -> bool {
        let language = self.tcx.lang_items();
        let Some(arguments) = language.format_arguments() else {
            return false;
        };
        if id.is_local()
            || arguments.krate != id.krate
            || language
                .panic_fn()
                .is_none_or(|panic| panic.krate != id.krate)
            || !matches!(self.tcx.def_kind(id), rustc_hir::def::DefKind::AssocFn)
            || self.tcx.item_name(id).as_str() != "from_str"
        {
            return false;
        }
        let implementation = self.tcx.parent(id);
        matches!(
            self.tcx.def_kind(implementation),
            rustc_hir::def::DefKind::Impl { of_trait: false }
        ) && self
            .tcx
            .type_of(implementation)
            .skip_binder()
            .ty_adt_def()
            .is_some_and(|adt| adt.did() == arguments)
    }

    fn allowed_external(&self, id: DefId) -> bool {
        !id.is_local() && self.tcx.crate_name(id.krate).as_str() == "chialisp_oxide"
    }

    pub fn new(tcx: TyCtxt<'tcx>) -> Self {
        Self {
            tcx,
            blocks: Cell::new(0),
            expression_work: Cell::new(0),
            active_blocks: Cell::new(0),
            total_functions: RefCell::new(HashMap::new()),
            constants: RefCell::new(Vec::new()),
            owned_plans: RefCell::new(HashMap::new()),
            shift_plans: RefCell::new(HashMap::new()),
            array_plans: RefCell::new(HashMap::new()),
            callable_ids: RefCell::new(HashMap::new()),
            loop_infos: RefCell::new(HashMap::new()),
            loop_table: RefCell::new(loops::LoopTable::default()),
            callable_signature_active: Cell::new(false),
            plain_reference_closed: Cell::new(false),
            zero_closures: RefCell::new(HashMap::new()),
            captured_closures: RefCell::new(HashMap::new()),
            captured_use_plans: RefCell::new(HashMap::new()),
            zero_promoted: RefCell::new(HashMap::new()),
            active_zero_promoted: RefCell::new(Vec::new()),
            explicit_allocator: Cell::new(None),
            hash_candidates: RefCell::new(None),
            hash_primitives: RefCell::new(HashMap::new()),
            apply_candidates: RefCell::new(None),
            apply_primitives: RefCell::new(HashMap::new()),
        }
    }

    fn expression_size(&self, expression: &Expr, span: Span) -> Result<usize, LegacyError> {
        let mut pending = vec![(expression, 0)];
        let mut count = 0;
        while let Some((expression, depth)) = pending.pop() {
            count += 1;
            if count > MAX_EXPRESSION_NODES || depth >= MAX_EXPRESSION_DEPTH {
                return Err(LegacyError::ExpressionExpansion(self.error(
                    span,
                    "expression expansion limit exceeded (8,192 nodes or depth 64)",
                )));
            }
            let mut push = |expr| pending.push((expr, depth + 1));
            match expression {
                Expr::Tuple { items } | Expr::Sha256 { parts: items } => {
                    items.iter().for_each(push)
                }
                Expr::Binary { left, right, .. }
                | Expr::Apply {
                    program: left,
                    environment: right,
                } => {
                    push(left);
                    push(right);
                }
                Expr::OptionalIsSome(chialisp_oxide_ir::OptionalAccess { value })
                | Expr::OptionalValue(chialisp_oxide_ir::OptionalAccess { value })
                | Expr::IntCast(chialisp_oxide_ir::IntegerCast { value, .. })
                | Expr::Not { value }
                | Expr::Field { value, .. }
                | Expr::TreeIsPair { value }
                | Expr::TreeFirst { value }
                | Expr::TreeRest { value }
                | Expr::TreeAtom { value }
                | Expr::TreeAtomValue { value }
                | Expr::AtomIsEmpty { value }
                | Expr::OptionalSome { value } => push(value),
                Expr::TreePair { first, rest } | Expr::Pair { first, rest } => {
                    push(first);
                    push(rest);
                }
                Expr::If {
                    condition,
                    then_value,
                    else_value,
                } => {
                    push(condition);
                    push(then_value);
                    push(else_value);
                }
                Expr::Sequence { first, then_value } => {
                    push(first);
                    push(then_value);
                }
                Expr::Call { arguments, .. } => arguments.iter().for_each(push),
                Expr::CallIndirect { callee, arguments } => {
                    push(callee);
                    arguments.iter().for_each(push);
                }
                Expr::Let { value, body, .. } => {
                    push(value);
                    push(body);
                }
                Expr::PairFirst { value } | Expr::PairRest { value } => push(value),
                Expr::Atom { .. }
                | Expr::Bytes { .. }
                | Expr::Bool { .. }
                | Expr::Int { .. }
                | Expr::Unit
                | Expr::Arg { .. }
                | Expr::Local { .. }
                | Expr::FunctionRef { .. }
                | Expr::Reject { .. } => (),
                Expr::OptionalNone { .. } => (),
            }
        }
        Ok(count)
    }

    fn check_expression(&self, expression: &Expr, span: Span) -> Result<(), LegacyError> {
        let count = self.expression_size(expression, span)?;
        self.expression_work
            .set(self.expression_work.get().saturating_add(count));
        if self.expression_work.get() > MAX_EXPRESSION_WORK {
            return Err(LegacyError::ExpressionWork(self.error(
                span,
                "cumulative expression work limit exceeded (500,000 nodes)",
            )));
        }
        Ok(())
    }

    fn clone_locals(&self, locals: &Environment, span: Span) -> Result<Environment, LegacyError> {
        let mut count = 0;
        for value in locals.iter().flatten() {
            count += self.expression_size(value, span)?;
            self.check_expression(value, span)?;
            if count > MAX_EXPRESSION_NODES * 4 {
                return Err(LegacyError::LocalSubstitution(
                    self.error(span, "local substitution environment limit exceeded"),
                ));
            }
        }
        for value in locals.boxes.values() {
            self.check_expression(value, span)?;
        }
        if !locals.captures.is_empty() {
            self.callable_charge(span, locals.captures.len().saturating_mul(3))?;
            for value in locals.captures.values() {
                self.check_expression(&value.code, span)?;
                self.check_expression(&value.environment, span)?;
            }
        }
        Ok(locals.clone())
    }

    fn error(&self, span: Span, message: impl std::fmt::Display) -> String {
        let source_map = self.tcx.sess.source_map();
        let location = source_map.span_to_diagnostic_string(span);
        // The returned text is also embedded in typed IR as a rejection
        // message, so it keeps the exact span rustc reports. Code expanded
        // from a standard-library macro (`assert!`, `panic!`) has spans inside
        // that library; remember where the author invoked the macro so the
        // final report can show that line. No lowering decision reads it.
        let user = self.user_span(span);
        if user != span {
            crate::help::remember_call_site(&location, &source_map.span_to_diagnostic_string(user));
        }
        format!("{location}: {message}")
    }

    pub(crate) fn user_span(&self, span: Span) -> Span {
        let source_map = self.tcx.sess.source_map();
        let local = |span: Span| {
            source_map.lookup_source_file(span.lo()).cnum == rustc_hir::def_id::LOCAL_CRATE
        };
        if span.is_dummy() || local(span) {
            return span;
        }
        let call = span.source_callsite();
        if !call.is_dummy() && local(call) {
            call
        } else {
            span
        }
    }

    fn legacy_error(&self, span: Span, message: impl std::fmt::Display) -> LegacyError {
        LegacyError::Other(self.error(span, message))
    }

    pub fn ty(&self, ty: Ty<'tcx>, span: Span) -> Result<Type, String> {
        self.lower_type(ty, span, 0).map(|(ty, _)| ty)
    }

    pub fn input_ty(&self, ty: Ty<'tcx>, span: Span) -> Result<Type, String> {
        // The version-8 IR records optional entry capability. The complete
        // ordinary type preflight still excludes unsupported Rust payloads.
        let lowered = self.ty(ty, span)?;
        if matches!(lowered, Type::Callable { .. }) {
            return Err(self.error(
                span,
                "callable values are not supported in the public puzzle ABI",
            ));
        }
        Ok(lowered)
    }

    fn lower_type(&self, ty: Ty<'tcx>, span: Span, depth: usize) -> Result<(Type, usize), String> {
        // Plain shared references are values only at the top of a local,
        // parameter or tuple. Inside arrays, records, wrappers, `Option` and
        // `Cons` the earlier closed profiles keep their exact contracts.
        let previous = self.plain_reference_closed.get();
        if matches!(ty.kind(), ty::Array(..) | ty::Adt(..)) {
            self.plain_reference_closed.set(true);
        }
        let lowered = self.lower_type_open(ty, span, depth);
        self.plain_reference_closed.set(previous);
        lowered
    }

    fn lower_type_open(
        &self,
        ty: Ty<'tcx>,
        span: Span,
        depth: usize,
    ) -> Result<(Type, usize), String> {
        if self.callable_signature_active.get() {
            self.callable_charge(span, 1)?;
        }
        if depth >= 32 {
            return Err(self.error(span, "type expansion limit exceeded (depth 32)"));
        }
        let scalar = match ty.kind() {
            ty::Bool => Type::Bool,
            ty::Int(int) => Type::Int {
                bits: int.bit_width().ok_or_else(|| self.error(span, "isize is target-dependent and unsupported"))? as u16,
                signed: true,
            },
            ty::Uint(int) => Type::Int {
                // `usize` is 64 bits on every pinned host; it is a value inside
                // a puzzle and is refused at the export boundary.
                bits: match int.bit_width() {
                    Some(bits) => bits,
                    None if self.tcx.data_layout.pointer_size().bits() == 64 => 64,
                    None => return Err(self.error(span, "usize is target-dependent and unsupported")),
                } as u16,
                signed: false,
            },
            ty::FnPtr(..) => return self.callable_type(ty, span, depth),
            ty::Tuple(items) if items.is_empty() => Type::Unit,
            ty::Tuple(items) => {
                if items.len() > 256 {
                    return Err(self.error(span, "tuples are limited to 256 fields"));
                }
                let mut fields = Vec::new();
                let mut nodes = 1;
                for item in items.iter() {
                    let (item, count) = self.lower_type(item, span, depth + 1)?;
                    if matches!(item, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in tuple fields")); }
                    nodes += count;
                    if nodes > 4_096 {
                        return Err(self.error(span, "type expansion limit exceeded (4,096 nodes)"));
                    }
                    fields.push(item);
                }
                return Ok((Type::Tuple { items: fields }, nodes));
            }
            ty::Array(element, count) => {
                let len = count.try_to_target_usize(self.tcx)
                    .ok_or_else(|| self.error(span, "array length must be a known constant"))? as usize;
                if len > 256 {
                    return Err(self.error(span, "arrays are limited to 256 elements"));
                }
                if *element == self.tcx.types.u8 {
                    Type::Bytes { len }
                } else {
                    let (element, nodes) = self.lower_type(*element, span, depth + 1)?;
                    if matches!(element, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in arrays")); }
                    if self.callable_signature_active.get() { self.callable_charge(span, nodes.saturating_mul(len.saturating_sub(1)))?; }
                    let nodes = nodes * len + 1;
                    if nodes > 4_096 {
                        return Err(self.error(span, "type expansion limit exceeded (4,096 nodes)"));
                    }
                    return Ok((Type::Tuple { items: vec![element; len] }, nodes));
                }
            }
            ty::Adt(..) => {
                if self.fieldless_enum(ty).is_some() {
                    return Ok((enums::WIRE, 1));
                }
                if let Some(item) = self.range_item(ty) {
                    // A standard integer range is the pair (start, end).
                    let (item, nodes) = self.lower_type(item, span, depth + 1)?;
                    return Ok((
                        Type::Tuple {
                            items: vec![item.clone(), item],
                        },
                        nodes * 2 + 1,
                    ));
                }
                match self.sequence(ty) {
                    Some(ranges::Sequence::Inclusive(item)) => {
                        // (start, end, exhausted).
                        let (item, nodes) = self.lower_type(item, span, depth + 1)?;
                        return Ok((
                            Type::Tuple {
                                items: vec![item.clone(), item, Type::Bool],
                            },
                            nodes * 2 + 2,
                        ));
                    }
                    Some(ranges::Sequence::Array { array, .. }) => {
                        // (array, position).
                        let (array, nodes) = self.lower_type(array, span, depth + 1)?;
                        return Ok((
                            Type::Tuple {
                                items: vec![
                                    array,
                                    Type::Int {
                                        bits: 64,
                                        signed: false,
                                    },
                                ],
                            },
                            nodes + 2,
                        ));
                    }
                    _ => {}
                }
                if let Some(shape) = self.optional_shape(ty, span)? {
                    let (item, nodes) = self.lower_type(shape.item, span, depth + 1)?;
                    if matches!(item, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in Option")); }
                    self.check_cons_components([shape.item, self.tcx.types.unit], span)?;
                    if nodes + 1 > 4_096 { return Err(self.error(span, "type expansion limit exceeded (4,096 nodes)")); }
                    return Ok((Type::Optional { item: Box::new(item) }, nodes + 1));
                }
                if let Some([first, rest]) = self.cons_fields(ty, span)? {
                    let components = [first, rest];
                    let (first, a) = self.lower_type(first, span, depth + 1)?;
                    let (rest, b) = self.lower_type(rest, span, depth + 1)?;
                    if matches!(first, Type::Callable { .. }) || matches!(rest, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in pairs")); }
                    self.check_cons_components(components, span)?;
                    if a + b + 1 > 4_096 { return Err(self.error(span, "type expansion limit exceeded (4,096 nodes)")); }
                    return Ok((Type::Pair { first: Box::new(first), rest: Box::new(rest) }, a + b + 1));
                }
                if let Some(inner) = self.owned_tree_box(ty,span)? { return self.lower_type(inner, span, depth + 1); }
                if self.tree_shape(ty, span)?.is_some() { return Ok((Type::Tree, 1)); }
                if let Some(fields) = self.named_struct_fields(ty, span)? {
                    let mut items = Vec::new();
                    let mut nodes = 1usize;
                    for field in fields {
                        let (item, count) = self.lower_type(field, span, depth + 1)?;
                        if matches!(item, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in records")); }
                        nodes += count;
                        if nodes > 4096 { return Err(self.error(span, "type expansion limit exceeded (4,096 nodes)")); }
                        items.push(item);
                    }
                    return Ok((Type::Tuple { items }, nodes));
                }
                let inner = self.transparent_inner(ty, span)?.ok_or_else(|| self.error(span, format!("unsupported Rust type `{ty}`; expected a transparent newtype")))?;
                let lowered = self.lower_type(inner, span, depth + 1)?;
                if matches!(lowered.0, Type::Callable { .. }) { return Err(self.error(span, "callable values cannot be stored in wrappers")); }
                return Ok(lowered);
            }
            ty::Ref(_, inner, ty::Mutability::Not) if self.shared_tree_or_bytes(ty, span)? => {
                return self.lower_type(*inner, span, depth + 1);
            }
            ty::Slice(element) if *element == self.tcx.types.u8 => Type::Atom,
            _ => return Err(self.error(span, format!("unsupported Rust type `{ty}`; use bool, fixed-width integers, tuples or fixed arrays"))),
        };
        Ok((scalar, 1))
    }

    pub fn function(
        &self,
        id: DefId,
        arguments: Vec<Expr>,
        stack: &mut Vec<DefId>,
    ) -> Result<Expr, LegacyError> {
        let span = self.tcx.def_span(id);
        let body = self.function_body(id)?;
        if stack.contains(&id) {
            return Err(self.error(span, "recursion and call depths beyond 32 are unsupported in compile-time constant/helper inlining").into());
        }
        if stack.len() >= 32 {
            return Err(LegacyError::HelperDepth(self.error(span, "recursion and call depths beyond 32 are unsupported in compile-time constant/helper inlining")));
        }
        stack.push(id);
        let result = self.lower_body(body, arguments, stack);
        stack.pop();
        if result.is_ok() {
            self.remember_function_totality(id, body);
        }
        result
    }

    fn function_body(&self, id: DefId) -> Result<&'tcx Body<'tcx>, String> {
        let span = self.tcx.def_span(id);
        if self.tcx.def_kind(id) == rustc_hir::def::DefKind::Closure {
            if let Some(body) = self.captured_body(id)? {
                return Ok(body);
            }
            return self.closure_body(id);
        }
        if !id.is_local() && !self.allowed_external(id) {
            return Err(self.error(
                span,
                "only local or chialisp_oxide non-generic helper functions are supported",
            ));
        }
        if !self.tcx.is_mir_available(id) {
            return Err(self.error(
                span,
                "MIR is unavailable; rebuild target dependencies through cargo chialisp-oxide",
            ));
        }
        if !self.lifetime_parameters_only(id) {
            return Err(self.error(span, "generic puzzle functions are unsupported"));
        }
        let signature = self.tcx.fn_sig(id).instantiate_identity().skip_binder();
        if matches!(signature.output().kind(), ty::FnPtr(..)) {
            return Err(self.error(span, "functions cannot return callable values"));
        }
        if signature.abi() != rustc_abi::ExternAbi::Rust {
            return Err(self.error(span, "only ordinary Rust function ABI is supported; FFI exports and calls are unsupported"));
        }
        if signature.safety().is_unsafe() {
            return Err(self.error(span, "unsafe functions are unsupported"));
        }
        let body = self.tcx.optimized_mir(id);
        self.owned_plan(body)?;
        Ok(body)
    }

    fn lower_body(
        &self,
        body: &'tcx Body<'tcx>,
        arguments: Vec<Expr>,
        stack: &mut Vec<DefId>,
    ) -> Result<Expr, LegacyError> {
        let span = body.span;
        if body.arg_count > 64 || body.local_decls.len() > 2_048 {
            return Err(self
                .error(span, "function exceeds 64 parameters or 2,048 MIR locals")
                .into());
        }
        if arguments.len() != body.arg_count {
            return Err(self
                .error(span, "internal helper argument count mismatch")
                .into());
        }
        self.ty(body.return_ty(), span)?;
        let mut locals = Environment::new(body.local_decls.len());
        for (local, value) in body.args_iter().zip(arguments) {
            self.check_expression(&value, span)?;
            self.ty(body.local_decls[local].ty, span)?;
            locals[local.index()] = Some(value);
        }
        let patterns = self.empty_atom_patterns(body)?;
        self.block(
            body,
            START_BLOCK,
            locals,
            &mut Vec::new(),
            stack,
            empty_atoms::State::new(&patterns),
        )
    }

    fn block(
        &self,
        body: &'tcx Body<'tcx>,
        block: BasicBlock,
        mut locals: Environment,
        path: &mut Vec<BasicBlock>,
        stack: &mut Vec<DefId>,
        mut patterns: empty_atoms::State<'_, 'tcx>,
    ) -> Result<Expr, LegacyError> {
        let data = &body.basic_blocks[block];
        let span = data.terminator().source_info.span;
        if self.active_blocks.get() >= MAX_EXPRESSION_DEPTH {
            return Err(
                self.legacy_error(span, "active control-flow depth limit exceeded (64 blocks)")
            );
        }
        self.active_blocks.set(self.active_blocks.get() + 1);
        let _depth = BlockDepth(&self.active_blocks);
        self.blocks.set(self.blocks.get() + 1);
        if self.blocks.get() > 10_000 {
            return Err(self.legacy_error(span, "MIR expansion exceeded 10,000 blocks"));
        }
        if path.contains(&block) {
            return Err(self.legacy_error(
                span,
                "loops are unsupported; the puzzle control flow must be acyclic",
            ));
        }
        if self.assertion_failure_block(body, block) {
            return Ok(Expr::Reject {
                message: self.error(span, "Rust panic/assertion rejects the puzzle"),
            });
        }
        path.push(block);
        let mut effects = Vec::new();
        let owned = self.owned_plan(body)?;
        let shift_guard = self.shift_guard(body, block);
        for (statement_index, statement) in data.statements.iter().enumerate() {
            let statement_span = statement.source_info.span;
            if shift_guard
                .as_ref()
                .is_some_and(|plan| plan.skip.contains(&statement_index))
            {
                continue;
            }
            match &statement.kind {
                StatementKind::Assign(assignment) => {
                    let (place, rvalue) = &**assignment;
                    if let Some(action) = owned.actions.get(&Location {
                        block,
                        statement_index,
                    }) {
                        if let owned::Action::Capture { pointer, source } = action {
                            let value = self.place(body, *source, &locals, statement_span)?;
                            self.check_expression(&value, statement_span)?;
                            locals.boxes.insert(*pointer, std::rc::Rc::new(value));
                        }
                        continue;
                    }
                    if let Some(action) = patterns.patterns.action(Location {
                        block,
                        statement_index,
                    }) {
                        if let Some(value) = self.empty_atom_action(
                            body,
                            action,
                            &locals,
                            &mut patterns.values,
                            statement_span,
                        )? {
                            self.check_expression(&value, statement_span)?;
                            self.assign(body, *place, value, &mut locals, statement_span)?;
                        }
                        continue;
                    }
                    let value = self.rvalue(body, rvalue, &locals, statement_span)?;
                    self.check_expression(&value, statement_span)?;
                    if !Self::rvalue_is_total(rvalue) {
                        effects.push(value.clone());
                    }
                    self.assign(body, *place, value, &mut locals, statement_span)?;
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::Nop
                | StatementKind::ConstEvalCounter
                | StatementKind::PlaceMention(_) => {}
                other => {
                    return Err(self.legacy_error(
                        statement_span,
                        format!("unsupported MIR statement: {other:?}"),
                    ));
                }
            }
        }
        let terminator = data.terminator();
        let result = if let Some(target) = owned.targets.get(&block) {
            self.block(body, *target, locals, path, stack, patterns)?
        } else {
            match &terminator.kind {
                TerminatorKind::Return => {
                    self.place(body, Place::from(Local::from_usize(0)), &locals, span)?
                }
                TerminatorKind::Goto { target } => {
                    self.block(body, *target, locals, path, stack, patterns)?
                }
                TerminatorKind::SwitchInt { discr, targets } => {
                    let value = self.operand(body, discr, &locals, span)?;
                    let variant = self.enum_discriminant_local(body, discr);
                    let tree = if variant {
                        None
                    } else {
                        self.boolean_discriminant(body, discr, &locals, span)?
                    };
                    let ty = if tree.is_some() || variant {
                        Type::Int {
                            bits: 8,
                            signed: false,
                        }
                    } else {
                        self.ty(discr.ty(&body.local_decls, self.tcx), span)?
                    };
                    let mut result = self.block(
                        body,
                        targets.otherwise(),
                        self.clone_locals(&locals, span)?,
                        &mut path.clone(),
                        stack,
                        patterns.clone(),
                    )?;
                    for (bits, target) in targets.iter().collect::<Vec<_>>().into_iter().rev() {
                        let condition = if let Some((is_pair, false_tag, true_tag)) = &tree {
                            if bits == *true_tag {
                                is_pair.clone()
                            } else if bits == *false_tag {
                                Expr::Not {
                                    value: Box::new(is_pair.clone()),
                                }
                            } else {
                                Expr::Bool { value: false }
                            }
                        } else {
                            Expr::Binary {
                                kind: BinaryOp::Eq,
                                left: Box::new(value.clone()),
                                right: Box::new(self.scalar(bits, &ty, span)?),
                                ty: ty.clone(),
                            }
                        };
                        result = Expr::If {
                            condition: Box::new(condition),
                            then_value: Box::new(self.block(
                                body,
                                target,
                                self.clone_locals(&locals, span)?,
                                &mut path.clone(),
                                stack,
                                patterns.clone(),
                            )?),
                            else_value: Box::new(result),
                        };
                        self.check_expression(&result, span)?;
                    }
                    result
                }
                TerminatorKind::Assert {
                    cond,
                    expected,
                    target,
                    ..
                } => {
                    let mut condition = if let Some(plan) = &shift_guard {
                        self.shift_guard_condition(body, plan, &locals, span)?
                    } else {
                        self.operand(body, cond, &locals, span)?
                    };
                    if !expected {
                        condition = Expr::Not {
                            value: Box::new(condition),
                        };
                    }
                    Expr::If {
                        condition: Box::new(condition),
                        then_value: Box::new(
                            self.block(body, *target, locals, path, stack, patterns)?,
                        ),
                        else_value: Box::new(Expr::Reject {
                            message: self.error(span, "Rust assertion failed"),
                        }),
                    }
                }
                TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    target,
                    ..
                } => {
                    let fn_ty = func.ty(&body.local_decls, self.tcx);
                    let ty::FnDef(id, generic_args) = fn_ty.kind() else {
                        return Err(
                            self.legacy_error(span, "indirect function calls are unsupported")
                        );
                    };
                    let negated = self.negated_eq_callee(body, fn_ty);
                    let resolved = negated.or_else(|| self.resolved_trait_callee(body, fn_ty));
                    let id = &resolved.unwrap_or(*id);
                    let name = self.tcx.def_path_str(*id);
                    if self.panic_function(*id) {
                        Expr::Reject {
                            message: self.error(span, "Rust panic/assertion rejects the puzzle"),
                        }
                    } else if self.panic_message_literal(*id) {
                        self.block(
                            body,
                            target.ok_or_else(|| {
                                self.legacy_error(span, "panic message construction must return")
                            })?,
                            locals,
                            path,
                            stack,
                            patterns,
                        )?
                    } else if self.hash_primitive(body, func, args, *destination, span)? {
                        // Runtime graph selection handles every source hash. The
                        // acyclic constant path must never duplicate or drop it.
                        return Err(self.legacy_error(span, "native SHA256 calls require strict runtime bindings; compile-time constant hashing is unsupported"));
                    } else if self.apply_primitive(body, func, args, *destination, span)? {
                        return Err(self.legacy_error(span, "native apply calls require strict runtime bindings; compile-time application is unsupported"));
                    } else if self.box_constructor(body, func, args, *destination, span)? {
                        let value = self.operand(body, &args[0].node, &locals, args[0].span)?;
                        self.assign(body, *destination, value, &mut locals, span)?;
                        self.block(
                            body,
                            target
                                .ok_or_else(|| self.legacy_error(span, "Box::new must return"))?,
                            locals,
                            path,
                            stack,
                            patterns,
                        )?
                    } else if let Some(conversion) = self.integer_conversion(body, func, args) {
                        let value = conversion.expression(self.operand(
                            body,
                            &args[0].node,
                            &locals,
                            args[0].span,
                        )?);
                        self.check_expression(&value, span)?;
                        self.assign(body, *destination, value, &mut locals, span)?;
                        self.block(
                            body,
                            target.ok_or_else(|| {
                                self.legacy_error(span, "integer conversion must return")
                            })?,
                            locals,
                            path,
                            stack,
                            patterns,
                        )?
                    } else if let Some(method) = self.integer_method(body, func, args, span)? {
                        let left = self.operand(body, &args[0].node, &locals, args[0].span)?;
                        let right = self.operand(body, &args[1].node, &locals, args[1].span)?;
                        let value = method.expression(left, right);
                        self.check_expression(&value, span)?;
                        self.assign(body, *destination, value, &mut locals, span)?;
                        self.block(
                            body,
                            target.ok_or_else(|| {
                                self.legacy_error(span, "integer helper must return")
                            })?,
                            locals,
                            path,
                            stack,
                            patterns,
                        )?
                    } else if let Some(comparison) =
                        self.byte_comparison(body, func, args, *destination, span)?
                    {
                        let left = self.operand(body, &args[0].node, &locals, args[0].span)?;
                        let right = self.operand(body, &args[1].node, &locals, args[1].span)?;
                        let value = comparison.expression(left, right);
                        self.check_expression(&value, span)?;
                        self.assign(body, *destination, value, &mut locals, span)?;
                        self.block(
                            body,
                            target.ok_or_else(|| {
                                self.legacy_error(span, "byte comparison must return")
                            })?,
                            locals,
                            path,
                            stack,
                            patterns,
                        )?
                    } else {
                        if resolved.is_none()
                            && generic_args
                                .skip_binder()
                                .iter()
                                .any(|argument| argument.as_region().is_none())
                        {
                            return Err(self.legacy_error(
                                span,
                                format!("generic call `{name}` is unsupported"),
                            ));
                        }
                        if !id.is_local() && !self.allowed_external(*id) {
                            return Err(self.legacy_error(
                                span,
                                format!(
                                    "external call `{name}` is unsupported; use local pure helpers"
                                ),
                            ));
                        }
                        if args.len() > 64 {
                            return Err(
                                self.legacy_error(span, "calls are limited to 64 arguments")
                            );
                        }
                        let mut values = Vec::new();
                        let mut nodes = 0;
                        for arg in args {
                            let value = self.operand(body, &arg.node, &locals, arg.span)?;
                            nodes += self.expression_size(&value, arg.span)?;
                            if nodes > MAX_EXPRESSION_NODES * 4 {
                                return Err(self.legacy_error(
                                    span,
                                    "helper argument expansion limit exceeded",
                                ));
                            }
                            values.push(value);
                        }
                        let value = self.function(*id, values, stack)?;
                        let value = if negated.is_some() {
                            Expr::Not {
                                value: Box::new(value),
                            }
                        } else {
                            value
                        };
                        // Totality concerns the validated function's own MIR,
                        // rather than re-evaluating previously computed arguments.
                        if !self.function_is_total(*id) {
                            effects.push(value.clone());
                        }
                        self.assign(body, *destination, value, &mut locals, span)?;
                        let target = target.ok_or_else(|| {
                            self.legacy_error(span, "diverging helper calls are unsupported")
                        })?;
                        self.block(body, target, locals, path, stack, patterns)?
                    }
                }
                TerminatorKind::Unreachable => Expr::Reject {
                    message: self.error(span, "unreachable Rust path"),
                },
                other => {
                    return Err(
                        self.legacy_error(span, format!("unsupported MIR terminator: {other:?}"))
                    );
                }
            }
        };
        path.pop();
        let mut result = result;
        for first in effects.into_iter().rev() {
            result = Expr::Sequence {
                first: Box::new(first),
                then_value: Box::new(result),
            };
            self.check_expression(&result, span)?;
        }
        self.check_expression(&result, span)?;
        Ok(result)
    }

    fn operand(
        &self,
        body: &Body<'tcx>,
        operand: &Operand<'tcx>,
        locals: &Environment,
        span: Span,
    ) -> Result<Expr, String> {
        match operand {
            Operand::Copy(place) | Operand::Move(place) => self.place(body, *place, locals, span),
            Operand::Constant(constant) => {
                let rust_ty = constant.const_.ty();
                if matches!(rust_ty.kind(), ty::FnPtr(..)) {
                    return Err(self.error(span, "constant or static function-pointer values are unsupported; reify a local function item"));
                }
                if let Some(value) = self.static_reference(constant.const_, rust_ty, span)? {
                    return Ok(value);
                }
                let ty = self.ty(rust_ty, span)?;
                if matches!(ty, Type::Optional { .. }) {
                    return self.optional_constant(constant.const_, span);
                }
                if let Some(bytes) = self.byte_string_literal(constant.const_, rust_ty, span)? {
                    return Ok(bytes);
                }
                if matches!(ty, Type::Tree | Type::Atom) || matches!(rust_ty.kind(), ty::Ref(..)) {
                    return self.borrowed_constant(constant.const_, span);
                }
                if matches!(ty, Type::Tuple { .. } | Type::Pair { .. }) {
                    return self.aggregate_constant(constant.const_, rust_ty, span);
                }
                if ty == Type::Unit {
                    return Ok(Expr::Unit);
                }
                if let Type::Bytes { len } = ty {
                    return self.bytes_constant(constant.const_, rust_ty, len, span);
                }
                let bits = constant
                    .const_
                    .try_eval_bits(self.tcx, ty::TypingEnv::fully_monomorphized())
                    .ok_or_else(|| {
                        self.error(
                            span,
                            "only scalar compile-time constants are currently supported",
                        )
                    })?;
                self.scalar(bits, &ty, span)
            }
            _ => Err(self.error(span, "unsupported MIR operand")),
        }
    }

    fn scalar(&self, bits: u128, ty: &Type, span: Span) -> Result<Expr, String> {
        Ok(match ty {
            Type::Bool => Expr::Bool { value: bits != 0 },
            Type::Int {
                bits: width,
                signed,
            } => {
                let value = if *signed {
                    let shift = 128 - *width;
                    (((bits << shift) as i128) >> shift).to_string()
                } else {
                    bits.to_string()
                };
                Expr::Int {
                    value,
                    ty: ty.clone(),
                }
            }
            _ => return Err(self.error(span, "switch/constant value must be scalar")),
        })
    }

    fn place(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        locals: &Environment,
        span: Span,
    ) -> Result<Expr, String> {
        let plan = self.owned_plan(body)?;
        let captured = plan.roots.get(&place.local);
        let closure_projection = self.captured_projection(body, place, locals, span)?;
        let mut value = if let Some((value, _, _)) = &closure_projection {
            value.clone()
        } else if captured.is_some() {
            if place.projection.first() != Some(&ProjectionElem::Deref) {
                return Err(self.error(span, "Box pointer metadata cannot be observed as a value"));
            }
            locals
                .boxes
                .get(&place.local)
                .map(|value| (**value).clone())
                .ok_or_else(|| {
                    self.error(span, "Box dereference precedes its initialized snapshot")
                })?
        } else {
            locals[place.local.index()]
                .clone()
                .ok_or_else(|| self.error(span, "MIR reads an uninitialized local"))?
        };
        let mut current_ty = closure_projection
            .as_ref()
            .map(|(_, ty, _)| *ty)
            .or_else(|| captured.copied())
            .unwrap_or(body.local_decls[place.local].ty);
        let mut variant = None;
        for projection in place.projection.iter().skip(
            closure_projection
                .as_ref()
                .map_or(usize::from(captured.is_some()), |(_, _, skip)| *skip),
        ) {
            match projection {
                ProjectionElem::Downcast(_, index)
                    if self.optional_shape(current_ty, span)?.is_some() =>
                {
                    let shape = self
                        .optional_shape(current_ty, span)?
                        .ok_or_else(|| self.error(span, "missing standard Option metadata"))?;
                    if index != shape.none && index != shape.some {
                        return Err(self.error(span, "invalid standard Option variant projection"));
                    }
                    self.ty(current_ty, span)?;
                    variant = Some(index);
                }
                ProjectionElem::Downcast(_, index)
                    if self.flow_shape(current_ty, span)?.is_some() =>
                {
                    let shape = self
                        .flow_shape(current_ty, span)?
                        .ok_or_else(|| self.error(span, "missing standard ControlFlow metadata"))?;
                    if index != shape.proceed {
                        return Err(self.error(
                            span,
                            "only the Continue payload of a `?` is read; its residual is always None",
                        ));
                    }
                    variant = Some(index);
                }
                ProjectionElem::Deref
                    if matches!(current_ty.kind(), ty::Ref(_, _, ty::Mutability::Not))
                        && self.shared_tree_or_bytes(current_ty, span)? =>
                {
                    let ty::Ref(_, inner, _) = current_ty.kind() else {
                        unreachable!()
                    };
                    current_ty = *inner;
                }
                ProjectionElem::Deref if self.owned_tree_box(current_ty, span)?.is_some() => {
                    current_ty = self.owned_tree_box(current_ty, span)?.unwrap();
                }
                ProjectionElem::Downcast(_, index)
                    if self.tree_shape(current_ty, span)?.is_some() =>
                {
                    variant = Some(index)
                }
                ProjectionElem::Field(index, field_ty) => {
                    if let Some(shape) = self.flow_shape(current_ty, span)? {
                        let selected = variant.take().ok_or_else(|| {
                            self.error(span, "`?` payload requires a validated Continue projection")
                        })?;
                        if selected != shape.proceed
                            || index.index() != 0
                            || self.tcx.erase_and_anonymize_regions(field_ty)
                                != self.tcx.erase_and_anonymize_regions(shape.item)
                        {
                            return Err(self.error(span, "invalid ControlFlow payload field"));
                        }
                        value = Expr::OptionalValue(chialisp_oxide_ir::OptionalAccess {
                            value: Box::new(value),
                        });
                    } else if let Some(shape) = self.optional_shape(current_ty, span)? {
                        if !self.constants.borrow().is_empty() {
                            return Err(self.error(span, "optional inspection in borrowed or promoted constants is unsupported"));
                        }
                        let selected = variant.take().ok_or_else(|| {
                            self.error(
                                span,
                                "optional payload requires a validated Some projection",
                            )
                        })?;
                        if selected != shape.some
                            || index.index() != 0
                            || self.tcx.erase_and_anonymize_regions(field_ty)
                                != self.tcx.erase_and_anonymize_regions(shape.item)
                        {
                            return Err(self.error(span, "invalid standard Option payload field"));
                        }
                        self.ty(current_ty, span)?;
                        value = Expr::OptionalValue(chialisp_oxide_ir::OptionalAccess {
                            value: Box::new(value),
                        });
                    } else if let Some(shape) = self.tree_shape(current_ty, span)? {
                        let selected = variant.take().ok_or_else(|| {
                            self.error(span, "tree fields require a validated variant projection")
                        })?;
                        value = if selected == shape.atom && index.index() == 0 {
                            Expr::TreeAtomValue {
                                value: Box::new(value),
                            }
                        } else if selected == shape.pair && index.index() == 0 {
                            Expr::TreeFirst {
                                value: Box::new(value),
                            }
                        } else if selected == shape.pair && index.index() == 1 {
                            Expr::TreeRest {
                                value: Box::new(value),
                            }
                        } else {
                            return Err(self.error(span, "invalid tree variant field"));
                        };
                    } else if self.cons_fields(current_ty, span)?.is_some() {
                        value = match index.index() {
                            0 => Expr::PairFirst {
                                value: Box::new(value),
                            },
                            1 => Expr::PairRest {
                                value: Box::new(value),
                            },
                            _ => return Err(self.error(span, "wire pairs have exactly two fields")),
                        };
                    } else if self.named_struct_fields(current_ty, span)?.is_none()
                        && self.transparent_inner(current_ty, span)?.is_some()
                    {
                        if index.index() != 0 {
                            return Err(self.error(span, "transparent newtypes have only field 0"));
                        }
                    } else {
                        value = match value {
                            Expr::Tuple { items } => items
                                .get(index.index())
                                .cloned()
                                .ok_or_else(|| self.error(span, "invalid tuple field"))?,
                            other => Expr::Field {
                                value: Box::new(other),
                                index: index.index(),
                            },
                        };
                    }
                    current_ty = field_ty;
                }
                ProjectionElem::Index(index) => {
                    // Only immutable Tcxt arena bodies create cached plans;
                    // projection lookup cannot authorize new metadata.
                    let plans = self.array_plans.borrow();
                    let plan = plans.get(&(body as *const Body<'tcx> as usize));
                    let ty::Array(element, _) = current_ty.kind() else {
                        return Err(self.error(
                            span,
                            "unsupported indexing: static indexing requires an original fixed-array type",
                        ));
                    };
                    if let Some(offset) = plan.and_then(|plan| plan.indices.get(&index)) {
                        value = Expr::Field {
                            value: Box::new(value),
                            index: *offset,
                        };
                    } else if let Some(length) = plan.and_then(|plan| plan.dynamic.get(&index)) {
                        // A runtime position selects among the elements. MIR
                        // has already asserted `position < length`; a position
                        // that names no element still rejects here.
                        let position = locals[index.index()]
                            .clone()
                            .ok_or_else(|| self.error(span, "array index is uninitialized"))?;
                        let position_ty = Type::Int {
                            bits: 64,
                            signed: false,
                        };
                        let mut selected = Expr::Reject {
                            message: self.error(span, "array index is out of bounds"),
                        };
                        for offset in (0..*length as usize).rev() {
                            selected = Expr::If {
                                condition: Box::new(Expr::Binary {
                                    kind: BinaryOp::Eq,
                                    left: Box::new(position.clone()),
                                    right: Box::new(Expr::Int {
                                        value: offset.to_string(),
                                        ty: position_ty.clone(),
                                    }),
                                    ty: position_ty.clone(),
                                }),
                                then_value: Box::new(Expr::Field {
                                    value: Box::new(value.clone()),
                                    index: offset,
                                }),
                                else_value: Box::new(selected),
                            };
                        }
                        value = selected;
                    } else {
                        return Err(self.error(span, "dynamic array indices are unsupported"));
                    }
                    current_ty = *element;
                }
                ProjectionElem::ConstantIndex {
                    offset,
                    from_end: false,
                    ..
                } => {
                    value = match value {
                        Expr::Tuple { items } => items
                            .get(offset as usize)
                            .cloned()
                            .ok_or_else(|| self.error(span, "invalid constant array index"))?,
                        other => Expr::Field {
                            value: Box::new(other),
                            index: offset as usize,
                        },
                    };
                    let ty::Array(element, _) = current_ty.kind() else {
                        return Err(self.error(span, "constant indexing requires a fixed array"));
                    };
                    current_ty = *element;
                }
                _ => {
                    return Err(self.error(
                        span,
                        format!("unsupported place projection: {projection:?}"),
                    ));
                }
            }
        }
        Ok(value)
    }

    fn assign(
        &self,
        body: &Body<'tcx>,
        place: Place<'tcx>,
        value: Expr,
        locals: &mut Environment,
        span: Span,
    ) -> Result<(), String> {
        if place.projection.is_empty() {
            locals[place.local.index()] = Some(value);
            return Ok(());
        }
        let mut current_ty = body.local_decls[place.local].ty;
        let mut fields = Vec::new();
        for projection in place.projection {
            match projection {
                ProjectionElem::Field(index, field_ty) => {
                    if self.named_struct_fields(current_ty, span)?.is_none()
                        && self.transparent_inner(current_ty, span)?.is_some()
                    {
                        if index.index() != 0 {
                            return Err(self.error(span, "transparent newtypes have only field 0"));
                        }
                    } else {
                        fields.push(index.index());
                    }
                    current_ty = field_ty;
                }
                _ => {
                    return Err(
                        self.error(span, "only tuple/newtype-field assignment is supported")
                    );
                }
            }
        }
        let ty = self.ty(body.local_decls[place.local].ty, span)?;
        let base = locals[place.local.index()]
            .take()
            .unwrap_or_else(|| empty_value(&ty));
        let result = self.assign_field(base, &fields, value, span)?;
        self.check_expression(&result, span)?;
        locals[place.local.index()] = Some(result);
        Ok(())
    }

    fn assign_field(
        &self,
        base: Expr,
        fields: &[usize],
        value: Expr,
        span: Span,
    ) -> Result<Expr, String> {
        let Some((&index, remaining)) = fields.split_first() else {
            return Ok(value);
        };
        let Expr::Tuple { mut items } = base else {
            return Err(self.error(
                span,
                "assignment into an input tuple is unsupported; bind a new tuple",
            ));
        };
        let slot = items
            .get_mut(index)
            .ok_or_else(|| self.error(span, "invalid assignment field"))?;
        *slot = self.assign_field(slot.clone(), remaining, value, span)?;
        Ok(Expr::Tuple { items })
    }

    fn rvalue(
        &self,
        body: &Body<'tcx>,
        value: &Rvalue<'tcx>,
        locals: &Environment,
        span: Span,
    ) -> Result<Expr, String> {
        if let Some(value) = self.callable_value(body, value, span)? {
            return Ok(value);
        }
        match value {
            Rvalue::Use(operand, _) => self.operand(body, operand, locals, span),
            Rvalue::Ref(_, rustc_middle::mir::BorrowKind::Shared, place)
                if self.shared_tree_or_bytes(place.ty(&body.local_decls, self.tcx).ty, span)?
                    || (!place
                        .projection
                        .iter()
                        .any(|element| matches!(element, ProjectionElem::Downcast(..)))
                        && self.plain_shared_value(
                            place.ty(&body.local_decls, self.tcx).ty,
                            span,
                        )) =>
            {
                self.place(body, *place, locals, span)
            }
            Rvalue::Discriminant(place) => self.tree_discriminant_value(body, *place, locals, span),
            Rvalue::Cast(rustc_middle::mir::CastKind::IntToInt, operand, target)
                if integer_casts::primitive_integer(operand.ty(&body.local_decls, self.tcx))
                    .is_some()
                    && integer_casts::primitive_integer(*target).is_some() =>
            {
                Ok(self
                    .integer_cast(body, operand, *target, locals, span)?
                    .expect("closed primitive cast"))
            }
            Rvalue::Cast(
                rustc_middle::mir::CastKind::PointerCoercion(
                    rustc_middle::ty::adjustment::PointerCoercion::Unsize,
                    _,
                ),
                operand,
                target,
            ) if matches!(target.kind(), ty::Ref(_, inner, ty::Mutability::Not) if matches!(inner.kind(),ty::Slice(element) if *element==self.tcx.types.u8)) =>
            {
                let source = operand.ty(&body.local_decls, self.tcx);
                let ty::Ref(_, array, ty::Mutability::Not) = source.kind() else {
                    return Err(self.error(
                        span,
                        "byte-array unsizing requires an immutable fixed-array reference",
                    ));
                };
                let ty::Array(element, count) = array.kind() else {
                    return Err(self.error(span, "byte-array unsizing requires &[u8; N]"));
                };
                if *element != self.tcx.types.u8
                    || count.try_to_target_usize(self.tcx).is_none_or(|n| n > 256)
                {
                    return Err(self.error(
                        span,
                        "byte-array unsizing requires u8 elements and at most 256 bytes",
                    ));
                }
                let value = self.operand(body, operand, locals, span)?;
                Ok(match value {
                    // Preserve the existing literal artifacts exactly.
                    Expr::Bytes { hex } => Expr::Atom { hex },
                    // Both tree operations evaluate their single input once;
                    // this is an exact atom conversion, never numeric encoding.
                    other => Expr::TreeAtomValue {
                        value: Box::new(Expr::TreeAtom {
                            value: Box::new(other),
                        }),
                    },
                })
            }
            Rvalue::BinaryOp(op, operands) => {
                let (left, right) = &**operands;
                // A derived `==` on a fieldless enum compares the two
                // discriminant temporaries, which hold variant indices.
                let left_ty = if matches!(op, BinOp::Eq | BinOp::Ne)
                    && self.enum_discriminant_local(body, left)
                    && self.enum_discriminant_local(body, right)
                {
                    enums::WIRE
                } else {
                    self.ty(left.ty(&body.local_decls, self.tcx), span)?
                };
                if left_ty.contains_callable() {
                    return Err(self.error(
                        span,
                        "function-pointer comparisons, addresses and arithmetic are unsupported",
                    ));
                }
                let kind = match op {
                    BinOp::Eq => BinaryOp::Eq,
                    BinOp::Ne => BinaryOp::Ne,
                    BinOp::Lt => BinaryOp::Lt,
                    BinOp::Le => BinaryOp::Le,
                    BinOp::Gt => BinaryOp::Gt,
                    BinOp::Ge => BinaryOp::Ge,
                    BinOp::BitAnd => BinaryOp::Bitand,
                    BinOp::BitOr => BinaryOp::Bitor,
                    BinOp::BitXor => BinaryOp::Bitxor,
                    BinOp::Add | BinOp::AddWithOverflow => BinaryOp::Add,
                    BinOp::Sub | BinOp::SubWithOverflow => BinaryOp::Sub,
                    BinOp::Mul | BinOp::MulWithOverflow => BinaryOp::Mul,
                    BinOp::Div => BinaryOp::Div,
                    BinOp::Rem => BinaryOp::Rem,
                    BinOp::Shl => BinaryOp::Shl,
                    BinOp::Shr => BinaryOp::Shr,
                    _ => return Err(self.error(span, format!("unsupported integer operation `{op:?}`; wrapping operations need distinct verified semantics"))),
                };
                let expression = Expr::Binary {
                    kind,
                    left: Box::new(self.operand(body, left, locals, span)?),
                    right: Box::new(self.operand(body, right, locals, span)?),
                    ty: left_ty,
                };
                // Source arithmetic is compiled with overflow checks. The IR's
                // arithmetic rejects overflow itself, so a successful expression
                // has a false overflow flag. Explicit overflowing_* methods are
                // external calls and rejected, rather than miscompiled as checked.
                if matches!(
                    op,
                    BinOp::AddWithOverflow | BinOp::SubWithOverflow | BinOp::MulWithOverflow
                ) {
                    Ok(Expr::Tuple {
                        items: vec![expression, Expr::Bool { value: false }],
                    })
                } else {
                    Ok(expression)
                }
            }
            Rvalue::UnaryOp(UnOp::Not, operand) => {
                let ty = self.ty(operand.ty(&body.local_decls, self.tcx), span)?;
                let value = self.operand(body, operand, locals, span)?;
                match &ty {
                    Type::Bool => Ok(Expr::Not {
                        value: Box::new(value),
                    }),
                    Type::Int { bits, signed } if matches!(bits, 8 | 16 | 32 | 64 | 128) => {
                        // Rust complements only its fixed-width word. CLVM's
                        // signed integer XOR therefore needs an explicit mask:
                        // -1 for signed words, exactly N one bits for unsigned.
                        let mask = if *signed {
                            "-1".into()
                        } else {
                            (u128::MAX >> (128 - bits)).to_string()
                        };
                        Ok(Expr::Binary {
                            kind: BinaryOp::Bitxor,
                            left: Box::new(value),
                            right: Box::new(Expr::Int {
                                value: mask,
                                ty: ty.clone(),
                            }),
                            ty,
                        })
                    }
                    _ => {
                        Err(self.error(span, "unary ! supports only bool and fixed-width integers"))
                    }
                }
            }
            Rvalue::Aggregate(kind, operands) => {
                let mut items = Vec::new();
                let mut count = 1;
                for operand in operands {
                    let value = self.operand(body, operand, locals, span)?;
                    count += self.expression_size(&value, span)?;
                    if count > MAX_EXPRESSION_NODES {
                        return Err(
                            self.error(span, "aggregate expression expansion limit exceeded")
                        );
                    }
                    items.push(value);
                }
                match &**kind {
                    AggregateKind::Tuple if items.is_empty() => Ok(Expr::Unit),
                    AggregateKind::Tuple => Ok(Expr::Tuple { items }),
                    AggregateKind::Array(element) if *element == self.tcx.types.u8 => {
                        self.byte_array(items, span)
                    }
                    AggregateKind::Array(_) => Ok(Expr::Tuple { items }),
                    AggregateKind::Adt(id, variant, args, _, _) => {
                        let rust_ty = Ty::new_adt(self.tcx, self.tcx.adt_def(*id), args);
                        if self.fieldless_enum(rust_ty).is_some() && items.is_empty() {
                            return self.scalar(variant.as_u32() as u128, &enums::WIRE, span);
                        }
                        if self.range_item(rust_ty).is_some() && items.len() == 2 {
                            return Ok(Expr::Tuple { items });
                        }
                        if let Some(shape) = self.optional_shape(rust_ty, span)? {
                            self.ty(rust_ty, span)?;
                            return if *variant == shape.none && items.is_empty() {
                                Ok(Expr::OptionalNone {
                                    item: self.ty(shape.item, span)?,
                                })
                            } else if *variant == shape.some {
                                let [value]: [Expr; 1] = items.try_into().map_err(|_| {
                                    self.error(
                                        span,
                                        "optional Some construction requires one payload",
                                    )
                                })?;
                                Ok(Expr::OptionalSome {
                                    value: Box::new(value),
                                })
                            } else {
                                Err(self.error(span, "invalid optional constructor"))
                            };
                        }
                        if self.cons_fields(rust_ty, span)?.is_some() {
                            self.ty(rust_ty, span)?;
                            let [first, rest]: [Expr; 2] = items.try_into().map_err(|_| {
                                self.error(span, "wire pair construction requires two fields")
                            })?;
                            return Ok(Expr::Pair {
                                first: Box::new(first),
                                rest: Box::new(rest),
                            });
                        }
                        if let Some(shape) = self.tree_shape(rust_ty, span)? {
                            return if *variant == shape.atom {
                                let [value]: [Expr; 1] = items.try_into().map_err(|_| {
                                    self.error(span, "tree atom requires one field")
                                })?;
                                Ok(Expr::TreeAtom {
                                    value: Box::new(value),
                                })
                            } else {
                                let [first, rest]: [Expr; 2] = items.try_into().map_err(|_| {
                                    self.error(span, "tree pair requires two fields")
                                })?;
                                Ok(Expr::TreePair {
                                    first: Box::new(first),
                                    rest: Box::new(rest),
                                })
                            };
                        }
                        if let Some(fields) = self.named_struct_fields(rust_ty, span)? {
                            self.ty(rust_ty, span)?;
                            if variant.index() != 0 || items.len() != fields.len() {
                                return Err(
                                    self.error(span, "invalid named struct aggregate fields")
                                );
                            }
                            return Ok(Expr::Tuple { items });
                        }
                        self.transparent_inner(rust_ty, span)?.ok_or_else(|| {
                            self.error(span, "expected a transparent newtype aggregate")
                        })?;
                        self.ty(rust_ty, span)?;
                        let [value] = items.try_into().map_err(|_| {
                            self.error(
                                span,
                                "transparent newtype aggregate requires exactly one field",
                            )
                        })?;
                        Ok(value)
                    }
                    _ => Err(self.error(span, "unsupported aggregate; general enums and closures remain outside the supported subset")),
                }
            }
            Rvalue::Repeat(operand, count) => {
                let len = count
                    .try_to_target_usize(self.tcx)
                    .ok_or_else(|| self.error(span, "array repeat length is not constant"))?
                    as usize;
                if len > 256 {
                    return Err(self.error(span, "arrays are limited to 256 elements"));
                }
                let value = self.operand(body, operand, locals, span)?;
                if self.expression_size(&value, span)?.saturating_mul(len) > MAX_EXPRESSION_NODES {
                    return Err(self.error(span, "repeated expression expansion limit exceeded"));
                }
                if operand.ty(&body.local_decls, self.tcx) == self.tcx.types.u8 {
                    self.byte_array(vec![value; len], span)
                } else {
                    Ok(Expr::Tuple {
                        items: vec![value; len],
                    })
                }
            }
            _ => Err(self.error(span, format!("unsupported MIR value: {value:?}"))),
        }
    }

    fn byte_array(&self, values: Vec<Expr>, span: Span) -> Result<Expr, String> {
        let mut hex = String::new();
        for value in values {
            let Expr::Int { value, .. } = value else {
                return Err(self.error(
                    span,
                    "constructing byte arrays requires constant byte elements",
                ));
            };
            let byte: u8 = value
                .parse()
                .map_err(|_| self.error(span, "invalid constant byte"))?;
            hex.push_str(&format!("{byte:02x}"));
        }
        Ok(Expr::Bytes { hex })
    }
}

fn empty_value(ty: &Type) -> Expr {
    match ty {
        Type::Tuple { items } => Expr::Tuple {
            items: items.iter().map(empty_value).collect(),
        },
        Type::Unit => Expr::Unit,
        _ => Expr::Reject {
            message: "uninitialized MIR field".into(),
        },
    }
}
