//! Acceptance and behaviour tests for the Netlist Changes review panel (T2.552).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ticad_engine::command::{Params, Value};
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
    let opt_bounds = kit
        .find_by_name("Apply design block layouts")
        .and_then(|n| n.bounds)
        .expect("option checkbox bounds");
    // Click on row 0 inside the table body (below filter bar + header).
    kit.click_pos(egui::pos2(opt_bounds.min.x + 80.0, opt_bounds.max.y + 80.0));
    // Move focus through rows with ArrowDown to hit a row with a board footprint UUID.
    for _ in 0..model.rows.len() {
        press_key(&mut kit, egui::Key::ArrowDown);
        if !kit.shell().state.editor.selection.is_empty() {
            break;
        }
    }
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
    let initial_rev = kit.shell().state.handle.latest().unwrap().rev;

    // Plan netlist changes: board remains unchanged while presented for review.
    run_plan(&mut kit, &fx.net_two, &fx.libs, false);
    assert_eq!(kit.shell().state.handle.latest().unwrap().rev, initial_rev);

    // Discard drops the plan and leaves the board byte-identical.
    kit.click_by_name("Discard").expect("click Discard");
    wait_for_pending_eco(&mut kit, false);
    assert_eq!(kit.shell().state.handle.latest().unwrap().rev, initial_rev);
    assert!(kit.shell().state.handle.pending_eco().is_none());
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

fn press_key(kit: &mut UiTestKit, key: egui::Key) {
    kit.feed_event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.feed_event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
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

    // Click on row 0 in column 0 (Include checkbox) below the filter bar and header row.
    let opt_bounds = kit
        .find_by_name("Apply design block layouts")
        .and_then(|n| n.bounds)
        .expect("option checkbox bounds");
    kit.click_pos(egui::pos2(opt_bounds.min.x + 20.0, opt_bounds.max.y + 95.0));

    if add_idx > 0 {
        press_key(&mut kit, egui::Key::Home);
        for _ in 0..add_idx {
            press_key(&mut kit, egui::Key::ArrowDown);
        }
        press_key(&mut kit, egui::Key::Space);
    }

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
}
