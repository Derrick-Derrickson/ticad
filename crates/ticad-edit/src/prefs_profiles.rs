//! Preferences export, import (cross-machine / cross-version), and named preference profiles
//! (`prefs.export`, `prefs.import`, `profile.switch`, `profile.save`; ARCH_UI_012, REQ_UI_217, REQ_UI_218, REQ_UI_219).

use crate::appearance::AppearanceHandle;
use crate::canvas_theme_edit::ThemeStoreHandle;
use crate::keymap::{Context, KeySequence, Keymap, KeymapHandle};
use crate::keymap_io::{format_keymap_text, import_keymap_from_str};
use crate::params::{ParamSpec, ParamType};
use crate::prefs::PrefsHandle;
use crate::registry::{CommandCatalogHandle, CommandSpec, Registry};
use crate::theme::{ThemeHandle, ThemePreference};
use crate::workspace::WorkspaceHandle;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use ticad_engine::Reply;

/// Current archive format version for `prefs.export` / `prefs.import`.
pub const ARCHIVE_VERSION: u32 = 1;

/// Dockable workspace layout settings stored inside a [`Profile`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutProfile {
    pub preset: String,
    #[serde(default)]
    pub panels: BTreeMap<String, bool>,
}

/// A named preference profile holding layout, shortcuts, and colours (REQ_UI_219).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub layout: LayoutProfile,
    pub keymap_preset: String,
    pub bindings: Vec<(Context, KeySequence, String)>,
    pub unbinds: Vec<(Context, KeySequence)>,
    pub ui_theme: ThemePreference,
    pub canvas_theme: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BindingToml {
    context: String,
    sequence: String,
    command: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct UnbindToml {
    context: String,
    sequence: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ProfileToml {
    name: String,
    layout: LayoutProfile,
    keymap_preset: String,
    #[serde(default)]
    bindings: Vec<BindingToml>,
    #[serde(default)]
    unbinds: Vec<UnbindToml>,
    ui_theme: String,
    canvas_theme: String,
}

impl Profile {
    fn to_toml_struct(&self) -> ProfileToml {
        let bindings = self
            .bindings
            .iter()
            .map(|(ctx, seq, cmd)| BindingToml {
                context: ctx.to_string(),
                sequence: seq.to_string(),
                command: cmd.clone(),
            })
            .collect();
        let unbinds = self
            .unbinds
            .iter()
            .map(|(ctx, seq)| UnbindToml {
                context: ctx.to_string(),
                sequence: seq.to_string(),
            })
            .collect();
        ProfileToml {
            name: self.name.clone(),
            layout: self.layout.clone(),
            keymap_preset: self.keymap_preset.clone(),
            bindings,
            unbinds,
            ui_theme: self.ui_theme.as_str().to_owned(),
            canvas_theme: self.canvas_theme.clone(),
        }
    }

    fn from_toml_struct(t: ProfileToml) -> Result<Self, String> {
        let name = t.name.trim().to_owned();
        if name.is_empty() {
            return Err("profile name must not be empty".into());
        }
        let ui_theme = ThemePreference::parse(&t.ui_theme)
            .ok_or_else(|| format!("unknown ui_theme '{}' in profile '{name}'", t.ui_theme))?;
        let mut bindings = Vec::with_capacity(t.bindings.len());
        for b in t.bindings {
            let ctx = Context::parse(&b.context)
                .map_err(|e| format!("unknown keymap context '{}' in profile '{name}': {e}", b.context))?;
            let seq = KeySequence::parse(&b.sequence)
                .map_err(|e| format!("invalid key sequence '{}' in profile '{name}': {e}", b.sequence))?;
            bindings.push((ctx, seq, b.command));
        }
        let mut unbinds = Vec::with_capacity(t.unbinds.len());
        for u in t.unbinds {
            let ctx = Context::parse(&u.context)
                .map_err(|e| format!("unknown keymap context '{}' in profile '{name}': {e}", u.context))?;
            let seq = KeySequence::parse(&u.sequence)
                .map_err(|e| format!("invalid key sequence '{}' in profile '{name}': {e}", u.sequence))?;
            unbinds.push((ctx, seq));
        }
        Ok(Self {
            name,
            layout: t.layout,
            keymap_preset: t.keymap_preset,
            bindings,
            unbinds,
            ui_theme,
            canvas_theme: t.canvas_theme,
        })
    }
}

/// In-memory store of named preference profiles.
///
/// Follow-up: saved profiles currently live in memory and persist across runs only via
/// `prefs.export` / `prefs.import` rather than automatic disk storage.
#[derive(Clone, Debug)]
pub struct ProfileStore {
    profiles: BTreeMap<String, Profile>,
    active: Option<String>,
    preset_bases: BTreeMap<String, Vec<(Context, KeySequence, String)>>,
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self::new()
    }
}

fn builtin_bindings(pairs: &[(&str, &str)]) -> Vec<(Context, KeySequence, String)> {
    pairs
        .iter()
        .filter_map(|(seq, cmd)| KeySequence::parse(seq).ok().map(|s| (Context::Canvas, s, (*cmd).to_owned())))
        .collect()
}

impl ProfileStore {
    pub fn new() -> Self {
        let mut store = Self {
            profiles: BTreeMap::new(),
            active: Some("default".into()),
            preset_bases: BTreeMap::new(),
        };
        let _ = store.define(Profile {
            name: "default".into(),
            layout: LayoutProfile {
                preset: "default".into(),
                panels: BTreeMap::new(),
            },
            keymap_preset: "ticad".into(),
            bindings: builtin_bindings(&[
                ("U", "view.toggle_units"),
                ("Ctrl+Z", "edit.undo"),
                ("Ctrl+Y", "edit.redo"),
            ]),
            unbinds: Vec::new(),
            ui_theme: ThemePreference::System,
            canvas_theme: "standard-dark".into(),
        });
        let _ = store.define(Profile {
            name: "routing".into(),
            layout: LayoutProfile {
                preset: "routing".into(),
                panels: BTreeMap::new(),
            },
            keymap_preset: "ticad".into(),
            bindings: builtin_bindings(&[
                ("X", "route.abort"),
                ("C", "route.commit"),
                ("B", "route.via B.Cu"),
                ("S", "route.optimise"),
                ("Ctrl+Shift+F", "route.finish"),
                ("G", "grid.next"),
                ("A", "snap.angle_cycle"),
            ]),
            unbinds: Vec::new(),
            ui_theme: ThemePreference::Dark,
            canvas_theme: "standard-dark".into(),
        });
        let _ = store.define(Profile {
            name: "review".into(),
            layout: LayoutProfile {
                preset: "review".into(),
                panels: BTreeMap::new(),
            },
            keymap_preset: "ticad".into(),
            bindings: builtin_bindings(&[
                ("I", "board.info"),
                ("D", "check.drc"),
                ("M", "inspect.distance"),
                ("F", "view.fill track outline"),
                ("U", "view.toggle_units"),
            ]),
            unbinds: Vec::new(),
            ui_theme: ThemePreference::Light,
            canvas_theme: "standard-light".into(),
        });
        store
    }

    /// Define or update a named profile.
    pub fn define(&mut self, profile: Profile) -> Result<(), String> {
        let name = profile.name.trim();
        if name.is_empty() {
            return Err("profile name must not be empty".into());
        }
        self.profiles.insert(name.to_owned(), profile);
        Ok(())
    }

    /// Look up a profile by name.
    pub fn get(&self, name: &str) -> Option<Profile> {
        self.profiles.get(name).cloned()
    }

    /// Sorted list of all defined profile names.
    pub fn names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }

    /// Name of the currently active profile, if any.
    pub fn active_name(&self) -> Option<String> {
        self.active.clone()
    }
}

