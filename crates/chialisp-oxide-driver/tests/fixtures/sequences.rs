//! `for` over fixed arrays and inclusive ranges, each compared with native Rust.
const PRIMES: [u64; 4] = [2, 3, 5, 7];

/// Each element of an argument array.
#[chialisp_oxide::puzzle]
pub fn sum(values: [u64; 3]) -> u64 {
    let mut total = 0;
    for value in values {
        total += value;
    }
    total
}

/// A byte array yields its bytes; a constant array is iterated inside.
#[chialisp_oxide::puzzle]
pub fn bytes(data: [u8; 4]) -> u64 {
    let mut total = 0;
    for byte in data {
        for prime in PRIMES {
            total += byte as u64 * prime;
        }
    }
    total
}

/// Tuple elements, an early exit, and the array used again afterwards.
#[chialisp_oxide::puzzle]
pub fn find(rows: [(u8, u16); 3], wanted: u8) -> (u16, u8) {
    let mut found = 0;
    for (key, value) in rows {
        if key == wanted {
            found = value;
            break;
        }
    }
    let mut keys = 0;
    for row in rows {
        keys += row.0;
    }
    (found, keys)
}

/// Inclusive ranges, including the top of the type and an empty range.
#[chialisp_oxide::puzzle]
pub fn inclusive(low: u8, high: u8) -> (u64, u8) {
    let mut total = 0;
    let mut count = 0;
    for i in low..=high {
        total += i as u64;
        count += 1;
    }
    (total, count)
}

/// A signed inclusive range ending at the type's maximum.
#[chialisp_oxide::puzzle]
pub fn signed(low: i8) -> i64 {
    let mut total = 0;
    for i in low..=i8::MAX {
        total += i as i64;
    }
    total
}

/// Calling `next` by hand walks the same state; a finished iterator stays
/// finished.
#[chialisp_oxide::puzzle]
pub fn manual(values: [u8; 3]) -> (u8, u8, u8, bool) {
    let mut items = values.into_iter();
    let first = items.next().unwrap();
    let second = items.next().unwrap_or(0);
    let third = items.next().unwrap_or(0);
    let done = items.next().is_none() && items.next().is_none();
    (first, second, third, !done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(sum([1, 2, 3]), 6);
        assert_eq!(bytes([1, 2, 3, 4]), 170);
        assert_eq!(find([(1, 10), (2, 20), (3, 30)], 2), (20, 6));
        assert_eq!(find([(1, 10), (2, 20), (3, 30)], 9), (0, 6));
        assert_eq!(manual([7, 8, 9]), (7, 8, 9, false));
        assert_eq!(inclusive(3, 5), (12, 3));
        assert_eq!(inclusive(5, 5), (5, 1));
        assert_eq!(inclusive(6, 5), (0, 0));
        assert_eq!(inclusive(254, 255), (509, 2));
        assert_eq!(signed(126), 253);
        assert_eq!(signed(-128), -128);
    }

    #[test]
    #[should_panic]
    fn native_counter_overflow_panics() {
        inclusive(0, 255);
    }

    #[test]
    #[should_panic]
    fn native_sum_overflow_panics() {
        sum([u64::MAX, 1, 0]);
    }
}
