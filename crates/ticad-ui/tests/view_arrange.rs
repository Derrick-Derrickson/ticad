mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use ticad_edit::keymap::{Context, KeySequence};
use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;
use ticad_ui::view_arrange::ViewArrangement;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_ui_view_arr_{}_{tag}", std::process::id()));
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

// req: REQ_UI_193
#[test]
fn req_ui_193_views_as_tabs_tiles_and_windows() {
    let tmp = TempDir::new("arrange");
    let board_a = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_a"),
    );
    let board_b_orig = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_b"),
    );
    let board_b = tmp.0.join("dir_b").join("second_board.kicad_pcb");
    std::fs::rename(&board_b_orig, &board_b).expect("rename second board");

    let mut shell = HeadlessShell::new(Some(board_a.clone()), [1280, 800]).expect("start shell");
    let mut t_ms = 0u64;
    shell.render_initial();
    assert_eq!(shell.shell.documents.len(), 1);
    assert_eq!(
        shell.shell.view_arranger.arrangement(),
        ViewArrangement::Tabs
    );

    // Open a second board so two board views exist.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board_b.to_string_lossy()),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.documents.len() == 2
            && s.shell.state.board_path.as_deref() == Some(board_b.as_path())
            && s.shell.state.snapshot.is_some()
    });
    let id_a = shell.shell.documents.slots()[0].id;
    let id_b = shell.shell.documents.slots()[1].id;

    // 1. Tabs arrangement (default): tab bar is visible and only the active board has a tile rect.
    assert_eq!(
        shell.shell.view_arranger.arrangement(),
        ViewArrangement::Tabs
    );
    assert!(shell.shell.documents.tab_bar_visible());

    // 2. Tiled side by side via `window.tile`.
    shell.shell.state.send_command(
        "window.tile",
        Params::new().text("orientation", "horizontal"),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.view_arranger.arrangement() == ViewArrangement::TileHorizontal
    });
    pump_frames(&mut shell, &mut t_ms, 1);
    let rect_a = shell
        .shell
        .view_arranger
        .tile_rect(id_a)
        .expect("board A must have a tile rect in horizontal tile mode");
    let rect_b = shell
        .shell
        .view_arranger
        .tile_rect(id_b)
        .expect("board B must have a tile rect in horizontal tile mode");
    assert!(rect_a.width() > 50.0 && rect_a.height() > 50.0);
    assert!(rect_b.width() > 50.0 && rect_b.height() > 50.0);
    assert!(
        rect_a.max.x <= rect_b.min.x + 2.0,
        "horizontal tile must place board A left of board B: A={rect_a:?}, B={rect_b:?}"
    );

    // Clicking in board A's tile switches active focus to board A so the menubar acts on it.
    let click_a = rect_a.center();
    t_ms += 16;
    let _ = shell.step_inputs(
        vec![
            egui::Event::PointerMoved(click_a),
            egui::Event::PointerButton {
                pos: click_a,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: click_a,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Duration::from_millis(t_ms),
    );
    pump_frames(&mut shell, &mut t_ms, 2);
    assert_eq!(
        shell.shell.documents.active_id(),
        Some(id_a),
        "clicking tile A must focus board A"
    );

    // 3. Tiled stacked (vertical) via `window.tile`.
    shell
        .shell
        .state
        .send_command("window.tile", Params::new().text("orientation", "vertical"));
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.view_arranger.arrangement() == ViewArrangement::TileVertical
    });
    pump_frames(&mut shell, &mut t_ms, 1);
    let rect_a_v = shell
        .shell
        .view_arranger
        .tile_rect(id_a)
        .expect("board A tile rect in vertical mode");
    let rect_b_v = shell
        .shell
        .view_arranger
        .tile_rect(id_b)
        .expect("board B tile rect in vertical mode");
    assert!(
        rect_a_v.max.y <= rect_b_v.min.y + 2.0,
        "vertical tile must stack board A above board B: A={rect_a_v:?}, B={rect_b_v:?}"
    );

    // 4. Return to tabs via `window.tabs`.
    shell.shell.state.send_command("window.tabs", Params::new());
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.view_arranger.arrangement() == ViewArrangement::Tabs
    });
    pump_frames(&mut shell, &mut t_ms, 1);
    assert!(shell.shell.documents.tab_bar_visible());

    // Open a 3rd board so Tabs mode has 2 attached boards even after detaching board B.
    let board_c_orig = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_c"),
    );
    let board_c = tmp.0.join("dir_c").join("third_board.kicad_pcb");
    std::fs::rename(&board_c_orig, &board_c).expect("rename third board");
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board_c.to_string_lossy()),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.documents.len() == 3
            && s.shell.state.board_path.as_deref() == Some(board_c.as_path())
            && s.shell.state.snapshot.is_some()
    });
    let id_c = shell.shell.documents.slots()[2].id;
    pump_frames(&mut shell, &mut t_ms, 1);

    // 5. Detach board B to a separate top-level window (egui viewport) on another monitor.
    shell.shell.state.send_command(
        "window.detach",
        Params::new().text("board", "second_board.kicad_pcb"),
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.view_arranger.is_detached(id_b)
    });
    // Position the detached window on a second monitor.
    shell
        .shell
        .view_arranger
        .set_detached_position(id_b, egui::pos2(2100.0, 120.0));
    pump_frames(&mut shell, &mut t_ms, 1);

    let dv = shell
        .shell
        .view_arranger
        .detached_view(id_b)
        .expect("detached view entry for board B");
    assert_ne!(dv.viewport_id, egui::ViewportId::ROOT);
    let vp_id = dv.viewport_id;
    let vo = shell
        .viewport_output(vp_id)
        .expect("detached board view must request a non-root egui viewport");
    assert_eq!(vo.builder.position, Some(egui::pos2(2100.0, 120.0)));

    // Focus board C in the main window and click its canvas through step_inputs so it holds
    // root-viewport egui focus, then click inside board B's detached viewport and verify
    // active_id switches to B and stays on B across subsequent frames.
    shell.shell.focus_document(id_c);
    pump_frames(&mut shell, &mut t_ms, 1);
    assert_eq!(shell.shell.documents.active_id(), Some(id_c));

    let c_rect = shell
        .shell
        .regions
        .canvas
        .expect("board C must have a main-window canvas rect");
    let c_click = c_rect.center();
    t_ms += 16;
    let _ = shell.step_inputs(
        vec![
            egui::Event::PointerMoved(c_click),
            egui::Event::PointerButton {
                pos: c_click,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: c_click,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        Duration::from_millis(t_ms),
    );
    pump_frames(&mut shell, &mut t_ms, 1);
    assert_eq!(shell.shell.documents.active_id(), Some(id_c));

    let vp_click = egui::pos2(200.0, 200.0);
    shell.queue_child_viewport_inputs(
        vp_id,
        vec![
            egui::Event::PointerMoved(vp_click),
            egui::Event::PointerButton {
                pos: vp_click,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: vp_click,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    pump_until(&mut shell, &mut t_ms, |s| {
        s.shell.documents.active_id() == Some(id_b)
    });
    pump_frames(&mut shell, &mut t_ms, 5);
    assert_eq!(
        shell.shell.documents.active_id(),
        Some(id_b),
        "active_id must stay on detached board B across subsequent frames even after clicking C's main canvas"
    );
    assert_eq!(
        shell.shell.view_arranger.tile_rect(id_b),
        None,
        "detached active board must get no main-window canvas rect in Tabs mode with >=2 attached boards"
    );
    assert!(
        shell.shell.view_arranger.tile_rect(id_c).is_some(),
        "main window should display the most recent attached board (C) instead of detached B"
    );

    // Send key events through the detached viewport's own input path: bind J, U on board B's
    // keymap, send 'G' to enter a pending sequence, then send Escape to cancel it.
    {
        let km_handle = shell
            .shell
            .state
            .keymap_handle()
            .expect("board B keymap handle");
        let mut km = km_handle.lock();
        km.bind(
            Context::Canvas,
            KeySequence::parse("J, U").unwrap(),
            "view.toggle_units",
        )
        .expect("bind J, U");
    }
    shell.queue_child_viewport_inputs(
        vp_id,
        vec![egui::Event::Key {
            key: egui::Key::J,
            physical_key: Some(egui::Key::J),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    pump_frames(&mut shell, &mut t_ms, 1);
    assert!(
        shell.shell.state.status.pending_keys.is_some(),
        "detached viewport key input must enter pending key sequence on board B"
    );
    shell.queue_child_viewport_inputs(
        vp_id,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    pump_frames(&mut shell, &mut t_ms, 1);
    assert!(
        shell.shell.state.status.pending_keys.is_none(),
        "Escape in detached viewport must cancel pending key sequence"
    );

    // Detached view keeps working: send a board edit to board B while detached and verify it runs
    // on board B's engine without affecting boards A or C.
    let before_rev_b = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("board B active snapshot")
        .rev;
    let rev_a_before = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id == id_a)
        .and_then(|s| s.snapshot_rev())
        .expect("board A parked with snapshot");
    let rev_c_before = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id == id_c)
        .and_then(|s| s.snapshot_rev())
        .expect("board C parked with snapshot");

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
            .is_some_and(|sn| sn.rev > before_rev_b)
    });
    assert_eq!(shell.shell.documents.active_id(), Some(id_b));

    // Boards A and C must remain unchanged.
    let rev_a_after = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id == id_a)
        .and_then(|s| s.snapshot_rev())
        .expect("board A parked with snapshot");
    let rev_c_after = shell
        .shell
        .documents
        .slots()
        .iter()
        .find(|s| s.id == id_c)
        .and_then(|s| s.snapshot_rev())
        .expect("board C parked with snapshot");
    assert_eq!(rev_a_after, rev_a_before);
    assert_eq!(rev_c_after, rev_c_before);

    // Closing the detached window via the viewport's close_requested event returns the view to the
    // main window (does not close the board).
    shell.request_child_viewport_close(vp_id);
    pump_until(&mut shell, &mut t_ms, |s| {
        !s.shell.view_arranger.is_detached(id_b)
    });
    assert_eq!(shell.shell.documents.len(), 3);
    assert!(shell.shell.documents.tab_bar_visible());
}
