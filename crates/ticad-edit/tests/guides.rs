//! Acceptance tests for named guide lines, snap points, and reference points
//! (T2.098: REQ_UI_060, REQ_UI_061, REQ_BRD_231).

use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_edit::snap::{SnapContext, SnapKind, Snapper};
use ticad_edit::{tl, GuideSnapSource, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::annot::Anchor;
use ticad_model::board::{GraphicGeom, Shape};
use ticad_model::units::{Nm, Point};

const MM: Nm = 1_000_000;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 50 40) (layer "Edge.Cuts") (width 0.1) (fill no) (uuid "edge-rect"))
)"#;

const BOARD_WITH_FP: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 50 40) (layer "Edge.Cuts") (width 0.1) (fill no) (uuid "edge-rect"))
  (footprint "Lib:U" (layer "F.Cu") (uuid "fp-u1") (at 5 5)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-u1-1")))
)"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_guides_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_board_src(path: &Path, src: &str) -> (Registry, Engine) {
    std::fs::write(path, src).unwrap();
    let reg = registry();
    let mut engine = Engine::new();
    engine.open(path).unwrap();
    (reg, engine)
}

fn open_board(path: &Path) -> (Registry, Engine) {
    open_board_src(path, BOARD)
}

fn run_ok(reg: &Registry, engine: &mut Engine, line: &str) -> String {
    let (id, params) = tl::parse_line(reg, line)
        .unwrap_or_else(|e| panic!("parse '{line}' failed: {e}"))
        .unwrap_or_else(|| panic!("empty command '{line}'"));
    let reply = reg.invoke(engine, &id, params);
    assert!(!reply.is_error, "command '{line}' failed: {}", reply.text);
    reply.text
}

