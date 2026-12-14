//! The routing family. Every handler calls today's `Engine` route method and returns its reply
//! untouched (terse mode, images and REJECT text included). The route in progress stays engine
//! state; `route.commit` is the only command here that commits a route (`route.finish` commits
//! its own undoable change, as `Engine::finish` does today).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError, Reply, ViaChoice, WidthChoice};
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{fmt_mm, to_mm, Nm, Point};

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

#[allow(clippy::too_many_arguments)] // private command-spec builder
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

/// `route.break`: split track `uuid` at the point of it nearest `at`, or at its middle
/// (REQ_RTE_083).
fn route_break(e: &mut Engine, uuid: &str, at: Option<Point>) -> Result<String, EngineError> {
    let t = e
        .board()?
        .tracks
        .iter()
        .find(|t| t.uuid == uuid)
        .cloned()
        .ok_or_else(|| EngineError(format!("route.break: no track has UUID {uuid}")))?;
    let at = at.unwrap_or_else(|| ticad_route::edit::break_track::middle(&t));
    let ops = ticad_route::edit::break_at(&t, at).map_err(|x| EngineError(format!("route.break: {x}")))?;
    let (q, new) = match &ops[..] {
        [_, ticad_core::Op::AddTrack(n)] => (n.endpoints().0, n.uuid.clone()),
        _ => return Err(EngineError("route.break: unexpected break result".into())),
    };
    e.apply(ops)?;
    Ok(format!("broke track {uuid} at {},{} mm; the second part is {new}", fmt_mm(q.x), fmt_mm(q.y)))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = spec(
        "route.break",
        "Break Track",
        "Split a track segment or arc into two connected parts at the point of it nearest (x, y) mm, or at its middle; both keep its net, width, layer and lock, and the first keeps its UUID.",
        "",
        "route_break",
        &[],
        vec![
            ParamSpec::required("track", ParamType::Text).doc("UUID of the track or arc to break."),
            len("x").doc("X of the break point in mm, snapped onto the track; with y, or neither for the middle."),
            len("y").doc("Y of the break point in mm, snapped onto the track; with x, or neither for the middle."),
        ],
        "Route/Break Track",
        "route.break 3f0c9a5e-0000-4000-8000-000000000001 x=120 y=80",
    );
    s.keywords.extend(["break", "split", "cut", "track", "segment", "arc"].map(String::from));
    reg.register(
        s,
        Box::new(|e, p| {
            let track = p.str("track").unwrap_or_default().trim().to_owned();
            match (p.length("x"), p.length("y")) {
                (Some(x), Some(y)) => tx(route_break(e, &track, Some(Point::new(x, y)))),
                (None, None) => tx(route_break(e, &track, None)),
                _ => Reply::error("route.break: give both x and y, or neither to break at the middle"),
            }
        }),
    )?;
    reg.register(
        spec(
            "route.begin",
            "Begin Route",
            "Start an interactive route at a pad (\"U3.7\") or a point (\"x,y\"); each following route_to is checked against the design rules and accepted or rejected.",
            "@",
            "route_begin",
            &["@"],
            vec![
                ParamSpec::required("from", ParamType::Text).doc("Start: a pad \"U3.7\" or a point \"x,y\" in mm (inherits the net of copper there)."),
                text("layer").doc("Starting copper layer (default: the pad's first copper layer, else F.Cu)."),
                len("width").doc("Track width in mm (default: the netclass width)."),
                text("net").doc("Net name when starting from a bare point with no copper."),
            ],
            "Route/Begin",
            "route.begin U1.5 layer=F.Cu width=0.25",
        ),
        Box::new(|e, p| rp(e.route_begin(p.str("from").unwrap(), opt(p, "layer"), p.length("width").map(to_mm), opt(p, "net")))),
    )?;
    reg.register(
        spec(
            "route.to",
            "Route to Point",
            "Extend the active route with a straight segment to (x, y) mm, to a pad, or by an offset (dx, dy) from the head; accepted steps return only a tiny image of the head (terse mode, the default; no text), and rejected steps return REJECT text with the blocking item, required and actual clearance and the furthest legal point (head unchanged).",
            ">",
            "route_to",
            &[">"],
            vec![
                len("x").doc("Target X in mm."),
                len("y").doc("Target Y in mm."),
                text("pad").doc("Or a target pad \"R12.1\" (a straight segment to its centre)."),
                len("dx").doc("Offset from the head in mm, used with dy."),
                len("dy").doc("Offset from the head in mm, used with dx."),
                text("at").doc("Or a target point 'X,Y' or 'ref:NAME'."),
            ],
            "Route/To",
            "route.to x=188.73 y=118",
        ),
        Box::new(|e, p| {
            if let Some(pad) = opt(p, "pad") {
                return rp(e.route_to_pad(pad));
            }
            if let Some(at) = opt(p, "at") {
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return rp(Err(err)),
                };
                return match crate::guides::parse_typed_point(
                    board,
                    at,
                    ticad_model::numeric::LengthUnit::Mm,
                ) {
                    Ok(pt) => rp(e.route_to_pt(pt)),
                    Err(msg) => Reply::error(msg),
                };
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
                _ => Reply::error("route.to needs x and y, dx and dy, pad, or at"),
            }
        }),
    )?;
    reg.register(
        spec(
            "route.shove",
            "Route with Shove",
            "Like route_to (x, y) but push-and-shove: other nets' unlocked tracks in the way are pushed aside around the new segment, keeping their end points (and pushing further tracks if needed, up to 6 lines); if that cannot make room they are ripped up and re-routed instead, all-or-nothing as one undo step, and the reply says what moved.",
            ">!",
            "route_shove",
            &[">!"],
            vec![
                ParamSpec::required("x", ParamType::Length).unit("mm").doc("Target X in mm."),
                ParamSpec::required("y", ParamType::Length).unit("mm").doc("Target Y in mm."),
                // Accepted for the v0.2.0 MCP tool, which took a layer and ignored it; the shove stays on the head's layer.
                text("layer").doc("Accepted for v0.2.0 callers and ignored: the shove stays on the head's layer."),
            ],
            "Route/To, shoving",
            "route.shove x=188.73 y=118",
        ),
        Box::new(|e, p| rp(e.route_to_shove(to_mm(p.length("x").unwrap()), to_mm(p.length("y").unwrap())))),
    )?;
    reg.register(
        spec(
            "route.follow",
            "Follow Contour",
            "Follow a board edge, flex outline or existing route at the given offset (never less than the resolved clearance) from the head to the cursor's projection onto it, with arcs where the guide has arcs.",
            "follow",
            "route_follow",
            &["follow"],
            vec![
                ParamSpec::required("item", ParamType::Text).doc("Guide item: \"edge\", a flex region name/UUID, a track UUID, or a routed net name."),
                ParamSpec::required("offset", ParamType::Length).unit("mm").doc("Offset distance in mm (clamped to at least the resolved clearance)."),
                len("x").doc("Cursor X in mm."),
                len("y").doc("Cursor Y in mm."),
                text("to").doc("Or a cursor target \"x,y\" in mm or pad \"R12.1\"."),
            ],
            "Route/Follow contour",
            "route.follow edge 0.5 x=182.69 y=116.84",
        ),
        Box::new(|e, p| {
            rp(e.route_follow(
                p.str("item").unwrap(),
                p.length("offset").unwrap(),
                p.length("x"),
                p.length("y"),
                opt(p, "to"),
            ))
        }),
    )?;
    reg.register(
        spec(
            "route.via",
            "Place Via",
            "Drop a via (or named single-via structure) at the route head and continue on another copper layer (or toggle the active layer pair when layer is omitted); the reply is an image of the head.",
            "v",
            "route_via",
            &["v"],
            vec![
                text("layer").doc("Layer to continue on after the via (\"B.Cu\", \"In1.Cu\", \"L2\", ...), or omit to toggle between the active layer pair."),
                text("structure").doc("Optional named single-via structure to place as one group at the route head."),
            ],
            "Route/Via",
            "route.via B.Cu",
        ),
        Box::new(|e, p| rp(e.route_via_with_structure(opt(p, "layer"), opt(p, "structure")))),
    )?;
    reg.register(
        spec(
            "route.auto",
            "Auto-Route to Target",
            "Auto-route from the head of the active route to a pad (\"R12.1\") or a point (\"x,y\") with a walkaround router (A*, vias allowed); every segment is verified by the exact rule checker.",
            ">>",
            "route_auto",
            &[">>"],
            vec![ParamSpec::required("target", ParamType::Text).doc("Target pad \"R12.1\" or point \"x,y\" in mm.")],
            "Route/Auto-route to target",
            "route.auto R12.1",
        ),
        Box::new(|e, p| rp(e.route_auto(p.str("target").unwrap()))),
    )?;
    reg.register(
        spec(
            "route.variants",
            "Generate Route Variants",
            "Auto-route one connection several different ways in parallel (layers, via and bend costs, grid pitch), returning a ranked table and one image with all variants overlaid and numbered; follow with route_pick.",
            "?alt",
            "route_variants",
            &["?alt"],
            vec![
                ParamSpec::required("from", ParamType::Text).doc("Start pad, e.g. \"U3.7\"."),
                ParamSpec::required("to", ParamType::Text).doc("Target pad, e.g. \"R12.1\"."),
                ParamSpec::optional("count", ParamType::Int, Value::Int(4)).doc("Number of variants (default 4)."),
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
            "Pick Route Variant",
            "Make one of the route_variants the active route (then route_commit).",
            "pick",
            "route_pick",
            &["pick"],
            vec![ParamSpec::required("index", ParamType::Int).doc("Number of the variant to make active, as numbered in the route_variants table.")],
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
            "Undo Route Steps",
            "Remove the last route steps, one by default.",
            "u",
            "route_undo",
            &["u"],
            vec![ParamSpec::optional("steps", ParamType::Int, Value::Int(1)).doc("Number of route steps to remove (default 1).")],
            "Route/Undo steps",
            "route.undo steps=2",
        ),
        Box::new(|e, p| match count(p, "route.undo", "steps") {
            Ok(n) => match crate::tools::steps::step_back_route(e, n) {
                Ok(reply) => reply,
                Err(m) => Reply::error(m),
            },
            Err(m) => Reply::error(m),
        }),
    )?;
    reg.register(
        spec("route.commit", "Commit Route", "Commit the active route to the board as one undo step.", ".", "route_commit", &[".", "c"], vec![], "Route/Commit", "route.commit"),
        Box::new(|e, _| tx(e.route_commit())),
    )?;
    reg.register(
        spec("route.abort", "Abort Route", "Discard the active route.", "x", "route_abort", &["x"], vec![], "Route/Abort", "route.abort"),
        Box::new(|e, _| tx(e.route_abort())),
    )?;
    reg.register(
        spec(
            "route.options",
            "Set Route Options",
            "Configure route-step images (on/off, token budget, region size), terse replies (on over MCP by default) and the auto-routing layers, changing only the given settings.",
            "",
            "route_options",
            &[],
            vec![
                ParamSpec::optional_keep("images", ParamType::Bool).doc("Attach an image to each route step (default true)."),
                ParamSpec::optional_keep("image_tokens", ParamType::Int).doc("Tokens per route-step image (default 192)."),
                ParamSpec::optional_keep("image_size", ParamType::Num).unit("mm").doc("Route-step image region size in mm (default 6)."),
                ParamSpec::optional_keep("terse", ParamType::Bool).doc("Terse replies (default true over MCP): an accepted step returns only a small square image of the head, no text; a rejected step returns the full text."),
                ParamSpec::optional_keep("terse_px", ParamType::Int).doc("Side of the terse image in pixels (default 28, about 1 vision token)."),
                text("auto_layers").doc("Layers auto-routing (route_auto, route_variants, route_finish) may put tracks on: \"F.Cu,B.Cu\", \"all\", or \"default\" (every layer not typed power)."),
                text("mode").doc("Conflict mode: \"reject\", \"stop\", \"ignore\", \"walkaround\", or \"shove\"."),
                text("corner").doc("Corner style: \"45\" (default), \"90\", \"any\", \"arc45\", or \"arc90\"."),
                text("posture").doc("Two-segment posture: \"auto\" (default), \"diagonal_first\", or \"straight_first\"."),
                text("width").doc("Track width: \"rule\" (default, from netclass) or a length in mm (e.g. \"0.25\")."),
                text("via").doc("Via size/drill: \"rule\" (default, from netclass) or \"<size>/<drill>\" in mm (e.g. \"0.6/0.3\")."),
                text("arc_radius").doc("Corner arc radius for arc45/arc90: \"auto\" (default) or a length in mm."),
                ParamSpec::optional_keep("shove_vias", ParamType::Bool).doc("Allow shoving vias in shove mode (default true)."),
                ParamSpec::optional_keep("loop_removal", ParamType::Bool).doc("Remove redundant same-net loops automatically (default true)."),
                ParamSpec::optional_keep("neck_down", ParamType::Bool).doc("Automatically narrow track width to the rule minimum through narrow gaps (default true)."),
                text("optimiser").doc("Live route optimiser effort: \"off\", \"low\", \"medium\" (default), or \"high\"."),
            ],
            "Route/Options",
            "route.options terse=on terse_px=28",
        ),
        Box::new(options),
    )?;
    reg.register(
        spec(
            "route.finish",
            "Auto-Route Everything",
            "Auto-route every remaining connection: walkaround routing first; where a connection has no free path, rip up the other nets' tracks and vias in the way, route it, and re-route what was ripped (kept only if fewer connections stay unrouted), as one undoable change; refill zones and run drc afterwards.",
            "fin",
            "route_finish",
            &["fin"],
            vec![
                ParamSpec::optional("seconds", ParamType::Num, Value::Num(120.0)).doc("Time budget in seconds (default 120)."),
                ParamSpec::optional("rip", ParamType::Bool, Value::Bool(true)).doc("Allow ripping up other nets (default true)."),
                text("on").doc("Layers the auto-router may use for this run, as for route_options auto_layers (default: the current setting)."),
            ],
            "Route/Auto-route everything",
            "route.finish seconds=60 rip=true on=F.Cu,B.Cu",
        ),
        Box::new(|e, p| {
            let saved = e.auto_layers.clone();
            if let Some(l) = opt(p, "on")
                && let Err(err) = e.set_auto_layers(Some(l)) {
                    return Reply::error(err.0);
                }
            let r = e.finish_reply(p.num("seconds").unwrap(), p.bool("rip").unwrap());
            e.auto_layers = saved;
            r
        }),
    )?;
    reg.register(
        spec(
            "route.auto_layers",
            "Set Auto-Route Layers",
            "Set or report the layers auto-routing may put tracks on.",
            "autolayers",
            "route_auto_layers",
            &["autolayers"],
            vec![text("layers").doc("Layers auto-routing may put tracks on, as for route_options auto_layers; omit to report the current setting.")],
            "Route/Auto-route layers",
            "route.auto_layers layers=F.Cu,B.Cu",
        ),
        Box::new(|e, p| tx(e.set_auto_layers(opt(p, "layers")))),
    )?;
    reg.register(
        spec(
            "route.arc_radius",
            "Set Arc Corner Radius",
            "Set, step (+ or -), or report the corner arc radius for arc45 and arc90 routing.",
            "",
            "route_arc_radius",
            &[],
            vec![text("value").doc("Arc radius in mm (e.g. \"1.0\"), \"auto\", \"+\" to increase, \"-\" to decrease, or omit to report.")],
            "Route/Arc radius",
            "route.arc_radius 1.0",
        ),
        Box::new(arc_radius_cmd),
    )?;
    Ok(())
}

