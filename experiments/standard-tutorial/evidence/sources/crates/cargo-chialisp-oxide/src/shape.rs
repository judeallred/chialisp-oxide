//! Host-side explanations for `run` and `spend`.
//!
//! These read a solution or a result the way the compiled program does, only to
//! explain an outcome the VM or the simulator already decided. They never
//! decide acceptance themselves.
use chialisp_oxide_backend_experiment::Value;
use chialisp_oxide_ir::{Environment, Program, Type};

fn hex(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        "()".into()
    } else {
        format!("0x{}", hex::encode(bytes))
    }
}

fn found(value: &Value) -> String {
    match value {
        Value::Atom(bytes) => format!("the atom {}", hex(bytes)),
        Value::Pair(..) => "a pair or list".into(),
    }
}

/// The big-endian two's-complement integer in a minimally encoded atom.
fn canonical_integer(bytes: &[u8]) -> Option<i128> {
    let minimal = match bytes {
        [] => return Some(0),
        [0x00] => false,
        [0x00, next, ..] => next & 0x80 != 0,
        [0xff, next, ..] => next & 0x80 == 0,
        _ => true,
    };
    if !minimal || bytes.len() > 16 {
        return None;
    }
    let mut value = if bytes[0] & 0x80 != 0 { -1i128 } else { 0 };
    for byte in bytes {
        value = (value << 8) | i128::from(*byte);
    }
    Some(value)
}

fn mismatch(value: &Value, ty: &Type, path: &str) -> Option<String> {
    let name = crate::exec::render(ty);
    match (ty, value) {
        (Type::Tree, _) => None,
        (Type::Callable { .. }, _) => None,
        (Type::Atom, Value::Atom(_)) => None,
        (Type::Unit, Value::Atom(bytes)) if bytes.is_empty() => None,
        (Type::Bool, Value::Atom(bytes)) if bytes.is_empty() || bytes == &[1] => None,
        (Type::Bool, Value::Atom(bytes)) => Some(format!(
            "{path}: a bool is written `1` (true) or `()` (false), not {}",
            hex(bytes)
        )),
        (Type::Int { bits, signed }, Value::Atom(bytes)) => {
            let Some(number) = canonical_integer(bytes) else {
                return Some(if bytes.len() > 16 {
                    format!("{path}: {} is too large for {name}", hex(bytes))
                } else {
                    format!(
                        "{path}: {} is not the shortest encoding of its number; typed integers \
                         reject padded atoms (write the number in decimal instead)",
                        hex(bytes)
                    )
                });
            };
            // 128-bit unsigned values above i128::MAX need 17 bytes and are
            // already reported as too large above; that is conservative here.
            let (low, high): (i128, i128) = match (*signed, *bits) {
                (true, 128) => (i128::MIN, i128::MAX),
                (true, bits) => (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1),
                (false, 128) => (0, i128::MAX),
                (false, bits) => (0, (1i128 << bits) - 1),
            };
            (number < low || number > high)
                .then(|| format!("{path}: {number} is out of range for {name}"))
        }
        (Type::Bytes { len }, Value::Atom(bytes)) if bytes.len() == *len => None,
        (Type::Bytes { len }, Value::Atom(bytes)) => Some(format!(
            "{path}: expected exactly {len} bytes (written as 0x followed by {} hex digits), \
             found {} bytes",
            len * 2,
            bytes.len()
        )),
        (Type::Tuple { items }, _) => {
            let Some(list) = value.list() else {
                return Some(format!(
                    "{path}: expected a list of {} items {name}, found {}",
                    items.len(),
                    found(value)
                ));
            };
            if list.len() != items.len() {
                return Some(format!(
                    "{path}: expected a list of {} items {name}, found {} items",
                    items.len(),
                    list.len()
                ));
            }
            list.iter()
                .zip(items)
                .enumerate()
                .find_map(|(index, (item, ty))| mismatch(item, ty, &format!("{path}[{index}]")))
        }
        (Type::Optional { .. }, Value::Atom(bytes)) if bytes.is_empty() => None,
        (Type::Optional { item }, _) => match value.list().as_deref() {
            Some([inner]) => mismatch(inner, item, &format!("{path} (Some)")),
            _ => Some(format!(
                "{path}: an optional value is `()` for None or a one-item list `(VALUE)` for \
                 Some, found {}",
                found(value)
            )),
        },
        (Type::Pair { first, rest }, Value::Pair(head, tail)) => {
            mismatch(head, first, &format!("{path} (first)"))
                .or_else(|| mismatch(tail, rest, &format!("{path} (rest)")))
        }
        (_, other) => Some(format!("{path}: expected {name}, found {}", found(other))),
    }
}

