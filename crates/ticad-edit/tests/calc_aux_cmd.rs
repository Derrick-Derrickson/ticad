//! The `calc.delay_wavelength` and auxiliary calculator commands (T3.052, REQ_RUL_216,
//! REQ_RUL_217): typed parameters, replies, refusals, the palette and the same reply from the
//! registry, tl and MCP.

use std::path::PathBuf;

use ticad_edit::palette::search_specs;
use ticad_edit::{ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
)
"#;

/// A temporary directory holding one board, removed on drop.
struct TempBoard(PathBuf);

impl TempBoard {
    fn new(tag: &str) -> TempBoard {
        let dir = std::env::temp_dir().join(format!("ticad-calc-aux-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("aux.kicad_pcb"), BOARD).unwrap();
        TempBoard(dir)
    }

    fn parity(&self, id: &str, params: Params) -> String {
        ticad_testkit::parity_reply_run(&ticad_testkit::standard_registry, &self.0.join("aux.kicad_pcb"), &[], id, params)
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn params(list: &[(&str, &str)]) -> Params {
    list.iter().fold(Params::new(), |p, (k, v)| p.text(k, v))
}

fn run(r: &Registry, id: &str, list: &[(&str, &str)]) -> Reply {
    r.invoke(&mut Engine::new(), id, params(list))
}

fn ok(r: &Registry, id: &str, list: &[(&str, &str)], needles: &[&str]) {
    let reply = run(r, id, list);
    assert!(!reply.is_error, "{id} {list:?}: {}", reply.text);
    for needle in needles {
        assert!(reply.text.contains(needle), "{id} {list:?}: '{needle}' missing in {}", reply.text);
    }
}

fn refused(r: &Registry, id: &str, list: &[(&str, &str)], needle: &str) {
    let reply = run(r, id, list);
    assert!(reply.is_error && reply.text.contains(needle), "{id} {list:?}: {}", reply.text);
}

fn registered(r: &Registry, id: &str, search: &str, types: &[(&str, ParamType)]) {
    let spec = r.get(id).unwrap_or_else(|| panic!("{id} not registered"));
    assert!(spec.read_only, "{id}");
    for (name, ty) in types {
        let p = spec.params.iter().find(|p| p.name == *name).unwrap_or_else(|| panic!("{id} {name}"));
        assert_eq!(p.ty, *ty, "{id} {name}");
    }
    assert!(search_specs(r, search).iter().any(|(s, _)| s.id == id), "{id} not found by '{search}'");
}

// req: REQ_RUL_216
#[test]
fn req_rul_216_delay_wavelength_command_converts_each_way() {
    let r = ticad_edit::commands::registry();
    let id = "calc.delay_wavelength";
    registered(&r, id, "wavelength", &[("er", ParamType::Num), ("length", ParamType::Length), ("wavelength", ParamType::Length)]);
    ok(&r, id, &[("er", "4"), ("length", "149.896229mm")], &["149.90 mm/ns", "delay 1 ns"]);
    ok(&r, id, &[("er", "4"), ("delay", "1000")], &["length 149.896", "delay 1 ns"]);
    ok(&r, id, &[("er", "1"), ("frequency", "1000")], &["frequency 1 GHz", "wavelength 299.79", "period 1 ns"]);
    ok(&r, id, &[("er", "4"), ("wavelength", "149.896229mm")], &["frequency 1 GHz"]);
    ok(&r, id, &[("er", "4"), ("length", "149.896229mm"), ("frequency", "500")], &["0.5000 wavelengths (180.0°)"]);

    refused(&r, id, &[("length", "1mm")], "er");
    refused(&r, id, &[("er", "4")], "frequency");
    refused(&r, id, &[("er", "0.5"), ("length", "1mm")], "at least 1");
    refused(&r, id, &[("er", "4"), ("length", "1mm"), ("delay", "1")], "not both");
    refused(&r, id, &[("er", "4"), ("frequency", "1"), ("wavelength", "1mm")], "not both");

    let board = TempBoard::new("wave");
    let reply = board.parity(id, params(&[("er", "4"), ("length", "149.896229mm")]));
    assert!(reply.contains("delay 1 ns"), "{reply}");
}

// req: REQ_RUL_217
#[test]
fn req_rul_217_auxiliary_commands_take_typed_parameters() {
    let r = ticad_edit::commands::registry();
    let board = TempBoard::new("aux");

    let id = "calc.attenuator";
    registered(&r, id, "attenuator", &[("attenuation", ParamType::Num), ("zin", ParamType::Num)]);
    ok(&r, id, &[("attenuation", "10")], &["input shunt 96.25 Ω", "series 71.15 Ω"]);
    ok(&r, id, &[("attenuation", "10"), ("type", "tee")], &["shunt 35.14 Ω"]);
    ok(&r, id, &[("attenuation", "10"), ("type", "bridged_tee")], &["bridge 108.1 Ω"]);
    refused(&r, id, &[("attenuation", "3"), ("zout", "75")], "more than");
    refused(&r, id, &[("attenuation", "3"), ("type", "star")], "bridged_tee");
    assert!(board.parity(id, params(&[("attenuation", "10")])).contains("71.15 Ω"));

    let id = "calc.regulator";
    registered(&r, id, "regulator", &[("vref", ParamType::Num), ("vout", ParamType::Num), ("series", ParamType::Text)]);
    ok(&r, id, &[("vref", "0.8"), ("vout", "3.31"), ("bottom", "10000")], &["top 31.6 kΩ, bottom 10 kΩ (e96)", "output 3.328 V"]);
    ok(&r, id, &[("vref", "0.8"), ("top", "31600"), ("bottom", "10000")], &["output 3.328 V"]);
    ok(&r, id, &[("vref", "1.25"), ("type", "three_terminal"), ("top", "240"), ("bottom", "720")], &["output 5.036 V", "Iadj 50 µA"]);
    refused(&r, id, &[("vref", "0.8")], "vout=");
    refused(&r, id, &[("vref", "0.8"), ("vout", "3"), ("top", "1"), ("bottom", "1")], "leave vout= out");
    refused(&r, id, &[("vref", "0.8"), ("vout", "3"), ("iadj", "50")], "three_terminal");
    refused(&r, id, &[("vref", "0.8"), ("vout", "3"), ("series", "e7")], "e192");
    let reply = board.parity(id, params(&[("vref", "0.8"), ("vout", "3.3")]));
    assert!(reply.contains("(e96)") && reply.contains("from 3.3 V"), "{reply}");

    let id = "calc.e_series";
    registered(&r, id, "nearest", &[("value", ParamType::Num)]);
    ok(&r, id, &[("value", "5000")], &["nearest to 5000 is 5100", "below 4700"]);
    ok(&r, id, &[("value", "5000"), ("series", "e96")], &["is 4990"]);
    refused(&r, id, &[("value", "-1")], "above zero");
    assert!(board.parity(id, params(&[("value", "5000")])).contains("5100"));

    let id = "calc.colour_code";
    registered(&r, id, "color", &[("bands", ParamType::TextList), ("value", ParamType::Num), ("count", ParamType::Int)]);
    ok(&r, id, &[("bands", "yellow,violet,red,gold")], &["4.7 kΩ ± 5 %"]);
    ok(&r, id, &[("value", "4990")], &["yellow, white, white, brown, brown: 4.99 kΩ ± 1 %"]);
    ok(&r, id, &[("value", "1000000"), ("tolerance", "1"), ("tempco", "50")], &["1 MΩ", "50 ppm/K"]);
    refused(&r, id, &[], "bands=");
    refused(&r, id, &[("bands", "red,mauve,red")], "mauve");
    refused(&r, id, &[("bands", "red,red,red"), ("tolerance", "1")], "value=");
    refused(&r, id, &[("value", "4990"), ("count", "-1")], "3 to 6");
    assert!(board.parity(id, params(&[("bands", "brown,black,orange,gold")])).contains("10 kΩ"));

    let id = "calc.cable_size";
    registered(&r, id, "cable", &[("gauge", ParamType::Text), ("area", ParamType::Num), ("length", ParamType::Length)]);
    ok(&r, id, &[("gauge", "14")], &["AWG 14: diameter 1.6277", "2.0809 mm²", "8.285 mΩ/m", "current 6.243 A"]);
    ok(&r, id, &[("current", "10"), ("length", "2000mm")], &["AWG 11", "at 10 A", "voltage drop"]);
    ok(&r, id, &[("area", "2.5")], &["AWG 13"]);
    ok(&r, id, &[("resistance", "8.286")], &["AWG 14"]);
    refused(&r, id, &[], "one of");
    refused(&r, id, &[("gauge", "14"), ("area", "1")], "one of");
    refused(&r, id, &[("gauge", "99")], "4/0");
    assert!(board.parity(id, params(&[("gauge", "4/0")])).contains("AWG 4/0"));

    let id = "calc.galvanic";
    registered(&r, id, "galvanic", &[("metal", ParamType::Text), ("other", ParamType::Text)]);
    ok(&r, id, &[("metal", "copper"), ("other", "aluminium")], &["anode: aluminium", "550 mV", "controlled environment: not acceptable (limit 500 mV)"]);
    ok(&r, id, &[("metal", "tin"), ("other", "copper"), ("environment", "normal")], &["normal environment: acceptable"]);
    ok(&r, id, &[("metal", "gold"), ("other", "gold")], &["difference 0 mV"]);
    refused(&r, id, &[("metal", "copper"), ("other", "kryptonite")], "kryptonite");
    refused(&r, id, &[("metal", "copper"), ("other", "tin"), ("environment", "space")], "controlled");
    assert!(board.parity(id, params(&[("metal", "copper"), ("other", "tin")])).contains("250 mV"));
}
