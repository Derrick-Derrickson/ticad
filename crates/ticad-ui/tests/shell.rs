use std::time::Duration;
use ticad_ui::app::{HeadlessShell, RegionRects};

fn assert_regions_ordered(r: &RegionRects) {
    let menubar = r.menubar.expect("menubar region present");
    let toolbar = r.toolbar.expect("toolbar region present");
    let tool_options = r.tool_options.expect("tool_options region present");
    let toolbox = r.toolbox.expect("toolbox region present");
    let dock_area = r.dock_area.expect("dock_area region present");
    let canvas = r.canvas.expect("canvas region present");
    let command_line = r.command_line.expect("command_line region present");
    let status_bar = r.status_bar.expect("status_bar region present");

    for (name, rect) in [
        ("menubar", menubar),
        ("toolbar", toolbar),
        ("tool_options", tool_options),
        ("toolbox", toolbox),
        ("dock_area", dock_area),
        ("canvas", canvas),
        ("command_line", command_line),
        ("status_bar", status_bar),
    ] {
        assert!(rect.width() > 0.0 && rect.height() > 0.0, "{name} has non-positive size: {rect:?}");
    }

    // UIG-007: top-to-bottom and leading-to-trailing order.
    assert!(menubar.bottom() <= toolbar.top() + 0.5, "menubar {menubar:?} above toolbar {toolbar:?}");
    assert!(toolbar.bottom() <= tool_options.top() + 0.5, "toolbar {toolbar:?} above tool_options {tool_options:?}");
    assert!(tool_options.bottom() <= toolbox.top() + 0.5, "tool_options {tool_options:?} above toolbox {toolbox:?}");
    assert!(tool_options.bottom() <= dock_area.top() + 0.5, "tool_options {tool_options:?} above dock_area {dock_area:?}");
    assert!(toolbox.right() <= dock_area.left() + 0.5, "toolbox {toolbox:?} left of dock_area {dock_area:?}");
    assert!(dock_area.bottom() <= command_line.top() + 0.5, "dock_area {dock_area:?} above command_line {command_line:?}");
    assert!(command_line.bottom() <= status_bar.top() + 0.5, "command_line {command_line:?} above status_bar {status_bar:?}");
}

