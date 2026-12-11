//! Acceptance tests for T2.156: Violations panel
//! (`REQ_RUL_154`, `REQ_RUL_155`, `ARCH_UI_017`, `UIG-061`, `UIG-089`, `UIG-101`, `UIG-103`).

mod common;

use std::time::Duration;

use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey};
use ticad_edit::violation_view::{
    SnapshotViolationSource, ViolationRow, ViolationSource,
};
use ticad_model::units::{Point, Rect};
use ticad_model::LayerId;
use ticad_ui::panels::violations::{ViolationsGroupMode, ViolationsPanel, PANEL_ID};
use ticad_ui::panels::{DockEdge, Panel};
use ticad_ui::testkit::AccessibleNode;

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
    waived: bool,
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
        waived,
        bounds: vec![Rect::from_points(pos, pos)],
        required: Some(200_000),
        actual: Some(150_000),
    }
}

fn open_violations_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Violations panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Violations panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
}

fn wait_for_node(kit: &mut ticad_ui::testkit::UiTestKit, expected: &str) -> AccessibleNode {
    for _ in 0..60 {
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
    panic!("timed out waiting for '{expected}' in Violations panel; visible names: {names:?}");
}

fn row_nodes(kit: &ticad_ui::testkit::UiTestKit) -> Vec<AccessibleNode> {
    let mut rows: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some()
        })
        .collect();
    rows.sort_by(|a, b| {
        a.bounds
            .unwrap()
            .min
            .y
            .total_cmp(&b.bounds.unwrap().min.y)
    });
    rows
}

// req: REQ_RUL_154
#[test]
fn req_rul_154_violations_grouped_by_type_and_rule_filtered_by_severity() {
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    let scripted = ScriptedViolationSource {
        rows: vec![
            make_row(
                "clearance",
                "Clearance",
                Severity::Error,
                vec!["R1 pad 1", "C1 pad 2"],
                vec!["u-err-1", "u-err-2"],
                Point::mm(10.0, 20.0),
                false,
            ),
            make_row(
                "clearance",
                "HighVoltage",
                Severity::Error,
                vec!["U1 pad 3", "U1 pad 4"],
                vec!["u-err-3", "u-err-4"],
                Point::mm(15.0, 25.0),
                false,
            ),
            make_row(
                "track_width",
                "MinTrackWidth",
                Severity::Warning,
                vec!["track F.Cu"],
                vec!["u-warn-1"],
                Point::mm(30.0, 40.0),
                false,
            ),
            make_row(
                "silk_overlap",
                "SilkOverPad",
                Severity::Ignore,
                vec!["R2 silk"],
                vec!["u-ign-1"],
                Point::mm(50.0, 60.0),
                false,
            ),
        ],
    };

    let custom_panel = ViolationsPanel::with_source(Box::new(scripted));
    assert_eq!(custom_panel.id(), PANEL_ID);
    assert_eq!(*custom_panel.group_mode(), ViolationsGroupMode::TypeAndRule);

    kit.shell_mut()
        .add_panel_with_default(Box::new(custom_panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);

    // Default grouping is TypeAndRule: we should see group headers for both type+rule combinations
    // and rows with severity glyphs + text.
    wait_for_node(&mut kit, "clearance");
    let visible_names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        visible_names
            .iter()
            .any(|n| n.contains("clearance") && n.contains("Clearance")),
        "expected group for clearance + Clearance; got {visible_names:?}"
    );
    assert!(
        visible_names
            .iter()
            .any(|n| n.contains("clearance") && n.contains("HighVoltage")),
        "expected group for clearance + HighVoltage; got {visible_names:?}"
    );
    assert!(
        visible_names
            .iter()
            .any(|n| n.contains("track_width") && n.contains("MinTrackWidth")),
        "expected group for track_width + MinTrackWidth; got {visible_names:?}"
    );
    assert_eq!(
        row_nodes(&kit).len(),
        4,
        "all 4 violations should be visible initially"
    );

    // Filter out Warnings and Ignored so only Errors remain.
    let warn_btn = wait_for_node(&mut kit, "Warnings");
    let warn_center = warn_btn.bounds.unwrap().center();
    kit.click_pos(warn_center);
    kit.settle();

    let ign_btn = wait_for_node(&mut kit, "Ignored");
    let ign_center = ign_btn.bounds.unwrap().center();
    kit.click_pos(ign_center);
    kit.settle();

    let rows_after = row_nodes(&kit);
    assert_eq!(
        rows_after.len(),
        2,
        "only the 2 Error violations should remain when Warnings and Ignored are filtered out"
    );
    for r in &rows_after {
        let name = r.name.as_deref().unwrap_or("");
        assert!(
            name.contains("Error"),
            "filtered row must be Error severity, got {name}"
        );
    }

    // Also verify empty placeholder (UIG-103) when all severities are filtered out.
    let err_btn = wait_for_node(&mut kit, "Errors");
    kit.click_pos(err_btn.bounds.unwrap().center());
    kit.settle();
    assert_eq!(row_nodes(&kit).len(), 0);
}

// req: REQ_RUL_155
#[test]
fn req_rul_155_select_violation_zooms_and_highlights() {
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    // Run DRC on the corpus board so real DRC violations are published to the snapshot.
    let reply = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "check.drc")
        .expect("exec check.drc");
    assert!(!reply.reply.is_error, "check.drc failed: {}", reply.reply.text);
    kit.shell_mut().state.poll_changes();
    kit.settle();

    let snap = kit
        .shell()
        .state
        .snapshot
        .clone()
        .expect("snapshot available after opening corpus board");
    let source = SnapshotViolationSource;
    let source_rows = source.violations(&snap);
    assert!(
        !source_rows.is_empty(),
        "corpus board interf_u should produce at least one DRC violation"
    );

    // Open Violations panel and wait for rows to appear.
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, " | ");

    let view_before = kit.shell().state.editor.view.clone();
    assert!(
        kit.shell().state.editor.selection.is_empty(),
        "selection must start empty"
    );

    // Click the first violation row in the table.
    let rows = row_nodes(&kit);
    assert!(!rows.is_empty(), "Violations panel should display rows");
    let first_row = &rows[0];
    let first_name = first_row.name.clone().unwrap_or_default();
    kit.click_pos(first_row.bounds.unwrap().center());
    kit.settle();

    // Verify selection/highlight updated with the violation's objects/marker.
    let selection = &kit.shell().state.editor.selection;
    assert!(
        !selection.is_empty(),
        "selecting violation row '{first_name}' must select/highlight its objects or marker"
    );

    // Verify the canvas view zoomed/framed to the violation.
    let view_after = kit.shell().state.editor.view.clone();
    assert_ne!(
        view_before, view_after,
        "selecting violation row '{first_name}' must zoom/frame the canvas view"
    );
}
