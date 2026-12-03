//! `while` and `loop` lower to recursive runtime functions over live locals.
//! Native Rust and both CLVM modes agree; an unbounded loop exhausts the VM
//! budget (inconclusive, never a rejection). `for` works over integer ranges;
//! other iterators stay closed.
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
fn loops_match_native_rust_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/loops_supported.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 10);
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("sum_to", "(())", Some("()")),
        ("sum_to", "(4)", Some("10")),
        ("sum_to", "(100)", Some("5050")),
        ("collatz", "(6 20)", Some("(1 8)")),
        ("collatz", "(1 ())", Some("(1 ())")),
        // The assertion inside the loop body rejects.
        ("collatz", "(27 20)", None),
        ("nested", "(3 2)", Some("1063")),
        ("nested", "(() 9)", Some("1000")),
        ("first_multiple", "(3 6 5)", Some("17")),
        ("first_multiple", "(7 249 5)", Some("5")),
        ("helper", "(100 7 3)", Some("(79 93)")),
        // Checked subtraction inside the helper's loop overflows.
        ("helper", "(10 7 2)", None),
        ("sequential", "(3)", Some("306")),
        ("range_sum", "(() 5)", Some("10")),
        ("range_sum", "(7 7)", Some("()")),
        ("range_sum", "(9 2)", Some("()")),
        ("grid", "(2 2 5)", Some("32")),
        ("manual", "(1)", Some("(10 ())")),
        ("manual", "(5)", Some("(10 11)")),
        ("edges", "(250 -2)", Some("(5 ())")),
        ("edges", "(255 3)", Some("(() ())")),
        // The strict ABI is unchanged.
        ("sum_to", "(0x0004)", None),
        ("sum_to", "(4 5)", None),
    ];
    let mut executed = 0;
    for program in &programs {
        let name = program.name.rsplit("::").next().unwrap();
        assert!(
            name == "manual" || program.functions.len() >= 2,
            "{name} must use a loop function"
        );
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
            if name == "sum_to" {
                // Far more iterations than the budget allows: a resource
                // failure, which must never be reported as a rejection.
                // The test VM helper refuses inconclusive runs, so ask the
                // backend directly.
                let starved =
                    chialisp_oxide_backend_experiment::execute(&code, "(100000000)", 2_000_000)
                        .unwrap();
                assert_eq!(starved.outcome, Outcome::Inconclusive, "{optimize}");
                assert!(!starved.failure.unwrap().is_program_rejection());
            }
        }
    }
    assert_eq!(executed, cases.len() * 2);
}

#[test]
fn iterator_loops_and_mutable_borrows_in_loops_remain_rejected() {
    for (label, source, needle) in [
        (
            "array iterator",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:[u64;3])->u64{let mut t=0;for x in a{t+=x;}t}",
            "chialisp-oxide",
        ),
        (
            "inclusive range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u64)->u64{let mut t=0;for i in 0..=n{t+=i;}t}",
            "chialisp-oxide",
        ),
        (
            "reversed range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u64)->u64{let mut t=0;for i in (0..n).rev(){t+=i;}t}",
            "chialisp-oxide",
        ),
        (
            "usize range",
            "#[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->u64{let mut t=0u64;for i in 0..(n as usize){t+=i as u64;}t}",
            "chialisp-oxide",
        ),
        (
            "iterator chain",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:[u64;3])->u64{a.iter().sum()}",
            "chialisp-oxide",
        ),
        (
            "mutable reference updated in a loop",
            "fn bump(v:&mut u64){*v+=1;} #[chialisp_oxide::puzzle] pub fn puzzle(n:u8)->u64{let mut t=0u64;let mut i=0u8;while i<n{bump(&mut t);i+=1;}t}",
            "chialisp-oxide",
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
