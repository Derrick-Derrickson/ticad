//! Acceptance tests for T2.159: Violation stepping, severity and rule link
//! (`REQ_RUL_157`, `REQ_RUL_164`, `REQ_RUL_165`, `ARCH_UI_017`).

mod common;

use std::time::Duration;

use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey};
use ticad_edit::violation_view::{ViolationRow, ViolationSource};
use ticad_engine::command::Params;
use ticad_model::units::{Point, Rect};
use ticad_model::LayerId;
use ticad_ui::panels::violations::{ViolationsGroupMode, ViolationsPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::AccessibleNode;

struct TempDirBoard {
    dir: std::path::PathBuf,
}

impl TempDirBoard {
    fn open_in(kit: &mut ticad_ui::testkit::UiTestKit, tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pcb = dir.join("board.kicad_pcb");
        let cmd = format!("board.new path=\"{}\"", pcb.display());
        let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd)
            .expect("exec board.new");
        assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
        wait_for_board_ready(kit);
        Self { dir }
    }
}

impl Drop for TempDirBoard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn click_node(kit: &mut ticad_ui::testkit::UiTestKit, node: &AccessibleNode) {
    let pos = node.bounds.expect("node must have bounds").center();
    kit.click_pos(pos);
    kit.settle();
}

struct ScriptedViolationSource {
    rows: Vec<ViolationRow>,
}

impl ViolationSource for ScriptedViolationSource {
    fn violations(&self, _snapshot: &Snapshot) -> Vec<ViolationRow> {
        self.rows.clone()
    }
}

fn make_row(
    kind: &str,
    rule: &str,
    severity: Severity,
    objects: Vec<&str>,
    object_uuids: Vec<&str>,
    pos: Point,
) -> ViolationRow {
    let key = ViolationKey {
        check: Box::leak(kind.to_owned().into_boxed_str()),
        item_uuids: object_uuids.iter().map(|s| (*s).to_owned()).collect(),
        layer: Some(LayerId::F_CU),
    };
    let selection_id = format!("marker:{key}");
    ViolationRow {
        key,
        selection_id,
        kind: kind.to_owned(),
        rule: rule.to_owned(),
        severity,
        objects: objects.into_iter().map(str::to_owned).collect(),
        object_uuids: object_uuids.into_iter().map(str::to_owned).collect(),
        location: pos,
        layer: Some(LayerId::F_CU),
        waived: false,
        bounds: vec![Rect::from_points(pos, pos)],
        required: Some(200_000),
        actual: Some(150_000),
    }
}

fn open_violations_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
}

fn wait_for_node(kit: &mut ticad_ui::testkit::UiTestKit, expected: &str) -> AccessibleNode {
    for _ in 0..80 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let nodes = kit.widget_tree();
        if let Some(node) = nodes
            .into_iter()
            .find(|n| n.name.as_deref().is_some_and(|s| s.contains(expected)) && n.bounds.is_some())
        {
            return node;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    panic!("timed out waiting for '{expected}'; visible names: {names:?}");
}

fn wait_for_no_node(kit: &mut ticad_ui::testkit::UiTestKit, unexpected: &str) {
    for _ in 0..80 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let found = kit
            .widget_tree()
            .into_iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains(unexpected)));
        if !found {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for '{unexpected}' to disappear");
}

fn wait_for_board_ready(kit: &mut ticad_ui::testkit::UiTestKit) {
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell_mut().state.snapshot.is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for board snapshot");
}

