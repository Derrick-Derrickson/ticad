//! The tl short forms, as a table. Each word rewrites its tokens to a registry command line
//! (`id name=value ...`), which runs through the registry like a long name. The table is the
//! only place a short form is named: no tl word calls an engine method itself.

use crate::generated::quote;
use ticad_engine::parse_xy;
use ticad_engine::structure::{NetclassSettings, ZoneSettings};

/// How a short form's reply affects the stream (see `LineResult::needs_attention`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// The script goes on; it stops only on an error.
    Quiet,
    /// The model must see the reply before the script goes on.
    Need,
    /// Shown in full in summaries; the script goes on unless the reply is an error.
    Report,
}

/// Turns the tokens after a short form into a registry command line. The word is passed as typed,
/// because `@U3.7` carries its pad in the word itself.
pub type Rewrite = fn(&str, &[&str]) -> Result<String, String>;

pub struct ShortForm {
    pub word: &'static str,
    pub attention: Attention,
    pub rewrite: Rewrite,
}

/// The short form a tl word names; every `@PAD` word is the `@` form.
pub fn find(word: &str) -> Option<&'static ShortForm> {
    let key = if word.starts_with('@') { "@" } else { word };
    SHORT_FORMS.iter().find(|s| s.word == key)
}

const fn sf(word: &'static str, attention: Attention, rewrite: Rewrite) -> ShortForm {
    ShortForm { word, attention, rewrite }
}

use Attention::{Need, Quiet, Report};

pub const SHORT_FORMS: &[ShortForm] = &[
    sf("@", Quiet, begin),
    sf(">", Quiet, to),
    sf(">!", Quiet, shove),
    sf(">>", Quiet, auto),
    sf("?alt", Need, variants),
    sf("pick", Quiet, pick),
    sf("v", Quiet, via),
    sf("u", Quiet, undo),
    sf(".", Quiet, commit),
    sf("c", Quiet, commit),
    sf("x", Quiet, abort),
    sf("mv", Quiet, mv),
    sf("rot", Quiet, rot),
    sf("del", Quiet, del),
    sf("rip", Quiet, rip),
    sf("fin", Report, fin),
    sf("autolayers", Report, autolayers),
    sf("zone", Report, zone),
    sf("keepout", Report, keepout),
    sf("zoneset", Report, zoneset),
    sf("?z", Need, zones),
    sf("netclass", Report, netclass),
    sf("?L", Need, layers),
    sf("?v", Need, view),
    sf("?p", Need, probe),
    sf("?n", Need, net),
    sf("?u", Need, unrouted),
    sf("?f", Need, footprints),
    sf("?fp", Need, footprint),
    sf("?i", Need, info),
    sf("?s", Need, score),
    sf("drc", Need, drc),
    sf("ck", Quiet, checkpoint_save),
    sf("rs", Quiet, checkpoint_restore),
    sf("diff", Need, checkpoint_diff),
    sf("fill", Quiet, fill),
    sf("netlist", Report, netlist),
    sf("place", Report, place),
    sf("outline", Report, outline),
    sf("undo", Quiet, edit_undo),
    sf("redo", Quiet, edit_redo),
    sf("save", Quiet, save),
];

/// A registry command line being built. Every value is quoted as tl prints it, so the registry
/// reads back exactly these values; lengths are written with their unit (tl is in mm).
struct Call(String);

fn call(id: &str) -> Call {
    Call(id.to_owned())
}

impl Call {
    fn arg(mut self, name: &str, value: &str) -> Call {
        self.0.push(' ');
        self.0.push_str(name);
        self.0.push('=');
        self.0.push_str(&quote(value));
        self
    }
    fn mm(self, name: &str, value: f64) -> Call {
        self.arg(name, &format!("{value}mm"))
    }
    fn opt(self, name: &str, value: Option<&str>) -> Call {
        match value {
            Some(v) => self.arg(name, v),
            None => self,
        }
    }
    fn done(self) -> Result<String, String> {
        Ok(self.0)
    }
}

/// The words of a zone or rule-area line after its layers: the outline shape and the settings are
/// checked here with the tl messages, then the registry reads the same words.
fn area_words(words: &[&str], usage: &str) -> Result<(), String> {
    let (kv, shape): (Vec<&str>, Vec<&str>) = words.iter().copied().partition(|w| w.contains('='));
    if !shape.is_empty() && crate::parse_outline(&shape).is_err() {
        return Err(usage.to_owned());
    }
    ZoneSettings::parse(&kv).map(|_| ()).map_err(|m| format!("{m}\n{usage}"))
}

