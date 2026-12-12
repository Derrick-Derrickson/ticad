//! Query and view family: `query.footprints`, `query.footprint`, `query.net`, `query.unrouted`,
//! `query.probe`, `query.placement_score`, `query.layers` and `view.render`. All are read-only:
//! they make no commit. Today's names are aliases; tl short forms and MCP names are recorded.
//!
//! Defaults: `query.footprints` limit is 100 and `query.unrouted` limit is 50, as v0.2.0's MCP
//! tools publish them. Where tl differs, the short form passes its own limit explicitly (`?f`
//! sends 200, `?u` sends its count), so tl replies do not change.

use crate::params::{ParamSpec, ParamType as T};
use crate::registry::{CommandSpec, Handler, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::{LayerId, Point, Rect};
use ticad_render::{LayerFilter, ViewRequest};

/// Small builder so each spec reads as a list of facts rather than seven positional arguments.
struct Q(CommandSpec);

impl Q {
    fn new(id: &str, title: &str, desc: &str) -> Q {
        let mut s = CommandSpec::new(id, title);
        s.description = desc.into();
        s.read_only = true;
        Q(s)
    }
    fn alias(mut self, a: &str) -> Q {
        self.0.aliases.push(a.into());
        self
    }
    fn tl(mut self, short: &str) -> Q {
        self.0.tl_short = Some(short.into());
        self
    }
    fn mcp(mut self, name: &str) -> Q {
        self.0.mcp_name = Some(name.into());
        self
    }
    fn keywords(mut self, k: &[&str]) -> Q {
        self.0.keywords = k.iter().map(|k| k.to_string()).collect();
        self
    }
    fn menu(mut self, m: &str) -> Q {
        self.0.menu = Some(m.into());
        self
    }
    fn example(mut self, x: &str) -> Q {
        self.0.example = Some(x.into());
        self
    }
    fn params(mut self, p: Vec<ParamSpec>) -> Q {
        self.0.params = p;
        self
    }
}

fn text_opt(name: &str) -> ParamSpec {
    ParamSpec::optional(name, T::Text, Value::Text(String::new()))
}

fn text(r: Result<String, EngineError>) -> Reply {
    r.map_or_else(|e| Reply::error(e.0), Reply::text)
}

/// An optional text parameter: empty means not given.
fn opt(s: &str) -> Option<&str> {
    Some(s).filter(|s| !s.is_empty())
}

/// An optional length parameter in mm; `None` when it was not given.
fn mm(p: &Params, name: &str) -> Option<f64> {
    p.length(name).map(ticad_model::to_mm)
}

fn layer_filter(e: &Engine, s: &str) -> Result<LayerFilter, EngineError> {
    Ok(match s {
        "" | "default" => LayerFilter::Default,
        "copper" | "cu" => LayerFilter::Copper,
        "all" => LayerFilter::All,
        list => LayerFilter::Only(list.split(',').map(|l| e.layer(l.trim())).collect::<Result<_, _>>()?),
    })
}

fn layer_param(e: &Engine, name: &str, p: &Params) -> Result<Option<LayerId>, EngineError> {
    opt(p.str(name).unwrap()).map(|l| e.layer(l)).transpose()
}

/// The rectangle a `fit` argument names: board, ref:U3, pad:U3.7 or net:GND.
fn fit_rect(e: &Engine, f: &str) -> Result<Rect, EngineError> {
    use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
    let b = e.board()?;
    let bad = || EngineError(format!("bad fit '{f}' (board | ref:U3 | net:GND | pad:U3.7)"));
    if f == "board" {
        return Ok(b.bbox());
    }
    let (k, v) = f.split_once(':').ok_or_else(bad)?;
    let mut r = Rect::EMPTY;
    match k {
        "ref" => {
            let fp = b.footprint(v).ok_or_else(bad)?;
            for p in &fp.pads {
                r = r.union(&pad_bbox(p));
            }
            for g in &fp.graphics {
                r = r.union(&graphic_bbox(g));
            }
        }
        "pad" => {
            let (fi, pi) = b.find_pad(v).ok_or_else(bad)?;
            r = pad_bbox(&b.footprints[fi].pads[pi]).inflate(1_000_000);
        }
        "net" => {
            let id = b.net(v).ok_or_else(bad)?;
            for fp in &b.footprints {
                for p in fp.pads.iter().filter(|p| p.net == id) {
                    r = r.union(&pad_bbox(p));
                }
            }
            for t in b.tracks.iter().filter(|t| t.net == id) {
                r = r.union(&track_bbox(t));
            }
        }
        _ => return Err(bad()),
    }
    if r.is_empty() { Err(bad()) } else { Ok(r) }
}

fn view(e: &mut Engine, p: &Params) -> Result<Reply, EngineError> {
    let layers = layer_filter(e, p.str("layers").unwrap())?;
    let active = layer_param(e, "active", p)?;
    let hl = match opt(p.str("highlight_net").unwrap()) {
        Some(n) => Some(e.board()?.net(n).ok_or_else(|| EngineError(format!("no net '{n}'")))?.0),
        None => None,
    };
    let (x, y, w, h) = (mm(p, "x"), mm(p, "y"), mm(p, "width"), mm(p, "height"));
    let (mut center_mm, mut size_mm) = (x.zip(y), w.map(|w| (w, h.unwrap_or(w))));
    if let Some(f) = opt(p.str("fit").unwrap()) {
        // Same as today's `fit`: the fitted rectangle plus 1 mm, overriding centre and size.
        let r = fit_rect(e, f)?;
        center_mm = Some((ticad_model::to_mm(r.center().x), ticad_model::to_mm(r.center().y)));
        size_mm = Some((ticad_model::to_mm(r.width()) + 1.0, ticad_model::to_mm(r.height()) + 1.0));
    }
    let req = ViewRequest {
        center_mm,
        size_mm,
        tokens: p.int("tokens").filter(|t| *t > 0).map(|t| t as u32),
        px: None,
        layers,
        active,
        highlight_net: hl,
        grid: p.bool("grid").unwrap(),
        heat: p.bool("heat").unwrap(),
        labels: p.bool("labels").unwrap(),
    };
    e.view(&req, &[])
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut add = |q: Q, h: Handler| r.register(q.0, h);
    add(
        Q::new("query.footprints", "List Footprints", "List footprints (ref, value, position, rotation and side), optionally filtered by reference, value or library ID substring.")
            .alias("footprints")
            .tl("?f")
            .mcp("footprints")
            .keywords(&["footprints", "parts", "components", "list", "find"])
            .menu("Tools/Query")
            .example("query.footprints filter=U limit=20")
            .params(vec![
                text_opt("filter").doc("Substring of the reference, value or library ID to keep; omit to list every footprint."),
                ParamSpec::optional("limit", T::Int, Value::Int(100)).doc("Most footprints listed (default 100)."),
            ]),
        Box::new(|e, p| text(e.footprints(opt(p.str("filter").unwrap()), p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.footprint", "Footprint Details", "Show one footprint with every pad's absolute position, layers and net.")
            .alias("footprint")
            .tl("?fp")
            .mcp("footprint")
            .keywords(&["footprint", "pads", "part", "details"])
            .menu("Tools/Query")
            .example("query.footprint U3")
            .params(vec![ParamSpec::required("reference", T::Text).doc("Reference designator, e.g. \"U3\".")]),
        Box::new(|e, p| text(e.footprint(p.str("reference").unwrap()))),
    )?;
    add(
        Q::new("query.net", "Net Details", "Show a net's class, rules, pads, tracks, vias and unrouted connections.")
            .alias("net")
            .tl("?n")
            .mcp("net")
            .keywords(&["net", "signal", "connections", "details"])
            .menu("Tools/Query")
            .example("query.net GND")
            .params(vec![ParamSpec::required("net", T::Text).doc("Net name exactly as on the board, e.g. \"GND\" or \"/CH1/OUT\".")]),
        Box::new(|e, p| text(e.net(p.str("net").unwrap()))),
    )?;
    add(
        Q::new("query.unrouted", "Unrouted Connections", "List unrouted connections (the ratsnest), shortest first per net.")
            .alias("unrouted")
            .tl("?u")
            .mcp("unrouted")
            .keywords(&["unrouted", "ratsnest", "airwires", "connections"])
            .menu("Tools/Query")
            .example("query.unrouted limit=30")
            .params(vec![ParamSpec::optional("limit", T::Int, Value::Int(50)).doc("Most connections listed (default 50), shortest first per net.")]),
        Box::new(|e, p| text(e.unrouted(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.probe", "Probe Point", "Report what copper and courtyards are at a point, as text with no image.")
            .alias("probe")
            .tl("?p")
            .mcp("probe")
            .keywords(&["probe", "point", "inspect", "what is here"])
            .menu("Tools/Query")
            .example("query.probe 50 50 layer=F.Cu")
            .params(vec![
                ParamSpec::required("x", T::Length).unit("mm").doc("X in mm."),
                ParamSpec::required("y", T::Length).unit("mm").doc("Y in mm (down is positive)."),
                text_opt("layer").doc("Layer such as \"F.Cu\", \"B.Cu\", \"In1.Cu\" or \"L1\"..\"Ln\"; omit for all copper."),
                ParamSpec::optional("radius", T::Length, Value::Length(0)).unit("mm").doc("Search radius in mm (default 0)."),
            ]),
        Box::new(|e, p| match layer_param(e, "layer", p) {
            Ok(l) => text(e.probe(Point::new(p.length("x").unwrap(), p.length("y").unwrap()), l, p.length("radius").unwrap())),
            Err(err) => Reply::error(err.0),
        }),
    )?;
    add(
        Q::new(
            "query.placement_score",
            "Placement Score",
            "Report placement quality: airwire length (pad-to-pad spanning tree per net, ignoring tracks; plane nets excluded), unrouted ratsnest length, courtyard overlaps, and the footprints carrying the most airwire; lower airwire is a tighter placement.",
        )
        .alias("placement_score")
        .tl("?s")
        .mcp("placement_score")
        .keywords(&["placement", "score", "airwire", "quality", "overlap"])
        .menu("Tools/Query")
        .example("query.placement_score limit=5")
        .params(vec![ParamSpec::optional("limit", T::Int, Value::Int(10)).doc("Most footprints listed that carry the most airwire (default 10).")]),
        Box::new(|e, p| text(e.placement_score(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.layers", "Layer Report", "Show the layer stack, or one layer's content.")
            .alias("layers")
            .tl("?L")
            .keywords(&["layers", "stack", "stackup"])
            .menu("Tools/Query")
            .example("query.layers layer=F.Cu")
            .params(vec![text_opt("layer")]),
        Box::new(|e, p| match layer_param(e, "layer", p) {
            Ok(l) => text(e.layer_report(l)),
            Err(err) => Reply::error(err.0),
        }),
    )?;
    add(
        Q::new(
            "view.render",
            "Render View",
            "Render a region of the board as an image with a labelled mm grid, fitting the whole board when no region or fit is given; you choose the region (centre and size, or fit) and the vision-token budget (1 token ~ 27x27 px; 16 tokens is a tiny probe, 1500 full detail), and the text reply gives the exact mm<->px transform.",
        )
        .alias("view")
        .tl("?v")
        .mcp("view")
        .keywords(&["view", "render", "image", "screenshot", "zoom", "fit"])
        .menu("View")
        .example("view.render fit=ref:U3 tokens=256")
        .params(vec![
            ParamSpec::optional_keep("x", T::Length).unit("mm").doc("Centre X in mm (omit with y, width and height to fit the whole board)."),
            ParamSpec::optional_keep("y", T::Length).unit("mm").doc("Centre Y in mm (down is positive)."),
            ParamSpec::optional_keep("width", T::Length).unit("mm").doc("Region width in mm."),
            ParamSpec::optional_keep("height", T::Length).unit("mm").doc("Region height in mm (defaults to width)."),
            text_opt("fit").doc("Fit target: \"board\", \"ref:U3\", \"net:GND\" or \"pad:U3.7\"; overrides x, y, width and height."),
            ParamSpec::optional_keep("tokens", T::Int).doc("Vision-token budget for the image (1 token ~ 27x27 px). Default 1024; use 16-64 for quick local looks, 1500+ for whole-board overviews."),
            ParamSpec::optional("layers", T::Text, Value::Text("default".into())).doc("\"default\" (copper, silk, courtyard and edges), \"copper\", \"all\", or a comma list such as \"F.Cu,Edge.Cuts\"."),
            text_opt("active").doc("Layer drawn on top at full brightness (\"F.Cu\", \"B.Cu\", \"L2\", ...)."),
            text_opt("highlight_net").doc("Net to highlight; the other nets are dimmed."),
            ParamSpec::optional("grid", T::Bool, Value::Bool(true)).doc("Draw the labelled mm grid (default true)."),
            ParamSpec::optional("heat", T::Bool, Value::Bool(false)).doc("Overlay a placement density heatmap of pads and airwires per cell (default false)."),
            ParamSpec::optional("labels", T::Bool, Value::Bool(true)).doc("Draw reference labels and route markers (default true)."),
        ]),
        Box::new(|e, p| view(e, p).unwrap_or_else(|err| Reply::error(err.0))),
    )?;
    Ok(())
}
