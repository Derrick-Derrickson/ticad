//! Delay and wavelength calculator and the auxiliary calculators (T3.052, REQ_RUL_216,
//! REQ_RUL_217).

use ticad_signal::calc::auxiliary::{
    attenuator, cable, decode_colours, design_divider, encode_colours, regulator_output,
    Attenuator, AttenuatorKind, Awg, CableSpec, Colour, Decibels, ESeries, Environment,
    GalvanicData, Regulator,
};
use ticad_signal::calc::wave::{delay_wavelength, Hertz, SpanInput, WaveInput};
use ticad_signal::calc::{Amps, Area, Celsius, Ohms, Seconds, Volts};

fn close(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "got {got}, want {want} +- {tolerance}");
}

// req: REQ_RUL_216
#[test]
fn req_rul_216_length_delay_frequency_wavelength_round_trip() {
    // In er 4 a signal travels at half the speed of light: 149.896229 mm in 1 ns.
    let r = delay_wavelength(4.0, Some(SpanInput::Length(149_896_229)), None).unwrap();
    close(r.span.unwrap().delay.0, 1e-9, 1e-15);
    close(r.mm_per_ns, 149.896_229, 1e-5);
    assert!(r.wave.is_none() && r.wavelengths.is_none());
    let vacuum = delay_wavelength(1.0, None, Some(WaveInput::Frequency(Hertz(1e9)))).unwrap();
    let wave = vacuum.wave.unwrap();
    close(wave.wavelength as f64, 299_792_458.0, 50.0);
    close(wave.period.0, 1e-9, 1e-18);

    for er in [1.0, 2.2, 3.48, 4.5, 10.2] {
        for length in [1_000, 25_400, 12_345_678, 1_000_000_000] {
            let out = delay_wavelength(er, Some(SpanInput::Length(length)), None).unwrap();
            let back = delay_wavelength(er, Some(SpanInput::Delay(out.span.unwrap().delay)), None).unwrap();
            assert_eq!(back.span.unwrap().length, length, "er {er}");
        }
        for f in [50.0, 32_768.0, 100e6, 2.4e9, 28e9] {
            let out = delay_wavelength(er, None, Some(WaveInput::Frequency(Hertz(f)))).unwrap();
            let length = out.wave.unwrap().wavelength;
            let back = delay_wavelength(er, None, Some(WaveInput::Wavelength(length))).unwrap();
            close(back.wave.unwrap().frequency.0 / f, 1.0, 1e-6);
            // one wavelength of track takes one period, and is one wavelength long
            let span = delay_wavelength(er, Some(SpanInput::Length(length)), Some(WaveInput::Frequency(Hertz(f)))).unwrap();
            close(span.span.unwrap().delay.0 * f, 1.0, 1e-6);
            close(span.wavelengths.unwrap(), 1.0, 1e-6);
        }
    }

    let length = Some(SpanInput::Length(1_000_000));
    for er in [0.5, 0.0, f64::NAN, f64::INFINITY] {
        assert!(delay_wavelength(er, length, None).is_err(), "er {er}");
    }
    assert!(delay_wavelength(4.0, None, None).is_err());
    assert!(delay_wavelength(4.0, Some(SpanInput::Length(0)), None).is_err());
    assert!(delay_wavelength(4.0, Some(SpanInput::Delay(Seconds(-1.0))), None).is_err());
    assert!(delay_wavelength(4.0, Some(SpanInput::Delay(Seconds(1e30))), None).is_err());
    assert!(delay_wavelength(4.0, None, Some(WaveInput::Frequency(Hertz(0.0)))).is_err());
    assert!(delay_wavelength(4.0, None, Some(WaveInput::Frequency(Hertz(1e-30)))).is_err());
}

