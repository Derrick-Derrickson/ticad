mod common;

use std::path::PathBuf;
use std::sync::Arc;

use egui::accesskit::Role;
use ticad_edit::commands::ui_customise::{PREF_MENU_LAYOUT, PREF_TOOLBAR_LAYOUT};
use ticad_edit::prefs::{Prefs, PrefsHandle};
use ticad_edit::{CommandSpec, Node, Registry, ToolbarModel};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2-163-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn registry_with_test_plugin(prefs_path: &std::path::Path) -> Arc<Registry> {
    let mut reg = ticad_edit::commands::registry();
    let mut plugin_spec = CommandSpec::new("plugin.custom_action", "Plugin Custom Action");
    plugin_spec.description = "A command registered by a test plugin.".into();
    plugin_spec.keywords = vec!["plugin".into(), "custom".into()];
    plugin_spec.menu = Some("Tools/Plugins".into());
    plugin_spec.example = Some("plugin.custom_action".into());
    plugin_spec.read_only = true;
    reg.register(
        plugin_spec,
        Box::new(|_, _| Reply::text("plugin custom action")),
    )
    .expect("register plugin command");

    if prefs_path.exists() {
        let schema = reg.prefs().snapshot().0;
        let loaded = Prefs::load_or_default(schema, prefs_path).expect("load prefs");
        let handle = PrefsHandle::with_path(loaded, prefs_path.to_path_buf());
        reg.set_prefs(handle);
    } else {
        reg.prefs()
            .attach(prefs_path.to_path_buf())
            .expect("attach prefs path");
    }
    Arc::new(reg)
}

fn start_kit_with_prefs(prefs_path: &std::path::Path) -> ticad_ui::testkit::UiTestKit {
    let reg = registry_with_test_plugin(prefs_path);
    let mut engine = Engine::new();
    engine.set_dispatch(reg);
    ticad_ui::testkit::UiTestKit::with_engine(engine, [1280, 800])
        .expect("headless UiTestKit starts")
}

fn force_redraw(kit: &mut ticad_ui::testkit::UiTestKit) {
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    kit.settle();
}

fn find_node(
    kit: &ticad_ui::testkit::UiTestKit,
    role: Role,
    name_contains: &str,
) -> ticad_ui::testkit::AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| {
            n.role == role
                && n.bounds.is_some()
                && n.name.as_deref().is_some_and(|s| s.contains(name_contains))
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter_map(|n| n.name.map(|s| format!("{:?}:{s}", n.role)))
                .collect();
            panic!("node ({role:?}, containing '{name_contains}') not found; visible={names:?}");
        })
}

fn type_into_search(kit: &mut ticad_ui::testkit::UiTestKit, text: &str) {
    let input = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.role == Role::TextInput && n.bounds.is_some() && n.name.as_deref() != Some("Command line"))
        .expect("search input");
    let center = input.bounds.unwrap().center();
    kit.click_pos(center);
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        },
        egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Text(text.to_string()),
    ]);
    kit.settle();
}