fn right_click_node(kit: &mut ticad_ui::testkit::UiTestKit, node: &AccessibleNode) {
    let bounds = node.bounds.expect("node must have bounds");
    let pos = bounds.center();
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

// req: REQ_RUL_157
#[test]
fn req_rul_157_next_and_previous_violation_from_canvas_and_panel() {
    let mut kit = common::start_shell([1280, 800]);
    let _board = TempDirBoard::open_in(&mut kit, "t2159_nav");

    let scripted = ScriptedViolationSource {
        rows: vec![
            make_row(
                "clearance",
                "Clearance",
                Severity::Error,
                vec!["U1 pad 1"],
                vec!["u-nav-1"],
                Point::mm(10.0, 10.0),
            ),
            make_row(
                "track_width",
                "MinTrackWidth",
                Severity::Warning,
                vec!["track F.Cu"],
                vec!["u-nav-2"],
                Point::mm(40.0, 20.0),
            ),
            make_row(
                "silk_overlap",
                "SilkOverPad",
                Severity::Error,
                vec!["R1 silk"],
                vec!["u-nav-3"],
                Point::mm(70.0, 30.0),
            ),
        ],
    };

    let mut panel = ViolationsPanel::with_source(Box::new(scripted));
    panel.set_group_mode(ViolationsGroupMode::None);
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, "U1 pad 1");

    // Step forward from canvas via `drc.next` in the panel's order.
    kit.shell_mut()
        .state
        .send_command("drc.next", Params::new());
    kit.settle();
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-1"),
        "first drc.next must select the first violation in panel order"
    );

    kit.shell_mut()
        .state
        .send_command("drc.next", Params::new());
    kit.settle();
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-2"),
        "second drc.next must select the second violation"
    );

    kit.shell_mut()
        .state
        .send_command("drc.next", Params::new());
    kit.settle();
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-3"),
        "third drc.next must select the third violation"
    );

    // Stepping past the last violation wraps to the first and reports wrapping.
    kit.shell_mut()
        .state
        .send_command("drc.next", Params::new());
    kit.settle();
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-1"),
        "drc.next past the end must wrap to the first violation"
    );
    let last_log = kit.shell_mut().state.log.last().cloned().unwrap_or_default();
    assert!(
        last_log.to_ascii_lowercase().contains("wrapped"),
        "wrapping forward must say so in the log/status, got: {last_log:?}"
    );

    // Stepping backward from the first violation wraps to the last and reports wrapping.
    kit.shell_mut()
        .state
        .send_command("drc.prev", Params::new());
    kit.settle();
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-3"),
        "drc.prev from the first violation must wrap to the last violation"
    );
    let last_log = kit.shell_mut().state.log.last().cloned().unwrap_or_default();
    assert!(
        last_log.to_ascii_lowercase().contains("wrapped"),
        "wrapping backward must say so in the log/status, got: {last_log:?}"
    );

    // Step from the Violations panel controls (Previous / Next buttons).
    let prev_btn = wait_for_node(&mut kit, "Previous Violation");
    click_node(&mut kit, &prev_btn);
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-2"),
        "panel Previous button must step to the previous violation"
    );

    let next_btn = wait_for_node(&mut kit, "Next Violation");
    click_node(&mut kit, &next_btn);
    assert!(
        kit.shell_mut().state.editor.selection.contains("u-nav-3"),
        "panel Next button must step to the next violation"
    );
}

// req: REQ_RUL_164
#[test]
fn req_rul_164_set_severity_from_context_menu() {
    let mut kit = common::start_shell([1280, 800]);
    let _board = TempDirBoard::open_in(&mut kit, "t2159_sev");

    let scripted = ScriptedViolationSource {
        rows: vec![
            make_row(
                "clearance",
                "Clearance",
                Severity::Error,
                vec!["U1 pad 1"],
                vec!["u-sev-1"],
                Point::mm(10.0, 10.0),
            ),
            make_row(
                "track_width",
                "MinTrackWidth",
                Severity::Error,
                vec!["track F.Cu"],
                vec!["u-sev-2"],
                Point::mm(30.0, 30.0),
            ),
        ],
    };

    let mut panel = ViolationsPanel::with_source(Box::new(scripted));
    panel.set_group_mode(ViolationsGroupMode::Severity);
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, "Error (2)");

    // Right-click the Track Width row and set its severity to Warning.
    let row_node = wait_for_node(&mut kit, "Track Width | MinTrackWidth");
    right_click_node(&mut kit, &row_node);
    let warn_item = wait_for_node(&mut kit, "Set Severity: Warning");
    click_node(&mut kit, &warn_item);

    // Wait for the design-rule commit to land and the panel to regroup.
    wait_for_node(&mut kit, "Error (1)");
    wait_for_node(&mut kit, "Warning (1)");

    let snap = kit.shell_mut().state.snapshot.clone().expect("snapshot");
    assert_eq!(
        snap.board.rules.rule_severities.get("track_width").map(String::as_str),
        Some("warning"),
        "check.severity commit must persist warning in board.rules.rule_severities"
    );

    // Right-click again and set severity to Ignore -> hides the row.
    let row_node = wait_for_node(&mut kit, "Track Width | MinTrackWidth");
    right_click_node(&mut kit, &row_node);
    let ignore_item = wait_for_node(&mut kit, "Set Severity: Ignore");
    click_node(&mut kit, &ignore_item);

    wait_for_no_node(&mut kit, "Track Width | MinTrackWidth");
    wait_for_no_node(&mut kit, "Warning (1)");

    let snap = kit.shell_mut().state.snapshot.clone().expect("snapshot");
    assert_eq!(
        snap.board.rules.rule_severities.get("track_width").map(String::as_str),
        Some("ignore"),
        "check.severity commit must persist ignore in board.rules.rule_severities"
    );

    // Severity change is an undoable design-rule commit.
    kit.shell_mut()
        .state
        .send_command("edit.undo", Params::new());
    wait_for_node(&mut kit, "Track Width | MinTrackWidth");
    wait_for_node(&mut kit, "Warning (1)");
}

