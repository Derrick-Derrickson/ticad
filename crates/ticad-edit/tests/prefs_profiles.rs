use std::collections::BTreeMap;
use std::path::PathBuf;
use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::keymap::{Context, Key, KeyEvent, KeySequence, Modifiers, Resolve};
use ticad_edit::prefs::{PrefType, PrefValue, Schema, SettingDef};
use ticad_edit::prefs_profiles::{LayoutProfile, Profile};
use ticad_edit::theme::ThemePreference;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_prefs_profiles_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn register_sample_schema(reg: &Registry) {
    reg.prefs()
        .register_schema(|s: &mut Schema| {
            let _ = s.register(SettingDef::new(
                "display.anti_alias",
                "Display",
                "Anti-aliasing",
                "Smooth edges on the 2D board canvas.",
                PrefValue::Bool(true),
            ));
            let _ = s.register(SettingDef::new(
                "editor.autosave_secs",
                "Editor",
                "Autosave interval",
                "Seconds between automatic background saves.",
                PrefValue::Int(60),
            ));
            let _ = s.register(SettingDef::new(
                "editor.recent_dirs",
                "Editor",
                "Recent directories",
                "Recently opened project directories.",
                PrefValue::StringList(Vec::new()),
            ));
            let _ = s.register(
                SettingDef::new(
                    "editor.template_dir",
                    "Editor",
                    "Template directory",
                    "Directory for board templates.",
                    PrefValue::String("templates".into()),
                )
                .with_type(PrefType::String),
            );
            s.add_migration(
                0,
                1,
                std::sync::Arc::new(|table: &mut toml::Table| {
                    if let Some(legacy) = table.remove("legacy_autosave") {
                        let editor = table
                            .entry("editor")
                            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
                        if let Some(ed_tbl) = editor.as_table_mut() {
                            ed_tbl.entry("autosave_secs").or_insert(legacy);
                        }
                    }
                    Ok(())
                }),
            );
        })
        .unwrap();
}

