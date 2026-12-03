---
title: Test a multi-coin spend in Rust
description: Spend two coins locked by two exports in one bundle through the simulator, from an ordinary Rust test.
---

**WIP prototype. Not ready for use. Do not use for real funds or production puzzles.**

`cargo chialisp-oxide spend` covers one puzzle coin, optionally curried and
with a plain funding coin. When a spend needs two of your puzzles in the same
bundle, write an ordinary Rust test against
[chia-wallet-sdk](https://github.com/xch-dev/chia-wallet-sdk)'s simulator. The
puzzles below and the same sequence of simulator calls are compiled and run by
the repository's own test,
[`tools/chialisp-oxide-tools/tests/two_coins.rs`](https://github.com/judeallred/chialisp-oxide/blob/main/tools/chialisp-oxide-tools/tests/two_coins.rs);
the listings here are arranged for a test inside your own puzzle package and
are not compiled separately.

## The puzzles

A controller coin announces that a payment may proceed. A vault coin pays only
in a bundle where that exact controller coin made the announcement. Neither
puzzle asks for a signature: the example is about coordinating two spends, not
about who may start them.

```rust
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
```

`coin_announcement_id(controller, GO)` hashes the controller's coin ID with the
message, which is what consensus compares. The vault takes the controller's
coin ID from its solution, so the solution is untrusted input: a wrong ID makes
the assertion fail instead of redirecting funds.

## Test dependencies

Add these to the puzzle package's `Cargo.toml`. They are host-side test
dependencies; nothing here is compiled to CLVM. Pin the two repository crates
to the same commit as your `chialisp-oxide` dependency.

```toml
[dev-dependencies]
chialisp-oxide-simulator = { git = "https://github.com/judeallred/chialisp-oxide", rev = "<same commit>" }
chialisp-oxide-backend-experiment = { git = "https://github.com/judeallred/chialisp-oxide", rev = "<same commit>" }
chia-bls = "=0.36.1"
chia-protocol = "=0.36.1"
chia-sdk-test = { version = "=0.36.0", default-features = false }
hex = "0.4"
serde_json = "1"
```

## Build inside the test

The test asks the real launcher for a fresh bundle and reads each export's
serialized CLVM from its manifest, so it can never run a stale artifact.

```rust
fn compiled(exports: &[&str]) -> Vec<Vec<u8>> {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/oxide-test");
    let status = std::process::Command::new("cargo")
        .args(["chialisp-oxide", "build", "--quiet", "--output-dir"])
        .arg(&output)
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
            let entry = manifest["entries"].as_array().unwrap().iter()
                .find(|entry| entry["entry"].as_str()
                    .is_some_and(|name| name.ends_with(&format!("::{wanted}"))))
                .unwrap_or_else(|| panic!("no export named {wanted}"));
            let file = manifest_path.parent().unwrap().join(entry["clvm"].as_str().unwrap());
            hex::decode(std::fs::read_to_string(file).unwrap().trim()).unwrap()
        })
        .collect()
}
```

## Spend both coins in one bundle

```rust
use chia_bls::Signature;
use chia_protocol::SpendBundle;
use chia_sdk_test::{Simulator, SimulatorError};
use chialisp_oxide_backend_experiment::assemble_value;
use chialisp_oxide_simulator as simulator;

#[test]
fn two_puzzle_coins_coordinate_through_an_announcement() {
    let programs = compiled(&["controller", "vault"]);
    let (controller, vault) = (&programs[0], &programs[1]);

    let mut ledger = Simulator::new();
    let controller_coin = simulator::create_coin(&mut ledger, controller, 1).unwrap();
    let vault_coin = simulator::create_coin(&mut ledger, vault, 1000).unwrap();
    // The vault's solution names the controller coin; `()` is 0x80.
    let vault_solution =
        assemble_value(&format!("(0x{})", hex::encode(controller_coin.coin_id()))).unwrap();
    let controller_spend = simulator::coin_spend(controller_coin, controller, &[0x80]).unwrap();
    let vault_spend = simulator::coin_spend(vault_coin, vault, &vault_solution).unwrap();

    ledger
        .new_transaction(SpendBundle::new(
            vec![controller_spend, vault_spend.clone()],
            Signature::default(),
        ))
        .expect("the coordinated bundle is valid");
    let children = ledger.children(vault_coin.coin_id());
    assert_eq!(children[0].coin.amount, 1000);

    // On a fresh ledger, the vault alone is rejected by consensus.
    let mut ledger = Simulator::new();
    let lone_vault = simulator::create_coin(&mut ledger, vault, 1000).unwrap();
    let lone = simulator::coin_spend(lone_vault, vault, &vault_solution).unwrap();
    let alone = ledger.new_transaction(SpendBundle::new(vec![lone], Signature::default()));
    assert!(matches!(alone, Err(SimulatorError::Validation(_))));
}
```

`simulator::coin_spend` refuses a reveal that does not hash to the coin's
puzzle hash, so a mismatch between the coin and the program is caught before
validation. For a signed spend, build the aggregate with
`simulator::partial_aggregate_signature(&spends, &keys)` and pass it instead of
`Signature::default()`; a missing key then shows the real
`BadAggregateSignature` rejection.

## What this does and does not show

The accepted bundle and the two rejections are consensus results for these
exact compiled programs in the SDK simulator. They are not a statement about
mainnet fees, mempool behavior or any puzzle other than the two shown. A VM
resource failure is inconclusive and must never be read as a policy rejection.
Singletons, CATs and other layered puzzles need the corresponding SDK layers
around your export, as in the
[CAT TAIL tutorial](/chialisp-oxide/tutorials/cat-genesis-tail/).
