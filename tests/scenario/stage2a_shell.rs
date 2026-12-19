//! Stage 2a end-to-end UI scenario (T2.591): drives the real `ticad` shell headlessly on
//! lavapipe through UI input events only (no `Registry::invoke` or direct `push_tool` shortcuts).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ticad_edit::registry::Registry;
use ticad_model::units::Point;
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::{AccessibleNode, DeviceKind, UiTestKit};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad-stage2a-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards not found")
        .to_path_buf()
}

fn copy_corpus_board(corpus_rel: &str, dest_dir: &Path) -> PathBuf {
    let src = workspace_root().join(corpus_rel);
    let file_name = src.file_name().expect("corpus board file name");
    let dst = dest_dir.join(file_name);
    std::fs::copy(&src, &dst).expect("copy corpus board to temp dir");
    if let Some(stem) = src.file_stem() {
        let pro_src = src.with_file_name(format!("{}.kicad_pro", stem.to_string_lossy()));
        if pro_src.exists() {
            let _ = std::fs::copy(&pro_src, dst.with_extension("kicad_pro"));
        }
    }
    dst
}

fn key_press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn key_release(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: false,
        repeat: false,
        modifiers,
    }
}

fn tap_key(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    kit.feed_events(vec![key_press(key, modifiers), key_release(key, modifiers)]);
    kit.settle();
}

fn click_node(kit: &mut UiTestKit, node: &AccessibleNode) {
    let bounds = node.bounds.expect("accessible node has bounds");
    kit.click_pos(bounds.center());
}

