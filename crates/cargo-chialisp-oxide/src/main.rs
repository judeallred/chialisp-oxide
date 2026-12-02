//! Cargo orchestrates Rust compilation; chialisp-oxide-driver extracts annotated exports.
mod lint;
mod options;
mod registry;
mod source_receipt;

use anyhow::{Context, Result, ensure};
use chialisp_oxide_backend_experiment::{RUE_REV, artifact};
use chialisp_oxide_ir::Program;
use chialisp_oxide_package::{Limits, digest, receipt::ExportDeclaration};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
    src_path: PathBuf,
}

fn toolchain() -> &'static str {
    include_str!("../../../rust-toolchain.toml")
        .lines()
        .find_map(|line| line.trim().strip_prefix("channel = "))
        .expect("pinned Rust channel")
        .trim_matches('"')
}

fn cargo() -> Command {
    let mut command = Command::new("rustup");
    command.args(["run", toolchain(), "cargo"]);
    command
}

fn successful(output: Output, context: &str) -> Result<Vec<u8>> {
    ensure!(
        output.status.success(),
        "{context}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn pinned_rustc() -> Result<String> {
    let output = Command::new("rustup")
        .args(["run", toolchain(), "rustc", "-vV"])
        .output()
        .context("run rustup; install the pinned toolchain and rustc-dev first")?;
    Ok(String::from_utf8(successful(
        output,
        "query pinned rustc",
    )?)?)
}

fn compiler_path() -> Result<PathBuf> {
    let output = Command::new("rustup")
        .args(["which", "--toolchain", toolchain(), "rustc"])
        .output()?;
    Ok(PathBuf::from(
        String::from_utf8(successful(output, "locate pinned rustc")?)?.trim(),
    ))
}

fn reject_existing_wrappers() -> Result<()> {
    for name in [
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_RUSTC_WRAPPER",
        "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
    ] {
        ensure!(
            std::env::var_os(name).is_none_or(|value| value.is_empty()),
            "cargo chialisp-oxide cannot compose an existing {name} in this prototype; \
             run this command without that wrapper"
        );
    }
    // Read only the build table, never credentials or registry configuration.
    // The unstable query is coupled to the same pinned Cargo as compilation.
    let output = cargo()
        .args([
            "-Zunstable-options",
            "config",
            "get",
            "build",
            "--format",
            "json",
        ])
        .output()?;
    if !output.status.success() {
        ensure!(
            String::from_utf8_lossy(&output.stderr).contains("config value `build` is not set"),
            "could not inspect Cargo's build configuration"
        );
        return Ok(());
    }
    let config: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    for key in ["rustc-wrapper", "rustc-workspace-wrapper"] {
        ensure!(
            config["build"][key].as_str().is_none_or(str::is_empty),
            "cargo chialisp-oxide cannot compose configured build.{key} in this prototype; \
             remove that wrapper for this invocation"
        );
    }
    Ok(())
}

/// Run Cargo, forwarding its diagnostics but not the kilobyte-long
/// "process didn't exit successfully: `driver rustc --crate-name ...`" line
/// Cargo adds after a wrapper failure. The driver's own error precedes it and
/// is the useful part; nothing else is removed or reordered.
fn run_without_wrapper_dump(mut command: Command) -> Result<std::process::ExitStatus> {
    use std::io::{BufRead, IsTerminal, Write};
    if std::io::stderr().is_terminal() && std::env::var_os("CARGO_TERM_COLOR").is_none() {
        command.env("CARGO_TERM_COLOR", "always");
    }
    let mut child = command.stderr(std::process::Stdio::piped()).spawn()?;
    let mut reader = std::io::BufReader::new(child.stderr.take().context("Cargo stderr")?);
    let mut stderr = std::io::stderr().lock();
    // A "Caused by:" heading is held until the line after it is known.
    let mut held: Option<Vec<u8>> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        if is_wrapper_dump(&text) {
            held = None;
            continue;
        }
        if let Some(heading) = held.take() {
            stderr.write_all(&heading)?;
        }
        if text.trim() == "Caused by:" {
            held = Some(line.clone());
        } else {
            stderr.write_all(&line)?;
        }
    }
    if let Some(heading) = held {
        stderr.write_all(&heading)?;
    }
    Ok(child.wait()?)
}

fn is_wrapper_dump(line: &str) -> bool {
    line.trim_start()
        .starts_with("process didn't exit successfully:")
        && line.contains("chialisp-oxide-driver")
        && line.contains("--crate-name")
}

