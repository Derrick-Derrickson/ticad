use ticad_edit::{context_menu, tooltip, CommandSpec, ContextSpec, Registry, SelectionReq};
use ticad_engine::{Engine, Reply};

fn add(r: &mut Registry, id: &str, ctx: Option<ContextSpec>, enabled: Option<&'static str>) {
    let mut s = CommandSpec::new(id, id);
    s.description = format!("does {id}");
    s.bindings = vec!["Ctrl+K".into()];
    s.context = ctx;
    let en: Option<ticad_edit::registry::Enabled> = enabled.map(|m| Box::new(move |_: &Engine| Err(m.to_string())) as _);
    r.register_with(s, Box::new(|_, _| Reply::text("ok")), en).unwrap();
}

fn ctx(kinds: &[&str], sel: SelectionReq, tools: &[&str]) -> Option<ContextSpec> {
    Some(ContextSpec {
        item_kinds: kinds.iter().map(|s| s.to_string()).collect(),
        selection: sel,
        tools: tools.iter().map(|s| s.to_string()).collect(),
    })
}

fn registry() -> Registry {
    let mut r = Registry::new();
    add(&mut r, "track.width", ctx(&["track"], SelectionReq::Any, &[]), None);
    add(&mut r, "fp.rotate", ctx(&["footprint"], SelectionReq::NonEmpty, &[]), None);
    add(&mut r, "route.finish", ctx(&[], SelectionReq::Any, &["route"]), None);
    add(&mut r, "view.fit", None, None);
    add(&mut r, "fp.lock", ctx(&["footprint"], SelectionReq::NonEmpty, &[]), Some("board is read-only"));
    r
}

fn ids(m: &ticad_edit::MenuModel) -> Vec<&str> {
    m.items.iter().map(|i| i.id.as_str()).collect()
}

#[test]
fn context_menu_lists_commands_for_object_selection_and_tool() {
    let r = registry();
    assert_eq!(ids(&context_menu(&r, Some("track"), &[], None)), ["track.width"]);
    assert_eq!(ids(&context_menu(&r, None, &["footprint"], None)), ["fp.lock", "fp.rotate"]);
    assert_eq!(ids(&context_menu(&r, None, &[], Some("route"))), ["route.finish"]);
    assert!(context_menu(&r, None, &[], None).items.is_empty());
    let all = context_menu(&r, Some("track"), &["footprint"], Some("route"));
    assert_eq!(ids(&all), ["fp.lock", "fp.rotate", "route.finish", "track.width"]);
}

#[test]
fn tooltip_has_description_and_hotkey() {
    let r = registry();
    let t = tooltip(&r, None, "fp.rotate").unwrap();
    assert_eq!(t.description, "does fp.rotate");
    assert_eq!(t.binding.as_deref(), Some("Ctrl+K"));
    assert_eq!(t.disabled_reason, None);
    let e = Engine::new();
    let t = tooltip(&r, Some(&e), "fp.lock").unwrap();
    assert_eq!(t.disabled_reason.as_deref(), Some("board is read-only"));
    assert!(tooltip(&r, None, "nope.x").is_none());
}
