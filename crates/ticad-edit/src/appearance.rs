//! Per-view board appearance state (layers, object classes, opacity, fill/emphasis/zone modes,
//! colour theme and net colours). Plain serialisable data with a monotonic revision counter.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_model::LayerId;

/// Object classes that can be shown/hidden, dimmed, or switched between filled and outline modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectClass {
    Track,
    Via,
    PadFront,
    PadBack,
    PadThru,
    Zone,
    Graphic,
    Text,
    Reference,
    Value,
    FootprintFront,
    FootprintBack,
    Ratsnest,
    DrcMarker,
    Image,
    WireBond,
}

impl ObjectClass {
    /// All object classes in canonical order.
    pub const ALL: &'static [ObjectClass] = &[
        ObjectClass::Track,
        ObjectClass::Via,
        ObjectClass::PadFront,
        ObjectClass::PadBack,
        ObjectClass::PadThru,
        ObjectClass::Zone,
        ObjectClass::Graphic,
        ObjectClass::Text,
        ObjectClass::Reference,
        ObjectClass::Value,
        ObjectClass::FootprintFront,
        ObjectClass::FootprintBack,
        ObjectClass::Ratsnest,
        ObjectClass::DrcMarker,
        ObjectClass::Image,
        ObjectClass::WireBond,
    ];
}

/// Filled or outline rendering mode for an object class.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FillMode {
    #[default]
    Filled,
    Outline,
}

/// Active-layer emphasis mode (high-contrast mode).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum EmphasisMode {
    #[default]
    Normal,
    Dim,
    Hide,
}

/// Display mode for objects that do not match an active filter or query (REQ_UI_130).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FilterDisplayMode {
    /// Non-matching objects are masked (dimmed and not pickable/editable).
    Mask,
    /// Non-matching objects are dimmed (still pickable/editable).
    #[default]
    Dim,
    /// Matching objects are highlighted; non-matching objects remain normal and pickable.
    Highlight,
}

/// Zone fill display mode.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ZoneDisplayMode {
    #[default]
    Filled,
    Outline,
    Hidden,
}

/// Zone outline hatch style in [`ZoneDisplayMode::Outline`] mode.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ZoneHatchStyle {
    #[default]
    None,
    Edge,
    Full,
}

/// 8-bit sRGBA colour value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// Construct an opaque RGB colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Construct an RGBA colour.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Convert to normalised `[f32; 4]` in `0.0..=1.0`.
    pub fn to_f32_rgba(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` (case-insensitive).
    pub fn from_hex(s: &str) -> Result<Self, String> {
        let hex = s.strip_prefix('#').ok_or_else(|| format!("colour '{s}' must start with '#'"))?;
        if !hex.is_ascii() {
            return Err(format!("colour '{s}' must be ASCII hex"));
        }
        let byte = |i: usize| -> Result<u8, String> {
            u8::from_str_radix(&hex[i..i + 2], 16)
                .map_err(|_| format!("invalid hex byte in colour '{s}'"))
        };
        match hex.len() {
            6 => Ok(Self::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Ok(Self::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => Err(format!("colour '{s}' must be #RRGGBB or #RRGGBBAA")),
        }
    }

    /// Format as `#RRGGBB` when opaque, or `#RRGGBBAA` otherwise.
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    /// WCAG 2.x relative luminance in `0.0..=1.0`.
    pub fn relative_luminance(self) -> f32 {
        fn linear(c: u8) -> f32 {
            let v = c as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

/// Wrapper around `LayerId` that serialises as its canonical KiCad layer name (`"F.Cu"`, etc.)
/// and orders deterministically by `LayerId`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LayerKey(pub(crate) LayerId);

impl Serialize for LayerKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.name())
    }
}

impl<'de> Deserialize<'de> for LayerKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        LayerId::from_name(&s)
            .map(LayerKey)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown layer name: {s}")))
    }
}

