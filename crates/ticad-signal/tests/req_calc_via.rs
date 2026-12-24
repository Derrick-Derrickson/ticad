//! Via properties calculator (T3.050, REQ_RUL_210).

use ticad_model::padstack::{LayerExtra, LayerShape};
use ticad_model::{Board, LayerId, PadShape};
use ticad_signal::calc::current::ChartData;
use ticad_signal::calc::via::{from_via, properties, AntiPadSource, ViaGeometry};
use ticad_signal::calc::{Celsius, Rise};

fn close(got: f64, want: f64, tolerance: f64) {
    assert!((got - want).abs() <= tolerance, "got {got}, want {want} +- {tolerance}");
}

/// 0.3 mm finished hole, 25 um plating, 0.6 mm pad in a 1 mm anti-pad, 1.6 mm barrel in FR4.
fn via() -> ViaGeometry {
    ViaGeometry {
        drill: 300_000,
        plating: 25_000,
        pad: 600_000,
        anti_pad: 1_000_000,
        length: 1_600_000,
        er: 4.5,
    }
}

fn of(g: &ViaGeometry, rise: f64, at: f64) -> ticad_signal::calc::via::ViaProperties {
    properties(&ChartData::builtin(), g, Rise(rise), Celsius(at)).unwrap()
}

// req: REQ_RUL_210
#[test]
fn req_rul_210_via_resistance_and_current_capacity() {
    let p = of(&via(), 10.0, 20.0);
    // The barrel is an annulus: pi * (0.3 + 0.025) * 0.025 mm2.
    close(p.area.0, 0.025_525_4, 1e-6);
    // 1.724e-8 ohm m * 1.6 mm / 0.0255254 mm2
    close(p.resistance.0, 1.080_65e-3, 1e-7);
    // IPC-2221 inner conductor: 0.024 * 10^0.44 * 39.565^0.725 (mil2)
    close(p.current.0, 0.9512, 0.001);

    // a hot via is more resistive (0.393 % per degC) and a larger rise carries more
    let hot = of(&via(), 20.0, 45.0);
    close(hot.resistance.0 / p.resistance.0, 1.098_25, 1e-6);
    close(hot.current.0 / p.current.0, 2f64.powf(0.44), 1e-6);

    // thicker plating: less resistance, more current
    let thick = of(&ViaGeometry { plating: 50_000, ..via() }, 10.0, 20.0);
    assert!(thick.resistance < p.resistance && thick.current > p.current);

    // outside the chart the result is still given, and says so
    let far = of(&via(), 500.0, 20.0);
    assert!(far.notes.iter().any(|n| n.contains("chart")), "{:?}", far.notes);
    assert!(p.notes.is_empty(), "{:?}", p.notes);

    let data = ChartData::builtin();
    let refused = |g: ViaGeometry, rise: f64, needle: &str| {
        let e = properties(&data, &g, Rise(rise), Celsius(20.0)).unwrap_err();
        assert!(e.0.contains(needle), "{needle}: {}", e.0);
    };
    refused(ViaGeometry { drill: 0, ..via() }, 10.0, "drill");
    refused(ViaGeometry { plating: -1, ..via() }, 10.0, "plating");
    refused(ViaGeometry { pad: 300_000, ..via() }, 10.0, "pad");
    refused(ViaGeometry { anti_pad: 600_000, ..via() }, 10.0, "anti-pad");
    refused(ViaGeometry { length: 0, ..via() }, 10.0, "length");
    refused(ViaGeometry { er: 0.5, ..via() }, 10.0, "dielectric");
    refused(ViaGeometry { er: f64::NAN, ..via() }, 10.0, "dielectric");
    refused(via(), 0.0, "rise");
    assert!(properties(&data, &via(), Rise(10.0), Celsius(-300.0)).is_err());
}

