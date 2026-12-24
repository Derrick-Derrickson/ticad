//! Acceptance and behaviour tests for the Netlist Changes review panel (T2.552).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ticad_engine::command::{Params, Value};
use ticad_engine::place_auto::pack::ArrangeGroupBy;
use ticad_ui::panels::eco_review::{
    build_eco_table_model, EcoReviewPanel, ECO_REVIEW_PANEL_ID,
};
use ticad_ui::panels::{DefaultPlacement, DockEdge};
use ticad_ui::testkit::UiTestKit;

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad-ui-eco-{tag}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FP_STD: &str = r#"(footprint "FP"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const FP_ALT: &str = r#"(footprint "FP_ALT"
	(layer "F.Cu")
	(pad "1" smd rect (at -1.0 0) (size 0.9 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 1.0 0) (size 0.9 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const BOARD_SRC: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "VCC")
	(net 2 "GND")
	(footprint "Custom:FP"
		(layer "F.Cu")
		(uuid "uuid-r1")
		(at 10 10)
		(property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "uuid-r1-ref"))
		(property "Value" "10k" (at 0 1.5 0) (layer "F.SilkS") (uuid "uuid-r1-val"))
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC"))
		(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND"))
	)
	(footprint "Custom:FP"
		(layer "F.Cu")
		(uuid "uuid-r2")
		(at 18 10)
		(property "Reference" "R2" (at 0 -1.5 0) (layer "F.SilkS") (uuid "uuid-r2-ref"))
		(property "Value" "1k" (at 0 1.5 0) (layer "F.SilkS") (uuid "uuid-r2-val"))
		(property "LCSC" "C100" (at 0 0 0) (layer "F.Fab") (uuid "uuid-r2-lcsc"))
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC"))
		(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND"))
	)
	(footprint "Custom:FP"
		(layer "F.Cu")
		(uuid "uuid-extra")
		(at 25 10)
		(property "Reference" "R_EXTRA" (at 0 -1.5 0) (layer "F.SilkS") (uuid "uuid-extra-ref"))
		(property "Value" "4k7" (at 0 1.5 0) (layer "F.SilkS") (uuid "uuid-extra-val"))
		(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC"))
		(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND"))
	)
)
"#;

const NETLIST_ALL_KINDS: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "Custom:FP_ALT")
      (path "/00001001"))
    (comp (ref "R2") (value "2k") (footprint "Custom:FP")
      (property (name "LCSC") (value "C200"))
      (path "/00001002"))
    (comp (ref "R_NEW") (value "100k") (footprint "Custom:FP")
      (path "/00001003")))
  (nets
    (net (code "1") (name "SIG") (class "HighSpeed")
      (node (ref "R1") (pin "1"))
      (node (ref "R2") (pin "1"))
      (node (ref "R_NEW") (pin "1")))
    (net (code "2") (name "GND")
      (node (ref "R1") (pin "2"))
      (node (ref "R2") (pin "2"))
      (node (ref "R_NEW") (pin "2")))))
"#;

const NETLIST_TWO_CHANGES: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "22k") (footprint "Custom:FP")
      (property (name "LCSC") (value "C100"))
      (path "/00001001"))
    (comp (ref "R_NEW") (value "100k") (footprint "Custom:FP")
      (path "/00001002")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "R_NEW") (pin "1")))
    (net (code "2") (name "GND")
      (node (ref "R1") (pin "2"))
      (node (ref "R_NEW") (pin "2")))))
"#;

struct Fixtures {
    board: PathBuf,
    libs: PathBuf,
    net_all: PathBuf,
    net_two: PathBuf,
}

