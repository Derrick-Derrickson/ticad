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
/// in the same file, with the input `files` the sequence reads (written to the scratch directory).
/// Lengths in the arguments are millimetres; `{dir}` stands for the scratch directory the board is
/// copied to.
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
            // A v0.2.0 optional parameter must stay optional so v0.2.0 calls still work; a v0.2.0
            // required parameter may become optional (e.g. `route_via.layer` when toggling an
            // active layer pair).
            if !p["required"].as_bool().unwrap() {
                assert!(!required.contains(pname), "{name}.{pname}: v0.2.0 optional parameter became required");
            }
        }
        // A parameter the registry adds beyond v0.2.0 is optional, so a v0.2.0 call still works.
        for extra in props.keys().filter(|k| !want.contains(k.as_str())) {
            assert!(!required.contains(extra.as_str()), "{name}.{extra}: an added parameter is required");
        }
    }
    assert!(tools.iter().any(|t| t.name == SERVED_BY_SERVER), "exec is served");
}

/// Phrases an agent needs to call the v0.2.0 tools correctly, as (tool, parameter or "" for the
/// tool's description, phrases that must appear in it). They were in the v0.2.0 descriptions and
/// the parameter docs, and the registry text is the agent's only prompt now.
const KEY_PHRASES: &[(&str, &str, &[&str])] = &[
    ("view", "", &["vision-token budget", "1 token ~ 27x27 px", "16 tokens is a tiny probe", "1500 full detail", "exact mm<->px transform"]),
    ("view", "tokens", &["1 token ~ 27x27 px", "16-64", "1500+"]),
    ("view", "fit", &["\"board\"", "\"ref:U3\"", "\"net:GND\"", "\"pad:U3.7\""]),
    ("view", "layers", &["\"default\"", "\"copper\"", "\"all\"", "F.Cu,Edge.Cuts"]),
    ("view", "y", &["down is positive"]),
    ("route_begin", "", &["checked against the design rules", "accepted or rejected"]),
    ("route_begin", "from", &["\"U3.7\"", "\"x,y\"", "in mm"]),
    ("route_to", "", &["accepted steps", "tiny image of the head", "terse", "REJECT", "blocking item", "clearance", "furthest legal point", "head unchanged"]),
    ("route_to", "pad", &["\"R12.1\""]),
    ("route_shove", "", &["push-and-shove", "all-or-nothing", "one undo step", "says what moved"]),
    ("route_via", "", &["continue on another copper layer"]),
    ("route_auto", "", &["walkaround router", "A*", "verified by the exact rule checker"]),
    ("route_variants", "", &["ranked table", "one image", "route_pick"]),
    ("route_pick", "", &["route_variants", "route_commit"]),
    ("route_commit", "", &["undo step"]),
    ("route_finish", "", &["walkaround routing first", "rip up", "re-route what was ripped", "undoable change", "refill zones", "run drc"]),
    ("route_options", "", &["images", "terse", "auto-routing layers"]),
    ("route_options", "terse", &["default true over MCP", "small square image"]),
    ("route_options", "terse_px", &["28", "pixels"]),
    ("route_options", "auto_layers", &["\"F.Cu,B.Cu\"", "\"all\"", "\"default\"", "power"]),
    ("zones_fill", "", &["stale fills cause false shorts", "after routing"]),
    ("zone_add", "net", &["omit for a rule area"]),
    ("zone_add", "rect", &["x0, y0, x1, y1"]),
    ("zone_add", "points", &["[[x, y], ...]"]),
    ("zone_add", "settings", &["key=value", "space-separated", "clearance=0.2"]),
    ("zone_set", "settings", &["key=value", "space-separated"]),
    ("netclass_set", "settings", &["key=value", "space-separated", "clearance=0.15", "* and ? wildcards"]),
    ("probe", "layer", &["\"F.Cu\"", "\"L1\"", "omit"]),
    ("probe", "y", &["down is positive"]),
    ("delete_at", "layer", &["\"F.Cu\"", "\"L1\"", "\"all\""]),
    ("board_save", "path", &["omit to overwrite"]),
    ("place_table", "path", &["ref, x, y", "rot", "KiCad .pos"]),
    ("place", "rotation", &["degrees", "omit to keep"]),
    ("drc", "region", &["[x0, y0, x1, y1]"]),
    ("footprints", "", &["ref, value, position, rotation and side"]),
    ("placement_score", "", &["lower airwire is a tighter placement", "pad-to-pad spanning tree"]),
    ("unrouted", "", &["shortest first per net"]),
];

