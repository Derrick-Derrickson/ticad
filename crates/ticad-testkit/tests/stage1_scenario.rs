//! Stage 1 end-to-end scenario (T1.150). The scenario exercises the stage as a whole and runs it
//! three times: as a tl script, through the MCP generated tools (on a commit thread, as `ticad mcp`
//! does), and as a Python script (`ticad.invoke`, through ticad-script). The tl leg calls
//! `ticad_dsl::exec_script` in this process rather than the `ticad exec` binary; `ticad exec` is a
//! thin wrapper of that call (it passes `keep_going` as true, the leg as false, so a refused line
//! stops the leg at once). The steps are
//! one list of tl lines; every leg runs the same steps through its own front end, using only
//! registry commands.
//!
//! The worker pool is global to a process, so each leg runs in a child process (this test binary,
//! re-run with `stage1_scenario_child`) that builds the pool with 1 or with 8 threads first. The
//! parent compares the leg directories byte for byte: the saved board, the project and rule files
//! and every fabrication file. Each child also checks that `check.drc` reports 0 violations, and
//! that undoing to the start gives the bytes saved right after `board.new` and redoing to the end
//! gives the end bytes.
//! The scratch directory is removed by a drop guard in the parent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;
use ticad_mcp::TicadServer;
use ticad_script::{Host, Scripts};
use ticad_testkit::fixture;

/// Set in the child processes: the leg to run (`tl`, `mcp` or `python`).
const LEG_ENV: &str = "TICAD_STAGE1_LEG";
/// Set in the child processes: the worker-pool thread count.
const THREADS_ENV: &str = "TICAD_STAGE1_THREADS";
/// Set in the child processes: the directory the leg works in and leaves its files in.
const DIR_ENV: &str = "TICAD_STAGE1_DIR";

/// The legs, in the order the parent runs them.
const LEGS: [&str; 3] = ["tl", "mcp", "python"];

/// The seed of the uuid sequence every leg uses, so the three legs mint the same uuids.
const UUID_SEED: u64 = 0x7469_6361_6474_3135;

/// The marker a Python leg prints before each reply, so the replies can be split apart again.
const REPLY_MARK: &str = "@@REPLY@@";

/// The steps of the scenario. `dir` receives the board and the fabrication files.
fn scenario(dir: &Path) -> Vec<String> {
    let d = dir.display();
    let net = fixture("stage1/stage1.net");
    let lib = fixture("stage1/lib");
    let pos = fixture("stage1/positions.csv");
    let tpl = fixture("stage1/six-layer");
    let materials = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/materials/generic.toml");
    let profile = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/profiles/generic-class2.toml");
    let mut steps = vec![
        format!("board.new path={d}/s.kicad_pcb template={}", tpl.display()),
        format!("board.save path={d}/start.kicad_pcb"),
    ];
    // Six copper layers from the template; dielectrics between them, the first with a library material.
    for (name, at) in [("prepreg1", 1), ("core1", 3), ("prepreg2", 5), ("core2", 7), ("prepreg3", 9)] {
        steps.push(format!("stack.insert_layer {name} dielectric 0.2mm {at}"));
    }
    steps.push(format!("stack.set_material prepreg1 \"Generic FR-4\" {materials}"));
    steps.extend([
        format!("netlist.import path={} libs={}", net.display(), lib.display()),
        "netclass.assign /DATA-* Bus".into(),
        "netclass Bus width=0.2".into(),
        "netclass Power width=0.5".into(),
        "diffpair.define USB /USB_P /USB_N".into(),
        "area.add room F.Cu 2,2 8,8 class=Analog name=RF".into(),
        "rule.add rf_clear clearance \"A.intersectsArea('RF')\" - \"min=0.4\"".into(),
        format!("rules.load_profile {profile}"),
        format!("place.table {}", pos.display()),
        "route.begin R1.2 layer=F.Cu".into(),
        "route.to pad=R3.1".into(),
        "route.commit".into(),
        "route.finish".into(),
        "zone GND F.Cu 1,1 59,44 clearance=0.3".into(),
        "zone.fill_all".into(),
        "dimension.add aligned R1.1 R2.1".into(),
        "table.add_generated stack x=50 y=5".into(),
        "barcode.add qrcode STAGE1 x=50 y=40".into(),
        "variant.add Production".into(),
        "variant.select Production".into(),
        "variant.set R3 fitted=no".into(),
        "zone.fill_all".into(),
        "check.drc".into(),
        format!("fab.export {d}/fab"),
        format!("board.save path={d}/s.kicad_pcb"),
    ]);
    steps
}

