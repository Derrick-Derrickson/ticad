//! Test support: the command parity helper and the paths of corpus boards and fixtures.
//!
//! `parity` runs one registry command on three fresh engines: through `Registry::invoke`, through
//! the tl front-end (`ticad_dsl::exec_line`) on the canonical line from `format_line`, and through
//! the MCP server (`TicadServer::call_generated`, the path the server takes for generated tools).
//! It asserts that the three saved boards are byte-identical, the replies equal and the undo
//! history one entry longer in each. It compares saved files, not in-memory structures, and fails
//! when any front-end refuses the command, so it cannot pass vacuously.

pub mod boards;
pub mod drc;
pub mod kill;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_dsl::generated::format_line;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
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

/// The board (or the open drawing) as saved bytes: the engine saves to a unique temporary file,
/// which is read back and removed.
pub fn saved_bytes(e: &mut Engine) -> Vec<u8> {
    saved_bytes_with(extension(e.is_drawing()), |p| e.save(Some(p)).map(|_| ()).map_err(|err| err.0))
}

/// The extension of the open document's file: a drawing is saved as one.
fn extension(drawing: bool) -> &'static str {
    if drawing {
        "ticad_dwg"
    } else {
        "kicad_pcb"
    }
}

/// The board as saved bytes through a board on a commit thread: `board.save` to a temporary file.
pub fn handle_saved_bytes(h: &EngineHandle) -> Vec<u8> {
    saved_bytes_with(extension(h.query(|e| e.is_drawing()).unwrap_or(false)), |p| {
        let r = h.invoke_wait("board.save", Params::new().text("path", &p.display().to_string()));
        if r.is_error {
            Err(r.text)
        } else {
            Ok(())
        }
    })
}

/// Remove a scratch board, its sidecar project files, and its local history directory.
pub(crate) fn remove_scratch_board(board_path: &Path) {
    // A save also writes the project files and local history store next to the board; they are
    // scratch files too, so they go with it.
    for ext in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
        std::fs::remove_file(board_path.with_extension(ext)).ok();
    }
    std::fs::remove_dir_all(ticad_project::History::dir_for_board(board_path)).ok();
    std::fs::remove_file(ticad_project::Journal::path_for_board(board_path)).ok();
}

/// `save` writes the board to the path it is given; the bytes are read back and the files removed.
fn saved_bytes_with(extension: &str, save: impl FnOnce(&Path) -> Result<(), String>) -> Vec<u8> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!("ticad_testkit_{}_{}.{extension}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    save(&p).unwrap_or_else(|err| panic!("save failed: {err}"));
    let bytes = std::fs::read(&p).expect("saved board readable");
    std::fs::remove_file(&p).ok();
    remove_scratch_board(&p);
    bytes
}

/// What a registry run left in the open board, besides its saved bytes: the rule file text, the
/// net classes, the pair and group lists, the clearance pair table and the project revision. These
/// are saved in the project files (`.kicad_dru`, `.kicad_pro`), not in the board bytes, so
/// [`parity`] compares them across the front-ends too.
pub fn rules_state(e: &Engine) -> String {
    let b = e.board().expect("board");
    format!(
        "rules:\n{}\nnetclasses: {:?}\ndiff pairs: {:?}\npin pairs: {:?}\nrule sets: {}\nnet groups: {:?}\nclearance pairs: {:?}\nproject revision: {:?}",
        b.custom_rules,
        b.rules.netclasses(),
        b.diff_pairs,
        b.pin_pairs,
        b.rule_sets,
        b.net_groups,
        b.rules.clearance_pairs,
        b.project_revision
    )
}

/// The result of a parity run: the saved board bytes and the rules state (see [`rules_state`])
/// of the registry front-end's engine, which the other front-ends were checked against, and the
/// change in undo history the command made (0 for a command that makes no commit).
#[derive(Debug)]
pub struct Outcome {
    pub bytes: Vec<u8>,
    pub rules: String,
    pub steps: i64,
}

