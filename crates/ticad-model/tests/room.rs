//! T1.096: rooms bound to components (a sheet, a component class or a group).
use std::path::PathBuf;

use ticad_core::session::Session;
use ticad_model::area::{Room, RoomBinding};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::group::Group;
use ticad_model::layer::LayerId;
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

/// A footprint with the given uuid, sheet file and component classes.
fn footprint(uuid: &str, sheet: &str, classes: &[&str]) -> Footprint {
    Footprint {
        lib_id: "R:0603".into(),
        reference: uuid.into(),
        value: "10k".into(),
        pos: Point { x: 0, y: 0 },
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![],
        graphics: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![ticad_model::footprint::Field::user("Sheetfile", sheet)],
        component_class: classes.iter().map(|c| c.to_string()).collect(),
        uuid: uuid.into(),
    }
}

fn uuids(room: &Room, b: &Board) -> Vec<String> {
    room.components(b)
}

// Board file with three footprints: U1 and R1 on power.kicad_sch (U1 in class "rf"), C1 on
// the top sheet in class "rf" too. Group "grp" holds U1 and C1.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(net 0 "")
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-u1") (at 1 2)
		(property "Reference" "U1") (property "Value" "x")
		(property "Sheetfile" "power.kicad_sch")
		(component_classes (class "rf")))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-r1") (at 3 4)
		(property "Reference" "R1") (property "Value" "x")
		(property "Sheetfile" "power.kicad_sch"))
	(footprint "R:0603" (layer "F.Cu") (uuid "fp-c1") (at 5 6)
		(property "Reference" "C1") (property "Value" "x")
		(property "Sheetfile" "top.kicad_sch")
		(component_classes (class "rf")))
	(group "grp" (uuid "g-1") (members "fp-u1" "fp-c1"))
)
"#;

// req: REQ_BRD_140
#[test]
fn req_brd_140_room_bound_to_sheet_class_or_group() {
    let dir = TmpDir::new("bind");
    std::fs::write(dir.board_path(), BOARD).unwrap();
    let mut s = Session::open(&dir.board_path()).unwrap();

    // One room of each binding.
    s.board.rooms = vec![
        Room {
            uuid: "r-sheet".into(),
            name: "sheet".into(),
            binding: RoomBinding::Sheet("power.kicad_sch".into()),
        },
        Room {
            uuid: "r-class".into(),
            name: "class".into(),
            binding: RoomBinding::Class("rf".into()),
        },
        Room {
            uuid: "r-group".into(),
            name: "group".into(),
            binding: RoomBinding::Group("grp".into()),
        },
    ];
    let sheet = s.board.rooms[0].clone();
    let class = s.board.rooms[1].clone();
    let group = s.board.rooms[2].clone();
    assert_eq!(uuids(&sheet, &s.board), vec!["fp-u1", "fp-r1"]);
    assert_eq!(uuids(&class, &s.board), vec!["fp-u1", "fp-c1"]);
    assert_eq!(uuids(&group, &s.board), vec!["fp-u1", "fp-c1"]);

    // Membership follows a netlist change: a part added on the sheet and in the class later
    // belongs to the room without the room being touched.
    s.board
        .footprints
        .push(footprint("fp-new", "power.kicad_sch", &["rf"]));
    assert_eq!(uuids(&sheet, &s.board), vec!["fp-u1", "fp-r1", "fp-new"]);
    assert_eq!(uuids(&class, &s.board), vec!["fp-u1", "fp-c1", "fp-new"]);
    assert_eq!(uuids(&group, &s.board), vec!["fp-u1", "fp-c1"]);

    // Round trip: the binding is stored, not the resolved list, and survives save and reload.
    s.save(Some(dir.board_path().as_path())).unwrap();
    let text = std::fs::read_to_string(dir.board_path()).unwrap();
    assert!(text.contains(r#"(property "ticad:rooms""#));
    assert!(
        !text.contains("fp-r1\" \"fp-u1"),
        "resolved member list must not be stored"
    );
    let back = Session::open(&dir.board_path()).unwrap().board;
    assert_eq!(back.rooms, s.board.rooms);
    let back_sheet = back.rooms[0].clone();
    assert_eq!(uuids(&back_sheet, &back), vec!["fp-u1", "fp-r1"]);
    let mut again = Session::open(&dir.board_path()).unwrap();
    again.save(Some(dir.board_path().as_path())).unwrap();
    assert_eq!(std::fs::read_to_string(dir.board_path()).unwrap(), text);
}

// A group binding names no group on the board: the room has no components.
#[test]
fn room_with_unknown_group_has_no_components() {
    let mut b = Board::new();
    b.footprints.push(footprint("fp-a", "x.kicad_sch", &[]));
    b.groups.push(Group {
        name: "other".into(),
        uuid: "g".into(),
        members: vec!["fp-a".into()],
    });
    let room = Room {
        uuid: "r".into(),
        name: "r".into(),
        binding: RoomBinding::Group("missing".into()),
    };
    assert!(room.components(&b).is_empty());
}
