//! Canvas antialiasing quality setting (`display.antialiasing`, REQ_UI_003, ARCH_REND_002).

use std::fmt;
use std::str::FromStr;

/// Preference path for the canvas antialiasing level.
pub const PREF_ANTIALIASING: &str = "display.antialiasing";

/// Canvas antialiasing quality level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Antialiasing {
    /// No antialiasing: 1x sampling and binary distance-function coverage (`d <= 0`).
    Off,
    /// Fast antialiasing: 1x sampling with linear distance-function coverage in the fragment shader.
    ///
    /// Signed-distance primitives (capsules, pads, circles) get graded edges; tessellated
    /// triangles remain aliased because 1x sampling does not use hardware MSAA.
    Fast,
    /// High quality antialiasing: 4x MSAA combined with smoothstep distance-function coverage.
    #[default]
    High,
}

impl Antialiasing {
    /// All antialiasing levels in ascending quality order.
    pub const ALL: [Antialiasing; 3] = [Antialiasing::Off, Antialiasing::Fast, Antialiasing::High];

    /// Hardware MSAA sample count for this level (`1` for `Off`/`Fast`, `4` for `High`).
    #[inline]
    pub const fn sample_count(self) -> u32 {
        match self {
            Antialiasing::Off | Antialiasing::Fast => 1,
            Antialiasing::High => 4,
        }
    }

    /// Whether this level allocates and resolves a multisampled render target.
    #[inline]
    pub const fn uses_msaa(self) -> bool {
        self.sample_count() > 1
    }

    /// Uniform `aa_mode` discriminant passed to `shaders.wgsl`.
    #[inline]
    pub const fn shader_mode(self) -> u32 {
        match self {
            Antialiasing::Off => 0,
            Antialiasing::Fast => 1,
            Antialiasing::High => 2,
        }
    }

    /// Canonical preference value string (`"off"`, `"fast"`, `"high"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Antialiasing::Off => "off",
            Antialiasing::Fast => "fast",
            Antialiasing::High => "high",
        }
    }

    /// Human-readable label for UI controls.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Antialiasing::Off => "Off",
            Antialiasing::Fast => "Fast",
            Antialiasing::High => "High Quality",
        }
    }

    /// Parse a setting value (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "no" | "false" | "0" => Some(Antialiasing::Off),
            "fast" | "low" | "1" => Some(Antialiasing::Fast),
            "high" | "high_quality" | "high-quality" | "high quality" | "2" => Some(Antialiasing::High),
            _ => None,
        }
    }
}

impl fmt::Display for Antialiasing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Antialiasing {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or_else(|| format!("unknown antialiasing level '{s}'; expected off, fast, or high"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_counts() {
        for aa in Antialiasing::ALL {
            let parsed: Antialiasing = aa.as_str().parse().expect("parse canonical");
            assert_eq!(parsed, aa);
            assert_eq!(aa.to_string(), aa.as_str());
        }
        assert_eq!(Antialiasing::Off.sample_count(), 1);
        assert_eq!(Antialiasing::Fast.sample_count(), 1);
        assert_eq!(Antialiasing::High.sample_count(), 4);
    }
}
