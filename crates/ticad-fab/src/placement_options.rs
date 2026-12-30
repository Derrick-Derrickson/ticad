//! Placement rotation conventions, bottom-side X handling, and component filters
//! (REQ_OUT_069, REQ_OUT_070, REQ_OUT_071, REQ_OUT_072, ARCH_OUT_006).

use crate::framework::{Schema, SettingKind, Settings};
use crate::variant::OutputComponent;
use std::collections::BTreeMap;
use ticad_model::footprint::MountType;
use ticad_model::{Footprint, LayerId, Nm, PadKind};

/// Rotation sign convention for placement output (REQ_OUT_069).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotationDirection {
    /// Positive angles increase counter-clockwise (default).
    #[default]
    CounterClockwise,
    /// Positive angles increase clockwise.
    Clockwise,
}

impl RotationDirection {
    /// Parse a `rotation_direction` setting (`"ccw"` or `"cw"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "ccw" | "counter_clockwise" | "counter-clockwise" | "counterclockwise" => {
                Ok(Self::CounterClockwise)
            }
            "cw" | "clockwise" => Ok(Self::Clockwise),
            other => Err(format!(
                "setting `rotation_direction`: unknown rotation direction `{other}` (expected ccw or cw)"
            )),
        }
    }
}

/// Viewing side used for bottom-side component rotation (REQ_OUT_069).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BottomRotation {
    /// Bottom-side rotation as seen from the top of the board (default).
    #[default]
    FromTop,
    /// Bottom-side rotation as seen from the bottom of the board.
    FromBottom,
}

impl BottomRotation {
    /// Parse a `bottom_rotation` setting (`"from_top"` or `"from_bottom"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "from_top" | "from-top" | "top" | "as_seen_from_top" => Ok(Self::FromTop),
            "from_bottom" | "from-bottom" | "bottom" | "as_seen_from_bottom" => {
                Ok(Self::FromBottom)
            }
            other => Err(format!(
                "setting `bottom_rotation`: unknown bottom rotation reference `{other}` (expected from_top or from_bottom)"
            )),
        }
    }
}

/// Component inclusion filters for placement files (REQ_OUT_071, REQ_OUT_072).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacementFilters {
    /// Exclude through-hole components.
    pub exclude_through_hole: bool,
    /// Exclude components that have no pads.
    pub exclude_padless: bool,
    /// Include only surface-mount components.
    pub smd_only: bool,
}

impl PlacementFilters {
    /// Parse filter flags from validated [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        Ok(Self {
            exclude_through_hole: parse_optional_bool(settings, "exclude_through_hole")?,
            exclude_padless: parse_optional_bool(settings, "exclude_padless")?,
            smd_only: parse_optional_bool(settings, "smd_only")?,
        })
    }

    /// Return `true` if `comp` passes the exclude-from-placement attribute and active filters.
    pub fn includes(&self, comp: &OutputComponent) -> bool {
        if comp.exclude_from_pos_files {
            return false;
        }
        let fp = &comp.footprint;
        if self.exclude_padless && is_padless(fp) {
            return false;
        }
        if self.exclude_through_hole && is_through_hole(fp) {
            return false;
        }
        if self.smd_only && !is_smd(fp) {
            return false;
        }
        true
    }
}

/// Placement rotation, side-handling, and filtering options (REQ_OUT_069..REQ_OUT_072).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementOptions {
    pub rotation_direction: RotationDirection,
    pub bottom_rotation: BottomRotation,
    /// User-supplied per-footprint rotation offset in degrees (keyed by `lib_id` or package name).
    /// Empty by default; no built-in offsets are shipped.
    pub rotation_offsets: BTreeMap<String, f64>,
    /// Negate the X coordinate of bottom-side components.
    pub negate_bottom_x: bool,
    /// Component inclusion filters.
    pub filters: PlacementFilters,
}

impl PlacementOptions {
    /// Add placement rotation, side-handling, and filter fields to a generator [`Schema`].
    pub fn add_settings(schema: Schema) -> Schema {
        schema
            .field(
                "rotation_direction",
                SettingKind::Text,
                "Rotation direction: ccw (default, counter-clockwise positive) or cw (clockwise positive)",
            )
            .field(
                "bottom_rotation",
                SettingKind::Text,
                "Bottom-side rotation reference: from_top (default) or from_bottom",
            )
            .field(
                "rotation_offsets",
                SettingKind::Any,
                "User table mapping footprint lib_id or package name to rotation offset in degrees",
            )
            .field(
                "negate_bottom_x",
                SettingKind::Bool,
                "Negate X coordinate for bottom-side components (default: false)",
            )
            .field(
                "exclude_through_hole",
                SettingKind::Bool,
                "Exclude through-hole components (default: false)",
            )
            .field(
                "exclude_padless",
                SettingKind::Bool,
                "Exclude components with no pads (default: false)",
            )
            .field(
                "smd_only",
                SettingKind::Bool,
                "Include only surface-mount components (default: false)",
            )
    }

