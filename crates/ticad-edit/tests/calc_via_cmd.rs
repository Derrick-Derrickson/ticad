//! The `calc.via` command (T3.050, REQ_RUL_210): typed parameters, sources in the reply, the
//! pre-fill from a selected via and the same reply from the registry, tl and MCP.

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
  (net 1 "SIG")
  (via (at 10 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "11111111-1111-4111-8111-111111111111"))
  (via (at 20 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "22222222-2222-4222-8222-222222222222"))
)
"#;
const SMALL: &str = "11111111-1111-4111-8111-111111111111";
const LARGE: &str = "22222222-2222-4222-8222-222222222222";

/// The board in a temporary directory, removed on drop.
struct Fixture {
    dir: PathBuf,
    board: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("ticad-calc-via-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let board = dir.join("via.kicad_pcb");
        std::fs::write(&board, BOARD).unwrap();
        Fixture { dir, board }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn run(r: &Registry, e: &mut Engine, params: &[(&str, &str)]) -> Reply {
    let p = params.iter().fold(Params::new(), |p, (k, v)| p.text(k, v));
    r.invoke(e, "calc.via", p)
}

fn ok(r: &Registry, e: &mut Engine, params: &[(&str, &str)]) -> String {
    let reply = run(r, e, params);
    assert!(!reply.is_error, "{params:?}: {}", reply.text);
    reply.text
}

fn refused(r: &Registry, e: &mut Engine, params: &[(&str, &str)], needle: &str) {
    let reply = run(r, e, params);
    assert!(reply.is_error && reply.text.contains(needle), "{params:?}: {}", reply.text);
}

const SIZES: [(&str, &str); 4] = [("drill", "0.3mm"), ("pad", "0.6mm"), ("antipad", "1mm"), ("length", "1.6mm")];

// req: REQ_RUL_210
#[test]
fn req_rul_210_via_command_takes_typed_parameters_and_names_its_sources() {
    let r = ticad_edit::commands::registry();
    let spec = r.get("calc.via").expect("registered");
    assert!(spec.read_only);
    let ty = |name: &str| spec.params.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).ty;
    for length in ["drill", "plating", "pad", "antipad", "length"] {
        assert_eq!(ty(length), ParamType::Length, "{length}");
    }
    assert_eq!(ty("er"), ParamType::Num);
    assert!(search_specs(&r, "via calculator").iter().any(|(s, _)| s.id == "calc.via"));

    // no board is needed when the sizes are given
    let mut e = Engine::new();
    let text = ok(&r, &mut e, &SIZES);
    for needle in [
        "plating 0.025",
        "er 4.5",
        "resistance 1.144 mΩ at 35 °C",
        "IEC 60028",
        "current 951",
        "IPC-2221",
        "thermal resistance 156.3 K/W",
        "capacitance 0.5995 pF",
        "Johnson and Graham",
        "inductance 1.299 nH",
    ] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    refused(&r, &mut e, &[], "drill=, pad=, antipad=, length=");
    refused(&r, &mut e, &[("drill", "0.3mm"), ("pad", "0.6mm")], "antipad=, length=");
    refused(&r, &mut e, &[SIZES[0], SIZES[1], ("antipad", "0.5mm"), SIZES[3]], "anti-pad");
    refused(&r, &mut e, &[("via", SMALL)], "no via");
}

// req: REQ_RUL_210
#[test]
fn req_rul_210_via_command_prefills_from_selected_via() {
    let fixture = Fixture::new("select");
    let r = ticad_edit::commands::registry();
    let mut e = Engine::new();
    e.open(&fixture.board).unwrap();

    refused(&r, &mut e, &[], "select a via");
    r.selection().replace([SMALL.to_owned()]);
    let text = ok(&r, &mut e, &[]);
    for needle in ["drill 0.3", "pad 0.6", "anti-pad 1.0", "plating 0.025", SMALL, "0.2", "clearance", "capacitance"] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    // a given parameter replaces the via's, the rest stay
    let thick = ok(&r, &mut e, &[("plating", "0.05mm"), ("antipad", "1.4mm")]);
    assert!(thick.contains("plating 0.05") && thick.contains("anti-pad 1.4") && thick.contains("drill 0.3"), "{thick}");
    assert!(!thick.contains("clearance"), "{thick}");

    // two vias: ambiguous, until one is named
    r.selection().replace([SMALL.to_owned(), LARGE.to_owned()]);
    refused(&r, &mut e, &[], "2 vias are selected");
    let large = ok(&r, &mut e, &[("via", LARGE)]);
    assert!(large.contains("drill 0.4") && large.contains("pad 0.8"), "{large}");
    refused(&r, &mut e, &[("via", "nothing")], "no via");

    // the same reply from the registry, tl and MCP
    let select = format!("select.set {SMALL}");
    let reply = ticad_testkit::parity_reply_run(
        &ticad_testkit::standard_registry,
        &fixture.board,
        &[&select],
        "calc.via",
        Params::new(),
    );
    assert!(reply.contains("drill 0.3") && reply.contains(SMALL), "{reply}");
}
