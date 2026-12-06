//! Lossless `From`/`Into` from `bool` and between primitive integers, and
//! `Option::expect`. Native Rust and both CLVM modes agree; lossy, fallible
//! and user-defined conversions stay rejected or keep their own bodies.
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
fn conversions_match_native_rust() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/conversions.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 5);
    let top = format!("(255 -128 {})", u32::MAX);
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("flags", "(1 1)", Some("(2 1 1 10)")),
        ("flags", "(1 ())", Some("(1 1 () ())")),
        ("flags", "(() ())", Some("(() () () ())")),
        // A boolean argument is exactly nil or one.
        ("flags", "(2 1)", None),
        (
            "widen",
            &top,
            Some("(255 -128 79228162495817593515539431425 255 255)"),
        ),
        ("widen", "(() () ())", Some("(() () () () ())")),
        ("widen", "(1 -1 1)", Some("(1 -1 18446744073709551615 1 1)")),
        ("widen", "(256 0 0)", None),
        ("weighted", "(0x0102c8 2)", Some("60000")),
        ("weighted", "(0x0102c8 0)", Some("300")),
        // 255 * 300 overflows u16.
        ("weighted", "(0x0102ff 2)", None),
        ("weighted", "(0x0102c8 3)", None),
        ("tagged", "(0)", Some("(0x63616665 97)")),
        ("tagged", "(1)", Some("(0x0001ff80 128)")),
        ("expected", "(2)", Some("102")),
        ("expected", "(0)", Some("100")),
        ("expected", "(3)", None),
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
fn other_conversions_stay_rejected_and_user_impls_keep_their_bodies() {
    for (label, source) in [
        (
            "bool as",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:bool)->u8{a as u8}",
        ),
        (
            "try_from",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u8{match u8::try_from(a){Ok(v)=>v,Err(_)=>0}}",
        ),
        (
            "isize",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:i8)->i64{let w=isize::from(a); w as i64}",
        ),
        (
            "char",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u32{u32::from(char::from(a))}",
        ),
        (
            "bool to float",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:bool)->u8{let f=f32::from(a); if f>0.5 {1} else {0}}",
        ),
        (
            "integer to bytes",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u32)->[u8;4]{a.to_be_bytes()}",
        ),
        (
            "string literal as a value",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let s=\"text\"; if s.len()==4 {a} else {0}}",
        ),
        (
            "byte-string slice",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let s:&[u8]=b\"text\"; if s.len()==4 {a} else {0}}",
        ),
        (
            "formatted expect message",
            "fn m()->&'static str{\"m\"} #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let o=if a>1{Some(a)}else{None}; o.expect(m())}",
        ),
        (
            "message used elsewhere",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->u8{let m=\"m\"; let o=if a>1{Some(a)}else{None}; let v=o.expect(m); if m.is_empty(){0}else{v}}",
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
    // A local `From` implementation is an ordinary resolved call of its body.
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(
        "#[derive(Clone,Copy)] #[repr(transparent)] pub struct W(pub u64); impl From<u8> for W{fn from(v:u8)->W{W(v as u64+1000)}} #[chialisp_oxide::puzzle] pub fn puzzle(a:u8)->(W,W){(W::from(a),a.into())}",
    );
    let lowered = fixture.cargo(true);
    let error = String::from_utf8_lossy(&lowered.stderr);
    if lowered.status.success() {
        let programs = fixture.exports();
        for optimize in [false, true] {
            let code = chialisp_oxide_ir::compile(&programs[0], optimize).unwrap();
            let execution = vm::execute(&code, "(7)", 20_000_000).unwrap();
            assert_eq!(execution.outcome, expected("(1007 1007)"), "{optimize}");
        }
    } else {
        assert!(
            error.contains("chialisp-oxide") && !error.contains("internal compiler error"),
            "{error}"
        );
    }
}
