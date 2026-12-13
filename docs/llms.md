# Writing puzzles with chialisp-oxide

> **WIP prototype. Not ready for use. Do not use for real funds or production
> puzzles.** Fixture secret keys are public. Tests and model checks do not
> establish production safety.

This is the guide for **using the SDK**. Compiler contributors also read
[AGENTS.md](https://github.com/judeallred/chialisp-oxide/blob/main/AGENTS.md). The public documentation has a
[curated Markdown index](https://judeallred.github.io/chialisp-oxide/llms.txt),
[complete rendered Markdown](https://judeallred.github.io/chialisp-oxide/llms-full.txt)
and an alternate Markdown link in each page's head.

## Start from an ordinary Cargo library

The facade package is `chialisp-oxide`; import it as `chialisp_oxide`. All project
crates are unpublished. Install the tools from the repository with the
pinned nightly (currently `nightly-2026-07-14`, with matching `rustc-dev` and
`llvm-tools-preview`); do not invent a crates.io release.

```sh
rustup toolchain install nightly-2026-07-14 --component rustc-dev --component llvm-tools-preview
cargo +nightly-2026-07-14 install --locked --git https://github.com/judeallred/chialisp-oxide \
    cargo-chialisp-oxide chialisp-oxide-driver chialisp-oxide-tools

cargo chialisp-oxide new my-puzzle && cd my-puzzle   # an ordinary Cargo library
cargo test                                           # native Rust tests
cargo chialisp-oxide check                           # also check the CLVM subset
cargo chialisp-oxide run                             # list exports and solution shapes
cargo chialisp-oxide run pay --solution '(101)'      # execute the compiled CLVM
cargo chialisp-oxide spend pay --solution '(101)'    # spend a local simulator coin
cargo chialisp-oxide build                           # write the artifact bundle
```

`new` pins the SDK to the commit the tools were built from. In a checkout,
build the tools with `cargo build --locked -p cargo-chialisp-oxide -p chialisp-oxide-driver`
and `cargo build --locked --manifest-path tools/chialisp-oxide-tools/Cargo.toml --target-dir target`,
put `target/debug` on `PATH`, and `new` uses that checkout's path. Ordinary
`cargo check` only proves native Rust compiles. `run` and `spend` rebuild first
and explain a rejection: a solution of the wrong shape is distinguished from
your own failed `assert!`. `spend` submits a real spend bundle to
chia-wallet-sdk's simulator; `--test-key NAME` signs with a public throwaway
key printed by `cargo chialisp-oxide test-key NAME`, and `--blocks`/`--seconds`
advance the chain for timelocks (a relative timelock needs `--blocks 1` or
more). It spends one coin whose whole puzzle is the export; curried instances
and multi-coin spends need a Rust test. A VM result alone does not validate a
complete coin spend.

Mark exported free functions with `#[chialisp_oxide::puzzle]`. Ordinary Cargo
checks native Rust. The additional command checks the reachable CLVM subset
and builds immutable artifact bundles. It is not a `rustc --target clvm`
backend. Preserve Cargo features, build scripts and generated code; never work
around a subset rejection by disabling policy assertions. See
[quickstart](https://judeallred.github.io/chialisp-oxide/start/quickstart/) and
[CLI](https://judeallred.github.io/chialisp-oxide/reference/cli/).

## Choose typed Rust or explicit raw operators

Prefer ordinary Rust values and named condition constructors for policy. Checked
integer division/remainder truncate toward zero; shifts retain fixed widths,
signed right-shift and invalid-count rejection. These are Rust contracts.

For deliberate CLVM interoperability, `chialisp_oxide::raw_clvm` exposes tree/atom
operators through ordinary Rust construction and the reviewed apply bridge.
Its raw integer arithmetic, byte operations and crypto helpers retain the pinned
VM's contracts. Native oracle calls require `vm`; they execute that VM rather
than independently reimplementing each primitive. Proper-list helpers quote
operand data, while explicit softfork deliberately executes its supplied program
inside a guard. Activation and exact cost rules remain explicit. Do not replace
a Rust operation with a raw one merely to suppress overflow or ABI checks. See
[the raw-value lesson](https://judeallred.github.io/chialisp-oxide/tutorials/raw-clvm/).

## Call an exact registry dependency

For an ordinary Cargo example that applies a retrieved on-chain standard
module, start with
[`examples/registry-standard-wallet`](https://github.com/judeallred/chialisp-oxide/tree/main/examples/registry-standard-wallet)
and the [registry walkthrough](https://judeallred.github.io/chialisp-oxide/reference/package-registry/#spend-through-a-retrieved-standard-module).
Its offline preparation pins an exact envelope, serialized module and tree hash,
then generates ordinary local Rust. Native tests, both CLVM modes and SDK spends
are separate execution phases. The author supplies the standard module's
whole-tree contract; generated metadata does not infer a nominal ABI.

The package library also has explicit host bindings for the standard wallet and
canonical `p2_puzzle_hash`. Host curry/solution construction does not grant a new
cross-crate call inside an on-chain Rust export. Keep package object IDs, blob
digests, module hashes and curried coin puzzle hashes distinct.

## Use readable, typed policy

This complete export is copied verbatim from
[`puzzles/signature-payment/puzzle.rs`](https://github.com/judeallred/chialisp-oxide/blob/main/puzzles/signature-payment/puzzle.rs)
and checked for freshness by the site tests. It requires the crate-root
[`fixture_keys` module](https://github.com/judeallred/chialisp-oxide/blob/main/puzzles/fixture_keys.rs) used by the real corpus.
Keep that module for simulator experiments only. Replace the named policy
constants and public key deliberately when designing another policy.

```rust
// AGG_SIG_ME binds the owner's signature over the message to this coin.
use crate::fixture_keys;

use chialisp_oxide::{
    AggSigMe, Amount, AssertMyAmount, CreateCoin, Message32, PublicKey, PuzzleHash, agg_sig_me,
    assert_my_amount, create_coin,
};

const OWNER: PublicKey = PublicKey(fixture_keys::OWNER_PUBLIC_KEY);
const COIN_AMOUNT: Amount = Amount::from_mojos(1_000);
const RECIPIENT: PuzzleHash = PuzzleHash([0x42; 32]);

pub type SignedConditions = (AggSigMe, AssertMyAmount, CreateCoin);

#[chialisp_oxide::puzzle]
pub fn puzzle(message: Message32) -> SignedConditions {
    (
        agg_sig_me(OWNER, message),
        assert_my_amount(COIN_AMOUNT),
        create_coin(RECIPIENT, COIN_AMOUNT),
    )
}
```

`Amount::from_mojos` and `Timestamp::from_unix_seconds` make units explicit.
Compare them directly (`amount <= CAP`, `now >= OPENS`) and add or subtract
amounts with `+` and `-` (checked: overflow or a negative result rejects)
instead of unwrapping to `u64`.
Use `create_coin`, `assert_my_amount`, `agg_sig_me` and nominal types such as
`PuzzleHash`, `PublicKey` and `Message32` instead of magic opcode tuples.
This example fixes the recipient and amount in code; an attacker can select
the message, but consensus still requires the owner's coin-bound signature.
A well-shaped `PublicKey` or `PuzzleHash` is not evidence of ownership or a
recoverable destination. The laboratory records
[real sources and VM/ledger cases](https://judeallred.github.io/chialisp-oxide/lab/signature-payment/).

## Standard Option values

Use ordinary by-value `match`, `if let` or `matches!` for an admitted
`Option<T>` argument or local value. Optional entry/inspection requires IR v8;
None is exact nil and Some is one proper-list element containing a completely
validated payload. The strict export environment adds its usual argument list,
so a single None argument is `(())`, not a missing environment argument.
Local state records can be carried as `Option<State>`, and a record field may
itself be an `Option` of an admitted field type. `is_some`, `is_none`, `unwrap_or`, `unwrap` and `expect` work, and so does `?` on an
`Option` inside a function that returns `Option`; other Option methods (`map`), `?` on
`Result`, `&Option` values, enums that carry data and Some CTFE remain unsupported. Version-6/7 optional
exports retain their previous output-only contracts. Read
[optional values](https://judeallred.github.io/chialisp-oxide/reference/optional-lists/) for framing and evidence scope.

## Check the supported subset before designing an abstraction

Use supported fixed-width integers, booleans, tuples, fixed arrays, named
constants, ordinary assertions, `if`/`match` and reviewed SDK helpers. Checked
arithmetic rejects overflow; it does not wrap. Native Rust may accept code that
the CLVM frontend rejects. Consult the
[current subset](https://judeallred.github.io/chialisp-oxide/reference/supported-rust/)
instead of inferring support from a successful `cargo check`.

- `assert!`, `assert_eq!`, `assert_ne!` and `panic!` work with a literal
  message or none. Messages with placeholders bring unsupported formatting
  calls into the reachable graph.
- `while`, `loop`, `for i in start..end`, `for i in start..=end` and
  `for x in array` (a fixed array by value) work; other iterators,
  enums that carry data, `Vec` and generic functions do not. Enums without data
  work as parameters, values and `match` targets. A trait method works when it
  is implemented directly for a concrete local type (including derived `==`).
  Bound every loop by a value the puzzle checks: iterations cost VM work.
- Return one tuple element per condition. An `Option<Condition>` or an array of
  conditions inside a tuple compiles but consensus does not enforce it; put an
  optional condition only at the tail of a `Cons`.
- Concrete local `move` closures can snapshot supported whole-root Copy/drop-free
  fixed values and immutable SDK Tree values. Keep closure bindings immutable;
  shared/projected/owned captures and generic `F: Fn` helpers need separate support.
  Read the [exact callable contract](https://github.com/judeallred/chialisp-oxide/blob/main/docs/local-callables.md).
- The reviewed borrowed `Tree` and optional `alloc`/`OwnedTree` representations
  are specific exceptions, not support for arbitrary references or allocators.
- Prefer ordinary implicit `Copy` reuse of SDK values to `.clone()`. Do not
  replace a rejected operation with unchecked arithmetic or permissive parsing.
- The complete "you wrote X, write Y" table is at the top of the
  [current subset](https://judeallred.github.io/chialisp-oxide/reference/supported-rust/).
- Use a small repro for a missing construct. Extend the compiler with explicit
  semantics and regressions rather than pretending a Rust-looking DSL is Rust.

## Separate decoding, commitments and policy

The default [typed ABI](https://judeallred.github.io/chialisp-oxide/reference/abi/)
checks exact argument lists, canonical scalar encodings, widths and shapes at
runtime. Rust checks the native source; callers still supply arbitrary CLVM
trees. `Tree` preserves raw bytes and improper tails. `Cons<H, T>` validates
its declared pair shape, without implying a proper-list tail. Explicit
`environment = "raw"` and nullary `environment = "ignored"` have different
contracts; do not add them merely to suppress a failing vector.

The solution is untrusted. A curried value is committed by that particular
coin's puzzle hash, but its creator can choose a bad value. Check reveals against
committed hashes before applying inner programs. Program identity alone does
not authorize a spender. Hash exact structured encodings; do not concatenate
variable-length fields ambiguously or confuse an atom with a number.

For work split across spends, `chialisp_oxide::continuation` has queue digest
helpers (`queue_item`, `queue_end`), proper-list hashes (`list_hash_2`,
`list_hash_3`) and `self_curried` for the successor puzzle hash. Start from
[`puzzles/ordered-payout/puzzle.rs`](https://github.com/judeallred/chialisp-oxide/blob/main/puzzles/ordered-payout/puzzle.rs)
and the [continuation design](https://judeallred.github.io/chialisp-oxide/reference/continuations/).
Keep order, funds and termination explicit in the export. Bind state the
spender supplies, such as the coin's own amount, with a condition consensus
checks (`ASSERT_MY_AMOUNT`) instead of trusting it.

Returned conditions are policy. Review signature binding, coin context,
recipient, output amounts, fees, time units and every branch. Returning an inner
program's conditions delegates authority to it. Typed constructors do not
enforce conservation, signatures, CAT rules or singleton lineage automatically.
Start with [input validation](https://judeallred.github.io/chialisp-oxide/validation/inputs/),
[output validation](https://judeallred.github.io/chialisp-oxide/validation/outputs/)
and the [review checklist](https://judeallred.github.io/chialisp-oxide/validation/review/).

## Test a policy at several boundaries

1. Run native Cargo tests, then the CLVM subset check and builds. Retain both
   optimization modes, artifact bytes, tree hashes and requested Cargo options.
2. Start from `puzzles/<slug>/puzzle.json`. Declare provenance, source dependencies,
   positive and adversarial environments and an independent oracle. Check empty,
   extra and improper arguments; pairs where atoms are expected; padded numbers;
   width limits; policy boundaries; wrong commitments and authorization.
3. Compare native Rust and all five VM builds: Rust off/on, independent Chialisp,
   Rue off/on. Preserve and explain deliberate ABI adapters. Matching sample
   outputs does not make different module hashes interchangeable.
4. For a coin puzzle, run complete signed bundles through chia-wallet-sdk's
   simulator. Inspect exact children and fees. Submit bad signatures to consensus;
   signer preflight is not a consensus test. Require the intended typed error and
   full simulator equality after each rejected submission. Cost/resource failures
   are inconclusive, not evidence that an attack was rejected.
5. Add source-mutation controls when meaningful: removing a policy check should
   expose a counterexample. A passing happy path does not test the missing guard.

For a new corpus port run `python3 scripts/check-port-evidence.py --self-test --replay`
alongside the documented repository gates. Native checking, subset admission,
runtime decoding, ledger execution, bounded models and compiler preservation
are different claims. Do not claim full Chialisp parity, exhaustive security or
production readiness. Unsupported protocol features must remain visible gaps.
