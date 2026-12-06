//! Runtime positions into fixed arrays, each compared with native Rust.
const WEIGHTS: [u64; 4] = [3, 5, 7, 11];

/// A loop counter selects each element in turn.
#[chialisp_oxide::puzzle]
pub fn total(values: [u64; 4]) -> u64 {
    let mut sum = 0;
    let mut i = 0;
    while i < 4 {
        sum += values[i] * WEIGHTS[i];
        i += 1;
    }
    sum
}

/// `for` over an integer range drives the position.
#[chialisp_oxide::puzzle]
pub fn largest(values: [u8; 3]) -> u8 {
    let mut best = values[0];
    for i in 1..3 {
        best = best.max(values[i]);
    }
    best
}

/// A position computed from the solution: Rust's bounds check rejects.
#[chialisp_oxide::puzzle]
pub fn pick(values: [u16; 3], position: u8) -> u16 {
    values[position as usize]
}

/// Elements that are themselves tuples and byte arrays.
#[chialisp_oxide::puzzle]
pub fn record(rows: [(u8, [u8; 2]); 2], position: u8) -> (u8, [u8; 2]) {
    let row = rows[position as usize];
    (row.0, row.1)
}

/// A `usize` counter converts back to a fixed-width result.
#[chialisp_oxide::puzzle]
pub fn position(values: [u16; 4], wanted: u16) -> u8 {
    let mut i: usize = 0;
    while i < 4 {
        if values[i] == wanted {
            return i as u8;
        }
        i += 1;
    }
    4
}

/// Positions that were once refused: a reassigned local, a forwarded literal
/// and a position into a byte array.
#[chialisp_oxide::puzzle]
pub fn forwarded(values: [u64; 2], bytes: [u8; 2]) -> (u64, u64, u8) {
    let mut scratch = 0;
    scratch = 1;
    let fixed = 1;
    let index = 1;
    (values[scratch], values[fixed], bytes[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(total([1, 2, 3, 4]), 3 + 10 + 21 + 44);
        assert_eq!(largest([4, 9, 2]), 9);
        assert_eq!(largest([200, 9, 201]), 201);
        assert_eq!(pick([10, 20, 30], 0), 10);
        assert_eq!(pick([10, 20, 30], 2), 30);
        assert_eq!(position([5, 6, 7, 6], 6), 1);
        assert_eq!(position([5, 6, 7, 6], 9), 4);
        assert_eq!(forwarded([8, 9], [0x80, 0x07]), (9, 9, 7));
        assert_eq!(record([(1, [2, 3]), (4, [5, 6])], 1), (4, [5, 6]));
    }

    #[test]
    #[should_panic]
    fn native_position_past_the_end_panics() {
        pick([10, 20, 30], 3);
    }

    #[test]
    #[should_panic]
    fn native_overflow_panics() {
        total([u64::MAX, 0, 0, 0]);
    }
}
