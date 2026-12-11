//! Zones, rule areas and net classes, over the engine's structure methods.
//!
//! Zone settings are `key=value` words. In tl they stay bare words (`zone.add GND F.Cu
//! clearance=0.3`) because `settings` is a trailing-words parameter (`ParamSpec::rest`): words
//! naming no declared parameter, and positional values past it, are collected into it. For
//! `zone.add` and `zone.keepout` that includes a rectangle `X0,Y0 X1,Y1` or `poly X,Y X,Y X,Y`
//! given as bare words; MCP-style `rect` and `points` parameters (as `board.outline`) work too.

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{Engine, Outline, Reply};

fn text_or(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

/// An optional list parameter with no default: over MCP a JSON array, in tl comma- or space-separated text.
fn list(name: &str, ty: ParamType) -> ParamSpec {
    ParamSpec::optional_keep(name, ty)
}

fn words(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

/// Exactly `n` comma-separated numbers, every field parsed strictly.
fn nums(s: &str, n: usize) -> Option<Vec<f64>> {
    let v: Option<Vec<f64>> = s.split(',').map(|x| x.trim().parse().ok()).collect();
    v.filter(|v| v.len() == n)
}

fn poly(pts: &[&str]) -> Option<Outline> {
    let v: Option<Vec<(f64, f64)>> = pts.iter().map(|p| nums(p, 2).map(|v| (v[0], v[1]))).collect();
    v.filter(|v| v.len() >= 3).map(Outline::Poly)
}

/// The zone outline from `rect`, `points` or the bare shape words (`X0,Y0 X1,Y1` or
/// `poly X,Y ...`); none given means the board outline. More than one source is an error.
pub(crate) fn shape(p: &Params, bare: &[&str]) -> Result<Option<Outline>, String> {
    let (rect, points) = (p.str("rect").unwrap_or("").trim(), p.str("points").unwrap_or("").trim());
    if [!rect.is_empty(), !points.is_empty(), !bare.is_empty()].iter().filter(|b| **b).count() > 1 {
        return Err("give one outline: rect, points, or bare 'X0,Y0 X1,Y1' / 'poly X,Y ...'".into());
    }
    if !points.is_empty() {
        return poly(&words(points)).map(Some).ok_or_else(|| "points: expected 'x,y x,y x,y ...' (three or more) in mm".into());
    }
    if !rect.is_empty() {
        return nums(rect, 4).map(|v| Some(Outline::Rect { x0: v[0], y0: v[1], x1: v[2], y1: v[3], r: 0.0 })).ok_or_else(|| "rect: expected x0,y0,x1,y1 in mm".into());
    }
    let usage = "shape: expected 'X0,Y0 X1,Y1' or 'poly X,Y X,Y X,Y ...' in mm";
    match bare {
        [] => Ok(None),
        ["poly", rest @ ..] => poly(rest).map(Some).ok_or_else(|| usage.into()),
        [a, b] => match (nums(a, 2), nums(b, 2)) {
            (Some(a), Some(b)) => Ok(Some(Outline::Rect { x0: a[0], y0: a[1], x1: b[0], y1: b[1], r: 0.0 })),
            _ => Err(usage.into()),
        },
        _ => Err(usage.into()),
    }
}

fn add(e: &mut Engine, net: Option<&str>, p: &Params) -> Reply {
    let layers: Vec<String> = p.str("layers").unwrap_or("").split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
    let all = words(p.str("settings").unwrap_or(""));
    let (kv, bare): (Vec<&str>, Vec<&str>) = all.into_iter().partition(|w| w.contains('='));
    let outline = match shape(p, &bare) {
        Ok(s) => s,
        Err(m) => return Reply::error(m),
    };
    match ZoneSettings::parse(&kv) {
        Ok(z) => reply(e.add_zone(net, &layers, outline, &z)),
        Err(m) => Reply::error(m),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("zone.add", "Add Copper Zone");
    s.description = "Add a copper zone of `net` (without a net, a rule area) on `layers` (comma-separated), bounded by `rect` x0,y0,x1,y1 or `points` x,y x,y ... in mm or by the board outline, with `settings` as bare key=value words (clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N, for rule areas tracks=no vias=yes pads=yes pour=no footprints=yes), filled at once; one undo step.".into();
    s.keywords = vec!["pour".into(), "copper".into(), "plane".into()];
    s.menu = Some("Edit/Add zone".into());
    s.aliases = vec!["zone".into()];
    s.tl_short = Some("zone".into());
    s.mcp_name = Some("zone_add".into());
    s.params = vec![text_or("net").doc("Net of the zone; omit for a rule area (keepout)."), ParamSpec::required("layers", ParamType::TextList).doc("Layers, e.g. [\"In1.Cu\"] or \"F.Cu,B.Cu\"."), text_or("settings").rest().doc("key=value settings, space-separated: clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N; for rule areas tracks=no vias=yes pads=yes pour=no footprints=yes."), list("rect", ParamType::NumList).doc("Rectangle [x0, y0, x1, y1] in mm (default: the board outline)."), list("points", ParamType::PointList).doc("Or a polygon [[x, y], ...] in mm.")];
    s.example = Some("zone GND F.Cu 100,100 110,110 clearance=0.3".into());
    r.register(s, Box::new(|e, p| add(e, Some(p.str("net").unwrap_or("")).filter(|n| !n.is_empty()), p)))?;

    let mut s = CommandSpec::new("zone.keepout", "Add Rule Area");
    s.description = "Add a rule area (keepout) on `layers`, bounded by `rect`, `points` or the board outline, with `settings` as bare key=value words (tracks=no vias=yes pads=yes fill=no|pour=no footprints=yes name=N), the same form as `area.add keepout` with the same parameters.".into();
    s.keywords = vec!["rule area".into(), "keep out".into()];
    s.menu = Some("Edit/Add rule area".into());
    s.aliases = vec!["keepout".into()];
    s.tl_short = Some("keepout".into());
    s.params = vec![ParamSpec::required("layers", ParamType::Text), text_or("settings").rest(), text_or("rect"), text_or("points")];
    s.example = Some("keepout F.Cu tracks=no".into());
    r.register(s, Box::new(|e, p| super::area::add_kind(e, "keepout", p)))?;

    let mut s = CommandSpec::new("zone.set", "Change Zone Settings");
    s.description = "Change settings of zones and rule areas selected by name, NET, NET@LAYER or uuid prefix (see zone_list), given as bare key=value words as for zone_add, then refill.".into();
    s.keywords = vec!["zone".into(), "clearance".into(), "priority".into()];
    s.menu = Some("Edit/Zone settings".into());
    s.aliases = vec!["zoneset".into()];
    s.tl_short = Some("zoneset".into());
    s.mcp_name = Some("zone_set".into());
    s.params = vec![
        ParamSpec::required("select", ParamType::Text).doc("Zone name, NET, NET@LAYER, or uuid prefix."),
        ParamSpec::required("settings", ParamType::Text).rest().doc("key=value settings, space-separated, as for zone_add."),
    ];
    s.example = Some("zoneset GND clearance=0.25".into());
    r.register(
        s,
        Box::new(|e, p| match ZoneSettings::parse(&words(p.str("settings").unwrap_or(""))) {
            Ok(z) => reply(e.set_zone(p.str("select").unwrap_or(""), &z)),
            Err(m) => Reply::error(m),
        }),
    )?;

    let mut s = CommandSpec::new("zone.list", "List Zones");
    s.description = "List the zones and rule areas with their settings.".into();
    s.keywords = vec!["zones".into(), "list".into(), "rule areas".into()];
    s.menu = Some("Edit/List zones".into());
    s.aliases = vec!["?z".into()];
    s.tl_short = Some("?z".into());
    s.example = Some("zone.list".into());
    r.register(s, Box::new(|e, _| reply(e.zones_text())))?;

    let mut s = CommandSpec::new("zone.fill_all", "Refill All Zones");
    s.description = "Refill all copper zones (native filler), which is needed after routing because stale fills cause false shorts.".into();
    s.keywords = vec!["fill".into(), "pour".into()];
    s.menu = Some("Edit/Refill zones".into());
    s.aliases = vec!["zones_fill".into()];
    s.mcp_name = Some("zones_fill".into());
    s.example = Some("zone.fill_all".into());
    r.register(s, Box::new(|e, _| e.fill_all_reply()))?;

    let mut s = CommandSpec::new("zone.fill_stale", "Refill Out-of-Date Zones");
    s.description = "Refill only the zones that are out of date (listed in the DRC warning), leaving the others as they are in one undo step.".into();
    s.keywords = vec!["fill".into(), "pour".into(), "stale".into()];
    s.menu = Some("Edit/Refill stale zones".into());
    s.mcp_name = Some("zones_fill_stale".into());
    s.example = Some("zone.fill_stale".into());
    r.register(s, Box::new(|e, _| reply(e.fill_stale_zones())))?;

    let mut s = CommandSpec::new("netclass.set", "Set Net Class");
    s.description = "Create or change a netclass in the project file and re-read the rules, with `settings` as bare key=value words (clearance=0.15 width=0.25 via=0.6/0.3 nets=GND,+3V3,/USB* also=/I2C_.*, net patterns being wildcards or whole-name regular expressions).".into();
    s.keywords = vec!["netclass".into(), "width".into(), "clearance".into()];
    s.menu = Some("Edit/Net class".into());
    s.aliases = vec!["netclass".into()];
    s.tl_short = Some("netclass".into());
    s.mcp_name = Some("netclass_set".into());
    s.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Netclass name; created when it does not exist yet."),
        ParamSpec::required("settings", ParamType::Text).rest().doc("key=value settings, space-separated: clearance=0.15 width=0.25 via=0.6/0.3 nets=GND,+3V3,/USB* (net patterns, * and ? wildcards)."),
    ];
    s.example = Some("netclass Power width=0.5".into());
    r.register(
        s,
        Box::new(|e, p| match NetclassSettings::parse(&words(p.str("settings").unwrap_or(""))) {
            Ok(n) => reply(e.set_netclass(p.str("name").unwrap_or(""), &n)),
            Err(m) => Reply::error(m),
        }),
    )
}