    /// Parse [`PlacementOptions`] from validated [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let rotation_direction = match settings.get_str("rotation_direction") {
            Some(s) => RotationDirection::parse(s)?,
            None => RotationDirection::default(),
        };
        let bottom_rotation = match settings.get_str("bottom_rotation") {
            Some(s) => BottomRotation::parse(s)?,
            None => BottomRotation::default(),
        };
        let rotation_offsets = parse_rotation_offsets(settings)?;
        let negate_bottom_x = parse_optional_bool(settings, "negate_bottom_x")?;
        let filters = PlacementFilters::from_settings(settings)?;
        Ok(Self {
            rotation_direction,
            bottom_rotation,
            rotation_offsets,
            negate_bottom_x,
            filters,
        })
    }

    /// Look up the user-supplied rotation offset in degrees for `footprint`.
    pub fn rotation_offset_for(&self, footprint: &Footprint) -> f64 {
        if let Some(&deg) = self.rotation_offsets.get(&footprint.lib_id) {
            return deg;
        }
        if let Some(package) = footprint.lib_id.rsplit(':').next()
            && let Some(&deg) = self.rotation_offsets.get(package)
        {
            return deg;
        }
        0.0
    }

    /// Apply bottom-side X negation (when enabled) to a relative X coordinate in nanometres.
    pub fn effective_x_nm(&self, rel_x_nm: Nm, is_bottom: bool) -> Nm {
        if self.negate_bottom_x && is_bottom {
            -rel_x_nm
        } else {
            rel_x_nm
        }
    }

    /// Compute the output rotation in degrees for `footprint`, normalized to `(-180, 180]`.
    pub fn effective_rotation(&self, footprint: &Footprint) -> f64 {
        let mut angle = footprint.angle + self.rotation_offset_for(footprint);
        if footprint.layer == LayerId::B_CU && self.bottom_rotation == BottomRotation::FromBottom {
            angle = -angle;
        }
        if self.rotation_direction == RotationDirection::Clockwise {
            angle = -angle;
        }
        normalize_angle(angle)
    }
}

fn parse_optional_bool(settings: &Settings, key: &str) -> Result<bool, String> {
    match settings.get(key) {
        None => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("setting `{key}` must be a boolean")),
    }
}

fn parse_rotation_offsets(settings: &Settings) -> Result<BTreeMap<String, f64>, String> {
    let Some(val) = settings.get("rotation_offsets") else {
        return Ok(BTreeMap::new());
    };
    let Some(tbl) = val.as_table() else {
        return Err(
            "setting `rotation_offsets` must be a table of footprint -> degrees".to_string(),
        );
    };
    let mut map = BTreeMap::new();
    for (k, v) in tbl {
        let deg = v
            .as_float()
            .or_else(|| v.as_integer().map(|i| i as f64))
            .ok_or_else(|| format!("setting `rotation_offsets.{k}` must be a number"))?;
        if !deg.is_finite() {
            return Err(format!("setting `rotation_offsets.{k}` must be finite"));
        }
        map.insert(k.clone(), deg);
    }
    Ok(map)
}

fn is_padless(fp: &Footprint) -> bool {
    fp.pads.is_empty()
}

fn is_through_hole(fp: &Footprint) -> bool {
    fp.attrs.mount == MountType::ThroughHole || fp.pads.iter().any(|p| p.kind == PadKind::ThruHole)
}

fn is_smd(fp: &Footprint) -> bool {
    match fp.attrs.mount {
        MountType::Smd => true,
        MountType::ThroughHole => false,
        MountType::Other => !fp.pads.is_empty() && fp.pads.iter().all(|p| p.kind == PadKind::Smd),
    }
}

pub(crate) fn normalize_angle(angle: f64) -> f64 {
    let mut rot = angle % 360.0;
    if rot > 180.0 {
        rot -= 360.0;
    } else if rot <= -180.0 {
        rot += 360.0;
    }
    if rot == 0.0 {
        0.0
    } else {
        rot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rotation_direction_and_bottom_rotation() {
        assert_eq!(
            RotationDirection::parse("ccw").unwrap(),
            RotationDirection::CounterClockwise
        );
        assert_eq!(
            RotationDirection::parse("clockwise").unwrap(),
            RotationDirection::Clockwise
        );
        assert!(RotationDirection::parse("sideways").is_err());

        assert_eq!(
            BottomRotation::parse("from_top").unwrap(),
            BottomRotation::FromTop
        );
        assert_eq!(
            BottomRotation::parse("from_bottom").unwrap(),
            BottomRotation::FromBottom
        );
        assert!(BottomRotation::parse("inside").is_err());
    }

    #[test]
    fn invalid_rotation_offsets_are_rejected() {
        let mut s = Settings::new();
        s.set("rotation_offsets", toml::Value::String("bad".into()));
        assert!(PlacementOptions::from_settings(&s).is_err());

        let mut tbl = toml::map::Map::new();
        tbl.insert("R_0603".into(), toml::Value::String("ninety".into()));
        s.set("rotation_offsets", toml::Value::Table(tbl));
        assert!(PlacementOptions::from_settings(&s).is_err());
    }

    #[test]
    fn normalize_angle_avoids_negative_zero_and_wraps_180() {
        assert_eq!(normalize_angle(-0.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(normalize_angle(360.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(normalize_angle(270.0), -90.0);
        assert_eq!(normalize_angle(-180.0), 180.0);
    }
}
