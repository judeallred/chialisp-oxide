//! The newcomer path: scaffold a package outside the workspace, then execute
//! and spend its export through the real launcher, driver, VM and simulator.
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn launcher(directory: &Path, target: &Path, args: &[&str]) -> Output {
    // Go through the real compiler-side launcher, exactly as `cargo
    // chialisp-oxide <command>` does, so its forwarding rule is tested too.
    let tools = Path::new(env!("CARGO_BIN_EXE_chialisp-oxide-tools"));
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug");
    let executable = workspace.join("cargo-chialisp-oxide");
    let driver = workspace.join("chialisp-oxide-driver");
    assert!(
        executable.is_file() && driver.is_file(),
        "build cargo-chialisp-oxide and chialisp-oxide-driver in the workspace first"
    );
    Command::new(executable)
        .arg("chialisp-oxide")
        .args(args)
        .current_dir(directory)
        .env("CARGO_TARGET_DIR", target)
        .env("CHIALISP_OXIDE_DRIVER", driver)
        .env("CHIALISP_OXIDE_TOOLS", tools)
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CARGO_BUILD_RUSTC_WRAPPER")
        .env_remove("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER")
        .output()
        .expect("run cargo chialisp-oxide")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_scaffolded_package_builds_runs_and_spends_outside_the_workspace() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = Scratch(
        std::env::temp_dir().join(format!("chialisp-oxide-first-run-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&scratch.0);
    std::fs::create_dir_all(&scratch.0).unwrap();
    let target = scratch.0.join("target");
    let sdk = root.join("crates/chialisp-oxide");

    let created = launcher(
        &scratch.0,
        &target,
        &["new", "first-puzzle", "--sdk-path", sdk.to_str().unwrap()],
    );
    assert!(created.status.success(), "{}", text(&created));
    let package = scratch.0.join("first-puzzle");
    for file in [
        "Cargo.toml",
        "rust-toolchain.toml",
        "src/lib.rs",
        ".gitignore",
    ] {
        assert!(package.join(file).is_file(), "{file}");
    }
    // An existing directory is never overwritten.
    let again = launcher(&scratch.0, &target, &["new", "first-puzzle"]);
    assert!(!again.status.success());
    assert!(text(&again).contains("already exists"));

    // The generated native tests are ordinary Cargo tests.
    let native = Command::new("cargo")
        .args(["test", "--offline"])
        .current_dir(&package)
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .unwrap();
    assert!(native.status.success(), "{}", text(&native));

    let listed = launcher(&package, &target, &["run", "--offline"]);
    assert!(listed.status.success(), "{}", text(&listed));
    assert!(text(&listed).contains("pay  solution: (amount: u64)"));

    let accepted = launcher(
        &package,
        &target,
        &["run", "pay", "--solution", "(101)", "--offline"],
    );
    assert_eq!(accepted.status.code(), Some(0), "{}", text(&accepted));
    assert!(
        String::from_utf8_lossy(&accepted.stdout)
            .contains(&format!("((73 1000) (51 0x{} 101))", "42".repeat(32)))
    );

    // Above the cap, and a padded encoding of an allowed amount: both rejected.
    for solution in ["(601)", "(0x0065)", "()", "(101 1)"] {
        let rejected = launcher(
            &package,
            &target,
            &["run", "pay", "--solution", solution, "--offline"],
        );
        assert_eq!(
            rejected.status.code(),
            Some(2),
            "{solution}: {}",
            text(&rejected)
        );
    }
    // The explanation separates a mis-shaped solution from the puzzle's own check.
    let own = launcher(
        &package,
        &target,
        &["run", "pay", "--solution", "(601)", "--offline"],
    );
    assert!(
        text(&own).contains("your puzzle's own logic rejected it"),
        "{}",
        text(&own)
    );
    let padded = launcher(
        &package,
        &target,
        &["run", "pay", "--solution", "(0x0065)", "--offline"],
    );
    assert!(
        text(&padded).contains("argument `amount`: 0x0065 is not the shortest encoding"),
        "{}",
        text(&padded)
    );
    // An exhausted budget is inconclusive, never a policy rejection.
    let starved = launcher(
        &package,
        &target,
        &[
            "run",
            "pay",
            "--solution",
            "(101)",
            "--max-cost",
            "10",
            "--offline",
        ],
    );
    assert_eq!(starved.status.code(), Some(3), "{}", text(&starved));

    let spent = launcher(
        &package,
        &target,
        &["spend", "pay", "--solution", "(101)", "--offline"],
    );
    assert_eq!(spent.status.code(), Some(0), "{}", text(&spent));
    let report = String::from_utf8_lossy(&spent.stdout).into_owned();
    assert!(report.contains("Spend accepted"), "{report}");
    assert!(report.contains("created 101 mojos"), "{report}");
    assert!(report.contains("fee 899 mojos"), "{report}");

    // The puzzle asserts a 1,000-mojo coin; consensus rejects any other amount.
    let wrong_amount = launcher(
        &package,
        &target,
        &[
            "spend",
            "pay",
            "--solution",
            "(101)",
            "--amount",
            "999",
            "--offline",
            "--json",
        ],
    );
    assert_eq!(
        wrong_amount.status.code(),
        Some(2),
        "{}",
        text(&wrong_amount)
    );
    let json: serde_json::Value = serde_json::from_slice(&wrong_amount.stdout).unwrap();
    assert_eq!(json["status"], "rejected");
    assert_eq!(json["consensus_error"], "AssertMyAmountFailed");

    let unknown = launcher(
        &package,
        &target,
        &["run", "missing", "--solution", "()", "--offline"],
    );
    assert_eq!(unknown.status.code(), Some(1));
    assert!(text(&unknown).contains("first_puzzle::pay"));
}
