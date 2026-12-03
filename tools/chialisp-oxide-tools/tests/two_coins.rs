//! The template from the "Test a multi-coin spend in Rust" documentation page,
//! kept here so that it is compiled and run: two coins locked by two exports
//! of one library are spent in a single bundle, coordinated by an
//! announcement, and consensus rejects either half on its own.
use chia_bls::Signature;
use chia_protocol::SpendBundle;
use chia_sdk_test::{Simulator, SimulatorError};
use chialisp_oxide_backend_experiment::assemble_value;
use chialisp_oxide_simulator as simulator;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const LIBRARY: &str = r#"
use chialisp_oxide::{
    Amount, AssertCoinAnnouncement, AssertMyAmount, CoinId, CreateCoin,
    CreateCoinAnnouncement, Message32, PuzzleHash, assert_coin_announcement,
    assert_my_amount, coin_announcement_id, create_coin, create_coin_announcement,
};

const GO: Message32 = Message32([0x60; 32]);
const RECIPIENT: PuzzleHash = PuzzleHash([0x42; 32]);

/// The controller coin announces that the payment may proceed.
#[chialisp_oxide::puzzle]
pub fn controller() -> (AssertMyAmount, CreateCoinAnnouncement) {
    (assert_my_amount(Amount::from_mojos(1)), create_coin_announcement(GO))
}

/// The vault pays only in a bundle where that controller coin announced it.
#[chialisp_oxide::puzzle]
pub fn vault(controller: CoinId) -> (AssertCoinAnnouncement, CreateCoin) {
    (
        assert_coin_announcement(coin_announcement_id(controller, GO)),
        create_coin(RECIPIENT, Amount::from_mojos(1000)),
    )
}
"#;

/// Build the library with the real launcher and return each export's CLVM.
fn compiled(package: &Path, target: &Path, exports: &[&str]) -> Vec<Vec<u8>> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug");
    let output = target.join("bundle");
    let status = Command::new(workspace.join("cargo-chialisp-oxide"))
        .args([
            "chialisp-oxide",
            "build",
            "--offline",
            "--quiet",
            "--output-dir",
        ])
        .arg(&output)
        .current_dir(package)
        .env("CARGO_TARGET_DIR", target)
        .env(
            "CHIALISP_OXIDE_DRIVER",
            workspace.join("chialisp-oxide-driver"),
        )
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .status()
        .expect("run cargo chialisp-oxide build");
    assert!(status.success(), "the puzzle library must build");
    let pointer: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output.join("latest.json")).unwrap()).unwrap();
    let manifest_path = output.join(pointer["manifest"].as_str().unwrap());
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    exports
        .iter()
        .map(|wanted| {
            let entry = manifest["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| {
                    entry["entry"]
                        .as_str()
                        .is_some_and(|name| name.ends_with(&format!("::{wanted}")))
                })
                .unwrap_or_else(|| panic!("no export named {wanted}"));
            let file = manifest_path
                .parent()
                .unwrap()
                .join(entry["clvm"].as_str().unwrap());
            hex::decode(std::fs::read_to_string(file).unwrap().trim()).unwrap()
        })
        .collect()
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn two_puzzle_coins_coordinate_through_an_announcement() {
    // Create an ordinary puzzle package outside the workspace.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = Scratch(
        std::env::temp_dir().join(format!("chialisp-oxide-two-coins-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&scratch.0);
    std::fs::create_dir_all(&scratch.0).unwrap();
    let target = scratch.0.join("target");
    let created = Command::new(env!("CARGO_BIN_EXE_chialisp-oxide-tools"))
        .args(["new", "pair", "--sdk-path"])
        .arg(root.join("crates/chialisp-oxide"))
        .current_dir(&scratch.0)
        .status()
        .unwrap();
    assert!(created.success());
    let package = scratch.0.join("pair");
    std::fs::write(package.join("src/lib.rs"), LIBRARY).unwrap();

    let programs = compiled(&package, &target, &["controller", "vault"]);
    let (controller, vault) = (&programs[0], &programs[1]);

    // Fund one coin per puzzle. The vault's solution names the controller coin.
    let fund = |ledger: &mut Simulator| {
        let controller_coin = simulator::create_coin(ledger, controller, 1).unwrap();
        let vault_coin = simulator::create_coin(ledger, vault, 1000).unwrap();
        let vault_solution =
            assemble_value(&format!("(0x{})", hex::encode(controller_coin.coin_id()))).unwrap();
        (
            simulator::coin_spend(controller_coin, controller, &[0x80]).unwrap(),
            simulator::coin_spend(vault_coin, vault, &vault_solution).unwrap(),
            vault_coin,
        )
    };

    // Both coins in one bundle: accepted, and the vault's payment exists.
    let mut ledger = Simulator::new();
    let (controller_spend, vault_spend, vault_coin) = fund(&mut ledger);
    ledger
        .new_transaction(SpendBundle::new(
            vec![controller_spend, vault_spend],
            Signature::default(),
        ))
        .expect("the coordinated bundle is valid");
    let children = ledger.children(vault_coin.coin_id());
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].coin.amount, 1000);
    assert_eq!(children[0].coin.puzzle_hash, [0x42; 32].into());

    // The vault alone: nobody made the announcement it asserts.
    let mut ledger = Simulator::new();
    let (_, vault_spend, _) = fund(&mut ledger);
    let alone = ledger.new_transaction(SpendBundle::new(vec![vault_spend], Signature::default()));
    assert!(
        matches!(alone, Err(SimulatorError::Validation(_))),
        "the vault must not be spendable without the controller: {alone:?}"
    );

    // Naming a different controller coin: the announcement does not match.
    let mut ledger = Simulator::new();
    let (controller_spend, vault_spend, _) = fund(&mut ledger);
    let wrong_solution = assemble_value(&format!("(0x{})", "11".repeat(32))).unwrap();
    let wrong = simulator::coin_spend(vault_spend.coin, vault, &wrong_solution).unwrap();
    let mismatched = ledger.new_transaction(SpendBundle::new(
        vec![controller_spend, wrong],
        Signature::default(),
    ));
    assert!(matches!(mismatched, Err(SimulatorError::Validation(_))));
}