const DEFAULT_LAYERS: &[LayerId] = &[
    LayerId::F_CU,
    LayerId::B_CU,
    LayerId::F_SILKS,
    LayerId::B_SILKS,
    LayerId::F_MASK,
    LayerId::B_MASK,
    LayerId::F_CRTYD,
    LayerId::B_CRTYD,
    LayerId::F_FAB,
    LayerId::B_FAB,
    LayerId::EDGE_CUTS,
];

fn default_emphasis_dim_factor() -> f32 {
    0.25
}

fn default_filter_display_intensity() -> f32 {
    0.75
}

fn default_theme_name() -> String {
    "standard-dark".to_owned()
}

/// Per-view board appearance state.
///
/// Every mutator returns `true` and increments [`Appearance::revision`] if and only if the
/// underlying state actually changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    revision: u64,
    active_layer: LayerKey,
    #[serde(default)]
    visible_layers: BTreeSet<LayerKey>,
    #[serde(default)]
    layer_order: Vec<LayerKey>,
    #[serde(default)]
    visible_classes: BTreeSet<ObjectClass>,
    #[serde(default)]
    layer_opacity: BTreeMap<LayerKey, f32>,
    #[serde(default)]
    class_opacity: BTreeMap<ObjectClass, f32>,
    #[serde(default)]
    class_fill_mode: BTreeMap<ObjectClass, FillMode>,
    #[serde(default)]
    emphasis_mode: EmphasisMode,
    #[serde(default = "default_emphasis_dim_factor")]
    emphasis_dim_factor: f32,
    #[serde(default)]
    zone_display: ZoneDisplayMode,
    #[serde(default)]
    zone_hatch: ZoneHatchStyle,
    #[serde(default = "default_theme_name")]
    theme_name: String,
    #[serde(default)]
    layer_colors: BTreeMap<LayerKey, Color>,
    #[serde(default)]
    net_colors: BTreeMap<String, Color>,
    #[serde(default)]
    net_class_colors: BTreeMap<String, Color>,
    #[serde(default)]
    filter_display_mode: FilterDisplayMode,
    #[serde(default = "default_filter_display_intensity")]
    filter_display_intensity: f32,
    #[serde(skip)]
    filter_matched_uuids: Option<Arc<BTreeSet<String>>>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            revision: 0,
            active_layer: LayerKey(LayerId::F_CU),
            visible_layers: DEFAULT_LAYERS.iter().copied().map(LayerKey).collect(),
            layer_order: DEFAULT_LAYERS.iter().copied().map(LayerKey).collect(),
            visible_classes: ObjectClass::ALL.iter().copied().collect(),
            layer_opacity: BTreeMap::new(),
            class_opacity: BTreeMap::new(),
            class_fill_mode: BTreeMap::new(),
            emphasis_mode: EmphasisMode::Normal,
            emphasis_dim_factor: default_emphasis_dim_factor(),
            zone_display: ZoneDisplayMode::Filled,
            zone_hatch: ZoneHatchStyle::None,
            theme_name: default_theme_name(),
            layer_colors: BTreeMap::new(),
            net_colors: BTreeMap::new(),
            net_class_colors: BTreeMap::new(),
            filter_display_mode: FilterDisplayMode::Dim,
            filter_display_intensity: default_filter_display_intensity(),
            filter_matched_uuids: None,
        }
    }
}

