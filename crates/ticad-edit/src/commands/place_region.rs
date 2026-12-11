//! Region-aware and embedded cavity placement commands: `component.embed`
//! (T2.445, REQ_BRD_046).

use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::{Engine, EngineError};

fn embed(
    e: &mut Engine,
    reference: &str,
    layer: &str,
    orientation: &str,
) -> Result<String, EngineError> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Err(EngineError("give a footprint reference or UUID".into()));
    }
    e.embed_component(reference, layer.trim(), orientation.trim())
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("component.embed", "Embed Component in Cavity");
    s.description = "Place a component on an internal copper layer inside a cavity of the height defined for that layer, with up or down orientation.".into();
    s.keywords = vec![
        "embed".into(),
        "cavity".into(),
        "component".into(),
        "footprint".into(),
        "internal".into(),
    ];
    s.menu = Some("Edit/Component/Embed in cavity".into());
    s.mcp_name = Some("component_embed".into());
    s.example = Some("component.embed U1 In1.Cu up".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("reference", ParamType::Text)
            .doc("Footprint reference designator (e.g. U1) or footprint UUID."),
        ParamSpec::required("layer", ParamType::Text)
            .doc("Internal copper layer name (e.g. In1.Cu)."),
        ParamSpec::required("orientation", ParamType::Text)
            .doc("Component orientation inside the cavity: up or down."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            reply(embed(
                e,
                p.str("reference").unwrap_or(""),
                p.str("layer").unwrap_or(""),
                p.str("orientation").unwrap_or(""),
            ))
        }),
    )?;
    Ok(())
}
