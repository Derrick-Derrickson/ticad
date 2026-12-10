//! Internal cut-out and routed slot commands: `outline.cutout` and `outline.slot`
//! (T2.427, REQ_BRD_006, REQ_BRD_007).

use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::cutout::CutoutShape;
use ticad_engine::{Engine, Reply};

fn parse_nums(s: &str, expected: usize) -> Option<Vec<f64>> {
    let v: Option<Vec<f64>> = s.split(',').map(|x| x.trim().parse().ok()).collect();
    v.filter(|x| x.len() == expected)
}

fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let v = parse_nums(s, 2)?;
    Some((v[0], v[1]))
}

fn parse_xy_for(e: &Engine, s: &str, label: &str) -> Result<(f64, f64), String> {
    if let Ok(board) = e.board()
        && let Some(pt) = crate::guides::resolve_ref_point(board, s)?
    {
        return Ok((pt.x as f64 / 1_000_000.0, pt.y as f64 / 1_000_000.0));
    }
    parse_xy(s).ok_or_else(|| format!("{label}: expected 'x,y' in mm or 'ref:NAME'"))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("outline.cutout", "Add board cut-out");
    s.description = "Add a closed internal cut-out (rectangle, circle, or polygon) on Edge.Cuts inside an existing board body.".into();
    s.keywords = ["outline", "cutout", "hole", "edge", "board"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Board Outline/Cut-out".into());
    s.mcp_name = Some("outline_cutout".into());
    s.params = vec![
        ParamSpec::optional_keep("rect", ParamType::Text).doc("Rectangle 'x0,y0,x1,y1' in mm."),
        ParamSpec::optional_keep("circle", ParamType::Text).doc("Circle 'cx,cy,radius' in mm."),
        ParamSpec::optional_keep("points", ParamType::PointList).doc("Or a polygon [[x, y], ...] in mm."),
    ];
    s.example = Some("outline.cutout rect=120,110,125,115".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let rect = p.str("rect").unwrap_or_default().trim();
            let circle = p.str("circle").unwrap_or_default().trim();
            let points = p.str("points").unwrap_or_default().trim();
            let shape = if !points.is_empty() {
                let pts: Result<Vec<(f64, f64)>, String> =
                    points.split_whitespace().map(|tok| parse_xy_for(e, tok, "points")).collect();
                match pts {
                    Ok(v) => CutoutShape::Poly(v),
                    Err(msg) => return Reply::error(msg),
                }
            } else if !rect.is_empty() {
                match parse_nums(rect, 4) {
                    Some(r) => CutoutShape::Rect { x0: r[0], y0: r[1], x1: r[2], y1: r[3] },
                    None => return Reply::error("rect: expected 'x0,y0,x1,y1' in mm"),
                }
            } else if !circle.is_empty() {
                match parse_nums(circle, 3) {
                    Some(c) => CutoutShape::Circle { cx: c[0], cy: c[1], radius: c[2] },
                    None => return Reply::error("circle: expected 'cx,cy,radius' in mm"),
                }
            } else {
                return Reply::error("give rect=x0,y0,x1,y1, circle=cx,cy,radius, or points='x,y x,y ...'");
            };
            reply(e.add_cutout(shape))
        }),
    )?;

    let mut s = CommandSpec::new("outline.slot", "Add routed slot");
    s.description = "Add a plated or unplated routed slot from START to END with the given width.".into();
    s.keywords = ["outline", "slot", "routed", "plated", "unplated"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Board Outline/Slot".into());
    s.mcp_name = Some("outline_slot".into());
    s.params = vec![
        ParamSpec::required("start", ParamType::Text).doc("Start point 'x,y' in mm."),
        ParamSpec::required("end", ParamType::Text).doc("End point 'x,y' in mm."),
        ParamSpec::required("width", ParamType::Length).unit("mm").doc("Slot width in mm."),
        ParamSpec::required("plating", ParamType::Text).doc("Plating: 'plated' or 'unplated'."),
    ];
    s.example = Some("outline.slot 120,118 126,118 1.5 unplated".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let start = match parse_xy_for(e, p.str("start").unwrap_or_default().trim(), "start") {
                Ok(pt) => pt,
                Err(msg) => return Reply::error(msg),
            };
            let end = match parse_xy_for(e, p.str("end").unwrap_or_default().trim(), "end") {
                Ok(pt) => pt,
                Err(msg) => return Reply::error(msg),
            };
            let width_nm = match p.length("width") {
                Some(w) if w > 0 => w,
                _ => return Reply::error("width: expected a positive length in mm"),
            };
            let plated = match p.str("plating").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
                "plated" => true,
                "unplated" => false,
                other => return Reply::error(format!("plating '{other}': expected 'plated' or 'unplated'")),
            };
            reply(e.add_slot(start, end, width_nm, plated))
        }),
    )?;

    Ok(())
}
