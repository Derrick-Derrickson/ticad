//! T3.059: component outside its assigned room (REQ_BRD_142, ARCH_DRC_005, ARCH_MODEL_004).
//!
//! The boards are written in the test: rectangular courtyards drawn with a zero-width line, so the
//! polygon tested is exactly the rectangle written. A room is a keep-out zone that forbids nothing,
//! bound to the footprints of a component class.

use ticad_drc::checks::place_room::outside_room;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::area::RoomBinding;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, Point, Rect};
use ticad_sexpr::parse;

/// A part: a `w` by `h` mm courtyard centred on (`x`, `y`) mm, on the top or bottom side.
struct Part {
    reference: &'static str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    bottom: bool,
}

fn part(reference: &'static str, x: f64, y: f64, w: f64, h: f64) -> Part {
    Part { reference, x, y, w, h, bottom: false }
}

impl Part {
    fn bottom(mut self) -> Part {
        self.bottom = true;
        self
    }
}

/// The Edge.Cuts graphics, a keep-out or keep-in zone per entry of `zones` (name, layer, x0, y0,
/// x1, y1 in mm, `footprints` forbidden), and the parts.
fn board(edge: &str, zones: &[(&str, &str, f64, f64, f64, f64, bool)], parts: &[Part]) -> Board {
    let mut s = format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (39 "F.CrtYd" user "F.Courtyard") (38 "B.CrtYd" user "B.Courtyard") (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
{edge}
"#
    );
    for (k, (name, layer, x0, y0, x1, y1, forbid)) in zones.iter().enumerate() {
        let f = if *forbid { "not_allowed" } else { "allowed" };
        s += &format!(
            r#"  (zone (net 0) (net_name "") (layer "{layer}") (name "{name}") (uuid "00000000-0000-0000-0004-{k:012}")
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints {f}))
    (polygon (pts (xy {x0} {y0}) (xy {x1} {y0}) (xy {x1} {y1}) (xy {x0} {y1}))))
"#
        );
    }
    for (k, p) in parts.iter().enumerate() {
        let (layer, yard) = if p.bottom { ("B.Cu", "B.CrtYd") } else { ("F.Cu", "F.CrtYd") };
        let rect = format!(
            r#"(fp_rect (start {} {}) (end {} {}) (stroke (width 0) (type solid)) (fill none) (layer "{yard}") (uuid "00000000-0000-0000-0002-{k:012}"))"#,
            -p.w / 2.0,
            -p.h / 2.0,
            p.w / 2.0,
            p.h / 2.0
        );
        s += &format!(
            r#"  (footprint "Test:Part" (layer "{layer}") (at {} {}) (uuid "00000000-0000-0000-0001-{k:012}")
    (property "Reference" "{}")
    {rect}
    (pad "1" smd rect (at {} 0) (size {} {}) (layers "{layer}") (net 0 "") (uuid "00000000-0000-0000-0003-{k:012}")))
"#,
            p.x,
            p.y,
            p.reference,
            -p.w / 2.0 + 0.25,
            0.5,
            p.h.min(0.5),
        );
    }
    s += ")\n";
    board_from_tree(&parse(&s).unwrap(), None).unwrap()
}

fn rect_edge(x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    format!(
        r#"  (gr_rect (start {x0} {y0}) (end {x1} {y1}) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000999"))"#
    )
}

const KIND: &str = "component_outside_room";

/// A board 100 x 60 mm with the rooms (name, layer, x0, y0, x1, y1 in mm; each bound to the class
/// of its name) and the parts. `classes` gives the class of each part by reference.
fn room_board(rooms: &[(&str, &str, f64, f64, f64, f64)], parts: &[Part], classes: &[(&str, &str)]) -> Board {
    let zones: Vec<(&str, &str, f64, f64, f64, f64, bool)> = rooms.iter().map(|r| (r.0, r.1, r.2, r.3, r.4, r.5, false)).collect();
    let mut b = board(&rect_edge(0.0, 0.0, 100.0, 60.0), &zones, parts);
    let uuids: Vec<(String, String)> = b.zones.iter().map(|z| (z.name.clone(), z.uuid.clone())).collect();
    for (name, uuid) in uuids {
        b.rooms.insert(uuid, RoomBinding::Class(name));
    }
    for f in b.footprints.iter_mut() {
        if let Some((_, class)) = classes.iter().find(|(r, _)| *r == f.reference) {
            f.component_class = vec![(*class).to_string()];
        }
    }
    b
}

/// The references flagged by a full DRC run, sorted.
fn flagged(b: &Board) -> Vec<String> {
    let idx = CopperIndex::build(b);
    let mut out: Vec<String> = ticad_drc::run(b, &idx, &DrcOptions::default()).into_iter().filter(|v| v.kind == KIND).map(|v| refs(b, &v)).collect();
    out.sort();
    out
}