fn parse_width_choice(s: &str) -> Result<WidthChoice, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("rule") || t.eq_ignore_ascii_case("auto") {
        return Ok(WidthChoice::Rule);
    }
    let nm = parse_length(t, LengthUnit::Mm).map_err(|e| format!("invalid width '{s}': {e}"))?;
    if nm <= 0 {
        return Err(format!("width must be positive, got '{s}'"));
    }
    Ok(WidthChoice::Fixed(nm))
}

fn parse_via_choice(s: &str) -> Result<ViaChoice, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("rule") || t.eq_ignore_ascii_case("auto") {
        return Ok(ViaChoice::Rule);
    }
    let Some((sz, dr)) = t.split_once('/') else {
        return Err(format!("invalid via '{s}' (expected 'rule' or '<size>/<drill>' in mm, e.g. '0.6/0.3')"));
    };
    let size = parse_length(sz.trim(), LengthUnit::Mm).map_err(|e| format!("invalid via size '{sz}': {e}"))?;
    let drill = parse_length(dr.trim(), LengthUnit::Mm).map_err(|e| format!("invalid via drill '{dr}': {e}"))?;
    if size <= 0 || drill <= 0 {
        return Err(format!("via size and drill must be positive, got '{s}'"));
    }
    if drill >= size {
        return Err(format!("via drill must be smaller than size, got '{s}'"));
    }
    Ok(ViaChoice::Fixed { size, drill })
}

