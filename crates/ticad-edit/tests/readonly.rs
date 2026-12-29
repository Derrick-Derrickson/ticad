//! On a read-only board the registry reports edit commands as disabled (T4.021).
use std::path::PathBuf;
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;

const REASON: &str = "Board is open read-only";

fn board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

#[test]
fn disabled_command_reports_reason() {
    let r = Arc::new(ticad_edit::commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(r.clone());
    e.open(&board()).unwrap();
    assert_eq!(r.enabled("place.move", &e), Ok(()));
    e.session.as_mut().unwrap().set_read_only();
    let rev = e.session.as_ref().unwrap().rev();

    // Every way of asking gives the same reason.
    for id in ["place.move", "object.add", "draw.line", "netlist.import", "rules.reload", "checkpoint.restore", "board.new", "import.board", "edit.undo", "edit.redo"] {
        assert_eq!(r.enabled(id, &e), Err(REASON.to_owned()), "{id}");
        assert_eq!(ticad_edit::context::tooltip(&r, &e, id).unwrap().disabled_reason.as_deref(), Some(REASON), "{id}");
        let m = ticad_edit::palette::search(&r, id, &e).into_iter().find(|m| m.id == id).unwrap();
        assert!(!m.enabled, "{id}");
        assert_eq!(m.disabled_reason.as_deref(), Some(REASON), "{id}");
    }
    let reply = r.invoke(&mut e, "place.move", Params::new().text("reference", "U3").with("x", ticad_engine::command::Value::Length(140_000_000)).with("y", ticad_engine::command::Value::Length(60_000_000)));
    assert!(reply.is_error);
    assert_eq!(reply.text, format!("place.move: not available: {REASON}"));

    // Queries, navigation, search and leaving for another board stay enabled.
    for id in ["check.drc", "check.integrity", "find.text", "history.list", "checkpoint.save", "checkpoint.diff", "route.options", "route.arc_radius", "route.auto_layers", "zone.list", "edit.copy", "fab.export", "panel.new", "panel.array", "panel.add_instance", "board.open", "project.open_file", "project.open_recent", "board.save"] {
        assert_eq!(r.enabled(id, &e), Ok(()), "{id}");
    }
    let found = r.invoke(&mut e, "find.text", Params::new().text("pattern", "U3"));
    assert!(!found.is_error, "{}", found.text);
    let drc = r.invoke(&mut e, "check.drc", Params::new());
    assert!(!drc.is_error, "{}", drc.text);
    assert_eq!(e.session.as_ref().unwrap().rev(), rev);

    // Menus and the palette ask a reader engine built over the latest snapshot.
    let reader = Engine::reader(Some(&e.session.as_ref().unwrap().snapshot()), None, Some(r.clone()));
    assert_eq!(r.enabled("place.move", &reader), Err(REASON.to_owned()));
    assert_eq!(r.enabled("edit.undo", &reader), Err(REASON.to_owned()));
    assert_eq!(r.enabled("find.text", &reader), Ok(()));
    let m = ticad_edit::palette::search(&r, "place.move", &reader).into_iter().find(|m| m.id == "place.move").unwrap();
    assert_eq!(m.disabled_reason.as_deref(), Some(REASON));

    // The engine's own editing methods go through the same commit layer.
    let moved = e.place("U3", Some(140.0), Some(60.0), None);
    assert_eq!(moved.unwrap_err().0, REASON);

    // A review commit can be undone and redone on the read-only board.
    let graphic = e.session.as_ref().unwrap().board.graphics.iter().next().cloned().expect("a graphic");
    let remove = ticad_core::ops::Op::Remove(ticad_core::ops::ItemRef::new(ticad_model::ItemKind::Graphic, graphic.uuid));
    e.session.as_mut().unwrap().apply_review("Review", vec![remove]).unwrap();
    assert_eq!(r.enabled("edit.undo", &e), Ok(()));
    let reader = Engine::reader(Some(&e.session.as_ref().unwrap().snapshot()), None, Some(r.clone()));
    assert_eq!(r.enabled("edit.undo", &reader), Ok(()));
    assert_eq!(r.enabled("edit.redo", &reader), Err(REASON.to_owned()));
    assert_eq!(r.invoke(&mut e, "edit.undo", Params::new()).text, "undone");
    assert_eq!(r.enabled("edit.redo", &e), Ok(()));
    assert_eq!(r.invoke(&mut e, "edit.redo", Params::new()).text, "redone");

    // Opening another board, or the same one again, does not clear the flag.
    let open = r.invoke(&mut e, "board.open", Params::new().text("path", &board().display().to_string()));
    assert!(!open.is_error, "{}", open.text);
    assert!(e.session.as_ref().unwrap().read_only());
    assert_eq!(r.enabled("place.move", &e), Err(REASON.to_owned()));
    let open = r.invoke(&mut e, "project.open_file", Params::new().text("path", "pic_programmer.kicad_pcb"));
    assert!(!open.is_error, "{}", open.text);
    assert!(e.session.as_ref().unwrap().read_only());
}
