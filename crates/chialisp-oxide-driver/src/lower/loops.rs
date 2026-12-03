//! `while` and `loop`: each loop header becomes a recursive runtime function.
//!
//! The block lowering turns a function body into one expression by following
//! control flow from a block to the function's return. A loop header is a
//! block that control flow can reach again. Lowering "the rest of the function
//! from the header" as its own runtime function makes that well founded: its
//! parameters are the locals live on entry to the header, the first arrival
//! calls it with their current values, and each back edge calls it again with
//! the updated values. The function returns the enclosing function's result,
//! so code after the loop is simply the non-looping path through it.
//!
//! Nothing about Rust's semantics is approximated. State crosses an iteration
//! only as fresh parameters holding already evaluated values; checked
//! arithmetic, assertions and calls inside the body are lowered by the same
//! strict rules as straight-line code; a loop that never ends exhausts the VM
//! cost budget, which is a resource failure and not a policy rejection.
//!
//! Headers and liveness are computed from the actual MIR control-flow graph.
//! A live local whose type the ordinary lowering rejects (for example the
//! iterator state of a `for` loop) is refused, so `for` and iterator chains
//! stay outside this profile.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chialisp_oxide_ir::{Expr, Function, Parameter, Type};
use rustc_hir::def_id::DefId;
use rustc_middle::mir::visit::{MutatingUseContext, NonUseContext, PlaceContext, Visitor};
use rustc_middle::mir::{BasicBlock, Body, Local, Location, Place, START_BLOCK};
use rustc_span::Span;

use super::Lowerer;

/// Loop headers of one body and the locals live on entry to each.
pub(super) struct LoopInfo {
    pub headers: HashSet<BasicBlock>,
    live_in: HashMap<BasicBlock, Vec<Local>>,
}

/// One pending or lowered loop function.
pub(super) struct LoopFunction {
    pub definition: DefId,
    pub header: BasicBlock,
    pub locals: Vec<Local>,
    pub parameters: Vec<Parameter>,
    pub result: Type,
}

#[derive(Default)]
pub(super) struct LoopTable {
    /// Runtime function id of the first loop function.
    pub base: usize,
    pub functions: Vec<LoopFunction>,
    index: HashMap<(DefId, BasicBlock), usize>,
}

const MAX_LOOP_WORK: usize = 2_000_000;

#[derive(Default)]
struct Access {
    uses: Vec<Local>,
    definitions: Vec<Local>,
}
impl<'tcx> Visitor<'tcx> for Access {
    fn visit_place(&mut self, place: &Place<'tcx>, context: PlaceContext, _: Location) {
        match context {
            PlaceContext::NonUse(NonUseContext::StorageLive | NonUseContext::StorageDead) => {
                self.definitions.push(place.local);
            }
            PlaceContext::NonUse(_) => {}
            PlaceContext::MutatingUse(
                MutatingUseContext::Store
                | MutatingUseContext::Call
                | MutatingUseContext::AsmOutput,
            ) if place.projection.is_empty() => self.definitions.push(place.local),
            _ => self.uses.push(place.local),
        }
        // Locals used as array indices inside a projection are reads.
        for element in place.projection {
            if let rustc_middle::mir::ProjectionElem::Index(local) = element {
                self.uses.push(local);
            }
        }
    }
    fn visit_local(&mut self, local: Local, context: PlaceContext, _: Location) {
        match context {
            PlaceContext::NonUse(NonUseContext::StorageLive | NonUseContext::StorageDead) => {
                self.definitions.push(local);
            }
            PlaceContext::NonUse(_) => {}
            _ => self.uses.push(local),
        }
    }
}

