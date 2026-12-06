#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_index;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_target;

mod cargo;
mod exports;
mod help;
mod lower;
mod source_receipt;
mod toolchain;

use std::{io::Write, path::PathBuf};

use chialisp_oxide_ir::{Environment, Expr, Parameter, Program, Type};
use rustc_driver::{Callbacks, Compilation};
use rustc_hir::def_id::DefId;
use rustc_middle::ty::TyCtxt;
use sha2::{Digest, Sha256};

struct Driver {
    entry: String,
    output: Option<PathBuf>,
    cargo_output: Option<PathBuf>,
    route: Option<toolchain::Route>,
    source_capture: Option<source_receipt::CaptureSession>,
    result: Result<(), String>,
}

fn configure(
    config: &mut rustc_interface::interface::Config,
    encode_dependencies: bool,
    route: Option<&toolchain::Route>,
) {
    toolchain::configure(config, route);
    config.opts.unstable_opts.mir_opt_level = Some(0);
    config.opts.unstable_opts.always_encode_mir = encode_dependencies;
}

impl Callbacks for Driver {
    fn config(&mut self, config: &mut rustc_interface::interface::Config) {
        configure(config, self.cargo_output.is_some(), self.route.as_ref());
        if let Some(capture) = &mut self.source_capture
            && let Err(error) = capture.install(config)
        {
            rustc_session::EarlyDiagCtxt::new(config.opts.error_format)
                .early_fatal(format!("declared source receipt configuration: {error}"));
        }
    }

    fn after_analysis<'tcx>(
        &mut self,
        _compiler: &rustc_interface::interface::Compiler,
        tcx: TyCtxt<'tcx>,
    ) -> Compilation {
        // Analysis runs before this callback. Explicitly force each typeck
        // root's borrow check; that query also checks all of its nested bodies.
        // Querying a closure directly violates rustc's mir_borrowck contract.
        for owner in tcx.hir_body_owners() {
            if !tcx.is_typeck_child(owner.to_def_id()) {
                tcx.ensure_ok().mir_borrowck(owner);
            }
        }
        tcx.dcx().abort_if_errors();
        if let Err(error) = toolchain::loaded(tcx) {
            self.result = Err(error);
            return Compilation::Stop;
        }
        if let Some(capture) = &self.source_capture {
            capture.record_features(tcx);
        }
        self.result = self.extract(tcx);
        if self.cargo_output.is_some() && self.result.is_ok() {
            // Cargo needs the normal metadata for downstream crates. Artifacts
            // become publishable only after the whole Cargo command succeeds.
            Compilation::Continue
        } else {
            Compilation::Stop
        }
    }
}

