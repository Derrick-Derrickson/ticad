//! Rectangular array command: `array.rect` (T2.441, REQ_BRD_162, REQ_BRD_163, REQ_BRD_164).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::array::{
    rectangular_array, ArrayMode, NumberingOptions, NumberingScheme, RectArrayOptions,
    MAX_ARRAY_CELLS,
};
use ticad_engine::command::Value;
use ticad_engine::EngineError;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::Point;

pub(super) fn parse_mode(raw: &str) -> Result<ArrayMode, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "duplicate" => Ok(ArrayMode::Duplicate),
        "arrange" => Ok(ArrayMode::Arrange),
        other => Err(EngineError(format!(
            "mode must be 'duplicate' or 'arrange', not '{other}'"
        ))),
    }
}

fn parse_scheme(raw: &str, mode: ArrayMode) -> Result<NumberingScheme, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" => Ok(match mode {
            ArrayMode::Duplicate => NumberingScheme::Continue,
            ArrayMode::Arrange => NumberingScheme::None,
        }),
        "none" => Ok(NumberingScheme::None),
        "continue" => Ok(NumberingScheme::Continue),
        "by_row" | "by-row" | "row" => Ok(NumberingScheme::ByRow),
        "by_column" | "by-column" | "col" | "column" => Ok(NumberingScheme::ByColumn),
        "alphanumeric" | "alpha" => Ok(NumberingScheme::Alphanumeric),
        other => Err(EngineError(format!(
            "numbering must be 'continue', 'by_row', 'by_column', 'alphanumeric', or 'none', not '{other}'"
        ))),
    }
}

pub(super) fn parse_point(raw: &str, default_unit: LengthUnit, label: &str) -> Result<Point, EngineError> {
    parse_point_on_board(None, raw, default_unit, label)
}

pub(super) fn parse_point_on_board(
    board: Option<&ticad_model::Board>,
    raw: &str,
    default_unit: LengthUnit,
    label: &str,
) -> Result<Point, EngineError> {
    let trimmed = raw.trim();
    if let Some(b) = board
        && let Some(pt) = crate::guides::resolve_ref_point(b, trimmed).map_err(EngineError)?
    {
        return Ok(pt);
    }
    let Some((x_str, y_str)) = trimmed.split_once(',') else {
        return Err(EngineError(format!(
            "invalid {label} '{trimmed}': expected X,Y in mm"
        )));
    };
    if y_str.contains(',') {
        return Err(EngineError(format!(
            "invalid {label} '{trimmed}': expected two values X,Y"
        )));
    }
    let x = parse_length(x_str.trim(), default_unit)
        .map_err(|e| EngineError(format!("invalid {label} X '{}': {e}", x_str.trim())))?;
    let y = parse_length(y_str.trim(), default_unit)
        .map_err(|e| EngineError(format!("invalid {label} Y '{}': {e}", y_str.trim())))?;
    Ok(Point::new(x, y))
}

fn parse_offset(raw: &str, default_unit: LengthUnit) -> Result<Point, EngineError> {
    if raw.trim().is_empty() {
        return Ok(Point::ZERO);
    }
    parse_point(raw, default_unit, "offset")
}

