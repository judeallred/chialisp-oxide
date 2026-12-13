//! Records whose fields hold a standard `Option`.
#[derive(Clone, Copy, PartialEq)]
pub struct Offer {
    pub price: u64,
    pub discount: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct Pair(pub Option<u8>, pub bool);

fn net(offer: Offer) -> Option<u64> {
    let off = offer.discount?;
    Some(offer.price - off)
}

/// A record parameter with an Option field, read with `unwrap_or` and `?`.
#[chialisp_oxide::puzzle]
pub fn price(offer: Offer) -> (u64, Option<u64>) {
    (offer.price - offer.discount.unwrap_or(0), net(offer))
}

/// Construct, update a field, and return a record holding an Option.
#[chialisp_oxide::puzzle]
pub fn update(price: u64, clear: bool) -> Offer {
    let mut offer = Offer {
        price,
        discount: Some(1),
    };
    if clear {
        offer.discount = None;
    }
    offer
}

/// A tuple struct field matched by value.
#[chialisp_oxide::puzzle]
pub fn tuple_field(value: Option<u8>, flag: bool) -> u8 {
    let pair = Pair(value, flag);
    match pair.0 {
        Some(inner) => {
            if pair.1 { inner } else { 1 }
        }
        None => 0,
    }
}

/// Match guards that read a `Some` payload, directly and inside a tuple.
#[chialisp_oxide::puzzle]
pub fn guarded(value: Option<u8>, pair: (Option<u8>, u8)) -> (u8, u8) {
    let first = match value {
        Some(v) if v > 3 => v,
        Some(_) => 1,
        None => 0,
    };
    // `ref` binds the payload by shared reference, like a guard does.
    let first = match value {
        Some(ref v) => first + *v - *v,
        None => first,
    };
    let second = match pair {
        (Some(a), b) if a > b => a - b,
        (_, b) => b,
    };
    (first, second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        let with = Offer { price: 10, discount: Some(3) };
        let without = Offer { price: 10, discount: None };
        assert_eq!(price(with), (7, Some(7)));
        assert_eq!(price(without), (10, None));
        assert!(std::panic::catch_unwind(|| price(Offer { price: 1, discount: Some(2) })).is_err());
        assert!(update(5, false) == Offer { price: 5, discount: Some(1) });
        assert!(update(5, true) == Offer { price: 5, discount: None });
        assert_eq!(tuple_field(Some(4), true), 4);
        assert_eq!(tuple_field(Some(4), false), 1);
        assert_eq!(tuple_field(None, true), 0);
        assert_eq!(guarded(Some(5), (Some(9), 2)), (5, 7));
        assert_eq!(guarded(Some(2), (Some(1), 2)), (1, 2));
        assert_eq!(guarded(None, (None, 4)), (0, 4));
    }
}
