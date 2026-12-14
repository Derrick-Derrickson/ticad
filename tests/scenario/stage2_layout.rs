//! Stage 2 end-to-end gate scenario (T2.579, T2.583): one corpus board's netlist and footprints
//! laid out from nothing three ways (GUI via UiTestKit on lavapipe, tl script, MCP tool calls).
//!
//! All GUI operations go through real UI paths: toolbox/hotkey activation for `RouteTool`,
//! `DrawTool`, and `MoveTool`, Tool Options bar widgets for `DrawTool`, canvas click selection
//! for `MoveTool`, `BoardSetupDialog` table cell editing for stack setup, and UI wheel/drag
//! inputs for view pan/zoom.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ticad_edit::registry::Registry;
use ticad_engine::Engine;
use ticad_mcp::TicadServer;
use ticad_model::units::Point;
use ticad_sexpr::{FormatMode, Sexpr};
use ticad_ui::panels::eco_review::EcoReviewPanel;
use ticad_ui::panels::{DefaultPlacement, DockEdge};
use ticad_ui::testkit::UiTestKit;

const LEG_ENV: &str = "TICAD_STAGE2_LEG";
const DIR_ENV: &str = "TICAD_STAGE2_DIR";
const UUID_SEED: u64 = 0x7469_6361_6473_3239;

fn reseed() {
    ticad_core::set_uuid_sequence(Some((UUID_SEED, 0)));
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("corpus/boards").exists())
        .expect("workspace root with corpus/boards not found")
        .to_path_buf()
}

fn corpus_ecc83_pcb() -> PathBuf {
    workspace_root().join("corpus/boards/ecc83/ecc83-pp.kicad_pcb")
}

fn scenario_tl_path() -> PathBuf {
    workspace_root().join("tests/scenario/stage2_layout.tl")
}

fn scenario_mcp_path() -> PathBuf {
    workspace_root().join("tests/scenario/stage2_layout.mcp.json")
}

/// Strip board-instance fields (`at`, `uuid`, `net`) from a `(footprint ...)` s-expression so it
/// can be written as a standalone `.kicad_mod` file in a temporary `.pretty` library.
fn strip_footprint_for_mod(node: &Sexpr, mod_name: &str) -> Sexpr {
    fn clean_child(child: &Sexpr) -> Option<Sexpr> {
        let head = child.head()?;
        if matches!(head, "at" | "uuid" | "tstamp" | "net" | "path") {
            return None;
        }
        if head == "pad" {
            let items = child.as_list()?;
            let mut kept = Vec::with_capacity(items.len());
            for item in items {
                if matches!(item.head(), Some("net" | "uuid" | "tstamp")) {
                    continue;
                }
                kept.push(item.clone());
            }
            return Some(Sexpr::list(kept));
        }
        if let Some(items) = child.as_list() {
            let kept: Vec<Sexpr> = items
                .iter()
                .filter(|c| !matches!(c.head(), Some("uuid" | "tstamp")))
                .cloned()
                .collect();
            return Some(Sexpr::list(kept));
        }
        Some(child.clone())
    }

    let items = node.as_list().expect("footprint is a list");
    let mut out = Vec::with_capacity(items.len());
    out.push(Sexpr::atom("footprint"));
    out.push(Sexpr::string(mod_name));
    for item in &items[2..] {
        if let Some(c) = clean_child(item) {
            out.push(c);
        }
    }
    Sexpr::list(out)
}

