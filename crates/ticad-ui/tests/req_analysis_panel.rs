//! T3.114: the Analysis panel and the analysis overlay (ARCH_SIG_003, ARCH_REND_004,
//! ARCH_UI_010), with stub analyses in place of the screening analyses.

mod common;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_core::jobs::JobCtx;
use ticad_core::Snapshot;
use ticad_engine::command::Params as CommandParams;
use ticad_geom::ItemRef;
use ticad_model::units::{Point, Rect};
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayPrimitive};
use ticad_render::{TokenModel, ViewRequest};
use ticad_signal::analysis::{
    Analyses, Analysis, AnalysisResult, Cell, Column, Overlay, Param, ParamValue, Params, Row, Schema,
};
use ticad_ui::overlays::analysis::{ramp_colour, AnalysisOverlayProvider};
use ticad_ui::overlays::OverlayProvider;
use ticad_ui::panels::analysis::PANEL_ID;
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::{Screenshot, UiTestKit};

const BOARD: &str = "pic_programmer/pic_programmer.kicad_pcb";

/// Tracks of the board long enough to see at the fitted zoom, in board order.
fn long_tracks(s: &Snapshot, n: usize) -> Vec<u32> {
    s.board
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let (a, b) = t.endpoints();
            (a.x - b.x).abs().max((a.y - b.y).abs()) > 3_000_000
        })
        .map(|(i, _)| i as u32)
        .take(n)
        .collect()
}

/// A coupling-like result: one row per victim segment, value = row number.
struct CouplingStub;

impl Analysis for CouplingStub {
    fn id(&self) -> &'static str {
        "coupling"
    }
    fn params(&self) -> Schema {
        vec![Param {
            name: "min_length",
            unit: "mm",
            default: ParamValue::Length(1_000_000),
            doc: "Shortest parallel run.",
        }]
    }
    fn run(&self, s: &Snapshot, p: &Params, _: &JobCtx) -> AnalysisResult {
        let min = p.length("min_length").unwrap_or(0) as f64 / 1e6;
        let mut rows = Vec::new();
        let mut values = Vec::new();
        for (row, &i) in long_tracks(s, 12).iter().enumerate() {
            let item = ItemRef::Track(i);
            values.push((item, row as f64));
            rows.push(Row {
                cells: vec![
                    Cell::Text(format!("victim-{row:02}")),
                    Cell::Num(min),
                    Cell::Int(row as i64),
                ],
                items: vec![item],
            });
        }
        AnalysisResult {
            columns: vec![
                Column::new("victim"),
                Column::with_unit("length", "mm"),
                Column::new("coefficient"),
            ],
            rows,
            overlay: Some(Overlay::new("", values)),
            ..AnalysisResult::default()
        }
    }
}

/// Impedance per segment: 40, 50 and 60 ohm in turn.
struct ImpedanceStub;

impl Analysis for ImpedanceStub {
    fn id(&self) -> &'static str {
        "impedance"
    }
    fn params(&self) -> Schema {
        Vec::new()
    }
    fn run(&self, s: &Snapshot, _: &Params, _: &JobCtx) -> AnalysisResult {
        let mut rows = Vec::new();
        let mut values = Vec::new();
        for (row, &i) in long_tracks(s, 3).iter().enumerate() {
            let ohm = 40.0 + 10.0 * row as f64;
            let item = ItemRef::Track(i);
            values.push((item, ohm));
            rows.push(Row { cells: vec![Cell::Num(ohm)], items: vec![item] });
        }
        AnalysisResult {
            columns: vec![Column::with_unit("impedance", "ohm")],
            rows,
            overlay: Some(Overlay::new("ohm", values)),
            ..AnalysisResult::default()
        }
    }
}

/// Route grades per net: the overlay unit names the column holding the grade letter.
struct QualityStub;

impl Analysis for QualityStub {
    fn id(&self) -> &'static str {
        "quality"
    }
    fn params(&self) -> Schema {
        Vec::new()
    }
    fn run(&self, s: &Snapshot, _: &Params, _: &JobCtx) -> AnalysisResult {
        let tracks = long_tracks(s, 4);
        let mut rows = Vec::new();
        let mut values = Vec::new();
        for (row, (pair, grade)) in tracks.chunks(2).zip(["A", "C"]).enumerate() {
            let items: Vec<ItemRef> = pair.iter().map(|&i| ItemRef::Track(i)).collect();
            values.extend(items.iter().map(|&i| (i, (1 + 2 * row) as f64)));
            rows.push(Row {
                cells: vec![Cell::Text(format!("net-{row}")), Cell::Text(grade.into())],
                items,
            });
        }
        AnalysisResult {
            columns: vec![Column::new("net"), Column::new("grade")],
            rows,
            overlay: Some(Overlay::new("grade", values)),
            ..AnalysisResult::default()
        }
    }
}

