//! Acceptance tests for T2.156: Violations panel
//! (`REQ_RUL_154`, `REQ_RUL_155`, `ARCH_UI_017`, `UIG-061`, `UIG-089`, `UIG-101`, `UIG-103`).

mod common;

use std::sync::RwLock;
use std::time::Duration;

static LOCALE_LOCK: RwLock<()> = RwLock::new(());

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

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_violations_panel_{}_{}_{}",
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

fn group_header_nodes(kit: &ticad_ui::testkit::UiTestKit) -> Vec<AccessibleNode> {
    let mut headers: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| {
                    !s.starts_with("Errors (")
                        && !s.starts_with("Warnings (")
                        && !s.starts_with("Ignored (")
                        && s.rsplit_once(" (").is_some_and(|(_, tail)| {
                            tail.strip_suffix(')')
                                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                        })
                })
                && n.bounds.is_some()
        })
        .collect();
    headers.sort_by(|a, b| {
        a.bounds
            .unwrap()
            .min
            .y
            .total_cmp(&b.bounds.unwrap().min.y)
    });
    headers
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
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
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

    // Default grouping is TypeAndRule: we should see separate group header nodes for each
    // type+rule combination, with the corresponding rows positioned under each header.
    wait_for_node(&mut kit, "Clearance — Clearance");
    let headers = group_header_nodes(&kit);
    let header_names: Vec<&str> = headers.iter().filter_map(|n| n.name.as_deref()).collect();
    assert_eq!(
        header_names,
        vec![
            "Clearance — Clearance (1)",
            "Clearance — HighVoltage (1)",
            "Silk Overlap — SilkOverPad (1)",
            "Track Width — MinTrackWidth (1)",
        ],
        "expected separate group header nodes for each type/rule pair"
    );

    let rows = row_nodes(&kit);
    assert_eq!(rows.len(), 4, "all 4 violations should be visible initially");
    for (idx, (header, row)) in headers.iter().zip(rows.iter()).enumerate() {
        let hy = header.bounds.unwrap().min.y;
        let ry = row.bounds.unwrap().min.y;
        assert!(
            hy < ry,
            "group header {idx} ({:?}) must appear above its row ({:?})",
            header.name,
            row.name
        );
        if let Some(next_header) = headers.get(idx + 1) {
            assert!(
                ry < next_header.bounds.unwrap().min.y,
                "row {idx} ({:?}) must appear above next group header ({:?})",
                row.name,
                next_header.name
            );
        }
    }

    // Switch grouping mode to Type and verify group headers regroup accordingly.
    kit.shell_mut()
        .workspace
        .panel_mut::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel")
        .set_group_mode(ViolationsGroupMode::Type);
    kit.settle();
    wait_for_node(&mut kit, "Clearance (2)");
    let type_headers = group_header_nodes(&kit);
    let type_header_names: Vec<&str> = type_headers
        .iter()
        .filter_map(|n| n.name.as_deref())
        .collect();
    assert_eq!(
        type_header_names,
        vec![
            "Clearance (2)",
            "Silk Overlap (1)",
            "Track Width (1)",
        ],
        "switching to Type grouping must merge clearance rules into one header"
    );
    let type_rows = row_nodes(&kit);
    assert!(
        type_rows[0].bounds.unwrap().min.y > type_headers[0].bounds.unwrap().min.y
            && type_rows[1].bounds.unwrap().min.y > type_headers[0].bounds.unwrap().min.y
            && type_rows[1].bounds.unwrap().min.y < type_headers[1].bounds.unwrap().min.y,
        "both clearance rows must sit under the 'clearance (2)' group header"
    );

    // Switch grouping mode to None and verify group headers disappear.
    kit.shell_mut()
        .workspace
        .panel_mut::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel")
        .set_group_mode(ViolationsGroupMode::None);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();
    assert!(
        group_header_nodes(&kit).is_empty(),
        "grouping None must not render group header nodes"
    );

    // Restore TypeAndRule grouping before testing severity filters.
    kit.shell_mut()
        .workspace
        .panel_mut::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel")
        .set_group_mode(ViolationsGroupMode::TypeAndRule);
    kit.settle();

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
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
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
    let parts: Vec<&str> = first_name.split(" | ").collect();
    assert!(
        parts.len() >= 5,
        "expected row accessible name with ' | ' columns, got '{first_name}'"
    );
    let matched_row = source_rows
        .iter()
        .find(|r| {
            let objects_text = if r.objects.is_empty() {
                r.object_uuids.join(", ")
            } else {
                ticad_ui::panels::violations::format_violation_object_display(
                    &r.objects.join(", "),
                )
            };
            let loc_text = format!(
                "{:.4}, {:.4}",
                r.location.x as f64 / 1_000_000.0,
                r.location.y as f64 / 1_000_000.0
            );
            ticad_ui::panels::violations::drc_check_display_title(&r.kind) == parts[0]
                && r.rule == parts[1]
                && objects_text == parts[3]
                && loc_text == parts[4]
        })
        .unwrap_or_else(|| {
            panic!("clicked row '{first_name}' must match a violation in SnapshotViolationSource")
        });

    kit.click_pos(first_row.bounds.unwrap().center());
    kit.settle();

    // Verify selection/highlight holds the clicked violation's marker selection_id and object UUIDs.
    let selection = &kit.shell().state.editor.selection;
    assert!(
        selection.contains(&matched_row.selection_id),
        "selecting violation row '{first_name}' must select marker {}",
        matched_row.selection_id
    );
    for uuid in &matched_row.object_uuids {
        if !uuid.is_empty() {
            assert!(
                selection.contains(uuid),
                "selecting violation row '{first_name}' must select object UUID {uuid}"
            );
        }
    }

    // Verify the canvas view zoomed/framed so the visible world rectangle contains the violation.
    let view_after = kit.shell().state.editor.view.clone();
    assert_ne!(
        view_before, view_after,
        "selecting violation row '{first_name}' must zoom/frame the canvas view"
    );
    let viewport = kit
        .shell()
        .state
        .view_handle()
        .map(|vh| vh.context().0)
        .filter(|vp| vp.width > 0.0 && vp.height > 0.0)
        .unwrap_or_else(|| ticad_edit::view::ViewportSize::new(1280.0, 800.0));
    let visible = view_after.visible_board_bounds(viewport);
    if matched_row.bounds.iter().any(|b| !b.is_empty()) {
        for b in &matched_row.bounds {
            if !b.is_empty() {
                assert!(
                    visible.min.x <= b.min.x
                        && visible.max.x >= b.max.x
                        && visible.min.y <= b.min.y
                        && visible.max.y >= b.max.y,
                    "visible world rect {visible:?} must contain violation bounds {b:?}"
                );
            }
        }
    } else {
        assert!(
            visible.contains(matched_row.location),
            "visible world rect {visible:?} must contain violation location {:?}",
            matched_row.location
        );
    }
}

