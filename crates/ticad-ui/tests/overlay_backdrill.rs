use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::units::{DisplayUnits, UnitsHandle};
use ticad_model::board::{Board, DrillInfo, UnusedLayers, Via};
use ticad_model::numeric::LengthUnit;
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Padstack, barrel_length};
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;
use ticad_model::{LayerId, NetId, to_mm};
use ticad_render::View;
use ticad_render::overlay::{OverlayList, OverlayPrimitive, StrokePattern};
use ticad_render::scene::SceneLayer;
use ticad_ui::overlays::backdrill::BackdrillProvider;
use ticad_ui::overlays::labels::LabelsProvider;
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};
use ticad_ui::widgets::fields::format_length_readout;

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn four_layer_board() -> Board {
    let mut b = Board::new();
    b.stack = LayerStack::default_for(
        &[
            "F.Cu".into(),
            "In1.Cu".into(),
            "In2.Cu".into(),
            "B.Cu".into(),
        ],
        1_600_000,
    );
    b
}

fn make_via(uuid: &str, pos: Point, back_drill: BackDrill) -> Via {
    Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack {
            back_drill,
            ..Default::default()
        },
        uuid: uuid.to_owned(),
        drill_info: DrillInfo::default(),
    }
}

// req: REQ_RTE_107
#[test]
fn req_rte_107_backdrill_depth_and_stub_shown() {
    let mut board = four_layer_board();
    let in1_uid = board.stack.layer("In1.Cu").expect("In1.Cu").uid;

    let via_top = make_via(
        "via-bd-top",
        Point::new(2_000_000, 2_000_000),
        BackDrill {
            top: Some(BackDrillCut {
                stop: BackDrillStop::Layer(in1_uid),
                size: 500_000,
            }),
            bottom: None,
        },
    );
    let via_bottom = make_via(
        "via-bd-bottom",
        Point::new(5_000_000, 2_000_000),
        BackDrill {
            top: None,
            bottom: Some(BackDrillCut {
                stop: BackDrillStop::Stub(200_000),
                size: 550_000,
            }),
        },
    );
    let via_plain = make_via(
        "via-plain",
        Point::new(8_000_000, 2_000_000),
        BackDrill::default(),
    );

    let total = barrel_length(&board.stack);
    let (top_end, _) = via_top.padstack.back_drill.ends(&board.stack);
    let top_depth = top_end.expect("top end");
    let top_stub = total.saturating_sub(top_depth);

    let (_, bottom_end) = via_bottom.padstack.back_drill.ends(&board.stack);
    let bottom_stub = bottom_end.expect("bottom end");
    let bottom_depth = total.saturating_sub(bottom_stub);

    board.vias.push(via_top);
    board.vias.push(via_bottom);
    board.vias.push(via_plain);

    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 10 x 10 mm across 1000 x 1000 px => 0.01 mm/px, so 0.5 mm ring is 50 px across.
    let view = test_view((5.0, 2.0), (10.0, 10.0), (1000, 1000));

    let provider = BackdrillProvider::default();
    let mut out = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out);

    // Distinct ring patterns on the drilled side.
    let circles: Vec<_> = out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Circle {
                center_mm,
                radius_mm,
                pattern,
                ..
            } => Some((*center_mm, *radius_mm, *pattern)),
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 2, "only the two back-drilled vias get rings");
    assert!(
        circles.iter().any(|(c, r, pat)| {
            (c.0 - 2.0).abs() < 1e-6
                && (c.1 - 2.0).abs() < 1e-6
                && (*r - to_mm(250_000)).abs() < 1e-6
                && matches!(pat, StrokePattern::Dashed { .. })
        }),
        "top back-drill should draw a dashed ring of cut radius: {circles:?}"
    );
    assert!(
        circles.iter().any(|(c, r, pat)| {
            (c.0 - 5.0).abs() < 1e-6
                && (c.1 - 2.0).abs() < 1e-6
                && (*r - to_mm(275_000)).abs() < 1e-6
                && matches!(pat, StrokePattern::Dotted { .. })
        }),
        "bottom back-drill should draw a dotted ring of cut radius: {circles:?}"
    );
    assert!(
        !circles.iter().any(|(c, _, _)| (c.0 - 8.0).abs() < 1e-6),
        "plain via without back-drill must not get a back-drill ring"
    );

    // Labels show exact model depth and stub formatted per UIG-124 / UIG-126.
    let labels: Vec<_> = out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { at_mm, text, .. } => Some((*at_mm, text.as_str())),
            _ => None,
        })
        .collect();

    let expected_top_depth = format_length_readout(top_depth, LengthUnit::Mm);
    let expected_top_stub = format_length_readout(top_stub, LengthUnit::Mm);
    let expected_bot_depth = format_length_readout(bottom_depth, LengthUnit::Mm);
    let expected_bot_stub = format_length_readout(bottom_stub, LengthUnit::Mm);

    assert!(
        labels.iter().any(|(at, text)| {
            (at.0 - 2.0).abs() < 1e-6
                && text.contains(&expected_top_depth)
                && text.contains(&expected_top_stub)
        }),
        "top back-drill label must include depth {expected_top_depth} and stub {expected_top_stub}: {labels:?}"
    );
    assert!(
        labels.iter().any(|(at, text)| {
            (at.0 - 5.0).abs() < 1e-6
                && text.contains(&expected_bot_depth)
                && text.contains(&expected_bot_stub)
        }),
        "bottom back-drill label must include depth {expected_bot_depth} and stub {expected_bot_stub}: {labels:?}"
    );
    assert!(
        !labels.iter().any(|(at, _)| (at.0 - 8.0).abs() < 1e-6),
        "plain via must not get a back-drill label"
    );

    // Registered in the default overlay registry.
    let reg = OverlayRegistry::with_defaults();
    assert!(reg.provider_names().contains(&"backdrill"));
}