fn start(analysis: Arc<dyn Analysis>) -> UiTestKit {
    // A scheduler of its own: a running analysis of another test would disable Run.
    let mut kit = UiTestKit::with_corpus_board_private_jobs(&common::corpus_board(BOARD), [1400, 900])
        .expect("headless UiTestKit opens a corpus board copy");
    // The stub stands in place of the shipped analyses, so it is the one the panel offers.
    let mut stubs = Analyses::default();
    stubs.register(analysis).expect("register the stub");
    kit.shell_mut()
        .state
        .analysis()
        .expect("the shell has a registry")
        .set_analyses(stubs);
    let workspace = &mut kit.shell_mut().workspace;
    assert!(workspace.show_panel(PANEL_ID), "the Analysis panel is registered");
    assert!(workspace.dock_panel(PANEL_ID, DockEdge::Trailing));
    kit.render_initial();
    kit.settle();
    kit
}

fn wait_for(kit: &mut UiTestKit, what: &str, mut ready: impl FnMut(&mut UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        if ready(kit) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; names: {:?}",
            names(kit)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn names(kit: &UiTestKit) -> Vec<String> {
    kit.widget_tree().into_iter().filter_map(|n| n.name).collect()
}

fn has_name(kit: &UiTestKit, part: &str) -> bool {
    names(kit).iter().any(|n| n.contains(part))
}

/// Run the panel's analysis with its button and wait for its table.
fn run_from_panel(kit: &mut UiTestKit, id: &str, row: &str) {
    // A click on a disabled button is dropped.
    wait_for(kit, "an enabled Run button", |kit| {
        kit.find_by_name("Run").is_some_and(|n| !n.disabled)
    });
    kit.click_by_name("Run").expect("the Run button");
    wait_for(kit, "the result table", |kit| {
        kit.shell_mut().state.analysis().unwrap().result(id).is_some() && has_name(kit, row)
    });
}

fn snapshot(kit: &UiTestKit) -> Arc<Snapshot> {
    kit.shell().state.snapshot.clone().expect("a board is open")
}

/// The analysis overlay alone, assembled for a view of the whole board.
fn overlay(kit: &UiTestKit) -> OverlayList {
    let snap = snapshot(kit);
    let b = snap.board.bbox();
    let size = (b.width() as f64 / 1e6 * 1.2, b.height() as f64 / 1e6 * 1.2);
    let c = b.center();
    let view = ViewRequest {
        center_mm: Some((c.x as f64 / 1e6, c.y as f64 / 1e6)),
        size_mm: Some(size),
        px: Some((1200, (1200.0 * size.1 / size.0) as u32)),
        ..ViewRequest::default()
    }
    .resolve(&snap.board, &TokenModel::default());
    let handle = kit.shell().state.analysis().unwrap();
    let mut out = OverlayList::new();
    let provider = AnalysisOverlayProvider::new(handle);
    provider.build(&snap, &kit.shell().state.editor, &view, &mut out);
    let deadline = Instant::now() + Duration::from_secs(10);
    while provider.is_pending() {
        assert!(Instant::now() < deadline, "the overlay worker did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    out
}

fn line_colours(list: &OverlayList) -> Vec<((Point, Point), [u8; 4])> {
    let point = |p: (f64, f64)| Point::new((p.0 * 1e6).round() as i64, (p.1 * 1e6).round() as i64);
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Line { a_mm, b_mm, color: OverlayColor::Rgba(c), .. } => {
                Some(((point(*a_mm), point(*b_mm)), *c))
            }
            _ => None,
        })
        .collect()
}

fn labels(list: &OverlayList) -> Vec<String> {
    list.primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Canvas pixels within a few levels of `rgba`.
fn canvas_pixels(kit: &UiTestKit, rgba: [u8; 4]) -> usize {
    let canvas = kit.regions().canvas.expect("canvas region");
    let shot: Screenshot = kit.screenshot_region(canvas);
    shot.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (0..3).all(|i| p[i].abs_diff(rgba[i]) <= 6))
        .count()
}

fn send(kit: &mut UiTestKit, id: &str, params: CommandParams) {
    kit.shell_mut().state.send_command(id, params);
    // As the input or remote call that sends a command does, ask for a frame.
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();
}

// req: REQ_RUL_190
#[test]
fn req_rul_190_coupling_result_shown_as_overlay_and_table() {
    let mut kit = start(Arc::new(CouplingStub));
    assert!(has_name(&kit, "Run the analysis"), "the empty table says how to fill it (UIG-103)");
    let top = ramp_colour(1.0);
    let before = canvas_pixels(&kit, top);

    run_from_panel(&mut kit, "coupling", "victim-00");
    let handle = kit.shell().state.analysis().unwrap();
    assert_eq!(handle.overlay().as_deref(), Some("coupling"), "a panel run shows its overlay");
    assert!(has_name(&kit, "victim-00 | "), "the table has a row per victim");
    assert!(
        canvas_pixels(&kit, top) > before + 10,
        "the canvas draws the highest value in the top ramp colour"
    );

    // Off and on again by the command, as tl and MCP would.
    send(&mut kit, "view.analysis_overlay", CommandParams::new().text("id", "off"));
    assert_eq!(handle.overlay(), None);
    assert!(overlay(&kit).is_empty());
    assert_eq!(canvas_pixels(&kit, top), before);
    send(&mut kit, "view.analysis_overlay", CommandParams::new().text("id", "coupling"));
    assert!(!overlay(&kit).is_empty());

    // Selecting a row selects and frames its items.
    let snap = snapshot(&kit);
    let track = long_tracks(&snap, 12)[2];
    let uuid = snap.board.tracks.iter().nth(track as usize).unwrap().uuid.clone();
    let view_before = kit.shell().state.editor.view.clone();
    let row = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref().is_some_and(|s| s.starts_with("victim-02 | ")))
        .and_then(|n| n.bounds)
        .expect("the third row is visible");
    kit.click_pos(row.center());
    let selected: HashSet<String> =
        kit.shell().state.editor.selection.items().iter().cloned().collect();
    assert_eq!(selected, HashSet::from([uuid]));
    assert_ne!(kit.shell().state.editor.view, view_before, "the items are framed");
}

// req: REQ_RUL_189
#[test]
fn req_rul_189_overlay_colours_segments_with_legend() {
    let mut kit = start(Arc::new(ImpedanceStub));
    run_from_panel(&mut kit, "impedance", "50");
    let snap = snapshot(&kit);
    let lines = line_colours(&overlay(&kit));
    for (row, &i) in long_tracks(&snap, 3).iter().enumerate() {
        let track = snap.board.tracks.iter().nth(i as usize).unwrap();
        let (a, b) = track.endpoints();
        let drawn = Rect::from_points(a, b);
        let colour = ramp_colour(row as f64 / 2.0);
        assert!(
            lines.iter().any(|((p, q), c)| *c == colour && Rect::from_points(*p, *q) == drawn),
            "segment {row} is drawn in its ramp colour"
        );
    }
    let list = overlay(&kit);
    let text = labels(&list);
    for wanted in ["Impedance", "40 ohm", "60 ohm"] {
        assert!(text.iter().any(|t| t.contains(wanted)), "legend says {wanted:?}: {text:?}");
    }
    let swatches: HashSet<[u8; 4]> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Rect { fill: Some(OverlayColor::Rgba(c)), .. } => Some(*c),
            _ => None,
        })
        .collect();
    assert!(swatches.contains(&ramp_colour(0.0)) && swatches.contains(&ramp_colour(1.0)));
    assert!(has_name(&kit, "Impedance (ohm)"), "the unit heads its column (UIG-101)");
}

