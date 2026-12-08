//! Predefined routing sizes (REQ_BRD_072) and per-layer-class text and graphics defaults
//! (REQ_BRD_073).

use crate::layer::LayerId;
use crate::units::Nm;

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
}

/// Fill mode for a copper zone (REQ_BRD_079).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoneFillMode {
    #[default]
    Solid,
    Hatch,
}

impl ZoneFillMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Hatch => "hatch",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "solid" => Some(Self::Solid),
            "hatch" | "hatched" => Some(Self::Hatch),
            _ => None,
        }
    }
}

/// Default properties applied to every new copper zone (REQ_BRD_079).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneDefaults {
    /// Default clearance to other nets (nm).
    pub clearance: Nm,
    /// Default minimum copper width / thickness (nm).
    pub min_width: Nm,
    /// Default pad connection / thermal relief mode.
    pub pad_connection: crate::board::ZoneConnection,
    /// Default thermal relief gap (nm).
    pub thermal_gap: Nm,
    /// Default thermal relief spoke / bridge width (nm).
    pub thermal_bridge_width: Nm,
    /// Default fill mode (solid or hatch).
    pub fill_mode: ZoneFillMode,
    /// Default hatch line width / thickness (nm).
    pub hatch_width: Nm,
    /// Default hatch gap (nm).
    pub hatch_gap: Nm,
    /// Default hatch orientation in microdegrees.
    pub hatch_orientation: i64,
    /// Default hatch origin offset `(x, y)` in nm.
    pub hatch_offset: (Nm, Nm),
}

impl Default for ZoneDefaults {
    fn default() -> Self {
        Self {
            clearance: 200_000,
            min_width: 250_000,
            pad_connection: crate::board::ZoneConnection::Thermal,
            thermal_gap: 500_000,
            thermal_bridge_width: 500_000,
            fill_mode: ZoneFillMode::Solid,
            hatch_width: 500_000,
            hatch_gap: 500_000,
            hatch_orientation: 0,
            hatch_offset: (0, 0),
        }
    }
}

/// Per-zone fill mode and hatch parameters (REQ_BRD_079), keyed by zone uuid on `Board`.
///
/// New hatched zones also write KiCad-native `(mode hatch)`, `(hatch_thickness ...)`,
/// `(hatch_gap ...)`, and `(hatch_orientation ...)` into their `(fill ...)` node on save;
/// `hatch_offset` has no native KiCad field and lives here. Consumed by `ticad_zone::hatch`
/// when generating hatched copper (native `(fill ...)` hatch fields are not yet imported).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneFillStyle {
    pub fill_mode: ZoneFillMode,
    pub hatch_width: Nm,
    pub hatch_gap: Nm,
    pub hatch_orientation: i64,
    pub hatch_offset: (Nm, Nm),
}

impl Default for ZoneFillStyle {
    fn default() -> Self {
        Self::from_defaults(&ZoneDefaults::default())
    }
}

impl ZoneFillStyle {
    /// Build a per-zone fill style from the board's [`ZoneDefaults`].
    pub fn from_defaults(d: &ZoneDefaults) -> Self {
        Self {
            fill_mode: d.fill_mode,
            hatch_width: d.hatch_width,
            hatch_gap: d.hatch_gap,
            hatch_orientation: d.hatch_orientation,
            hatch_offset: d.hatch_offset,
        }
    }
}

const ZONE_DEFAULTS_KEY: &str = "zone_defaults";
const ZONE_FILL_STYLES_KEY: &str = "zone_fill_styles";
const ZONE_DEGASSING_KEY: &str = "zone_degassing";

/// Void shape for copper zone degassing (REQ_RTE_149).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DegassingShape {
    #[default]
    Circle,
    Square,
}

impl DegassingShape {
    pub fn name(self) -> &'static str {
        match self {
            DegassingShape::Circle => "circle",
            DegassingShape::Square => "square",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "circle" | "dot" | "dots" | "round" => Some(DegassingShape::Circle),
            "square" | "squares" | "rect" => Some(DegassingShape::Square),
            _ => None,
        }
    }
}

/// Per-zone degassing parameters (REQ_RTE_149), keyed by zone uuid on `Board`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneDegassing {
    pub shape: DegassingShape,
    pub size: Nm,
    pub pitch: Nm,
}

