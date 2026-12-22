//! Component arrangement command: `place.arrange` (T3.022, REQ_BRD_124, REQ_BRD_125, REQ_BRD_126).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::place_auto::pack::{
    arrange_components, parse_arrange_group_by, ArrangeOptions, ArrangeTarget,
};
use ticad_engine::{EngineError, Reply};
use ticad_model::units::{Nm, Point, Rect};

fn mm_to_nm(mm: f64) -> Nm {
    (mm * 1_000_000.0).round() as Nm
}

fn parse_rect_mm(raw: &str) -> Result<Rect, EngineError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(EngineError(
            "target=rect requires rect=x0,y0,x1,y1 in mm".into(),
        ));
    }
    let vals: Vec<f64> = raw
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| EngineError("rect: expected x0,y0,x1,y1 in mm".into()))?;
    if vals.len() != 4 || vals.iter().any(|v| !v.is_finite()) {
        return Err(EngineError("rect: expected x0,y0,x1,y1 in mm".into()));
    }
    Ok(Rect::from_points(
        Point::new(mm_to_nm(vals[0]), mm_to_nm(vals[1])),
        Point::new(mm_to_nm(vals[2]), mm_to_nm(vals[3])),
    ))
}

fn parse_target(raw: &str, rect_raw: &str) -> Result<ArrangeTarget, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "rect" | "rectangle" => Ok(ArrangeTarget::Rect(parse_rect_mm(rect_raw)?)),
        "room" => Ok(ArrangeTarget::Room),
        "outside" => Ok(ArrangeTarget::Outside),
        other => Err(EngineError(format!(
            "target must be 'rect', 'room', or 'outside', not '{other}'"
        ))),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new("place.arrange", "Arrange Components");
    s.description = "Arrange selected components compactly inside a rectangle, inside their assigned room, or outside the board outline.".into();
    s.keywords = vec![
        "arrange".into(),
        "pack".into(),
        "place".into(),
        "room".into(),
        "rectangle".into(),
        "outside".into(),
    ];
    s.menu = Some("Place/Arrange Components".into());
    s.mcp_name = Some("place_arrange".into());
    s.example = Some("place.arrange target=outside items=R1,R2".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("Target region: 'rect', 'room', or 'outside'."),
        ParamSpec::optional_keep("rect", ParamType::NumList)
            .doc("Rectangle [x0, y0, x1, y1] in mm (required when target=rect)."),
        ParamSpec::optional("spacing", ParamType::Length, Value::Length(1_000_000))
            .unit("mm")
            .doc("Minimum gap between component courtyards (default 1 mm)."),
        ParamSpec::optional("group_by", ParamType::Text, Value::Text("auto".into()))
            .doc("Grouping key: 'auto', 'sheet', 'room', 'value', or 'none'."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional comma- or space-separated footprint references or UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let target_raw = p.str("target").unwrap_or("");
                let rect_raw = p.str("rect").unwrap_or("");
                let target = parse_target(target_raw, rect_raw)?;
                let spacing = p.length("spacing").unwrap_or(1_000_000);
                let group_by = parse_arrange_group_by(p.str("group_by").unwrap_or("auto"))?;
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;
                let snap = e.snapshot()?;
                let outcome = arrange_components(
                    &snap,
                    &uuids,
                    ArrangeOptions {
                        target,
                        spacing,
                        group_by,
                    },
                )?;
                let msg = outcome.describe();
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    // place.density_map
    let mut dm = CommandSpec::new("place.density_map", "Placement Density Map");
    dm.description =
        "Return the placement density or connection congestion grid as text for agents.".into();
    dm.keywords = vec![
        "density".into(),
        "congestion".into(),
        "heatmap".into(),
        "place".into(),
        "ratsnest".into(),
    ];
    dm.menu = Some("Place/Density Map".into());
    dm.mcp_name = Some("place_density_map".into());
    dm.example = Some("place.density_map mode=congestion".into());
    dm.read_only = true;
    dm.params = vec![
        ParamSpec::optional("mode", ParamType::Text, Value::Text("placement".into()))
            .doc("Map mode: 'placement' (default) or 'congestion'."),
    ];
    r.register(
        dm,
        Box::new(|e, p| {
            use ticad_engine::place_auto::density::DensityMode;
            let raw = p.str("mode").unwrap_or("placement");
            let mode = match DensityMode::parse(raw) {
                Some(DensityMode::Off) | None => {
                    return Reply::error(format!(
                        "place.density_map: mode must be 'placement' or 'congestion', got '{raw}'"
                    ));
                }
                Some(m) => m,
            };
            match e.density_map() {
                Ok(maps) => match maps.for_mode(mode) {
                    Some(grid) => Reply::text(grid.format_text()),
                    None => Reply::error("place.density_map: no grid for mode"),
                },
                Err(err) => Reply::error(format!("place.density_map: {err}")),
            }
        }),
    )?;

    Ok(())
}
