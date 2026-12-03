---
title: Compiler commands
description: Build annotated Cargo exports, validate the genuine Cargo corpus, select serialized artifacts, and inspect regression-only standalone extraction.
---

## Cargo authoring prototype

**WIP prototype. Not ready for use. Do not use for real funds or production puzzles.**

Build the Cargo subcommand, compiler driver and execution CLI with the
repository's pinned nightly, then put them on `PATH`. Cargo discovers
`cargo-chialisp-oxide` as the `cargo chialisp-oxide` subcommand:

```sh
cargo build --locked -p cargo-chialisp-oxide -p chialisp-oxide-driver -p chialisp-oxide-cli
export PATH="$PWD/target/debug:$PATH"
cargo chialisp-oxide check --manifest-path examples/cargo-puzzles/Cargo.toml --locked
cargo chialisp-oxide build --manifest-path examples/cargo-puzzles/Cargo.toml --locked
```

`./scripts/cargo-chialisp-oxide` builds and invokes the same local command without the
`PATH` setup. The SDK and binaries are unpublished. Local installation is
possible with `cargo install --path crates/cargo-chialisp-oxide --locked` and
`cargo install --path crates/chialisp-oxide-driver --locked`; keep the pinned compiler
components installed. Also install `chialisp-oxide-cli` with
`cargo install --path crates/chialisp-oxide-cli --locked` for the `chialisp-oxide run`
and native replay commands below. See the [quickstart](/chialisp-oxide/start/quickstart/).

Ordinary `cargo check` and `cargo test` still check and test the native Rust
library. `cargo chialisp-oxide check` additionally checks every marked export's reachable
CLVM subset and backend lowering. It removes its temporary artifacts rather
than publishing a bundle. `cargo chialisp-oxide build` publishes a successful bundle.

