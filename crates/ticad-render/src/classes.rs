//! Per-object-class rendering state: visibility, opacity, and filled vs. outline mode.

use crate::zone_display::{ZoneDisplay, ZoneDisplayMode, ZoneHatchStyle};

/// Object classes rendered in the board scene and overlays.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectClass {
    Track = 0,
    Via = 1,
    PadFront = 2,
    PadBack = 3,
    PadThru = 4,
    Zone = 5,
    Graphic = 6,
    Text = 7,
    Reference = 8,
    Value = 9,
    FootprintFront = 10,
    FootprintBack = 11,
    Ratsnest = 12,
    DrcMarker = 13,
    Image = 14,
    WireBond = 15,
}

impl ObjectClass {
    /// Number of object classes.
    pub const COUNT: usize = 16;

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

    /// Canonical snake_case name used in commands and configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Via => "via",
            Self::PadFront => "pad_front",
            Self::PadBack => "pad_back",
            Self::PadThru => "pad_thru",
            Self::Zone => "zone",
            Self::Graphic => "graphic",
            Self::Text => "text",
            Self::Reference => "reference",
            Self::Value => "value",
            Self::FootprintFront => "footprint_front",
            Self::FootprintBack => "footprint_back",
            Self::Ratsnest => "ratsnest",
            Self::DrcMarker => "drc_marker",
            Self::Image => "image",
            Self::WireBond => "wire_bond",
        }
    }

    /// Parse a class name (case-insensitive, accepts `-` or `_`).
    pub fn from_name(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL.iter().copied().find(|c| c.name() == norm)
    }

    /// Bitmask bit for this class (`1 << (self as u32)`).
    pub const fn bit(self) -> u32 {
        1u32 << (self as u32)
    }
}

/// Filled or outline rendering mode for an object class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FillMode {
    #[default]
    Filled,
    Outline,
}

/// Per-class rendering style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassStyle {
    pub visible: bool,
    pub opacity: f32,
    pub fill: FillMode,
}

impl Default for ClassStyle {
    fn default() -> Self {
        Self {
            visible: true,
            opacity: 1.0,
            fill: FillMode::Filled,
        }
    }
}

/// GPU uniform layout for a single object class (16 bytes, matches WGSL `ClassU`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ClassUniform {
    pub visible: u32,
    pub outline: u32,
    pub opacity: f32,
    pub extra: u32,
}

/// Fixed-size table of rendering styles indexed by [`ObjectClass`].
#[derive(Clone, Debug, PartialEq)]
pub struct ClassTable {
    entries: [ClassStyle; ObjectClass::COUNT],
    zone_display: ZoneDisplay,
}

impl Default for ClassTable {
    fn default() -> Self {
        Self {
            entries: [ClassStyle::default(); ObjectClass::COUNT],
            zone_display: ZoneDisplay::default(),
        }
    }
}

impl ClassTable {
    /// Get the style for `class`.
    pub fn get(&self, class: ObjectClass) -> ClassStyle {
        self.entries[class as usize]
    }

    /// Whether `class` is visible.
    pub fn is_visible(&self, class: ObjectClass) -> bool {
        self.entries[class as usize].visible
    }

    /// Set visibility of `class`.
    pub fn set_visible(&mut self, class: ObjectClass, visible: bool) {
        self.entries[class as usize].visible = visible;
    }

    /// Opacity of `class` (`0.0..=1.0`).
    pub fn opacity(&self, class: ObjectClass) -> f32 {
        self.entries[class as usize].opacity
    }

    /// Set opacity of `class` (clamped to `0.0..=1.0`; `NaN` is ignored).
    pub fn set_opacity(&mut self, class: ObjectClass, opacity: f32) {
        if !opacity.is_nan() {
            self.entries[class as usize].opacity = opacity.clamp(0.0, 1.0);
        }
    }

    /// Fill mode of `class`.
    pub fn fill_mode(&self, class: ObjectClass) -> FillMode {
        self.entries[class as usize].fill
    }

    /// Set fill mode of `class`.
    pub fn set_fill_mode(&mut self, class: ObjectClass, fill: FillMode) {
        self.entries[class as usize].fill = fill;
    }

    /// Zone display mode and outline hatch style.
    pub fn zone_display(&self) -> ZoneDisplay {
        self.zone_display
    }

    /// Set zone display mode and outline hatch style.
    pub fn set_zone_display(&mut self, zone_display: ZoneDisplay) {
        self.zone_display = zone_display;
    }

    /// Zone display mode.
    pub fn zone_display_mode(&self) -> ZoneDisplayMode {
        self.zone_display.mode
    }

    /// Set zone display mode, keeping the current hatch style.
    pub fn set_zone_display_mode(&mut self, mode: ZoneDisplayMode) {
        self.zone_display.mode = mode;
    }

    /// Zone outline hatch style.
    pub fn zone_hatch_style(&self) -> ZoneHatchStyle {
        self.zone_display.hatch
    }

    /// Set zone outline hatch style.
    pub fn set_zone_hatch_style(&mut self, hatch: ZoneHatchStyle) {
        self.zone_display.hatch = hatch;
    }

    /// Bitmask of classes whose style differs between `self` and `other`.
    pub fn diff_mask(&self, other: &Self) -> u32 {
        let mut mask = 0u32;
        for &cls in ObjectClass::ALL {
            if self.entries[cls as usize] != other.entries[cls as usize] {
                mask |= cls.bit();
            }
        }
        if self.zone_display != other.zone_display {
            mask |= ObjectClass::Zone.bit();
        }
        mask
    }

    /// Bitmask of classes that are visible (opacity > 0) and set to [`FillMode::Outline`].
    pub fn outline_mask(&self) -> u32 {
        let mut mask = 0u32;
        for &cls in ObjectClass::ALL {
            let s = self.entries[cls as usize];
            let (vis, outline) = if cls == ObjectClass::Zone {
                (
                    s.visible && self.zone_display.mode != ZoneDisplayMode::Hidden,
                    s.fill == FillMode::Outline || self.zone_display.mode == ZoneDisplayMode::Outline,
                )
            } else {
                (s.visible, s.fill == FillMode::Outline)
            };
            if vis && s.opacity > 0.0 && outline {
                mask |= cls.bit();
            }
        }
        mask
    }

    /// Pack into 16-element uniform array for the GPU shader.
    pub fn to_uniforms(&self) -> [ClassUniform; 16] {
        let mut out = [ClassUniform {
            visible: 1,
            outline: 0,
            opacity: 1.0,
            extra: 0,
        }; 16];
        for (i, entry) in self.entries.iter().enumerate() {
            let (visible, outline, extra) = if i == ObjectClass::Zone as usize {
                (
                    u32::from(entry.visible && self.zone_display.mode != ZoneDisplayMode::Hidden),
                    u32::from(
                        entry.fill == FillMode::Outline
                            || self.zone_display.mode == ZoneDisplayMode::Outline,
                    ),
                    self.zone_display.pack_uniform_extra(),
                )
            } else {
                (
                    u32::from(entry.visible),
                    u32::from(entry.fill == FillMode::Outline),
                    0,
                )
            };
            out[i] = ClassUniform {
                visible,
                outline,
                opacity: entry.opacity,
                extra,
            };
        }
        out
    }
}
