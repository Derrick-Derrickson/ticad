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
    let mut s = CommandSpec::new("draw.line", "Draw line");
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
            let Some(start) = parse_xy(p.str("start").unwrap_or_default().trim()) else {
                return Reply::error("start: expected 'x,y' in mm");
            };
            let Some(end) = parse_xy(p.str("end").unwrap_or_default().trim()) else {
                return Reply::error("end: expected 'x,y' in mm");
            };
            reply(e.draw_line(layer, start, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.arc", "Draw arc");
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
            let Some(start) = parse_xy(p.str("start").unwrap_or_default().trim()) else {
                return Reply::error("start: expected 'x,y' in mm");
            };
            let Some(mid) = parse_xy(p.str("mid").unwrap_or_default().trim()) else {
                return Reply::error("mid: expected 'x,y' in mm");
            };
            let Some(end) = parse_xy(p.str("end").unwrap_or_default().trim()) else {
                return Reply::error("end: expected 'x,y' in mm");
            };
            reply(e.draw_arc(layer, start, mid, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.circle", "Draw circle");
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
            let Some(center) = parse_xy(p.str("center").unwrap_or_default().trim()) else {
                return Reply::error("center: expected 'x,y' in mm");
            };
            let Some(radius_nm) = p.length("radius") else {
                return Reply::error("radius: expected a positive length in mm");
            };
            reply(e.draw_circle(layer, center, radius_nm as f64 / 1e6, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.rect", "Draw rectangle");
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
            let Some(start) = parse_xy(p.str("start").unwrap_or_default().trim()) else {
                return Reply::error("start: expected 'x,y' in mm");
            };
            let Some(end) = parse_xy(p.str("end").unwrap_or_default().trim()) else {
                return Reply::error("end: expected 'x,y' in mm");
            };
            reply(e.draw_rect(layer, start, end, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.polygon", "Draw polygon");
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
            let Some(points): Option<Vec<(f64, f64)>> =
                points_str.split_whitespace().map(parse_xy).collect()
            else {
                return Reply::error("points: expected 'x,y x,y ...' in mm");
            };
            reply(e.draw_polygon(layer, &points, p.length("width")))
        }),
    )?;

    let mut s = CommandSpec::new("draw.bezier", "Draw Bezier curve");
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
            let Some(start) = parse_xy(p.str("start").unwrap_or_default().trim()) else {
                return Reply::error("start: expected 'x,y' in mm");
            };
            let Some(ctrl1) = parse_xy(p.str("ctrl1").unwrap_or_default().trim()) else {
                return Reply::error("ctrl1: expected 'x,y' in mm");
            };
            let Some(ctrl2) = parse_xy(p.str("ctrl2").unwrap_or_default().trim()) else {
                return Reply::error("ctrl2: expected 'x,y' in mm");
            };
            let Some(end) = parse_xy(p.str("end").unwrap_or_default().trim()) else {
                return Reply::error("end: expected 'x,y' in mm");
            };
            reply(e.draw_bezier(layer, start, ctrl1, ctrl2, end, p.length("width")))
        }),
    )?;

    Ok(())
}
