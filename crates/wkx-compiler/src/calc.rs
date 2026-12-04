use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::CompilerError;

/// Descriptor for a `<ParameterCalculation>` block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParameterCalculation {
    pub id: String,
    pub l_param_refs: Vec<String>,
    pub r_param_refs: Vec<String>,
    pub expression: String,
}

/// Evaluates a sandboxed Reverse Polish Notation (RPN) integer expression.
///
/// Supports integer literals, variable names in `vars`, and operators:
/// `+`, `-`, `*`, `/`, `%`, `&`, `|`, `^`, `<<`, `>>`.
pub fn evaluate_rpn_expression(
    expr: &str,
    vars: &HashMap<String, i64>,
) -> Result<i64, CompilerError> {
    let mut stack: Vec<i64> = Vec::new();

    for token in expr.split_whitespace() {
        match token {
            "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>" => {
                let rhs = stack.pop().ok_or_else(|| {
                    CompilerError::Evaluation(format!(
                        "RPN stack underflow for operator '{token}' in '{expr}'"
                    ))
                })?;
                let lhs = stack.pop().ok_or_else(|| {
                    CompilerError::Evaluation(format!(
                        "RPN stack underflow for operator '{token}' in '{expr}'"
                    ))
                })?;
                let res = apply_op(token, lhs, rhs)?;
                stack.push(res);
            }
            other => {
                if let Ok(num) = other.parse::<i64>() {
                    stack.push(num);
                } else if let Some(&val) = vars.get(other) {
                    stack.push(val);
                } else {
                    return Err(CompilerError::Evaluation(format!(
                        "unknown variable or token '{other}' in RPN expression '{expr}'"
                    )));
                }
            }
        }
    }

    if stack.len() != 1 {
        return Err(CompilerError::Evaluation(format!(
            "RPN expression '{expr}' ended with {} values on stack",
            stack.len()
        )));
    }

    Ok(stack[0])
}

fn apply_op(op: &str, lhs: i64, rhs: i64) -> Result<i64, CompilerError> {
    match op {
        "+" => lhs
            .checked_add(rhs)
            .ok_or_else(|| CompilerError::Evaluation("integer overflow in addition".into())),
        "-" => lhs
            .checked_sub(rhs)
            .ok_or_else(|| CompilerError::Evaluation("integer overflow in subtraction".into())),
        "*" => lhs
            .checked_mul(rhs)
            .ok_or_else(|| CompilerError::Evaluation("integer overflow in multiplication".into())),
        "/" => {
            if rhs == 0 {
                return Err(CompilerError::Evaluation(
                    "division by zero in ParameterCalculation".into(),
                ));
            }
            lhs.checked_div(rhs)
                .ok_or_else(|| CompilerError::Evaluation("integer overflow in division".into()))
        }
        "%" => {
            if rhs == 0 {
                return Err(CompilerError::Evaluation(
                    "modulo by zero in ParameterCalculation".into(),
                ));
            }
            lhs.checked_rem(rhs)
                .ok_or_else(|| CompilerError::Evaluation("integer overflow in modulo".into()))
        }
        "&" => Ok(lhs & rhs),
        "|" => Ok(lhs | rhs),
        "^" => Ok(lhs ^ rhs),
        "<<" => {
            let shift = u32::try_from(rhs).map_err(|_| {
                CompilerError::Evaluation(format!("invalid negative shift amount {rhs}"))
            })?;
            lhs.checked_shl(shift)
                .ok_or_else(|| CompilerError::Evaluation(format!("shift overflow << {shift}")))
        }
        ">>" => {
            let shift = u32::try_from(rhs).map_err(|_| {
                CompilerError::Evaluation(format!("invalid negative shift amount {rhs}"))
            })?;
            lhs.checked_shr(shift)
                .ok_or_else(|| CompilerError::Evaluation(format!("shift overflow >> {shift}")))
        }
        _ => Err(CompilerError::Evaluation(format!("unsupported op '{op}'"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic_and_bitwise_rpn() {
        let vars = HashMap::from([("ch".to_string(), 3), ("base".to_string(), 100)]);
        assert_eq!(
            evaluate_rpn_expression("ch 1 - 16 * base +", &vars).expect("eval"),
            132
        );
        assert_eq!(
            evaluate_rpn_expression("1 4 << 3 |", &vars).expect("eval bitwise"),
            0x13
        );
        assert_eq!(
            evaluate_rpn_expression("255 15 & 4 >>", &vars).expect("eval mask shift"),
            0
        );
    }

    #[test]
    fn rejects_division_by_zero_and_bad_stack() {
        let vars = HashMap::new();
        assert!(evaluate_rpn_expression("10 0 /", &vars).is_err());
        assert!(evaluate_rpn_expression("10 0 %", &vars).is_err());
        assert!(evaluate_rpn_expression("1 -2 <<", &vars).is_err());
        assert!(evaluate_rpn_expression("1 2", &vars).is_err());
        assert!(evaluate_rpn_expression("missing 1 +", &vars).is_err());
    }
}
