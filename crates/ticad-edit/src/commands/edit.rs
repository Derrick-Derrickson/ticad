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

    let table_params = |write: bool| {
        let mut v = vec![ParamSpec::required("path", ParamType::Text).doc(if write {
            "File to write: CSV with the header ref,x,y,rot,side."
        } else {
            "The placement file: CSV, tab- or whitespace-separated text, with a header row naming ref, x, y and optionally rot and side, or headerless in the order of columns; a KiCad .pos file works too."
        })];
        if !write {
            v.push(ParamSpec::optional_keep("columns", ParamType::Text).doc("Column order of a headerless file, e.g. \"ref,x,y,rot,side\" (- skips a column); default the header, else ref,x,y,rot,side."));
        }
        v.push(ParamSpec::optional_keep("unit", ParamType::Text).doc("Unit of x and y in the file: mm (default), mil, in, um or cm."));
        v.push(ParamSpec::optional_keep("origin", ParamType::Text).doc("The board point, x,y in mm, of the file's origin (default 0,0)."));
        v.push(ParamSpec::optional_keep("y_up", ParamType::Bool).doc("The file's y grows upwards, as in MCAD (default false: downwards, as on the board)."));
        v
    };
    fn table_options(p: &ticad_engine::command::Params) -> Result<ticad_engine::place_auto::table::TableOptions, String> {
        use ticad_engine::place_auto::table::{unit_mm, TableOptions};
        let mut o = TableOptions::default();
        if let Some(c) = p.str("columns").filter(|c| !c.trim().is_empty()) {
            o.columns = Some(c.split([',', ' ']).map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned).collect());
        }
        if let Some(u) = p.str("unit") {
            o.unit_mm = unit_mm(u)?;
        }
        if let Some(org) = p.str("origin").filter(|s| !s.trim().is_empty()) {
            o.origin = ticad_engine::parse_xy(org).ok_or_else(|| format!("origin must be x,y in mm, not '{org}'"))?;
        }
        o.y_up = p.bool("y_up").unwrap_or(false);
        Ok(o)
    }

    let mut s = CommandSpec::new("place.from_file", "Place Components from a File");
    s.description = "Position components from a placement file (reference, x, y and optionally rotation and side, as CSV or text, in any unit and relative to any origin) in one undo step, flipping those whose side changes and listing the rows not placed.".into();
    s.keywords = vec!["place".into(), "file".into(), "import".into(), "csv".into(), "mcad".into(), "placement".into()];
    s.menu = Some("Place/From file".into());
    s.mcp_name = Some("place_from_file".into());
    s.example = Some("place.from_file \"positions.csv\"".into());
    s.params = table_params(false);
    r.register(
        s,
        Box::new(|e, p| match table_options(p) {
            Ok(o) => reply(e.place_from_file(std::path::Path::new(p.str("path").unwrap_or("")), &o)),
            Err(m) => reply(Err(EngineError(format!("place.from_file: {m}")))),
        }),
    )?;

    let mut s = CommandSpec::new("place.to_file", "Export Placement to a File");
    s.description = "Write every component's reference, position, rotation and side to a CSV placement file in the format place.from_file reads, so exporting then importing leaves the board unchanged.".into();
    s.keywords = vec!["place".into(), "file".into(), "export".into(), "csv".into(), "mcad".into(), "placement".into(), "position".into()];
    s.menu = Some("Place/Export to file".into());
    s.mcp_name = Some("place_to_file".into());
    s.read_only = true;
    s.example = Some("place.to_file \"placement.csv\"".into());
    s.params = table_params(true);
    r.register(
        s,
        Box::new(|e, p| match table_options(p) {
            Ok(o) => reply(e.place_to_file(std::path::Path::new(p.str("path").unwrap_or("")), &o)),
            Err(m) => reply(Err(EngineError(format!("place.to_file: {m}")))),
        }),
    )?;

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