/// The steps that undo the whole history and redo it, given the number of history entries.
fn undo_redo(dir: &Path, entries: usize) -> Vec<String> {
    let d = dir.display();
    let mut steps = vec!["edit.undo".to_owned(); entries];
    steps.push(format!("board.save path={d}/undo.kicad_pcb"));
    steps.extend(vec!["edit.redo".to_owned(); entries]);
    steps.push(format!("board.save path={d}/redo.kicad_pcb"));
    steps
}

/// A leg's front end: it runs tl lines and returns one reply text per line; any refusal panics.
trait Front {
    fn run(&mut self, steps: &[String]) -> Vec<String>;
    /// The number of undo steps in the history.
    fn entries(&mut self) -> usize;
}

fn reseed() {
    ticad_core::set_uuid_sequence(Some((UUID_SEED, 0)));
}

fn history_len(e: &Engine) -> usize {
    e.s().map(|s| s.history().len()).unwrap_or(0)
}

/// The tl front end: `exec_script` on an engine on this thread, the call `ticad exec` makes.
struct TlFront {
    e: Engine,
}

impl TlFront {
    fn new() -> TlFront {
        reseed();
        let reg = Arc::new(ticad_edit::commands::registry());
        let mut e = Engine::new();
        e.set_dispatch(reg.clone());
        TlFront { e }
    }
}

impl Front for TlFront {
    fn run(&mut self, steps: &[String]) -> Vec<String> {
        let res = ticad_dsl::exec_script(&mut self.e, &steps.join("\n"), false);
        assert_eq!(res.len(), steps.len(), "tl: the script stopped early");
        res.iter()
            .map(|r| {
                assert!(!r.reply.is_error, "tl refused '{}': {}", r.line, r.reply.text);
                r.reply.text.clone()
            })
            .collect()
    }

    fn entries(&mut self) -> usize {
        history_len(&self.e)
    }
}

/// The MCP front end: the generated tools of the server, called on the board's commit thread.
struct McpFront {
    reg: Arc<Registry>,
    handle: Arc<EngineHandle>,
    server: TicadServer,
}

impl McpFront {
    fn new() -> McpFront {
        let reg = Arc::new(ticad_edit::commands::registry());
        let mut e = Engine::new();
        e.set_dispatch(reg.clone());
        let handle = ticad_mcp::spawn_engine(e);
        // The uuid sequence is per thread: seed it on the commit thread, where the commands run.
        handle.query(|_| reseed());
        let server = TicadServer::shared(handle.clone());
        McpFront { reg, handle, server }
    }
}

impl Front for McpFront {
    fn run(&mut self, steps: &[String]) -> Vec<String> {
        steps
            .iter()
            .map(|line| {
                let (id, params) = parse(&self.reg, line);
                let name = mcp_name(&self.reg, &id);
                let args = json_args(&params);
                let result = self.server.call_generated(&name, args.as_ref()).unwrap_or_else(|| {
                    ticad_mcp::generated::call(&self.reg, &self.handle, &name, args.as_ref()).unwrap_or_else(|| panic!("no MCP tool {name} for {id}"))
                });
                let v = serde_json::to_value(&result).expect("tool result serialises");
                assert!(!v["isError"].as_bool().unwrap_or(false), "MCP refused '{line}': {v}");
                v["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
            })
            .collect()
    }

    fn entries(&mut self) -> usize {
        self.handle.query(history_len).unwrap_or(0)
    }
}

/// The Python front end: one script per call, reaching the board through `ticad.invoke`.
struct PyFront {
    host: Arc<PyHost>,
    reg: Arc<Registry>,
}

/// The commit thread of the Python leg: it owns the engine and runs every job sent to it.
type Job = Box<dyn FnOnce(&mut Engine) + Send>;

struct PyHost {
    tx: Mutex<mpsc::Sender<Job>>,
    reg: Arc<Registry>,
}

impl PyHost {
    fn spawn() -> Arc<PyHost> {
        let (tx, rx) = mpsc::channel::<Job>();
        let reg = Arc::new(ticad_edit::commands::registry());
        let thread_reg = reg.clone();
        std::thread::spawn(move || {
            reseed();
            let mut e = Engine::new();
            e.set_dispatch(thread_reg.clone());
            for job in rx {
                job(&mut e);
            }
        });
        Arc::new(PyHost { tx: Mutex::new(tx), reg })
    }

    /// Runs `f` on the engine's thread and waits for its answer.
    fn ask<T: Send + 'static>(&self, f: impl FnOnce(&mut Engine) -> T + Send + 'static) -> T {
        let (rtx, rrx) = mpsc::channel();
        self.tx.lock().unwrap().send(Box::new(move |e: &mut Engine| {
            let _ = rtx.send(f(e));
        })).expect("engine thread alive");
        rrx.recv().expect("engine answered")
    }
}

