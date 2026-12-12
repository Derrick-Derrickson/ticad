//! Split plane command: `plane.split LAYER GAP LINES NETS` (T2.466, REQ_RTE_133).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::{Engine, Reply};

fn split_list(raw: &str) -> Vec<String> {
    raw.split(|c: char| c.is_whitespace() || c == ',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("plane.split", "Split Plane");
    s.description = "Split a copper plane layer along graphic split lines into positive copper zones separated by a gap, regenerating when a split line moves; one undo step.".into();
    s.keywords = vec![
        "plane".into(),
        "split".into(),
        "zone".into(),
        "pour".into(),
    ];
    s.menu = Some("Edit/Zone/Split plane".into());
    s.mcp_name = Some("plane_split".into());
    s.params = vec![
        ParamSpec::required("layer", ParamType::Text)
            .doc("Copper layer name, e.g. In1.Cu."),
        ParamSpec::required("gap", ParamType::Length)
            .unit("mm")
            .doc("Split gap width between regions in mm."),
        ParamSpec::required("lines", ParamType::TextList)
            .doc("Graphic split line UUID(s) or prefixes, comma- or space-separated."),
        ParamSpec::required("nets", ParamType::TextList)
            .doc("Net names (in region order) or 'x,y=NET' point assignments, comma- or space-separated."),
    ];
    s.example = Some("plane.split In1.Cu 0.5mm <line-uuid> GND,+3V3".into());
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let layer = p.str("layer").unwrap_or_default().trim();
            let Some(gap) = p.length("gap") else {
                return Reply::error("plane.split: missing gap");
            };
            let lines = split_list(p.str("lines").unwrap_or_default());
            let nets = split_list(p.str("nets").unwrap_or_default());
            reply(e.split_plane(layer, gap, &lines, &nets))
        }),
    )
}
