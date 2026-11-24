use ticad_edit::{context_menu, tooltip, CommandSpec, ContextSpec, Registry, SelectionState};
use ticad_engine::{Engine, Reply};

fn add(r: &mut Registry, id: &str, ctx: Option<ContextSpec>, bind: &[&str]) {
    let mut s = CommandSpec::new(id, id);
    s.description = format!("does {id}");
    s.bindings = bind.iter().map(|b| b.to_string()).collect();
    s.context = ctx;
    r.register(s, Box::new(|_, _| Reply::text("ok"))).unwrap();
}

fn ctx(kinds: &[&str], selection: SelectionState, tools: &[&str]) -> Option<ContextSpec> {
    Some(ContextSpec { kinds: kinds.iter().map(|s| s.to_string()).collect(), selection, tools: tools.iter().map(|s| s.to_string()).collect() })
}

fn registry() -> Registry {
    let mut r = Registry::new();
    add(&mut r, "t.width", ctx(&["track"], SelectionState::Any, &[]), &[]);
    add(&mut r, "t.rip", ctx(&["track"], SelectionState::Any, &[]), &["Ctrl+R"]);
    add(&mut r, "f.rotate", ctx(&["footprint"], SelectionState::NonEmpty, &[]), &["R"]);
    add(&mut r, "r.finish", ctx(&[], SelectionState::Any, &["route"]), &[]);
    add(&mut r, "g.hidden", None, &[]);
    r
}

fn ids(m: &ticad_edit::MenuModel) -> Vec<&str> {
    m.items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn context_menu_lists_commands_for_object_selection_and_tool() {
    let r = registry();
    assert_eq!(ids(&context_menu(&r, Some("track"), &[], None)), ["t.rip", "t.width"]);
    assert_eq!(ids(&context_menu(&r, None, &["footprint"], None)), ["f.rotate"]);
    assert_eq!(ids(&context_menu(&r, None, &[], Some("route"))), ["r.finish"]);
    assert!(ids(&context_menu(&r, None, &[], None)).is_empty());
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
