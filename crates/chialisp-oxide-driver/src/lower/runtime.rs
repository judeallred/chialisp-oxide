//! Closed runtime functions, selected for required graphs or a typed legacy inlining fallback.
//!
//! This does not change compile-time constant lowering: borrowed/promoted MIR
//! still uses the legacy acyclic substitution path and cannot capture a Local.
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use chialisp_oxide_ir::{BinaryOp, Expr, Function, Parameter, Type};
use rustc_hir::def_id::DefId;
use rustc_middle::{
    mir::{
        BasicBlock, Body, Local, Location, Place, Rvalue, START_BLOCK, StatementKind,
        TerminatorKind,
    },
    ty,
};
use rustc_span::Span;

use super::{BlockDepth, Lowerer, MAX_EXPRESSION_DEPTH, empty_atoms};

const MAX_DISCOVERED_FUNCTIONS: usize = 256;
pub(super) const MAX_RUNTIME_FUNCTIONS: usize = 64;
const MAX_RUNTIME_BINDINGS: usize = 2_048;

struct Runtime<'a> {
    ids: &'a HashMap<DefId, usize>,
    next_local: Cell<usize>,
    /// The loop header this function body starts at, if it is a loop function.
    loop_entry: Option<BasicBlock>,
}

struct Binding {
    local_id: usize,
    ty: Type,
    value: Expr,
}

