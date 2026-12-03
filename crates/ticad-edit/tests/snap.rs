//! Acceptance tests for Snapper core and grid snapping (T2.055: REQ_BRD_099, REQ_UI_062).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use ticad_core::Snapshot;
use ticad_edit::grid::{Grid, GridKind};
use ticad_edit::grid_types::GridObjectType;
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::snap::{
    register_snap_prefs, SnapContext, SnapKind, Snapper, PREF_GRID_SUSPEND_MODIFIER,
};
use ticad_edit::tool::Modifiers;
use ticad_edit::EditorState;
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_model::Board;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_snap_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Arc<Snapshot>) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let snap = e.snapshot().unwrap();
    (dir, e, snap)
}

fn snapshot_with_grid(grid: Grid) -> Snapshot {
    let mut board = Board::new();
    board.grids.grids = vec![grid];
    board.grids.active = 0;
    Snapshot::new(1, Arc::new(board))
}

// req: REQ_BRD_099
#[test]
fn req_brd_099_cursor_and_moved_objects_snap_to_grid() {
    // 1. Cursor snapping to active 1 mm Cartesian grid.
    let grid = Grid {
        name: "1mm".into(),
        spacing_x: 1_000_000,
        spacing_y: 1_000_000,
        origin: Point::ZERO,
        kind: GridKind::Cartesian,
    };
    let snap = snapshot_with_grid(grid);
    let snapper = Snapper::new();

    let cursor_res = snapper.snap(
        Point::new(1_340_000, 2_670_000),
        &SnapContext::cursor(Modifiers::NONE),
        &snap,
    );
    assert_eq!(cursor_res.point, Point::new(1_000_000, 3_000_000));
    assert_eq!(cursor_res.kind, SnapKind::Grid);
    assert!(cursor_res.guides.is_empty());

    // 2. Per-object-type grid override applies when context specifies an object type.
    let mut board = (*snap.board).clone();
    board
        .grids
        .add(Grid {
            name: "fine_routing".into(),
            spacing_x: 250_000,
            spacing_y: 250_000,
            origin: Point::ZERO,
            kind: GridKind::Cartesian,
        })
        .unwrap();
    board
        .grids
        .set_override(GridObjectType::Routing, Some("fine_routing"))
        .unwrap();
    let override_snap = Snapshot::new(2, Arc::new(board));

    let routed_res = snapper.snap(
        Point::new(1_240_000, 2_760_000),
        &SnapContext::for_type(GridObjectType::Routing),
        &override_snap,
    );
    assert_eq!(routed_res.point, Point::new(1_250_000, 2_750_000));
    assert_eq!(routed_res.kind, SnapKind::Grid);

    // 3. Polar grid snapping through Snapper::snap.
    let polar_snap = snapshot_with_grid(Grid {
        name: "polar".into(),
        spacing_x: 1_000_000,
        spacing_y: 90_000_000, // 90 degrees in udeg
        origin: Point::ZERO,
        kind: GridKind::Polar,
    });
    let polar_res = snapper.snap(
        Point::new(100_000, 1_900_000),
        &SnapContext::cursor(Modifiers::NONE),
        &polar_snap,
    );
    assert_eq!(polar_res.point, Point::new(0, 2_000_000));
    assert_eq!(polar_res.kind, SnapKind::Grid);

    // 4. Moved object snapping by its anchor on a real corpus board copy.
    let (_dir, _engine, corpus_snap) = open_corpus_copy("moved_anchor");
    let fp = corpus_snap
        .board
        .footprints
        .iter()
        .next()
        .expect("corpus board has footprints");
    let raw_delta = Point::new(1_340_000, -2_670_000);
    let move_ctx = SnapContext::for_move(Some(GridObjectType::Components), fp.pos, Modifiers::NONE);
    let moved_res = snapper.snap_moved(fp.pos, raw_delta, &move_ctx, &corpus_snap);
    assert_eq!(moved_res.kind, SnapKind::Grid);

    let active_grid = corpus_snap.board.grids.active_grid().unwrap();
    assert_eq!(active_grid.nearest(moved_res.point), moved_res.point);

    // EditorState exposes the same snapper.
    let editor = EditorState::new();
    let via_editor = editor.snap(
        Point::new(1_340_000, 2_670_000),
        &SnapContext::cursor(Modifiers::NONE),
        &snap,
    );
    assert_eq!(via_editor.point, Point::new(1_000_000, 3_000_000));

    // Performance check: well under 100 us per call.
    let start = Instant::now();
    for i in 0..1000_i64 {
        let p = Point::new(1_340_000 + i, 2_670_000 - i);
        let r = snapper.snap(p, &SnapContext::cursor(Modifiers::NONE), &snap);
        std::hint::black_box(r);
    }
    let elapsed_per_call = start.elapsed() / 1000;
    assert!(
        elapsed_per_call.as_micros() < 100,
        "Snapper::snap took {:?} per call (budget < 100 us)",
        elapsed_per_call
    );
}

