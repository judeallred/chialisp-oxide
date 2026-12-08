//! Tuple structs with several fields are records with positional names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point(pub u8, pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment(pub Point, pub Point, pub bool);

fn weight(point: Point) -> u64 {
    point.1 * point.0 as u64
}

/// Construction, field reads, a helper call and destructuring.
#[chialisp_oxide::puzzle]
pub fn build(a: u8, b: u64) -> (Point, u64, u64) {
    let point = Point(a, b);
    let Point(first, second) = point;
    (point, weight(point), second + first as u64)
}

/// A tuple struct as a parameter and result, nested, with a field update.
#[chialisp_oxide::puzzle]
pub fn flip(segment: Segment) -> Segment {
    let mut flipped = Segment(segment.1, segment.0, !segment.2);
    flipped.0.0 = flipped.0.0 + 1;
    flipped
}

#[chialisp_oxide::puzzle]
pub fn same(a: Point, b: Point) -> bool {
    a.0 == b.0 && a.1 == b.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_results_match_the_vm_expectations() {
        assert_eq!(build(3, 10), (Point(3, 10), 30, 13));
        assert_eq!(
            flip(Segment(Point(1, 2), Point(3, 4), false)),
            Segment(Point(4, 4), Point(1, 2), true)
        );
        assert!(same(Point(1, 2), Point(1, 2)));
        assert!(!same(Point(1, 2), Point(1, 3)));
    }

    #[test]
    #[should_panic]
    fn native_update_overflow_panics() {
        flip(Segment(Point(1, 2), Point(255, 4), false));
    }
}
