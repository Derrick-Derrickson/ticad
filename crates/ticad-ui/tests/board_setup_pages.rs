mod common;

use std::collections::BTreeMap;
use ticad_engine::command::Params;
use ticad_model::numeric::LengthUnit;
use ticad_ui::dialogs::board_setup_pages::{
    DesignRulesPage, NetClassesPage, PredefinedSizesPage,
};
use ticad_ui::widgets::{CellEdit, CellValue};

// req: REQ_BRD_060
#[test]
fn req_brd_060_remaining_pages_show_and_edit_settings() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.render_initial();

    // Seed a custom design rule and a predefined track width so the Design Rules and
    // Predefined Sizes tables have non-empty rows to display and edit.
    let add_rule = kit
        .shell()
        .state
        .handle
        .invoke(
            "rule.add",
            Params::new()
                .text("name", "power_clearance")
                .text("kind", "clearance")
                .text("scope_a", "A.NetClass == 'Default'")
                .text("scope_b", "-")
                .text("values", "min=0.35mm"),
        )
        .recv()
        .expect("rule.add reply");
    assert!(!add_rule.is_error, "{}", add_rule.text);

    let add_track = kit
        .shell()
        .state
        .handle
        .invoke(
            "setup.sizes",
            Params::new()
                .text("action", "add")
                .text("kind", "track")
                .text("value", "0.25mm"),
        )
        .recv()
        .expect("setup.sizes add track reply");
    assert!(!add_track.is_error, "{}", add_track.text);

    let add_via = kit
        .shell()
        .state
        .handle
        .invoke(
            "setup.sizes",
            Params::new()
                .text("action", "add")
                .text("kind", "via")
                .text("value", "0.8/0.4mm"),
        )
        .recv()
        .expect("setup.sizes add via reply");
    assert!(!add_via.is_error, "{}", add_via.text);

    kit.feed_events(vec![]);
    kit.settle();

    // Record original values across all 6 remaining pages.
    let orig_silk_lw = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "defaults.silk.line_width"))
        .recv()
        .expect("get silk line_width")
        .text;
    let orig_clearance = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance")
        .text;
    let orig_pad_to_mask = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
        .recv()
        .expect("get pad_to_mask")
        .text;
    let orig_dim_prec = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "dimension.precision"))
        .recv()
        .expect("get dimension.precision")
        .text;
    let orig_nc_track = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Default")
            .and_then(|c| c.track_width)
    };
    let orig_track_widths = {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        board.sizes.track_widths.clone()
    };

    // 1. Text & Graphics page renders and shows defaults.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "text_graphics"))
        .recv()
        .expect("open text_graphics");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "text_graphics");
    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| n.name.as_deref() == Some("Copper Layers")),
        "Text & Graphics should render Copper Layers section"
    );

    // 2. Design Rules page renders rule table with scope and values, plus constraint forms.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "design_rules"))
        .recv()
        .expect("open design_rules");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "design_rules");
    let tree = kit.widget_tree();
    for expected in ["Enabled", "Rule", "Kind", "Scope", "Values", "Routing Defaults", "Constraints"]
    {
        assert!(
            tree.iter().any(|n| n.name.as_deref() == Some(expected)),
            "Design Rules page should render '{expected}'"
        );
    }
    let mut rule_pending = BTreeMap::new();
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let rules_model =
            DesignRulesPage::build_table_model(board, &BTreeMap::new(), LengthUnit::Mm, false);
        assert_eq!(rules_model.rows.len(), 1);
        assert_eq!(rules_model.rows[0].cells[1].display_str(), "power_clearance");
        assert_eq!(rules_model.rows[0].cells[2].display_str(), "clearance");
        assert!(
            rules_model.rows[0].cells[3]
                .display_str()
                .contains("NetClass"),
            "scope should show NetClass condition, got {}",
            rules_model.rows[0].cells[3].display_str()
        );
        assert!(
            rules_model.rows[0].cells[4].display_str().contains("0.35"),
            "values should show 0.35 mm, got {}",
            rules_model.rows[0].cells[4].display_str()
        );

        DesignRulesPage::apply_cell_edit(
            board,
            &CellEdit {
                row_id: 0,
                col: 0,
                value: CellValue::Bool(false),
            },
            &mut rule_pending,
        );
    }

    // 3. Net Classes page renders net class table and forms.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "net_classes"))
        .recv()
        .expect("open net_classes");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "net_classes");
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let nc_model =
            NetClassesPage::build_table_model(board, &BTreeMap::new(), LengthUnit::Mm, false);
        assert!(
            nc_model
                .rows
                .iter()
                .any(|r| r.cells[0].display_str() == "Default"),
            "Net Classes table should include Default"
        );
    }

    // 4. Mask & Paste page renders sections.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "mask_paste"))
        .recv()
        .expect("open mask_paste");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "mask_paste");
    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| n.name.as_deref() == Some("Solder Mask")),
        "Mask & Paste should render Solder Mask section"
    );
    assert!(
        tree.iter().any(|n| n.name.as_deref() == Some("Solder Paste")),
        "Mask & Paste should render Solder Paste section"
    );

    // 5. Predefined Sizes page renders track, via, and diff-pair tables, and rejects invalid edits.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "predefined_sizes"))
        .recv()
        .expect("open predefined_sizes");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "predefined_sizes");
    let mut size_pending = BTreeMap::new();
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
        let track_model =
            PredefinedSizesPage::build_track_table_model(board, &size_pending, LengthUnit::Mm, false);
        assert_eq!(track_model.rows.len(), 1);
        assert_eq!(track_model.rows[0].cells[0].display_str(), "0.2500 mm");

        PredefinedSizesPage::apply_track_edit(
            board,
            &CellEdit {
                row_id: 0,
                col: 0,
                value: CellValue::Text("0mm".to_owned()),
            },
            &mut size_pending,
            LengthUnit::Mm,
            &mut err,
        );
        assert!(err.is_some(), "non-positive track width must fail validation");
        assert!(size_pending.is_empty());

        PredefinedSizesPage::apply_track_edit(
            board,
            &CellEdit {
                row_id: 0,
                col: 0,
                value: CellValue::Text("0.35mm".to_owned()),
            },
            &mut size_pending,
            LengthUnit::Mm,
            &mut err,
        );
        assert!(err.is_none(), "valid track width edit should succeed: {err:?}");
    }

    // 6. Formatting page renders Drawing Sheet and Dimensions sections.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "formatting"))
        .recv()
        .expect("open formatting");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "formatting");
    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| n.name.as_deref() == Some("Drawing Sheet")),
        "Formatting should render Drawing Sheet section"
    );
    assert!(
        tree.iter().any(|n| n.name.as_deref() == Some("Dimensions")),
        "Formatting should render Dimensions section"
    );

    // Stage one edit per page across all 6 remaining pages and commit via Save.
    kit.shell_mut()
        .board_setup
        .stage_edit("defaults.silk.line_width", "0.18");
    kit.shell_mut()
        .board_setup
        .stage_edit("rules.clearance", "0.28");
    kit.shell_mut()
        .board_setup
        .stage_edit("netclass.Default.track_width", "0.42mm");
    kit.shell_mut()
        .board_setup
        .stage_edit("rules.pad_to_mask", "0.07");
    for (k, v) in rule_pending {
        kit.shell_mut().board_setup.stage_edit(k, v);
    }
    for (k, v) in size_pending {
        kit.shell_mut().board_setup.stage_edit(k, v);
    }
    kit.shell_mut()
        .board_setup
        .stage_edit("dimension.precision", "3");
    kit.feed_events(vec![]);
    kit.settle();

    kit.click_by_name("Save").expect("click Save button");
    kit.feed_events(vec![]);
    kit.settle();
    assert!(
        !kit.shell().board_setup.is_open(),
        "Save should close Board Setup after committing"
    );

    // Verify all 6 edits committed.
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "defaults.silk.line_width"))
            .recv()
            .expect("get silk line_width after")
            .text
            .trim(),
        "0.18"
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "rules.clearance"))
            .recv()
            .expect("get clearance after")
            .text
            .trim(),
        "0.28"
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
            .recv()
            .expect("get pad_to_mask after")
            .text
            .trim(),
        "0.07"
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "dimension.precision"))
            .recv()
            .expect("get dimension.precision after")
            .text
            .trim(),
        "3"
    );
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let default_nc = board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Default")
            .expect("Default netclass");
        assert_eq!(default_nc.track_width, Some(420_000));
        assert_eq!(board.sizes.track_widths, vec![350_000]);
        let rules = ticad_rules::model::RuleSet::parse(&board.custom_rules);
        assert!(
            !rules
                .iter()
                .find(|r| r.name == "power_clearance")
                .expect("power_clearance rule")
                .enabled,
            "rule.enable should disable power_clearance"
        );
    }

    // One undo reverts all 6 edits.
    let undo_reply = kit
        .shell()
        .state
        .handle
        .invoke("edit.undo", Params::new())
        .recv()
        .expect("undo reply");
    assert!(!undo_reply.is_error, "{}", undo_reply.text);
    kit.settle();

    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "defaults.silk.line_width"))
            .recv()
            .expect("get silk line_width undone")
            .text,
        orig_silk_lw
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "rules.clearance"))
            .recv()
            .expect("get clearance undone")
            .text,
        orig_clearance
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
            .recv()
            .expect("get pad_to_mask undone")
            .text,
        orig_pad_to_mask
    );
    assert_eq!(
        kit.shell()
            .state
            .handle
            .invoke("setup.get", Params::new().text("name", "dimension.precision"))
            .recv()
            .expect("get dimension.precision undone")
            .text,
        orig_dim_prec
    );
    {
        let board = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot")
            .board
            .as_ref();
        let undone_nc_track = board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Default")
            .and_then(|c| c.track_width);
        assert_eq!(undone_nc_track, orig_nc_track);
        assert_eq!(board.sizes.track_widths, orig_track_widths);
        let rules = ticad_rules::model::RuleSet::parse(&board.custom_rules);
        assert!(
            rules
                .iter()
                .find(|r| r.name == "power_clearance")
                .expect("power_clearance rule")
                .enabled,
            "edit.undo should re-enable power_clearance"
        );
    }
}
