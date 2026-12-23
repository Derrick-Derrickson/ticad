//! A component outside the room it is assigned to (REQ_BRD_142, ARCH_DRC_005, ARCH_MODEL_004).
//!
//! `component_outside_room`: a component bound to a room (by the room's sheet, component class or
//! group binding, evaluated on the board as it is now) whose footprint is not wholly inside the
//! room's outline on the room's side. The footprint is the shape of the stage 3 placement checks:
//! its courtyard on its own side, else its fabrication outline, else the polygons of its pads.
//! The test is exact on the polygon vertices (integer nanometres); touching the room's edge is
//! inside. A room that does not cover the component's side (its layers) does not hold the
//! component on that side, so the component is outside it.
//!
//! One violation per component and room, at the component's position. Incremental scope: a
//! component is examined when its footprint meets the scope or when the room it is assigned to
//! does, so a moved component and an edited room are both covered.

use ticad_geom::par::{one_task, Cancelled};
use ticad_model::area::within;
use ticad_model::{Board, Rect};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::checks::place_bounds::{shape_of, violation};
use crate::{fan_vecs, Violation};

/// Flags components that are not wholly inside the room they are assigned to (REQ_BRD_142).
pub struct OutsideRoomCheck;

impl Check for OutsideRoomCheck {
    fn id(&self) -> &'static str {
        "component_outside_room"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || outside_room(ctx.board, scope))
    }
}

/// Registers the room placement check.
pub fn register(reg: &mut Registry) {
    reg.register(OutsideRoomCheck);
}

fn bbox(rings: &[Vec<ticad_model::Point>]) -> Rect {
    let mut r = Rect::EMPTY;
    for p in rings.iter().flatten() {
        r.add_point(*p);
    }
    r
}

/// The components that are not wholly inside a room they are assigned to: one violation per
/// component and room. With a `scope`, the components whose footprint or room meets it.
pub fn outside_room(board: &Board, scope: Region) -> Vec<Violation> {
    let uuids: std::collections::HashMap<&str, usize> = board.footprints.iter().enumerate().map(|(i, f)| (f.uuid.as_str(), i)).collect();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let rooms: Vec<_> = board.areas().into_iter().filter(|a| a.room.is_some() && !a.outline.is_empty()).collect();
    for (ri, room) in rooms.iter().enumerate() {
        for u in room.components(board) {
            if let Some(&fi) = uuids.get(u.as_str()) {
                pairs.push((fi, ri));
            }
        }
    }
    fan_vecs(&pairs, |&(fi, ri)| {
        let room = &rooms[ri];
        let Some(f) = board.footprints.nth(fi) else { return Vec::new() };
        let Some(shape) = shape_of(f) else { return Vec::new() };
        if scope.is_some_and(|r| !shape.rect.intersects(&r) && !bbox(&room.outline).intersects(&r)) {
            return Vec::new();
        }
        let inside = room.layers.contains(f.layer) && shape.rings.iter().all(|r| within(&room.outline, r));
        if inside {
            return Vec::new();
        }
        let label = if room.name.is_empty() { room.uuid.clone() } else { format!("'{}'", room.name) };
        vec![violation(board, "component_outside_room", format!("component ({}) outside its room {label}", shape.basis), fi)]
    })
}
