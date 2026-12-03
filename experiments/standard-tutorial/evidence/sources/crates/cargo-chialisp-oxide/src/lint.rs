//! A build-time warning for a result type consensus will not fully enforce.
use chialisp_oxide_ir::{Program, Type};

/// Items of a returned condition tuple that are not themselves conditions, so `check` and `build` can warn
/// before anything is executed. The run-time counterpart lives in
/// chialisp-oxide-tools.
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