impl Host for PyHost {
    fn invoke(&self, id: &str, params: Params) -> ticad_engine::Reply {
        let id = id.to_owned();
        let reg = self.reg.clone();
        self.ask(move |e| reg.invoke(e, &id, params))
    }

    fn tl(&self, line: &str) -> ticad_engine::Reply {
        let line = line.to_owned();
        self.ask(move |e| ticad_dsl::exec_line(e, &line).map(|r| r.reply).unwrap_or_else(|| ticad_engine::Reply::error("no command")))
    }
}

impl PyFront {
    fn new() -> PyFront {
        let host = PyHost::spawn();
        let reg = host.reg.clone();
        PyFront { host, reg }
    }
}

impl Front for PyFront {
    fn run(&mut self, steps: &[String]) -> Vec<String> {
        let mut src = String::from("import ticad\n");
        for line in steps {
            let (id, params) = parse(&self.reg, line);
            let kwargs: Vec<String> = params.0.iter().map(|(k, v)| format!("{}: {}", py_str(k), py_value(v))).collect();
            src.push_str(&format!("print({}+ticad.invoke({}, **{{{}}}))\n", py_str(REPLY_MARK), py_str(&id), kwargs.join(", ")));
        }
        let scripts = Scripts::new(self.host.clone());
        let result = scripts.run(&src).wait();
        assert!(result.error.is_none(), "python leg: {}", result.error.unwrap_or_default());
        let replies: Vec<String> = result.output.split(REPLY_MARK).skip(1).map(|r| r.strip_suffix('\n').unwrap_or(r).to_owned()).collect();
        assert_eq!(replies.len(), steps.len(), "python leg: one reply per step");
        replies
    }

    fn entries(&mut self) -> usize {
        self.host.ask(|e| history_len(e))
    }
}

/// The registry ID and parameters of a tl line.
fn parse(reg: &Registry, line: &str) -> (String, Params) {
    ticad_dsl::generated::parse_line(reg, line).unwrap_or_else(|e| panic!("parse '{line}': {e}")).unwrap_or_else(|| panic!("no command in '{line}'"))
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

/// A Python literal for a string.
fn py_str(s: &str) -> String {
    serde_json::to_string(s).expect("string serialises")
}

/// A Python literal for a command parameter: lengths and angles as floats in mm and degrees.
fn py_value(v: &Value) -> String {
    match v {
        Value::Text(s) => py_str(s),
        Value::Int(i) => i.to_string(),
        Value::Num(n) | Value::Angle(n) => format!("{n:?}"),
        Value::Bool(b) => if *b { "True".into() } else { "False".into() },
        Value::Length(nm) => format!("{:?}", *nm as f64 / 1_000_000.0),
    }
}

/// Runs the whole scenario on one leg in this process and checks the leg's own invariants.
fn run_leg(leg: &str, dir: &Path) {
    let mut front: Box<dyn Front> = match leg {
        "tl" => Box::new(TlFront::new()),
        "mcp" => Box::new(McpFront::new()),
        "python" => Box::new(PyFront::new()),
        other => panic!("unknown leg {other}"),
    };
    let steps = scenario(dir);
    let replies = front.run(&steps);
    let drc = steps.iter().position(|s| s == "check.drc").expect("scenario checks DRC");
    assert!(replies[drc].starts_with("DRC 0 violations"), "{leg}: DRC reported {}", replies[drc]);

    // Undo to the start, then redo to the end: the bytes must be those of the start and the end.
    let entries = front.entries();
    assert!(entries > 0, "{leg}: the scenario made no undo steps");
    front.run(&undo_redo(dir, entries));
    let start = std::fs::read(dir.join("start.kicad_pcb")).expect("start board saved");
    let undone = std::fs::read(dir.join("undo.kicad_pcb")).expect("undone board saved");
    let end = std::fs::read(dir.join("s.kicad_pcb")).expect("end board saved");
    let redone = std::fs::read(dir.join("redo.kicad_pcb")).expect("redone board saved");
    assert!(undone == start, "{leg}: undo to the start does not give the bytes saved right after board.new");
    assert!(redone == end, "{leg}: redo to the end does not give the saved end bytes");
}

/// Removes its directory when dropped, so nothing is left in the temp directory.
struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Validate and normalize the UTC ISO-8601 timestamp prefix (`[YYYY-MM-DDTHH:MM:SS.mmmZ]`)
/// on ECO log entry headers so legs run at different wall-clock times can be compared byte for byte.
fn normalize_eco_log(bytes: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(bytes).expect("ECO log is valid UTF-8");
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix('[')
            && let Some((ts, after)) = rest.split_once(']')
            && after.starts_with(" ")
        {
            let b = ts.as_bytes();
            let valid_iso = b.len() == 24
                && b[4] == b'-'
                && b[7] == b'-'
                && b[10] == b'T'
                && b[13] == b':'
                && b[16] == b':'
                && b[19] == b'.'
                && b[23] == b'Z'
                && b.iter().enumerate().all(|(i, c)| matches!(i, 4 | 7 | 10 | 13 | 16 | 19 | 23) || c.is_ascii_digit());
            assert!(valid_iso, "ECO log header has malformed timestamp: {ts:?}");
            out.push_str("[<TIMESTAMP>]");
            out.push_str(after);
            continue;
        }
        out.push_str(line);
    }
    out.into_bytes()
}

