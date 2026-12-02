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

/// The child process: applies the locale from its environment with `setlocale`, so the process
/// really runs under it (the parser must give the same result there). Only the parent sets the
/// marker variable; a normal test run does nothing here.
#[test]
fn locale_child() {
    if std::env::var_os("TICAD_LOCALE_CHILD").is_none() {
        return;
    }
    let Some(decimal) = ticad_platform::apply_environment_locale() else {
        println!("LOCALE_NOT_INSTALLED");
        return;
    };
    println!("LOCALE_CHECKED DECIMAL={decimal}");
    check_all();
}

const COMMA_LOCALES: &[&str] = &[
    "de_DE.UTF-8",
    "en_DK.utf8",
    "en_DK.UTF-8",
    "fr_FR.UTF-8",
    "es_ES.UTF-8",
    "it_IT.UTF-8",
];

fn run_locale_child(exe: &std::path::Path, loc: &str) -> Option<String> {
    let out = Command::new(exe)
        .args(["--exact", "locale_child", "--nocapture"])
        .env("LC_ALL", loc)
        .env("LANG", loc)
        .env("TICAD_LOCALE_CHILD", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "LC_ALL={loc}: {stdout}");
    if stdout.contains("LOCALE_NOT_INSTALLED") {
        return None;
    }
    Some(stdout.into_owned())
}

// req: REQ_UI_262
#[test]
fn req_ui_262_parse_same_under_any_locale() {
    let exe = std::env::current_exe().unwrap();

    let mut ran_comma = false;
    for loc in COMMA_LOCALES {
        if let Some(stdout) = run_locale_child(&exe, loc) {
            assert!(
                stdout.contains("LOCALE_CHECKED DECIMAL=,"),
                "LC_ALL={loc}: the process did not run under a comma-decimal locale: {stdout}"
            );
            ran_comma = true;
            break;
        }
    }
    if !ran_comma {
        if std::env::var("TICAD_ALLOW_NO_LOCALE").as_deref() == Ok("1") {
            eprintln!(
                "SKIPPED REQ_UI_262 comma-decimal leg: no comma-decimal locale installed (TICAD_ALLOW_NO_LOCALE=1)"
            );
        } else {
            panic!(
                "no comma-decimal locale installed (tried {COMMA_LOCALES:?}); install one (e.g. locale-gen de_DE.UTF-8) or set TICAD_ALLOW_NO_LOCALE=1"
            );
        }
    }

    let stdout = run_locale_child(&exe, "C").expect("C locale must be installed");
    assert!(
        stdout.contains("LOCALE_CHECKED DECIMAL=."),
        "LC_ALL=C: the process did not run under that locale: {stdout}"
    );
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