fn write_fixtures(dir: &Path) -> Fixtures {
    let libs = dir.join("libs");
    let pretty = libs.join("Custom.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("FP.kicad_mod"), FP_STD).unwrap();
    std::fs::write(pretty.join("FP_ALT.kicad_mod"), FP_ALT).unwrap();

    let board = dir.join("board.kicad_pcb");
    std::fs::write(&board, BOARD_SRC).unwrap();

    let net_all = dir.join("all.net");
    std::fs::write(&net_all, NETLIST_ALL_KINDS).unwrap();

    let net_two = dir.join("two.net");
    std::fs::write(&net_two, NETLIST_TWO_CHANGES).unwrap();

    Fixtures {
        board,
        libs,
        net_all,
        net_two,
    }
}

fn new_kit_with_panel(board: &Path) -> UiTestKit {
    let mut kit = UiTestKit::new(Some(board), [1440, 900]).expect("headless shell starts");
    kit.shell_mut().add_panel_with_default(
        Box::new(EcoReviewPanel::new()),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    kit.render_initial();
    kit
}

fn wait_for_pending_eco(kit: &mut UiTestKit, expect_some: bool) {
    for _ in 0..40 {
        kit.step_frame();
        let has = kit.shell().state.handle.pending_eco().is_some();
        if has == expect_some {
            kit.settle();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for pending_eco == {expect_some}");
}

fn run_plan(kit: &mut UiTestKit, net: &Path, libs: &Path, all_options: bool) -> String {
    let mut params = Params::new()
        .text("path", net.to_str().unwrap())
        .text("libs", libs.to_str().unwrap());
    if all_options {
        params = params
            .with("remove_extra", Value::Bool(true))
            .with("replace_footprints", Value::Bool(true))
            .with("update_fields", Value::Bool(true))
            .with("match_by_reference", Value::Bool(true));
    } else {
        params = params.with("match_by_reference", Value::Bool(true));
    }
    let reply = kit.shell().state.handle.invoke_wait("netlist.plan", params);
    assert!(!reply.is_error, "netlist.plan failed: {}", reply.text);
    wait_for_pending_eco(kit, true);
    reply.text
}

// req: REQ_LIB_154
#[test]
fn req_lib_154_proposed_changes_listed_by_kind_for_review_before_apply() {
    let d = Scratch::new("req_lib_154");
    let fx = write_fixtures(&d.0);
    let mut kit = new_kit_with_panel(&fx.board);

    // Panel is registered and visible as a docked panel (not a modal dialog).
    assert!(kit
        .shell()
        .registered_panel_ids()
        .iter()
        .any(|id| id == ECO_REVIEW_PANEL_ID));
    assert!(kit.find_by_name("Apply Changes").is_some());
    assert!(kit.find_by_name("Discard").is_some());

    let rev_before = kit.shell().state.handle.latest().unwrap().rev;
    let plan_text = run_plan(&mut kit, &fx.net_all, &fx.libs, true);
    let eco = kit
        .shell()
        .state
        .handle
        .pending_eco()
        .expect("pending_eco populated after netlist.plan");

    let model = build_eco_table_model(&eco);
    assert_eq!(model.columns.len(), 6);
    assert_eq!(model.columns[0].title, "Include");
    assert_eq!(model.columns[1].title, "Kind");
    assert_eq!(model.columns[2].title, "Reference");
    assert_eq!(model.columns[3].title, "What Changes");
    assert_eq!(model.columns[4].title, "From");
    assert_eq!(model.columns[5].title, "To");

    let kinds: Vec<&str> = model
        .rows
        .iter()
        .map(|r| r.cells[1].display_str())
        .collect();
    assert!(kinds.contains(&"Add Footprint"), "missing Add Footprint in {kinds:?}");
    assert!(kinds.contains(&"Remove Footprint"), "missing Remove Footprint in {kinds:?}");
    assert!(kinds.contains(&"Replace Footprint"), "missing Replace Footprint in {kinds:?}");
    assert!(kinds.contains(&"Change Value"), "missing Change Value in {kinds:?}");
    assert!(kinds.contains(&"Change Field"), "missing Change Field in {kinds:?}");
    assert!(kinds.contains(&"Change Net"), "missing Change Net in {kinds:?}");
    assert!(kinds.contains(&"Change Net Class"), "missing Change Net Class in {kinds:?}");

    // Same list is present in the text reply of netlist.plan for tl / MCP.
    assert!(plan_text.contains("add footprint R_NEW"));
    assert!(plan_text.contains("remove footprint R_EXTRA"));
    assert!(plan_text.contains("replace footprint R1"));
    assert!(plan_text.contains("change value R2"));
    assert!(plan_text.contains("change field R2.LCSC"));
    assert!(plan_text.contains("set net R2.1"));
    assert!(plan_text.contains("set netclass \"SIG\""));

    // Board has not been modified before apply.
    assert_eq!(kit.shell().state.handle.latest().unwrap().rev, rev_before);

    // Selecting a row in the table selects that component on the canvas.
    let target_idx = model
        .rows
        .iter()
        .position(|r| r.cells[2].display_str() == "R1")
        .expect("R1 row present");
    let row_cbs = table_include_checkbox_bounds(&kit);
    assert!(
        target_idx < row_cbs.len(),
        "target row {target_idx} must be visible in {} rendered rows",
        row_cbs.len()
    );
    // Click the Kind cell immediately to the right of the Include checkbox on target_idx.
    kit.click_pos(egui::pos2(
        row_cbs[target_idx].max.x + 24.0,
        row_cbs[target_idx].center().y,
    ));
    assert!(
        !kit.shell().state.editor.selection.is_empty(),
        "selecting an ECO row must select the component on the canvas"
    );
}

// req: REQ_RUL_205
#[test]
fn req_rul_205_changes_presented_and_applied_only_on_accept() {
    let d = Scratch::new("req_rul_205");
    let fx = write_fixtures(&d.0);
    let mut kit = new_kit_with_panel(&fx.board);

    let initial_bytes = std::fs::read(&fx.board).unwrap();
    let initial_kicad = kit
        .shell()
        .state
        .handle
        .read(|e| e.s().unwrap().to_kicad_string());
    let initial_rev = kit.shell().state.handle.latest().unwrap().rev;

    // Plan netlist changes: board remains unchanged while presented for review.
    run_plan(&mut kit, &fx.net_two, &fx.libs, false);
    assert_eq!(kit.shell().state.handle.latest().unwrap().rev, initial_rev);

    // Discard drops the plan and leaves the board byte-identical.
    kit.click_by_name("Discard").expect("click Discard");
    wait_for_pending_eco(&mut kit, false);
    assert_eq!(kit.shell().state.handle.latest().unwrap().rev, initial_rev);
    assert!(kit.shell().state.handle.pending_eco().is_none());
    let after_discard_kicad = kit
        .shell()
        .state
        .handle
        .read(|e| e.s().unwrap().to_kicad_string());
    assert_eq!(after_discard_kicad, initial_kicad);
    assert_eq!(std::fs::read(&fx.board).unwrap(), initial_bytes);

    // Plan again and accept via Apply Changes: board is updated in one commit.
    run_plan(&mut kit, &fx.net_two, &fx.libs, false);
    kit.click_by_name("Apply Changes")
        .expect("click Apply Changes");
    wait_for_pending_eco(&mut kit, false);

    let after_snap = kit.shell().state.handle.latest().unwrap();
    assert_eq!(after_snap.rev, initial_rev + 1);
    assert!(
        after_snap.board.footprints.iter().any(|f| f.reference == "R_NEW"),
        "accepted Apply Changes must add R_NEW"
    );
    let r1 = after_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R1")
        .unwrap();
    assert_eq!(r1.value, "22k");
}

fn table_include_checkbox_bounds(kit: &UiTestKit) -> Vec<egui::Rect> {
    let opt_bounds = kit
        .find_by_name("Apply design block layouts")
        .and_then(|n| n.bounds)
        .expect("option checkbox bounds");
    let apply_bounds = kit
        .find_by_name("Apply Changes")
        .and_then(|n| n.bounds)
        .expect("Apply Changes button bounds");
    let mut boxes: Vec<egui::Rect> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::CheckBox
                && n.name.as_deref() == Some("Include")
        })
        .filter_map(|n| n.bounds)
        .filter(|b| b.min.y >= opt_bounds.max.y && b.max.y <= apply_bounds.min.y)
        .collect();
    boxes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    boxes
}

#[test]
fn unchecked_row_is_excluded() {
    let d = Scratch::new("unchecked_excl");
    let fx = write_fixtures(&d.0);
    let mut kit = new_kit_with_panel(&fx.board);

    run_plan(&mut kit, &fx.net_two, &fx.libs, false);
    let eco = kit.shell().state.handle.pending_eco().unwrap();
    let model = build_eco_table_model(&eco);
    // Find row index of Add Footprint (R_NEW).
    let add_idx = model
        .rows
        .iter()
        .position(|r| r.cells[1].display_str() == "Add Footprint")
        .expect("Add Footprint row present");
    let expected_excluded_id = eco.changes[add_idx].id.0.clone();

    let row_cbs = table_include_checkbox_bounds(&kit);
    assert_eq!(row_cbs.len(), model.rows.len(), "one Include checkbox per row");
    kit.click_pos(row_cbs[add_idx].center());
    kit.settle();

    kit.click_by_name("Apply Changes")
        .expect("click Apply Changes");
    wait_for_pending_eco(&mut kit, false);

    let after_snap = kit.shell().state.handle.latest().unwrap();
    assert!(
        !after_snap.board.footprints.iter().any(|f| f.reference == "R_NEW"),
        "unchecked Add Footprint row must be excluded from netlist.apply"
    );
    let r1 = after_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R1")
        .unwrap();
    assert_eq!(r1.value, "22k", "checked Change Value row must still apply");
    let eco_log = kit
        .shell()
        .state
        .handle
        .invoke_wait("netlist.log", Params::new());
    assert!(!eco_log.is_error, "netlist.log failed: {}", eco_log.text);

    assert!(
        eco.changes.iter().all(|c| c.included),
        "all planned changes should start included"
    );
    let mut expected_eco = (*eco).clone();
    expected_eco.exclude(&[expected_excluded_id.as_str()]);

    let mut logged_statuses = std::collections::BTreeMap::new();
    for line in eco_log.text.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(status @ ("APPLIED" | "EXCLUDED")), Some(id)) = (parts.next(), parts.next()) {
            logged_statuses.insert(id.to_string(), status);
        }
    }
    assert_eq!(
        logged_statuses.len(),
        expected_eco.changes.len(),
        "expected one APPLIED/EXCLUDED log line per planned change in netlist.log: {}",
        eco_log.text
    );
    assert_eq!(
        logged_statuses.get(&expected_excluded_id).copied(),
        Some("EXCLUDED"),
        "expected excluded ID {expected_excluded_id} on an EXCLUDED line in netlist.log: {}",
        eco_log.text
    );
    for c in &expected_eco.changes {
        let expected_tag = if c.included { "APPLIED" } else { "EXCLUDED" };
        assert_eq!(
            logged_statuses.get(&c.id.0).copied(),
            Some(expected_tag),
            "unexpected status for {} ({}) in netlist.log: {}",
            c.id.0,
            c.describe(),
            eco_log.text
        );
    }
}

