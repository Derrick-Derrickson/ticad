//! Versioned view configuration files (`view.config_save` / `view.config_load`).
//!
//! Stores the full set of layer colours, visibilities, opacities, object-class display modes,
//! emphasis mode, zone display mode, and net/net-class colours in a single TOML file that can be
//! loaded into any board by mapping layers by name and role and reporting any partial matches.

use crate::appearance::{
    Appearance, Color, EmphasisMode, FillMode, ObjectClass, ZoneDisplayMode,
};
use crate::canvas_theme::{hex_color, CanvasTheme};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use ticad_model::board::{Board, LayerDef};
use ticad_model::LayerId;

/// Current on-disk format version for view configuration files.
pub const VIEW_CONFIG_VERSION: u32 = 1;

fn default_theme_name() -> String {
    "standard-dark".to_owned()
}

fn default_emphasis_dim_factor() -> f32 {
    0.25
}

mod hex_string_map {
    use super::*;
    use serde::ser::SerializeMap;

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<String, Color>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut ser = serializer.serialize_map(Some(map.len()))?;
        for (k, v) in map {
            ser.serialize_entry(k, &v.to_hex())?;
        }
        ser.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, Color>, D::Error> {
        let raw: BTreeMap<String, String> = BTreeMap::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for (k, v) in raw {
            let color = Color::from_hex(&v).map_err(serde::de::Error::custom)?;
            out.insert(k, color);
        }
        Ok(out)
    }
}

/// Functional role of a board layer used for cross-board mapping when layer names or indices differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRole {
    FrontCopper,
    BackCopper,
    InnerCopper,
    FrontSilkscreen,
    BackSilkscreen,
    FrontSoldermask,
    BackSoldermask,
    FrontPaste,
    BackPaste,
    FrontAdhesive,
    BackAdhesive,
    FrontCourtyard,
    BackCourtyard,
    FrontFab,
    BackFab,
    EdgeCuts,
    Margin,
    UserDrawings,
    UserComments,
    UserEco1,
    UserEco2,
    Rescue,
    User,
}

impl LayerRole {
    /// Derive the canonical role for `id`.
    pub fn from_layer_id(id: LayerId) -> Self {
        match id {
            LayerId::F_CU => Self::FrontCopper,
            LayerId::B_CU => Self::BackCopper,
            l if l.is_copper() => Self::InnerCopper,
            LayerId::F_SILKS => Self::FrontSilkscreen,
            LayerId::B_SILKS => Self::BackSilkscreen,
            LayerId::F_MASK => Self::FrontSoldermask,
            LayerId::B_MASK => Self::BackSoldermask,
            LayerId::F_PASTE => Self::FrontPaste,
            LayerId::B_PASTE => Self::BackPaste,
            LayerId::F_ADHES => Self::FrontAdhesive,
            LayerId::B_ADHES => Self::BackAdhesive,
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
            _ => Self::User,
        }
    }
}

/// Per-layer appearance settings saved in a [`ViewConfig`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerConfigEntry {
    /// Canonical layer name (`"F.Cu"`, `"In1.Cu"`, `"User.1"`, etc.).
    pub name: String,
    /// Optional board-defined user name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    /// Functional role used as a fallback when mapping across boards.
    pub role: LayerRole,
    /// Optional board layer kind (`"signal"`, `"power"`, `"mixed"`, `"user"`, etc.).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Optional board layer function (e.g. `"assembly drawing"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Resolved layer colour.
    #[serde(with = "hex_color")]
    pub color: Color,
    /// Whether the layer is visible.
    pub visible: bool,
    /// Layer opacity in `0.0..=1.0`.
    pub opacity: f32,
}

/// Per-object-class display settings saved in a [`ViewConfig`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClassConfigEntry {
    pub class: ObjectClass,
    pub visible: bool,
    pub opacity: f32,
    pub fill_mode: FillMode,
}

/// Versioned view configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewConfig {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default = "default_theme_name")]
    pub theme_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_layer: Option<String>,
    #[serde(default)]
    pub emphasis_mode: EmphasisMode,
    #[serde(default = "default_emphasis_dim_factor")]
    pub emphasis_dim_factor: f32,
    #[serde(default)]
    pub zone_display: ZoneDisplayMode,
    #[serde(default)]
    pub layers: Vec<LayerConfigEntry>,
    #[serde(default)]
    pub classes: Vec<ClassConfigEntry>,
    #[serde(default, with = "hex_string_map")]
    pub net_colors: BTreeMap<String, Color>,
    #[serde(default, with = "hex_string_map")]
    pub net_class_colors: BTreeMap<String, Color>,
}

