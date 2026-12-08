//! A local tuple struct with two or more fields is a record whose fields are
//! a proper list in declaration order, exactly like a struct with named
//! fields. Native Rust and both CLVM modes agree.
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
fn tuple_structs_match_native_rust() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/tuple_structs.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 3);
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("build", "(3 10)", Some("((3 10) 30 13)")),
        ("build", "(() ())", Some("((() ()) () ())")),
        ("flip", "(((1 2) (3 4) ()))", Some("((4 4) (1 2) 1)")),
        ("flip", "(((1 2) (3 4) 1))", Some("((4 4) (1 2) ())")),
        // The updated field overflows u8.
        ("flip", "(((1 2) (255 4) ()))", None),
        // A record is a proper list of exactly its fields.
        ("flip", "(((1 2) (3 4)))", None),
        ("flip", "(((1 2 9) (3 4) ()))", None),
        ("flip", "(((1 . 2) (3 4) ()))", None),
        ("same", "((1 2) (1 2))", Some("1")),
        ("same", "((1 2) (1 3))", Some("()")),
        ("same", "((1 2))", None),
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
fn unit_and_single_field_tuple_structs_keep_their_rules() {
    for (label, source) in [
        (
            "one-field tuple struct without repr(transparent)",
            "#[derive(Clone,Copy)] pub struct W(pub u8); #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let w=W(a); w.0}",
        ),
        (
            "unit struct",
            "#[derive(Clone,Copy)] pub struct U; #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let _u=U; a}",
        ),
        (
            "generic tuple struct",
            "#[derive(Clone,Copy)] pub struct P<T>(pub T, pub T); #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let p=P(a,a); p.0}",
        ),
        (
            "tuple struct holding a reference",
            "pub struct R<'a>(pub &'a u8, pub u8); #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let r=R(&a,a); *r.0}",
        ),
        (
            "constructor used as a function value",
            "#[derive(Clone,Copy)] pub struct P(pub u8, pub u8); #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let f:fn(u8,u8)->P=P; f(a,a).0}",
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
