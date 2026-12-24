//! Crash capture acceptance tests (T5.010, REQ_UI_274). Each crash is a `ticad` child process with
//! its state directory in a temporary directory.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use ticad_engine::Engine;
use ticad_platform::crash as os;
use ticad_testkit::boards::BoardBuilder;

const SCHEMA_DOC: &str = include_str!("../../../docs/user/reference/schemas/crash-report.md");

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-crash-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn board(dir: &TempDir) -> PathBuf {
    let path = dir.0.join("SecretProject.kicad_pcb");
    BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 80.0, 60.0)
        .smd2("R91", 10.0, 20.0)
        .smd2("R92", 50.0, 20.0)
        .net("SECRET_NET", &[("R91", "2"), ("R92", "1")])
        .build()
        .save(Some(&path))
        .unwrap();
    path
}

/// Runs `ticad debug crash ARGS` with every per-user directory inside `dir`.
fn crash(dir: &TempDir, args: &[&str], proxy: Option<&str>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ticad"));
    c.args(["debug", "crash"]).args(args);
    for var in ["HOME", "XDG_STATE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "APPDATA", "LOCALAPPDATA"] {
        c.env(var, &dir.0);
    }
    if let Some(proxy) = proxy {
        for var in ["http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            c.env(var, proxy);
        }
        c.env_remove("no_proxy").env_remove("NO_PROXY");
    }
    c.output().expect("run ticad")
}

fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            found.push(path);
        }
    }
    found
}

/// The JSON files of the records under `dir` (the board's history has JSON files too).
fn records(dir: &TempDir) -> Vec<PathBuf> {
    let mut found = files(&dir.0, "json");
    found.retain(|p| p.parent().is_some_and(|d| d.ends_with("ticad/crashes")));
    found
}

/// The one record under `dir`: its JSON and its text form.
fn record(dir: &TempDir) -> (Value, String) {
    let json = records(dir);
    assert_eq!(json.len(), 1, "one record expected: {json:?}");
    let value = serde_json::from_str(&std::fs::read_to_string(&json[0]).unwrap()).expect("record is JSON");
    (value, std::fs::read_to_string(json[0].with_extension("txt")).expect("text form"))
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array().expect("array").iter().map(|s| s.as_str().expect("string")).collect()
}

// req: REQ_UI_274
#[test]
fn req_ui_274_crash_writes_local_record_and_sends_nothing() {
    let dir = TempDir::new("local");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", server.local_addr().unwrap());
    let path = board(&dir);
    let out = crash(&dir, &["panic", path.to_str().unwrap(), "board.info"], Some(&proxy));
    assert_eq!(out.status.code(), Some(101), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("test panic"), "the usual message is still printed");
    let (json, text) = record(&dir);
    assert_eq!(json["kind"], "panic");
    assert_eq!(json["thread"], "main");
    assert_eq!(json["ticad"]["version"], env!("CARGO_PKG_VERSION"));
    // Function names, or offsets when the program under test is stripped.
    assert!(strings(&json["backtrace"]).iter().any(|f| f.contains("test_hook") || f.starts_with("ticad+0x")), "{json:#}");
    assert_eq!(strings(&json["commands"]), ["board.info"]);
    assert!(text.starts_with("ticad crash report\nkind: panic\n"), "{text}");
    assert_eq!(server.accept().map(|_| ()).map_err(|e| e.kind()), Err(std::io::ErrorKind::WouldBlock));
}

#[test]
fn crash_on_a_worker_thread_is_captured() {
    let dir = TempDir::new("worker");
    let out = crash(&dir, &["worker"], None);
    assert!(out.status.success(), "{out:?}");
    let (json, _) = record(&dir);
    assert_eq!(json["thread"], "crash-test-worker");
    assert_eq!(json["kind"], "panic");
}

#[test]
fn crash_by_fatal_signal_is_recorded_and_the_process_still_dies_of_it() {
    if !os::FATAL_SIGNALS {
        return;
    }
    // The last case faults with SIGSEGV, then std reports the overflow and aborts, so the
    // process ends with SIGABRT (6) while the record names the fault.
    for (kind, signal, number) in [("segv", "SIGSEGV", 11), ("abort", "SIGABRT", 6), ("overflow", "SIGSEGV", 6)] {
        let dir = TempDir::new(kind);
        let out = crash(&dir, &[kind], None);
        assert_eq!(os::ending_signal(out.status), Some(number), "{kind}: {out:?}");
        // The abort that follows a stack overflow adds no second record.
        let records: Vec<Value> = records(&dir).iter().map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).expect("JSON")).collect();
        assert_eq!(records.len(), 1, "{kind}: {records:?}");
        // A stack overflow is SIGBUS rather than SIGSEGV on some systems.
        assert!(records[0]["signal"] == signal || kind == "overflow" && records[0]["signal"] == "SIGBUS", "{records:?}");
        assert_eq!(records[0]["kind"], "signal");
        assert_eq!(records[0]["thread"], if os::THREAD_NAMES { "main" } else { "" });
        validate(&records[0], &schema(), "record");
        if os::RAW_BACKTRACE {
            assert!(strings(&records[0]["backtrace"]).iter().any(|f| f.starts_with("ticad+0x")), "{records:?}");
        }
        if kind == "overflow" {
            assert!(String::from_utf8_lossy(&out.stderr).contains("overflowed its stack"), "{out:?}");
        }
    }
}

fn schema() -> Value {
    let block = SCHEMA_DOC.split("```json schema\n").nth(1).and_then(|s| s.split("\n```").next()).expect("schema block");
    serde_json::from_str(block).expect("schema is JSON")
}

