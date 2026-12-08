//! Lossless `From`/`Into` from `bool` and between primitive integers, and
//! `Option::expect`, and byte-string literals in a body, each compared with
//! native Rust.

#[chialisp_oxide::puzzle]
pub fn flags(a: bool, b: bool) -> (u8, u64, i16, u64) {
    let count = u8::from(a) + u8::from(b);
    (count, u64::from(a), b.into(), u64::from(a && b) * 10)
}

#[chialisp_oxide::puzzle]
pub fn widen(small: u8, signed: i8, wide: u32) -> (u64, i64, u128, i128, u16) {
    let from_small = u64::from(small);
    let from_signed: i64 = signed.into();
    let widest = u128::from(wide) * u128::from(u64::MAX);
    (from_small, from_signed, widest, i128::from(small), small.into())
}

/// A conversion feeding checked arithmetic and an array position.
#[chialisp_oxide::puzzle]
pub fn weighted(values: [u8; 3], position: u8) -> u16 {
    let index = usize::from(position);
    u16::from(values[index]) * 300
}

fn lookup(key: u8) -> Option<u16> {
    if key < 3 { Some(u16::from(key) + 100) } else { None }
}

#[chialisp_oxide::puzzle]
pub fn expected(key: u8) -> u16 {
    lookup(key).expect("key is below three")
}

/// Byte-string literals written inside the function body.
#[chialisp_oxide::puzzle]
pub fn tagged(choice: u8) -> ([u8; 4], u8) {
    let tag = *b"cafe";
    let other = b"\x00\x01\xff\x80";
    if choice == 0 {
        (tag, tag[1])
    } else {
        (*other, other[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(flags(true, true), (2, 1, 1, 10));
        assert_eq!(flags(true, false), (1, 1, 0, 0));
        assert_eq!(flags(false, false), (0, 0, 0, 0));
        assert_eq!(
            widen(255, -128, u32::MAX),
            (255, -128, 79228162495817593515539431425, 255, 255)
        );
        assert_eq!(weighted([1, 2, 200], 2), 60000);
        assert_eq!(expected(2), 102);
        assert_eq!(tagged(0), (*b"cafe", b'a'));
        assert_eq!(tagged(1), ([0, 1, 255, 128], 128));
    }

    #[test]
    #[should_panic(expected = "key is below three")]
    fn native_expect_panics_on_none() {
        expected(3);
    }

    #[test]
    #[should_panic]
    fn native_weighted_overflow_panics() {
        weighted([1, 2, 255], 2);
    }
}