impl<'tcx> Lowerer<'tcx> {
    /// Headers and live-in sets for `body`, cached by definition.
    pub(super) fn loop_info(&self, body: &Body<'tcx>) -> Result<Rc<LoopInfo>, String> {
        let definition = body.source.def_id();
        if let Some(info) = self.loop_infos.borrow().get(&definition) {
            return Ok(Rc::clone(info));
        }
        let blocks = body.basic_blocks.len();
        let locals = body.local_decls.len();
        let work = blocks.saturating_mul(locals.max(1));
        if blocks > 10_000 || work > MAX_LOOP_WORK {
            return Err(self.error(body.span, "loop analysis work limit exceeded"));
        }
        let successors = |block: BasicBlock| -> Vec<BasicBlock> {
            body.basic_blocks[block]
                .terminator()
                .successors()
                .filter(|next| !body.basic_blocks[*next].is_cleanup)
                .collect()
        };
        // Iterative depth-first search: a successor that is still on the
        // search stack is the target of a back edge, i.e. a loop header.
        let mut headers = HashSet::new();
        let mut state = vec![0u8; blocks]; // 0 new, 1 on stack, 2 done
        let mut stack = vec![(START_BLOCK, 0usize)];
        state[START_BLOCK.index()] = 1;
        while let Some((block, next)) = stack.last().copied() {
            let children = successors(block);
            if next < children.len() {
                stack.last_mut().expect("nonempty").1 += 1;
                let child = children[next];
                match state[child.index()] {
                    0 => {
                        state[child.index()] = 1;
                        stack.push((child, 0));
                    }
                    1 => {
                        headers.insert(child);
                    }
                    _ => {}
                }
            } else {
                state[block.index()] = 2;
                stack.pop();
            }
        }
        let mut live_in = HashMap::new();
        if !headers.is_empty() {
            // Per-block upward-exposed uses and definitions, in execution order.
            let mut uses = vec![vec![false; locals]; blocks];
            let mut defines = vec![vec![false; locals]; blocks];
            for (block, data) in body.basic_blocks.iter_enumerated() {
                let mut step = |access: Access| {
                    for local in access.uses {
                        if !defines[block.index()][local.index()] {
                            uses[block.index()][local.index()] = true;
                        }
                    }
                    for local in access.definitions {
                        defines[block.index()][local.index()] = true;
                    }
                };
                for (statement_index, statement) in data.statements.iter().enumerate() {
                    let mut access = Access::default();
                    access.visit_statement(
                        statement,
                        Location {
                            block,
                            statement_index,
                        },
                    );
                    step(access);
                }
                let mut access = Access::default();
                access.visit_terminator(
                    data.terminator(),
                    Location {
                        block,
                        statement_index: data.statements.len(),
                    },
                );
                step(access);
            }
            // Backward fixpoint: live_in = uses ∪ (live_out − defines).
            let mut live = vec![vec![false; locals]; blocks];
            let mut changed = true;
            let mut rounds = 0usize;
            while changed {
                changed = false;
                rounds += 1;
                if rounds.saturating_mul(work) > MAX_LOOP_WORK.saturating_mul(8) {
                    return Err(self.error(body.span, "loop liveness work limit exceeded"));
                }
                for block in body.basic_blocks.indices().rev() {
                    let mut out = vec![false; locals];
                    for next in successors(block) {
                        for (slot, value) in out.iter_mut().zip(&live[next.index()]) {
                            *slot |= *value;
                        }
                    }
                    for local in 0..locals {
                        let value = uses[block.index()][local]
                            || (out[local] && !defines[block.index()][local]);
                        if value && !live[block.index()][local] {
                            live[block.index()][local] = true;
                            changed = true;
                        }
                    }
                }
            }
            for header in &headers {
                live_in.insert(
                    *header,
                    (0..locals)
                        .filter(|local| live[header.index()][*local])
                        .map(Local::from_usize)
                        .collect(),
                );
            }
        }
        let info = Rc::new(LoopInfo { headers, live_in });
        self.loop_infos
            .borrow_mut()
            .insert(definition, Rc::clone(&info));
        Ok(info)
    }

    /// The call that enters or re-enters the loop function for `header`,
    /// registering that function on first use.
    pub(super) fn loop_call(
        &self,
        body: &Body<'tcx>,
        header: BasicBlock,
        locals: &super::Environment,
        span: Span,
    ) -> Result<Expr, String> {
        let definition = body.source.def_id();
        let existing = self
            .loop_table
            .borrow()
            .index
            .get(&(definition, header))
            .copied();
        let index = match existing {
            Some(index) => index,
            None => {
                let info = self.loop_info(body)?;
                let live = info.live_in.get(&header).cloned().unwrap_or_default();
                if live.len() > 64 {
                    return Err(self.error(
                        span,
                        "a loop may carry at most 64 live variables across an iteration",
                    ));
                }
                let mut parameters = Vec::new();
                for local in &live {
                    let rust_ty = body.local_decls[*local].ty;
                    let ty = self.ty(rust_ty, span).map_err(|_| {
                        self.error(
                            span,
                            format!(
                                "loop state of type `{rust_ty}` is unsupported; only `while` and \
                                 `loop` over supported values are compiled, not `for` or iterators"
                            ),
                        )
                    })?;
                    if matches!(ty, Type::Callable { .. }) {
                        return Err(self.error(
                            span,
                            "a loop cannot carry a function value across an iteration",
                        ));
                    }
                    parameters.push(Parameter {
                        name: format!("loop{}", local.index()),
                        ty,
                    });
                }
                let result = self.ty(body.return_ty(), body.span)?;
                let mut table = self.loop_table.borrow_mut();
                if table.base + table.functions.len() >= super::runtime::MAX_RUNTIME_FUNCTIONS {
                    return Err(self.error(span, "runtime call graphs are limited to 64 functions"));
                }
                let index = table.functions.len();
                table.functions.push(LoopFunction {
                    definition,
                    header,
                    locals: live,
                    parameters,
                    result,
                });
                table.index.insert((definition, header), index);
                index
            }
        };
        let table = self.loop_table.borrow();
        let function = &table.functions[index];
        let mut arguments = Vec::with_capacity(function.locals.len());
        for local in &function.locals {
            arguments.push(locals[local.index()].clone().ok_or_else(|| {
                self.error(
                    span,
                    "a variable used by the loop is not initialized on every path into it",
                )
            })?);
        }
        Ok(Expr::Call {
            function_id: table.base + index,
            arguments,
        })
    }

    /// Lower every registered loop function, including those registered while
    /// lowering earlier ones (nested loops).
    pub(super) fn lower_loop_functions(
        &self,
        ids: &HashMap<DefId, usize>,
        lowered: &mut Vec<Function>,
    ) -> Result<(), String> {
        let mut next = 0;
        loop {
            let (definition, header, locals, parameters, result) = {
                let table = self.loop_table.borrow();
                let Some(function) = table.functions.get(next) else {
                    break;
                };
                (
                    function.definition,
                    function.header,
                    function.locals.clone(),
                    function.parameters.clone(),
                    function.result.clone(),
                )
            };
            let body = self.function_body(definition)?;
            let expression = self.loop_body(body, header, &locals, ids)?;
            let name = self.tcx.def_path_str(definition);
            lowered.push(Function {
                id: lowered.len(),
                name: format!(
                    "{}::{name}::loop{}",
                    self.tcx.crate_name(definition.krate),
                    header.index()
                ),
                parameters,
                result,
                body: expression,
            });
            next += 1;
        }
        Ok(())
    }
}
