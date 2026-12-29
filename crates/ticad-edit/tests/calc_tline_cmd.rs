//! The `calc.tline` command (T3.110, REQ_RUL_211): typed parameters, analysis and synthesis
//! replies, inputs from the board's stack, and the same reply from the registry, tl and MCP.

use std::path::PathBuf;

use ticad_edit::palette::search_specs;
use ticad_edit::{ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

/// Four layers of the default stack (10 um mask, 35 um copper, 480 um of er 4.5 between them),
/// In1.Cu and B.Cu planes.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" power) (6 "In2.Cu" signal) (2 "B.Cu" power) (44 "Edge.Cuts" user))
  (net 0 "")
)
"#;

struct Fixture {
    dir: PathBuf,
    board: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("ticad-calc-tline-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let board = dir.join("tline.kicad_pcb");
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
    r.invoke(e, "calc.tline", p)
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

// req: REQ_RUL_211
#[test]
fn req_rul_211_tline_command_takes_typed_parameters() {
    let r = ticad_edit::commands::registry();
    let spec = r.get("calc.tline").expect("registered");
    assert!(spec.read_only);
    let ty = |name: &str| spec.params.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).ty;
    for length in ["width", "gap", "height", "height2", "thickness", "cover", "mask"] {
        assert_eq!(ty(length), ParamType::Length, "{length}");
    }
    for number in ["er", "er2", "tand", "cover_er", "mask_er", "frequency", "target"] {
        assert_eq!(ty(number), ParamType::Num, "{number}");
    }
    assert!(search_specs(&r, "transmission line").iter().any(|(s, _)| s.id == "calc.tline"));
    assert!(search_specs(&r, "stripline").iter().any(|(s, _)| s.id == "calc.tline"));

    // no board is needed when the inputs are given
    let mut e = Engine::new();
    let micro = [("width", "3.91mm"), ("height", "1.27mm"), ("er", "2.2"), ("frequency", "10000")];
    let text = ok(&r, &mut e, &micro);
    for needle in ["microstrip", "impedance 49.", "effective dielectric constant 1.8", "ps/mm", "conductor", "dielectric", "dB/m", "10 GHz"] {
        assert!(text.contains(needle), "{needle} missing in {text}");
    }
    let pair = ok(&r, &mut e, &[("structure", "coupled_stripline"), ("width", "0.12mm"), ("gap", "0.2mm"), ("height", "0.2mm")]);
    assert!(pair.contains("differential impedance") && pair.contains("gap 0.2"), "{pair}");

    let solved = ok(&r, &mut e, &[("target", "50"), ("height", "1.27mm"), ("er", "2.2")]);
    assert!(solved.contains("solved width 3.") && solved.contains("impedance 50 Ω"), "{solved}");
    let gap = ok(
        &r,
        &mut e,
        &[("structure", "coupled_microstrip"), ("target", "90"), ("solve", "gap"), ("width", "0.3mm"), ("height", "0.2mm")],
    );
    assert!(gap.contains("solved gap") && gap.contains("impedance 90 Ω"), "{gap}");

    // a result outside the model's validity says so
    let wide = ok(&r, &mut e, &[("structure", "coupled_microstrip"), ("width", "3mm"), ("gap", "0.2mm"), ("height", "0.2mm")]);
    assert!(wide.contains("validity range") && wide.contains("width"), "{wide}");

    refused(&r, &mut e, &[], "height=");
    refused(&r, &mut e, &[("height", "0.2mm")], "width=");
    refused(&r, &mut e, &[("structure", "coax"), ("width", "1mm"), ("height", "1mm")], "microstrip");
    refused(&r, &mut e, &[("structure", "cpwg"), ("width", "1mm"), ("height", "1mm")], "gap=");
    refused(&r, &mut e, &[("width", "1mm"), ("height", "1mm"), ("gap", "1mm")], "no gap");
    refused(&r, &mut e, &[("width", "1mm"), ("height", "1mm"), ("height2", "1mm")], "stripline");
    refused(&r, &mut e, &[("structure", "stripline"), ("width", "1mm"), ("height", "1mm"), ("mask", "0.01mm")], "microstrip");
    refused(&r, &mut e, &[("width", "1mm"), ("height", "1mm"), ("target", "50")], "not both");
    refused(&r, &mut e, &[("height", "1mm"), ("target", "50"), ("solve", "gap"), ("width", "1mm")], "no gap");
    refused(&r, &mut e, &[("height", "1mm"), ("target", "5000")], "no width");
    refused(&r, &mut e, &[("from_stack", "F.Cu"), ("width", "1mm")], "open a board");
}

// req: REQ_RUL_211
#[test]
fn req_rul_211_tline_command_prefills_from_stack_layer() {
    let fixture = Fixture::new("stack");
    let r = ticad_edit::commands::registry();
    let mut e = Engine::new();
    e.open(&fixture.board).unwrap();

    let top = ok(&r, &mut e, &[("from_stack", "F.Cu"), ("width", "0.9mm")]);
    for needle in ["from layer F.Cu", "height 0.48", "er 4.5", "copper 0.035", "mask 0.01", "tan δ 0.02"] {
        assert!(top.contains(needle), "{needle} missing in {top}");
    }
    let inner = ok(&r, &mut e, &[("structure", "stripline"), ("from_stack", "In2.Cu"), ("target", "50")]);
    assert!(inner.contains("height 0.48") && inner.contains("height above 0.48"), "{inner}");
    // a given input replaces the stack's
    let thick = ok(&r, &mut e, &[("from_stack", "L1"), ("width", "0.9mm"), ("height", "0.2mm"), ("er", "3")]);
    assert!(thick.contains("height 0.2") && thick.contains("er 3") && thick.contains("mask 0.01"), "{thick}");

    refused(&r, &mut e, &[("from_stack", "F.SilkS"), ("width", "1mm")], "not a copper layer");
    refused(&r, &mut e, &[("from_stack", "nowhere"), ("width", "1mm")], "unknown layer");
    refused(&r, &mut e, &[("structure", "stripline"), ("from_stack", "F.Cu"), ("width", "1mm")], "both sides");

    // the same reply from the registry, tl and MCP
    let reply = ticad_testkit::parity_reply_run(
        &ticad_testkit::standard_registry,
        &fixture.board,
        &[],
        "calc.tline",
        Params::new().text("from_stack", "F.Cu").text("width", "0.9mm"),
    );
    assert_eq!(reply, top);
}
