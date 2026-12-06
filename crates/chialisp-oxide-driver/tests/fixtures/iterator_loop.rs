pub fn puzzle(values: [u64; 2]) -> u64 {
    let mut total = 0;
    for value in &values {
        total += *value;
    }
    total
}
