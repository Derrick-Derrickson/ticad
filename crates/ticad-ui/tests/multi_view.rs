mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_model::LayerId;
use ticad_ui::app::HeadlessShell;
use ticad_ui::view_arrange::ViewArrangement;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_ui_multi_view_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_dir(rel_dir: &str, pcb_name: &str, dest_dir: &Path) -> PathBuf {
    let src_dir = common::workspace_root().join("corpus/boards").join(rel_dir);
    std::fs::create_dir_all(dest_dir).expect("create board dest dir");
    for entry in std::fs::read_dir(&src_dir).expect("read corpus dir") {
        let entry = entry.expect("dir entry");
        if entry.file_type().expect("file type").is_file() {
            std::fs::copy(entry.path(), dest_dir.join(entry.file_name()))
                .expect("copy corpus file");
        }
    }
    dest_dir.join(pcb_name)
}

fn pump_until(
    shell: &mut HeadlessShell,
    t_ms: &mut u64,
    mut pred: impl FnMut(&HeadlessShell) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
        *t_ms += 16;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(*t_ms));
    }
    panic!("pump_until timed out after 10s");
}

fn pump_frames(shell: &mut HeadlessShell, t_ms: &mut u64, frames: usize) {
    for _ in 0..frames {
        std::thread::sleep(Duration::from_millis(15));
        *t_ms += 16;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(*t_ms));
    }
}

// req: REQ_UI_194
#[test]
fn req_ui_194_two_views_own_zoom_and_layers_same_board() {
    let tmp = TempDir::new("two_views");
    let board_path = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("board"),
    );

    let mut shell = HeadlessShell::new(Some(board_path), [1280, 800]).expect("start shell");
    let mut t_ms = 0u64;
    shell.render_initial();
    assert_eq!(shell.shell.documents.len(), 1);
    let view1_id = shell.shell.documents.slots()[0].id;

    // Record initial zoom and F.Cu visibility in view 1.
    let initial_nm_per_px = shell.shell.state.editor.view.nm_per_px;
    let initial_fcu_vis = shell
        .shell
        .state
        .appearance_and_theme()
        .0
        .is_layer_visible(LayerId::F_CU);
    assert!(initial_fcu_vis, "F.Cu should initially be visible");

    // Create a second synchronised view of the same board via `view.new`.
    shell.shell.state.send_command("view.new", Params::new());
    pump_until(&mut shell, &mut t_ms, |s| s.shell.documents.len() == 2);
    let view2_id = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id != view1_id)
        .expect("second view slot")
        .id;

    // Tile both views so both render simultaneously.
    shell.shell.state.send_command(
        "window.tile",
        Params::new().text("orientation", "horizontal"),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.view_arranger.arrangement() == ViewArrangement::TileHorizontal
    });
    pump_frames(&mut shell, &mut t_ms, 2);

    // Both views share the exact same Snapshot / Board Arc (no second copy of the board).
    let active_snap = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("active snapshot")
        .clone();
    let inactive_idx = shell
        .shell
        .documents
        .slots()
        .iter()
        .position(|s| s.parked_state().is_some())
        .expect("parked view slot");
    let inactive_snap = shell.shell.documents.slots()[inactive_idx]
        .parked_state()
        .expect("parked state")
        .snapshot
        .as_ref()
        .expect("parked snapshot")
        .clone();
    assert!(
        Arc::ptr_eq(&active_snap.board, &inactive_snap.board),
        "both views must share the same Board allocation"
    );

    // Focus view 2 and change its zoom and F.Cu visibility.
    shell.shell.focus_document(view2_id);
    pump_frames(&mut shell, &mut t_ms, 1);

    shell.shell.state.send_command("view.zoom_in", Params::new());
    shell.shell.state.send_command(
        "layer.show",
        Params::new()
            .text("name", "F.Cu")
            .with("visible", Value::Bool(false)),
    );
    pump_frames(&mut shell, &mut t_ms, 2);

    // View 2 has its own zoom and F.Cu hidden.
    let view2_nm_per_px = shell.shell.state.editor.view.nm_per_px;
    assert!(
        (view2_nm_per_px - initial_nm_per_px).abs() > 1e-3,
        "view 2 zoom should have changed"
    );
    assert!(
        !shell
            .shell
            .state
            .appearance_and_theme()
            .0
            .is_layer_visible(LayerId::F_CU),
        "view 2 should have F.Cu hidden"
    );

    // View 1 kept its own zoom and F.Cu still visible.
    let v1_idx = shell
        .shell
        .documents
        .index_of_id(view1_id)
        .expect("view 1 index");
    let v1_state = shell.shell.documents.slots()[v1_idx]
        .parked_state()
        .expect("view 1 parked state");
    assert!(
        (v1_state.editor.view.nm_per_px - initial_nm_per_px).abs() < 1e-6,
        "view 1 zoom must remain independent of view 2"
    );
    assert!(
        v1_state.appearance_and_theme().0.is_layer_visible(LayerId::F_CU),
        "view 1 F.Cu visibility must remain independent of view 2"
    );

    // Make a selection in view 2 and verify it shows in view 1.
    let first_track_uuid = active_snap
        .board
        .tracks
        .iter()
        .next()
        .expect("corpus board has tracks")
        .uuid
        .clone();
    if let Some(sel) = shell
        .shell
        .state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.selection()))
    {
        sel.replace([first_track_uuid.clone()]);
    } else {
        shell
            .shell
            .state
            .editor
            .selection
            .replace([first_track_uuid.clone()]);
    }
    pump_frames(&mut shell, &mut t_ms, 2);

    assert_eq!(
        shell.shell.state.editor.selection.items(),
        std::slice::from_ref(&first_track_uuid),
        "view 2 selection should contain the selected track"
    );
    let v1_state = shell.shell.documents.slots()[v1_idx]
        .parked_state()
        .expect("view 1 parked state");
    assert_eq!(
        v1_state.editor.selection.items(),
        &[first_track_uuid],
        "selection made in view 2 must appear in view 1"
    );

    // Make a board edit in view 2 (`place.move` on U1) and verify it appears in view 1.
    let rev_before = active_snap.rev;
    let u1_before = active_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .expect("U1 footprint")
        .pos;
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell
            .state
            .snapshot
            .as_ref()
            .is_some_and(|sn| sn.rev > rev_before)
    });
    pump_frames(&mut shell, &mut t_ms, 1);

    let snap2 = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("view 2 snapshot after edit");
    let snap1 = shell.shell.documents.slots()[v1_idx]
        .parked_state()
        .expect("view 1 parked state")
        .snapshot
        .as_ref()
        .expect("view 1 snapshot after edit");
    let u1_after_2 = snap2
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .expect("U1 in view 2")
        .pos;
    let u1_after_1 = snap1
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .expect("U1 in view 1")
        .pos;
    assert_ne!(u1_after_2, u1_before, "U1 should have moved in view 2");
    assert_eq!(u1_after_1, u1_after_2, "view 1 must see the moved U1");
    assert_eq!(snap1.rev, snap2.rev, "view 1 must see the new revision");
    assert!(
        Arc::ptr_eq(&snap1.board, &snap2.board),
        "after edit, both views must still share the same Board Arc"
    );

    // Closing view 2 leaves view 1 open without closing the board.
    shell.shell.close_document_by_id(view2_id, false);
    pump_frames(&mut shell, &mut t_ms, 1);
    assert_eq!(shell.shell.documents.len(), 1);
    assert_eq!(shell.shell.documents.slots()[0].id, view1_id);
    assert!(shell.shell.state.snapshot.is_some());
}

