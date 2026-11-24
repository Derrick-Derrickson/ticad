//! **tl** — the ticad layout language. Terse, line-oriented, written by a model as plain text and
//! executed line by line *while it streams*.
//!
//! ```text
//! @U3.7 [LAYER] [wW]        begin a route at a pad          (LAYER: F.Cu B.Cu In1.Cu L1..Ln)
//! @X,Y LAYER [net NAME]     begin a route at a point
//! > X,Y                     segment to absolute mm
//! > +DX,+DY                 segment relative to the head
//! > @R12.1                  segment to a pad centre
//! v LAYER                   via, continue on LAYER
//! ?alt @A.1 @B.2 [N]        N auto-routed variants in parallel (image), then: pick K
//! u [N]                     undo N route steps
//! .                         commit the route
//! x                         abort the route
//! mv REF X,Y [rDEG]         place a footprint (absolute)
//! rot REF DEG               set rotation
//! del X,Y [LAYER|all]       delete tracks/vias under a point (asks for a layer if several)
//! rip NET                   rip up a net
//! netlist FILE [lib DIR]..  add missing footprints, set pad nets, check pins against pads
//! place TABLE.csv           place footprints from a table (ref,x,y[,rot][,side])
//! outline X0,Y0 X1,Y1 [rR] | outline poly X,Y X,Y ...   set the board outline
//! zone NET LAYERS [rect|poly] [key=value..]   add a copper zone (default: the board outline)
//! keepout LAYERS [rect|poly] [tracks=no vias=yes ..]  add a rule area
//! zoneset NAME|NET[@LAYER] key=value..   change zone settings (then refilled)    ?z  list zones
//! ?L [LAYER]                copper per layer (or per net on one layer)
//! ref REF X,Y [rDEG] | ref REF hide|show   move/hide a reference designator
//! refs auto [hide]          place references beside their parts (hide those with no room)
//! netclass NAME [clearance= width= via=D/d nets=P1,P2 also=P3]   create/change a netclass (.kicad_pro);
//!                           patterns are wildcards (* ?) or whole-name regular expressions;
//!                           nets= moves matching nets here, also= adds them (several classes)
//! fin [SECS] [norip] [on L1,L2]  auto-route every remaining connection, ripping up and
//!                           re-routing other nets where needed (default 120 s)
//! autolayers [F.Cu,B.Cu | all | default]   layers >>, ?alt and fin may put tracks on
//!                           (default: every layer not typed `power`)
//! ?v [X,Y WxH | fit:board | fit:ref:U3 | fit:net:GND | fit:pad:U3.7] [tN] [cu|all|LAYER,..] [hl NET] [on LAYER]
//! ?p X,Y [LAYER]            probe
//! ?n NET    ?u [N]    ?f [FILTER]    ?fp REF    ?i
//! drc [X0,Y0,X1,Y1]          fill   (refill zones)
//! ck NAME   rs NAME   diff NAME   undo   redo   save [PATH]
//! # comment
//! ```

pub mod generated;
pub mod serve;

use ticad_engine::{parse_xy, Engine, EngineError, Reply};
use ticad_model::{mm_f64, Point, Rect};
use ticad_render::{LayerFilter, ViewRequest};

/// `outline X0,Y0 X1,Y1 [rR]` or `outline poly X,Y X,Y X,Y ...`
pub fn parse_outline(rest: &[&str]) -> Result<ticad_engine::Outline, String> {
    let usage = "outline X0,Y0 X1,Y1 [rRADIUS]   or   outline poly X,Y X,Y X,Y ...".to_string();
    if rest.first() == Some(&"poly") {
        let pts: Option<Vec<(f64, f64)>> = rest[1..].iter().map(|p| parse_xy(p)).collect();
        return pts.filter(|v| v.len() >= 3).map(ticad_engine::Outline::Poly).ok_or(usage);
    }
    let (Some(a), Some(b)) = (rest.first().and_then(|p| parse_xy(p)), rest.get(1).and_then(|p| parse_xy(p))) else { return Err(usage) };
    let r = rest.get(2).and_then(|x| x.strip_prefix('r')).map(|x| x.parse::<f64>().map_err(|_| usage.clone())).transpose()?.unwrap_or(0.0);
    Ok(ticad_engine::Outline::Rect { x0: a.0, y0: a.1, x1: b.0, y1: b.1, r })
}