/// Checks `value` against the JSON Schema keywords the documented schema uses; any other keyword
/// fails, so that nothing in the document goes unchecked.
fn validate(value: &Value, schema: &Value, at: &str) {
    for (key, rule) in schema.as_object().expect("schema object") {
        match key.as_str() {
            "$schema" | "title" => {}
            "const" => assert_eq!(value, rule, "{at}"),
            "enum" => assert!(rule.as_array().unwrap().contains(value), "{at}: {value}"),
            "type" => {
                let is = |t: &Value| match t.as_str().unwrap() {
                    "object" => value.is_object(),
                    "array" => value.is_array(),
                    "string" => value.is_string(),
                    "integer" => value.is_u64(),
                    "null" => value.is_null(),
                    other => panic!("type {other}"),
                };
                assert!(rule.as_array().map_or_else(|| is(rule), |any| any.iter().any(is)), "{at}: {value}");
            }
            "required" => {
                for name in strings(rule) {
                    assert!(value.get(name).is_some(), "{at}: {name} missing");
                }
            }
            "additionalProperties" => {
                assert_eq!(rule, &Value::Bool(false), "{at}");
                for name in value.as_object().unwrap().keys() {
                    assert!(schema["properties"].get(name).is_some(), "{at}: {name} is not documented");
                }
            }
            "properties" => {
                for (name, sub) in rule.as_object().unwrap() {
                    if let Some(v) = value.get(name) {
                        validate(v, sub, &format!("{at}.{name}"));
                    }
                }
            }
            "items" => {
                for v in value.as_array().unwrap() {
                    validate(v, rule, &format!("{at}[]"));
                }
            }
            "maxItems" => assert!(value.as_array().unwrap().len() as u64 <= rule.as_u64().unwrap(), "{at}"),
            other => panic!("schema keyword {other} is not checked"),
        }
    }
}

/// The text form the document describes, filled from the JSON form.
fn text_of(json: &Value) -> String {
    let form = SCHEMA_DOC.split("```text\n").nth(1).and_then(|s| s.split("```").next()).expect("text block");
    let lines = |v: &Value| strings(v).iter().map(|s| format!("  {s}\n")).collect::<String>();
    let s = |v: &Value, none: &str| v.as_str().unwrap_or(none).to_owned();
    form.replace("  <frame>\n", &lines(&json["backtrace"]))
        .replace("  <command>\n", &lines(&json["commands"]))
        .replace("<kind>", &s(&json["kind"], ""))
        .replace("<signal>", &s(&json["signal"], "none"))
        .replace("<time_unix_ms>", &json["time_unix_ms"].to_string())
        .replace("<version>", &s(&json["ticad"]["version"], ""))
        .replace("<commit>", &s(&json["ticad"]["commit"], ""))
        .replace("<os>", &s(&json["platform"]["os"], ""))
        .replace("<arch>", &s(&json["platform"]["arch"], ""))
        .replace("<os_release>", &s(&json["platform"]["os_release"], ""))
        .replace("<gpu>", &s(&json["platform"]["gpu"], "unknown"))
        .replace("<thread>", &s(&json["thread"], ""))
}

// req: REQ_UI_274
#[test]
fn crash_record_matches_documented_schema() {
    for kind in ["panic", "abort"] {
        if kind == "abort" && !os::FATAL_SIGNALS {
            continue;
        }
        let dir = TempDir::new("schema");
        let path = board(&dir);
        crash(&dir, &[kind, path.to_str().unwrap(), "board.info"], None);
        let (json, text) = record(&dir);
        validate(&json, &schema(), "record");
        assert_eq!(text, text_of(&json), "{kind}");
    }
}

// req: REQ_UI_274
#[test]
fn crash_record_has_no_paths_or_parameters() {
    for kind in ["panic", "segv"] {
        if kind == "segv" && !os::FATAL_SIGNALS {
            continue;
        }
        let dir = TempDir::new("private");
        let path = board(&dir);
        let out = crash(&dir, &[kind, path.to_str().unwrap(), "place.move", "reference=R91", "x=12.345", "y=23.456"], None);
        assert!(!out.status.success());
        let (json, text) = record(&dir);
        assert_eq!(strings(&json["commands"]), ["place.move"], "{out:?}");
        let raw = std::fs::read_to_string(&records(&dir)[0]).unwrap();
        let dir_name = dir.0.file_name().unwrap().to_str().unwrap();
        for secret in [dir_name, "SecretProject", "secret", "SECRET_NET", "R91", "12.345", "23.456", "kicad_pcb", "/home/", ".rs:"] {
            assert!(!raw.contains(secret) && !text.contains(secret), "{kind}: {secret} in {text}");
        }
        assert!(strings(&json["backtrace"]).iter().all(|f| !f.contains(['/', '\\'])), "{text}");
    }
}

#[test]
fn crash_leaves_the_recovery_journal_to_restore_the_board() {
    for kind in ["panic", "segv"] {
        if kind == "segv" && !os::FATAL_SIGNALS {
            continue;
        }
        let dir = TempDir::new("recovery");
        let path = board(&dir);
        let saved = std::fs::read(&path).unwrap();
        let out = crash(&dir, &[kind, path.to_str().unwrap(), "place.move", "reference=R91", "x=30", "y=40"], None);
        assert!(!out.status.success(), "{out:?}");
        assert_eq!(std::fs::read(&path).unwrap(), saved, "the board file is not written by a crash");
        let mut engine = Engine::new();
        engine.open_with_recovery(&path, true).expect("reopen");
        let board = engine.board().expect("board");
        let moved = board.footprints.iter().find(|f| f.reference == "R91").expect("R91");
        assert_eq!((moved.pos.x, moved.pos.y), (30_000_000, 40_000_000), "{kind}");
        engine.close_clean().unwrap();
    }
}
