//! `run`, `spend` and `test-key`: try a freshly built export without leaving Cargo.
//!
//! Every invocation rebuilds first, so the executed program always matches the
//! current source and features. Neither command touches a network or a wallet.
use anyhow::{Context, Result, bail, ensure};
use chia_bls::{SecretKey, Signature};
use chia_protocol::{Bytes32, SpendBundle};
use chia_sdk_test::{Simulator, SimulatorError};
use chialisp_oxide_backend_experiment::{
    Execution, Outcome, assemble_value, disassemble_value, execute, parse_value,
};
use chialisp_oxide_ir::{Environment, Program, Type};
use chialisp_oxide_simulator as simulator;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const RUN_USAGE: &str = "\
WIP prototype — not ready for use.

cargo chialisp-oxide run                               list the library's exports
cargo chialisp-oxide run EXPORT --solution '(...)'     execute one export

Builds the library, then runs the compiled CLVM for EXPORT on the solution.
EXPORT is a function name such as `pay`, or a full path if names repeat.
A typed export takes its arguments as one list: `(101)`, `(1 2)`, `()`.
Write integers in decimal, byte arrays as `0x` hex of the exact length, bools
as `1` or `()`, tuples/arrays/structs as nested lists, and an Option as `()`
for None or `(VALUE)` for Some. `run` with no arguments shows each shape.

  --max-cost N   VM cost budget (default 11000000000).
  --json         Machine-readable result.
  Build options such as --manifest-path, -p, --features and --no-optimize apply.

Exit status: 0 accepted, 2 rejected by the program, 3 inconclusive (for
example the cost budget ran out, which is not evidence of a policy rejection).
A VM result is not a spend: it checks no coin, amount, signature or timelock.";

const SPEND_USAGE: &str = "\
WIP prototype — not ready for use. Local simulator only; no network, no funds.

cargo chialisp-oxide spend EXPORT --solution '(...)' [options]

Builds the library, creates a coin locked by EXPORT in chia-wallet-sdk's
simulator, and submits a spend of it with the solution. Consensus rules apply:
amounts, announcements, timelocks and BLS signatures are really checked.

  --amount MOJOS      Value of the funded coin (default 1000).
  --test-key NAME     Sign with the throwaway key from `test-key NAME`; repeatable.
  --secret-key HEX    Sign with this 32-byte BLS secret key; repeatable.
  --blocks N          Farm N empty blocks between funding and spending. Each block
                      also advances the clock by one second. A relative
                      timelock needs at least `--blocks 1`.
  --seconds N         Advance the simulator clock, which starts at 0, by N seconds
                      before spending (so `--seconds 130` satisfies time 130).
  --json              Machine-readable result.
  Build options such as --manifest-path, -p, --features and --no-optimize apply.

Only requirements matching a supplied key are signed, so a missing key shows
the real consensus rejection. The export is used as the whole puzzle; curried
instances and multi-coin spends need a Rust test with the simulator instead.
Exit status: 0 accepted, 2 rejected, 3 inconclusive.";

const TEST_KEY_USAGE: &str = "\
cargo chialisp-oxide test-key NAME

Prints a BLS key pair derived from NAME alone. Anyone can derive the same
secret, so it protects nothing: use it only with the local simulator.";

/// The default matches one block's cost limit, so ordinary programs never hit
/// it while a runaway recursion still stops.
const DEFAULT_MAX_COST: u64 = 11_000_000_000;

#[derive(Default)]
struct Request {
    export: Option<String>,
    solution: Option<String>,
    max_cost: Option<u64>,
    json: bool,
    amount: Option<u64>,
    keys: Vec<SecretKey>,
    blocks: u32,
    seconds: u64,
    build: Vec<String>,
}

pub fn public_test_key(name: &str) -> SecretKey {
    let seed = Sha256::digest(format!("chialisp-oxide public test key: {name}"));
    SecretKey::from_seed(&seed)
}