/// Thread-safe handle to [`ProfileStore`], shared on [`Registry`].
#[derive(Clone, Debug, Default)]
pub struct ProfileStoreHandle(Arc<Mutex<ProfileStore>>);

impl ProfileStoreHandle {
    pub fn define(&self, profile: Profile) -> Result<(), String> {
        self.0.lock().unwrap().define(profile)
    }

    pub fn get(&self, name: &str) -> Option<Profile> {
        self.0.lock().unwrap().get(name)
    }

    pub fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().names()
    }

    pub fn active_name(&self) -> Option<String> {
        self.0.lock().unwrap().active_name()
    }

    /// Switch at run time to profile `name`, updating layout, keymap, and colours without
    /// modifying the board.
    pub fn switch(
        &self,
        name: &str,
        workspace: &WorkspaceHandle,
        keymap: &KeymapHandle,
        theme: &ThemeHandle,
        appearance: &AppearanceHandle,
    ) -> Result<Profile, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("profile.switch: profile name must not be empty".into());
        }
        let profile = {
            let mut store = self.0.lock().unwrap();
            let p = store
                .profiles
                .get(name)
                .cloned()
                .ok_or_else(|| format!("profile.switch: unknown profile '{name}'"))?;
            store.active = Some(name.to_owned());
            p
        };

        workspace.apply_layout(&profile.layout.preset, &profile.layout.panels);
        {
            let mut km = keymap.lock();
            let cur_preset = km.preset_name().to_owned();
            let cur_base: Vec<(Context, KeySequence, String)> = km
                .preset_bindings()
                .map(|(ctx, seq, cmd)| (ctx, seq, cmd.to_owned()))
                .collect();
            let base = {
                let mut store = self.0.lock().unwrap();
                if !cur_base.is_empty() {
                    store.preset_bases.entry(cur_preset.clone()).or_insert_with(|| cur_base.clone());
                    if cur_preset == "custom" && profile.keymap_preset == "ticad" {
                        store.preset_bases.entry("ticad".into()).or_insert_with(|| cur_base.clone());
                    }
                }
                if profile.keymap_preset == cur_preset {
                    cur_base
                } else if let Some(cached) = store.preset_bases.get(&profile.keymap_preset) {
                    cached.clone()
                } else if cur_preset == "custom" && profile.keymap_preset == "ticad" {
                    cur_base
                } else {
                    Vec::new()
                }
            };
            let mut next = Keymap::with_preset(profile.keymap_preset.clone(), base);
            for (ctx, seq) in &profile.unbinds {
                next.unbind(*ctx, *seq);
            }
            for (ctx, seq, cmd) in &profile.bindings {
                let _ = next.rebind(*ctx, *seq, cmd.clone());
            }
            *km = next;
        }
        theme.set(profile.ui_theme);
        appearance.set_theme_name(&profile.canvas_theme);

        Ok(profile)
    }

    /// Capture the current layout, keymap, and colours into a named profile and make it active.
    pub fn save_current(
        &self,
        name: &str,
        workspace: &WorkspaceHandle,
        keymap: &KeymapHandle,
        theme: &ThemeHandle,
        appearance: &AppearanceHandle,
    ) -> Result<Profile, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("profile.save: profile name must not be empty".into());
        }
        let (keymap_preset, bindings, unbinds) = {
            let km = keymap.lock();
            let preset = km.preset_name().to_owned();
            let bindings = km
                .override_bindings()
                .map(|(ctx, seq, cmd)| (ctx, seq, cmd.to_owned()))
                .collect();
            let unbinds = km.override_unbinds().collect();
            (preset, bindings, unbinds)
        };
        let profile = Profile {
            name: name.to_owned(),
            layout: LayoutProfile {
                preset: workspace.active_layout().unwrap_or_else(|| "default".into()),
                panels: workspace.panel_visibility(),
            },
            keymap_preset,
            bindings,
            unbinds,
            ui_theme: theme.get(),
            canvas_theme: appearance.theme_name(),
        };
        let mut store = self.0.lock().unwrap();
        store.define(profile.clone())?;
        store.active = Some(name.to_owned());
        Ok(profile)
    }
}

