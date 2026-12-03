//! Predefined routing sizes (REQ_BRD_072) and per-layer-class text and graphics defaults
//! (REQ_BRD_073).

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::layer::LayerId;
use crate::units::Nm;
use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

const SIZES_EXT_KEY: &str = "ticad:sizes";
const DEFAULTS_EXT_KEY: &str = "ticad:text_graphic_defaults";

/// One predefined via size (pad diameter and drill diameter, in nm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaSize {
    pub diameter: Nm,
    pub drill: Nm,
}

/// One predefined differential-pair dimension set (trace width, gap, and via gap, in nm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffPairSize {
    pub width: Nm,
    pub gap: Nm,
    pub via_gap: Nm,
}

/// Ordered user-defined lists of track widths, via sizes, and differential-pair dimensions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PredefinedSizes {
    pub track_widths: Vec<Nm>,
    pub via_sizes: Vec<ViaSize>,
    pub diff_pair_dimensions: Vec<DiffPairSize>,
}

impl PredefinedSizes {
    /// Append `width` if positive and not already in the list.
    pub fn add_track_width(&mut self, width: Nm) -> Result<bool, String> {
        if width <= 0 {
            return Err("track width must be positive".into());
        }
        if self.track_widths.contains(&width) {
            return Ok(false);
        }
        self.track_widths.push(width);
        Ok(true)
    }

    /// Remove `width` from the list; returns whether it was present.
    pub fn remove_track_width(&mut self, width: Nm) -> bool {
        let before = self.track_widths.len();
        self.track_widths.retain(|w| *w != width);
        self.track_widths.len() != before
    }

    /// Append `via` if positive (diameter > drill > 0) and not already in the list.
    pub fn add_via_size(&mut self, via: ViaSize) -> Result<bool, String> {
        if via.diameter <= 0 || via.drill <= 0 {
            return Err("via diameter and drill must be positive".into());
        }
        if via.drill >= via.diameter {
            return Err("via drill must be smaller than via diameter".into());
        }
        if self.via_sizes.contains(&via) {
            return Ok(false);
        }
        self.via_sizes.push(via);
        Ok(true)
    }

    /// Remove `via` from the list; returns whether it was present.
    pub fn remove_via_size(&mut self, via: ViaSize) -> bool {
        let before = self.via_sizes.len();
        self.via_sizes.retain(|v| *v != via);
        self.via_sizes.len() != before
    }

    /// Append `dp` if valid (width > 0, gap > 0, via_gap >= 0) and not already in the list.
    pub fn add_diff_pair(&mut self, dp: DiffPairSize) -> Result<bool, String> {
        if dp.width <= 0 || dp.gap <= 0 || dp.via_gap < 0 {
            return Err("differential-pair width and gap must be positive and via_gap non-negative".into());
        }
        if self.diff_pair_dimensions.contains(&dp) {
            return Ok(false);
        }
        self.diff_pair_dimensions.push(dp);
        Ok(true)
    }

    /// Remove `dp` from the list; returns whether it was present.
    pub fn remove_diff_pair(&mut self, dp: DiffPairSize) -> bool {
        let before = self.diff_pair_dimensions.len();
        self.diff_pair_dimensions.retain(|d| *d != dp);
        self.diff_pair_dimensions.len() != before
    }