// req: REQ_UI_217
#[test]
fn req_ui_217_export_all_preferences() {
    let dir = TempDir::new("export_all");
    let archive_path = dir.0.join("all-prefs.toml");

    let reg = ticad_edit::commands::registry();
    register_sample_schema(&reg);

    // Configure preferences, keymap, custom theme, and a named profile.
    reg.prefs()
        .set("display.anti_alias", PrefValue::Bool(false))
        .unwrap();
    reg.prefs()
        .set("editor.autosave_secs", PrefValue::Int(180))
        .unwrap();
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units")
            .unwrap();
    }
    reg.theme_store().create("my-export-theme", "standard-dark").unwrap();
    reg.theme_store()
        .set_item("my-export-theme", "background", Color::rgb(12, 34, 56))
        .unwrap();
    reg.theme().set(ThemePreference::Light);
    reg.appearance().set_theme_name("my-export-theme");

    let mut engine = Engine::new();
    let reply = reg.invoke(
        &mut engine,
        "prefs.export",
        Params::new().text("file", archive_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "prefs.export failed: {}", reply.text);
    assert!(archive_path.exists());

    // Clear state into a fresh registry and import back to verify everything was in the archive.
    let reg2 = ticad_edit::commands::registry();
    register_sample_schema(&reg2);
    let reply = reg2.invoke(
        &mut engine,
        "prefs.import",
        Params::new().text("file", archive_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "prefs.import failed: {}", reply.text);

    assert_eq!(reg2.prefs().get("display.anti_alias"), Some(PrefValue::Bool(false)));
    assert_eq!(reg2.prefs().get("editor.autosave_secs"), Some(PrefValue::Int(180)));
    assert_eq!(reg2.theme().get(), ThemePreference::Light);
    assert_eq!(reg2.appearance().theme_name(), "my-export-theme");
    let imported_theme = reg2.theme_store().resolve("my-export-theme").expect("custom theme imported");
    assert_eq!(imported_theme.background, Color::rgb(12, 34, 56));
    let km2_handle = reg2.keymap();
    let mut km2 = km2_handle.lock();
    assert_eq!(
        km2.resolve(KeyEvent::char('q'), Context::Canvas),
        Resolve::Command("view.toggle_units")
    );
}

// req: REQ_UI_218
#[test]
fn req_ui_218_import_from_other_machine_and_version() {
    let dir = TempDir::new("import_versions");
    let older_path = dir.0.join("older_v0.toml");
    let newer_path = dir.0.join("newer_v99.toml");

    // Fixture 1: older schema version (v0) from a Unix/Windows source machine with absolute paths,
    // an unknown key, and a legacy key migrated from v0 -> v1.
    let older_fixture = r#"
archive_version = 1

[prefs]
schema_version = 0
legacy_autosave = 240

[prefs.display]
anti_alias = false

[prefs.editor]
recent_dirs = ["/home/alice/boards/amp", "C:\\Users\\alice\\pcb", "relative/board"]
template_dir = "/opt/alice/templates"

[prefs.future_plugin]
enabled = true
home_dir = "/home/alice/.local/share/plugin"

[keymap]
text = """
# ticad keymap
preset ticad
bind canvas "Q" "view.toggle_units"
bind canvas "Z" "nonexistent.future_cmd"
"""
"#;
    std::fs::write(&older_path, older_fixture).unwrap();

    let reg = ticad_edit::commands::registry();
    register_sample_schema(&reg);
    let mut engine = Engine::new();

    let reply = reg.invoke(
        &mut engine,
        "prefs.import",
        Params::new().text("file", older_path.to_string_lossy().as_ref()),
    );
    assert!(!reply.is_error, "prefs.import older failed: {}", reply.text);
    // Migrated legacy_autosave -> editor.autosave_secs
    assert_eq!(reg.prefs().get("editor.autosave_secs"), Some(PrefValue::Int(240)));
    assert_eq!(reg.prefs().get("display.anti_alias"), Some(PrefValue::Bool(false)));
    // Source-machine absolute paths must NOT survive import, while relative paths do.
    assert_eq!(
        reg.prefs().get("editor.recent_dirs"),
        Some(PrefValue::StringList(vec!["relative/board".into()]))
    );
    assert_eq!(
        reg.prefs().get("editor.template_dir"),
        Some(PrefValue::String("templates".into()))
    );
    // Report must mention skipped items (absolute paths and unknown command).
    assert!(
        reply.text.contains("skipped") || reply.text.contains("Skipped"),
        "expected skipped report in reply, got: {}",
        reply.text
    );
    // Unknown non-path keys are preserved across re-export.
    let reexport_path = dir.0.join("reexport.toml");
    let exp_reply = reg.invoke(
        &mut engine,
        "prefs.export",
        Params::new().text("file", reexport_path.to_string_lossy().as_ref()),
    );
    assert!(!exp_reply.is_error);
    let reexport_text = std::fs::read_to_string(&reexport_path).unwrap();
    assert!(reexport_text.contains("future_plugin"), "unknown key should be kept");
    assert!(!reexport_text.contains("/home/alice"), "source Unix path must not survive");
    assert!(!reexport_text.contains("C:\\\\Users\\\\alice"), "source Windows path must not survive");
    assert!(!reexport_text.contains("/opt/alice"), "source Unix path must not survive");

    // Fixture 2: newer archive_version (v99) and schema_version (v99) with an incompatible type,
    // a new unknown [prefs.v99_feature] key, and an unknown top-level [plugins] section.
    let newer_fixture = r#"
archive_version = 99

[plugins]
my_plugin = true

[prefs]
schema_version = 99

[prefs.display]
anti_alias = true

[prefs.editor]
autosave_secs = "not-an-integer-in-v1"

[prefs.v99_feature]
mode = "quantum"
"#;
    std::fs::write(&newer_path, newer_fixture).unwrap();
    let reply2 = reg.invoke(
        &mut engine,
        "prefs.import",
        Params::new().text("file", newer_path.to_string_lossy().as_ref()),
    );
    assert!(!reply2.is_error, "prefs.import newer failed: {}", reply2.text);
    assert_eq!(reg.prefs().get("display.anti_alias"), Some(PrefValue::Bool(true)));
    // Incompatible type in newer schema was skipped rather than crashing or corrupting.
    assert_eq!(reg.prefs().get("editor.autosave_secs"), Some(PrefValue::Int(240)));
    assert!(
        reply2.text.contains("skipped") || reply2.text.contains("autosave_secs"),
        "expected skipped report for incompatible key, got: {}",
        reply2.text
    );
    assert!(
        reply2.text.contains("archive_version 99"),
        "expected newer archive_version to be reported, got: {}",
        reply2.text
    );
    assert!(
        reply2.text.contains("plugins"),
        "expected unknown top-level [plugins] section in skipped report, got: {}",
        reply2.text
    );

    // Unknown v99_feature key is kept on re-export.
    let reexport2_path = dir.0.join("reexport2.toml");
    reg.invoke(
        &mut engine,
        "prefs.export",
        Params::new().text("file", reexport2_path.to_string_lossy().as_ref()),
    );
    let reexport2_text = std::fs::read_to_string(&reexport2_path).unwrap();
    assert!(reexport2_text.contains("v99_feature"), "newer unknown key should be kept");
}

// req: REQ_UI_219
#[test]
fn req_ui_219_switch_profile_at_run_time() {
    let dir = TempDir::new("switch_profile");
    let board_path = dir.0.join("profile_test.kicad_pcb");
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    let r_new = reg.invoke(
        &mut engine,
        "board.new",
        Params::new().text("path", board_path.to_string_lossy().as_ref()),
    );
    assert!(!r_new.is_error, "board.new failed: {}", r_new.text);
    let board_before = reg.invoke(&mut engine, "board.info", Params::new()).text;
    let history_before = reg.invoke(&mut engine, "history.list", Params::new()).text;

    let mut routing_panels = BTreeMap::new();
    routing_panels.insert("properties".into(), false);
    routing_panels.insert("layers".into(), true);
    let routing_profile = Profile {
        name: "routing".into(),
        layout: LayoutProfile {
            preset: "routing-wide".into(),
            panels: routing_panels,
        },
        keymap_preset: "routing-keys".into(),
        bindings: vec![(
            Context::Canvas,
            KeySequence::parse("W").unwrap(),
            "route.auto".into(),
        )],
        unbinds: Vec::new(),
        ui_theme: ThemePreference::Dark,
        canvas_theme: "standard-dark".into(),
    };

    let mut review_panels = BTreeMap::new();
    review_panels.insert("properties".into(), true);
    review_panels.insert("layers".into(), false);
    let review_profile = Profile {
        name: "review".into(),
        layout: LayoutProfile {
            preset: "review-inspect".into(),
            panels: review_panels,
        },
        keymap_preset: "review-keys".into(),
        bindings: vec![(
            Context::Canvas,
            KeySequence::parse("I").unwrap(),
            "board.info".into(),
        )],
        unbinds: Vec::new(),
        ui_theme: ThemePreference::Light,
        canvas_theme: "standard-light".into(),
    };

    reg.profiles().define(routing_profile).unwrap();
    reg.profiles().define(review_profile).unwrap();

    // Switch to "routing" at run time.
    let reply = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "routing"));
    assert!(!reply.is_error, "profile.switch routing failed: {}", reply.text);
    assert_eq!(reg.profiles().active_name().as_deref(), Some("routing"));
    assert_eq!(reg.workspace().active_layout().as_deref(), Some("routing-wide"));
    assert_eq!(reg.theme().get(), ThemePreference::Dark);
    assert_eq!(reg.appearance().theme_name(), "standard-dark");
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(km.preset_name(), "routing-keys");
        assert_eq!(
            km.resolve(KeyEvent::char('w'), Context::Canvas),
            Resolve::Command("route.auto")
        );
    }

    // Switch to "review" at run time without restart.
    let reply2 = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "review"));
    assert!(!reply2.is_error, "profile.switch review failed: {}", reply2.text);
    assert_eq!(reg.profiles().active_name().as_deref(), Some("review"));
    assert_eq!(reg.workspace().active_layout().as_deref(), Some("review-inspect"));
    assert_eq!(
        reg.workspace().panel_visibility().get("properties").copied(),
        Some(true)
    );
    assert_eq!(
        reg.workspace().panel_visibility().get("layers").copied(),
        Some(false)
    );
    assert_eq!(reg.theme().get(), ThemePreference::Light);
    assert_eq!(reg.appearance().theme_name(), "standard-light");
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(km.preset_name(), "review-keys");
        assert_eq!(
            km.resolve(KeyEvent::char('i'), Context::Canvas),
            Resolve::Command("board.info")
        );
    }

    // Switching profile must never touch the board.
    let board_after = reg.invoke(&mut engine, "board.info", Params::new()).text;
    assert_eq!(board_after, board_before);
    let history_after = reg.invoke(&mut engine, "history.list", Params::new()).text;
    assert_eq!(history_after, history_before, "switching profile must not push an undo commit");
    let _ = CanvasTheme::standard_light();
}