fn parse(args: &[String], spend: bool) -> Result<Option<Request>> {
    let mut request = Request {
        build: vec!["build".into()],
        ..Request::default()
    };
    let mut args = args.iter().peekable();
    if let Some(first) = args.peek()
        && !first.starts_with('-')
    {
        request.export = args.next().cloned();
    }
    let mut verbosity = false;
    while let Some(arg) = args.next() {
        let mut value = |what: &str| {
            args.next()
                .cloned()
                .with_context(|| format!("{arg} needs {what}"))
        };
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--solution" => request.solution = Some(value("a CLVM value such as '(101)'")?),
            "--max-cost" if !spend => {
                request.max_cost = Some(value("a positive number")?.parse()?);
            }
            "--json" => request.json = true,
            "--amount" if spend => request.amount = Some(value("a number of mojos")?.parse()?),
            "--blocks" if spend => request.blocks = value("a block count")?.parse()?,
            "--seconds" if spend => request.seconds = value("a number of seconds")?.parse()?,
            "--test-key" if spend => request.keys.push(public_test_key(&value("a key name")?)),
            "--secret-key" if spend => {
                let text = value("32 bytes of hex")?;
                let bytes: [u8; 32] = hex::decode(text.trim_start_matches("0x"))
                    .ok()
                    .and_then(|bytes| bytes.try_into().ok())
                    .context("--secret-key needs exactly 32 bytes of hex")?;
                request
                    .keys
                    .push(SecretKey::from_bytes(&bytes).context("invalid BLS secret key")?);
            }
            // The executed program must come from this invocation's own bundle.
            "--output-dir" | "--artifact-only" => {
                bail!("{arg} applies to `cargo chialisp-oxide build`, not this command")
            }
            other => {
                verbosity |= matches!(other, "-v" | "-vv" | "--verbose" | "-q" | "--quiet");
                request.build.push(other.to_owned());
            }
        }
    }
    if !verbosity {
        request.build.push("--quiet".into());
    }
    Ok(Some(request))
}

struct Export {
    entry: String,
    bytes: Vec<u8>,
    tree_hash: String,
    program: Program,
}

fn exports(manifest_path: &Path) -> Result<Vec<Export>> {
    let root = manifest_path.parent().context("bundle directory")?;
    let manifest: Value = serde_json::from_slice(&std::fs::read(manifest_path)?)?;
    let mut exports = vec![];
    for entry in manifest["entries"].as_array().context("bundle entries")? {
        let file = |key: &str| -> Result<PathBuf> {
            Ok(root.join(entry[key].as_str().context("bundle entry file")?))
        };
        exports.push(Export {
            entry: entry["entry"].as_str().context("entry name")?.to_owned(),
            bytes: hex::decode(std::fs::read_to_string(file("clvm")?)?.trim())?,
            tree_hash: entry["artifact"]["tree_hash"]
                .as_str()
                .context("entry tree hash")?
                .to_owned(),
            program: serde_json::from_slice(&std::fs::read(file("ir")?)?)?,
        });
    }
    Ok(exports)
}

pub(crate) fn render(ty: &Type) -> String {
    match ty {
        Type::Atom => "atom".into(),
        Type::Tree => "tree".into(),
        Type::Bool => "bool".into(),
        Type::Int { bits, signed } => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
        Type::Bytes { len } => format!("bytes{len}"),
        Type::Tuple { items } => format!(
            "({})",
            items.iter().map(render).collect::<Vec<_>>().join(" ")
        ),
        Type::Pair { first, rest } => format!("({} . {})", render(first), render(rest)),
        Type::Optional { item } => format!("optional {}", render(item)),
        Type::Callable { .. } => "callable".into(),
        Type::Unit => "()".into(),
    }
}

/// The wire shape a caller supplies, in the notation `--solution` accepts.
fn signature(program: &Program) -> String {
    let name = program.name.rsplit("::").next().unwrap_or(&program.name);
    let parameters = program
        .parameters
        .iter()
        .map(|parameter| format!("{}: {}", parameter.name, render(&parameter.ty)))
        .collect::<Vec<_>>();
    let solution = match program.environment {
        Environment::Strict => format!("({})", parameters.join(" ")),
        Environment::Ignored => "anything (ignored)".into(),
        Environment::Raw => format!("{} (the whole solution)", parameters.join(" ")),
    };
    format!(
        "{name}  solution: {solution}  returns: {}",
        render(&program.result)
    )
}

