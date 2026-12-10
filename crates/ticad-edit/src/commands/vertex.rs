//! Vertex and edge editing commands for polygon-like objects:
//! `vertex.move`, `vertex.add`, `vertex.delete`, `edge.move`, `edge.to_arc`
//! (T2.430, REQ_BRD_004, REQ_RTE_126).

use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::{Engine, Reply};

fn parse_xy(s: &str, name: &str) -> Result<(f64, f64), Reply> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(Reply::error(format!("{name}: expected 'x,y' in mm")));
    }
    let x = parts[0]
        .parse::<f64>()
        .map_err(|_| Reply::error(format!("{name}: invalid x coordinate '{}'", parts[0])))?;
    let y = parts[1]
        .parse::<f64>()
        .map_err(|_| Reply::error(format!("{name}: invalid y coordinate '{}'", parts[1])))?;
    if !x.is_finite() || !y.is_finite() {
        return Err(Reply::error(format!("{name}: coordinates must be finite")));
    }
    Ok((x, y))
}

fn parse_point_for(e: &Engine, s: &str, name: &str) -> Result<(f64, f64), Reply> {
    if let Ok(board) = e.board()
        && let Some(pt) = crate::guides::resolve_ref_point(board, s).map_err(Reply::error)?
    {
        return Ok((pt.x as f64 / 1_000_000.0, pt.y as f64 / 1_000_000.0));
    }
    parse_xy(s, name)
}

fn parse_index(v: Option<i64>, name: &str) -> Result<usize, Reply> {
    match v {
        Some(i) if i >= 0 => Ok(i as usize),
        Some(_) => Err(Reply::error(format!("{name}: must be non-negative"))),
        None => Err(Reply::error(format!("{name}: expected an integer index"))),
    }
}

