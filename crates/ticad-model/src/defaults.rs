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