// req: REQ_UI_060
#[test]
fn req_ui_060_named_guide_lines_snap() {
    let tmp = TempDir::new("ui_060");
    let path = tmp.file("board.kicad_pcb");
    let (reg, mut engine) = open_board(&path);

    // Place horizontal, vertical, and 45-degree guide lines (with colour).
    run_ok(&reg, &mut engine, "guide.add g_horiz horizontal 0 10 color=\"#ff5500\"");
    run_ok(&reg, &mut engine, "guide.add g_vert vertical 20 0");
    run_ok(&reg, &mut engine, "guide.add g_diag45 45 0 0");
    run_ok(&reg, &mut engine, "guide.add g_diag135 -45 10 0");

    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(GuideSnapSource::new()));
    let ctx = SnapContext::default();

    // Horizontal guide at y = 10 mm beats grid snapping.
    let snap_h = snapper.snap(Point::new(7_300_000, 10_200_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(snap_h.kind, SnapKind::Guide);
    assert_eq!(snap_h.point, Point::new(7_300_000, 10 * MM));
    assert_eq!(snap_h.guides[0].label.as_deref(), Some("g_horiz"));

    // Vertical guide at x = 20 mm.
    let snap_v = snapper.snap(Point::new(19_850_000, 14_200_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(snap_v.kind, SnapKind::Guide);
    assert_eq!(snap_v.point, Point::new(20 * MM, 14_200_000));
    assert_eq!(snap_v.guides[0].label.as_deref(), Some("g_vert"));

    // 45-degree guide through (0, 0): near (3, 3.1) snaps onto x == y.
    let snap_45 = snapper.snap(Point::new(3_000_000, 3_100_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(snap_45.kind, SnapKind::Guide);
    assert_eq!(snap_45.point.x, snap_45.point.y);
    assert_eq!(snap_45.guides[0].label.as_deref(), Some("g_diag45"));

    // Intersection of g_diag45 (y = x) and g_diag135 (x + y = 10) at (5, 5).
    let snap_ix = snapper.snap(Point::new(5_000_000, 5_100_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(snap_ix.kind, SnapKind::Guide);
    assert_eq!(snap_ix.point, Point::new(5 * MM, 5 * MM));
    assert_eq!(snap_ix.guides.len(), 2);

    // -45-degree guide through (10, 0): near (12, -1.9) snaps onto (x - 10) == -y.
    let snap_135 = snapper.snap(Point::new(12_000_000, -1_900_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(snap_135.kind, SnapKind::Guide);
    assert_eq!(snap_135.point.x - 10 * MM, -snap_135.point.y);
    assert_eq!(snap_135.guides[0].label.as_deref(), Some("g_diag135"));

    // Rename, move, and delete are undoable.
    run_ok(&reg, &mut engine, "guide.rename g_horiz g_h_renamed");
    assert!(engine.board().unwrap().guides.line("g_h_renamed").is_some());
    assert!(engine.board().unwrap().guides.line("g_horiz").is_none());

    run_ok(&reg, &mut engine, "guide.move g_h_renamed 0 15");
    assert_eq!(engine.board().unwrap().guides.line("g_h_renamed").unwrap().anchor.y, 15 * MM);

    run_ok(&reg, &mut engine, "edit.undo");
    assert_eq!(engine.board().unwrap().guides.line("g_h_renamed").unwrap().anchor.y, 10 * MM);
    run_ok(&reg, &mut engine, "edit.redo");
    assert_eq!(engine.board().unwrap().guides.line("g_h_renamed").unwrap().anchor.y, 15 * MM);

    run_ok(&reg, &mut engine, "guide.delete g_diag135");
    assert!(engine.board().unwrap().guides.line("g_diag135").is_none());

    // Saved with the board and preserved on reload.
    run_ok(&reg, &mut engine, "board.save");
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    assert_eq!(reopened.board().unwrap().guides.lines.len(), 3);
    let loaded = reopened.board().unwrap().guides.line("g_h_renamed").unwrap();
    assert_eq!(loaded.anchor.y, 15 * MM);
    assert_eq!(loaded.color.as_deref(), Some("#ff5500"));

    // Never part of fabrication output.
    let out_with = tmp.file("fab_with");
    let out_without = tmp.file("fab_without");
    run_ok(&reg, &mut reopened, &format!("fab.export \"{}\"", out_with.display()));
    run_ok(&reg, &mut reopened, "guide.delete g_h_renamed");
    run_ok(&reg, &mut reopened, "guide.delete g_vert");
    run_ok(&reg, &mut reopened, "guide.delete g_diag45");
    run_ok(&reg, &mut reopened, &format!("fab.export \"{}\"", out_without.display()));

    let mut files_with: Vec<_> = std::fs::read_dir(&out_with)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let mut files_without: Vec<_> = std::fs::read_dir(&out_without)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    files_with.sort();
    files_without.sort();
    assert_eq!(files_with, files_without);
    for name in files_with {
        assert_eq!(
            std::fs::read(out_with.join(&name)).unwrap(),
            std::fs::read(out_without.join(&name)).unwrap(),
            "fabrication output {:?} differed when guides were present",
            name
        );
    }
}

// req: REQ_UI_061
#[test]
fn req_ui_061_named_snap_points_snap() {
    let tmp = TempDir::new("ui_061");
    let path = tmp.file("board.kicad_pcb");
    let (reg, mut engine) = open_board(&path);

    run_ok(&reg, &mut engine, "snap_point.add SP1 12.34 23.45 color=\"#00ccff\"");
    let listed = run_ok(&reg, &mut engine, "guide.list");
    assert!(listed.contains("SP1"), "guide.list output: {listed}");

    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(GuideSnapSource::new()));
    let ctx = SnapContext::default();

    // Cursor near SP1 snaps to exact snap point coordinates, taking priority over grid.
    let res = snapper.snap(Point::new(12_500_000, 23_300_000), &ctx, &engine.snapshot().unwrap());
    assert_eq!(res.kind, SnapKind::Guide);
    assert_eq!(res.point, Point::new(12_340_000, 23_450_000));
    assert_eq!(res.guides[0].label.as_deref(), Some("SP1"));

    // Rename, move, delete, undo, and save round-trip.
    run_ok(&reg, &mut engine, "snap_point.rename SP1 SP_MAIN");
    run_ok(&reg, &mut engine, "snap_point.move SP_MAIN 30 40");
    assert_eq!(
        engine.board().unwrap().guides.point("SP_MAIN").unwrap().pos,
        Point::new(30 * MM, 40 * MM)
    );

    run_ok(&reg, &mut engine, "edit.undo");
    assert_eq!(
        engine.board().unwrap().guides.point("SP_MAIN").unwrap().pos,
        Point::new(12_340_000, 23_450_000)
    );

    run_ok(&reg, &mut engine, "board.save");
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    let sp = reopened.board().unwrap().guides.point("SP_MAIN").unwrap();
    assert_eq!(sp.pos, Point::new(12_340_000, 23_450_000));
    assert_eq!(sp.color.as_deref(), Some("#00ccff"));

    run_ok(&reg, &mut engine, "snap_point.delete SP_MAIN");
    assert!(engine.board().unwrap().guides.point("SP_MAIN").is_none());
}

// req: REQ_BRD_231
#[test]
fn req_brd_231_reference_points_as_snap_dimension_and_placement_anchor() {
    let tmp = TempDir::new("brd_231");
    let path = tmp.file("board.kicad_pcb");
    let (reg, mut engine) = open_board_src(&path, BOARD_WITH_FP);

    run_ok(&reg, &mut engine, "snap_point.add RP1 12.5 15");
    run_ok(&reg, &mut engine, "snap_point.add RP2 32.5 15");

    // 1. Usable for snapping.
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(GuideSnapSource::new()));
    let snap = snapper.snap(
        Point::new(12_650_000, 15_100_000),
        &SnapContext::default(),
        &engine.snapshot().unwrap(),
    );
    assert_eq!(snap.kind, SnapKind::Guide);
    assert_eq!(snap.point, Point::new(12_500_000, 15 * MM));

    // 2. Usable for dimensioning via ref:NAME.
    let dim_reply = reg.invoke(
        &mut engine,
        "dimension.add",
        Params::new()
            .text("kind", "aligned")
            .text("from", "ref:RP1")
            .text("to", "ref:RP2")
            .text("height", "5"),
    );
    assert!(!dim_reply.is_error, "dimension.add failed: {}", dim_reply.text);

    let board = engine.board().unwrap();
    assert_eq!(board.dimensions.len(), 1);
    let dim = &board.dimensions[0];
    assert_eq!(dim.a, Some(Anchor::RefPoint { name: "RP1".into() }));
    assert_eq!(dim.b, Some(Anchor::RefPoint { name: "RP2".into() }));
    assert_eq!(dim.a.as_ref().unwrap().resolve(board), Some(Point::new(12_500_000, 15 * MM)));
    assert_eq!(dim.b.as_ref().unwrap().resolve(board), Some(Point::new(32_500_000, 15 * MM)));
    let layout = dim.layout(board);
    assert!(layout.anchored);
    assert_eq!(layout.texts[0].1, "20");

    // Moving RP2 updates the dimension endpoint automatically.
    run_ok(&reg, &mut engine, "snap_point.move RP2 42.5 15");
    let board = engine.board().unwrap();
    let moved_dim = &board.dimensions[0];
    assert_eq!(moved_dim.b.as_ref().unwrap().resolve(board), Some(Point::new(42_500_000, 15 * MM)));
    assert_eq!(moved_dim.layout(board).texts[0].1, "30");

    // Save and reopen preserves Anchor::RefPoint across reload.
    run_ok(&reg, &mut engine, "board.save");
    let mut reopened = Engine::new();
    reopened.open(&path).unwrap();
    let reloaded_board = reopened.board().unwrap();
    assert_eq!(reloaded_board.dimensions.len(), 1);
    let reloaded_dim = &reloaded_board.dimensions[0];
    assert_eq!(reloaded_dim.a, Some(Anchor::RefPoint { name: "RP1".into() }));
    assert_eq!(reloaded_dim.b, Some(Anchor::RefPoint { name: "RP2".into() }));

    // 3. Usable as placement anchor (`ref:NAME` wherever a point is typed).
    run_ok(&reg, &mut engine, "place.move U1 at=ref:RP1");
    let board = engine.board().unwrap();
    assert_eq!(board.footprint("U1").unwrap().pos, Point::new(12_500_000, 15 * MM));

    run_ok(&reg, &mut engine, "edit.move ref:RP2 items=U1");
    let board = engine.board().unwrap();
    assert_eq!(board.footprint("U1").unwrap().pos, Point::new(42_500_000, 15 * MM));

    run_ok(&reg, &mut engine, "via.place ref:RP1 net=GND");
    let board = engine.board().unwrap();
    assert_eq!(board.vias.len(), 1);
    assert_eq!(board.vias[0].pos, Point::new(12_500_000, 15 * MM));

    run_ok(&reg, &mut engine, "draw.line Dwgs.User ref:RP1 ref:RP2");
    let board = engine.board().unwrap();
    let line = board
        .graphics
        .iter()
        .find(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { a, b }) if a == Point::new(12_500_000, 15 * MM) && b == Point::new(42_500_000, 15 * MM)));
    assert!(line.is_some(), "expected line drawn between ref:RP1 and ref:RP2");

    // Other typed-point inputs also accept ref:NAME.
    run_ok(&reg, &mut engine, "setup.origin drill ref:RP1");
    assert_eq!(engine.board().unwrap().origins.drill, Point::new(12_500_000, 15 * MM));

    run_ok(&reg, &mut engine, "route.begin ref:RP1 layer=F.Cu net=GND");
    run_ok(&reg, &mut engine, "route.to at=ref:RP2");
    run_ok(&reg, &mut engine, "route.commit");
    assert!(
        engine.board().unwrap().tracks.iter().any(|t| {
            matches!(
                t.geom,
                ticad_model::board::TrackGeom::Segment { a, b }
                    if a == Point::new(12_500_000, 15 * MM) && b == Point::new(42_500_000, 15 * MM)
            )
        }),
        "expected routed track between ref:RP1 and ref:RP2"
    );

    // Leader anchored at ref:RP1.
    let leader_reply = reg.invoke(
        &mut engine,
        "leader.add",
        Params::new().text("target", "ref:RP1").text("text", "Anchor").text("x", "5").text("y", "5"),
    );
    assert!(!leader_reply.is_error, "leader.add failed: {}", leader_reply.text);
    assert_eq!(engine.board().unwrap().leaders.len(), 1);
    assert_eq!(engine.board().unwrap().leaders[0].target, Some(Anchor::RefPoint { name: "RP1".into() }));

    // Renaming RP1 (with surrounding spaces) rewrites anchored dimensions and leaders with the trimmed name;
    // deleting RP2 and RP1_NEW warns about lost anchors.
    let rename_reply = reg.invoke(
        &mut engine,
        "snap_point.rename",
        Params::new().text("name", "RP1").text("new_name", " RP1_NEW "),
    );
    assert!(!rename_reply.is_error, "snap_point.rename failed: {}", rename_reply.text);
    assert!(
        rename_reply.text.contains("1 dimension(s), 1 leader(s)"),
        "expected updated dimension and leader count, got: {}",
        rename_reply.text
    );
    let board = engine.board().unwrap();
    assert_eq!(board.dimensions[0].a, Some(Anchor::RefPoint { name: "RP1_NEW".into() }));
    assert!(board.dimensions[0].layout(board).anchored);
    assert_eq!(board.leaders[0].target, Some(Anchor::RefPoint { name: "RP1_NEW".into() }));
    assert!(board.leaders[0].layout(board).anchored);

    let del_reply = run_ok(&reg, &mut engine, "snap_point.delete RP2");
    assert!(
        del_reply.contains("1 dimension(s) lost their anchor"),
        "expected lost-anchor notice, got: {del_reply}"
    );
    let del_rp1_reply = run_ok(&reg, &mut engine, "snap_point.delete RP1_NEW");
    assert!(
        del_rp1_reply.contains("1 dimension(s), 1 leader(s) lost their anchor"),
        "expected lost-anchor notice for dim and leader, got: {del_rp1_reply}"
    );
}