fn degassing_to_ext(d: &ZoneDegassing) -> crate::ext::Value {
    use crate::ext::Value as V;
    let mut m = std::collections::BTreeMap::new();
    m.insert("shape".into(), V::Str(d.shape.name().into()));
    m.insert("size".into(), V::Length(d.size));
    m.insert("pitch".into(), V::Length(d.pitch));
    V::Map(m)
}

fn degassing_from_ext(v: &crate::ext::Value) -> Option<ZoneDegassing> {
    use crate::ext::Value as V;
    let V::Map(m) = v else { return None };
    let V::Str(shape_name) = m.get("shape")? else { return None };
    let shape = DegassingShape::from_name(shape_name)?;
    let V::Length(size) = m.get("size")? else { return None };
    let V::Length(pitch) = m.get("pitch")? else { return None };
    Some(ZoneDegassing { shape, size: *size, pitch: *pitch })
}

pub fn zone_connection_name(c: crate::board::ZoneConnection) -> &'static str {
    match c {
        crate::board::ZoneConnection::Thermal => "thermal",
        crate::board::ZoneConnection::Full => "solid",
        crate::board::ZoneConnection::None => "none",
        crate::board::ZoneConnection::ThtThermal => "thru_hole_only",
    }
}

pub fn zone_connection_from_name(s: &str) -> Option<crate::board::ZoneConnection> {
    match s.trim().to_ascii_lowercase().as_str() {
        "thermal" => Some(crate::board::ZoneConnection::Thermal),
        "solid" | "full" => Some(crate::board::ZoneConnection::Full),
        "none" => Some(crate::board::ZoneConnection::None),
        "thru_hole_only" | "tht_thermal" => Some(crate::board::ZoneConnection::ThtThermal),
        _ => None,
    }
}

fn fill_style_to_ext(s: &ZoneFillStyle) -> crate::ext::Value {
    use crate::ext::Value as V;
    let mut m = std::collections::BTreeMap::new();
    m.insert("mode".into(), V::Str(s.fill_mode.name().into()));
    m.insert("w".into(), V::Length(s.hatch_width));
    m.insert("g".into(), V::Length(s.hatch_gap));
    m.insert("a".into(), V::Int(s.hatch_orientation));
    m.insert("ox".into(), V::Length(s.hatch_offset.0));
    m.insert("oy".into(), V::Length(s.hatch_offset.1));
    V::Map(m)
}

fn fill_style_from_ext(v: &crate::ext::Value) -> Option<ZoneFillStyle> {
    use crate::ext::Value as V;
    let V::Map(m) = v else { return None };
    let mut s = ZoneFillStyle::default();
    if let Some(V::Str(mode)) = m.get("mode") {
        s.fill_mode = ZoneFillMode::from_name(mode).unwrap_or_default();
    }
    if let Some(V::Length(n)) = m.get("w") {
        s.hatch_width = *n;
    }
    if let Some(V::Length(n)) = m.get("g") {
        s.hatch_gap = *n;
    }
    if let Some(V::Int(a)) = m.get("a") {
        s.hatch_orientation = *a;
    }
    if let (Some(V::Length(ox)), Some(V::Length(oy))) = (m.get("ox"), m.get("oy")) {
        s.hatch_offset = (*ox, *oy);
    }
    Some(s)
}

/// Whether `a` and `b` differ in zone defaults, per-zone fill styles, or degassing.
pub fn zone_defaults_changed(a: &crate::board::Board, b: &crate::board::Board) -> bool {
    a.zone_defaults != b.zone_defaults
        || a.zone_fill_styles != b.zone_fill_styles
        || a.zone_degassing != b.zone_degassing
}