/// Every v0.2.0 parameter is served with its own description, not the generic type and name.
#[test]
fn every_v020_parameter_has_a_description() {
    let tools = TicadServer::new(Engine::new()).tool_list();
    for tool in fixture()["tools"].as_array().expect("fixture lists tools") {
        let name = tool["name"].as_str().expect("tool name");
        let Some(served) = tools.iter().find(|t| t.name == name) else { continue };
        let props = served.input_schema.get("properties").and_then(J::as_object).cloned().unwrap_or_default();
        for p in tool["parameters"].as_array().expect("parameters") {
            let pname = p["name"].as_str().expect("parameter name");
            let desc = props[pname]["description"].as_str().unwrap_or_default();
            assert!(!desc.is_empty() && !desc.contains(" parameter '"), "{name}.{pname}: generic or missing description '{desc}'");
        }
    }
}

/// The served descriptions keep the v0.2.0 prompts an agent needs (reply formats, budgets, input
/// formats, undo and refill hints).
#[test]
fn key_v020_phrases_survive_in_served_text() {
    let tools = TicadServer::new(Engine::new()).tool_list();
    let mut missing = Vec::new();
    for (tool, param, phrases) in KEY_PHRASES {
        let served = tools.iter().find(|t| t.name == *tool).unwrap_or_else(|| panic!("no MCP tool {tool}"));
        let text = if param.is_empty() {
            served.description.as_deref().unwrap_or_default().to_string()
        } else {
            let props = served.input_schema.get("properties").and_then(J::as_object).cloned().unwrap_or_default();
            props.get(*param).and_then(|p| p["description"].as_str()).unwrap_or_default().to_string()
        };
        for phrase in *phrases {
            if !text.contains(phrase) {
                missing.push(format!("{tool}{}{param} lacks '{phrase}'", if param.is_empty() { "" } else { "." }));
            }
        }
    }
    assert!(missing.is_empty(), "served text lost v0.2.0 phrases:\n{}", missing.join("\n"));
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

/// Replaces the wall-clock times the replies print (`6ms`, `159.4ms`, `5µs`, `999ns`) by `T`, so a result is
/// compared without its timing.
fn without_timings(s: &str) -> String {
    let mut out: Vec<char> = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == 'm' || c == 'µ' || c == 'n') && chars.peek() == Some(&'s') && out.last().is_some_and(|l| l.is_ascii_digit()) {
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

/// Decodes a base64 PNG to (width, height, 8-bit channels).
fn decode_png(b64: &str) -> (u32, u32, usize, Vec<u8>) {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).expect("image is base64");
    let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("png header");
    let mut buf = vec![0; r.output_buffer_size().expect("png size")];
    let info = r.next_frame(&mut buf).expect("png frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, info.color_type.samples(), buf)
}

/// The tolerance of the software-renderer test (`ticad-render/tests/fallback.rs`): a mean absolute
/// channel difference under 2 and under 1% of pixels with a channel more than 48 apart.
fn assert_images_close(got: &str, want: &str, what: &str) {
    let (w, h, n, a) = decode_png(want);
    let (w2, h2, n2, b) = decode_png(got);
    assert_eq!((w, h, n), (w2, h2, n2), "{what}: image size or format differs");
    let sum: u64 = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    let mean = sum as f64 / a.len() as f64;
    let bad = a.chunks(n).zip(b.chunks(n)).filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 48)).count();
    assert!(mean < 2.0, "{what}: mean channel difference {mean}");
    assert!((bad as f64) < 0.01 * (w * h) as f64, "{what}: {bad} pixels differ strongly");
}