fn parse_rel(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    if !(a.starts_with('+') || a.starts_with('-')) || !(b.starts_with('+') || b.starts_with('-')) {
        return None;
    }
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn begin(word: &str, rest: &[&str]) -> Result<String, String> {
    let (mut layer, mut width, mut net) = (None, None, None);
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
    let c = call("route.begin").arg("from", &word[1..]).opt("layer", layer);
    let c = match width {
        Some(w) => c.mm("width", w),
        None => c,
    };
    c.opt("net", net).done()
}

fn to(_: &str, rest: &[&str]) -> Result<String, String> {
    let Some(target) = rest.first() else { return Err("> needs a target".into()) };
    if let Some(pad) = target.strip_prefix('@') {
        call("route.to").arg("pad", pad).done()
    } else if let Some((dx, dy)) = parse_rel(target) {
        call("route.to").mm("dx", dx).mm("dy", dy).done()
    } else {
        match parse_xy(target) {
            Some((x, y)) => call("route.to").mm("x", x).mm("y", y).done(),
            None => Err(format!("bad target '{target}'")),
        }
    }
}

fn shove(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first().and_then(|t| parse_xy(t)) {
        Some((x, y)) => call("route.shove").mm("x", x).mm("y", y).done(),
        None => Err(">! X,Y (segment that shoves other nets' tracks)".into()),
    }
}

fn auto(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(t) => call("route.auto").arg("target", t).done(),
        None => Err(">> needs a target (@PAD or X,Y)".into()),
    }
}

fn variants(_: &str, rest: &[&str]) -> Result<String, String> {
    match (rest.first(), rest.get(1)) {
        (Some(a), Some(b)) => {
            let n = rest.get(2).and_then(|n| n.parse::<usize>().ok()).unwrap_or(4);
            call("route.variants").arg("from", a).arg("to", b).arg("count", &n.to_string()).done()
        }
        _ => Err("?alt @FROM @TO [N]".into()),
    }
}

fn pick(_: &str, rest: &[&str]) -> Result<String, String> {
    let n = rest.first().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
    call("route.pick").arg("index", &n.to_string()).done()
}

fn via(_: &str, rest: &[&str]) -> Result<String, String> {
    call("route.via").arg("layer", rest.first().copied().unwrap_or("B.Cu")).done()
}

fn undo(_: &str, rest: &[&str]) -> Result<String, String> {
    let n = rest.first().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
    call("route.undo").arg("steps", &n.to_string()).done()
}

fn commit(_: &str, _: &[&str]) -> Result<String, String> {
    call("route.commit").done()
}

fn abort(_: &str, _: &[&str]) -> Result<String, String> {
    call("route.abort").done()
}

fn mv(_: &str, rest: &[&str]) -> Result<String, String> {
    const USAGE: &str = "mv REF X,Y [rDEG]";
    let (Some(r), Some((x, y))) = (rest.first(), rest.get(1).and_then(|p| parse_xy(p))) else { return Err(USAGE.into()) };
    let c = call("place.move").arg("ref", r).mm("x", x).mm("y", y);
    let rot = rest.get(2).and_then(|s| s.strip_prefix('r')).and_then(|s| s.parse::<f64>().ok());
    let c = match rot {
        Some(d) => c.arg("rotation", &d.to_string()),
        None => c,
    };
    c.done()
}

fn rot(_: &str, rest: &[&str]) -> Result<String, String> {
    let (Some(r), Some(d)) = (rest.first(), rest.get(1).and_then(|s| s.parse::<f64>().ok())) else {
        return Err("rot REF DEG".into());
    };
    call("place.move").arg("ref", r).arg("rotation", &d.to_string()).done()
}

fn del(_: &str, rest: &[&str]) -> Result<String, String> {
    let Some((x, y)) = rest.first().and_then(|p| parse_xy(p)) else { return Err("expected X,Y in mm".into()) };
    call("edit.delete_at").mm("x", x).mm("y", y).opt("layer", rest.get(1).copied()).done()
}

fn rip(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(n) => call("edit.rip_net").arg("net", n).done(),
        None => Err("rip NET".into()),
    }
}