pub(super) fn non_neg_usize(v: i64, name: &str) -> Result<usize, EngineError> {
    usize::try_from(v).map_err(|_| EngineError(format!("{name} must be >= 0, got {v}")))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let units = r.units();
    let mut s = CommandSpec::new("array.rect", "Create Rectangular Array");
    s.description = "Duplicate or arrange the selected objects into a rectangular grid with optional stagger, offset, and renumbering.".into();
    s.keywords = vec![
        "array".into(),
        "grid".into(),
        "rectangular".into(),
        "duplicate".into(),
        "arrange".into(),
        "renumber".into(),
    ];
    s.menu = Some("Edit/Create Array…".into());
    s.mcp_name = Some("array_rect".into());
    s.example = Some("array.rect 2 2 5 5 items=U1".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("rows", ParamType::Int).doc("Number of rows (>= 1)."),
        ParamSpec::required("cols", ParamType::Int).doc("Number of columns (>= 1)."),
        ParamSpec::required("dx", ParamType::Length)
            .unit("mm")
            .doc("Horizontal column spacing in mm."),
        ParamSpec::required("dy", ParamType::Length)
            .unit("mm")
            .doc("Vertical row spacing in mm."),
        ParamSpec::optional("stagger", ParamType::Int, Value::Int(0))
            .doc("Stagger period in rows (0 or 1 for none, >= 2 to stagger every N rows)."),
        ParamSpec::optional("offset", ParamType::Text, Value::Text(String::new()))
            .doc("Optional X,Y offset in mm (e.g. 2.5,0): stagger offset when stagger >= 2, else grid origin offset."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("duplicate".into()))
            .doc("Array mode: 'duplicate' (default) or 'arrange'."),
        ParamSpec::optional("numbering", ParamType::Text, Value::Text(String::new()))
            .doc("Numbering scheme: 'continue', 'by_row', 'by_column', 'alphanumeric', or 'none' (default: 'continue' for duplicate, 'none' for arrange)."),
        ParamSpec::optional_keep("start", ParamType::Int)
            .doc("Optional starting number for numbering schemes (default 1, or continues from existing)."),
        ParamSpec::optional("step", ParamType::Int, Value::Int(1))
            .doc("Numbering step between consecutive items (default 1)."),
        ParamSpec::optional("skip_letters", ParamType::Text, Value::Text(String::new()))
            .doc("Letters to skip in the alphanumeric numbering scheme (e.g. IOQSXZ)."),
        ParamSpec::optional("renumber_pads", ParamType::Bool, Value::Bool(false))
            .doc("Also renumber pad numbers of arrayed footprints (default false)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let rows = non_neg_usize(p.int("rows").unwrap_or(0), "rows")?;
                let cols = non_neg_usize(p.int("cols").unwrap_or(0), "cols")?;
                if rows > 0
                    && cols > 0
                    && rows.checked_mul(cols).is_none_or(|c| c > MAX_ARRAY_CELLS)
                {
                    return Err(EngineError(format!(
                        "array size {rows}x{cols} exceeds maximum of {MAX_ARRAY_CELLS} cells"
                    )));
                }
                let dx = p.length("dx").unwrap_or(0);
                let dy = p.length("dy").unwrap_or(0);
                let stagger = non_neg_usize(p.int("stagger").unwrap_or(0), "stagger")?;
                let offset = parse_offset(p.str("offset").unwrap_or(""), units.get().unit)?;
                let mode = parse_mode(p.str("mode").unwrap_or(""))?;
                let scheme = parse_scheme(p.str("numbering").unwrap_or(""), mode)?;
                let start = match p.int("start") {
                    Some(v) => Some(non_neg_usize(v, "start")?),
                    None => None,
                };
                let step = non_neg_usize(p.int("step").unwrap_or(1), "step")?;
                let skip_letters = p.str("skip_letters").unwrap_or("").to_string();
                let renumber_pads = p.bool("renumber_pads").unwrap_or(false);
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;

                let opts = RectArrayOptions {
                    rows,
                    cols,
                    dx,
                    dy,
                    stagger,
                    offset,
                    mode,
                    numbering: NumberingOptions {
                        scheme,
                        start,
                        step,
                        skip_letters,
                        renumber_pads,
                    },
                };
                let snap = e.snapshot()?;
                let ops = rectangular_array(&snap, &uuids, &opts)?;
                let n = ops.len();
                e.apply(ops)?;
                let verb = match mode {
                    ArrayMode::Duplicate => "duplicated",
                    ArrayMode::Arrange => "arranged",
                };
                Ok(format!("{verb} {n} object(s) in {rows}x{cols} array"))
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
