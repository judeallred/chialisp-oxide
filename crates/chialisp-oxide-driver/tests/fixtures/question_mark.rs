//! The `?` operator on `Option` inside functions returning `Option`.
fn add(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    let x = a?;
    let y = b?;
    Some(x + y)
}

fn doubled(pair: Option<(u8, bool)>) -> Option<u64> {
    let (value, keep) = pair?;
    if keep { Some(value as u64 * 2) } else { None }
}

fn total(values: [u8; 3], limit: u8) -> Option<u16> {
    let mut sum: u16 = 0;
    for value in values {
        sum += below(value, limit)? as u16;
    }
    Some(sum)
}

fn below(value: u8, limit: u8) -> Option<u8> {
    if value < limit { Some(value) } else { None }
}

/// `?` in a helper; the second operand is read only when the first is Some.
#[chialisp_oxide::puzzle]
pub fn sum(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    add(a, b)
}

/// A tuple payload, and a helper's `None` consumed by the caller.
#[chialisp_oxide::puzzle]
pub fn pair(p: Option<(u8, bool)>, fallback: u64) -> u64 {
    doubled(p).unwrap_or(fallback)
}

/// `?` directly in the export; arithmetic after it stays checked.
#[chialisp_oxide::puzzle]
pub fn direct(a: Option<u8>, b: u8) -> Option<u8> {
    let x = a?;
    Some(x + b)
}

/// `?` inside a loop leaves the whole function early.
#[chialisp_oxide::puzzle]
pub fn loop_exit(values: [u8; 3], limit: u8) -> Option<u16> {
    total(values, limit)
}

/// `bool::then_some`; its argument is evaluated even when the flag is false.
#[chialisp_oxide::puzzle]
pub fn then_some(flag: bool, a: u8, b: u8) -> Option<u8> {
    flag.then_some(a + b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(sum(Some(2), Some(3)), Some(5));
        assert_eq!(sum(None, Some(3)), None);
        assert_eq!(sum(Some(2), None), None);
        assert!(std::panic::catch_unwind(|| sum(Some(200), Some(100))).is_err());
        assert_eq!(pair(Some((4, true)), 9), 8);
        assert_eq!(pair(Some((4, false)), 9), 9);
        assert_eq!(pair(None, 9), 9);
        assert_eq!(direct(Some(5), 1), Some(6));
        assert_eq!(direct(None, 250), None);
        assert!(std::panic::catch_unwind(|| direct(Some(250), 10)).is_err());
        assert_eq!(loop_exit([1, 2, 3], 5), Some(6));
        assert_eq!(loop_exit([1, 7, 3], 5), None);
        assert_eq!(then_some(true, 1, 2), Some(3));
        assert_eq!(then_some(false, 1, 2), None);
        assert!(std::panic::catch_unwind(|| then_some(false, 200, 100)).is_err());
    }
}