/// Result of executing one line.
#[derive(Clone, Default)]
pub struct LineResult {
    pub line: String,
    pub reply: Reply,
    /// The model should see this before continuing (rejection, error, view, query).
    pub needs_attention: bool,
    /// Show the whole reply in summaries even though the script carries on.
    pub full: bool,
}

fn need(reply: Reply) -> LineResult {
    LineResult { line: String::new(), reply, needs_attention: true, full: false }
}
fn quiet(reply: Reply) -> LineResult {
    let attention = reply.is_error;
    LineResult { line: String::new(), reply, needs_attention: attention, full: false }
}
/// A report the model should read, from a line that should not stop the script (outline,
/// place, netlist): it keeps going unless it failed, and the summary shows the whole text.
fn report(reply: Reply) -> LineResult {
    let attention = reply.is_error;
    LineResult { line: String::new(), reply, needs_attention: attention, full: true }
}

fn t(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
fn rp(r: Result<Reply, EngineError>) -> Reply {
    r.unwrap_or_else(|e| Reply::error(e.0))
}

/// Execute one line of tl.
pub fn exec_line(e: &mut Engine, line: &str) -> Option<LineResult> {
    let l = line.split_once('#').map_or(line, |(a, _)| a).trim();
    if l.is_empty() {
        return None;
    }
    let toks: Vec<&str> = l.split_whitespace().collect();
    let mut r = run(e, &toks, l, line);
    r.line = l.to_owned();
    Some(r)
}

/// Four or more words starting with a plain word that is not a command: prose, not tl.
fn is_prose(toks: &[&str]) -> bool {
    toks.len() >= 4 && toks[0].chars().next().is_some_and(|c| c.is_alphabetic()) && toks[0].chars().all(|c| c.is_alphanumeric() || c == '\'' || c == ',')
}

fn arg_xy(s: Option<&&str>) -> Result<(f64, f64), EngineError> {
    s.and_then(|s| parse_xy(s)).ok_or_else(|| EngineError("expected X,Y in mm".into()))
}

/// `raw` is the line without its comment (short forms); `full` is the original, for registry
/// commands whose quoted values may contain `#`.
fn run(e: &mut Engine, toks: &[&str], raw: &str, full: &str) -> LineResult {
    let cmd = toks[0];
    let rest = &toks[1..];
    // Route-step images are suppressed in the language: the model asks with ?v when it wants to look.
    let saved = e.route_image.enabled;
    e.route_image.enabled = false;
    let out = match cmd {
        _ if cmd.starts_with('@') => {
            let from = &cmd[1..];
            let mut layer = None;
            let mut width = None;
            let mut net = None;
            let mut i = 0;
            while i < rest.len() {
                let a = rest[i];
                if a == "net" {
                    net = rest.get(i + 1).copied();
                    i += 1;
                } else if let Some(w) = a.strip_prefix('w').and_then(|w| w.parse::<f64>().ok()) {
                    width = Some(w);
                } else {
                    layer = Some(a);
                }
                i += 1;
            }
            let r = rp(e.route_begin(from, layer, width, net));
            quiet(r)
        }
        ">" => {
            let Some(target) = rest.first() else { return need(Reply::error("> needs a target")) };
            let r = if let Some(pad) = target.strip_prefix('@') {
                rp(e.route_to_pad(pad))
            } else if let Some((dx, dy)) = parse_rel(target) {
                match e.route.as_ref() {
                    Some(r) => {
                        let h = r.head;
                        rp(e.route_to_pt(Point::new(h.x + mm_f64(dx), h.y + mm_f64(dy))))
                    }
                    None => Reply::error("no active route"),
                }
            } else {
                match parse_xy(target) {
                    Some((x, y)) => rp(e.route_to(x, y)),
                    None => Reply::error(format!("bad target '{target}'")),
                }
            };
            quiet(r)
        }
        ">!" => match rest.first().and_then(|t| parse_xy(t)) {
            Some((x, y)) => quiet(rp(e.route_to_shove(x, y))),
            None => need(Reply::error(">! X,Y (segment that shoves other nets' tracks)")),
        },
        ">>" => match rest.first() {
            Some(t) => quiet(rp(e.route_auto(t))),
            None => need(Reply::error(">> needs a target (@PAD or X,Y)")),
        },
        "?alt" => match (rest.first(), rest.get(1)) {
            (Some(a), Some(b)) => need(rp(e.route_variants(a, b, rest.get(2).and_then(|n| n.parse().ok()).unwrap_or(4)))),
            _ => need(Reply::error("?alt @FROM @TO [N]")),
        },
        "pick" => quiet(rp(e.route_pick(rest.first().and_then(|n| n.parse().ok()).unwrap_or(0)))),
        "v" => quiet(rp(e.route_via(rest.first().copied().unwrap_or("B.Cu")))),
        "u" => quiet(rp(e.route_undo(rest.first().and_then(|n| n.parse().ok()).unwrap_or(1)))),
        "." | "c" => quiet(t(e.route_commit())),
        "x" => quiet(t(e.route_abort())),
        "mv" => {
            let (Some(r), Ok((x, y))) = (rest.first(), arg_xy(rest.get(1))) else { return need(Reply::error("mv REF X,Y [rDEG]")) };
            let rot = rest.get(2).and_then(|s| s.strip_prefix('r')).and_then(|s| s.parse().ok());
            quiet(t(e.place(r, Some(x), Some(y), rot)))
        }
        "rot" => {
            let (Some(r), Some(d)) = (rest.first(), rest.get(1).and_then(|s| s.parse().ok())) else { return need(Reply::error("rot REF DEG")) };
            quiet(t(e.place(r, None, None, Some(d))))
        }
        "del" => match arg_xy(rest.first()) {
            Ok((x, y)) => {
                if rest.get(1) == Some(&"all") {
                    return quiet(t(e.delete_all_at(Point::mm(x, y))));
                }
                let layer = match rest.get(1).map(|l| e.layer(l)).transpose() {
                    Ok(l) => l,
                    Err(err) => return need(Reply::error(err.0)),
                };
                quiet(t(e.delete_track_at(Point::mm(x, y), layer)))
            }
            Err(err) => need(Reply::error(err.0)),
        },
        "rip" => quiet(t(rest.first().map_or(Err(EngineError("rip NET".into())), |n| e.rip_net(n)))),
        "fin" => {
            let secs = rest.iter().find_map(|a| a.parse::<f64>().ok()).unwrap_or(120.0);
            // `fin ... on F.Cu,B.Cu` limits this run's layers.
            let on = rest.iter().position(|a| *a == "on").and_then(|i| rest.get(i + 1)).copied();
            let saved = e.auto_layers.clone();
            if let Some(l) = on {
                if let Err(err) = e.set_auto_layers(Some(l)) {
                    return need(Reply::error(err.0));
                }
            }
            let r = e.finish(secs, !rest.contains(&"norip"));
            e.auto_layers = saved;
            report(t(r))
        }
        "autolayers" => report(t(e.set_auto_layers(rest.first().copied()))),
        "zone" | "keepout" => {
            let is_zone = toks[0] == "zone";
            let (net, rest) = if is_zone { (rest.first().copied(), rest.get(1..).unwrap_or(&[])) } else { (None, rest) };
            let usage = if is_zone {
                "zone NET LAYER[,LAYER] [X0,Y0 X1,Y1 | poly X,Y ...] [clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N]"
            } else {
                "keepout LAYER[,LAYER] [X0,Y0 X1,Y1 | poly X,Y ...] [tracks=no vias=yes pads=yes pour=no footprints=yes name=N]"
            };
            let Some(layers) = rest.first() else { return need(Reply::error(usage)) };
            let layers: Vec<String> = layers.split(',').map(str::to_owned).collect();
            let (kv, shape): (Vec<&str>, Vec<&str>) = rest[1..].iter().partition(|w| w.contains('='));
            let shape = if shape.is_empty() {
                None
            } else {
                match parse_outline(&shape) {
                    Ok(o) => Some(o),
                    Err(_) => return need(Reply::error(usage)),
                }
            };
            match ticad_engine::structure::ZoneSettings::parse(&kv) {
                Ok(z) => report(t(e.add_zone(net, &layers, shape, &z))),
                Err(m) => need(Reply::error(format!("{m}\n{usage}"))),
            }
        }
        "zoneset" => match rest.first() {
            Some(sel) => match ticad_engine::structure::ZoneSettings::parse(&rest[1..]) {
                Ok(z) => report(t(e.set_zone(sel, &z))),
                Err(m) => need(Reply::error(m)),
            },
            None => need(Reply::error("zoneset NAME|NET|NET@LAYER key=value ... (?z lists zones)")),
        },
        "?z" => need(t(e.zones_text())),
        "ref" => {
            let usage = "ref REF X,Y [rDEG] | ref REF hide | ref REF show";
            let Some(r) = rest.first() else { return need(Reply::error(usage)) };
            let mut ed = ticad_engine::silk::RefEdit::default();
            for w in &rest[1..] {
                match *w {
                    "hide" => ed.hidden = Some(true),
                    "show" => ed.hidden = Some(false),
                    w if w.starts_with('r') && w[1..].parse::<f64>().is_ok() => ed.angle = w[1..].parse().ok(),
                    w => match parse_xy(w) {
                        Some(p) => ed.pos = Some(p),
                        None => return need(Reply::error(usage)),
                    },
                }
            }
            report(t(e.set_ref(r, ed)))
        }
        "refs" => match rest.first() {
            Some(&"auto") => report(t(e.refs_auto(rest.contains(&"hide")))),
            _ => need(Reply::error("refs auto [hide]   (place every reference beside its part; hide the ones with no room)")),
        },
        "netclass" => match rest.first() {
            Some(name) => match ticad_engine::structure::NetclassSettings::parse(&rest[1..]) {
                Ok(n) => report(t(e.set_netclass(name, &n))),
                Err(m) => need(Reply::error(m)),
            },
            None => need(Reply::error("netclass NAME [clearance=0.15] [width=0.25] [via=0.6/0.3] [nets=GND,+3V3,/USB*] [also=/I2C_.*] (patterns: wildcard or whole-name regex)")),
        },
        "?L" => match rest.first().map(|l| e.layer(l)).transpose() {
            Ok(l) => need(t(e.layer_report(l))),
            Err(err) => need(Reply::error(err.0)),
        },
        "?v" => need(rp(view(e, rest))),
        "?p" => match arg_xy(rest.first()) {
            Ok((x, y)) => {
                let layer = match rest.get(1).map(|l| e.layer(l)).transpose() {
                    Ok(l) => l,
                    Err(err) => return need(Reply::error(err.0)),
                };
                need(t(e.probe(Point::mm(x, y), layer, 0)))
            }
            Err(err) => need(Reply::error(err.0)),
        },
        "?n" => need(t(rest.first().map_or(Err(EngineError("?n NET".into())), |n| e.net(n)))),
        "?u" => need(t(e.unrouted(rest.first().and_then(|n| n.parse().ok()).unwrap_or(30)))),
        "?f" => need(t(e.footprints(rest.first().copied(), 200))),
        "?fp" => need(t(rest.first().map_or(Err(EngineError("?fp REF".into())), |r| e.footprint(r)))),
        "?i" => need(t(e.info())),
        "?s" => need(t(e.placement_score(rest.first().and_then(|n| n.parse().ok()).unwrap_or(10)))),
        "drc" => {
            let region = rest.first().and_then(|s| {
                let v: Vec<f64> = s.split(',').filter_map(|x| x.parse().ok()).collect();
                (v.len() == 4).then(|| Rect::from_points(Point::mm(v[0], v[1]), Point::mm(v[2], v[3])))
            });
            need(t(e.drc(region, 20)))
        }
        "ck" => quiet(t(rest.first().map_or(Err(EngineError("ck NAME".into())), |n| e.checkpoint(n)))),
        "rs" => quiet(t(rest.first().map_or(Err(EngineError("rs NAME".into())), |n| e.restore(n)))),
        "diff" => need(t(rest.first().map_or(Err(EngineError("diff NAME".into())), |n| e.diff(n)))),
        "done" => quiet(Reply::text("done")),
        "fill" => quiet(t(e.fill_zones())),
        "netlist" => match rest.first() {
            Some(f) => {
                let libs: Vec<std::path::PathBuf> = rest.windows(2).filter(|w| w[0] == "lib").map(|w| std::path::PathBuf::from(w[1])).collect();
                report(t(e.import_netlist_with(std::path::Path::new(f), &libs)))
            }
            None => need(Reply::error("netlist FILE.net [lib DIR]...")),
        },
        "place" => match rest.first() {
            Some(f) => report(t(e.place_table(std::path::Path::new(f)))),
            None => need(Reply::error("place TABLE.csv   (columns ref,x,y[,rot][,side])")),
        },
        "outline" => match parse_outline(rest) {
            Ok(o) => report(t(e.set_outline(o))),
            Err(m) => need(Reply::error(m)),
        },
        "undo" => quiet(t(e.undo())),
        "redo" => quiet(t(e.redo())),
        "save" => quiet(t(e.save(rest.first().map(std::path::Path::new)))),
        // A sentence the model wrote among its commands: ignore it rather than cut the turn short.
        // Not a short form: a registry command by ID or alias, parsed from its spec.
        _ => match generated::exec(e, full) {
            Some(reply) => quiet(reply),
            None if is_prose(toks) => quiet(Reply::text("(note ignored)")),
            None => need(Reply::error(format!("unknown command '{raw}'"))),
        },
    };
    e.route_image.enabled = saved;
    out
}

fn parse_rel(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    if !(a.starts_with('+') || a.starts_with('-')) || !(b.starts_with('+') || b.starts_with('-')) {
        return None;
    }
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn view(e: &mut Engine, args: &[&str]) -> Result<Reply, EngineError> {
    let mut req = ViewRequest::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if let Some(f) = a.strip_prefix("fit:") {
            let r = fit(e, f)?;
            req.center_mm = Some((ticad_model::to_mm(r.center().x), ticad_model::to_mm(r.center().y)));
            req.size_mm = Some((ticad_model::to_mm(r.width()) + 1.0, ticad_model::to_mm(r.height()) + 1.0));
        } else if let Some(n) = a.strip_prefix('t').and_then(|n| n.parse().ok()) {
            req.tokens = Some(n);
        } else if a == "cu" {
            req.layers = LayerFilter::Copper;
        } else if a == "all" {
            req.layers = LayerFilter::All;
        } else if a == "heat" {
            req.heat = true;
        } else if a == "hl" {
            let n = args.get(i + 1).ok_or_else(|| EngineError("hl NET".into()))?;
            req.highlight_net = Some(e.board()?.net(n).ok_or_else(|| EngineError(format!("no net '{n}'")))?.0);
            i += 1;
        } else if a == "on" {
            req.active = Some(e.layer(args.get(i + 1).ok_or_else(|| EngineError("on LAYER".into()))?)?);
            i += 1;
        } else if let Some((w, h)) = a.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))) {
            req.size_mm = Some((w, h));
        } else if let Some(c) = parse_xy(a) {
            req.center_mm = Some(c);
        } else if a.contains('.') && a.contains(',') || a.contains(".Cu") || a.contains(".User") || a.contains("Edge") {
            req.layers = LayerFilter::Only(a.split(',').map(|l| e.layer(l)).collect::<Result<_, _>>()?);
        } else {
            return Err(EngineError(format!("?v: don't understand '{a}'")));
        }
        i += 1;
    }
    e.view(&req, &[])
}

