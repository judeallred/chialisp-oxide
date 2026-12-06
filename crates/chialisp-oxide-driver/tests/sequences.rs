//! `for` over a fixed array and over an inclusive integer range. Native Rust
//! and both CLVM modes agree; borrowed, reversed, stepped and adapted
//! iterators stay rejected.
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
fn array_and_inclusive_loops_match_native_rust() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/sequences.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 6);
    let top = format!("(({} 1 0))", u64::MAX);
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("sum", "((1 2 3))", Some("6")),
        ("sum", "((0 0 0))", Some("()")),
        ("sum", &top, None),
        ("sum", "((1 2))", None),
        ("bytes", "(0x01020304)", Some("170")),
        ("bytes", "(0x00000000)", Some("()")),
        ("bytes", "(0x010203)", None),
        ("find", "(((1 10) (2 20) (3 30)) 2)", Some("(20 6)")),
        ("find", "(((1 10) (2 20) (3 30)) 9)", Some("(() 6)")),
        ("find", "(((1 10) (1 20) (3 30)) 1)", Some("(10 5)")),
        // The key total overflows u8 after the search has finished.
        ("find", "(((200 10) (2 20) (100 30)) 2)", None),
        ("manual", "(0x070809)", Some("(7 8 9 ())")),
        ("inclusive", "(3 5)", Some("(12 3)")),
        ("inclusive", "(5 5)", Some("(5 1)")),
        ("inclusive", "(6 5)", Some("(() ())")),
        ("inclusive", "(254 255)", Some("(509 2)")),
        ("inclusive", "(255 255)", Some("(255 1)")),
        ("inclusive", "(1 255)", Some("(32640 255)")),
        // 256 items overflow the u8 counter; the range itself never overflows.
        ("inclusive", "(0 255)", None),
        ("signed", "(126)", Some("253")),
        ("signed", "(127)", Some("127")),
        ("signed", "(-128)", Some("-128")),
    ];
    let mut executed = 0;
    for program in &programs {
        let name = program.name.rsplit("::").next().unwrap();
        for optimize in [false, true] {
            let code = chialisp_oxide_ir::compile(program, optimize).unwrap();
            for (_, solution, wanted) in cases.iter().filter(|case| case.0 == name) {
                let execution = vm::execute(&code, solution, 2_000_000_000).unwrap();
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
fn other_iterators_stay_rejected() {
    for (label, source) in [
        (
            "borrowed array",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u8;3])->u8{let mut t=0; for x in &v { t+=*x; } t}",
        ),
        (
            "iter",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u64;3])->u64{let mut t=0; for x in v.iter() { t+=*x; } t}",
        ),
        (
            "sum adapter",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u64;3])->u64{v.into_iter().sum()}",
        ),
        (
            "reversed range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->u8{let mut t=0; for i in (0..n).rev() { t=i; } t}",
        ),
        (
            "stepped range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->u8{let mut t=0; for i in (0..n).step_by(2) { t=i; } t}",
        ),
        (
            "open range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->u8{let mut t=0; for i in 0u8.. { if i==n {break;} t=i; } t}",
        ),
        (
            "inclusive range as a value",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->bool{(0..=9).contains(&n)}",
        ),
        (
            "exported range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->core::ops::RangeInclusive<u8>{0..=n}",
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
