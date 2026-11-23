use ticad_model::expr::{eval, eval_angle};
use ticad_model::numeric::LengthUnit::*;

// req: REQ_UI_067
#[test]
fn req_ui_067_expressions_in_numeric_input() {
    assert_eq!(eval("1+2*3", 0, Mm), Ok(7_000_000));
    assert_eq!(eval("10mil+0.1mm", 0, Mm), Ok(354_000));
    assert_eq!(eval("(2+3)/2", 0, Mm), Ok(2_500_000));
    assert_eq!(eval("+0.5", 1_000_000, Mm), Ok(1_500_000));
    assert_eq!(eval("*2", 1_000_000, Mm), Ok(2_000_000));
    assert_eq!(eval("/4", 1_000_000, Mm), Ok(250_000));
    assert_eq!(eval("-1mm", 5, Mm), Ok(-1_000_000));
    assert_eq!(eval("-(2+1)*2mil", 0, Mm), Ok(-152_400));
    assert_eq!(eval("2 * 3mm", 0, Mil), Ok(6_000_000));
    assert_eq!(eval("1+2", 0, Mil), Ok(76_200));
    // exact: no f64 drift, division is rational until the final rounding
    assert_eq!(eval("0.1mm+0.2mm", 0, Mm), Ok(300_000));
    assert_eq!(eval("1mm/3*3", 0, Mm), Ok(1_000_000));
    assert_eq!(eval("1mm/3", 0, Mm), Ok(333_333));
    assert_eq!(eval("-1mm/3", 0, Mm), Ok(-333_333));
    assert_eq!(eval("3mm/1.5mm*2mm", 0, Mm), Ok(4_000_000));
    assert_eq!(eval("1/2", 0, Mm), Ok(500_000));
    assert_eq!(eval("0.0000005", 0, Mm), Ok(1));
    assert_eq!(eval_angle("45+45deg", 0), Ok(90_000_000));
    assert_eq!(eval_angle("*2", 30_000_000), Ok(60_000_000));
    assert_eq!(eval_angle("+0.5", 90_000_000), Ok(90_500_000));
    assert!(eval_angle("1mm", 0).is_err());
}

#[test]
fn expr_errors_have_positions() {
    let col = |s: &str| eval(s, 0, Mm).unwrap_err().column;
    assert_eq!(col("1+"), 3);
    assert_eq!(col("1+*2"), 3);
    assert_eq!(col("2mm*3mm"), 4);
    assert_eq!(col("1/(2-2)"), 2);
    assert_eq!(col("1mm/0"), 4);
    assert_eq!(col("2/1mm"), 2);
    assert_eq!(col("(1+2"), 1);
    assert_eq!(col("1+2)"), 4);
    assert_eq!(col("1+5xx"), 4);
    assert_eq!(col("1,5"), 2);
    assert_eq!(col("1 2"), 3);
    assert_eq!(col(""), 1);
    assert!(eval("99999999999999999999mm*99999999999", 0, Mm).is_err());
}

#[test]
fn review_fixes_tab_relative_dimension_ratio_and_extremes() {
    use ticad_model::expr::eval_ratio;
    assert_eq!(eval("1\t+\t2", 0, Mm), Ok(3_000_000));
    assert!(eval("/2mm", 4_000_000, Mm).is_err());
    assert_eq!(eval_ratio("(1+2)/2"), Ok((3, 2)));
    assert!(eval_ratio("1mm").is_err() && eval_ratio("+1").is_ok());
    // huge denominators and i128::MIN-like values must error, not panic
    let big = "1/".to_string() + &"9".repeat(30) + "/" + &"9".repeat(30) + "/" + &"9".repeat(30);
    assert!(eval(&big, 0, Mm).is_err());
    assert!(eval(&format!("-{}", "9".repeat(30)), 0, Mm).is_err());
}

#[test]
fn deep_nesting_is_an_error_not_a_stack_overflow() {
    let parens = "(".repeat(600) + "1" + &")".repeat(600);
    assert!(eval(&parens, 0, Mm).is_err());
    assert!(eval(&format!("{}1", "-".repeat(600)), 0, Mm).is_err());
    assert!(eval(&format!("{}1", "+".repeat(20000)), 0, Mm).is_err());
    assert!(eval(&("(".repeat(20) + "1" + &")".repeat(20)), 0, Mm).is_ok());
}
