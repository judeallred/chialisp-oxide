//! Zero-capture closures called directly and through closure-taking methods.

/// A direct call, twice, of a closure whose body can reject.
#[chialisp_oxide::puzzle]
pub fn direct(x: u8, y: u8) -> (u8, u8) {
    let bump = |v: u8| {
        assert!(v < 100);
        v + 1
    };
    (bump(x), bump(y))
}

/// `map`, `and_then`, `unwrap_or_else`, `is_some_and` and `is_none_or`.
#[chialisp_oxide::puzzle]
pub fn methods(value: Option<u8>) -> (Option<u16>, Option<u8>, u8, bool, bool) {
    (
        value.map(|v| u16::from(v) * 3),
        value.and_then(|v| if v > 4 { Some(v - 4) } else { None }),
        value.unwrap_or_else(|| 9),
        value.is_some_and(|v| v % 2 == 0),
        value.is_none_or(|v| v > 10),
    )
}

/// The closure runs only when Rust would run it: `map` and `map_or` on None
/// never call the rejecting body, and `then` on false never calls it either.
#[chialisp_oxide::puzzle]
pub fn lazy(value: Option<u8>, flag: bool) -> (Option<u8>, Option<u8>, u8) {
    let checked = value.map(|v| {
        assert!(v != 0);
        v
    });
    let doubled = value.map_or(1, |v| {
        assert!(v != 0);
        v * 2
    });
    (checked, flag.then(|| 7), doubled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(direct(1, 2), (2, 3));
        assert!(std::panic::catch_unwind(|| direct(1, 100)).is_err());
        assert_eq!(methods(Some(6)), (Some(18), Some(2), 6, true, false));
        assert_eq!(methods(Some(3)), (Some(9), None, 3, false, false));
        assert_eq!(methods(Some(11)), (Some(33), Some(7), 11, false, true));
        assert_eq!(methods(None), (None, None, 9, false, true));
        assert_eq!(lazy(None, false), (None, None, 1));
        assert_eq!(lazy(Some(5), true), (Some(5), Some(7), 10));
        assert!(std::panic::catch_unwind(|| lazy(Some(0), true)).is_err());
        assert!(std::panic::catch_unwind(|| lazy(Some(128), false)).is_err());
    }
}