impl Appearance {
    /// Monotonic revision counter incremented only when state changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn bump_if(&mut self, changed: bool) -> bool {
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        changed
    }

    /// Active layer for drawing and routing.
    pub fn active_layer(&self) -> LayerId {
        self.active_layer.0
    }

    /// Set the active layer. Returns `true` if changed.
    pub fn set_active_layer(&mut self, layer: LayerId) -> bool {
        let next = LayerKey(layer);
        let changed = self.active_layer != next;
        if changed {
            self.active_layer = next;
        }
        self.bump_if(changed)
    }

    /// Whether `layer` is currently visible.
    pub fn is_layer_visible(&self, layer: LayerId) -> bool {
        self.visible_layers.contains(&LayerKey(layer))
    }

    /// Whether `layer` is effectively visible after applying active-layer emphasis mode.
    pub fn effective_layer_visible(&self, layer: LayerId) -> bool {
        self.is_layer_visible(layer)
            && !(self.emphasis_mode == EmphasisMode::Hide && layer != self.active_layer())
    }

    /// Set visibility of `layer`. Returns `true` if changed.
    pub fn set_layer_visible(&mut self, layer: LayerId, visible: bool) -> bool {
        let key = LayerKey(layer);
        let changed = if visible {
            self.visible_layers.insert(key)
        } else {
            self.visible_layers.remove(&key)
        };
        self.bump_if(changed)
    }

    /// Iterate over visible layers in deterministic order.
    pub fn visible_layers(&self) -> impl Iterator<Item = LayerId> + '_ {
        self.visible_layers.iter().map(|k| k.0)
    }

    /// Current explicit layer draw/display order.
    pub fn layer_order(&self) -> Vec<LayerId> {
        self.layer_order.iter().map(|k| k.0).collect()
    }

    /// Set the explicit layer draw/display order. Returns `true` if changed.
    pub fn set_layer_order(&mut self, order: Vec<LayerId>) -> bool {
        let next: Vec<LayerKey> = order.into_iter().map(LayerKey).collect();
        let changed = self.layer_order != next;
        if changed {
            self.layer_order = next;
        }
        self.bump_if(changed)
    }

    /// Whether `class` is currently visible.
    pub fn is_class_visible(&self, class: ObjectClass) -> bool {
        self.visible_classes.contains(&class)
    }

    /// Set visibility of `class`. Returns `true` if changed.
    pub fn set_class_visible(&mut self, class: ObjectClass, visible: bool) -> bool {
        let changed = if visible {
            self.visible_classes.insert(class)
        } else {
            self.visible_classes.remove(&class)
        };
        self.bump_if(changed)
    }

    /// Iterate over visible object classes in deterministic order.
    pub fn visible_classes(&self) -> impl Iterator<Item = ObjectClass> + '_ {
        self.visible_classes.iter().copied()
    }

    /// Opacity of `layer` in `0.0..=1.0` (defaults to `1.0`).
    pub fn layer_opacity(&self, layer: LayerId) -> f32 {
        self.layer_opacity
            .get(&LayerKey(layer))
            .copied()
            .unwrap_or(1.0)
    }

    /// Set opacity of `layer` (clamped to `0.0..=1.0`; `NaN` is ignored). Returns `true` if changed.
    pub fn set_layer_opacity(&mut self, layer: LayerId, opacity: f32) -> bool {
        let changed = set_opacity_in_map(&mut self.layer_opacity, LayerKey(layer), opacity);
        self.bump_if(changed)
    }

    /// Opacity of `class` in `0.0..=1.0` (defaults to `1.0`).
    pub fn class_opacity(&self, class: ObjectClass) -> f32 {
        self.class_opacity.get(&class).copied().unwrap_or(1.0)
    }

    /// Set opacity of `class` (clamped to `0.0..=1.0`; `NaN` is ignored). Returns `true` if changed.
    pub fn set_class_opacity(&mut self, class: ObjectClass, opacity: f32) -> bool {
        let changed = set_opacity_in_map(&mut self.class_opacity, class, opacity);
        self.bump_if(changed)
    }

    /// Fill mode of `class` (defaults to [`FillMode::Filled`]).
    pub fn class_fill_mode(&self, class: ObjectClass) -> FillMode {
        self.class_fill_mode
            .get(&class)
            .copied()
            .unwrap_or(FillMode::Filled)
    }

    /// Set fill mode of `class`. Returns `true` if changed.
    pub fn set_class_fill_mode(&mut self, class: ObjectClass, mode: FillMode) -> bool {
        let changed = match mode {
            FillMode::Filled => self.class_fill_mode.remove(&class).is_some(),
            FillMode::Outline => {
                let prev = self.class_fill_mode.get(&class).copied();
                if prev == Some(FillMode::Outline) {
                    false
                } else {
                    self.class_fill_mode.insert(class, FillMode::Outline);
                    true
                }
            }
        };
        self.bump_if(changed)
    }

    /// Active-layer emphasis mode.
    pub fn emphasis_mode(&self) -> EmphasisMode {
        self.emphasis_mode
    }

    /// Set active-layer emphasis mode. Returns `true` if changed.
    pub fn set_emphasis_mode(&mut self, mode: EmphasisMode) -> bool {
        let changed = self.emphasis_mode != mode;
        if changed {
            self.emphasis_mode = mode;
        }
        self.bump_if(changed)
    }

    /// Dimming factor applied to inactive layers in [`EmphasisMode::Dim`] (`0.0..=1.0`).
    pub fn emphasis_dim_factor(&self) -> f32 {
        self.emphasis_dim_factor
    }

    /// Set dimming factor (clamped to `0.0..=1.0`; `NaN` is ignored). Returns `true` if changed.
    pub fn set_emphasis_dim_factor(&mut self, factor: f32) -> bool {
        if factor.is_nan() {
            return false;
        }
        let clamped = factor.clamp(0.0, 1.0);
        let changed = self.emphasis_dim_factor.to_bits() != clamped.to_bits();
        if changed {
            self.emphasis_dim_factor = clamped;
        }
        self.bump_if(changed)
    }

    /// Filter result display mode (`mask`, `dim`, or `highlight`).
    pub fn filter_display_mode(&self) -> FilterDisplayMode {
        self.filter_display_mode
    }

    /// Set filter result display mode. Returns `true` if changed.
    pub fn set_filter_display_mode(&mut self, mode: FilterDisplayMode) -> bool {
        let changed = self.filter_display_mode != mode;
        if changed {
            self.filter_display_mode = mode;
        }
        self.bump_if(changed)
    }

    /// Intensity of the mask or dim applied to non-matching objects (`0.0..=1.0`).
    pub fn filter_display_intensity(&self) -> f32 {
        self.filter_display_intensity
    }

    /// Set filter display intensity (clamped to `0.0..=1.0`; `NaN` is ignored). Returns `true` if changed.
    pub fn set_filter_display_intensity(&mut self, intensity: f32) -> bool {
        if intensity.is_nan() {
            return false;
        }
        let clamped = intensity.clamp(0.0, 1.0);
        let changed = self.filter_display_intensity.to_bits() != clamped.to_bits();
        if changed {
            self.filter_display_intensity = clamped;
        }
        self.bump_if(changed)
    }

    /// Set or clear the active filter's matched item UUIDs. Returns `true` if changed.
    pub fn set_filter_matched_uuids(&mut self, uuids: Option<BTreeSet<String>>) -> bool {
        let next = uuids.map(Arc::new);
        let changed = self.filter_matched_uuids != next;
        if changed {
            self.filter_matched_uuids = next;
        }
        self.bump_if(changed)
    }

    /// Clear any active filter display (`filter.clear`). Returns `true` if an active filter was present.
    pub fn clear_filter_display(&mut self) -> bool {
        self.set_filter_matched_uuids(None)
    }

    /// Whether a filter result is currently active.
    pub fn has_active_filter(&self) -> bool {
        self.filter_matched_uuids.is_some()
    }

    /// Whether `uuid` is masked (non-matching under [`FilterDisplayMode::Mask`]) and therefore not pickable.
    pub fn is_item_masked(&self, uuid: &str) -> bool {
        self.filter_display_mode == FilterDisplayMode::Mask
            && self
                .filter_matched_uuids
                .as_ref()
                .is_some_and(|set| !set.contains(uuid))
    }

    /// Whether `uuid` is dimmed (non-matching under [`FilterDisplayMode::Dim`] or [`FilterDisplayMode::Mask`]).
    pub fn is_item_dimmed(&self, uuid: &str) -> bool {
        matches!(
            self.filter_display_mode,
            FilterDisplayMode::Dim | FilterDisplayMode::Mask
        ) && self
            .filter_matched_uuids
            .as_ref()
            .is_some_and(|set| !set.contains(uuid))
    }

    /// Whether `uuid` is highlighted (matching under [`FilterDisplayMode::Highlight`]).
    pub fn is_item_highlighted(&self, uuid: &str) -> bool {
        self.filter_display_mode == FilterDisplayMode::Highlight
            && self
                .filter_matched_uuids
                .as_ref()
                .is_some_and(|set| set.contains(uuid))
    }

    /// Opacity multiplier (`0.0..=1.0`) for objects that do not match the active filter.
    pub fn filter_non_matching_opacity_factor(&self) -> f32 {
        if self.filter_matched_uuids.is_none() {
            return 1.0;
        }
        match self.filter_display_mode {
            FilterDisplayMode::Mask | FilterDisplayMode::Dim => {
                (1.0 - self.filter_display_intensity).clamp(0.0, 1.0)
            }
            FilterDisplayMode::Highlight => 1.0,
        }
    }

    /// Zone display mode.
    pub fn zone_display(&self) -> ZoneDisplayMode {
        self.zone_display
    }

    /// Set zone display mode. Returns `true` if changed.
    pub fn set_zone_display(&mut self, mode: ZoneDisplayMode) -> bool {
        let changed = self.zone_display != mode;
        if changed {
            self.zone_display = mode;
        }
        self.bump_if(changed)
    }

    /// Zone outline hatch style.
    pub fn zone_hatch(&self) -> ZoneHatchStyle {
        self.zone_hatch
    }

    /// Set zone outline hatch style. Returns `true` if changed.
    pub fn set_zone_hatch(&mut self, hatch: ZoneHatchStyle) -> bool {
        let changed = self.zone_hatch != hatch;
        if changed {
            self.zone_hatch = hatch;
        }
        self.bump_if(changed)
    }

    /// Name of the selected canvas colour theme.
    pub fn theme_name(&self) -> &str {
        &self.theme_name
    }

    /// Set the canvas colour theme name. Returns `true` if changed.
    pub fn set_theme_name(&mut self, name: impl AsRef<str>) -> bool {
        let name = name.as_ref();
        let changed = self.theme_name != name;
        if changed {
            self.theme_name = name.to_owned();
        }
        self.bump_if(changed)
    }

    /// Override colour for `layer`, if set.
    pub fn layer_color_override(&self, layer: LayerId) -> Option<Color> {
        self.layer_colors.get(&LayerKey(layer)).copied()
    }

    /// Set override colour for `layer`. Returns `true` if changed.
    pub fn set_layer_color(&mut self, layer: LayerId, color: Color) -> bool {
        let key = LayerKey(layer);
        let changed = self.layer_colors.get(&key).copied() != Some(color);
        if changed {
            self.layer_colors.insert(key, color);
        }
        self.bump_if(changed)
    }

    /// Remove override colour for `layer`. Returns `true` if an entry was removed.
    pub fn remove_layer_color(&mut self, layer: LayerId) -> bool {
        let changed = self.layer_colors.remove(&LayerKey(layer)).is_some();
        self.bump_if(changed)
    }

    /// Iterate over all layer colour overrides in deterministic order.
    pub fn layer_colors(&self) -> impl Iterator<Item = (LayerId, Color)> + '_ {
        self.layer_colors.iter().map(|(k, &v)| (k.0, v))
    }

    /// Override colour for a named net, if set.
    pub fn net_color(&self, net_name: &str) -> Option<Color> {
        self.net_colors.get(net_name).copied()
    }

    /// Set override colour for a named net. Returns `true` if changed.
    pub fn set_net_color(&mut self, net_name: impl Into<String>, color: Color) -> bool {
        let key = net_name.into();
        let changed = self.net_colors.get(&key).copied() != Some(color);
        if changed {
            self.net_colors.insert(key, color);
        }
        self.bump_if(changed)
    }

    /// Remove override colour for a named net. Returns `true` if an entry was removed.
    pub fn remove_net_color(&mut self, net_name: &str) -> bool {
        let changed = self.net_colors.remove(net_name).is_some();
        self.bump_if(changed)
    }

    /// Read-only view of the net colour table in deterministic order.
    pub fn net_colors(&self) -> &BTreeMap<String, Color> {
        &self.net_colors
    }

    /// Override colour for a named net class, if set.
    pub fn net_class_color(&self, class_name: &str) -> Option<Color> {
        self.net_class_colors.get(class_name).copied()
    }

    /// Set override colour for a named net class. Returns `true` if changed.
    pub fn set_net_class_color(&mut self, class_name: impl Into<String>, color: Color) -> bool {
        let key = class_name.into();
        let changed = self.net_class_colors.get(&key).copied() != Some(color);
        if changed {
            self.net_class_colors.insert(key, color);
        }
        self.bump_if(changed)
    }

    /// Remove override colour for a named net class. Returns `true` if an entry was removed.
    pub fn remove_net_class_color(&mut self, class_name: &str) -> bool {
        let changed = self.net_class_colors.remove(class_name).is_some();
        self.bump_if(changed)
    }

    /// Read-only view of the net class colour table in deterministic order.
    pub fn net_class_colors(&self) -> &BTreeMap<String, Color> {
        &self.net_class_colors
    }

    /// Serialise to deterministic TOML.
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Deserialise from TOML.
    pub fn from_toml_str(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }

    /// Convert per-class visibility, opacity and fill mode into a renderer [`ticad_render::ClassTable`].
    pub fn to_class_table(&self) -> ticad_render::ClassTable {
        let mut table = ticad_render::ClassTable::default();
        for &cls in ObjectClass::ALL {
            let rcls = to_render_class(cls);
            table.set_visible(rcls, self.is_class_visible(cls));
            table.set_opacity(rcls, self.class_opacity(cls));
            let rfill = match self.class_fill_mode(cls) {
                FillMode::Filled => ticad_render::FillMode::Filled,
                FillMode::Outline => ticad_render::FillMode::Outline,
            };
            table.set_fill_mode(rcls, rfill);
        }
        let rmode = match self.zone_display {
            ZoneDisplayMode::Filled => ticad_render::ZoneDisplayMode::Filled,
            ZoneDisplayMode::Outline => ticad_render::ZoneDisplayMode::Outline,
            ZoneDisplayMode::Hidden => ticad_render::ZoneDisplayMode::Hidden,
        };
        let rhatch = match self.zone_hatch {
            ZoneHatchStyle::None => ticad_render::ZoneHatchStyle::None,
            ZoneHatchStyle::Edge => ticad_render::ZoneHatchStyle::Edge,
            ZoneHatchStyle::Full => ticad_render::ZoneHatchStyle::Full,
        };
        table.set_zone_display(ticad_render::ZoneDisplay::new(rmode, rhatch));
        table
    }
}