fn select<'a>(exports: &'a [Export], wanted: &str) -> Result<&'a Export> {
    let matches: Vec<_> = exports
        .iter()
        .filter(|export| {
            export.entry == wanted
                || export
                    .entry
                    .strip_suffix(wanted)
                    .is_some_and(|prefix| prefix.ends_with("::"))
        })
        .collect();
    let names = |list: &[&Export]| {
        list.iter()
            .map(|export| format!("  {}", export.entry))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match matches.as_slice() {
        [export] => Ok(export),
        [] => bail!(
            "no export named `{wanted}`; this library exports:\n{}",
            names(&exports.iter().collect::<Vec<_>>())
        ),
        several => bail!(
            "`{wanted}` is ambiguous; use one full name:\n{}",
            names(several)
        ),
    }
}

/// The real launcher: the one that forwarded to this tool, or the sibling
/// installed beside it.
fn launcher() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("CHIALISP_OXIDE_LAUNCHER") {
        return Ok(PathBuf::from(path));
    }
    let sibling = std::env::current_exe()?.with_file_name("cargo-chialisp-oxide");
    ensure!(
        sibling.is_file(),
        "cargo-chialisp-oxide is not installed beside chialisp-oxide-tools; install both, or \
         set CHIALISP_OXIDE_LAUNCHER"
    );
    Ok(sibling)
}

/// Build with the real launcher into a private directory and read back exactly
/// that bundle, so a stale artifact can never be executed.
fn built(request: &Request) -> Result<Vec<Export>> {
    let output = std::env::temp_dir().join(format!(
        "chialisp-oxide-run-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let status = std::process::Command::new(launcher()?)
        .arg("chialisp-oxide")
        .args(&request.build)
        .arg("--output-dir")
        .arg(&output)
        // The launcher's "Built N entry functions" line is not this command's result.
        .stdout(std::process::Stdio::null())
        .status()
        .context("run cargo-chialisp-oxide build")?;
    let result = (|| {
        ensure!(status.success(), "the build failed; nothing was executed");
        let pointer: Value = serde_json::from_slice(&std::fs::read(output.join("latest.json"))?)?;
        let manifest = pointer["manifest"].as_str().context("bundle pointer")?;
        exports(&output.join(manifest))
    })();
    let _ = std::fs::remove_dir_all(&output);
    result
}

fn list(exports: &[Export], json: bool) {
    if json {
        let list: Vec<_> = exports
            .iter()
            .map(|export| {
                json!({"entry": export.entry, "bytes": export.bytes.len(),
                       "tree_hash": export.tree_hash, "parameters": export.program.parameters,
                       "result": export.program.result})
            })
            .collect();
        println!("{}", json!({"exports": list}));
        return;
    }
    println!("Exports (WIP prototype):");
    for export in exports {
        println!(
            "  {}\n      {} bytes, puzzle hash 0x{}",
            signature(&export.program),
            export.bytes.len(),
            export.tree_hash
        );
    }
    println!("\nRun one with: cargo chialisp-oxide run NAME --solution '(...)'");
}

fn exit_code(execution: &Execution) -> i32 {
    match execution.outcome {
        Outcome::Accepted { .. } => 0,
        Outcome::Rejected => 2,
        Outcome::Inconclusive => 3,
    }
}

fn describe_failure(execution: &Execution, program: &Program, solution: &[u8]) -> String {
    let code = execution
        .failure
        .and_then(|failure| serde_json::to_value(failure).ok())
        .and_then(|value| value["code"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into());
    if execution.outcome != Outcome::Rejected {
        return format!(
            "Inconclusive ({code}): the VM stopped for a resource or infrastructure reason. \
             This is not evidence that the policy rejects the solution."
        );
    }
    // Explain the VM's verdict; this host-side reading never decides it.
    let hint = match parse_value(solution) {
        Ok(value) => match crate::shape::solution_mismatch(program, &value) {
            Some(problem) => format!(
                "The solution does not match the export's typed shape, which the compiled \
                 decoder rejects before your code runs:\n  {problem}\n  expected {}",
                signature(program)
            ),
            None if program.environment == Environment::Strict => {
                "The solution has the expected shape, so your puzzle's own logic rejected it: \
                 a failed `assert!`, a `panic!`, or checked arithmetic that overflowed."
                    .into()
            }
            None => "A failed assertion, a panic, checked-arithmetic overflow or a failed \
                     projection of the raw solution ends this way."
                .into(),
        },
        Err(_) => String::new(),
    };
    format!("Rejected by the program ({code}).\n{hint}")
}

fn exit(code: i32) -> Result<()> {
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<()> {
    let Some(request) = parse(args, false)? else {
        println!("{RUN_USAGE}");
        return Ok(());
    };
    let exports = built(&request)?;
    let Some(wanted) = &request.export else {
        list(&exports, request.json);
        return Ok(());
    };
    let export = select(&exports, wanted)?;
    let solution = request.solution.as_deref().with_context(|| {
        format!(
            "--solution is required, for example '(101)'\n  {}",
            signature(&export.program)
        )
    })?;
    let execution = execute(
        &export.bytes,
        solution,
        request.max_cost.unwrap_or(DEFAULT_MAX_COST),
    )
    .context("could not read --solution as a CLVM value")?;
    if request.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "entry": export.entry, "tree_hash": export.tree_hash,
                "solution": solution, "execution": execution,
            }))?
        );
    } else if let Outcome::Accepted { output_hex } = &execution.outcome {
        let output = hex::decode(output_hex)?;
        println!(
            "Accepted, VM cost {}.\n{}",
            execution.cost.unwrap_or_default(),
            disassemble_value(&output)?
        );
        if let Some(warning) = crate::shape::stray_condition_warning(&parse_value(&output)?) {
            println!("{warning}");
        }
    } else {
        println!(
            "{}",
            describe_failure(&execution, &export.program, &assemble_value(solution)?)
        );
    }
    exit(exit_code(&execution))
}

