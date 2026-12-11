//! Acceptance tests for T2.160: Design Status summary panel
//! (`REQ_RUL_183`, `ARCH_UI_017`, `UIG-099`, `UIG-103`).

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use ticad_core::snapshot::{Part, Snapshot};
use ticad_drc::{Severity, ViolationKey};
use ticad_edit::violation_view::{
    effective_row_severity, SeverityFilter, SnapshotViolationSource, ViolationRow, ViolationSource,
};
use ticad_engine::pipeline::zones::{Stale, KEY as ZONES_KEY};
use ticad_model::units::{Point, Rect};
use ticad_model::LayerId;
use ticad_ui::notifications::stale_zone_count;
use ticad_ui::panels::design_status::{DesignStatusPanel, PANEL_ID};
use ticad_ui::panels::violations::{ViolationsPanel, PANEL_ID as VIOLATIONS_PANEL_ID};
use ticad_ui::panels::{DockEdge, Panel};
use ticad_ui::status_unrouted::unrouted_count_from_snapshot;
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
    uuid: &str,
    waived: bool,
) -> ViolationRow {
    let key = ViolationKey {
        check: Box::leak(kind.to_owned().into_boxed_str()),
        item_uuids: vec![uuid.to_owned()],
        layer: Some(LayerId::F_CU),
    };
    let pos = Point::mm(10.0, 10.0);
    ViolationRow {
        selection_id: format!("marker:{key}"),
        key,
        kind: kind.to_owned(),
        rule: rule.to_owned(),
        severity,
        objects: vec![uuid.to_owned()],
        object_uuids: vec![uuid.to_owned()],
        location: pos,
        layer: Some(LayerId::F_CU),
        waived,
        bounds: vec![Rect::from_points(pos, pos)],
        required: Some(200_000),
        actual: Some(150_000),
    }
}

fn open_design_status_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Design Status panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Design Status panel must be dockable"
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
    panic!("timed out waiting for '{expected}' in Design Status panel; visible names: {names:?}");
}

// req: REQ_RUL_183
#[test]
fn req_rul_183_summary_of_unrouted_drc_counts_stale_zones_waived() {
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    // Run DRC on the corpus board so real DRC results and connectivity are published.
    let reply = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "check.drc")
        .expect("exec check.drc");
    assert!(!reply.reply.is_error, "check.drc failed: {}", reply.reply.text);
    kit.shell_mut().state.poll_changes();
    kit.settle();

    let base_snap = kit
        .shell()
        .state
        .snapshot
        .clone()
        .expect("snapshot available after opening corpus board");
    let mut zones = BTreeSet::new();
    zones.insert("zone-a".to_owned());
    zones.insert("zone-b".to_owned());
    let mut stale = Stale::default();
    stale.zones = zones;
    let prepared_snap = Arc::new(base_snap.with_part(
        base_snap.rev,
        Part::Stage(ZONES_KEY, Arc::new(stale)),
    ));
    assert_eq!(stale_zone_count(&prepared_snap), 2);
    let prepared_summary =
        DesignStatusPanel::compute_summary(&prepared_snap, &SnapshotViolationSource, false);
    assert_eq!(prepared_summary.stale_zones, 2);

    // Compute expected counts directly from the published sources on the active snapshot.
    let expected_unrouted = unrouted_count_from_snapshot(&base_snap);
    let expected_stale_zones = stale_zone_count(&base_snap);

    let source = SnapshotViolationSource;
    let source_rows = source.violations(&base_snap);
    assert!(
        !source_rows.is_empty(),
        "interf_u should produce at least one DRC violation"
    );
    let mut expected_errors = 0usize;
    let mut expected_warnings = 0usize;
    let mut expected_ignored = 0usize;
    let mut expected_waived = 0usize;
    for row in &source_rows {
        let sev = effective_row_severity(row, &base_snap.board).unwrap_or(Severity::Ignore);
        if row.waived {
            expected_waived += 1;
        } else {
            match sev {
                Severity::Error => expected_errors += 1,
                Severity::Warning => expected_warnings += 1,
                Severity::Ignore => expected_ignored += 1,
            }
        }
    }

    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, "Unrouted connections");

    let panel = kit
        .shell()
        .workspace
        .panel::<DesignStatusPanel>(PANEL_ID)
        .expect("DesignStatusPanel must be registered");

    let summary = panel
        .summary()
        .expect("DesignStatusPanel must compute summary from snapshot");
    assert_eq!(summary.unrouted_connections, expected_unrouted);
    assert_eq!(summary.drc_errors, expected_errors);
    assert_eq!(summary.drc_warnings, expected_warnings);
    assert_eq!(summary.drc_ignored, expected_ignored);
    assert_eq!(summary.waived_items, expected_waived);
    assert_eq!(summary.stale_zones, expected_stale_zones);
    assert!(summary.drc_has_run);
    assert!(!summary.drc_stale);

    // Verify rendered accessible labels reflect the exact counts.
    wait_for_node(&mut kit, &format!("Errors: {expected_errors}"));
    wait_for_node(&mut kit, &format!("Warnings: {expected_warnings}"));
    wait_for_node(&mut kit, &format!("Ignored: {expected_ignored}"));
    wait_for_node(&mut kit, &format!("Waived items: {expected_waived}"));
    wait_for_node(&mut kit, &format!("Out-of-date zones: {expected_stale_zones}"));
    if let Some(unrouted) = expected_unrouted {
        wait_for_node(&mut kit, &format!("Unrouted connections: {unrouted}"));
    }

    // Verify clicking the DRC Errors link opens the Violations panel.
    let err_link = wait_for_node(&mut kit, &format!("Errors: {expected_errors}"));
    kit.click_pos(err_link.bounds.expect("bounds").center());
    for _ in 0..20 {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        if kit.shell().workspace.is_panel_visible(VIOLATIONS_PANEL_ID) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        kit.shell().workspace.is_panel_visible(VIOLATIONS_PANEL_ID),
        "clicking DRC count link must open the Violations panel"
    );
    let violations_panel = kit
        .shell()
        .workspace
        .panel::<ViolationsPanel>(VIOLATIONS_PANEL_ID)
        .expect("ViolationsPanel must be registered");
    assert_eq!(
        *violations_panel.severity_filter(),
        SeverityFilter {
            show_errors: true,
            show_warnings: false,
            show_ignored: false,
            show_waived: false,
        },
        "clicking Errors link must filter ViolationsPanel to errors only"
    );
}

