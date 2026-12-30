//! Gerber output settings (ARCH_OUT_002).
//!
//! Holds one field per Gerber option so later tasks (X2/net attributes, units/precision,
//! aperture macros, file naming, mask/legend/via/hole options) plug directly into this struct.

use super::format::GerberFormat;
use crate::compose::parse_layer;
use crate::framework::{Schema, SettingKind, Settings};
use std::collections::BTreeMap;
use ticad_model::LayerId;

/// Coordinate units for Gerber output (T2.562).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GerberUnits {
    #[default]
    Mm,
    Inch,
}

/// Output file naming convention (T2.563).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum GerberNaming {
    #[default]
    Standard,
    Protel,
    Pattern(String),
}

/// Complete settings for the [`super::GerberGenerator`].
#[derive(Clone, Debug, PartialEq)]
pub struct GerberSettings {
    /// Optional list of layer file stems to emit.
    pub layers: Option<Vec<String>>,
    /// Optional per-file layer composition (`files` setting).
    pub files: Option<toml::Value>,
    /// Optional list of layers added to every output file.
    pub add_to_all: Vec<LayerId>,
    /// Optional output label.
    pub name: Option<String>,
    /// Whether to include documentation layers (`F.Fab`, `B.Fab`, `F.CrtYd`, `B.CrtYd`, `Dwgs.User`).
    pub documentation: bool,
    /// Whether to write X2 file and aperture attributes (T2.559).
    pub x2: bool,
    /// Whether to write net, pin, and component object attributes on copper layers (T2.559).
    pub net_attributes: bool,
    /// Coordinate units: millimetre or inch (T2.562).
    pub units: GerberUnits,
    /// Integer digits in coordinate format (T2.562).
    pub integer_digits: u8,
    /// Decimal digits in coordinate format (T2.562).
    pub decimal_digits: u8,
    /// Whether to use aperture macros for rounded/rotated/custom pads (T2.562).
    pub aperture_macros: bool,
    /// File naming convention (T2.563).
    pub naming: GerberNaming,
    /// Whether to subtract solder mask openings from legend layers (T2.564).
    pub subtract_mask_from_legend: bool,
    /// Whether to include vias on plotted layers (T2.564).
    pub include_vias: bool,
    /// Per-layer overrides for including vias (T2.564).
    pub include_vias_layers: BTreeMap<LayerId, bool>,
    /// Whether to include non-plated through-holes on plotted layers (T2.564).
    pub include_npth: bool,
    /// Per-layer overrides for including non-plated through-holes (T2.564).
    pub include_npth_layers: BTreeMap<LayerId, bool>,
    /// Optional override for via tenting on mask layers (T2.564).
    pub tent_vias: Option<bool>,
}

impl Default for GerberSettings {
    fn default() -> Self {
        Self {
            layers: None,
            files: None,
            add_to_all: Vec::new(),
            name: None,
            documentation: false,
            x2: true,
            net_attributes: false,
            units: GerberUnits::Mm,
            integer_digits: 4,
            decimal_digits: 6,
            aperture_macros: true,
            naming: GerberNaming::Standard,
            subtract_mask_from_legend: false,
            include_vias: true,
            include_vias_layers: BTreeMap::new(),
            include_npth: true,
            include_npth_layers: BTreeMap::new(),
            tent_vias: None,
        }
    }
}

impl GerberSettings {
    /// Parse [`GerberSettings`] from validated framework [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let mut out = Self::default();
        if let Some(layers) = settings.get_str_list("layers") {
            out.layers = Some(layers.into_iter().map(str::to_string).collect());
        }
        if let Some(files) = settings.get("files") {
            out.files = Some(files.clone());
        }
        if let Some(val) = settings.get("add_to_all") {
            let arr = val
                .as_array()
                .ok_or_else(|| "setting `add_to_all` expects an array of layer names".to_string())?;
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| "setting `add_to_all` expects string layer names".to_string())?;
                out.add_to_all.push(parse_layer(s)?);
            }
        }
        if let Some(name) = settings.get_str("name") {
            out.name = Some(name.to_string());
        }
        if let Some(doc) = settings.get_bool("documentation") {
            out.documentation = doc;
        }
        let pattern = settings.get_str("pattern").map(str::to_string);
        if let Some(naming) = settings.get_str("naming") {
            out.naming = parse_naming(naming, pattern.as_deref())?;
        } else if let Some(pat) = pattern {
            out.naming = GerberNaming::Pattern(pat);
        }
        if let Some(x2) = settings.get_bool("x2") {
            out.x2 = x2;
        }
        if let Some(net_attrs) = settings.get_bool("net_attributes") {
            out.net_attributes = net_attrs;
        }
        if let Some(u) = settings.get_str("units") {
            out.units = match u.to_ascii_lowercase().as_str() {
                "mm" | "millimetre" | "millimeter" | "metric" => GerberUnits::Mm,
                "inch" | "in" | "imperial" => GerberUnits::Inch,
                _ => return Err(format!("setting `units`: unknown Gerber units `{u}` (expected mm or inch)")),
            };
        }
        if let Some(i) = settings.get_int("integer_digits") {
            out.integer_digits = u8::try_from(i)
                .map_err(|_| format!("invalid Gerber integer_digits `{i}` (expected 1..=6)"))?;
        }
        if let Some(d) = settings.get_int("decimal_digits") {
            out.decimal_digits = u8::try_from(d)
                .map_err(|_| format!("invalid Gerber decimal_digits `{d}` (expected 1..=6)"))?;
        }
        if let Some(macros) = settings.get_bool("aperture_macros") {
            out.aperture_macros = macros;
        }
        if let Some(sub) = settings.get_bool("subtract_mask_from_legend") {
            out.subtract_mask_from_legend = sub;
        }
        if let Some(val) = settings.get("include_vias") {
            parse_layer_bool_setting(
                val,
                "include_vias",
                &mut out.include_vias,
                &mut out.include_vias_layers,
            )?;
        }
        if let Some(val) = settings.get("include_npth") {
            parse_layer_bool_setting(
                val,
                "include_npth",
                &mut out.include_npth,
                &mut out.include_npth_layers,
            )?;
        }
        if let Some(tent) = settings.get_bool("tent_vias") {
            out.tent_vias = Some(tent);
        }
        GerberFormat::from_settings(&out)?;
        Ok(out)
    }
}