// req: REQ_UI_196
#[test]
fn req_ui_196_user_adds_removes_and_reorders_toolbar_buttons_for_any_command() {
    let dir = TempDir::new("req196");
    let prefs_path = dir.path().join("prefs.toml");

    {
        let mut kit = start_kit_with_prefs(&prefs_path);
        kit.settle();
        let initial_toolbar: Vec<String> = kit.shell().menus.toolbar_commands();
        let victim = if let Some(v) = initial_toolbar
            .iter()
            .find(|id| id.as_str() != "plugin.custom_action")
            .cloned()
        {
            v
        } else {
            kit.shell_mut().state.send_command(
                "ui.toolbar_add",
                Params::new().with(
                    "command",
                    ticad_engine::command::Value::Text("view.toggle_units".into()),
                ),
            );
            kit.settle();
            "view.toggle_units".to_string()
        };

        // Open Configure Toolbars dialog.
        kit.shell_mut().toolbars.open();
        force_redraw(&mut kit);
        assert!(kit.shell().toolbars.is_open());

        // Search for the test plugin command on the left and add it to the toolbar.
        type_into_search(&mut kit, "plugin.custom_action");
        let cmd_node = find_node(&kit, Role::Button, "plugin.custom_action");
        kit.click_pos(cmd_node.bounds.unwrap().center());
        kit.click_by_name("Add").expect("click Add");
        kit.settle();

        // Move the newly added plugin button to the first position using Move Up.
        for _ in 0..initial_toolbar.len() + 3 {
            if kit.shell().menus.toolbar_commands().first().map(String::as_str)
                == Some("plugin.custom_action")
            {
                break;
            }
            kit.click_by_name("Move Up").expect("click Move Up");
            kit.settle();
        }
        assert_eq!(
            kit.shell().menus.toolbar_commands().first().map(String::as_str),
            Some("plugin.custom_action"),
            "plugin command should be first on toolbar"
        );

        // Remove another button from the toolbar.
        let victim_entry = kit
            .widget_tree()
            .into_iter()
            .filter(|n| {
                n.role == Role::Button
                    && n.bounds.is_some()
                    && n.name.as_deref().is_some_and(|s| s.contains(&victim))
            })
            .max_by(|a, b| {
                a.bounds
                    .unwrap()
                    .center()
                    .x
                    .partial_cmp(&b.bounds.unwrap().center().x)
                    .unwrap()
            })
            .expect("victim entry in toolbar list");
        kit.click_pos(victim_entry.bounds.unwrap().center());
        kit.click_by_name("Remove").expect("click Remove");
        kit.settle();

        assert!(
            !kit.shell().menus.toolbar_commands().contains(&victim),
            "removed button {victim} should no longer be in toolbar"
        );

        kit.shell()
            .state
            .prefs_handle()
            .expect("prefs handle")
            .flush()
            .expect("flush prefs");
    }

    // Restart with a fresh shell loading the same prefs.toml and verify the layout survived.
    let mut kit2 = start_kit_with_prefs(&prefs_path);
    kit2.settle();
    let after_restart = kit2.shell().menus.toolbar_commands();
    assert_eq!(
        after_restart.first().map(String::as_str),
        Some("plugin.custom_action"),
        "toolbar customisation must survive restart: {after_restart:?}"
    );
}

// req: REQ_UI_197
#[test]
fn req_ui_197_user_adds_removes_and_reorders_menu_entries_for_any_command() {
    let dir = TempDir::new("req197");
    let prefs_path = dir.path().join("prefs.toml");

    let mut kit = start_kit_with_prefs(&prefs_path);
    kit.shell_mut().toolbars.open();
    force_redraw(&mut kit);

    // Switch target to Menu ("Menu") and pick "View".
    kit.click_by_name("Menu").expect("switch to Menu target");
    kit.settle();
    kit.click_by_name("View").expect("select View menu");
    kit.settle();

    // Add plugin.custom_action to the View menu.
    type_into_search(&mut kit, "plugin.custom_action");
    let cmd_node = find_node(&kit, Role::Button, "plugin.custom_action");
    kit.click_pos(cmd_node.bounds.unwrap().center());
    kit.click_by_name("Add").expect("click Add");
    kit.settle();

    // Move it to the top of View menu.
    for _ in 0..100 {
        if kit
            .shell()
            .menus
            .menu_commands_in("View")
            .first()
            .map(String::as_str)
            == Some("plugin.custom_action")
        {
            break;
        }
        kit.click_by_name("Move Up").expect("click Move Up");
        kit.settle();
    }
    assert_eq!(
        kit.shell()
            .menus
            .menu_commands_in("View")
            .first()
            .map(String::as_str),
        Some("plugin.custom_action")
    );

    // Remove view.toggle_units from menus and verify it is gone from menus yet still in palette (UIG-008).
    kit.shell_mut().state.send_command(
        "ui.menu_remove",
        Params::new().with("command", ticad_engine::command::Value::Text("view.toggle_units".into())),
    );
    force_redraw(&mut kit);
    assert!(
        !kit.shell()
            .menus
            .all_menu_commands()
            .contains(&"view.toggle_units".to_string()),
        "removed command must not appear in menus"
    );
    // Registry still has view.toggle_units for the command palette (UIG-008).
    let has_in_palette = kit.shell().state.handle.read(|e| {
        e.dispatcher()
            .as_ref()
            .and_then(|d| d.as_any().downcast_ref::<Registry>())
            .is_some_and(|r| !ticad_edit::palette::search(r, "view.toggle_units", e).is_empty())
    });
    assert!(has_in_palette, "command removed from menu must stay reachable from palette (UIG-008)");

    kit.shell()
        .state
        .prefs_handle()
        .expect("prefs handle")
        .flush()
        .expect("flush prefs");

    // Verify menu customisation survives restart.
    let mut kit2 = start_kit_with_prefs(&prefs_path);
    kit2.settle();
    assert_eq!(
        kit2.shell()
            .menus
            .menu_commands_in("View")
            .first()
            .map(String::as_str),
        Some("plugin.custom_action")
    );
}

