//! A read-only survey of other unsupported calls, for the rejection report.
//!
//! Lowering stops at the first construct it cannot compile. An author fixing
//! a puzzle then meets the next rejection, and the next. After a failure this
//! survey walks the same reachable bodies and lists every other call to a
//! function outside this crate and the SDK that none of the reviewed rules
//! admits, so they can all be fixed together.
//!
//! It only produces text appended to an existing error. It never makes a
//! program compile, never suppresses a rejection, and a call it fails to list
//! is still rejected when lowering reaches it. It lists calls only: types,
//! borrows and other statements are still reported one at a time.
use std::collections::{BTreeSet, HashSet};

use rustc_hir::def_id::DefId;
use rustc_middle::mir::TerminatorKind;
use rustc_middle::ty;

use super::Lowerer;

const MAX_BODIES: usize = 64;
const MAX_LISTED: usize = 12;

impl<'tcx> Lowerer<'tcx> {
    /// `location: name` for each other unsupported external call reachable
    /// from `entry`, in source order, excluding locations already named in
    /// `reported`.
    pub fn other_unsupported_calls(&self, entry: DefId, reported: &str) -> Vec<String> {
        let source_map = self.tcx.sess.source_map();
        let mut pending = vec![entry];
        let mut seen = HashSet::from([entry]);
        let mut found = BTreeSet::new();
        while let Some(definition) = pending.pop() {
            if seen.len() > MAX_BODIES {
                break;
            }
            if !definition.is_local() || !self.tcx.is_mir_available(definition) {
                continue;
            }
            let body = self.tcx.optimized_mir(definition);
            for data in body.basic_blocks.iter() {
                let terminator = data.terminator();
                let TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                } = &terminator.kind
                else {
                    continue;
                };
                let function_ty = func.ty(&body.local_decls, self.tcx);
                let ty::FnDef(callee, _) = function_ty.kind() else {
                    continue;
                };
                let span = terminator.source_info.span;
                let resolved = self
                    .negated_eq_callee(body, function_ty)
                    .or_else(|| self.resolved_trait_callee(body, function_ty));
                let target = resolved.unwrap_or(*callee);
                if target.is_local() {
                    if seen.insert(target) {
                        pending.push(target);
                    }
                    continue;
                }
                let admitted = self.allowed_external(target)
                    || self.panic_function(target)
                    || self.panic_message_literal(target)
                    || matches!(self.range_call(body, func, args, span), Ok(Some(_)))
                    || matches!(self.option_method(body, func, args, span), Ok(Some(_)))
                    || matches!(self.closure_call(body, func, args, span), Ok(Some(_)))
                    || matches!(
                        self.try_call(body, func, args, *destination, span),
                        Ok(Some(_))
                    )
                    || self.integer_conversion(body, func, args).is_some()
                    || matches!(self.integer_method(body, func, args, span), Ok(Some(_)))
                    || matches!(
                        self.byte_comparison(body, func, args, *destination, span),
                        Ok(Some(_))
                    )
                    || matches!(
                        self.box_constructor(body, func, args, *destination, span),
                        Ok(true)
                    );
                if admitted {
                    continue;
                }
                let user = self.user_span(span);
                let location = source_map.span_to_diagnostic_string(user);
                if reported.contains(&location) {
                    continue;
                }
                let position = source_map.lookup_char_pos(user.lo());
                found.insert((
                    position
                        .file
                        .name
                        .prefer_local_unconditionally()
                        .to_string(),
                    position.line,
                    position.col.0,
                    format!("{location}: `{}`", self.tcx.def_path_str(target)),
                ));
            }
        }
        found
            .into_iter()
            .map(|(_, _, _, text)| text)
            .take(MAX_LISTED)
            .collect()
    }
}