const INDEX_DOC: &str = "0-based vertex index; v[0] is the start of the first Edge.Cuts graphic in storage order (following its direction), TL of a rect (TL, TR, BR, BL), or the first stored point of a zone/poly.";
const EDGE_DOC: &str = "0-based edge index (edge i runs v[i] to v[(i+1)%N]); v[0] is the start of the first Edge.Cuts graphic in storage order (following its direction), TL of a rect (TL, TR, BR, BL), or the first stored point of a zone/poly.";

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("vertex.move", "Move polygon vertex");
    s.description = "Move vertex INDEX of ITEM (outline, zone, rule area, or graphic polygon) to X,Y mm, preserving ring order from v[0] (first outline graphic start, rect TL, or first stored point).".into();
    s.keywords = ["vertex", "move", "outline", "zone", "polygon"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Vertex/Move".into());
    s.mcp_name = Some("vertex_move".into());
    s.params = vec![
        ParamSpec::required("item", ParamType::Text).doc("Target item: 'outline', UUID, UUID prefix, or zone name."),
        ParamSpec::required("index", ParamType::Int).doc(INDEX_DOC),
        ParamSpec::required("at", ParamType::Text).doc("New vertex position 'x,y' in mm."),
    ];
    s.example = Some("vertex.move outline 0 5,5".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let item = p.str("item").unwrap_or_default();
            let index = match parse_index(p.int("index"), "index") {
                Ok(i) => i,
                Err(r) => return r,
            };
            let pos = match parse_point_for(e, p.str("at").unwrap_or_default(), "at") {
                Ok(pt) => pt,
                Err(r) => return r,
            };
            reply(e.vertex_move(item, index, pos))
        }),
    )?;

    let mut s = CommandSpec::new("vertex.add", "Add polygon vertex");
    s.description = "Insert a new vertex at X,Y mm on EDGE of ITEM (outline, zone, rule area, or graphic polygon), where edge i runs v[i] to v[(i+1)%N] from v[0] (first outline graphic start, rect TL, or first stored point).".into();
    s.keywords = ["vertex", "add", "insert", "outline", "zone", "polygon"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Vertex/Add".into());
    s.mcp_name = Some("vertex_add".into());
    s.params = vec![
        ParamSpec::required("item", ParamType::Text).doc("Target item: 'outline', UUID, UUID prefix, or zone name."),
        ParamSpec::required("edge", ParamType::Int).doc(EDGE_DOC),
        ParamSpec::required("at", ParamType::Text).doc("New vertex position 'x,y' in mm."),
    ];
    s.example = Some("vertex.add outline 0 10,-2".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let item = p.str("item").unwrap_or_default();
            let edge = match parse_index(p.int("edge"), "edge") {
                Ok(i) => i,
                Err(r) => return r,
            };
            let pos = match parse_point_for(e, p.str("at").unwrap_or_default(), "at") {
                Ok(pt) => pt,
                Err(r) => return r,
            };
            reply(e.vertex_add(item, edge, pos))
        }),
    )?;

    let mut s = CommandSpec::new("vertex.delete", "Delete polygon vertex");
    s.description = "Delete vertex INDEX of ITEM (refused below 3 vertices or adjacent to an arc), preserving ring order from v[0] (first outline graphic start, rect TL, or first stored point).".into();
    s.keywords = ["vertex", "delete", "remove", "outline", "zone", "polygon"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Vertex/Delete".into());
    s.mcp_name = Some("vertex_delete".into());
    s.params = vec![
        ParamSpec::required("item", ParamType::Text).doc("Target item: 'outline', UUID, UUID prefix, or zone name."),
        ParamSpec::required("index", ParamType::Int).doc(INDEX_DOC),
    ];
    s.example = Some("vertex.delete outline 1".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let item = p.str("item").unwrap_or_default();
            let index = match parse_index(p.int("index"), "index") {
                Ok(i) => i,
                Err(r) => return r,
            };
            reply(e.vertex_delete(item, index))
        }),
    )?;

    let mut s = CommandSpec::new("edge.move", "Move polygon edge");
    s.description = "Translate both endpoints of EDGE of ITEM by DX,DY mm, where edge i runs v[i] to v[(i+1)%N] from v[0] (first outline graphic start, rect TL, or first stored point).".into();
    s.keywords = ["edge", "move", "translate", "outline", "zone", "polygon"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Edge/Move".into());
    s.mcp_name = Some("edge_move".into());
    s.params = vec![
        ParamSpec::required("item", ParamType::Text).doc("Target item: 'outline', UUID, UUID prefix, or zone name."),
        ParamSpec::required("edge", ParamType::Int).doc(EDGE_DOC),
        ParamSpec::required("delta", ParamType::Text).doc("Translation offset 'dx,dy' in mm."),
    ];
    s.example = Some("edge.move outline 0 0,-2".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let item = p.str("item").unwrap_or_default();
            let edge = match parse_index(p.int("edge"), "edge") {
                Ok(i) => i,
                Err(r) => return r,
            };
            let delta = match parse_xy(p.str("delta").unwrap_or_default(), "delta") {
                Ok(pt) => pt,
                Err(r) => return r,
            };
            reply(e.edge_move(item, edge, delta))
        }),
    )?;

    let mut s = CommandSpec::new("edge.to_arc", "Convert edge to arc");
    s.description = "Convert EDGE of ITEM into a circular arc with sagitta HEIGHT mm (0 straightens an outline arc), where edge i runs v[i] to v[(i+1)%N] from v[0] (first outline graphic start, rect TL, or first stored point).".into();
    s.keywords = ["edge", "arc", "curve", "outline", "zone", "polygon"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Edge/To Arc".into());
    s.mcp_name = Some("edge_to_arc".into());
    s.params = vec![
        ParamSpec::required("item", ParamType::Text).doc("Target item: 'outline', UUID, UUID prefix, or zone name."),
        ParamSpec::required("edge", ParamType::Int).doc(EDGE_DOC),
        ParamSpec::required("height", ParamType::Length).unit("mm").doc("Arc sagitta height in mm."),
    ];
    s.example = Some("edge.to_arc outline 0 2.0".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let item = p.str("item").unwrap_or_default();
            let edge = match parse_index(p.int("edge"), "edge") {
                Ok(i) => i,
                Err(r) => return r,
            };
            let height_nm = match p.length("height") {
                Some(h) => h,
                None => return Reply::error("height: expected a length in mm"),
            };
            reply(e.edge_to_arc(item, edge, height_nm))
        }),
    )?;

    Ok(())
}
