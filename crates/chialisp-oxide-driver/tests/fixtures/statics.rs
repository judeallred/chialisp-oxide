//! Reads of immutable `static` items.
use chialisp_oxide::{Amount, PuzzleHash};

static LIMIT: u64 = 7;
static KEY: [u8; 4] = *b"abcd";
static PAIR: (u8, bool) = (3, true);
static OWNER: PuzzleHash = PuzzleHash([0x11; 32]);
static CAP: Amount = Amount::from_mojos(1_000);

struct Policy {
    floor: u8,
    ceiling: u8,
}
static POLICY: Policy = Policy {
    floor: 2,
    ceiling: 9,
};

#[chialisp_oxide::puzzle]
pub fn scalars(x: u64, key: [u8; 4]) -> (bool, bool, u8, bool) {
    (x < LIMIT, key == KEY, PAIR.0, PAIR.1)
}

#[chialisp_oxide::puzzle]
pub fn domain(destination: PuzzleHash, amount: Amount) -> bool {
    destination == OWNER && amount <= CAP
}

fn within(value: u8, policy: &Policy) -> bool {
    value >= policy.floor && value <= policy.ceiling
}

#[chialisp_oxide::puzzle]
pub fn record(value: u8) -> bool {
    within(value, &POLICY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(scalars(6, *b"abcd"), (true, true, 3, true));
        assert_eq!(scalars(7, *b"abce"), (false, false, 3, true));
        assert!(domain(PuzzleHash([0x11; 32]), Amount::from_mojos(1_000)));
        assert!(!domain(PuzzleHash([0x11; 32]), Amount::from_mojos(1_001)));
        assert!(!domain(PuzzleHash([0x12; 32]), Amount::from_mojos(1)));
        assert!(record(2) && record(9) && !record(1) && !record(10));
    }
}
