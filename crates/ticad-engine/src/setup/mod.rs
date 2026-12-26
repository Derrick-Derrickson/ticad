//! Board set-up operations (T2.403, ARCH_EDIT_001): reflected design settings (`setup.set`,
//! `setup.get`), drawing sheet size, board extents, and drill/placement origins (`setup.origin`).
//! Later set-up tasks add operations in their own files of this module.

pub mod defaults;
pub mod import;
pub mod layer_content;
pub mod mask;
pub mod stack;
pub mod stack_import;
pub mod symmetry;
pub mod template;
pub mod thickness;
pub mod zone_defaults;

use crate::{mm, Engine, EngineError, R};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::fab::EdgeConnector;
use ticad_model::layerdefs::Origins;
use ticad_model::numeric::{parse_angle, parse_length, LengthUnit, UDEG_PER_DEG};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Value, ValueType};

/// Reflected design settings reachable via `setup.set` / `setup.get` and `object.set design` /
/// `object.get design`, with their types.
pub const SETTINGS: [(&str, ValueType); 76] = [
    ("rules.clearance", ValueType::Length),
    ("rules.track_width", ValueType::Length),
    ("rules.via_size", ValueType::Length),
    ("rules.via_drill", ValueType::Length),
    ("rules.min_track_width", ValueType::Length),
    ("rules.min_clearance", ValueType::Length),
    ("rules.min_via_diameter", ValueType::Length),
    ("rules.min_through_hole", ValueType::Length),
    ("rules.min_hole_clearance", ValueType::Length),
    ("rules.min_copper_edge_clearance", ValueType::Length),
    ("rules.min_hole_to_hole", ValueType::Length),
    ("rules.min_annular_ring", ValueType::Length),
    ("rules.pad_to_mask", ValueType::Length),
    ("rules.min_mask_web", ValueType::Length),
    ("rules.mask_to_copper_clearance", ValueType::Length),
    ("rules.pad_to_paste", ValueType::Length),
    ("rules.pad_to_paste_ratio", ValueType::Float),
    ("rules.tent_vias_front", ValueType::Bool),
    ("rules.tent_vias_back", ValueType::Bool),
    ("rules.min_silk_clearance", ValueType::Length),
    ("board.thickness", ValueType::Length),
    ("board.extents", ValueType::Str),
    ("sheet.size", ValueType::Str),
    ("rules.min_resolved_spokes", ValueType::Int),
    ("stack.copper_finish", ValueType::Str),
    ("stack.via_plating", ValueType::Length),
    ("stack.symmetric", ValueType::Bool),
    ("fab.plated_edge", ValueType::Bool),
    ("fab.castellation", ValueType::Bool),
    ("fab.press_fit", ValueType::Bool),
    ("fab.edge_connector", ValueType::Str),
    ("fab.edge_bevel_deg", ValueType::OptAngle),
    ("dimension.unit", ValueType::Str),
    ("dimension.precision", ValueType::Int),
    ("dimension.prefix", ValueType::Str),
    ("dimension.suffix", ValueType::Str),
    ("dimension.arrow", ValueType::Str),
    ("dimension.arrow_size", ValueType::Length),
    ("dimension.text_size", ValueType::Length),
    ("dimension.text_offset", ValueType::Length),
    ("dimension.text_orientation", ValueType::Str),
    ("dimension.ext_offset", ValueType::Length),
    ("defaults.copper.line_width", ValueType::Length),
    ("defaults.copper.text_size", ValueType::Size),
    ("defaults.copper.text_thickness", ValueType::Length),
    ("defaults.copper.italic", ValueType::Bool),
    ("defaults.copper.keep_upright", ValueType::Bool),
    ("defaults.silk.line_width", ValueType::Length),
    ("defaults.silk.text_size", ValueType::Size),
    ("defaults.silk.text_thickness", ValueType::Length),
    ("defaults.silk.italic", ValueType::Bool),
    ("defaults.silk.keep_upright", ValueType::Bool),
    ("defaults.fab.line_width", ValueType::Length),
    ("defaults.fab.text_size", ValueType::Size),
    ("defaults.fab.text_thickness", ValueType::Length),
    ("defaults.fab.italic", ValueType::Bool),
    ("defaults.fab.keep_upright", ValueType::Bool),
    ("defaults.other.line_width", ValueType::Length),
    ("defaults.other.text_size", ValueType::Size),
    ("defaults.other.text_thickness", ValueType::Length),
    ("defaults.other.italic", ValueType::Bool),
    ("defaults.other.keep_upright", ValueType::Bool),
    ("defaults.courtyard.line_width", ValueType::Length),
    ("defaults.board_outline.line_width", ValueType::Length),
    ("defaults.zone.clearance", ValueType::Length),
    ("defaults.zone.min_width", ValueType::Length),
    ("defaults.zone.pad_connection", ValueType::Str),
    ("defaults.zone.thermal_gap", ValueType::Length),
    ("defaults.zone.thermal_bridge_width", ValueType::Length),
    ("defaults.zone.fill_mode", ValueType::Str),
    ("defaults.zone.hatch_width", ValueType::Length),
    ("defaults.zone.hatch_gap", ValueType::Length),
    ("defaults.zone.hatch_orientation", ValueType::Angle),
    ("defaults.zone.hatch_offset", ValueType::Point),
    ("zones.auto_refill", ValueType::Bool),
    ("teardrops.auto_update", ValueType::Bool),
];

