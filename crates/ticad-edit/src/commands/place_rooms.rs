//! Automatic room generation command: `place.rooms_generate` (T3.027, REQ_BRD_143).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::place_auto::rooms::{
    generate_rooms, parse_room_group_by, GenerateRoomsOptions,
};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("place.rooms_generate", "Generate Rooms");
    s.description = "Generate one room per schematic sheet path or component class, sized to its component courtyards plus margin.".into();
    s.keywords = vec![
        "room".into(),
        "generate".into(),
        "sheet".into(),
        "class".into(),
        "place".into(),
    ];
    s.menu = Some("Place/Generate Rooms".into());
    s.mcp_name = Some("place_rooms_generate".into());
    s.example = Some("place.rooms_generate by=sheet margin=2mm".into());
    s.params = vec![
        ParamSpec::required("by", ParamType::Text)
            .doc("Grouping mode: 'sheet' (schematic sheet path) or 'class' (component class)."),
        ParamSpec::optional("margin", ParamType::Length, Value::Length(1_000_000))
            .unit("mm")
            .doc("Margin around the component courtyards (default 1 mm)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let by = parse_room_group_by(p.str("by").unwrap_or(""))?;
                let margin = p.length("margin").unwrap_or(1_000_000);
                let snap = e.snapshot()?;
                let outcome = generate_rooms(&snap, GenerateRoomsOptions { by, margin })?;
                let msg = outcome.describe();
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
