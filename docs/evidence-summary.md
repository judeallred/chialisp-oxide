# Evidence summary

> **WIP PROTOTYPE — NOT READY FOR USE.** Do not use it for real funds,
> production puzzles, wallets, or deployed contracts. Tests and model-level
> checks do not establish production safety.

This page is the detailed record of what the repository executes and measures,
and of each claim's scope. It was the project README until the README became a
short introduction.
Some counts predate later corpus additions; [roadmap.md](roadmap.md) carries
the current totals and the site's laboratory pages are generated from the
retained reports.

## For AI agents

Start with [the puzzle-authoring guide](llms.md) to use the SDK.
New to Chia? Follow the [coin model](https://judeallred.github.io/chialisp-oxide/start/coin-model/),
[Cargo quickstart](https://judeallred.github.io/chialisp-oxide/start/quickstart/) and
[build-to-spend walkthrough](https://judeallred.github.io/chialisp-oxide/start/build-to-spend/).
The local exercises need no wallet; building an artifact and funding a coin are separate stages.
[AGENTS.md](../AGENTS.md) covers contributing to the compiler. The documentation
also publishes a [curated Markdown index](https://judeallred.github.io/chialisp-oxide/llms.txt)
and [complete rendered Markdown](https://judeallred.github.io/chialisp-oxide/llms-full.txt).

## Explore the Cargo prototype

Use an ordinary Rust library with the real, unpublished `chialisp-oxide` dependency.
Mark exported functions with `#[chialisp_oxide::puzzle]`. Ordinary `cargo check` and
`cargo test` provide Rust checking and native tests; `cargo chialisp-oxide check` and
`cargo chialisp-oxide build` additionally validate the reachable CLVM subset and compile
the marked functions through Rue.

From this checkout, with rustup installed:

```sh
rustup show
cargo build --locked -p cargo-chialisp-oxide -p chialisp-oxide-driver -p chialisp-oxide-cli
export PATH="$PWD/target/debug:$PATH"
cargo check --manifest-path examples/cargo-puzzles/Cargo.toml --locked
cargo test --manifest-path examples/cargo-puzzles/Cargo.toml --locked
cargo chialisp-oxide build --manifest-path examples/cargo-puzzles/Cargo.toml --locked
cargo chialisp-oxide check --manifest-path examples/cargo-puzzles/Cargo.toml --features strict-cap --locked
```

The setup builds the Cargo subcommand, compiler driver and the `chialisp-oxide`
execution CLI used to replay selected bundle artifacts.

The [consumer package](../examples/cargo-puzzles) has two annotated entries, a real
SDK path dependency, feature-controlled limits, a host build script generating
code through `OUT_DIR`/`include!`, and unannotated native-only allocation code.
Neither `chialisp-oxide`, `chialisp-oxide-macros`, nor `cargo-chialisp-oxide` is published to crates.io.
Use the checkout's path dependencies or a reviewed pinned Git revision. Local
installation and output options are documented in [cargo-chialisp-oxide](../crates/cargo-chialisp-oxide/README.md).
The package name is `chialisp-oxide`, its Rust import is `chialisp_oxide`, and
the Cargo command is `cargo chialisp-oxide`; see the
[naming rationale](rust-authoring-research.md#package-import-and-command-names).

The compiler is pinned to **nightly-2026-07-14**, reporting Rust 1.99.0-nightly,
with `rustc-dev` and `llvm-tools-preview`. No `RUSTC_BOOTSTRAP` is required.
Cargo supplies features, dependencies, generated code, and actual rustc
arguments. Build scripts and procedural macros remain normal host programs.
The installed pinned compiler and matching unmodified standard library are
trusted. Target configuration and actual loaded core/alloc/std and primitive
owners must use the pinned installation. These are location checks, not binary
authentication; see [toolchain trust](toolchain-trust.md).

Each successful default build creates an immutable bundle under the consumer
workspace's `target/chialisp-oxide/artifacts/<bundle>/manifest.json`, with typed IR,
serialized CLVM, disassembly, sizes, tree hashes, and a bounded source receipt.
The receipt retains exact selected-library file reads and named launcher
snapshots, including generated Rust. It does not capture the complete build
graph or establish source/IR/CLVM equivalence. `latest.json` points to the
most recent successful bundle. Failed builds preserve the previous successful
bundle instead of publishing partial artifacts.

The [offline package registry](package-registry.md) imports a selected
export from an immutable bundle, verifies its exact bytes and structural ABI,
and supports local `publish`, `verify`, `lookup`, `get` and `add` commands without
running a compiler or VM. It keeps envelope identity, blob digest and tree hash
separate. Explicit dependency locks pin exact local packages; a host Rust example
executes the actual retrieved bytes. Default builds attach their declared files automatically; explicit
`--artifact-only` builds retain the older bundle format without source capture.
The [generated-source workflow](package-registry.md#generate-local-rust-that-calls-a-locked-program)
emits bounded ordinary local Rust helpers from exact locked program bytes. Their
opaque `Tree` inputs preserve the called environment; native Rust, subset and
both CLVM compilation modes remain separate checks. Nominal typed bindings and
broader dependency support remain unfinished.
The explicit [program-witness route](package-registry.md#supply-a-program-witness-instead-of-embedding-its-bytes)
instead checks a supplied program against its locked tree hash before applying
it. It supports larger stored payloads with a different solution ABI; measure
witness bytes and runtime hashing as well as module size.

The [reveal inspector and standard host binding](reveal-inspection.md)
decode a retained mainnet observation and construct curries from retrieved bytes.
An explicit [`p2_puzzle_hash` host binding](../crates/chialisp-oxide-package/docs/p2-puzzle-hash.md)
also constructs the canonical commitment and solution framing. The normal Cargo
[`registry-standard-wallet` example](../examples/registry-standard-wallet) calls the
retrieved standard module from Rust and checks actual SDK spends with disposable
fixture keys. Broader typed bindings and general dependency authoring remain
unfinished in issue #21. See the guides for the precise verification boundaries.

The [local coin lifecycle](lifecycle.md) connects fresh Cargo/native,
dual-mode Rust, independent Chialisp and simulator checks to a shared CLI and
loopback GUI. It needs no wallet for the local flow. Live funding, submission
and confirmed Testnet11 evidence remain unfinished in issue #12.

This is a Cargo-driven MIR extractor and CLVM backend adapter, **not** a rustc
`--target clvm` implementation. A target configuration alone does not provide
code generation, runtime layouts, linking, or a CLVM SDK. See the
[authoring research and backend rationale](rust-authoring-research.md).
General cross-crate Rust libraries remain outside the supported subset; the
external calls are restricted to vetted concrete SDK helpers and one reviewed
native SHA-256 implementation. The hash bridge checks the actual signature,
complete typed-MIR closure and pinned target/profile fingerprint; names alone
do not authorize it. See [hashing and its trust boundary](hashing.md).

Closed local function-pointer values, checked noncapturing closure coercions and
concrete immutable whole-root move captures use version-9 runtime dispatch. Every local target and body is checked, and callable
values remain internal to compiled Rust. See [local function values](local-callables.md)
for the source profile, execution tests and remaining generic-helper limits.

## Build and validate the Cargo corpus

The fixtures are modules of the workspace's `chialisp-oxide-puzzles` library.
Every entry uses the real SDK's puzzle annotation. Native tests,
the differential oracle, and CLVM extraction use that same library:

```sh
cargo test --manifest-path puzzles/Cargo.toml --locked
cargo chialisp-oxide build --manifest-path puzzles/Cargo.toml --locked
cargo build --workspace --locked
./scripts/chialisp-oxide validate --output corpus/validation.json
```

Follow `target/chialisp-oxide/artifacts/latest.json` to the bundle manifest, then select
a full entry name such as `chialisp_oxide_puzzles::capped_payment::puzzle` and its artifact
paths. [puzzles/authoring.json](../puzzles/authoring.json) declares Cargo inputs and
entry/source mappings; both validation and proof reports include their hashes.
The site checks those records against current files. This declared input set is
not a complete transitive dependency fingerprint.

Standalone file extraction remains a compiler-regression and research tool;
it is no longer the corpus's authoring or native-oracle route.

Z3 is required for the formal experiments. CI uses checksum-pinned Z3 4.15.4;
see the [solver setup and limitations](verification.md#solver-environment).
The backend directly integrates Rue compiler
source; generated Rue text is optional.

## What is validated

The locally validated [corpus report](../corpus/validation.json) records forty-eight
Chialisp/Rust/Rue source comparisons: ten original teaching fixtures covering
payments, timelocks, signatures, recovery, a boolean gate, a bounded counter,
and recursive raw-tree traversal;
plus three canonical closed expressions from the pinned Chialisp Intro, the
three pinned Using Modules programs (add, multiply by a named constant, and
recursive factorial) through declared signed 64-bit typed adapters, an
original delegated-puzzle fixture that applies an untrusted inner program
through the reviewed `apply` bridge, a curried-puzzle-hash fixture checked
against the pinned upstream curry include, the canonical Currying page module
with its page-argument instances executed in five builds, a compiled curry
factory whose returned programs are applied in a second VM execution, an
inner-puzzle commitment fixture whose curried instances run only the committed
program, the
exact canonical `p2_conditions` program factory, pinned `last_inner`,
`prefix`, byte `!=`, insertion-sort-by-key and `sha256tree` helpers through visible
module adapters, the singleton launcher module, and the exact password tutorial
module with separate curried-instance observations, plus canonical pay-to-singleton
with dedicated counterpart composition evidence, and canonical delegated
conditions with owner-key and signature/reveal checks, and an original boomerang
payment with terms committed before funding, the original precommit claim/registry
pair, a canonical genesis-by-coin-ID CAT TAIL, two original counter actions, three original fixed two-name registry actions, four canonical raw-tree modules from the Inner Puzzles and Condition Morphing tutorials, three exact modern-cl24 binding/map modules, the standard delegated/hidden tutorial module, and the original ordered-payout
continuation built on the `chialisp_oxide::continuation` helpers, the original Spuds
hot-potato game, the original four-entrant commit-reveal raffle, and the original
one-armed-bandit pull. The
Intro ports preserve the exact original expressions and ignored environments
through explicit parameterless annotations. The Using Modules ports compile the
original modules unchanged and declare, per case, every result where the
original's unbounded positional reading differs from the typed Rust adapter;
those declarations bind only Chialisp and Rue, never Rust CLVM. The corpus
checks native execution,
1,258 explicit vectors and 43,753 generated integer/tree/byte cases against five CLVM
builds: Chialisp, Rust off/on, and independently compiled Rue off/on. Seventy-four
complete-spend scenario groups run for each selected language build (222 ledger
scenario runs). The eight original condition-producing teaching fixtures,
singleton launcher, precommit pair, ordered-payout continuation, Spuds game, raffle and one-armed bandit have these generic ledger scenarios; pure language results and program
factories are not direct spends. Factory validation separately executes the
returned program on four environments for every successful named compiler run.
The raw password module is also a pure-function comparison: its caller supplies
the expected hash. Separate standard-curried instances fix that hash and record
48 case groups across five builds, three varying-hash controls and 21 actual
transaction submissions. Six spends succeed, including unsigned destination
changes; twelve fail with dedicated consensus codes. Three wrong-password
`GeneratorRuntimeError` observations receive no semantic rejection credit.
This deliberately insecure tutorial is a lesson in authority boundaries, not a
password wallet. See the [walkthrough](https://judeallred.github.io/chialisp-oxide/tutorials/password-coin/).
The separate canonical pay-to-singleton port is a `protocol_component`. Its
raw environment preserves the original arbitrary atom widths, launcher trees
and ignored tail. Five builds use their own committed module and execute
110 canonical-counterpart transaction submissions: 15 accepted and 95 exact
typed consensus rejections with complete Simulator rollback. These do not add
to the ordinary 40 scenario definitions or 120 language scenario runs. The
canonical singleton top layer and signed StandardLayer are host counterparts,
not Rust ports; a real Eve spend and one later lineage transition do not
establish a complete singleton lifecycle. See the
[pay-to-singleton walkthrough](https://judeallred.github.io/chialisp-oxide/tutorials/p2-singleton/).

Canonical delegated conditions is a second `protocol_component`. Its explicit
`Cons<Head, Tail>` result owns a computed digest while preserving an arbitrary
borrowed conditions tail; ordinary Rust tuples keep their proper-list ABI.
The dedicated raw suite checks 200 native inputs and 1,000 VM evaluations across
five builds. A separate retained-artifact replay repeats those 1,000 evaluations
without adding unique inputs. The ownership harness submits 60 actual SDK
transactions: 20 accepted and 40 exact typed rejections with full simulator
rollback. Accepted controls also demonstrate why an uncurried caller-selected
key is unsafe. These counts are separate from singleton, password and generic
scenario counts. Optimized Rust is 629 bytes, versus 137 for canonical Chialisp
and 251 for optimized Rue; their hashes differ. One native test group with
three policy observations and 12 VM source-control runs exposes mistakes that
still compile. See the
[delegated-conditions lesson](https://judeallred.github.io/chialisp-oxide/tutorials/delegated-conditions/).

The original [boomerang payment](https://judeallred.github.io/chialisp-oxide/tutorials/boomerang/)
commits its owner key, both destinations, full amount and deadline before
funding. A signed claim runs strictly before the deadline; a permissionless
full refund runs at or after it. Its dedicated five-build suite records 145
SDK submissions: 25 accepted, 80 exact typed semantic rejections and 40
malformed-input runtime observations without semantic rejection credit.
Separate source mutations submit 18 transactions, including six accepted
counterexamples to intentionally broken policies. This is a teaching policy,
not the canonical clawback module or a liveness guarantee.

The original [precommit pair](precommit.md) splits a contested
registration into commit, wait and reveal. A one-name registry slot accepts an
owner-signed opening only from a genuine precommit coin that is at least two
blocks old. An abandoned precommit returns its full amount to a committed
destination after eight blocks. Optimized Rust, Chialisp and optimized Rue
builds of each side run eleven ledger scenarios against the independent
Chialisp build of the other side. These
include attacker-first naive registration, immature claims, copied openings
with a changed key, destination or salt, missing signatures, reuse of a spent
slot and refund after completion. Separate actual source mutations record four
native outputs, eight primary-VM observations and eight SDK submissions: omitting
a returned age or signature condition admits a forbidden claim. The pair is a teaching
demo with explicit limits, not a name service or a fairness guarantee.
The naive baseline is an independently compiled Chialisp fixture repeated for
each selected build, rather than a naive-policy port in all three languages.

The [local CAT TAIL lesson](cat-genesis-tail.md) composes each of five
compiled TAILs with canonical CAT2 and signed funding. Its 75 SDK submissions
remain separate from raw vectors and ordinary ledger groups; Sage and live
Testnet11 acceptance remain open.

The [counter actions](action-counter.md) preserve an opaque ephemeral tree
and thread a canonical `u64` count through checked increment and signed reset.
Their paired main lane selects one action in five builds with an independently
compiled Chialisp counterpart: 60 SDK submissions and 70 primary component VM
observations. Canonical host layers, dedicated source mutations, registry/slot
work and live-network evidence have separate scopes. Counter bundle replay does
not satisfy issue #14's actual slot double-spend requirement.

The [registry actions](action-registry.md) initialize two zero-value slots
and update their commitments through actual canonical SLOT spends. Five-build
base evidence has 35 named vectors, 115 SDK submissions and 215 component VM
observations in separately counted ordinary, adversarial, setup and causal lanes.
A freshly signed live controller is paired with a consumed slot and then its
replacement to isolate typed double-spend rejection. Four Rust condition-omission
variants have separate native outputs, eight template executions and eight
own-root SDK groups (24 submissions, 36 primaries); their repeat adds no coverage.
These are original teaching policies, not CATalog or XCHandles ports, live chain
acceptance, production readiness or compiler-preservation proofs.

The retained unsigned source-only checkpoint reduces the optimized Rust module from 1,972
to 1,685 bytes. In the recorded accepted joint transaction, total conditions
cost falls from 48,752,720 to 45,309,974 (7.06%). Ordinary VM execution increases
from 63,896 to 65,150; the saving comes from 287 fewer charged generator bytes,
not faster execution. The other 21 puzzles and independent Chialisp/Rue builds
remain unchanged. See the [transaction-cost lesson](https://judeallred.github.io/chialisp-oxide/tutorials/transaction-costs/)
for all five builds, three accepted phases and exact retained captures.

The completed compiler composition combines guarded projection forwarding,
exact atom facts and unary runtime-frame lowering. It reduces that same source
from 1,685 to 1,334 bytes, ordinary VM cost from 65,150 to 57,925, and the measured
joint transaction cost from 45,309,974 to 41,090,749. Across its 22-puzzle capture,
seven optimized modules shrink and fifteen stay exact. Compared with the earlier
guarded-only experiment, 194 accepted named observations cost less and 93 stay
equal; none costs more. Successful-operation facts reuse immutable values only
where earlier execution establishes the required shape. The passes retain
strict failures, fresh callee scopes, bounded analysis and a fallback to the
preceding emitter. These are finite measurements, not a general cost or
compiler-correctness theorem. See the earlier
[guarded-projection lesson](https://judeallred.github.io/chialisp-oxide/tutorials/guarded-projections/).


Some examples are deliberately permissionless. The boolean gate is not
identity/authentication. See each puzzle's security scope before using it.

The `sha256tree` helper and pay-to-singleton component use an explicit ten-million
VM-cost comparison budget in all five builds; other examples retain one million.
The hash helper’s five deep-input
controls also produce 25 separate observations at one million, including typed
cost exhaustion. The password module adds three inputs across five builds at
a lower budget, giving 40 separate diagnostic observations in total. These
controls do not add passing cases or policy rejections to the totals above.
The preservation gates retain the historical reports and their migration
boundaries. The cost iteration separately permits reviewed optimized Rust
changes while keeping source IR, unoptimized artifacts, other languages and
semantic observations fixed. Resource controls remain separate from coverage.

The optimizer now folds checked constants, propagates facts after successful
execution, refines branch-local integer bounds, inlines bounded helpers, and
removes redundant runtime frames and constructor checks. A compact integer
decoder retains complete shape, canonicality and numeric-range validation. All
three closed Intro expressions reproduce the original Chialisp bytes and
20-unit VM cost. The [optimization guide](https://judeallred.github.io/chialisp-oxide/reference/optimization/)
shows retained before/after measurements for the 21-puzzle cost baseline and explains the
strict-evaluation boundary. Runtime puzzles still have substantial cost gaps.

The [complete generator benchmark](../experiments/spend-costs) executes 35 accepted
bundles in five builds using both uncompressed and backreference encodings,
with real signature verification, 140 typed signature controls and 70 exact
cost-budget pairs. The ordinary delegated owner spend costs 9,025,107 units in
optimized Rust versus 6,530,606 in Chialisp with backreferences; almost all of
that gap is the 500-versus-293-byte generator size. The
[generator lesson](https://judeallred.github.io/chialisp-oxide/tutorials/generator-costs/)
distinguishes these measurements from the signature-skipping conditions helper,
raw VM costs, fee quotes and full ledger admission.

The workspace tests cover Cargo authoring, compiler rejection boundaries,
native/VM comparisons, bundle and package admission, and local-store concurrency.
CI runs the suite and all-target Clippy with warnings denied. The hash evidence
gate separately checks 168 corruption controls and 22,285 executions of retained
hash-port artifacts. Source-derived proof, error-study, Lean and documentation
gates check their own current inputs; these finite checks do not establish
compiler preservation or production readiness.

The launcher's pinned source, include, license, commit/tree membership and
published artifact are recorded separately. Independent Chialisp reproduces
the canonical 175-byte module and its tree hash; optimized Rust emits 478 bytes
with a different hash. Matching outputs and ledger results do not establish
module identity or a completed singleton lifecycle.

```sh
cargo build --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 corpus/validate_inventory.py
python3 corpus/validate_tutorial_examples.py
python3 corpus/validate_published_puzzles.py --self-test
python3 scripts/check-error-study.py
python3 scripts/check-proofs.py
python3 scripts/check-ir-proofs.py --output corpus/proofs.json
python3 scripts/check-tree-proofs.py --output corpus/tree-proofs.json
python3 scripts/check-byte-proofs.py --output corpus/byte-proofs.json
python3 scripts/check-canonical-factories.py --self-test
python3 scripts/check-canonical-helpers.py --self-test
python3 scripts/check-runtime-frames.py --replay --self-test
python3 scripts/check-hashing-puzzles.py --self-test --replay
python3 scripts/check-password-coin.py --self-test --replay --extract-ir
python3 scripts/check-cost-optimization.py --self-test --replay
python3 scripts/check-helper-inlining.py --self-test --replay
python3 scripts/check-runtime-refinement.py --self-test --replay
python3 scripts/check-p2dc-append.py --self-test
python3 scripts/check-runtime-composition.py --self-test
python3 scripts/check-p2dc-source-controls.py --self-test
python3 scripts/check-integer-canonicality.py --check --self-test
```

The verifier generates SMT from actual source-derived IR, checks independently
specified bounds and acceptance, detects a removed guard, and replays witnesses
through native Rust and both CLVM optimization modes. These are **IR-model
proofs**, not proofs of compiler preservation or absence of all security flaws.

The separate canonical-integer report checks a manually specified Seq8 encoding
law with 23 solver queries and three model-source mutations. Its decoder-source
hashes provide metadata freshness only; they do not translate or prove the
decoder implementation, width checks, ABI, opcodes or compiler preservation.
Documentation builds inspect retained evidence offline; compiler CI reruns Z3.

The [byte-policy proof guide](https://judeallred.github.io/chialisp-oxide/verification/byte-proofs/)
adds actual Cargo IR for `atom-not-equal` and five source controls, plus two
explicitly synthetic ABI controls. Its independent whole-environment
specification compares exact 8-bit byte sequences and canonical Boolean output.
Eight models have nonvacuity checks and retained optimization-off/on programs;
selected witnesses also run through the original five language builds and
actual native exports. These finite replays do not prove the compiler bridge.

An explicit [acyclic scalar experiment](https://judeallred.github.io/chialisp-oxide/verification/acyclic-scalar/)
checks actual Cargo helper graphs against independent acceptance/output
specifications. Four baseline exports use nonrecursive function tables; three
source mutations demonstrate guard, output and unused-work policy errors that
ordinary Rust accepts. The additional model refutes four obligations and replays
their witnesses. Native Rust and both retained CLVM modes also run every `u8`
input for all sixteen export variants. This is a typed model after ABI decoding,
with separate finite malformed-input checks and no compiler-preservation theorem.
The default proof APIs still reject runtime tables. To execute the opt-in check
with the workspace tools built and Z3 installed:

```sh
acyclic_work=$(mktemp -d)
python3 scripts/check-acyclic-source.py --acyclic-scalar --execute --self-test \
  --tools target/debug --target-dir "$acyclic_work/target" \
  --output "$acyclic_work/evidence"
```

Optimized Rust now reproduces the published **nine-byte `p2_conditions` module
and its exact tree hash**, alongside independently compiled Chialisp and Rue.
A conservative typed-IR pass removes a pair guard only when a required checked
projection still rejects atoms. The structural verifier checks the actual
before/after IR for equal acceptance and output over arbitrary finite trees;
an unsafe guard-removal control must produce a replayable counterexample.
Independent interpreter/VM comparisons also cover strict evaluation, lazy
branches, overflow, malformed environments, and repeated optimization. This
does not prove the optimizer for every program or preserve execution costs and
diagnostic strings. See the [factory walkthrough](https://judeallred.github.io/chialisp-oxide/tutorials/p2-conditions/)
and [formal evidence](https://judeallred.github.io/chialisp-oxide/verification/formal/).

The [host-side VM harness](../crates/chialisp-oxide-vm) distinguishes program
rejection from resource exhaustion and infrastructure errors using typed VM
codes. An inconclusive execution cannot count as a policy-rejection witness.
Ledger negatives require exact consensus error codes and unchanged state.
The pinned [Lean experiment](../experiments/tree-theorems) separately checks 21
algorithm theorem statements, independent expected types, axiom dependencies,
and a finite bridge to both list-helper implementations. Its manual models
and finite VM observations do not prove compiler preservation.
Signature negatives submit actual unsigned, partial, or incorrectly signed
bundles; a signer preflight error cannot count as ledger rejection.

## Functionality and source coverage

[The functionality map](chialisp-functionality.md) distinguishes Rust’s
ability to express an operation, support in this compiler, executable witnesses,
and missing preservation proofs. Full Chialisp parity is **not yet established**.
Borrowed raw-tree construction/matching, opt-in owned pair construction, recursive
direct calls, explicit whole-environment exports, and reviewed SHA-256
calls are implemented. Explicit `raw_clvm` helpers also provide arbitrary-width
atom arithmetic and cryptographic operations through the reviewed `apply` bridge,
subject to the selected VM profile. Ordinary native Rust big-integer and crypto
library calls remain unsupported; primitive Rust integers keep their checked
finite semantics. Reviewed [currying](currying.md) and
[runtime program application](dynamic-apply.md) have separate explicit
implementation and validation boundaries.
The reviewed `Cons<First, Rest>` SDK type adds an explicit typed wire pair in
version-5 IR. It preserves arbitrary tails without changing tuple encoding;
Local nongeneric named records use declaration-order proper lists and support
by-value helpers, snapshots and field updates. Bounded aggregate constants and
literal fixed-array reads are also supported; dynamic indices, general heap
containers and generic-call support remain separate work.
Standard Rust `Option<T>` supports bounded nil/singleton lists and optional
`Cons` tails. Version-8 IR adds exact optional inputs and by-value `match`,
`if let` and `let else`; earlier output-only envelopes retain their contracts.
Option methods, references and general enums remain unsupported; current proof
models reject this capability. See [optional lists](optional-lists.md) for
executable examples and the conservative optimization boundary.
The [hashing guide](hashing.md) explains exact byte concatenation, tree-hash
domain tags, strict once-only operands, profile restrictions and native identity
checks. Immutable `&[u8; N]` to `&[u8]` coercions are supported for `N <= 256`,
including local digest arrays; that fixed-array limit does not narrow atom input
payloads. Mutable references and general pointer casts remain unsupported.
This does not admit arbitrary RustCrypto libraries or ordinary source loops.
All current proof models reject SHA, including unused or dead occurrences;
native vectors and finite VM tests are not cryptographic or preservation proofs.
The [runtime-call implementation](runtime-calls.md) lowers checked Rust
self/mutual and non-tail recursion through finite compiler-owned function tables
and strict lexical bindings in version-4 IR. Tests distinguish rejection from
divergence and check argument order, unused calls, scopes and resource limits.
The paired [rightmost-tree lesson](https://judeallred.github.io/chialisp-oxide/tutorials/recursive-trees/)
compares native Rust with independent Chialisp and Rue. These are finite execution
checks. The default model checkers reject runtime IR; the separately selected
acyclic scalar model admits bounded nonrecursive scalar tables. It does not
admit these recursive tree helpers. Large acyclic source graphs can retry a
typed legacy expansion limit with a fresh checked table-lowering pass;
successful legacy exports retain their existing route and artifacts.
The [published list-helper port](https://judeallred.github.io/chialisp-oxide/tutorials/last-list-element/)
adds ordinary Rust `Tree::Atom([])` matching and ports Chia gaming's pinned
`last_inner` through an explicit Chialisp module adapter. Nil and nonempty
zero-byte tails have different behavior; exact atom bytes and returned subtrees
are preserved. The helper has source/license provenance and finite comparisons,
without claiming a complete library port or published module identity.
The [owned prefix lesson](https://judeallred.github.io/chialisp-oxide/tutorials/prefix-list/)
adds a proper list onto an arbitrary tail with ordinary moves and restricted
standard Box construction. Its 69 named and 1,183 generated inputs run against
all five builds. Native whole-tree/output limits are testing errors, never
policy rejections; [owned-tree semantics](owned-trees.md) explains the boundary.
The [exact-byte comparison lesson](https://judeallred.github.io/chialisp-oxide/tutorials/atom-not-equal/)
uses ordinary Rust `&[u8]` equality and inequality, with a third pinned published
helper adapter. Empty, padded and non-UTF8 atoms remain distinct byte data.
Custom `PartialEq` and mixed slice/array comparisons remain unsupported; this
pure Boolean example does not establish spend authorization.
The [published byte-key insertion sort](https://judeallred.github.io/chialisp-oxide/tutorials/insertion-sort-by-keys/)
uses ordinary Rust slice ordering and owned recursive outputs. It retains the
exact helper's descending order, equal-key behavior and permissive base cases;
this is a helper adapter, not a port of the complete credential proof checker.

Optimized runtime lowering removes redundant frames while keeping fallible
operands evaluated once in source order. The helper's optimized Rust program
fell from 743 to 369 bytes; its `(1 2 3)` cost fell from 25,933 to 11,568.
The independent Chialisp adapter costs 2,236 and optimized Rue costs 3,814 on
that input, so substantial overhead remains. A pinned baseline and 58 old-artifact
replays make these finite measurements reproducible; they are not a general
performance or compiler-correctness proof.

[The published-source catalog](../corpus/published-puzzles.json) enumerates pinned
repository trees and records its exact discovery scope. It includes Chialisp,
Rue, Rust builders, bindings and host tooling with separate classifications;
source discovery does not mean a file has been ported, executed, or audited.

The dedicated [error study](https://judeallred.github.io/chialisp-oxide/verification/error-study/)
executes limited Chialisp test suites that miss concrete bugs, then records the
Rust diagnostics that reject the corresponding source mistakes, names the layer
that catches each one, and credits the compiled strict ABI and checked
arithmetic through executed corpus cases. It also keeps two policy bugs that
Rust still compiles as negative controls.

## Documentation

The searchable Astro/Starlight site is in [www](../www). It includes tutorials,
three-language source comparisons, a puzzle laboratory, measured bytecode/cost differences,
verification results, supported Rust/ABI references, and a pinned coverage
inventory. Run `pnpm --dir www install && pnpm --dir www dev` for a local preview.
GitHub Pages deployment builds www with pnpm and deploys www/dist through GitHub
Actions at https://judeallred.github.io/chialisp-oxide/.

Puzzle bodies use named condition constructors, return aliases, policy
constants, and explicit amount/time units. Public test-key bytes live in a
separate fixture module; documentation keeps their complete recorded source in
expandable drawers. See the [readability rationale](readability.md).

- [Project goals](../goals.md) and [approach](compiler-approach.md)
- [Verification strategy](verification.md)
- [Rust frontend and limitations](../crates/chialisp-oxide-driver/README.md)
- [Source-derived verifier](../crates/chialisp-oxide-verifier/README.md)
- [Simulator and consensus scope](../crates/chialisp-oxide-simulator/README.md)
- [Initial backend experiment](../experiments/backend/README.md)
- [Chialisp tutorials/reference](https://chialisp.com/)

The compiler supports restricted single-field transparent newtypes, allowing
nominal domain checks through the real [SDK crate](../crates/chialisp-oxide). The
[compatibility module](../sdk/README.md) remains for standalone regression fixtures. General structs
and enums outside the restricted `Tree`/`OwnedTree` and standard `Option` output shapes, general loops,
allocation beyond restricted owned-tree construction, arbitrary external calls,
general references, casts outside the ten fixed-width integer types, and other
unsupported MIR remain rejected. Primitive integer `as` conversions preserve
Rust truncation, sign extension and signedness conversion; unlike checked
arithmetic, narrowing does not reject a value merely because it loses bits.
Boolean, character, floating-point, pointer, `usize` and `isize` casts are outside
that profile. Retained integer-cast nodes require version-7 IR, whose programs
skip optional Rust IR refinement/inlining and remain outside the existing proof
models. Casts eliminated by rustc do not force that capability; backend
optimization and finite regression tests are separate obligations.
The 98-entry tutorial/CHIP inventory is a roadmap; it is not a claim that all
standard puzzles have been reimplemented. A separate
[example inventory](../corpus/tutorial-examples.json) snapshots 12 concrete tutorial
programs, their source spans/license, a naming variant, and supporting workflow
gaps. The inventory records each implemented adapter or canonical program separately
from unported examples and unexecuted supporting workflows.
The parent Intro page remains partial, and no CHIP migration is complete.
See the [canonical Intro walkthrough](https://judeallred.github.io/chialisp-oxide/tutorials/canonical-intro/)
for exact sources, environment contracts, and measured compiler gaps. No production security audit has been
completed. Seven vendored Rue fixes have upstream reports with reproductions,
regression tests and standalone patches: [identity products #108](https://github.com/xch-dev/rue/issues/108),
[strict truthiness #109](https://github.com/xch-dev/rue/issues/109),
[pair reconstruction #110](https://github.com/xch-dev/rue/issues/110),
[quoted nil environments #111](https://github.com/xch-dev/rue/issues/111),
[nested bitwise failure order #112](https://github.com/xch-dev/rue/issues/112),
[canonical Boolean values #113](https://github.com/xch-dev/rue/issues/113), and
[codegen stack exhaustion #114](https://github.com/xch-dev/rue/issues/114).
See [vendor provenance](../vendor/rue-lir/UPSTREAM.md) before upgrading Rue.