fn select<'a>(metadata: &'a Metadata, options: &options::Options) -> Result<&'a Package> {
    if let Some(name) = &options.package {
        let packages: Vec<_> = metadata
            .packages
            .iter()
            .filter(|p| &p.name == name)
            .collect();
        ensure!(
            packages.len() == 1,
            "--package must name one workspace package"
        );
        return Ok(packages[0]);
    }
    // Cargo locates the manifest when invoked in a member subdirectory. Do not
    // guess the default package of a virtual workspace or quietly compile all.
    let output = cargo()
        .args(["locate-project", "--message-format", "plain"])
        .args(
            options
                .manifest
                .iter()
                .flat_map(|path| ["--manifest-path".into(), path.as_os_str().to_owned()]),
        )
        .output()?;
    let manifest =
        PathBuf::from(String::from_utf8(successful(output, "locate Cargo manifest")?)?.trim());
    metadata
        .packages
        .iter()
        .find(|p| p.manifest_path == manifest)
        .context("virtual workspace: select one library package with -p NAME")
}

fn main() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(result) = registry::dispatch(&args) {
        return result;
    }
    let mut args = args
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| anyhow::anyhow!("arguments must be UTF-8 in this prototype"))
        })
        .collect::<Result<Vec<_>>>()?;
    if args.first().is_some_and(|arg| arg == "chialisp-oxide") {
        args.remove(0);
    }
    // Everything except build, check and registry belongs to the separately
    // installed first-run tools. Forward by one fixed rule, so adding or
    // changing such a command never edits this compiler-side launcher.
    if let Some(command) = args.first().map(String::as_str)
        && !matches!(command, "build" | "check" | "--help" | "-h" | "help")
        && !command.starts_with('-')
    {
        return forward_to_tools(&args);
    }
    let Some(options) = options::Options::parse(args)? else {
        usage();
        return Ok(());
    };
    build(options)?;
    Ok(())
}

/// Run `chialisp-oxide-tools` (installed beside this launcher, or named by
/// `CHIALISP_OXIDE_TOOLS`) with the same arguments and its exit status.
fn forward_to_tools(args: &[String]) -> Result<()> {
    let tools = match std::env::var_os("CHIALISP_OXIDE_TOOLS") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()?.with_file_name("chialisp-oxide-tools"),
    };
    ensure!(
        tools.is_file(),
        "`cargo chialisp-oxide {}` needs chialisp-oxide-tools installed beside \
         cargo-chialisp-oxide (it provides new, run, spend and test-key); build or install \
         that package, or set CHIALISP_OXIDE_TOOLS",
        args[0]
    );
    let status = Command::new(&tools)
        .args(args)
        .env("CHIALISP_OXIDE_LAUNCHER", std::env::current_exe()?)
        .status()
        .with_context(|| format!("run {}", tools.display()))?;
    std::process::exit(status.code().unwrap_or(1));
}