    pub fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert(
            "tracks".to_owned(),
            Value::List(self.track_widths.iter().map(|w| Value::Length(*w)).collect()),
        );
        m.insert(
            "vias".to_owned(),
            Value::List(
                self.via_sizes
                    .iter()
                    .map(|v| Value::List(vec![Value::Length(v.diameter), Value::Length(v.drill)]))
                    .collect(),
            ),
        );
        m.insert(
            "diffpairs".to_owned(),
            Value::List(
                self.diff_pair_dimensions
                    .iter()
                    .map(|d| Value::List(vec![Value::Length(d.width), Value::Length(d.gap), Value::Length(d.via_gap)]))
                    .collect(),
            ),
        );
        Value::Map(m)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let mut out = PredefinedSizes::default();
        if let Some(Value::List(tracks)) = m.get("tracks") {
            for item in tracks {
                if let Value::Length(w) = item {
                    out.track_widths.push(*w);
                }
            }
        }
        if let Some(Value::List(vias)) = m.get("vias") {
            for item in vias {
                if let Value::List(pair) = item
                    && let [Value::Length(diameter), Value::Length(drill)] = pair.as_slice()
                {
                    out.via_sizes.push(ViaSize { diameter: *diameter, drill: *drill });
                }
            }
        }
        if let Some(Value::List(dps)) = m.get("diffpairs") {
            for item in dps {
                if let Value::List(triple) = item
                    && let [Value::Length(width), Value::Length(gap), Value::Length(via_gap)] = triple.as_slice()
                {
                    out.diff_pair_dimensions.push(DiffPairSize { width: *width, gap: *gap, via_gap: *via_gap });
                }
            }
        }
        Some(out)
    }
}

/// KiCad layer classes for text and graphics defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerClass {
    Copper,
    Silk,
    Fab,
    Courtyard,
    BoardOutline,
    Other,
}

impl LayerClass {
    /// Classify a board layer into its defaults class.
    pub fn from_layer(layer: LayerId) -> Self {
        if layer.is_copper() {
            Self::Copper
        } else if matches!(layer, LayerId::F_SILKS | LayerId::B_SILKS) {
            Self::Silk
        } else if matches!(layer, LayerId::F_FAB | LayerId::B_FAB) {
            Self::Fab
        } else if matches!(layer, LayerId::F_CRTYD | LayerId::B_CRTYD) {
            Self::Courtyard
        } else if matches!(layer, LayerId::EDGE_CUTS | LayerId::MARGIN) {
            Self::BoardOutline
        } else {
            Self::Other
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Copper => "copper",
            Self::Silk => "silk",
            Self::Fab => "fab",
            Self::Courtyard => "courtyard",
            Self::BoardOutline => "board_outline",
            Self::Other => "other",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "copper" => Self::Copper,
            "silk" => Self::Silk,
            "fab" => Self::Fab,
            "courtyard" => Self::Courtyard,
            "board_outline" => Self::BoardOutline,
            "other" => Self::Other,
            _ => return None,
        })
    }
}

/// Default line width and text style for one layer class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerClassDefaults {
    pub line_width: Nm,
    /// `(height, width)` matching `TextItem::size`.
    pub text_size: (Nm, Nm),
    pub text_thickness: Nm,
    pub italic: bool,
    pub keep_upright: bool,
}

impl Default for LayerClassDefaults {
    fn default() -> Self {
        Self {
            line_width: 150_000,
            text_size: (1_000_000, 1_000_000),
            text_thickness: 150_000,
            italic: false,
            keep_upright: false,
        }
    }
}

impl LayerClassDefaults {
    fn to_value(self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("line_width".to_owned(), Value::Length(self.line_width));
        m.insert("text_h".to_owned(), Value::Length(self.text_size.0));
        m.insert("text_w".to_owned(), Value::Length(self.text_size.1));
        m.insert("text_thickness".to_owned(), Value::Length(self.text_thickness));
        m.insert("italic".to_owned(), Value::Bool(self.italic));
        m.insert("keep_upright".to_owned(), Value::Bool(self.keep_upright));
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let len = |k| match m.get(k) {
            Some(Value::Length(n)) => Some(*n),
            _ => None,
        };
        let flag = |k| match m.get(k) {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        };
        Some(Self {
            line_width: len("line_width")?,
            text_size: (len("text_h")?, len("text_w")?),
            text_thickness: len("text_thickness")?,
            italic: flag("italic")?,
            keep_upright: flag("keep_upright")?,
        })
    }
}

/// Per-layer-class defaults for new graphics and text items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextGraphicDefaults {
    pub copper: LayerClassDefaults,
    pub silk: LayerClassDefaults,
    pub fab: LayerClassDefaults,
    pub other: LayerClassDefaults,
    pub courtyard_line_width: Nm,
    pub board_outline_line_width: Nm,
}

