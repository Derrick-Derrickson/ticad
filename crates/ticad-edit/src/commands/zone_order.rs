//! Zone priority and reorder commands: `zone.set_priority`, `zone.reorder`
//! (T2.456, REQ_RTE_123).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::structure::ZoneOrder;
use ticad_engine::{Engine, Reply};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("zone.set_priority", "Set zone priority");
    s.description = "Set the fill priority of zones matching `zone` (name, NET, NET@LAYER, or uuid prefix) to `priority` (higher fills first) and refill; one undo step.".into();
    s.keywords = vec!["zone".into(), "priority".into(), "pour".into(), "order".into()];
    s.menu = Some("Edit/Zone/Set priority".into());
    s.mcp_name = Some("zone_set_priority".into());
    s.params = vec![
        ParamSpec::required("zone", ParamType::Text)
            .doc("Zone name, NET, NET@LAYER, or uuid prefix."),
        ParamSpec::required("priority", ParamType::Int)
            .doc("Fill priority (non-negative integer; higher fills first)."),
    ];
    s.example = Some("zone.set_priority GND 2".into());
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let zone = p.str("zone").unwrap_or_default().trim();
            let Some(pri) = p.int("priority") else {
                return Reply::error("priority: expected an integer");
            };
            let Ok(pri) = u32::try_from(pri) else {
                return Reply::error("priority: must be a non-negative integer");
            };
            reply(e.set_zone_priority(zone, pri))
        }),
    )?;

    let mut s = CommandSpec::new("zone.reorder", "Reorder zone priority");
    s.description = "Move one copper zone `up`, `down`, `top`, or `bottom` in the priority-ordered zone list and refill; one undo step.".into();
    s.keywords = vec!["zone".into(), "reorder".into(), "priority".into(), "order".into()];
    s.menu = Some("Edit/Zone/Reorder".into());
    s.mcp_name = Some("zone_reorder".into());
    s.params = vec![
        ParamSpec::required("zone", ParamType::Text)
            .doc("Zone name, NET, NET@LAYER, or uuid prefix."),
        ParamSpec::required("direction", ParamType::Text)
            .doc("Move direction in the priority list: up, down, top, or bottom."),
    ];
    s.example = Some("zone.reorder GND up".into());
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let zone = p.str("zone").unwrap_or_default().trim();
            let dir = p.str("direction").unwrap_or_default();
            match ZoneOrder::parse(dir) {
                Ok(order) => reply(e.reorder_zone(zone, order)),
                Err(err) => reply(Err(err)),
            }
        }),
    )
}