/// Every file under `dir`, by path relative to it.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("leg directory readable") {
            let path = entry.expect("directory entry").path();
            // Skip local history stores (.<stem>.ticad-history): entry filenames are timestamped
            // per-machine local history, not deterministic board/fab outputs.
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".ticad-history"))
            {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).expect("under the leg directory").to_string_lossy().replace('\\', "/");
                out.insert(rel, std::fs::read(&path).expect("file readable"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Each leg at 1 and at 8 threads gives the same board, rule file, project file and fabrication files.
#[test]
fn stage1_scenario_three_front_ends_give_identical_board_and_outputs() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    static N: AtomicUsize = AtomicUsize::new(0);
    let root = ScratchDir(std::env::temp_dir().join(format!("ticad_stage1_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::create_dir_all(&root.0).expect("scratch directory");
    let exe = std::env::current_exe().expect("test binary");

    let mut runs: Vec<(String, BTreeMap<String, Vec<u8>>)> = Vec::new();
    for threads in [1usize, 8] {
        for leg in LEGS {
            let dir = root.0.join(format!("t{threads}-{leg}"));
            std::fs::create_dir_all(&dir).expect("leg directory");
            let stage1_pretty = fixture("stage1/lib/Stage1.pretty");
            std::fs::write(
                dir.join("fp-lib-table"),
                format!(
                    "(fp_lib_table\n  (version 7)\n  (lib (name \"Stage1\")(type \"KiCad\")(uri \"{}\")(options \"\")(descr \"\"))\n)\n",
                    stage1_pretty.display()
                ),
            )
            .expect("write fp-lib-table");
            let out = Command::new(&exe)
                .args(["--exact", "stage1_scenario_child", "--nocapture", "--test-threads=1"])
                .env(LEG_ENV, leg)
                .env(THREADS_ENV, threads.to_string())
                .env(DIR_ENV, &dir)
                .output()
                .expect("run the leg in a child process");
            assert!(
                out.status.success(),
                "leg {leg} at {threads} threads failed:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            runs.push((format!("{leg} at {threads} threads"), tree(&dir)));
        }
    }

    let (first_name, first) = &runs[0];
    for key in ["s.kicad_pcb", "s.kicad_pro", "s.kicad_dru"] {
        assert!(first.contains_key(key), "the scenario did not write {key}");
    }
    assert!(first.keys().filter(|k| k.starts_with("fab/")).count() >= 1, "the scenario wrote no fabrication files");
    for (name, files) in &runs[1..] {
        let keys: Vec<&String> = first.keys().chain(files.keys()).collect();
        for key in keys {
            let equal = if key.ends_with(".ticad.eco.log") {
                match (first.get(key), files.get(key)) {
                    (Some(a), Some(b)) => normalize_eco_log(a) == normalize_eco_log(b),
                    (None, None) => true,
                    _ => false,
                }
            } else {
                first.get(key) == files.get(key)
            };
            assert!(equal, "{name} differs from {first_name} in {key}");
        }
    }
}

/// The leg the parent asks a child process to run. It does nothing unless the parent set the
/// environment, so a plain test run skips it.
#[test]
fn stage1_scenario_child() {
    let Some(leg) = std::env::var_os(LEG_ENV) else {
        return;
    };
    let threads: usize = std::env::var(THREADS_ENV).expect("thread count").parse().expect("thread count is a number");
    let dir = PathBuf::from(std::env::var_os(DIR_ENV).expect("leg directory"));
    // The limit is set before the process's one pool is first used: the leg's engine work, and
    // the parallel steps inside it, then run on exactly `threads` workers.
    ticad_engine::set_default_threads(threads);
    assert_eq!(ticad_engine::shared_jobs().threads(), threads);
    run_leg(&leg.to_string_lossy(), &dir);
}