fn fit(e: &Engine, f: &str) -> Result<Rect, EngineError> {
    let b = e.board()?;
    let bad = || EngineError(format!("bad fit '{f}'"));
    if f == "board" {
        return Ok(b.bbox());
    }
    let (k, v) = f.split_once(':').ok_or_else(bad)?;
    let mut r = Rect::EMPTY;
    match k {
        "ref" => {
            let fp = b.footprint(v).ok_or_else(bad)?;
            for p in &fp.pads {
                r = r.union(&ticad_model::geom::pad_bbox(p));
            }
            for g in &fp.graphics {
                r = r.union(&ticad_model::geom::graphic_bbox(g));
            }
        }
        "pad" => {
            let (fi, pi) = b.find_pad(v).ok_or_else(bad)?;
            r = ticad_model::geom::pad_bbox(&b.footprints[fi].pads[pi]).inflate(1_000_000);
        }
        "net" => {
            let id = b.net(v).ok_or_else(bad)?;
            for fp in &b.footprints {
                for p in fp.pads.iter().filter(|p| p.net == id) {
                    r = r.union(&ticad_model::geom::pad_bbox(p));
                }
            }
        }
        _ => return Err(bad()),
    }
    if r.is_empty() { Err(bad()) } else { Ok(r) }
}

