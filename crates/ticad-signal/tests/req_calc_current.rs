//! Track current, resistance and fusing calculators (T3.049, REQ_RUL_209, REQ_RUL_214).

use ticad_signal::calc::current::{
    current_for_width, fusing_current, fusing_time, losses, width_for_current, ChartData, Conductor,
    Method,
};
use ticad_signal::calc::{cross_section, Amps, Celsius, Rise, Seconds};

/// 1 oz copper, nanometres.
const OZ: i64 = 35_000;

fn mm(nm: i64) -> f64 {
    nm as f64 / 1e6
}

fn close(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "got {got}, want {want} +- {tolerance}");
}

// req: REQ_RUL_209
#[test]
fn req_rul_209_ipc2221_width_for_current_matches_worked_example() {
    let data = ChartData::builtin();
    // The usual worked example: 1 A, 10 degC rise, 1 oz copper gives 11.8 mil outside and
    // 30.8 mil inside.
    let (amps, rise) = (Amps(1.0), Rise(10.0));
    let external = width_for_current(&data, Method::Ipc2221, Conductor::External, amps, rise, OZ).unwrap();
    close(mm(external.width), 0.3004, 0.0005);
    let internal = width_for_current(&data, Method::Ipc2221, Conductor::Internal, amps, rise, OZ).unwrap();
    close(mm(internal.width), 0.7815, 0.001);
    assert!(external.notes.is_empty(), "{:?}", external.notes);

    // and the other direction
    let back = current_for_width(&data, Method::Ipc2221, Conductor::External, external.width, rise, OZ).unwrap();
    close(back.current.0, 1.0, 1e-4);
    let back = current_for_width(&data, Method::Ipc2221, Conductor::Internal, internal.width, rise, OZ).unwrap();
    close(back.current.0, 1.0, 1e-4);

    // outside the chart the result is still given, and says so
    let big = width_for_current(&data, Method::Ipc2221, Conductor::External, Amps(50.0), rise, OZ).unwrap();
    assert!(big.notes.iter().any(|n| n.contains("chart")), "{:?}", big.notes);

    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(width_for_current(&data, Method::Ipc2221, Conductor::External, Amps(bad), rise, OZ).is_err());
        assert!(width_for_current(&data, Method::Ipc2221, Conductor::External, amps, Rise(bad), OZ).is_err());
    }
    assert!(width_for_current(&data, Method::Ipc2221, Conductor::External, amps, rise, 0).is_err());
    assert!(current_for_width(&data, Method::Ipc2221, Conductor::External, 0, rise, OZ).is_err());
    // a width no board could hold is an error, not a saturated number
    assert!(width_for_current(&data, Method::Ipc2221, Conductor::External, Amps(1e30), rise, OZ).is_err());
}

// req: REQ_RUL_209
#[test]
fn req_rul_209_ipc2152_result_from_data_file() {
    let data = ChartData::builtin();
    let (amps, rise) = (Amps(1.0), Rise(10.0));
    // 117.555 * 10^-0.913 + 1.15 = 15.513 mil^2, over 1.378 mil of copper = 11.258 mil.
    let r = width_for_current(&data, Method::Ipc2152, Conductor::External, amps, rise, OZ).unwrap();
    close(mm(r.width), 0.2860, 0.0005);
    // 5 A at 20 degC: 150.8 mil^2
    let r5 = width_for_current(&data, Method::Ipc2152, Conductor::Internal, Amps(5.0), Rise(20.0), OZ).unwrap();
    close(r5.area.mil2(), 150.8, 0.2);
    let back = current_for_width(&data, Method::Ipc2152, Conductor::Internal, r5.width, Rise(20.0), OZ).unwrap();
    close(back.current.0, 5.0, 1e-3);

    // the numbers come from the file: a changed file changes the result
    let text = include_str!("../data/ipc2152.toml");
    assert!(text.contains("area_coefficient = 117.555"));
    let changed = ChartData::parse(&text.replace("area_coefficient = 117.555", "area_coefficient = 235.11"), "mine.toml").unwrap();
    let wider = width_for_current(&changed, Method::Ipc2152, Conductor::External, amps, rise, OZ).unwrap();
    // 235.11 * 10^-0.913 + 1.15 = 29.876 mil^2
    close(mm(wider.width), 0.5507, 0.0005);

    // a missing number or a malformed file is reported with its file name
    let err = ChartData::parse(&text.replace("area_offset", "area_offest"), "mine.toml").unwrap_err();
    assert!(err.0.contains("mine.toml") && err.0.contains("area_offset"), "{}", err.0);
    let err = ChartData::parse("[ipc2221", "broken.toml").unwrap_err();
    assert!(err.0.contains("broken.toml"), "{}", err.0);
}

// req: REQ_RUL_209
#[test]
fn req_rul_209_reports_resistance_drop_and_loss() {
    // 100 mm of 1 mm by 35 um copper at 20 degC: 1.724e-8 * 0.1 / 3.5e-8 ohm.
    let area = cross_section(1_000_000, OZ);
    let l = losses(100_000_000, area, Celsius(20.0), Amps(2.0)).unwrap();
    close(l.resistance.0, 0.049257, 1e-6);
    close(l.drop.0, 0.098514, 1e-6);
    close(l.power.0, 0.197029, 1e-6);
    // copper is more resistive when hot: 0.393 % per degC
    let hot = losses(100_000_000, area, Celsius(45.0), Amps(2.0)).unwrap();
    close(hot.resistance.0 / l.resistance.0, 1.09825, 1e-6);
    assert!(losses(-1, area, Celsius(20.0), Amps(1.0)).is_err());
}

// req: REQ_RUL_214
#[test]
fn req_rul_214_onderdonk_fusing_current() {
    // 1 mm by 35 um (69.07 circular mils), 1 s, from 25 degC to the 1083 degC melting point:
    // I = A * sqrt(log10((1083 - 25) / (234 + 25) + 1) / (33 * t))
    let area = cross_section(1_000_000, OZ);
    close(area.circular_mils(), 69.07, 0.01);
    let i = fusing_current(1_000_000, OZ, Seconds(1.0), Celsius(25.0)).unwrap();
    close(i.0, 10.106, 0.005);
    // the other direction
    let t = fusing_time(1_000_000, OZ, i, Celsius(25.0)).unwrap();
    close(t.0, 1.0, 1e-9);
    // four times as long at half the current
    let i4 = fusing_current(1_000_000, OZ, Seconds(4.0), Celsius(25.0)).unwrap();
    close(i4.0, i.0 / 2.0, 1e-9);

    assert!(fusing_current(0, OZ, Seconds(1.0), Celsius(25.0)).is_err());
    assert!(fusing_current(1_000_000, OZ, Seconds(0.0), Celsius(25.0)).is_err());
    assert!(fusing_time(1_000_000, OZ, Amps(0.0), Celsius(25.0)).is_err());
    assert!(fusing_current(1_000_000, OZ, Seconds(1.0), Celsius(1100.0)).is_err());
    assert!(fusing_current(1_000_000, OZ, Seconds(1.0), Celsius(-300.0)).is_err());
}
