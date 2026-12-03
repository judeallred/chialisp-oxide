//! `min`, `max`, and unsigned `saturating_sub`, `saturating_add` and
//! `abs_diff` lower to the comparison and checked arithmetic that define them.
//! Native Rust and both CLVM modes agree at the type boundaries; every other
//! integer method stays rejected.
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
fn integer_helpers_match_native_rust_at_the_boundaries() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/integer_methods.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 4);
    let max = u64::MAX;
    let near = u64::MAX - 10;
    let top_in = format!("({max} 10)");
    let top_out = format!("(10 {max} {near} {max} {near} {max})");
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("unsigned", "(3 10)", Some("(3 10 () 13 7 7)")),
        ("unsigned", &top_in, Some(&top_out)),
        ("unsigned", "(10 10)", Some("(10 10 () 20 () 10)")),
        ("signed", "(-5 4)", Some("(-5 4 -5)")),
        ("signed", "(-128 127)", Some("(-128 127 -128)")),
        ("narrow", "(250 10)", Some("(255 240 240)")),
        ("narrow", "(10 250)", Some("(255 () 240)")),
        ("narrow", "(255 255)", Some("(255 () ())")),
        ("strict", "(100 50)", Some("150")),
        ("strict", "(150 100)", Some("200")),
        // The operand `a + b` overflows before `min` is applied.
        ("strict", "(200 100)", None),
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
fn other_integer_methods_and_misleading_names_remain_outside_the_set() {
    for (label, source) in [
        (
            "signed saturation",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:i8,b:i8)->i8{a.saturating_sub(b)}",
        ),
        (
            "signed abs_diff",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:i8,b:i8)->u8{a.abs_diff(b)}",
        ),
        (
            "wrapping",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8,b:u8)->u8{a.wrapping_add(b)}",
        ),
        (
            "checked",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8,b:u8)->u8{match a.checked_add(b){Some(v)=>v,None=>0}}",
        ),
        (
            "pow",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{a.pow(2)}",
        ),
        (
            "clamp",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{a.clamp(3,9)}",
        ),
        (
            "min on byte arrays",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:[u8;2],b:[u8;2])->[u8;2]{a.min(b)}",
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
    // A local function that merely shares a helper's name keeps its own body.
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(
        "#[derive(Clone,Copy)] #[repr(transparent)] pub struct W(pub u8); impl W{fn saturating_sub(self,_:W)->W{W(9)} fn min(self,_:W)->W{W(8)}} #[chialisp_oxide::puzzle] pub fn puzzle(a:W,b:W)->(W,W){(a.saturating_sub(b),a.min(b))}",
    );
    let lowered = fixture.cargo(true);
    assert!(
        lowered.status.success(),
        "{}",
        String::from_utf8_lossy(&lowered.stderr)
    );
    let programs = fixture.exports();
    for optimize in [false, true] {
        let code = chialisp_oxide_ir::compile(&programs[0], optimize).unwrap();
        assert_eq!(
            vm::execute(&code, "(1 2)", 1_000_000).unwrap().outcome,
            expected("(9 8)")
        );
    }
}
