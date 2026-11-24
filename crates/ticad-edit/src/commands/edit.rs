//! Placement and edit family: `place.move`, `place.table`, `edit.delete_at`, `edit.rip_net`.

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_model::units::Point;

/// Length default meaning "not given: keep the current value".
pub const KEEP_LENGTH: i64 = i64::MIN;

fn nm_to_mm(nm: i64) -> f64 {
    nm as f64 / 1_000_000.0
}

/// A coordinate parameter that may be left out.
fn coord(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Length, Value::Length(KEEP_LENGTH)).unit("mm")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("place.move", "Move or rotate a footprint");
    s.description = "Move and/or rotate a footprint (absolute position as lengths, bare numbers in the display unit, \
absolute rotation in degrees). A left-out x, y or rotation keeps its current value."
        .into();
    s.keywords = vec!["move".into(), "rotate".into(), "place".into()];
    s.menu = Some("Place/Move".into());
    s.aliases = vec!["mv".into(), "rot".into()];
    s.tl_short = Some("mv".into());
    s.mcp_name = Some("place".into());
    s.example = Some("place.move U1 x=12.5 y=30 rotation=90".into());
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        coord("x"),
        coord("y"),
        ParamSpec::optional("rotation", ParamType::Angle, Value::Angle(f64::NAN)).unit("deg"),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let len = |n: &str| p.length(n).filter(|v| *v != KEEP_LENGTH).map(nm_to_mm);
            let rot = p.num("rotation").filter(|v| !v.is_nan());
            reply(e.place(p.str("ref").unwrap_or(""), len("x"), len("y"), rot))
        }),
    )?;

    let mut s = CommandSpec::new("place.table", "Place footprints from a table");
    s.description = "Place footprints from a CSV/TSV table with columns ref, x, y and optionally rotation and side \
(KiCad .pos CSV works too)."
        .into();
    s.keywords = vec!["place".into(), "csv".into(), "table".into()];
    s.menu = Some("Place/From table".into());
    s.aliases = vec!["place".into(), "place_table".into()];
    s.tl_short = Some("place".into());
    s.mcp_name = Some("place_table".into());
    s.example = Some("place.table \"positions.csv\"".into());
    s.params = vec![ParamSpec::required("path", ParamType::Text)];
    r.register(s, Box::new(|e, p| reply(e.place_table(std::path::Path::new(p.str("path").unwrap_or(""))))))?;

    let mut s = CommandSpec::new("edit.delete_at", "Delete tracks and vias at a point");
    s.description = "Delete tracks/vias under a point. Give `layer` when copper of several layers or nets crosses \
there (it refuses otherwise), or layer \"all\"."
        .into();
    s.keywords = vec!["delete".into(), "track".into(), "via".into()];
    s.menu = Some("Edit/Delete at point".into());
    s.aliases = vec!["del".into(), "delete_at".into()];
    s.tl_short = Some("del".into());
    s.mcp_name = Some("delete_at".into());
    s.example = Some("edit.delete_at 12.5 30 layer=F.Cu".into());
    s.params = vec![
        ParamSpec::required("x", ParamType::Length).unit("mm"),
        ParamSpec::required("y", ParamType::Length).unit("mm"),
        ParamSpec::optional("layer", ParamType::Text, Value::Text(String::new())),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let at = Point::new(p.length("x").unwrap_or(0), p.length("y").unwrap_or(0));
            let layer = p.str("layer").unwrap_or("");
            if layer == "all" {
                return reply(e.delete_all_at(at));
            }
            let l = if layer.is_empty() {
                None
            } else {
                match e.layer(layer) {
                    Ok(l) => Some(l),
                    Err(err) => return reply(Err(err)),
                }
            };
            reply(e.delete_track_at(at, l))
        }),
    )?;

    let mut s = CommandSpec::new("edit.rip_net", "Rip up a net");
    s.description = "Rip up (delete) all tracks and vias of a net.".into();
    s.keywords = vec!["rip".into(), "unroute".into(), "net".into()];
    s.menu = Some("Edit/Rip up net".into());
    s.aliases = vec!["rip".into(), "rip_net".into()];
    s.tl_short = Some("rip".into());
    s.mcp_name = Some("rip_net".into());
    s.example = Some("edit.rip_net GND".into());
    s.params = vec![ParamSpec::required("net", ParamType::Text)];
    r.register(s, Box::new(|e, p| reply(e.rip_net(p.str("net").unwrap_or("")))))
}