The compiler analyzes a normal Cargo library with `#[chialisp_oxide::puzzle]`
functions. Cargo supplies dependencies, features, edition, build-script output,
and compiler arguments. This follows Cargo's
[external subcommand convention](https://doc.rust-lang.org/cargo/reference/external-tools.html).
There is no implemented `--target clvm` target.

### Create, run and spend

Four commands cover the first-run workflow; each prints its options with `--help`.

| Command | What it does |
| --- | --- |
| `cargo chialisp-oxide new PATH` | Writes an ordinary Cargo library with one puzzle, a native test and the toolchain pin. The SDK dependency is pinned to the commit the tool was installed from, or to the checkout it was built in; `--sdk-path` and `--sdk-rev` override that. |
| `cargo chialisp-oxide run` | Rebuilds, then lists every export with its solution shape, size and puzzle hash. |
| `cargo chialisp-oxide run EXPORT --solution '(...)'` | Rebuilds, then executes that export's CLVM. Exit status 0 means accepted, 2 rejected by the program, 3 inconclusive (a resource or infrastructure failure, which is not evidence of a policy rejection). |
| `cargo chialisp-oxide spend EXPORT --solution '(...)'` | Rebuilds, funds a coin locked by the export in chia-wallet-sdk's simulator and submits a spend bundle to consensus validation. `--amount`, `--blocks` and `--seconds` set up the coin and clock; `--test-key NAME` and `--secret-key HEX` sign matching BLS requirements. |
| `cargo chialisp-oxide test-key NAME` | Prints a key pair derived from the name alone. Its secret is public: simulator use only. |

`run` and `spend` accept the build options below and always execute the bundle
they just built, never an older artifact. `--json` selects machine-readable
output. Neither command touches a network.

- `--curry '(A B)'` curries those values onto the export with the standard
  curry form. They become its leading parameters, `--solution` supplies the
  rest, and `spend` locks the coin with the curried instance's puzzle hash.
- In `--solution`, `@self` is the puzzle hash of the coin being spent and
  `@module` is the export's own hash, so a puzzle that returns change to itself
  can be exercised without copying a hash that changes on every edit:
  `spend vault --curry '(600 1000)' --solution '(@self 100)'`.
- `spend --fund MOJOS` adds a plain coin of that value to the same bundle, for
  a puzzle that creates more value than its own coin holds.

Spends of several puzzle coins together, singletons and CATs still need a Rust
test with the simulator; see
[Test a multi-coin spend in Rust](/chialisp-oxide/validation/multi-coin-test/).

### Package and build options

The prototype selects one library package at a time. `--manifest-path` selects
a manifest; `-p` selects a package and `--lib` explicitly selects its library.
Feature options include `--features`, `--no-default-features`, and
`--all-features`. Cargo's `--locked`, `--offline`, `--frozen`, `--release`,
`--profile`, `--jobs`, verbosity, and quiet options are forwarded by the wrapper.

```sh
cargo chialisp-oxide check --manifest-path examples/cargo-puzzles/Cargo.toml --locked --features strict-cap
cargo chialisp-oxide build --manifest-path examples/cargo-puzzles/Cargo.toml --locked --no-optimize
```

`--no-optimize` skips the optional Rust pipeline: checked constants, forward
success facts, constants again, branch-local integer intervals, legacy tree
guards, bounded helper inlining, runtime frame elision, the lazy canonical-integer
decoder, Rue LIR and static pair codegen. Frame elision applies only to runtime lowering;
the legacy backward guard pass stays disabled there. Rust checks,
ABI validation, and bounded arithmetic remain active in both modes. Existing compiler wrappers are rejected
rather than silently composed with the extraction wrapper.

### Output bundles

The default output root is the selected package workspace's
`target/chialisp-oxide/artifacts/`. `--output-dir PATH` chooses another root. Each
successful default build publishes a new immutable bundle containing `manifest.json`
and each export's typed IR, serialized CLVM hex, disassembly, artifact metadata,
and a bounded schema-2 source receipt. `latest.json` atomically points to the new bundle's manifest. Failed
builds leave the previous successful bundle intact.

The manifest records package selection, compiler and driver identity, Cargo
options, Rue revision, and paths to the entries. Follow those recorded paths;
do not rely on a particular generated entry filename. This is build metadata,
not a complete hash of all source files and transitive inputs.

Default builds retain the selected library's successful compiler file reads
under its package and actual `OUT_DIR`, plus named manifest/build-script
snapshots and the post-Cargo lockfile. Raw bytes preserve BOMs, line endings
and binary inputs. Dependency units, process/environment inputs and the complete
build graph remain outside the capture scope. These declarations do not prove
source authenticity or source/IR/CLVM equivalence.

`build --artifact-only` explicitly emits a legacy schema-1 bundle without this
capture. Capture failures never select that mode automatically. `check` records
no receipt and rejects `--artifact-only`. The
[package registry guide](/chialisp-oxide/reference/package-registry/)
explains exact source attachments, limits and offline import.

`registry add --name payment --module-hash HASH --registry DIR --lock PATH`
pins an exact local package into a separate dependency lock. Add `--object-id ID`
when lookup has multiple envelopes for that hash. The lock destination is explicit;
this operation does not edit Cargo manifests or generate typed bindings. See the
guide's local dependency and host consumer examples.

`registry resolve --lock PATH --registry DIR [--name payment] --json`
checks the complete lock and bounded store without writing or running Cargo,
a compiler or a VM. Optional `--name` filters the displayed pins after all
dependencies and store objects have been admitted. The result records the
exact raw lock digest and each displayed pin's envelope and artifact identities;
it supplies no module bytes or inferred Rust binding. Resolution is independent
of the static source generator's narrower eligibility limits.

`registry generate-rust --lock PATH --registry DIR --name payment --output src/payment_module.rs`
resolves the complete lock and emits an ordinary local Rust helper from the
selected admitted program bytes. Add `--check` to compare an existing source
file without writing. New output is atomic and new-or-identical; differing
existing content is a conflict. Generation runs no compiler or VM and supplies
no nominal argument or solution ABI. The author includes the module, frames
the complete `Tree` environment and runs native Rust, subset and both CLVM
builds separately. See the guide's generated-source workflow and current limits.

`registry generate-witness-rust --lock PATH --registry DIR --name payment --output src/payment_witness.rs`
is a separate explicit route. It emits ordinary local Rust that hashes a
supplied program, checks its fixed lock-derived tree hash, then applies it to
the complete supplied environment. It embeds a 32-byte commitment rather than
the program payload and uses its own bounded host profile. It never retries a
failed static generation implicitly. `--check` and `--json` work as above.
The [witness workflow](/chialisp-oxide/reference/package-registry/#supply-a-program-witness-instead-of-embedding-its-bytes)
shows the changed raw solution framing and puzzle-hash boundary. Runtime
logical-tree commitment under SHA assumptions does not check original wire,
envelope or source identity; generation guarantees no runtime completion or
complete-spend savings.

`registry inspect --clvm-hex-file PATH [--expected-puzzle-hash HASH] [--registry DIR]`
checks a complete reveal and strictly inspects canonical curry structure. The
optional store lookup uses the extracted module hash after checking the full
reveal hash. It opens no store when no module is extracted. See
[reveal inspection and standard bindings](/chialisp-oxide/reference/reveal-inspection/)
for the real observed standard-puzzle fixture, argument decoding and host consumer.

The separate extraction directory is keyed by the driver binary's SHA-256.
The selected library is re-extracted even when Cargo would otherwise consider
it fresh; dependency builds remain cached for that driver identity. An explicit
host analysis target separates library extraction from native build scripts
and procedural macros. It is not a CLVM machine target.

## Build the validated puzzle library

The corpus itself is the ordinary `chialisp-oxide-puzzles` workspace package, declared
in `puzzles/Cargo.toml`. Its modules export annotated functions such as
`chialisp_oxide_puzzles::capped_payment::puzzle`:

```sh
cargo test --manifest-path puzzles/Cargo.toml --locked
cargo chialisp-oxide build --manifest-path puzzles/Cargo.toml --locked
cargo chialisp-oxide check --manifest-path puzzles/Cargo.toml --locked --no-optimize
```

The workspace output root is `target/chialisp-oxide/artifacts/`. Read `latest.json`,
then its bundle manifest, and select the full export name. The entry records
its IR, serialized CLVM, and artifact paths relative to that bundle.

### Execute a selected export

After building the workspace binaries and puzzle bundle, this example selects
the capped-payment export from the real manifest and runs its CLVM:

```sh
python3 - <<'PYTHON'
import json
from pathlib import Path
import subprocess

root = Path('target/chialisp-oxide/artifacts')
pointer = json.loads((root / 'latest.json').read_text())
manifest_path = root / pointer['manifest']
manifest = json.loads(manifest_path.read_text())
entry = next(item for item in manifest['entries']
             if item['entry'] == 'chialisp_oxide_puzzles::capped_payment::puzzle')
subprocess.run(['target/debug/chialisp-oxide', 'run',
                str(manifest_path.parent / entry['clvm']),
                '--solution', '(500)', '--max-cost', '1000000'], check=True)
PYTHON
```

`(500)` satisfies the cap; `(1001)` rejects. `run` prints JSON with outcome,
successful cost when available, and diagnostics. Rejection exits with status 2.
The default cost ceiling is 1,000,000; set it explicitly for reproducible runs.

A CLVM result is not a ledger transaction. `run` cannot establish that
signatures, amount assertions, or time conditions hold in a spend bundle.
Use the ledger simulator for those obligations.

### Replay a retained program against many inputs

`run-batch` takes a JSON array of CLVM assembly strings in a file:

```json
["(500)", "(1001)", "()"]
```

```sh
target/debug/chialisp-oxide run-batch retained.clvm.hex \
  --solutions inputs.json --max-cost 1000000
```

The output is an array of the same typed execution records as `run`, in input
order. Each input gets a fresh allocator and its own cost budget. Exit status 0
means the batch completed; inspect **every** outcome, since policy rejections
and inconclusive resource failures remain separate records. Malformed input or
an invocation error exits nonzero and publishes no partial JSON.

Transport limits are 4,096 solutions, 8 MiB of input JSON, 4 MiB of program hex
and 16 MiB of output JSON. Count bounds apply during parsing. The per-input
cost budget defaults to 1,000,000 and may not exceed 100,000,000 in this bounded
batch interface. These are host transport limits, not guards in a puzzle.
The hashing evidence gate uses batches to replay the exact retained program
bytes without recompiling any source.

## Replay a linked native function

```sh
target/debug/chialisp-oxide native bounded-counter --solution '(999)'
target/debug/chialisp-oxide native bounded-counter --solution '(1000)'
```

The first command returns an accepted JSON outcome with `output_hex` equal to
`8203e8`, the serialized integer 1,000. The second returns a rejected policy
outcome. Both policy outcomes exit with status 0; invocation errors, unknown
slugs, and stale native-oracle inputs exit nonzero.

This helper applies the canonical codec and invokes the actual linked Cargo
policy. Explicit ignored-environment nullary exports parse the supplied CLVM
tree but do not impose an argument-list or typed-scalar check. Raw-tree exports
pass the whole environment as borrowed
tree data; their source determines shape checks. Default exports retain their
strict fixture ABI. The native helper does not execute the VM or
ledger.
Its compiled input snapshot is checked against `puzzles/authoring.json`; a deliberately
changed declared input has been tested to reject until the native oracle is
rebuilt. This prevents changed declared Cargo inputs from silently using an old
native policy, without claiming a complete transitive dependency fingerprint.

## Regenerate the registered corpus

```sh
cargo build --workspace --locked
./scripts/chialisp-oxide validate --output corpus/validation.json
```

Validation builds the Cargo puzzle package once, selects the declared exports,
compiles each IR program in both backend modes, and compiles the authored
Chialisp references independently. The native oracle links that same Cargo
library. Named and generated inputs compare native output/rejection with all
five CLVM builds (Chialisp, Rust off/on, and Rue source off/on); optimized coin puzzles from each language also run separately in the ledger simulator.
A divergence fails the run.

The report's `optimization_pipeline` distinguishes Rust's three optimization
stages from the Rue source compiler's LIR pass. The existing `optimize_lir`
boolean names each off/on build for compatibility; read it together with that
metadata. Rejection and exact returned bytes are compared; optimization may
change execution costs and rejection diagnostics.

`puzzles/authoring.json` declares package, library, export/source mapping, and
local Cargo inputs. Validation and source-derived proof reports record the
same input hashes. The documentation gate checks those fingerprints, exact
fixture/dependency sources, manifest cases, backend agreement, ledger checks,
and formal inputs. These explicit local records are not a complete fingerprint
of all transitive Cargo dependencies.

## Source-derived byte-policy proofs

After building the tools and refreshing the corpus, run the complete
Cargo-extraction, solver and native/VM evidence gate:

```sh
python3 scripts/check-byte-proofs.py
python3 scripts/check-byte-proofs.py --check
python3 scripts/check-byte-proofs.py --self-test
```

The first command executes the checks. `--check` validates recorded freshness
without running Rust, Z3 or the VM. `--self-test` exercises corruption controls.
The [byte-proof guide](/chialisp-oxide/verification/byte-proofs/) explains the
independent whole-environment specification, actual source controls, synthetic
ABI controls and narrower IR-model claim.

The generic verifier accepts an extracted program and independent specification:

```sh
target/debug/chialisp-oxide-verifier proofs/atom-not-equal/original.ir.json \
  --structural-boolean proofs/atom-not-equal/specification.json
target/debug/chialisp-oxide-verifier proofs/atom-not-equal/original.ir.json \
  --structural-boolean proofs/atom-not-equal/specification.json --emit-json
target/debug/chialisp-oxide-verifier proofs/atom-not-equal/original.ir.json \
  --structural-boolean-replay witness.json
```

`--emit-json` emits the five SMT queries without invoking the solver. Replay
requires a complete witness object from the report, runs both compilation
modes, and aborts on resource/infrastructure failures. A refuted model exits
with status 1; a solver or unsupported-model error also exits nonzero, so inspect
the structured result rather than treating any nonzero exit as a counterexample.

## Standalone compiler regressions

Direct source-file extraction remains a research and regression interface.
It is no longer the corpus authoring path. Use a standalone fixture rather
than passing a Cargo module that requires external dependency metadata:

```sh
./scripts/chialisp-oxide build crates/chialisp-oxide-driver/tests/fixtures/guarded_payment.rs --output target/research
cargo build -p chialisp-oxide-driver --locked
target/debug/chialisp-oxide-driver crates/chialisp-oxide-driver/tests/fixtures/guarded_payment.rs --output target/research.ir.json
```

The standalone driver selects the free function named `puzzle` by default and
accepts `--entry NAME`. That option is not a `chialisp-oxide build` flag; Cargo mode
instead discovers annotated exports. Keep compiler-private APIs isolated in
the driver when investigating diagnostics or extending the subset.


## Recorded runtime composition and fresh identity

After the workspace tools are built, inspect the reviewed current record:

```sh
python3 scripts/check-runtime-composition.py
python3 scripts/check-runtime-composition.py --self-test
```

These commands check source/native/typed records, metric/control bindings and
exact historical restoration; they do not rerun the compiler, VM or ledger.
The source-only intermediate is an **unsigned reviewed content-addressed
checkpoint**, linked by the unchanged source-cost transition to the real signed
E20 anchor. It is not presented as a signed source-cost commit.

To check newly extracted bundles, supply both requested modes and the actual
driver. This queries the pinned installed compiler and validates every export
before historical projection:

```sh
target/debug/cargo-chialisp-oxide build --manifest-path puzzles/Cargo.toml \
  --package chialisp-oxide-puzzles --locked --output-dir target/puzzles-on
target/debug/cargo-chialisp-oxide build --manifest-path puzzles/Cargo.toml \
  --package chialisp-oxide-puzzles --locked --no-optimize --output-dir target/puzzles-off
python3 scripts/check-runtime-composition.py \
  --fresh-on target/puzzles-on --fresh-off target/puzzles-off \
  --driver target/debug/chialisp-oxide-driver
```

The directories must come from the annotated `puzzles` Cargo library with the
recorded package/manifest/locked options. The checker does not extract them.
Current source validation is separate from pure restoration; current checkers
never receive restored historical objects. Recorded consistency and fresh
bundle identities do not authenticate execution or prove compiler preservation.

## Active corpus and retained compiler checkpoints

The delegated-conditions append has its own current admission gate. Once its
actual capture and profile have been reviewed, run:

```sh
python3 scripts/check-p2dc-append.py --self-test
python3 scripts/check-p2dc-append.py \
  --fresh-on target/puzzles-on --fresh-off target/puzzles-off \
  --driver target/debug/chialisp-oxide-driver
```

The same normal Cargo extraction commands above produce the two directories.
The checker independently queries the pinned compiler and checks every export,
mode, source and artifact before restoring the retained composed checkpoint.
It does not extract or execute the puzzles. A pending append profile rejects;
an older checkpoint cannot substitute for current validation.

If extraction used extra Cargo arguments, repeat `--fresh-cargo-option=VALUE`
with the **complete expected vector**, in its actual order, including
`--manifest-path`, its path, `--package`, its name and `--locked`. An explicit
`--offline` is part of that vector; it is not silently discarded. This override
is for paired current bundle checks, and is rejected with historical
`--checkpoint-only` mode.

The [composed compiler lesson](/chialisp-oxide/tutorials/guarded-projections/)
reads the immutable 22-puzzle checkpoint. The active corpus adds a separate
component while retaining that P2 policy and measurements. The intermediate
reports remain unsigned reviewed content; the real signed E20 anchor is a
different historical identity. None of these metadata checks authenticates a
binary or proves compiler preservation.
