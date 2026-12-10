//! End-to-end tests for `fab.exporters` and `fab.export` with user-installed Python and
//! external exporters (T2.572, REQ_OUT_041).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry_with;
use ticad_edit::commands::script::PluginState;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_fab_exporters_cmd_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
    }
    let board = dir.path().join("pic_programmer.kicad_pcb");
    (dir, board)
}

#[test]
fn fab_exporters_lists_sorted_and_fab_export_runs_plugin_and_external() {
    let (dir, board) = corpus_board_copy("ok");

    let ext_script = dir.path().join("ext_export.py");
    std::fs::write(
        &ext_script,
        r#"import json, sys
data = json.load(sys.stdin)
sys.stdout.write(json.dumps({"count": len(data["components"])}))
"#,
    )
    .unwrap();

    let plugin_dir = dir.path().join("plugins").join("alpha_plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.py"),
        r#"import ticad

@ticad.exporter("alpha_py", title="Alpha Python Exporter", extension="pytxt")
def export_alpha(data):
    return f"components={len(data['components'])}\n"
"#,
    )
    .unwrap();

    std::fs::write(
        dir.path().join("ticad.toml"),
        format!(
            r#"[[exporter]]
id = "zeta_ext"
program = "python3"
args = ["{}"]
extension = "extjson"
title = "Zeta External Exporter"

[[output]]
generator = "alpha_py"

[[output]]
generator = "zeta_ext"
"#,
            ext_script.display()
        ),
    )
    .unwrap();

    let plugins = PluginState::new(Vec::new());
    let reg = registry_with(plugins);

    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(Arc::new(reg));
    let reload_reply = engine.invoke("plugin.reload", Params::new());
    assert!(
        !reload_reply.is_error && !reload_reply.text.contains("failed"),
        "plugin.reload failed: {}",
        reload_reply.text
    );

    // Verify `fab.exporters` lists both Python and external entries, sorted by ID.
    let list_reply = engine.invoke("fab.exporters", Params::new());
    assert!(!list_reply.is_error, "fab.exporters failed: {}", list_reply.text);
    let lines: Vec<&str> = list_reply.text.lines().collect();
    assert_eq!(lines.len(), 2, "expected 2 exporters, got:\n{}", list_reply.text);
    assert_eq!(lines[0], "alpha_py\tpython\tAlpha Python Exporter");
    assert_eq!(lines[1], "zeta_ext\texternal\tZeta External Exporter");

    // Verify `fab.export` runs both the Python plugin exporter (via PluginState::exporter_generators
    // and Engine::fab_export_reply_with) and the external exporter.
    let out_dir = dir.path().join("out");
    let mut p = Params::new();
    p.0.insert("path".into(), Value::Text(out_dir.display().to_string()));
    p.0.insert("refill".into(), Value::Bool(false));
    let export_reply = engine.invoke("fab.export", p);
    assert!(
        !export_reply.is_error,
        "fab.export failed: {}",
        export_reply.text
    );

    let py_out = std::fs::read_to_string(out_dir.join("pic_programmer.pytxt")).unwrap();
    assert!(py_out.starts_with("components="), "unexpected py output: {py_out}");

    let ext_out = std::fs::read_to_string(out_dir.join("pic_programmer.extjson")).unwrap();
    let ext_val: serde_json::Value = serde_json::from_str(&ext_out).unwrap();
    assert!(ext_val["count"].as_u64().unwrap() > 0);
    assert!(out_dir.join("pic_programmer-pos.csv").is_file());
}

#[test]
fn fab_export_reports_failed_exporter_after_writing_other_files() {
    let (dir, board) = corpus_board_copy("partial_fail");

    let fail_script = dir.path().join("fail_export.py");
    std::fs::write(
        &fail_script,
        "import sys\nsys.stdin.read()\nsys.stderr.write('boom from failing_ext\\n')\nsys.exit(3)\n",
    )
    .unwrap();

    let ok_script = dir.path().join("ok_export.py");
    std::fs::write(
        &ok_script,
        "import sys\nsys.stdin.read()\nsys.stdout.write('OK_FILE')\n",
    )
    .unwrap();

    std::fs::write(
        dir.path().join("ticad.toml"),
        format!(
            r#"[[exporter]]
id = "failing_ext"
program = "python3"
args = ["{}"]
extension = "fail"

[[exporter]]
id = "passing_ext"
program = "python3"
args = ["{}"]
extension = "ok"

[[output]]
generator = "failing_ext"

[[output]]
generator = "passing_ext"
"#,
            fail_script.display(),
            ok_script.display()
        ),
    )
    .unwrap();

    let plugins = PluginState::new(Vec::new());
    let reg = registry_with(plugins);

    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(Arc::new(reg));
    let reload_reply = engine.invoke("plugin.reload", Params::new());
    assert!(!reload_reply.is_error, "plugin.reload failed: {}", reload_reply.text);

    let out_dir = dir.path().join("out");
    let mut p = Params::new();
    p.0.insert("path".into(), Value::Text(out_dir.display().to_string()));
    p.0.insert("refill".into(), Value::Bool(false));
    let reply = engine.invoke("fab.export", p);

    assert!(reply.is_error, "expected fab.export error on failed generator, got: {}", reply.text);
    assert!(reply.text.contains("failing_ext"), "reply should name failed generator: {}", reply.text);
    assert!(reply.text.contains("boom from failing_ext"), "reply should include stderr: {}", reply.text);

    // Other outputs (including passing_ext and default outputs) were still written.
    assert_eq!(
        std::fs::read_to_string(out_dir.join("pic_programmer.ok")).unwrap(),
        "OK_FILE"
    );
    assert!(out_dir.join("pic_programmer-pos.csv").is_file());
}
