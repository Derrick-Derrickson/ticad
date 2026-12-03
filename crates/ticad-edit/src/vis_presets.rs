//! Layer and object visibility presets (REQ_UI_083, REQ_UI_084, REQ_UI_085, ARCH_REND_003).
//!
//! Presets name layers by [`LayerRole`] rather than fixed board layer indices so they apply
//! cleanly across boards with different copper layer counts. Built-in presets (`all`, `front`,
//! `back`, `copper`, `inner`) and user-defined presets are managed through [`VisPresetsHandle`]
//! and exposed via the `view.preset*` commands.

use crate::appearance::{Appearance, ObjectClass};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::LayerId;

const PRESET_FORMAT_VERSION: u32 = 1;

fn default_version() -> u32 {
    PRESET_FORMAT_VERSION
}

/// Role-based layer selector so a visibility preset applies to boards with any layer count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    /// Every layer on the board.
    All,
    /// All front-side layers (`F.Cu`, `F.Mask`, `F.SilkS`, `F.Paste`, `F.Adhes`, `F.CrtYd`, `F.Fab`).
    Front,
    /// All back-side layers (`B.Cu`, `B.Mask`, `B.SilkS`, `B.Paste`, `B.Adhes`, `B.CrtYd`, `B.Fab`).
    Back,
    /// All copper layers (`F.Cu`, `In*.Cu`, `B.Cu`).
    AllCopper,
    /// All inner copper layers (`In1.Cu`..`In30.Cu`), independent of board layer count.
    InnerCopper,
    /// Front copper (`F.Cu`).
    FrontCopper,
    /// Back copper (`B.Cu`).
    BackCopper,
    /// Specific inner copper layer (`In<n>.Cu`) when only a subset of inner layers is selected.
    InnerCopperLayer(u8),
    /// Front silkscreen (`F.SilkS`).
    FrontSilk,
    /// Back silkscreen (`B.SilkS`).
    BackSilk,
    /// Front solder mask (`F.Mask`).
    FrontMask,
    /// Back solder mask (`B.Mask`).
    BackMask,
    /// Front solder paste (`F.Paste`).
    FrontPaste,
    /// Back solder paste (`B.Paste`).
    BackPaste,
    /// Front adhesive (`F.Adhes`).
    FrontAdhes,
    /// Back adhesive (`B.Adhes`).
    BackAdhes,
    /// Front courtyard (`F.CrtYd`).
    FrontCourtyard,
    /// Back courtyard (`B.CrtYd`).
    BackCourtyard,
    /// Front fabrication (`F.Fab`).
    FrontFab,
    /// Back fabrication (`B.Fab`).
    BackFab,
    /// Board outline (`Edge.Cuts`).
    EdgeCuts,
    /// Margin (`Margin`).
    Margin,
    /// User drawings (`Dwgs.User`).
    UserDrawings,
    /// User comments (`Cmts.User`).
    UserComments,
    /// User Eco1 (`Eco1.User`).
    UserEco1,
    /// User Eco2 (`Eco2.User`).
    UserEco2,
    /// Rescue (`Rescue`).
    Rescue,
    /// Generic user layer (`User.<n>`).
    UserLayer(u8),
}

impl LayerRole {
    /// Whether `layer` is matched by this role.
    pub fn matches(self, layer: LayerId) -> bool {
        match self {
            Self::All => true,
            Self::Front => layer.is_front(),
            Self::Back => layer.is_back(),
            Self::AllCopper => layer.is_copper(),
            Self::InnerCopper => layer.is_copper() && layer != LayerId::F_CU && layer != LayerId::B_CU,
            Self::FrontCopper => layer == LayerId::F_CU,
            Self::BackCopper => layer == LayerId::B_CU,
            Self::InnerCopperLayer(n) => layer == LayerId::inner(n),
            Self::FrontSilk => layer == LayerId::F_SILKS,
            Self::BackSilk => layer == LayerId::B_SILKS,
            Self::FrontMask => layer == LayerId::F_MASK,
            Self::BackMask => layer == LayerId::B_MASK,
            Self::FrontPaste => layer == LayerId::F_PASTE,
            Self::BackPaste => layer == LayerId::B_PASTE,
            Self::FrontAdhes => layer == LayerId::F_ADHES,
            Self::BackAdhes => layer == LayerId::B_ADHES,
            Self::FrontCourtyard => layer == LayerId::F_CRTYD,
            Self::BackCourtyard => layer == LayerId::B_CRTYD,
            Self::FrontFab => layer == LayerId::F_FAB,
            Self::BackFab => layer == LayerId::B_FAB,
            Self::EdgeCuts => layer == LayerId::EDGE_CUTS,
            Self::Margin => layer == LayerId::MARGIN,
            Self::UserDrawings => layer == LayerId::DWGS_USER,
            Self::UserComments => layer == LayerId::CMTS_USER,
            Self::UserEco1 => layer == LayerId::ECO1_USER,
            Self::UserEco2 => layer == LayerId::ECO2_USER,
            Self::Rescue => layer == LayerId::RESCUE,
            Self::UserLayer(n) => layer == LayerId::user(n),
        }
    }

