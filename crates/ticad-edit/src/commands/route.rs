//! The routing family. Every handler calls today's `Engine` route method and returns its reply
//! untouched (terse mode, images and REJECT text included). The route in progress stays engine
//! state; `route.commit` is the only command here that commits a route (`route.finish` commits
//! its own undoable change, as `Engine::finish` does today).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::units::{to_mm, Point};

/// "Not given" for a length parameter.
const NO_LEN: i64 = i64::MIN;

fn rp(r: Result<Reply, EngineError>) -> Reply {
    r.unwrap_or_else(|e| Reply::error(e.0))
}
fn tx(r: Result<String, EngineError>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(e) => Reply::error(e.0),
    }
}
/// An optional text parameter: empty means not given.
fn opt<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).filter(|s| !s.is_empty())
}
fn given(p: &Params, name: &str) -> Option<i64> {
    p.length(name).filter(|v| *v != NO_LEN)
}
fn text(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}
fn len(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Length, Value::Length(NO_LEN)).unit("mm")
}
/// An optional on/off setting; text so that "not given" can be told from false.
fn flag(p: &Params, name: &str) -> Result<Option<bool>, String> {
    match opt(p, name) {
        None => Ok(None),
        Some("true" | "yes" | "on" | "1") => Ok(Some(true)),
        Some("false" | "no" | "off" | "0") => Ok(Some(false)),
        Some(s) => Err(format!("route.options: parameter '{name}' expects bool, got '{s}'")),
    }
}