/// Input impedance and power loss in dB of the network, solved from its resistors with `load` on
/// the output.
fn solve(network: Attenuator, source: f64, load: f64) -> (f64, f64) {
    let parallel = |a: f64, b: f64| a * b / (a + b);
    // (input impedance, output voltage over input voltage)
    let (zin, ratio) = match network {
        Attenuator::Pi { shunt_in, series, shunt_out } => {
            let out = parallel(shunt_out.0, load);
            (parallel(shunt_in.0, series.0 + out), out / (series.0 + out))
        }
        Attenuator::Tee { series_in, shunt, series_out } => {
            let branch = series_out.0 + load;
            let node = parallel(shunt.0, branch);
            (series_in.0 + node, node / (series_in.0 + node) * load / branch)
        }
        Attenuator::BridgedTee { arm, bridge, shunt } => {
            // nodal equations for the middle node m and the output o, with 1 V at the input
            let (g, gb, gs, gl) = (1.0 / arm.0, 1.0 / bridge.0, 1.0 / shunt.0, 1.0 / load);
            let (a, b, c) = (2.0 * g + gs, -g, g);
            let (d, e, f) = (-g, g + gb + gl, gb);
            let det = a * e - b * d;
            let (m, o) = ((c * e - b * f) / det, (a * f - c * d) / det);
            (1.0 / (g * (1.0 - m) + gb * (1.0 - o)), o)
        }
    };
    (zin, 10.0 * ((1.0 / source) / (ratio * ratio / load)).log10())
}

// req: REQ_RUL_217
#[test]
fn req_rul_217_pi_and_tee_attenuator() {
    let fifty = Ohms(50.0);
    let Attenuator::Pi { shunt_in, series, shunt_out } = attenuator(AttenuatorKind::Pi, Decibels(10.0), fifty, fifty).unwrap() else { panic!("pi") };
    close(shunt_in.0, 96.248, 0.001);
    close(series.0, 71.151, 0.001);
    close(shunt_out.0, 96.248, 0.001);
    let Attenuator::Tee { series_in, shunt, series_out } = attenuator(AttenuatorKind::Tee, Decibels(10.0), fifty, fifty).unwrap() else { panic!("tee") };
    close(series_in.0, 25.975, 0.001);
    close(shunt.0, 35.136, 0.001);
    close(series_out.0, 25.975, 0.001);
    let Attenuator::BridgedTee { arm, bridge, shunt } = attenuator(AttenuatorKind::BridgedTee, Decibels(10.0), fifty, fifty).unwrap() else { panic!("bridged tee") };
    close(arm.0, 50.0, 1e-9);
    close(bridge.0, 108.114, 0.001);
    close(shunt.0, 23.124, 0.001);

    // every network, solved from its resistors, is matched and loses what was asked
    for db in [0.5, 3.0, 6.0, 20.0, 40.0] {
        for kind in [AttenuatorKind::Pi, AttenuatorKind::Tee, AttenuatorKind::BridgedTee] {
            let n = attenuator(kind, Decibels(db), Ohms(75.0), Ohms(75.0)).unwrap();
            let (zin, loss) = solve(n, 75.0, 75.0);
            close(zin, 75.0, 1e-6);
            close(loss, db, 1e-6);
        }
    }
    // pi and tee also match unequal impedances, above their least possible loss (5.72 dB here)
    for kind in [AttenuatorKind::Pi, AttenuatorKind::Tee] {
        for (z1, z2) in [(50.0, 75.0), (75.0, 50.0)] {
            let (zin, loss) = solve(attenuator(kind, Decibels(12.0), Ohms(z1), Ohms(z2)).unwrap(), z1, z2);
            close(zin, z1, 1e-6);
            close(loss, 12.0, 1e-6);
        }
        let e = attenuator(kind, Decibels(5.0), Ohms(50.0), Ohms(75.0)).unwrap_err();
        assert!(e.0.contains("5.72 dB"), "{}", e.0);
    }
    assert!(attenuator(AttenuatorKind::BridgedTee, Decibels(10.0), Ohms(50.0), Ohms(75.0)).is_err());
    for db in [0.0, -3.0, f64::NAN, 1e9] {
        assert!(attenuator(AttenuatorKind::Pi, Decibels(db), fifty, fifty).is_err(), "{db} dB");
    }
    assert!(attenuator(AttenuatorKind::Tee, Decibels(3.0), Ohms(0.0), fifty).is_err());
}

fn member(series: ESeries, value: f64) -> bool {
    (series.nearest(value).unwrap().nearest / value - 1.0).abs() < 1e-9
}