    /// Map a concrete [`LayerId`] to its corresponding [`LayerRole`].
    pub fn from_layer(layer: LayerId) -> Self {
        match layer {
            LayerId::F_CU => Self::FrontCopper,
            LayerId::B_CU => Self::BackCopper,
            LayerId::F_SILKS => Self::FrontSilk,
            LayerId::B_SILKS => Self::BackSilk,
            LayerId::F_MASK => Self::FrontMask,
            LayerId::B_MASK => Self::BackMask,
            LayerId::F_PASTE => Self::FrontPaste,
            LayerId::B_PASTE => Self::BackPaste,
            LayerId::F_ADHES => Self::FrontAdhes,
            LayerId::B_ADHES => Self::BackAdhes,
            LayerId::F_CRTYD => Self::FrontCourtyard,
            LayerId::B_CRTYD => Self::BackCourtyard,
            LayerId::F_FAB => Self::FrontFab,
            LayerId::B_FAB => Self::BackFab,
            LayerId::EDGE_CUTS => Self::EdgeCuts,
            LayerId::MARGIN => Self::Margin,
            LayerId::DWGS_USER => Self::UserDrawings,
            LayerId::CMTS_USER => Self::UserComments,
            LayerId::ECO1_USER => Self::UserEco1,
            LayerId::ECO2_USER => Self::UserEco2,
            LayerId::RESCUE => Self::Rescue,
            l if l.is_copper() && l.0 >= 4 && l.0 <= 62 => Self::InnerCopperLayer(l.0 / 2 - 1),
            l => Self::UserLayer((l.0.saturating_sub(37)) / 2),
        }
    }
}

/// Named preset of layer and object-class visibility.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibilityPreset {
    #[serde(default = "default_version")]
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub layers: BTreeSet<LayerRole>,
    #[serde(default)]
    pub classes: BTreeSet<ObjectClass>,
}

impl VisibilityPreset {
    /// Capture the current layer and object visibility from `appearance` using `board_layers`
    /// (or `appearance.layer_order()` when no board is open) to detect whole-role matches.
    pub fn from_appearance(
        name: impl Into<String>,
        appearance: &Appearance,
        board_layers: &[LayerId],
    ) -> Self {
        let name = name.into();
        let mut roles = BTreeSet::new();

        let universe: Vec<LayerId> = if board_layers.is_empty() {
            appearance.layer_order()
        } else {
            board_layers.to_vec()
        };

        let inner_layers: Vec<LayerId> = universe
            .iter()
            .copied()
            .filter(|l| l.is_copper() && *l != LayerId::F_CU && *l != LayerId::B_CU)
            .collect();
        let all_inner_visible =
            !inner_layers.is_empty() && inner_layers.iter().all(|l| appearance.is_layer_visible(*l));
        if all_inner_visible {
            roles.insert(LayerRole::InnerCopper);
        }

        for layer in appearance.visible_layers() {
            let is_inner = layer.is_copper() && layer != LayerId::F_CU && layer != LayerId::B_CU;
            if is_inner && all_inner_visible {
                continue;
            }
            roles.insert(LayerRole::from_layer(layer));
        }

        let classes = appearance.visible_classes().collect();
        Self {
            version: PRESET_FORMAT_VERSION,
            title: name.clone(),
            name,
            builtin: false,
            layers: roles,
            classes,
        }
    }

    /// Whether `layer` should be visible under this preset.
    pub fn matches_layer(&self, layer: LayerId) -> bool {
        self.layers.iter().any(|r| r.matches(layer))
    }

