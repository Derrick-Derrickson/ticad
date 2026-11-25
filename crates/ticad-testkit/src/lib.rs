//! Test support: the command parity helper and the paths of corpus boards and fixtures.
//!
//! `parity` runs one registry command on three fresh engines: through `Registry::invoke`, through
//! the tl front-end (`ticad_dsl::exec_line`) on the canonical line from `format_line`, and through
//! the MCP server (`TicadServer::call_generated`, the path the server takes for generated tools).
//! It asserts that the three saved boards are byte-identical, the replies equal and the undo
//! history one entry longer in each. It compares saved files, not in-memory structures, and fails
//! when any front-end refuses the command, so it cannot pass vacuously.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ticad_dsl::generated::format_line;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_mcp::TicadServer;

/// The corpus board `name`: `corpus/boards/<name>/<name>.kicad_pcb`, searched upwards from this
/// crate. Panics when it does not exist.
pub fn corpus(name: &str) -> PathBuf {
    let rel = format!("corpus/boards/{name}/{name}.kicad_pcb");
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(&rel)).find(|p| p.exists()).unwrap_or_else(|| panic!("corpus board {name} not found"))
}

/// A test fixture file `name` in the directory `crates/ticad-testkit/fixtures`, which is shared
/// by every crate in the workspace: a fixture used by more than one test goes there, and any
/// crate's tests may read it. Panics when it does not exist.
pub fn fixture(name: &str) -> PathBuf {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join(name);
    assert!(p.exists(), "fixture {} not found", p.display());
    p
}

/// The board as saved bytes: the engine saves to a unique temporary file, which is read back and
/// removed.
pub fn saved_bytes(e: &mut Engine) -> Vec<u8> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!("ticad_testkit_{}_{}.kicad_pcb", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    e.save(Some(&p)).unwrap_or_else(|err| panic!("save failed: {}", err.0));
    let bytes = std::fs::read(&p).expect("saved board readable");
    std::fs::remove_file(&p).ok();
    bytes
}

/// Run `id` with `params` through all three front-ends on fresh engines opened from `board`, and
/// assert that they agree. The tl line is the canonical one from `format_line`. Returns the saved
/// bytes of the registry run.
///
/// The MCP leg calls the server's own generated-tool dispatch. When a hand-written tool of the
/// same name shadows the generated one (as `place` does for `place.move` until T1.068), the server
/// does not serve the generated tool; the helper then prints a warning to stderr and checks the
/// generated tool directly, so that leg does not exercise the path clients reach for that name.
pub fn parity(board: &Path, id: &str, params: Params) -> Vec<u8> {
    let line = {
        let reg = ticad_edit::commands::registry();
        format_line(&reg, id, &params).unwrap_or_else(|m| panic!("format_line: {m}"))
    };
    parity_with_tl(board, id, params, move |_, _| line)
}

