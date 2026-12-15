//! Selection Rules panel (T3.040, REQ_RUL_012, ARCH_UI_016, UIG-097, UIG-098).
//!
//! The panel lists, for the selection, each rule kind with the value that applies and its source,
//! from the resolver's explanation; an edit changes that rule or adds an override for the
//! selection.

mod common;

use std::sync::Arc;

use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_model::Board;
use ticad_rules::{RuleKind, RuleSet};
use ticad_ui::panels::selection_rules::{explain_selection, SelectionRulesPanel, Shown, Slot, PANEL_ID};
use ticad_ui::testkit::UiTestKit;

/// A rule that sets the width of the VCC tracks.
const VCC_RULE: [(&str, &str); 5] = [("name", "vcc_width"), ("kind", "track_width"), ("scope_a", "A.NetName == 'VCC'"), ("scope_b", "-"), ("values", "min=0.3 opt=0.4")];

fn start() -> UiTestKit {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.render_initial();
    let mut p = Params::new();
    for (k, v) in VCC_RULE {
        p = p.text(k, v);
    }
    let reply = invoke(&kit, "rule.add", p);
    assert!(reply.contains("vcc_width"), "{reply}");
    wait_until(&mut kit, |b| b.custom_rules.contains("vcc_width"));
    kit
}

fn invoke(kit: &UiTestKit, id: &str, p: Params) -> String {
    kit.shell().state.handle.invoke(id, p).recv().expect("reply").text
}

fn board(kit: &UiTestKit) -> Arc<Board> {
    kit.shell().state.snapshot.as_ref().expect("snapshot").board.clone()
}

fn wait_until(kit: &mut UiTestKit, done: impl Fn(&Board) -> bool) {
    for _ in 0..300 {
        kit.step_frame();
        if done(&board(kit)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the board did not reach the expected state");
}

fn select(kit: &UiTestKit, uuids: Vec<String>) {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.selection().replace(uuids)))
        .expect("Registry with a selection handle");
}

