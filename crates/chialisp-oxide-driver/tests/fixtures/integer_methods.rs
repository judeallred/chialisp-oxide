//! Total integer helpers from core, each compared with native Rust.
#[chialisp_oxide::puzzle]
pub fn unsigned(a: u64, b: u64) -> (u64, u64, u64, u64, u64, u64) {
    (
        a.min(b),
        a.max(b),
        a.saturating_sub(b),
        a.saturating_add(b),
        a.abs_diff(b),
        core::cmp::max(a, 7),
    )
}

#[chialisp_oxide::puzzle]
pub fn signed(a: i8, b: i8) -> (i8, i8, i8) {
    (a.min(b), a.max(b), core::cmp::min(a, b))
}

#[chialisp_oxide::puzzle]
pub fn narrow(a: u8, b: u8) -> (u8, u8, u8) {
    (a.saturating_add(b), a.saturating_sub(b), a.abs_diff(b))
}

/// Operands are evaluated once and strictly: an overflowing operand rejects
/// even though the helper itself never overflows.
#[chialisp_oxide::puzzle]
pub fn strict(a: u8, b: u8) -> u8 {
    (a + b).min(200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(unsigned(3, 10), (3, 10, 0, 13, 7, 7));
        assert_eq!(
            unsigned(u64::MAX, 10),
            (10, u64::MAX, u64::MAX - 10, u64::MAX, u64::MAX - 10, u64::MAX)
        );
        assert_eq!(unsigned(10, 10), (10, 10, 0, 20, 0, 10));
        assert_eq!(signed(-5, 4), (-5, 4, -5));
        assert_eq!(signed(i8::MIN, i8::MAX), (i8::MIN, i8::MAX, i8::MIN));
        assert_eq!(narrow(250, 10), (255, 240, 240));
        assert_eq!(narrow(10, 250), (255, 0, 240));
        assert_eq!(narrow(255, 255), (255, 0, 0));
        assert_eq!(strict(100, 50), 150);
        assert_eq!(strict(150, 100), 200);
        assert!(std::panic::catch_unwind(|| strict(200, 100)).is_err());
    }
}
