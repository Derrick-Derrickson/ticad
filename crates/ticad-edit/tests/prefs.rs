use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use ticad_edit::prefs::{
    PrefChanged, PrefError, PrefType, PrefValue, Prefs, PrefsHandle, Schema, SettingDef,
};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_prefs_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn register_display(schema: &mut Schema) {
    schema
        .register(SettingDef::new(
            "display.anti_alias",
            "Display",
            "Anti-aliasing",
            "Smooth edges on the 2D board canvas.",
            PrefValue::Bool(true),
        ))
        .unwrap();
    schema
        .register(SettingDef::new(
            "display.grid_opacity",
            "Display",
            "Grid opacity",
            "Opacity of the canvas grid lines.",
            PrefValue::Float(0.75),
        ))
        .unwrap();
    schema
        .register(
            SettingDef::new(
                "display.theme",
                "Display",
                "Theme",
                "Visual colour theme for the editor.",
                PrefValue::String("dark".into()),
            )
            .with_type(PrefType::Enum(vec!["dark".into(), "light".into(), "high-contrast".into()])),
        )
        .unwrap();
}

fn register_editor(schema: &mut Schema) {
    schema
        .register(SettingDef::new(
            "editor.autosave_secs",
            "Editor",
            "Autosave interval",
            "Seconds between automatic background saves.",
            PrefValue::Int(60),
        ))
        .unwrap();
    schema
        .register(SettingDef::new(
            "editor.recent_dirs",
            "Editor",
            "Recent directories",
            "Recently opened project directories.",
            PrefValue::StringList(vec!["/tmp/a".into()]),
        ))
        .unwrap();
}

fn sample_schema() -> Schema {
    let mut s = Schema::new();
    register_display(&mut s);
    register_editor(&mut s);
    s
}

#[test]
fn prefs_round_trip() {
    let dir = TempDir::new("round_trip");
    let path = dir.0.join("prefs.toml");

    let mut prefs = Prefs::new(sample_schema());
    assert_eq!(prefs.get("display.anti_alias"), Some(&PrefValue::Bool(true)));

    prefs.set("display.anti_alias", PrefValue::Bool(false)).unwrap();
    prefs.set("display.grid_opacity", PrefValue::Float(0.4)).unwrap();
    prefs.set("display.theme", PrefValue::String("light".into())).unwrap();
    prefs.set("editor.autosave_secs", PrefValue::Int(120)).unwrap();
    prefs
        .set("editor.recent_dirs", PrefValue::StringList(vec!["/work/b1".into(), "/work/b2".into()]))
        .unwrap();

    prefs.save(&path).unwrap();
    let loaded = Prefs::load(sample_schema(), &path).unwrap();

    assert_eq!(loaded.get("display.anti_alias"), Some(&PrefValue::Bool(false)));
    assert_eq!(loaded.get("display.grid_opacity"), Some(&PrefValue::Float(0.4)));
    assert_eq!(loaded.get("display.theme"), Some(&PrefValue::String("light".into())));
    assert_eq!(loaded.get("editor.autosave_secs"), Some(&PrefValue::Int(120)));
    assert_eq!(
        loaded.get("editor.recent_dirs"),
        Some(&PrefValue::StringList(vec!["/work/b1".into(), "/work/b2".into()]))
    );
    assert_eq!(loaded.to_toml_string().unwrap(), prefs.to_toml_string().unwrap());

    if let Some(def_path) = Prefs::default_path() {
        assert!(def_path.ends_with("ticad/prefs.toml"));
    }
}

#[test]
fn prefs_migrates_older_version() {
    let mut schema = Schema::with_version(3);
    register_display(&mut schema);

    // v1 -> v2: rename display.antialias -> display.anti_alias
    schema.add_migration(1, 2, Arc::new(|tbl| {
        if let Some(toml::Value::Table(display)) = tbl.get_mut("display")
            && let Some(v) = display.remove("antialias")
        {
            display.insert("anti_alias".into(), v);
        }
        Ok(())
    }));

    // v2 -> v3: convert display.grid_opacity from 0..100 integer percent to 0.0..1.0 float
    schema.add_migration(2, 3, Arc::new(|tbl| {
        if let Some(toml::Value::Table(display)) = tbl.get_mut("display")
            && let Some(toml::Value::Integer(pct)) = display.get("grid_opacity").cloned()
        {
            display.insert("grid_opacity".into(), toml::Value::Float(pct as f64 / 100.0));
        }
        Ok(())
    }));

    let v1_toml = r#"
schema_version = 1

[display]
antialias = false
grid_opacity = 50
"#;

    let prefs = Prefs::from_toml_str(schema, v1_toml).unwrap();
    assert_eq!(prefs.get("display.anti_alias"), Some(&PrefValue::Bool(false)));
    assert_eq!(prefs.get("display.grid_opacity"), Some(&PrefValue::Float(0.5)));
    assert_eq!(prefs.get("display.theme"), Some(&PrefValue::String("dark".into())));

    let saved = prefs.to_toml_string().unwrap();
    assert!(saved.contains("schema_version = 3"), "saved TOML:\n{saved}");
}

