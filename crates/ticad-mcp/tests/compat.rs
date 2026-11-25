//! The MCP server serves the v0.2.0 tools from the command registry: the same names, parameter
//! names, types and required flags, and the same results on a corpus board.

use serde_json::Value as J;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_mcp::TicadServer;

/// The v0.2.0 tool list (`tools_v0_2_0.json`, dumped at tag v0.2.0). Not regenerated.
const FIXTURE: &str = include_str!("fixtures/tools_v0_2_0.json");

/// The results of v0.2.0's hand-written tools on a corpus board, for the call sequence recorded
/// in the same file. Lengths in the arguments are millimetres; `{dir}` stands for the scratch
/// directory the board is copied to.
const RESULTS: &str = include_str!("fixtures/mcp_call_results.json");

/// The v0.2.0 tool that is not a registry command: `exec` runs a tl script and is served here.
const SERVED_BY_SERVER: &str = "exec";

fn fixture() -> J {
    serde_json::from_str(FIXTURE).expect("fixture is JSON")
}

/// Whether the generated schema `reg` accepts every value of the v0.2.0 type `fix`. A length is a
/// JSON number in v0.2.0 and a number or an expression string in the registry, so the registry may
/// offer more types than the fixture names, never fewer.
fn accepts(reg: &J, fix: &J) -> bool {
    let fix_ty = fix["type"].as_str().expect("fixture type");
    let reg_types: Vec<&str> = match &reg["type"] {
        J::String(t) => vec![t.as_str()],
        J::Array(ts) => ts.iter().filter_map(J::as_str).collect(),
        _ => vec![],
    };
    if !reg_types.contains(&fix_ty) {
        return false;
    }
    fix_ty != "array" || accepts(&reg["items"], &fix["items"])
}

#[test]
fn existing_tools_keep_names_and_parameters() {
    let tools = TicadServer::new(Engine::new()).tool_list();
    let names: BTreeSet<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names.len(), tools.len(), "tool names are unique");

    let fixture = fixture();
    let v020 = fixture["tools"].as_array().expect("fixture lists tools");
    assert_eq!(v020.len(), 40, "the v0.2.0 fixture lists 40 tools");
    for tool in v020 {
        let name = tool["name"].as_str().expect("tool name");
        let served = tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no MCP tool {name}"));
        let schema = J::Object(served.input_schema.as_ref().clone());
        let props = schema["properties"].as_object().expect("properties");
        let required: BTreeSet<&str> = schema["required"].as_array().expect("required").iter().filter_map(J::as_str).collect();
        let want: BTreeSet<&str> = tool["parameters"].as_array().expect("parameters").iter().map(|p| p["name"].as_str().unwrap()).collect();
        for p in tool["parameters"].as_array().unwrap() {
            let pname = p["name"].as_str().unwrap();
            let prop = props.get(pname).unwrap_or_else(|| panic!("{name}: no parameter '{pname}'"));
            assert!(accepts(prop, p), "{name}.{pname}: served type {prop} does not accept v0.2.0 type {p}");
            assert_eq!(required.contains(pname), p["required"].as_bool().unwrap(), "{name}.{pname}: required flag differs");
        }
        // A parameter the registry adds beyond v0.2.0 is optional, so a v0.2.0 call still works.
        for extra in props.keys().filter(|k| !want.contains(k.as_str())) {
            assert!(!required.contains(extra.as_str()), "{name}.{extra}: an added parameter is required");
        }
    }
    assert!(tools.iter().any(|t| t.name == SERVED_BY_SERVER), "exec is served");
}

/// Removes the scratch directory when dropped, including after a failed assertion.
struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The corpus board `ecc83-pp` (`corpus/boards/ecc83/ecc83-pp.*`), searched upwards from this crate.
fn corpus_dir() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join("corpus/boards/ecc83")).find(|p| p.join("ecc83-pp.kicad_pcb").exists()).expect("corpus board ecc83-pp not found")
}

/// Replaces `{dir}` in every string of `v`.
fn with_dir(v: &J, dir: &str) -> J {
    match v {
        J::String(s) => J::String(s.replace("{dir}", dir)),
        J::Array(a) => J::Array(a.iter().map(|x| with_dir(x, dir)).collect()),
        J::Object(o) => J::Object(o.iter().map(|(k, x)| (k.clone(), with_dir(x, dir))).collect()),
        other => other.clone(),
    }
}

/// Replaces the wall-clock times the replies print (`6ms`, `159.4ms`) by `T`, so a result is
/// compared without its timing.
fn without_timings(s: &str) -> String {
    let mut out: Vec<char> = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == 'm' && chars.peek() == Some(&'s') && out.last().is_some_and(|l| l.is_ascii_digit()) {
            while out.last().is_some_and(|l| l.is_ascii_digit() || *l == '.') {
                out.pop();
            }
            out.push('T');
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.into_iter().collect()
}

#[test]
fn mcp_call_results_unchanged_on_corpus() {
    let golden: J = serde_json::from_str(RESULTS).expect("results fixture is JSON");
    let calls = golden["calls"].as_array().expect("calls");
    assert!(calls.len() > 40, "the recorded sequence covers the tools");

    let dir = ScratchDir(std::env::temp_dir().join(format!("ticad-mcp-compat-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).expect("scratch directory");
    // The board and its project files are copied: a command may save them or write the project.
    for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
        std::fs::copy(corpus_dir().join(format!("ecc83-pp.{ext}")), dir.0.join(format!("ecc83-pp.{ext}"))).expect("copy corpus board");
    }
    let dstr = dir.0.display().to_string();

    let server = TicadServer::new(Engine::new());
    for (i, call) in calls.iter().enumerate() {
        let name = call["tool"].as_str().expect("tool");
        let args = with_dir(&call["args"], &dstr);
        let result = server.call_generated(name, args.as_object()).unwrap_or_else(|| panic!("call {i}: no generated tool {name}"));
        let got = serde_json::to_string(&result).expect("result serialises").replace(&dstr, "{dir}");
        let got: J = serde_json::from_str(&got).expect("result is JSON");
        let want = &call["result"];
        assert_eq!(
            without_timings(&serde_json::to_string(&got).unwrap()),
            without_timings(&serde_json::to_string(want).unwrap()),
            "call {i}: {name} {} differs from v0.2.0",
            call["args"]
        );
    }
}

#[test]
fn default_server_serves_registry_and_exec() {
    let tools = TicadServer::new(Engine::new()).tool_list();
    assert!(tools.iter().any(|t| t.name == "place"), "registry commands are tools by default");
    assert!(tools.iter().any(|t| t.name == "exec"));
    assert!(tools.iter().any(|t| t.name == "board_open"));
}
