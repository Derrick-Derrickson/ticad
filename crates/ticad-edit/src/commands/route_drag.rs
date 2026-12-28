//! Track segment and corner drag command: `route.drag` (T2.485, REQ_RTE_078, REQ_RTE_079).

use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{ConflictMode, Reply};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.drag", "Drag Segment or Corner");
    s.description = "Drag a track segment or corner by (dx, dy) mm while keeping 45/90-degree neighbours attached with shove or walkaround, or freely in free-angle mode; a coupled segment or via of a differential pair takes its partner along at the same gap unless coupled=false.".into();
    s.keywords = vec!["route".into(), "drag".into(), "shove".into(), "slide".into(), "corner".into()];
    s.menu = Some("Route/Drag".into());
    s.aliases = vec!["drag".into(), "route_drag".into()];
    s.tl_short = Some("drag".into());
    s.mcp_name = Some("route_drag".into());
    s.long = true;
    s.example = Some("route.drag 10,10 1,-0.5 free=true".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("item", ParamType::Text)
            .doc("Track segment UUID or corner coordinate \"x,y\" in mm."),
        ParamSpec::required("delta", ParamType::Text)
            .doc("Drag offset \"dx,dy\" in mm."),
        ParamSpec::optional("free", ParamType::Bool, Value::Bool(false))
            .doc("Move the corner freely without enforcing 45-degree geometry (pass free=true)."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text(String::new()))
            .doc("Optional conflict mode override: reject, stop, ignore, walkaround, or shove."),
        ParamSpec::optional("coupled", ParamType::Bool, Value::Bool(true))
            .doc("Drag both legs of a differential pair together (coupled=false drags one leg)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let item = p.str("item").unwrap_or("");
            let delta = p.str("delta").unwrap_or("");
            let free = p.bool("free").unwrap_or(false);
            let mode = match p.str("mode").map(str::trim).filter(|s| !s.is_empty()) {
                Some(raw) => match ConflictMode::parse(raw) {
                    Ok(m) => Some(m),
                    Err(msg) => return Reply::error(msg),
                },
                None => None,
            };
            let coupled = p.bool("coupled").unwrap_or(true);
            e.route_drag_coupled_reply(item, delta, free, mode, coupled)
        }),
    )?;

    Ok(())
}
