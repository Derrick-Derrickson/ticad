//! Command integration tests for `check.report` (T2.557, REQ_RUL_166).

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

#[test]
fn check_report_command_writes_text_html_and_json() {
    let dir = std::env::temp_dir().join(format!("ticad-check-report-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let reg = registry();
    let mut eng = Engine::new();
    let board_path = dir.join("board.kicad_pcb");
    eng.new_board(&board_path, 2, &[], None).unwrap();

    let txt = dir.join("out.txt");
    let mut p = Params::new();
    p.0.insert("file".into(), Value::Text(txt.to_string_lossy().into_owned()));
    p.0.insert("format".into(), Value::Text("text".into()));
    let r = reg.invoke(&mut eng, "check.report", p);
    assert!(!r.is_error, "text report failed: {}", r.text);
    let txt_body = std::fs::read_to_string(&txt).unwrap();
    assert!(txt_body.contains("[Violations by severity]"));
    assert!(txt_body.contains("[Rule set summary]"));

    let html = dir.join("out.html");
    let mut p = Params::new();
    p.0.insert("file".into(), Value::Text(html.to_string_lossy().into_owned()));
    let r = reg.invoke(&mut eng, "check.report", p);
    assert!(!r.is_error, "html auto report failed: {}", r.text);
    let html_body = std::fs::read_to_string(&html).unwrap();
    assert!(html_body.starts_with("<!DOCTYPE html>"));

    let json = dir.join("out.json");
    let mut p = Params::new();
    p.0.insert("file".into(), Value::Text(json.to_string_lossy().into_owned()));
    p.0.insert("format".into(), Value::Text("json".into()));
    let r = reg.invoke(&mut eng, "check.report", p);
    assert!(!r.is_error, "json report failed: {}", r.text);
    let json_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(json_val["schema_version"].as_u64(), Some(1));

    let mut p = Params::new();
    p.0.insert("file".into(), Value::Text(txt.to_string_lossy().into_owned()));
    p.0.insert("format".into(), Value::Text("xml".into()));
    let bad = reg.invoke(&mut eng, "check.report", p);
    assert!(bad.is_error);

    let _ = std::fs::remove_dir_all(&dir);
}