impl<'tcx> Lowerer<'tcx> {
    /// Discover actual DefIds and their finite source graph. Successful legacy
    /// exports keep their exact artifacts; a typed limit may request a table.
    pub fn runtime_functions(
        &self,
        entry: DefId,
        acyclic_fallback: bool,
    ) -> Result<Vec<Function>, String> {
        let mut functions = vec![entry];
        let mut ids = HashMap::from([(entry, 0)]);
        let mut edges: Vec<Vec<usize>> = vec![vec![]];
        let mut graph_blocks = 0usize;
        let mut current = 0;
        let mut has_native_hash = false;
        let mut has_pairs = false;
        let mut has_optional = false;
        let mut has_integer_cast = false;
        let mut has_named_struct = false;
        let mut has_array_bindings = false;
        let mut has_array_initializers = false;
        let mut has_callable = false;
        let mut callable_targets = Vec::<(DefId, Type, usize)>::new();
        let mut indirect_calls = Vec::<(usize, Type, usize, Span)>::new();
        let mut pair_local_work = 0usize;
        while current < functions.len() {
            let body = self.function_body(functions[current])?;
            self.runtime_signature(body)?;
            let captured = self.captured_references(body)?;
            let reified = self.callable_references(functions[current], body)?;
            for (definition, signature, size) in captured.into_iter().chain(reified) {
                has_callable = true;
                let callee = if let Some(index) = ids.get(&definition) {
                    *index
                } else {
                    if functions.len() >= MAX_DISCOVERED_FUNCTIONS {
                        return Err(
                            self.error(body.span, "callable discovery exceeded 256 functions")
                        );
                    }
                    let index = functions.len();
                    functions.push(definition);
                    ids.insert(definition, index);
                    edges.push(vec![]);
                    index
                };
                edges[current].push(callee);
                self.callable_charge(body.span, callable_targets.len())?;
                if let Some((_, previous, previous_size)) =
                    callable_targets.iter().find(|(id, _, _)| *id == definition)
                {
                    self.callable_charge(body.span, size.saturating_add(*previous_size))?;
                    if *previous != signature {
                        return Err(self.error(
                            body.span,
                            "one local function was reified with different callable signatures",
                        ));
                    }
                } else {
                    callable_targets.push((definition, signature, size));
                }
            }
            let array_plan = self.array_plan(body)?;
            has_array_bindings |= !array_plan.indices.is_empty();
            has_array_initializers |= array_plan.has_initializers;
            for declaration in &body.local_decls {
                pair_local_work += 1;
                if pair_local_work > 500_000 {
                    return Err(self.error(body.span, "pair local discovery work limit exceeded"));
                }
                has_pairs |= self.contains_cons(declaration.ty, body.span)?;
                has_optional |= self.contains_optional(declaration.ty, body.span)?;
                has_named_struct |= self.contains_named_struct(declaration.ty, body.span)?;
            }
            let mut pending = vec![START_BLOCK];
            let mut visited = HashSet::new();
            while let Some(block) = pending.pop() {
                if !visited.insert(block) {
                    continue;
                }
                graph_blocks += 1;
                if graph_blocks > 10_000 {
                    return Err(
                        self.error(body.span, "call-graph discovery exceeded 10,000 MIR blocks")
                    );
                }
                // Select strict bindings before legacy substitution for actual
                // primitive casts. Existing closed signed-shift guard metadata
                // retains its historical handling and does not add capability.
                let cast_scan_work = self
                    .expression_work
                    .get()
                    .saturating_add(body.basic_blocks[block].statements.len());
                if cast_scan_work > 500_000 {
                    return Err(self.error(body.span, "cast graph discovery work budget exceeded"));
                }
                self.expression_work.set(cast_scan_work);
                let shift_guard = self.shift_guard(body, block);
                for (index, statement) in body.basic_blocks[block].statements.iter().enumerate() {
                    if shift_guard
                        .as_ref()
                        .is_some_and(|p| p.skip.contains(&index))
                    {
                        continue;
                    }
                    if let StatementKind::Assign(assignment) = &statement.kind
                        && let (
                            _,
                            Rvalue::Cast(rustc_middle::mir::CastKind::IntToInt, operand, target),
                        ) = &**assignment
                    {
                        has_integer_cast |= super::integer_casts::primitive_integer(
                            operand.ty(&body.local_decls, self.tcx),
                        )
                        .is_some()
                            && super::integer_casts::primitive_integer(*target).is_some();
                    }
                }
                let terminator = body.basic_blocks[block].terminator();
                let span = terminator.source_info.span;
                if let Some(target) = self.owned_plan(body)?.targets.get(&block) {
                    pending.push(*target);
                    continue;
                }
                match &terminator.kind {
                    TerminatorKind::Return | TerminatorKind::Unreachable => {}
                    TerminatorKind::Goto { target } | TerminatorKind::Assert { target, .. } => {
                        pending.push(*target)
                    }
                    TerminatorKind::SwitchInt { targets, .. } => {
                        pending.push(targets.otherwise());
                        pending.extend(targets.iter().map(|(_, block)| block));
                    }
                    TerminatorKind::Drop { place, target, .. }
                        if self.array_iterator_drop(body, place) =>
                    {
                        pending.push(*target)
                    }
                    TerminatorKind::Call {
                        func,
                        args,
                        destination,
                        target,
                        ..
                    } => {
                        let function_ty = func.ty(&body.local_decls, self.tcx);
                        if matches!(function_ty.kind(), ty::FnPtr(..)) {
                            has_callable = true;
                            let (signature, size) = self.callable_type(function_ty, span, 0)?;
                            if indirect_calls.len() >= 10_000 {
                                return Err(
                                    self.error(span, "callable call-site discovery limit exceeded")
                                );
                            }
                            indirect_calls.push((current, signature, size, span));
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "indirect calls must return a supported value")
                            })?);
                            continue;
                        }
                        let ty::FnDef(id, generic_args) = function_ty.kind() else {
                            return Err(self.error(span, "indirect function calls are unsupported"));
                        };
                        if let Some(definition) =
                            self.captured_call(body, func, args, *destination, span)?
                        {
                            has_callable = true;
                            let callee = *ids.get(&definition).ok_or_else(|| {
                                self.error(
                                    span,
                                    "captured helper is absent from its validated function graph",
                                )
                            })?;
                            edges[current].push(callee);
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "captured Fn calls must return")
                            })?);
                            continue;
                        }
                        if self.range_call(body, func, args, span)?.is_some() {
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "range iterator calls must return")
                            })?);
                            continue;
                        }
                        let resolved = self
                            .negated_eq_callee(body, function_ty)
                            .or_else(|| self.resolved_trait_callee(body, function_ty));
                        let id = &resolved.unwrap_or(*id);
                        let name = self.tcx.def_path_str(*id);
                        if self.panic_function(*id) {
                            continue;
                        }
                        if self.panic_message_literal(*id) {
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "panic message construction must return")
                            })?);
                            continue;
                        }
                        if self.option_method(body, func, args, span)?.is_some() {
                            pending.push(
                                target.ok_or_else(|| {
                                    self.error(span, "Option methods must return")
                                })?,
                            );
                            continue;
                        }
                        if self.closure_call(body, func, args, span)?.is_some() {
                            pending
                                .push(target.ok_or_else(|| {
                                    self.error(span, "closure calls must return")
                                })?);
                            continue;
                        }
                        if self
                            .try_call(body, func, args, *destination, span)?
                            .is_some()
                        {
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "the `?` operator's calls must return")
                            })?);
                            continue;
                        }
                        if self.optional_method(*id) {
                            return Err(self.error(span, "optional lists do not yet support Option methods; use output construction and opaque helper passing"));
                        }
                        if self.hash_primitive(body, func, args, *destination, span)? {
                            has_native_hash = true;
                            pending
                                .push(target.ok_or_else(|| {
                                    self.error(span, "native SHA256 must return")
                                })?);
                            continue;
                        }
                        if self.apply_primitive(body, func, args, *destination, span)? {
                            // Dynamic application needs the same strict runtime
                            // bindings as hashing; reuse the runtime selector.
                            has_native_hash = true;
                            pending.push(
                                target
                                    .ok_or_else(|| self.error(span, "native apply must return"))?,
                            );
                            continue;
                        }
                        if self.box_constructor(body, func, args, *destination, span)? {
                            pending.push(
                                target.ok_or_else(|| self.error(span, "Box::new must return"))?,
                            );
                            continue;
                        }
                        if let Some(conversion) = self.integer_conversion(body, func, args) {
                            has_integer_cast |= conversion.is_integer_cast();
                            pending.push(target.ok_or_else(|| {
                                self.error(span, "integer conversion must return")
                            })?);
                            continue;
                        }
                        if self.integer_method(body, func, args, span)?.is_some() {
                            pending.push(
                                target.ok_or_else(|| {
                                    self.error(span, "integer helper must return")
                                })?,
                            );
                            continue;
                        }
                        if self
                            .byte_comparison(body, func, args, *destination, span)?
                            .is_some()
                        {
                            pending.push(
                                target.ok_or_else(|| {
                                    self.error(span, "byte comparison must return")
                                })?,
                            );
                            continue;
                        }
                        if resolved.is_none()
                            && generic_args
                                .skip_binder()
                                .iter()
                                .any(|arg| arg.as_region().is_none())
                        {
                            return Err(
                                self.error(span, format!("generic call `{name}` is unsupported"))
                            );
                        }
                        if !id.is_local() && !self.allowed_external(*id) {
                            return Err(self.error(
                                span,
                                format!(
                                    "external call `{name}` is unsupported; use local pure helpers"
                                ),
                            ));
                        }
                        if args.len() > 64 {
                            return Err(self.error(span, "calls are limited to 64 arguments"));
                        }
                        let callee = if let Some(index) = ids.get(id) {
                            *index
                        } else {
                            if functions.len() >= MAX_DISCOVERED_FUNCTIONS {
                                return Err(
                                    self.error(span, "call-graph discovery exceeded 256 functions")
                                );
                            }
                            let index = functions.len();
                            functions.push(*id);
                            ids.insert(*id, index);
                            edges.push(vec![]);
                            index
                        };
                        edges[current].push(callee);
                        pending.push(target.ok_or_else(|| {
                            self.error(span, "diverging helper calls are unsupported")
                        })?);
                    }
                    other => {
                        if let Some(target) = self.owned_plan(body)?.targets.get(&block) {
                            pending.push(*target);
                            continue;
                        }
                        return Err(
                            self.error(span, format!("unsupported MIR terminator: {other:?}"))
                        );
                    }
                }
            }
            current += 1;
        }
        for (caller, signature, size, span) in indirect_calls {
            let mut matched = false;
            for (definition, target_signature, target_size) in &callable_targets {
                self.callable_charge(span, size.saturating_add(*target_size).saturating_add(1))?;
                if *target_signature == signature {
                    matched = true;
                    edges[caller].push(ids[definition]);
                }
            }
            if !matched {
                return Err(self.error(
                    span,
                    "indirect call has no reified local target of its exact signature",
                ));
            }
        }
        if has_callable {
            // This intentionally checks every local owner in the selected
            // profile, including source bindings optimized out of MIR. It does
            // not map diagnostic names/spans onto lowered MIR locals.
            for definition in &functions {
                if definition.is_local() {
                    self.immutable_callable_owner(*definition, self.tcx.def_span(*definition))?;
                }
            }
        }
        // Kahn's algorithm detects self/mutual cycles without recursively
        // traversing the source graph on the host stack.
        let mut incoming = vec![0usize; functions.len()];
        for children in &edges {
            for child in children {
                incoming[*child] += 1;
            }
        }
        let mut ready = incoming
            .iter()
            .enumerate()
            .filter_map(|(id, count)| (*count == 0).then_some(id))
            .collect::<Vec<_>>();
        let mut removed = 0;
        while let Some(id) = ready.pop() {
            removed += 1;
            for child in &edges[id] {
                incoming[*child] -= 1;
                if incoming[*child] == 0 {
                    ready.push(*child);
                }
            }
        }
        if removed == functions.len()
            && (!acyclic_fallback || functions.len() == 1)
            && has_array_initializers
            && !has_array_bindings
            && !has_native_hash
            && !has_pairs
            && !has_optional
            && !has_integer_cast
            && !has_named_struct
            && !has_callable
        {
            for definition in &functions {
                let body = self.function_body(*definition)?;
                let origins = self.array_total_origins(body)?;
                has_array_bindings |= self.array_plan(body)?.computed_initializers(&origins);
                // Initializers can flow into argument-only repeats in callees.
                for data in body.basic_blocks.iter() {
                    if let TerminatorKind::Call { args, .. } = &data.terminator().kind {
                        let work = self.expression_work.get().saturating_add(args.len());
                        if work > 500_000 {
                            return Err(
                                self.error(body.span, "array call-source work limit exceeded")
                            );
                        }
                        self.expression_work.set(work);
                        has_array_bindings |= args.iter().any(|argument| {
                            super::arrays::computed_operand(&argument.node, &origins)
                        });
                    }
                }
            }
        }
        // A `while` or `loop` anywhere in the graph needs runtime functions.
        let mut has_loop = false;
        for definition in &functions {
            has_loop |= !self
                .loop_info(self.function_body(*definition)?)?
                .headers
                .is_empty();
        }
        if removed == functions.len()
            && !has_native_hash
            && !has_pairs
            && !has_optional
            && !has_integer_cast
            && !has_named_struct
            && !has_array_bindings
            && !has_callable
            && !has_loop
            && (!acyclic_fallback || functions.len() == 1)
        {
            return Ok(vec![]);
        }
        if functions.len() > MAX_RUNTIME_FUNCTIONS {
            return Err(self.error(
                self.tcx.def_span(entry),
                "runtime call graphs are limited to 64 functions",
            ));
        }
        let mut lowered = Vec::new();
        {
            let mut table = self.loop_table.borrow_mut();
            *table = super::loops::LoopTable::default();
            table.base = functions.len();
        }
        if has_callable {
            self.callable_charge(self.tcx.def_span(entry), ids.len())?;
            self.callable_ids.replace(ids.clone());
        }
        for (id, definition) in functions.into_iter().enumerate() {
            let body = self.function_body(definition)?;
            let (parameters, result) = self.runtime_signature(body)?;
            let mut locals = super::Environment::new(body.local_decls.len());
            for (index, local) in self.runtime_user_args(body).enumerate() {
                locals[local.index()] = Some(Expr::Arg { index });
            }
            let runtime = Runtime {
                ids: &ids,
                next_local: Cell::new(0),
                loop_entry: None,
            };
            let patterns = self.empty_atom_patterns(body)?;
            let expression = self.runtime_block(
                body,
                START_BLOCK,
                locals,
                &mut vec![],
                &runtime,
                empty_atoms::State::new(&patterns),
            )?;
            let name = self.tcx.def_path_str(definition);
            lowered.push(Function {
                id,
                name: if definition.is_local() {
                    format!("{}::{name}", self.tcx.crate_name(definition.krate))
                } else {
                    name
                },
                parameters,
                result,
                body: expression,
            });
        }
        self.lower_loop_functions(&ids, &mut lowered)?;
        if lowered.len() > MAX_RUNTIME_FUNCTIONS {
            return Err(self.error(
                self.tcx.def_span(entry),
                "runtime call graphs are limited to 64 functions",
            ));
        }
        Ok(lowered)
    }

    /// The body of the loop function for `header`: the rest of the enclosing
    /// function from that block, with the live locals as parameters.
    pub(super) fn loop_body(
        &self,
        body: &'tcx Body<'tcx>,
        header: BasicBlock,
        live: &[Local],
        ids: &HashMap<DefId, usize>,
    ) -> Result<Expr, String> {
        let mut locals = super::Environment::new(body.local_decls.len());
        for (index, local) in live.iter().enumerate() {
            locals[local.index()] = Some(Expr::Arg { index });
        }
        let runtime = Runtime {
            ids,
            next_local: Cell::new(0),
            loop_entry: Some(header),
        };
        let patterns = self.empty_atom_patterns(body)?;
        self.runtime_block(
            body,
            header,
            locals,
            &mut vec![],
            &runtime,
            empty_atoms::State::new(&patterns),
        )
    }

    fn runtime_signature(&self, body: &Body<'tcx>) -> Result<(Vec<Parameter>, Type), String> {
        if let Some(signature) = self.closure_signature(body)? {
            return Ok(signature);
        }
        if body.arg_count > 64 || body.local_decls.len() > 2_048 {
            return Err(self.error(
                body.span,
                "function exceeds 64 parameters or 2,048 MIR locals",
            ));
        }
        let parameters = body
            .args_iter()
            .enumerate()
            .map(|(index, local)| {
                Ok(Parameter {
                    name: format!("arg{index}"),
                    ty: self.ty(body.local_decls[local].ty, body.span)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let result = self.ty(body.return_ty(), body.span)?;
        if matches!(result, Type::Callable { .. }) {
            return Err(self.error(body.span, "functions cannot return callable values"));
        }
        Ok((parameters, result))
    }

    fn runtime_bind(
        &self,
        body: &Body<'tcx>,
        assignment: (Place<'tcx>, Type, Expr),
        locals: &mut super::Environment,
        bindings: &mut Vec<Binding>,
        runtime: &Runtime<'_>,
        span: Span,
    ) -> Result<(), String> {
        let (place, ty, value) = assignment;
        let value = self.runtime_value(value, ty, bindings, runtime, span)?;
        let value = if place.projection.is_empty() {
            value
        } else {
            let rust_ty = body.local_decls[place.local].ty;
            let base = locals[place.local.index()].clone().ok_or_else(|| {
                self.error(span, "named struct update requires an initialized value")
            })?;
            let updated = self.update_named_struct(rust_ty, base, place.projection, value, span)?;
            self.runtime_value(updated, self.ty(rust_ty, span)?, bindings, runtime, span)?
        };
        locals[place.local.index()] = Some(value);
        Ok(())
    }

    fn runtime_value(
        &self,
        value: Expr,
        ty: Type,
        bindings: &mut Vec<Binding>,
        runtime: &Runtime<'_>,
        span: Span,
    ) -> Result<Expr, String> {
        self.check_expression(&value, span)?;
        // These are already evaluated values or total literals. Their defining
        // call/arithmetic Let remains in scope, including when the alias is
        // discarded. Never infer totality for a runtime call or projection.
        if matches!(
            value,
            Expr::Arg { .. }
                | Expr::Local { .. }
                | Expr::Unit
                | Expr::Bool { .. }
                | Expr::Int { .. }
                | Expr::Bytes { .. }
                | Expr::Atom { .. }
        ) {
            return Ok(value);
        }
        let id = runtime.next_local.get();
        if id >= MAX_RUNTIME_BINDINGS {
            return Err(self.error(span, "runtime function exceeds 2,048 lexical bindings"));
        }
        runtime.next_local.set(id + 1);
        bindings.push(Binding {
            local_id: id,
            ty,
            value,
        });
        Ok(Expr::Local { local_id: id })
    }

    fn runtime_block(
        &self,
        body: &'tcx Body<'tcx>,
        block: BasicBlock,
        mut locals: super::Environment,
        path: &mut Vec<BasicBlock>,
        runtime: &Runtime<'_>,
        mut patterns: empty_atoms::State<'_, 'tcx>,
    ) -> Result<Expr, String> {
        let data = &body.basic_blocks[block];
        let span = data.terminator().source_info.span;
        if self.active_blocks.get() >= MAX_EXPRESSION_DEPTH {
            return Err(self.error(span, "active control-flow depth limit exceeded (64 blocks)"));
        }
        self.active_blocks.set(self.active_blocks.get() + 1);
        let _depth = BlockDepth(&self.active_blocks);
        self.blocks.set(self.blocks.get() + 1);
        if self.blocks.get() > 10_000 {
            return Err(self.error(span, "MIR expansion exceeded 10,000 blocks"));
        }
        // Arriving at a loop header calls that loop's function with the live
        // locals, except when this body is that function starting at it.
        if self.loop_info(body)?.headers.contains(&block)
            && !(runtime.loop_entry == Some(block) && path.is_empty())
        {
            return self.loop_call(body, block, &locals, span);
        }
        if path.contains(&block) {
            return Err(self.error(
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
        let mut bindings = vec![];
        let array_plan = self.array_plan(body)?;
        let owned = self.owned_plan(body)?;
        let shift_guard = self.shift_guard(body, block);
        for (statement_index, statement) in data.statements.iter().enumerate() {
            let statement_span = statement.source_info.span;
            if array_plan.skip.contains(&Location {
                block,
                statement_index,
            }) {
                continue;
            }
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
                        if let super::owned::Action::Capture { pointer, source } = action {
                            let value = self.place(body, *source, &locals, statement_span)?;
                            let value = self.runtime_value(
                                value,
                                Type::Tree,
                                &mut bindings,
                                runtime,
                                statement_span,
                            )?;
                            locals.boxes.insert(*pointer, std::rc::Rc::new(value));
                        }
                        continue;
                    }
                    if let Some(action) = patterns.patterns.action(Location {
                        block,
                        statement_index,
                    }) {
                        if let empty_atoms::Action::Capture {
                            destination,
                            source,
                        } = action
                        {
                            let value = self.place(body, source, &locals, statement_span)?;
                            let value = self.runtime_value(
                                value,
                                Type::Atom,
                                &mut bindings,
                                runtime,
                                statement_span,
                            )?;
                            patterns.values.insert(destination, std::rc::Rc::new(value));
                        } else if let Some(value) = self.empty_atom_action(
                            body,
                            action,
                            &locals,
                            &mut patterns.values,
                            statement_span,
                        )? {
                            self.runtime_bind(
                                body,
                                (*place, Type::Bool, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                statement_span,
                            )?;
                        }
                        continue;
                    }
                    if let Some(action) =
                        self.captured_assignment(body, *place, rvalue, statement_span)?
                    {
                        use super::captured_closures::{Assignment, Value};
                        self.callable_charge(statement_span, 3)?;
                        let value=match action {
                            Assignment::Construct(definition)=>{
                                let plan=self.captured_plan(definition).expect("validated capture plan");
                                let Rvalue::Aggregate(_,operands)=rvalue else{unreachable!()};
                                self.callable_charge(statement_span,plan.size+operands.len())?;
                                let mut items=Vec::new();
                                let Type::Tuple{items:types}=&plan.environment else{unreachable!()};
                                for (operand,ty) in operands.iter().zip(types) {
                                    self.charge_captured_operand(body,operand,&locals,statement_span)?;
                                    let value=self.operand(body,operand,&locals,statement_span)?;
                                    self.callable_charge(statement_span,plan.size)?;
                                    items.push(self.runtime_value(value,ty.clone(),&mut bindings,runtime,statement_span)?);
                                }
                                let environment=self.runtime_value(Expr::Tuple{items},plan.environment.clone(),&mut bindings,runtime,statement_span)?;
                                let function_id=*runtime.ids.get(&definition).ok_or_else(||self.error(statement_span,"capture code is absent from validated function graph"))?;
                                let code=self.runtime_value(Expr::FunctionRef{function_id},plan.logical.clone(),&mut bindings,runtime,statement_span)?;
                                std::rc::Rc::new(Value{definition,environment,code})
                            }
                            Assignment::Copy(source)|Assignment::Reference(source)=>{
                                std::rc::Rc::clone(locals.captures.get(&source).ok_or_else(||self.error(statement_span,"capture copy/reference precedes initialized paired code/environment"))?)
                            }
                        };
                        locals.captures.insert(place.local, value);
                        continue;
                    }
                    if self.metadata_closure_assignment(body, *place, rvalue, statement_span)? {
                        continue;
                    }
                    // The `&mut range` temporary of a `for` loop feeds only
                    // `Iterator::next`, which reads the range local itself.
                    if self.range_iterator_borrow(body, rvalue) {
                        continue;
                    }
                    // `&option` for `is_some`/`is_none` is resolved at the call.
                    if self.option_method_borrow(body, rvalue, statement_span)? {
                        continue;
                    }
                    // The message of `Option::expect` is never evaluated.
                    if self.expect_message(body, *place, rvalue, statement_span)? {
                        continue;
                    }
                    // `&closure` for a recognized direct call is never materialized.
                    if self.closure_receiver_borrow(body, *place, rvalue) {
                        continue;
                    }
                    // The residual of `?` can only be None and is never read.
                    if self.residual_copy(body, *place, rvalue, statement_span)? {
                        continue;
                    }
                    if !place.projection.is_empty()
                        && self
                            .named_struct_fields(body.local_decls[place.local].ty, statement_span)?
                            .is_none()
                    {
                        return Err(self.error(statement_span, "projected assignment is unsupported in runtime functions; construct and assign a complete tuple/newtype"));
                    }
                    let ty = if matches!(rvalue, Rvalue::Discriminant(_))
                        || (place.projection.is_empty()
                            && self.enum_discriminant_local(
                                body,
                                &rustc_middle::mir::Operand::Copy(*place),
                            )) {
                        Type::Int {
                            bits: 8,
                            signed: false,
                        }
                    } else {
                        self.ty(place.ty(&body.local_decls, self.tcx).ty, statement_span)?
                    };
                    let value = self.rvalue(body, rvalue, &locals, statement_span)?;
                    self.runtime_bind(
                        body,
                        (*place, ty, value),
                        &mut locals,
                        &mut bindings,
                        runtime,
                        statement_span,
                    )?;
                }
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::Nop
                | StatementKind::ConstEvalCounter
                | StatementKind::PlaceMention(_) => {}
                other => {
                    return Err(self.error(
                        statement_span,
                        format!("unsupported MIR statement: {other:?}"),
                    ));
                }
            }
        }
        let result = if let Some(target) = array_plan.targets.get(&block) {
            self.runtime_block(body, *target, locals, path, runtime, patterns)?
        } else if let Some(target) = owned.targets.get(&block) {
            self.runtime_block(body, *target, locals, path, runtime, patterns)?
        } else {
            match &data.terminator().kind {
                TerminatorKind::Return => {
                    self.place(body, Place::from(Local::from_usize(0)), &locals, span)?
                }
                TerminatorKind::Goto { target } => {
                    self.runtime_block(body, *target, locals, path, runtime, patterns)?
                }
                // An array iterator over drop-free elements releases nothing.
                TerminatorKind::Drop { place, target, .. }
                    if self.array_iterator_drop(body, place) =>
                {
                    self.runtime_block(body, *target, locals, path, runtime, patterns)?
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
                    let mut result = self.runtime_block(
                        body,
                        targets.otherwise(),
                        self.clone_locals(&locals, span)?,
                        &mut path.clone(),
                        runtime,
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
                            then_value: Box::new(self.runtime_block(
                                body,
                                target,
                                self.clone_locals(&locals, span)?,
                                &mut path.clone(),
                                runtime,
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
                            self.runtime_block(body, *target, locals, path, runtime, patterns)?,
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
                    let function_ty = func.ty(&body.local_decls, self.tcx);
                    if let Some(definition) =
                        self.captured_call(body, func, args, *destination, span)?
                    {
                        let plan = self
                            .captured_plan(definition)
                            .expect("validated captured Fn plan");
                        let receiver = match &args[0].node {
                            rustc_middle::mir::Operand::Copy(p)
                            | rustc_middle::mir::Operand::Move(p)
                                if p.projection.is_empty() =>
                            {
                                p.local
                            }
                            _ => {
                                return Err(self.error(
                                    span,
                                    "capture receiver must be a closed compiler autoref local",
                                ));
                            }
                        };
                        let value = std::rc::Rc::clone(locals.captures.get(&receiver).ok_or_else(
                            || self.error(span, "capture call receiver is uninitialized"),
                        )?);
                        if value.definition != definition {
                            return Err(
                                self.error(span, "capture call code/environment identity mismatch")
                            );
                        }
                        self.callable_charge(span, plan.size + plan.inputs.len() + 3)?;
                        let Type::Callable { parameters, result } = &plan.logical else {
                            unreachable!()
                        };
                        let callee = self.runtime_value(
                            value.code.clone(),
                            plan.logical.clone(),
                            &mut bindings,
                            runtime,
                            span,
                        )?;
                        let environment = self.runtime_value(
                            value.environment.clone(),
                            plan.environment.clone(),
                            &mut bindings,
                            runtime,
                            span,
                        )?;
                        let arguments_tuple =
                            self.operand(body, &args[1].node, &locals, args[1].span)?;
                        let mut arguments = vec![environment];
                        for (index, ty) in parameters.iter().skip(1).enumerate() {
                            self.callable_charge(span, plan.size + plan.inputs.len() + 1)?;
                            let value = Expr::Field {
                                value: Box::new(arguments_tuple.clone()),
                                index,
                            };
                            arguments.push(self.runtime_value(
                                value,
                                ty.clone(),
                                &mut bindings,
                                runtime,
                                span,
                            )?);
                        }
                        self.runtime_bind(
                            body,
                            (
                                *destination,
                                *result.clone(),
                                Expr::CallIndirect {
                                    callee: Box::new(callee),
                                    arguments,
                                },
                            ),
                            &mut locals,
                            &mut bindings,
                            runtime,
                            span,
                        )?;
                        self.runtime_block(
                            body,
                            target
                                .ok_or_else(|| self.error(span, "capture Fn call must return"))?,
                            locals,
                            path,
                            runtime,
                            patterns,
                        )?
                    } else if matches!(function_ty.kind(), ty::FnPtr(..)) {
                        let (signature, size) = self.callable_type(function_ty, span, 0)?;
                        let Type::Callable { parameters, result } = signature else {
                            unreachable!("validated callable signature")
                        };
                        if args.len() != parameters.len() {
                            return Err(self.error(span, "indirect call argument count mismatch"));
                        }
                        // Capture the callable at the original MIR call operand,
                        // then each argument once in source order before dispatch.
                        let callee = self.operand(body, func, &locals, span)?;
                        self.callable_charge(span, size)?;
                        let callee = self.runtime_value(
                            callee,
                            Type::Callable {
                                parameters: parameters.clone(),
                                result: result.clone(),
                            },
                            &mut bindings,
                            runtime,
                            span,
                        )?;
                        let mut arguments = Vec::new();
                        for (argument, ty) in args.iter().zip(parameters) {
                            let value =
                                self.operand(body, &argument.node, &locals, argument.span)?;
                            arguments.push(self.runtime_value(
                                value,
                                ty,
                                &mut bindings,
                                runtime,
                                argument.span,
                            )?);
                        }
                        self.runtime_bind(
                            body,
                            (
                                *destination,
                                *result,
                                Expr::CallIndirect {
                                    callee: Box::new(callee),
                                    arguments,
                                },
                            ),
                            &mut locals,
                            &mut bindings,
                            runtime,
                            span,
                        )?;
                        self.runtime_block(
                            body,
                            target.ok_or_else(|| self.error(span, "indirect calls must return"))?,
                            locals,
                            path,
                            runtime,
                            patterns,
                        )?
                    } else {
                        let ty::FnDef(id, _) = func.ty(&body.local_decls, self.tcx).kind() else {
                            return Err(self.error(span, "indirect function calls are unsupported"));
                        };
                        let callee_ty = func.ty(&body.local_decls, self.tcx);
                        let negated = self.negated_eq_callee(body, callee_ty);
                        let resolved =
                            negated.or_else(|| self.resolved_trait_callee(body, callee_ty));
                        let id = &resolved.unwrap_or(*id);
                        if let Some(call) = self.closure_call(body, func, args, span)? {
                            let function_id =
                                runtime.ids.get(&call.closure).copied().ok_or_else(|| {
                                    self.error(
                                        span,
                                        "closure call is absent from the validated function table",
                                    )
                                })?;
                            let ty =
                                self.ty(destination.ty(&body.local_decls, self.tcx).ty, span)?;
                            let value = self.closure_call_value(
                                body,
                                &call,
                                args,
                                (function_id, &ty),
                                &locals,
                                span,
                            )?;
                            self.runtime_bind(
                                body,
                                (*destination, ty, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target
                                    .ok_or_else(|| self.error(span, "closure calls must return"))?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(call) =
                            self.try_call(body, func, args, *destination, span)?
                        {
                            let (ty, value) = self.try_value(body, &call, args, &locals, span)?;
                            self.runtime_bind(
                                body,
                                (*destination, ty, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "the `?` operator's calls must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(method) = self.option_method(body, func, args, span)? {
                            let optional = match &method.receiver {
                                super::option_methods::OptionReceiver::Operand => {
                                    self.operand(body, &args[0].node, &locals, args[0].span)?
                                }
                                super::option_methods::OptionReceiver::Place(place) => {
                                    self.place(body, *place, &locals, span)?
                                }
                            };
                            let fallback = if method.kind
                                == super::option_methods::OptionKind::UnwrapOr
                            {
                                Some(self.operand(body, &args[1].node, &locals, args[1].span)?)
                            } else {
                                None
                            };
                            let value = method.expression(
                                optional,
                                fallback,
                                self.error(span, "Option::unwrap on None rejects the puzzle"),
                            );
                            self.runtime_bind(
                                body,
                                (*destination, method.result.clone(), value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "Option methods must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(call) = self.range_call(body, func, args, span)? {
                            let target = target.ok_or_else(|| {
                                self.error(span, "range iterator calls must return")
                            })?;
                            match call {
                                super::ranges::RangeCall::IntoIter => {
                                    let value =
                                        self.operand(body, &args[0].node, &locals, args[0].span)?;
                                    let ty = self
                                        .ty(destination.ty(&body.local_decls, self.tcx).ty, span)?;
                                    self.runtime_bind(
                                        body,
                                        (*destination, ty, value),
                                        &mut locals,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                }
                                super::ranges::RangeCall::Inclusive => {
                                    let start =
                                        self.operand(body, &args[0].node, &locals, args[0].span)?;
                                    let end =
                                        self.operand(body, &args[1].node, &locals, args[1].span)?;
                                    let ty = self
                                        .ty(destination.ty(&body.local_decls, self.tcx).ty, span)?;
                                    self.runtime_bind(
                                        body,
                                        (
                                            *destination,
                                            ty,
                                            Expr::Tuple {
                                                items: vec![
                                                    start,
                                                    end,
                                                    Expr::Bool { value: false },
                                                ],
                                            },
                                        ),
                                        &mut locals,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                }
                                super::ranges::RangeCall::ArrayIntoIter => {
                                    let array =
                                        self.operand(body, &args[0].node, &locals, args[0].span)?;
                                    let ty = self
                                        .ty(destination.ty(&body.local_decls, self.tcx).ty, span)?;
                                    self.runtime_bind(
                                        body,
                                        (
                                            *destination,
                                            ty,
                                            Expr::Tuple {
                                                items: vec![
                                                    array,
                                                    Expr::Int {
                                                        value: "0".into(),
                                                        ty: Type::Int {
                                                            bits: 64,
                                                            signed: false,
                                                        },
                                                    },
                                                ],
                                            },
                                        ),
                                        &mut locals,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                }
                                super::ranges::RangeCall::Next { range, sequence } => {
                                    let current =
                                        locals[range.index()].clone().ok_or_else(|| {
                                            self.error(span, "range iterator is uninitialized")
                                        })?;
                                    let item = self.sequence_item(sequence, span)?;
                                    let has_next = self.runtime_value(
                                        self.sequence_has_next(sequence, &current, span)?,
                                        Type::Bool,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                    let (value, following) =
                                        self.sequence_step(sequence, &current, span)?;
                                    let yielded = Expr::If {
                                        condition: Box::new(has_next.clone()),
                                        then_value: Box::new(Expr::OptionalSome {
                                            value: Box::new(value),
                                        }),
                                        else_value: Box::new(Expr::OptionalNone {
                                            item: item.clone(),
                                        }),
                                    };
                                    let advanced = Expr::If {
                                        condition: Box::new(has_next),
                                        then_value: Box::new(following),
                                        else_value: Box::new(current.clone()),
                                    };
                                    self.runtime_bind(
                                        body,
                                        (
                                            *destination,
                                            Type::Optional {
                                                item: Box::new(item),
                                            },
                                            yielded,
                                        ),
                                        &mut locals,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                    self.runtime_bind(
                                        body,
                                        (
                                            self.range_place(range),
                                            self.sequence_type(sequence, span)?,
                                            advanced,
                                        ),
                                        &mut locals,
                                        &mut bindings,
                                        runtime,
                                        span,
                                    )?;
                                }
                            }
                            self.runtime_block(body, target, locals, path, runtime, patterns)?
                        } else if self.panic_function(*id) {
                            Expr::Reject {
                                message: self
                                    .error(span, "Rust panic/assertion rejects the puzzle"),
                            }
                        } else if self.panic_message_literal(*id) {
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "panic message construction must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if self.hash_primitive(body, func, args, *destination, span)? {
                            let parts = args
                                .iter()
                                .map(|arg| self.operand(body, &arg.node, &locals, arg.span))
                                .collect::<Result<Vec<_>, _>>()?;
                            self.runtime_bind(
                                body,
                                (
                                    *destination,
                                    Type::Bytes { len: 32 },
                                    Expr::Sha256 { parts },
                                ),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target
                                    .ok_or_else(|| self.error(span, "native SHA256 must return"))?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if self.apply_primitive(body, func, args, *destination, span)? {
                            let program =
                                self.operand(body, &args[0].node, &locals, args[0].span)?;
                            let environment =
                                self.operand(body, &args[1].node, &locals, args[1].span)?;
                            self.runtime_bind(
                                body,
                                (
                                    *destination,
                                    Type::Tree,
                                    Expr::Apply {
                                        program: Box::new(program),
                                        environment: Box::new(environment),
                                    },
                                ),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target
                                    .ok_or_else(|| self.error(span, "native apply must return"))?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if self.box_constructor(body, func, args, *destination, span)? {
                            let value = self.operand(body, &args[0].node, &locals, args[0].span)?;
                            self.runtime_bind(
                                body,
                                (*destination, Type::Tree, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| self.error(span, "Box::new must return"))?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(conversion) = self.integer_conversion(body, func, args) {
                            let value = conversion.expression(self.operand(
                                body,
                                &args[0].node,
                                &locals,
                                args[0].span,
                            )?);
                            self.runtime_bind(
                                body,
                                (*destination, conversion.target.clone(), value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "integer conversion must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(method) = self.integer_method(body, func, args, span)? {
                            let left = self.operand(body, &args[0].node, &locals, args[0].span)?;
                            let right = self.operand(body, &args[1].node, &locals, args[1].span)?;
                            let ty = method.ty.clone();
                            let value = method.expression(left, right);
                            self.runtime_bind(
                                body,
                                (*destination, ty, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "integer helper must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else if let Some(comparison) =
                            self.byte_comparison(body, func, args, *destination, span)?
                        {
                            let left = self.operand(body, &args[0].node, &locals, args[0].span)?;
                            let right = self.operand(body, &args[1].node, &locals, args[1].span)?;
                            let value = comparison.expression(left, right);
                            self.runtime_bind(
                                body,
                                (*destination, Type::Bool, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            self.runtime_block(
                                body,
                                target.ok_or_else(|| {
                                    self.error(span, "byte comparison must return")
                                })?,
                                locals,
                                path,
                                runtime,
                                patterns,
                            )?
                        } else {
                            let function_id = runtime.ids.get(id).copied().ok_or_else(|| {
                                self.error(
                                    span,
                                    "runtime call is absent from the validated function table",
                                )
                            })?;
                            let arguments = args
                                .iter()
                                .map(|arg| self.operand(body, &arg.node, &locals, arg.span))
                                .collect::<Result<Vec<_>, _>>()?;
                            let value = Expr::Call {
                                function_id,
                                arguments,
                            };
                            let value = if negated.is_some() {
                                Expr::Not {
                                    value: Box::new(value),
                                }
                            } else {
                                value
                            };
                            let ty =
                                self.ty(destination.ty(&body.local_decls, self.tcx).ty, span)?;
                            self.runtime_bind(
                                body,
                                (*destination, ty, value),
                                &mut locals,
                                &mut bindings,
                                runtime,
                                span,
                            )?;
                            let target = target.ok_or_else(|| {
                                self.error(span, "diverging helper calls are unsupported")
                            })?;
                            self.runtime_block(body, target, locals, path, runtime, patterns)?
                        }
                    }
                }
                TerminatorKind::Unreachable => Expr::Reject {
                    message: self.error(span, "unreachable Rust path"),
                },
                other => {
                    return Err(self.error(span, format!("unsupported MIR terminator: {other:?}")));
                }
            }
        };
        path.pop();
        let mut result = result;
        for binding in bindings.into_iter().rev() {
            result = Expr::Let {
                local_id: binding.local_id,
                ty: binding.ty,
                value: Box::new(binding.value),
                body: Box::new(result),
            };
            self.check_expression(&result, span)?;
        }
        self.check_expression(&result, span)?;
        Ok(result)
    }
}