/// Summary returned by [`import_archive`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveImportReport {
    pub prefs_imported: usize,
    pub prefs_unknown_kept: usize,
    pub keymap_imported: usize,
    pub themes_imported: usize,
    pub profiles_imported: usize,
    pub skipped: Vec<String>,
}

impl ArchiveImportReport {
    pub fn format_summary(&self) -> String {
        let mut msg = format!(
            "imported {} preference(s) ({} unknown kept), {} binding(s), {} theme(s), {} profile(s)",
            self.prefs_imported,
            self.prefs_unknown_kept,
            self.keymap_imported,
            self.themes_imported,
            self.profiles_imported,
        );
        if !self.skipped.is_empty() {
            msg.push_str(&format!(
                "; skipped {}: {}",
                self.skipped.len(),
                self.skipped.join("; ")
            ));
        }
        msg
    }
}

/// Export all preferences, keymap, user themes, and profiles into a single TOML archive at `path`.
pub fn export_archive(
    path: &Path,
    prefs: &PrefsHandle,
    keymap: &KeymapHandle,
    theme_store: &ThemeStoreHandle,
    theme: &ThemeHandle,
    appearance: &AppearanceHandle,
    profiles: &ProfileStoreHandle,
) -> Result<(), String> {
    let mut root = toml::Table::new();
    root.insert("archive_version".into(), toml::Value::Integer(ARCHIVE_VERSION as i64));
    root.insert("ui_theme".into(), toml::Value::String(theme.get().as_str().to_owned()));
    root.insert("canvas_theme".into(), toml::Value::String(appearance.theme_name()));
    if let Some(active) = profiles.active_name() {
        root.insert("active_profile".into(), toml::Value::String(active));
    }

    let prefs_toml = prefs
        .to_toml_string()
        .map_err(|e| format!("prefs.export: {e}"))?;
    let prefs_table: toml::Table = toml::from_str(&prefs_toml)
        .map_err(|e| format!("prefs.export: parse prefs table: {e}"))?;
    root.insert("prefs".into(), toml::Value::Table(prefs_table));

    let (km_text, _) = {
        let km = keymap.lock();
        format_keymap_text(&km)
    };
    let mut km_table = toml::Table::new();
    km_table.insert("text".into(), toml::Value::String(km_text));
    root.insert("keymap".into(), toml::Value::Table(km_table));

    let mut themes_table = toml::Table::new();
    for t in theme_store.user_themes() {
        let t_toml = t
            .to_toml_string()
            .map_err(|e| format!("prefs.export: serialize theme '{}': {e}", t.name))?;
        themes_table.insert(t.name, toml::Value::String(t_toml));
    }
    root.insert("themes".into(), toml::Value::Table(themes_table));

    let mut profiles_table = toml::Table::new();
    for name in profiles.names() {
        if let Some(p) = profiles.get(&name) {
            let val = toml::Value::try_from(p.to_toml_struct())
                .map_err(|e| format!("prefs.export: serialize profile '{name}': {e}"))?;
            profiles_table.insert(name, val);
        }
    }
    root.insert("profiles".into(), toml::Value::Table(profiles_table));

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("prefs.export: create directory '{}': {e}", parent.display()))?;
    }
    let out = toml::to_string_pretty(&root).map_err(|e| format!("prefs.export: {e}"))?;
    std::fs::write(path, out).map_err(|e| format!("prefs.export: write '{}': {e}", path.display()))
}

