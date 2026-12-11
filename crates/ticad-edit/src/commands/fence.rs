//! Via fencing command: `via.fence` (T2.492, REQ_RTE_119).

use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::Reply;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("via.fence", "Fence Route with Ground Vias");
    s.description = "Place rows of ground vias along both sides of a selected route or net at a set offset and pitch.".into();
    s.keywords = vec![
        "via".into(),
        "fence".into(),
        "shield".into(),
        "ground".into(),
        "gnd".into(),
    ];
    s.menu = Some("Route/Via fence".into());
    s.aliases = vec!["fence".into(), "via_fence".into()];
    s.tl_short = Some("fence".into());
    s.mcp_name = Some("via_fence".into());
    s.long = true;
    s.example = Some("via.fence /DATA-RB7 GND offset=1.0 pitch=2.0".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("Track UUID(s) or net name of the route to fence."),
        ParamSpec::required("net", ParamType::Text)
            .doc("Ground net name for the fencing vias."),
        ParamSpec::required("offset", ParamType::Length)
            .unit("mm")
            .doc("Lateral offset distance from the route centreline to each via row."),
        ParamSpec::required("pitch", ParamType::Length)
            .unit("mm")
            .doc("Spacing between consecutive vias along each fence row."),
        ParamSpec::optional("via_size", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Optional via pad diameter (0 uses the rule-selected via size)."),
        ParamSpec::optional("via_drill", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Optional via drill diameter (0 uses the rule-selected via drill)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let target = p.str("target").unwrap_or("");
            let net = p.str("net").unwrap_or("");
            let Some(offset) = p.length("offset") else {
                return Reply::error("via.fence: missing offset");
            };
            let Some(pitch) = p.length("pitch") else {
                return Reply::error("via.fence: missing pitch");
            };
            let via_size = p.length("via_size").filter(|&v| v > 0);
            let via_drill = p.length("via_drill").filter(|&v| v > 0);
            e.via_fence_reply(target, net, offset, pitch, via_size, via_drill)
        }),
    )?;

    Ok(())
}
