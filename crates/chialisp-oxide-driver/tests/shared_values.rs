//! Shared references to plain values lower as the referent's value, literal
//! assertion messages are ignored, and `assert_eq!`/`assert_ne!` reject.
//! Native Rust and both CLVM modes must agree on every case; mutable
//! references and formatted messages stay rejected.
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
fn references_messages_and_equality_assertions_match_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/shared_values.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 10);
    // (export, solution, accepted value or None for a program rejection)
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("methods", "(130 5)", Some("(300 500)")),
        ("parameters", "(5 7)", Some("(14 7 6)")),
        ("parameters", "(9 7)", Some("(14 9 10)")),
        ("snapshot", "(3 4)", Some("(3 7)")),
        ("strict", "(1 2)", Some("1")),
        ("strict", "(200 100)", None),
        ("messages", "(3 ())", Some("4")),
        ("messages", "(10 ())", None),
        ("messages", "(3 1)", None),
        ("same_name_call", "(5)", Some("7")),
        ("constants", "(3)", Some("(10 2 9)")),
        ("reference_result", "()", Some("(1 2)")),
        ("borrowed", "(40 (2 1))", Some("42")),
        ("borrowed", "(40 (2 ()))", Some("40")),
        ("borrowed", "(40 (2 2))", None),
        ("borrowed", "(40 2 1)", None),
        ("equal", "(5 5 0x0102)", Some("5")),
        ("equal", "(5 6 0x0102)", None),
        ("equal", "(7 7 0x0102)", None),
        ("equal", "(5 5 0x0103)", None),
        // The strict typed ABI is unchanged by any of this.
        ("equal", "(5 5 0x0102 9)", None),
        ("methods", "(0x000082 5)", None),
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
                    None => {
                        assert_eq!(
                            execution.outcome,
                            Outcome::Rejected,
                            "{name}/{optimize}/{solution}"
                        );
                        assert!(execution.failure.unwrap().is_program_rejection());
                    }
                }
                executed += 1;
            }
        }
    }
    assert_eq!(executed, cases.len() * 2);
}

#[test]
fn mutable_references_and_formatted_messages_remain_rejected_with_advice() {
    for (label, source, needle) in [
        (
            "mutable reference",
            "fn bump(v:&mut u64){*v+=1;} #[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{let mut y=x;bump(&mut y);y}",
            "chialisp-oxide",
        ),
        (
            "interior mutability",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{let c=std::cell::Cell::new(x);let r=&c;r.get()}",
            "chialisp-oxide",
        ),
        (
            "reference to Option",
            "#[chialisp_oxide::puzzle]pub fn puzzle(v:&Option<u8>)->u8{match v{Some(x)=>*x,None=>0}}",
            "chialisp-oxide",
        ),
        (
            "reference inside an array",
            "#[chialisp_oxide::puzzle]pub fn puzzle(x:u64)->u64{let a=[&x,&x];*a[0]}",
            "chialisp-oxide",
        ),
        (
            "reference in a function pointer",
            "fn read(x:&u64)->u64{*x} #[chialisp_oxide::puzzle] pub fn puzzle()->u64{let f:for<'a> fn(&'a u64)->u64=read;f(&7)}",
            "chialisp-oxide",
        ),
        (
            "formatted message",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{assert!(x<9,\"got {x}\");x}",
            "placeholders",
        ),
        (
            "borrowed array iterator",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:[u64;3])->u64{let mut t=0;for x in &a{t+=*x;}t}",
            "integer ranges",
        ),
        (
            "enum carrying data",
            "pub enum Action{Pay(u64),Stop} #[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{let a=if x==0{Action::Stop}else{Action::Pay(x)};match a{Action::Pay(v)=>v,Action::Stop=>0}}",
            "carry no data",
        ),
    ] {
        let fixture = Fixture::with_sdk_alias("chialisp_oxide");
        fixture.source(source);
        let lowered = fixture.cargo(true);
        assert!(!lowered.status.success(), "{label} accepted");
        let error = String::from_utf8_lossy(&lowered.stderr);
        assert!(
            error.contains(needle) && !error.contains("internal compiler error"),
            "{label}: {error}"
        );
        assert!(fixture.exports().is_empty(), "{label} emitted artifact");
    }
}

#[test]
fn assertion_macros_report_the_authors_line_not_the_standard_library() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(
        "#[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{\nassert!(x<9,\"got {x}\");\nx}",
    );
    let lowered = fixture.cargo(true);
    assert!(!lowered.status.success());
    let error = String::from_utf8_lossy(&lowered.stderr);
    let line = error
        .lines()
        .find(|line| line.starts_with("error: chialisp-oxide:"))
        .unwrap_or_else(|| panic!("{error}"));
    assert!(line.contains("src/lib.rs:2:"), "{line}");
    assert!(!line.contains("/rustc/"), "{line}");
}

#[test]
fn a_rejection_also_lists_the_other_unsupported_calls_in_the_puzzle() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(
        "fn helper(a:u64)->u64{a.wrapping_mul(3)}\n#[chialisp_oxide::puzzle] pub fn puzzle(a:u64,b:u64,v:Option<u64>)->u64{\nlet first=a.checked_add(b).unwrap_or(0);\nlet second=v.filter(|x|*x>1).unwrap_or(2);\nlet third=a.pow(2);\nfirst+second+third+helper(b)+a.min(b)}",
    );
    let lowered = fixture.cargo(true);
    assert!(!lowered.status.success());
    let error = String::from_utf8_lossy(&lowered.stderr);
    // The first rejection is reported as before.
    assert!(error.contains("src/lib.rs:3:"), "{error}");
    assert!(error.contains("checked_add` is unsupported"), "{error}");
    // The others follow in source order, including one inside a local helper.
    let note = error
        .split("also calls these functions")
        .nth(1)
        .unwrap_or_else(|| panic!("{error}"));
    let positions: Vec<_> = ["wrapping_mul", "Option::<T>::filter", "::pow"]
        .iter()
        .map(|name| note.find(name).unwrap_or_else(|| panic!("{name}: {note}")))
        .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{note}");
    assert!(
        note.contains("src/lib.rs:1:")
            && note.contains("src/lib.rs:4:")
            && note.contains("src/lib.rs:5:")
    );
    // Admitted calls are not listed, and the first one is not repeated.
    let listed = note.split("= help").next().unwrap();
    for admitted in ["unwrap_or", "::min", "checked_add"] {
        assert!(!listed.contains(admitted), "{admitted}: {listed}");
    }
    assert!(fixture.exports().is_empty());

    // A puzzle with a single problem gets no such note.
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source("#[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u64{a.pow(2)}");
    let lowered = fixture.cargo(true);
    assert!(!lowered.status.success());
    assert!(!String::from_utf8_lossy(&lowered.stderr).contains("also calls these functions"));
}