/// Import preferences, keymap, user themes, and profiles from a TOML archive at `path`.
#[allow(clippy::too_many_arguments)]
pub fn import_archive(
    path: &Path,
    prefs: &PrefsHandle,
    keymap: &KeymapHandle,
    catalog: Option<&CommandCatalogHandle>,
    theme_store: &ThemeStoreHandle,
    theme: &ThemeHandle,
    appearance: &AppearanceHandle,
    profiles: &ProfileStoreHandle,
) -> Result<ArchiveImportReport, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("prefs.import: read '{}': {e}", path.display()))?;
    let mut root: toml::Table =
        toml::from_str(&text).map_err(|e| format!("prefs.import: parse '{}': {e}", path.display()))?;
    let mut report = ArchiveImportReport::default();

    if let Some(ver_val) = root.remove("archive_version") {
        match ver_val.as_integer() {
            Some(v) if v > ARCHIVE_VERSION as i64 => {
                report.skipped.push(format!(
                    "archive_version {v} is newer than supported v{ARCHIVE_VERSION}; unknown top-level sections will be skipped"
                ));
            }
            Some(v) if v < 0 => {
                report
                    .skipped
                    .push(format!("archive_version {v}: invalid negative version"));
            }
            Some(_) => {}
            None => {
                report
                    .skipped
                    .push("archive_version: expected integer".into());
            }
        }
    }
    let _ = root.remove("active_profile");

    if let Some(toml::Value::String(ui_t)) = root.remove("ui_theme") {
        match ThemePreference::parse(&ui_t) {
            Some(pref) => theme.set(pref),
            None => report.skipped.push(format!("ui_theme '{ui_t}': unknown theme")),
        }
    }

    if let Some(toml::Value::Table(prefs_tbl)) = root.remove("prefs") {
        let prefs_str = toml::to_string(&prefs_tbl)
            .map_err(|e| format!("prefs.import: serialize prefs section: {e}"))?;
        let pr = prefs
            .import_toml_str(&prefs_str)
            .map_err(|e| format!("prefs.import: {e}"))?;
        report.prefs_imported = pr.imported;
        report.prefs_unknown_kept = pr.unknown_kept;
        report.skipped.extend(pr.skipped);
    }

    if let Some(toml::Value::Table(mut km_tbl)) = root.remove("keymap")
        && let Some(toml::Value::String(km_text)) = km_tbl.remove("text")
    {
        let kr = {
            let mut km = keymap.lock();
            import_keymap_from_str(&mut km, &km_text, catalog)
                .map_err(|e| format!("prefs.import: keymap: {e}"))?
        };
        report.keymap_imported = kr.imported;
        for c in kr.conflicts {
            report.skipped.push(format!(
                "keymap {} '{}': {}",
                c.context, c.sequence, c.reason
            ));
        }
        for u in kr.unknown_commands {
            report.skipped.push(format!(
                "keymap {} '{}': unknown command '{}'",
                u.context, u.sequence, u.command
            ));
        }
    }

    if let Some(toml::Value::Table(themes_tbl)) = root.remove("themes") {
        for (name, val) in themes_tbl {
            match val {
                toml::Value::String(t_str) => match theme_store.import_from_str(&t_str, Some(&name)) {
                    Ok(_) => report.themes_imported += 1,
                    Err(e) => report.skipped.push(format!("theme '{name}': {e}")),
                },
                _ => report
                    .skipped
                    .push(format!("theme '{name}': expected TOML string")),
            }
        }
    }

    if let Some(toml::Value::String(ct)) = root.remove("canvas_theme") {
        if theme_store.resolve(&ct).is_some() {
            appearance.set_theme_name(&ct);
        } else {
            report
                .skipped
                .push(format!("canvas_theme '{ct}': theme not found"));
        }
    }

    if let Some(toml::Value::Table(profiles_tbl)) = root.remove("profiles") {
        for (name, val) in profiles_tbl {
            match val.try_into::<ProfileToml>().map_err(|e| e.to_string()).and_then(Profile::from_toml_struct) {
                Ok(p) => {
                    if let Err(e) = profiles.define(p) {
                        report.skipped.push(format!("profile '{name}': {e}"));
                    } else {
                        report.profiles_imported += 1;
                    }
                }
                Err(e) => report.skipped.push(format!("profile '{name}': {e}")),
            }
        }
    }

    for key in root.keys() {
        report
            .skipped
            .push(format!("top-level section '{key}': unknown archive section"));
    }

    Ok(report)
}

