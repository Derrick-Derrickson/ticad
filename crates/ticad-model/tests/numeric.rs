use std::process::Command;
use ticad_model::numeric::{parse_angle, parse_length, LengthUnit::*};

// req: REQ_UI_068
#[test]
fn req_ui_068_unit_suffixes() {
    assert_eq!(parse_length("10mil", Mm), Ok(254_000));
    assert_eq!(parse_length("0.1in", Mm), Ok(2_540_000));
    assert_eq!(parse_length("25um", Mm), Ok(25_000));
    assert_eq!(parse_length("1.5mm", Mil), Ok(1_500_000));
    assert_eq!(parse_length("1.5", Mil), Ok(38_100));
    assert_eq!(parse_length("-0.001 in", Mm), Ok(-25_400));
    assert_eq!(parse_length("0.0000005", Mm), Ok(1));
    assert_eq!(parse_length("0.00001mil", Mm), Ok(0));
    assert_eq!(parse_angle("45deg"), Ok(45_000_000));
    assert_eq!(parse_angle("-0.5"), Ok(-500_000));
    assert_eq!(parse_length("5xx", Mm).unwrap_err().column, 2);
}

fn check_all() {
    assert_eq!(parse_length("1.5mm", Mm), Ok(1_500_000));
    assert_eq!(parse_length("10mil", Mm), Ok(254_000));
    assert_eq!(parse_angle("45.5deg"), Ok(45_500_000));
    for bad in ["1,5", "1,5mm", "1\u{a0}000", "1\u{66b}5", "\u{661}"] {
        assert!(parse_length(bad, Mm).is_err(), "{bad:?} accepted");
    }
    assert_eq!(parse_length("1,5", Mm).unwrap_err().column, 2);
}

#[test]
fn locale_child() {
    check_all();
}

// req: REQ_UI_262
#[test]
fn req_ui_262_parse_same_under_any_locale() {
    // Note: de_DE.UTF-8 may not be installed (then the C fallback is used for that leg); the
    // parser must not depend on the locale either way.
    for loc in ["de_DE.UTF-8", "C"] {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "locale_child", "--nocapture"])
            .env("LC_ALL", loc)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "LC_ALL={loc}: {stdout}");
        assert!(stdout.contains("1 passed"), "LC_ALL={loc}: child ran no test: {stdout}");
    }
}

#[test]
fn exponent_and_overflow_columns() {
    use ticad_model::numeric::{parse_length, LengthUnit::Mm};
    let e = parse_length("1e3", Mm).unwrap_err();
    assert_eq!(e.column, 2);
    assert!(e.message.contains("exponent"), "{e}");
    let e = parse_length(" 99999999999999999999", Mm).unwrap_err();
    assert_eq!(e.column, 2);
}