fn right_click_pos(kit: &mut UiTestKit, pos: egui::Pos2) {
    kit.feed_event(egui::Event::PointerMoved(pos));
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

fn right_click_node(kit: &mut UiTestKit, node: &AccessibleNode) {
    let bounds = node.bounds.expect("accessible node has bounds");
    right_click_pos(kit, bounds.center());
}

fn drag_primary(kit: &mut UiTestKit, points: &[egui::Pos2]) {
    assert!(points.len() >= 2, "drag requires at least 2 points");
    kit.feed_event(egui::Event::PointerMoved(points[0]));
    kit.feed_event(egui::Event::PointerButton {
        pos: points[0],
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    for &p in &points[1..] {
        kit.feed_event(egui::Event::PointerMoved(p));
    }
    let last = *points.last().unwrap();
    kit.feed_event(egui::Event::PointerButton {
        pos: last,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

fn wait_until(kit: &mut UiTestKit, desc: &str, mut pred: impl FnMut(&UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if pred(kit) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
        kit.step_frame();
    }
    panic!("timed out waiting for: {desc}");
}

fn set_tool_option(kit: &mut UiTestKit, name: &str, value: &str) {
    let rect = kit
        .shell()
        .state
        .tool_options
        .field_rect(name)
        .unwrap_or_else(|| panic!("tool option '{name}' not rendered"));
    let is_combo = kit.widget_tree().into_iter().any(|n| {
        n.role == egui::accesskit::Role::ComboBox
            && n.bounds.is_some_and(|b| b.contains(rect.center()))
    });
    kit.click_pos(rect.center());
    kit.step_frames(1);
    if is_combo {
        let label = ticad_ui::tool_options::choice_label(value);
        let item = kit
            .find_all_by_name(&label)
            .into_iter()
            .rfind(|n| {
                n.role != egui::accesskit::Role::ComboBox
                    && n.role != egui::accesskit::Role::Label
            })
            .unwrap_or_else(|| panic!("combo choice '{label}' for '{name}={value}' not found"));
        let bounds = item
            .bounds
            .unwrap_or_else(|| panic!("combo choice '{label}' has no bounds"));
        kit.click_pos(bounds.center());
        kit.step_frames(2);
        return;
    }
    kit.feed_event(key_press(
        egui::Key::A,
        egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
    ));
    kit.feed_event(egui::Event::Text(value.to_owned()));
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
}

fn wait_for_node(kit: &mut UiTestKit, name: &str) -> AccessibleNode {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(node) = kit.find_by_name(name) {
            return node;
        }
        std::thread::sleep(Duration::from_millis(15));
        kit.step_frame();
    }
    panic!("timed out waiting for accessible widget {name:?}");
}

fn wait_for_node_containing(kit: &mut UiTestKit, needle: &str) -> AccessibleNode {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(node) = kit
            .widget_tree()
            .into_iter()
            .find(|n| {
                n.name.as_deref().is_some_and(|s| s.contains(needle)) && n.bounds.is_some()
            })
        {
            return node;
        }
        std::thread::sleep(Duration::from_millis(15));
        kit.step_frame();
    }
    panic!("timed out waiting for accessible widget containing {needle:?}");
}

fn run_cmdline(kit: &mut UiTestKit, line: &str) {
    kit.click_by_name("Command line")
        .expect("focus command line input");
    kit.step_frames(2);
    kit.feed_event(egui::Event::Text(line.to_owned()));
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(4);
}

fn board_to_screen_pos(kit: &UiTestKit, x_mm: f64, y_mm: f64) -> egui::Pos2 {
    let rect = kit.regions().canvas.expect("canvas rect");
    let vp = ticad_edit::view::ViewportSize::new(rect.width() as f64, rect.height() as f64);
    let sp = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(Point::mm(x_mm, y_mm), vp);
    egui::pos2(rect.min.x + sp.x as f32, rect.min.y + sp.y as f32)
}

fn echo_handle(kit: &UiTestKit) -> ticad_edit::console_echo::ConsoleEchoHandle {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.console_echo()))
        .expect("registry")
}

fn first_pad_mm(kit: &UiTestKit) -> (f64, f64) {
    let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
    let rect = kit.regions().canvas.expect("canvas rect");
    for fp in &snap.board.footprints {
        for pad in &fp.pads {
            let (x, y) = (pad.pos.x as f64 / 1_000_000.0, pad.pos.y as f64 / 1_000_000.0);
            let sp = board_to_screen_pos(kit, x, y);
            if rect.shrink(20.0).contains(sp) {
                return (x, y);
            }
        }
    }
    panic!("board must have at least one pad inside the canvas rect");
}

fn two_pad_positions_mm(kit: &UiTestKit) -> ((f64, f64), (f64, f64)) {
    let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
    let rect = kit.regions().canvas.expect("canvas rect");
    let mut pads = Vec::new();
    for fp in &snap.board.footprints {
        for pad in &fp.pads {
            let (x, y) = (pad.pos.x as f64 / 1_000_000.0, pad.pos.y as f64 / 1_000_000.0);
            let sp = board_to_screen_pos(kit, x, y);
            if rect.shrink(20.0).contains(sp) {
                pads.push((x, y));
                if pads.len() == 2 {
                    return (pads[0], pads[1]);
                }
            }
        }
    }
    panic!("board must have at least 2 pads inside the canvas rect");
}

fn open_panel_menu(kit: &mut UiTestKit, panel_title: &str) {
    let actions_name = format!("{panel_title} actions");
    if let Some(btn) = kit.find_by_name(&actions_name) {
        click_node(kit, &btn);
        if kit.find_by_name("Float").is_some() {
            return;
        }
    }
    let candidates = kit.find_all_by_name(panel_title);
    for node in &candidates {
        if node.bounds.is_some() {
            right_click_node(kit, node);
            if kit.find_by_name("Float").is_some() {
                return;
            }
        }
    }
    // Maybe the panel is tabbed behind another tab; click its tab first, then try actions/right-click.
    for node in &candidates {
        if node.bounds.is_some() {
            click_node(kit, node);
            if let Some(btn) = kit.find_by_name(&actions_name) {
                click_node(kit, &btn);
                if kit.find_by_name("Float").is_some() {
                    return;
                }
            }
            right_click_node(kit, node);
            if kit.find_by_name("Float").is_some() {
                return;
            }
        }
    }
    panic!("could not open panel actions menu for {panel_title:?}; candidates={}", candidates.len());
}

fn activate_panel_tab(kit: &mut UiTestKit, panel_title: &str, expected_child: &str) {
    if kit.find_by_name(expected_child).is_some() {
        return;
    }
    for node in kit.find_all_by_name(panel_title) {
        if node.bounds.is_some() {
            click_node(kit, &node);
            kit.step_frames(4);
            if kit.find_by_name(expected_child).is_some() {
                return;
            }
        }
    }
    let _ = wait_for_node(kit, expected_child);
}

fn assert_requested_gpu(kit: &UiTestKit) {
    if let Some(gpu) = std::env::var("TICAD_GPU")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("software"))
    {
        assert_ne!(
            kit.adapter_kind(),
            DeviceKind::Software,
            "TICAD_GPU={gpu:?} must open a hardware adapter, got {}",
            kit.adapter_name()
        );
        println!("stage2a_shell GPU adapter: {}", kit.adapter_name());
    }
}

#[test]
fn stage2a_shell_scenario_end_to_end() {
    let tmp = TempDir::new("e2e");
    let state_dir = tmp.path().join("state");
    let boards_dir = tmp.path().join("boards");
    std::fs::create_dir_all(&boards_dir).expect("create boards dir");

    let pic_pcb = copy_corpus_board("corpus/boards/pic_programmer/pic_programmer.kicad_pcb", &boards_dir);
    let ecc_pcb = copy_corpus_board("corpus/boards/ecc83/ecc83-pp.kicad_pcb", &boards_dir);

    // 1. Start with no board (placeholder shown).
    let mut kit = UiTestKit::with_state_dir(None, [1400, 960], state_dir.clone())
        .expect("start UiTestKit with no board");
    assert_requested_gpu(&kit);
    kit.render_initial();
    assert!(kit.shell().documents.is_empty(), "should start with no board");
    assert!(
        kit.find_by_name("Open Board…").is_some(),
        "placeholder Open Board… button should be shown"
    );

    // 2. Open pic_programmer and, in a second tab, ecc83-pp (both from temp copies).
    run_cmdline(&mut kit, &format!("board.open \"{}\"", pic_pcb.display()));
    wait_until(&mut kit, "pic_programmer opened", |k| {
        k.shell().documents.len() == 1
            && k.shell().state.snapshot.is_some()
            && k.shell().state.board_path.as_deref() == Some(pic_pcb.as_path())
    });

    run_cmdline(&mut kit, &format!("board.open \"{}\"", ecc_pcb.display()));
    wait_until(&mut kit, "ecc83-pp opened in second tab", |k| {
        k.shell().documents.len() == 2
            && k.shell().state.snapshot.is_some()
            && k.shell().state.board_path.as_deref() == Some(ecc_pcb.as_path())
    });
    assert_eq!(kit.shell().documents.tab_titles().len(), 2);

    // 3. Dock, float and tab Layers, Properties, Nets, Search and Violations panels,
    //    restart and find the layout and both boards restored.
    for panel_id in ["layers", "properties", "nets", "search", "violations"] {
        if !kit.shell().workspace.is_panel_visible(panel_id) {
            run_cmdline(&mut kit, &format!("panel.show {panel_id}"));
            wait_until(&mut kit, &format!("panel {panel_id} visible"), |k| {
                k.shell().workspace.is_panel_visible(panel_id)
            });
        }
    }

    // Float Violations via its panel actions menu.
    open_panel_menu(&mut kit, "Violations");
    let float_btn = wait_for_node(&mut kit, "Float");
    click_node(&mut kit, &float_btn);
    wait_until(&mut kit, "Violations floating", |k| {
        k.shell().workspace.is_panel_floating("violations")
    });

    // Dock Layers to Leading via its panel actions menu.
    open_panel_menu(&mut kit, "Layers");
    let dock_lead = wait_for_node(&mut kit, "Dock Leading");
    click_node(&mut kit, &dock_lead);
    wait_until(&mut kit, "Layers docked leading", |k| {
        k.shell().workspace.panel_dock_edge("layers") == Some(DockEdge::Leading)
    });

    // Dock Properties to Trailing.
    open_panel_menu(&mut kit, "Properties");
    let dock_trail = wait_for_node(&mut kit, "Dock Trailing");
    click_node(&mut kit, &dock_trail);
    wait_until(&mut kit, "Properties docked trailing", |k| {
        k.shell().workspace.panel_dock_edge("properties") == Some(DockEdge::Trailing)
    });

    // Tab Nets and Search with Properties.
    open_panel_menu(&mut kit, "Nets");
    let tab_with = wait_for_node(&mut kit, "Tab With");
    click_node(&mut kit, &tab_with);
    let prop_target = wait_for_node(&mut kit, "Properties");
    click_node(&mut kit, &prop_target);
    wait_until(&mut kit, "Nets tabbed with Properties", |k| {
        k.shell().workspace.are_panels_tabbed("nets", "properties")
    });

    open_panel_menu(&mut kit, "Search");
    let tab_with = wait_for_node(&mut kit, "Tab With");
    click_node(&mut kit, &tab_with);
    let prop_target = kit
        .find_all_by_name("Properties")
        .into_iter()
        .rfind(|n| n.bounds.is_some())
        .expect("Properties submenu item");
    click_node(&mut kit, &prop_target);
    wait_until(&mut kit, "Search tabbed with Properties", |k| {
        k.shell().workspace.are_panels_tabbed("search", "properties")
    });

    // Verify pre-restart commands were echoed to the Console.
    let pre_restart_log = echo_handle(&kit).format_log_text(false, false);
    assert!(
        pre_restart_log.contains("panel.show"),
        "Console must echo `panel.show` before restart, got:\n{pre_restart_log}"
    );

    // Restart with the same state_dir and verify layout + both boards are restored.
    drop(kit);
    let mut kit = UiTestKit::with_state_dir(None, [1400, 960], state_dir.clone())
        .expect("restart UiTestKit");
    assert_requested_gpu(&kit);
    kit.render_initial();
    wait_until(&mut kit, "both boards restored on restart", |k| {
        k.shell().documents.len() == 2
            && k.shell().documents.slots().iter().all(|s| s.path.is_some())
            && k.shell().state.snapshot.is_some()
    });
    assert!(kit.shell().workspace.is_panel_floating("violations"));
    assert_eq!(
        kit.shell().workspace.panel_dock_edge("layers"),
        Some(DockEdge::Leading)
    );
    assert!(kit.shell().workspace.are_panels_tabbed("nets", "properties"));
    assert!(kit.shell().workspace.are_panels_tabbed("search", "properties"));

    // Switch back to pic_programmer tab by clicking its tab.
    let pic_tab = wait_for_node_containing(&mut kit, "pic_programmer");
    click_node(&mut kit, &pic_tab);
    wait_until(&mut kit, "pic_programmer active", |k| {
        k.shell().state.board_path.as_deref() == Some(pic_pcb.as_path())
    });

    // 4. Pan, zoom, flip, zoom to fit and step back through the view history.
    let canvas_rect = kit.regions().canvas.expect("canvas rect");
    let center = canvas_rect.center();
    let initial_center = kit.shell().state.editor.view.center;
    // Pan with middle mouse drag.
    kit.feed_event(egui::Event::PointerMoved(center));
    kit.feed_event(egui::Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Middle,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    kit.feed_event(egui::Event::PointerMoved(center + egui::vec2(60.0, 40.0)));
    kit.feed_event(egui::Event::PointerButton {
        pos: center + egui::vec2(60.0, 40.0),
        button: egui::PointerButton::Middle,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
    assert_ne!(kit.shell().state.editor.view.center, initial_center);

    // Zoom with mouse wheel.
    let before_zoom = kit.shell().state.editor.view.nm_per_px;
    kit.feed_event(egui::Event::PointerMoved(center));
    kit.feed_event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 2.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    kit.settle();
    assert_ne!(kit.shell().state.editor.view.nm_per_px, before_zoom);

    // Flip, zoom to fit, and step back through view history (Alt+Left).
    let mirrored_before = kit.shell().state.editor.view.mirrored;
    run_cmdline(&mut kit, "view.flip");
    assert_ne!(kit.shell().state.editor.view.mirrored, mirrored_before);
    run_cmdline(&mut kit, "view.flip");
    run_cmdline(&mut kit, "view.zoom_fit_board");
    let after_fit_center = kit.shell().state.editor.view.center;
    let after_fit_zoom = kit.shell().state.editor.view.nm_per_px;
    run_cmdline(&mut kit, "view.back");
    assert!(
        kit.shell().state.editor.view.nm_per_px != after_fit_zoom
            || kit.shell().state.editor.view.center != after_fit_center,
        "view.back should step back through view history"
    );
    run_cmdline(&mut kit, "view.zoom_fit_board");

    // 5. Hide layers, change opacity, switch to colour-blind preset and apply a visibility preset.
    run_cmdline(&mut kit, "layer.show F.SilkS off");
    {
        let (app, _) = kit.shell().state.appearance_and_theme();
        assert!(
            !app.is_layer_visible(ticad_model::LayerId::F_SILKS),
            "layer.show F.SilkS off must hide F.SilkS"
        );
    }
    run_cmdline(&mut kit, "view.theme name=colour-blind-dark");
    let theme_toml_before_opacity = {
        let (app, theme) = kit.shell().state.appearance_and_theme();
        assert_eq!(
            app.theme_name(),
            "colour-blind-dark",
            "view.theme must switch active theme to colour-blind-dark"
        );
        theme.to_toml_string().expect("serialize theme")
    };
    // Open Settings -> Configure ticad… -> Colours and adjust opacity slider.
    kit.click_by_name("Settings").expect("open Settings menu");
    let prefs_item = wait_for_node(&mut kit, "Configure ticad…");
    click_node(&mut kit, &prefs_item);
    let colours_tab = wait_for_node(&mut kit, "Colours");
    click_node(&mut kit, &colours_tab);
    let opacity_node = wait_for_node_containing(&mut kit, "Opacity");
    click_node(&mut kit, &opacity_node);
    kit.feed_event(egui::Event::Text("80".into()));
    tap_key(&mut kit, egui::Key::Enter, egui::Modifiers::NONE);
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);
    {
        let (_, theme_after_opacity) = kit.shell().state.appearance_and_theme();
        assert_ne!(
            theme_after_opacity.to_toml_string().expect("serialize theme"),
            theme_toml_before_opacity,
            "typing 80 in Settings > Colours Opacity must change a theme opacity value"
        );
        assert!(
            echo_handle(&kit)
                .entries()
                .iter()
                .any(|e| e.command_id == "theme.set"),
            "Opacity edit must emit theme.set"
        );
    }
    run_cmdline(&mut kit, "view.preset copper");
    {
        let (app, _) = kit.shell().state.appearance_and_theme();
        assert!(
            app.is_layer_visible(ticad_model::LayerId::F_CU)
                && !app.is_layer_visible(ticad_model::LayerId::EDGE_CUTS),
            "view.preset copper must show copper layers and hide non-copper layers"
        );
    }

    // 6. Set a 0.5 mm grid with a polar region and check the snap glyph follows pad centres and the grid.
    run_cmdline(&mut kit, "grid.add polar05 0.5 0.5 kind=polar");
    run_cmdline(&mut kit, "grid.set polar05");
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let active_grid = snap
            .board
            .grids
            .active_grid()
            .expect("polar05 should be active grid");
        assert_eq!(active_grid.name, "polar05");
        assert_eq!(active_grid.kind, ticad_model::grid::GridKind::Polar);
        assert_eq!(active_grid.spacing_x, 500_000);
    }
    kit.click_by_name("Measure").expect("click Measure in toolbox");
    let (pad_x, pad_y) = first_pad_mm(&kit);
    let pad_screen = board_to_screen_pos(&kit, pad_x, pad_y);
    kit.feed_event(egui::Event::PointerMoved(pad_screen));
    kit.settle();
    {
        let measure_tool = kit
            .shell()
            .state
            .editor
            .active_tool()
            .and_then(|t| t.as_any())
            .and_then(|a| a.downcast_ref::<ticad_edit::tools::MeasureTool>())
            .expect("MeasureTool active");
        let snap = measure_tool
            .last_snap()
            .expect("MeasureTool snap at pad centre");
        assert_eq!(
            snap.kind,
            ticad_edit::snap::SnapKind::ObjectHotspot,
            "snap glyph should engage ObjectHotspot on pad centre, got {:?} ({:?})",
            snap.kind,
            snap.point
        );
    }
    // Move to an empty point inside the canvas far from pads/tracks so grid snap engages on the 0.5 mm polar grid.
    let crect = kit.regions().canvas.expect("canvas rect");
    let empty_screen = crect.min + egui::vec2(24.0, 24.0);
    kit.feed_event(egui::Event::PointerMoved(empty_screen));
    kit.settle();
    {
        let cur = kit
            .shell()
            .state
            .editor
            .cursor()
            .expect("cursor at empty point");
        assert_eq!(
            cur.snap_kind,
            ticad_edit::snap::SnapKind::Grid,
            "snap glyph should engage Grid at empty point, got {:?} ({:?})",
            cur.snap_kind,
            cur.snapped
        );
        let r_nm = (cur.snapped.x as f64).hypot(cur.snapped.y as f64);
        let rem = (r_nm / 500_000.0).fract();
        assert!(
            rem < 1e-4 || (1.0 - rem) < 1e-4,
            "snapped cursor {:?} must lie on 0.5 mm polar grid (r={r_nm} nm)",
            cur.snapped
        );
    }
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // 7. Select by click, rectangle, lasso, net and query `type == via and net == GND`,
    //    store and recall the selection.
    kit.click_pos(pad_screen);
    assert!(!kit.shell().state.editor.selection.is_empty(), "click select");

    // Rectangle drag select.
    let r1 = board_to_screen_pos(&kit, pad_x - 3.0, pad_y - 3.0);
    let r2 = board_to_screen_pos(&kit, pad_x + 3.0, pad_y + 3.0);
    drag_primary(&mut kit, &[r1, r2]);
    assert!(!kit.shell().state.editor.selection.is_empty(), "rectangle select");

    // Lasso select from toolbox.
    run_cmdline(&mut kit, "select.set");
    assert!(kit.shell().state.editor.selection.is_empty());
    kit.click_by_name("Lasso Select").expect("click Lasso Select in toolbox");
    let l1 = board_to_screen_pos(&kit, pad_x - 4.0, pad_y - 4.0);
    let l2 = board_to_screen_pos(&kit, pad_x + 4.0, pad_y - 4.0);
    let l3 = board_to_screen_pos(&kit, pad_x + 4.0, pad_y + 4.0);
    let l4 = board_to_screen_pos(&kit, pad_x - 4.0, pad_y + 4.0);
    drag_primary(&mut kit, &[l1, l2, l3, l4]);
    assert!(
        !kit.shell().state.editor.selection.is_empty(),
        "lasso drag select must select items inside the polygon"
    );
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // Net select, query select, store and recall.
    run_cmdline(&mut kit, "select.net GND");
    assert!(!kit.shell().state.editor.selection.is_empty(), "select.net GND");
    run_cmdline(&mut kit, "select.set");
    assert!(kit.shell().state.editor.selection.is_empty());
    let via_net = {
        let snap = kit.shell().state.snapshot.as_ref().unwrap();
        let via = snap.board.vias.iter().next().expect("at least one via");
        snap.board
            .nets
            .get(via.net.0 as usize)
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "GND".to_owned())
    };
    run_cmdline(&mut kit, &format!("select.query Type == 'Via' and Net == '{via_net}'"));
    let stored_count = kit.shell().state.editor.selection.len();
    assert!(stored_count > 0, "query Type == 'Via' and Net == '{via_net}' should match vias");
    run_cmdline(&mut kit, "select.store 1");
    run_cmdline(&mut kit, "select.set");
    assert!(kit.shell().state.editor.selection.is_empty());
    run_cmdline(&mut kit, "select.recall 1");
    assert_eq!(kit.shell().state.editor.selection.len(), stored_count);

    // 8. Highlight a net from the Nets panel and check the canvas dims the rest.
    activate_panel_tab(&mut kit, "Nets", "Net Name");
    let net_hdr = wait_for_node(&mut kit, "Net Name");
    let hdr_bounds = net_hdr.bounds.expect("Net Name header bounds");
    let mut net_rows: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some_and(|b| {
                    b.min.x >= hdr_bounds.min.x - 20.0 && b.min.y > hdr_bounds.max.y
                })
        })
        .collect();
    net_rows.sort_by(|a, b| a.bounds.unwrap().min.y.total_cmp(&b.bounds.unwrap().min.y));
    let first_net = net_rows
        .iter()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| !s.trim_start().starts_with('|') && !s.contains("<no net>"))
        })
        .expect("at least one named visible net row");
    let clicked_net_name = first_net
        .name
        .as_deref()
        .and_then(|s| s.split(" | ").next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .expect("clicked row net name")
        .to_owned();
    let row_y = first_net.bounds.unwrap().center().y;
    kit.click_pos(egui::pos2(hdr_bounds.center().x, row_y));
    kit.settle();
    let (clicked_net_id, other_net_id) = {
        let board = &kit.shell().state.snapshot.as_ref().unwrap().board;
        let clicked_id = board
            .net(&clicked_net_name)
            .filter(|id| !id.is_none())
            .expect("clicked net ID on board");
        let other_id = (1..board.nets.len())
            .map(|i| ticad_model::NetId(i as u32))
            .find(|&id| id != clicked_id && !board.nets[id.0 as usize].is_empty())
            .expect("another named net on board");
        (clicked_id, other_id)
    };
    let highlighted = kit.shell().state.editor.highlighted_nets();
    assert_eq!(
        highlighted.len(),
        1,
        "Nets panel click should highlight only '{clicked_net_name}', got {highlighted:?}"
    );
    assert!(
        kit.shell().state.editor.is_net_highlighted(clicked_net_id),
        "clicked net '{clicked_net_name}' ({clicked_net_id:?}) must be highlighted in EditorState"
    );
    assert!(
        !kit.shell().state.editor.is_net_highlighted(other_net_id),
        "other net ({other_net_id:?}) must remain unhighlighted (dimmed) in EditorState"
    );

    // 9. Measure two pads edge to edge.
    kit.click_by_name("Measure").expect("click Measure in toolbox");
    set_tool_option(&mut kit, "mode", "object");
    let ((p1x, p1y), (p2x, p2y)) = two_pad_positions_mm(&kit);
    kit.click_pos(board_to_screen_pos(&kit, p1x, p1y));
    kit.click_pos(board_to_screen_pos(&kit, p2x, p2y));
    {
        let measure_tool = kit
            .shell()
            .state
            .editor
            .active_tool()
            .and_then(|t| t.as_any())
            .and_then(|a| a.downcast_ref::<ticad_edit::tools::MeasureTool>())
            .expect("MeasureTool active");
        let obj_m = measure_tool
            .object_measurement()
            .expect("Measure in Object mode must record edge-to-edge distance");
        assert!(
            obj_m.distance.edge_to_edge_nm >= 0.0 && obj_m.distance.centre_to_centre_nm > 0.0,
            "edge-to-edge distance must be valid, got {:?}",
            obj_m.distance
        );
    }
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // 10. Edit a property of a mixed selection in Properties and undo it.
    run_cmdline(&mut kit, "select.query Type == 'Track' or Type == 'Via'");
    run_cmdline(&mut kit, "panel.show properties");
    activate_panel_tab(&mut kit, "Properties", "UUID:");
    if kit
        .widget_tree()
        .into_iter()
        .all(|n| !n.name.as_deref().is_some_and(|s| s.starts_with("Net:")))
    {
        let elec = wait_for_node(&mut kit, "Electrical");
        click_node(&mut kit, &elec);
        kit.step_frames(4);
    }
    let rev_before = kit.shell().state.snapshot.as_ref().unwrap().rev;
    let board_before_edit = kit.shell().state.snapshot.as_ref().unwrap().board.clone();
    let net_combo = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::ComboBox
                && n.name.as_deref().is_some_and(|s| s.starts_with("Net:"))
                && n.bounds.is_some()
        })
        .expect("Net ComboBox in Properties");
    let nb = net_combo.bounds.expect("Net ComboBox bounds");
    let current_net = net_combo
        .name
        .as_deref()
        .and_then(|s| s.strip_prefix("Net:"))
        .map(str::trim)
        .unwrap_or("")
        .to_owned();
    kit.click_pos(egui::pos2((nb.min.x + 12.0).min(1392.0), nb.center().y));
    kit.step_frames(2);
    let target_net = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .nets
        .iter()
        .find(|n| !n.is_empty() && n.as_str() != current_net)
        .cloned()
        .expect("at least one other net on board");
    let net_opt = wait_for_node(&mut kit, &target_net);
    let ob = net_opt.bounds.expect("net option bounds");
    kit.click_pos(egui::pos2((ob.min.x + 12.0).min(1392.0), ob.center().y));
    kit.step_frames(6);
    let rev_after = kit.shell().state.snapshot.as_ref().unwrap().rev;
    assert!(
        rev_after > rev_before,
        "editing Net in Properties on a mixed selection must commit a revision (before={rev_before}, after={rev_after})"
    );
    tap_key(
        &mut kit,
        egui::Key::Z,
        egui::Modifiers {
            ctrl: true,
            ..Default::default()
        },
    );
    kit.step_frames(6);
    let snap_after_undo = kit.shell().state.snapshot.as_ref().unwrap();
    assert_eq!(
        snap_after_undo.board.tracks, board_before_edit.tracks,
        "Ctrl+Z must restore tracks to pre-edit state"
    );
    assert_eq!(
        snap_after_undo.board.vias, board_before_edit.vias,
        "Ctrl+Z must restore vias to pre-edit state"
    );

    // 11. Run DRC from the command line, step through violations and open the rule of one.
    // Dock Violations back into the main window (after verifying it floated across restart in step 3)
    // so its AccessKit controls are in the root viewport tree.
    run_cmdline(&mut kit, "workspace.reset");
    run_cmdline(&mut kit, "panel.show violations");
    open_panel_menu(&mut kit, "Violations");
    let dock_trail = wait_for_node(&mut kit, "Dock Trailing");
    click_node(&mut kit, &dock_trail);
    run_cmdline(&mut kit, "check.drc");
    if let Some(run_anyway) = kit.find_by_name("Run Anyway") {
        click_node(&mut kit, &run_anyway);
        kit.step_frames(4);
    }
    let viol_tab = wait_for_node(&mut kit, "Violations");
    click_node(&mut kit, &viol_tab);
    wait_until(&mut kit, "DRC violations populated", |k| {
        k.find_by_name("Next Violation").is_some()
    });
    let next_v = wait_for_node(&mut kit, "Next Violation");
    let next_bounds = next_v.bounds.expect("Next Violation bounds");
    let viol_sel_before = kit
        .shell()
        .workspace
        .panel::<ticad_ui::panels::violations::ViolationsPanel>(
            ticad_ui::panels::violations::PANEL_ID,
        )
        .expect("ViolationsPanel")
        .table_selection()
        .clone();
    click_node(&mut kit, &next_v);
    kit.settle();
    let viol_sel_first = kit
        .shell()
        .workspace
        .panel::<ticad_ui::panels::violations::ViolationsPanel>(
            ticad_ui::panels::violations::PANEL_ID,
        )
        .expect("ViolationsPanel")
        .table_selection()
        .clone();
    assert!(
        !viol_sel_first.is_empty() && viol_sel_first != viol_sel_before,
        "Next Violation must select a violation (before={viol_sel_before:?}, first={viol_sel_first:?})"
    );
    click_node(&mut kit, &next_v);
    kit.settle();
    let viol_sel_second = kit
        .shell()
        .workspace
        .panel::<ticad_ui::panels::violations::ViolationsPanel>(
            ticad_ui::panels::violations::PANEL_ID,
        )
        .expect("ViolationsPanel")
        .table_selection()
        .clone();
    assert_ne!(
        viol_sel_second, viol_sel_first,
        "clicking Next Violation again must advance to the next violation"
    );
    let mut viol_rows: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some_and(|b| b.min.y > next_bounds.max.y)
        })
        .collect();
    viol_rows.sort_by(|a, b| a.bounds.unwrap().min.y.total_cmp(&b.bounds.unwrap().min.y));
    let first_viol = viol_rows.first().expect("at least one violation row");
    let vb = first_viol.bounds.unwrap();
    right_click_pos(&mut kit, egui::pos2(next_bounds.center().x, vb.center().y));
    let open_rule = wait_for_node(&mut kit, "Open Rule");
    click_node(&mut kit, &open_rule);
    kit.settle();
    assert!(
        kit.shell().board_setup.is_open(),
        "Open Rule must open the Board Setup dialog"
    );
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // 12. Switch to the KiCad shortcut preset and run a command by its KiCad key (`O` -> select.unconnected).
    run_cmdline(&mut kit, "keys.preset kicad");
    wait_until(&mut kit, "keys.preset kicad applied", |k| {
        k.shell()
            .state
            .keymap_handle()
            .is_some_and(|km| km.lock().preset_name() == "kicad")
    });
    let (vx, vy) = {
        let snap = kit.shell().state.snapshot.as_ref().unwrap();
        let via = snap.board.vias.iter().next().expect("at least one via");
        (via.pos.x as f64 / 1_000_000.0, via.pos.y as f64 / 1_000_000.0)
    };
    kit.click_pos(board_to_screen_pos(&kit, vx, vy));
    tap_key(&mut kit, egui::Key::O, egui::Modifiers::NONE);
    wait_until(&mut kit, "KiCad key O invokes select.unconnected", |k| {
        echo_handle(k)
            .entries()
            .iter()
            .any(|e| e.command_id == "select.unconnected")
    });

    // 13. Record a macro in the scenario session and save it.
    let macro_file = tmp.path().join("scenario_session.tl");
    let fp_ref = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .next()
        .expect("at least one footprint")
        .reference
        .clone();
    run_cmdline(&mut kit, "macro.record");
    run_cmdline(&mut kit, &format!("edit.lock {fp_ref}"));
    run_cmdline(&mut kit, "view.flip");
    run_cmdline(&mut kit, "view.flip");
    run_cmdline(&mut kit, "macro.stop");
    run_cmdline(&mut kit, &format!("macro.save \"{}\"", macro_file.display()));
    run_cmdline(&mut kit, "board.save");
    wait_until(&mut kit, "pic_programmer saved", |k| {
        echo_handle(k)
            .entries()
            .iter()
            .any(|e| e.command_id == "board.save")
    });
    kit.step_frames(6);

    // 14. Check the Console shows every step as a tl line.
    let echo = echo_handle(&kit);
    let log_text = echo.format_log_text(false, false);
    for expected_cmd in [
        "view.flip",
        "view.zoom_fit_board",
        "view.back",
        "layer.show",
        "view.theme",
        "theme.set",
        "view.preset",
        "grid.add",
        "grid.set",
        "select.lasso",
        "select.net",
        "select.query",
        "select.store",
        "select.set",
        "select.recall",
        "highlight.net",
        "inspect.distance",
        "edit.set",
        "edit.undo",
        "workspace.reset",
        "panel.show",
        "check.drc",
        "drc.next",
        "board.setup",
        "keys.preset",
        "select.unconnected",
        "edit.lock",
        "macro.record",
        "macro.stop",
        "macro.save",
        "board.save",
    ] {
        assert!(
            log_text.contains(expected_cmd),
            "Console must echo `{expected_cmd}` as a tl line, got:\n{log_text}"
        );
    }
}