// req: REQ_UI_062
#[test]
fn req_ui_062_modifier_disables_grid_snap() {
    let grid = Grid {
        name: "1mm".into(),
        spacing_x: 1_000_000,
        spacing_y: 1_000_000,
        origin: Point::ZERO,
        kind: GridKind::Cartesian,
    };
    let snap = snapshot_with_grid(grid);
    let snapper = Snapper::new();

    let raw_cursor = Point::new(1_345_678, 2_654_321);

    // Without modifier: snaps to grid.
    let snapped = snapper.snap(raw_cursor, &SnapContext::cursor(Modifiers::NONE), &snap);
    assert_eq!(snapped.point, Point::new(1_000_000, 3_000_000));
    assert_eq!(snapped.kind, SnapKind::Grid);

    // With default suspend modifier (Alt): grid snap is suspended, raw point returned.
    let alt_held = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let unsnapped = snapper.snap(raw_cursor, &SnapContext::cursor(alt_held), &snap);
    assert_eq!(unsnapped.point, raw_cursor);
    assert_eq!(unsnapped.kind, SnapKind::None);

    // Moved object anchor also suspends grid snap while modifier is held.
    let anchor = Point::new(5_000_000, 5_000_000);
    let delta = Point::new(123_456, 654_321);
    let move_ctx = SnapContext::for_move(Some(GridObjectType::Components), anchor, alt_held);
    let unsnapped_move = snapper.snap_moved(anchor, delta, &move_ctx, &snap);
    assert_eq!(
        unsnapped_move.point,
        Point::new(anchor.x + delta.x, anchor.y + delta.y)
    );
    assert_eq!(unsnapped_move.kind, SnapKind::None);

    // Releasing the modifier restores grid snapping.
    let resumed = snapper.snap(raw_cursor, &SnapContext::cursor(Modifiers::NONE), &snap);
    assert_eq!(resumed.point, Point::new(1_000_000, 3_000_000));
    assert_eq!(resumed.kind, SnapKind::Grid);

    // Custom suspend modifier via preferences (e.g. Ctrl+Shift as in Altium).
    let prefs = PrefsHandle::default();
    prefs.register_schema(register_snap_prefs).unwrap();
    prefs
        .set(
            PREF_GRID_SUSPEND_MODIFIER,
            PrefValue::String("ctrl+shift".into()),
        )
        .unwrap();
    let custom_snapper = Snapper::with_prefs(prefs);

    let ctrl_only = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let still_snapped = custom_snapper.snap(raw_cursor, &SnapContext::cursor(ctrl_only), &snap);
    assert_eq!(still_snapped.kind, SnapKind::Grid);

    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
    };
    let suspended = custom_snapper.snap(raw_cursor, &SnapContext::cursor(ctrl_shift), &snap);
    assert_eq!(suspended.point, raw_cursor);
    assert_eq!(suspended.kind, SnapKind::None);
}