#[test]
fn unrelated_command_preserves_unchecked_row() {
    let d = Scratch::new("unrel_cmd");
    let fx = write_fixtures(&d.0);
    let mut kit = new_kit_with_panel(&fx.board);

    run_plan(&mut kit, &fx.net_two, &fx.libs, false);
    let eco = kit.shell().state.handle.pending_eco().unwrap();
    let model = build_eco_table_model(&eco);
    let add_idx = model
        .rows
        .iter()
        .position(|r| r.cells[1].display_str() == "Add Footprint")
        .expect("Add Footprint row present");

    let row_cbs = table_include_checkbox_bounds(&kit);
    assert_eq!(row_cbs.len(), model.rows.len());
    kit.click_pos(row_cbs[add_idx].center());
    kit.settle();

    // Run an unrelated read-only command through the handle while the plan is pending.
    let reply = kit.shell().state.handle.invoke_wait("board.info", Params::new());
    assert!(!reply.is_error, "board.info failed: {}", reply.text);
    kit.settle();

    kit.click_by_name("Apply Changes")
        .expect("click Apply Changes");
    wait_for_pending_eco(&mut kit, false);

    let after_snap = kit.shell().state.handle.latest().unwrap();
    assert!(
        !after_snap.board.footprints.iter().any(|f| f.reference == "R_NEW"),
        "unchecked row must stay excluded after unrelated handle command"
    );
    let r1 = after_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R1")
        .unwrap();
    assert_eq!(r1.value, "22k", "checked Change Value row must still apply");
}

