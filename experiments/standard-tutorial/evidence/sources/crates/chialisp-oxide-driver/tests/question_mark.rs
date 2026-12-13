//! `?` on `Option` lowers to the existing optional inspection nodes: the
//! `ControlFlow` temporary holds the same optional value and the residual is
//! `None`. Native Rust and both CLVM modes agree, and `?` on other types stays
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
fn question_mark_matches_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/question_mark.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 5);
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("sum", "((2) (3))", Some("(5)")),
        ("sum", "(() (3))", Some("()")),
        ("sum", "((2) ())", Some("()")),
        // Checked addition after both `?` still rejects on overflow.
        ("sum", "((200) (100))", None),
        // The optional ABI is unchanged: a bare value is not `Some`.
        ("sum", "(2 (3))", None),
        ("pair", "(((4 1)) 9)", Some("8")),
        ("pair", "(((4 ())) 9)", Some("9")),
        ("pair", "(() 9)", Some("9")),
        ("direct", "((5) 1)", Some("(6)")),
        ("direct", "(() 250)", Some("()")),
        ("direct", "((250) 10)", None),
        ("loop_exit", "(0x010203 5)", Some("(6)")),
        ("loop_exit", "(0x010703 5)", Some("()")),
        ("then_some", "(1 1 2)", Some("(3)")),
        ("then_some", "(() 1 2)", Some("()")),
        // The argument overflows before then_some chooses.
        ("then_some", "(() 200 100)", None),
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
fn question_mark_on_other_types_remains_rejected() {
    for (label, source) in [
        (
            "Result",
            "fn inner(v:Result<u8,u8>)->Result<u8,u8>{let x=v?;Ok(x)} #[chialisp_oxide::puzzle] pub fn puzzle(v:u8)->u8{match inner(Ok(v)){Ok(x)=>x,Err(e)=>e}}",
        ),
        (
            "bool::then with a capturing closure",
            "#[chialisp_oxide::puzzle] pub fn puzzle(x:bool,k:u8)->Option<u8>{x.then(|| k)}",
        ),
        (
            "map with a capturing closure",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:Option<u8>,k:u8)->Option<u8>{v.map(|x|x+k)}",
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
