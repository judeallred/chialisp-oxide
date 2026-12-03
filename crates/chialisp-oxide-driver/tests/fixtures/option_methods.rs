//! `is_some`, `is_none`, `unwrap_or` and `unwrap` on optional values.
fn find(flag: bool, value: u64) -> Option<u64> {
    if flag { Some(value) } else { None }
}

#[chialisp_oxide::puzzle]
pub fn inputs(a: Option<u64>, b: Option<u64>) -> (bool, bool, u64, u64) {
    (a.is_some(), b.is_none(), a.unwrap_or(7), b.unwrap())
}

/// Methods on a helper's result, a local, and a tuple payload.
#[chialisp_oxide::puzzle]
pub fn locals(flag: bool, value: u64, pair: Option<(u8, bool)>) -> (bool, u64, u8, bool) {
    let found = find(flag, value);
    let fallback = find(!flag, value).unwrap_or(1);
    (found.is_some(), fallback, pair.unwrap_or((9, false)).0, pair.is_none())
}

/// The fallback is an ordinary argument: it is evaluated even when unused, so
/// an overflowing fallback rejects for `Some` as well.
#[chialisp_oxide::puzzle]
pub fn strict(a: Option<u8>, x: u8, y: u8) -> u8 {
    a.unwrap_or(x + y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(inputs(Some(5), Some(9)), (true, false, 5, 9));
        assert_eq!(inputs(None, Some(9)), (false, false, 7, 9));
        assert!(std::panic::catch_unwind(|| inputs(Some(5), None)).is_err());
        assert_eq!(locals(true, 4, Some((3, true))), (true, 1, 3, false));
        assert_eq!(locals(false, 4, None), (false, 4, 9, true));
        assert_eq!(strict(Some(2), 1, 2), 2);
        assert_eq!(strict(None, 1, 2), 3);
        assert!(std::panic::catch_unwind(|| strict(Some(2), 200, 100)).is_err());
    }
}