#[test]
fn panel_auto_shows_when_plan_becomes_pending() {
    let d = Scratch::new("auto_show");
    let fx = write_fixtures(&d.0);
    let mut kit = UiTestKit::new(Some(&fx.board), [1440, 900]).expect("headless shell starts");
    kit.shell_mut().register_default_panels();
    kit.render_initial();

    assert!(
        !kit.shell().is_panel_visible(ECO_REVIEW_PANEL_ID),
        "Netlist Changes panel should start hidden"
    );

    run_plan(&mut kit, &fx.net_two, &fx.libs, false);

    assert!(
        kit.shell().is_panel_visible(ECO_REVIEW_PANEL_ID),
        "Netlist Changes panel must auto-show when pending_eco becomes Some"
    );
    assert!(kit.find_by_name("Apply Changes").is_some());
}

#[test]
fn toggling_an_option_keeps_the_plan_group_by() {
    let d = Scratch::new("group_by");
    let fx = write_fixtures(&d.0);
    let mut kit = new_kit_with_panel(&fx.board);

    let params = Params::new()
        .text("path", fx.net_two.to_str().unwrap())
        .text("libs", fx.libs.to_str().unwrap())
        .text("group_by", "value");
    let reply = kit.shell().state.handle.invoke_wait("netlist.plan", params);
    assert!(!reply.is_error, "netlist.plan failed: {}", reply.text);
    wait_for_pending_eco(&mut kit, true);
    let gen_before = kit.shell().state.handle.pending_eco_gen();

    let option = kit
        .find_by_name("Apply design block layouts")
        .and_then(|n| n.bounds)
        .expect("option checkbox bounds");
    kit.click_pos(option.center());
    for _ in 0..200 {
        kit.step_frame();
        if kit.shell().state.handle.pending_eco_gen() != gen_before {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    kit.settle();

    assert_ne!(kit.shell().state.handle.pending_eco_gen(), gen_before, "panel must re-plan");
    let eco = kit.shell().state.handle.pending_eco().expect("re-planned eco");
    assert!(eco.options.apply_design_blocks);
    assert_eq!(eco.options.group_new_by, ArrangeGroupBy::Value);
}