// req: REQ_RUL_210
#[test]
fn req_rul_210_via_thermal_resistance_capacitance_inductance() {
    let p = of(&via(), 10.0, 20.0);
    // 1.6 mm / (401 W/(m K) * 0.0255254 mm2)
    close(p.thermal_resistance.0, 156.32, 0.01);
    // 1.41 * 4.5 * (1.6 / 25.4) in * 0.6 / (1.0 - 0.6) pF
    close(p.capacitance.0, 0.599_53e-12, 1e-16);
    // 5.08 * (1.6 / 25.4) in * (ln(4 * 1.6 / 0.3) + 1) nH
    close(p.inductance.0, 1.299_29e-9, 1e-13);
    assert_eq!(p.capacitance.to_string(), "0.5995 pF");
    assert_eq!(p.inductance.to_string(), "1.299 nH");
    assert_eq!(p.thermal_resistance.to_string(), "156.3 K/W");

    let wide = of(&ViaGeometry { anti_pad: 1_400_000, ..via() }, 10.0, 20.0);
    close(wide.capacitance.0, p.capacitance.0 / 2.0, 1e-18);
    let short = of(&ViaGeometry { length: 800_000, ..via() }, 10.0, 20.0);
    close(short.thermal_resistance.0, p.thermal_resistance.0 / 2.0, 1e-9);
    assert!(short.inductance.0 < p.inductance.0 / 2.0);

    // the inductance formula has no answer for a barrel far shorter than it is wide
    let stub = ViaGeometry { drill: 2_000_000, pad: 2_500_000, anti_pad: 3_000_000, length: 100_000, ..via() };
    let e = properties(&ChartData::builtin(), &stub, Rise(10.0), Celsius(20.0)).unwrap_err();
    assert!(e.0.contains("inductance"), "{}", e.0);
}

/// Four layers of the default stack (35 um copper, 480 um of er 4.5 between them), a through via
/// and a blind via on net SIG, and a GND zone with 0.5 mm clearance around the point (30, 0).
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "GND")
  (via (at 10 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v-1"))
  (via blind (at 20 0) (size 0.5) (drill 0.2) (layers "F.Cu" "In1.Cu") (net 1) (uuid "v-2"))
  (via (at 30 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v-3"))
  (zone (net 2) (net_name "GND") (layer "In2.Cu") (uuid "z-1") (hatch edge 0.5)
    (connect_pads (clearance 0.5)) (min_thickness 0.25)
    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 25 -5) (xy 35 -5) (xy 35 5) (xy 25 5))))
)
"#;

fn board() -> Board {
    let dir = std::env::temp_dir().join(format!("ticad-sig-calc-via-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("via.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let loaded = ticad_model::load(&path);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap().0
}

// req: REQ_RUL_210
#[test]
fn req_rul_210_defaults_from_selected_via() {
    let mut b = board();
    let p = from_via(&b, "v-1").expect("v-1 is a via");
    let through = 35_000 + 3 * 480_000 + 2 * 35_000;
    assert_eq!(
        p.geometry,
        ViaGeometry { drill: 300_000, plating: 25_000, pad: 600_000, anti_pad: 1_000_000, length: through, er: 4.5 }
    );
    // No anti-pad on the via and no zone around it: the pad plus the 0.2 mm board clearance.
    assert_eq!(p.anti_pad_from, AntiPadSource::Clearance(200_000));

    // a blind via spans one dielectric only
    let blind = from_via(&b, "v-2").unwrap().geometry;
    assert_eq!((blind.drill, blind.pad, blind.length), (200_000, 500_000, 515_000));

    // a zone of another net around the via keeps its own, larger, clearance
    let planed = from_via(&b, "v-3").unwrap();
    assert_eq!(planed.geometry.anti_pad, 600_000 + 2 * 500_000);
    assert_eq!(planed.anti_pad_from, AntiPadSource::Clearance(500_000));

    // the stack's plating and an anti-pad set on the via win
    b.stack.via_plating = 20_000;
    let shape = LayerShape { shape: PadShape::Circle, size: (1_200_000, 1_200_000) };
    let id = b.vias.by_uuid("v-1").unwrap();
    b.vias.get_mut(id).unwrap().padstack.extra =
        vec![(LayerId::inner(1), LayerExtra { anti_pad: Some(shape), ..LayerExtra::default() })];
    let set = from_via(&b, "v-1").unwrap();
    assert_eq!((set.geometry.plating, set.geometry.anti_pad), (20_000, 1_200_000));
    assert_eq!(set.anti_pad_from, AntiPadSource::Padstack);

    // and the preset is a complete set of inputs
    assert!(properties(&ChartData::builtin(), &set.geometry, Rise(10.0), Celsius(25.0)).is_ok());
    assert!(from_via(&b, "z-1").is_none());
}
