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

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_design_status_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start_corpus_online_drc_off(
    rel_pcb_path: &str,
    size: [u32; 2],
) -> (TempDir, ticad_ui::testkit::UiTestKit) {
    let dir = TempDir::new("corpus_off");
    let src = common::corpus_board(rel_pcb_path);
    let dst = dir.0.join(src.file_name().expect("corpus file name"));
    std::fs::copy(&src, &dst).expect("copy corpus board");
    let mut engine = ticad_dsl::front_end_engine();
    engine.set_online_drc(false);
    engine.open(&dst).expect("open corpus board copy");
    let kit = ticad_ui::testkit::UiTestKit::with_engine(engine, size)
        .expect("start UiTestKit with online DRC off");
    (dir, kit)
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
    // REQ_RUL_183: when online DRC is off and no batch DRC has run, Design Status shows the
    // not-run placeholder even after edits.
    let (_dir, mut kit) = start_corpus_online_drc_off("interf_u/interf_u.kicad_pcb", [1200, 800]);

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

    // REQ_RUL_183: when online DRC is off and no batch DRC has run, Design Status shows the
    // board's waived count alongside the not-run placeholder.
    let mut engine = ticad_dsl::front_end_engine();
    engine.set_online_drc(false);
    engine.open(&temp_path).expect("open saved board with waiver");
    let mut kit = ticad_ui::testkit::UiTestKit::with_engine(engine, [1200, 800])
        .expect("start UiTestKit with saved board");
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
    // REQ_RUL_183: when online DRC is off, a board edit after batch DRC leaves the new revision
    // without DRC results and shows the stale warning.
    let (_dir, mut kit) = start_corpus_online_drc_off("interf_u/interf_u.kicad_pcb", [1200, 800]);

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

#[test]
fn design_status_counts_online_drc_violations_without_batch_run() {
    let dir = TempDir::new("online_drc");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.35) (end 20 10.35) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000020"))
)
"#;
    std::fs::write(&pcb_path, pcb).unwrap();

    let mut kit = ticad_ui::testkit::UiTestKit::new(Some(&pcb_path), [1200, 800])
        .expect("open board with online DRC enabled");

    let reply = ticad_dsl::exec_line(
        &mut &kit.shell().state.handle,
        "via.place at=30,30 net=GND",
    )
    .expect("exec via.place");
    assert!(!reply.reply.is_error, "via.place failed: {}", reply.reply.text);

    // Wait for online DRC to publish markers on the post-edit revision with no batch run.
    let start = std::time::Instant::now();
    let snap = loop {
        kit.shell_mut().state.poll_changes();
        if let Some(s) = kit.shell().state.snapshot.clone()
            && s.rev > 0
            && ticad_engine::markers::online_from_snapshot(&s)
                .is_some_and(|m| !m.is_empty())
        {
            break s;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "online DRC markers never published"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(
        ticad_engine::markers::from_snapshot(&snap).is_none(),
        "batch marker store must be absent"
    );

    let summary = DesignStatusPanel::compute_summary(&snap, &SnapshotViolationSource, false);
    assert!(summary.drc_has_run, "online DRC must count as DRC present");
    assert!(!summary.drc_stale);
    assert!(
        summary.drc_errors >= 1,
        "DesignStatusPanel::compute_summary must count the online clearance error, got {summary:?}"
    );

    open_design_status_panel(&mut kit);
    wait_for_node(&mut kit, &format!("Errors: {}", summary.drc_errors));
    let names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("DRC has not been run")),
        "Design Status must not show not-run placeholder when online DRC has results: {names:?}"
    );
}