pub fn spend(args: &[String]) -> Result<()> {
    let Some(request) = parse(args, true)? else {
        println!("{SPEND_USAGE}");
        return Ok(());
    };
    let wanted = request
        .export
        .as_deref()
        .with_context(|| format!("name the export to spend\n\n{SPEND_USAGE}"))?;
    let solution_text = request
        .solution
        .as_deref()
        .context("--solution is required, for example '(101)'")?;
    let exports = built(&request)?;
    let export = select(&exports, wanted)?;
    let solution =
        assemble_value(solution_text).context("could not read --solution as a CLVM value")?;
    let amount = request.amount.unwrap_or(1_000);

    // Show the conditions first: a spend the program itself rejects never
    // reaches condition validation.
    let execution = execute(&export.bytes, solution_text, DEFAULT_MAX_COST)?;
    let Outcome::Accepted { output_hex } = &execution.outcome else {
        let message = describe_failure(&execution, &export.program, &solution);
        if request.json {
            println!(
                "{}",
                json!({"entry": export.entry, "status": "program_failed",
                       "execution": execution})
            );
        } else {
            println!("No spend submitted. {message}");
        }
        return exit(exit_code(&execution));
    };
    let output = hex::decode(output_hex)?;
    let conditions = disassemble_value(&output)?;
    let warning = crate::shape::stray_condition_warning(&parse_value(&output)?);

    let mut ledger = Simulator::new();
    let coin = simulator::create_coin(&mut ledger, &export.bytes, amount)?;
    for _ in 0..request.blocks {
        ledger.create_block();
    }
    ledger.pass_time(request.seconds);
    let spends = vec![simulator::coin_spend(coin, &export.bytes, &solution)?];
    let signature = if request.keys.is_empty() {
        Signature::default()
    } else {
        simulator::partial_aggregate_signature(&spends, &request.keys)?
    };
    let result = ledger.new_transaction(SpendBundle::new(spends, signature));
    let puzzle_hash = hex::encode(coin.puzzle_hash);
    match result {
        Ok(_) => {
            let mut children: Vec<_> = ledger
                .children(coin.coin_id())
                .into_iter()
                .map(|state| state.coin)
                .collect();
            // The simulator's map order is unstable; report deterministically.
            children.sort_by_key(|child| (child.puzzle_hash, child.amount));
            let paid: u64 = children.iter().map(|child| child.amount).sum();
            if request.json {
                let created: Vec<_> = children
                    .iter()
                    .map(|child| {
                        json!({"puzzle_hash": hex::encode(child.puzzle_hash),
                               "amount": child.amount})
                    })
                    .collect();
                println!(
                    "{}",
                    json!({"entry": export.entry, "status": "accepted",
                           "puzzle_hash": puzzle_hash, "amount": amount,
                           "conditions": conditions, "created": created,
                           "fee": amount - paid, "warning": warning})
                );
            } else {
                println!(
                    "Simulator coin: {amount} mojos at puzzle hash 0x{puzzle_hash}\n\
                     Conditions: {conditions}\n\
                     Spend accepted by consensus validation."
                );
                for child in &children {
                    println!(
                        "  created {} mojos at 0x{}",
                        child.amount,
                        hex::encode(Bytes32::from(child.puzzle_hash))
                    );
                }
                println!("  fee {} mojos", amount - paid);
                if let Some(warning) = &warning {
                    println!("{warning}");
                }
            }
            Ok(())
        }
        Err(SimulatorError::Validation(code)) => {
            // Common first-run stumbles that the bare consensus code hides.
            let advice = match format!("{code:?}").as_str() {
                "EphemeralRelativeCondition" => Some(
                    "A relative timelock cannot be satisfied by a coin created in the same \
                     block. Add `--blocks 1` (or more) so the coin is confirmed first.",
                ),
                "MintingCoin" => Some(
                    "The spend creates more value than the coin holds. `spend` funds a single \
                     coin; raise `--amount`, or test a multi-coin spend from a Rust test.",
                ),
                "InvalidCondition" => Some(
                    "A returned item is not a well-formed condition, for example an empty \
                     `None` inside a tuple of conditions.",
                ),
                _ => None,
            };
            if request.json {
                println!(
                    "{}",
                    json!({"entry": export.entry, "status": "rejected",
                           "puzzle_hash": puzzle_hash, "amount": amount,
                           "conditions": conditions, "consensus_error": format!("{code:?}"),
                           "warning": warning})
                );
            } else {
                println!(
                    "Simulator coin: {amount} mojos at puzzle hash 0x{puzzle_hash}\n\
                     Conditions: {conditions}\n\
                     Spend rejected by consensus validation: {code:?}"
                );
                if let Some(advice) = advice {
                    println!("{advice}");
                }
                if let Some(warning) = &warning {
                    println!("{warning}");
                }
            }
            exit(2)
        }
        Err(error) => {
            println!("Inconclusive: the simulator could not validate the spend: {error}");
            exit(3)
        }
    }
}