fn to_render_class(cls: ObjectClass) -> ticad_render::ObjectClass {
    match cls {
        ObjectClass::Track => ticad_render::ObjectClass::Track,
        ObjectClass::Via => ticad_render::ObjectClass::Via,
        ObjectClass::PadFront => ticad_render::ObjectClass::PadFront,
        ObjectClass::PadBack => ticad_render::ObjectClass::PadBack,
        ObjectClass::PadThru => ticad_render::ObjectClass::PadThru,
        ObjectClass::Zone => ticad_render::ObjectClass::Zone,
        ObjectClass::Graphic => ticad_render::ObjectClass::Graphic,
        ObjectClass::Text => ticad_render::ObjectClass::Text,
        ObjectClass::Reference => ticad_render::ObjectClass::Reference,
        ObjectClass::Value => ticad_render::ObjectClass::Value,
        ObjectClass::FootprintFront => ticad_render::ObjectClass::FootprintFront,
        ObjectClass::FootprintBack => ticad_render::ObjectClass::FootprintBack,
        ObjectClass::Ratsnest => ticad_render::ObjectClass::Ratsnest,
        ObjectClass::DrcMarker => ticad_render::ObjectClass::DrcMarker,
        ObjectClass::Image => ticad_render::ObjectClass::Image,
        ObjectClass::WireBond => ticad_render::ObjectClass::WireBond,
    }
}