/// As [`parity`], with the tl line produced by `tl` instead of `format_line`. A deliberately
/// wrong line makes the tl front-end save a different board, which the helper reports.
pub fn parity_with_tl(board: &Path, id: &str, params: Params, tl: impl FnOnce(&Registry, &Params) -> String) -> Vec<u8> {
    let reg = Arc::new(ticad_edit::commands::registry());

    // Every leg mints the same uuids, so a command that creates an object gives the same board on
    // each front end; the sequence is switched off again when the helper returns.
    let registry_leg = {
        reseed();
        let mut e = open(board, &reg);
        let before = history_len(&e);
        let reply = reg.invoke(&mut e, id, params.clone());
        Leg::new("registry", reply.is_error, reply.text, history_len(&e) - before, saved_bytes(&mut e))
    };

    let line = tl(&reg, &params);
    let tl_leg = {
        reseed();
        let mut e = open(board, &reg);
        let before = history_len(&e);
        let res = ticad_dsl::exec_line(&mut e, &line).unwrap_or_else(|| panic!("tl: no command in '{line}'"));
        Leg::new("tl", res.reply.is_error, res.reply.text, history_len(&e) - before, saved_bytes(&mut e))
    };

    let mcp_leg = {
        reseed();
        let name = mcp_name(&reg, id);
        let args = json_args(&params);
        let engine = Arc::new(Mutex::new(open(board, &reg)));
        let before = history_len(&engine.lock().unwrap_or_else(|p| p.into_inner()));
        let server = TicadServer::shared(engine.clone()).with_registry(reg.clone());
        let result = server.call_generated(&name, args.as_ref()).unwrap_or_else(|| {
            eprintln!("parity: MCP tool '{name}' for {id} is hand-written and shadows the generated tool; checking the generated tool");
            ticad_mcp::generated::call(&reg, &mut engine.lock().unwrap_or_else(|p| p.into_inner()), &name, args.as_ref()).unwrap_or_else(|| panic!("no MCP tool {name} for {id}"))
        });
        let v = serde_json::to_value(&result).expect("tool result serialises");
        let text = v["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
        Leg::new("MCP", v["isError"].as_bool().unwrap_or(false), text, history_len(&e) - before, saved_bytes(&mut e))
    };

    for leg in [&tl_leg, &mcp_leg] {
        assert!(!leg.is_error, "{}: refused '{id}': {}", leg.name, leg.text);
        assert!(leg.bytes == registry_leg.bytes, "{}: saved board differs from the registry's", leg.name);
        assert!(leg.text == registry_leg.text, "{}: reply differs from the registry's: {:?} vs {:?}", leg.name, leg.text, registry_leg.text);
        assert_eq!(leg.history, 1, "{}: undo history grew by {} entries, expected 1", leg.name, leg.history);
    }
    assert!(!registry_leg.is_error, "registry refused '{id}': {}", registry_leg.text);
    assert_eq!(registry_leg.history, 1, "registry: undo history grew by {} entries, expected 1", registry_leg.history);
    ticad_core::set_uuid_sequence(None);
    registry_leg.bytes
}

/// Start the uuid sequence of the parity legs again, so each leg mints the same uuids.
fn reseed() {
    ticad_core::set_uuid_sequence(Some((PARITY_UUID_SEED, 0)));
}

/// The seed of the uuid sequence the parity legs use.
const PARITY_UUID_SEED: u64 = 0x7469_6361_6474_3134;


/// As [`parity`] for a read-only command (one that makes no commit): the three front-ends must
/// give the same reply text, none may refuse, and none may change the saved board or add an undo
/// entry. Returns the reply text of the registry run.
pub fn parity_reply(board: &Path, id: &str, params: Params) -> String {
    let reg = Arc::new(ticad_edit::commands::registry());
    let line = format_line(&reg, id, &params).unwrap_or_else(|m| panic!("format_line: {m}"));
    let registry_leg = {
        let mut e = open(board, &reg);
        let before = saved_bytes(&mut e);
        let reply = reg.invoke(&mut e, id, params.clone());
        let history = history_len(&e);
        Leg::new("registry", reply.is_error, reply.text, history, before)
    };
    let tl_leg = {
        let mut e = open(board, &reg);
        let res = ticad_dsl::exec_line(&mut e, &line).unwrap_or_else(|| panic!("tl: no command in '{line}'"));
        let history = history_len(&e);
        Leg::new("tl", res.reply.is_error, res.reply.text, history, saved_bytes(&mut e))
    };
    let mcp_leg = {
        let name = mcp_name(&reg, id);
        let args = json_args(&params);
        let engine = Arc::new(Mutex::new(open(board, &reg)));
        let server = TicadServer::shared(engine.clone()).with_registry(reg.clone());
        let result = server.call_generated(&name, args.as_ref()).unwrap_or_else(|| {
            ticad_mcp::generated::call(&reg, &mut engine.lock().unwrap_or_else(|p| p.into_inner()), &name, args.as_ref()).unwrap_or_else(|| panic!("no MCP tool {name} for {id}"))
        });
        let v = serde_json::to_value(&result).expect("tool result serialises");
        let text = v["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        let mut e = engine.lock().unwrap_or_else(|p| p.into_inner());
        let history = history_len(&e);
        Leg::new("MCP", v["isError"].as_bool().unwrap_or(false), text, history, saved_bytes(&mut e))
    };
    assert!(!registry_leg.is_error, "registry refused '{id}': {}", registry_leg.text);
    for leg in [&tl_leg, &mcp_leg] {
        assert!(!leg.is_error, "{}: refused '{id}': {}", leg.name, leg.text);
        assert!(leg.text == registry_leg.text, "{}: reply differs from the registry's: {:?} vs {:?}", leg.name, leg.text, registry_leg.text);
        assert!(leg.bytes == registry_leg.bytes, "{}: saved board differs from the registry's", leg.name);
    }
    assert!(registry_leg.history == 0 && tl_leg.history == 0 && mcp_leg.history == 0, "read-only command '{id}' added undo entries");
    registry_leg.text
}

/// The outcome of one front-end.
struct Leg {
    name: &'static str,
    is_error: bool,
    text: String,
    history: i64,
    bytes: Vec<u8>,
}

impl Leg {
    fn new(name: &'static str, is_error: bool, text: String, history: i64, bytes: Vec<u8>) -> Leg {
        Leg { name, is_error, text, history, bytes }
    }
}

fn open(board: &Path, reg: &Arc<Registry>) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap_or_else(|err| panic!("open {}: {}", board.display(), err.0));
    e.set_dispatch(reg.clone());
    e
}

fn history_len(e: &Engine) -> i64 {
    e.s().map(|s| s.history().len() as i64).unwrap_or(0)
}

/// The MCP tool name of a command: its `mcp_name`, else its ID with `.` replaced by `_`.
fn mcp_name(reg: &Registry, id: &str) -> String {
    let spec = reg.get(id).unwrap_or_else(|| panic!("unknown command {id}"));
    spec.mcp_name.clone().unwrap_or_else(|| spec.id.replace('.', "_"))
}

/// The MCP arguments of `params`: lengths in millimetres, as the generated tools take them.
fn json_args(params: &Params) -> Option<serde_json::Map<String, serde_json::Value>> {
    use serde_json::Value as J;
    let mut m = serde_json::Map::new();
    for (k, v) in &params.0 {
        let j = match v {
            Value::Text(s) => J::String(s.clone()),
            Value::Int(i) => J::from(*i),
            Value::Num(n) | Value::Angle(n) => J::from(*n),
            Value::Bool(b) => J::Bool(*b),
            Value::Length(nm) => J::from(*nm as f64 / 1_000_000.0),
        };
        m.insert(k.clone(), j);
    }
    Some(m)
}
