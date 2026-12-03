//! Zone cut-out command: `zone.cutout ZONE LAYER POLYGON` (T2.462, REQ_RTE_124).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::{Engine, Reply};

fn parse_xy(s: &str) -> Option<(f64, f64)> {
    let (x, y) = s.split_once(',')?;
    let x = x.trim().parse().ok()?;
    let y = y.trim().parse().ok()?;
    Some((x, y))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("zone.cutout", "Add zone cut-out");
    s.description = "Cut a polygon hole out of one copper zone on one layer, then refill; one undo step.".into();
    s.keywords = vec!["zone".into(), "cutout".into(), "hole".into(), "void".into()];
    s.menu = Some("Edit/Zone/Add cut-out".into());
    s.mcp_name = Some("zone_cutout".into());
    s.params = vec![
        ParamSpec::required("zone", ParamType::Text).doc("Zone name, NET, NET@LAYER, or uuid prefix."),
        ParamSpec::required("layer", ParamType::Text).doc("Copper layer name, e.g. F.Cu."),
        ParamSpec::required("polygon", ParamType::PointList).rest().doc("Cut-out polygon [[x, y], ...] or 'x,y x,y ...' in mm (at least 3 points)."),
    ];
    s.example = Some("zone.cutout GND F.Cu 10,10 15,10 15,15 10,15".into());
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let zone = p.str("zone").unwrap_or_default().trim();
            let layer = p.str("layer").unwrap_or_default().trim();
            let raw = p.str("polygon").unwrap_or_default().trim();
            let pts: Option<Vec<(f64, f64)>> = raw.split_whitespace().map(parse_xy).collect();
            let Some(pts) = pts.filter(|v| v.len() >= 3) else {
                return Reply::error("polygon: expected at least 3 'x,y' points in mm");
            };
            reply(e.add_zone_cutout(zone, layer, &pts))
        }),
    )
}
