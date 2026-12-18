mod common;

use ticad_edit::canvas_theme::CanvasTheme;
use ticad_engine::command::Params;
use ticad_model::board::Via;
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::padstack::Padstack;
use ticad_model::stack::LayerStack;
use ticad_model::units::Point;
use ticad_model::{Board, DrillInfo, NetId, UnusedLayers};
use ticad_ui::dialogs::stack_preview::{
    build_stack_cross_section_layout, ViaSpanKind, MIN_BAND_PX,
};
use ticad_ui::widgets::format_length_readout;

fn make_via(uuid: &str, top: LayerId, bot: LayerId, x_mm: i64) -> Via {
    Via {
        pos: Point::new(x_mm * 1_000_000, 0),
        size: 600_000,
        drill: 300_000,
        layers: (top, bot),
        net: NetId::default(),
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.to_owned(),
        drill_info: DrillInfo::default(),
    }
}

fn six_layer_board_with_vias() -> Board {
    let mut board = Board::default();
    let copper = vec![
        "F.Cu".to_owned(),
        "In1.Cu".to_owned(),
        "In2.Cu".to_owned(),
        "In3.Cu".to_owned(),
        "In4.Cu".to_owned(),
        "B.Cu".to_owned(),
    ];
    board.stack = LayerStack::default_for(&copper, 1_600_000);
    // Add two through vias (should collapse to one column), one blind via, and one buried via.
    board
        .vias
        .push(make_via("via-through-1", LayerId::F_CU, LayerId::B_CU, 10));
    board
        .vias
        .push(make_via("via-through-2", LayerId::B_CU, LayerId::F_CU, 12));
    board
        .vias
        .push(make_via("via-blind-1", LayerId::F_CU, LayerId::inner(1), 20));
    board.vias.push(make_via(
        "via-buried-1",
        LayerId::inner(1),
        LayerId::inner(2),
        30,
    ));
    board
}