fn parse_arc_radius(s: &str) -> Result<Option<Nm>, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("auto") || t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("rule") {
        return Ok(None);
    }
    let nm = parse_length(t, LengthUnit::Mm).map_err(|e| format!("invalid arc_radius '{s}': {e}"))?;
    if nm <= 0 {
        return Err(format!("arc_radius must be positive, got '{s}'"));
    }
    Ok(Some(nm))
}

fn arc_radius_cmd(e: &mut Engine, p: &Params) -> Reply {
    if let Some(raw) = opt(p, "value") {
        let next = match ticad_engine::arc_corner::parse_arc_radius_arg(raw, e.route_settings.arc_radius) {
            Ok(v) => v,
            Err(err) => return Reply::error(format!("route.arc_radius: {err}")),
        };
        e.route_settings.arc_radius = next;
        if let Some(r) = e.route.as_mut() {
            r.set_arc_radius(next);
        }
    }
    let arc_s = match e.route_settings.arc_radius {
        None => "auto".into(),
        Some(r) => format!("{}mm", fmt_mm(r)),
    };
    Reply::text(format!("arc_radius={arc_s}"))
}

fn options(e: &mut Engine, p: &Params) -> Reply {
    let (images, terse) = (p.bool("images"), p.bool("terse"));
    let (tokens, px) = (p.int("image_tokens"), p.int("terse_px"));
    if let Some(v) = [("image_tokens", tokens), ("terse_px", px)].into_iter().find_map(|(n, v)| v.filter(|v| *v < 0).map(|v| (n, v))) {
        return Reply::error(format!("route.options: parameter '{}' must not be negative, got {}", v.0, v.1));
    }
    if let Some(v) = p.num("image_size").filter(|v| *v < 0.0) {
        return Reply::error(format!("route.options: parameter 'image_size' must not be negative, got {v}"));
    }
    let parsed_mode = match opt(p, "mode").map(ticad_engine::ConflictMode::parse).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_corner = match opt(p, "corner").map(ticad_engine::CornerStyle::parse).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_posture = match opt(p, "posture").map(ticad_engine::Posture::parse).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_optimiser = match opt(p, "optimiser").map(ticad_engine::OptimiserEffort::parse).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_width = match opt(p, "width").map(parse_width_choice).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_via = match opt(p, "via").map(parse_via_choice).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_arc_radius = match opt(p, "arc_radius").map(parse_arc_radius).transpose() {
        Ok(v) => v,
        Err(err) => return Reply::error(format!("route.options: {err}")),
    };
    let parsed_shove_vias = p.bool("shove_vias");
    let parsed_loop_removal = p.bool("loop_removal");
    let parsed_neck_down = p.bool("neck_down");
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
    let settings_changed = parsed_mode.is_some()
        || parsed_corner.is_some()
        || parsed_posture.is_some()
        || parsed_optimiser.is_some()
        || parsed_width.is_some()
        || parsed_via.is_some()
        || parsed_arc_radius.is_some()
        || parsed_shove_vias.is_some()
        || parsed_loop_removal.is_some()
        || parsed_neck_down.is_some();
    if let Some(m) = parsed_mode {
        e.route_settings.conflict_mode = m;
    }
    if let Some(c) = parsed_corner {
        e.route_settings.corner_style = c;
    }
    if let Some(po) = parsed_posture {
        e.route_settings.posture = po;
    }
    if let Some(w) = parsed_width {
        e.route_settings.width_choice = w;
    }
    if let Some(v) = parsed_via {
        e.route_settings.via_choice = v;
    }
    if let Some(ar) = parsed_arc_radius {
        e.route_settings.arc_radius = ar;
    }
    if let Some(o) = parsed_optimiser {
        e.route_settings.optimiser_effort = o;
    }
    if let Some(sv) = parsed_shove_vias {
        e.route_settings.shove_vias = sv;
    }
    if let Some(lr) = parsed_loop_removal {
        e.route_settings.loop_removal = lr;
    }
    if let Some(nd) = parsed_neck_down {
        e.route_settings.neck_down = nd;
    }
    if settings_changed && let Some(r) = e.route.as_mut() {
        r.settings = e.route_settings.clone();
        r.bump_rev();
        if let Some(po) = parsed_posture {
            r.set_posture(po);
        }
        e.persist_route_to_journal();
    }
    let layers_note = match opt(p, "auto_layers") {
        Some(l) => match e.set_auto_layers(Some(l)) {
            Ok(m) => format!("\n{m}"),
            Err(err) => return Reply::error(err.0),
        },
        None => String::new(),
    };
    let settings_note = if settings_changed || p.0.is_empty() {
        let s = &e.route_settings;
        let width_s = match s.width_choice {
            WidthChoice::Rule => "rule".into(),
            WidthChoice::Fixed(w) => format!("{}mm", fmt_mm(w)),
        };
        let via_s = match s.via_choice {
            ViaChoice::Rule => "rule".into(),
            ViaChoice::Fixed { size, drill } => format!("{}/{}mm", fmt_mm(size), fmt_mm(drill)),
        };
        let arc_s = match s.arc_radius {
            None => "auto".into(),
            Some(r) => format!("{}mm", fmt_mm(r)),
        };
        format!(
            "\nsettings: mode={} corner={} posture={} width={} via={} arc_radius={} shove_vias={} loop_removal={} neck_down={} optimiser={}",
            s.conflict_mode, s.corner_style, s.posture, width_s, via_s, arc_s, s.shove_vias, s.loop_removal, s.neck_down, s.optimiser_effort
        )
    } else {
        String::new()
    };
    let ri = e.route_image;
    Reply::text(
        format!(
            "route images {} @ {} tokens, {} mm; terse {}",
            if ri.enabled { "on" } else { "off" },
            ri.tokens,
            ri.size_mm,
            if ri.terse { format!("on ({} px image only on accept)", ri.terse_px) } else { "off".into() }
        ) + &layers_note
            + &settings_note,
    )
}
