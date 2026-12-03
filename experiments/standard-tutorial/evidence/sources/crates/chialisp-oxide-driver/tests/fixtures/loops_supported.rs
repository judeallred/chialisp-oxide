//! `while` and `loop` compile to recursive runtime functions over the live
//! locals. Every case here is ordinary Rust with the same native behaviour.
#[derive(Clone, Copy)]
pub struct Account {
    pub balance: u64,
    pub fee: u64,
}

fn charge(account: &Account, rounds: u8) -> u64 {
    let mut balance = account.balance;
    let mut round = 0u8;
    while round < rounds {
        // Checked subtraction: running out of balance rejects.
        balance -= account.fee;
        round += 1;
    }
    balance
}

#[chialisp_oxide::puzzle]
pub fn sum_to(n: u64) -> u64 {
    let mut total = 0;
    let mut i = 0;
    while i < n {
        i += 1;
        total += i;
    }
    total
}

/// `loop` with `break`, an assertion with a message inside the body, and a
/// tuple result built after the loop.
#[chialisp_oxide::puzzle]
pub fn collatz(start: u64, limit: u8) -> (u64, u8) {
    let mut value = start;
    let mut steps = 0u8;
    loop {
        if value == 1 {
            break;
        }
        assert!(steps < limit, "too many steps");
        value = if value % 2 == 0 { value / 2 } else { 3 * value + 1 };
        steps += 1;
    }
    (value, steps)
}

#[chialisp_oxide::puzzle]
pub fn nested(rows: u8, columns: u8) -> u64 {
    let mut total = 0u64;
    let mut r = 0u8;
    while r < rows {
        let mut c = 0u8;
        while c < columns {
            total += (r as u64) * 10 + c as u64;
            c += 1;
        }
        r += 1;
    }
    total + 1000
}

/// `continue`, an early `return` from inside the loop, and state that is only
/// read after the loop.
#[chialisp_oxide::puzzle]
pub fn first_multiple(of: u8, above: u8, bonus: u64) -> u64 {
    let mut candidate = above;
    while candidate < 250 {
        candidate += 1;
        if candidate % 2 == 1 {
            continue;
        }
        if candidate % of == 0 {
            return candidate as u64 + bonus;
        }
    }
    bonus
}

/// A loop inside a helper that takes a reference, called twice, with a record
/// crossing the iterations by value.
#[chialisp_oxide::puzzle]
pub fn helper(balance: u64, fee: u64, rounds: u8) -> (u64, u64) {
    let account = Account { balance, fee };
    (charge(&account, rounds), charge(&account, 1))
}

/// Two sequential loops share a variable.
#[chialisp_oxide::puzzle]
pub fn sequential(n: u8) -> u64 {
    let mut total = 0u64;
    let mut i = 0u8;
    while i < n {
        total += 2;
        i += 1;
    }
    while i > 0 {
        total += 100;
        i -= 1;
    }
    total
}

/// `for` over an integer range: the range is evaluated once, an empty or
/// reversed range runs zero times, and `continue` still advances.
#[chialisp_oxide::puzzle]
pub fn range_sum(from: u64, to: u64) -> u64 {
    let mut total = 0;
    for i in from..to {
        total += i;
    }
    total
}

#[chialisp_oxide::puzzle]
pub fn grid(rows: u8, from: u8, to: u8) -> u64 {
    let mut total = 0u64;
    for r in 0..rows {
        for c in from..to {
            if c == 3 {
                continue;
            }
            total += (r as u64) * 10 + c as u64;
        }
    }
    total
}

/// The bound may reach the type's maximum without overflow, and a signed
/// range crosses zero.
#[chialisp_oxide::puzzle]
pub fn edges(start: u8, low: i8) -> (u8, i8) {
    let mut count = 0u8;
    for _ in start..u8::MAX {
        count += 1;
    }
    let mut sum = 0i8;
    for value in low..3 {
        sum += value;
    }
    (count, sum)
}

/// Calling `next` directly on a local range has the same semantics as the
/// loop desugaring: each call yields the current start and advances it.
#[chialisp_oxide::puzzle]
pub fn manual(n: u64) -> (u64, u64) {
    let mut range = 0..n;
    let first = match range.next() {
        Some(value) => value + 10,
        None => 0,
    };
    let second = match range.next() {
        Some(value) => value + 10,
        None => 0,
    };
    (first, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(sum_to(0), 0);
        assert_eq!(sum_to(4), 10);
        assert_eq!(sum_to(100), 5050);
        assert_eq!(collatz(6, 20), (1, 8));
        assert_eq!(collatz(1, 0), (1, 0));
        assert!(std::panic::catch_unwind(|| collatz(27, 20)).is_err());
        assert_eq!(nested(3, 2), 1063);
        assert_eq!(nested(0, 9), 1000);
        assert_eq!(first_multiple(3, 6, 5), 17);
        assert_eq!(first_multiple(7, 249, 5), 5);
        assert_eq!(helper(100, 7, 3), (79, 93));
        assert!(std::panic::catch_unwind(|| helper(10, 7, 2)).is_err());
        assert_eq!(sequential(3), 306);
        assert_eq!(range_sum(0, 5), 10);
        assert_eq!(range_sum(7, 7), 0);
        assert_eq!(range_sum(9, 2), 0);
        assert_eq!(grid(2, 2, 5), 32);
        assert_eq!(manual(1), (10, 0));
        assert_eq!(manual(5), (10, 11));
        assert_eq!(edges(250, -2), (5, 0));
        assert_eq!(edges(255, 3), (0, 0));
    }
}