/// Shared, switchable handle to an [`Appearance`] value (used by the registry and commands).
#[derive(Clone, Debug, Default)]
pub struct AppearanceHandle(std::sync::Arc<std::sync::Mutex<Appearance>>);

impl AppearanceHandle {
    /// Create an independent [`AppearanceHandle`] initialized with a clone of this handle's state.
    pub fn clone_independent(&self) -> Self {
        let app = self.0.lock().unwrap().clone();
        Self(std::sync::Arc::new(std::sync::Mutex::new(app)))
    }

    /// Snapshot the current appearance state.
    pub fn get(&self) -> Appearance {
        self.0.lock().unwrap().clone()
    }

    /// Replace the appearance state.
    pub fn set(&self, appearance: Appearance) {
        *self.0.lock().unwrap() = appearance;
    }

    /// Current theme name.
    pub fn theme_name(&self) -> String {
        self.0.lock().unwrap().theme_name().to_owned()
    }

    /// Active layer for drawing and routing.
    pub fn active_layer(&self) -> LayerId {
        self.0.lock().unwrap().active_layer()
    }

    /// Set the active layer; returns `true` if changed.
    pub fn set_active_layer(&self, layer: LayerId) -> bool {
        self.0.lock().unwrap().set_active_layer(layer)
    }