fn sample_rgba(rgba: &[u8], width: u32, height: u32, pos: egui::Pos2) -> [u8; 4] {
    let x = (pos.x.round() as u32).min(width.saturating_sub(1));
    let y = (pos.y.round() as u32).min(height.saturating_sub(1));
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

// Infrastructure test, no requirement (T2.001: window regions present in a screenshot on lavapipe).
#[test]
fn shell_starts_headless_on_lavapipe() {
    let size = [1280u32, 800u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts on lavapipe");
    shell.render_initial();

    let regions = shell.regions().clone();
    assert_regions_ordered(&regions);

    // UIG-013: canvas occupies at least 60% of the window area in the default layout.
    let canvas = regions.canvas.unwrap();
    let canvas_area = canvas.width() * canvas.height();
    let window_area = size[0] as f32 * size[1] as f32;
    assert!(
        canvas_area >= 0.60 * window_area,
        "canvas area {canvas_area} is less than 60% of window area {window_area}"
    );

    let rgba = shell.screenshot_rgba();
    assert_eq!(rgba.len(), (size[0] * size[1] * 4) as usize);

    // Verify the screenshot is actually rendered and chrome regions differ visually from the canvas.
    let menubar_px = sample_rgba(&rgba, size[0], size[1], regions.menubar.unwrap().center());
    let toolbox_px = sample_rgba(&rgba, size[0], size[1], regions.toolbox.unwrap().center());
    let status_px = sample_rgba(&rgba, size[0], size[1], regions.status_bar.unwrap().center());
    let canvas_px = sample_rgba(&rgba, size[0], size[1], regions.canvas.unwrap().center());

    assert_ne!(menubar_px[3], 0, "menubar pixel must be opaque");
    assert_ne!(canvas_px[3], 0, "canvas pixel must be opaque");
    assert!(
        menubar_px != canvas_px || toolbox_px != canvas_px || status_px != canvas_px,
        "chrome regions should be visually distinct from canvas in screenshot: menubar={menubar_px:?} toolbox={toolbox_px:?} status={status_px:?} canvas={canvas_px:?}"
    );
}

// Infrastructure test, no requirement (T2.001 / UIG-109: no frames presented while idle).
#[test]
fn redraw_only_on_input() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    shell.render_initial();

    let after_init = shell.frames_presented();
    assert!(after_init >= 1, "initial frame must be presented");

    // Idle ticks with no input and no board/state change must present zero frames.
    for i in 0..20 {
        let presented = shell.step_idle(Duration::from_millis(16 * (i + 1)));
        assert!(!presented, "idle tick {i} should not present a frame");
    }
    assert_eq!(
        shell.frames_presented(),
        after_init,
        "no frames may be presented while idle"
    );

    // An input event must trigger a redraw and present a frame.
    let presented = shell.step_input(
        egui::Event::PointerMoved(egui::pos2(400.0, 300.0)),
        Duration::from_millis(400),
    );
    assert!(presented, "pointer input must trigger a frame");
    let after_input = shell.frames_presented();
    assert!(after_input > after_init, "input must increment frames_presented");

    // Drain any finite egui hover/animation settle frames, then verify idle presents zero frames.
    let mut t = 400u64;
    let mut settle_frames = 0;
    for _ in 0..15 {
        t += 16;
        if shell.step_idle(Duration::from_millis(t)) {
            settle_frames += 1;
        } else {
            break;
        }
    }
    assert!(settle_frames < 15, "input should settle instead of redrawing continuously");

    let settled = shell.frames_presented();
    for i in 0..20 {
        t += 16;
        let presented = shell.step_idle(Duration::from_millis(t));
        assert!(!presented, "post-settle idle tick {i} should not present a frame");
    }
    assert_eq!(shell.frames_presented(), settled);
}

#[test]
fn background_command_wakes_and_presents_frame() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    shell.render_initial();
    let before = shell.frames_presented();

    // No wake signal while idle -> step_if_woken must not poll or present.
    assert!(!shell.step_if_woken(Duration::from_millis(100)));
    assert_eq!(shell.frames_presented(), before);

    // Send a board-changing command from another thread with no UI input.
    let dir = std::env::temp_dir().join(format!("ticad-ui-wake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    let pcb_arg = pcb.display().to_string();
    let handle = shell.shell.state.handle.clone();
    let t = std::thread::spawn(move || {
        let r = ticad_dsl::exec_line(&mut &handle, &format!("board.new path=\"{pcb_arg}\""))
            .expect("exec board.new");
        assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    });
    t.join().expect("worker thread");

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !shell.is_woken() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(shell.is_woken(), "commit thread must wake the UI loop");
    assert!(
        shell.step_if_woken(Duration::from_millis(200)),
        "woken shell must present a frame with no input"
    );
    assert!(shell.frames_presented() > before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_executes_tl_lines() {
    let dir = std::env::temp_dir().join(format!("ticad-ui-snap-tl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcb = dir.join("board.kicad_pcb");
    let out = dir.join("snap.png");
    let tl = vec![
        format!("board.new path=\"{}\"", pcb.display()),
        "outline 0,0 20,15".to_string(),
    ];
    ticad_ui::snapshot(None, &out, [640, 480], &tl).expect("snapshot with tl");
    let bytes = std::fs::read(&out).expect("read snapshot png");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "output must be a valid PNG");
}

struct DummyPanel(&'static str);
impl ticad_ui::app::Panel for DummyPanel {
    fn id(&self) -> &str {
        self.0
    }
    fn title(&self) -> String {
        self.0.to_owned()
    }
    fn ui(&mut self, _ui: &mut egui::Ui, _state: &mut ticad_ui::app::ShellState) {}
}

#[test]
fn dock_panel_layout_is_order_independent() {
    let make = |first_bottom: bool| {
        let engine = ticad_dsl::front_end_engine();
        let handle = ticad_engine::handle::EngineHandle::spawn(engine);
        let mut shell = ticad_ui::app::Shell::new(handle, ticad_ui::Live::default());
        if first_bottom {
            shell.add_panel(Box::new(DummyPanel("bottom_p")), ticad_ui::app::DockSide::Bottom);
            shell.add_panel(Box::new(DummyPanel("trailing_p")), ticad_ui::app::DockSide::Trailing);
        } else {
            shell.add_panel(Box::new(DummyPanel("trailing_p")), ticad_ui::app::DockSide::Trailing);
            shell.add_panel(Box::new(DummyPanel("bottom_p")), ticad_ui::app::DockSide::Bottom);
        }
        let root_id = shell.tree.root.expect("root");
        let egui_tiles::Tile::Container(egui_tiles::Container::Linear(row_lin)) =
            shell.tree.tiles.get(root_id).expect("row tile")
        else {
            panic!("root of central tree must be horizontal Linear (central row)");
        };
        assert_eq!(row_lin.dir, egui_tiles::LinearDir::Horizontal);
        assert_eq!(row_lin.children.len(), 2);
        assert!(shell.bottom_tree.is_some(), "bottom dock tree must be present");
    };
    make(true);
    make(false);
}

#[test]
fn bottom_dock_sits_below_toolbox_and_central_row() {
    let size = [1280u32, 800u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    shell.shell.add_panel(Box::new(DummyPanel("bottom_p")), ticad_ui::app::DockSide::Bottom);
    shell.shell.add_panel(Box::new(DummyPanel("trailing_p")), ticad_ui::app::DockSide::Trailing);
    shell.render_initial();

    let r = shell.regions();
    assert_regions_ordered(r);

    let toolbox = r.toolbox.expect("toolbox");
    let dock_area = r.dock_area.expect("dock_area");
    let bottom_dock = r.bottom_dock.expect("bottom_dock region present");
    let command_line = r.command_line.expect("command_line");

    assert!(
        toolbox.bottom() <= bottom_dock.top() + 0.5,
        "toolbox {toolbox:?} must sit above bottom_dock {bottom_dock:?}"
    );
    assert!(
        dock_area.bottom() <= bottom_dock.top() + 0.5,
        "dock_area {dock_area:?} must sit above bottom_dock {bottom_dock:?}"
    );
    assert!(
        bottom_dock.bottom() <= command_line.top() + 0.5,
        "bottom_dock {bottom_dock:?} must sit above command_line {command_line:?}"
    );
    assert!(
        bottom_dock.left() <= toolbox.left() + 0.5,
        "bottom_dock {bottom_dock:?} must span under toolbox {toolbox:?}"
    );
}

// req: REQ_UI_183
#[test]
fn req_ui_183_autosaved_versions_added_to_history_only_when_enabled_via_preference() {
    let dir = std::env::temp_dir().join(format!("ticad-ui-autosave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let board = dir.join("demo.kicad_pcb");
    std::fs::write(
        &board,
        "(kicad_pcb (version 20240108) (generator \"ticad\")\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n)\n",
    )
    .unwrap();

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&board).unwrap();
    let reg = engine
        .dispatcher()
        .unwrap()
        .as_any()
        .downcast_ref::<ticad_edit::Registry>()
        .unwrap()
        .prefs();
    let handle = ticad_engine::handle::EngineHandle::spawn(engine);
    let mut state = ticad_ui::app::ShellState::new(handle, ticad_ui::Live::default());

    // Status bar state tracks the active journal size.
    assert!(
        state.status.journal_bytes.is_some(),
        "expected journal size in status bar state"
    );

    // Make an unsaved edit.
    let r = state.handle.invoke_wait(
        "board.outline",
        ticad_engine::command::Params::new().text("rect", "0,0,20,20"),
    );
    assert!(!r.is_error, "{}", r.text);

    // Disable via preference: no autosave entry is recorded even as time advances.
    reg.set(
        ticad_edit::commands::board::PREF_AUTOSAVE_HISTORY,
        ticad_edit::prefs::PrefValue::Bool(false),
    )
    .unwrap();
    reg.set(
        ticad_edit::commands::board::PREF_AUTOSAVE_SECS,
        ticad_edit::prefs::PrefValue::Int(60),
    )
    .unwrap();
    let sync_and_drain = |state: &mut ticad_ui::app::ShellState, now_ms: u64| -> bool {
        let _ = state.sync_autosave_history_at(now_ms);
        // Barrier on the commit thread so the queued Msg::AutosaveHistory has completed.
        state.handle.query(|_| ());
        state.sync_autosave_history_at(now_ms)
    };
    assert!(!sync_and_drain(&mut state, 100_000));
    assert!(!sync_and_drain(&mut state, 200_000));
    let hist_dir = ticad_project::History::dir_for_board(&board);
    assert!(!hist_dir.exists(), "disabled autosave must not create history dir");

    // Enable via preference: first unsaved tick arms the interval, then records after 60 s.
    reg.set(
        ticad_edit::commands::board::PREF_AUTOSAVE_HISTORY,
        ticad_edit::prefs::PrefValue::Bool(true),
    )
    .unwrap();
    assert!(!sync_and_drain(&mut state, 300_000));
    assert!(!sync_and_drain(&mut state, 330_000));
    assert!(sync_and_drain(&mut state, 360_000));
    assert!(!sync_and_drain(&mut state, 390_000));
    assert!(sync_and_drain(&mut state, 420_000));
    let hist = ticad_project::History::open(&board).unwrap();
    let entries = hist.list().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.kind == ticad_project::HistoryKind::Autosave));

    // Clean close after save removes the journal.
    let save_r = state
        .handle
        .invoke_wait("board.save", ticad_engine::command::Params::default());
    assert!(!save_r.is_error, "{}", save_r.text);
    state.handle.close_clean().unwrap();
    assert!(!ticad_project::Journal::path_for_board(&board).exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_poll_and_journal_size_never_block_on_busy_commit_thread() {
    let dir = std::env::temp_dir().join(format!(
        "ticad_shell_nonblocking_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let board = dir.join("demo.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&board).unwrap();
    let handle = ticad_engine::handle::EngineHandle::spawn(engine);
    let mut state = ticad_ui::app::ShellState::new(handle.clone(), ticad_ui::Live::default());

    // Block the commit thread inside a query on a background thread.
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let blocker_handle = handle.clone();
    let blocker = std::thread::spawn(move || {
        blocker_handle.query(move |_| {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
        });
    });
    started_rx.recv().unwrap();

    // While the commit thread is blocked, journal_size(), sync_autosave_history_at(), and
    // poll_changes() must all return without blocking.
    assert!(state.handle.journal_size().is_some());
    assert!(!state.sync_autosave_history_at(100_000));
    let _ = state.poll_changes();

    let _ = release_tx.send(());
    blocker.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shell_wires_tool_state_sender_for_editor_tools() {
    let dir = std::env::temp_dir().join(format!(
        "ticad_shell_tool_state_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let board = dir.join("demo.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb)\n").unwrap();
    let saved_bytes = std::fs::read(&board).unwrap();

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&board).unwrap();
    let handle = ticad_engine::handle::EngineHandle::spawn(engine);
    let mut state = ticad_ui::app::ShellState::new(handle.clone(), ticad_ui::Live::default());
    let snap = state.snapshot.clone().expect("snapshot");

    let draw = ticad_edit::tools::draw::DrawTool::new(
        ticad_edit::appearance::AppearanceHandle::default(),
    )
    .with_shape(ticad_edit::tools::draw::DrawShape::Polygon);
    state.editor.push_tool(Box::new(draw), &snap);
    state.editor.on_input(
        &ticad_edit::Input::Point(ticad_model::units::Point::mm(2.0, 3.0)),
        &snap,
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let mut found = false;
    while std::time::Instant::now() < deadline {
        handle.flush_journal();
        if let Ok(Some((_, records))) =
            ticad_project::Journal::read_records(&board, ticad_project::board_hash(&saved_bytes))
            && records.iter().any(|r| {
                matches!(r, ticad_project::RecordPayload::ToolState { tool, .. } if tool == "draw")
            })
        {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(found, "expected DrawTool state to reach journal via ShellState wiring");

    // Recreate the journal writer via reopen and verify sync_tool_state_sender re-attaches it.
    let board2 = dir.join("demo2.kicad_pcb");
    std::fs::write(&board2, "(kicad_pcb)\n").unwrap();
    let saved_bytes2 = std::fs::read(&board2).unwrap();
    let rx = handle.open_with_recovery_async(board2.clone(), true);
    let _ = rx.recv().unwrap().unwrap();
    let _ = state.poll_changes();
    let snap2 = handle.latest().expect("latest");
    state.editor.on_input(
        &ticad_edit::Input::Point(ticad_model::units::Point::mm(5.0, 6.0)),
        &snap2,
    );

    let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let mut found2 = false;
    while std::time::Instant::now() < deadline2 {
        handle.flush_journal();
        if let Ok(Some((_, records))) =
            ticad_project::Journal::read_records(&board2, ticad_project::board_hash(&saved_bytes2))
            && records.iter().any(|r| {
                matches!(r, ticad_project::RecordPayload::ToolState { tool, .. } if tool == "draw")
            })
        {
            found2 = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(found2, "expected DrawTool state to reach new journal after board reopen");

    let _ = std::fs::remove_dir_all(&dir);
}