#[test]
fn stack_cross_section_2d_shows_layers_and_via_spans() {
    // 1. Verify layout geometry, thickness labels, canvas theme colours, and via spans
    //    on a 6-layer board with through, blind, and buried vias.
    let board = six_layer_board_with_vias();
    let theme = CanvasTheme::standard_dark();
    let layout = build_stack_cross_section_layout(&board, &theme, LengthUnit::Mm);

    assert_eq!(layout.layers.len(), board.stack.layers.len());
    assert_eq!(layout.total_thickness_nm, board.stack.total_thickness());
    assert_eq!(
        layout.total_thickness_label,
        format_length_readout(board.stack.total_thickness(), LengthUnit::Mm)
    );

    // Every layer has at least MIN_BAND_PX, non-overlapping Y coordinates, and matching labels.
    for (i, (row, stack_layer)) in layout.layers.iter().zip(board.stack.layers.iter()).enumerate() {
        assert_eq!(row.index, i);
        assert_eq!(
            row.name,
            ticad_ui::panels::layers::stack_layer_display_name(&board, &stack_layer.name)
        );
        assert_eq!(row.material, stack_layer.slab.material);
        assert_eq!(row.thickness_nm, stack_layer.thickness());
        assert_eq!(
            row.thickness_label,
            format_length_readout(stack_layer.thickness(), LengthUnit::Mm),
            "thickness label for '{}' must match stack",
            stack_layer.name
        );
        assert!(
            row.height >= MIN_BAND_PX,
            "layer '{}' height {} < MIN_BAND_PX {}",
            row.name,
            row.height,
            MIN_BAND_PX
        );
        assert!((row.y_bot - row.y_top - row.height).abs() < 1e-3);
        if i > 0 {
            assert!(
                row.y_top >= layout.layers[i - 1].y_bot - 1e-3,
                "layer '{}' overlaps previous layer",
                row.name
            );
        }
    }

    // Thick dielectric layers are drawn taller than thin copper layers (drawn to scale).
    let f_cu = layout.layers.iter().find(|r| r.name == "F.Cu").expect("F.Cu");
    let d1 = layout
        .layers
        .iter()
        .find(|r| r.name == "Dielectric 1")
        .expect("Dielectric 1");
    assert!(
        d1.height > f_cu.height,
        "dielectric ({}) should be drawn taller than copper ({})",
        d1.height,
        f_cu.height
    );

    // Canvas theme colours are used for copper layers and via barrels.
    let f_cu_theme = theme.layer_color(LayerId::F_CU);
    assert_eq!(
        f_cu.color,
        [f_cu_theme.r, f_cu_theme.g, f_cu_theme.b, f_cu_theme.a]
    );
    let plated = theme.system.plated_holes;
    assert_eq!(
        layout.via_barrel_color,
        [plated.r, plated.g, plated.b, plated.a]
    );
    let cb_layout = build_stack_cross_section_layout(
        &board,
        &CanvasTheme::colour_blind_dark(),
        LengthUnit::Mm,
    );
    assert_ne!(
        cb_layout.layers.iter().find(|r| r.name == "F.Cu").unwrap().color,
        f_cu.color,
        "changing CanvasTheme must update layer colours"
    );

    // Exactly 3 via span columns (two through vias collapse to one column).
    assert_eq!(layout.via_spans.len(), 3, "expected through, blind, buried");
    let find_idx = |name: &str| {
        layout
            .layers
            .iter()
            .position(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing layer {name}"))
    };
    let idx_f = find_idx("F.Cu");
    let idx_in1 = find_idx("In1.Cu");
    let idx_in2 = find_idx("In2.Cu");
    let idx_b = find_idx("B.Cu");

    let through = layout
        .via_spans
        .iter()
        .find(|v| v.kind == ViaSpanKind::Through)
        .expect("through span");
    assert_eq!((through.top_index, through.bottom_index), (idx_f, idx_b));

    let blind = layout
        .via_spans
        .iter()
        .find(|v| v.kind == ViaSpanKind::Blind)
        .expect("blind span");
    assert_eq!((blind.top_index, blind.bottom_index), (idx_f, idx_in1));

    let buried = layout
        .via_spans
        .iter()
        .find(|v| v.kind == ViaSpanKind::Buried)
        .expect("buried span");
    assert_eq!((buried.top_index, buried.bottom_index), (idx_in1, idx_in2));

    // 2. Verify legibility for 2-layer and 50-layer stacks.
    for copper_count in [2usize, 50usize] {
        let mut names = Vec::with_capacity(copper_count);
        names.push("F.Cu".to_owned());
        for i in 1..(copper_count - 1) {
            names.push(format!("In{i}.Cu"));
        }
        names.push("B.Cu".to_owned());
        let mut b = Board::default();
        b.stack = LayerStack::default_for(&names, 2_000_000);
        let l = build_stack_cross_section_layout(&b, &theme, LengthUnit::Mm);
        assert_eq!(l.layers.len(), b.stack.layers.len());
        for (i, row) in l.layers.iter().enumerate() {
            assert!(row.height >= MIN_BAND_PX);
            if i > 0 {
                assert!(row.y_top >= l.layers[i - 1].y_bot - 1e-3);
            }
        }
    }

    // 3. Verify the real Board Setup Layer Stack page renders the 2D cross-section on a corpus board.
    let mut kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    kit.render_initial();
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "layer_stack"))
        .recv()
        .expect("board.setup layer_stack reply");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();

    assert!(kit.shell().board_setup.is_open(), "board_setup dialog should be open");
    assert_eq!(kit.shell().board_setup.selected_page_id(), "layer_stack");

    let tree = kit.widget_tree();
    let expected = ticad_ui::tr!("board-setup-stack-preview");
    assert!(
        tree.iter()
            .any(|n| n.name.as_deref() == Some(expected.as_str())),
        "Layer Stack page should render {expected} heading; visible={:?}",
        tree.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>()
    );
}

// Infrastructure test, no requirement (T2.597: Board Setup cross-section uses display names).
#[test]
fn board_setup_cross_section_uses_display_names() {
    let board = six_layer_board_with_vias();
    let theme = CanvasTheme::standard_dark();
    let layout = build_stack_cross_section_layout(&board, &theme, LengthUnit::Mm);

    let names: Vec<&str> = layout.layers.iter().map(|r| r.name.as_str()).collect();
    assert!(
        names.contains(&"F.Silkscreen"),
        "cross-section should show F.Silkscreen, got: {names:?}"
    );
    assert!(
        names.contains(&"B.Silkscreen"),
        "cross-section should show B.Silkscreen, got: {names:?}"
    );
    assert!(
        names.contains(&"Dielectric 1"),
        "cross-section should show Dielectric 1, got: {names:?}"
    );
    assert!(
        !names.iter().any(|&n| n == "F.SilkS" || n == "B.SilkS" || n == "dielectric 1"),
        "cross-section must not show raw stack names: {names:?}"
    );
}