fn parse_layer_bool_setting(
    value: &toml::Value,
    field: &str,
    global: &mut bool,
    per_layer: &mut BTreeMap<LayerId, bool>,
) -> Result<(), String> {
    match value {
        toml::Value::Boolean(b) => {
            *global = *b;
            Ok(())
        }
        toml::Value::Table(map) => {
            for (k, v) in map {
                let layer = parse_layer(k)?;
                let b = v.as_bool().ok_or_else(|| {
                    format!("setting `{field}.{k}` expects a boolean")
                })?;
                per_layer.insert(layer, b);
            }
            Ok(())
        }
        _ => Err(format!(
            "setting `{field}` expects a boolean or a table of `layer = bool`"
        )),
    }
}

fn parse_naming(naming: &str, pattern: Option<&str>) -> Result<GerberNaming, String> {
    let trimmed = naming.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "standard" => {
            if pattern.is_some() {
                return Err("setting `pattern` cannot be used with naming `standard`".to_string());
            }
            Ok(GerberNaming::Standard)
        }
        "protel" => {
            if pattern.is_some() {
                return Err("setting `pattern` cannot be used with naming `protel`".to_string());
            }
            Ok(GerberNaming::Protel)
        }
        "pattern" => match pattern {
            Some(pat) => Ok(GerberNaming::Pattern(pat.to_string())),
            None => Err("naming `pattern` requires setting `pattern`".to_string()),
        },
        _ if trimmed.contains('{') => {
            if pattern.is_some() {
                return Err("cannot specify both an inline naming pattern and `pattern`".to_string());
            }
            Ok(GerberNaming::Pattern(trimmed.to_string()))
        }
        _ => Err(format!(
            "setting `naming`: unknown gerber naming `{naming}` (expected standard, protel, or pattern)"
        )),
    }
}

/// Framework settings schema for [`super::GerberGenerator`].
pub fn gerber_schema() -> Schema {
    Schema::new()
        .field("layers", SettingKind::TextList, "Optional list of layer file stems to emit")
        .field(
            "files",
            SettingKind::Any,
            "Optional per-file layer composition (list of {name, layers} or map of stem -> layers)",
        )
        .field(
            "add_to_all",
            SettingKind::TextList,
            "Optional list of layers added to every output file",
        )
        .field(
            "documentation",
            SettingKind::Bool,
            "Include documentation layers (F.Fab, B.Fab, F.CrtYd, B.CrtYd, Dwgs.User)",
        )
        .field(
            "naming",
            SettingKind::Text,
            "File naming convention: standard (default), protel, or pattern",
        )
        .field(
            "pattern",
            SettingKind::Text,
            "Custom filename pattern with {board}, {layer}, and {ext} placeholders",
        )
        .field("name", SettingKind::Text, "Optional output label")
        .field(
            "x2",
            SettingKind::Bool,
            "Write Gerber X2 file and aperture attributes (false writes plain RS-274X with comments)",
        )
        .field(
            "net_attributes",
            SettingKind::Bool,
            "Write net, pin, and component object attributes on copper layers",
        )
        .field("units", SettingKind::Text, "Coordinate units: mm (default) or inch")
        .field(
            "integer_digits",
            SettingKind::Int,
            "Integer digits in Gerber coordinate format (1..=6, default 4)",
        )
        .field(
            "decimal_digits",
            SettingKind::Int,
            "Decimal digits in Gerber coordinate format (1..=6, default 6)",
        )
        .field(
            "aperture_macros",
            SettingKind::Bool,
            "Use aperture macros for rounded, rotated, and custom pads (default true)",
        )
        .field(
            "subtract_mask_from_legend",
            SettingKind::Bool,
            "Subtract solder mask openings from legend (silkscreen) layers (default false)",
        )
        .field(
            "include_vias",
            SettingKind::Any,
            "Include vias on plotted layers: boolean or per-layer { layer = bool } map (default true)",
        )
        .field(
            "include_npth",
            SettingKind::Any,
            "Include non-plated through-holes on plotted layers: boolean or per-layer { layer = bool } map (default true)",
        )
        .field(
            "tent_vias",
            SettingKind::Bool,
            "Override via tenting on solder mask layers (default follows board and via settings)",
        )
}
