//! `is_some`, `is_none`, `unwrap_or` and `unwrap` lower to the existing
//! optional inspection nodes. Native Rust and both CLVM modes agree, `unwrap`
//! on `None` rejects, and the strict optional ABI is unchanged.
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
fn option_methods_match_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/option_methods.rs"));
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
        ("inputs", "((5) (9))", Some("(1 () 5 9)")),
        ("inputs", "(() (9))", Some("(() () 7 9)")),
        // `unwrap` on None rejects.
        ("inputs", "((5) ())", None),
        // The optional ABI is unchanged: a bare value is not `Some`.
        ("inputs", "(5 (9))", None),
        ("inputs", "((5 6) (9))", None),
        ("locals", "(1 4 ((3 1)))", Some("(1 1 3 ())")),
        ("locals", "(() 4 ())", Some("(() 4 9 1)")),
        ("strict", "((2) 1 2)", Some("2")),
        ("strict", "(() 1 2)", Some("3")),
        // The fallback argument overflows before `unwrap_or` chooses.
        ("strict", "((2) 200 100)", None),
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
fn other_option_methods_and_option_references_remain_rejected() {
    for (label, source) in [
        (
            "map",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->Option<u8>{v.map(|x|x+1)}",
        ),
        (
            // A literal message works (tests/conversions.rs); a computed one does not.
            "expect with a computed message",
            "fn m()->&'static str{\"needed\"} #[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->u8{v.expect(m())}",
        ),
        (
            "unwrap_or_else",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->u8{v.unwrap_or_else(||3)}",
        ),
        (
            "unwrap_or_default",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->u8{v.unwrap_or_default()}",
        ),
        (
            "question mark",
            "fn inner(v:Option<u8>)->Option<u8>{let x=v?;Some(x)} #[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->Option<u8>{inner(v)}",
        ),
        (
            "stored reference",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->bool{let r=&v;let s=r;s.is_some()}",
        ),
        (
            "reference parameter",
            "fn has(v:&Option<u8>)->bool{v.is_some()} #[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>)->bool{has(&v)}",
        ),
    ] {
        let fixture = Fixture::with_sdk_alias("chialisp_oxide");
        fixture.source(source);
        let lowered = fixture.cargo(true);
        assert!(!lowered.status.success(), "{label} accepted");
        let error = String::from_utf8_lossy(&lowered.stderr);
        assert!(
            error.contains("chialisp-oxide") && !error.contains("internal compiler error"),
            "{label}: {error}"
        );
        assert!(fixture.exports().is_empty(), "{label} emitted artifact");
    }
}
