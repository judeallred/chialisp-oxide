//! Immutable `static` items read as their evaluated initializer, decoded with
//! the same plan as a `const` of the same type. Native Rust and both CLVM
//! modes agree; mutable, interior-mutable and unsupported statics stay
//! rejected.
mod support;
#[path = "support/vm.rs"]
mod vm;
use chialisp_oxide_backend_experiment::Outcome;
use std::process::Command;
use support::Fixture;

fn native(fixture: &Fixture) {
    let output = Command::new(fixture.compiler().parent().unwrap().join("cargo"))
        .current_dir(&fixture.0)
        .env("RUSTC", fixture.compiler())
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("CHIALISP_OXIDE_CARGO_MODE")
        .args(["test", "--lib", "--offline", "--target-dir"])
        .arg(fixture.0.join("native-build"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn expected(value: &str) -> Outcome {
    let code = chialisp_oxide_reference::compile(&format!("(mod () (q . {value}))")).unwrap();
    vm::execute(&code, "()", 20_000_000).unwrap().outcome
}

#[test]
fn statics_match_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/statics.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 3);
    let owner = format!("0x{}", "11".repeat(32));
    let other = format!("0x{}", "12".repeat(32));
    let cases: Vec<(&str, String, Option<&str>)> = vec![
        ("scalars", "(6 0x61626364)".into(), Some("(1 1 3 1)")),
        ("scalars", "(7 0x61626365)".into(), Some("(() () 3 1)")),
        ("domain", format!("({owner} 1000)"), Some("1")),
        ("domain", format!("({owner} 1001)"), Some("()")),
        ("domain", format!("({other} 1)"), Some("()")),
        ("record", "(2)".into(), Some("1")),
        ("record", "(9)".into(), Some("1")),
        ("record", "(1)".into(), Some("()")),
        ("record", "(10)".into(), Some("()")),
        // The ABI is unchanged: a padded integer is still refused.
        ("record", "(0x0002)".into(), None),
    ];
    let mut executed = 0;
    for program in &programs {
        let name = program.name.rsplit("::").next().unwrap();
        for optimize in [false, true] {
            let code = chialisp_oxide_ir::compile(program, optimize).unwrap();
            for (_, solution, wanted) in cases.iter().filter(|case| case.0 == name) {
                let execution = vm::execute(&code, solution, 20_000_000).unwrap();
                match wanted {
                    Some(value) => assert_eq!(
                        execution.outcome,
                        expected(value),
                        "{name}/{optimize}/{solution}"
                    ),
                    None => assert_eq!(
                        execution.outcome,
                        Outcome::Rejected,
                        "{name}/{optimize}/{solution}"
                    ),
                }
                executed += 1;
            }
        }
    }
    assert_eq!(executed, cases.len() * 2);
}

#[test]
fn unsupported_statics_remain_rejected() {
    for (label, source, wanted) in [
        (
            "static mut",
            "static mut N: u8 = 1; #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->bool{x == unsafe { N }}",
            // Reading a `static mut` needs `unsafe`, which is refused first.
            "usage of an `unsafe` block",
        ),
        (
            "interior mutability",
            "use core::sync::atomic::{AtomicU8, Ordering}; static N: AtomicU8 = AtomicU8::new(1); #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->bool{x == N.load(Ordering::Relaxed)}",
            "chialisp-oxide:",
        ),
        (
            "Option static",
            "static N: Option<u8> = Some(1); #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->bool{N.is_some()}",
            "chialisp-oxide:",
        ),
        (
            "static holding a reference",
            "static A: u8 = 1; static B: &u8 = &A; #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->bool{x == *B}",
            "chialisp-oxide:",
        ),
    ] {
        let fixture = Fixture::with_sdk_alias("chialisp_oxide");
        fixture.source(source);
        let lowered = fixture.cargo(true);
        let error = String::from_utf8_lossy(&lowered.stderr);
        assert!(!lowered.status.success(), "{label} accepted");
        assert!(
            error.contains(wanted) && !error.contains("internal compiler error"),
            "{label}: {error}"
        );
        assert!(fixture.exports().is_empty(), "{label} emitted artifact");
    }
}
