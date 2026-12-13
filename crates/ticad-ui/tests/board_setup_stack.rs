mod common;

use std::collections::BTreeMap;
use ticad_engine::command::Params;
use ticad_model::numeric::LengthUnit;
use ticad_model::stack::StackKind;
use ticad_ui::dialogs::board_setup_stack::{LayerStackPage, LayersPage};
use ticad_ui::widgets::{CellEdit, CellValue};

// req: REQ_BRD_060
#[test]
fn req_brd_060_layer_stack_and_layers_pages() {
    let mut kit = common::start_with_corpus("cm5_minima/CM5_MINIMA_3.kicad_pcb", [1280, 800]);
    kit.render_initial();

    // Open Board Setup at the Layer Stack page.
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
    assert!(kit.shell().board_setup.is_open());
    assert_eq!(kit.shell().board_setup.selected_page_id(), "layer_stack");

    // Verify table column headers and board thickness are rendered in the UI.
    let tree = kit.widget_tree();
    for expected_header in [
        "Layer",
        "Type",
        "Material",
        "Thickness (mm)",
        "εr",
        "Loss tan",
        "Board thickness:",
    ] {
        assert!(
            tree.iter()
                .any(|n| n.name.as_deref() == Some(expected_header)),
            "Layer Stack page should render '{expected_header}'; visible={:?}",
            tree.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>()
        );
    }

    // Verify LayerStack table model matches the 6-layer corpus board.
    let mut pending = BTreeMap::new();
    let stack_model = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        assert_eq!(board.copper_stack().len(), 6, "CM5_MINIMA_3 has 6 copper layers");
        let model = LayerStackPage::build_table_model(board, &pending, LengthUnit::Mm, false);
        assert_eq!(model.rows.len(), board.stack.layers.len());
        for (row, layer) in model.rows.iter().zip(board.stack.layers.iter()) {
            assert_eq!(
                row.cells[0].display_str(),
                ticad_ui::panels::layers::stack_layer_display_name(board, &layer.name)
            );
            assert_eq!(row.cells[2].display_str(), layer.slab.material);
        }
        model
    };

    // Spot-check specific 6-layer thicknesses formatted per UIG-124 (space before unit)
    // and types (Copper, Prepreg, Core, Solder Mask, Silkscreen).
    let find_row = |name: &str| {
        stack_model
            .rows
            .iter()
            .find(|r| r.cells[0].display_str() == name)
            .unwrap_or_else(|| panic!("missing stack row '{name}'"))
    };
    assert_eq!(find_row("F.Silkscreen").cells[1].display_str(), "Silkscreen");
    assert_eq!(find_row("F.Mask").cells[1].display_str(), "Solder Mask");
    assert_eq!(find_row("F.Mask").cells[3].display_str(), "0.0100 mm");
    assert_eq!(find_row("F.Cu").cells[1].display_str(), "Copper");
    assert_eq!(find_row("F.Cu").cells[3].display_str(), "0.0350 mm");
    assert_eq!(find_row("Dielectric 1").cells[1].display_str(), "Prepreg");
    assert_eq!(find_row("Dielectric 1").cells[2].display_str(), "2116 RC58%");
    assert_eq!(find_row("Dielectric 1").cells[3].display_str(), "0.0994 mm");
    assert_eq!(find_row("In1.Cu").cells[3].display_str(), "0.0152 mm");
    assert_eq!(find_row("Dielectric 2").cells[1].display_str(), "Core");
    assert_eq!(find_row("Dielectric 2").cells[2].display_str(), "FR4");
    assert_eq!(find_row("Dielectric 2").cells[3].display_str(), "0.5000 mm");

    // Verify invalid thickness expression is rejected without staging an edit (UIG-098).
    let d2_row_id = find_row("Dielectric 2").id;
    let mut err = None;
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        LayerStackPage::apply_cell_edit(
            board,
            &CellEdit {
                row_id: d2_row_id,
                col: 3,
                value: CellValue::Text("not_a_length".to_owned()),
            },
            &mut pending,
            LengthUnit::Mm,
            &mut err,
        );
        assert!(err.is_some(), "invalid thickness must produce a validation error");
        assert!(pending.is_empty(), "invalid edit must not stage any change");

        // Valid expression edit (0.5mm + 0.1mm -> 0.6mm) succeeds.
        LayerStackPage::apply_cell_edit(
            board,
            &CellEdit {
                row_id: d2_row_id,
                col: 3,
                value: CellValue::Text("0.5mm + 0.1mm".to_owned()),
            },
            &mut pending,
            LengthUnit::Mm,
            &mut err,
        );
        assert!(err.is_none(), "valid thickness expression should clear error: {err:?}");
    }
    assert_eq!(
        pending.get("stack_layer.dielectric 2.thickness").map(String::as_str),
        Some("0.6mm")
    );

    // Stage the thickness edit on the dialog and commit via Apply.
    kit.shell_mut()
        .board_setup
        .stage_edit("stack_layer.dielectric 2.thickness", "0.6mm");
    kit.feed_events(vec![]);
    kit.settle();
    kit.click_by_name("Apply").expect("click Apply button");
    kit.feed_events(vec![]);
    kit.settle();

    let updated_thickness = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        board
            .stack
            .layer("dielectric 2")
            .expect("dielectric 2")
            .thickness()
    };
    assert_eq!(
        updated_thickness, 600_000,
        "dielectric 2 thickness should commit to 0.6 mm"
    );

    // Switch to the Layers page.
    kit.shell_mut().board_setup.open_page("layers");
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "layers");

    let layers_tree = kit.widget_tree();
    for expected_header in ["Layer", "User Name", "Type", "Function", "Copper layers:"] {
        assert!(
            layers_tree
                .iter()
                .any(|n| n.name.as_deref() == Some(expected_header)),
            "Layers page should render '{expected_header}'; visible={:?}",
            layers_tree.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>()
        );
    }

    // Verify Layers table model matches enabled layers, user names, and types on CM5_MINIMA_3.
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let layers_model = LayersPage::build_table_model(board, &BTreeMap::new(), false);
        assert_eq!(layers_model.rows.len(), board.layers.len());
        let find_layer = |name: &str| {
            layers_model
                .rows
                .iter()
                .find(|r| r.cells[0].display_str() == name)
                .unwrap_or_else(|| panic!("missing layer row '{name}'"))
        };
        assert_eq!(find_layer("F.Cu").cells[2].display_str(), "Signal");
        assert_eq!(find_layer("In1.Cu").cells[2].display_str(), "Signal");
        assert_eq!(find_layer("F.Silkscreen").cells[1].display_str(), "F.Silkscreen");
        assert_eq!(find_layer("User.Drawings").cells[1].display_str(), "User.Drawings");
        assert_eq!(find_layer("User.Drawings").cells[2].display_str(), "User");
        // Keep StackKind import exercised for copper count check.
        assert_eq!(
            board
                .stack
                .layers
                .iter()
                .filter(|l| l.kind == StackKind::Copper)
                .count(),
            6
        );
    }

    // Rename In1.Cu to "GND_1" and commit via Save, then verify round-trip and undo.
    let orig_in1_user_name = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let id = board.layer_by_name("In1.Cu").expect("In1.Cu");
        board
            .layers
            .iter()
            .find(|l| l.id == id)
            .and_then(|l| l.user_name.clone())
    };

    kit.shell_mut()
        .board_setup
        .stage_edit("layer.In1.Cu.user_name", "GND_1");
    kit.feed_events(vec![]);
    kit.settle();
    kit.click_by_name("Save").expect("click Save button");
    kit.feed_events(vec![]);
    kit.settle();

    assert!(
        !kit.shell().board_setup.is_open(),
        "Save should close Board Setup after committing layer rename"
    );

    let renamed_user_name = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let id = board.layer_by_name("In1.Cu").expect("In1.Cu");
        board
            .layers
            .iter()
            .find(|l| l.id == id)
            .and_then(|l| l.user_name.clone())
    };
    assert_eq!(renamed_user_name.as_deref(), Some("GND_1"));

    // Undo reverts the rename.
    let undo_reply = kit
        .shell()
        .state
        .handle
        .invoke("edit.undo", Params::new())
        .recv()
        .expect("undo reply");
    assert!(!undo_reply.is_error, "{}", undo_reply.text);
    kit.settle();

    let undone_user_name = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let id = board.layer_by_name("In1.Cu").expect("In1.Cu");
        board
            .layers
            .iter()
            .find(|l| l.id == id)
            .and_then(|l| l.user_name.clone())
    };
    assert_eq!(undone_user_name, orig_in1_user_name);
}