// req: REQ_RUL_165
#[test]
fn req_rul_165_open_producing_rule() {
    let mut kit = common::start_shell([1280, 800]);
    let _board = TempDirBoard::open_in(&mut kit, "t2159_rule");

    // Add a custom design rule on the board.
    let custom = "(version 1)\n(rule HV_Clearance (constraint clearance (min 0.5mm)))";
    kit.shell_mut().state.send_command(
        "setup.set",
        Params::new()
            .text("key", "rules.custom_text")
            .text("value", custom),
    );
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit
            .shell_mut()
            .state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.board.custom_rules.contains("HV_Clearance"))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let scripted = ScriptedViolationSource {
        rows: vec![make_row(
            "clearance",
            "HV_Clearance",
            Severity::Error,
            vec!["U1 pad 1"],
            vec!["u-rule-1"],
            Point::mm(15.0, 15.0),
        )],
    };

    let panel = ViolationsPanel::with_source(Box::new(scripted));
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);

    let row_node = wait_for_node(&mut kit, "U1 pad 1");
    right_click_node(&mut kit, &row_node);
    let open_rule_item = wait_for_node(&mut kit, "Open Rule");
    click_node(&mut kit, &open_rule_item);

    assert!(
        kit.shell_mut().board_setup.is_open(),
        "Open Rule must open Board Setup"
    );
    assert_eq!(
        kit.shell_mut().board_setup.selected_page_id(),
        "design_rules",
        "Open Rule must open Board Setup at the design_rules page"
    );
    assert_eq!(
        kit.shell_mut().board_setup.focused_rule(),
        Some("HV_Clearance"),
        "Open Rule must focus the producing rule in Board Setup"
    );
}

// req: REQ_BRD_183
#[test]
fn req_brd_183_activating_a_library_mismatch_opens_the_difference_list() {
    let mut kit = common::start_shell([1280, 800]);
    let board = TempDirBoard::open_in(&mut kit, "t3098_marker");

    // A footprint whose pad is 0.4 mm wider than in its library.
    let uuid = "00000000-0000-0000-0000-000000000101";
    let pretty = board.dir.join("MarkerLib.pretty");
    std::fs::create_dir_all(&pretty).expect("library dir");
    std::fs::write(
        pretty.join("P.kicad_mod"),
        r#"(footprint "P" (layer "F.Cu") (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu")))"#,
    )
    .expect("library item");
    let pcb = board.dir.join("marker.kicad_pcb");
    std::fs::write(
        &pcb,
        format!(
            r#"(kicad_pcb (version 20241229) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (footprint "MarkerLib:P" (layer "F.Cu") (uuid "{uuid}") (at 10 10)
    (property "Reference" "U7" (at 0 -1 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1.4 1) (layers "F.Cu"))))
"#
        ),
    )
    .expect("board file");
    let opened = ticad_dsl::exec_line(
        &mut &kit.shell_mut().state.handle,
        &format!("board.open path=\"{}\"", pcb.display()),
    )
    .expect("exec board.open");
    assert!(!opened.reply.is_error, "board.open failed: {}", opened.reply.text);
    for _ in 0..100 {
        kit.shell_mut().state.poll_changes();
        let loaded = |s: &std::sync::Arc<Snapshot>| !s.board.footprints.is_empty();
        if kit.shell_mut().state.snapshot.as_ref().is_some_and(loaded) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let scripted = ScriptedViolationSource {
        rows: vec![make_row(
            "lib_footprint_mismatch",
            "footprint U7 differs from library",
            Severity::Warning,
            vec!["U7 footprint"],
            vec![uuid],
            Point::mm(10.0, 10.0),
        )],
    };
    let mut panel = ViolationsPanel::with_source(Box::new(scripted));
    panel.set_group_mode(ViolationsGroupMode::None);
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);
    let row = wait_for_node(&mut kit, "U7 footprint");

    // Selecting the row lists nothing; activating it does.
    click_node(&mut kit, &row);
    assert!(!kit.shell_mut().state.log.iter().any(|l| l.contains("compared footprints")));
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }

    let listed = "pad 1\tsize\t1 x 1 mm\t1.4 x 1 mm";
    for _ in 0..100 {
        kit.settle();
        kit.shell_mut().state.poll_changes();
        if kit.shell_mut().state.log.iter().any(|l| l.contains(listed)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let log = kit.shell_mut().state.log.join("\n");
    assert!(log.contains(listed), "no difference list: {log}");
    assert!(
        kit.shell_mut().workspace.is_panel_visible(ticad_ui::panels::console::PANEL_ID),
        "the console shows the list"
    );
}