/// Extract the footprints and netlist from the read-only corpus board `ecc83-pp.kicad_pcb` into
/// `dir` (`lib/Footprints.pretty/*.kicad_mod`, `fp-lib-table`, and `board.net`).
fn prepare_ecc83_inputs(dir: &Path) {
    let src = std::fs::read_to_string(corpus_ecc83_pcb()).expect("read corpus ecc83-pp.kicad_pcb");
    let root = ticad_sexpr::parse(&src).expect("parse ecc83-pp.kicad_pcb");

    let pretty_dir = dir.join("lib/Footprints.pretty");
    std::fs::create_dir_all(&pretty_dir).expect("create Footprints.pretty");
    std::fs::write(
        dir.join("fp-lib-table"),
        "(fp_lib_table\n  (version 7)\n  (lib (name \"Footprints\")(type \"KiCad\")(uri \"lib/Footprints.pretty\")(options \"\")(descr \"\"))\n)\n",
    )
    .expect("write fp-lib-table");

    let mut seen_mods = BTreeSet::new();
    let mut comps = Vec::new();
    let mut nets: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for fp in root.children("footprint") {
        let full_id = fp.arg(0).and_then(Sexpr::as_str).expect("footprint id");
        let mod_name = full_id.split(':').nth(1).unwrap_or(full_id);
        if seen_mods.insert(mod_name.to_string()) {
            let mod_sexpr = strip_footprint_for_mod(fp, mod_name);
            let mod_text = ticad_sexpr::to_kicad_string(&mod_sexpr, FormatMode::Normal);
            std::fs::write(pretty_dir.join(format!("{mod_name}.kicad_mod")), mod_text)
                .expect("write .kicad_mod");
        }

        let mut reference = String::new();
        let mut value = String::new();
        for prop in fp.children("property") {
            let key = prop.arg(0).and_then(Sexpr::as_str).unwrap_or("");
            let val = prop.arg(1).and_then(Sexpr::as_str).unwrap_or("");
            match key {
                "Reference" => reference = val.to_string(),
                "Value" => value = val.to_string(),
                _ => {}
            }
        }
        assert!(!reference.is_empty(), "footprint missing Reference");
        comps.push((reference.clone(), value, full_id.to_string()));

        for pad in fp.children("pad") {
            let pad_num = pad.arg(0).and_then(Sexpr::as_str).unwrap_or("");
            if let Some(net_node) = pad.child("net") {
                let net_name = net_node.arg(1).and_then(Sexpr::as_str).unwrap_or("");
                if !net_name.is_empty() {
                    nets.entry(net_name.to_string())
                        .or_default()
                        .push((reference.clone(), pad_num.to_string()));
                }
            }
        }
    }

    let mut net_text = String::from(
        "(export (version \"E\")\n  (design\n    (source \"ecc83-pp.sch\")\n    (date \"2026-12-11\")\n    (tool \"ticad stage2 scenario\")\n  )\n  (components\n",
    );
    for (i, (ref_des, val, fp_id)) in comps.iter().enumerate() {
        net_text.push_str(&format!(
            "    (comp (ref \"{ref_des}\") (value \"{val}\") (footprint \"{fp_id}\") (tstamps \"{:04}\"))\n",
            i + 1
        ));
    }
    net_text.push_str("  )\n  (nets\n");
    for (idx, (net_name, nodes)) in nets.iter().enumerate() {
        net_text.push_str(&format!("    (net (code {}) (name \"{net_name}\")\n", idx + 1));
        for (r, p) in nodes {
            net_text.push_str(&format!("      (node (ref \"{r}\") (pin \"{p}\"))\n"));
        }
        net_text.push_str("    )\n");
    }
    net_text.push_str("  )\n)\n");
    std::fs::write(dir.join("board.net"), net_text).expect("write board.net");
}

