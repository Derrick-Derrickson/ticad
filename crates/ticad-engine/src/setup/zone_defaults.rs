//! Board default zone properties (T2.464, REQ_BRD_079): clearance, minimum width, thermal
//! relief, fill mode, and hatch settings applied to every new copper zone.

use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::defaults::{zone_connection_name, ZoneDefaults, ZoneFillMode, ZoneFillStyle};
use ticad_model::numeric::UDEG_PER_DEG;
use ticad_model::units::Point;
use ticad_model::{Board, Value, Zone};

/// Read a `defaults.zone.*` setting from `b`.
pub fn zone_default_get(b: &Board, path: &str) -> Option<Value> {
    let field = path.strip_prefix("defaults.zone.")?;
    let d = &b.zone_defaults;
    Some(match field {
        "clearance" => Value::Length(d.clearance),
        "min_width" => Value::Length(d.min_width),
        "pad_connection" => Value::Str(zone_connection_name(d.pad_connection).into()),
        "thermal_gap" => Value::Length(d.thermal_gap),
        "thermal_bridge_width" => Value::Length(d.thermal_bridge_width),
        "fill_mode" => Value::Str(d.fill_mode.name().into()),
        "hatch_width" => Value::Length(d.hatch_width),
        "hatch_gap" => Value::Length(d.hatch_gap),
        "hatch_orientation" => Value::Angle(d.hatch_orientation as f64 / UDEG_PER_DEG as f64),
        "hatch_offset" => Value::Point(Point::new(d.hatch_offset.0, d.hatch_offset.1)),
        _ => return None,
    })
}

/// Apply `d` to a newly constructed copper `Zone` (never called on existing zones).
pub fn apply_defaults_to_new_zone(d: &ZoneDefaults, z: &mut Zone) {
    z.clearance = d.clearance;
    z.min_thickness = d.min_width;
    z.pad_connection = d.pad_connection;
    z.thermal_gap = d.thermal_gap;
    z.thermal_bridge_width = d.thermal_bridge_width;
}

/// Whether `style` differs from the default solid style and should be recorded on `Board`.
pub fn should_record_fill_style(style: ZoneFillStyle) -> bool {
    style.fill_mode != ZoneFillMode::Solid || style != ZoneFillStyle::default()
}

/// Record the default fill style on `b.zone_fill_styles` for `zone_uuid` when needed
/// (i.e. when `fill_mode` is `Hatch` or an explicit `style` is provided). Returns `Some(Op)`
/// to include in the same commit as the new zone.
pub fn fill_style_op_for_new_zone(b: &Board, zone_uuid: &str, style: ZoneFillStyle) -> Option<Op> {
    if !should_record_fill_style(style) {
        return None;
    }
    let mut styles = b.zone_fill_styles.clone();
    styles.insert(zone_uuid.to_owned(), style);
    Some(Op::SetBoardPart(BoardPart::ZoneFillStyles(styles)))
}

/// Duplicate-name note for `name` if another zone on `b` (not in `exclude_uuids`) already uses it.
pub fn duplicate_name_note(b: &Board, name: &str, exclude_uuids: &[String]) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let dup = b
        .zones
        .iter()
        .any(|z| z.name == name && !exclude_uuids.iter().any(|u| u == &z.uuid));
    dup.then(|| format!("note: duplicate zone name '{name}' (another zone already has this name)"))
}