fn fin(_: &str, rest: &[&str]) -> Result<String, String> {
    let secs = rest.iter().find_map(|a| a.parse::<f64>().ok()).unwrap_or(120.0);
    // `fin ... on F.Cu,B.Cu` limits this run's layers.
    let on = rest.iter().position(|a| *a == "on").and_then(|i| rest.get(i + 1)).copied();
    let rip = !rest.contains(&"norip");
    call("route.finish").arg("seconds", &secs.to_string()).arg("rip", if rip { "true" } else { "false" }).opt("on", on).done()
}

fn autolayers(_: &str, rest: &[&str]) -> Result<String, String> {
    call("route.auto_layers").opt("layers", rest.first().copied()).done()
}

fn zone(_: &str, rest: &[&str]) -> Result<String, String> {
    const USAGE: &str = "zone NET LAYER[,LAYER] [X0,Y0 X1,Y1 | poly X,Y ...] [clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N]";
    let (net, rest) = (rest.first().copied(), rest.get(1..).unwrap_or(&[]));
    let Some(layers) = rest.first() else { return Err(USAGE.into()) };
    area_words(&rest[1..], USAGE)?;
    call("zone.add").opt("net", net).arg("layers", layers).arg("settings", &rest[1..].join(" ")).done()
}

fn keepout(_: &str, rest: &[&str]) -> Result<String, String> {
    const USAGE: &str = "keepout LAYER[,LAYER] [X0,Y0 X1,Y1 | poly X,Y ...] [tracks=no vias=yes pads=yes pour=no footprints=yes name=N]";
    let Some(layers) = rest.first() else { return Err(USAGE.into()) };
    area_words(&rest[1..], USAGE)?;
    call("zone.keepout").arg("layers", layers).arg("settings", &rest[1..].join(" ")).done()
}

fn zoneset(_: &str, rest: &[&str]) -> Result<String, String> {
    let Some(sel) = rest.first() else {
        return Err("zoneset NAME|NET|NET@LAYER key=value ... (?z lists zones)".into());
    };
    ZoneSettings::parse(&rest[1..])?;
    call("zone.set").arg("select", sel).arg("settings", &rest[1..].join(" ")).done()
}

fn zones(_: &str, _: &[&str]) -> Result<String, String> {
    call("zone.list").done()
}

fn netclass(_: &str, rest: &[&str]) -> Result<String, String> {
    const USAGE: &str = "netclass NAME [clearance=0.15] [width=0.25] [via=0.6/0.3] [nets=GND,+3V3,/USB*] [also=/I2C_.*] (patterns: wildcard or whole-name regex)";
    let Some(name) = rest.first() else { return Err(USAGE.into()) };
    NetclassSettings::parse(&rest[1..])?;
    call("netclass.set").arg("name", name).arg("settings", &rest[1..].join(" ")).done()
}

fn layers(_: &str, rest: &[&str]) -> Result<String, String> {
    call("query.layers").opt("layer", rest.first().copied()).done()
}

/// `?v`: a view is a registry `view.render`; each word is one of its parameters.
fn view(_: &str, rest: &[&str]) -> Result<String, String> {
    let mut c = call("view.render");
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i];
        if let Some(f) = a.strip_prefix("fit:") {
            c = c.arg("fit", f);
        } else if let Some(n) = a.strip_prefix('t').and_then(|n| n.parse::<u32>().ok()) {
            c = c.arg("tokens", &n.to_string());
        } else if a == "cu" || a == "all" {
            c = c.arg("layers", a);
        } else if a == "heat" {
            c = c.arg("heat", "true");
        } else if a == "hl" {
            let n = rest.get(i + 1).ok_or("hl NET")?;
            c = c.arg("highlight_net", n);
            i += 1;
        } else if a == "on" {
            let l = rest.get(i + 1).ok_or("on LAYER")?;
            c = c.arg("active", l);
            i += 1;
        } else if let Some((w, h)) = a.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))) {
            c = c.mm("width", w).mm("height", h);
        } else if let Some((x, y)) = parse_xy(a) {
            c = c.mm("x", x).mm("y", y);
        } else if a.contains('.') && a.contains(',') || a.contains(".Cu") || a.contains(".User") || a.contains("Edge") {
            c = c.arg("layers", a);
        } else {
            return Err(format!("?v: don't understand '{a}'"));
        }
        i += 1;
    }
    c.done()
}

