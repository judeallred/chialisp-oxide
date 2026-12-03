//! A trait method call that rustc resolves to one concrete implementation in
//! this crate or the SDK is an ordinary call of that function: derived
//! equality, local traits and operator overloading run their real bodies.
//! Default methods, generic implementations and dynamic dispatch stay rejected.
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
fn resolved_trait_methods_run_their_real_bodies_in_both_modes() {
    let fixture = Fixture::with_sdk_alias("chialisp_oxide");
    fixture.source(include_str!("fixtures/trait_calls.rs"));
    native(&fixture);
    let output = fixture.cargo(true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let programs = fixture.exports();
    assert_eq!(programs.len(), 4);
    let home = format!("0x{}", "42".repeat(32));
    let away = format!("0x{}", "41".repeat(32));
    let sdk_same = format!("({home} 7)");
    let sdk_other = format!("({away} 8)");
    let max = u64::MAX;
    let overflow = format!("({max} 1 2)");
    let cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("derived", "(() 100 100 0x0102)", Some("(1 1)")),
        ("derived", "(40 100 110 0x0102)", Some("(() ())")),
        ("sdk", &sdk_same, Some("(1 1)")),
        ("sdk", &sdk_other, Some("(() ())")),
        ("methods", "(40 100 110)", Some("(1 20)")),
        ("methods", "(() 100 109)", Some("(() ())")),
        // The hand-written `eq` compares parity, not bytes.
        ("custom", "(3 5 10)", Some("(1 ())")),
        ("custom", "(3 4 100)", Some("(() 3)")),
        // The callee's checked multiplication overflows.
        ("custom", &overflow, None),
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
fn unresolved_generic_and_foreign_trait_calls_remain_rejected() {
    for (label, source) in [
        (
            "default method",
            "pub trait Fee{fn rate(self)->u64; fn fee(self,a:u64)->u64 where Self:Sized{a*self.rate()/100}} #[derive(Clone,Copy)] pub struct Flat; impl Fee for Flat{fn rate(self)->u64{2}} #[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u64{Flat.fee(a)}",
        ),
        (
            "inequality through the core default",
            "#[derive(Clone,Copy,PartialEq)] #[repr(transparent)] pub struct S(pub u64); #[chialisp_oxide::puzzle] pub fn puzzle(a:u64,b:u64)->bool{S(a)!=S(b)}",
        ),
        (
            "generic implementation",
            "pub trait Twice{fn twice(self)->u64;} #[derive(Clone,Copy)] #[repr(transparent)] pub struct W<T>(pub T); impl<T:Into<u64>> Twice for W<T>{fn twice(self)->u64{self.0.into()*2}} #[chialisp_oxide::puzzle] pub fn puzzle(a:u32)->u64{W(a).twice()}",
        ),
        (
            "generic caller",
            "pub trait Rate{fn rate(self)->u64;} #[derive(Clone,Copy)] pub struct Flat; impl Rate for Flat{fn rate(self)->u64{2}} fn apply<R:Rate>(r:R,a:u64)->u64{a*r.rate()} #[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u64{apply(Flat,a)}",
        ),
        (
            "dynamic dispatch",
            "pub trait Rate{fn rate(&self)->u64;} pub struct Flat; impl Rate for Flat{fn rate(&self)->u64{2}} #[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u64{let r:&dyn Rate=&Flat;a*r.rate()}",
        ),
        (
            "core implementation on a library type",
            "#[chialisp_oxide::puzzle] pub fn puzzle(a:u64,b:u64)->core::cmp::Ordering{core::cmp::Ord::cmp(&a,&b)}",
        ),
        (
            "core Clone",
            "#[derive(Clone)] pub struct S{v:u64} #[chialisp_oxide::puzzle] pub fn puzzle(a:u64)->u64{let s=S{v:a};let t=s.clone();t.v+s.v}",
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