/// Declared type of a reflected design setting.
pub fn setting_type(path: &str) -> Option<ValueType> {
    SETTINGS.iter().find(|(p, _)| *p == path).map(|(_, t)| *t)
}

/// Human-readable description of a value type, for error messages.
pub fn type_name(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Bool => "bool (true or false)",
        ValueType::Int => "integer",
        ValueType::Float => "number",
        ValueType::OptFloat => "number, or - for none",
        ValueType::Str => "text",
        ValueType::Length | ValueType::OptLength => "length (number with optional unit: mm, mil, in, um)",
        ValueType::Angle | ValueType::OptAngle => "angle in degrees",
        ValueType::Point => "point (two lengths separated by a space)",
        ValueType::Size => "size (two lengths separated by a space)",
        ValueType::Net => "net name",
        ValueType::Layer => "layer name",
        ValueType::Layers => "layer names separated by commas",
    }
}

/// Format an unknown-setting error listing all valid design settings.
pub fn unknown_setting(cmd: &str, name: &str) -> String {
    let valid: Vec<String> = SETTINGS.iter().map(|(p, ty)| format!("{p} [{}]", type_name(*ty))).collect();
    format!("{cmd}: unknown setting '{name}' (valid: {})", valid.join(", "))
}

fn connector_text(c: &EdgeConnector) -> &'static str {
    match c {
        EdgeConnector::Plain => "plain",
        EdgeConnector::Bevelled { .. } => "bevelled",
    }
}

fn connector_from(cmd: &str, text: &str, current: Option<&EdgeConnector>) -> Result<Option<EdgeConnector>, String> {
    Ok(match text {
        "none" => None,
        "plain" => Some(EdgeConnector::Plain),
        "bevelled" => Some(EdgeConnector::Bevelled {
            angle_deg: match current {
                Some(EdgeConnector::Bevelled { angle_deg }) => *angle_deg,
                _ => None,
            },
        }),
        _ => return Err(format!("{cmd}: fab.edge_connector: expected none, plain or bevelled, got '{text}'")),
    })
}