#[test]
fn view_new_named_parked_board_keeps_independent_handles() {
    let tmp = TempDir::new("named_parked");
    let board_a_path = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("board_a"),
    );
    let board_b_path = copy_corpus_dir("ecc83", "ecc83-pp.kicad_pcb", &tmp.0.join("board_b"));

    let mut shell = HeadlessShell::new(Some(board_a_path), [1280, 800]).expect("start shell");
    let mut t_ms = 0u64;
    shell.render_initial();
    assert_eq!(shell.shell.documents.len(), 1);
    let a1_id = shell.shell.documents.slots()[0].id;
    let a_group_id = shell.shell.documents.slots()[0].board_group_id;
    let a1_initial_zoom = shell.shell.state.editor.view.nm_per_px;
    let a1_initial_fcu = shell
        .shell
        .state
        .appearance_and_theme()
        .0
        .is_layer_visible(LayerId::F_CU);
    assert!(a1_initial_fcu, "F.Cu should initially be visible on A");

    // Open board B, parking board A.
    shell.shell.open_board(board_b_path);
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.documents.len() == 2 && s.shell.state.snapshot.is_some()
    });
    pump_frames(&mut shell, &mut t_ms, 1);
    let active_idx = shell.shell.documents.active_index().expect("active B");
    assert_ne!(
        shell.shell.documents.slots()[active_idx].board_group_id,
        a_group_id
    );

    // Spawn a second view of the parked board A by name while B is active.
    shell.shell.state.send_command(
        "view.new",
        Params::new().text("board", "pic_programmer.kicad_pcb"),
    );
    pump_until(&mut shell, &mut t_ms, |s| s.shell.documents.len() == 3);
    pump_frames(&mut shell, &mut t_ms, 1);

    let active_idx = shell.shell.documents.active_index().expect("active A2");
    assert_eq!(
        shell.shell.documents.slots()[active_idx].board_group_id,
        a_group_id,
        "new view must belong to board A's group"
    );

    // Both views of A share the same Board Arc.
    let a1_idx = shell
        .shell
        .documents
        .index_of_id(a1_id)
        .expect("board A first view index");
    let a1_snap = shell.shell.documents.slots()[a1_idx]
        .parked_state()
        .expect("board A first view parked")
        .snapshot
        .as_ref()
        .expect("board A first view snapshot")
        .clone();
    let a2_snap = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("board A second view snapshot")
        .clone();
    assert!(
        Arc::ptr_eq(&a1_snap.board, &a2_snap.board),
        "both views of A must share the same Board allocation"
    );

    // Changing zoom and F.Cu visibility in the new view of A must not affect the parked view of A.
    shell.shell.state.send_command("view.zoom_in", Params::new());
    shell.shell.state.send_command(
        "layer.show",
        Params::new()
            .text("name", "F.Cu")
            .with("visible", Value::Bool(false)),
    );
    pump_frames(&mut shell, &mut t_ms, 2);

    assert!(
        (shell.shell.state.editor.view.nm_per_px - a1_initial_zoom).abs() > 1e-3,
        "new view of A should have zoomed in"
    );
    assert!(
        !shell
            .shell
            .state
            .appearance_and_theme()
            .0
            .is_layer_visible(LayerId::F_CU),
        "new view of A should have F.Cu hidden"
    );

    let a1_state = shell.shell.documents.slots()[a1_idx]
        .parked_state()
        .expect("board A first view parked state");
    assert!(
        (a1_state.editor.view.nm_per_px - a1_initial_zoom).abs() < 1e-6,
        "parked view of A must keep its independent zoom"
    );
    assert!(
        a1_state.appearance_and_theme().0.is_layer_visible(LayerId::F_CU),
        "parked view of A must keep its independent F.Cu visibility"
    );
}