#[test]
fn violations_panel_refreshes_when_drc_runs_while_open() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    // REQ_RUL_154: when online DRC is off and no batch DRC has run, the Violations panel shows
    // the not-run placeholder until DRC runs.
    let (_dir, mut kit) = start_corpus_online_drc_off("interf_u/interf_u.kicad_pcb", [1200, 800]);

    // Open Violations panel before DRC has ever run.
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, "DRC has not been run.");
    assert!(
        row_nodes(&kit).is_empty(),
        "no violation rows should exist before DRC runs"
    );

    // Run DRC while the panel is already open.
    let reply = ticad_dsl::exec_line(&mut &kit.shell().state.handle, "check.drc")
        .expect("exec check.drc");
    assert!(!reply.reply.is_error, "check.drc failed: {}", reply.reply.text);
    kit.shell_mut().state.poll_changes();
    kit.settle();

    // The already-open panel must refresh and display the new DRC rows.
    wait_for_node(&mut kit, " | ");
    assert!(
        !row_nodes(&kit).is_empty(),
        "already-open Violations panel must show rows after check.drc runs"
    );
}

#[test]
fn violations_panel_selection_does_not_drift_on_rebuild() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_with_corpus("interf_u/interf_u.kicad_pcb", [1200, 800]);

    let scripted = ScriptedViolationSource {
        rows: vec![
            make_row(
                "clearance",
                "Clearance",
                Severity::Warning,
                vec!["R1 pad 1"],
                vec!["u-warn-drift"],
                Point::mm(10.0, 20.0),
                false,
            ),
            make_row(
                "track_width",
                "MinTrackWidth",
                Severity::Error,
                vec!["track F.Cu"],
                vec!["u-err-drift"],
                Point::mm(30.0, 40.0),
                false,
            ),
        ],
    };

    kit.shell_mut().add_panel_with_default(
        Box::new(ViolationsPanel::with_source(Box::new(scripted))),
        ViolationsPanel::default_placement(),
    );
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, "Clearance | Clearance");

    // Select row 0 (Warning: clearance / Clearance).
    let rows_before = row_nodes(&kit);
    assert_eq!(rows_before.len(), 2);
    kit.click_pos(rows_before[0].bounds.unwrap().center());
    kit.settle();
    assert!(kit.shell().state.editor.selection.contains("u-warn-drift"));

    // Filter out Warnings so the Error row moves into index 0.
    let warn_btn = wait_for_node(&mut kit, "Warnings");
    kit.click_pos(warn_btn.bounds.unwrap().center());
    kit.settle();

    let rows_after = row_nodes(&kit);
    assert_eq!(rows_after.len(), 1);
    let panel = kit
        .shell()
        .workspace
        .panel::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel");
    assert!(
        panel.table_selection().is_empty(),
        "table_selection must not drift to the new row at index 0 when the selected row is filtered out; got {:?}",
        panel.table_selection()
    );
}

