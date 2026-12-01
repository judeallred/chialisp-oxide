//! Record which source revision this launcher was built from, so that
//! `cargo chialisp-oxide new` can pin a matching SDK dependency.
use std::{path::Path, process::Command};

fn main() {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("Cargo manifest directory");
    let revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&manifest_dir)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .unwrap_or_default();
    println!("cargo:rustc-env=CHIALISP_OXIDE_SOURCE_REVISION={revision}");
    println!("cargo:rerun-if-changed=build.rs");
    // Rebuild when the checked-out commit changes, where a normal checkout exists.
    let head = Path::new(&manifest_dir).join("../../.git/HEAD");
    if head.is_file() {
        println!("cargo:rerun-if-changed={}", head.display());
    }
}