// req: REQ_RUL_199
#[test]
fn req_rul_199_grades_drawn_on_board() {
    let mut kit = start(Arc::new(QualityStub));
    let top = ramp_colour(1.0);
    let before = canvas_pixels(&kit, top);
    // Run by command, as an agent would, then switch the overlay on.
    send(&mut kit, "analysis.run", CommandParams::new().text("id", "quality"));
    wait_for(&mut kit, "the grades", |kit| has_name(kit, "net-1 | C"));
    assert!(overlay(&kit).is_empty(), "not shown until switched on");
    send(&mut kit, "view.analysis_overlay", CommandParams::new().text("id", "quality"));
    wait_for(&mut kit, "the drawn grades", |kit| canvas_pixels(kit, top) > before + 10);
    let list = overlay(&kit);
    let text = labels(&list);
    for grade in ["A", "C"] {
        assert!(text.iter().any(|t| t == grade), "grade {grade} is written on the board: {text:?}");
    }
    let colours: HashSet<[u8; 4]> = line_colours(&list).into_iter().map(|l| l.1).collect();
    assert!(colours.contains(&ramp_colour(0.0)) && colours.contains(&ramp_colour(1.0)));
}

#[test]
fn analysis_panel_marks_stale_result() {
    let mut kit = start(Arc::new(CouplingStub));
    run_from_panel(&mut kit, "coupling", "victim-00");
    assert!(!has_name(&kit, "Stale"), "a fresh result is not stale");
    assert!(!labels(&overlay(&kit)).iter().any(|t| t.contains("Stale")));

    let rev = snapshot(&kit).rev;
    let move_u1 = CommandParams::new().text("reference", "U1").text("x", "12.5mm").text("y", "30mm");
    send(&mut kit, "place.move", move_u1);
    wait_for(&mut kit, "the edit", |kit| snapshot(kit).rev != rev);
    wait_for(&mut kit, "the stale mark", |kit| has_name(kit, "Stale"));
    assert!(labels(&overlay(&kit)).iter().any(|t| t.contains("Stale")));

    run_from_panel(&mut kit, "coupling", "victim-00");
    wait_for(&mut kit, "a fresh result", |kit| !has_name(kit, "Stale"));
}