/// Summary of applying a [`ViewConfig`] to an [`Appearance`] and target [`Board`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadReport {
    /// Number of config layer entries applied to target board layers.
    pub applied_layers: usize,
    /// Pairs `(config_layer, target_layer)` matched by role rather than name.
    pub mapped_by_role: Vec<(String, String)>,
    /// Layers present in the config file that do not exist on the target board.
    pub missing_in_board: Vec<String>,
    /// Layers present on the target board that were not in the config file.
    pub unconfigured_in_board: Vec<String>,
}

impl LoadReport {
    /// Format a concise message suitable for the message bar and command reply.
    pub fn format_message(&self, file: &str) -> String {
        let mut msg = format!(
            "loaded view config from {file} ({} layers)",
            self.applied_layers
        );
        if !self.mapped_by_role.is_empty() {
            let pairs: Vec<String> = self
                .mapped_by_role
                .iter()
                .map(|(src, dst)| format!("{src}->{dst}"))
                .collect();
            msg.push_str(&format!("; mapped by role: {}", pairs.join(", ")));
        }
        if !self.missing_in_board.is_empty() {
            msg.push_str(&format!(
                "; not in board: {}",
                self.missing_in_board.join(", ")
            ));
        }
        if !self.unconfigured_in_board.is_empty() {
            msg.push_str(&format!(
                "; not in config (kept defaults): {}",
                self.unconfigured_in_board.join(", ")
            ));
        }
        msg
    }
}

struct TargetLayer {
    id: LayerId,
    canonical: String,
    user_name: Option<String>,
    role: LayerRole,
    kind: Option<String>,
    function: Option<String>,
}

impl TargetLayer {
    fn from_def(def: &LayerDef) -> Self {
        Self {
            id: def.id,
            canonical: def.id.name(),
            user_name: def.user_name.clone().filter(|s| !s.is_empty()),
            role: LayerRole::from_layer_id(def.id),
            kind: Some(def.kind.clone()),
            function: def.function.clone().filter(|s| !s.is_empty()),
        }
    }

    fn from_id(id: LayerId) -> Self {
        Self {
            id,
            canonical: id.name(),
            user_name: None,
            role: LayerRole::from_layer_id(id),
            kind: None,
            function: None,
        }
    }

    fn display_name(&self) -> &str {
        self.user_name.as_deref().unwrap_or(&self.canonical)
    }
}

