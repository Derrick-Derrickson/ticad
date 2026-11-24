//! The routing family. Every handler calls today's `Engine` route method and returns its reply
//! untouched (terse mode, images and REJECT text included). The route in progress stays engine
//! state; `route.commit` is the only command here that commits a route (`route.finish` commits
//! its own undoable change, as `Engine::finish` does today).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::units::{to_mm, Point};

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
/// An optional text parameter with no default.
fn text(name: &str) -> ParamSpec {
    ParamSpec::optional_keep(name, ParamType::Text)
}
/// An optional length parameter with no default.
fn len(name: &str) -> ParamSpec {
    ParamSpec::optional_keep(name, ParamType::Length).unit("mm")
}
/// A whole-number parameter that must not be negative.
fn count(p: &Params, cmd: &str, name: &str) -> Result<usize, String> {
    let v = p.int(name).unwrap_or(0);
    usize::try_from(v).map_err(|_| format!("{cmd}: parameter '{name}' must not be negative, got {v}"))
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

fn spec(id: &str, title: &str, desc: &str, tl: &str, mcp: &str, aliases: &[&str], params: Vec<ParamSpec>, menu: &str, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    s.tl_short = Some(tl.to_string()).filter(|t| !t.is_empty());
    s.mcp_name = Some(mcp.into());
    s.aliases = std::iter::once(mcp).chain(aliases.iter().copied()).map(String::from).collect();
    s.keywords = vec!["route".into()];
    s.params = params;
    s.menu = Some(menu.into());
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "route.begin",
            "Begin route",
            "Start an interactive route at a pad (\"U3.7\") or a point (\"x,y\").",
            "@",
            "route_begin",
            &["@"],
            vec![ParamSpec::required("from", ParamType::Text), text("layer"), len("width"), text("net")],
            "Route/Begin",
            "route.begin U1.5 layer=F.Cu width=0.25",
        ),
        Box::new(|e, p| rp(e.route_begin(p.str("from").unwrap(), opt(p, "layer"), p.length("width").map(to_mm), opt(p, "net")))),
    )?;
    reg.register(
        spec(
            "route.to",
            "Route to",
            "Extend the active route with a straight segment to a point, a pad or an offset from the head.",
            ">",
            "route_to",
            &[">"],
            vec![len("x"), len("y"), text("pad"), len("dx"), len("dy")],
            "Route/To",
            "route.to x=188.73 y=118",
        ),
        Box::new(|e, p| {
            if let Some(pad) = opt(p, "pad") {
                return rp(e.route_to_pad(pad));
            }
            match (p.length("x"), p.length("y"), p.length("dx"), p.length("dy")) {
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
            "Extend the active route to a point, pushing aside or re-routing other nets' unlocked tracks in the way.",
            ">!",
            "route_shove",
            &[">!"],
            vec![ParamSpec::required("x", ParamType::Length).unit("mm"), ParamSpec::required("y", ParamType::Length).unit("mm")],
            "Route/To, shoving",
            "route.shove x=188.73 y=118",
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
            "Route/Via",
            "route.via B.Cu",
        ),
        Box::new(|e, p| rp(e.route_via(p.str("layer").unwrap()))),
    )?;
    reg.register(
        spec(
            "route.auto",
            "Auto-route to target",
            "Auto-route from the head of the active route to a pad (\"R12.1\") or a point (\"x,y\").",
            ">>",
            "route_auto",
            &[">>"],
            vec![ParamSpec::required("target", ParamType::Text)],
            "Route/Auto-route to target",
            "route.auto R12.1",
        ),
        Box::new(|e, p| rp(e.route_auto(p.str("target").unwrap()))),
    )?;
    reg.register(
        spec(
            "route.variants",
            "Route variants",
            "Auto-route one connection several different ways and return a ranked table and an overlay image.",
            "?alt",
            "route_variants",
            &["?alt"],
            vec![
                ParamSpec::required("from", ParamType::Text),
                ParamSpec::required("to", ParamType::Text),
                ParamSpec::optional("count", ParamType::Int, Value::Int(4)),
            ],
            "Route/Variants",
            "route.variants U1.5 R3.1 count=4",
        ),
        Box::new(|e, p| match count(p, "route.variants", "count") {
            Ok(n) => rp(e.route_variants(p.str("from").unwrap(), p.str("to").unwrap(), n)),
            Err(m) => Reply::error(m),
        }),
    )?;
    reg.register(
        spec(
            "route.pick",
            "Pick route variant",
            "Make one of the route variants the active route.",
            "pick",
            "route_pick",
            &["pick"],
            vec![ParamSpec::required("index", ParamType::Int)],
            "Route/Pick variant",
            "route.pick 1",
        ),
        Box::new(|e, p| match count(p, "route.pick", "index") {
            Ok(i) => rp(e.route_pick(i)),
            Err(m) => Reply::error(m),
        }),
    )?;
    reg.register(
        spec(
            "route.undo",
            "Undo route steps",
            "Remove the last route steps, one by default.",
            "u",
            "route_undo",
            &["u"],
            vec![ParamSpec::optional("steps", ParamType::Int, Value::Int(1))],
            "Route/Undo steps",
            "route.undo steps=2",
        ),
        Box::new(|e, p| match count(p, "route.undo", "steps") {
            Ok(n) => rp(e.route_undo(n)),
            Err(m) => Reply::error(m),
        }),
    )?;
    reg.register(
        spec("route.commit", "Commit route", "Commit the active route to the board as one undo step.", ".", "route_commit", &[".", "c"], vec![], "Route/Commit", "route.commit"),
        Box::new(|e, _| tx(e.route_commit())),
    )?;
    reg.register(
        spec("route.abort", "Abort route", "Discard the active route.", "x", "route_abort", &["x"], vec![], "Route/Abort", "route.abort"),
        Box::new(|e, _| tx(e.route_abort())),
    )?;
    reg.register(
        spec(
            "route.options",
            "Route options",
            "Configure route-step images, terse mode and the auto-routing layers, changing only the given settings.",
            "",
            "route_options",
            &[],
            vec![
                text("images"),
                ParamSpec::optional_keep("image_tokens", ParamType::Int),
                ParamSpec::optional_keep("image_size", ParamType::Num).unit("mm"),
                text("terse"),
                ParamSpec::optional_keep("terse_px", ParamType::Int),
                text("auto_layers"),
            ],
            "Route/Options",
            "route.options terse=on terse_px=28",
        ),
        Box::new(options),
    )?;
    reg.register(
        spec(
            "route.finish",
            "Auto-route everything",
            "Auto-route every remaining connection as one undoable change, optionally ripping up blocking tracks.",
            "fin",
            "route_finish",
            &["fin"],
            vec![
                ParamSpec::optional("seconds", ParamType::Num, Value::Num(120.0)),
                ParamSpec::optional("rip", ParamType::Bool, Value::Bool(true)),
                text("on"),
            ],
            "Route/Auto-route everything",
            "route.finish seconds=60 rip=true on=F.Cu,B.Cu",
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
            "Set or report the layers auto-routing may put tracks on.",
            "autolayers",
            "route_auto_layers",
            &["autolayers"],
            vec![text("layers")],
            "Route/Auto-route layers",
            "route.auto_layers layers=F.Cu,B.Cu",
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
    let (tokens, px) = (p.int("image_tokens"), p.int("terse_px"));
    if let Some(v) = [("image_tokens", tokens), ("terse_px", px)].into_iter().find_map(|(n, v)| v.filter(|v| *v < 0).map(|v| (n, v))) {
        return Reply::error(format!("route.options: parameter '{}' must not be negative, got {}", v.0, v.1));
    }
    if let Some(v) = p.num("image_size").filter(|v| *v < 0.0) {
        return Reply::error(format!("route.options: parameter 'image_size' must not be negative, got {v}"));
    }
    if let Some(l) = opt(p, "auto_layers") {
        // Validate first so a bad value leaves every setting unchanged.
        let saved = e.auto_layers.clone();
        let ok = e.set_auto_layers(Some(l));
        e.auto_layers = saved;
        if let Err(err) = ok {
            return Reply::error(err.0);
        }
    }
    if let Some(i) = images {
        e.route_image.enabled = i;
    }
    if let Some(t) = tokens {
        e.route_image.tokens = t as u32;
    }
    if let Some(s) = p.num("image_size") {
        e.route_image.size_mm = s;
    }
    if let Some(t) = terse {
        e.route_image.terse = t;
    }
    if let Some(px) = px {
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