impl Driver {
    fn extract<'tcx>(&self, tcx: TyCtxt<'tcx>) -> Result<(), String> {
        if let Some(output) = &self.cargo_output {
            if let Some(capture) = &self.source_capture {
                let maximum = capture.export_limit().map_err(|error| error.to_string())?;
                let entries = exports::collect_bounded(tcx, maximum)?;
                let mut staged = Vec::new();
                staged.try_reserve_exact(entries.len()).map_err(|_| {
                    "ResourceLimit: cannot reserve bounded IR export metadata".to_owned()
                })?;
                for (id, environment) in entries {
                    let name = format!(
                        "{}::{}",
                        tcx.crate_name(rustc_hir::def_id::LOCAL_CRATE),
                        tcx.def_path_str(id)
                    );
                    let program = self.extract_program(tcx, id, name, environment)?;
                    staged.push(
                        capture
                            .stage_export(&program)
                            .map_err(|error| error.to_string())?,
                    );
                }
                source_receipt::write_staged_exports(output, staged)
                    .map_err(|error| error.to_string())?;
                return Ok(());
            }
            let mut programs = Vec::new();
            for (id, environment) in exports::collect(tcx)? {
                let name = format!(
                    "{}::{}",
                    tcx.crate_name(rustc_hir::def_id::LOCAL_CRATE),
                    tcx.def_path_str(id)
                );
                programs.push(self.extract_program(tcx, id, name, environment)?);
            }
            programs.sort_by(|a, b| a.name.cmp(&b.name));
            std::fs::create_dir_all(output).map_err(|error| error.to_string())?;
            for program in programs {
                // Hash the complete path rather than replacing separators:
                // `a__b` and `a::b` must never overwrite one another.
                let path = output.join(format!(
                    "{:x}.ir.json",
                    Sha256::digest(program.name.as_bytes())
                ));
                let json =
                    serde_json::to_vec_pretty(&program).map_err(|error| error.to_string())?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|error| format!("create unique export {}: {error}", path.display()))?;
                file.write_all(&json).map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        let entries: Vec<_> = tcx
            .hir_body_owners()
            .filter(|id| {
                tcx.def_kind(*id) == rustc_hir::def::DefKind::Fn
                    && tcx.item_name(id.to_def_id()).as_str() == self.entry
            })
            .collect();
        if entries.len() != 1 {
            return Err(format!(
                "expected exactly one free function named `{}`, found {}",
                self.entry,
                entries.len()
            ));
        }
        let environment = exports::environment(tcx, entries[0])?.unwrap_or_default();
        let program =
            self.extract_program(tcx, entries[0].to_def_id(), self.entry.clone(), environment)?;
        let json = serde_json::to_string_pretty(&program).map_err(|error| error.to_string())?;
        if let Some(path) = &self.output {
            std::fs::write(path, format!("{json}\n")).map_err(|error| error.to_string())?;
        } else {
            println!("{json}");
        }
        Ok(())
    }

    /// Lower one export. After a rejection, also list the other unsupported
    /// library calls reachable from it, so an author can fix them together.
    fn extract_program<'tcx>(
        &self,
        tcx: TyCtxt<'tcx>,
        id: DefId,
        name: String,
        environment: Environment,
    ) -> Result<Program, String> {
        self.extract_program_once(tcx, id, name, environment)
            .map_err(|error| {
                let others = lower::Lowerer::new(tcx).other_unsupported_calls(id, &error);
                if others.is_empty() {
                    return error;
                }
                format!(
                    "{error}\n  = note: this puzzle also calls these functions, which cannot be \
                     compiled either:\n      {}",
                    others.join("\n      ")
                )
            })
    }

    fn extract_program_once<'tcx>(
        &self,
        tcx: TyCtxt<'tcx>,
        id: DefId,
        name: String,
        environment: Environment,
    ) -> Result<Program, String> {
        let body = tcx.optimized_mir(id);
        if environment == Environment::Ignored && body.arg_count != 0 {
            return Err(format!(
                "{}: environment = \"ignored\" requires a function with no parameters",
                tcx.sess.source_map().span_to_diagnostic_string(body.span)
            ));
        }
        let lowerer = lower::Lowerer::new(tcx);
        let parameters = body
            .args_iter()
            .enumerate()
            .map(|(index, local)| {
                Ok(Parameter {
                    name: body
                        .var_debug_info
                        .iter()
                        .find_map(|info| match &info.value {
                            rustc_middle::mir::VarDebugInfoContents::Place(place)
                                if place.local == local && place.projection.is_empty() =>
                            {
                                Some(info.name.to_string())
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| format!("arg{index}")),
                    ty: lowerer.input_ty(body.local_decls[local].ty, body.span)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if environment == Environment::Raw
            && !matches!(parameters.as_slice(), [Parameter { ty: Type::Tree, .. }])
        {
            return Err(format!(
                "{}: environment = \"raw\" requires exactly one tree parameter",
                tcx.sess.source_map().span_to_diagnostic_string(body.span)
            ));
        }
        let mut functions = lowerer.runtime_functions(id, false)?;
        let lowered_body = if functions.is_empty() {
            match lowerer.function(
                id,
                (0..parameters.len())
                    .map(|index| Expr::Arg { index })
                    .collect(),
                &mut Vec::new(),
            ) {
                Ok(body) => body,
                Err(error) if error.is_inlining_limit() => {
                    // The complete source graph was already discovered. Retry
                    // only a typed legacy substitution limit with fresh state.
                    let retry = lower::Lowerer::new(tcx);
                    functions = retry.runtime_functions(id, true)?;
                    if functions.is_empty() {
                        return Err(error.into());
                    }
                    Expr::Call {
                        function_id: 0,
                        arguments: (0..parameters.len())
                            .map(|index| Expr::Arg { index })
                            .collect(),
                    }
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            Expr::Call {
                function_id: 0,
                arguments: (0..parameters.len())
                    .map(|index| Expr::Arg { index })
                    .collect(),
            }
        };
        // A fieldless enum arrives as an untrusted byte. Check that it names a
        // variant before the body runs; the last parameter's guard is innermost
        // so earlier parameters are checked first.
        let mut lowered_body = lowered_body;
        for (index, local) in body
            .args_iter()
            .enumerate()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            lowerer.refuse_exported_usize(body.local_decls[local].ty, body.span)?;
            if let Some(variants) =
                lowerer.exported_enum_variants(body.local_decls[local].ty, body.span)?
            {
                lowered_body =
                    lowerer.guard_exported_enum(index, variants, lowered_body, body.span);
            }
        }
        lowerer.refuse_exported_usize(body.return_ty(), body.span)?;
        let program = Program {
            name,
            environment,
            result: lowerer.ty(body.return_ty(), body.span)?,
            body: lowered_body,
            parameters,
            functions,
        };
        program.validate().map_err(|error| {
            format!(
                "{}: unsupported lowered program: {error:#}",
                tcx.sess.source_map().span_to_diagnostic_string(body.span)
            )
        })?;
        Ok(program)
    }
}

fn main() -> std::process::ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.len() == 1 && arguments[0] == "--compiler-version" {
        println!("{}", env!("CHIALISP_OXIDE_RUSTC_VERSION"));
        return std::process::ExitCode::SUCCESS;
    }
    if arguments.len() == 1 && arguments[0] == "--version" {
        println!(
            "chialisp-oxide-driver {} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("CHIALISP_OXIDE_RUSTC_VERSION")
        );
        return std::process::ExitCode::SUCCESS;
    }
    let explicit_wrapper = arguments
        .first()
        .is_some_and(|arg| arg == "--cargo-wrapper");
    if explicit_wrapper {
        arguments.remove(0);
    }
    if explicit_wrapper || std::env::var_os("CHIALISP_OXIDE_CARGO_MODE").is_some() {
        return cargo::run(arguments);
    }
    standalone(arguments)
}

fn standalone(arguments: Vec<String>) -> std::process::ExitCode {
    let mut arguments = arguments.into_iter();
    let Some(source) = arguments.next() else {
        usage();
    };
    if source == "--help" || source == "-h" {
        usage();
    }
    if source.starts_with('@') {
        eprintln!(
            "error: chialisp-oxide: unsupported toolchain configuration: standalone response-file input is unsupported; use the Cargo wrapper for response files, or ./@file.rs for a literal source filename"
        );
        return std::process::ExitCode::FAILURE;
    }
    let mut driver = Driver {
        entry: "puzzle".into(),
        output: None,
        cargo_output: None,
        route: None,
        source_capture: None,
        result: Err("Rust checking did not complete".into()),
    };
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--entry" => driver.entry = arguments.next().unwrap_or_else(|| usage()),
            "--output" => driver.output = Some(arguments.next().unwrap_or_else(|| usage()).into()),
            _ => {
                eprintln!("unsupported driver argument: {argument}");
                usage();
            }
        }
    }
    let args = vec![
        "chialisp-oxide-driver".into(),
        source,
        "--crate-name=chialisp_oxide_puzzle".into(),
        "--crate-type=lib".into(),
        "--edition=2024".into(),
        "--sysroot".into(),
        env!("CHIALISP_OXIDE_SYSROOT").into(),
        "-Cpanic=abort".into(),
        "-Coverflow-checks=yes".into(),
        "-Cdebug-assertions=yes".into(),
        "-Funsafe-code".into(),
        "-Funstable-features".into(),
        "--emit=metadata".into(),
    ];
    finish(args, &mut driver)
}

fn finish(args: Vec<String>, driver: &mut Driver) -> std::process::ExitCode {
    let status = rustc_driver::catch_with_exit_code(|| rustc_driver::run_compiler(&args, driver));
    if status != std::process::ExitCode::SUCCESS {
        return status;
    }
    if let Err(error) = &driver.result {
        eprintln!("{}", help::report(error));
        return std::process::ExitCode::FAILURE;
    }
    if let Some(capture) = &driver.source_capture {
        let Some(work) = &driver.cargo_output else {
            eprintln!("error: declared source receipt requires selected Cargo output");
            return std::process::ExitCode::FAILURE;
        };
        if let Err(error) = capture.finish(work) {
            eprintln!("error: chialisp-oxide: declared source receipt: {error}");
            return std::process::ExitCode::FAILURE;
        }
    }
    std::process::ExitCode::SUCCESS
}

fn usage() -> ! {
    eprintln!("usage: chialisp-oxide-driver SOURCE.rs [--entry puzzle] [--output program.json]");
    std::process::exit(2)
}
