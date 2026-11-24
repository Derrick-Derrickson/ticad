use ticad_edit::menu::{Entry, Item, MenuModel, Model, ToolbarModel};
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::Reply;

fn registry() -> Registry {
    let mut r = Registry::new();
    for (id, menu, icon) in [
        ("edit.undo", Some("Edit"), Some("undo")),
        ("edit.redo", Some("Edit"), Some("redo")),
        ("edit.align", Some("Edit/Align"), None),
        ("view.fit", Some("View"), Some("fit")),
        ("misc.hidden", None, None),
    ] {
        let mut s = CommandSpec::new(id, id);
        s.menu = menu.map(Into::into);
        s.icon = icon.map(Into::into);
        r.register(s, Box::new(|_, _| Reply::text("ok"))).unwrap();
    }
    r
}

fn cmd(s: &str) -> Entry {
    Entry::Command(s.into())
}

fn ids(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .flat_map(|i| match i {
            Item::Command(c) => vec![c.clone()],
            Item::Separator => vec!["-".into()],
            Item::Submenu { name, items } => std::iter::once(format!("[{name}]")).chain(ids(items)).collect(),
        })
        .collect()
}

// infrastructure task: no requirement
#[test]
fn toolbar_add_remove_reorder_any_command() {
    let mut r = registry();
    let mut t = ToolbarModel::toolbar();
    assert_eq!(ids(&t.tree(&r)), ["edit.redo", "edit.undo", "-", "view.fit"]);
    t.add("", 0, cmd("misc.hidden"));
    t.remove("", cmd("edit.undo"));
    t.move_to("view.fit", "", 0);
    t.add("", 1, cmd("plugin.later"));
    let before = ids(&t.tree(&r));
    assert_eq!(before, ["view.fit", "plugin.later", "misc.hidden", "edit.redo", "-"]);
    let loaded = Model::from_text(&t.to_text()).unwrap();
    assert_eq!(loaded, t);
    assert_eq!(ids(&loaded.tree(&r)), before);
    // kept but reported while absent; fine once the plugin registers it
    assert_eq!(loaded.missing(&r), ["plugin.later"]);
    r.register(CommandSpec::new("plugin.later", "Later"), Box::new(|_, _| Reply::text("ok"))).unwrap();
    assert!(loaded.missing(&r).is_empty());
    // new commands with an icon still appear; a removed one stays removed
    let mut s = CommandSpec::new("edit.new", "New");
    s.icon = Some("n".into());
    r.register(s, Box::new(|_, _| Reply::text("ok"))).unwrap();
    assert!(ids(&loaded.tree(&r)).contains(&"edit.new".to_string()));
    assert!(!ids(&loaded.tree(&r)).contains(&"edit.undo".to_string()));
    let mut l = loaded;
    l.reset();
    assert_eq!(ids(&l.tree(&r)), ids(&l.default_tree(&r)));
    assert!(!l.is_customised());
}

// infrastructure task: no requirement
#[test]
fn menu_add_remove_reorder_any_command() {
    let r = registry();
    let mut m = MenuModel::menu();
    assert_eq!(ids(&m.tree(&r)), ["[Edit]", "edit.redo", "edit.undo", "[Align]", "edit.align", "[View]", "view.fit"]);
    m.add("File/Export", 0, cmd("misc.hidden"));
    m.add("File/Export", 1, Entry::Separator);
    m.add("File/Export", 2, cmd("gone.plugin"));
    m.remove("Edit", cmd("edit.undo"));
    m.move_to("view.fit", "Edit", 0);
    let tree = ids(&m.tree(&r));
    assert_eq!(
        tree,
        ["[Edit]", "view.fit", "edit.redo", "[Align]", "edit.align", "[View]", "[File]", "[Export]", "misc.hidden", "-", "gone.plugin"]
    );
    let loaded = Model::from_text(&m.to_text()).unwrap();
    assert_eq!(loaded, m);
    assert_eq!(ids(&loaded.tree(&r)), tree);
    assert_eq!(loaded.missing(&r), ["gone.plugin"]);
    assert_eq!(loaded.to_text(), m.to_text());
    assert!(Model::from_text("nonsense").is_err());
}
