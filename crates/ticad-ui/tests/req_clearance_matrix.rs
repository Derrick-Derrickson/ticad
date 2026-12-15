//! Class-to-class clearance matrix (T3.039, REQ_RUL_030, ARCH_UI_016, ARCH_RULE_001, UIG-098).
//!
//! The matrix is a view of the custom rules: an edit writes a two-scope clearance rule, a rule
//! written by hand in that form shows in the matrix, and the resolver and DRC use the value.

mod common;

use std::sync::Arc;

use ticad_drc::DrcOptions;
use ticad_engine::command::Params;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, LayerId};
use ticad_rules::class_matrix::PairType;
use ticad_rules::{Resolver, RuleSet, Subject};
use ticad_ui::panels::clearance_matrix::{ClearanceMatrixPanel, PANEL_ID};
use ticad_ui::testkit::UiTestKit;

const MM: i64 = 1_000_000;

/// pic_programmer with its project's POWER class (GND and VCC). The kit copies only the board
/// file, so the class is set up by command as the project file defines it.
fn start() -> UiTestKit {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.render_initial();
    let reply = invoke(&kit, "netclass.set", Params::new().text("name", "POWER").text("settings", "clearance=0.28 nets=GND,VCC"));
    for _ in 0..200 {
        kit.step_frame();
        if board(&kit).rules.netclasses().iter().any(|c| c.name == "POWER") {
            return kit;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("netclass.set did not add POWER: {reply}");
}

fn board(kit: &UiTestKit) -> Arc<Board> {
    kit.shell().state.snapshot.as_ref().expect("snapshot").board.clone()
}

/// Wait until the board revision moves past `from`, so the command has been applied.
fn wait_for_change(kit: &mut UiTestKit, from: &str) {
    for _ in 0..200 {
        kit.step_frame();
        if board(kit).custom_rules != from {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the edit did not change the rules");
}

/// Set a cell through the panel, with the pair type and layer selected first.
fn edit(kit: &mut UiTestKit, pair: PairType, layer: Option<LayerId>, row: &str, col: &str, text: &str) -> Result<(), String> {
    let before = board(kit).custom_rules.clone();
    let shell = kit.shell_mut();
    let panel = shell.workspace.panel_mut::<ClearanceMatrixPanel>(PANEL_ID).expect("clearance matrix panel registered");
    panel.set_pair(pair);
    panel.set_layer(layer);
    let r = panel.edit_cell(&mut shell.state, row, col, text);
    if r.is_ok() {
        wait_for_change(kit, &before);
    }
    r
}

/// The value and rule the panel shows for a cell.
fn shown(kit: &mut UiTestKit, pair: PairType, layer: Option<LayerId>, row: &str, col: &str) -> (i64, Option<String>) {
    let b = board(kit);
    let panel = kit.shell_mut().workspace.panel_mut::<ClearanceMatrixPanel>(PANEL_ID).expect("panel");
    panel.set_pair(pair);
    panel.set_layer(layer);
    let c = panel.cell(&b, row, col);
    (c.clearance, c.rule)
}

fn invoke(kit: &UiTestKit, id: &str, p: Params) -> String {
    kit.shell().state.handle.invoke(id, p).recv().expect("reply").text
}

// req: REQ_RUL_030
#[test]
fn req_rul_030_cell_edit_sets_class_pair_clearance() {
    let mut kit = start();
    let b = board(&kit);
    assert_eq!(ClearanceMatrixPanel::classes(&b), vec!["Default".to_owned(), "POWER".to_owned()]);
    let (before, rule) = shown(&mut kit, PairType::Any, None, "POWER", "Default");
    assert_eq!(rule, None, "no rule holds the cell yet: the net classes give {before}");

    edit(&mut kit, PairType::Any, None, "POWER", "Default", "0.1 + 0.3mm").expect("edit accepted");
    let rs = RuleSet::parse(&board(&kit).custom_rules);
    let r = rs.iter().find(|r| r.name == "clearance_Default_POWER").expect("the edit adds a rule for the class pair");
    let text = board(&kit).custom_rules.clone();
    assert!(text.contains("(A.NetClass == 'Default') && (B.NetClass == 'POWER')"), "two-scope condition: {text}");
    assert_eq!(r.values.0.len(), 1);
    assert_eq!(r.values.0[0].1.min, Some(400_000));
    // The cell is the same either way round for a pair of one type.
    assert_eq!(shown(&mut kit, PairType::Any, None, "POWER", "Default"), (400_000, Some("clearance_Default_POWER".into())));
    assert_eq!(shown(&mut kit, PairType::Any, None, "Default", "POWER"), (400_000, Some("clearance_Default_POWER".into())));

    // A second edit changes the same rule instead of adding one.
    edit(&mut kit, PairType::Any, None, "Default", "POWER", "0.35").expect("edit accepted");
    let rs = RuleSet::parse(&board(&kit).custom_rules);
    assert_eq!(rs.iter().filter(|r| r.name.starts_with("clearance_Default_POWER")).count(), 1);
    assert_eq!(shown(&mut kit, PairType::Any, None, "POWER", "Default").0, 350_000);

    // Invalid values are refused with a reason, and the board is not changed (UIG-098).
    let text = board(&kit).custom_rules.clone();
    let err = edit(&mut kit, PairType::Any, None, "POWER", "Default", "wide").expect_err("not a length");
    assert!(!err.is_empty());
    let err = edit(&mut kit, PairType::Any, None, "POWER", "Default", "-0.2").expect_err("negative");
    let panel = kit.shell().workspace.panel::<ClearanceMatrixPanel>(PANEL_ID).expect("panel");
    assert_eq!(panel.error(), Some(err.as_str()));
    kit.settle();
    assert_eq!(board(&kit).custom_rules, text, "a refused edit leaves the rules alone");

    // The edit is one undo step.
    invoke(&kit, "edit.undo", Params::new());
    kit.settle();
    for _ in 0..50 {
        kit.step_frame();
    }
    let rs = RuleSet::parse(&board(&kit).custom_rules);
    assert_eq!(rs.iter().find(|r| r.name == "clearance_Default_POWER").and_then(|r| r.values.0[0].1.min), Some(400_000));

    // The table shows the class names and the values, a cell no rule holds in parentheses.
    let b = board(&kit);
    let panel = kit.shell().workspace.panel::<ClearanceMatrixPanel>(PANEL_ID).expect("panel");
    let model = panel.model(&b, ticad_model::numeric::LengthUnit::Mm);
    assert_eq!(model.columns.len(), 3);
    assert_eq!(model.columns[1].header_label(), "Default (mm)");
    let cell = |r: usize, c: usize| model.rows[r].cells[c].display_str().to_owned();
    assert_eq!(cell(1, 0), "POWER");
    assert_eq!(cell(1, 1), "0.4");
    assert_eq!(cell(0, 2), "0.4");
    assert!(cell(0, 1).starts_with('('), "Default to Default comes from the class: {}", cell(0, 1));
}

// req: REQ_RUL_030
#[test]
fn req_rul_030_per_layer_and_pair_type() {
    let mut kit = start();
    let (f, bc) = (LayerId::F_CU, LayerId::B_CU);
    let track_pad = PairType::parse("track-pad").unwrap();
    edit(&mut kit, track_pad, Some(f), "POWER", "Default", "0.5").expect("edit accepted");
    let text = board(&kit).custom_rules.clone();
    assert!(text.contains("(layer F.Cu)"), "{text}");
    assert!(text.contains("(A.Type == 'Track')) && (B.Type == 'Pad')"), "{text}");

    // Only that pair type, that layer and that orientation (a POWER track to a Default pad).
    let name = Some("clearance_POWER_Default_track_pad_F_Cu".to_owned());
    assert_eq!(shown(&mut kit, track_pad, Some(f), "POWER", "Default"), (500_000, name.clone()));
    assert_eq!(shown(&mut kit, track_pad, Some(bc), "POWER", "Default").1, None);
    assert_eq!(shown(&mut kit, track_pad, None, "POWER", "Default").1, None);
    assert_eq!(shown(&mut kit, PairType::Any, Some(f), "POWER", "Default").1, None);
    assert_eq!(shown(&mut kit, track_pad, Some(f), "Default", "POWER").1, None, "a Default track to a POWER pad is another cell");
    // In the command, `pad-track` names the same cell with the classes the other way round.
    let before = board(&kit).custom_rules.clone();
    let p = Params::new().text("row", "Default").text("col", "POWER").text("mm", "0.6").text("pair", "pad-track").text("layer", "F.Cu");
    let reply = invoke(&kit, "clearance.set_class_pair", p);
    assert!(reply.contains("clearance_POWER_Default_track_pad_F_Cu"), "{reply}");
    wait_for_change(&mut kit, &before);
    assert_eq!(shown(&mut kit, track_pad, Some(f), "POWER", "Default"), (600_000, name));

    // A rule for every layer applies on each layer until a layer rule follows it.
    edit(&mut kit, PairType::Any, None, "POWER", "POWER", "0.45").expect("edit accepted");
    assert_eq!(shown(&mut kit, PairType::Any, Some(bc), "POWER", "POWER"), (450_000, Some("clearance_POWER_POWER".into())));
    assert_eq!(shown(&mut kit, PairType::parse("via-via").unwrap(), Some(bc), "POWER", "POWER").0, 450_000);

    // A rule written by hand that fits the pattern shows in the matrix, and an edit changes it.
    let reply = invoke(
        &kit,
        "rule.add",
        Params::new()
            .text("name", "hand_written")
            .text("kind", "clearance")
            .text("scope_a", "A.NetClass == 'POWER' && A.Type == 'Via'")
            .text("scope_b", "B.Type == 'Via' && B.NetClass == 'Default'")
            .text("values", "0.7"),
    );
    assert!(reply.contains("hand_written"), "{reply}");
    let via_via = PairType::parse("via-via").unwrap();
    for _ in 0..100 {
        kit.step_frame();
        if board(&kit).custom_rules.contains("hand_written") {
            break;
        }
    }
    assert_eq!(shown(&mut kit, via_via, None, "Default", "POWER"), (700_000, Some("hand_written".into())));
    edit(&mut kit, via_via, None, "POWER", "Default", "0.75").expect("edit accepted");
    let rs = RuleSet::parse(&board(&kit).custom_rules);
    assert_eq!(rs.iter().find(|r| r.name == "hand_written").and_then(|r| r.values.0[0].1.min), Some(750_000));
    assert!(!rs.iter().any(|r| r.name.contains("via_via")), "no second rule for the cell");

    // A layer that is not a copper layer of the board is refused by the command.
    let reply = invoke(
        &kit,
        "clearance.set_class_pair",
        Params::new().text("row", "POWER").text("col", "Default").text("mm", "0.3").text("layer", "In7.Cu"),
    );
    assert!(reply.contains("not a copper layer"), "{reply}");
    let reply = invoke(&kit, "clearance.set_class_pair", Params::new().text("row", "Nope").text("col", "Default").text("mm", "0.3"));
    assert!(reply.contains("no net class named Nope"), "{reply}");
}

/// The first track on `layer` of a net in `class`.
fn track_of(b: &Board, class: &str, layer: LayerId) -> usize {
    b.tracks
        .iter()
        .position(|t| t.layer == layer && !t.net.is_none() && b.net_params(t.net).map_or("Default", |k| k.name) == class)
        .unwrap_or_else(|| panic!("a {class} track on {}", layer.name()))
}

// req: REQ_RUL_030
#[test]
fn req_rul_030_resolver_and_drc_use_matrix_value() {
    let mut kit = start();
    let bc = LayerId::B_CU;
    let b = board(&kit);
    let (p, d) = (track_of(&b, "POWER", bc), track_of(&b, "Default", bc));
    let clearance = |b: &Board, layer: Option<LayerId>| {
        let res = Resolver::new(b);
        let (pp, dp) = (ticad_geom::index::track_prims(&b.tracks[p]), ticad_geom::index::track_prims(&b.tracks[d]));
        let sp = Subject { item: ItemRef::Track(p as u32), net: b.tracks[p].net, prims: &pp };
        let sd = Subject { item: ItemRef::Track(d as u32), net: b.tracks[d].net, prims: &dp };
        res.clearance(b, sp, sd, layer)
    };
    let before = clearance(&b, Some(bc));
    assert!(before < 2 * MM);

    edit(&mut kit, PairType::parse("track-track").unwrap(), Some(bc), "POWER", "Default", "2mm").expect("edit accepted");
    let b = board(&kit);
    assert_eq!(clearance(&b, Some(bc)), 2 * MM, "the resolver uses the matrix value on B.Cu");
    assert_eq!(clearance(&b, Some(LayerId::F_CU)), before, "and only on B.Cu");

    let idx = CopperIndex::build(&b);
    let v = ticad_drc::run(&b, &idx, &DrcOptions::default());
    let hits: Vec<_> = v.iter().filter(|v| v.kind == "clearance" && v.required == Some(2 * MM)).collect();
    assert!(!hits.is_empty(), "DRC reports POWER to Default tracks closer than 2 mm");
    for h in &hits {
        assert_eq!(h.layer, Some(bc));
        assert!(h.items.iter().all(|i| matches!(i, ItemRef::Track(_))), "{:?}", h.items);
    }
}
