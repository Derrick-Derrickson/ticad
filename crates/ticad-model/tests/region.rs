//! T1.082: board regions with their own stacks, bend lines and flex layer types.
//!
//! Saves go through the real path (`Session::save`) and a fresh load.

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::integrity::{check_integrity, Finding, Kind};
use ticad_model::layer::LayerId;
use ticad_model::region::{BendLine, BoardRegion, RegionError, RegionKind};
use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::units::Point;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (25 "Edge.Cuts" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-region-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str, text: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, text).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

/// A point in mm.
fn pt(x: i64, y: i64) -> Point {
    Point { x: x * 1_000_000, y: y * 1_000_000 }
}

/// Square from (x0, y0) to (x1, y1), in mm, as one ring.
fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)]
}

fn rigid_region() -> BoardRegion {
    BoardRegion {
        uuid: "r-rigid".into(),
        name: "core".into(),
        outline: square(0, 0, 10, 10),
        stack: LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000),
        kind: RegionKind::Rigid,
    }
}

/// A flex stack: coverlay, copper, polyimide core, copper, then the flex-only layer types.
fn flex_stack() -> LayerStack {
    let mut core = StackLayer::new("dielectric 1", StackKind::Dielectric, 25_000);
    core.sub_type = "core".into();
    core.slab.material = "Polyimide".into();
    core.slab.epsilon_r = Some(3.4);
    let mut st = LayerStack::default();
    st.layers = vec![
        StackLayer::new("coverlay top", StackKind::Coverlay, 25_000),
        StackLayer::new("F.Cu", StackKind::Copper, 35_000),
        core,
        StackLayer::new("B.Cu", StackKind::Copper, 35_000),
        StackLayer::new("stiffener", StackKind::Stiffener, 100_000),
        StackLayer::new("adhesive", StackKind::Adhesive, 25_000),
        StackLayer::new("bend area", StackKind::BendArea, 0),
        StackLayer::new("psa", StackKind::PressureSensitiveAdhesive, 50_000),
    ];
    st.via_plating = 25_000;
    st.copper_finish = "None".into();
    st.dielectric_constraints = false;
    st.assign_uids();
    st
}

/// The regions of a board, as a list in order.
fn regions_of(b: &Board) -> Vec<BoardRegion> {
    b.regions.iter().cloned().collect()
}

fn findings_of(b: &Board, kind: Kind) -> Vec<Finding> {
    check_integrity(b).into_iter().filter(|f| f.kind == kind).collect()
}

fn flex_region() -> BoardRegion {
    BoardRegion { uuid: "r-flex".into(), name: "tail".into(), outline: square(10, 0, 20, 10), stack: flex_stack(), kind: RegionKind::Flex }
}

// req: REQ_BRD_023
#[test]
fn req_brd_023_named_regions_with_own_stacks() {
    let (mut s, p, _dir) = open("023", BOARD);
    let (rigid, flex) = (rigid_region(), flex_region());
    s.board.regions = [rigid.clone(), flex.clone()].into_iter().collect();
    // Each point answers with the stack of the region that holds it; a point in no region
    // gets the board's own stack.
    assert_eq!(s.board.stack_at(pt(5, 5)), &rigid.stack);
    assert_eq!(s.board.stack_at(pt(15, 5)), &flex.stack);
    assert_eq!(s.board.stack_at(pt(30, 30)), &s.board.stack);
    // Names, kinds, outlines and stacks survive a save and a reload.
    let b = reload(&mut s, &p);
    assert_eq!(regions_of(&b), vec![rigid.clone(), flex.clone()]);
    assert_eq!(b.regions[1].name, "tail");
    assert_eq!(b.regions[1].kind, RegionKind::Flex);
    assert!(findings_of(&b, Kind::RegionOverlap).is_empty());
    assert_eq!(b.stack_at(pt(15, 5)), &flex.stack);
    assert_eq!(b.stack_at(pt(5, 5)), &rigid.stack);
}

// req: REQ_BRD_024
#[test]
fn req_brd_024_bend_lines_with_angle_radius_sequence() {
    let (mut s, p, _dir) = open("024", BOARD);
    s.board.regions = [rigid_region(), flex_region()].into_iter().collect();
    let first = BendLine { region: "r-flex".into(), line: (pt(12, 0), pt(12, 10)), angle: 90.0, radius: 1_000_000, sequence: 1 };
    let second = BendLine { region: "r-flex".into(), line: (pt(16, 0), pt(16, 10)), angle: 180.0, radius: 2_500_000, sequence: 2 };
    s.board.add_bend_line(first.clone()).unwrap();
    s.board.add_bend_line(second.clone()).unwrap();
    // A bend line outside the flex region is rejected, as is one in a rigid region or in no
    // region at all.
    let outside = BendLine { line: (pt(25, 0), pt(25, 10)), ..first.clone() };
    assert_eq!(s.board.add_bend_line(outside), Err(RegionError::OutsideRegion));
    let rigid = BendLine { region: "r-rigid".into(), line: (pt(5, 0), pt(5, 10)), ..first.clone() };
    assert_eq!(s.board.add_bend_line(rigid), Err(RegionError::NotFlex));
    let orphan = BendLine { region: "nope".into(), ..first.clone() };
    assert_eq!(s.board.add_bend_line(orphan), Err(RegionError::NoRegion));
    assert_eq!(s.board.bend_lines.len(), 2);
    // Angle, radius, sequence and line round trip.
    let b = reload(&mut s, &p);
    assert_eq!(b.bend_lines, vec![first, second]);
    assert_eq!(b.bend_lines[1].sequence, 2);
    assert_eq!(b.bend_lines[1].angle, 180.0);
}

