//! Shared references to plain values, literal assertion messages and
//! `assert_eq!`/`assert_ne!`: ordinary Rust a newcomer writes first.
#[derive(Clone, Copy)]
pub struct Schedule {
    pub start: u64,
    pub period: u64,
    pub total: u64,
}
impl Schedule {
    pub fn elapsed(&self, now: u64) -> u64 {
        if now > self.start { now - self.start } else { 0 }
    }
    pub fn vested(&self, now: u64) -> u64 {
        let steps = self.elapsed(now) / self.period;
        if steps * 100 < self.total { steps * 100 } else { self.total }
    }
}
const PLAN: Schedule = Schedule { start: 100, period: 10, total: 1000 };

fn double(value: &u64) -> u64 {
    *value * 2
}
fn pick(pair: &(u64, u64), first: bool) -> u64 {
    if first { pair.0 } else { pair.1 }
}
fn through(value: &&u64) -> u64 {
    **value + 1
}

#[chialisp_oxide::puzzle]
pub fn methods(now: u64, start: u64) -> (u64, u64) {
    let local = Schedule { start, period: 10, total: 500 };
    (PLAN.vested(now), local.vested(now))
}

#[chialisp_oxide::puzzle]
pub fn parameters(a: u64, b: u64) -> (u64, u64, u64) {
    let pair = (a, b);
    let reference = &a;
    (double(&b), pick(&pair, a > b), through(&reference))
}

/// A shared borrow is the referent's value when the borrow was created; the
/// later reassignment of `value` is a different value.
#[chialisp_oxide::puzzle]
pub fn snapshot(a: u64, b: u64) -> (u64, u64) {
    let mut value = a;
    let before = {
        let reference = &value;
        *reference
    };
    value = value + b;
    (before, value)
}

/// The referent is evaluated once, where the borrow is taken, and a failing
/// referent rejects even when the reference is never read.
#[chialisp_oxide::puzzle]
pub fn strict(a: u8, b: u8) -> u8 {
    let sum = a + b;
    let _unused = &sum;
    a
}

#[chialisp_oxide::puzzle]
pub fn messages(amount: u64, flag: bool) -> u64 {
    assert!(amount < 10, "amount must stay below ten");
    if flag {
        panic!("flag is not allowed");
    }
    amount + 1
}

#[chialisp_oxide::puzzle]
pub fn equal(a: u64, b: u64, c: [u8; 2]) -> u64 {
    assert_eq!(a, b);
    assert_ne!(a, 7, "seven is excluded");
    assert_eq!(c, [1, 2], "exact bytes are required");
    a
}

/// An exported reference parameter has the ABI of its value.
#[chialisp_oxide::puzzle]
pub fn borrowed(amount: &u64, pair: &(u8, bool)) -> u64 {
    if pair.1 { *amount + pair.0 as u64 } else { *amount }
}

/// An ordinary `&self` method that happens to be named `call`, used inside a
/// closure coerced to a function pointer. It must run its real body; a name
/// never selects closure dispatch.
pub struct Closure {
    value: u64,
}
impl Closure {
    fn call(&self, n: u64) -> u64 {
        self.value + n
    }
}
#[chialisp_oxide::puzzle]
pub fn same_name_call(x: u64) -> u64 {
    let f: fn(u64) -> u64 = |n| {
        let c = Closure { value: 2 };
        c.call(n)
    };
    f(x)
}

/// Reference-typed constants and a reference result are their values.
const SEVEN: &u64 = &7;
const PAIR: &(u64, u64) = &(1, 2);
const NESTED: &&u64 = &&9;
#[chialisp_oxide::puzzle]
pub fn constants(a: u64) -> (u64, u64, u64) {
    (*SEVEN + a, PAIR.1, **NESTED)
}
#[chialisp_oxide::puzzle]
pub fn reference_result() -> &'static (u64, u64) {
    PAIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(methods(130, 5), (300, 500));
        assert_eq!(parameters(5, 7), (14, 7, 6));
        assert_eq!(parameters(9, 7), (14, 9, 10));
        assert_eq!(snapshot(3, 4), (3, 7));
        assert_eq!(strict(1, 2), 1);
        assert_eq!(messages(3, false), 4);
        assert_eq!(equal(5, 5, [1, 2]), 5);
        assert_eq!(same_name_call(5), 7);
        assert_eq!(constants(3), (10, 2, 9));
        assert_eq!(*reference_result(), (1, 2));
        assert_eq!(borrowed(&40, &(2, true)), 42);
        assert_eq!(borrowed(&40, &(2, false)), 40);
        for bad in [
            || { strict(200, 100); },
            || { messages(10, false); },
            || { messages(3, true); },
            || { equal(5, 6, [1, 2]); },
            || { equal(7, 7, [1, 2]); },
            || { equal(5, 5, [1, 3]); },
        ] {
            assert!(std::panic::catch_unwind(bad).is_err());
        }
    }
}
