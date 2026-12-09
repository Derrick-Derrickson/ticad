//! Area via stitching commands: `via.stitch`, `via.stitch_edit`, `via.stitch_remove`
//! (T2.491, REQ_RTE_118, REQ_RTE_121).

use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::Reply;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("via.stitch", "Stitch area with vias");
    s.description = "Fill a selected area or zone with a grid of stitching vias of a chosen net at a set pitch as one generated group.".into();
    s.keywords = vec![
        "via".into(),
        "stitch".into(),
        "stitching".into(),
        "grid".into(),
        "ground".into(),
    ];
    s.menu = Some("Route/Via stitch".into());
    s.aliases = vec!["stitch".into(), "via_stitch".into()];
    s.tl_short = Some("stitch".into());
    s.mcp_name = Some("via_stitch".into());
    s.long = true;
    s.example = Some("via.stitch board GND 2.5mm".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("area", ParamType::Text)
            .doc("Area to stitch: 'board', rectangle 'x0,y0,x1,y1' in mm, polygon points, or zone name/UUID."),
        ParamSpec::required("net", ParamType::Text)
            .doc("Net name for the stitching vias."),
        ParamSpec::required("pitch", ParamType::Length)
            .unit("mm")
            .doc("Grid pitch (centre-to-centre spacing) in mm."),
        ParamSpec::optional("via_size", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Optional via pad diameter (0 uses the rule-selected via size)."),
        ParamSpec::optional("via_drill", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Optional via drill diameter (0 uses the rule-selected via drill)."),
        ParamSpec::optional("layers", ParamType::Text, Value::Text(String::new()))
            .doc("Optional layer span 'FROM,TO' (e.g. 'F.Cu,B.Cu'); omit for through via."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let area = p.str("area").unwrap_or("");
            let net = p.str("net").unwrap_or("");
            let Some(pitch) = p.length("pitch") else {
                return Reply::error("via.stitch: missing pitch");
            };
            let via_size = p.length("via_size").filter(|&v| v > 0);
            let via_drill = p.length("via_drill").filter(|&v| v > 0);
            let layers = p.str("layers").filter(|s| !s.trim().is_empty());
            e.via_stitch_reply(area, net, pitch, via_size, via_drill, layers)
        }),
    )?;

    let mut s = CommandSpec::new("via.stitch_edit", "Edit and regenerate stitching vias");
    s.description = "Edit pitch, via size, drill, or net of a stitching group and regenerate its vias in one commit.".into();
    s.keywords = vec![
        "via".into(),
        "stitch".into(),
        "edit".into(),
        "regenerate".into(),
    ];
    s.menu = Some("Route/Edit via stitch".into());
    s.mcp_name = Some("via_stitch_edit".into());
    s.long = true;
    s.example = Some("via.stitch_edit stitch_GND_1 pitch=3.0mm".into());
    s.params = vec![
        ParamSpec::required("group", ParamType::Text)
            .doc("Stitching group name or UUID."),
        ParamSpec::optional("pitch", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("New grid pitch in mm (0 keeps current pitch)."),
        ParamSpec::optional("via_size", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("New via pad diameter in mm (0 keeps current)."),
        ParamSpec::optional("via_drill", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("New via drill diameter in mm (0 keeps current)."),
        ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()))
            .doc("Optional new net name (empty keeps current)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let group = p.str("group").unwrap_or("");
            let pitch = p.length("pitch").filter(|&v| v > 0);
            let via_size = p.length("via_size").filter(|&v| v > 0);
            let via_drill = p.length("via_drill").filter(|&v| v > 0);
            let net = p.str("net").filter(|s| !s.trim().is_empty());
            e.via_stitch_edit_reply(group, pitch, via_size, via_drill, net)
        }),
    )?;

    let mut s = CommandSpec::new("via.stitch_remove", "Remove stitching via group");
    s.description = "Remove a stitching group and all of its stitching vias in one commit.".into();
    s.keywords = vec![
        "via".into(),
        "stitch".into(),
        "remove".into(),
        "delete".into(),
    ];
    s.menu = Some("Route/Remove via stitch".into());
    s.mcp_name = Some("via_stitch_remove".into());
    s.example = Some("via.stitch_remove stitch_GND_1".into());
    s.params = vec![
        ParamSpec::required("group", ParamType::Text)
            .doc("Stitching group name or UUID."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let group = p.str("group").unwrap_or("");
            e.via_stitch_remove_reply(group)
        }),
    )?;

    Ok(())
}
