---
title: Supported Rust
description: The implemented subset, rejected features, arithmetic behavior, and host-configuration limits.
---

A puzzle is real Rust, but only part of the language compiles to CLVM. Code
outside your `#[chialisp_oxide::puzzle]` functions (tests, host tooling) can
use all of Rust; everything those functions call must stay inside the subset.
`cargo chialisp-oxide check` reports the first construct it cannot compile,
with advice on what to write instead, and lists the other unsupported library
calls in the same puzzle so they can be fixed together. Unsupported types and
statements are still reported one at a time.

## What to write instead

| You would naturally write | Status | Write this instead |
| --- | --- | --- |
| `for x in &array`, `.iter()`, `.map()`, `.sum()`, `.rev()`, `.step_by(n)` | not yet | `for i in start..end`, `for i in start..=end`, `for x in array` (by value) and `while`/`loop` work. Write the adapter's logic in the loop body. |
| `enum Action { Pay(u64), Stop }`, `Result<T, E>` | not yet | Enums whose variants carry no data work. For a choice that carries data use separate values, a `bool` or `Option<T>`. |
| An enum inside a tuple, struct or `Option` parameter | not yet | Give the enum its own parameter: only top-level enum parameters are range-checked. |
| `Vec<T>`, `String`, `&str`, slices other than `&[u8]` | no | Fixed arrays, tuples and structs with named fields. |
| A list of conditions whose length or kinds vary | limited | Return a tuple with one element per condition. An optional condition is only correct as the tail of a `Cons<First, Option<Last>>`. An `Option<Condition>` or an array of conditions *inside a tuple* compiles but is not enforced by consensus; the build, `run` and `spend` warn about it. |
| `option.map(\|v\| v + k)` with a closure that reads a variable, `map_or_else`, `filter`, `take` | not yet | `is_some`, `is_none`, `unwrap_or`, `unwrap`, `expect("message")` and `value?` work, and `map`, `map_or`, `and_then`, `unwrap_or_else`, `is_some_and` and `is_none_or` work with a closure that uses only its own parameters. For the rest use `match`, `if let`, `let ... else`, `matches!`. |
| `a.checked_add(b)`, `a.wrapping_add(b)`, `a.pow(n)`, `a.clamp(x, y)`, signed `saturating_*` | not yet | `a.min(b)`, `a.max(b)` and unsigned `saturating_sub`, `saturating_add` and `abs_diff` work. Plain `+ - * / %` already reject the spend on overflow; write other logic with `if`. |
| `amount.to_be_bytes()`, `[x as u8, ..]` from runtime values | not yet | There is no integer-to-bytes conversion. If the bytes are hashed or signed, take them as a `[u8; N]` argument and decode the number from them with shifts. |
| `array[0] = x`, `array.len()` | not yet | Reading `array[i]` works with a literal or a `usize` variable (`let mut i = 0; while i < 3 { .. array[i] .. }`, `for i in 0..3`, `array[n as usize]`). To change an element build a new array. |
| Default trait methods; generic functions | not yet | A trait method works when implemented directly for a concrete type in your crate (including `==` and `!=` from `PartialEq`); otherwise write a concrete function. |
| A closure that reads a surrounding variable, unless it is a `move` closure | not yet | Write `move \|v\| v + k`, or pass the value as a parameter. Closures that use only their parameters can be called directly and passed to `Option::map`, `map_or`, `and_then`, `unwrap_or_else`, `is_some_and`, `is_none_or` and `bool::then`. |
| `usize` in a puzzle's parameters or result; `isize`, `bool as u8`, `u8::try_from(x)`, `enum as u8` | no | `u8`–`u128`/`i8`–`i128` (`usize` is fine as a local, such as a loop counter or `n as usize`), `u8::from(flag)`, `u128::from(x)`, `x.into()`, `x as u8`, `match`. |
| `&mut T`, `static mut`, generic structs | no | Values and reassignment of whole locals, `const` items or immutable `static` items, structs with named fields or tuple structs such as `struct Point(u8, u64);`. |
| `assert!(ok, "price is {price}")` | not yet | A literal message without placeholders (`assert!(ok, "price too low")`) or no message. |

These work as in ordinary Rust:

- fixed-width integers and `bool`; byte arrays and `==` on them; tuples; fixed arrays;
- structs with named fields (as arguments, results, constants and locals), single-field
  `#[repr(transparent)]` newtypes, and methods taking `self` or `&self`;
- enums whose variants carry no data: as parameters, results, constants and locals, with
  `match`, `matches!` and derived `==`/`!=`;
- `Option<T>` arguments, values and struct fields with `match`/`if let`/`let ... else`,
  the methods `is_some`, `is_none`, `unwrap_or`, `unwrap` and `expect`, `?` inside a
  function that returns `Option`, and `flag.then_some(value)`;
- `if`, `match` on integers and booleans, match guards (`Some(v) if v > 3 => ..`) and
  `ref` bindings, early `return`;
- `while`, `loop` with `break` and `continue`, `for i in start..end` and
  `for i in start..=end` over integers, and `for x in array` over a fixed array,
  including nested loops;
