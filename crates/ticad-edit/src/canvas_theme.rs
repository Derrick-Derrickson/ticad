//! Canvas colour themes (layer colours, overlay colours, and system-item colours) loaded from
//! TOML, with the built-in Standard dark and Standard light themes.

use crate::appearance::{Color, LayerKey};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use ticad_model::LayerId;

const STANDARD_DARK_TOML: &str = include_str!("../assets/themes/standard-dark.toml");
const STANDARD_LIGHT_TOML: &str = include_str!("../assets/themes/standard-light.toml");
const COLOUR_BLIND_DARK_TOML: &str = include_str!("../assets/themes/colour-blind-dark.toml");
const COLOUR_BLIND_LIGHT_TOML: &str = include_str!("../assets/themes/colour-blind-light.toml");

const BUILTIN_NAMES: &[&str] = &[
    "standard-dark",
    "standard-light",
    "colour-blind-dark",
    "colour-blind-light",
];

/// Whether a theme is dark or light.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeKind {
    Dark,
    Light,
}

pub(crate) mod hex_color {
    use super::*;

    pub fn serialize<S: Serializer>(color: &Color, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&color.to_hex())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Color, D::Error> {
        let s = String::deserialize(deserializer)?;
        Color::from_hex(&s).map_err(serde::de::Error::custom)
    }
}

mod hex_layer_map {
    use super::*;

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<LayerKey, Color>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut ser = serializer.serialize_map(Some(map.len()))?;
        for (k, v) in map {
            ser.serialize_entry(k, &v.to_hex())?;
        }
        ser.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<LayerKey, Color>, D::Error> {
        let raw: BTreeMap<LayerKey, String> = BTreeMap::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for (k, v) in raw {
            let color = Color::from_hex(&v).map_err(serde::de::Error::custom)?;
            out.insert(k, color);
        }
        Ok(out)
    }
}

/// Colours for board-level system items not tied to a single layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemColors {
    #[serde(with = "hex_color")]
    pub plated_holes: Color,
    #[serde(with = "hex_color")]
    pub non_plated_holes: Color,
    #[serde(with = "hex_color")]
    pub origin: Color,
    /// Wire bonds. A user theme saved before they existed takes the default.
    #[serde(with = "hex_color", default = "default_wire_bonds_color")]
    pub wire_bonds: Color,
}

fn default_wire_bonds_color() -> Color {
    CanvasTheme::standard_dark().system.wire_bonds
}

/// Colours for canvas overlays (cursor, grid, selection, ratsnest, markers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayColors {
    #[serde(with = "hex_color")]
    pub grid: Color,
    #[serde(with = "hex_color")]
    pub cursor: Color,
    #[serde(with = "hex_color")]
    pub selection: Color,
    #[serde(with = "hex_color")]
    pub hover: Color,
    #[serde(with = "hex_color")]
    pub highlight: Color,
    #[serde(with = "hex_color")]
    pub ratsnest: Color,
    #[serde(with = "hex_color")]
    pub error: Color,
    #[serde(with = "hex_color")]
    pub warning: Color,
    #[serde(with = "hex_color")]
    pub info: Color,
    #[serde(with = "hex_color")]
    pub agent: Color,
}

/// Complete canvas colour theme loaded from TOML.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasTheme {
    pub name: String,
    pub title: String,
    pub kind: ThemeKind,
    #[serde(with = "hex_color")]
    pub background: Color,
    #[serde(with = "hex_color")]
    pub default_layer: Color,
    pub system: SystemColors,
    pub overlay: OverlayColors,
    #[serde(with = "hex_layer_map")]
    layers: BTreeMap<LayerKey, Color>,
}

impl CanvasTheme {
    /// Parse a theme from TOML.
    pub fn from_toml_str(s: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(s)
    }

    /// Serialise the theme to deterministic TOML.
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Built-in Standard dark theme (KiCad default layer colours).
    pub fn standard_dark() -> Self {
        Self::from_toml_str(STANDARD_DARK_TOML).expect("built-in standard-dark.toml is valid")
    }

    /// Built-in Standard light theme.
    pub fn standard_light() -> Self {
        Self::from_toml_str(STANDARD_LIGHT_TOML).expect("built-in standard-light.toml is valid")
    }

    /// Built-in Colour-blind dark theme.
    pub fn colour_blind_dark() -> Self {
        Self::from_toml_str(COLOUR_BLIND_DARK_TOML)
            .expect("built-in colour-blind-dark.toml is valid")
    }

    /// Built-in Colour-blind light theme.
    pub fn colour_blind_light() -> Self {
        Self::from_toml_str(COLOUR_BLIND_LIGHT_TOML)
            .expect("built-in colour-blind-light.toml is valid")
    }