/// Feeds streamed text, executing each completed line.
#[derive(Default)]
pub struct StreamExec {
    buf: String,
    /// Text consumed so far (exactly what was executed, line by line).
    pub consumed: String,
    /// Manual routing only: reject auto-routing commands (`>>`, `>!`, `?alt`, `pick`).
    pub manual: bool,
    /// Further commands refused in this session (e.g. coordinate queries in a vision test).
    pub deny: Vec<String>,
    /// Batch queries: only rejected or failed lines stop the stream; query and view results
    /// are still returned in full, at the end of the turn.
    pub batch_queries: bool,
}

/// Commands that hand routing to the engine rather than the model.
pub const AUTO_COMMANDS: [&str; 5] = [">>", ">!", "?alt", "pick", "fin"];

/// `exec_line`, optionally refusing the auto-routing commands and any denied commands.
pub fn exec_line_mode(e: &mut Engine, line: &str, manual: bool) -> Option<LineResult> {
    exec_line_filtered(e, line, manual, &[])
}

pub fn exec_line_filtered(e: &mut Engine, line: &str, manual: bool, deny: &[String]) -> Option<LineResult> {
    let l = line.split_once('#').map_or(line, |(a, _)| a).trim();
    if let Some(c) = l.split_whitespace().next() {
        let msg = if manual && AUTO_COMMANDS.contains(&c) {
            Some("auto-routing is disabled in this session: route manually with > segments and v vias".to_string())
        } else if deny.iter().any(|d| d == c || d.strip_suffix('*').is_some_and(|p| c.starts_with(p))) {
            Some(format!("'{c}' is not available in this session"))
        } else if let Some(d) = deny.iter().filter_map(|d| d.strip_prefix('~')).find(|d| l.contains(d)) {
            Some(format!("'{d}' is not available in this session"))
        } else {
            None
        };
        if let Some(m) = msg {
            let mut r = need(Reply::error(m));
            r.line = l.to_owned();
            return Some(r);
        }
    }
    exec_line(e, line)
}