/// Refresh the panel until its rows are for the current board and selection (the resolver
/// query runs on a worker thread).
fn settle_panel(kit: &mut UiTestKit) {
    for _ in 0..500 {
        kit.step_frame();
        let shell = kit.shell_mut();
        let panel = shell.workspace.panel_mut::<SelectionRulesPanel>(PANEL_ID).expect("selection rules panel registered");
        if panel.refresh(&shell.state) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the panel did not finish its resolver query");
}

fn panel(kit: &UiTestKit) -> &SelectionRulesPanel {
    kit.shell().workspace.panel::<SelectionRulesPanel>(PANEL_ID).expect("panel")
}

fn edit(kit: &mut UiTestKit, kind: RuleKind, slot: Slot, text: &str) -> Result<(), String> {
    let shell = kit.shell_mut();
    let panel = shell.workspace.panel_mut::<SelectionRulesPanel>(PANEL_ID).expect("panel");
    panel.edit_value(&mut shell.state, &kind, slot, text)
}

fn track_on_net(b: &Board, net: &str, skip: usize) -> String {
    b.tracks.iter().filter(|t| b.net_name(t.net) == net).nth(skip).unwrap_or_else(|| panic!("a track on {net}")).uuid.clone()
}

fn track_not_on(b: &Board, net: &str) -> String {
    b.tracks.iter().find(|t| !t.net.is_none() && b.net_name(t.net) != net).expect("another track").uuid.clone()
}

// req: REQ_RUL_012
#[test]
fn req_rul_012_shows_resolved_rules_for_selected_track() {
    let mut kit = start();
    let b = board(&kit);
    let t = track_on_net(&b, "VCC", 0);
    select(&kit, vec![t.clone()]);
    settle_panel(&mut kit);
    let p = panel(&kit);
    assert_eq!(p.shown_selection(), Some(&[t.clone()][..]));
    let w = p.row(&RuleKind::TrackWidth).expect("track width applies to a track");
    assert_eq!(w.min, Shown::One(Some(300_000)));
    assert_eq!(w.opt, Shown::One(Some(400_000)));
    assert_eq!(w.source, Shown::One("vcc_width".to_owned()));
    let c = p.row(&RuleKind::Clearance).expect("clearance applies to a track");
    assert!(matches!(&c.source, Shown::One(s) if !s.is_empty()), "the clearance names its source: {:?}", c.source);

    // Two tracks whose width comes from different sources show "(mixed)" (UIG-097).
    let other = track_not_on(&b, "VCC");
    select(&kit, vec![t, other]);
    settle_panel(&mut kit);
    let w = panel(&kit).row(&RuleKind::TrackWidth).expect("track width");
    assert_eq!(w.source, Shown::Mixed);
    assert_eq!(w.opt, Shown::Mixed);

    // Editing the value of the rule that applies changes that rule.
    let t = track_on_net(&b, "VCC", 0);
    select(&kit, vec![t]);
    settle_panel(&mut kit);
    edit(&mut kit, RuleKind::TrackWidth, Slot::Min, "0.25 + 0.1").expect("edit accepted");
    wait_until(&mut kit, |b| b.custom_rules.contains("min 0.35mm"));
    let rs = RuleSet::parse(&board(&kit).custom_rules);
    assert_eq!(rs.len(), 1, "no rule was added");
    let v = &rs.iter().next().unwrap().values.0[0].1;
    assert_eq!((v.min, v.opt), (Some(350_000), Some(400_000)), "only the minimum changed");
    settle_panel(&mut kit);
    assert_eq!(panel(&kit).row(&RuleKind::TrackWidth).unwrap().min, Shown::One(Some(350_000)));

    // Invalid values are refused with a reason and change nothing (UIG-098).
    let before = board(&kit).custom_rules.clone();
    assert!(edit(&mut kit, RuleKind::TrackWidth, Slot::Min, "wide").is_err());
    let err = edit(&mut kit, RuleKind::TrackWidth, Slot::Min, "-1").expect_err("negative");
    assert_eq!(panel(&kit).error(), Some(err.as_str()));
    kit.settle();
    assert_eq!(board(&kit).custom_rules, before);
}

// req: REQ_RUL_012
#[test]
fn req_rul_012_edit_creates_override_for_selection() {
    let mut kit = start();
    let b = board(&kit);
    let (t1, t2) = (track_on_net(&b, "VCC", 0), track_on_net(&b, "VCC", 1));
    let before = explain_selection(&b, std::slice::from_ref(&t2));
    select(&kit, vec![t1.clone()]);
    settle_panel(&mut kit);

    // With override mode on, an edit adds a rule scoped to the selection instead of changing
    // the rule that applies.
    kit.shell_mut().workspace.panel_mut::<SelectionRulesPanel>(PANEL_ID).unwrap().set_override_mode(true);
    edit(&mut kit, RuleKind::TrackWidth, Slot::Min, "0.5mm").expect("edit accepted");
    wait_until(&mut kit, |b| b.custom_rules.contains("selection_track_width_1"));
    let b = board(&kit);
    let rs = RuleSet::parse(&b.custom_rules);
    let r = rs.iter().find(|r| r.name == "selection_track_width_1").expect("override rule");
    assert_eq!(r.values.0[0].1.min, Some(500_000));
    assert!(b.custom_rules.contains(&format!("A.UUID == '{t1}'")), "{}", b.custom_rules);
    assert_eq!(rs.iter().find(|r| r.name == "vcc_width").unwrap().values.0[0].1.min, Some(300_000), "the net rule is kept");

    settle_panel(&mut kit);
    let w = panel(&kit).row(&RuleKind::TrackWidth).unwrap().clone();
    assert_eq!((w.min, w.source), (Shown::One(Some(500_000)), Shown::One("selection_track_width_1".to_owned())));
    assert_eq!(explain_selection(&b, std::slice::from_ref(&t2)), before, "another track on the net keeps its rules");

    // A value from the net class (no custom rule) also gets an override, here for two tracks.
    kit.shell_mut().workspace.panel_mut::<SelectionRulesPanel>(PANEL_ID).unwrap().set_override_mode(false);
    select(&kit, vec![t1.clone(), t2.clone()]);
    settle_panel(&mut kit);
    let c = panel(&kit).row(&RuleKind::Clearance).unwrap().clone();
    assert!(matches!(&c.source, Shown::One(s) if !s.contains('_')), "the clearance comes from a class or the board: {:?}", c.source);
    edit(&mut kit, RuleKind::Clearance, Slot::Min, "0.6").expect("edit accepted");
    wait_until(&mut kit, |b| b.custom_rules.contains("selection_clearance_1"));
    let b = board(&kit);
    assert!(b.custom_rules.contains(&format!("(A.UUID == '{t1}') || (A.UUID == '{t2}')")), "{}", b.custom_rules);
    settle_panel(&mut kit);
    assert_eq!(panel(&kit).row(&RuleKind::Clearance).unwrap().min, Shown::One(Some(600_000)));
}

// req: REQ_RUL_012
#[test]
fn req_rul_012_updates_on_selection_change() {
    let mut kit = start();
    let b = board(&kit);
    let t = track_on_net(&b, "VCC", 0);
    select(&kit, vec![t.clone()]);
    settle_panel(&mut kit);
    assert!(panel(&kit).row(&RuleKind::TrackWidth).is_some());

    let via = b.vias.iter().next().expect("a via").uuid.clone();
    select(&kit, vec![via.clone()]);
    settle_panel(&mut kit);
    let p = panel(&kit);
    assert_eq!(p.shown_selection(), Some(&[via][..]));
    assert!(p.row(&RuleKind::ViaDiameter).is_some(), "a via shows its via rules: {:?}", p.rows());

    select(&kit, Vec::new());
    settle_panel(&mut kit);
    assert!(panel(&kit).rows().is_empty(), "nothing selected, nothing shown");

    // The rows also follow board changes: a new rule for the selected track shows up.
    select(&kit, vec![t]);
    settle_panel(&mut kit);
    let p = Params::new().text("name", "late").text("kind", "track_width").text("scope_a", "A.NetName == 'VCC'").text("scope_b", "-").text("values", "min=0.45");
    invoke(&kit, "rule.add", p);
    wait_until(&mut kit, |b| b.custom_rules.contains("\"late\""));
    settle_panel(&mut kit);
    assert_eq!(panel(&kit).row(&RuleKind::TrackWidth).unwrap().source, Shown::One("late".to_owned()));
}
