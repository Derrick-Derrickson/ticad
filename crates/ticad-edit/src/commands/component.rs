//! Component primitive commands: `component.explode` and `component.absorb`
//! (T2.437, REQ_BRD_121, REQ_BRD_122).

use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::{Engine, EngineError};

fn explode(e: &mut Engine, target: &str) -> Result<String, EngineError> {
    let target = target.trim();
    if target.is_empty() {
        return Err(EngineError("give a footprint reference or UUID".into()));
    }
    let res = e.explode_component(target)?;
    Ok(format!(
        "exploded {} into {} pad(s), {} graphic(s), {} text(s), {} zone(s), {} barcode(s)",
        res.reference, res.pads, res.graphics, res.texts, res.zones, res.barcodes
    ))
}

fn absorb(e: &mut Engine, target: &str, raw_items: &str) -> Result<String, EngineError> {
    let target = target.trim();
    if target.is_empty() {
        return Err(EngineError("give a footprint reference or UUID".into()));
    }
    let items: Vec<String> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let res = e.absorb_primitives(target, &items)?;
    Ok(format!("absorbed {} primitive(s) into {}", res.absorbed, res.reference))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let ctx = ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    };

    let mut s = CommandSpec::new("component.explode", "Explode component");
    s.description = "Replace a placed footprint with free pads, graphics, and text at the same board positions while keeping pad nets.".into();
    s.keywords = vec!["explode".into(), "component".into(), "footprint".into(), "primitives".into()];
    s.menu = Some("Edit/Component/Explode".into());
    s.mcp_name = Some("component_explode".into());
    s.example = Some("component.explode U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text)
            .doc("Footprint reference designator (e.g. U1) or footprint UUID."),
    ];
    r.register(s, Box::new(|e, p| reply(explode(e, p.str("reference").unwrap_or("")))))?;

    let mut s = CommandSpec::new("component.absorb", "Add primitives to component");
    s.description = "Add selected free primitives (free pads, graphics, and text) into the named footprint in its local coordinates.".into();
    s.keywords = vec!["absorb".into(), "component".into(), "footprint".into(), "primitives".into()];
    s.menu = Some("Edit/Component/Add primitives".into());
    s.mcp_name = Some("component_absorb".into());
    s.example = Some("component.absorb U1 5a2d7e11-0c3f-4b8e-8a64-1f0e9d2c3b7a".into());
    s.context = Some(ctx);
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text)
            .doc("Target footprint reference designator (e.g. U1) or footprint UUID."),
        ParamSpec::required("items", ParamType::Text)
            .rest()
            .doc("Space-separated UUIDs of free pads, graphics, texts, zones, or barcodes to absorb."),
    ];
    r.register(
        s,
        Box::new(|e, p| reply(absorb(e, p.str("reference").unwrap_or(""), p.str("items").unwrap_or("")))),
    )?;

    Ok(())
}
