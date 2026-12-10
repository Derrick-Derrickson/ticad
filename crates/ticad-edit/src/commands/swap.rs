//! Pin and gate swap commands: `swap.pins` and `swap.gates` (T2.551, REQ_LIB_161, REQ_LIB_162).

use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("swap.pins", "Swap equivalent pins");
    s.description = "Swap two equivalent pins (REF.PAD) within a swap group, updating attached copper and logging the swap for back-annotation.".into();
    s.keywords = ["swap", "pin", "pad", "eco", "back-annotation"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Swap pins".into());
    s.params = vec![
        ParamSpec::required("pad_a", ParamType::Text).doc("First pad in REF.PAD form (e.g. U1.1)."),
        ParamSpec::required("pad_b", ParamType::Text).doc("Second pad in REF.PAD form (e.g. U1.2)."),
    ];
    s.mcp_name = Some("swap_pins".into());
    s.example = Some("swap.pins U1.1 U1.2".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.swap_pins(
                p.str("pad_a").unwrap_or_default(),
                p.str("pad_b").unwrap_or_default(),
            ))
        }),
    )?;

    let mut s = CommandSpec::new("swap.gates", "Swap equivalent gates");
    s.description = "Swap two equivalent gates on a component within a swap group, updating attached copper and logging the swap for back-annotation.".into();
    s.keywords = ["swap", "gate", "unit", "eco", "back-annotation"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("Edit/Swap gates".into());
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text).doc("Component reference designator (e.g. U1)."),
        ParamSpec::required("gate_a", ParamType::Text).doc("First gate name (e.g. A)."),
        ParamSpec::required("gate_b", ParamType::Text).doc("Second gate name (e.g. B)."),
    ];
    s.mcp_name = Some("swap_gates".into());
    s.example = Some("swap.gates U1 A B".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.swap_gates(
                p.str("reference").unwrap_or_default(),
                p.str("gate_a").unwrap_or_default(),
                p.str("gate_b").unwrap_or_default(),
            ))
        }),
    )?;

    Ok(())
}
