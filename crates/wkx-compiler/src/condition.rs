/// Evaluates a KNX `<when test="...">` condition against a resolved parameter value.
///
/// Supports space-separated terms where any matching term satisfies the condition:
/// - `!=X`, `<=X`, `>=X`, `<X`, `>X`, `=X`
/// - inclusive integer ranges `A..B`
/// - exact scalar or string values (e.g. `"2 3"`)
pub fn matches_when_test(test_expr: &str, value: &str) -> bool {
    let trimmed_val = value.trim();
    let trimmed_expr = test_expr.trim();
    if trimmed_expr.is_empty() {
        return false;
    }

    let val_num = trimmed_val.parse::<i64>().ok();

    trimmed_expr
        .split_whitespace()
        .any(|term| term_matches(term, trimmed_val, val_num))
}

fn term_matches(term: &str, val_str: &str, val_num: Option<i64>) -> bool {
    if let Some(rhs) = term.strip_prefix("!=") {
        return match (val_num, rhs.parse::<i64>().ok()) {
            (Some(a), Some(b)) => a != b,
            _ => val_str != rhs,
        };
    }
    if let Some(rhs) = term.strip_prefix("<=") {
        return match (val_num, rhs.parse::<i64>().ok()) {
            (Some(a), Some(b)) => a <= b,
            _ => false,
        };
    }
    if let Some(rhs) = term.strip_prefix(">=") {
        return match (val_num, rhs.parse::<i64>().ok()) {
            (Some(a), Some(b)) => a >= b,
            _ => false,
        };
    }
    if let Some(rhs) = term.strip_prefix('<') {
        return match (val_num, rhs.parse::<i64>().ok()) {
            (Some(a), Some(b)) => a < b,
            _ => false,
        };
    }
    if let Some(rhs) = term.strip_prefix('>') {
        return match (val_num, rhs.parse::<i64>().ok()) {
            (Some(a), Some(b)) => a > b,
            _ => false,
        };
    }
    if let Some(rhs) = term.strip_prefix('=') {
        return scalar_eq(val_str, val_num, rhs);
    }
    if let Some((start_s, end_s)) = term.split_once("..") {
        if let (Some(v), Ok(start), Ok(end)) =
            (val_num, start_s.parse::<i64>(), end_s.parse::<i64>())
        {
            return v >= start && v <= end;
        }
        return false;
    }
    scalar_eq(val_str, val_num, term)
}

fn scalar_eq(val_str: &str, val_num: Option<i64>, rhs: &str) -> bool {
    match (val_num, rhs.parse::<i64>().ok()) {
        (Some(a), Some(b)) => a == b,
        _ => val_str == rhs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_space_separated_values_and_operators() {
        assert!(matches_when_test("2 3", "2"));
        assert!(matches_when_test("2 3", "3"));
        assert!(!matches_when_test("2 3", "1"));

        assert!(matches_when_test("!=0", "1"));
        assert!(!matches_when_test("!=0", "0"));

        assert!(matches_when_test("<10", "9"));
        assert!(!matches_when_test("<10", "10"));
        assert!(matches_when_test("<=10", "10"));

        assert!(matches_when_test(">5", "6"));
        assert!(!matches_when_test(">5", "5"));
        assert!(matches_when_test(">=5", "5"));

        assert!(matches_when_test("=4", "4"));
        assert!(matches_when_test("2..6", "2"));
        assert!(matches_when_test("2..6", "4"));
        assert!(matches_when_test("2..6", "6"));
        assert!(!matches_when_test("2..6", "7"));

        assert!(matches_when_test("foo bar", "bar"));
        assert!(!matches_when_test("", "1"));
    }
}