#[test]
fn violations_panel_shows_online_drc_violation_without_batch_run() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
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

    // Open the Violations panel before making the edit so we also verify cache invalidation
    // when the online store is published on the post-edit revision.
    open_violations_panel(&mut kit);
    kit.settle();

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
        kit.settle();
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

    wait_for_node(&mut kit, "Clearance | ");
    let rows = row_nodes(&kit);
    assert!(
        rows.iter()
            .any(|r| r.name.as_deref().is_some_and(|s| s.contains("Clearance"))),
        "Violations panel must show the online clearance row, got {rows:?}"
    );
    let names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("DRC has not been run")),
        "Violations panel must not show not-run placeholder when online DRC has results: {names:?}"
    );
}

#[test]
fn severity_chips_have_distinct_icons() {
    use std::collections::HashSet;
    use ticad_ui::icons::{IconLoader, IconSize};
    use ticad_ui::panels::violations::severity_icon_name;
    use ticad_ui::tokens::Tokens;

    let loader = IconLoader::new();
    let tokens = Tokens::dark();

    let err_icon = severity_icon_name(Severity::Error);
    let warn_icon = severity_icon_name(Severity::Warning);
    let ign_icon = severity_icon_name(Severity::Ignore);

    let unique: HashSet<&str> = [err_icon, warn_icon, ign_icon].into_iter().collect();
    assert_eq!(
        unique.len(),
        3,
        "Error, Warning, and Ignore severity chips must use distinct icons: ({err_icon}, {warn_icon}, {ign_icon})"
    );

    let mut bitmaps = Vec::new();
    for (name, color) in [
        (err_icon, tokens.fg_negative),
        (warn_icon, tokens.fg_neutral),
        (ign_icon, tokens.fg_text),
    ] {
        assert!(
            loader.has_icon(name),
            "severity icon {name} must exist in the bundled icon set"
        );
        let bmp = loader
            .rasterize(name, IconSize::Menu, 1.0, color)
            .unwrap_or_else(|| panic!("severity icon {name} must rasterize"));
        bitmaps.push(bmp.rgba);
    }
    assert_ne!(bitmaps[0], bitmaps[1], "Error and Warning icons must differ");
    assert_ne!(bitmaps[1], bitmaps[2], "Warning and Ignore icons must differ");
    assert_ne!(bitmaps[0], bitmaps[2], "Error and Ignore icons must differ");

    // Verify in the rendered Violations panel that the severity chips are present without
    // missing-glyph geometric characters (◆, ▲, ●).
    let mut kit = common::start_shell([1200, 800]);
    let dir = TempDir::new("sev_chips");
    let pcb = dir.0.join("board.kicad_pcb");
    let cmd = format!("board.new path=\"{}\"", pcb.display());
    let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd).expect("board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell().state.snapshot.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    open_violations_panel(&mut kit);
    let err_btn = wait_for_node(&mut kit, "Errors");
    let warn_btn = wait_for_node(&mut kit, "Warnings");
    let ign_btn = wait_for_node(&mut kit, "Ignored");
    for (label, node) in [("Errors", err_btn), ("Warnings", warn_btn), ("Ignored", ign_btn)] {
        let name = node.name.unwrap_or_default();
        assert!(
            !name.contains('◆') && !name.contains('▲') && !name.contains('●'),
            "{label} chip must not use missing-glyph shape characters: {name:?}"
        );
    }
}