/// Why the strict typed decoder would refuse this solution, if it would.
pub fn solution_mismatch(program: &Program, solution: &Value) -> Option<String> {
    if program.environment != Environment::Strict {
        return None;
    }
    let Some(arguments) = solution.list() else {
        return Some(format!(
            "the solution must be a list of {} arguments in parentheses, found {}",
            program.parameters.len(),
            found(solution)
        ));
    };
    if arguments.len() != program.parameters.len() {
        return Some(format!(
            "the solution has {} arguments but the export takes {}",
            arguments.len(),
            program.parameters.len()
        ));
    }
    arguments
        .iter()
        .zip(&program.parameters)
        .find_map(|(value, parameter)| {
            mismatch(
                value,
                &parameter.ty,
                &format!("argument `{}`", parameter.name),
            )
        })
}

fn condition_like(value: &Value) -> bool {
    matches!(value, Value::Pair(first, _) if matches!(**first, Value::Atom(ref op) if !op.is_empty()))
}

/// Items of a returned condition list that consensus will not treat as
/// conditions. Reported only when the result otherwise looks like a condition
/// list, so pure functions returning other data stay quiet.
pub fn stray_condition_items(output: &Value) -> Vec<usize> {
    let Some(items) = output.list() else {
        return vec![];
    };
    if !items.iter().any(|item| condition_like(item)) {
        return vec![];
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| !condition_like(item))
        .map(|(index, _)| index)
        .collect()
}

/// The same check on an export's declared result type, so that `check`,
/// `build` and the export listing can warn before anything is executed.
pub fn stray_condition_types(result: &Type) -> Vec<usize> {
    let Type::Tuple { items } = result else {
        return vec![];
    };
    let condition = |ty: &Type| matches!(ty, Type::Tuple { items } if matches!(items.first(), Some(Type::Int { .. })));
    if !items.iter().any(condition) {
        return vec![];
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| !condition(item))
        .map(|(index, _)| index)
        .collect()
}

pub fn stray_condition_type_warning(program: &Program) -> Option<String> {
    let stray = stray_condition_types(&program.result);
    if stray.is_empty() {
        return None;
    }
    let positions = stray
        .iter()
        .map(|index| (index + 1).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "warning: `{}` returns a tuple of conditions whose item {positions} is not itself a \
         condition (for example an `Option<..>` or an array of conditions). Consensus does not \
         enforce a condition nested inside another list. Return each condition as its own \
         tuple element, or put an optional condition at the tail of a `Cons`.",
        program.name
    ))
}

