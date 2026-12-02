---
title: Try the Cargo authoring prototype
description: Use an ordinary Cargo package, the unpublished SDK, native tests, and annotated CLVM exports in the WIP prototype.
---

**WIP prototype. Not ready for use. Do not use for real funds or production puzzles.**

You will install the tools, create a small Cargo library with one puzzle, run
its native tests, execute the compiled CLVM, and spend a coin locked by it in a
local simulator. Nothing here touches a network or needs a wallet. If puzzle
hashes, solutions and conditions are unfamiliar, read the
[coin model](/chialisp-oxide/start/coin-model/) first.

## Install the tools

Install [rustup](https://rustup.rs/) if you do not have it. No crates are
published to crates.io; the tools install from the repository and use one
pinned nightly compiler, `nightly-2026-07-14`.

```sh
rustup toolchain install nightly-2026-07-14 --component rustc-dev --component llvm-tools-preview
cargo +nightly-2026-07-14 install --locked --git https://github.com/judeallred/chialisp-oxide \
    cargo-chialisp-oxide chialisp-oxide-driver chialisp-oxide-tools
```

This builds `cargo-chialisp-oxide`, the Cargo subcommand;
`chialisp-oxide-driver`, which reads your library through that compiler's own
interfaces; and `chialisp-oxide-tools`, which provides `new`, `run`, `spend` and
`test-key`. Expect a few minutes. The driver only works with the pinned
nightly; your puzzle code needs no unstable features.

Working from a clone of [the repository](https://github.com/judeallred/chialisp-oxide)
instead? Build the same three packages and put them on your `PATH`:

```sh
cargo build --locked -p cargo-chialisp-oxide -p chialisp-oxide-driver
cargo build --locked --manifest-path tools/chialisp-oxide-tools/Cargo.toml --target-dir target
export PATH="$PWD/target/debug:$PATH"
```

## Create a puzzle package

```sh
cargo chialisp-oxide new my-puzzle
cd my-puzzle
```

This is an ordinary Cargo library. `Cargo.toml` depends on the unpublished
`chialisp-oxide` SDK, pinned to the commit your tools were built from (or to
your clone's path). `src/lib.rs` holds one puzzle:

```rust
const COIN_AMOUNT: Amount = Amount::from_mojos(1_000);
const PAYMENT_CAP: Amount = Amount::from_mojos(600);
const RECIPIENT: PuzzleHash = PuzzleHash([0x42; 32]);

#[chialisp_oxide::puzzle]
pub fn pay(amount: Amount) -> PaymentConditions {
    assert!(amount.is_at_most(PAYMENT_CAP));
    (
        assert_my_amount(COIN_AMOUNT),
        create_coin(RECIPIENT, amount),
    )
}
```

`#[chialisp_oxide::puzzle]` marks a function for export and leaves its body
unchanged. The spender chooses `amount`; the puzzle refuses more than the cap,
requires its coin to hold exactly 1,000 mojos, and pays a fixed destination.
The remainder becomes the transaction fee: this policy returns no change.

## Test it as ordinary Rust

```sh
cargo test
```

The generated tests call `pay` directly. A failed `assert!` is a panic
natively and a rejected spend on chain.

## Compile and execute it

```sh
cargo chialisp-oxide run
```

`run` rebuilds the library, compiles every annotated function to CLVM and lists
the result:

```text
Exports (WIP prototype):
  pay  solution: (amount: u64)  returns: ((u64 u64) (u64 bytes32 u64))
      539 bytes, puzzle hash 0xb5e8…3c6f
```

A typed export takes its arguments as one list. Execute it on three solutions:

```sh
cargo chialisp-oxide run pay --solution '(101)'
cargo chialisp-oxide run pay --solution '(601)'
cargo chialisp-oxide run pay --solution '(0x0065)'
```

The first prints the returned conditions, `((73 1000) (51 0x4242…4242 101))`:
condition 73 asserts the coin's amount and condition 51 creates the payment.
The other two exit with status 2. `601` exceeds the cap. `0x0065` is the
number 101 with a padding byte; the generated decoder rejects non-canonical
integers before your code runs, as it rejects extra arguments, missing
arguments and pairs where atoms belong.

`cargo check` proves ordinary Rust compilation, not CLVM compatibility. Only
`cargo chialisp-oxide` checks that the annotated functions and everything they
call stay inside the [supported subset](/chialisp-oxide/reference/supported-rust/).
`cargo chialisp-oxide check` does that without producing artifacts.

## Spend a coin locked by it

A VM result is not a spend: nothing has checked a coin, an amount or a
signature. `spend` creates a coin locked by your puzzle in
[chia-wallet-sdk](https://github.com/xch-dev/chia-wallet-sdk)'s simulator and
submits a real spend bundle to its consensus validation:

```sh
cargo chialisp-oxide spend pay --solution '(101)'
cargo chialisp-oxide spend pay --solution '(101)' --amount 999
```

The first is accepted, creating a 101-mojo coin and paying an 899-mojo fee.
The second funds the coin with 999 mojos, so the puzzle's own
`ASSERT_MY_AMOUNT` condition fails and consensus rejects the spend with
`AssertMyAmountFailed`. `--blocks` and `--seconds` advance the simulator for
timelocks.

## Require a signature

Anyone can spend `pay`. To require an owner, return an `AGG_SIG_ME` condition.
Print a throwaway key pair; its secret is derived from the name alone, so it is
public and only suitable for the simulator:

```sh
cargo chialisp-oxide test-key owner
```

Paste the printed `OWNER_PUBLIC_KEY` constant into `src/lib.rs` and add:

```rust
use chialisp_oxide::{AggSigMe, Message32, PublicKey, agg_sig_me};

#[chialisp_oxide::puzzle]
pub fn signed(message: Message32) -> (AggSigMe, CreateCoin) {
    (
        agg_sig_me(PublicKey(OWNER_PUBLIC_KEY), message),
        create_coin(RECIPIENT, COIN_AMOUNT),
    )
}
```

```sh
M=0x1111111111111111111111111111111111111111111111111111111111111111
cargo chialisp-oxide spend signed --solution "($M)"
cargo chialisp-oxide spend signed --solution "($M)" --test-key owner
```

Without the key, consensus rejects the bundle with `BadAggregateSignature`.
With it, the spend is accepted. A puzzle that never returns the `agg_sig_me`
condition compiles just as well and lets anyone spend the coin: Rust checks
types, not whether your policy asks for the right authority.

## Where the artifacts are

`cargo chialisp-oxide build` writes an immutable bundle under
`target/chialisp-oxide/artifacts/`. Its `latest.json` points to
`<bundle>/manifest.json`, which records the compiler, options and, for each
export, typed IR, serialized CLVM (`.clvm.hex`), disassembly and tree hash. A
failed build leaves the previous bundle in place. `--no-optimize` selects the
unoptimized compilation; Cargo options such as `--features`, `-p` and
`--manifest-path` work as usual. See the
[command reference](/chialisp-oxide/reference/cli/) and the
[offline package registry](/chialisp-oxide/reference/package-registry/).

This is a Cargo-driven extractor and CLVM backend adapter. It does not implement
`cargo build --target clvm`.

## What you have built

You now have a native-tested Cargo library, compiled CLVM, and a simulated
spend. No real address has been funded. `pay` sends to the fixture `0x42…42`
destination, which is not a wallet anyone controls. Do not fund it.

The repository's [`examples/cargo-puzzles`](https://github.com/judeallred/chialisp-oxide/tree/main/examples/cargo-puzzles)
package shows the same workflow with a Cargo feature and a build script
selecting the cap.

Continue with [your first fixed payment](/chialisp-oxide/tutorials/first-payment/)
to read a smaller fixed policy, then [build to coin spend](/chialisp-oxide/start/build-to-spend/)
for a complete wallet-free simulator exercise and the separate Testnet11 route.
The sections below are for contributors inspecting the full corpus and site;
they are not prerequisites for that learning path.

## Contributor task: validate the real Cargo corpus

The laboratory fixtures are modules of the `chialisp-oxide-puzzles` Cargo library.
They use the real SDK dependency and annotated exports, just like the consumer
example. Native tests and CLVM compilation use the same package:

```sh
cargo test --manifest-path puzzles/Cargo.toml --locked
cargo chialisp-oxide build --manifest-path puzzles/Cargo.toml --locked
cargo build --workspace --locked
./scripts/chialisp-oxide validate --output corpus/validation.json
python3 corpus/validate_inventory.py
```

Select an export such as `chialisp_oxide_puzzles::capped_payment::puzzle` from the bundle
manifest under `target/chialisp-oxide/artifacts/`. The
[command reference](/chialisp-oxide/reference/cli/#execute-a-selected-export)
shows how to resolve the current bundle and execute its CLVM.

Validation extracts all declared exports in one Cargo invocation and links the
same library into the native oracle. It checks named adversarial vectors,
generated inputs, and optimized coin spends. `puzzles/authoring.json` declares
the package, entry/source mapping, and local Cargo inputs; validation and proof
reports record their hashes. The site rejects stale records.

Open the [capped-payment report](/chialisp-oxide/lab/capped-payment/) to inspect
the exact sources, vectors, and metrics for the checked-in run. Direct
standalone-file extraction remains available only for compiler regressions and
research, rather than the validated corpus authoring workflow.

## Contributor task: run the project checks

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 scripts/check-proofs.py
```

The proof check requires the external Z3 executable; formal proof tooling has
its own explicitly documented scope. See [formal verification](/chialisp-oxide/verification/formal/).

For the documentation, install Node.js 24 or later and pnpm 10.28.2:

```sh
cd www
pnpm install --frozen-lockfile
pnpm check
pnpm build
pnpm test:site
pnpm preview
```

Search uses the production Pagefind index. Test it in the built preview rather
than assuming development-server search demonstrates a functioning index.

## If compilation rejects your code

Read the reported Rust source location, then check
[supported Rust](/chialisp-oxide/reference/supported-rust/). A Rust program can
type-check successfully and still require an unsupported CLVM lowering. Do not
work around a diagnostic by removing a policy assertion; reduce the program to
a minimal example and add a semantic test when extending the compiler.