    /// Look up a built-in theme by canonical name.
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "standard-dark" => Some(Self::standard_dark()),
            "standard-light" => Some(Self::standard_light()),
            "colour-blind-dark" => Some(Self::colour_blind_dark()),
            "colour-blind-light" => Some(Self::colour_blind_light()),
            _ => None,
        }
    }

    /// Names of all built-in canvas themes.
    pub fn builtin_names() -> &'static [&'static str] {
        BUILTIN_NAMES
    }

    /// WCAG relative luminance of the canvas background (`0.0..=1.0`).
    pub fn background_luminance(&self) -> f32 {
        self.background.relative_luminance()
    }

    /// Colour for `layer`.
    ///
    /// Inner copper layers beyond the defined inner palette reuse inner colours in order
    /// (UIG-044, and for the 12-inner-layer Standard palette `In13.Cu`+ repeats `In5.Cu`..`In12.Cu`).
    pub fn layer_color(&self, layer: LayerId) -> Color {
        if let Some(&color) = self.layers.get(&LayerKey(layer)) {
            return color;
        }
        if layer.is_copper() && layer != LayerId::F_CU && layer != LayerId::B_CU {
            let n = layer.0 / 2 - 1;
            if n >= 13 && self.layers.contains_key(&LayerKey(LayerId::inner(12))) {
                let reused = 5 + ((n - 13) % 8);
                if let Some(&color) = self.layers.get(&LayerKey(LayerId::inner(reused))) {
                    return color;
                }
            }
            let max_inner = (1..=30u8)
                .take_while(|&i| self.layers.contains_key(&LayerKey(LayerId::inner(i))))
                .last()
                .unwrap_or(0);
            if max_inner > 0 {
                let reused = 1 + ((n - 1) % max_inner);
                if let Some(&color) = self.layers.get(&LayerKey(LayerId::inner(reused))) {
                    return color;
                }
            }
        }
        self.default_layer
    }

    /// Iterate over all explicitly defined layer colours in deterministic order.
    pub fn layers(&self) -> impl Iterator<Item = (LayerId, Color)> + '_ {
        self.layers.iter().map(|(k, &v)| (k.0, v))
    }

    /// Set the colour for `layer`.
    pub fn set_layer_color(&mut self, layer: LayerId, color: Color) {
        self.layers.insert(LayerKey(layer), color);
    }

    /// Convert the theme's overlay and system colours into a renderer [`ticad_render::overlay::OverlayPalette`].
    pub fn to_overlay_palette(&self) -> ticad_render::overlay::OverlayPalette {
        let rgba = |c: Color| [c.r, c.g, c.b, c.a];
        ticad_render::overlay::OverlayPalette {
            grid: rgba(self.overlay.grid),
            cursor: rgba(self.overlay.cursor),
            selection: rgba(self.overlay.selection),
            hover: rgba(self.overlay.hover),
            highlight: rgba(self.overlay.highlight),
            ratsnest: rgba(self.overlay.ratsnest),
            error: rgba(self.overlay.error),
            warning: rgba(self.overlay.warning),
            info: rgba(self.overlay.info),
            agent: rgba(self.overlay.agent),
            origin: rgba(self.system.origin),
        }
    }

    /// Normalised `[f32; 3]` RGB canvas background colour for `ticad_render::View`.
    pub fn to_background_rgb(&self) -> [f32; 3] {
        let [r, g, b, _] = self.background.to_f32_rgba();
        [r, g, b]
    }

    /// Normalised `[f32; 4]` RGBA highlight colour for `ticad_render::View`.
    pub fn to_highlight_rgba(&self) -> [f32; 4] {
        self.overlay.highlight.to_f32_rgba()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_round_trips_toml() {
        for name in CanvasTheme::builtin_names() {
            let theme = CanvasTheme::builtin(name).unwrap();
            let toml = theme.to_toml_string().expect("serialize theme");
            let parsed = CanvasTheme::from_toml_str(&toml).expect("deserialize theme");
            assert_eq!(parsed, theme);
        }
    }

    #[test]
    fn invalid_hex_colour_is_rejected() {
        let bad = STANDARD_DARK_TOML.replace("#C83434", "not-a-color");
        assert!(CanvasTheme::from_toml_str(&bad).is_err());
    }

    #[test]
    fn ten_inner_layer_theme_reuses_inner_colours_in_order() {
        let mut theme = CanvasTheme::standard_dark();
        theme.layers.remove(&LayerKey(LayerId::inner(11)));
        theme.layers.remove(&LayerKey(LayerId::inner(12)));

        assert_eq!(
            theme.layer_color(LayerId::inner(11)),
            theme.layer_color(LayerId::inner(1))
        );
        assert_eq!(
            theme.layer_color(LayerId::inner(12)),
            theme.layer_color(LayerId::inner(2))
        );
    }

    #[test]
    fn undefined_layer_uses_default_layer_color() {
        for name in CanvasTheme::builtin_names() {
            let theme = CanvasTheme::builtin(name).unwrap();
            assert_eq!(theme.layer_color(LayerId::F_ADHES), theme.default_layer);
            assert_eq!(theme.layer_color(LayerId::DWGS_USER), theme.default_layer);
        }
    }

    #[test]
    fn origin_and_highlight_are_required_and_visible_in_colour_blind_themes() {
        let missing_origin = STANDARD_DARK_TOML.replace("origin = \"#FCFCFC\"\n", "");
        assert!(CanvasTheme::from_toml_str(&missing_origin).is_err());
        let missing_highlight = STANDARD_DARK_TOML.replace("highlight = \"#3DAEE9\"\n", "");
        assert!(CanvasTheme::from_toml_str(&missing_highlight).is_err());

        let cb_light = CanvasTheme::colour_blind_light();
        assert_ne!(cb_light.system.origin, cb_light.background);
        assert_eq!(cb_light.system.origin, cb_light.overlay.cursor);
        assert_eq!(cb_light.overlay.highlight, cb_light.overlay.hover);

        let cb_dark = CanvasTheme::colour_blind_dark();
        assert_ne!(cb_dark.system.origin, cb_dark.background);
        assert_eq!(cb_dark.system.origin, cb_dark.overlay.cursor);
        assert_eq!(cb_dark.overlay.highlight, cb_dark.overlay.hover);
    }
}