#[test]
fn customise_commands_agree_through_registry_tl_and_mcp() {
    let reg_a = ticad_edit::commands::registry();
    let reg_b = ticad_edit::commands::registry();
    let reg_c = Arc::new(ticad_edit::commands::registry());

    let mut eng_a = Engine::new();
    let mut eng_b = Engine::new();
    let mut eng_c = Engine::new();
    eng_c.set_dispatch(reg_c.clone());
    let eng_c_handle = ticad_mcp::spawn_engine(eng_c);

    let steps: &[(&str, serde_json::Value)] = &[
        (
            "ui.toolbar_add",
            serde_json::json!({ "command": "view.toggle_units", "index": 0 }),
        ),
        (
            "ui.toolbar_move",
            serde_json::json!({ "command": "view.toggle_units", "index": 1 }),
        ),
        (
            "ui.toolbar_remove",
            serde_json::json!({ "command": "view.toggle_units" }),
        ),
        (
            "ui.menu_add",
            serde_json::json!({ "command": "view.toggle_units", "path": "View", "index": 0 }),
        ),
        (
            "ui.menu_move",
            serde_json::json!({ "command": "view.toggle_units", "path": "Tools", "index": 0 }),
        ),
        (
            "ui.menu_remove",
            serde_json::json!({ "command": "view.toggle_units" }),
        ),
        ("ui.toolbar_reset", serde_json::json!({})),
        ("ui.menu_reset", serde_json::json!({})),
    ];

    for (cmd, args) in steps {
        // 1. Registry
        let mut p = Params::new();
        if let Some(obj) = args.as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    p = p.with(k, ticad_engine::command::Value::Text(s.to_string()));
                } else if let Some(i) = v.as_i64() {
                    p = p.with(k, ticad_engine::command::Value::Int(i));
                }
            }
        }
        let r1 = reg_a.invoke(&mut eng_a, cmd, p);
        assert!(!r1.is_error, "registry {cmd} failed: {}", r1.text);

        // 2. tl
        let tl_line = match *cmd {
            "ui.toolbar_add" => "ui.toolbar_add view.toggle_units 0",
            "ui.toolbar_move" => "ui.toolbar_move view.toggle_units 1",
            "ui.toolbar_remove" => "ui.toolbar_remove view.toggle_units",
            "ui.menu_add" => "ui.menu_add view.toggle_units View 0",
            "ui.menu_move" => "ui.menu_move view.toggle_units Tools 0",
            "ui.menu_remove" => "ui.menu_remove view.toggle_units",
            "ui.toolbar_reset" => "ui.toolbar_reset",
            "ui.menu_reset" => "ui.menu_reset",
            _ => unreachable!(),
        };
        let (parsed_id, parsed_params) = ticad_dsl::generated::parse_line(&reg_b, tl_line)
            .unwrap_or_else(|e| panic!("tl parse {tl_line}: {e}"))
            .unwrap_or_else(|| panic!("tl parse {tl_line}: empty"));
        let r2 = reg_b.invoke(&mut eng_b, &parsed_id, parsed_params);
        assert!(!r2.is_error, "tl {cmd} failed: {}", r2.text);

        // 3. MCP
        let mcp_name = cmd.replace('.', "_");
        let r3 = ticad_mcp::generated::call(&reg_c, &eng_c_handle, &mcp_name, args.as_object())
            .unwrap_or_else(|| panic!("no MCP tool {mcp_name}"));
        assert!(!r3.is_error.unwrap_or(false), "mcp {cmd} failed: {:?}", r3.content);

        assert_eq!(
            reg_a.prefs().get(PREF_TOOLBAR_LAYOUT),
            reg_b.prefs().get(PREF_TOOLBAR_LAYOUT),
            "toolbar pref mismatch after {cmd} (reg vs tl)"
        );
        assert_eq!(
            reg_a.prefs().get(PREF_TOOLBAR_LAYOUT),
            reg_c.prefs().get(PREF_TOOLBAR_LAYOUT),
            "toolbar pref mismatch after {cmd} (reg vs mcp)"
        );
        assert_eq!(
            reg_a.prefs().get(PREF_MENU_LAYOUT),
            reg_b.prefs().get(PREF_MENU_LAYOUT),
            "menu pref mismatch after {cmd} (reg vs tl)"
        );
        assert_eq!(
            reg_a.prefs().get(PREF_MENU_LAYOUT),
            reg_c.prefs().get(PREF_MENU_LAYOUT),
            "menu pref mismatch after {cmd} (reg vs mcp)"
        );
    }

    // Verify non-reset state agrees too (add a command and compare ToolbarModel trees).
    let _ = reg_a.invoke(
        &mut eng_a,
        "ui.toolbar_add",
        Params::new().with("command", ticad_engine::command::Value::Text("view.toggle_units".into())),
    );
    let (id_b, p_b) =
        ticad_dsl::generated::parse_line(&reg_b, "ui.toolbar_add view.toggle_units")
            .unwrap()
            .unwrap();
    let _ = reg_b.invoke(&mut eng_b, &id_b, p_b);
    let mcp_args = serde_json::json!({ "command": "view.toggle_units" });
    let _ = ticad_mcp::generated::call(
        &reg_c,
        &eng_c_handle,
        "ui_toolbar_add",
        mcp_args.as_object(),
    );
    assert_eq!(
        reg_a.prefs().get(PREF_TOOLBAR_LAYOUT),
        reg_b.prefs().get(PREF_TOOLBAR_LAYOUT)
    );
    assert_eq!(
        reg_a.prefs().get(PREF_TOOLBAR_LAYOUT),
        reg_c.prefs().get(PREF_TOOLBAR_LAYOUT)
    );
    let t_a = ToolbarModel::from_text(
        &reg_a,
        reg_a
            .prefs()
            .get(PREF_TOOLBAR_LAYOUT)
            .unwrap()
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let t_b = ToolbarModel::from_text(
        &reg_b,
        reg_b
            .prefs()
            .get(PREF_TOOLBAR_LAYOUT)
            .unwrap()
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(t_a.tree(), t_b.tree());
    assert!(t_a.tree().contains(&Node::Command("view.toggle_units".into())));
}

#[test]
fn missing_command_is_shown_as_missing_not_dropped() {
    let dir = TempDir::new("missing");
    let prefs_path = dir.path().join("prefs.toml");
    let mut kit = start_kit_with_prefs(&prefs_path);

    // Add a command that does not exist in the registry.
    kit.shell_mut().state.send_command(
        "ui.toolbar_add",
        Params::new()
            .with("command", ticad_engine::command::Value::Text("plugin.removed_cmd".into()))
            .with("index", ticad_engine::command::Value::Int(0)),
    );
    kit.shell_mut().toolbars.open();
    kit.settle();

    // The missing command must be shown as missing in the dialog, and NOT dropped from the model.
    let missing_node = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            n.bounds.is_some()
                && n.name
                    .as_deref()
                    .is_some_and(|s| s.contains("plugin.removed_cmd") && s.contains("missing"))
        });
    assert!(
        missing_node.is_some(),
        "missing command should be shown with missing marker in Configure Toolbars dialog"
    );
    assert!(
        kit.shell()
            .menus
            .toolbar_commands()
            .contains(&"plugin.removed_cmd".to_string()),
        "missing command must not be dropped from ToolbarModel"
    );
}
