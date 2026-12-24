//! The `calc.track_current` and `calc.fusing_current` commands (T3.049, REQ_RUL_209, REQ_RUL_214):
//! typed parameters, replies, refusals and the palette. No board is needed.

use ticad_edit::palette::search_specs;
use ticad_edit::{ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

fn run(r: &Registry, id: &str, params: &[(&str, &str)]) -> Reply {
    let p = params.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
    r.invoke(&mut Engine::new(), id, p)
}

fn ok(r: &Registry, id: &str, params: &[(&str, &str)]) -> String {
    let reply = run(r, id, params);
    assert!(!reply.is_error, "{id} {params:?}: {}", reply.text);
    reply.text
}

fn refused(r: &Registry, id: &str, params: &[(&str, &str)], needle: &str) {
    let reply = run(r, id, params);
    assert!(reply.is_error && reply.text.contains(needle), "{id} {params:?}: {}", reply.text);
}

// req: REQ_RUL_209
#[test]
fn req_rul_209_track_current_command_takes_typed_parameters() {
    let r = ticad_edit::commands::registry();
    let spec = r.get("calc.track_current").expect("registered");
    assert!(spec.read_only);
    let ty = |name: &str| spec.params.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).ty;
    assert_eq!(ty("current"), ParamType::Num);
    assert_eq!(ty("width"), ParamType::Length);
    assert_eq!(ty("length"), ParamType::Length);
    assert_eq!(ty("thickness"), ParamType::Length);
    assert!(search_specs(&r, "track current").iter().any(|(s, _)| s.id == "calc.track_current"));

    let width = ok(&r, "calc.track_current", &[("current", "1"), ("length", "100mm")]);
    for needle in ["IPC-2221", "external", "width 0.300", "resistance", "voltage drop", "power loss"] {
        assert!(width.contains(needle), "{needle} missing in {width}");
    }
    let inner = ok(&r, "calc.track_current", &[("current", "1"), ("conductor", "internal")]);
    assert!(inner.contains("width 0.781") && !inner.contains("resistance"), "{inner}");
    let amps = ok(&r, "calc.track_current", &[("width", "0.3004mm"), ("method", "ipc2152")]);
    assert!(amps.contains("IPC-2152") && amps.contains("current 1.0"), "{amps}");

    refused(&r, "calc.track_current", &[], "current");
    refused(&r, "calc.track_current", &[("current", "1"), ("width", "1mm")], "not both");
    refused(&r, "calc.track_current", &[("current", "-1")], "current");
    refused(&r, "calc.track_current", &[("current", "1"), ("method", "guess")], "ipc2221");
    refused(&r, "calc.track_current", &[("current", "1"), ("conductor", "middle")], "external");
}

// req: REQ_RUL_214
#[test]
fn req_rul_214_fusing_current_command_reports_current_and_time() {
    let r = ticad_edit::commands::registry();
    let spec = r.get("calc.fusing_current").expect("registered");
    assert!(spec.read_only);
    assert!(search_specs(&r, "fusing").iter().any(|(s, _)| s.id == "calc.fusing_current"));

    let i = ok(&r, "calc.fusing_current", &[("width", "1mm")]);
    assert!(i.contains("Onderdonk") && i.contains("10.11 A") && i.contains("1 s"), "{i}");
    let t = ok(&r, "calc.fusing_current", &[("width", "1mm"), ("current", "20.21")]);
    assert!(t.contains("250") && t.contains("ms"), "{t}");

    refused(&r, "calc.fusing_current", &[], "width");
    refused(&r, "calc.fusing_current", &[("width", "1mm"), ("time", "1"), ("current", "5")], "not both");
}