    /// Current monotonic revision.
    pub fn revision(&self) -> u64 {
        self.0.lock().unwrap().revision()
    }

    /// Set the theme name; returns `true` if changed.
    pub fn set_theme_name(&self, name: impl AsRef<str>) -> bool {
        self.0.lock().unwrap().set_theme_name(name)
    }

    /// Set visibility of an object class; returns `true` if changed.
    pub fn set_class_visible(&self, class: ObjectClass, visible: bool) -> bool {
        self.0.lock().unwrap().set_class_visible(class, visible)
    }

    /// Set visibility of a layer; returns `true` if changed.
    pub fn set_layer_visible(&self, layer: LayerId, visible: bool) -> bool {
        self.0.lock().unwrap().set_layer_visible(layer, visible)
    }

    /// Set fill mode of an object class; returns `true` if changed.
    pub fn set_class_fill_mode(&self, class: ObjectClass, mode: FillMode) -> bool {
        self.0.lock().unwrap().set_class_fill_mode(class, mode)
    }

    /// Set opacity of a layer; returns `true` if changed.
    pub fn set_layer_opacity(&self, layer: LayerId, opacity: f32) -> bool {
        self.0.lock().unwrap().set_layer_opacity(layer, opacity)
    }

    /// Set opacity of an object class; returns `true` if changed.
    pub fn set_class_opacity(&self, class: ObjectClass, opacity: f32) -> bool {
        self.0.lock().unwrap().set_class_opacity(class, opacity)
    }