// req: REQ_RUL_217
#[test]
fn req_rul_217_regulator_divider_with_e_series() {
    // the series: sizes, the tabulated irregular values and the neighbours of a value
    for (series, count) in ESeries::ALL.into_iter().zip([3, 6, 12, 24, 48, 96, 192]) {
        assert_eq!(series.values_between(100.0, 999.0).len(), count, "{}", series.name());
    }
    assert!(member(ESeries::E24, 2_700.0) && member(ESeries::E24, 0.47) && !member(ESeries::E12, 9_100.0));
    assert!(member(ESeries::E192, 920.0) && member(ESeries::E96, 4_990.0) && member(ESeries::E48, 487.0));
    let n = ESeries::E24.nearest(5_000.0).unwrap();
    assert_eq!((n.below, n.nearest, n.above), (4_700.0, 5_100.0, 5_100.0));
    close(n.error_percent, 2.0, 1e-9);
    // across a decade, and an exact member
    assert_eq!(ESeries::E6.nearest(9_000.0).unwrap().above, 10_000.0);
    let exact = ESeries::E12.nearest(0.33).unwrap();
    assert_eq!((exact.below, exact.nearest, exact.above), (0.33, 0.33, 0.33));
    assert!(ESeries::E3.nearest(0.0).is_err() && ESeries::E3.nearest(f64::INFINITY).is_err());

    // feedback regulator: Vout = Vref (1 + top / bottom)
    let fb = Regulator::Feedback;
    close(regulator_output(fb, Volts(0.8), Ohms(31_600.0), Ohms(10_000.0)).unwrap().0, 3.328, 1e-9);
    // three-terminal (LM317): Vout = Vref (1 + bottom / top) + Iadj * bottom
    let lm317 = Regulator::ThreeTerminal { adjust_current: Amps(50e-6) };
    close(regulator_output(lm317, Volts(1.25), Ohms(240.0), Ohms(720.0)).unwrap().0, 5.036, 1e-9);

    // the designed pair is the best of every E96 pair in the range, checked exhaustively
    for (vref, target) in [(0.8, 3.3), (0.6, 1.8), (1.21, 12.0)] {
        let d = design_divider(fb, Volts(vref), Volts(target), ESeries::E96, None, None).unwrap();
        assert!(member(ESeries::E96, d.top.0) && member(ESeries::E96, d.bottom.0), "{d:?}");
        assert!((1_000.0..=100_000.0).contains(&d.bottom.0), "{d:?}");
        close(d.output.0, regulator_output(fb, Volts(vref), d.top, d.bottom).unwrap().0, 1e-12);
        close(d.error_percent, (d.output.0 / target - 1.0) * 100.0, 1e-9);
        let best = ESeries::E96
            .values_between(1_000.0, 100_000.0)
            .iter()
            .flat_map(|&b| ESeries::E96.values_between(100.0, 10e6).into_iter().map(move |t| (vref * (1.0 + t / b) / target - 1.0).abs() * 100.0))
            .fold(f64::INFINITY, f64::min);
        close(d.error_percent.abs(), best, 1e-9);
    }
    let d = design_divider(lm317, Volts(1.25), Volts(5.0), ESeries::E24, None, None).unwrap();
    assert!((100.0..=1_000.0).contains(&d.top.0) && d.error_percent.abs() < 1.0, "{d:?}");
    assert!(member(ESeries::E24, d.top.0) && member(ESeries::E24, d.bottom.0), "{d:?}");

    // one resistor fixed, even off the series: the other is chosen from it
    let d = design_divider(fb, Volts(0.8), Volts(3.31), ESeries::E96, None, Some(Ohms(10_000.0))).unwrap();
    assert_eq!((d.top.0, d.bottom.0), (31_600.0, 10_000.0));
    let d = design_divider(fb, Volts(0.8), Volts(3.3), ESeries::E96, Some(Ohms(31_250.0)), None).unwrap();
    assert_eq!((d.top.0, d.bottom.0), (31_250.0, 10_000.0));
    let d = design_divider(lm317, Volts(1.25), Volts(5.0), ESeries::E96, Some(Ohms(240.0)), None).unwrap();
    assert_eq!((d.top.0, d.bottom.0), (240.0, 715.0));

    assert!(design_divider(fb, Volts(0.8), Volts(0.8), ESeries::E96, None, None).is_err());
    assert!(design_divider(fb, Volts(0.0), Volts(3.3), ESeries::E96, None, None).is_err());
    assert!(design_divider(fb, Volts(0.8), Volts(3.3), ESeries::E96, Some(Ohms(1.0)), Some(Ohms(1.0))).is_err());
    assert!(regulator_output(fb, Volts(0.8), Ohms(1.0), Ohms(0.0)).is_err());
}

