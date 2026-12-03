//! Room command family: `room.move` (T2.444, REQ_BRD_141).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::room_move::move_room;
use ticad_engine::transform::{parse_move_target_with_unit, MoveTarget};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("room.move", "Move room and contents");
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

    Ok(())
}