fn click_in_toolbox(kit: &mut UiTestKit, name: &str) {
    let toolbox = kit.regions().toolbox.expect("toolbox region");
    let node = kit
        .find_all_by_name(name)
        .into_iter()
        .find(|n| n.bounds.is_some_and(|b| toolbox.intersects(b)))
        .unwrap_or_else(|| panic!("missing '{name}' in toolbox {toolbox:?}"));
    let bounds = node.bounds.expect("toolbox button bounds");
    kit.click_pos(bounds.center());
    kit.step_frames(2);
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

fn position_view_via_ui(kit: &mut UiTestKit, target_center_mm: (f64, f64), target_nm_per_px: f64) {
    let rect = kit.regions().canvas.expect("canvas rect");
    let center = rect.center();
    kit.feed_event(egui::Event::PointerMoved(center));
    kit.step_frames(1);

    // Zoom via MouseWheel events until nm_per_px is within 25% of target_nm_per_px.
    for _ in 0..40 {
        let cur = kit.shell().state.editor.view.nm_per_px;
        if cur <= target_nm_per_px * 1.15 && cur >= target_nm_per_px * 0.85 {
            break;
        }
        let dy = if cur > target_nm_per_px { 1.0 } else { -1.0 };
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, dy),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frames(1);
    }

    // Pan via middle-mouse drag so view.center moves to target_center_mm.
    for _ in 0..3 {
        let cur_center = kit.shell().state.editor.view.center;
        let nm_per_px = kit.shell().state.editor.view.nm_per_px;
        let dx_px = ((cur_center.x as f64 - target_center_mm.0 * 1e6) / nm_per_px) as f32;
        let dy_px = ((cur_center.y as f64 - target_center_mm.1 * 1e6) / nm_per_px) as f32;
        if dx_px.abs() < 1.0 && dy_px.abs() < 1.0 {
            break;
        }
        let drag_dx = dx_px.clamp(-rect.width() * 0.4, rect.width() * 0.4);
        let drag_dy = dy_px.clamp(-rect.height() * 0.4, rect.height() * 0.4);
        let end = egui::pos2(center.x + drag_dx, center.y + drag_dy);
        kit.feed_events(vec![
            egui::Event::PointerMoved(center),
            egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Middle,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(end),
            egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        kit.step_frames(1);
    }
}

fn edit_layer_type_in_board_setup(kit: &mut UiTestKit, layer_name: &str, new_type: &str) {
    kit.click_by_name("Layers")
        .expect("select Layers page in Board Setup");
    kit.step_frames(3);
    let prefix = format!("{layer_name} |");
    let layer_node = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s == layer_name || s.starts_with(&prefix))
        })
        .unwrap_or_else(|| panic!("layer row '{layer_name}' not found in Board Setup"));
    let type_col = kit
        .find_by_name("Type")
        .expect("Type column header in Board Setup");
    let row_rect = layer_node.bounds.expect("layer row bounds");
    let col_rect = type_col.bounds.expect("Type column bounds");
    let cell_pos = egui::pos2(col_rect.center().x, row_rect.center().y);
    kit.click_pos(cell_pos);
    kit.step_frames(1);
    kit.feed_event(key_press(egui::Key::F2, egui::Modifiers::NONE));
    kit.step_frames(1);
    kit.feed_event(key_press(
        egui::Key::A,
        egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
    ));
    kit.feed_event(egui::Event::Text(new_type.to_owned()));
    kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
    kit.step_frames(2);
    assert_eq!(
        kit.shell().board_setup.pending_edit("layer.B.Cu.type"),
        Some(new_type),
        "Board Setup cell edit did not stage layer.B.Cu.type (col_rect={col_rect:?}, row_rect={row_rect:?}, page={})",
        kit.shell().board_setup.selected_page_id()
    );
    kit.click_by_name("Save").expect("click Save in Board Setup");
}