impl StreamExec {
    /// Push a chunk; returns results for every line completed by it. Stops at the first result
    /// needing attention (remaining buffered text is discarded: the model must react first).
    pub fn push(&mut self, e: &mut Engine, chunk: &str) -> (Vec<LineResult>, bool) {
        self.buf.push_str(chunk);
        let mut out = Vec::new();
        while let Some(nl) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=nl).collect();
            self.consumed.push_str(&line);
            if let Some(r) = exec_line_filtered(e, line.trim_end(), self.manual, &self.deny) {
                let stop = if self.batch_queries { r.reply.is_error } else { r.needs_attention };
                out.push(r);
                if stop {
                    self.buf.clear();
                    return (out, true);
                }
            }
        }
        (out, false)
    }

    /// End of stream: execute any final unterminated line.
    pub fn finish(&mut self, e: &mut Engine) -> Vec<LineResult> {
        let rest = std::mem::take(&mut self.buf);
        self.consumed.push_str(&rest);
        exec_line_filtered(e, rest.trim_end(), self.manual, &self.deny).into_iter().collect()
    }
}

/// Run a whole script; stops at the first line that needs attention unless `keep_going`.
pub fn exec_script(e: &mut Engine, script: &str, keep_going: bool) -> Vec<LineResult> {
    let mut out = Vec::new();
    for line in script.lines() {
        if let Some(r) = exec_line(e, line) {
            let stop = r.reply.is_error && !keep_going;
            out.push(r);
            if stop {
                break;
            }
        }
    }
    out
}