/// Read one reflected design setting from `b`. Returns `None` for unknown paths or unset `fab.*` flags.
pub fn setting_get(b: &Board, path: &str) -> Option<Value> {
    let r = &b.rules;
    match path {
        "fab.plated_edge" => return b.fab.plated_edge.map(Value::Bool),
        "fab.castellation" => return b.fab.castellation.map(Value::Bool),
        "fab.press_fit" => return b.fab.press_fit.map(Value::Bool),
        "fab.edge_connector" => return b.fab.edge_connector.as_ref().map(|c| Value::Str(connector_text(c).to_owned())),
        "fab.edge_bevel_deg" => {
            return match &b.fab.edge_connector {
                Some(EdgeConnector::Bevelled { angle_deg: Some(a) }) => Some(Value::OptAngle(Some(*a as f64))),
                _ => None,
            }
        }
        _ => {}
    }
    Some(match path {
        "stack.copper_finish" => Value::Str(b.stack.copper_finish.clone()),
        "stack.via_plating" => Value::Length(b.stack.via_plating),
        "stack.symmetric" => Value::Bool(b.stack.symmetric),
        "rules.clearance" => Value::Length(r.clearance),
        "rules.track_width" => Value::Length(r.track_width),
        "rules.via_size" => Value::Length(r.via_size),
        "rules.via_drill" => Value::Length(r.via_drill),
        "rules.min_track_width" => Value::Length(r.min_track_width),
        "rules.min_clearance" => Value::Length(r.min_clearance),
        "rules.min_via_diameter" => Value::Length(r.min_via_diameter),
        "rules.min_through_hole" => Value::Length(r.min_through_hole),
        "rules.min_hole_clearance" => Value::Length(r.min_hole_clearance),
        "rules.min_copper_edge_clearance" => Value::Length(r.min_copper_edge_clearance),
        "rules.min_hole_to_hole" => Value::Length(r.min_hole_to_hole),
        "rules.min_annular_ring" => Value::Length(r.min_annular_ring),
        "rules.pad_to_mask" => Value::Length(r.pad_to_mask),
        "rules.min_mask_web" => Value::Length(r.min_mask_web),
        "rules.mask_to_copper_clearance" => Value::Length(r.mask_to_copper_clearance),
        "rules.pad_to_paste" => Value::Length(r.pad_to_paste),
        "rules.pad_to_paste_ratio" => Value::Float(r.pad_to_paste_ratio),
        "rules.tent_vias_front" => Value::Bool(r.tent_vias_front),
        "rules.tent_vias_back" => Value::Bool(r.tent_vias_back),
        "rules.min_silk_clearance" => Value::Length(r.min_silk_clearance),
        "board.thickness" => Value::Length(b.stack.total_thickness()),
        "board.extents" => Value::Str(ticad_model::sheet::format_extents(b.extents)),
        "sheet.size" => Value::Str(b.sheet.format()),
        "rules.min_resolved_spokes" => Value::Int(i64::from(r.min_resolved_spokes)),
        "dimension.unit" => Value::Str(ticad_model::annot::dimension::unit_name(b.dim_defaults.unit).to_owned()),
        "dimension.precision" => Value::Int(ticad_model::annot::dimension::precision_int(b.dim_defaults.precision)),
        "dimension.prefix" => Value::Str(b.dim_defaults.prefix.clone()),
        "dimension.suffix" => Value::Str(b.dim_defaults.suffix.clone()),
        "dimension.arrow" => Value::Str(ticad_model::annot::dimstyle::arrow_name(b.dim_defaults.arrow).to_owned()),
        "dimension.arrow_size" => Value::Length(b.dim_defaults.arrow_size),
        "dimension.text_size" => Value::Length(b.dim_defaults.text_size),
        "dimension.text_offset" => Value::Length(b.dim_defaults.text_offset),
        "dimension.text_orientation" => Value::Str(ticad_model::annot::dimstyle::orientation_name(b.dim_defaults.text_orientation).to_owned()),
        "dimension.ext_offset" => Value::Length(b.dim_defaults.ext_offset),
        "defaults.courtyard.line_width" => Value::Length(b.text_graphic_defaults.courtyard_line_width),
        "defaults.board_outline.line_width" => Value::Length(b.text_graphic_defaults.board_outline_line_width),
        "zones.auto_refill" => Value::Bool(b.auto_refill),
        "teardrops.auto_update" => Value::Bool(!b.teardrop_update_off),
        p if p.starts_with("defaults.zone.") => return zone_defaults::zone_default_get(b, p),
        p if p.starts_with("defaults.") => return tg_default_get(b, p),
        _ => return None,
    })
}

fn tg_default_get(b: &Board, path: &str) -> Option<Value> {
    let rest = path.strip_prefix("defaults.")?;
    let (cls_name, field) = rest.split_once('.')?;
    let cls = match cls_name {
        "copper" => &b.text_graphic_defaults.copper,
        "silk" => &b.text_graphic_defaults.silk,
        "fab" => &b.text_graphic_defaults.fab,
        "other" => &b.text_graphic_defaults.other,
        _ => return None,
    };
    Some(match field {
        "line_width" => Value::Length(cls.line_width),
        "text_size" => Value::Size(cls.text_size.0, cls.text_size.1),
        "text_thickness" => Value::Length(cls.text_thickness),
        "italic" => Value::Bool(cls.italic),
        "keep_upright" => Value::Bool(cls.keep_upright),
        _ => return None,
    })
}