#[test]
fn prefs_unknown_keys_survive() {
    let dir = TempDir::new("unknown_keys");
    let path = dir.0.join("prefs.toml");

    let input = r#"
schema_version = 1
top_level_extra = "keep-me"

[display]
anti_alias = false
future_display_flag = true

[plugin.custom]
endpoint = "http://localhost:9000"
retries = 3
"#;

    let mut prefs = Prefs::from_toml_str(sample_schema(), input).unwrap();
    assert_eq!(prefs.get("display.anti_alias"), Some(&PrefValue::Bool(false)));

    prefs.set("display.anti_alias", PrefValue::Bool(true)).unwrap();
    prefs.save(&path).unwrap();

    let saved_text = std::fs::read_to_string(&path).unwrap();
    let parsed: toml::Table = toml::from_str(&saved_text).unwrap();
    assert_eq!(parsed.get("top_level_extra").and_then(|v| v.as_str()), Some("keep-me"));
    assert_eq!(
        parsed["display"].as_table().unwrap().get("future_display_flag").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        parsed["plugin"]["custom"].as_table().unwrap().get("endpoint").and_then(|v| v.as_str()),
        Some("http://localhost:9000")
    );
    assert_eq!(
        parsed["plugin"]["custom"].as_table().unwrap().get("retries").and_then(|v| v.as_integer()),
        Some(3)
    );

    let reloaded = Prefs::load(sample_schema(), &path).unwrap();
    assert_eq!(reloaded.get("display.anti_alias"), Some(&PrefValue::Bool(true)));
}

