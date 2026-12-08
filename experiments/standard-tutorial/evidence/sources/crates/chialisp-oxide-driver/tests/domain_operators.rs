//! `<`, `<=`, `>`, `>=`, `+` and `-` on the SDK's `Amount`, and ordering on
//! `Timestamp`, compile from the SDK's own implementations. Native Rust and
//! both CLVM modes agree; overflow and underflow reject.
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
fn domain_operators_match_native_rust() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/domain_operators.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 3);
    let top = format!("({} 1)", u64::MAX);
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("compare", "(3 5)", Some("(1 1 () () 1)")),
        ("compare", "(700 700)", Some("(() 1 () 1 ())")),
        ("compare", "(601 600)", Some("(() () 1 1 ())")),
        ("compare", &top, Some("(() () 1 1 ())")),
        ("compare", "(-1 5)", None),
        ("split", "(1000 600)", Some("(395 605)")),
        ("split", "(605 600)", Some("(() 605)")),
        // The change would be negative.
        ("split", "(604 600)", None),
        ("split", "(1000 601)", None),
        ("open", "(1700000000 1700000001)", Some("1")),
        ("open", "(1700000001 1700000001)", Some("()")),
        ("open", "(1699999999 1700000001)", Some("()")),
        ("open", "(1700000000 1700000000)", None),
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