#[test]
fn backdrill_label_suppressed_when_zoomed_out() {
    let mut board = four_layer_board();
    board.vias.push(make_via(
        "via-bd-zoom",
        Point::new(50_000_000, 50_000_000),
        BackDrill {
            top: Some(BackDrillCut {
                stop: BackDrillStop::Stub(250_000),
                size: 500_000,
            }),
            bottom: None,
        },
    ));
    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // 500 x 500 mm across 500 x 500 px => 1.0 mm/px, so 0.5 mm ring is 0.5 px across.
    let view = test_view((50.0, 50.0), (500.0, 500.0), (500, 500));

    let provider = BackdrillProvider::default();
    let mut out = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out);

    assert!(
        out.primitives.is_empty(),
        "sub-threshold back-drill markers and labels should be suppressed when zoomed out"
    );
}

#[test]
fn backdrill_respects_display_units() {
    let mut board = four_layer_board();
    board.vias.push(make_via(
        "via-bd-mil",
        Point::new(2_000_000, 2_000_000),
        BackDrill {
            top: Some(BackDrillCut {
                stop: BackDrillStop::Stub(254_000), // 10.00 mil
                size: 500_000,
            }),
            bottom: None,
        },
    ));
    let total = barrel_length(&board.stack);
    let expected_stub = format_length_readout(254_000, LengthUnit::Mil);
    let expected_depth = format_length_readout(total - 254_000, LengthUnit::Mil);

    let snap = Snapshot::new(1, Arc::new(board));
    let mut editor = EditorState::new();
    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mil, 2));
    editor.attach_units(units);

    let view = test_view((2.0, 2.0), (10.0, 10.0), (1000, 1000));
    let mut out = OverlayList::new();
    BackdrillProvider::default().build(&snap, &editor, &view, &mut out);

    let labels: Vec<_> = out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        labels
            .iter()
            .any(|t| t.contains(&expected_depth) && t.contains(&expected_stub)),
        "label should format depth ({expected_depth}) and stub ({expected_stub}) in active units: {labels:?}"
    );
}

#[test]
fn backdrill_respects_drilled_side_layer_visibility() {
    let mut board = four_layer_board();
    board.vias.push(make_via(
        "via-bd-both",
        Point::new(2_000_000, 2_000_000),
        BackDrill {
            top: Some(BackDrillCut {
                stop: BackDrillStop::Stub(200_000),
                size: 500_000,
            }),
            bottom: Some(BackDrillCut {
                stop: BackDrillStop::Stub(300_000),
                size: 550_000,
            }),
        },
    ));
    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();

    // Only B.Cu is visible; F.Cu is hidden.
    let mut view = test_view((2.0, 2.0), (10.0, 10.0), (1000, 1000));
    view.layers = vec![(SceneLayer::Board(LayerId::B_CU), [0.2, 0.6, 0.9, 1.0])];

    let mut out = OverlayList::new();
    BackdrillProvider::default().build(&snap, &editor, &view, &mut out);

    let circles: Vec<_> = out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Circle { pattern, .. } => Some(*pattern),
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 1, "only visible drilled side should be drawn");
    assert!(
        matches!(circles[0], StrokePattern::Dotted { .. }),
        "visible B.Cu side should emit dotted bottom ring"
    );
}

#[test]
fn backdrill_pattern_distinct_from_via_span_label() {
    let mut board = four_layer_board();
    board.vias.push(make_via(
        "via-bd-span",
        Point::new(2_000_000, 2_000_000),
        BackDrill {
            top: Some(BackDrillCut {
                stop: BackDrillStop::Stub(200_000),
                size: 500_000,
            }),
            bottom: None,
        },
    ));
    let snap = Snapshot::new(1, Arc::new(board));
    let editor = EditorState::new();
    // Zoom in so LabelsProvider fits "F.Cu-B.Cu" inside the 0.6 mm via (0.002 mm/px).
    let view = test_view((2.0, 2.0), (2.0, 2.0), (1000, 1000));

    let mut span_out = OverlayList::new();
    LabelsProvider::default().build(&snap, &editor, &view, &mut span_out);

    let mut bd_out = OverlayList::new();
    BackdrillProvider::default().build(&snap, &editor, &view, &mut bd_out);

    let span_texts: Vec<_> = span_out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let bd_texts: Vec<_> = bd_out
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();

    assert!(!span_texts.is_empty());
    assert!(!bd_texts.is_empty());
    assert_ne!(span_texts, bd_texts);
}
