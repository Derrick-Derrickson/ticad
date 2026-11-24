//! Zones, rule areas and net classes, over the engine's structure methods.

use crate::commands::{reply, words};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::structure::{NetclassSettings, ZoneSettings};
use ticad_engine::{parse_xy, Engine, Outline, Reply};

const ZONE_SETTINGS: &str = "`settings`: space-separated key=value: clearance=0.2 min=0.25 priority=1 thermal=0.5,0.5 connect=thermal|solid|none islands=remove|keep|AREA name=N; for rule areas tracks=no vias=yes pads=yes pour=no footprints=yes.";

fn text_or(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

/// `X0,Y0 X1,Y1` or `poly X,Y X,Y X,Y ...` (mm); empty means the board outline.
fn parse_shape(s: &str) -> Result<Option<Outline>, String> {
    let w = words(s);
    if w.is_empty() {
        return Ok(None);
    }
    let usage = "shape: 'X0,Y0 X1,Y1' or 'poly X,Y X,Y X,Y ...' in mm";
    if w[0] == "poly" {
        let pts: Option<Vec<(f64, f64)>> = w[1..].iter().map(|p| parse_xy(p)).collect();
        return pts.filter(|v| v.len() >= 3).map(|v| Some(Outline::Poly(v))).ok_or_else(|| usage.into());
    }
    match (parse_xy(w[0]), w.get(1).and_then(|p| parse_xy(p)), w.len()) {
        (Some(a), Some(b), 2) => Ok(Some(Outline::Rect { x0: a.0, y0: a.1, x1: b.0, y1: b.1, r: 0.0 })),
        _ => Err(usage.into()),
    }
}

fn add(e: &mut Engine, net: Option<&str>, p: &Params) -> Reply {
    let layers: Vec<String> = p.str("layers").unwrap_or("").split(',').filter(|l| !l.is_empty()).map(str::to_owned).collect();
    let shape = match parse_shape(p.str("shape").unwrap_or("")) {
        Ok(s) => s,
        Err(m) => return Reply::error(m),
    };
    let z = match ZoneSettings::parse(&words(p.str("settings").unwrap_or(""))) {
        Ok(z) => z,
        Err(m) => return Reply::error(m),
    };
    reply(e.add_zone(net, &layers, shape, &z))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("zone.add", "Add copper zone");
    s.description = format!("Add a copper zone of `net` on `layers` (comma-separated), bounded by `shape` (default: the board outline). {ZONE_SETTINGS} Zones are filled at once; undo history is cleared.");
    s.keywords = vec!["pour".into(), "copper".into(), "plane".into()];
    s.aliases = vec!["zone".into()];
    s.tl_short = Some("zone".into());
    s.mcp_name = Some("zone_add".into());
    s.params = vec![ParamSpec::required("net", ParamType::Text), ParamSpec::required("layers", ParamType::Text), text_or("shape"), text_or("settings")];
    s.example = Some("zone GND F.Cu".into());
    r.register(s, Box::new(|e, p| add(e, p.str("net"), p)))?;

    let mut s = CommandSpec::new("zone.keepout", "Add rule area");
    s.description = format!("Add a rule area (keepout) on `layers`, bounded by `shape` (default: the board outline). {ZONE_SETTINGS}");
    s.keywords = vec!["rule area".into(), "keep out".into()];
    s.aliases = vec!["keepout".into()];
    s.tl_short = Some("keepout".into());
    s.params = vec![ParamSpec::required("layers", ParamType::Text), text_or("shape"), text_or("settings")];
    s.example = Some("keepout F.Cu".into());
    r.register(s, Box::new(|e, p| add(e, None, p)))?;

    let mut s = CommandSpec::new("zone.set", "Change zone settings");
    s.description = format!("Change settings of zones and rule areas selected by name, NET, NET@LAYER or uuid prefix (see zone.list), then refill. {ZONE_SETTINGS}");
    s.aliases = vec!["zoneset".into()];
    s.tl_short = Some("zoneset".into());
    s.mcp_name = Some("zone_set".into());
    s.params = vec![ParamSpec::required("select", ParamType::Text), ParamSpec::required("settings", ParamType::Text)];
    s.example = Some("zoneset GND clearance=0.25".into());
    r.register(
        s,
        Box::new(|e, p| match ZoneSettings::parse(&words(p.str("settings").unwrap_or(""))) {
            Ok(z) => reply(e.set_zone(p.str("select").unwrap_or(""), &z)),
            Err(m) => Reply::error(m),
        }),
    )?;

    let mut s = CommandSpec::new("zone.list", "List zones");
    s.description = "List the zones and rule areas with their settings.".into();
    s.aliases = vec!["?z".into()];
    s.tl_short = Some("?z".into());
    s.example = Some("zone.list".into());
    r.register(s, Box::new(|e, _| reply(e.zones_text())))?;

    let mut s = CommandSpec::new("zone.fill_all", "Refill all zones");
    s.description = "Refill all copper zones (native filler). Do this after routing; stale fills cause false shorts.".into();
    s.keywords = vec!["fill".into(), "pour".into()];
    s.aliases = vec!["zones_fill".into()];
    s.mcp_name = Some("zones_fill".into());
    s.example = Some("zone.fill_all".into());
    r.register(s, Box::new(|e, _| reply(e.fill_zones())))?;

    let mut s = CommandSpec::new("netclass.set", "Set net class");
    s.description = "Create or change a netclass in the project file and re-read the rules. `settings`: clearance=0.15 width=0.25 via=0.6/0.3 nets=GND,+3V3,/USB* (net patterns, * and ? wildcards).".into();
    s.aliases = vec!["netclass".into()];
    s.tl_short = Some("netclass".into());
    s.mcp_name = Some("netclass_set".into());
    s.params = vec![ParamSpec::required("name", ParamType::Text), ParamSpec::required("settings", ParamType::Text)];
    s.example = Some("netclass Power width=0.5".into());
    r.register(
        s,
        Box::new(|e, p| match NetclassSettings::parse(&words(p.str("settings").unwrap_or(""))) {
            Ok(n) => reply(e.set_netclass(p.str("name").unwrap_or(""), &n)),
            Err(m) => Reply::error(m),
        }),
    )
}