#[test]
fn profile_switch_default_preserves_layer_hotkeys_and_builtin_shortcuts() {
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();

    // Verify default layer hotkey resolves before switching.
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Command("layer.set F.Cu")
        );
    }

    // Switch to built-in "default" profile: must keep default layer hotkeys and built-in shortcuts.
    let r_def = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "default"));
    assert!(!r_def.is_error, "profile.switch default failed: {}", r_def.text);
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Command("layer.set F.Cu")
        );
        assert_eq!(
            km.resolve(KeyEvent::char('u'), Context::Canvas),
            Resolve::Command("view.toggle_units")
        );
    }

    // Switch to built-in "routing" profile: keeps default layer hotkeys and adds routing shortcuts.
    let r_rt = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "routing"));
    assert!(!r_rt.is_error, "profile.switch routing failed: {}", r_rt.text);
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Command("layer.set F.Cu")
        );
        assert_eq!(
            km.resolve(KeyEvent::char('x'), Context::Canvas),
            Resolve::Command("route.abort")
        );
    }

    // Switch back to "default": routing-only shortcut 'x' is gone, default layer hotkey remains.
    let r_back = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "default"));
    assert!(!r_back.is_error, "profile.switch default failed: {}", r_back.text);
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Command("layer.set F.Cu")
        );
        assert_eq!(km.resolve(KeyEvent::char('x'), Context::Canvas), Resolve::Nothing);
    }
}

