//! Zone display modes (filled, outline, hidden) and outline hatch styles (none, edge, full).

/// How copper zones are displayed in the board view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZoneDisplayMode {
    /// Draw filled copper pour triangles.
    #[default]
    Filled,
    /// Draw only the zone boundary (and optional hatch), not the fill triangles.
    Outline,
    /// Hide zones completely (neither fill nor boundary).
    Hidden,
}

impl ZoneDisplayMode {
    /// Canonical lowercase name used in commands and configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Filled => "filled",
            Self::Outline => "outline",
            Self::Hidden => "hidden",
        }
    }

    /// Parse a zone display mode name (case-insensitive).
    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "filled" | "fill" => Some(Self::Filled),
            "outline" | "outline_only" | "outlines" => Some(Self::Outline),
            "hidden" | "hide" | "off" => Some(Self::Hidden),
            _ => None,
        }
    }

    /// Shader uniform encoding (`0` = filled, `1` = outline, `2` = hidden).
    pub const fn shader_code(self) -> u32 {
        match self {
            Self::Filled => 0,
            Self::Outline => 1,
            Self::Hidden => 2,
        }
    }
}

/// Hatch style drawn inside zone boundaries in [`ZoneDisplayMode::Outline`] mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ZoneHatchStyle {
    /// No hatch lines; only the zone boundary is drawn.
    #[default]
    None,
    /// Short diagonal hatch ticks along the inside of the zone boundary.
    Edge,
    /// Diagonal hatch lines across the full interior of the zone boundary.
    Full,
}

impl ZoneHatchStyle {
    /// Canonical lowercase name used in commands and configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Edge => "edge",
            Self::Full => "full",
        }
    }

    /// Parse a hatch style name (case-insensitive).
    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "none" | "off" => Some(Self::None),
            "edge" | "edge_hatch" => Some(Self::Edge),
            "full" | "full_hatch" => Some(Self::Full),
            _ => None,
        }
    }

    /// Shader uniform encoding (`0` = none, `1` = edge, `2` = full).
    pub const fn shader_code(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Edge => 1,
            Self::Full => 2,
        }
    }
}

/// Combined zone display mode and outline hatch style stored on [`crate::ClassTable`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ZoneDisplay {
    pub mode: ZoneDisplayMode,
    pub hatch: ZoneHatchStyle,
}

impl ZoneDisplay {
    /// Construct a [`ZoneDisplay`] from a display mode and hatch style.
    pub const fn new(mode: ZoneDisplayMode, hatch: ZoneHatchStyle) -> Self {
        Self { mode, hatch }
    }

    /// Pack mode and hatch into the `extra` field of `ClassUniform` for `ObjectClass::Zone`.
    pub const fn pack_uniform_extra(self) -> u32 {
        (self.mode.shader_code() & 0x3) | ((self.hatch.shader_code() & 0x3) << 2)
    }
}