fn spec(id: &str, title: &str, desc: &str, tl: &str, mcp: &str, aliases: &[&str], params: Vec<ParamSpec>) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    s.tl_short = Some(tl.to_string()).filter(|t| !t.is_empty());
    s.mcp_name = Some(mcp.into());
    s.aliases = std::iter::once(mcp).chain(aliases.iter().copied()).map(String::from).collect();
    s.keywords = vec!["route".into()];
    s.params = params;
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "route.begin",
            "Begin route",
            "Start an interactive route at a pad (\"U3.7\") or point (\"x,y\"). Each following route.to is checked against the design rules and accepted or rejected.",
            "@",
            "route_begin",
            &["@"],
            vec![ParamSpec::required("from", ParamType::Text), text("layer"), len("width"), text("net")],
        ),
        Box::new(|e, p| rp(e.route_begin(p.str("from").unwrap(), opt(p, "layer"), given(p, "width").map(to_mm), opt(p, "net")))),
    )?;
    reg.register(
        spec(
            "route.to",
            "Route to",
            "Extend the active route with a straight segment to (x,y) or to a pad. Accepted: a tiny image of the head in terse mode. Rejected: REJECT text with the blocking item, clearances and the furthest legal point. `dx`,`dy` move relative to the head.",
            ">",
            "route_to",
            &[">"],
            vec![len("x"), len("y"), text("pad"), len("dx"), len("dy")],
        ),
        Box::new(|e, p| {
            if let Some(pad) = opt(p, "pad") {
                return rp(e.route_to_pad(pad));
            }
            match (given(p, "x"), given(p, "y"), given(p, "dx"), given(p, "dy")) {
                (Some(x), Some(y), None, None) => rp(e.route_to(to_mm(x), to_mm(y))),
                (None, None, Some(dx), Some(dy)) => match e.route.as_ref() {
                    Some(r) => {
                        let h = r.head;
                        rp(e.route_to_pt(Point::new(h.x + dx, h.y + dy)))
                    }
                    None => Reply::error("no active route"),
                },
                _ => Reply::error("route.to needs x and y, dx and dy, or pad"),
            }
        }),
    )?;
    reg.register(
        spec(
            "route.shove",
            "Route to, shoving",
            "Like route.to (x,y) but push-and-shove: other nets' unlocked tracks in the way are pushed aside, or ripped up and re-routed. All-or-nothing, one undo step.",
            ">!",
            "route_shove",
            &[">!"],
            vec![ParamSpec::required("x", ParamType::Length).unit("mm"), ParamSpec::required("y", ParamType::Length).unit("mm"), text("layer")],
        ),
        Box::new(|e, p| rp(e.route_to_shove(to_mm(p.length("x").unwrap()), to_mm(p.length("y").unwrap())))),
    )?;
    reg.register(
        spec(
            "route.via",
            "Route via",
            "Drop a via at the route head and continue on another copper layer.",
            "v",
            "route_via",
            &["v"],
            vec![ParamSpec::required("layer", ParamType::Text)],
        ),
        Box::new(|e, p| rp(e.route_via(p.str("layer").unwrap()))),
    )?;
    reg.register(
        spec(
            "route.auto",
            "Auto-route to target",
            "Auto-route the active route from its head to a pad (\"R12.1\") or point (\"x,y\") with a walkaround router (A*, vias allowed).",
            ">>",
            "route_auto",
            &[">>"],
            vec![ParamSpec::required("target", ParamType::Text)],
        ),
        Box::new(|e, p| rp(e.route_auto(p.str("target").unwrap()))),
    )?;
    reg.register(
        spec(
            "route.variants",
            "Route variants",
            "Auto-route one connection several different ways in parallel. Returns a ranked table and one image with all variants overlaid and numbered. Follow with route.pick.",
            "?alt",
            "route_variants",
            &["?alt"],
            vec![
                ParamSpec::required("from", ParamType::Text),
                ParamSpec::required("to", ParamType::Text),
                ParamSpec::optional("count", ParamType::Int, Value::Int(4)),
            ],
        ),
        Box::new(|e, p| rp(e.route_variants(p.str("from").unwrap(), p.str("to").unwrap(), p.int("count").unwrap().max(0) as usize))),
    )?;
    reg.register(
        spec(
            "route.pick",
            "Pick route variant",
            "Make one of the route.variants the active route (then route.commit).",
            "pick",
            "route_pick",
            &["pick"],
            vec![ParamSpec::required("index", ParamType::Int)],
        ),
        Box::new(|e, p| rp(e.route_pick(p.int("index").unwrap().max(0) as usize))),
    )?;
    reg.register(
        spec(
            "route.undo",
            "Undo route steps",
            "Remove the last N route steps (default 1).",
            "u",
            "route_undo",
            &["u"],
            vec![ParamSpec::optional("steps", ParamType::Int, Value::Int(1))],
        ),
        Box::new(|e, p| rp(e.route_undo(p.int("steps").unwrap().max(0) as usize))),
    )?;
    reg.register(
        spec("route.commit", "Commit route", "Commit the active route to the board (one undo step).", ".", "route_commit", &[".", "c"], vec![]),
        Box::new(|e, _| tx(e.route_commit())),
    )?;
    reg.register(
        spec("route.abort", "Abort route", "Discard the active route.", "x", "route_abort", &["x"], vec![]),
        Box::new(|e, _| tx(e.route_abort())),
    )?;
    reg.register(
        spec(
            "route.options",
            "Route options",
            "Configure route-step images (on/off, token budget, region size, terse mode) and the layers auto-routing may use (\"F.Cu,B.Cu\", \"all\" or \"default\"). Only the given settings change.",
            "",
            "route_options",
            &[],
            vec![
                text("images"),
                ParamSpec::optional("image_tokens", ParamType::Int, Value::Int(-1)),
                ParamSpec::optional("image_size", ParamType::Num, Value::Num(-1.0)).unit("mm"),
                text("terse"),
                ParamSpec::optional("terse_px", ParamType::Int, Value::Int(-1)),
                text("auto_layers"),
            ],
        ),
        Box::new(options),
    )?;
    reg.register(
        spec(
            "route.finish",
            "Auto-route everything",
            "Auto-route every remaining connection: walkaround routing first; where a connection has no free path, rip up the other nets' tracks/vias in the way, route it, and re-route what was ripped (kept only if fewer connections stay unrouted). One undoable change. `on` limits this run's layers.",
            "fin",
            "route_finish",
            &["fin"],
            vec![
                ParamSpec::optional("seconds", ParamType::Num, Value::Num(120.0)),
                ParamSpec::optional("rip", ParamType::Bool, Value::Bool(true)),
                text("on"),
            ],
        ),
        Box::new(|e, p| {
            let saved = e.auto_layers.clone();
            if let Some(l) = opt(p, "on") {
                if let Err(err) = e.set_auto_layers(Some(l)) {
                    return Reply::error(err.0);
                }
            }
            let r = e.finish(p.num("seconds").unwrap(), p.bool("rip").unwrap());
            e.auto_layers = saved;
            tx(r)
        }),
    )?;
    reg.register(
        spec(
            "route.auto_layers",
            "Auto-route layers",
            "Layers auto-routing may put tracks on: \"F.Cu,B.Cu\", \"all\", or \"default\" (every layer not typed power). Without a value, report the current setting.",
            "autolayers",
            "route_auto_layers",
            &["autolayers"],
            vec![text("layers")],
        ),
        Box::new(|e, p| tx(e.set_auto_layers(opt(p, "layers")))),
    )?;
    Ok(())
}

fn options(e: &mut Engine, p: &Params) -> Reply {
    let (images, terse) = match (flag(p, "images"), flag(p, "terse")) {
        (Ok(i), Ok(t)) => (i, t),
        (Err(m), _) | (_, Err(m)) => return Reply::error(m),
    };
    if let Some(i) = images {
        e.route_image.enabled = i;
    }
    if let Some(t) = p.int("image_tokens").filter(|v| *v >= 0) {
        e.route_image.tokens = t as u32;
    }
    if let Some(s) = p.num("image_size").filter(|v| *v >= 0.0) {
        e.route_image.size_mm = s;
    }
    if let Some(t) = terse {
        e.route_image.terse = t;
    }
    if let Some(px) = p.int("terse_px").filter(|v| *v >= 0) {
        e.route_image.terse_px = px.clamp(8, 512) as u32;
    }
    let layers_note = match opt(p, "auto_layers") {
        Some(l) => match e.set_auto_layers(Some(l)) {
            Ok(m) => format!("\n{m}"),
            Err(err) => return Reply::error(err.0),
        },
        None => String::new(),
    };
    let ri = e.route_image;
    Reply::text(
        format!(
            "route images {} @ {} tokens, {} mm; terse {}",
            if ri.enabled { "on" } else { "off" },
            ri.tokens,
            ri.size_mm,
            if ri.terse { format!("on ({} px image only on accept)", ri.terse_px) } else { "off".into() }
        ) + &layers_note,
    )
}