fn measure_chip_contrast(
    shot: &ticad_ui::testkit::Screenshot,
    rect: egui::Rect,
) -> (f32, [u8; 3], [u8; 3]) {
    use ticad_ui::tokens::{contrast_ratio, user_colour};

    let w = shot.width as usize;
    let h = shot.height as usize;
    let x0 = (rect.min.x.floor().max(0.0) as usize).min(w);
    let y0 = (rect.min.y.floor().max(0.0) as usize).min(h);
    let x1 = (rect.max.x.ceil().max(0.0) as usize).min(w);
    let y1 = (rect.max.y.ceil().max(0.0) as usize).min(h);

    let mut counts = std::collections::HashMap::<[u8; 3], usize>::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let p = shot.pixel(x as u32, y as u32);
            *counts.entry([p[0], p[1], p[2]]).or_insert(0) += 1;
        }
    }
    let bg_rgb = counts
        .into_iter()
        .max_by_key(|&(_, c)| c)
        .map(|(rgb, _)| rgb)
        .expect("non-empty chip rect");
    let bg = user_colour([bg_rgb[0], bg_rgb[1], bg_rgb[2], 255]);

    let mut best_ratio = 1.0_f32;
    let mut best_fg = bg_rgb;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = shot.pixel(x as u32, y as u32);
            let rgb = [p[0], p[1], p[2]];
            let fg = user_colour([rgb[0], rgb[1], rgb[2], 255]);
            let ratio = contrast_ratio(fg, bg);
            if ratio > best_ratio {
                best_ratio = ratio;
                best_fg = rgb;
            }
        }
    }
    (best_ratio, best_fg, bg_rgb)
}

#[test]
fn severity_chip_text_contrast() {
    use ticad_ui::panels::violations::severity_chip_colors;
    use ticad_ui::tokens::{contrast_ratio, Tokens};

    for (theme_name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let chips = [
            ("Errors", tokens.fg_negative),
            ("Warnings", tokens.fg_neutral),
            ("Ignored", tokens.fg_text),
        ];
        for (chip_name, active_color) in chips {
            for active in [true, false] {
                let (bg, fg) = severity_chip_colors(&tokens, active, active_color);
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{theme_name} theme {chip_name} chip (active={active}) token contrast {ratio:.2}:1 must be >= 4.5:1 (fg={fg:?}, bg={bg:?})"
                );
            }
        }
    }

    // Verify the actually painted chip pixels in both themes and both checked/unchecked states.
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    ticad_ui::i18n::set_locale("en");
    let mut kit = common::start_shell([1280, 800]);
    let dir = TempDir::new("sev_chip_contrast");
    let pcb = dir.0.join("board.kicad_pcb");
    let cmd = format!("board.new path=\"{}\"", pcb.display());
    let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd).expect("board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell().state.snapshot.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    open_violations_panel(&mut kit);
    wait_for_node(&mut kit, "Errors");

    for theme_name in ["dark", "light"] {
        kit.shell_mut().state.send_command(
            "view.theme",
            ticad_engine::command::Params::new().text("theme", theme_name),
        );
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();

        for chip_label in ["Errors", "Warnings", "Ignored"] {
            // Measure initial state, then click to toggle and measure the opposite state.
            for pass in 0..2 {
                let node = wait_for_node(&mut kit, chip_label);
                let bounds = node.bounds.expect("chip bounds");
                // Inset slightly to avoid the 1px focus/button border stroke.
                let inner = bounds.shrink(2.0);
                let shot = kit.screenshot();
                let (ratio, fg, bg) = measure_chip_contrast(&shot, inner);
                assert!(
                    ratio >= 4.5,
                    "{theme_name} theme {chip_label} chip (pass={pass}) painted contrast {ratio:.2}:1 must be >= 4.5:1 (fg={fg:?}, bg={bg:?}, bounds={bounds:?})"
                );
                let center = bounds.center();
                kit.click_pos(center);
                kit.settle();
            }
        }
    }
}