    /// Active-layer emphasis mode.
    pub fn emphasis_mode(&self) -> EmphasisMode {
        self.0.lock().unwrap().emphasis_mode()
    }

    /// Set active-layer emphasis mode; returns `true` if changed.
    pub fn set_emphasis_mode(&self, mode: EmphasisMode) -> bool {
        self.0.lock().unwrap().set_emphasis_mode(mode)
    }

    /// Dimming factor applied to inactive layers in [`EmphasisMode::Dim`] (`0.0..=1.0`).
    pub fn emphasis_dim_factor(&self) -> f32 {
        self.0.lock().unwrap().emphasis_dim_factor()
    }

    /// Set dimming factor for [`EmphasisMode::Dim`]; returns `true` if changed.
    pub fn set_emphasis_dim_factor(&self, factor: f32) -> bool {
        self.0.lock().unwrap().set_emphasis_dim_factor(factor)
    }

    /// Set zone display mode; returns `true` if changed.
    pub fn set_zone_display(&self, mode: ZoneDisplayMode) -> bool {
        self.0.lock().unwrap().set_zone_display(mode)
    }

    /// Set zone outline hatch style; returns `true` if changed.
    pub fn set_zone_hatch(&self, hatch: ZoneHatchStyle) -> bool {
        self.0.lock().unwrap().set_zone_hatch(hatch)
    }

