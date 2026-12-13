//! Zero-capture closures: direct `f(x)` calls and the closure-taking `Option`
//! and `bool` methods lower to calls of the closure's own function-table
//! entry. Native Rust and both CLVM modes agree, closures run only where Rust
//! runs them, and capturing, stored or generic closures stay rejected.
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
fn closure_calls_match_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/closure_calls.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 3);
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("direct", "(1 2)", Some("(2 3)")),
        ("direct", "(1 100)", None),
        ("methods", "((6))", Some("((18) (2) 6 1 ())")),
        ("methods", "((3))", Some("((9) () 3 () ())")),
        ("methods", "((11))", Some("((33) (7) 11 () 1)")),
        ("methods", "(())", Some("(() () 9 () 1)")),
        ("methods", "(6)", None),
        ("lazy", "(() ())", Some("(() () 1)")),
        ("lazy", "((5) 1)", Some("((5) (7) 10)")),
        ("lazy", "((128) ())", None),
        ("lazy", "((0) 1)", None),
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
fn unsupported_closures_remain_rejected() {
    for (label, source) in [
        (
            "shared capture",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:u8,k:u8)->u8{let f=|v:u8| v+k; f(x)}",
        ),
        (
            "map with a capture",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:Option<u8>,k:u8)->Option<u8>{x.map(|v| v+k)}",
        ),
        (
            "mutating closure",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{let mut n=0u8; let mut f=|v:u8| {n+=v; n}; f(x)}",
        ),
        (
            "closure returned",
            "fn make()->impl Fn(u8)->u8{|v| v+1} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{make()(x)}",
        ),
        (
            "generic callback",
            "fn apply<F:Fn(u8)->u8>(f:F,x:u8)->u8{f(x)} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{apply(|v| v+1, x)}",
        ),
        (
            "other Option method",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:Option<u8>)->u8{x.map_or_else(|| 0, |v| v+1)}",
        ),
    ] {
        let fixture = Fixture::with_sdk_alias("chialisp_oxide");
        fixture.source(source);
        let lowered = fixture.cargo(true);
        assert!(!lowered.status.success(), "{label} accepted");
        let error = String::from_utf8_lossy(&lowered.stderr);
        assert!(
            error.contains("error: chialisp-oxide:") && !error.contains("internal compiler error"),
            "{label}: {error}"
        );
        assert!(fixture.exports().is_empty(), "{label} emitted artifact");
    }
}
