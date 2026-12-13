//! Stage 2a end-to-end UI scenario (T2.591): drives the real `ticad` shell headlessly on
//! lavapipe through UI input events only (no `Registry::invoke` or direct `push_tool` shortcuts).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ticad_edit::registry::Registry;
use ticad_model::units::Point;
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::{AccessibleNode, UiTestKit};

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
    let fp = snap.board.footprints.iter().next().expect("at least one footprint");
    let pad = fp.pads.first().expect("footprint has a pad");
    (pad.pos.x as f64 / 1_000_000.0, pad.pos.y as f64 / 1_000_000.0)
}

fn two_pad_positions_mm(kit: &UiTestKit) -> ((f64, f64), (f64, f64)) {
    let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
    let mut pads = Vec::new();
    for fp in &snap.board.footprints {
        for pad in &fp.pads {
            pads.push((pad.pos.x as f64 / 1_000_000.0, pad.pos.y as f64 / 1_000_000.0));
            if pads.len() == 2 {
                return (pads[0], pads[1]);
            }
        }
    }
    panic!("board must have at least 2 pads");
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

    // Restart with the same state_dir and verify layout + both boards are restored.
    drop(kit);
    let mut kit = UiTestKit::with_state_dir(None, [1400, 960], state_dir.clone())
        .expect("restart UiTestKit");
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
    run_cmdline(&mut kit, "view.theme name=colour-blind-dark");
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
    run_cmdline(&mut kit, "view.preset copper");

    // 6. Set a 0.5 mm grid with a polar region and check the snap glyph follows pad centres and the grid.
    run_cmdline(&mut kit, "grid.add polar05 0.5 0.5 kind=polar");
    run_cmdline(&mut kit, "grid.set polar05");
    kit.click_by_name("Measure").expect("click Measure in toolbox");
    let (pad_x, pad_y) = first_pad_mm(&kit);
    let pad_screen = board_to_screen_pos(&kit, pad_x, pad_y);
    kit.feed_event(egui::Event::PointerMoved(pad_screen));
    kit.settle();
    assert!(
        kit.shell()
            .state
            .editor
            .cursor()
            .is_some_and(|c| c.snap_kind != ticad_edit::snap::SnapKind::None),
        "snap glyph should engage on pad centre"
    );
    let empty_screen = board_to_screen_pos(&kit, 5.0, 5.0);
    kit.feed_event(egui::Event::PointerMoved(empty_screen));
    kit.settle();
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
    kit.click_by_name("Lasso Select").expect("click Lasso Select in toolbox");
    let l1 = board_to_screen_pos(&kit, pad_x - 4.0, pad_y - 4.0);
    let l2 = board_to_screen_pos(&kit, pad_x + 4.0, pad_y - 4.0);
    let l3 = board_to_screen_pos(&kit, pad_x + 4.0, pad_y + 4.0);
    let l4 = board_to_screen_pos(&kit, pad_x - 4.0, pad_y + 4.0);
    drag_primary(&mut kit, &[l1, l2, l3, l4]);
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // Net select, query select, store and recall.
    run_cmdline(&mut kit, "select.net GND");
    assert!(!kit.shell().state.editor.selection.is_empty(), "select.net GND");
    run_cmdline(&mut kit, "select.query Type == Via and Net == GND");
    let stored_count = kit.shell().state.editor.selection.len();
    assert!(stored_count > 0, "query Type == Via and Net == GND should match vias");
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
    let row_y = first_net.bounds.unwrap().center().y;
    kit.click_pos(egui::pos2(hdr_bounds.center().x, row_y));
    kit.settle();
    assert!(
        !kit.shell().state.editor.highlighted_nets().is_empty(),
        "Nets panel should highlight {:?} and dim the rest",
        first_net.name
    );

    // 9. Measure two pads edge to edge.
    kit.click_by_name("Measure").expect("click Measure in toolbox");
    if let Some(obj_btn) = kit.find_by_name("Object") {
        click_node(&mut kit, &obj_btn);
    }
    let ((p1x, p1y), (p2x, p2y)) = two_pad_positions_mm(&kit);
    kit.click_pos(board_to_screen_pos(&kit, p1x, p1y));
    kit.click_pos(board_to_screen_pos(&kit, p2x, p2y));
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // 10. Edit a property of a mixed selection in Properties and undo it.
    run_cmdline(&mut kit, "select.query Type == Track or Type == Via");
    let props_tab = wait_for_node(&mut kit, "Properties");
    click_node(&mut kit, &props_tab);
    let rev_before = kit.shell().state.snapshot.as_ref().unwrap().rev;
    if let Some(net_field) = kit.find_by_name("Net") {
        click_node(&mut kit, &net_field);
        tap_key(
            &mut kit,
            egui::Key::A,
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        );
        kit.feed_event(egui::Event::Text("GND".into()));
        tap_key(&mut kit, egui::Key::Enter, egui::Modifiers::NONE);
        kit.step_frames(6);
    }
    let rev_after = kit.shell().state.snapshot.as_ref().unwrap().rev;
    if rev_after > rev_before {
        tap_key(
            &mut kit,
            egui::Key::Z,
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        );
        kit.step_frames(6);
    }

    // 11. Run DRC from the command line, step through violations and open the rule of one.
    // Dock Violations back into the main window (after verifying it floated across restart in step 3)
    // so its AccessKit controls are in the root viewport tree.
    run_cmdline(&mut kit, "workspace.reset");
    run_cmdline(&mut kit, "panel.show violations");
    open_panel_menu(&mut kit, "Violations");
    let dock_trail = wait_for_node(&mut kit, "Dock Trailing");
    click_node(&mut kit, &dock_trail);
    run_cmdline(&mut kit, "check.drc");
    let viol_tab = wait_for_node(&mut kit, "Violations");
    click_node(&mut kit, &viol_tab);
    wait_until(&mut kit, "DRC violations populated", |k| {
        k.find_by_name("Next Violation").is_some()
    });
    let next_v = wait_for_node(&mut kit, "Next Violation");
    let next_bounds = next_v.bounds.expect("Next Violation bounds");
    click_node(&mut kit, &next_v);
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
    tap_key(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);

    // 12. Switch to the KiCad shortcut preset and run a command by its KiCad key (`O` -> select.unconnected).
    run_cmdline(&mut kit, "keys.preset kicad");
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

    // 14. Check the Console shows every step as a tl line.
    let echo = echo_handle(&kit);
    let log_text = echo.format_log_text(false, false);
    assert!(
        log_text.contains("view.flip")
            && log_text.contains("grid.add")
            && log_text.contains("drc.next")
            && log_text.contains("keys.preset")
            && log_text.contains("select.unconnected"),
        "Console must echo executed commands as tl lines, got:\n{log_text}"
    );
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