    /// Apply this preset's layer and object visibility to `appearance`.
    pub fn apply_to(&self, appearance: &mut Appearance, board_layers: &[LayerId]) {
        let mut all_layers: BTreeSet<LayerId> = board_layers.iter().copied().collect();
        all_layers.extend(appearance.layer_order());
        all_layers.extend(appearance.visible_layers().collect::<Vec<_>>());

        for layer in all_layers {
            appearance.set_layer_visible(layer, self.matches_layer(layer));
        }
        for &cls in ObjectClass::ALL {
            appearance.set_class_visible(cls, self.classes.contains(&cls));
        }
    }

    /// Serialise this preset to deterministic TOML (`.layerset` file format).
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Deserialise a preset from TOML (`.layerset` file format).
    pub fn from_toml_str(s: &str) -> Result<Self, String> {
        let preset: Self = toml::from_str(s).map_err(|e| format!("invalid preset file: {e}"))?;
        if preset.version == 0 || preset.version > PRESET_FORMAT_VERSION {
            return Err(format!(
                "unsupported preset version {} (expected 1..={PRESET_FORMAT_VERSION})",
                preset.version
            ));
        }
        if preset.name.trim().is_empty() {
            return Err("preset file has empty name".into());
        }
        Ok(preset)
    }

    /// Export this preset to `path`.
    pub fn export_file(&self, path: &Path) -> Result<(), String> {
        let text = self
            .to_toml_string()
            .map_err(|e| format!("failed to serialise preset '{}': {e}", self.name))?;
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Import a preset from `path`, optionally overriding its name.
    pub fn import_file(path: &Path, override_name: Option<&str>) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut preset = Self::from_toml_str(&text)?;
        preset.builtin = false;
        if let Some(name) = override_name {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("preset name cannot be empty".into());
            }
            preset.name = trimmed.to_owned();
            preset.title = trimmed.to_owned();
        }
        Ok(preset)
    }
}

/// Canonical names of the five built-in presets.
pub const BUILTIN_PRESET_NAMES: &[&str] = &["all", "front", "back", "copper", "inner"];

/// Resolve a user-supplied name or alias to a canonical built-in preset name, if any.
pub fn canonical_builtin_name(raw: &str) -> Option<&'static str> {
    let norm = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match norm.as_str() {
        "all" | "all_layers" => Some("all"),
        "front" | "front_layers" => Some("front"),
        "back" | "back_layers" => Some("back"),
        "copper" | "copper_only" | "all_copper" | "all_copper_layers" => Some("copper"),
        "inner" | "inner_layers" | "inner_copper" | "inner_copper_layers" => Some("inner"),
        _ => None,
    }
}

/// Return the built-in [`VisibilityPreset`] for `name` (accepting aliases), if it exists.
pub fn builtin_preset(name: &str) -> Option<VisibilityPreset> {
    let canonical = canonical_builtin_name(name)?;
    let (title, layers, classes): (&str, Vec<LayerRole>, Vec<ObjectClass>) = match canonical {
        "all" => ("All Layers", vec![LayerRole::All], ObjectClass::ALL.to_vec()),
        "front" => (
            "Front Layers",
            vec![LayerRole::Front],
            ObjectClass::ALL
                .iter()
                .copied()
                .filter(|c| !matches!(c, ObjectClass::PadBack | ObjectClass::FootprintBack))
                .collect(),
        ),
        "back" => (
            "Back Layers",
            vec![LayerRole::Back],
            ObjectClass::ALL
                .iter()
                .copied()
                .filter(|c| !matches!(c, ObjectClass::PadFront | ObjectClass::FootprintFront))
                .collect(),
        ),
        "copper" => (
            "Copper Only",
            vec![LayerRole::AllCopper],
            vec![
                ObjectClass::Track,
                ObjectClass::Via,
                ObjectClass::PadFront,
                ObjectClass::PadBack,
                ObjectClass::PadThru,
                ObjectClass::Zone,
            ],
        ),
        "inner" => (
            "Inner Layers",
            vec![LayerRole::InnerCopper],
            vec![
                ObjectClass::Track,
                ObjectClass::Via,
                ObjectClass::PadThru,
                ObjectClass::Zone,
            ],
        ),
        _ => return None,
    };

    Some(VisibilityPreset {
        version: PRESET_FORMAT_VERSION,
        name: canonical.to_owned(),
        title: title.to_owned(),
        builtin: true,
        layers: layers.into_iter().collect(),
        classes: classes.into_iter().collect(),
    })
}