#[test]
fn stage2a_macro_replay_gives_identical_board() {
    let tmp = TempDir::new("macro");
    let board_a = copy_corpus_board("corpus/boards/pic_programmer/pic_programmer.kicad_pcb", tmp.path());
    let fresh_dir = tmp.path().join("fresh");
    std::fs::create_dir_all(&fresh_dir).expect("create fresh dir");
    let board_b = copy_corpus_board("corpus/boards/pic_programmer/pic_programmer.kicad_pcb", &fresh_dir);
    let macro_file = tmp.path().join("session.tl");

    let orig_bytes = std::fs::read(&board_a).expect("read original board");

    // Leg 1: record macro via input events and save board_a.
    {
        let mut kit = UiTestKit::new(Some(&board_a), UiTestKit::DEFAULT_SIZE)
            .expect("start UiTestKit on board_a");
        kit.render_initial();
        wait_until(&mut kit, "board_a loaded", |k| k.shell().state.snapshot.is_some());

        let fp_ref = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints
            .iter()
            .next()
            .expect("at least one footprint")
            .reference
            .clone();

        run_cmdline(&mut kit, "macro.record");
        run_cmdline(&mut kit, "grid.add polar05 0.5 0.5 kind=polar");
        run_cmdline(&mut kit, "grid.set polar05");
        run_cmdline(&mut kit, "select.query Type == 'Track' or Type == 'Via'");
        run_cmdline(&mut kit, "panel.show properties");
        activate_panel_tab(&mut kit, "Properties", "UUID:");
        if kit
            .widget_tree()
            .into_iter()
            .all(|n| !n.name.as_deref().is_some_and(|s| s.starts_with("Net:")))
        {
            let elec = wait_for_node(&mut kit, "Electrical");
            click_node(&mut kit, &elec);
            kit.step_frames(4);
        }
        let rev_before = kit.shell().state.snapshot.as_ref().unwrap().rev;
        let net_combo = kit
            .widget_tree()
            .into_iter()
            .find(|n| {
                n.role == egui::accesskit::Role::ComboBox
                    && n.name.as_deref().is_some_and(|s| s.starts_with("Net:"))
                    && n.bounds.is_some()
            })
            .expect("Net ComboBox in Properties");
        let nb = net_combo.bounds.expect("Net ComboBox bounds");
        let current_net = net_combo
            .name
            .as_deref()
            .and_then(|s| s.strip_prefix("Net:"))
            .map(str::trim)
            .unwrap_or("")
            .to_owned();
        kit.click_pos(egui::pos2((nb.min.x + 12.0).min(1392.0), nb.center().y));
        kit.step_frames(2);
        let target_net = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .nets
            .iter()
            .find(|n| !n.is_empty() && n.as_str() != current_net)
            .cloned()
            .expect("at least one other net on board");
        let net_opt = wait_for_node(&mut kit, &target_net);
        let ob = net_opt.bounds.expect("net option bounds");
        kit.click_pos(egui::pos2((ob.min.x + 12.0).min(1392.0), ob.center().y));
        kit.step_frames(6);
        let rev_after = kit.shell().state.snapshot.as_ref().unwrap().rev;
        assert!(
            rev_after > rev_before,
            "editing Net in Properties during macro recording must commit a revision (before={rev_before}, after={rev_after})"
        );
        run_cmdline(&mut kit, &format!("edit.lock {fp_ref}"));
        run_cmdline(&mut kit, "view.flip");
        run_cmdline(&mut kit, "view.flip");
        run_cmdline(&mut kit, "macro.stop");
        run_cmdline(&mut kit, &format!("macro.save \"{}\"", macro_file.display()));
        run_cmdline(&mut kit, "board.save");
        wait_until(&mut kit, "board_a saved", |k| {
            echo_handle(k)
                .entries()
                .iter()
                .any(|e| e.command_id == "board.save")
        });
        kit.step_frames(6);
    }

    // Leg 2: replay macro on fresh copy board_b and save.
    {
        let mut kit = UiTestKit::new(Some(&board_b), UiTestKit::DEFAULT_SIZE)
            .expect("start UiTestKit on board_b");
        kit.render_initial();
        wait_until(&mut kit, "board_b loaded", |k| k.shell().state.snapshot.is_some());

        run_cmdline(&mut kit, &format!("macro.play \"{}\"", macro_file.display()));
        run_cmdline(&mut kit, "board.save");
        wait_until(&mut kit, "board_b saved", |k| {
            echo_handle(k)
                .entries()
                .iter()
                .any(|e| e.command_id == "board.save")
        });
        kit.step_frames(6);
    }

    let bytes_a = std::fs::read(&board_a).expect("read board_a");
    let bytes_b = std::fs::read(&board_b).expect("read board_b");
    assert_ne!(bytes_a, orig_bytes, "macro should have modified the board");
    assert_eq!(
        bytes_a, bytes_b,
        "replaying recorded macro on a fresh copy must produce a byte-identical board"
    );
}

#[test]
fn stage2a_shell_uses_real_input_events() {
    let src = std::fs::read_to_string(
        workspace_root().join("tests/scenario/stage2a_shell.rs"),
    )
    .expect("read stage2a_shell.rs");
    let code_lines: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [concat!("Registry", "::invoke"), concat!("push", "_tool"), concat!("open", "_board(")] {
        assert!(
            !code_lines.contains(forbidden),
            "stage2a_shell.rs must drive the UI via input events, not {forbidden}"
        );
    }
}
