//! The `calc.spacing_ipc2221` and `calc.creepage_iec60664` commands (T3.051, REQ_RUL_212,
//! REQ_RUL_213): typed parameters, replies, refusals, the palette, a user's table and the same
//! reply from the registry, tl and MCP.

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

/// A temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-calc-spacing-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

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

fn parity(board: &std::path::Path, id: &str, params: Params) -> String {
    ticad_testkit::parity_reply_run(&ticad_testkit::standard_registry, board, &[], id, params)
}

// req: REQ_RUL_212
#[test]
fn req_rul_212_spacing_command_takes_typed_parameters() {
    let r = ticad_edit::commands::registry();
    let id = "calc.spacing_ipc2221";
    let spec = r.get(id).expect("registered");
    assert!(spec.read_only);
    let ty = |name: &str| spec.params.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).ty;
    assert_eq!(ty("voltage"), ParamType::Num);
    assert_eq!(ty("case"), ParamType::Text);
    assert!(search_specs(&r, "electrical spacing").iter().any(|(s, _)| s.id == id));

    // every case when none is named
    let all = ok(&r, id, &[("voltage", "100")]);
    for needle in ["IPC-2221", "(B1)", "(B2)", "(B3)", "(B4)", "(A5)", "(A6)", "(A7)", "coated", "uncoated", "internal"] {
        assert!(all.contains(needle), "{needle} missing in {all}");
    }
    let one = ok(&r, id, &[("voltage", "600"), ("case", "external_uncoated")]);
    assert!(one.contains("(B2): 3.000") && one.contains("per-volt") && !one.contains("(B1)"), "{one}");

    refused(&r, id, &[], "voltage");
    refused(&r, id, &[("voltage", "0")], "voltage");
    refused(&r, id, &[("voltage", "100"), ("case", "outer")], "external_uncoated");
    refused(&r, id, &[("voltage", "100"), ("table", "/no/such/dir/own.toml")], "/no/such/dir/own.toml");

    // a user's table replaces the built-in one; a malformed one is named
    let dir = TempDir::new("ipc");
    let own = dir.0.join("own.toml");
    std::fs::write(&own, "rows = [[1000, 1, 2, 3, 4, 5, 6, 7]]\nper_volt = [0, 0, 0, 0, 0, 0, 0]\n").unwrap();
    let text = ok(&r, id, &[("voltage", "100"), ("case", "internal"), ("table", own.to_str().unwrap())]);
    assert!(text.contains("(B1): 1.000") && text.contains("own.toml"), "{text}");
    std::fs::write(&own, "rows = 3\n").unwrap();
    refused(&r, id, &[("voltage", "100"), ("table", own.to_str().unwrap())], "own.toml");

    // the same reply from the registry, tl and MCP
    let board = dir.0.join("spacing.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let reply = parity(&board, id, Params::new().text("voltage", "230").text("case", "internal"));
    assert!(reply.contains("(B1): 0.2000"), "{reply}");
}

// req: REQ_RUL_213
#[test]
fn req_rul_213_creepage_command_takes_typed_parameters() {
    let r = ticad_edit::commands::registry();
    let id = "calc.creepage_iec60664";
    let spec = r.get(id).expect("registered");
    assert!(spec.read_only);
    let ty = |name: &str| spec.params.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).ty;
    assert_eq!(ty("voltage"), ParamType::Num);
    assert_eq!(ty("pollution"), ParamType::Int);
    assert_eq!(ty("material"), ParamType::Text);
    assert_eq!(ty("category"), ParamType::Text);
    assert_eq!(ty("mains"), ParamType::Num);
    assert_eq!(ty("printed"), ParamType::Bool);
    assert!(search_specs(&r, "creepage").iter().any(|(s, _)| s.id == id));

    // pollution degree 2, material group IIIa and category II unless told otherwise
    let plain = ok(&r, id, &[("voltage", "230")]);
    for needle in ["IEC 60664-1", "clearance 1.500", "creepage 2.500", "degree 2", "group IIIa", "category II,", "2.5 kV", "2000 m"] {
        assert!(plain.contains(needle), "{needle} missing in {plain}");
    }
    let other = ok(&r, id, &[("voltage", "400"), ("pollution", "3"), ("material", "I"), ("category", "III"), ("mains", "230")]);
    assert!(other.contains("clearance 3.000") && other.contains("creepage 5.000"), "{other}");
    let printed = ok(&r, id, &[("voltage", "400"), ("mains", "230"), ("printed", "true")]);
    assert!(printed.contains("creepage 2.000") && printed.contains("printed wiring"), "{printed}");

    refused(&r, id, &[], "voltage");
    refused(&r, id, &[("voltage", "230"), ("pollution", "4")], "pollution degree 4");
    refused(&r, id, &[("voltage", "230"), ("material", "iv")], "iiia");
    refused(&r, id, &[("voltage", "230"), ("category", "5")], "iii or iv");
    refused(&r, id, &[("voltage", "5000")], "iec60664.toml");
    refused(&r, id, &[("voltage", "230"), ("table", "/no/such/dir/own.toml")], "/no/such/dir/own.toml");

    let dir = TempDir::new("iec");
    let board = dir.0.join("spacing.kicad_pcb");
    std::fs::write(&board, BOARD).unwrap();
    let reply = parity(&board, id, Params::new().text("voltage", "230").text("pollution", "3"));
    assert!(reply.contains("creepage 4.000"), "{reply}");
}