    /// Filter result display mode.
    pub fn filter_display_mode(&self) -> FilterDisplayMode {
        self.0.lock().unwrap().filter_display_mode()
    }

    /// Set filter result display mode; returns `true` if changed.
    pub fn set_filter_display_mode(&self, mode: FilterDisplayMode) -> bool {
        self.0.lock().unwrap().set_filter_display_mode(mode)
    }

    /// Intensity of the mask or dim applied to non-matching objects (`0.0..=1.0`).
    pub fn filter_display_intensity(&self) -> f32 {
        self.0.lock().unwrap().filter_display_intensity()
    }

    /// Set filter display intensity; returns `true` if changed.
    pub fn set_filter_display_intensity(&self, intensity: f32) -> bool {
        self.0
            .lock()
            .unwrap()
            .set_filter_display_intensity(intensity)
    }

    /// Set or clear the active filter's matched item UUIDs; returns `true` if changed.
    pub fn set_filter_matched_uuids(&self, uuids: Option<BTreeSet<String>>) -> bool {
        self.0.lock().unwrap().set_filter_matched_uuids(uuids)
    }

    /// Clear any active filter display; returns `true` if an active filter was present.
    pub fn clear_filter_display(&self) -> bool {
        self.0.lock().unwrap().clear_filter_display()
    }
}

fn set_opacity_in_map<K: Ord>(map: &mut BTreeMap<K, f32>, key: K, opacity: f32) -> bool {
    if opacity.is_nan() {
        return false;
    }
    let clamped = opacity.clamp(0.0, 1.0);
    if clamped == 1.0 {
        map.remove(&key).is_some()
    } else {
        let prev = map.get(&key).copied().unwrap_or(1.0);
        if prev.to_bits() == clamped.to_bits() {
            false
        } else {
            map.insert(key, clamped);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_clamps_and_ignores_nan() {
        let mut app = Appearance::default();
        let rev0 = app.revision();

        assert!(!app.set_layer_opacity(LayerId::F_CU, f32::NAN));
        assert_eq!(app.revision(), rev0);

        assert!(app.set_layer_opacity(LayerId::F_CU, -0.5));
        assert_eq!(app.layer_opacity(LayerId::F_CU), 0.0);
        let rev1 = app.revision();
        assert_eq!(rev1, rev0 + 1);

        assert!(app.set_layer_opacity(LayerId::F_CU, 2.5));
        assert_eq!(app.layer_opacity(LayerId::F_CU), 1.0);
        assert_eq!(app.revision(), rev1 + 1);
    }

    #[test]
    fn layer_key_rejects_unknown_name() {
        let bad = "active_layer = \"NoSuch.Layer\"";
        assert!(Appearance::from_toml_str(bad).is_err());
    }
}