pub fn test_key(args: &[String]) -> Result<()> {
    let [name] = args else {
        println!("{TEST_KEY_USAGE}");
        return Ok(());
    };
    if name.starts_with('-') {
        println!("{TEST_KEY_USAGE}");
        return Ok(());
    }
    ensure!(
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
        "key names use letters, digits, `-` and `_`"
    );
    let secret = public_test_key(name);
    let public = secret.public_key().to_bytes();
    let constant = name.to_ascii_uppercase().replace('-', "_");
    let bytes = public
        .chunks(8)
        .map(|row| {
            let row: Vec<_> = row.iter().map(|byte| format!("0x{byte:02x}")).collect();
            format!("    {},", row.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n");
    println!(
        "// PUBLIC THROWAWAY TEST KEY `{name}`: anyone can derive its secret. Simulator only.\n\
         // secret key: {}\n\
         // public key: {}\n\
         pub const {constant}_PUBLIC_KEY: [u8; 48] = [\n{bytes}\n];",
        hex::encode(secret.to_bytes()),
        hex::encode(public)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn own_options_are_separated_from_forwarded_build_options() {
        let request = parse(
            &strings(&[
                "pay",
                "--features",
                "strict-cap",
                "--solution",
                "(101)",
                "--no-optimize",
            ]),
            false,
        )
        .unwrap()
        .unwrap();
        assert_eq!(request.export.as_deref(), Some("pay"));
        assert_eq!(request.solution.as_deref(), Some("(101)"));
        assert_eq!(
            request.build,
            [
                "build",
                "--features",
                "strict-cap",
                "--no-optimize",
                "--quiet"
            ]
        );
    }

    #[test]
    fn commands_reject_each_others_options_and_stale_outputs() {
        // `run` forwards an option it does not own; the launcher rejects it.
        assert_eq!(
            parse(&strings(&["pay", "--amount", "5"]), false)
                .unwrap()
                .unwrap()
                .build,
            ["build", "--amount", "5", "--quiet"]
        );
        assert!(parse(&strings(&["pay", "--output-dir", "x"]), true).is_err());
        assert!(parse(&strings(&["pay", "--secret-key", "abcd"]), true).is_err());
        assert!(parse(&strings(&["--help"]), true).unwrap().is_none());
    }

    #[test]
    fn test_keys_are_deterministic_and_distinct() {
        assert_eq!(public_test_key("owner"), public_test_key("owner"));
        assert_ne!(public_test_key("owner"), public_test_key("other"));
    }
}
