//! A `usize` local selects a fixed-array element at run time. Native Rust and
//! both CLVM modes agree, including on positions past the end; `usize` stays
//! out of exported signatures.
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
fn runtime_positions_match_native_rust() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/array_indexing.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 6);
    let top = format!("(({} 0 0 0))", u64::MAX);
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("total", "((1 2 3 4))", Some("78")),
        ("total", "((0 0 0 0))", Some("()")),
        // The weighted product overflows u64.
        ("total", &top, None),
        ("total", "((1 2 3))", None),
        ("largest", "(0x040902)", Some("9")),
        ("largest", "(0xc809c9)", Some("201")),
        ("largest", "(0x070707)", Some("7")),
        // A byte array is one atom, not a list of numbers.
        ("largest", "((4 9 2))", None),
        ("pick", "((10 20 30) 0)", Some("10")),
        ("pick", "((10 20 30) 1)", Some("20")),
        ("pick", "((10 20 30) 2)", Some("30")),
        ("pick", "((10 20 30) 3)", None),
        ("pick", "((10 20 30) 255)", None),
        ("pick", "((10 20 30) 0x0001)", None),
        ("forwarded", "((8 9) 0x8007)", Some("(9 9 7)")),
        ("forwarded", "((8 9) 0x0780)", Some("(9 9 128)")),
        ("position", "((5 6 7 6) 6)", Some("1")),
        ("position", "((5 6 7 6) 5)", Some("()")),
        ("position", "((5 6 7 6) 9)", Some("4")),
        ("record", "(((1 0x0203) (4 0x0506)) 0)", Some("(1 0x0203)")),
        ("record", "(((1 0x0203) (4 0x0506)) 1)", Some("(4 0x0506)")),
        ("record", "(((1 0x0203) (4 0x0506)) 2)", None),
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
fn usize_stays_out_of_signatures_and_other_index_forms_stay_rejected() {
    for (label, source) in [
        (
            "usize parameter",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u8;2],i:usize)->u8{v[i]}",
        ),
        (
            "usize result",
            "#[chialisp_oxide::puzzle] pub fn puzzle(i:u8)->usize{i as usize}",
        ),
        (
            "usize inside a parameter",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:(u8,usize))->u8{v.0}",
        ),
        (
            "isize",
            "#[chialisp_oxide::puzzle] pub fn puzzle(i:u8)->u8{let j=i as isize; j as u8}",
        ),
        (
            "slice index",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u8;3],i:u8)->u8{let s:&[u8]=&v; s[i as usize]}",
        ),
        (
            "range index",
            "#[chialisp_oxide::puzzle] pub fn puzzle(v:[u8;3])->u8{let s=&v[0..2]; s[0]}",
        ),
        (
            "indexed write",
            "#[chialisp_oxide::puzzle] pub fn puzzle(mut v:[u8;3],i:u8)->[u8;3]{v[i as usize]=1; v}",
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
