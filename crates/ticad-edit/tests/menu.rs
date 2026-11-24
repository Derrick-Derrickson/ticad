use ticad_edit::{CommandSpec, MenuModel, Node, Registry, ToolbarModel};
use ticad_engine::Reply;

fn add(r: &mut Registry, id: &str, menu: &str, tb: &str) {
    let mut s = CommandSpec::new(id, id);
    if !menu.is_empty() {
        s.menu = Some(menu.into());
    }
    if !tb.is_empty() {
        s.toolbar = Some(tb.into());
    }
    r.register(s, Box::new(|_, _| Reply::text("ok"))).unwrap();
}

fn reg() -> Registry {
    let mut r = Registry::new();
    for (id, menu, tb) in [
        ("file.open", "File", "file"),
        ("file.save", "File", "file"),
        ("edit.undo", "Edit", "edit"),
        ("edit.redo", "Edit", "edit"),
        ("view.zoom", "View", ""),
    ] {
        add(&mut r, id, menu, tb);
    }
    r
}

// Customise, serialise, reload, compare.
#[test]
fn toolbar_add_remove_reorder_any_command() {
    let mut r = reg();
    let mut t = ToolbarModel::new(&r);
    assert_eq!(t.commands(), ["edit.redo", "edit.undo", "file.open", "file.save"]);
    assert!(t.tree().contains(&Node::Separator));
    t.add("view.zoom", "", 0);
    t.remove("edit.undo");
    t.move_to("file.save", "", 1);
    t.add("plugin.later", "", 2); // not registered yet
    assert_eq!(t.commands(), ["view.zoom", "file.save", "plugin.later", "edit.redo", "file.open"]);
    assert_eq!(t.missing(&r), ["plugin.later"]);
    let text = t.to_text();
    let back = ToolbarModel::from_text(&r, &text).unwrap();
    assert_eq!(back.tree(), t.tree());
    assert_eq!(back.to_text(), text);
    // the plugin registers later: no longer missing; a new core command still appears
    add(&mut r, "plugin.later", "", "zzz");
    add(&mut r, "edit.new", "", "edit");
    let mut back = ToolbarModel::from_text(&r, &text).unwrap();
    assert!(back.missing(&r).is_empty());
    assert!(back.commands().contains(&"edit.new".to_string()));
    back.reset(&r);
    assert!(!back.is_customised());
    assert_eq!(back.tree(), ToolbarModel::new(&r).tree());
}

#[test]
fn menu_add_remove_reorder_any_command() {
    let mut r = reg();
    let mut m = MenuModel::new(&r);
    assert_eq!(m.commands(), ["edit.redo", "edit.undo", "file.open", "file.save", "view.zoom"]);
    m.remove("view.zoom");
    m.add("edit.undo", "File/Recent", 0);
    m.move_to("file.save", "File", 0);
    m.add_separator("File", 1);
    m.add("tool.gone", "Tools", 0);
    assert_eq!(m.missing(&r), ["tool.gone"]);
    let text = m.to_text();
    let back = MenuModel::from_text(&r, &text).unwrap();
    assert_eq!(back.tree(), m.tree());
    assert!(MenuModel::from_text(&r, "garbage").is_err());
    assert!(MenuModel::from_text(&r, "ticad-menu 1\nadd\tx\n").is_err());
    // customisation is a difference: a later command still shows in its default place
    add(&mut r, "edit.cut", "Edit", "");
    let mut back = MenuModel::from_text(&r, &text).unwrap();
    assert!(back.commands().contains(&"edit.cut".to_string()));
    assert!(!back.commands().contains(&"view.zoom".to_string()));
    back.reset(&r);
    assert_eq!(back.tree(), MenuModel::new(&r).tree());
}