fn probe(_: &str, rest: &[&str]) -> Result<String, String> {
    let Some((x, y)) = rest.first().and_then(|p| parse_xy(p)) else { return Err("expected X,Y in mm".into()) };
    call("query.probe").mm("x", x).mm("y", y).opt("layer", rest.get(1).copied()).done()
}

fn net(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(n) => call("query.net").arg("name", n).done(),
        None => Err("?n NET".into()),
    }
}

fn unrouted(_: &str, rest: &[&str]) -> Result<String, String> {
    let n = rest.first().and_then(|n| n.parse::<usize>().ok()).unwrap_or(30);
    call("query.unrouted").arg("limit", &n.to_string()).done()
}

fn footprints(_: &str, rest: &[&str]) -> Result<String, String> {
    call("query.footprints").opt("filter", rest.first().copied()).arg("limit", "200").done()
}

fn footprint(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(r) => call("query.footprint").arg("ref", r).done(),
        None => Err("?fp REF".into()),
    }
}

fn info(_: &str, _: &[&str]) -> Result<String, String> {
    call("board.info").done()
}

fn score(_: &str, rest: &[&str]) -> Result<String, String> {
    let n = rest.first().and_then(|n| n.parse::<usize>().ok()).unwrap_or(10);
    call("query.placement_score").arg("limit", &n.to_string()).done()
}

/// `drc [X0,Y0,X1,Y1]`: a region only when it has four numbers; the tl listing is 20 violations.
fn drc(_: &str, rest: &[&str]) -> Result<String, String> {
    let region = rest.first().and_then(|s| {
        let v: Vec<f64> = s.split(',').filter_map(|x| x.parse().ok()).collect();
        (v.len() == 4).then(|| v.iter().map(f64::to_string).collect::<Vec<_>>().join(","))
    });
    call("check.drc").opt("region", region.as_deref()).arg("limit", "20").done()
}

fn checkpoint_save(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(n) => call("checkpoint.save").arg("name", n).done(),
        None => Err("ck NAME".into()),
    }
}

fn checkpoint_restore(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(n) => call("checkpoint.restore").arg("name", n).done(),
        None => Err("rs NAME".into()),
    }
}

fn checkpoint_diff(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(n) => call("checkpoint.diff").arg("name", n).done(),
        None => Err("diff NAME".into()),
    }
}

fn fill(_: &str, _: &[&str]) -> Result<String, String> {
    call("zone.fill_all").done()
}

fn netlist(_: &str, rest: &[&str]) -> Result<String, String> {
    let Some(f) = rest.first() else { return Err("netlist FILE.net [lib DIR]...".into()) };
    let libs: Vec<&str> = rest.windows(2).filter(|w| w[0] == "lib").map(|w| w[1]).collect();
    let libs = (!libs.is_empty()).then(|| libs.join(","));
    call("netlist.import").arg("path", f).opt("libs", libs.as_deref()).done()
}

fn place(_: &str, rest: &[&str]) -> Result<String, String> {
    match rest.first() {
        Some(f) => call("place.table").arg("path", f).done(),
        None => Err("place TABLE.csv   (columns ref,x,y[,rot][,side])".into()),
    }
}

/// `outline X0,Y0 X1,Y1 [rR] | outline poly X,Y ...`: the shape is read by `parse_outline`, the
/// same reader as before, and the registry gets its rectangle or points.
fn outline(_: &str, rest: &[&str]) -> Result<String, String> {
    match crate::parse_outline(rest)? {
        ticad_engine::Outline::Rect { x0, y0, x1, y1, r } => {
            call("board.outline").arg("rect", &format!("{x0},{y0},{x1},{y1}")).arg("radius", &r.to_string()).done()
        }
        ticad_engine::Outline::Poly(pts) => {
            let points: Vec<String> = pts.iter().map(|(x, y)| format!("{x},{y}")).collect();
            call("board.outline").arg("points", &points.join(" ")).done()
        }
    }
}

fn edit_undo(_: &str, _: &[&str]) -> Result<String, String> {
    call("edit.undo").done()
}

fn edit_redo(_: &str, _: &[&str]) -> Result<String, String> {
    call("edit.redo").done()
}

fn save(_: &str, rest: &[&str]) -> Result<String, String> {
    call("board.save").opt("path", rest.first().copied()).done()
}
