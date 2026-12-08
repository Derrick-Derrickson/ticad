//! T1.096: rooms are rule areas bound to components by a sheet path, a component class or a
//! group. Only the binding is stored; the components are resolved from the board when asked for.
use std::path::PathBuf;

use ticad_core::session::Session;
use ticad_model::area::{RoomBinding, RuleArea};
use ticad_model::board::{Board, Keepout, NetId, Zone, ZoneConnection};
use ticad_model::footprint::{Field, Footprint};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

/// Removes its directory when dropped, so no temp files outlive the test.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-room-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }
    fn board_path(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A footprint with the given uuid, sheet file, sheet name (instance) and component classes.
fn footprint(uuid: &str, sheet_file: &str, sheet_name: &str, classes: &[&str]) -> Footprint {
    Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        lib_id: "R:0603".into(),
        reference: uuid.into(),
        value: "10k".into(),
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![],
        graphics: vec![],
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![Field::user("Sheetfile", sheet_file), Field::user("Sheetname", sheet_name)],
        component_class: classes.iter().map(|c| c.to_string()).collect(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

/// A keep-out zone (a rule area) with the given uuid, outline 10 mm square at the origin.
fn room_zone(uuid: &str) -> Zone {
    let mm = |v: i64| Point { x: v * 1_000_000, y: 0 };
    let outline = vec![vec![
        mm(0),
        Point { x: 10_000_000, y: 0 },
        Point { x: 10_000_000, y: 10_000_000 },
        Point { x: 0, y: 10_000_000 },
    ]];
    Zone {
        net: NetId::NONE,
        layers: LayerSet::default(),
        name: uuid.into(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout { footprints: true, ..Default::default() }),
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

/// The rule area of the board with the given zone uuid.
fn area(b: &Board, uuid: &str) -> RuleArea {
    b.rule_areas().into_iter().find(|a| a.uuid == uuid).unwrap()
}

// Three footprints. U1 and R1 are two instances of channel.kicad_sch (sheet names Ch1 and Ch2),
// U1 and C1 are in class "rf", and C1 is on top.kicad_sch. Group "grp" holds U1 and C1, and a
// second group with the same name, "grp", holds R1.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(net 0 "")
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-u1") (at 1 2)
		(property "Reference" "U1") (property "Value" "x")
		(property "Sheetfile" "channel.kicad_sch") (property "Sheetname" "Ch1")
		(component_classes (class "rf")))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-r1") (at 3 4)
		(property "Reference" "R1") (property "Value" "x")
		(property "Sheetfile" "channel.kicad_sch") (property "Sheetname" "Ch2"))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-c1") (at 5 6)
		(property "Reference" "C1") (property "Value" "x")
		(property "Sheetfile" "top.kicad_sch") (property "Sheetname" "Top")
		(component_classes (class "rf")))
	(group "grp" (uuid "g-1") (members "fp-u1" "fp-c1"))
	(group "grp" (uuid "g-2") (members "fp-r1"))
)
"#;

// req: REQ_BRD_140
#[test]
fn req_brd_140_room_bound_to_sheet_class_or_group() {
    let dir = TmpDir::new("bind");
    std::fs::write(dir.board_path(), BOARD).unwrap();
    let mut s = Session::open(dir.board_path()).unwrap();

    // One room per binding: two sheet instances of the same sheet file, a class and a group.
    for uuid in ["z-ch1", "z-ch2", "z-class", "z-group"] {
        s.board.zones.push(room_zone(uuid));
    }
    s.board.rooms.insert("z-ch1".into(), RoomBinding::Sheet("/Ch1/".into()));
    s.board.rooms.insert("z-ch2".into(), RoomBinding::Sheet("/Ch2/".into()));
    s.board.rooms.insert("z-class".into(), RoomBinding::Class("rf".into()));
    s.board.rooms.insert("z-group".into(), RoomBinding::Group("g-1".into()));
    assert_eq!(area(&s.board, "z-ch1").components(&s.board), vec!["fp-u1"]);
    assert_eq!(area(&s.board, "z-ch2").components(&s.board), vec!["fp-r1"]);
    assert_eq!(area(&s.board, "z-class").components(&s.board), vec!["fp-u1", "fp-c1"]);
    assert_eq!(area(&s.board, "z-group").components(&s.board), vec!["fp-u1", "fp-c1"]);

    // Membership follows a netlist change: a part added on Ch1 and in the class later belongs to
    // those rooms without the rooms being touched.
    s.board.footprints.push(footprint("fp-new", "channel.kicad_sch", "Ch1", &["rf"]));
    assert_eq!(area(&s.board, "z-ch1").components(&s.board), vec!["fp-u1", "fp-new"]);
    assert_eq!(area(&s.board, "z-class").components(&s.board), vec!["fp-u1", "fp-c1", "fp-new"]);
    assert_eq!(area(&s.board, "z-group").components(&s.board), vec!["fp-u1", "fp-c1"]);

    // Round trip: the binding is stored, not the resolved list, and survives save and reload.
    s.save(Some(dir.board_path().as_path())).unwrap();
    let text = std::fs::read_to_string(dir.board_path()).unwrap();
    let stored = text
        .lines()
        .find(|l| l.contains("ticad:rooms"))
        .expect("the rooms property is written");
    assert!(stored.contains("Ch1"), "the binding itself is stored: {stored}");
    for uuid in ["fp-u1", "fp-r1", "fp-c1", "fp-new"] {
        assert!(!stored.contains(uuid), "no footprint uuid may be stored in the rooms property: {stored}");
    }
    let back = Session::open(dir.board_path()).unwrap().board;
    assert_eq!(back.rooms, s.board.rooms);
    assert_eq!(area(&back, "z-ch1").components(&back), vec!["fp-u1", "fp-new"]);
    let mut again = Session::open(dir.board_path()).unwrap();
    again.save(Some(dir.board_path().as_path())).unwrap();
    assert_eq!(std::fs::read_to_string(dir.board_path()).unwrap(), text);
}

// A group binding is by uuid: renaming the group keeps the room, and of two groups with the same
// name each room picks its own group.
#[test]
fn room_group_binding_is_by_uuid() {
    let dir = TmpDir::new("group");
    let renamed = BOARD.replacen(r#"(group "grp" (uuid "g-1")"#, r#"(group "renamed" (uuid "g-1")"#, 1);
    std::fs::write(dir.board_path(), renamed).unwrap();
    let mut s = Session::open(dir.board_path()).unwrap();
    s.board.zones.push(room_zone("z-g1"));
    s.board.zones.push(room_zone("z-g2"));
    s.board.rooms.insert("z-g1".into(), RoomBinding::Group("g-1".into()));
    s.board.rooms.insert("z-g2".into(), RoomBinding::Group("g-2".into()));
    assert_eq!(area(&s.board, "z-g1").components(&s.board), vec!["fp-u1", "fp-c1"]);
    assert_eq!(area(&s.board, "z-g2").components(&s.board), vec!["fp-r1"]);
}

// A group binding names no group on the board: the room has no components.
#[test]
fn room_with_unknown_group_has_no_components() {
    let mut b = Board::new();
    b.footprints.push(footprint("fp-a", "x.kicad_sch", "X", &[]));
    let room = RuleArea {
        uuid: "r".into(),
        room: Some(RoomBinding::Group("missing".into())),
        ..Default::default()
    };
    assert!(room.components(&b).is_empty());
}

// A rule area that is not a room has no components.
#[test]
fn rule_area_without_binding_is_not_a_room() {
    let mut b = Board::new();
    b.footprints.push(footprint("fp-a", "x.kicad_sch", "X", &["rf"]));
    let area = RuleArea { uuid: "r".into(), ..Default::default() };
    assert!(area.components(&b).is_empty());
}

// KiCad 8 and later write the full sheet path in a `(sheetname ..)` token and no `Sheetname`
// property. The path is used as is, nested sheets included.
#[test]
fn room_sheet_binding_reads_sheetname_token() {
    let dir = TmpDir::new("token");
    let board = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(net 0 "")
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-a") (at 1 2)
		(property "Reference" "R1") (property "Value" "x")
		(sheetname "/Ch1/") (sheetfile "channel.kicad_sch"))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-b") (at 3 4)
		(property "Reference" "R2") (property "Value" "x")
		(sheetname "/Ch2/") (sheetfile "channel.kicad_sch"))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-n") (at 5 6)
		(property "Reference" "R3") (property "Value" "x")
		(sheetname "/Top/Ch1/") (sheetfile "channel.kicad_sch"))
)
"#;
    std::fs::write(dir.board_path(), board).unwrap();
    let mut s = Session::open(dir.board_path()).unwrap();
    for (z, path) in [("z1", "/Ch1/"), ("z2", "/Ch2/"), ("z3", "/Top/Ch1/")] {
        s.board.zones.push(room_zone(z));
        s.board.rooms.insert(z.into(), RoomBinding::Sheet(path.into()));
    }
    assert_eq!(area(&s.board, "z1").components(&s.board), vec!["fp-a"]);
    assert_eq!(area(&s.board, "z2").components(&s.board), vec!["fp-b"]);
    assert_eq!(area(&s.board, "z3").components(&s.board), vec!["fp-n"]);
}