/// Store of user-defined layer visibility presets and MRU cycling state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VisPresets {
    user: BTreeMap<String, VisibilityPreset>,
    mru: Vec<String>,
    active: Option<String>,
}

impl VisPresets {
    /// Look up a preset by name (built-in aliases are resolved first, then user presets).
    pub fn get(&self, name: &str) -> Option<VisibilityPreset> {
        if let Some(p) = builtin_preset(name) {
            return Some(p);
        }
        self.user.get(name.trim()).cloned()
    }

    /// List all presets: built-in presets first, then user presets in alphabetical order.
    pub fn list(&self) -> Vec<VisibilityPreset> {
        let mut out: Vec<VisibilityPreset> = BUILTIN_PRESET_NAMES
            .iter()
            .filter_map(|n| builtin_preset(n))
            .collect();
        out.extend(self.user.values().cloned());
        out
    }

    /// Save (or update) a user-defined preset. Refuses empty or built-in preset names.
    pub fn save_user(&mut self, mut preset: VisibilityPreset) -> Result<(), String> {
        let name = preset.name.trim().to_owned();
        if name.is_empty() {
            return Err("preset name cannot be empty".into());
        }
        if canonical_builtin_name(&name).is_some() {
            return Err(format!("cannot overwrite built-in preset '{name}'"));
        }
        preset.name = name.clone();
        if preset.title.trim().is_empty() {
            preset.title = name.clone();
        }
        preset.builtin = false;
        self.user.insert(name.clone(), preset);
        self.record_mru(&name);
        Ok(())
    }

    /// Delete a user-defined preset by name.
    pub fn delete_user(&mut self, name: &str) -> Result<(), String> {
        let trimmed = name.trim();
        if canonical_builtin_name(trimmed).is_some() {
            return Err(format!("cannot delete built-in preset '{trimmed}'"));
        }
        if self.user.remove(trimmed).is_none() {
            return Err(format!("unknown user preset '{trimmed}'"));
        }
        self.mru.retain(|n| n != trimmed);
        if self.active.as_deref() == Some(trimmed) {
            self.active = None;
        }
        Ok(())
    }

    /// Most-recently-used list of user preset names.
    pub fn mru(&self) -> &[String] {
        &self.mru
    }

    /// Currently active preset name, if one was applied.
    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    fn record_mru(&mut self, name: &str) {
        self.mru.retain(|n| n != name);
        self.mru.insert(0, name.to_owned());
    }

    /// Record that `preset` was applied, updating `active` and (for user presets) `mru`.
    pub fn mark_applied(&mut self, preset: &VisibilityPreset) {
        self.active = Some(preset.name.clone());
        if !preset.builtin {
            self.record_mru(&preset.name);
        }
    }

    /// Return the next user preset name in MRU order.
    pub fn next_mru(&self) -> Option<String> {
        if self.mru.is_empty() {
            return None;
        }
        if self.active.as_deref() == Some(self.mru[0].as_str()) && self.mru.len() > 1 {
            Some(self.mru[1].clone())
        } else {
            Some(self.mru[0].clone())
        }
    }
}

/// Shared handle to [`VisPresets`], held by [`Registry`].
#[derive(Clone, Debug, Default)]
pub struct VisPresetsHandle(Arc<Mutex<VisPresets>>);

impl VisPresetsHandle {
    pub fn lock(&self) -> MutexGuard<'_, VisPresets> {
        self.0.lock().unwrap()
    }
}

/// Return the bindable command string for applying `name` (e.g. for `keys.bind`).
pub fn preset_command(name: &str) -> String {
    format!("view.preset {}", crate::tl::quote(name))
}

/// Invoke a command string returned by [`crate::keymap::Keymap::resolve`].
///
/// Handles both plain command IDs (e.g. `"view.preset_cycle"`) and bound preset commands
/// (`"view.preset <NAME>"`).
pub fn invoke_bound_command(reg: &Registry, eng: &mut Engine, bound_cmd: &str) -> Reply {
    let trimmed = bound_cmd.trim();
    if let Some(rest) = trimmed.strip_prefix("view.preset ") {
        let name = unquote_arg(rest.trim());
        return reg.invoke(eng, "view.preset", Params::new().text("name", &name));
    }
    if let Some(rest) = trimmed.strip_prefix("view.preset:") {
        let name = unquote_arg(rest.trim());
        return reg.invoke(eng, "view.preset", Params::new().text("name", &name));
    }
    reg.invoke(eng, trimmed, Params::new())
}

