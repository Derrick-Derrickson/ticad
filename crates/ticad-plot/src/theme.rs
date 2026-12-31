//! The layer colours of the named colour themes (REQ_OUT_061): the built-in themes, which the
//! canvas themes of `ticad-edit` are read from too, the user's own, and the appearance of a plot
//! made with no view.

use crate::options::PlotAppearance;
use crate::style::hex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_model::LayerId;
use ticad_render::ClassTable;

/// TOML of the built-in Standard dark theme.
pub const STANDARD_DARK: &str = include_str!("../assets/themes/standard-dark.toml");
/// TOML of the built-in Standard light theme.
pub const STANDARD_LIGHT: &str = include_str!("../assets/themes/standard-light.toml");
/// TOML of the built-in Colour-blind dark theme.
pub const COLOUR_BLIND_DARK: &str = include_str!("../assets/themes/colour-blind-dark.toml");
/// TOML of the built-in Colour-blind light theme.
pub const COLOUR_BLIND_LIGHT: &str = include_str!("../assets/themes/colour-blind-light.toml");

const BUILTIN: [(&str, &str); 4] = [
    ("standard-dark", STANDARD_DARK),
    ("standard-light", STANDARD_LIGHT),
    ("colour-blind-dark", COLOUR_BLIND_DARK),
    ("colour-blind-light", COLOUR_BLIND_LIGHT),
];

/// Where the user's own themes are (`<config_dir>/ticad/themes`).
pub fn user_themes_dir() -> Option<PathBuf> {
    ticad_platform::config_dir().map(|d| d.join("ticad").join("themes"))
}

/// The entry for `layer` among the layer colours of a theme, which `get` looks up. None: the
/// layer takes the theme's default colour.
///
/// Inner copper layers beyond the defined inner palette reuse inner colours in order
/// (UIG-044, and for the 12-inner-layer Standard palette `In13.Cu`+ repeats `In5.Cu`..`In12.Cu`).
pub fn layer_entry<C>(layer: LayerId, get: impl Fn(LayerId) -> Option<C>) -> Option<C> {
    if let Some(colour) = get(layer) {
        return Some(colour);
    }
    if !layer.is_copper() || layer == LayerId::F_CU || layer == LayerId::B_CU {
        return None;
    }
    let n = layer.0 / 2 - 1;
    if n >= 13
        && get(LayerId::inner(12)).is_some()
        && let Some(colour) = get(LayerId::inner(5 + ((n - 13) % 8)))
    {
        return Some(colour);
    }
    let max_inner = (1..=30u8).take_while(|&i| get(LayerId::inner(i)).is_some()).last()?;
    get(LayerId::inner(1 + ((n - 1) % max_inner)))
}

/// The appearance of a plot made with no view (an output definition): every layer and object,
/// filled, in the layer colours of a theme, or all in one ink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeAppearance {
    default: [u8; 4],
    layers: BTreeMap<LayerId, [u8; 4]>,
}

impl ThemeAppearance {
    /// Every layer in `colour`.
    pub fn ink(colour: [u8; 4]) -> ThemeAppearance {
        ThemeAppearance { default: colour, layers: BTreeMap::new() }
    }

    /// The theme named `name`: a built-in one, else one of the `*.toml` files in `user_dir`.
    pub fn named(name: &str, user_dir: Option<&Path>) -> Result<ThemeAppearance, String> {
        let builtin = BUILTIN.iter().find(|(n, _)| *n == name).and_then(|(_, text)| text.parse().ok());
        let table = builtin.or_else(|| user_dir.and_then(|dir| user_theme(dir, name))).ok_or_else(|| {
            let names: Vec<&str> = BUILTIN.iter().map(|(n, _)| *n).collect();
            format!("unknown plot theme `{name}` (built in: {}; or a user theme)", names.join(", "))
        })?;
        ThemeAppearance::from_table(&table).map_err(|e| format!("plot theme `{name}`: {e}"))
    }

    fn from_table(theme: &toml::Table) -> Result<ThemeAppearance, String> {
        let colour = |key: &str, value: Option<&toml::Value>| {
            value.and_then(toml::Value::as_str).and_then(rgba).ok_or_else(|| format!("`{key}` is not a colour"))
        };
        let default = colour("default_layer", theme.get("default_layer"))?;
        let entries = theme.get("layers").and_then(toml::Value::as_table).ok_or("no layer colours")?;
        let layers = entries
            .iter()
            .map(|(key, value)| {
                let layer = LayerId::from_name(key).ok_or_else(|| format!("unknown layer `{key}`"))?;
                Ok((layer, colour(key, Some(value))?))
            })
            .collect::<Result<_, String>>()?;
        Ok(ThemeAppearance { default, layers })
    }
}

impl PlotAppearance for ThemeAppearance {
    fn draw_order(&self) -> Vec<LayerId> {
        Vec::new()
    }
    fn shows_layer(&self, _: LayerId) -> bool {
        true
    }
    fn color_of(&self, layer: LayerId) -> [u8; 4] {
        layer_entry(layer, |l| self.layers.get(&l).copied()).unwrap_or(self.default)
    }
    fn classes(&self) -> ClassTable {
        ClassTable::default()
    }
}

/// The theme of `dir` that calls itself `name`.
fn user_theme(dir: &Path, name: &str) -> Option<toml::Table> {
    std::fs::read_dir(dir).ok()?.filter_map(Result::ok).find_map(|entry| {
        let path = entry.path();
        if path.extension()? != "toml" {
            return None;
        }
        let table: toml::Table = std::fs::read_to_string(&path).ok()?.parse().ok()?;
        let own = table.get("name")?.as_str()?;
        let own = if own.is_empty() { path.file_stem()?.to_str()? } else { own };
        (own == name).then_some(table)
    })
}

/// `#RRGGBB` or `#RRGGBBAA`.
fn rgba(s: &str) -> Option<[u8; 4]> {
    let [r, g, b] = hex(s.get(..7)?)?;
    let a = match s.get(7..)? {
        "" => u8::MAX,
        a if a.len() == 2 && a.bytes().all(|d| d.is_ascii_hexdigit()) => u8::from_str_radix(a, 16).ok()?,
        _ => return None,
    };
    Some([r, g, b, a])
}