fn select_footprint_on_canvas(kit: &mut UiTestKit, sx: f64, sy: f64, ref_des: &str) {
    click_in_toolbox(kit, "Select");
    kit.click_pos(board_to_screen_pos(kit, sx, sy));
    kit.step_frames(2);
    if kit.shell().state.pick_menu.is_open() {
        let label = format!("Footprint {ref_des}");
        if let Some(node) = kit
            .widget_tree()
            .into_iter()
            .find(|n| n.name.as_deref().is_some_and(|s| s.contains(&label) || s == ref_des))
            && let Some(bounds) = node.bounds
        {
            kit.click_pos(bounds.center());
            kit.step_frames(2);
        }
    }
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

fn wait_for_echo_count(kit: &mut UiTestKit, target: usize) {
    let echo = echo_handle(kit);
    for _ in 0..400 {
        kit.step_frames(2);
        if echo.len() >= target {
            kit.settle();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for console_echo len >= {target} (got {})", echo.len());
}

fn wait_for_pending_eco(kit: &mut UiTestKit, expect_some: bool) {
    for _ in 0..300 {
        kit.step_frames(2);
        if kit.shell().state.handle.pending_eco().is_some() == expect_some {
            kit.settle();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for pending_eco == {expect_some}");
}

fn write_leg_meta(dir: &Path, drc_reply: &str, unrouted: usize, extra: serde_json::Value) {
    let meta = serde_json::json!({
        "drc_reply": drc_reply,
        "unrouted": unrouted,
        "extra": extra,
    });
    std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(&meta).unwrap())
        .expect("write meta.json");
}

fn run_gui_leg(dir: &Path) {
    let mut kit = UiTestKit::new(None, [1400, 900]).expect("UiTestKit starts on lavapipe");
    kit.shell().state.handle.query(|_| reseed());
    kit.render_initial();

    let echo = echo_handle(&kit);

    // 1. board.new via command line
    run_cmdline(&mut kit, "board.new path=board.kicad_pcb");
    wait_for_echo_count(&mut kit, 1);

    // Position view near (40, 30) mm via UI wheel zoom and middle-drag pan.
    position_view_via_ui(&mut kit, (40.0, 30.0), 125_000.0);

    // 2. Draw board outline via DrawTool activated from toolbox + Tool Options bar + canvas clicks
    click_in_toolbox(&mut kit, "Draw");
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("draw"));
    set_tool_option(&mut kit, "target", "graphic");
    set_tool_option(&mut kit, "shape", "rect");
    set_tool_option(&mut kit, "layer", "Edge.Cuts");
    kit.click_pos(board_to_screen_pos(&kit, 0.0, 0.0));
    kit.click_pos(board_to_screen_pos(&kit, 80.0, 60.0));
    wait_for_echo_count(&mut kit, 2);

    // 3. Set stack via Board Setup dialog widgets
    run_cmdline(&mut kit, "board.setup");
    kit.step_frames(6);
    assert!(kit.shell().board_setup.is_open());
    edit_layer_type_in_board_setup(&mut kit, "B.Cu", "mixed");
    wait_for_echo_count(&mut kit, 4);

    // 4. Netlist plan + accept via EcoReviewPanel
    kit.shell_mut().add_panel_with_default(
        Box::new(EcoReviewPanel::new()),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.step_frames(2);
    run_cmdline(&mut kit, "netlist.plan path=board.net libs=lib match_by_reference=true");
    wait_for_pending_eco(&mut kit, true);
    kit.click_by_name("Apply Changes").expect("click Apply Changes");
    wait_for_pending_eco(&mut kit, false);
    wait_for_echo_count(&mut kit, 6);

    // 5. Place footprints by selecting on canvas and moving with MoveTool from toolbox + rotation.
    position_view_via_ui(&mut kit, (80.0, 30.0), 250_000.0);
    let mut expected_echo = echo.len();
    let targets: &[(&str, f64, f64, u8)] = &[
        ("P5", 6.0, 6.0, 0),
        ("P6", 74.0, 6.0, 0),
        ("P7", 74.0, 54.0, 0),
        ("P8", 6.0, 54.0, 0),
        ("U1", 40.0, 30.0, 0),
        ("C1", 30.0, 14.0, 1),
        ("C2", 28.0, 44.0, 1),
        ("R1", 22.0, 26.0, 3),
        ("R2", 48.0, 12.0, 2),
        ("R3", 20.0, 44.0, 2),
        ("R4", 58.0, 34.0, 3),
        ("P1", 68.0, 24.0, 1),
        ("P2", 12.0, 32.0, 3),
        ("P3", 12.0, 16.0, 3),
        ("P4", 40.0, 50.0, 0),
    ];
    for &(ref_des, tx, ty, rots) in targets {
        let (uuid, sx, sy) = {
            let snap = kit.shell().state.snapshot.clone().unwrap();
            let fp = snap.board.footprints.iter().find(|f| f.reference == ref_des).unwrap();
            (fp.uuid.clone(), fp.pos.x as f64 / 1e6, fp.pos.y as f64 / 1e6)
        };
        select_footprint_on_canvas(&mut kit, sx, sy, ref_des);
        click_in_toolbox(&mut kit, "Move");
        assert_eq!(kit.shell().state.editor.active_tool_id(), Some("move"));
        kit.click_pos(board_to_screen_pos(&kit, sx, sy));
        kit.click_pos(board_to_screen_pos(&kit, tx, ty));
        expected_echo += 1;
        wait_for_echo_count(&mut kit, expected_echo);
        click_in_toolbox(&mut kit, "Select");

        if rots == 1 {
            run_cmdline(&mut kit, &format!("edit.rotate ccw items={uuid}"));
            expected_echo += 1;
            wait_for_echo_count(&mut kit, expected_echo);
        } else if rots == 2 {
            run_cmdline(&mut kit, &format!("edit.rotate ccw items={uuid}"));
            expected_echo += 1;
            wait_for_echo_count(&mut kit, expected_echo);
            run_cmdline(&mut kit, &format!("edit.rotate ccw items={uuid}"));
            expected_echo += 1;
            wait_for_echo_count(&mut kit, expected_echo);
        } else if rots == 3 {
            run_cmdline(&mut kit, &format!("edit.rotate cw items={uuid}"));
            expected_echo += 1;
            wait_for_echo_count(&mut kit, expected_echo);
        }
    }

    // Zoom back in on the board (40, 30) via UI wheel/drag for zone drawing and routing.
    position_view_via_ui(&mut kit, (40.0, 30.0), 125_000.0);

    // 6. Draw GND zone via DrawTool activated from toolbox + Tool Options bar + canvas clicks
    click_in_toolbox(&mut kit, "Draw");
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("draw"));
    set_tool_option(&mut kit, "target", "zone");
    set_tool_option(&mut kit, "shape", "rect");
    set_tool_option(&mut kit, "net", "GND");
    set_tool_option(&mut kit, "layers", "B.Cu");
    kit.click_pos(board_to_screen_pos(&kit, 1.0, 1.0));
    kit.click_pos(board_to_screen_pos(&kit, 79.0, 59.0));
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    // 7. Route every signal connection using interactive RouteTool activated from toolbox
    run_cmdline(&mut kit, "grid.add route 0.1");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);
    run_cmdline(&mut kit, "grid.set route");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);
    run_cmdline(&mut kit, "route.layer_pair sig F.Cu B.Cu");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);
    run_cmdline(&mut kit, "route.use_pair sig");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);
    run_cmdline(&mut kit, "route.mode walkaround");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    click_in_toolbox(&mut kit, "Route");
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("route"));

    enum RStep {
        Pt(f64, f64),
        Pad(&'static str),
        Via,
    }
    let routes_walkaround: &[(&str, &[RStep])] = &[
        ("P3.1", &[RStep::Pt(18.0, 14.0), RStep::Pad("C1.1")]),
        ("C1.1", &[RStep::Pt(36.5, 20.0), RStep::Pad("U1.6")]),
        ("P2.1", &[RStep::Pt(16.0, 32.0), RStep::Pt(16.0, 44.0), RStep::Pad("R3.1")]),
        ("R3.1", &[RStep::Pad("C2.1")]),
        ("C2.2", &[RStep::Pt(28.0, 34.0), RStep::Pad("R1.2")]),
        ("R1.2", &[RStep::Pt(28.0, 31.8), RStep::Pad("U1.8")]),
        ("U1.2", &[RStep::Pt(52.0, 34.0), RStep::Via, RStep::Pad("R4.1")]),
        ("R4.1", &[RStep::Pt(63.0, 34.0), RStep::Pt(63.0, 19.0), RStep::Pad("P1.2")]),
    ];
    let routes_shove: &[(&str, &[RStep])] = &[
        ("P4.1", &[RStep::Pt(36.5, 42.0), RStep::Pad("U1.9")]),
        ("P4.2", &[RStep::Pt(50.0, 45.0), RStep::Via, RStep::Pt(50.0, 25.0), RStep::Pad("U1.4")]),
        ("U1.4", &[RStep::Pad("U1.5")]),
        ("R1.1", &[RStep::Pt(28.0, 28.0), RStep::Pad("U1.7")]),
        ("U1.7", &[RStep::Pt(38.0, 28.0), RStep::Via, RStep::Pt(41.0, 34.8), RStep::Pad("U1.1")]),
        ("R2.1", &[RStep::Pt(45.6, 20.0), RStep::Pad("U1.3")]),
    ];

    fn find_pad_mm(kit: &UiTestKit, pad_ref: &str) -> (f64, f64) {
        let (r, p) = pad_ref.split_once('.').unwrap();
        let snap = kit.shell().state.snapshot.as_ref().unwrap();
        let fp = snap.board.footprints.iter().find(|f| f.reference == r).unwrap();
        let pad = fp.pads.iter().find(|pd| pd.number == p).unwrap();
        (pad.pos.x as f64 / 1e6, pad.pos.y as f64 / 1e6)
    }

    fn run_route_batch(kit: &mut UiTestKit, expected_echo: &mut usize, batch: &[(&str, &[RStep])]) {
        for &(start_pad, steps) in batch {
            let (sx, sy) = find_pad_mm(kit, start_pad);
            kit.click_pos(board_to_screen_pos(kit, sx, sy));
            *expected_echo += 1;
            wait_for_echo_count(kit, *expected_echo);
            for step in steps {
                match *step {
                    RStep::Pt(x, y) => {
                        kit.click_pos(board_to_screen_pos(kit, x, y));
                        *expected_echo += 1;
                        wait_for_echo_count(kit, *expected_echo);
                    }
                    RStep::Pad(pad_ref) => {
                        let (x, y) = find_pad_mm(kit, pad_ref);
                        kit.click_pos(board_to_screen_pos(kit, x, y));
                        *expected_echo += 1;
                        wait_for_echo_count(kit, *expected_echo);
                    }
                    RStep::Via => {
                        kit.feed_event(key_press(egui::Key::V, egui::Modifiers::NONE));
                        *expected_echo += 1;
                        wait_for_echo_count(kit, *expected_echo);
                    }
                }
            }
            kit.feed_event(key_press(egui::Key::Enter, egui::Modifiers::NONE));
            *expected_echo += 1;
            wait_for_echo_count(kit, *expected_echo);
        }
    }

    run_route_batch(&mut kit, &mut expected_echo, routes_walkaround);
    kit.feed_event(key_press(egui::Key::W, egui::Modifiers::NONE));
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);
    run_route_batch(&mut kit, &mut expected_echo, routes_shove);
    click_in_toolbox(&mut kit, "Select");

    // 8. Fill zones via B hotkey
    kit.feed_event(key_press(egui::Key::B, egui::Modifiers::NONE));
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    // 9. Run DRC
    run_cmdline(&mut kit, "check.drc");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    // 10. Export fabrication files
    run_cmdline(&mut kit, "fab.export fab");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    // 11. Save board
    run_cmdline(&mut kit, "board.save path=board.kicad_pcb");
    expected_echo += 1;
    wait_for_echo_count(&mut kit, expected_echo);

    // Wait for background DRC job reply to land in shell.state.log.
    for _ in 0..300 {
        kit.step_frames(2);
        if kit.shell().state.log.iter().any(|l| l.starts_with("DRC ")) {
            kit.settle();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let drc_reply = kit
        .shell()
        .state
        .log
        .iter()
        .rfind(|l| l.starts_with("DRC "))
        .cloned()
        .unwrap_or_default();
    let unrouted = kit
        .shell()
        .state
        .handle
        .query(|e| e.connectivity().map(|c| c.ratsnest.len()).unwrap_or(usize::MAX))
        .unwrap_or(usize::MAX);

    let echo_lines: Vec<String> = echo
        .entries()
        .into_iter()
        .map(|e| {
            assert!(!e.is_error, "GUI command failed: {} -> {}", e.long_line, e.reply_text);
            e.long_line
        })
        .collect();

    let latency_report = kit.shell().latency.report();
    let adapter_kind = format!("{:?}", kit.adapter_kind());
    let adapter_name = kit.adapter_name().to_string();

    write_leg_meta(
        dir,
        &drc_reply,
        unrouted,
        serde_json::json!({
            "echo_lines": echo_lines,
            "latency_events": latency_report.events,
            "latency_dropped": latency_report.dropped,
            "latency_max_ns": latency_report.max_ns,
            "adapter_kind": adapter_kind,
            "adapter_name": adapter_name,
        }),
    );
}

fn run_tl_leg(dir: &Path) {
    reseed();
    let reg = Arc::new(ticad_edit::commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(reg);
    let script = std::fs::read_to_string(scenario_tl_path()).expect("read stage2_layout.tl");
    let res = ticad_dsl::exec_script(&mut e, &script, false);
    let mut drc_reply = String::new();
    for r in &res {
        assert!(!r.reply.is_error, "tl refused '{}': {}", r.line, r.reply.text);
        if r.line.starts_with("check.drc") {
            drc_reply = r.reply.text.clone();
        }
    }
    let unrouted = e.connectivity().map(|c| c.ratsnest.len()).unwrap_or(usize::MAX);
    write_leg_meta(dir, &drc_reply, unrouted, serde_json::json!({}));
}

fn run_mcp_leg(dir: &Path) {
    let reg = Arc::new(ticad_edit::commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    let handle = ticad_mcp::spawn_engine(e);
    handle.query(|_| reseed());
    let server = TicadServer::shared(handle.clone());

    let raw = std::fs::read_to_string(scenario_mcp_path()).expect("read stage2_layout.mcp.json");
    let calls: Vec<serde_json::Value> = serde_json::from_str(&raw).expect("parse mcp json");
    let mut drc_reply = String::new();
    for call in &calls {
        let name = call["tool"].as_str().expect("tool name");
        let args = call["arguments"].as_object().cloned();
        let result = server.call_generated(name, args.as_ref()).unwrap_or_else(|| {
            ticad_mcp::generated::call(&reg, &handle, name, args.as_ref())
                .unwrap_or_else(|| panic!("no MCP tool {name}"))
        });
        let v = serde_json::to_value(&result).expect("tool result serialises");
        assert!(!v["isError"].as_bool().unwrap_or(false), "MCP refused '{name}': {v}");
        let text = v["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["type"] == "text")
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if name == "drc" {
            drc_reply = text;
        }
    }
    let unrouted = handle
        .query(|e| e.connectivity().map(|c| c.ratsnest.len()).unwrap_or(usize::MAX))
        .unwrap_or(usize::MAX);
    write_leg_meta(dir, &drc_reply, unrouted, serde_json::json!({}));
}

struct LegOutput {
    files: BTreeMap<String, Vec<u8>>,
    drc_reply: String,
    unrouted: usize,
    extra: serde_json::Value,
}

struct ScenarioOutcome {
    gui: LegOutput,
    tl: LegOutput,
    mcp: LegOutput,
    kicad_errors: Vec<String>,
    kicad_unconnected: Vec<String>,
}

struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("leg directory readable") {
            let path = entry.expect("directory entry").path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".ticad-history"))
            {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .expect("under leg dir")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&path).expect("file readable"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn run_leg_child(exe: &Path, leg: &str, dir: &Path) -> Result<LegOutput, String> {
    prepare_ecc83_inputs(dir);
    let out = Command::new(exe)
        .args(["--exact", "stage2_layout_child", "--nocapture", "--test-threads=1"])
        .env(LEG_ENV, leg)
        .env(DIR_ENV, dir)
        .output()
        .map_err(|e| format!("run child leg {leg}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "leg {leg} failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let meta_str = std::fs::read_to_string(dir.join("meta.json"))
        .map_err(|e| format!("read meta.json for {leg}: {e}"))?;
    let meta: serde_json::Value =
        serde_json::from_str(&meta_str).map_err(|e| format!("parse meta.json for {leg}: {e}"))?;
    Ok(LegOutput {
        files: tree(dir),
        drc_reply: meta["drc_reply"].as_str().unwrap_or("").to_string(),
        unrouted: meta["unrouted"].as_u64().unwrap_or(u64::MAX) as usize,
        extra: meta["extra"].clone(),
    })
}

fn run_scenario_once() -> Result<ScenarioOutcome, String> {
    static N: AtomicUsize = AtomicUsize::new(0);
    let root = ScratchDir(std::env::temp_dir().join(format!(
        "ticad_stage2_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )));
    std::fs::create_dir_all(&root.0).map_err(|e| format!("create scratch dir: {e}"))?;
    let exe = std::env::current_exe().map_err(|e| format!("test binary: {e}"))?;

    let gui_dir = root.0.join("gui");
    let tl_dir = root.0.join("tl");
    let mcp_dir = root.0.join("mcp");
    std::fs::create_dir_all(&gui_dir).map_err(|e| format!("create gui dir: {e}"))?;
    std::fs::create_dir_all(&tl_dir).map_err(|e| format!("create tl dir: {e}"))?;
    std::fs::create_dir_all(&mcp_dir).map_err(|e| format!("create mcp dir: {e}"))?;

    let gui = run_leg_child(&exe, "gui", &gui_dir)?;
    let tl = run_leg_child(&exe, "tl", &tl_dir)?;
    let mcp = run_leg_child(&exe, "mcp", &mcp_dir)?;

    // Run kicad-cli DRC on the saved board in tl_dir.
    let drc_out = root.0.join("kicad-drc.json");
    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--units", "mm", "-o"])
        .arg(&drc_out)
        .arg(tl_dir.join("board.kicad_pcb"))
        .status()
        .map_err(|e| format!("run kicad-cli: {e}"))?;
    if !status.success() {
        return Err(format!("kicad-cli pcb drc failed with status {status}"));
    }
    let drc_text = std::fs::read_to_string(&drc_out)
        .map_err(|e| format!("read kicad drc: {e}"))?;
    let drc_json: serde_json::Value =
        serde_json::from_str(&drc_text).map_err(|e| format!("parse kicad drc json: {e}"))?;
    let kicad_errors = drc_json["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["severity"] == "error")
        .map(|v| format!("{}: {}", v["type"], v["description"]))
        .collect();
    let kicad_unconnected = drc_json["unconnected_items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|u| u["description"].as_str().unwrap_or("").to_string())
        .collect();

    Ok(ScenarioOutcome {
        gui,
        tl,
        mcp,
        kicad_errors,
        kicad_unconnected,
    })
}

fn scenario_outcome() -> &'static ScenarioOutcome {
    static OUTCOME: OnceLock<Result<ScenarioOutcome, String>> = OnceLock::new();
    match OUTCOME.get_or_init(run_scenario_once) {
        Ok(out) => out,
        Err(msg) => panic!("{msg}"),
    }
}

#[test]
fn stage2_layout_child() {
    let Some(leg) = std::env::var_os(LEG_ENV) else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os(DIR_ENV).expect("leg dir"));
    std::env::set_current_dir(&dir).expect("chdir to leg dir");
    ticad_engine::set_default_threads(1);
    match leg.to_string_lossy().as_ref() {
        "gui" => run_gui_leg(&dir),
        "tl" => run_tl_leg(&dir),
        "mcp" => run_mcp_leg(&dir),
        other => panic!("unknown leg {other}"),
    }
}

#[test]
fn scenario_gui_tl_and_mcp_give_identical_boards() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let out = scenario_outcome();

    // Console echo of the GUI run must equal stage2_layout.tl line for line (UIG-066).
    let expected_tl: Vec<String> = std::fs::read_to_string(scenario_tl_path())
        .expect("read stage2_layout.tl")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let gui_echo: Vec<String> = out.gui.extra["echo_lines"]
        .as_array()
        .expect("echo_lines")
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        gui_echo, expected_tl,
        "GUI console echo must equal tests/scenario/stage2_layout.tl line for line"
    );

    for key in ["board.kicad_pcb", "board.kicad_pro", "board.kicad_dru"] {
        assert_eq!(
            out.gui.files.get(key),
            out.tl.files.get(key),
            "gui vs tl differs in {key}"
        );
        assert_eq!(
            out.tl.files.get(key),
            out.mcp.files.get(key),
            "tl vs mcp differs in {key}"
        );
    }
}

#[test]
fn scenario_board_has_0_unrouted_and_0_drc_errors() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let out = scenario_outcome();
    for (name, leg) in [("gui", &out.gui), ("tl", &out.tl), ("mcp", &out.mcp)] {
        assert_eq!(leg.unrouted, 0, "{name}: expected 0 unrouted connections");
        assert!(
            leg.drc_reply.starts_with("DRC 0 violations"),
            "{name}: expected 0 DRC violations, got: {}",
            leg.drc_reply
        );
    }
}

#[test]
fn scenario_board_passes_kicad_drc() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let out = scenario_outcome();
    assert!(
        out.kicad_errors.is_empty(),
        "kicad-cli reported DRC errors: {:?}",
        out.kicad_errors
    );
    assert!(
        out.kicad_unconnected.is_empty(),
        "kicad-cli reported unconnected items: {:?}",
        out.kicad_unconnected
    );
}

#[test]
fn scenario_fab_outputs_identical_three_ways() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let out = scenario_outcome();
    let fab_keys = |files: &BTreeMap<String, Vec<u8>>| -> BTreeMap<String, Vec<u8>> {
        files
            .iter()
            .filter(|(k, _)| k.starts_with("fab/"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let gui_fab = fab_keys(&out.gui.files);
    let tl_fab = fab_keys(&out.tl.files);
    let mcp_fab = fab_keys(&out.mcp.files);
    assert!(!gui_fab.is_empty(), "expected non-empty fab/ outputs");
    assert_eq!(gui_fab, tl_fab, "gui fab outputs differ from tl");
    assert_eq!(tl_fab, mcp_fab, "tl fab outputs differ from mcp");
}

#[test]
fn scenario_gui_run_stays_within_input_latency_budget() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let out = scenario_outcome();
    let events = out.gui.extra["latency_events"].as_u64().unwrap_or(0);
    let dropped = out.gui.extra["latency_dropped"].as_u64().unwrap_or(u64::MAX);
    let max_ns = out.gui.extra["latency_max_ns"].as_u64().unwrap_or(u64::MAX);
    let kind = out.gui.extra["adapter_kind"].as_str().unwrap_or("Unknown");
    let adapter = out.gui.extra["adapter_name"].as_str().unwrap_or("unknown");

    println!(
        "stage2_layout GUI latency: adapter={adapter} ({kind}) | events={events} | dropped={dropped} | max={:.3} ms",
        max_ns as f64 / 1e6
    );

    assert!(events > 0, "latency probe must record GUI input events");
    assert_eq!(dropped, 0, "latency probe must not drop input events");
    if kind != "Software" {
        assert!(
            max_ns <= 5_000_000,
            "GUI max input-to-present latency {:.3} ms exceeds 5.000 ms budget (UIG-106)",
            max_ns as f64 / 1e6
        );
    }
}

#[test]
fn stage2_layout_gui_uses_real_ui_paths() {
    if std::env::var_os(LEG_ENV).is_some() {
        return;
    }
    let src = std::fs::read_to_string(workspace_root().join("tests/scenario/stage2_layout.rs"))
        .expect("read stage2_layout.rs");
    for forbidden in [
        concat!("impl ", "Tool for"),
        concat!("editor.", "push_tool"),
        concat!("stage_", "edit("),
        concat!("view.", "center ="),
        concat!("view.", "nm_per_px ="),
        concat!("Input::", "Value"),
    ] {
        assert!(
            !src.contains(forbidden),
            "stage2_layout.rs must not contain shortcut '{forbidden}'"
        );
    }
    let out = scenario_outcome();
    assert_eq!(out.gui.unrouted, 0);
    assert!(out.gui.drc_reply.starts_with("DRC 0 violations"));
}
