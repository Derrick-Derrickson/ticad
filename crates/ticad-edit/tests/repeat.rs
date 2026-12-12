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

    // edit.repeat declares a default non-clashing hotkey and exposes it in the palette.
    let spec = reg_a.get("edit.repeat").expect("edit.repeat registered");
    // The ticad preset also binds "."; Ctrl+. stays the first (displayed) binding.
    assert_eq!(spec.bindings.first().map(String::as_str), Some("Ctrl+."));
    for other in reg_a.iter().filter(|s| s.id != "edit.repeat") {
        assert!(!other.bindings.iter().any(|b| b == "Ctrl+."), "{} also binds Ctrl+.", other.id);
    }
    let palette_hit = ticad_edit::palette::search(&reg_a, "edit.repeat", &a)
        .into_iter()
        .find(|m| m.id == "edit.repeat")
        .expect("edit.repeat in palette");
    assert_eq!(palette_hit.binding.as_deref(), Some("Ctrl+."));

    // Nothing repeatable has run yet: edit.repeat is disabled and errors cleanly.
    assert!(reg_a.enabled("edit.repeat", &a).is_err());
    let empty = a.invoke("edit.repeat", Params::new());
    assert!(empty.is_error, "expected error before any command, got: {}", empty.text);

    // Create a group on board a so we can test a non-self-inverting, non-idempotent edit, then
    // open the same board state on b so both share the exact same group UUID.
    let u1_uuid = a.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let u3_uuid = a.board().unwrap().footprint("U3").unwrap().uuid.clone();
    let group_params = Params::new().text("name", "pair").text("items", &format!("{u1_uuid} {u3_uuid}"));
    assert!(!a.invoke("group.create", group_params).is_error);
    let initial = saved(&mut a);
    let b_path = _dir_b.0.join("pic_programmer.kicad_pcb");
    std::fs::write(&b_path, &initial).unwrap();
    b.open(&b_path).unwrap();

    // Invoke a repeatable command with parameters (relative move: not idempotent, not self-inverting).
    let move_params = || Params::new().text("target", "pair").text("dx", "1").text("dy", "2");
    let r1 = a.invoke("group.move", move_params());
    assert!(!r1.is_error, "{}", r1.text);
    let after_one = saved(&mut a);
    assert_ne!(after_one, initial);
    let hist_after_one = history_len(&a);

    // View and read-only query commands do not replace the remembered command.
    let v1 = a.invoke("view.units", Params::new().text("unit", "mil"));
    assert!(!v1.is_error, "{}", v1.text);
    let v2 = a.invoke("view.toggle_units", Params::new());
    assert!(!v2.is_error, "{}", v2.text);
    let q1 = a.invoke("board.info", Params::new());
    assert!(!q1.is_error, "{}", q1.text);
    let q2 = a.invoke("object.get", Params::new().text("target", "U3").text("prop", "Reference"));
    assert!(!q2.is_error, "{}", q2.text);

    // Repeating now runs group.move pair 1 2 again in one undo step.
    assert!(reg_a.enabled("edit.repeat", &a).is_ok());
    let rep = a.invoke("edit.repeat", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(history_len(&a), hist_after_one + 1, "repeat must produce one undo step");

    // On board b, invoke group.move twice directly: boards must match and differ from 0 or 1 move.
    assert!(!b.invoke("group.move", move_params()).is_error);
    assert!(!b.invoke("group.move", move_params()).is_error);
    let after_two = saved(&mut b);
    assert_ne!(after_two, initial);
    assert_ne!(after_two, after_one);
    assert_eq!(saved(&mut a), after_two, "invoke + repeat must match invoking twice");

    // Undoing the repeat (and checkpointing) does not replace the remembered group.move.
    assert!(!a.invoke("checkpoint.save", Params::new().text("name", "mid")).is_error);
    assert!(!a.invoke("edit.undo", Params::new()).is_error);
    assert_eq!(saved(&mut a), after_one);

    // Repeating via Registry::invoke directly (as MCP does) runs group.move again (not edit.undo),
    // and edit.repeat itself does not overwrite the remembered command.
    let rep2 = reg_a.invoke(&mut a, "repeat", Params::new());
    assert!(!rep2.is_error, "{}", rep2.text);
    assert_eq!(saved(&mut a), after_two);

    // Opening a board clears the remembered command.
    let board_path = _dir_a.0.join("pic_programmer.kicad_pcb");
    assert!(!a.invoke("board.open", Params::new().text("path", &board_path.display().to_string())).is_error);
    assert!(reg_a.enabled("edit.repeat", &a).is_err(), "board.open must clear repeat state");

    // Verify tl (`repeat`) and generated MCP (`edit_repeat`) parity directly.
    let pre = [format!("group.create pair {u1_uuid} {u3_uuid}"), "group.move pair 1 2".into()];
    let pre_refs: Vec<&str> = pre.iter().map(String::as_str).collect();
    let outcome = ticad_testkit::parity_run(&registry, &board_path, &pre_refs, "edit.repeat", Params::new(), |_, _| "repeat".into());
    assert_eq!(outcome.steps, 1);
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
    assert!(!is_repeatable("edit.undo"));
    assert!(!is_repeatable("edit.redo"));
    assert!(!is_repeatable("checkpoint.save"));
    assert!(!is_repeatable("history.jump"));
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