fn collect_target_layers(appearance: &Appearance, board: Option<&Board>) -> Vec<TargetLayer> {
    if let Some(b) = board
        && !b.layers.is_empty()
    {
        let by_id: BTreeMap<LayerId, &LayerDef> = b.layers.iter().map(|d| (d.id, d)).collect();
        let mut seen = BTreeSet::new();
        let mut out = Vec::with_capacity(b.layers.len());
        for id in appearance.layer_order() {
            if let Some(def) = by_id.get(&id)
                && seen.insert(id)
            {
                out.push(TargetLayer::from_def(def));
            }
        }
        for def in &b.layers {
            if seen.insert(def.id) {
                out.push(TargetLayer::from_def(def));
            }
        }
        return out;
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in appearance
        .layer_order()
        .into_iter()
        .chain(appearance.visible_layers())
        .chain(appearance.layer_colors().map(|(id, _)| id))
    {
        if seen.insert(id) {
            out.push(TargetLayer::from_id(id));
        }
    }
    out
}

impl ViewConfig {
    /// Capture the current `appearance` (and optional `board` layer metadata) as a [`ViewConfig`],
    /// resolving built-in theme colours and falling back to `standard-dark` for unknown themes.
    pub fn from_appearance(
        appearance: &Appearance,
        board: Option<&Board>,
        name: Option<String>,
    ) -> Self {
        let theme = CanvasTheme::builtin(appearance.theme_name())
            .unwrap_or_else(CanvasTheme::standard_dark);
        Self::from_appearance_with_theme(appearance, &theme, board, name)
    }

    /// Capture the current `appearance` (and optional `board` layer metadata) as a [`ViewConfig`]
    /// using the resolved `theme` for default layer colours.
    pub fn from_appearance_with_theme(
        appearance: &Appearance,
        theme: &CanvasTheme,
        board: Option<&Board>,
        name: Option<String>,
    ) -> Self {

        let targets = collect_target_layers(appearance, board);
        let layers = targets
            .into_iter()
            .map(|t| LayerConfigEntry {
                name: t.canonical,
                user_name: t.user_name,
                role: t.role,
                kind: t.kind,
                function: t.function,
                color: appearance
                    .layer_color_override(t.id)
                    .unwrap_or_else(|| theme.layer_color(t.id)),
                visible: appearance.is_layer_visible(t.id),
                opacity: appearance.layer_opacity(t.id),
            })
            .collect();

        let classes = ObjectClass::ALL
            .iter()
            .copied()
            .map(|class| ClassConfigEntry {
                class,
                visible: appearance.is_class_visible(class),
                opacity: appearance.class_opacity(class),
                fill_mode: appearance.class_fill_mode(class),
            })
            .collect();

        Self {
            version: VIEW_CONFIG_VERSION,
            name,
            theme_name: appearance.theme_name().to_owned(),
            active_layer: Some(appearance.active_layer().name()),
            emphasis_mode: appearance.emphasis_mode(),
            emphasis_dim_factor: appearance.emphasis_dim_factor(),
            zone_display: appearance.zone_display(),
            layers,
            classes,
            net_colors: appearance.net_colors().clone(),
            net_class_colors: appearance.net_class_colors().clone(),
        }
    }

    /// Validate and serialise to deterministic TOML.
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Deserialise from TOML and validate the format version.
    pub fn from_toml_str(s: &str) -> Result<Self, String> {
        let cfg: Self = toml::from_str(s).map_err(|e| format!("invalid view config: {e}"))?;
        if cfg.version != VIEW_CONFIG_VERSION {
            return Err(format!(
                "unsupported view config version {} (expected {VIEW_CONFIG_VERSION})",
                cfg.version
            ));
        }
        Ok(cfg)
    }

    /// Write the view configuration to `path`.
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let content = self
            .to_toml_string()
            .map_err(|e| format!("failed to serialise view config: {e}"))?;
        std::fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Read and validate a view configuration from `path`.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let content =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_toml_str(&content)
    }

    /// Apply this configuration to `appearance`, mapping layers to `board` by name and role.
    pub fn apply_to_appearance(
        &self,
        appearance: &mut Appearance,
        board: Option<&Board>,
    ) -> Result<LoadReport, String> {
        if self.version != VIEW_CONFIG_VERSION {
            return Err(format!(
                "unsupported view config version {} (expected {VIEW_CONFIG_VERSION})",
                self.version
            ));
        }

        let targets = collect_target_layers(appearance, board);
        let mut claimed = vec![false; targets.len()];
        let mut entry_to_target: Vec<Option<usize>> = vec![None; self.layers.len()];
        let mut report = LoadReport::default();

        // Pass 1: exact canonical layer name match.
        for (ei, entry) in self.layers.iter().enumerate() {
            if let Some(ti) = targets
                .iter()
                .enumerate()
                .position(|(i, t)| !claimed[i] && t.canonical == entry.name)
            {
                claimed[ti] = true;
                entry_to_target[ei] = Some(ti);
            }
        }

        // Pass 2: user-defined layer name match.
        for (ei, entry) in self.layers.iter().enumerate() {
            if entry_to_target[ei].is_some() {
                continue;
            }
            if let Some(un) = entry.user_name.as_deref()
                && let Some(ti) = targets.iter().enumerate().position(|(i, t)| {
                    !claimed[i] && (t.user_name.as_deref() == Some(un) || t.canonical == un)
                })
            {
                claimed[ti] = true;
                entry_to_target[ei] = Some(ti);
            }
        }

        // Pass 3: fallback by role (and optional function/kind).
        for (ei, entry) in self.layers.iter().enumerate() {
            if entry_to_target[ei].is_some() {
                continue;
            }
            let matched = entry
                .function
                .as_deref()
                .and_then(|func| {
                    targets.iter().enumerate().position(|(i, t)| {
                        !claimed[i] && t.role == entry.role && t.function.as_deref() == Some(func)
                    })
                })
                .or_else(|| {
                    entry.kind.as_deref().and_then(|kind| {
                        targets.iter().enumerate().position(|(i, t)| {
                            !claimed[i] && t.role == entry.role && t.kind.as_deref() == Some(kind)
                        })
                    })
                })
                .or_else(|| {
                    targets
                        .iter()
                        .enumerate()
                        .position(|(i, t)| !claimed[i] && t.role == entry.role)
                });

            if let Some(ti) = matched {
                claimed[ti] = true;
                entry_to_target[ei] = Some(ti);
                let src_label = entry.user_name.as_deref().unwrap_or(&entry.name).to_owned();
                let dst_label = targets[ti].display_name().to_owned();
                report.mapped_by_role.push((src_label, dst_label));
            } else {
                let label = entry.user_name.as_deref().unwrap_or(&entry.name).to_owned();
                report.missing_in_board.push(label);
            }
        }

        for (ti, t) in targets.iter().enumerate() {
            if !claimed[ti] {
                report.unconfigured_in_board.push(t.display_name().to_owned());
            }
        }

        if !self.theme_name.trim().is_empty() {
            appearance.set_theme_name(&self.theme_name);
        }
        appearance.set_emphasis_mode(self.emphasis_mode);
        appearance.set_emphasis_dim_factor(self.emphasis_dim_factor);
        appearance.set_zone_display(self.zone_display);

        let mut new_order = Vec::with_capacity(targets.len());
        let mut active_mapped = None;

        for (ei, entry) in self.layers.iter().enumerate() {
            let Some(ti) = entry_to_target[ei] else {
                continue;
            };
            let target_id = targets[ti].id;
            appearance.set_layer_color(target_id, entry.color);
            appearance.set_layer_visible(target_id, entry.visible);
            appearance.set_layer_opacity(target_id, entry.opacity);
            new_order.push(target_id);
            report.applied_layers += 1;
            if self.active_layer.as_deref() == Some(entry.name.as_str()) {
                active_mapped = Some(target_id);
            }
        }

        for (ti, t) in targets.iter().enumerate() {
            if !claimed[ti] {
                new_order.push(t.id);
            }
        }
        if !new_order.is_empty() {
            appearance.set_layer_order(new_order);
        }

        if let Some(active) = active_mapped {
            appearance.set_active_layer(active);
        } else if let Some(name) = self.active_layer.as_deref()
            && let Some(id) = LayerId::from_name(name)
            && targets.iter().any(|t| t.id == id)
        {
            appearance.set_active_layer(id);
        }

        for cls in &self.classes {
            appearance.set_class_visible(cls.class, cls.visible);
            appearance.set_class_opacity(cls.class, cls.opacity);
            appearance.set_class_fill_mode(cls.class, cls.fill_mode);
        }

        let existing_nets: Vec<String> = appearance.net_colors().keys().cloned().collect();
        for net in existing_nets {
            appearance.remove_net_color(&net);
        }
        for (net, color) in &self.net_colors {
            appearance.set_net_color(net, *color);
        }

        let existing_classes: Vec<String> = appearance.net_class_colors().keys().cloned().collect();
        for cls in existing_classes {
            appearance.remove_net_class_color(&cls);
        }
        for (cls, color) in &self.net_class_colors {
            appearance.set_net_class_color(cls, *color);
        }

        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_role_maps_standard_layers() {
        assert_eq!(LayerRole::from_layer_id(LayerId::F_CU), LayerRole::FrontCopper);
        assert_eq!(LayerRole::from_layer_id(LayerId::B_CU), LayerRole::BackCopper);
        assert_eq!(
            LayerRole::from_layer_id(LayerId::inner(1)),
            LayerRole::InnerCopper
        );
        assert_eq!(
            LayerRole::from_layer_id(LayerId::EDGE_CUTS),
            LayerRole::EdgeCuts
        );
        assert_eq!(LayerRole::from_layer_id(LayerId::user(2)), LayerRole::User);
    }

    #[test]
    fn toml_round_trip_preserves_version_and_entries() {
        let mut app = Appearance::default();
        app.set_layer_color(LayerId::F_CU, Color::rgb(100, 150, 200));
        app.set_net_color("GND", Color::rgb(0, 255, 128));

        let cfg = ViewConfig::from_appearance(&app, None, Some("test".into()));
        assert_eq!(cfg.version, VIEW_CONFIG_VERSION);

        let toml = cfg.to_toml_string().expect("serialise");
        let parsed = ViewConfig::from_toml_str(&toml).expect("deserialise");
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn rejects_version_zero() {
        let bad = "version = 0\ntheme_name = \"standard-dark\"\n";
        let err = ViewConfig::from_toml_str(bad).unwrap_err();
        assert!(err.contains("version"));
    }
}
