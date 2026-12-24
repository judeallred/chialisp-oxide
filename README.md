# chialisp-oxide

> **WIP PROTOTYPE — NOT READY FOR USE.** This is an experimental compiler.
> Do not use it for real funds, production puzzles, wallets, or deployed
> contracts. Nothing here has been audited.

Write Chia puzzles as ordinary Rust functions. `rustc` type-checks them,
`cargo test` runs them natively, and `cargo chialisp-oxide` compiles the same
functions to CLVM through [Rue](https://github.com/xch-dev/rue)'s backend.

```rust
use chialisp_oxide::{Amount, AssertMyAmount, CreateCoin, PuzzleHash, assert_my_amount, create_coin};

const COIN_AMOUNT: Amount = Amount::from_mojos(1_000);
const PAYMENT_CAP: Amount = Amount::from_mojos(600);
const RECIPIENT: PuzzleHash = PuzzleHash([0x42; 32]);

#[chialisp_oxide::puzzle]
pub fn pay(amount: Amount) -> (AssertMyAmount, CreateCoin) {
    assert!(amount.is_at_most(PAYMENT_CAP));
    (assert_my_amount(COIN_AMOUNT), create_coin(RECIPIENT, amount))
}
```

```console
$ cargo chialisp-oxide run pay --solution '(101)'
Accepted, VM cost 5634.
((73 1000) (51 0x4242424242424242424242424242424242424242424242424242424242424242 101))

$ cargo chialisp-oxide spend pay --solution '(101)' --amount 999
...
Spend rejected by consensus validation: AssertMyAmountFailed
```

## Try it

You need [rustup](https://rustup.rs/). Nothing is published to crates.io; the
tools install from this repository and pin a dated nightly compiler.

```sh
rustup toolchain install nightly-2026-07-14 --component rustc-dev --component llvm-tools-preview
cargo +nightly-2026-07-14 install --locked --git https://github.com/judeallred/chialisp-oxide \
    cargo-chialisp-oxide chialisp-oxide-driver chialisp-oxide-tools

cargo chialisp-oxide new my-puzzle && cd my-puzzle
cargo test                                          # native Rust tests
cargo chialisp-oxide run                            # list the compiled exports
cargo chialisp-oxide run pay --solution '(101)'     # execute in the CLVM
cargo chialisp-oxide run pay --solution '(601)'     # over the cap: rejected
cargo chialisp-oxide spend pay --solution '(101)'   # spend a coin in a local simulator
```

`spend` validates a real spend bundle with chia-wallet-sdk's simulator, so
amounts, timelocks and BLS signatures are actually checked. It never touches a
network. The [quickstart](https://judeallred.github.io/chialisp-oxide/start/quickstart/)
continues from here, and the [coin model](https://judeallred.github.io/chialisp-oxide/start/coin-model/)
page explains puzzles, solutions and conditions if Chia is new to you.

Working from a clone instead:

```sh
cargo build --locked -p cargo-chialisp-oxide -p chialisp-oxide-driver
cargo build --locked --manifest-path tools/chialisp-oxide-tools/Cargo.toml --target-dir target
export PATH="$PWD/target/debug:$PATH"
```

## Why Rust

- **Types that mean something.** A `PuzzleHash` is not a `CoinId`, and an
  `Amount` is not a `Timestamp`; swapping them is a compile error instead of a
  spend that fails (or succeeds) on chain.
- **The solution is decoded for you, strictly.** A typed export rejects extra
  arguments, pairs where atoms belong, oversized values and non-canonical
  integers before your code runs.
- **Checked arithmetic.** Overflow rejects the spend; nothing wraps silently.
- **Ordinary tooling.** `cargo test`, Clippy, rust-analyzer, features and build
  scripts work because the source is real Rust, not a Rust-shaped DSL.

Rust does not make a policy correct. Forgetting to require a signature still
compiles; the [error study](https://judeallred.github.io/chialisp-oxide/verification/error-study/)
shows both the mistakes Rust catches and the ones it cannot.

## What it costs today

Serialized module size in bytes, optimized, from the checked-in
[validation report](corpus/validation.json). Chialisp and Rue are compiled
independently from hand-written sources for the same policy.

| Puzzle | Rust | Chialisp | Rue |
| --- | ---: | ---: | ---: |
| `signature-payment` | 229 | 311 | 371 |
| `capped-payment` | 539 | 476 | 598 |
| `p2-delegated-conditions` | 365 | 137 | 251 |
| `singleton-launcher` | 478 | 175 | 325 |
| `p2-singleton` | 1334 | 403 | 855 |
| `one-armed-bandit` | 5827 | 1053 | 1654 |
| `boomerang` | 18839 | 1053 | 1499 |

Small fixed policies come out about the size of hand-written Chialisp. Ports
of standard puzzles are two to four times larger. Puzzles with several spend
paths are currently five to eighteen times larger; about half of that is one
continuation the compiler emits twice
([#6](https://github.com/judeallred/chialisp-oxide/issues/6)). Size is charged
on chain, so this gap matters and is the main compiler work ahead.

## What does not work yet

- Only a subset of Rust compiles to CLVM: fixed-width integers, `bool`, byte
  arrays, tuples, simple structs, data-free enums, `Option`, `if`/`match`,
  `while`/`loop`/`for` over integer ranges and fixed arrays, helper functions, recursion and
  trait methods on your own concrete types. Enums that carry data, iterator adapters,
  generics, `Vec` and other crates' code are rejected inside a puzzle. Code
  outside your annotated functions can use all of Rust. See
  [supported Rust](https://judeallred.github.io/chialisp-oxide/reference/supported-rust/).
- There is no compiler-correctness proof and no security audit. The evidence
  is differential testing: 52 puzzles are run against independently compiled
  Chialisp and Rue builds and against complete simulator spends.
- The tools depend on compiler-internal APIs of one pinned nightly.
- `spend` handles one coin whose whole puzzle is your export. Curried
  instances, singletons, CATs and multi-coin spends need a Rust test today.

## Where to go next

- [Documentation site](https://judeallred.github.io/chialisp-oxide/): tutorials,
  three-language source comparisons and the puzzle laboratory.
- [Puzzle authoring guide](docs/llms.md): the conventions, written for AI agents
  and useful for people.
- [Current status and roadmap](docs/roadmap.md), and the
  [evidence summary](docs/evidence-summary.md) with exact counts and claim scope.
- [Verification strategy](docs/verification.md) and the
  [compiler approach](docs/compiler-approach.md).
- [AGENTS.md](AGENTS.md) for contributing to the compiler and evidence pipeline.
- [Puzzle sources](puzzles) and the smallest [consumer example](examples/cargo-puzzles).

## License

[MIT](LICENSE). Third-party code included here, such as `vendor/rue-lir` and the
sources under `corpus/upstream`, keeps its own license.