impl Default for TextGraphicDefaults {
    fn default() -> Self {
        Self {
            copper: LayerClassDefaults {
                line_width: 200_000,
                text_size: (1_500_000, 1_500_000),
                text_thickness: 300_000,
                italic: false,
                keep_upright: true,
            },
            silk: LayerClassDefaults {
                line_width: 150_000,
                text_size: (1_000_000, 1_000_000),
                text_thickness: 150_000,
                italic: false,
                keep_upright: false,
            },
            fab: LayerClassDefaults {
                line_width: 100_000,
                text_size: (1_000_000, 1_000_000),
                text_thickness: 150_000,
                italic: false,
                keep_upright: false,
            },
            other: LayerClassDefaults::default(),
            courtyard_line_width: 50_000,
            board_outline_line_width: 100_000,
        }
    }
}

impl TextGraphicDefaults {
    /// Effective defaults for `layer`. Courtyard and board-outline layers use their own
    /// line width and inherit text defaults from `other`.
    pub fn for_layer(&self, layer: LayerId) -> LayerClassDefaults {
        match LayerClass::from_layer(layer) {
            LayerClass::Copper => self.copper,
            LayerClass::Silk => self.silk,
            LayerClass::Fab => self.fab,
            LayerClass::Courtyard => LayerClassDefaults { line_width: self.courtyard_line_width, ..self.other },
            LayerClass::BoardOutline => LayerClassDefaults { line_width: self.board_outline_line_width, ..self.other },
            LayerClass::Other => self.other,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("copper".to_owned(), self.copper.to_value());
        m.insert("silk".to_owned(), self.silk.to_value());
        m.insert("fab".to_owned(), self.fab.to_value());
        m.insert("other".to_owned(), self.other.to_value());
        m.insert("courtyard_line_width".to_owned(), Value::Length(self.courtyard_line_width));
        m.insert("board_outline_line_width".to_owned(), Value::Length(self.board_outline_line_width));
        Value::Map(m)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let mut out = Self::default();
        if let Some(c) = m.get("copper").and_then(LayerClassDefaults::from_value) {
            out.copper = c;
        }
        if let Some(s) = m.get("silk").and_then(LayerClassDefaults::from_value) {
            out.silk = s;
        }
        if let Some(f) = m.get("fab").and_then(LayerClassDefaults::from_value) {
            out.fab = f;
        }
        if let Some(o) = m.get("other").and_then(LayerClassDefaults::from_value) {
            out.other = o;
        }
        if let Some(Value::Length(w)) = m.get("courtyard_line_width") {
            out.courtyard_line_width = *w;
        }
        if let Some(Value::Length(w)) = m.get("board_outline_line_width") {
            out.board_outline_line_width = *w;
        }
        Some(out)
    }
}

pub fn sizes_changed(a: &Board, b: &Board) -> bool {
    a.sizes != b.sizes
}

pub fn text_graphic_defaults_changed(a: &Board, b: &Board) -> bool {
    a.text_graphic_defaults != b.text_graphic_defaults
}

pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get_value(root, SIZES_EXT_KEY)
        && let Some(sizes) = PredefinedSizes::from_value(&v)
    {
        b.sizes = sizes;
    }
    if let Some(v) = ext::get_value(root, DEFAULTS_EXT_KEY)
        && let Some(defaults) = TextGraphicDefaults::from_value(&v)
    {
        b.text_graphic_defaults = defaults;
    }
}

pub fn write_sizes(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.sizes == PredefinedSizes::default() {
        ext::remove(root, SIZES_EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, SIZES_EXT_KEY, &b.sizes.to_value())
}

pub fn write_text_graphic_defaults(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.text_graphic_defaults == TextGraphicDefaults::default() {
        ext::remove(root, DEFAULTS_EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, DEFAULTS_EXT_KEY, &b.text_graphic_defaults.to_value())
}
