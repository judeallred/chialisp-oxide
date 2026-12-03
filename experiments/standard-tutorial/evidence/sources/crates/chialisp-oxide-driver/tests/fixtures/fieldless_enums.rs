//! Fieldless local enums: a closed set of names carried as the variant index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Release,
    Refund,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Approval {
    Mutual,
    Arbiter,
}

/// A single-variant enum is still a checked parameter: only index 0 exists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Only {
    One,
}

const DEFAULT: Outcome = Outcome::Refund;

fn destination(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Release => 0x5e,
        Outcome::Refund | Outcome::Split => 0xb0,
    }
}

fn flip(outcome: &Outcome) -> Outcome {
    match outcome {
        Outcome::Release => Outcome::Refund,
        Outcome::Refund => Outcome::Release,
        Outcome::Split => Outcome::Split,
    }
}

/// Recursion over an enum-valued state.
fn steps_to_release(outcome: Outcome, budget: u8) -> u8 {
    match outcome {
        Outcome::Release => 0,
        _ => {
            assert!(budget > 0, "state never reached release");
            1 + steps_to_release(flip(&outcome), budget - 1)
        }
    }
}

#[chialisp_oxide::puzzle]
pub fn escrow(outcome: Outcome, approval: Approval, amount: u64) -> (u8, u8, u64) {
    let signers = match approval {
        Approval::Mutual => 2,
        Approval::Arbiter => 1,
    };
    (signers, destination(outcome), amount)
}

#[chialisp_oxide::puzzle]
pub fn roundtrip(outcome: Outcome, use_default: bool) -> (Outcome, Outcome, bool) {
    let chosen = if use_default { DEFAULT } else { outcome };
    (chosen, flip(&outcome), matches!(outcome, Outcome::Split))
}

/// The second enum is checked even when the body never reads it, and the
/// first parameter's check comes first.
#[chialisp_oxide::puzzle]
pub fn unused(_first: Approval, _second: Outcome, value: u8) -> u8 {
    value
}

#[chialisp_oxide::puzzle]
pub fn recursive(outcome: Outcome) -> u8 {
    steps_to_release(outcome, 1)
}

#[chialisp_oxide::puzzle]
pub fn single(only: Only, borrowed: &Approval) -> (Only, Approval) {
    (only, *borrowed)
}

/// Derived equality compares variant indices, also inside a recursive helper
/// (which uses the runtime function table).
fn count_matches(target: Outcome, current: Outcome, budget: u8) -> u8 {
    let hit = if current == target { 1 } else { 0 };
    if budget == 0 {
        hit
    } else {
        hit + count_matches(target, flip(&current), budget - 1)
    }
}

#[chialisp_oxide::puzzle]
pub fn equality(a: Outcome, b: Outcome) -> (bool, bool, u8) {
    (a == b, !(a == Outcome::Refund), count_matches(a, b, 2))
}

/// `!=` is the core default `!(a == b)` over the derived `eq`.
#[chialisp_oxide::puzzle]
pub fn inequality(a: Outcome, b: Outcome) -> (bool, bool) {
    (a != b, a != Outcome::Release)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(escrow(Outcome::Release, Approval::Mutual, 5), (2, 0x5e, 5));
        assert_eq!(escrow(Outcome::Split, Approval::Arbiter, 5), (1, 0xb0, 5));
        assert_eq!(
            roundtrip(Outcome::Release, false),
            (Outcome::Release, Outcome::Refund, false)
        );
        assert_eq!(
            roundtrip(Outcome::Split, true),
            (Outcome::Refund, Outcome::Split, true)
        );
        assert_eq!(unused(Approval::Arbiter, Outcome::Split, 9), 9);
        assert_eq!(recursive(Outcome::Release), 0);
        assert_eq!(recursive(Outcome::Refund), 1);
        assert!(std::panic::catch_unwind(|| recursive(Outcome::Split)).is_err());
        assert_eq!(single(Only::One, &Approval::Arbiter), (Only::One, Approval::Arbiter));
        assert_eq!(equality(Outcome::Refund, Outcome::Refund), (true, false, 2));
        assert_eq!(equality(Outcome::Release, Outcome::Refund), (false, true, 1));
        assert_eq!(equality(Outcome::Split, Outcome::Release), (false, true, 0));
        assert_eq!(inequality(Outcome::Refund, Outcome::Refund), (false, true));
        assert_eq!(inequality(Outcome::Release, Outcome::Split), (true, false));
    }
}
