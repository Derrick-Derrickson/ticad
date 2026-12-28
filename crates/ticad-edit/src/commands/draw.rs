//! Graphic primitive drawing commands: `draw.line`, `draw.arc`, `draw.circle`, `draw.rect`,
//! `draw.polygon`, and `draw.bezier` (T2.425, REQ_BRD_001).

use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};

fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let mut parts = s.split(',').map(|x| x.trim().parse::<f64>().ok());
    let x = parts.next()??;
    let y = parts.next()??;
    if parts.next().is_some() {
        return None;
    }
    Some((x, y))
}

pub(crate) fn parse_xy_for(e: &Engine, s: &str, label: &str) -> Result<(f64, f64), String> {
    if let Ok(board) = e.board()
        && let Some(pt) = crate::guides::resolve_ref_point(board, s)?
    {
        return Ok((ticad_model::to_mm(pt.x), ticad_model::to_mm(pt.y)));
    }
    parse_xy(s).ok_or_else(|| format!("{label}: expected 'x,y' in mm or 'ref:NAME'"))
}

fn layer_param() -> ParamSpec {
    ParamSpec::required("layer", ParamType::Text)
        .doc("Layer name (e.g. Edge.Cuts, F.SilkS, Dwgs.User).")
}

fn width_param() -> ParamSpec {
    ParamSpec::optional_keep("width", ParamType::Length)
        .unit("mm")
        .doc("Stroke width in mm (defaults to the layer-class default).")
}

fn point_param(name: &str, doc: &str) -> ParamSpec {
    ParamSpec::required(name, ParamType::Text).doc(doc)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("draw.line", "Draw Line");
    s.description = "Draw a straight graphic line on any layer.".into();
    s.keywords = ["draw", "line", "segment", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Line".into());
    s.params = vec![
        layer_param(),
        point_param("start", "Start point 'x,y' in mm."),
        point_param("end", "End point 'x,y' in mm."),
        width_param(),
    ];
    s.example = Some("draw.line Dwgs.User 0,0 10,0".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let start = match parse_xy_for(e, p.str("start").unwrap_or_default().trim(), "start") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let end = match parse_xy_for(e, p.str("end").unwrap_or_default().trim(), "end") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            reply(e.draw_line(layer, start, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.arc", "Draw Arc");
    s.description = "Draw a circular graphic arc through start, mid, and end points on any layer.".into();
    s.keywords = ["draw", "arc", "curve", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Arc".into());
    s.params = vec![
        layer_param(),
        point_param("start", "Arc start point 'x,y' in mm."),
        point_param("mid", "Point on the arc 'x,y' in mm."),
        point_param("end", "Arc end point 'x,y' in mm."),
        width_param(),
    ];
    s.example = Some("draw.arc Dwgs.User 0,0 5,5 10,0".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let start = match parse_xy_for(e, p.str("start").unwrap_or_default().trim(), "start") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let mid = match parse_xy_for(e, p.str("mid").unwrap_or_default().trim(), "mid") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let end = match parse_xy_for(e, p.str("end").unwrap_or_default().trim(), "end") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            reply(e.draw_arc(layer, start, mid, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.circle", "Draw Circle");
    s.description = "Draw a graphic circle on any layer.".into();
    s.keywords = ["draw", "circle", "ring", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Circle".into());
    s.params = vec![
        layer_param(),
        point_param("center", "Center point 'x,y' in mm."),
        ParamSpec::required("radius", ParamType::Length)
            .unit("mm")
            .doc("Circle radius in mm."),
        width_param(),
    ];
    s.example = Some("draw.circle Dwgs.User 10,10 5".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let center = match parse_xy_for(e, p.str("center").unwrap_or_default().trim(), "center") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let Some(radius_nm) = p.length("radius") else {
                return Reply::error("radius: expected a positive length in mm");
            };
            reply(e.draw_circle(layer, center, radius_nm as f64 / 1e6, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.rect", "Draw Rectangle");
    s.description = "Draw a graphic rectangle on any layer.".into();
    s.keywords = ["draw", "rect", "rectangle", "box", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Rectangle".into());
    s.params = vec![
        layer_param(),
        point_param("start", "First corner 'x,y' in mm."),
        point_param("end", "Opposite corner 'x,y' in mm."),
        width_param(),
    ];
    s.example = Some("draw.rect Dwgs.User 0,0 20,10".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let start = match parse_xy_for(e, p.str("start").unwrap_or_default().trim(), "start") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let end = match parse_xy_for(e, p.str("end").unwrap_or_default().trim(), "end") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            reply(e.draw_rect(layer, start, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.polygon", "Draw Polygon");
    s.description = "Draw a closed graphic polygon on any layer.".into();
    s.keywords = ["draw", "polygon", "poly", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Polygon".into());
    s.params = vec![
        layer_param(),
        ParamSpec::required("points", ParamType::PointList)
            .doc("Polygon vertices [[x, y], ...] in mm."),
        width_param(),
    ];
    s.example = Some("draw.polygon Dwgs.User \"0,0 10,0 10,10\"".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let points_str = p.str("points").unwrap_or_default().trim();
            let points: Vec<(f64, f64)> = match points_str
                .split_whitespace()
                .map(|tok| parse_xy_for(e, tok, "points"))
                .collect::<Result<Vec<_>, _>>()
            {
                Ok(pts) => pts,
                Err(msg) => return Reply::error(msg),
            };
            reply(e.draw_polygon(layer, &points, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.bezier", "Draw Bezier Curve");
    s.description = "Draw a cubic Bezier curve on any layer.".into();
    s.keywords = ["draw", "bezier", "curve", "spline", "outline", "graphic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Draw/Bezier".into());
    s.params = vec![
        layer_param(),
        point_param("start", "Start point 'x,y' in mm."),
        point_param("ctrl1", "First control point 'x,y' in mm."),
        point_param("ctrl2", "Second control point 'x,y' in mm."),
        point_param("end", "End point 'x,y' in mm."),
        width_param(),
    ];
    s.example = Some("draw.bezier Dwgs.User 0,0 0,10 10,10 10,0".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let start = match parse_xy_for(e, p.str("start").unwrap_or_default().trim(), "start") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let ctrl1 = match parse_xy_for(e, p.str("ctrl1").unwrap_or_default().trim(), "ctrl1") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let ctrl2 = match parse_xy_for(e, p.str("ctrl2").unwrap_or_default().trim(), "ctrl2") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            let end = match parse_xy_for(e, p.str("end").unwrap_or_default().trim(), "end") {
                Ok(v) => v,
                Err(msg) => return Reply::error(msg),
            };
            reply(e.draw_bezier(layer, start, ctrl1, ctrl2, end, p.length("width")))
        }),
    )?;

    Ok(())
}