#[test]
fn violation_rows_use_display_titles_and_lengths() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    ticad_ui::i18n::set_locale("en");
    let mut kit = common::start_shell([1280, 800]);
    let dir = TempDir::new("viol_fmt");
    let pcb = dir.0.join("board.kicad_pcb");
    let cmd = format!("board.new path=\"{}\"", pcb.display());
    let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd).expect("board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell().state.snapshot.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let source = ScriptedViolationSource {
        rows: vec![make_row(
            "shorting_items",
            "",
            Severity::Error,
            vec!["track [SIG_A] F.Cu (0, 0)->(10, 0) w0.25 mm"],
            vec!["trk-1"],
            Point::mm(10.0, 20.0),
            false,
        )],
    };
    let custom_panel = ViolationsPanel::with_source(Box::new(source));
    kit.shell_mut()
        .add_panel_with_default(Box::new(custom_panel), ViolationsPanel::default_placement());
    open_violations_panel(&mut kit);

    wait_for_node(&mut kit, "Shorting Items");
    let names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("shorting_items")),
        "Violations panel must not show raw check id 'shorting_items': {names:?}"
    );
    assert!(
        names.iter().any(|n| n.contains('–') && !n.contains("->")),
        "Violations panel must format track endpoints with '–', not '->': {names:?}"
    );
    assert!(
        names.iter().any(|n| n.contains("10.0000, 20.0000")),
        "Violations panel must format locations with DisplayUnits fixed precision (4 decimals in mm): {names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "Group" || n.starts_with("Group (")),
        "Group column header must be hidden while grouped: {names:?}"
    );

    // Switch display units to mil and verify location updates to 2 decimals.
    kit.shell_mut().state.send_command(
        "view.units",
        ticad_engine::command::Params::new().text("unit", "mil"),
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();
    let mil_names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        mil_names.iter().any(|n| n.contains("393.70, 787.40")),
        "Violations panel must format mil locations with DisplayUnits fixed precision (2 decimals): {mil_names:?}"
    );

    // Ungrouped mode restores the Group column.
    kit.shell_mut()
        .workspace
        .panel_mut::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel")
        .set_group_mode(ViolationsGroupMode::None);
    kit.settle();
    let ungrouped_names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        ungrouped_names.iter().any(|n| n.starts_with("Group")),
        "Group column header must appear when ungrouped: {ungrouped_names:?}"
    );
}

#[test]
fn violations_last_row_whole() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    ticad_ui::i18n::set_locale("en");
    let mut kit = common::start_shell([1280, 800]);
    let dir = TempDir::new("viol_last_row");
    let pcb = dir.0.join("board.kicad_pcb");
    let cmd = format!("board.new path=\"{}\"", pcb.display());
    let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd).expect("board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell().state.snapshot.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let rows: Vec<ViolationRow> = (0..12)
        .map(|i| {
            let uuid = Box::leak(format!("trk-{i}").into_boxed_str());
            make_row(
                "clearance",
                "Clearance",
                Severity::Error,
                vec!["track [SIG_A] F.Cu (0, 0)->(10, 0) w0.25 mm"],
                vec![uuid],
                Point::mm(i as f64, 5.0),
                false,
            )
        })
        .collect();
    let mut custom_panel = ViolationsPanel::with_source(Box::new(ScriptedViolationSource { rows }));
    custom_panel.set_group_mode(ViolationsGroupMode::None);
    kit.shell_mut()
        .add_panel_with_default(Box::new(custom_panel), ViolationsPanel::default_placement());
    kit.shell_mut().workspace.apply_shipped_preset("Routing");
    kit.settle();

    wait_for_node(&mut kit, "Clearance");
    let visible_rows = row_nodes(&kit);
    assert!(
        !visible_rows.is_empty(),
        "expected visible violation rows in Routing preset"
    );

    let row_h = kit.shell().state.ui_tokens.row;
    let viewport = kit
        .shell()
        .workspace
        .panel::<ViolationsPanel>(PANEL_ID)
        .expect("Violations panel")
        .table_state()
        .last_viewport_rect()
        .expect("table viewport rect");
    let cmd_rect = kit.shell().regions.command_line.expect("command_line rect");

    let last = visible_rows.last().unwrap();
    let b = last.bounds.expect("last row bounds");
    let rendered_h = b.max.y - b.min.y;
    assert!(
        rendered_h >= row_h - 0.5,
        "last visible row height {rendered_h:.1} must be a whole row (>= {row_h:.1}), bounds={b:?}, viewport={viewport:?}"
    );
    assert!(
        b.max.y <= viewport.max.y + 0.5,
        "last visible row bottom {:.1} must not exceed viewport bottom {:.1} (row_h={row_h:.1}, rows={}, first_y={:?}, last_b={b:?}, viewport={viewport:?}, cmd_rect={cmd_rect:?})",
        b.max.y,
        viewport.max.y,
        visible_rows.len(),
        visible_rows.first().and_then(|r| r.bounds).map(|r| r.min.y),
    );
    assert!(
        b.max.y <= cmd_rect.min.y + 0.5,
        "last visible row bottom {:.1} must stay above command line top {:.1}",
        b.max.y,
        cmd_rect.min.y
    );
}