fn unquote_arg(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        s.to_owned()
    }
}

fn board_layer_ids(eng: &Engine) -> Vec<LayerId> {
    match eng.board() {
        Ok(b) => b.layers.iter().map(|l| l.id).collect(),
        Err(_) => Vec::new(),
    }
}

fn apply_named_preset(
    presets: &VisPresetsHandle,
    appearance: &crate::appearance::AppearanceHandle,
    eng: &Engine,
    name: &str,
) -> Result<VisibilityPreset, String> {
    let preset = presets
        .lock()
        .get(name)
        .ok_or_else(|| format!("unknown preset '{name}'"))?;
    let layers = board_layer_ids(eng);
    let mut app = appearance.get();
    preset.apply_to(&mut app, &layers);
    appearance.set(app);
    presets.lock().mark_applied(&preset);
    Ok(preset)
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["preset", "visibility", "layers"])
        .map(|k| k.to_lowercase())
        .collect();
    s.menu = Some("View/Presets".into());
    s.example = Some(example.into());
    s.read_only = true;
    s.params = params;
    s
}

/// Register `view.preset`, `view.preset_save`, `view.preset_list`, `view.preset_cycle`,
/// `view.preset_export`, and `view.preset_import`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let presets = r.vis_presets();
    let appearance = r.appearance();

    // view.preset NAME
    {
        let p_handle = presets.clone();
        let a_handle = appearance.clone();
        r.register(
            spec(
                "view.preset",
                "Apply visibility preset",
                "Apply a built-in or user-defined layer and object visibility preset by name.",
                vec![ParamSpec::required("name", ParamType::Text)
                    .doc("Preset name (built-in: all, front, back, copper, inner; or user-defined).")],
                "view.preset copper",
            ),
            Box::new(move |eng: &mut Engine, p| {
                let name = p.str("name").unwrap_or_default().trim();
                match apply_named_preset(&p_handle, &a_handle, eng, name) {
                    Ok(preset) => Reply::text(format!("preset {}", preset.name)),
                    Err(e) => Reply::error(format!("view.preset: {e}")),
                }
            }),
        )?;
    }

    // view.preset_save NAME
    {
        let p_handle = presets.clone();
        let a_handle = appearance.clone();
        r.register(
            spec(
                "view.preset_save",
                "Save visibility preset",
                "Save the current layer and object visibility as a named user preset.",
                vec![ParamSpec::required("name", ParamType::Text).doc("User preset name.")],
                "view.preset_save my_view",
            ),
            Box::new(move |eng: &mut Engine, p| {
                let name = p.str("name").unwrap_or_default().trim();
                let layers = board_layer_ids(eng);
                let app = a_handle.get();
                let preset = VisibilityPreset::from_appearance(name, &app, &layers);
                match p_handle.lock().save_user(preset) {
                    Ok(()) => Reply::text(format!("saved preset {name}")),
                    Err(e) => Reply::error(format!("view.preset_save: {e}")),
                }
            }),
        )?;
    }

    // view.preset_list
    {
        let p_handle = presets.clone();
        r.register(
            spec(
                "view.preset_list",
                "List visibility presets",
                "List all built-in and user-defined layer visibility presets.",
                vec![],
                "view.preset_list",
            ),
            Box::new(move |_: &mut Engine, _| {
                let list = p_handle.lock().list();
                let lines: Vec<String> = list
                    .into_iter()
                    .map(|p| {
                        let kind = if p.builtin { "builtin" } else { "user" };
                        format!("{} ({kind}): {}", p.name, p.title)
                    })
                    .collect();
                Reply::text(lines.join("\n"))
            }),
        )?;
    }

    // view.preset_cycle
    {
        let p_handle = presets.clone();
        let a_handle = appearance.clone();
        r.register(
            spec(
                "view.preset_cycle",
                "Cycle user visibility presets",
                "Cycle through user-defined layer visibility presets in most-recently-used order.",
                vec![],
                "view.preset_cycle",
            ),
            Box::new(move |eng: &mut Engine, _| {
                let next = p_handle.lock().next_mru();
                let Some(name) = next else {
                    return Reply::error("view.preset_cycle: no user presets saved");
                };
                match apply_named_preset(&p_handle, &a_handle, eng, &name) {
                    Ok(preset) => Reply::text(format!("preset {}", preset.name)),
                    Err(e) => Reply::error(format!("view.preset_cycle: {e}")),
                }
            }),
        )?;
    }

    // view.preset_export NAME FILE
    {
        let p_handle = presets.clone();
        r.register(
            spec(
                "view.preset_export",
                "Export visibility preset",
                "Export a named layer visibility preset to a file.",
                vec![
                    ParamSpec::required("name", ParamType::Text).doc("Preset name to export."),
                    ParamSpec::required("file", ParamType::Text).doc("Destination file path."),
                ],
                "view.preset_export copper preset.layerset",
            ),
            Box::new(move |_: &mut Engine, p| {
                let name = p.str("name").unwrap_or_default().trim();
                let file = p.str("file").unwrap_or_default().trim();
                let Some(preset) = p_handle.lock().get(name) else {
                    return Reply::error(format!("view.preset_export: unknown preset '{name}'"));
                };
                match preset.export_file(Path::new(file)) {
                    Ok(()) => Reply::text(format!("exported {} to {file}", preset.name)),
                    Err(e) => Reply::error(format!("view.preset_export: {e}")),
                }
            }),
        )?;
    }

    // view.preset_import FILE [NAME]
    {
        let p_handle = presets;
        r.register(
            spec(
                "view.preset_import",
                "Import visibility preset",
                "Import a layer visibility preset from a file.",
                vec![
                    ParamSpec::required("file", ParamType::Text).doc("Source preset file path."),
                    ParamSpec::optional_keep("name", ParamType::Text)
                        .doc("Optional name override for the imported preset."),
                ],
                "view.preset_import preset.layerset",
            ),
            Box::new(move |_: &mut Engine, p| {
                let file = p.str("file").unwrap_or_default().trim();
                let override_name = p.str("name").map(str::trim).filter(|s| !s.is_empty());
                let preset = match VisibilityPreset::import_file(Path::new(file), override_name) {
                    Ok(pr) => pr,
                    Err(e) => return Reply::error(format!("view.preset_import: {e}")),
                };
                let saved_name = preset.name.clone();
                match p_handle.lock().save_user(preset) {
                    Ok(()) => Reply::text(format!("imported preset {saved_name}")),
                    Err(e) => Reply::error(format!("view.preset_import: {e}")),
                }
            }),
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_matching_applies_across_layer_counts() {
        let mut app4 = Appearance::default();
        let layers4 = vec![
            LayerId::F_CU,
            LayerId::inner(1),
            LayerId::inner(2),
            LayerId::B_CU,
            LayerId::F_SILKS,
            LayerId::B_SILKS,
        ];
        for &l in &layers4 {
            app4.set_layer_visible(l, l.is_copper() && l != LayerId::B_CU);
        }
        let preset = VisibilityPreset::from_appearance("top_and_inner", &app4, &layers4);
        assert!(preset.layers.contains(&LayerRole::FrontCopper));
        assert!(preset.layers.contains(&LayerRole::InnerCopper));
        assert!(!preset.layers.contains(&LayerRole::BackCopper));

        // Apply to a 6-layer board: In1..In4 should all become visible.
        let layers6 = vec![
            LayerId::F_CU,
            LayerId::inner(1),
            LayerId::inner(2),
            LayerId::inner(3),
            LayerId::inner(4),
            LayerId::B_CU,
        ];
        let mut app6 = Appearance::default();
        preset.apply_to(&mut app6, &layers6);
        assert!(app6.is_layer_visible(LayerId::F_CU));
        assert!(app6.is_layer_visible(LayerId::inner(1)));
        assert!(app6.is_layer_visible(LayerId::inner(2)));
        assert!(app6.is_layer_visible(LayerId::inner(3)));
        assert!(app6.is_layer_visible(LayerId::inner(4)));
        assert!(!app6.is_layer_visible(LayerId::B_CU));
    }

    #[test]
    fn toml_round_trip_rejects_bad_version() {
        let p = builtin_preset("copper").unwrap();
        let text = p.to_toml_string().unwrap();
        let parsed = VisibilityPreset::from_toml_str(&text).unwrap();
        assert_eq!(p, parsed);

        let bad = text.replace("version = 1", "version = 99");
        assert!(VisibilityPreset::from_toml_str(&bad).is_err());
    }
}