/// Parse text for a design setting value of type `ty`.
pub fn parse_design_value(ty: ValueType, text: &str) -> Result<Value, String> {
    let t = text.trim();
    let bad = || format!("expected {}, got '{t}'", type_name(ty));
    let absent = t.is_empty() || t == "-";
    let length = |s: &str| parse_length(s, LengthUnit::Mm).map_err(|e| e.to_string());
    let angle = |s: &str| parse_angle(s).map(|u| u as f64 / UDEG_PER_DEG as f64).map_err(|e| e.to_string());
    Ok(match ty {
        ValueType::Bool => match t {
            "true" | "yes" | "on" | "1" => Value::Bool(true),
            "false" | "no" | "off" | "0" => Value::Bool(false),
            _ => return Err(bad()),
        },
        ValueType::Int => Value::Int(t.parse::<i64>().map_err(|_| bad())?),
        ValueType::Float => Value::Float(t.parse::<f64>().ok().filter(|f| f.is_finite()).ok_or_else(bad)?),
        ValueType::OptFloat => {
            Value::OptFloat(if absent { None } else { Some(t.parse::<f64>().ok().filter(|f| f.is_finite()).ok_or_else(bad)?) })
        }
        ValueType::Str => Value::Str(text.to_owned()),
        ValueType::Length => Value::Length(length(t)?),
        ValueType::OptLength => Value::OptLength(if absent { None } else { Some(length(t)?) }),
        ValueType::Angle => Value::Angle(angle(t)?),
        ValueType::OptAngle => Value::OptAngle(if absent { None } else { Some(angle(t)?) }),
        ValueType::Point => {
            let parts: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
            let [x, y] = parts.as_slice() else { return Err(bad()) };
            Value::Point(Point::new(length(x)?, length(y)?))
        }
        ValueType::Size => {
            let parts: Vec<&str> = t.split_whitespace().collect();
            match parts.as_slice() {
                [one] => {
                    let n = length(one)?;
                    Value::Size(n, n)
                }
                [h, w] => Value::Size(length(h)?, length(w)?),
                _ => return Err(bad()),
            }
        }
        _ => return Err(format!("unsupported design setting type {:?}", ty)),
    })
}

/// Format a design setting value as text.
pub fn show_design_value(v: &Value) -> String {
    match v {
        Value::Bool(x) => x.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Str(s) => s.clone(),
        Value::Length(n) => mm(*n),
        Value::OptLength(o) => o.map_or("-".to_owned(), mm),
        Value::Angle(a) => a.to_string(),
        Value::OptAngle(o) => o.map_or("-".to_owned(), |a| a.to_string()),
        Value::OptFloat(o) => o.map_or("-".to_owned(), |f| f.to_string()),
        Value::Point(p) => format!("{} {}", mm(p.x), mm(p.y)),
        Value::Size(x, y) => format!("{} {}", mm(*x), mm(*y)),
        Value::Net(id) => format!("{}", id.0),
        Value::Layer(l) => l.name(),
        Value::Layers(s) => s.iter().map(|l| l.name()).collect::<Vec<_>>().join(","),
    }
}

