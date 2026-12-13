//! Records may hold a standard `Option` field. The record is its proper list of
//! fields and the field keeps the reviewed optional encoding. Native Rust and
//! both CLVM modes agree, the field ABI stays strict, and references inside
//! the field or Option fields in constants stay rejected. Match guards may
//! read a `Some` payload: the guard's shared borrow lowers as the payload.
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
fn option_fields_matches_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/option_fields.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 4);
    let cases: &[(&str, &str, Option<&str>)] = &[
        // A record is its proper list of fields; Some is a one-element list.
        ("price", "((10 (3)))", Some("(7 (7))")),
        ("price", "((10 ()))", Some("(10 ())")),
        // Checked subtraction still rejects.
        ("price", "((1 (2)))", None),
        // The optional field ABI is strict: a bare value is not Some.
        ("price", "((10 3))", None),
        ("price", "((10 (3 4)))", None),
        ("price", "((10))", None),
        ("update", "(5 ())", Some("(5 (1))")),
        ("update", "(5 1)", Some("(5 ())")),
        ("tuple_field", "((4) 1)", Some("4")),
        ("tuple_field", "((4) ())", Some("1")),
        ("tuple_field", "(() 1)", Some("0")),
        ("guarded", "((5) ((9) 2))", Some("(5 7)")),
        ("guarded", "((2) ((1) 2))", Some("(1 2)")),
        ("guarded", "(() (() 4))", Some("(0 4)")),
        ("guarded", "(5 (() 4))", None),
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
fn unsupported_record_fields_remain_rejected() {
    for (label, source) in [
        (
            "reference inside an Option field",
            "pub struct S{a:Option<&'static u8>,b:u8} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{let s=S{a:None,b:x}; s.b}",
        ),
        (
            "Option field in a constant",
            "pub struct S{a:Option<u8>,b:u8} const C:S=S{a:Some(1),b:2}; #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{C.b + x}",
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
