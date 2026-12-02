//! First-run commands for chialisp-oxide: `new`, `run`, `spend` and `test-key`.
//!
//! `cargo chialisp-oxide <command>` forwards here. This crate is not a member
//! of the compiler workspace: it builds puzzles only by invoking the real
//! `cargo-chialisp-oxide build`, and executes exactly the bundle that build
//! published.
mod exec;
mod scaffold;
mod shape;

use anyhow::{Result, bail};

const USAGE: &str = "\
WIP prototype — not ready for use. Never fund a puzzle built with it.

cargo chialisp-oxide new PATH                          create a puzzle package
cargo chialisp-oxide run [EXPORT --solution '(...)']   build, then execute an export in the CLVM
cargo chialisp-oxide spend EXPORT --solution '(...)'   build, then spend a simulator coin locked by it
cargo chialisp-oxide test-key NAME                     print a public throwaway BLS test key

Each command explains its options with --help.";

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "chialisp-oxide") {
        args.remove(0);
    }
    match args.first().map(String::as_str) {
        Some("new") => scaffold::main(&args[1..]),
        Some("run") => exec::run(&args[1..]),
        Some("spend") => exec::spend(&args[1..]),
        Some("test-key") => exec::test_key(&args[1..]),
        None | Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}