#[test]
fn prefs_set_is_a_registry_command() {
    let reg = ticad_edit::commands::registry();
    assert!(reg.get("prefs.get").is_some());
    assert!(reg.get("prefs.set").is_some());
    assert!(reg.get("prefs.reset").is_some());

    // Register sample schema on the registry's PrefsHandle
    reg.prefs().register_schema(register_display).unwrap();
    reg.prefs().register_schema(register_editor).unwrap();

    let events: Arc<Mutex<Vec<PrefChanged>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = events.clone();
    reg.prefs().subscribe(Arc::new(move |ev| {
        events_cb.lock().unwrap().push(ev.clone());
    }));

    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(reg));

    let r = engine.invoke("prefs.get", Params::new().text("path", "display.anti_alias"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "true");

    let r = engine.invoke(
        "prefs.set",
        Params::new().text("path", "display.anti_alias").text("value", "false"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = engine.invoke("prefs.get", Params::new().text("path", "display.anti_alias"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "false");

    let r = engine.invoke(
        "prefs.set",
        Params::new().text("path", "editor.autosave_secs").text("value", "300"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = engine.invoke("prefs.reset", Params::new().text("path", "display.anti_alias"));
    assert!(!r.is_error, "{}", r.text);
    let r = engine.invoke("prefs.get", Params::new().text("path", "display.anti_alias"));
    assert_eq!(r.text, "true");

    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].path, "display.anti_alias");
    assert_eq!(recorded[0].old, PrefValue::Bool(true));
    assert_eq!(recorded[0].new, PrefValue::Bool(false));
    assert_eq!(recorded[1].path, "editor.autosave_secs");
    assert_eq!(recorded[1].new, PrefValue::Int(300));
    assert_eq!(recorded[2].path, "display.anti_alias");
    assert_eq!(recorded[2].new, PrefValue::Bool(true));
}

#[test]
fn prefs_setting_requires_title_description_and_default() {
    let mut schema = Schema::new();
    assert!(schema
        .register(SettingDef::new("a.b", "General", "", "desc", PrefValue::Bool(true)))
        .is_err());
    assert!(schema
        .register(SettingDef::new("a.b", "General", "Title", "", PrefValue::Bool(true)))
        .is_err());
    assert!(schema
        .register(SettingDef::new("a.b", "", "Title", "desc", PrefValue::Bool(true)))
        .is_err());
    assert!(schema
        .register(SettingDef::new("", "General", "Title", "desc", PrefValue::Bool(true)))
        .is_err());
    assert!(schema
        .register(SettingDef::new("schema_version", "General", "Title", "desc", PrefValue::Int(1)))
        .is_err());
}

#[test]
fn prefs_queued_write_persists_to_disk() {
    let dir = TempDir::new("queued_write");
    let path = dir.0.join("nested").join("prefs.toml");

    let prefs = Prefs::new(sample_schema());
    let handle = PrefsHandle::with_path(prefs, path.clone());
    handle.set("display.anti_alias", PrefValue::Bool(false)).unwrap();
    handle.flush().unwrap();

    let loaded = Prefs::load(sample_schema(), &path).unwrap();
    assert_eq!(loaded.get("display.anti_alias"), Some(&PrefValue::Bool(false)));
}

#[test]
fn prefs_set_through_registry_persists_to_attached_path() {
    let dir = TempDir::new("registry_attach");
    let path = dir.0.join("prefs.toml");

    let reg = ticad_edit::commands::registry();
    reg.prefs().register_schema(register_display).unwrap();
    reg.prefs().attach(path.clone()).unwrap();

    let prefs_handle = reg.prefs();
    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(reg));

    let r = engine.invoke(
        "prefs.set",
        Params::new().text("path", "display.anti_alias").text("value", "false"),
    );
    assert!(!r.is_error, "{}", r.text);
    prefs_handle.flush().unwrap();

    let loaded = Prefs::load(sample_schema(), &path).unwrap();
    assert_eq!(loaded.get("display.anti_alias"), Some(&PrefValue::Bool(false)));

    // Also verify Registry::set_prefs before registering prefs.* commands.
    let path2 = dir.0.join("prefs2.toml");
    let mut reg2 = Registry::new();
    let loaded2 = Prefs::load_or_default(sample_schema(), &path2).unwrap();
    reg2.set_prefs(PrefsHandle::with_path(loaded2, path2.clone()));
    ticad_edit::prefs::register(&mut reg2).unwrap();
    let prefs2 = reg2.prefs();

    let mut engine2 = Engine::new();
    engine2.set_dispatch(Arc::new(reg2));
    let r2 = engine2.invoke(
        "prefs.set",
        Params::new().text("path", "editor.autosave_secs").text("value", "420"),
    );
    assert!(!r2.is_error, "{}", r2.text);
    prefs2.flush().unwrap();

    let reloaded2 = Prefs::load(sample_schema(), &path2).unwrap();
    assert_eq!(reloaded2.get("editor.autosave_secs"), Some(&PrefValue::Int(420)));
}

#[test]
fn prefs_concurrent_sets_preserve_latest_state_on_disk() {
    let dir = TempDir::new("concurrent_sets");
    let path = dir.0.join("prefs.toml");

    let handle = PrefsHandle::with_path(Prefs::new(sample_schema()), path.clone());
    let mut threads = Vec::new();
    for t in 0..4 {
        let h = handle.clone();
        threads.push(std::thread::spawn(move || {
            for i in 0..50 {
                h.set("editor.autosave_secs", PrefValue::Int((t * 100 + i) as i64))
                    .unwrap();
            }
        }));
    }
    for th in threads {
        th.join().unwrap();
    }
    handle.flush().unwrap();

    let expected = handle.get("editor.autosave_secs").unwrap();
    let loaded = Prefs::load(sample_schema(), &path).unwrap();
    assert_eq!(loaded.get("editor.autosave_secs"), Some(&expected));
}

#[test]
fn prefs_invalid_value_falls_back_to_default_and_preserves_other_settings() {
    let input = r#"
schema_version = 1

[display]
anti_alias = false
theme = "nonexistent-theme"

[editor]
autosave_secs = "not-an-integer"
"#;

    let prefs = Prefs::from_toml_str(sample_schema(), input).unwrap();
    assert_eq!(prefs.get("display.anti_alias"), Some(&PrefValue::Bool(false)));
    assert_eq!(prefs.get("display.theme"), Some(&PrefValue::String("dark".into())));
    assert_eq!(prefs.get("editor.autosave_secs"), Some(&PrefValue::Int(60)));
}

#[test]
fn prefs_rejects_newer_version_and_migration_gaps() {
    let newer = r#"
schema_version = 99

[display]
anti_alias = false
"#;
    assert!(matches!(
        Prefs::from_toml_str(sample_schema(), newer),
        Err(PrefError::Migration(_))
    ));

    let mut gapped = Schema::with_version(3);
    register_display(&mut gapped);
    gapped.add_migration(2, 3, Arc::new(|_| Ok(())));
    let v1 = r#"
schema_version = 1

[display]
anti_alias = false
"#;
    assert!(matches!(
        Prefs::from_toml_str(gapped, v1),
        Err(PrefError::Migration(_))
    ));
}

#[test]
fn prefs_load_or_default_accepts_empty_and_unversioned_files() {
    let dir = TempDir::new("unversioned");

    let empty_path = dir.0.join("empty.toml");
    std::fs::write(&empty_path, "").unwrap();
    let empty = Prefs::load_or_default(sample_schema(), &empty_path).unwrap();
    assert_eq!(empty.get("display.anti_alias"), Some(&PrefValue::Bool(true)));
    assert_eq!(empty.get("editor.autosave_secs"), Some(&PrefValue::Int(60)));

    let unversioned_path = dir.0.join("unversioned.toml");
    std::fs::write(&unversioned_path, "[display]\nanti_alias = false\n").unwrap();
    let unversioned = Prefs::load_or_default(sample_schema(), &unversioned_path).unwrap();
    assert_eq!(unversioned.get("display.anti_alias"), Some(&PrefValue::Bool(false)));
    assert_eq!(unversioned.get("display.theme"), Some(&PrefValue::String("dark".into())));
}

#[test]
fn prefs_undo_redo_commands_and_batch_mutations() {
    let mut reg = Registry::new();
    reg.set_prefs(PrefsHandle::new(Prefs::new(sample_schema())));
    ticad_edit::prefs::register(&mut reg).unwrap();
    let prefs = reg.prefs();

    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(reg));

    // Change multiple preferences on the Display page via `prefs.set`.
    let r = engine.invoke(
        "prefs.set",
        Params::new()
            .text("path", "display.anti_alias")
            .text("value", "false"),
    );
    assert!(!r.is_error, "{}", r.text);
    let r = engine.invoke(
        "prefs.set",
        Params::new()
            .text("path", "display.theme")
            .text("value", "light"),
    );
    assert!(!r.is_error, "{}", r.text);

    // `prefs.reset page=Display` resets both in one undoable batch.
    let r = engine.invoke("prefs.reset", Params::new().text("page", "Display"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(prefs.get("display.anti_alias"), Some(PrefValue::Bool(true)));
    assert_eq!(prefs.get("display.theme"), Some(PrefValue::String("dark".into())));

    // A single `prefs.undo` restores both pre-reset values.
    let r = engine.invoke("prefs.undo", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(prefs.get("display.anti_alias"), Some(PrefValue::Bool(false)));
    assert_eq!(prefs.get("display.theme"), Some(PrefValue::String("light".into())));

    // `prefs.redo` re-applies the reset.
    let r = engine.invoke("prefs.redo", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(prefs.get("display.anti_alias"), Some(PrefValue::Bool(true)));
    assert_eq!(prefs.get("display.theme"), Some(PrefValue::String("dark".into())));

    // `import_toml_str` also records as a single undoable batch.
    let imported = "[display]\nanti_alias = false\ngrid_opacity = 0.25\n";
    let report = prefs.import_toml_str(imported).unwrap();
    assert_eq!(report.imported, 2);
    assert!(prefs.undo().unwrap());
    assert_eq!(prefs.get("display.anti_alias"), Some(PrefValue::Bool(true)));
    assert_eq!(prefs.get("display.grid_opacity"), Some(PrefValue::Float(0.75)));
}

#[test]
fn prefs_undo_stack_depth_is_capped() {
    let prefs = PrefsHandle::new(Prefs::new(sample_schema()));
    let cap = ticad_edit::prefs::MAX_PREFS_UNDO_DEPTH;
    for i in 1..=(cap + 25) {
        prefs
            .set("editor.autosave_secs", PrefValue::Int(i as i64))
            .unwrap();
    }
    let mut undone = 0;
    while prefs.undo().unwrap() {
        undone += 1;
    }
    assert_eq!(undone, cap);
}
