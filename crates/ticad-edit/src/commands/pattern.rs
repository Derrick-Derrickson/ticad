//! Copper thieving command: `thieving.add AREA LAYER dots|squares|lines SIZE PITCH CLEARANCE`
//! (T2.467, REQ_RTE_147).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::{Engine, Reply};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("thieving.add", "Add Copper Thieving");
    s.description = "Generate non-functional copper thieving (dots, squares, or lines) in the empty parts of an area on a copper layer, clear of other copper and the board edge; one undo step.".into();
    s.keywords = vec![
        "thieving".into(),
        "copper".into(),
        "pattern".into(),
        "plating".into(),
    ];
    s.menu = Some("Edit/Zone/Add copper thieving".into());
    s.mcp_name = Some("thieving_add".into());
    s.params = vec![
        ParamSpec::required("area", ParamType::Text)
            .doc("Area: 'board', rectangle 'x0,y0,x1,y1' in mm, polygon points, or zone name/uuid."),
        ParamSpec::required("layer", ParamType::Text)
            .doc("Copper layer name, e.g. F.Cu."),
        ParamSpec::required("pattern", ParamType::Text)
            .doc("Pattern shape: dots, squares, or lines."),
        ParamSpec::required("size", ParamType::Length)
            .unit("mm")
            .doc("Dot diameter, square side, or line width in mm."),
        ParamSpec::required("pitch", ParamType::Length)
            .unit("mm")
            .doc("Centre-to-centre spacing in mm."),
        ParamSpec::required("clearance", ParamType::Length)
            .unit("mm")
            .doc("Minimum clearance from other copper and the board edge in mm."),
    ];
    s.example = Some("thieving.add board F.Cu dots 0.6mm 2.0mm 0.4mm".into());
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let area = p.str("area").unwrap_or_default().trim();
            let layer = p.str("layer").unwrap_or_default().trim();
            let pattern = p.str("pattern").unwrap_or_default().trim();
            let Some(size) = p.length("size") else {
                return Reply::error("thieving.add: missing size");
            };
            let Some(pitch) = p.length("pitch") else {
                return Reply::error("thieving.add: missing pitch");
            };
            let Some(clearance) = p.length("clearance") else {
                return Reply::error("thieving.add: missing clearance");
            };
            reply(e.add_thieving(area, layer, pattern, size, pitch, clearance))
        }),
    )
}
