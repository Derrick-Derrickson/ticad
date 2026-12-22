//! Room command family: `room.move` (T2.444, REQ_BRD_141) and `place.rooms_generate`
//! (T3.027, REQ_BRD_143).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::place_auto::rooms::{generate_rooms, parse_rooms_by};
use ticad_engine::room_move::move_room;
use ticad_engine::transform::{parse_move_target_with_unit, MoveTarget};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("room.move", "Move Room and Contents");
    s.description = "Move a room by DX,DY together with its bound components and the tracks and vias wholly inside it in one undo step.".into();
    s.keywords = vec![
        "room".into(),
        "move".into(),
        "translate".into(),
        "placement".into(),
    ];
    s.menu = Some("Edit/Room/Move".into());
    s.mcp_name = Some("room_move".into());
    s.example = Some("room.move RF 5,10".into());
    s.params = vec![
        ParamSpec::required("room", ParamType::Text).doc("Room name or UUID."),
        ParamSpec::required("offset", ParamType::Text).doc(
            "Relative offset DX,DY (or +DX,+DY / +R<ANGLE), bare numbers in display units or with unit suffix.",
        ),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let room_key = p.str("room").unwrap_or("");
                let target = parse_move_target_with_unit(
                    p.str("offset").unwrap_or(""),
                    true,
                    units.get().unit,
                )?;
                let delta = match target {
                    MoveTarget::Relative(d) | MoveTarget::Absolute(d) => d,
                };
                let snap = e.snapshot()?;
                let outcome = move_room(&snap, room_key, delta)?;
                let msg = outcome.describe();
                e.apply(outcome.ops)?;
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("place.rooms_generate", "Generate Rooms");
    s.description = "Create or update one room per schematic sheet path or component class, bound to its components and sized to their courtyards plus the margin; rooms of unplaced components go beside the board.".into();
    s.keywords = vec![
        "room".into(),
        "generate".into(),
        "sheet".into(),
        "class".into(),
        "placement".into(),
    ];
    s.menu = Some("Place/Generate Rooms".into());
    s.mcp_name = Some("place_rooms_generate".into());
    s.example = Some("place.rooms_generate sheet 1mm".into());
    s.params = vec![
        ParamSpec::required("by", ParamType::Text).doc("One room per 'sheet' path or per component 'class'."),
        ParamSpec::optional("margin", ParamType::Length, Value::Length(1_000_000))
            .unit("mm")
            .doc("Space between the courtyards and the room outline (default 1 mm)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let by = parse_rooms_by(p.str("by").unwrap_or(""))?;
                let margin = p.length("margin").unwrap_or(1_000_000);
                let snap = e.snapshot()?;
                let outcome = generate_rooms(&snap, by, margin)?;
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