#[test]
fn design_status_shows_not_run_placeholder_when_rev_above_zero_without_drc() {
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    let bbox = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .map(|s| s.board.bbox())
        .expect("interf_u bbox");
    let cx = (bbox.min.x + bbox.max.x) as f64 / 2_000_000.0;
    let cy = (bbox.min.y + bbox.max.y) as f64 / 2_000_000.0;
    let edit_reply = ticad_dsl::exec_line(
        &mut &kit.shell().state.handle,
        &format!("via.place at={cx:.2},{cy:.2}"),
    )
    .expect("exec via.place");
    assert!(
        !edit_reply.reply.is_error,
        "via.place failed: {}",
        edit_reply.reply.text
    );
    kit.shell_mut().state.poll_changes();
    kit.settle();

    assert!(
        kit.shell()
            .state
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rev > 0),
        "board rev should be above 0 after edit"
    );

    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, "DRC has not been run. Run DRC to check the board.");
    let summary = kit
        .shell()
        .workspace
        .panel::<DesignStatusPanel>(PANEL_ID)
        .and_then(|p| p.summary())
        .expect("summary available");
    assert!(!summary.drc_has_run);
    assert!(!summary.drc_stale);
}

#[test]
fn design_status_shows_waived_count_before_drc_runs() {
    struct TempFile(std::path::PathBuf);
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let temp_path = std::env::temp_dir().join(format!(
        "ticad_design_status_waived_{}.kicad_pcb",
        std::process::id()
    ));
    let _guard = TempFile(temp_path.clone());

    {
        let prep_kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);
        let r1 = ticad_dsl::exec_line(&mut &prep_kit.shell().state.handle, "check.drc")
            .expect("exec check.drc");
        assert!(!r1.reply.is_error, "check.drc failed: {}", r1.reply.text);
        let r2 = ticad_dsl::exec_line(&mut &prep_kit.shell().state.handle, "check.waive 0 accepted")
            .expect("exec check.waive");
        assert!(!r2.reply.is_error, "check.waive failed: {}", r2.reply.text);
        let r3 = ticad_dsl::exec_line(
            &mut &prep_kit.shell().state.handle,
            &format!("board.save path=\"{}\"", temp_path.display()),
        )
        .expect("exec board.save");
        assert!(!r3.reply.is_error, "board.save failed: {}", r3.reply.text);
    }

    let mut kit = ticad_ui::testkit::UiTestKit::new(Some(&temp_path), [1200, 800])
        .expect("open saved board with waiver");
    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, "DRC has not been run. Run DRC to check the board.");
    wait_for_node(&mut kit, "Waived items: 1");
}

