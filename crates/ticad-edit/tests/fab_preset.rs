//! Registry- and engine-level round-trip tests for `fab.preset_save`, `fab.preset_load`,
//! and `fab.preset_list` (T2.529, REQ_OUT_184).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_fab_preset_cmd_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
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
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn read_dir_bytes(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            map.insert(name, std::fs::read(entry.path()).unwrap());
        }
    }
    map
}

#[test]
fn fab_preset_commands_round_trip_on_temp_board() {
    let (dir_a, board_a) = corpus_board_copy("a");
    let (dir_b, board_b) = corpus_board_copy("b");

    let cfg_a = r#"
[fields]
carry = ["mpn"]
ignore = ["description"]

[[output]]
generator = "excellon"
units = "inch"

[[output]]
generator = "bom"
file = "{board}-custom-bom.csv"
group_by = ["{value}", "{footprint}"]
columns = [["Qty", "{qty}"], ["Refs", "{refs}"], ["Val", "{value}"]]
"#;
    std::fs::write(dir_a.0.join("ticad.toml"), cfg_a).unwrap();

    let reg = registry();
    let mut engine_a = Engine::new();
    engine_a.open(&board_a).unwrap();

    let out_a = dir_a.0.join("out_a");
    let exp_a = reg.invoke(
        &mut engine_a,
        "fab.export",
        Params::new().text("path", out_a.to_string_lossy().as_ref()),
    );
    assert!(!exp_a.is_error, "fab.export A failed: {}", exp_a.text);

    // Save without explicit scope: resolves to project scope when a board is open.
    let save_reply = reg.invoke(
        &mut engine_a,
        "fab.preset_save",
        Params::new().text("name", "shop_setup"),
    );
    assert!(!save_reply.is_error, "fab.preset_save failed: {}", save_reply.text);

    let preset_a = dir_a.0.join("output_presets/shop_setup.toml");
    assert!(preset_a.is_file(), "expected project preset at {}", preset_a.display());

    let list_a = reg.invoke(&mut engine_a, "fab.preset_list", Params::new());
    assert!(!list_a.is_error, "fab.preset_list failed: {}", list_a.text);
    assert!(
        list_a.text.contains("shop_setup (project)"),
        "unexpected list output: {}",
        list_a.text
    );

    // Share the preset file into project B, which has comments and unrelated sections in ticad.toml.
    let preset_b_dir = dir_b.0.join("output_presets");
    std::fs::create_dir_all(&preset_b_dir).unwrap();
    std::fs::copy(&preset_a, preset_b_dir.join("shop_setup.toml")).unwrap();

    let cfg_b_path = dir_b.0.join("ticad.toml");
    let cfg_b_initial = "# Preserve project comment\n[paths]\nCUSTOM = \"/tmp/custom\"\n";
    std::fs::write(&cfg_b_path, cfg_b_initial).unwrap();

    let mut engine_b = Engine::new();
    engine_b.open(&board_b).unwrap();

    let load_reply = reg.invoke(
        &mut engine_b,
        "fab.preset_load",
        Params::new()
            .text("name", "shop_setup")
            .text("scope", "project"),
    );
    assert!(!load_reply.is_error, "fab.preset_load failed: {}", load_reply.text);

    let cfg_b_after = std::fs::read_to_string(&cfg_b_path).unwrap();
    assert!(
        cfg_b_after.contains("# Preserve project comment"),
        "comment lost:\n{cfg_b_after}"
    );
    assert!(
        cfg_b_after.contains("[paths]") && cfg_b_after.contains("CUSTOM = \"/tmp/custom\""),
        "[paths] lost:\n{cfg_b_after}"
    );

    let out_b = dir_b.0.join("out_b");
    let exp_b = reg.invoke(
        &mut engine_b,
        "fab.export",
        Params::new().text("path", out_b.to_string_lossy().as_ref()),
    );
    assert!(!exp_b.is_error, "fab.export B failed: {}", exp_b.text);

    assert_eq!(read_dir_bytes(&out_a), read_dir_bytes(&out_b));
}

#[test]
fn fab_preset_save_project_scope_requires_open_board() {
    let reg = registry();
    let mut engine = Engine::new();
    let r = reg.invoke(
        &mut engine,
        "fab.preset_save",
        Params::new()
            .text("name", "should_fail")
            .text("scope", "project"),
    );
    assert!(r.is_error, "expected error when no board is open");
}

#[test]
fn fab_preset_save_and_load_with_toml_exporter() {
    let (dir, board) = corpus_board_copy("toml_exp");
    let cfg_path = dir.0.join("ticad.toml");
    let cfg = r#"
[[exporter]]
id = "ext_neutral"
program = "python3"
args = ["-c", "import sys; sys.stdout.write(sys.stdin.read())"]
extension = "json"
title = "Neutral JSON"

[[output]]
generator = "ext_neutral"
name = "{board}-neutral.json"
"#;
    std::fs::write(&cfg_path, cfg).unwrap();

    let reg = registry();
    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    let save_reply = reg.invoke(
        &mut engine,
        "fab.preset_save",
        Params::new().text("name", "with_exporter"),
    );
    assert!(
        !save_reply.is_error,
        "fab.preset_save failed with TOML exporter: {}",
        save_reply.text
    );

    // Replace [[output]] while keeping [[exporter]], then reload the preset.
    let reset_cfg = r#"
[[exporter]]
id = "ext_neutral"
program = "python3"
args = ["-c", "import sys; sys.stdout.write(sys.stdin.read())"]
extension = "json"
title = "Neutral JSON"

[[output]]
generator = "bom"
"#;
    std::fs::write(&cfg_path, reset_cfg).unwrap();

    let load_reply = reg.invoke(
        &mut engine,
        "fab.preset_load",
        Params::new()
            .text("name", "with_exporter")
            .text("scope", "project"),
    );
    assert!(
        !load_reply.is_error,
        "fab.preset_load failed with TOML exporter: {}",
        load_reply.text
    );

    let after = std::fs::read_to_string(&cfg_path).unwrap();
    assert!(
        after.contains("generator = \"ext_neutral\""),
        "expected restored ext_neutral output in ticad.toml:\n{after}"
    );
}
