//! Statically dispatched trait methods on local and SDK types: derived
//! equality, a local trait, and operator overloading.
use chialisp_oxide::{Amount, PuzzleHash};
use core::ops::Mul;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(transparent)]
pub struct Seconds(pub u64);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bid {
    pub amount: u64,
    pub bidder: [u8; 2],
}

#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Percent(pub u64);

pub trait Rule {
    fn beats(self, current: u64, offered: u64) -> bool;
}
impl Rule for Percent {
    fn beats(self, current: u64, offered: u64) -> bool {
        offered * 100 >= current * (100 + self.0)
    }
}
impl Mul<Percent> for Seconds {
    type Output = Seconds;
    fn mul(self, rhs: Percent) -> Seconds {
        Seconds(self.0 * rhs.0 / 100)
    }
}

/// A hand-written `eq` with deliberately unusual behaviour: it must run as
/// written, never as a structural or byte comparison.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Parity(pub u64);
impl PartialEq for Parity {
    fn eq(&self, other: &Self) -> bool {
        self.0 % 2 == other.0 % 2
    }
}

const NO_WAIT: Seconds = Seconds(0);
const HOME: PuzzleHash = PuzzleHash([0x42; 32]);

#[chialisp_oxide::puzzle]
pub fn derived(wait: u64, current: u64, offered: u64, bidder: [u8; 2]) -> (bool, bool) {
    let first = Bid { amount: current, bidder };
    let second = Bid { amount: offered, bidder };
    (Seconds(wait) == NO_WAIT, first == second)
}

#[chialisp_oxide::puzzle]
pub fn sdk(hash: PuzzleHash, amount: Amount) -> (bool, bool) {
    (hash == HOME, amount == Amount::from_mojos(7))
}

#[chialisp_oxide::puzzle]
pub fn methods(wait: u64, current: u64, offered: u64) -> (bool, u64) {
    (Percent(10).beats(current, offered), (Seconds(wait) * Percent(50)).0)
}

/// Strictness is the callee's: an overflowing implementation rejects.
#[chialisp_oxide::puzzle]
pub fn custom(a: u64, b: u64, scale: u64) -> (bool, u64) {
    (Parity(a) == Parity(b), (Seconds(a) * Percent(scale)).0)
}

/// A type whose `ne` is overridden to a constant: it must not be replaced by
/// the negation of `eq`.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Stubborn(pub u64);
impl PartialEq for Stubborn {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
    #[allow(clippy::partialeq_ne_impl)]
    fn ne(&self, _: &Self) -> bool {
        false
    }
}

#[chialisp_oxide::puzzle]
pub fn inequality(a: u64, b: u64) -> (bool, bool) {
    (Seconds(a) != Seconds(b), Stubborn(a) != Stubborn(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(derived(0, 100, 100, [1, 2]), (true, true));
        assert_eq!(derived(40, 100, 110, [1, 2]), (false, false));
        assert_eq!(sdk(HOME, Amount::from_mojos(7)), (true, true));
        assert_eq!(sdk(PuzzleHash([0x41; 32]), Amount::from_mojos(8)), (false, false));
        assert_eq!(methods(40, 100, 110), (true, 20));
        assert_eq!(methods(0, 100, 109), (false, 0));
        assert_eq!(custom(3, 5, 10), (true, 0));
        assert_eq!(custom(3, 4, 100), (false, 3));
        assert!(std::panic::catch_unwind(|| custom(u64::MAX, 1, 2)).is_err());
        assert_eq!(inequality(3, 4), (true, false));
        assert_eq!(inequality(4, 4), (false, false));
    }
}