#[test]
fn design_status_links_apply_matching_violations_filter() {
    let rows = vec![
        make_row("clearance", "min_clearance", Severity::Error, "u1", false),
        make_row("silk", "silk_over_pad", Severity::Warning, "u2", false),
        make_row("courtyard", "courtyard_overlap", Severity::Error, "u3", true),
    ];

    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);
    let panel = DesignStatusPanel::with_source(Box::new(ScriptedViolationSource { rows }));
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), DesignStatusPanel::default_placement());

    open_design_status_panel(&mut kit);

    let warn_link = wait_for_node(&mut kit, "Warnings: 1");
    kit.click_pos(warn_link.bounds.expect("bounds").center());
    for _ in 0..20 {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        let vp = kit
            .shell()
            .workspace
            .panel::<ViolationsPanel>(VIOLATIONS_PANEL_ID)
            .expect("ViolationsPanel");
        if !vp.severity_filter().show_errors && vp.severity_filter().show_warnings {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let vp = kit
        .shell()
        .workspace
        .panel::<ViolationsPanel>(VIOLATIONS_PANEL_ID)
        .expect("ViolationsPanel");
    assert_eq!(
        *vp.severity_filter(),
        SeverityFilter {
            show_errors: false,
            show_warnings: true,
            show_ignored: false,
            show_waived: false,
        }
    );

    open_design_status_panel(&mut kit);
    let waived_link = wait_for_node(&mut kit, "Waived items: 1");
    kit.click_pos(waived_link.bounds.expect("bounds").center());
    for _ in 0..20 {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        let vp = kit
            .shell()
            .workspace
            .panel::<ViolationsPanel>(VIOLATIONS_PANEL_ID)
            .expect("ViolationsPanel");
        if vp.severity_filter().show_waived {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let vp = kit
        .shell()
        .workspace
        .panel::<ViolationsPanel>(VIOLATIONS_PANEL_ID)
        .expect("ViolationsPanel");
    assert_eq!(*vp.severity_filter(), SeverityFilter::default());
}

#[test]
fn design_status_shows_stale_message_when_board_changes_after_drc() {
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    // Run DRC on initial revision.
    let reply = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "check.drc")
        .expect("exec check.drc");
    assert!(!reply.reply.is_error, "check.drc failed: {}", reply.reply.text);
    kit.shell_mut().state.poll_changes();
    kit.settle();

    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, "Errors:");

    // Make a real board edit after DRC ran so the published snapshot advances without DRC results.
    let bbox = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .map(|s| s.board.bbox())
        .expect("interf_u bbox");
    let cx = (bbox.min.x + bbox.max.x) as f64 / 2_000_000.0;
    let cy = (bbox.min.y + bbox.max.y) as f64 / 2_000_000.0;
    let edit_reply = ticad_dsl::exec_line(
        &mut &kit.shell().state.handle,
        &format!("via.place at={cx:.2},{cy:.2}"),
    )
    .expect("exec via.place");
    assert!(
        !edit_reply.reply.is_error,
        "via.add failed: {}",
        edit_reply.reply.text
    );
    kit.shell_mut().state.poll_changes();
    kit.settle();

    wait_for_node(&mut kit, "DRC not run since last change");
}

#[test]
fn design_status_scripted_source_counts_waived_and_severities() {
    let rows = vec![
        make_row("clearance", "min_clearance", Severity::Error, "u1", false),
        make_row("clearance", "min_clearance", Severity::Error, "u2", false),
        make_row("silk", "silk_over_pad", Severity::Warning, "u3", false),
        make_row("courtyard", "courtyard_overlap", Severity::Ignore, "u4", false),
        make_row("clearance", "min_clearance", Severity::Error, "u5", true),
        make_row("silk", "silk_over_pad", Severity::Warning, "u6", true),
    ];

    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);
    let panel = DesignStatusPanel::with_source(Box::new(ScriptedViolationSource { rows }));
    assert_eq!(panel.id(), PANEL_ID);
    kit.shell_mut()
        .add_panel_with_default(Box::new(panel), DesignStatusPanel::default_placement());

    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, "Errors: 2");
    wait_for_node(&mut kit, "Warnings: 1");
    wait_for_node(&mut kit, "Ignored: 1");
    wait_for_node(&mut kit, "Waived items: 2");
}