// req: REQ_RUL_217
#[test]
fn req_rul_217_colour_code_both_ways() {
    use Colour::*;
    let code = decode_colours(&[Yellow, Violet, Red, Gold]).unwrap();
    assert_eq!((code.ohms.0, code.tolerance_percent, code.tempco_ppm), (4_700.0, 5.0, None));
    let code = decode_colours(&[Yellow, White, White, Brown, Brown, Red]).unwrap();
    assert_eq!((code.ohms.0, code.tolerance_percent, code.tempco_ppm), (4_990.0, 1.0, Some(50)));
    assert_eq!(decode_colours(&[Brown, Black, Black]).unwrap().tolerance_percent, 20.0);
    assert_eq!(decode_colours(&[Yellow, Violet, Silver, Gold]).unwrap().ohms.0, 0.47);

    let encode = |ohms, tolerance, tempco, bands| encode_colours(Ohms(ohms), tolerance, tempco, bands);
    assert_eq!(encode(4_700.0, None, None, None).unwrap(), [Yellow, Violet, Red, Gold]);
    assert_eq!(encode(4_990.0, None, None, None).unwrap(), [Yellow, White, White, Brown, Brown]);
    assert_eq!(encode(4_700.0, Some(1.0), None, None).unwrap(), [Yellow, Violet, Black, Brown, Brown]);
    assert_eq!(encode(1_000_000.0, Some(20.0), None, None).unwrap(), [Brown, Black, Green]);
    assert_eq!(encode(10_000.0, Some(0.5), Some(25), None).unwrap(), [Brown, Black, Black, Red, Green, Yellow]);

    // every value of a series, over the whole multiplier range, reads back
    for (series, bands, tolerance) in [(ESeries::E24, 4, 5.0), (ESeries::E96, 5, 1.0)] {
        for value in series.values_between(1.0, 10e6) {
            let colours = encode(value, Some(tolerance), None, Some(bands)).unwrap();
            assert_eq!(colours.len(), bands);
            let back = decode_colours(&colours).unwrap();
            close(back.ohms.0 / value, 1.0, 1e-9);
            assert_eq!(back.tolerance_percent, tolerance);
        }
    }

    let e = encode(4_990.0, Some(5.0), None, Some(4)).unwrap_err();
    assert!(e.0.contains("5 kΩ"), "nearest writable value: {}", e.0);
    assert!(encode(4_700.0, Some(3.0), None, None).is_err());
    assert!(encode(4_700.0, Some(5.0), None, Some(3)).is_err());
    assert!(encode(4_700.0, None, Some(50), Some(5)).is_err());
    assert!(encode(4_700.0, None, Some(33), None).is_err());
    assert!(encode(4_700.0, None, None, Some(7)).is_err());
    assert!(encode(1e12, None, None, None).is_err());
    assert!(encode(0.0, None, None, None).is_err());
    assert!(decode_colours(&[Red, Red]).is_err());
    assert!(decode_colours(&[Gold, Red, Red, Gold]).is_err());
    assert!(decode_colours(&[Red, Red, Red, White]).is_err());
    assert_eq!(Colour::parse("Gray"), Some(Grey));
    assert_eq!(Colour::parse("purple"), Some(Violet));
    assert_eq!(Colour::parse("mauve"), None);
}

