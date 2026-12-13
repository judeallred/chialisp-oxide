//! Plain-language advice appended to a subset rejection.
//!
//! The lowering diagnostics name the compiler construct that was refused. A
//! newcomer needs to know which Rust they wrote and what to write instead.
//! Advice is selected from the diagnostic text only at the final report; it
//! never changes what is accepted and no lowering decision reads it.

/// (text the diagnostic contains, advice). The first match wins, so more
/// specific entries come first.
const ADVICE: &[(&str, &str)] = &[
    (
        "IntoIterator::into_iter",
        "`for` works over integer ranges (`for i in 0..n`, `for i in 0..=n`) and over a fixed \
         array by value (`for x in array`). Other iterators are not supported yet: loop over \
         positions (`for i in 0..3 { .. array[i] .. }`) or write a recursive helper function.",
    ),
    (
        "::iter::",
        "`for` works over `start..end`, `start..=end` and a fixed array by value. `rev`, \
         `step_by`, `map`, `sum` and other iterator methods are not supported; use `while` or \
         an explicit loop body.",
    ),
    (
        "<impl [T]>::",
        "slice and array methods such as `.iter()` and `.len()` are not supported yet. Write \
         `for x in array` (by value, without `&` or `.iter()`), or take a fixed array apart \
         with `let [a, b, c] = array;`.",
    ),
    (
        "loop state of type",
        "a variable that lives across loop iterations must have a supported type. `for` works \
         over integer ranges and fixed arrays; for anything else use `while` with your own \
         counter.",
    ),
    (
        "range iterator receiver",
        "a range can only be used directly in `for i in start..end`. Do not store it in a \
         variable or call `next` on it yourself.",
    ),
    (
        "loops are unsupported",
        "this loop appears where only straight-line code can be compiled (for example inside a \
         compile-time constant). Move it into an ordinary function.",
    ),
    (
        "core::fmt::rt::",
        "formatted messages (`\"{value}\"`) in `assert!`, `panic!` and `assert_eq!` are not \
         supported. Use a message without placeholders, or none.",
    ),
    (
        "fmt::Arguments",
        "this assertion or panic message cannot be compiled. Use a plain string literal without \
         placeholders, or no message.",
    ),
    (
        "panicking::assert_failed",
        "`assert_eq!` and `assert_ne!` are not supported yet. Write `assert!(a == b)` or \
         `assert!(a != b)`.",
    ),
    (
        "borrowed trees require exactly",
        "only enums whose variants carry no data are supported (plus the SDK's `Tree` shapes \
         and `Option<T>`), and only with an ordinary declaration: no generics, `#[repr]`, \
         explicit discriminants or macro. Represent a choice that carries data with separate \
         values, a `bool` or `Option<T>`.",
    ),
    (
        "#[repr(transparent)] structs with exactly one field",
        "this type cannot cross into CLVM. `Vec`, `String`, other library types, generic \
         structs and one-field tuple structs without `#[repr(transparent)]` are not supported; \
         use fixed arrays, tuples, or your own nongeneric struct.",
    ),
    (
        "pass the enum as its own parameter",
        "an enum from the solution is range-checked only as a top-level parameter. Give it its \
         own parameter instead of placing it inside a tuple, array, struct or `Option`.",
    ),
    (
        "named struct fields require drop-free fixed values",
        "a struct field may be an integer, `bool`, byte array, tuple, fixed array, newtype, \
         another struct or an `Option` of those. Enums, references and containers are not \
         supported as fields yet; pass such values as separate arguments.",
    ),
    (
        "usize is target-dependent",
        "`usize` works as a local (a loop counter, or `n as usize` to index an array) but not \
         in a puzzle's parameters or result, and `isize` is not supported. Use a fixed-width \
         integer such as `u8` or `u64` there.",
    ),
    (
        "do not yet support Option methods",
        "supported `Option` methods are `is_some`, `is_none`, `unwrap_or`, `unwrap`, `expect` \
         with a literal message and `?` inside a function that returns `Option`, plus `map`, \
         `map_or`, `and_then`, `unwrap_or_else`, `is_some_and` and `is_none_or` with a closure that uses \
         only its own parameters. For the rest use `match`, `if let` or `let ... else`.",
    ),
    (
        "array indices are unsupported",
        "a literal array position must be inside the array. A position that is only known when \
         the puzzle runs works through a `usize` local (`array[i]`, `array[n as usize]`). To \
         visit every element, write `let [a, b, c] = array;` or loop with `for i in 0..N`.",
    ),
    (
        "indexing supports by-value reads only",
        "an array element cannot be assigned, borrowed or matched in place. Copy it out first \
         (`let item = array[0];`), and build a new array instead of changing one element.",
    ),
    (
        "ops::Try::branch",
        "the `?` operator works only on `Option` inside a function that returns `Option`. \
         `Result` is not supported yet; use `match` or `let ... else`.",
    ),
    (
        "<impl bool>::then`",
        "`flag.then(|| value)` works only with a closure that uses no surrounding variables. \
         Write `flag.then_some(value)` or `if flag { Some(value) } else { None }`.",
    ),
    (
        "cmp::Ord::",
        "`min` and `max` work on fixed-width integers; `clamp`, `cmp` and comparisons of other \
         types through `Ord` do not. Write `if a < b { a } else { b }`.",
    ),
    (
        "to_be_bytes` is unsupported",
        "there is no conversion from a runtime integer to bytes yet. If the bytes are hashed or \
         signed, take them as a `[u8; N]` argument and decode the number from them instead.",
    ),
    (
        "to_le_bytes` is unsupported",
        "there is no conversion from a runtime integer to bytes yet. If the bytes are hashed or \
         signed, take them as a `[u8; N]` argument and decode the number from them instead.",
    ),
    (
        "external call `core::num::",
        "only `min`, `max`, and unsigned `saturating_sub`, `saturating_add` and `abs_diff` are \
         supported integer methods. `+`, `-`, `*`, `/` and `%` already reject the spend on \
         overflow, so `checked_*` is unnecessary; write other logic with `if`.",
    ),
    (
        "only ordinary explicit move closures",
        "a closure passed to `Option::map`, `bool::then` and similar methods may use only its \
         own parameters; one that reads a local variable is not supported yet. Use `match` or `if` \
         instead.",
    ),
    (
        "captured closure compiler slots",
        "a closure passed to `Option::map`, `bool::then` and similar methods may use only its \
         own parameters; one that reads a local variable is not supported yet. Use `match` or `if` \
         instead.",
    ),
    (
        "byte equality supports only",
        "`==` and `!=` work on integers, `bool`, byte arrays and local types that implement \
         `PartialEq`. Other comparisons through references or library types do not.",
    ),
    (
        "constructing byte arrays requires constant byte elements",
        "a byte array cannot be built from runtime values yet. Take the bytes as a `[u8; N]` \
         argument, or use a constant array.",
    ),
    (
        "(IntToInt)",
        "only integer-to-integer `as` casts are supported. Convert a `bool` with \
         `u8::from(flag)` or `if flag { 1 } else { 0 }`.",
    ),
    (
        "unsupported Rust type `&",
        "a shared reference is supported only to a supported value type. Check the type behind \
         the `&`: a one-field tuple struct needs `#[repr(transparent)]`, a struct needs named \
         fields, and `&mut`, `&str`, `Vec`, `Option` behind a reference and interior \
         mutability are not supported.",
    ),
    (
        "generic call",
        "generic functions, default trait methods and standard-library trait methods are not \
         supported yet. A trait method works when it is implemented directly for a concrete \
         type in this crate; otherwise write a concrete function or inherent method.",
    ),
    (
        "is unsupported; use local pure helpers",
        "functions from the standard library and other crates cannot be compiled to CLVM, apart \
         from the `chialisp_oxide` SDK. Write the logic as a function in this crate.",
    ),
    (
        "expression expansion limit exceeded",
        "this expression is too large to inline. Move part of it into a helper function or \
         split it across several `let` bindings.",
    ),
];