/// Builds the registry of one front-end leg. Each leg builds its own, so state a command keeps in
/// its registry (the display units) starts the same in every leg.
pub type MakeRegistry<'a> = &'a dyn Fn() -> Registry;

/// The standard registry, as the binary builds it.
pub fn standard_registry() -> Registry {
    ticad_edit::commands::registry()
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
    parity_outcome(board, id, params).bytes
}

/// As [`parity`], and also returns the rules state of the registry engine (see [`Outcome`]). The
/// command must make exactly one undo entry.
pub fn parity_outcome(board: &Path, id: &str, params: Params) -> Outcome {
    let line = format_line(&standard_registry(), id, &params).unwrap_or_else(|m| panic!("format_line: {m}"));
    parity_outcome_with_tl(board, id, params, move |_, _| line)
}

/// As [`parity`], with the tl line produced by `tl` instead of `format_line`. A deliberately
/// wrong line makes the tl front-end save a different board, which the helper reports.
pub fn parity_with_tl(board: &Path, id: &str, params: Params, tl: impl FnOnce(&Registry, &Params) -> String) -> Vec<u8> {
    parity_outcome_with_tl(board, id, params, tl).bytes
}

/// As [`parity_with_tl`], and also returns the rules state of the registry engine. The command
/// must make exactly one undo entry.
pub fn parity_outcome_with_tl(board: &Path, id: &str, params: Params, tl: impl FnOnce(&Registry, &Params) -> String) -> Outcome {
    let out = parity_run(&standard_registry, board, &[], id, params, tl);
    assert_eq!(out.steps, 1, "registry: undo history grew by {} entries, expected 1", out.steps);
    out
}