fn refs(b: &Board, v: &Violation) -> String {
    match v.items.as_slice() {
        [ticad_geom::ItemRef::Footprint(i)] => b.footprints.nth(*i as usize).unwrap().reference.clone(),
        other => panic!("one footprint per violation: {other:?}"),
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// req: REQ_BRD_142
#[test]
fn req_brd_142_component_outside_assigned_room() {
    let b = room_board(
        &[("PWR", "F.Cu", 10.0, 10.0, 30.0, 30.0)],
        &[
            // Courtyard crosses the room's right edge.
            part("CROSS", 29.0, 20.0, 4.0, 2.0),
            // Wholly outside the room.
            part("AWAY", 60.0, 20.0, 4.0, 2.0),
            // Inside the room.
            part("HOME", 20.0, 20.0, 4.0, 2.0),
            // Outside the room, but assigned to no room: not this check's business.
            part("FREE", 60.0, 40.0, 4.0, 2.0),
            // On the bottom side, and the room is on the top side only: not in the room on its side.
            part("BOT", 20.0, 20.0, 4.0, 2.0).bottom(),
        ],
        &[("CROSS", "PWR"), ("AWAY", "PWR"), ("HOME", "PWR"), ("BOT", "PWR")],
    );
    assert_eq!(flagged(&b), strs(&["AWAY", "BOT", "CROSS"]));
    // The finding is positioned at the component and carries its footprint.
    let idx = CopperIndex::build(&b);
    let v = ticad_drc::run(&b, &idx, &DrcOptions::default()).into_iter().find(|v| v.kind == KIND && refs(&b, v) == "AWAY").unwrap();
    assert_eq!(v.pos, Point::mm(60.0, 20.0));
}

// req: REQ_BRD_142
#[test]
fn req_brd_142_component_inside_room_passes() {
    let b = room_board(
        &[("PWR", "F.Cu", 10.0, 10.0, 30.0, 30.0), ("CPU", "B.Cu", 50.0, 10.0, 70.0, 30.0)],
        &[
            part("INSIDE", 20.0, 20.0, 4.0, 2.0),
            // The courtyard's left and top edges lie on the room's edges: inside.
            part("TOUCH", 12.0, 11.0, 4.0, 2.0),
            // A bottom side part in a bottom side room.
            part("BOTIN", 60.0, 20.0, 4.0, 2.0).bottom(),
            // Assigned to no room at all.
            part("FREE", 90.0, 50.0, 4.0, 2.0),
        ],
        &[("INSIDE", "PWR"), ("TOUCH", "PWR"), ("BOTIN", "CPU")],
    );
    assert_eq!(flagged(&b), Vec::<String>::new());
    // A board with no rooms has nothing to flag.
    let none = room_board(&[], &[part("A", 20.0, 20.0, 4.0, 2.0)], &[("A", "PWR")]);
    assert_eq!(flagged(&none), Vec::<String>::new());
}

/// The room PWR and its two parts, the whole group shifted by (`dx`, `dy`) mm, and the room
/// further shifted by `room_dx` mm alone.
fn shifted(dx: f64, dy: f64, room_dx: f64) -> Board {
    room_board(
        &[("PWR", "F.Cu", 10.0 + dx + room_dx, 10.0 + dy, 30.0 + dx + room_dx, 30.0 + dy)],
        &[part("A", 15.0 + dx, 15.0 + dy, 4.0, 2.0), part("B", 25.0 + dx, 25.0 + dy, 4.0, 2.0)],
        &[("A", "PWR"), ("B", "PWR")],
    )
}

// req: REQ_BRD_142
#[test]
fn req_brd_142_moving_room_with_contents_gives_no_violation() {
    assert_eq!(flagged(&shifted(0.0, 0.0, 0.0)), Vec::<String>::new());
    // The room and its components moved together: the same shape elsewhere on the board.
    assert_eq!(flagged(&shifted(40.0, 20.0, 0.0)), Vec::<String>::new());
    // Moving the room without its contents leaves them outside it.
    assert_eq!(flagged(&shifted(0.0, 0.0, 40.0)), strs(&["A", "B"]));
}

// req: REQ_BRD_142
#[test]
fn req_brd_142_incremental_scope_covers_component_and_room() {
    let b = room_board(
        &[("PWR", "F.Cu", 10.0, 10.0, 30.0, 30.0)],
        &[part("OUT", 60.0, 50.0, 4.0, 2.0), part("IN", 20.0, 20.0, 4.0, 2.0)],
        &[("OUT", "PWR"), ("IN", "PWR")],
    );
    let region = |x0: f64, y0: f64, x1: f64, y1: f64| Some(Rect::from_points(Point::mm(x0, y0), Point::mm(x1, y1)));
    let kinds = |scope| -> Vec<String> {
        let mut v: Vec<String> = outside_room(&b, scope).iter().map(|v| refs(&b, v)).collect();
        v.sort();
        v
    };
    assert_eq!(kinds(None), strs(&["OUT"]));
    // A moved component: the scope is around the component alone.
    assert_eq!(kinds(region(55.0, 45.0, 65.0, 55.0)), strs(&["OUT"]));
    // An edited room: the scope is around the room alone, the component is far from it.
    assert_eq!(kinds(region(5.0, 5.0, 35.0, 35.0)), strs(&["OUT"]));
    // A scope that meets neither the component nor its room.
    assert_eq!(kinds(region(80.0, 0.0, 95.0, 10.0)), Vec::<String>::new());
}