#[test]
fn profile_save_captures_and_restores_current_state() {
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();

    reg.theme().set(ThemePreference::Dark);
    reg.appearance().set_theme_name("standard-dark");
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        km.bind(Context::Canvas, KeySequence::parse("Q").unwrap(), "view.toggle_units")
            .unwrap();
    }

    let r_save = reg.invoke(&mut engine, "profile.save", Params::new().text("name", "custom-work"));
    assert!(!r_save.is_error, "profile.save failed: {}", r_save.text);
    assert_eq!(reg.profiles().active_name().as_deref(), Some("custom-work"));

    // Switch away to review (light theme, no Q binding).
    let r_rev = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "review"));
    assert!(!r_rev.is_error, "profile.switch review failed: {}", r_rev.text);
    assert_eq!(reg.theme().get(), ThemePreference::Light);

    // Switch back to custom-work and verify state is restored.
    let r_rest = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "custom-work"));
    assert!(!r_rest.is_error, "profile.switch custom-work failed: {}", r_rest.text);
    assert_eq!(reg.theme().get(), ThemePreference::Dark);
    assert_eq!(reg.appearance().theme_name(), "standard-dark");
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(
            km.resolve(KeyEvent::char('q'), Context::Canvas),
            Resolve::Command("view.toggle_units")
        );
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Command("layer.set F.Cu")
        );
    }
}

