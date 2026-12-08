//! Ordering and checked arithmetic on the SDK's nominal amounts and times.
use chialisp_oxide::{Amount, Timestamp};

const CAP: Amount = Amount::from_mojos(600);
const FEE: Amount = Amount::from_mojos(5);
const OPENS: Timestamp = Timestamp::from_unix_seconds(1_700_000_000);

#[chialisp_oxide::puzzle]
pub fn compare(a: Amount, b: Amount) -> (bool, bool, bool, bool, bool) {
    (a < b, a <= b, a > b, a >= b, a <= CAP)
}

#[chialisp_oxide::puzzle]
pub fn split(total: Amount, payout: Amount) -> (Amount, Amount) {
    assert!(payout <= CAP);
    let change = total - payout - FEE;
    (change, payout + FEE)
}

#[chialisp_oxide::puzzle]
pub fn open(now: Timestamp, close: Timestamp) -> bool {
    assert!(OPENS < close);
    now >= OPENS && now < close
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(mojos: u64) -> Amount {
        Amount::from_mojos(mojos)
    }

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(compare(amount(3), amount(5)), (true, true, false, false, true));
        assert_eq!(compare(amount(700), amount(700)), (false, true, false, true, false));
        assert_eq!(split(amount(1000), amount(600)), (amount(395), amount(605)));
        let time = Timestamp::from_unix_seconds;
        assert!(open(time(1_700_000_000), time(1_700_000_001)));
        assert!(!open(time(1_700_000_001), time(1_700_000_001)));
        assert!(amount(3).max(amount(5)) == amount(5));
    }

    #[test]
    #[should_panic]
    fn native_underflow_panics() {
        split(amount(600), amount(600));
    }

    #[test]
    #[should_panic]
    fn native_overflow_panics() {
        let _ = amount(u64::MAX) + amount(1);
    }
}
