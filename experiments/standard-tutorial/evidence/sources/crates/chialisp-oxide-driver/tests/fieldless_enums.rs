//! Fieldless local enums lower as their variant index in one unsigned byte.
//! Native Rust and both CLVM modes agree; a solution value that names no
//! variant is rejected at the export boundary; everything outside the closed
//! profile stays rejected.
mod support;
#[path = "support/vm.rs"]
mod vm;
use chialisp_oxide_backend_experiment::Outcome;
use chialisp_oxide_ir::Type;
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
fn enum_values_match_native_rust_and_unknown_variants_reject_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/fieldless_enums.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 6);
    let byte = Type::Int {
        bits: 8,
        signed: false,
    };
    // (export, solution, accepted value or None for a program rejection)
    let cases: &[(&str, &str, Option<&str>)] = &[
        ("escrow", "(0 0 5)", Some("(2 0x5e 5)")),
        ("escrow", "(1 1 5)", Some("(1 0x00b0 5)")),
        ("escrow", "(2 0 5)", Some("(2 0x00b0 5)")),
        // One past the last variant of each enum, and far past it.
        ("escrow", "(3 0 5)", None),
        ("escrow", "(0 2 5)", None),
        ("escrow", "(255 0 5)", None),
        // The strict byte ABI is unchanged: padded, negative, wide, non-atom.
        ("escrow", "(0x0001 0 5)", None),
        ("escrow", "(-1 0 5)", None),
        ("escrow", "(256 0 5)", None),
        ("escrow", "((1) 0 5)", None),
        ("escrow", "(0 0)", None),
        ("roundtrip", "(0 ())", Some("(() 1 ())")),
        ("roundtrip", "(2 1)", Some("(1 2 1)")),
        ("roundtrip", "(1 ())", Some("(1 () ())")),
        ("roundtrip", "(3 ())", None),
        ("unused", "(1 2 9)", Some("9")),
        ("unused", "(2 2 9)", None),
        ("unused", "(1 3 9)", None),
        ("recursive", "(0)", Some("()")),
        ("recursive", "(1)", Some("1")),
        ("recursive", "(2)", None),
        ("equality", "(1 1)", Some("(1 () 2)")),
        ("equality", "(() 1)", Some("(() 1 1)")),
        ("equality", "(2 ())", Some("(() 1 ())")),
        ("equality", "(3 1)", None),
        ("single", "(() 1)", Some("(() 1)")),
        ("single", "(1 1)", None),
        ("single", "(() 2)", None),
    ];
    let mut executed = 0;
    for program in &programs {
        let name = program.name.rsplit("::").next().unwrap();
        if name == "escrow" {
            assert_eq!(program.parameters[0].ty, byte);
            assert_eq!(program.parameters[1].ty, byte);
        }
        if name == "roundtrip" {
            assert_eq!(
                program.result,
                Type::Tuple {
                    items: vec![byte.clone(), byte.clone(), Type::Bool]
                }
            );
        }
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
fn enums_outside_the_fieldless_profile_remain_rejected() {
    for (label, source, needle) in [
        (
            "data-carrying enum",
            "pub enum Action{Pay(u64),Stop} #[chialisp_oxide::puzzle] pub fn puzzle(x:u64)->u64{let a=if x==0{Action::Stop}else{Action::Pay(x)};match a{Action::Pay(v)=>v,Action::Stop=>0}}",
            "chialisp-oxide",
        ),
        (
            "enum inside an exported tuple",
            "#[derive(Clone,Copy)] pub enum Side{Left,Right} #[chialisp_oxide::puzzle] pub fn puzzle(v:(Side,u8))->u8{match v.0{Side::Left=>v.1,Side::Right=>0}}",
            "pass the enum as its own parameter",
        ),
        (
            "enum inside an exported Option",
            "#[derive(Clone,Copy)] pub enum Side{Left,Right} #[chialisp_oxide::puzzle] pub fn puzzle(v:Option<Side>)->u8{match v{Some(Side::Left)=>1,Some(Side::Right)=>2,None=>0}}",
            "chialisp-oxide",
        ),
        (
            "explicit discriminants that differ from the index",
            "#[derive(Clone,Copy)] pub enum Side{Left=1,Right=2} #[chialisp_oxide::puzzle] pub fn puzzle(v:Side)->u8{match v{Side::Left=>1,Side::Right=>2}}",
            "chialisp-oxide",
        ),
        (
            "explicit integer representation",
            "#[derive(Clone,Copy)] #[repr(u8)] pub enum Side{Left,Right} #[chialisp_oxide::puzzle] pub fn puzzle(v:Side)->u8{match v{Side::Left=>1,Side::Right=>2}}",
            "chialisp-oxide",
        ),
        (
            "generic enum",
            "#[derive(Clone,Copy)] pub enum Tag<T>{A,B,_P(core::marker::PhantomData<T>)} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{let t:Tag<u8>=if x==0{Tag::A}else{Tag::B};match t{Tag::A=>1,_=>2}}",
            "chialisp-oxide",
        ),
        (
            "macro-generated enum",
            "macro_rules! make{()=>{#[derive(Clone,Copy)] pub enum Side{Left,Right}}} make!(); #[chialisp_oxide::puzzle] pub fn puzzle(v:Side)->u8{match v{Side::Left=>1,Side::Right=>2}}",
            "chialisp-oxide",
        ),
        (
            "enum with Drop",
            "pub enum Side{Left,Right} impl Drop for Side{fn drop(&mut self){}} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{let s=if x==0{Side::Left}else{Side::Right};match s{Side::Left=>1,Side::Right=>2}}",
            "chialisp-oxide",
        ),
        (
            "enum to integer cast",
            "#[derive(Clone,Copy)] pub enum Side{Left,Right} #[chialisp_oxide::puzzle] pub fn puzzle(v:Side)->u8{v as u8}",
            "chialisp-oxide",
        ),
        (
            "derived inequality",
            "#[derive(Clone,Copy,PartialEq)] pub enum Side{Left,Right} #[chialisp_oxide::puzzle] pub fn puzzle(v:Side)->bool{v!=Side::Left}",
            "!(a == b)",
        ),
        (
            "enum field in a record",
            "#[derive(Clone,Copy)] pub enum Side{Left,Right} #[derive(Clone,Copy)] pub struct Step{side:Side,amount:u8} #[chialisp_oxide::puzzle] pub fn puzzle(x:u8)->u8{let s=Step{side:Side::Left,amount:x};match s.side{Side::Left=>s.amount,Side::Right=>0}}",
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
