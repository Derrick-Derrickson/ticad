//! Placement and edit family: `place.move`, `place.flip`, `place.table`, `edit.delete_at`, `edit.rip_net`.

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::{FlipAxis, Op};
use ticad_engine::command::Value;
use ticad_engine::EngineError;
use ticad_model::units::Point;

fn nm_to_mm(nm: i64) -> f64 {
    nm as f64 / 1_000_000.0
}

/// A coordinate parameter that may be left out.
fn coord(name: &str) -> ParamSpec {
    ParamSpec::optional_keep(name, ParamType::Length).unit("mm")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("place.move", "Move or Rotate a Footprint");
    s.description = "Move and/or rotate a footprint to an absolute position (lengths, bare numbers in the display unit) and rotation (degrees), keeping any of x, y or rotation that is left out."
        .into();
    s.keywords = vec!["move".into(), "rotate".into(), "place".into()];
    s.menu = Some("Place/Move".into());
    s.aliases = vec!["mv".into(), "rot".into()];
    s.tl_short = Some("mv".into());
    s.mcp_name = Some("place".into());
    s.example = Some("place.move U1 x=12.5 y=30 rotation=90".into());
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text).doc("Reference designator, e.g. \"U3\"."),
        coord("x").doc("New X in mm (omit to keep)."),
        coord("y").doc("New Y in mm, down is positive (omit to keep)."),
        ParamSpec::optional_keep("rotation", ParamType::Angle).unit("deg").doc("Absolute rotation in degrees (omit to keep)."),
        ParamSpec::optional_keep("at", ParamType::Text).doc("Target point 'X,Y' or 'ref:NAME' (alternative to x/y)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let len = |n: &str| p.length(n).map(nm_to_mm);
            let (x, y) = if let Some(at_raw) = p.str("at").map(str::trim).filter(|s| !s.is_empty()) {
                if p.length("x").is_some() || p.length("y").is_some() {
                    return reply(Err(EngineError("place.move: pass either 'at' or 'x'/'y', not both".into())));
                }
                let board = match e.board() {
                    Ok(b) => b,
                    Err(err) => return reply(Err(err)),
                };
                match crate::guides::parse_typed_point_mm(board, at_raw, ticad_model::numeric::LengthUnit::Mm) {
                    Ok((ax, ay)) => (Some(ax), Some(ay)),
                    Err(msg) => return reply(Err(EngineError(msg))),
                }
            } else {
                (len("x"), len("y"))
            };
            let rot = p.num("rotation");
            reply(e.place(p.str("reference").unwrap_or(""), x, y, rot))
        }),
    )?;

    let mut s = CommandSpec::new("place.flip", "Flip a Footprint to the Other Side");
    s.description = "Flip a footprint to the other side, moving its pads, graphics, texts and fields to the paired layers and mirroring \
them about the footprint origin, with `axis` top-bottom (mirror y, the angle becomes minus the angle; the default) or left-right \
(mirror x, the angle becomes 180 minus the angle)."
        .into();
    s.keywords = vec!["flip".into(), "back".into(), "side".into(), "place".into()];
    s.menu = Some("Place/Flip".into());
    s.aliases = vec!["flip".into()];
    s.tl_short = Some("flip".into());
    s.mcp_name = Some("place_flip".into());
    s.example = Some("place.flip U1 axis=left-right".into());
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        ParamSpec::optional("axis", ParamType::Text, Value::Text("top-bottom".into())),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let axis = match p.str("axis").unwrap_or("top-bottom") {
                "top-bottom" | "tb" => FlipAxis::TopBottom,
                "left-right" | "lr" => FlipAxis::LeftRight,
                other => return reply(Err(EngineError(format!("axis must be top-bottom or left-right, not {other}")))),
            };
            let reference = p.str("ref").unwrap_or("").to_owned();
            reply(e.apply(vec![Op::FlipFootprint { reference: reference.clone(), axis }]).map(|()| format!("flipped {reference}")))
        }),
    )?;

    let mut s = CommandSpec::new("place.table", "Place Footprints from a Table");
    s.description = "Place footprints from a CSV/TSV table with columns ref, x, y and optionally rot (or rotation) and side \
(KiCad .pos CSV works too)."
        .into();
    s.keywords = vec!["place".into(), "csv".into(), "table".into()];
    s.menu = Some("Place/From table".into());
    s.aliases = vec!["place".into(), "place_table".into()];
    s.tl_short = Some("place".into());
    s.mcp_name = Some("place_table".into());
    s.example = Some("place.table \"positions.csv\"".into());
    s.params = vec![ParamSpec::required("path", ParamType::Text).doc("Path to the table: CSV or TSV with a header row naming ref, x, y and optionally rot (or rotation) and side; a KiCad .pos file works too.")];
    r.register(s, Box::new(|e, p| reply(e.place_table(std::path::Path::new(p.str("path").unwrap_or(""))))))?;

    {
        use ticad_engine::mech::holes::{MechKind, MechParams};
        let at = |p: &ticad_engine::command::Params| Point::mm(p.num("x").unwrap_or(0.0), p.num("y").unwrap_or(0.0));
        let xy = || {
            vec![
                ParamSpec::required("x", ParamType::Num).doc("Hole centre x in mm."),
                ParamSpec::required("y", ParamType::Num).doc("Hole centre y in mm."),
                ParamSpec::required("diameter", ParamType::Num).doc("Hole (drill) diameter in mm."),
            ]
        };

        let mut s = CommandSpec::new("place.mounting_hole", "Place Mounting Hole");
        s.description = "Place a board-only mounting hole, plated with a copper ring and optionally on a net or unplated, with an optional keep-out rule area around it.".into();
        s.keywords = vec!["mounting".into(), "hole".into(), "screw".into(), "mechanical".into(), "keepout".into()];
        s.menu = Some("Place/Mounting hole".into());
        s.mcp_name = Some("place_mounting_hole".into());
        s.example = Some("place.mounting_hole 105 95 3.2 plated=true ring=1.6 keepout=4 net=GND".into());
        let mut params = xy();
        params.extend([
            ParamSpec::optional("plated", ParamType::Bool, Value::Bool(true)).doc("Plated hole with a copper ring (default true); false gives a bare non-plated hole."),
            ParamSpec::optional_keep("ring", ParamType::Num).doc("Copper ring width around a plated hole in mm (default half the diameter)."),
            ParamSpec::optional_keep("keepout", ParamType::Num).doc("Radius in mm of a keep-out rule area (no tracks, vias or pours) around the hole; none by default."),
            ParamSpec::optional_keep("net", ParamType::Text).doc("Net of a plated hole's pad, e.g. GND."),
        ]);
        s.params = params;
        r.register(
            s,
            Box::new(move |e, p| {
                let mp = MechParams {
                    diameter: p.num("diameter").unwrap_or(0.0),
                    plated: p.bool("plated").unwrap_or(true),
                    ring: p.num("ring"),
                    keepout: p.num("keepout"),
                    net: p.str("net").filter(|n| !n.is_empty()).map(str::to_owned),
                };
                reply(e.place_mechanical(MechKind::Mounting, &mp, at(p)))
            }),
        )?;

        let mut s = CommandSpec::new("place.tooling_hole", "Place Tooling Hole");
        s.description = "Place a board-only non-plated tooling hole, which the drill output lists in the non-plated file and panel outputs read as a tooling hole.".into();
        s.keywords = vec!["tooling".into(), "hole".into(), "npth".into(), "mechanical".into(), "panel".into()];
        s.menu = Some("Place/Tooling hole".into());
        s.mcp_name = Some("place_tooling_hole".into());
        s.example = Some("place.tooling_hole 102 92 1.152".into());
        s.params = xy();
        r.register(s, Box::new(move |e, p| reply(e.place_mechanical(MechKind::Tooling, &MechParams::tooling(p.num("diameter").unwrap_or(0.0)), at(p)))))?;
    }

    let mut s = CommandSpec::new("edit.delete_at", "Delete Tracks and Vias at a Point");
    s.description = "Delete tracks and vias under a point, where `layer` is needed when copper of several layers or nets crosses there (or \"all\")."
        .into();
    s.keywords = vec!["delete".into(), "track".into(), "via".into()];
    s.menu = Some("Edit/Delete at point".into());
    s.aliases = vec!["del".into(), "delete_at".into()];
    s.tl_short = Some("del".into());
    s.mcp_name = Some("delete_at".into());
    s.example = Some("edit.delete_at 12.5 30 layer=F.Cu".into());
    s.params = vec![
        ParamSpec::required("x", ParamType::Length).unit("mm").doc("X in mm."),
        ParamSpec::required("y", ParamType::Length).unit("mm").doc("Y in mm (down is positive)."),
        ParamSpec::optional("layer", ParamType::Text, Value::Text(String::new())).doc("Layer such as \"F.Cu\", \"B.Cu\", \"In1.Cu\" or \"L1\"..\"Ln\"; omit to match copper on any layer (refused when several layers or nets cross there), or give \"all\" to delete every layer's copper there."),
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

    let mut s = CommandSpec::new("edit.rip_net", "Rip Up a Net");
    s.description = "Rip up (delete) all tracks and vias of a net.".into();
    s.keywords = vec!["rip".into(), "unroute".into(), "net".into()];
    s.menu = Some("Edit/Rip up net".into());
    s.aliases = vec!["rip".into(), "rip_net".into()];
    s.tl_short = Some("rip".into());
    s.mcp_name = Some("rip_net".into());
    s.example = Some("edit.rip_net GND".into());
    s.params = vec![ParamSpec::required("net", ParamType::Text).doc("Net name exactly as on the board, e.g. \"GND\" or \"/CH1/OUT\".")];
    r.register(s, Box::new(|e, p| reply(e.rip_net(p.str("net").unwrap_or("")))))?;

    crate::repeat::register(r)
}
