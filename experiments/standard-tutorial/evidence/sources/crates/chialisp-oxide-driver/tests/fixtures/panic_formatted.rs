pub fn puzzle(amount: u64) -> u64 {
    if amount > 10 {
        panic!("amount {amount} is too large");
    }
    amount
}