/// Check or build the selected library. A successful build returns the path of
/// its newly published immutable bundle manifest.
fn build(options: options::Options) -> Result<Option<PathBuf>> {
    // Cargo's own quiet flag also quiets this launcher's cleanup step.
    let quiet = options
        .cargo
        .iter()
        .any(|option| matches!(option.as_str(), "-q" | "--quiet"));
    reject_existing_wrappers()?;
    let driver = std::env::var_os("CHIALISP_OXIDE_DRIVER")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_exe()?.with_file_name("chialisp-oxide-driver"))
        .canonicalize()
        .context("build/install chialisp-oxide-driver beside cargo-chialisp-oxide, or set CHIALISP_OXIDE_DRIVER")?;
    let compiler = pinned_rustc()?;
    let rustc = compiler_path()?;
    let driver_hash = hex::encode(Sha256::digest(std::fs::read(&driver)?));
    let host = compiler
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .context("rustc host triple")?;
    let metadata: Metadata = serde_json::from_slice(&successful(
        cargo()
            .args(["metadata", "--format-version", "1", "--no-deps"])
            .args(&options.metadata)
            .env("RUSTC", &rustc)
            .output()?,
        "read Cargo metadata",
    )?)?;
    let package = select(&metadata, &options)?;
    let libraries: Vec<_> = package
        .targets
        .iter()
        .filter(|target| {
            target
                .kind
                .iter()
                .any(|kind| matches!(kind.as_str(), "lib" | "rlib"))
        })
        .collect();
    ensure!(
        libraries.len() == 1,
        "select a package containing one ordinary Rust library"
    );
    let crate_name = &libraries[0].name;
    let oxide_dir = metadata.target_directory.join("chialisp-oxide");
    std::fs::create_dir_all(&oxide_dir)?;
    let oxide_dir = oxide_dir
        .canonicalize()
        .context("locate extraction work directory")?;
    // Serialize extraction, including the explicit root-package invalidation.
    // Cargo's individual command locks do not cover clean + check together.
    let build_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(oxide_dir.join("build.lock"))?;
    build_lock.lock()?;
    // Callback policy changes are invisible to Cargo's dependency fingerprints.
    // A new driver binary must never reuse old dependency MIR metadata.
    let cargo_dir = oxide_dir.join("cargo").join(&driver_hash);
    let build_dir_config = format!("build.build-dir={}", serde_json::to_string(&cargo_dir)?);
    let nonce = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let work = oxide_dir.join("runs").join(&nonce);
    std::fs::create_dir_all(&work)?;
    let capture = if !options.check && !options.artifact_only {
        let scripts: Vec<_> = package
            .targets
            .iter()
            .filter(|target| target.kind.iter().any(|kind| kind == "custom-build"))
            .collect();
        ensure!(
            scripts.len() <= 1,
            "selected package has ambiguous custom-build targets"
        );
        Some(source_receipt::CapturePlan::begin(
            &package.manifest_path,
            &metadata.workspace_root,
            &libraries[0].src_path,
            scripts.first().map(|target| target.src_path.as_path()),
            crate_name,
        )?)
    } else {
        None
    };
    // Cargo may consider an export crate fresh even after its .ir.json files
    // disappeared. Force just the selected package to re-run; dependencies keep
    // their separate extraction cache. Never consume an old IR directory.
    ensure!(
        cargo()
            .args([
                "clean",
                "--package",
                &package.name,
                "--target",
                host,
                "--target-dir"
            ])
            .arg(&cargo_dir)
            .args(["--config", &build_dir_config])
            .arg("--manifest-path")
            .arg(&package.manifest_path)
            .args(&options.clean)
            .args(quiet.then_some("--quiet"))
            .env("RUSTC", &rustc)
            .status()?
            .success(),
        "clean selected extraction package"
    );
    let mut command = cargo();
    command
        .args(["check", "--lib", "--target", host, "--target-dir"])
        .arg(&cargo_dir)
        .args(["--config", &build_dir_config])
        .args(&options.cargo);
    if options.package.is_none() {
        command.args(["--package", &package.name]);
    }
    // Never inherit another launcher's capture configuration in check/artifact-only.
    command
        .env_remove("CHIALISP_OXIDE_SOURCE_RECEIPT")
        .env_remove("CHIALISP_OXIDE_SOURCE_PACKAGE_ROOT")
        .env_remove("CHIALISP_OXIDE_SOURCE_LIBRARY");
    if let Some(capture) = &capture {
        capture.configure(&mut command);
    }
    command
        .env("RUSTC_WRAPPER", &driver)
        .env("RUSTC", &rustc)
        .env("CHIALISP_OXIDE_CARGO_MODE", "1")
        .env("CHIALISP_OXIDE_PRIMARY_PACKAGES", crate_name)
        .env("CHIALISP_OXIDE_OUTPUT_DIR", &work);
    let status = run_without_wrapper_dump(command)?;
    ensure!(
        status.success(),
        "Rust/CLVM checking failed; no new artifacts published"
    );
    let mut paths = Vec::new();
    for (count, entry) in std::fs::read_dir(&work)?.enumerate() {
        ensure!(
            count < Limits::default().max_bundle_files,
            "extraction directory exceeds entry limit"
        );
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_file(),
            "unexpected nonregular extraction output"
        );
        let path = entry.path();
        if path.to_str().is_some_and(|path| path.ends_with(".ir.json")) {
            ensure!(
                paths.len() < Limits::default().max_objects,
                "too many exported IR programs"
            );
            paths.push(path);
        }
    }
    paths.sort();
    ensure!(
        !paths.is_empty(),
        "no #[chialisp_oxide::puzzle] functions found in selected library"
    );
    let mut entries = vec![];
    let mut exports = vec![];
    let mut ir_bytes = 0usize;
    for path in paths {
        let raw_ir = source_receipt::read_ir(&path, &mut ir_bytes)?;
        ensure!(
            entries.len() < Limits::default().max_objects,
            "too many exported IR programs"
        );
        let program: Program = serde_json::from_slice(&raw_ir)?;
        program.validate()?;
        if let Some(warning) = lint::stray_condition_type_warning(&program) {
            eprintln!("{warning}");
        }
        let bytes = chialisp_oxide_ir::compile(&program, options.optimize)
            .with_context(|| format!("compile {} to CLVM", program.name))?;
        let compiled = artifact("rust_mir", options.optimize, &bytes)?;
        let filename = path.file_name().context("IR filename")?.to_string_lossy();
        let stem = filename.strip_suffix(".ir.json").context("IR suffix")?;
        exports.push(ExportDeclaration {
            entry: program.name.clone(),
            ir: filename.to_string(),
            bytes: raw_ir.len() as u64,
            sha256: digest(&raw_ir),
        });
        std::fs::write(
            work.join(format!("{stem}.clvm.hex")),
            format!("{}\n", hex::encode(bytes)),
        )?;
        std::fs::write(
            work.join(format!("{stem}.clvm.txt")),
            format!("{}\n", compiled.disassembly),
        )?;
        std::fs::write(
            work.join(format!("{stem}.artifact.json")),
            serde_json::to_vec_pretty(&compiled)?,
        )?;
        entries.push(json!({"entry":program.name,"ir":filename,"clvm":format!("{stem}.clvm.hex"),"artifact":compiled}));
    }
    let receipt = capture
        .map(|capture| {
            capture.finish(
                &work,
                &source_receipt::BuildContext {
                    package: &package.name,
                    package_id: &package.id,
                    compiler: &compiler,
                    toolchain: toolchain(),
                    analysis_target: host,
                    driver_sha256: &driver_hash,
                    rue_revision: RUE_REV,
                    cargo_options: &options.cargo,
                    optimize_lir: options.optimize,
                },
                &exports,
            )
        })
        .transpose()?;
    let mut manifest = json!({
        "schema_version":1,"status":"wip_prototype_not_ready_for_use",
        "package":package.name,"package_id":package.id,"manifest_path":package.manifest_path,"workspace_root":metadata.workspace_root,
        "compiler":compiler,"toolchain":toolchain(),"analysis_target":host,"driver_sha256":driver_hash,
        "rue_revision":RUE_REV,"cargo_options":options.cargo,"entries":entries,
    });
    if let Some(receipt) = &receipt {
        manifest["schema_version"] = 2.into();
        manifest["source_receipt"] = serde_json::to_value(receipt)?;
    }
    source_receipt::write_manifest(&work.join("manifest.json"), &manifest)?;
    if options.check {
        println!(
            "Checked {} CLVM entry functions in {} (WIP prototype).",
            entries.len(),
            package.name
        );
        std::fs::remove_dir_all(work)?;
        Ok(None)
    } else {
        let files = source_receipt::publication_files(&exports, receipt.as_ref())?;
        source_receipt::check_publication_files(&work, &files)?;
        // Whole-bundle admission includes every IR/artifact and v2 source blob
        // before selection or a visible latest pointer. It runs no compiler/VM.
        chialisp_oxide_package::bundle::admit_bundle(
            &work.join("manifest.json"),
            &Limits::default(),
        )
        .context("admit complete immutable Cargo bundle before publication")?;
        // Immutable bundle plus an atomically replaced manifest pointer keeps a
        // failed build from exposing a mixture of old and new artifacts.
        let output = options
            .output
            .unwrap_or_else(|| oxide_dir.join("artifacts"));
        std::fs::create_dir_all(&output)?;
        let bundle = output.join(&nonce);
        std::fs::create_dir(&bundle)?;
        for filename in files {
            std::fs::copy(work.join(&filename), bundle.join(&filename))?;
        }
        let pointer = output.join(format!(".latest-{nonce}.json"));
        std::fs::write(
            &pointer,
            serde_json::to_vec_pretty(
                &json!({"bundle":nonce,"manifest":format!("{nonce}/manifest.json")}),
            )?,
        )?;
        std::fs::rename(pointer, output.join("latest.json"))?;
        std::fs::remove_dir_all(work)?;
        println!(
            "Built {} CLVM entry functions (WIP prototype).\nManifest: {}",
            entries.len(),
            bundle.join("manifest.json").display()
        );
        Ok(Some(bundle.join("manifest.json")))
    }
}

fn usage() {
    println!(
        "WIP prototype — not ready for use. No crates are published.\n\
        cargo chialisp-oxide new|run|spend|test-key ...   first-run commands from the\n\
        \x20   separately installed chialisp-oxide-tools; each explains itself with --help.\n\n\
        cargo chialisp-oxide build|check [--lib] [-p NAME] [--manifest-path PATH]\n\
        \x20   [--features FEATURES] [--all-features] [--no-default-features]\n\
        \x20   [--locked|--offline|--frozen] [--release|--profile NAME] [-j N] [-v|-q]\n\
        \x20   [--no-optimize] [--output-dir PATH] [--artifact-only]\n\
        Compiles annotated functions in one Cargo library using the pinned Rust driver.\n\
        cargo check/test remain normal native Rust checks; cargo chialisp-oxide checks the CLVM subset.\n\
        Build automatically declares bounded selected compiler-read files and launcher snapshots.\n\
        --artifact-only explicitly builds legacy schema 1 without source capture; check does not capture.\n\
        cargo chialisp-oxide registry --help: offline package identities and explicit local storage."
    );
}