#[test]
fn closing_last_view_of_board_reattaches_remaining_parked_board_handles() {
    let tmp = TempDir::new("close_last_view");
    let board_a_path = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("board_a"),
    );
    let board_b_path = copy_corpus_dir("ecc83", "ecc83-pp.kicad_pcb", &tmp.0.join("board_b"));

    let mut shell = HeadlessShell::new(Some(board_a_path), [1280, 800]).expect("start shell");
    let mut t_ms = 0u64;
    shell.render_initial();
    let a_id = shell.shell.documents.slots()[0].id;

    // Open board B.
    shell.shell.open_board(board_b_path);
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.documents.len() == 2 && s.shell.state.snapshot.is_some()
    });
    pump_frames(&mut shell, &mut t_ms, 1);
    let b_id = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id != a_id)
        .expect("board B slot")
        .id;
    let b_initial_zoom = shell.shell.state.editor.view.nm_per_px;
    assert!(
        shell
            .shell
            .state
            .appearance_and_theme()
            .0
            .is_layer_visible(LayerId::F_CU),
        "F.Cu should initially be visible on B"
    );

    // Focus A so B is parked with detached private handles.
    shell.shell.focus_document(a_id);
    pump_frames(&mut shell, &mut t_ms, 1);

    // Close A (its only/last view); B becomes active again.
    shell.shell.close_document_by_id(a_id, true);
    pump_frames(&mut shell, &mut t_ms, 1);
    assert_eq!(shell.shell.documents.len(), 1);
    assert_eq!(shell.shell.documents.slots()[0].id, b_id);

    // Commands that mutate Registry view/appearance handles must still reach B's active state.
    shell.shell.state.send_command("view.zoom_in", Params::new());
    shell.shell.state.send_command(
        "layer.show",
        Params::new()
            .text("name", "F.Cu")
            .with("visible", Value::Bool(false)),
    );
    pump_frames(&mut shell, &mut t_ms, 2);

    assert!(
        (shell.shell.state.editor.view.nm_per_px - b_initial_zoom).abs() > 1e-3,
        "board B zoom must update after becoming active on last-view close of A"
    );
    assert!(
        !shell
            .shell
            .state
            .appearance_and_theme()
            .0
            .is_layer_visible(LayerId::F_CU),
        "board B F.Cu visibility must update after becoming active on last-view close of A"
    );
}
