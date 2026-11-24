//! Board and file family: open, save, info, new, outline, netlist import, rules reload.
//! Handlers only translate typed parameters and call the engine method; reply text is the engine's.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::path::{Path, PathBuf};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError, Outline, Reply};

fn reply(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}

fn text(p: &Params, name: &str) -> String {
    p.str(name).unwrap_or("").to_string()
}

/// Comma separated list; empty items are dropped.
fn list(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect()
}

fn numbers(s: &str) -> Option<Vec<f64>> {
    s.split(',').map(|x| x.trim().parse::<f64>().ok()).collect()
}

/// `rect` is `x0,y0,x1,y1`; `points` is `x,y;x,y;...` (mm). Points win over the rectangle, as in
/// the MCP tool. `None` when neither is given.
fn outline(rect: &str, radius: f64, points: &str) -> Result<Option<Outline>, String> {
    let usage = "give rect 'x0,y0,x1,y1' (with optional radius) or points 'x,y;x,y;...'";
    if !points.is_empty() {
        let pts: Option<Vec<(f64, f64)>> = points
            .split(';')
            .map(|q| numbers(q).filter(|v| v.len() == 2).map(|v| (v[0], v[1])))
            .collect();
        return pts.filter(|v| v.len() >= 3).map(|v| Some(Outline::Poly(v))).ok_or_else(|| usage.to_string());
    }
    if rect.is_empty() {
        return Ok(None);
    }
    match numbers(rect) {
        Some(r) if r.len() == 4 => Ok(Some(Outline::Rect { x0: r[0], y0: r[1], x1: r[2], y1: r[3], r: radius })),
        _ => Err(usage.to_string()),
    }
}

fn spec(id: &str, title: &str, desc: &str, params: Vec<ParamSpec>, tl: Option<&str>, mcp: Option<&str>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    s.params = params;
    s.tl_short = tl.map(Into::into);
    s.mcp_name = mcp.map(Into::into);
    s.example = Some(example.into());
    s
}

fn empty() -> Value {
    Value::Text(String::new())
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let path = || ParamSpec::required("path", ParamType::Text);
    r.register(
        spec("board.open", "Open board", "Open a KiCad .kicad_pcb board. Returns a summary (outline, layers, rules, unrouted count).", vec![path()], None, Some("board_open"), "board.open path=board.kicad_pcb"),
        Box::new(|e, p| reply(e.open(&PathBuf::from(text(p, "path"))))),
    )?;
    r.register(
        spec(
            "board.save",
            "Save board",
            "Save the board (KiCad format, lossless for untouched items).",
            vec![ParamSpec::optional("path", ParamType::Text, empty())],
            Some("save"),
            Some("board_save"),
            "board.save",
        ),
        Box::new(|e, p| {
            let path = text(p, "path");
            reply(e.save((!path.is_empty()).then(|| Path::new(&path))))
        }),
    )?;
    r.register(
        spec("board.info", "Board info", "Board summary: outline, copper stack, counts, design rules, netclasses, unrouted count.", vec![], Some("?i"), Some("board_info"), "board.info"),
        Box::new(|e, _| reply(e.info())),
    )?;
    r.register(
        spec(
            "board.new",
            "New board",
            "Create an empty board file (refuses to overwrite) and open it. planes is a comma list of plane layers; outline is 'x0,y0,x1,y1[,r]' in mm.",
            vec![
                path(),
                ParamSpec::optional("layers", ParamType::Int, Value::Int(2)),
                ParamSpec::optional("planes", ParamType::Text, empty()),
                ParamSpec::optional("outline", ParamType::Text, empty()),
            ],
            None,
            None,
            "board.new path=new.kicad_pcb layers=4 planes=In1.Cu,In2.Cu",
        ),
        Box::new(|e, p| {
            let o = text(p, "outline");
            let mut v: Vec<&str> = o.split(',').collect();
            let radius = if v.len() == 5 { v.pop().and_then(|x| x.trim().trim_start_matches('r').parse().ok()) } else { None };
            let o = match outline(&v.join(","), radius.unwrap_or(0.0), "") {
                Ok(o) => o,
                Err(m) => return Reply::error(m),
            };
            let layers = p.int("layers").unwrap_or(2).max(0) as usize;
            reply(e.new_board(Path::new(&text(p, "path")), layers, &list(&text(p, "planes")), o))
        }),
    )?;
    r.register(
        spec(
            "board.outline",
            "Set board outline",
            "Set the board outline (Edge.Cuts): a rectangle 'x0,y0,x1,y1' mm with optional corner radius, or a polygon points 'x,y;x,y;...'. Replaces the old outline; clears undo history.",
            vec![
                ParamSpec::optional("rect", ParamType::Text, empty()),
                ParamSpec::optional("radius", ParamType::Num, Value::Num(0.0)),
                ParamSpec::optional("points", ParamType::Text, empty()),
            ],
            Some("outline"),
            Some("board_outline"),
            "board.outline rect=0,0,50,30 radius=2",
        ),
        Box::new(|e, p| match outline(&text(p, "rect"), p.num("radius").unwrap_or(0.0), &text(p, "points")) {
            Ok(Some(o)) => reply(e.set_outline(o)),
            Ok(None) => Reply::error("give rect [x0,y0,x1,y1] (with optional radius) or points [[x,y],...]"),
            Err(m) => Reply::error(m),
        }),
    )?;
    r.register(
        spec(
            "netlist.import",
            "Import netlist",
            "Update the board from a KiCad-format netlist (.net): adds footprints the board lacks (from `libs`, a comma list of folders, the board's folder and KiCad's libraries), sets every pad net, and checks netlist pins against footprint pads.",
            vec![path(), ParamSpec::optional("libs", ParamType::Text, empty())],
            Some("netlist"),
            Some("netlist_import"),
            "netlist.import path=board.net",
        ),
        Box::new(|e, p| {
            let libs: Vec<PathBuf> = list(&text(p, "libs")).into_iter().map(Into::into).collect();
            reply(e.import_netlist_with(Path::new(&text(p, "path")), &libs))
        }),
    )?;
    r.register(
        spec("rules.reload", "Reload rules", "Re-read the project rules (netclasses in .kicad_pro, custom rules in .kicad_dru).", vec![], None, None, "rules.reload"),
        Box::new(|e: &mut Engine, _| reply(e.reload_rules())),
    )
}