#[test]
fn builtin_profile_bindings_are_valid_and_safe() {
    let reg = ticad_edit::commands::registry();
    let units = reg.units().get();
    for name in ["default", "routing", "review"] {
        let profile = reg
            .profiles()
            .get(name)
            .unwrap_or_else(|| panic!("missing built-in profile '{name}'"));
        assert!(!profile.bindings.is_empty(), "profile '{name}' should define bindings");
        for (_ctx, seq, cmd_line) in &profile.bindings {
            let parsed = ticad_edit::tl::parse_line(&reg, cmd_line)
                .unwrap_or_else(|e| panic!("profile '{name}' binding '{cmd_line}' failed to parse: {e}"))
                .unwrap_or_else(|| panic!("profile '{name}' binding '{cmd_line}' is not a known command"));
            let spec = reg
                .get(&parsed.0)
                .unwrap_or_else(|| panic!("profile '{name}' command '{}' missing from registry", parsed.0));
            ticad_edit::params::bind(&spec.id, &spec.params, &parsed.1, &units).unwrap_or_else(|e| {
                panic!("profile '{name}' binding '{cmd_line}' failed parameter binding: {e}")
            });
            if spec.id == "route.finish" {
                let has_modifier = seq.strokes().iter().any(|p| {
                    p.modifiers.ctrl || p.modifiers.alt || p.modifiers.meta
                });
                assert!(
                    has_modifier,
                    "profile '{name}' must not bind bare unmodified key '{seq}' to route.finish"
                );
            }
        }
    }
}

#[test]
fn profile_save_preserves_preset_unbinds() {
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();

    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert!(km.unbind(Context::Canvas, KeySequence::parse("PageUp").unwrap()));
    }

    let r_save = reg.invoke(&mut engine, "profile.save", Params::new().text("name", "no-pageup"));
    assert!(!r_save.is_error, "profile.save failed: {}", r_save.text);

    // Switch to default (which keeps PageUp bound), then back to no-pageup.
    let r_def = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "default"));
    assert!(!r_def.is_error);
    assert_eq!(
        reg.keymap().lock().resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
        Resolve::Command("layer.set F.Cu")
    );

    let r_back = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "no-pageup"));
    assert!(!r_back.is_error);
    assert_eq!(
        reg.keymap().lock().resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
        Resolve::Nothing,
        "unbound preset key must stay unbound after restoring saved profile"
    );
}

#[test]
fn profile_switch_different_preset_does_not_relabel_old_preset_bindings() {
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();

    // First activate default ("ticad" preset, which has PageUp -> layer.set F.Cu).
    let r_def = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "default"));
    assert!(!r_def.is_error);

    // Define and switch to a profile with a different keymap_preset.
    reg.profiles()
        .define(Profile {
            name: "other-preset-profile".into(),
            layout: LayoutProfile {
                preset: "default".into(),
                panels: BTreeMap::new(),
            },
            keymap_preset: "custom-other".into(),
            bindings: vec![(
                Context::Canvas,
                KeySequence::parse("W").unwrap(),
                "board.info".into(),
            )],
            unbinds: Vec::new(),
            ui_theme: ThemePreference::Dark,
            canvas_theme: "standard-dark".into(),
        })
        .unwrap();

    let r_other = reg.invoke(
        &mut engine,
        "profile.switch",
        Params::new().text("name", "other-preset-profile"),
    );
    assert!(!r_other.is_error);
    {
        let km_h = reg.keymap();
        let mut km = km_h.lock();
        assert_eq!(km.preset_name(), "custom-other");
        assert_eq!(
            km.resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
            Resolve::Nothing,
            "switching to a different keymap_preset must not inherit the previous preset's bindings"
        );
        assert_eq!(
            km.resolve(KeyEvent::char('w'), Context::Canvas),
            Resolve::Command("board.info")
        );
    }

    // Switching back to "default" restores "ticad" preset bindings.
    let r_back = reg.invoke(&mut engine, "profile.switch", Params::new().text("name", "default"));
    assert!(!r_back.is_error);
    assert_eq!(
        reg.keymap().lock().resolve(KeyEvent::new(Key::PageUp, Modifiers::NONE), Context::Canvas),
        Resolve::Command("layer.set F.Cu")
    );
}