/// Advice for one rejection, if the diagnostic is a known newcomer cliff.
pub fn advice(diagnostic: &str) -> Option<&'static str> {
    ADVICE
        .iter()
        .find(|(needle, _)| diagnostic.contains(needle))
        .map(|(_, advice)| *advice)
}

/// Standard-library macro locations seen while lowering, with the author's
/// call site for each. Display only; bounded so a large crate cannot grow it.
static CALL_SITES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub fn remember_call_site(library_location: &str, author_location: &str) {
    if let Ok(mut sites) = CALL_SITES.lock()
        && sites.len() < 4_096
        && !sites.iter().any(|(library, _)| library == library_location)
    {
        sites.push((library_location.to_owned(), author_location.to_owned()));
    }
}

/// Show the author's line first when the diagnostic starts inside a macro
/// defined by the standard library.
fn at_call_site(diagnostic: &str) -> String {
    let Ok(sites) = CALL_SITES.lock() else {
        return diagnostic.to_owned();
    };
    for (library, author) in sites.iter() {
        if let Some(message) = diagnostic.strip_prefix(library.as_str()) {
            return format!("{author}{message} (in a macro expanded from {library})");
        }
    }
    diagnostic.to_owned()
}

/// The complete report line for a rejection.
pub fn report(diagnostic: &str) -> String {
    let diagnostic = &at_call_site(diagnostic);
    let reference = "https://judeallred.github.io/chialisp-oxide/reference/supported-rust/";
    match advice(diagnostic) {
        Some(advice) => format!(
            "error: chialisp-oxide: {diagnostic}\n  = help: {advice}\n  = note: the supported \
             Rust subset is listed at {reference}"
        ),
        None => format!("error: chialisp-oxide: {diagnostic}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_trial_diagnostics_get_specific_advice() {
        for (diagnostic, expected) in [
            (
                "generic call `std::iter::IntoIterator::into_iter` is unsupported",
                "integer ranges",
            ),
            (
                "generic call `core::slice::<impl [T]>::iter` is unsupported",
                "slice and array methods",
            ),
            (
                "generic call `core::bool::<impl bool>::then` is unsupported",
                "then_some(value)",
            ),
            (
                "loops are unsupported; the puzzle control flow must be acyclic",
                "ordinary function",
            ),
            (
                "external call `std::fmt::Arguments::<'a>::from_str` is unsupported; use local pure helpers",
                "plain string literal",
            ),
            (
                "generic call `core::fmt::rt::Argument::<'_>::new_display` is unsupported",
                "placeholders",
            ),
            (
                "generic call `core::panicking::assert_failed` is unsupported",
                "assert!(a == b)",
            ),
            (
                "borrowed trees require exactly Atom(&[u8]) and Pair(&Self, &Self); owned",
                "carry no data",
            ),
            (
                "only local or chialisp_oxide #[repr(transparent)] structs with exactly one field are supported",
                "`Vec`",
            ),
            ("usize is target-dependent and unsupported", "fixed-width"),
            (
                "optional lists do not yet support Option methods; use output",
                "`match`",
            ),
            (
                "dynamic or out-of-bounds array indices are unsupported",
                "let [a, b, c] = array;",
            ),
            (
                "generic call `std::ops::Try::branch` is unsupported",
                "`?` operator",
            ),
            (
                "generic call `std::cmp::Ord::min` is unsupported",
                "if a < b",
            ),
            (
                "external call `core::num::<impl u64>::to_be_bytes` is unsupported; use local pure helpers",
                "[u8; N]",
            ),
            (
                "external call `core::num::<impl u64>::saturating_sub` is unsupported; use local pure helpers",
                "with `if`",
            ),
            (
                "unsupported MIR value: move _7 as u8 (IntToInt)",
                "if flag { 1 } else { 0 }",
            ),
            (
                "unsupported Rust type `&vesting::Schedule`; use bool",
                "behind",
            ),
            (
                "generic call `probe::Fee::fee` is unsupported",
                "inherent method",
            ),
        ] {
            let advice = advice(diagnostic).unwrap_or_else(|| panic!("no advice: {diagnostic}"));
            assert!(advice.contains(expected), "{diagnostic}: {advice}");
            assert!(
                report(diagnostic).starts_with(&format!("error: chialisp-oxide: {diagnostic}\n"))
            );
        }
        assert!(advice("MIR reads an uninitialized local").is_none());
        assert_eq!(
            report("something else"),
            "error: chialisp-oxide: something else"
        );
    }
}