/// Register `prefs.export`, `prefs.import`, `profile.switch`, and `profile.save` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs_exp = r.prefs();
    let km_exp = r.keymap();
    let ts_exp = r.theme_store();
    let th_exp = r.theme();
    let app_exp = r.appearance();
    let prof_exp = r.profiles();

    let mut export_cmd = CommandSpec::new("prefs.export", "Export preferences");
    export_cmd.description =
        "Export all preferences, keymap, themes and profiles to a single archive file.".into();
    export_cmd.keywords = vec![
        "preferences".into(),
        "export".into(),
        "backup".into(),
        "archive".into(),
    ];
    export_cmd.menu = Some("Edit/Preferences/Export".into());
    export_cmd.example = Some("prefs.export file=ticad-prefs.toml".into());
    export_cmd.read_only = true;
    export_cmd.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Destination archive file path."),
    ];
    r.register(
        export_cmd,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("prefs.export: file path must not be empty");
            }
            match export_archive(
                Path::new(file),
                &prefs_exp,
                &km_exp,
                &ts_exp,
                &th_exp,
                &app_exp,
                &prof_exp,
            ) {
                Ok(()) => Reply::text(format!("exported preferences archive to {file}")),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let prefs_imp = r.prefs();
    let km_imp = r.keymap();
    let cat_imp = r.catalog();
    let ts_imp = r.theme_store();
    let th_imp = r.theme();
    let app_imp = r.appearance();
    let prof_imp = r.profiles();

    let mut import_cmd = CommandSpec::new("prefs.import", "Import preferences");
    import_cmd.description =
        "Import preferences, keymap, themes and profiles from an archive file.".into();
    import_cmd.keywords = vec![
        "preferences".into(),
        "import".into(),
        "restore".into(),
        "migrate".into(),
    ];
    import_cmd.menu = Some("Edit/Preferences/Import".into());
    import_cmd.example = Some("prefs.import file=ticad-prefs.toml".into());
    import_cmd.read_only = true;
    import_cmd.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Source archive file path."),
    ];
    r.register(
        import_cmd,
        Box::new(move |_, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("prefs.import: file path must not be empty");
            }
            match import_archive(
                Path::new(file),
                &prefs_imp,
                &km_imp,
                Some(&cat_imp),
                &ts_imp,
                &th_imp,
                &app_imp,
                &prof_imp,
            ) {
                Ok(report) => Reply::text(report.format_summary()),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let prof_sw = r.profiles();
    let ws_sw = r.workspace();
    let km_sw = r.keymap();
    let th_sw = r.theme();
    let app_sw = r.appearance();

    let mut switch_cmd = CommandSpec::new("profile.switch", "Switch preference profile");
    switch_cmd.description =
        "Switch at run time to a named preference profile holding layout, shortcuts and colours."
            .into();
    switch_cmd.keywords = vec![
        "profile".into(),
        "switch".into(),
        "layout".into(),
        "keymap".into(),
        "theme".into(),
    ];
    switch_cmd.menu = Some("View/Profiles/Switch".into());
    switch_cmd.example = Some("profile.switch name=routing".into());
    switch_cmd.read_only = true;
    switch_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name of the profile to activate."),
    ];
    r.register(
        switch_cmd,
        Box::new(move |_, p| {
            let name = p.str("name").unwrap_or_default();
            match prof_sw.switch(name, &ws_sw, &km_sw, &th_sw, &app_sw) {
                Ok(profile) => Reply::text(format!("switched to profile '{}'", profile.name)),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let prof_sv = r.profiles();
    let ws_sv = r.workspace();
    let km_sv = r.keymap();
    let th_sv = r.theme();
    let app_sv = r.appearance();

    let mut save_cmd = CommandSpec::new("profile.save", "Save preference profile");
    save_cmd.description =
        "Save the current layout, shortcuts and colours as a named preference profile.".into();
    save_cmd.keywords = vec![
        "profile".into(),
        "save".into(),
        "layout".into(),
        "keymap".into(),
        "theme".into(),
    ];
    save_cmd.menu = Some("View/Profiles/Save".into());
    save_cmd.example = Some("profile.save name=my-routing".into());
    save_cmd.read_only = true;
    save_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name of the profile to save."),
    ];
    r.register(
        save_cmd,
        Box::new(move |_, p| {
            let name = p.str("name").unwrap_or_default();
            match prof_sv.save_current(name, &ws_sv, &km_sv, &th_sv, &app_sv) {
                Ok(profile) => Reply::text(format!("saved profile '{}'", profile.name)),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    Ok(())
}
