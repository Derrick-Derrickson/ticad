use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_edit::commands::object;
use ticad_edit::{EditorState, Registry, Selection, SelectionChanged};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

fn engine() -> Engine {
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(r));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

fn added_uuid(r: &Reply) -> String {
    assert!(!r.is_error, "{}", r.text);
    r.text.rsplit(' ').next().unwrap().to_string()
}

#[test]
fn selection_survives_commit() {
    let mut e = engine();
    let t1 = added_uuid(&call(&mut e, "object.add", &[("kind", "track"), ("props", "Width=0.25mm")]));
    let v1 = added_uuid(&call(&mut e, "object.add", &[("kind", "via")]));
    let f1 = added_uuid(&call(&mut e, "object.add", &[("kind", "footprint")]));

    let mut state = EditorState::new();
    assert!(state.selection.add(v1.clone()));
    assert!(state.selection.add(t1.clone()));
    assert!(state.selection.add(f1.clone()));
    let _ = state.selection.drain_events();
    let rev_before = state.selection.revision();

    // Commit an edit to a selected object and add an unrelated object.
    let r = call(&mut e, "object.set", &[("target", &t1), ("props", "Width=0.5mm")]);
    assert!(!r.is_error, "{}", r.text);
    let _other = added_uuid(&call(&mut e, "object.add", &[("kind", "track")]));

    let snap = e.snapshot().unwrap();
    let changed = state.sync_snapshot(&snap);
    assert!(!changed, "existing objects must survive non-deleting commits");
    assert_eq!(state.selection.items(), &[v1, t1, f1]);
    assert_eq!(state.selection.revision(), rev_before);
    assert!(state.selection.drain_events().is_empty());
}

#[test]
fn deleted_objects_leave_selection() {
    let mut e = engine();
    let t1 = added_uuid(&call(&mut e, "object.add", &[("kind", "track")]));
    let v1 = added_uuid(&call(&mut e, "object.add", &[("kind", "via")]));
    let t2 = added_uuid(&call(&mut e, "object.add", &[("kind", "track")]));

    // Also include a pad belonging to an existing footprint on the board.
    let snap0 = e.snapshot().unwrap();
    let (fp_uuid, pad_uuid) = snap0
        .board
        .footprints
        .iter()
        .find_map(|fp| fp.pads.first().map(|p| (fp.uuid.clone(), p.uuid.clone())))
        .expect("corpus board has a footprint with a pad");

    let mut sel = Selection::new();
    sel.replace(vec![t1.clone(), v1.clone(), pad_uuid.clone(), t2.clone()]);
    let _ = sel.drain_events();

    // Delete the via.
    let r = call(&mut e, "object.remove", &[("target", &v1)]);
    assert!(!r.is_error, "{}", r.text);

    let snap1 = e.snapshot().unwrap();
    assert!(sel.reconcile(&snap1));
    assert_eq!(sel.items(), &[t1.clone(), pad_uuid.clone(), t2.clone()]);
    let events = sel.drain_events();
    assert_eq!(events.len(), 1);
    assert!(events[0].added.is_empty());
    assert_eq!(events[0].removed, vec![v1]);

    // Delete the footprint owning the selected pad; the pad must also leave the selection.
    let r = call(&mut e, "object.remove", &[("target", &fp_uuid)]);
    assert!(!r.is_error, "{}", r.text);

    let snap2 = e.snapshot().unwrap();
    assert!(sel.reconcile(&snap2));
    assert_eq!(sel.items(), &[t1, t2]);
    let events = sel.drain_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].removed, vec![pad_uuid]);
}

#[test]
fn add_remove_toggle_replace_clear_deterministic_order() {
    let mut sel = Selection::new();
    assert!(sel.is_empty());

    assert!(sel.add("b".into()));
    assert!(sel.add("a".into()));
    assert!(!sel.add("b".into()), "duplicate add returns false");
    assert!(sel.add("c".into()));
    assert_eq!(sel.items(), &["b", "a", "c"]);

    assert!(sel.remove("a"));
    assert!(!sel.remove("missing"));
    assert_eq!(sel.items(), &["b", "c"]);

    // Toggle removes if present, adds at end if absent.
    assert!(!sel.toggle("b".into()));
    assert_eq!(sel.items(), &["c"]);
    assert!(sel.toggle("d".into()));
    assert_eq!(sel.items(), &["c", "d"]);

    // Replace deduplicates while preserving first-seen order.
    assert!(sel.replace(vec!["x".into(), "y".into(), "x".into(), "z".into()]));
    assert_eq!(sel.items(), &["x", "y", "z"]);

    // Replacing with identical order is a no-op.
    assert!(!sel.replace(vec!["x".into(), "y".into(), "z".into()]));

    assert!(sel.clear());
    assert!(!sel.clear());
    assert!(sel.is_empty());
}

#[test]
fn change_events_and_listener() {
    let mut sel = Selection::new();
    let seen: Arc<Mutex<Vec<SelectionChanged>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_cb = Arc::clone(&seen);
    sel.on_change(move |ev| {
        seen_cb.lock().unwrap().push(ev.clone());
    });

    assert!(sel.add("u1".into()));
    assert!(!sel.add("u1".into())); // no-op: no event
    assert!(sel.replace(vec!["u2".into(), "u3".into()]));
    assert!(sel.remove("u2"));
    assert!(sel.clear());

    let drained = sel.drain_events();
    let recorded = seen.lock().unwrap().clone();
    assert_eq!(drained, recorded);
    assert_eq!(drained.len(), 4);

    assert_eq!(drained[0].added, vec!["u1"]);
    assert!(drained[0].removed.is_empty());

    assert_eq!(drained[1].added, vec!["u2", "u3"]);
    assert_eq!(drained[1].removed, vec!["u1"]);

    assert!(drained[2].added.is_empty());
    assert_eq!(drained[2].removed, vec!["u2"]);

    assert!(drained[3].added.is_empty());
    assert_eq!(drained[3].removed, vec!["u3"]);
    assert_eq!(sel.revision(), 4);
}

#[test]
fn filter_hook_guards_and_prunes_selection() {
    let mut sel = Selection::new();
    sel.replace(vec!["trk-1".into(), "via-1".into(), "trk-2".into()]);
    let _ = sel.drain_events();

    // Filter allowing only track UUIDs prunes "via-1".
    sel.set_filter(|uuid| uuid.starts_with("trk-"));
    assert_eq!(sel.items(), &["trk-1", "trk-2"]);
    let evs = sel.drain_events();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].removed, vec!["via-1"]);

    // Subsequent add/toggle/replace respect the filter.
    assert!(!sel.add("via-2".into()));
    assert!(!sel.toggle("via-3".into()));
    assert!(sel.add("trk-3".into()));
    assert_eq!(sel.items(), &["trk-1", "trk-2", "trk-3"]);

    assert!(sel.replace(vec!["via-9".into(), "trk-4".into()]));
    assert_eq!(sel.items(), &["trk-4"]);

    // Clearing the filter allows any UUID again.
    sel.clear_filter();
    assert!(sel.add("via-9".into()));
    assert_eq!(sel.items(), &["trk-4", "via-9"]);
}