// req: REQ_BRD_023
#[test]
fn flex_layer_types_per_region_in_fab_output() {
    let (mut s, _p, _dir) = open("fab", BOARD);
    s.board.regions = [rigid_region(), flex_region()].into_iter().collect();
    // The outline file header lists each region and the flex layer types in its stack.
    let g = ticad_fab::gerber_layer(&s.board, LayerId::EDGE_CUTS, "board");
    assert!(g.contains("G04 ticad region core kind=rigid*\n"), "{g}");
    assert!(g.contains("G04 ticad region tail kind=flex flex_layers=coverlay,stiffener,adhesive,bend_area,psa*\n"), "{g}");
}

// req: REQ_BRD_023
#[test]
fn req_brd_023_overlapping_regions_are_integrity_findings() {
    let (mut s, p, _dir) = open("overlap", BOARD);
    // Regions that share an edge do not overlap; the flex region at x 10..20 touches the rigid one.
    s.board.regions = [rigid_region(), flex_region()].into_iter().collect();
    assert!(findings_of(&s.board, Kind::RegionOverlap).is_empty());
    // A tail that reaches into the core (x 5..15) shares the area x 5..10 with it.
    let mut tail = flex_region();
    tail.outline = square(5, 0, 15, 10);
    s.board.regions = [rigid_region(), tail].into_iter().collect();
    let f = findings_of(&s.board, Kind::RegionOverlap);
    assert_eq!(f.len(), 1, "{f:#?}");
    assert_eq!(f[0].object, "r-rigid");
    assert!(f[0].message.contains("tail") && f[0].message.contains("r-flex"), "{}", f[0].message);
    // The overlap survives a save and a reload, and is reported for the loaded board too.
    let b = reload(&mut s, &p);
    assert_eq!(findings_of(&b, Kind::RegionOverlap).len(), 1);
}

// req: REQ_BRD_024
#[test]
fn req_brd_024_bend_lines_not_held_by_a_flex_region_are_integrity_findings() {
    let (mut s, p, _dir) = open("bend-integrity", BOARD);
    s.board.regions = [rigid_region(), flex_region()].into_iter().collect();
    let good = BendLine { region: "r-flex".into(), line: (pt(12, 0), pt(12, 10)), angle: 90.0, radius: 1_000_000, sequence: 1 };
    s.board.add_bend_line(good.clone()).unwrap();
    assert!(findings_of(&s.board, Kind::BendLine).is_empty());
    // A file can hold lines that add_bend_line would refuse; they load and are reported.
    let outside = BendLine { line: (pt(25, 0), pt(25, 10)), ..good.clone() };
    let rigid = BendLine { region: "r-rigid".into(), line: (pt(5, 0), pt(5, 10)), ..good.clone() };
    let orphan = BendLine { region: "nope".into(), ..good.clone() };
    s.board.bend_lines.extend([outside, rigid, orphan]);
    let b = reload(&mut s, &p);
    assert_eq!(b.bend_lines.len(), 4);
    let f = findings_of(&b, Kind::BendLine);
    assert_eq!(f.len(), 3, "{f:#?}");
    assert!(f.iter().any(|x| x.object == "r-flex" && x.message.contains("outside")), "{f:#?}");
    assert!(f.iter().any(|x| x.object == "r-rigid" && x.message.contains("only allowed in flex")), "{f:#?}");
    assert!(f.iter().any(|x| x.object == "nope" && x.message.contains("no region")), "{f:#?}");
}

// req: REQ_BRD_024
#[test]
fn req_brd_024_bend_line_orphaned_by_region_change_or_removal() {
    let (mut s, p, _dir) = open("bend-orphan", BOARD);
    s.board.regions = [flex_region()].into_iter().collect();
    let line = BendLine { region: "r-flex".into(), line: (pt(12, 0), pt(12, 10)), angle: 90.0, radius: 1_000_000, sequence: 1 };
    s.board.add_bend_line(line).unwrap();
    // The region is changed to rigid: its bend line is reported.
    let mut rigid = flex_region();
    rigid.kind = RegionKind::Rigid;
    s.board.regions = [rigid].into_iter().collect();
    let b = reload(&mut s, &p);
    let f = findings_of(&b, Kind::BendLine);
    assert_eq!(f.len(), 1, "{f:#?}");
    assert!(f[0].message.contains("only allowed in flex"), "{}", f[0].message);
    // The region is removed: the line is an orphan.
    s.board.regions = Default::default();
    let b = reload(&mut s, &p);
    let f = findings_of(&b, Kind::BendLine);
    assert_eq!(f.len(), 1, "{f:#?}");
    assert!(f[0].message.contains("no region"), "{}", f[0].message);
}

// req: REQ_BRD_046
#[test]
fn req_brd_046_cavity_height_round_trips_in_region_stack() {
    let (mut s, p, _dir) = open("cavity-region", BOARD);
    let mut r = rigid_region();
    r.stack.layer_mut("F.Cu").unwrap().cavity_height = Some(900_000);
    s.board.regions = [r].into_iter().collect();
    let b = reload(&mut s, &p);
    let loaded = b.regions.iter().find(|x| x.uuid == "r-rigid").unwrap();
    assert_eq!(loaded.stack.layer("F.Cu").unwrap().cavity_height, Some(900_000));
}