#[test]
fn severity_chips_expose_toggled_state() {
    let _locale_guard = LOCALE_LOCK.read().unwrap_or_else(|e| e.into_inner());
    ticad_ui::i18n::set_locale("en");
    let mut kit = common::start_shell([1280, 800]);
    let dir = TempDir::new("sev_chip_toggle");
    let pcb = dir.0.join("board.kicad_pcb");
    let cmd = format!("board.new path=\"{}\"", pcb.display());
    let r = ticad_dsl::exec_line(&mut &kit.shell_mut().state.handle, &cmd).expect("board.new");
    assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
    for _ in 0..60 {
        kit.shell_mut().state.poll_changes();
        if kit.shell().state.snapshot.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    open_violations_panel(&mut kit);

    for (label, initial) in [
        ("Errors", true),
        ("Warnings", true),
        ("Ignored", true),
        ("Waived", true),
    ] {
        let node = wait_for_node(&mut kit, label);
        assert_eq!(
            node.toggled,
            Some(initial),
            "{label} chip must expose initial toggled={initial} in AccessKit; got {:?}",
            node.toggled
        );
        let bounds = node.bounds.expect("chip bounds");
        kit.click_pos(bounds.center());
        kit.settle();
        let after = wait_for_node(&mut kit, label);
        assert_eq!(
            after.toggled,
            Some(!initial),
            "{label} chip must expose toggled={} after click; got {:?}",
            !initial,
            after.toggled
        );
    }
}

#[test]
fn drc_rule_display_title_matches_ticad_drc_strings() {
    use ticad_model::board::{LayerDef, Track, TrackGeom, Via};
    use ticad_model::{Board, LayerId, NetId, Point};
    use ticad_drc::{run_board, DrcOptions};
    use ticad_ui::panels::violations::{drc_check_display_title, drc_rule_display_title};

    let mut board = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        board.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    let net_a = board.intern_net("SIG_A");

    // Track on SIG_A from (0, 0) to (10, 0) -> track_dangling ("track has unconnected end"),
    // and overlapping via on NetId::NONE at (5, 0) -> shorting_items ("shorting items").
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(0.0, 0.0),
            b: Point::mm(10.0, 0.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "t1".into(),
    });
    board.vias.push(Via {
        pos: Point::mm(5.0, 0.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
        uuid: "v_short".into(),
    });

    // Via on SIG_A connected only on F.Cu -> via_dangling
    // ("via is not connected or connected on only one layer").
    board.vias.push(Via {
        pos: Point::mm(20.0, 0.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_a,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
        uuid: "v1".into(),
    });
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::mm(20.0, 0.0),
            b: Point::mm(25.0, 0.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "t3".into(),
    });

    let violations = run_board(&board, &DrcOptions::default());

    let _locale_guard = LOCALE_LOCK.write().unwrap_or_else(|e| e.into_inner());
    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            ticad_ui::i18n::set_locale("en");
        }
    }
    let _locale_reset = LocaleReset;

    ticad_ui::i18n::set_locale("qps");
    for kind in ["shorting_items", "track_dangling", "via_dangling"] {
        let v = violations
            .iter()
            .find(|v| v.kind == kind)
            .unwrap_or_else(|| panic!("expected ticad-drc violation of kind {kind}"));
        let kind_title = drc_check_display_title(v.kind);
        let title = drc_rule_display_title(&v.rule, &kind_title, v.kind);
        assert_ne!(
            title, v.rule,
            "drc_rule_display_title fell back to raw ticad-drc rule {:?} for kind {kind}",
            v.rule
        );
    }
}
