use ticad_edit::{context_menu, tooltip, CommandSpec, ContextSpec, Registry, SelectionState};
use ticad_engine::{Engine, Reply};

fn add(r: &mut Registry, id: &str, ctx: Option<ContextSpec>, bind: &[&str]) {
    let mut s = CommandSpec::new(id, id);
    s.description = format!("does {id}");
    s.bindings = bind.iter().map(|b| b.to_string()).collect();
    s.context = ctx;
    r.register(s, Box::new(|_, _| Reply::text("ok"))).unwrap();
}

fn ctx(cursor: &[&str], sel_kinds: &[&str], selection: SelectionState, tools: &[&str]) -> Option<ContextSpec> {
    Some(ContextSpec { cursor_kinds: cursor.iter().map(|s| s.to_string()).collect(), selection_kinds: sel_kinds.iter().map(|s| s.to_string()).collect(), selection, tools: tools.iter().map(|s| s.to_string()).collect() })
}

fn registry() -> Registry {
    let mut r = Registry::new();
    add(&mut r, "t.width", ctx(&["track"], &[], SelectionState::Any, &[]), &[]);
    add(&mut r, "t.rip", ctx(&["track"], &[], SelectionState::Any, &[]), &["Ctrl+R"]);
    add(&mut r, "f.rotate", ctx(&[], &["footprint"], SelectionState::NonEmpty, &[]), &["R"]);
    add(&mut r, "r.finish", ctx(&[], &[], SelectionState::Any, &["route"]), &[]);
    add(&mut r, "e.clear", ctx(&[], &[], SelectionState::Empty, &[]), &[]);
    add(&mut r, "m.both", ctx(&["track"], &[], SelectionState::Any, &["route"]), &[]);
    add(&mut r, "g.hidden", None, &[]);
    r
}

fn ids(m: &ticad_edit::ContextMenu) -> Vec<&str> {
    m.items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn context_menu_lists_commands_for_object_selection_and_tool() {
    let r = registry();
    assert_eq!(ids(&context_menu(&r, Some("track"), &[], None)), ["e.clear", "t.rip", "t.width"]);
    assert_eq!(ids(&context_menu(&r, None, &["footprint"], None)), ["f.rotate"]);
    assert_eq!(ids(&context_menu(&r, None, &[], Some("route"))), ["e.clear", "r.finish"]);
    assert_eq!(ids(&context_menu(&r, None, &[], None)), ["e.clear"]);
    // active tool combined with a track under the cursor
    assert_eq!(ids(&context_menu(&r, Some("track"), &[], Some("route"))), ["e.clear", "m.both", "r.finish", "t.rip", "t.width"]);
    // binding is carried
    assert_eq!(context_menu(&r, None, &["footprint"], None).items[0].binding.as_deref(), Some("R"));
}

#[test]
fn tooltip_has_description_and_hotkey() {
    let mut r = registry();
    let mut s = CommandSpec::new("x.off", "Off");
    s.description = "never runs".into();
    r.register_with(s, Box::new(|_, _| Reply::text("")), Some(Box::new(|_| Err("no board".into())))).unwrap();
    let e = Engine::new();
    let t = tooltip(&r, &e, "f.rotate").unwrap();
    assert_eq!((t.title.as_str(), t.description.as_str()), ("f.rotate", "does f.rotate"));
    assert_eq!(t.binding.as_deref(), Some("R"));
    assert_eq!(t.disabled_reason, None);
    assert_eq!(tooltip(&r, &e, "x.off").unwrap().disabled_reason.as_deref(), Some("no board"));
    assert!(tooltip(&r, &e, "nope.x").is_none());
}

#[test]
fn cursor_and_selection_kinds_are_independent() {
    let r = registry();
    // a track is selected and an unselected footprint is under the cursor: f.rotate acts on the
    // selection's kinds, so it must not appear
    assert_eq!(ids(&context_menu(&r, Some("footprint"), &["track"], None)), Vec::<&str>::new());
    // an unselected track under the cursor does not satisfy a selection-kind condition
    assert!(!ids(&context_menu(&r, Some("footprint"), &[], None)).contains(&"f.rotate"));
    assert!(ids(&context_menu(&r, Some("track"), &["footprint"], None)).contains(&"f.rotate"));
}

#[test]
fn tooltip_resolves_aliases() {
    let mut r = Registry::new();
    let mut s = CommandSpec::new("a.cmd", "Cmd");
    s.aliases = vec!["old.cmd".into()];
    s.bindings = vec!["Ctrl+K".into()];
    r.register(s, Box::new(|_, _| Reply::text(""))).unwrap();
    let t = tooltip(&r, &Engine::new(), "old.cmd").unwrap();
    assert_eq!((t.title.as_str(), t.binding.as_deref()), ("Cmd", Some("Ctrl+K")));
}