// req: REQ_RUL_217
#[test]
fn req_rul_217_cable_size_and_galvanic_pair() {
    let at = |spec| cable(spec, 3.0, Celsius(20.0)).unwrap();
    let c = at(CableSpec::Gauge(Awg::parse("14").unwrap()));
    close(c.diameter as f64, 1_627_700.0, 500.0);
    close(c.area.0, 2.0809, 0.001);
    close(c.resistance_per_metre.0, 8.286e-3, 1e-5);
    close(c.current.0, 6.243, 0.002);
    assert_eq!(c.gauge, Some(Awg(14)));
    let big = at(CableSpec::Gauge(Awg::parse("4/0").unwrap()));
    close(big.diameter as f64, 11_684_000.0, 500.0);
    close(big.area.0, 107.22, 0.01);
    assert_eq!(Awg::parse("0000"), Some(Awg(-3)));
    assert_eq!(Awg::parse("AWG 2/0"), Some(Awg(-1)));
    assert_eq!(Awg(-3).to_string(), "AWG 4/0");
    assert!(Awg::parse("41").is_none() && Awg::parse("5/0").is_none() && Awg::parse("thick").is_none());

    // from an area, a resistance or a current: the thinnest gauge that is at least as large
    assert_eq!(at(CableSpec::Area(Area(2.5))).gauge, Some(Awg(13)));
    assert_eq!(at(CableSpec::ResistancePerMetre(c.resistance_per_metre)).gauge, Some(Awg(14)));
    close(at(CableSpec::ResistancePerMetre(c.resistance_per_metre)).area.0, c.area.0, 1e-9);
    let ten = at(CableSpec::Current(Amps(10.0)));
    close(ten.area.0, 10.0 / 3.0, 1e-9);
    assert_eq!(ten.gauge, Some(Awg(11)));
    assert_eq!(at(CableSpec::Area(Area(150.0))).gauge, None);
    for n in -3..=40 {
        assert_eq!(at(CableSpec::Area(Awg(n).area())).gauge, Some(Awg(n)));
    }
    // warm copper resists more
    let warm = cable(CableSpec::Gauge(Awg(14)), 3.0, Celsius(70.0)).unwrap();
    close(warm.resistance_per_metre.0 / c.resistance_per_metre.0, 1.196_5, 1e-9);
    assert!(cable(CableSpec::Area(Area(0.0)), 3.0, Celsius(20.0)).is_err());
    assert!(cable(CableSpec::Gauge(Awg(99)), 3.0, Celsius(20.0)).is_err());
    assert!(cable(CableSpec::Current(Amps(1.0)), 0.0, Celsius(20.0)).is_err());
    assert!(cable(CableSpec::Gauge(Awg(14)), 3.0, Celsius(-300.0)).is_err());

    let data = GalvanicData::builtin();
    let pair = data.pair("copper", "aluminium").unwrap();
    assert_eq!((pair.anode.id.as_str(), pair.cathode.id.as_str()), ("aluminium", "copper"));
    close(pair.difference.0, 0.55, 1e-12);
    assert!(Environment::ALL.iter().all(|&e| !pair.acceptable(e)));
    // order does not matter
    assert_eq!(data.pair("aluminium", "copper").unwrap(), pair);
    let solder = data.pair("copper", "tin_lead_solder").unwrap();
    close(solder.difference.0, 0.30, 1e-12);
    assert!(!solder.acceptable(Environment::Normal) && solder.acceptable(Environment::Controlled));
    // a difference equal to the limit is within it
    let tin = data.pair("copper", "tin").unwrap();
    assert!(tin.acceptable(Environment::Normal) && !tin.acceptable(Environment::Harsh));
    assert!(data.pair("gold", "gold").unwrap().acceptable(Environment::Harsh));
    let e = data.pair("copper", "unobtainium").unwrap_err();
    assert!(e.0.contains("unobtainium") && e.0.contains("aluminium"), "{}", e.0);

    let e = GalvanicData::parse("[limits_mv]\nharsh = 1\n", "own.toml").unwrap_err();
    assert!(e.0.contains("own.toml") && e.0.contains("normal"), "{}", e.0);
    let e = GalvanicData::parse("[limits_mv]\nharsh=1\nnormal=2\ncontrolled=3\n[metals.x]\nname='x'\n", "own.toml").unwrap_err();
    assert!(e.0.contains("anodic_mv"), "{}", e.0);
}