/// Build the `Op`s for setting one or more reflected design settings on `b`.
pub fn plan_design_set(b: &Board, cmd: &str, list: &[(&str, String)]) -> Result<Vec<Op>, String> {
    let mut fab = b.fab.clone();
    let mut fab_touched = false;
    let mut bevel: Option<Option<f64>> = None;
    let mut ops = Vec::new();
    for (name, text) in list {
        let ty = setting_type(name).ok_or_else(|| unknown_setting(cmd, name))?;
        let value = parse_design_value(ty, text).map_err(|m| format!("{cmd}: {name}: {m}"))?;
        mask::validate_setting(cmd, name, &value)?;
        match (*name, &value) {
            ("fab.plated_edge", Value::Bool(v)) => fab.plated_edge = Some(*v),
            ("fab.castellation", Value::Bool(v)) => fab.castellation = Some(*v),
            ("fab.press_fit", Value::Bool(v)) => fab.press_fit = Some(*v),
            ("fab.edge_connector", Value::Str(t)) => fab.edge_connector = connector_from(cmd, t, fab.edge_connector.as_ref())?,
            ("fab.edge_bevel_deg", Value::OptAngle(a)) => bevel = Some(*a),
            _ => {
                ops.push(Op::SetSetting { path: (*name).to_owned(), value });
                continue;
            }
        }
        fab_touched = true;
    }
    if let Some(angle) = bevel {
        let Some(EdgeConnector::Bevelled { angle_deg }) = fab.edge_connector.as_mut() else {
            return Err(format!("{cmd}: fab.edge_bevel_deg needs fab.edge_connector=bevelled"));
        };
        *angle_deg = match angle {
            None => None,
            Some(a) if a.fract() == 0.0 && (0.0..=90.0).contains(&a) => Some(a as i64),
            Some(_) => return Err(format!("{cmd}: fab.edge_bevel_deg: the bevel angle is whole degrees from 0 to 90")),
        };
        fab_touched = true;
    }
    if fab_touched {
        ops.push(Op::SetBoardPart(BoardPart::Fab(fab)));
    }
    Ok(ops)
}

/// Parse `"X,Y"` or `"X Y"` in mm (with optional length units).
pub fn parse_xy(text: &str) -> Result<(Nm, Nm), String> {
    let parts: Vec<&str> = text
        .trim()
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 2 {
        return Err(format!("expected X,Y coordinates, got '{text}'"));
    }
    let x = parse_length(parts[0], LengthUnit::Mm).map_err(|e| e.to_string())?;
    let y = parse_length(parts[1], LengthUnit::Mm).map_err(|e| e.to_string())?;
    Ok((x, y))
}

impl Engine {
    /// Read one reflected design setting (`setup.get NAME`).
    pub fn setup_get(&self, name: &str) -> R<String> {
        let b = self.board()?;
        let v = setting_get(b, name).ok_or_else(|| EngineError(unknown_setting("setup.get", name)))?;
        Ok(show_design_value(&v))
    }

    /// Read all reflected design settings as `NAME=VALUE` lines (`setup.get` with no name).
    pub fn setup_list(&self) -> R<String> {
        let b = self.board()?;
        let lines: Vec<String> = SETTINGS
            .iter()
            .filter_map(|(p, _)| setting_get(b, p).map(|v| format!("{p}={}", show_design_value(&v))))
            .collect();
        Ok(lines.join("\n"))
    }

    /// Set one reflected design setting as one undoable commit (`setup.set NAME VALUE`).
    pub fn setup_set(&mut self, name: &str, value: &str) -> R<String> {
        let b = self.board()?;
        let ops = plan_design_set(b, "setup.set", &[(name, value.to_owned())]).map_err(EngineError)?;
        self.apply(ops)?;
        if name == "stack.symmetric"
            && let Some(note) = symmetry::symmetry_note(&self.board()?.stack)
        {
            return Ok(format!("{name} set ({note})"));
        }
        Ok(format!("{name} set"))
    }

    /// Set the drill or placement output origin (`setup.origin drill|placement X,Y`).
    pub fn setup_origin(&mut self, kind: &str, at: &str) -> R<String> {
        let pt = if let Some(pt) = ticad_model::guides::resolve_ref_point(self.board()?, at).map_err(EngineError)? {
            pt
        } else {
            let (x, y) = parse_xy(at).map_err(EngineError)?;
            Point { x, y }
        };
        let mut next: Origins = self.board()?.origins;
        match kind {
            "drill" => next.drill = pt,
            "placement" | "aux" => next.aux = pt,
            "absolute" => return Err(EngineError("the absolute origin is fixed and cannot be set".into())),
            _ => return Err(EngineError(format!("unknown origin '{kind}' (drill or placement)"))),
        }
        self.apply(vec![Op::SetBoardPart(BoardPart::Origins(next))])?;
        Ok(format!("{kind} origin set to {},{}", mm(pt.x), mm(pt.y)))
    }
}