/// Terse acknowledgement for a result the model does not need to react to.
fn ack(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    if let Some(rest) = first.strip_prefix("ACCEPT head ") {
        // "ACCEPT head X,Y on L | reached pad P ..." -> "ok X,Y [P]"
        let head = rest.split(" on ").next().unwrap_or("");
        let pad = first.split("reached pad ").nth(1).and_then(|p| p.split_whitespace().next());
        return match pad {
            Some(p) => format!("ok {head} reached {p}"),
            None => "ok".into(),
        };
    }
    if first.starts_with("route started") {
        let layer = first.split(" on ").nth(1).and_then(|x| x.split_whitespace().next()).unwrap_or("");
        let target = first.split("targets: ").nth(1).and_then(|t| t.split(" (").next()).unwrap_or("");
        return format!("ok {layer}{}", if target.is_empty() { String::new() } else { format!(" -> {target}") });
    }
    if let Some(rest) = first.strip_prefix("committed ") {
        let net = rest.split("net unrouted: ").nth(1).and_then(|x| x.split(';').next()).unwrap_or("");
        let board = rest.split("board unrouted: ").nth(1).unwrap_or("");
        return format!("ok (net left {net}, board left {board})");
    }
    first.to_owned()
}

/// Compact transcript of results for feeding back to a model: full text where the model must
/// react (rejections, errors, queries), terse acks elsewhere.
pub fn summarize(results: &[LineResult]) -> String {
    let mut s = String::new();
    for r in results {
        let body = if r.needs_attention || r.reply.is_error || r.full { r.reply.text.trim_end().to_owned() } else { ack(&r.reply.text) };
        s.push_str(&format!("{} => {}\n", r.line, body));
    }
    s
}