- helper functions, recursion, and shared references to these values (`&T` parameters);
- trait methods and operators (`impl Mul for MyType`, derived `PartialEq`) implemented
  directly for a concrete type in your crate;
- `as` between integer types, `const` items, and the integer helpers `min`, `max`,
  and unsigned `saturating_sub`, `saturating_add` and `abs_diff`;
- `assert!`, `assert_eq!`, `assert_ne!`, `panic!()`, `unreachable!()` and `debug_assert!`,
  with or without a literal message.

A loop costs VM work for every iteration and a loop that does not end exhausts
the cost budget, which fails the spend. Bound every loop by something the
puzzle checks.

The rest of this page is the precise contract for each capability.


Cargo supplies the selected library's actual edition, features, dependencies,
and generated source. Mark each exported free function with
`#[chialisp_oxide::puzzle]`; several marked functions can coexist without a special
function name. The annotation preserves the function body.
For closed expressions that must preserve an unrestricted original environment,
parameterless exports can explicitly opt into
`#[chialisp_oxide::puzzle(environment = "ignored")]`. Parameterized functions
cannot use this option. Ordinary annotations keep the strict typed argument
ABI; see [ignored environments](/chialisp-oxide/reference/abi/#explicitly-ignored-environments).

Extraction uses `nightly-2026-07-14`, reporting Rust 1.99.0-nightly. Ordinary Rust
analysis, including type and borrow checking, must succeed before typed MIR
lowering. No `RUSTC_BOOTSTRAP` is required. Printed MIR is not parsed. The
installed pinned compiler and matching unmodified standard library are trusted.
Target configuration and actual loaded core/alloc/std and primitive-owner
locations must use the pinned installation. Canonical aliases work; relocated
roots, custom targets and backend overrides reject. These checks do not
authenticate installed bytes. See
[compiler trust](/chialisp-oxide/reference/compiler-trust/) and the
[toolchain trust notes](https://github.com/judeallred/chialisp-oxide/blob/main/docs/toolchain-trust.md).

## Implemented values and control flow

- `bool`, `u8`–`u128`, `i8`–`i128`, unit, tuples, and fixed arrays of up to 256 items.
- Bounded standard `Option<T>` outputs: `None` encodes nil and `Some(value)` a
  one-element proper list. Construction, whole-value assignment and opaque
  monomorphic helper passing are supported, including optional `Cons` tails.
  Version-8 exports also accept optional arguments and ordinary by-value
  `match`/`if let` inspection, with exact nil/singleton and complete payload
  validation. Older v6/v7 entry contracts stay output-only. Generic methods,
  references to `Option` and owned/drop payloads remain rejected. This is a closed
  version-6 capability, not general enum support. See
  [optional output lists](/chialisp-oxide/reference/optional-lists/).
- Local values, tuple fields, comparisons, boolean negation, `if`, integer and
  boolean `match`, and acyclic control flow.
- Checked `+`, `-`, `*`, `/` and `%`, plus width-preserving integer shifts;
  overflow, zero divisors and invalid shift counts reject the puzzle.
- Built-in integer `&`, `|`, `^` and `!` at each supported signed/unsigned
  width; `bool` also supports strict `&`, `|` and `^`. These do not add
  wrapping arithmetic. Checked integer shifts are supported with explicit count guards. See [bit masks](#bit-masks-and-evaluation-order).
- Primitive integer `as` casts between all ten fixed-width signed/unsigned
  types (`i8`–`i128`, `u8`–`u128`). Narrowing truncates bits rather than rejecting
  overflow; widening and signedness changes follow Rust. See
  [integer conversions](#integer-casts-preserve-rust-conversion-rules).
- `assert!`, `assert_eq!`, `assert_ne!` and `panic!` as puzzle rejection, with a
  literal message or none. The message is not compiled: a rejection carries no
  text on chain. Messages with placeholders (`"{value}"`) are rejected because
  their formatting calls are outside the current subset. The standard panic
  entry points are recognized by their actual core identities.
- Enums whose variants carry no data, declared by hand in the local crate
  with ordinary representation (no generics, `#[repr]`, explicit discriminants,
  `Drop` or macro) and at most 256 variants. A value is its variant index in one
  unsigned byte. An exported enum parameter is range-checked before the body
  runs, so a solution byte that names no variant rejects; an enum nested inside
  another exported parameter type is refused. `match`, `matches!` and derived
  `==`/`!=` work; `as` casts do not.
- `while` and `loop`, with `break`, `continue` and early `return`, including
  nested loops and loops inside helpers. Each loop header becomes a recursive
  runtime function whose parameters are the variables live across an
  iteration; arithmetic, assertions and calls in the body keep their strict
  rules. `for i in start..end` over fixed-width integers is recognized through
  the actual core `Range`, `IntoIterator::into_iter` and `Iterator::next`
  language items. `for i in start..=end` uses the `RangeInclusive` struct
  and its `new` language item, and `for x in array` uses the iterator type
  that core's `IntoIterator for [T; N]` returns, for arrays of at most 256
  drop-free elements; the array is taken by value, which copies it. `rev`,
  `step_by`, borrowed arrays (`&array`, `.iter()`), slice iterators and
  iterator adapters remain rejected. A loop that never ends exhausts the VM
  cost budget; that is a resource failure, not a policy rejection.
- `min` and `max` on fixed-width integers (methods and `core::cmp::min/max`),
  and on unsigned integers `saturating_sub`, `saturating_add` and `abs_diff`.
  They lower to the comparison and checked arithmetic that define them, reached
  only on the branch where it cannot overflow, and are recognized by their
  actual core identities at a primitive integer type. A local method with the
  same name keeps its own body.
- Trait methods that rustc resolves to one concrete, nongeneric implementation
  in the local crate or the SDK: a local trait implemented for a local type,
  operator traits such as `Mul`, and `PartialEq::eq` (derived or hand-written).
  The implementation's real body is lowered like any helper. `!=` on a type
  that does not override `ne` is the core default, the negation of that `eq`.
  Other default methods, generic implementations, `dyn` dispatch and library
  implementations remain rejected.
- Shared references to supported plain values: `&T` parameters, `&self`
  methods and local borrows of integers, booleans, byte arrays, tuples, arrays,
  local structs and newtypes. A shared reference lowers as the referent's value
  at the point of the borrow, which is what every read through it observes in
  Rust because the referent cannot change while borrowed. Types with interior
  mutability and mutable references remain rejected.
- Immutable `static` items of integers, booleans, byte arrays, tuples, arrays,
  local structs and newtypes. rustc evaluates the initializer and it is read
  exactly like a `const` of the same type. `static mut`, statics with interior
  mutability, statics holding references or `Option`, thread-local and foreign
  statics remain rejected.
- Local/SDK helpers, including lifetime-only generics for borrowed and owned trees. Acyclic
  source graphs inline into expressions; self, mutual, and non-tail recursion
  use a closed runtime function table. Type/const generic functions remain rejected.
- Immutable internal local function pointers may select among fully validated safe local
  function items or checked noncapturing closures coerced to function pointers,
  and pass to local helpers. Version-9 records their closed target dispatch.
  A separate concrete move-closure route admits whole-root Copy/drop-free primitive,
  fixed tuple/array and actual immutable SDK Tree captures with creation snapshots.
  Exported callable ABI, callable returns/storage, shared/projected/owned/custom-ADT
  captures, closure joins/escapes and general `Fn` traits,
  pointer comparisons and address conversions remain rejected. See
  [the callable contract](https://github.com/judeallred/chialisp-oxide/blob/main/docs/local-callables.md).
- Named scalar/fixed-byte constants and bounded nested tuple, array, `Cons`, named-record
  and transparent-wrapper constants: policy terms, typed amounts, hashes and public
  fixture keys. See [named aggregate constants](#named-aggregate-constants).
  The separate restricted tree route also lowers supported promoted shared
  constants from their real MIR; it does not grant general pointer constants.
- Byte-array parameters and constant byte arrays, with a byte-string ABI.
  A byte-string literal can be written where it is used, for example
  `Message32(*b"...")` or `let tag = *b"cafe";`.
- Ordinary `==` and `!=` on immutable `u8` slices and identical `[u8; N]`
  arrays through immutable references, within the existing 256-element limit.
  Actual primitive standard `PartialEq` implementations are resolved before
  logical type erasure. Mixed slice/array comparisons, custom trait
  implementations and arbitrary tree equality remain unsupported. See
  [exact atom bytes](/chialisp-oxide/tutorials/atom-not-equal/).
- Ordinary `<`, `<=`, `>` and `>=` on those same primitive byte types use
  unsigned lexicographic ordering, matching CLVM `>s`. Proper prefixes come
  first; padding and high-bit bytes remain data. The actual standard
  `PartialOrd` members and concrete implementations are checked separately
  from equality. This adds neither numeric decoding nor custom trait dispatch.
  See [order entries by byte keys](/chialisp-oxide/tutorials/insertion-sort-by-keys/).
- Nongeneric, single-field `#[repr(transparent)]` nominal wrappers declared
  locally or in the vetted SDK, over supported nonzero-size values.
  Rust checks their identity; lowering erases
  them to the inner ABI type. See [typed puzzle helpers](/chialisp-oxide/tutorials/typed-sdk/).
- Local nongeneric structs with named fields, or tuple structs with two or
  more fields, over bounded supported value fields, using
  declaration-order tuple ABI. Construction, by-value passing, moves and bounded
  record-root field updates retain strict snapshots. See [named value records](#named-value-records).
- Vetted by-value SDK methods such as `Amount::from_mojos`, `.mojos()`,
  `.is_at_most()`, `Timestamp::from_unix_seconds`, and `.unix_seconds()`.
  `Amount` and `Timestamp` compare with `<`, `<=`, `>`, `>=`, `==` and `!=`,
  and `Amount` adds and subtracts with `+` and `-`; overflow or a negative
  result rejects the spend.
  The SDK's small transparent values support implicit `Copy` reuse. Explicit
  `.clone()` calls remain unsupported because their borrowed receiver and trait
  dispatch are outside the accepted subset.
- Fixed-array construction, repeats, and reads such as `values[0]` or
  `values[i]` with a `usize` local.
  Byte arrays keep their exact atom ABI; other arrays use index-order proper
  lists. See [fixed arrays and indexing](#fixed-arrays-and-indexing).
- Empty-slice patterns on supported atom slices, such as `Tree::Atom([])` or
  `OwnedTree::Atom([])`.
  Nil matches; nonempty zero bytes do not. The frontend validates the complete
  pinned MIR metadata-test chain and erases its compiler-generated pointer and
  `usize` intermediates. General slice lengths/indexing and raw pointers
  remain rejected. See the [published list helper](/chialisp-oxide/tutorials/last-list-element/).

Byte arrays and tuple-like products use different encodings. The compiler does
not use Rust's native in-memory layout as an on-chain ABI.

The [byte-policy proof guide](/chialisp-oxide/verification/byte-proofs/) checks
the actual Cargo IR of one strict byte-argument/Boolean export against an
independent whole-environment specification. It covers the original, five real
source controls and two labeled synthetic ABI edits, with nonvacuity checks and
selected native/retained-program replays. This model result is separate from
frontend support tests: it does not prove standard-library bridging, the
emitted decoder, complete Rust/Chialisp parity or compiler preservation.

## Bit masks and evaluation order

Use named constants to explain each bit's meaning. A mask can express which
features a policy allows; it does not establish who may exercise them.

```rust
const READ: u8 = 0b0000_0001;
const WRITE: u8 = 0b0000_0010;
const KNOWN: u8 = READ | WRITE;

#[chialisp_oxide::puzzle]
pub fn validate_flags(flags: u8) -> bool {
    assert!((flags & !KNOWN) == 0);
    (flags & WRITE) != 0
}
```

Here `!KNOWN` is the 8-bit value `0b1111_1100`. It is not CLVM's unbounded
complement, which would be negative. The frontend lowers unsigned complement
as XOR with the maximum of the actual Rust width. Signed complement uses XOR
with -1; signed values retain two's-complement semantics. Bitwise results stay
within the original type, while the exact numeric ABI still rejects padded,
out-of-range and incorrectly signed inputs. This is integer arithmetic, not a
byte-string comparison or operation on serialized CLVM.

On Boolean values, `left & right` and `left | right` evaluate **both** operands.
`false & check()` still calls `check()`, and `true | check()` does too.
Use `&&` or `||` when the intended policy is conditional evaluation. Failure
and divergence in a required operand must remain observable in either compiler
mode. These distinctions follow the [Rust operator rules](https://doc.rust-lang.org/reference/expressions/operator-expr.html#arithmetic-and-logical-binary-operators).

The compiler regressions extract actual Cargo sources, compare native results,
exercise strict/lazy failures and recursive calls, and execute both optimization
modes. Separate fixed-width SMT models check bitwise identities and detect
mutations. Those model checks do not prove MIR extraction or CLVM lowering.

```sh
cargo test --locked -p chialisp-oxide-driver --test bitwise
cargo test --locked -p chialisp-oxide-ir --test bitwise
cargo test --locked -p chialisp-oxide-verifier --test bitwise
```

A caller can supply any `u8` at this boundary. The assertion rejects unknown
bits; no Rust type or mask supplies signature authorization, fee policy or
conservation. Checked integer shifts are supported; rotations and wrapping
addition remain outside the supported subset. SHA-256 is available only through the
[reviewed SDK bridge](/chialisp-oxide/reference/hashing/); it does not admit
arbitrary cryptographic dependencies or loops.

## Named value records

A local named struct can group policy terms while Rust checks its nominal type:

```rust
pub struct Terms {
    pub recipient: chialisp_oxide::PuzzleHash,
    pub amount: chialisp_oxide::Amount,
    pub deadline: u32,
}

#[chialisp_oxide::puzzle]
pub fn extend(mut terms: Terms, blocks: u32) -> Terms {
    terms.deadline = terms.deadline + blocks;
    terms
}
```

The CLVM value is a proper list in declaration order: `(recipient amount deadline)`.
This structural wire shape does not retain a Rust type name or native memory
layout. Nominal checks happen in rustc before lowering. Constructor fields may
appear in a different source order; their source evaluations remain strict.
Moves, by-value helpers, whole-value assignments and bounded field updates
operate on evaluated snapshots through the existing runtime function table.
Updates of ordinary tuple or array roots do not gain this record route.

The initial profile requires an ordinary local declaration with 1–256 named
fields, no generics, no custom `Drop` and no macro-generated declaration. Fields
may contain fixed-width integers, Boolean, unit, bounded fixed arrays, tuples,
reviewed transparent wrappers and nested admitted records. References, pointers,
platform-sized integers, owned values, arbitrary external structs, general enums,
`Cons` and `Option` payloads are excluded, including zero-length occurrences.
Explicit C, packed or aligned layouts are excluded. Existing SDK pair, optional,
tree and transparent-wrapper routes keep their separate contracts. An admitted
record can itself be a component of SDK `Cons` or an `Option`; this does
not admit those types as fields inside the record. `None` remains nil and
`Some(record)` is one list element containing the record proper list. Version 8
also admits that optional record as an entry value and by-value match target.

Original Rust field types and the native layout are checked before logical
erasure. Type discovery stays within 4,096 nodes and depth 32; field-update copies
are charged before construction against the existing expression/work limits.
The [actual Cargo regression tests](https://github.com/judeallred/chialisp-oxide/blob/main/crates/chialisp-oxide-driver/tests/named_structs.rs)
compare native values and exact independently compiled Chialisp output in both
Rust optimization modes. These bounded regressions add no new IR format, nominal
wire identity or compiler-preservation proof.

## Fixed arrays and indexing

Use ordinary Rust arrays for a fixed number of values:

```rust
#[chialisp_oxide::puzzle]
pub fn repeated(value: u64) -> [u64; 3] {
    [value; 3]
}

#[chialisp_oxide::puzzle]
pub fn first_byte(bytes: [u8; 1]) -> u8 {
    bytes[0]
}
```

Non-byte arrays encode as proper lists in index order, including arrays of
supported local records. `[u8; N]` remains one exact-length atom, and a selected
byte becomes a canonical unsigned integer: byte contents `80` yield integer
128 with atom contents `0080`. Zero and leading zero bytes remain valid input
data. The existing immutable `&[u8; N]` representation supports the same literal
reads; this adds no general pointer/reference admission.

The frontend accepts in-bounds literal indices through an exact typed-MIR
bounds-check plan. It checks original fixed-value element types and every use
of the compiler's `usize` scratch locals.

A position held in a `usize` local is selected at run time:

```rust
#[chialisp_oxide::puzzle]
pub fn total(values: [u64; 4]) -> u64 {
    let mut sum = 0;
    for i in 0..4 {
        sum += values[i];
    }
    sum
}

#[chialisp_oxide::puzzle]
pub fn pick(values: [u16; 3], position: u8) -> u16 {
    values[position as usize]
}
```

`usize` is a 64-bit unsigned local on the pinned hosts, with the same checked
arithmetic as `u64`. It may not appear in an exported parameter or result, so
its width never becomes part of a puzzle's ABI. Rust's own bounds check is
compiled: a position past the end rejects the spend, as native Rust panics. The
selection compares the position with each element's index in turn, so its cost
grows with the array length. `for x in array` visits the elements the same
way. Indexed assignment, dynamic slices, element references, `len()` and
iterating a borrowed array remain unsupported. The
indexing profile excludes `Option`, `Cons`, trees, drop
values and arbitrary containers; their existing construction capabilities are
separate. Fixed scalars, unit, tuples, nested arrays, supported transparent
wrappers and local records fit the read profile.

Computed initializers evaluate once in source order, including through a helper
that repeats its argument, and later assignments do not change an earlier array
snapshot. Discarded or zero-length arrays still evaluate failing/divergent
initializers; lazy branches remain lazy. Strict captures reuse existing runtime
IR while total argument/constant copy chains can retain the legacy route. The
[actual Cargo regressions](https://github.com/judeallred/chialisp-oxide/blob/main/crates/chialisp-oxide-driver/tests/fixed_arrays.rs)
compare native Rust, independent Chialisp and both optimization modes, including
all 256 byte values and malformed shapes/lengths. They distinguish deliberate
VM resource controls from program rejection.

The 256-element type bound does not promise every layout fits existing backend
budgets. For example, the tests retain a source/IR-admitted 64-integer input
that exceeds the unchanged CLVM expansion nesting budget. That is a compiler
resource failure, not a policy rejection or proof of unsafe behavior. These
features add no new wire format or compiler-preservation proof.

## Named aggregate constants

Keep related policy data together using ordinary Rust constants:

```rust
const TERMS: (u8, u128, u16, bool) = (7, u128::MAX, 513, true);

#[chialisp_oxide::puzzle]
pub fn terms(_selector: u8) -> (u8, u128, u16, bool) {
    TERMS
}
```

The `_selector` still receives the default exact typed environment validation.
Tuples encode as proper CLVM lists; a validated `Cons<First, Rest>` constant
retains its explicit pair shape, including an improper tail. Nested tuples,
admitted local named records, bounded fixed arrays, transparent wrappers and
`const fn`-computed values are supported when all leaves are fixed-width integers, `bool`, unit or `[u8; N]` with `N <= 256`.
The complete original type graph must fit the existing depth/4,096-node limits,
and native storage must fit 65,536 bytes before evaluation. Rustc supplies actual
field offsets, so Rust padding and field reordering do not change logical order.

Reference/pointer, `Option`, tree and arbitrary container
payloads remain unsupported in this aggregate-constant route, including
zero-sized or zero-length occurrences. The existing borrowed-tree constant
route above is separate. Constants lower to existing IR constructors rather
than a new ABI or a new proof-model capability. The
[actual Cargo tests](https://github.com/judeallred/chialisp-oxide/blob/main/crates/chialisp-oxide-driver/tests/aggregate_constants.rs)
check native values, independent Chialisp, both optimization modes, strict
failures, malformed environments and admission limits; these are finite tests,
not a compiler-preservation proof.

## Runtime calls and borrowed recursion

Ordinary Rust functions can recurse over the supported immutable tree type:

```rust
use chialisp_oxide::Tree;

#[chialisp_oxide::puzzle(environment = "raw")]
pub fn rightmost<'a>(tree: &'a Tree<'a>) -> &'a Tree<'a> {
    match tree {
        Tree::Pair(_, rest) => rightmost(rest),
        Tree::Atom(_) => tree,
    }
}
```

Cargo extraction automatically selects version-4 IR for a reachable recursive
call graph. Each actual function body is lowered once into a finite closed
table; calls cannot select code supplied by the solution. Function-local typed
bindings retain unused calls and prevent reevaluating their results. Argument,
tuple, pair, and binary operand evaluation is strict and left to right. Each
callee starts with fresh locals; branch selection remains lazy.

Runtime functions support the named-record field updates described above. For
a tuple, array or transparent wrapper used on its own, construct and assign a
complete replacement instead. Constants and promoted shared
values retain their bounded acyclic lowering path. CFG loops and broader shared,
projected or owned closure captures remain unsupported. Dynamic CLVM application is available through the
[narrow SDK `apply` bridge](https://github.com/judeallred/chialisp-oxide/blob/main/docs/dynamic-apply.md)
over admitted borrowed trees; this does not broaden Rust dependency admission.
The separate version-9 [local callable profile](https://github.com/judeallred/chialisp-oxide/blob/main/docs/local-callables.md)
admits immutable pointers to checked safe local function items and checked
zero-environment closures coerced to those pointers, including direct helper
parameters. Concrete local `move` captures use an explicit immutable environment
argument through the same v9 operations; only actual core Fn calls for that
closed capture profile are admitted. Generic Fn helpers and other direct closure
profiles remain excluded. Restricted owned tree construction is described below.
Runtime recursion does not bypass rustc borrow checking or permit escaping local
references. The input-policy attributes are unchanged; see the
[version-4 wire contract](/chialisp-oxide/reference/abi/#ir-version-4-and-export-markers).

Native comparisons use finite depths. Deliberate nontermination runs only inside
CLVM with a cost bound; resource exhaustion is inconclusive, not policy
rejection. The default scalar/tree SMT APIs reject runtime IR, including dead
calls and unused tables. The explicit
[acyclic scalar mode](/chialisp-oxide/verification/formal/#check-nonrecursive-scalar-helpers-explicitly) admits bounded,
nonrecursive scalar function tables over its stated typed post-ABI domain; it
still excludes recursion, SHA, apply, bytes, explicit pairs, optional outputs,
division/remainder and shifts.
Finite witness replay is execution evidence rather than a termination or
compiler-preservation proof. Durable regressions are documented
in [runtime calls](https://github.com/judeallred/chialisp-oxide/blob/main/docs/runtime-calls.md).

## Owned tree outputs with the alloc feature

Enable the facade's opt-in `alloc` Cargo feature to use `OwnedTree<'a>`:

```rust
pub enum OwnedTree<'a> {
    Atom(&'a [u8]),
    Pair(Box<Self>, Box<Self>),
}
```

Atom bytes remain borrowed; pair nodes have ordinary Rust ownership. Functions
can consume an input tree, move its children out of their boxes, and construct
an owned result without returning a reference to a stack-local node. Shared
reads followed by a move still pass normal rustc borrow checking. This enables
the [published prefix helper](/chialisp-oxide/tutorials/prefix-list/), which copies
a proper list's outer spine onto an arbitrary final tail.

This is a restricted value interpretation of the actual standard `Box` with
its default `Global` allocator, not general heap or standard-library support.
The compiler checks the recursive two-variant shape, actual Box identities,
constructor calls, and complete compiler-generated metadata use chains. It
keeps the original typed MIR intact. Atom/pair values have the existing tree
ABI; addresses, allocation identity, and Rust memory layout are not exposed.
Standard cleanup can be erased only for the validated pure owned shape, while
initializers and their failures remain strict.

Custom `Drop`, other Box pointees or allocator parameters, visible global
allocator overrides on owned exports, pointer comparisons, raw-pointer
conversion, leaks, and `mem::forget` remain rejected. The default facade has no
heap feature enabled; unannotated native Rust can still use ordinary containers.

Native owned-tree comparisons check whole input trees and the prefix result's
depth before constructing boxed inputs or entering the policy panic adapter.
Codec, allocation, and host-bound errors are inconclusive. Output encoding
consumes trees iteratively, including when it encounters an output resource
limit, so that an error does not leave a deep recursive output destructor.
These safeguards do not claim that arbitrary native Rust cannot exhaust memory.

The separate Lean experiment proves manually authored finite-tree algorithms
against list specifications. It does not prove Rust ownership erasure or
Rust/MIR/IR/CLVM preservation. Recursive owned exports still use version-4 IR,
which the current SMT model APIs reject.

## Explicit wire pairs

`chialisp_oxide::Cons<Head, Tail>` is the narrow vetted SDK struct exception.
Struct literals, field reads, nested concrete supported types, moves and
snapshot-preserving complete reassignment are checked through actual MIR.
Its two fields encode one CLVM pair, while tuples retain their proper-list ABI.
A `Tree` tail may be an atom or an improper pair. Field construction and unused
initializers stay strict; the default input ABI validates both fields.

This does not admit structs outside the separately checked local-record and
transparent-wrapper profiles, generic helper functions or custom Drop.
The frontend validates the real SDK ADT identity and shape rather than its
spelling. Pair-capable programs use IR v5, v6 with optional outputs, v7 with
integer casts, or v8 with optional entry/inspection capability. They retain proper argument frames; optional-capable programs
conservatively skip Rust IR refinement and inlining. Current SMT models reject
both capabilities explicitly. See the
[wire-pair ABI](/chialisp-oxide/reference/abi/#explicit-pairs-with-conshead-tail).

## Rejected features

The narrow borrowed-tree exception supports the SDK's immutable `Tree<'a>`
representation: `Atom(&'a [u8])` and `Pair(&'a Tree<'a>, &'a Tree<'a>)`, shared
reborrows, construction, pattern matching, lifetime-only helpers and supported
promoted constants. The frontend validates the actual enum shape and lowers
real helper/constant MIR; a familiar name does not grant intrinsic semantics.
It does not admit arbitrary enums, mutable references, or allocation. Recursive
functions can traverse these borrowed values without changing Rust ownership. See the [raw environment ABI](/chialisp-oxide/reference/abi/#explicit-raw-tree-environments).

Mutable references, references to types with interior mutability, type/const generic functions, arbitrary external function calls, iterators other than integer ranges and fixed arrays by value,
allocation beyond the restricted owned-tree Box route, structs outside the
closed local-record/transparent-wrapper profiles and enums that carry data,
floating point, and casts outside the fixed-width integer profile are not
implemented in the accepted subset. Boolean, character, floating-point and
pointer casts are excluded. `usize` is admitted only as a 64-bit local inside
a puzzle and never in an exported signature; `isize` remains unsupported. Unsafe code is forbidden by rustc's
`-Funsafe-code`, including unsafe code that MIR might otherwise eliminate.

The transparent-wrapper exception requires a nongeneric declaration, local or
from the vetted SDK, with one supported nonzero-size field, no custom `Drop`, and no
macro-generated declaration. Extra fields, even zero-size ones, are rejected.
Other structs and enums remain unsupported outside the separate local
[named-record profile](#named-value-records); unrelated external wrappers remain
unsupported. Concrete vetted SDK helper calls are supported;
resolving an ordinary Rust dependency through Cargo does not establish that its
function bodies can be lowered.

Copying an amount value is allowed. Neither these traits nor the domain names
enforce asset conservation, authorization, or double-spend prevention.

These restrictions apply to exported reachable code. The Cargo consumer's
unannotated native-only formatting/allocation function can compile and run
normally because it is not reachable from a marked entry. The selected library
and SDK still forbid unsafe code and unstable source features.

The internal IR enumerates some future operations. An enum variant is not a
supported language feature: validation rejects operations without implemented,
tested lowering.

## Arithmetic and evaluation

Overflow checks and debug assertions are enabled independently of the host
Cargo profile. `u64::MAX + 1` must not become an unbounded CLVM integer.
Explicit wrapping and overflowing arithmetic methods are rejected.

The [Rust operator reference](https://doc.rust-lang.org/reference/expressions/operator-expr.html)
defines the source arithmetic contract.

Checked integer `/` and `%` retain Rust truncation toward zero, including
rejection for a zero divisor and for signed `MIN / -1` or `MIN % -1`. They are
not CLVM arbitrary-width floor division. Integer shifts reject negative or
width-sized counts, discard shifted-out left bits, and use arithmetic right
shift for signed values. Explicit raw CLVM helpers use tree/atom
inputs and the reviewed `apply` bridge; their native test route requires the
`vm` feature and executes the pinned VM. These interfaces have different numeric
and byte contracts and do not add those operations to the scalar proof models.

Unused failing computations are still significant. If a helper rejects and its
returned value is unused, strict Rust evaluation requires rejection. The IR's
sequence nodes retain this obligation for the legacy acyclic route. Runtime
IR uses strict typed bindings and explicitly evaluates operands once, left to
right. A failure or diverging call in an unchosen branch remains lazy.

## Integer casts preserve Rust conversion rules

An `as` conversion changes the numeric value according to Rust's
[integer-cast rules](https://doc.rust-lang.org/reference/expressions/operator-expr.html#numeric-cast).
It is not a checked-arithmetic operation or an application range check. Both
source and destination must be one of `i8`, `i16`, `i32`, `i64`, `i128`, `u8`,
`u16`, `u32`, `u64` or `u128`.

```rust
#[chialisp_oxide::puzzle]
pub fn convert(value: i16) -> (i8, u8, i32, u32) {
    (value as i8, value as u8, value as i32, value as u32)
}
```

For input `-1`, the result is `(-1, 255, -1, 4294967295)`. Signed widening
preserves the sign; widening a negative signed source to an unsigned destination
also extends the sign before interpreting the destination's bits. For input
`256`, the result is `(0, 0, 256, 256)`: both narrow conversions retain only the
low eight bits. Converting `128` to `i8` produces `-128`, while converting it to
`u8` produces `128`. No overflow panic is implied by any of these casts.

By contrast, checked `u8` addition of `255 + 1` rejects. If a conversion must
reject out-of-range input, write that policy before the cast:

```rust
#[chialisp_oxide::puzzle]
pub fn checked_byte(value: i16) -> u8 {
    assert!(value >= 0 && value <= 255);
    value as u8
}
```

This returns `255` for `255` and rejects `256` or `-1`. A cast alone would not
establish that constraint. Source operands still evaluate once, including a
failing or diverging operand whose converted result is discarded; lazy branches
retain Rust's ordinary behavior.

An integer conversion does not reinterpret the serialized CLVM atom. The source
ABI still rejects noncanonical or out-of-range input. The `u8` integer `128`
encodes as canonical integer bytes `0x0080`; a one-byte array containing `128`
encodes as `0x80`. A numeric cast does not turn one representation into the other.
The explicit raw CLVM interfaces retain their own atom contracts.

Programs retaining an integer-cast node in the checked IR use the version-7
capability. A source cast that rustc eliminates, such as an identity cast,
does not force that capability. Older readers reject the version-7 envelope
rather than silently treating a retained cast as ordinary arithmetic.
Cast-capable programs conservatively skip optional Rust IR
refinement and helper inlining; backend optimization may still run. Programs
without casts retain their existing lowering route. No cost improvement follows
from adding the capability.

Current proof models reject cast-capable programs, including cast nodes retained
in discarded expressions or unused IR functions. The conversion examples and compiler regressions are
finite execution evidence, not compiler-preservation proofs.

`From::from` and `Into::into` are recognized through the actual core `From`
and `Into` traits when both types are primitive: between two integers where
every source value fits (`u64::from(byte)`, `let wide: i64 = small.into()`)
they are the same conversion as the `as` cast, and from `bool`
(`u8::from(flag)`) they give one or zero. A `From` implementation written for
your own type is an ordinary call of its body.

This profile does not add Boolean/character/float/pointer `as` casts, `isize`,
`TryFrom`, wrapping methods, or general trait calls. The native
valid [negative consumer](/chialisp-oxide/tutorials/typed-sdk/#observe-a-typed-api-failure)
uses a Boolean-to-`u8` cast to demonstrate that ordinary Rust checking and the
additional subset check remain distinct.

## Bounded compilation

The frontend limits legacy helper inlining to 32 calls, active source
control-flow lowering to 64 blocks, and total visited blocks to 10,000. Expressions are limited to
8,192 nodes and depth 64, with 500,000 cumulative expression nodes of lowering
work. Types are limited to 4,096 nodes and depth 32; functions have at most
64 parameters and 2,048 MIR locals. Aggregate construction and cloning are
bounded before replication.

The IR independently validates the complete entry and every function body:
64 functions, 64 parameters per function, 20,000 combined expression nodes,
expression depth 256, 20,000 declared type nodes, type depth 32, and 500,000
validation-work units. Runtime lowering checks an additional 128 new frame
bindings beyond arguments and 500,000 work units, including local-type copies,
before cloning scopes. Optimized runtime lowering separately limits live operand
descriptors to 128 and direct expression descent to 192; forwarding values must
not bypass the compiler's resource limits. A later estimated four-million-unit/depth-96 expansion
check can reject an otherwise structurally valid table. These bounds constrain
compiler work; they do not establish affordable or terminating execution for
every input.

## Host-checked source, not a CLVM rustc target

Source expansion currently uses the pinned host compiler configuration. That
includes `cfg(target_*)`, `cfg(debug_assertions)`, pointer-size expressions, and
host standard-library availability. Avoid target-dependent source in
reproducible puzzles. Ordinary `std` or `no_std` crates are not automatically
compatible with the on-chain subset.

Compile-fail fixtures exercise unsupported features, Rust type/borrow failures,
and unsafe code. They are useful regression evidence; they are not an argument
that a general Rust-to-CLVM translation has been proved correct.

The [delegated-conditions lesson](/chialisp-oxide/tutorials/delegated-conditions/)
uses `Cons<(u64, &Tree, [u8; 32]), &Tree>`: a proper-list signature condition
followed by the original arbitrary conditions tail. The owned digest and
borrowed tree fields keep their ordinary Rust lifetimes. This does not grant
arbitrary generic structs, on-chain BLS operations or proof-model support.