/// The general form of the parity run: the registry comes from `make` (once per leg), the lines
/// `pre` run on each leg's engine before the command (they are not measured: they set the board
/// up, and an active route they start stays open for the command), and `tl` gives the tl line.
/// Each front-end must agree on the saved board, the rules state, the reply and the number of undo
/// entries the command made, which is returned. A reply is compared with its durations removed
/// (see [`comparable_reply`]).
pub fn parity_run(make: MakeRegistry, board: &Path, pre: &[&str], id: &str, params: Params, tl: impl FnOnce(&Registry, &Params) -> String) -> Outcome {
    let line = tl(&make(), &params);

    let registry_leg = {
        reseed();
        let reg = Arc::new(make());
        let (_tmp, mut e) = open_with(board, &reg, pre);
        reseed();
        let before = history_len(&e);
        let reply = reg.invoke(&mut e, id, params.clone());
        let steps = history_len(&e) - before;
        let rules = rules_state(&e);
        Leg::new("registry", reply.is_error, reply_text(&reply), reply.png.is_some(), steps, saved_bytes(&mut e), rules, _tmp.dir_patterns())
    };

    let tl_leg = {
        reseed();
        let reg = Arc::new(make());
        let (_tmp, mut e) = open_with(board, &reg, pre);
        reseed();
        let before = history_len(&e);
        let res = ticad_dsl::exec_line(&mut e, &line).unwrap_or_else(|| panic!("tl: no command in '{line}'"));
        let steps = history_len(&e) - before;
        let rules = rules_state(&e);
        Leg::new("tl", res.reply.is_error, reply_text(&res.reply), res.reply.png.is_some(), steps, saved_bytes(&mut e), rules, _tmp.dir_patterns())
    };

    let mcp_leg = {
        reseed();
        let reg = Arc::new(make());
        let name = mcp_name(&reg, id);
        let args = json_args(&params);
        let (_tmp, e) = open_with(board, &reg, pre);
        reseed();
        let handle = ticad_mcp::spawn_engine(e);
        // The uuid sequence is per thread: seed it on the commit thread, where the commands run.
        handle.query(|_| reseed());
        let before = handle.query(history_len).unwrap_or(0);
        let server = TicadServer::shared(handle.clone());
        let result = server.call_generated(&name, args.as_ref()).unwrap_or_else(|| {
            eprintln!("parity: MCP tool '{name}' for {id} is hand-written and shadows the generated tool; checking the generated tool");
            ticad_mcp::generated::call(&reg, &handle, &name, args.as_ref()).unwrap_or_else(|| panic!("no MCP tool {name} for {id}"))
        });
        let v = serde_json::to_value(&result).expect("tool result serialises");
        let text = v["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        let steps = handle.query(history_len).unwrap_or(0) - before;
        let rules = handle.query(rules_state).unwrap_or_default();
        let leg = Leg::new("MCP", v["isError"].as_bool().unwrap_or(false), text, has_image(&v), steps, handle_saved_bytes(&handle), rules, _tmp.dir_patterns());
        let _ = handle.close_clean();
        leg
    };

    for leg in [&tl_leg, &mcp_leg] {
        assert!(!leg.is_error, "{}: refused '{id}': {}", leg.name, leg.text);
        assert!(leg.bytes == registry_leg.bytes, "{}: saved board differs from the registry's", leg.name);
        assert!(leg.rules == registry_leg.rules, "{}: rule file, net classes, pairs or groups differ from the registry's:\n{}\n--- registry:\n{}", leg.name, leg.rules, registry_leg.rules);
        assert!(!leg.text_compared() || reply_agrees(leg, &registry_leg, leg.name == "tl"), "{}: reply differs from the registry's: {:?} vs {:?}", leg.name, leg.text, registry_leg.text);
        assert_eq!(leg.history, registry_leg.history, "{}: undo history grew by {} entries, the registry's by {}", leg.name, leg.history, registry_leg.history);
    }
    assert!(!registry_leg.is_error, "registry refused '{id}': {}", registry_leg.text);
    ticad_core::set_uuid_sequence(None);
    Outcome { bytes: registry_leg.bytes, rules: registry_leg.rules, steps: registry_leg.history }
}

/// Whether a leg's reply agrees with the registry's. The MCP and registry replies are compared
/// as they are, with durations and each leg's temp dir removed. The tl leg is compared with
/// [`comparable_tl_reply`].
fn reply_agrees(leg: &Leg, registry: &Leg, tl_front_end: bool) -> bool {
    let leg_text = mask_board_dirs(&leg.text, &leg.dir_patterns);
    let reg_text = mask_board_dirs(&registry.text, &registry.dir_patterns);
    if !tl_front_end {
        return comparable_reply(&leg_text) == comparable_reply(&reg_text);
    }
    let pictures_differ = leg.image != registry.image;
    comparable_tl_reply(&leg_text, pictures_differ) == comparable_tl_reply(&reg_text, pictures_differ)
}

fn mask_board_dirs(text: &str, patterns: &[String]) -> String {
    let mut ordered: Vec<&str> = patterns.iter().map(String::as_str).collect();
    ordered.sort_by_key(|p| std::cmp::Reverse(p.len()));
    let mut out = text.to_owned();
    for pat in ordered {
        out = out.replace(pat, "<BOARD_DIR>");
    }
    out
}

/// The reply text as the front-ends are compared. Durations (a number followed by `s`, `ms`, `us`,
/// `µs` or `ns`) are replaced by `Nms`, since they differ from run to run.
pub fn comparable_reply(text: &str) -> String {
    without_timings(text)
}

/// The tl front-end's reply as it is compared with the registry's. The tl front-end runs with
/// route images off (`Tl::tl_invoke`), so it reports the setting as off whatever the registry
/// reports: `route images on` and `route images off` are the same here, and nothing else is. When
/// one leg makes a picture and the other does not (`pictures_differ`), the `view center` line that
/// describes the picture is also left out.
pub fn comparable_tl_reply(text: &str, pictures_differ: bool) -> String {
    let text = without_timings(text).replace("route images on", "route images off");
    if !pictures_differ {
        return text;
    }
    text.lines().filter(|l| !l.starts_with("view center ")).collect::<Vec<_>>().join("\n")
}

/// `text` with every duration replaced by `Nms` (see [`comparable_reply`]).
fn without_timings(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() && (i == 0 || !c[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < c.len() && (c[j].is_ascii_digit() || c[j] == '.') {
                j += 1;
            }
            let unit: String = c.get(j..j + 2).unwrap_or(&[]).iter().collect();
            if c[j - 1].is_ascii_digit() && matches!(unit.as_str(), "ms" | "us" | "µs" | "ns") {
                out.push_str("Nms");
                i = j + 2;
            } else if c[j - 1].is_ascii_digit()
                && c.get(j) == Some(&'s')
                && !c.get(j + 1).is_some_and(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            {
                out.push_str("Nms");
                i = j + 1;
            } else {
                out.extend(&c[i..j]);
                i = j;
            }
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// As [`parity`] for a read-only command (one that makes no commit): the three front-ends must
/// give the same reply text, none may refuse, and none may change the saved board or add an undo
/// entry. Returns the reply text of the registry run.
pub fn parity_reply(board: &Path, id: &str, params: Params) -> String {
    parity_reply_run(&standard_registry, board, &[], id, params)
}

/// As [`parity_reply`], with the registry from `make` and the lines `pre` run first on each leg.
pub fn parity_reply_run(make: MakeRegistry, board: &Path, pre: &[&str], id: &str, params: Params) -> String {
    let line = format_line(&make(), id, &params).unwrap_or_else(|m| panic!("format_line: {m}"));
    let registry_leg = {
        reseed();
        let reg = Arc::new(make());
        let (_tmp, mut e) = open_with(board, &reg, pre);
        let before = saved_bytes(&mut e);
        // The entries the `pre` lines made are not the command's: count only what the command adds.
        let base = history_len(&e);
        let reply = reg.invoke(&mut e, id, params.clone());
        let history = history_len(&e) - base;
        let after = saved_bytes(&mut e);
        assert!(after == before, "registry: read-only command '{id}' changed the saved board");
        Leg::new("registry", reply.is_error, reply_text(&reply), reply.png.is_some(), history, after, String::new(), _tmp.dir_patterns())
    };
    let tl_leg = {
        reseed();
        let reg = Arc::new(make());
        let (_tmp, mut e) = open_with(board, &reg, pre);
        let base = history_len(&e);
        let res = ticad_dsl::exec_line(&mut e, &line).unwrap_or_else(|| panic!("tl: no command in '{line}'"));
        let history = history_len(&e) - base;
        Leg::new("tl", res.reply.is_error, reply_text(&res.reply), res.reply.png.is_some(), history, saved_bytes(&mut e), String::new(), _tmp.dir_patterns())
    };
    let mcp_leg = {
        reseed();
        let reg = Arc::new(make());
        let name = mcp_name(&reg, id);
        let args = json_args(&params);
        let (_tmp, e) = open_with(board, &reg, pre);
        let handle = ticad_mcp::spawn_engine(e);
        // The uuid sequence is per thread: seed it on the commit thread, where the commands run.
        handle.query(|_| reseed());
        let base = handle.query(history_len).unwrap_or(0);
        let server = TicadServer::shared(handle.clone());
        let result = server.call_generated(&name, args.as_ref()).unwrap_or_else(|| {
            ticad_mcp::generated::call(&reg, &handle, &name, args.as_ref()).unwrap_or_else(|| panic!("no MCP tool {name} for {id}"))
        });
        let v = serde_json::to_value(&result).expect("tool result serialises");
        let text = v["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        let history = handle.query(history_len).unwrap_or(0) - base;
        let leg = Leg::new("MCP", v["isError"].as_bool().unwrap_or(false), text, has_image(&v), history, handle_saved_bytes(&handle), String::new(), _tmp.dir_patterns());
        let _ = handle.close_clean();
        leg
    };
    assert!(!registry_leg.is_error, "registry refused '{id}': {}", registry_leg.text);
    for leg in [&tl_leg, &mcp_leg] {
        assert!(!leg.is_error, "{}: refused '{id}': {}", leg.name, leg.text);
        assert!(!leg.text_compared() || reply_agrees(leg, &registry_leg, leg.name == "tl"), "{}: reply differs from the registry's: {:?} vs {:?}", leg.name, leg.text, registry_leg.text);
        assert!(leg.bytes == registry_leg.bytes, "{}: saved board differs from the registry's", leg.name);
    }
    assert!(registry_leg.history == 0 && tl_leg.history == 0 && mcp_leg.history == 0, "read-only command '{id}' added undo entries");
    registry_leg.text
}

/// The reply's text plus any warning, matching how MCP joins text blocks with a newline.
fn reply_text(r: &ticad_engine::Reply) -> String {
    match &r.warning {
        Some(w) if !(r.text.is_empty() && r.png.is_some()) => format!("{}\n{w}", r.text),
        Some(w) => w.clone(),
        None => r.text.clone(),
    }
}

/// The seed of the uuid sequence the parity legs use.
const PARITY_UUID_SEED: u64 = 0x7469_6361_6474_3134;

/// Start the uuid sequence of the parity legs again, so each leg mints the same uuids.
fn reseed() {
    ticad_core::set_uuid_sequence(Some((PARITY_UUID_SEED, 0)));
}

/// The outcome of one front-end.
struct Leg {
    name: &'static str,
    is_error: bool,
    text: String,
    /// The reply carries a picture (a route or view image).
    image: bool,
    history: i64,
    bytes: Vec<u8>,
    rules: String,
    dir_patterns: Vec<String>,
}

impl Leg {
    #[allow(clippy::too_many_arguments)]
    fn new(name: &'static str, is_error: bool, text: String, image: bool, history: i64, bytes: Vec<u8>, rules: String, dir_patterns: Vec<String>) -> Leg {
        Leg { name, is_error, text, image, history, bytes, rules, dir_patterns }
    }

    /// The reply text is compared unless the reply is a picture alone: the MCP server answers a
    /// terse route step with its image and no text block (`to_result`), and the tl front-end
    /// answers with no picture at all.
    fn text_compared(&self) -> bool {
        !(self.text.is_empty() && self.image)
    }
}

/// Whether an MCP tool result carries a picture.
fn has_image(v: &serde_json::Value) -> bool {
    v["content"].as_array().is_some_and(|c| c.iter().any(|b| b["type"] == "image"))
}

/// A per-leg temporary directory holding a copy of a board and its sibling project files.
/// Deleted when dropped.
struct TempBoardDir {
    dir: PathBuf,
    board: PathBuf,
}

impl TempBoardDir {
    /// Copy `src` and its sibling project files (`kicad_pro`, `kicad_prl`, `kicad_dru`,
    /// `fp-lib-table`, `sym-lib-table`) into a fresh temporary directory.
    ///
    /// Note: `.pretty` folders next to the board and `${KIPRJMOD}`-relative libraries are not
    /// copied.
    fn copy_board(src: &Path) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_parity_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)
            .unwrap_or_else(|err| panic!("create temp dir {}: {err}", dir.display()));

        let file_name = src
            .file_name()
            .unwrap_or_else(|| panic!("board path {} has no file name", src.display()));
        let board = dir.join(file_name);
        std::fs::copy(src, &board)
            .unwrap_or_else(|err| panic!("copy {} to {}: {err}", src.display(), board.display()));

        for ext in ["kicad_pro", "kicad_prl", "kicad_dru"] {
            let sibling = src.with_extension(ext);
            if sibling.is_file() {
                let dst = board.with_extension(ext);
                std::fs::copy(&sibling, &dst)
                    .unwrap_or_else(|err| panic!("copy {} to {}: {err}", sibling.display(), dst.display()));
            }
        }

        if let Some(parent) = src.parent() {
            for table in ["fp-lib-table", "sym-lib-table"] {
                let sibling = parent.join(table);
                if sibling.is_file() {
                    let dst = dir.join(table);
                    std::fs::copy(&sibling, &dst)
                        .unwrap_or_else(|err| panic!("copy {} to {}: {err}", sibling.display(), dst.display()));
                }
            }
        }

        Self { dir, board }
    }

    fn dir_patterns(&self) -> Vec<String> {
        let raw = self.dir.to_string_lossy().into_owned();
        let mut out = vec![raw.clone()];
        if let Ok(canon) = self.dir.canonicalize() {
            let c = canon.to_string_lossy().into_owned();
            if c != raw {
                out.push(c);
            }
        }
        out
    }
}

impl Drop for TempBoardDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Opens a fresh temporary copy of `board` on `reg`'s dispatch and runs the lines `pre` on it,
/// each of which must succeed.
fn open_with(board: &Path, reg: &Arc<Registry>, pre: &[&str]) -> (TempBoardDir, Engine) {
    let tmp = TempBoardDir::copy_board(board);
    let mut e = Engine::new();
    e.open(&tmp.board).unwrap_or_else(|err| panic!("open {}: {}", tmp.board.display(), err.0));
    e.set_dispatch(reg.clone());
    e.set_waiver_clock(|| 1_700_000_000_000);
    for line in pre {
        let r = ticad_dsl::exec_line(&mut e, line).unwrap_or_else(|| panic!("pre-line: no command in '{line}'"));
        assert!(!r.reply.is_error, "pre-line '{line}' refused: {}", r.reply.text);
    }
    (tmp, e)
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

/// Two footprints of one board that can stand for a channel and its copy, for sweeping
/// `reuse.replicate_routing`: the same library footprint, pads and side, with a net on a pad of
/// each.
pub struct ChannelTwins {
    /// Reference of the source footprint.
    pub source: String,
    /// Reference of the target footprint.
    pub target: String,
    /// `object.add track` properties for a short new track at that pad of the source.
    pub track: String,
}

/// The first such pair on `b`, if it has one.
pub fn channel_twins(b: &ticad_model::board::Board) -> Option<ChannelTwins> {
    let unique = |r: &str| b.footprints.iter().filter(|f| f.reference == r).count() == 1;
    let numbers = |f: &ticad_model::board::Footprint| {
        let mut v: Vec<String> = f.pads.iter().map(|p| p.number.clone()).collect();
        v.sort();
        v
    };
    let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "+_-/".contains(c));
    let mm = |n: i64| format!("{:.6}mm", n as f64 / 1e6);
    for a in b.footprints.iter().filter(|f| !f.lib_id.is_empty() && unique(&f.reference)) {
        for p in a.pads.iter().filter(|p| plain(b.net_name(p.net))) {
            let target = b.footprints.iter().find(|f| {
                f.uuid != a.uuid
                    && f.lib_id == a.lib_id
                    && f.layer == a.layer
                    && unique(&f.reference)
                    && numbers(f) == numbers(a)
                    && f.pads.iter().any(|q| q.number == p.number && !q.net.is_none())
            });
            if let Some(target) = target {
                let track = format!(
                    "Start={} {} End={} {} Width=0.2mm Layer={} Net={}",
                    mm(p.pos.x),
                    mm(p.pos.y),
                    mm(p.pos.x + 370_000),
                    mm(p.pos.y),
                    a.layer.name(),
                    b.net_name(p.net)
                );
                return Some(ChannelTwins { source: a.reference.clone(), target: target.reference.clone(), track });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::without_timings;

    #[test]
    fn without_timings_normalizes_seconds_and_subseconds() {
        assert_eq!(without_timings("FINISH in 1.1s: unrouted 2 -> 0"), "FINISH in Nms: unrouted 2 -> 0");
        assert_eq!(without_timings("FINISH in 764.9ms: unrouted 2 -> 0"), "FINISH in Nms: unrouted 2 -> 0");
        assert_eq!(without_timings("done in 5µs, 10us, 999ns"), "done in Nms, Nms, Nms");
        assert_eq!(without_timings("10sheets U1s 0.5mm"), "10sheets U1s 0.5mm");
    }
}