#[test]
fn mcp_call_results_unchanged_on_corpus() {
    let golden: J = serde_json::from_str(RESULTS).expect("results fixture is JSON");
    let calls = golden["calls"].as_array().expect("calls");
    assert!(calls.len() > 40, "the recorded sequence covers the tools");
    // The recorded sequence covers the routing commit with a via, the fabrication export, the
    // table placement and the netlist import, each with a successful reply.
    let ok = |tool: &str| calls.iter().any(|c| c["tool"] == tool && c["result"]["isError"] != J::Bool(true));
    for tool in ["route_via", "route_commit", "fab_export", "place_table", "netlist_import"] {
        assert!(ok(tool), "the recorded sequence has a successful {tool}");
    }
    assert!(calls.iter().any(|c| c["tool"] == "route_commit" && c["result"]["content"][0]["text"].as_str().is_some_and(|t| t.starts_with("committed"))), "a route is committed");

    let dir = ScratchDir(std::env::temp_dir().join(format!("ticad-mcp-compat-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).expect("scratch directory");
    // The board and its project files are copied: a command may save them or write the project.
    // The .kicad_prl (local view settings) is optional: KiCad's demo packages, which CI builds the
    // corpus from, do not ship it.
    for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
        let src = corpus_dir().join(format!("ecc83-pp.{ext}"));
        if ext == "kicad_prl" && !src.exists() {
            continue;
        }
        std::fs::copy(&src, dir.0.join(format!("ecc83-pp.{ext}"))).expect("copy corpus board");
    }
    // Input files of the sequence (a placement table, a netlist), written into the scratch directory.
    for (name, text) in golden["files"].as_object().expect("files") {
        std::fs::write(dir.0.join(name), text.as_str().expect("file text")).expect("write input file");
    }
    let dstr = dir.0.display().to_string();

    let server = TicadServer::new(Engine::new());
    for (i, call) in calls.iter().enumerate() {
        let name = call["tool"].as_str().expect("tool");
        let args = with_dir(&call["args"], &dstr);
        let result = server.call_generated(name, args.as_object()).unwrap_or_else(|| panic!("call {i}: no generated tool {name}"));
        let got = serde_json::to_string(&result).expect("result serialises").replace(&dstr, "{dir}");
        let mut got: J = serde_json::from_str(&got).expect("result is JSON");
        let want = &call["result"];
        // A warning rides in an extra trailing content item (e.g. stale zone fills on drc); the
        // frozen v0.2.0 content items must be unchanged, so only those are compared.
        let n = want["content"].as_array().map_or(0, |c| c.len());
        if let Some(c) = got["content"].as_array_mut() {
            c.truncate(n);
        }
        // Images are rendered on whatever adapter the machine has (a GPU here, lavapipe in CI), and
        // adapters differ in the last bit of anti-aliasing. Each image is compared within the
        // software-renderer tolerance and then left out of the exact comparison of the rest.
        let mut want = want.clone();
        let (gc, wc) = (got["content"].as_array_mut(), want["content"].as_array_mut());
        if let (Some(gc), Some(wc)) = (gc, wc) {
            for (j, (g, w)) in gc.iter_mut().zip(wc.iter_mut()).enumerate() {
                if let (Some(gd), Some(wd)) = (g["data"].as_str(), w["data"].as_str())
                    && g["type"] == "image"
                    && w["type"] == "image"
                {
                    assert_images_close(gd, wd, &format!("call {i}: {name} image {j}"));
                    g["data"] = J::Null;
                    w["data"] = J::Null;
                }
            }
        }
        let want = &want;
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