/// Read `ticad:zone_defaults` and `ticad:zone_fill_styles` into `b` from `root`.
pub fn read_zone_defaults(b: &mut crate::board::Board, root: &ticad_sexpr::Sexpr) {
    use crate::ext::{get_value, Value as V};
    if let Some(V::Map(m)) = get_value(root, ZONE_DEFAULTS_KEY) {
        let mut d = ZoneDefaults::default();
        if let Some(V::Length(n)) = m.get("clearance") {
            d.clearance = *n;
        }
        if let Some(V::Length(n)) = m.get("min_width") {
            d.min_width = *n;
        }
        if let Some(V::Str(s)) = m.get("pad_connection")
            && let Some(c) = zone_connection_from_name(s)
        {
            d.pad_connection = c;
        }
        if let Some(V::Length(n)) = m.get("thermal_gap") {
            d.thermal_gap = *n;
        }
        if let Some(V::Length(n)) = m.get("thermal_bridge_width") {
            d.thermal_bridge_width = *n;
        }
        if let Some(V::Str(s)) = m.get("fill_mode")
            && let Some(mode) = ZoneFillMode::from_name(s)
        {
            d.fill_mode = mode;
        }
        if let Some(V::Length(n)) = m.get("hatch_width") {
            d.hatch_width = *n;
        }
        if let Some(V::Length(n)) = m.get("hatch_gap") {
            d.hatch_gap = *n;
        }
        if let Some(V::Int(a)) = m.get("hatch_orientation") {
            d.hatch_orientation = *a;
        }
        if let (Some(V::Length(ox)), Some(V::Length(oy))) = (m.get("hatch_offset_x"), m.get("hatch_offset_y")) {
            d.hatch_offset = (*ox, *oy);
        }
        b.zone_defaults = d;
    }
    if let Some(V::Map(m)) = get_value(root, ZONE_FILL_STYLES_KEY) {
        for (uuid, val) in m {
            if b.zones.iter().any(|z| z.uuid == *uuid)
                && let Some(style) = fill_style_from_ext(&val)
            {
                b.zone_fill_styles.insert(uuid.clone(), style);
            }
        }
    }
    if let Some(V::Map(m)) = get_value(root, ZONE_DEGASSING_KEY) {
        for (uuid, val) in m {
            if b.zones.iter().any(|z| z.uuid == *uuid)
                && let Some(d) = degassing_from_ext(&val)
            {
                b.zone_degassing.insert(uuid.clone(), d);
            }
        }
    }
}

/// Write `ticad:zone_defaults` and `ticad:zone_fill_styles` onto `root` (removing when default/empty).
pub fn write_zone_defaults(b: &crate::board::Board, root: &mut ticad_sexpr::Sexpr) -> Result<(), crate::ext::ExtError> {
    use crate::ext::{remove, set_value, Value as V};
    if b.zone_defaults == ZoneDefaults::default() {
        remove(root, ZONE_DEFAULTS_KEY);
    } else {
        let d = &b.zone_defaults;
        let mut m = std::collections::BTreeMap::new();
        m.insert("clearance".into(), V::Length(d.clearance));
        m.insert("min_width".into(), V::Length(d.min_width));
        m.insert("pad_connection".into(), V::Str(zone_connection_name(d.pad_connection).into()));
        m.insert("thermal_gap".into(), V::Length(d.thermal_gap));
        m.insert("thermal_bridge_width".into(), V::Length(d.thermal_bridge_width));
        m.insert("fill_mode".into(), V::Str(d.fill_mode.name().into()));
        m.insert("hatch_width".into(), V::Length(d.hatch_width));
        m.insert("hatch_gap".into(), V::Length(d.hatch_gap));
        m.insert("hatch_orientation".into(), V::Int(d.hatch_orientation));
        m.insert("hatch_offset_x".into(), V::Length(d.hatch_offset.0));
        m.insert("hatch_offset_y".into(), V::Length(d.hatch_offset.1));
        set_value(root, ZONE_DEFAULTS_KEY, &V::Map(m))?;
    }
    let mut styles = std::collections::BTreeMap::new();
    for (uuid, style) in &b.zone_fill_styles {
        if b.zones.iter().any(|z| z.uuid == *uuid) {
            styles.insert(uuid.clone(), fill_style_to_ext(style));
        }
    }
    if styles.is_empty() {
        remove(root, ZONE_FILL_STYLES_KEY);
    } else {
        set_value(root, ZONE_FILL_STYLES_KEY, &V::Map(styles))?;
    }
    let mut degas = std::collections::BTreeMap::new();
    for (uuid, d) in &b.zone_degassing {
        if b.zones.iter().any(|z| z.uuid == *uuid) {
            degas.insert(uuid.clone(), degassing_to_ext(d));
        }
    }
    if degas.is_empty() {
        remove(root, ZONE_DEGASSING_KEY);
    } else {
        set_value(root, ZONE_DEGASSING_KEY, &V::Map(degas))?;
    }
    Ok(())
}