pub fn stray_condition_warning(output: &Value) -> Option<String> {
    let stray = stray_condition_items(output);
    if stray.is_empty() {
        return None;
    }
    let positions = stray
        .iter()
        .map(|index| (index + 1).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "WARNING: returned item {positions} is not a condition (a condition is a list that \
         starts with an opcode). Consensus ignores a nested list and rejects an empty item, so \
         anything inside it is NOT enforced. This happens when a tuple of conditions contains \
         an `Option<..>` or an array of conditions; return each condition as its own tuple \
         element, or put an optional condition at the tail of a `Cons`."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chialisp_oxide_backend_experiment::{assemble_value, parse_value};

    fn value(text: &str) -> Value {
        parse_value(&assemble_value(text).unwrap()).unwrap()
    }

    #[test]
    fn stray_items_are_reported_only_in_condition_lists() {
        // An Option in the middle: Some wraps the condition in another list.
        assert_eq!(
            stray_condition_items(&value("((50 1 2) ((50 3 4)) (73 1000))")),
            [1]
        );
        assert_eq!(stray_condition_items(&value("((73 1000) ())")), [1]);
        assert!(stray_condition_items(&value("((73 1000) (51 0x42 1))")).is_empty());
        // Pure results are not condition lists.
        for pure in ["42", "()", "(1 2 3)", "((1 2) (3 4))"] {
            assert!(stray_condition_items(&value(pure)).is_empty(), "{pure}");
        }
        assert!(stray_condition_warning(&value("((73 1) ((51 2 3)))")).is_some());
    }

    #[test]
    fn result_types_with_nested_conditions_are_flagged_statically() {
        let int = Type::Int {
            bits: 64,
            signed: false,
        };
        let condition = Type::Tuple {
            items: vec![int.clone(), Type::Bytes { len: 32 }, int.clone()],
        };
        let optional = Type::Optional {
            item: Box::new(condition.clone()),
        };
        let array = Type::Tuple {
            items: vec![condition.clone(), condition.clone()],
        };
        let tuple = |items: Vec<Type>| Type::Tuple { items };
        assert_eq!(
            stray_condition_types(&tuple(vec![
                condition.clone(),
                optional,
                condition.clone(),
                array
            ])),
            [1, 3]
        );
        assert!(
            stray_condition_types(&tuple(vec![condition.clone(), condition.clone()])).is_empty()
        );
        // Pure results: a number, or a tuple of numbers.
        assert!(stray_condition_types(&int).is_empty());
        assert!(stray_condition_types(&tuple(vec![int.clone(), int.clone()])).is_empty());
    }

    #[test]
    fn integers_explain_padding_and_range() {
        assert_eq!(canonical_integer(&[]), Some(0));
        assert_eq!(canonical_integer(&[0x65]), Some(101));
        assert_eq!(canonical_integer(&[0xff]), Some(-1));
        assert_eq!(canonical_integer(&[0x00, 0x80]), Some(128));
        assert_eq!(canonical_integer(&[0x00, 0x65]), None);
        assert_eq!(canonical_integer(&[0x00]), None);
        let u8_type = Type::Int {
            bits: 8,
            signed: false,
        };
        assert!(mismatch(&value("255"), &u8_type, "x").is_none());
        assert!(
            mismatch(&value("256"), &u8_type, "x")
                .unwrap()
                .contains("out of range")
        );
        assert!(
            mismatch(&value("-1"), &u8_type, "x")
                .unwrap()
                .contains("out of range")
        );
        assert!(
            mismatch(&value("0x0065"), &u8_type, "x")
                .unwrap()
                .contains("shortest")
        );
        assert!(
            mismatch(&value("(1)"), &u8_type, "x")
                .unwrap()
                .contains("found a pair")
        );
    }

    #[test]
    fn arguments_lists_and_optionals_are_located() {
        let tuple = Type::Tuple {
            items: vec![Type::Bool, Type::Bytes { len: 2 }],
        };
        assert!(mismatch(&value("(1 0x0102)"), &tuple, "a").is_none());
        assert!(
            mismatch(&value("(2 0x0102)"), &tuple, "a")
                .unwrap()
                .starts_with("a[0]: a bool")
        );
        assert!(
            mismatch(&value("(1 0x01)"), &tuple, "a")
                .unwrap()
                .starts_with("a[1]: expected exactly 2 bytes")
        );
        assert!(
            mismatch(&value("(1)"), &tuple, "a")
                .unwrap()
                .contains("found 1 items")
        );
        let optional = Type::Optional {
            item: Box::new(Type::Bool),
        };
        assert!(mismatch(&value("()"), &optional, "o").is_none());
        assert!(mismatch(&value("(1)"), &optional, "o").is_none());
        assert!(
            mismatch(&value("1"), &optional, "o")
                .unwrap()
                .contains("one-item list")
        );
    }
}
