//! Repeat last command (REQ_UI_211, UIG-065).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::repeat::is_repeatable;
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_repeat_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine_on_copy(tag: &str, reg: Arc<Registry>) -> (TempDir, Engine) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let mut e = Engine::new();
    e.open(&dir.0.join("pic_programmer.kicad_pcb")).unwrap();
    e.set_dispatch(reg);
    (dir, e)
}

fn saved(e: &mut Engine) -> Vec<u8> {
    ticad_testkit::saved_bytes(e)
}

fn history_len(e: &Engine) -> usize {
    e.s().unwrap().history().len()
}

// req: REQ_UI_211
#[test]
fn req_ui_211_repeat_last_command() {
    let reg_a = Arc::new(registry());
    let reg_b = Arc::new(registry());
    let (_dir_a, mut a) = engine_on_copy("a", reg_a.clone());
    let (_dir_b, mut b) = engine_on_copy("b", reg_b);

    // Nothing repeatable has run yet: edit.repeat is disabled and errors cleanly.
    assert!(reg_a.enabled("edit.repeat", &a).is_err());
    let empty = a.invoke("edit.repeat", Params::new());
    assert!(empty.is_error, "expected error before any command, got: {}", empty.text);

    // Invoke a repeatable command with parameters (via alias too, as tl/MCP can).
    let flip_params = || Params::new().text("ref", "U3").text("axis", "left-right");
    let r1 = a.invoke("flip", flip_params());
    assert!(!r1.is_error, "{}", r1.text);
    let after_one = saved(&mut a);
    let hist_after_one = history_len(&a);

    // View commands do not replace the remembered command.
    let v1 = a.invoke("view.units", Params::new().text("unit", "mil"));
    assert!(!v1.is_error, "{}", v1.text);
    let v2 = a.invoke("view.toggle_units", Params::new());
    assert!(!v2.is_error, "{}", v2.text);

    // Repeating now runs place.flip U3 axis=left-right again in one undo step.
    assert!(reg_a.enabled("edit.repeat", &a).is_ok());
    let rep = a.invoke("edit.repeat", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(history_len(&a), hist_after_one + 1, "repeat must produce one undo step");

    // On board b, invoke place.flip twice directly: boards must match.
    assert!(!b.invoke("place.flip", flip_params()).is_error);
    assert!(!b.invoke("place.flip", flip_params()).is_error);
    assert_eq!(saved(&mut a), saved(&mut b), "invoke + repeat must match invoking twice");

    // Undoing the repeat returns to the state after the first invocation.
    assert!(!a.invoke("edit.undo", Params::new()).is_error);
    assert_eq!(saved(&mut a), after_one);

    // Repeating via Registry::invoke directly (as MCP does) also works, and edit.repeat itself
    // does not overwrite the remembered command so a second repeat runs place.flip again.
    let rep2 = reg_a.invoke(&mut a, "repeat", Params::new());
    assert!(!rep2.is_error, "{}", rep2.text);
    assert_eq!(saved(&mut a), saved(&mut b));
}

#[test]
fn repeat_excludes_selection_and_failed_commands_and_restarts_tools() {
    let mut reg = Registry::new();
    ticad_edit::commands::edit::register(&mut reg).unwrap();

    let tool_starts = Arc::new(AtomicUsize::new(0));
    let tool_starts_c = tool_starts.clone();
    let mut tool_spec = CommandSpec::new("tool.route", "Start route tool");
    tool_spec.description = "Start the interactive routing tool.".into();
    tool_spec.keywords = vec!["route".into(), "tool".into()];
    tool_spec.menu = Some("Route/Interactive".into());
    tool_spec.example = Some("tool.route width=0.25mm".into());
    tool_spec.params = vec![ParamSpec::optional("width", ParamType::Length, ticad_engine::command::Value::Length(200_000)).unit("mm")];
    reg.register(
        tool_spec,
        Box::new(move |_, p| {
            let n = tool_starts_c.fetch_add(1, Ordering::SeqCst) + 1;
            Reply::text(format!("started:{n}:{}", p.length("width").unwrap_or(0)))
        }),
    )
    .unwrap();

    let mut sel_spec = CommandSpec::new("select.all", "Select all");
    sel_spec.description = "Select all objects.".into();
    sel_spec.keywords = vec!["select".into()];
    sel_spec.menu = Some("Edit/Select all".into());
    sel_spec.example = Some("select.all".into());
    reg.register(sel_spec, Box::new(|_, _| Reply::text("selected"))).unwrap();

    let mut fail_spec = CommandSpec::new("edit.fail_test", "Fail test");
    fail_spec.description = "Always fail for testing.".into();
    fail_spec.keywords = vec!["fail".into()];
    fail_spec.menu = Some("Edit/Fail".into());
    fail_spec.example = Some("edit.fail_test".into());
    reg.register(fail_spec, Box::new(|_, _| Reply::error("boom"))).unwrap();

    assert!(!is_repeatable("view.render"));
    assert!(!is_repeatable("select.all"));
    assert!(!is_repeatable("selection.clear"));
    assert!(!is_repeatable("edit.repeat"));
    assert!(is_repeatable("tool.route"));

    let mut e = Engine::new();
    // Start the tool with a parameter.
    let r = reg.invoke(&mut e, "tool.route", Params::new().text("width", "0.25mm"));
    assert_eq!(r.text, "started:1:250000");

    // Selection and failed commands do not replace the remembered tool command.
    assert!(!reg.invoke(&mut e, "select.all", Params::new()).is_error);
    assert!(reg.invoke(&mut e, "edit.fail_test", Params::new()).is_error);

    // Repeating restarts the tool with the same parameters.
    let r2 = reg.invoke(&mut e, "edit.repeat", Params::new());
    assert!(!r2.is_error, "{}", r2.text);
    assert_eq!(r2.text, "started:2:250000");
    assert_eq!(tool_starts.load(Ordering::SeqCst), 2);
}
