//! Query and view family: `query.footprints`, `query.footprint`, `query.net`, `query.unrouted`,
//! `query.probe`, `query.placement_score`, `query.layers` and `view.render`. All are read-only:
//! they make no commit. Today's names are aliases; tl short forms and MCP names are recorded.
//!
//! Defaults where today's front-ends disagree: `query.footprints` limit is 200 (tl `?f`; MCP
//! `footprints` uses 100) and `query.unrouted` limit is 50 (MCP; tl `?u` uses 30). The later
//! re-basing of the hand-written forms must pass its old limit explicitly to keep its reply text.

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

/// An optional length in mm given as text ("12.5" or "12.5mm"); empty means not given.
fn mm(p: &Params, name: &str) -> Result<Option<f64>, EngineError> {
    let Some(s) = opt(p.str(name).unwrap().trim()) else { return Ok(None) };
    let n = s.strip_suffix("mm").unwrap_or(s).trim();
    n.parse().map(Some).map_err(|_| EngineError(format!("{name}: '{s}' is not a length in mm")))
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
    let (x, y, w, h) = (mm(p, "x")?, mm(p, "y")?, mm(p, "width")?, mm(p, "height")?);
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
        tokens: Some(p.int("tokens").unwrap()).filter(|t| *t > 0).map(|t| t as u32),
        px: None,
        layers,
        active,
        highlight_net: hl,
        grid: p.bool("grid").unwrap(),
        heat: p.bool("heat").unwrap(),
        labels: true,
    };
    e.view(&req, &[])
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut add = |q: Q, h: Handler| r.register(q.0, h);
    add(
        Q::new("query.footprints", "List footprints", "List footprints, optionally filtered by reference, value or library ID substring.")
            .alias("footprints")
            .tl("?f")
            .mcp("footprints")
            .keywords(&["footprints", "parts", "components", "list", "find"])
            .menu("Tools/Query")
            .example("query.footprints filter=U limit=20")
            .params(vec![text_opt("filter"), ParamSpec::optional("limit", T::Int, Value::Int(200))]),
        Box::new(|e, p| text(e.footprints(opt(p.str("filter").unwrap()), p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.footprint", "Footprint details", "Show one footprint with its pads, positions and nets.")
            .alias("footprint")
            .tl("?fp")
            .mcp("footprint")
            .keywords(&["footprint", "pads", "part", "details"])
            .menu("Tools/Query")
            .example("query.footprint U3")
            .params(vec![ParamSpec::required("ref", T::Text)]),
        Box::new(|e, p| text(e.footprint(p.str("ref").unwrap()))),
    )?;
    add(
        Q::new("query.net", "Net details", "Show a net's class, rules, pads, tracks, vias and unrouted connections.")
            .alias("net")
            .tl("?n")
            .mcp("net")
            .keywords(&["net", "signal", "connections", "details"])
            .menu("Tools/Query")
            .example("query.net GND")
            .params(vec![ParamSpec::required("name", T::Text)]),
        Box::new(|e, p| text(e.net(p.str("name").unwrap()))),
    )?;
    add(
        Q::new("query.unrouted", "Unrouted connections", "List unrouted connections (the ratsnest).")
            .alias("unrouted")
            .tl("?u")
            .mcp("unrouted")
            .keywords(&["unrouted", "ratsnest", "airwires", "connections"])
            .menu("Tools/Query")
            .example("query.unrouted limit=30")
            .params(vec![ParamSpec::optional("limit", T::Int, Value::Int(50))]),
        Box::new(|e, p| text(e.unrouted(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.probe", "Probe point", "Report what copper and courtyards are at a point, as text with no image.")
            .alias("probe")
            .tl("?p")
            .mcp("probe")
            .keywords(&["probe", "point", "inspect", "what is here"])
            .menu("Tools/Query")
            .example("query.probe 50 50 layer=F.Cu")
            .params(vec![
                ParamSpec::required("x", T::Length).unit("mm"),
                ParamSpec::required("y", T::Length).unit("mm"),
                text_opt("layer"),
                ParamSpec::optional("radius", T::Length, Value::Length(0)).unit("mm"),
            ]),
        Box::new(|e, p| match layer_param(e, "layer", p) {
            Ok(l) => text(e.probe(Point::new(p.length("x").unwrap(), p.length("y").unwrap()), l, p.length("radius").unwrap())),
            Err(err) => Reply::error(err.0),
        }),
    )?;
    add(
        Q::new(
            "query.placement_score",
            "Placement score",
            "Report placement quality: airwire length, unrouted ratsnest, courtyard overlaps and the footprints carrying the most airwire.",
        )
        .alias("placement_score")
        .tl("?s")
        .mcp("placement_score")
        .keywords(&["placement", "score", "airwire", "quality", "overlap"])
        .menu("Tools/Query")
        .example("query.placement_score limit=5")
        .params(vec![ParamSpec::optional("limit", T::Int, Value::Int(10))]),
        Box::new(|e, p| text(e.placement_score(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        Q::new("query.layers", "Layer report", "Show the layer stack, or one layer's content.")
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
            "Render view",
            "Render a region of the board as an image with a labelled mm grid, fitting the whole board when no region or fit is given.",
        )
        .alias("view")
        .tl("?v")
        .mcp("view")
        .keywords(&["view", "render", "image", "screenshot", "zoom", "fit"])
        .menu("View")
        .example("view.render fit=ref:U3 tokens=256")
        .params(vec![
            // Optional lengths in mm are text so that "not given" is an empty string, not a number.
            text_opt("x"),
            text_opt("y"),
            text_opt("width"),
            text_opt("height"),
            text_opt("fit"),
            ParamSpec::optional("tokens", T::Int, Value::Int(0)),
            text_opt("layers"),
            text_opt("active"),
            text_opt("highlight_net"),
            ParamSpec::optional("grid", T::Bool, Value::Bool(true)),
            ParamSpec::optional("heat", T::Bool, Value::Bool(false)),
        ]),
        Box::new(|e, p| view(e, p).unwrap_or_else(|err| Reply::error(err.0))),
    )?;
    Ok(())
}
