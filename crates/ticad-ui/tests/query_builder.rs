mod common;

use ticad_edit::registry::Registry;
use ticad_ui::panels::query_builder::{
    CmpOp, GroupOp, QueryBuilderPanel, QueryCondition, QueryGroup, QueryNode, PANEL_ID,
};

fn selection_items(kit: &ticad_ui::testkit::UiTestKit) -> Vec<String> {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.selection().items())
        })
        .expect("Registry with SelectionHandle")
}

fn active_query_filter_expr(kit: &ticad_ui::testkit::UiTestKit) -> Option<String> {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .and_then(|r| r.query_filter().get().map(|f| f.expr))
        })
}

// req: REQ_UI_152
#[test]
fn req_ui_152_builder_composes_expression() {
    // 1. Empty state (UIG-103): no board open shows one-line placeholder.
    {
        let mut kit = common::start_shell([1280, 800]);
        assert!(
            kit.shell_mut().workspace.show_panel(PANEL_ID),
            "Query panel should be registered and showable"
        );
        kit.settle();
        let nodes = kit.widget_tree();
        assert!(
            nodes
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains("No board open"))),
            "expected empty placeholder when no board is open; got: {:?}",
            nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
        );
    }

    // 2. Model round-trip: built rows with nested all/any groups compose the expected text,
    //    and edited text parses back into rows.
    let mut panel = QueryBuilderPanel::new();
    let group = QueryGroup {
        op: GroupOp::All,
        negated: false,
        children: vec![
            QueryNode::Condition(QueryCondition {
                property: "Type".into(),
                op: CmpOp::Eq,
                value: "Track".into(),
            }),
            QueryNode::Group(QueryGroup {
                op: GroupOp::Any,
                negated: false,
                children: vec![
                    QueryNode::Condition(QueryCondition {
                        property: "Layer".into(),
                        op: CmpOp::Eq,
                        value: "F.Cu".into(),
                    }),
                    QueryNode::Condition(QueryCondition {
                        property: "Layer".into(),
                        op: CmpOp::Eq,
                        value: "B.Cu".into(),
                    }),
                ],
            }),
        ],
    };
    panel.set_group(group.clone());
    assert_eq!(
        panel.expr_text(),
        "Type == 'Track' && (Layer == 'F.Cu' || Layer == 'B.Cu')"
    );
    assert!(panel.parse_error().is_none());

    // Edited text parses back into rows; text remains the truth.
    panel.set_expr_text("Type == 'Via' || Width >= 0.25mm".into());
    assert!(panel.parse_error().is_none());
    assert_eq!(panel.group().op, GroupOp::Any);
    assert_eq!(panel.group().children.len(), 2);
    assert_eq!(
        panel.group().children[0],
        QueryNode::Condition(QueryCondition {
            property: "Type".into(),
            op: CmpOp::Eq,
            value: "Via".into(),
        })
    );
    assert_eq!(
        panel.group().children[1],
        QueryNode::Condition(QueryCondition {
            property: "Width".into(),
            op: CmpOp::Ge,
            value: "0.25mm".into(),
        })
    );

    // Invalid edited text preserves the text as truth and reports an inline error.
    panel.set_expr_text("Type ==".into());
    assert_eq!(panel.expr_text(), "Type ==");
    assert!(
        panel.parse_error().is_some(),
        "invalid query text must produce a parse error"
    );

    // 3. Real UI interaction on a corpus board: open Query panel, type/select expression,
    //    click Select and Filter, verify registry state and history list.
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Query panel should be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // Default expression is `Type == 'Track'`; click Select to select tracks.
    let select_btn = kit
        .find_all_by_name("Select")
        .into_iter()
        .last()
        .expect("Select button in Query panel");
    kit.click_pos(select_btn.bounds.expect("Select button bounds").center());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        kit.settle();
        if !selection_items(&kit).is_empty() {
            break;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !selection_items(&kit).is_empty(),
        "clicking Select in Query panel must select matching tracks"
    );

    // Edit the expression text field to `Type == 'Via'` and click Filter.
    let expr_field = kit
        .find_all_by_name("Query expression")
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput)
        .expect("Query expression text field");
    kit.click_pos(expr_field.bounds.expect("Query expression bounds").center());
    kit.settle();
    assert_eq!(
        kit.focused_node().and_then(|n| n.name),
        Some("Query expression".to_owned()),
        "clicking Query expression field must focus it"
    );
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text("Type == 'Via'".into()),
    ]);
    kit.settle();

    let filter_btn = kit
        .find_all_by_name("Filter")
        .into_iter()
        .last()
        .expect("Filter button in Query panel");
    kit.click_pos(filter_btn.bounds.expect("Filter button bounds").center());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        kit.settle();
        if active_query_filter_expr(&kit).as_deref() == Some("Type == 'Via'") {
            break;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        active_query_filter_expr(&kit).as_deref(),
        Some("Type == 'Via'"),
        "clicking Filter in Query panel must activate filter.query"
    );

    // History list should contain both run queries, and clicking the earlier one restores it.
    kit.click_by_name("Type == 'Track'")
        .expect("Previous query in history list");
    kit.settle();
    assert!(
        kit.widget_tree()
            .iter()
            .any(|n| n.name.as_deref() == Some("Type == 'Track'")),
        "clicking history item must restore expression"
    );
}

fn replace_expr_text(kit: &mut ticad_ui::testkit::UiTestKit, text: &str) {
    let expr_field = kit
        .find_all_by_name("Query expression")
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput)
        .expect("Query expression text field");
    kit.click_pos(expr_field.bounds.expect("Query expression bounds").center());
    kit.settle();
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text(text.into()),
    ]);
    kit.settle();
}

fn click_filter_and_wait(kit: &mut ticad_ui::testkit::UiTestKit, expected: &str) {
    let filter_btn = kit
        .find_all_by_name("Filter")
        .into_iter()
        .last()
        .expect("Filter button in Query panel");
    assert!(!filter_btn.disabled, "Filter button must be enabled for {expected}");
    kit.click_pos(filter_btn.bounds.expect("Filter button bounds").center());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        kit.settle();
        if active_query_filter_expr(kit).as_deref() == Some(expected) {
            return;
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        active_query_filter_expr(kit).as_deref(),
        Some(expected),
        "clicking Filter must activate {expected}"
    );
}

#[test]
fn text_is_truth_non_representable_and_parse_error_in_ui() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Query panel should be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    // 1. Valid representable text remains unchanged after settle and rows are visible.
    replace_expr_text(&mut kit, "Type == 'Via'");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_some(),
        "rows must be visible for representable expression"
    );
    click_filter_and_wait(&mut kit, "Type == 'Via'");

    // 2. Interacting with row UI (Add Row + Operator menu) updates expression text.
    kit.click_by_name("Add Row").expect("Add Row button");
    kit.settle();
    click_filter_and_wait(&mut kit, "Type == 'Via' && Type == 'Track'");

    let op_combo = kit
        .find_all_by_name("Operator")
        .into_iter()
        .next()
        .expect("Operator combo box");
    kit.click_pos(op_combo.bounds.expect("Operator combo bounds").center());
    kit.settle();
    kit.click_by_name("!=").expect("Operator != option");
    kit.settle();
    click_filter_and_wait(&mut kit, "Type != 'Via' && Type == 'Track'");

    // 3. Non-representable operator (`Type < 'Via'`) is NOT coerced to `Type == 'Via'` on settle;
    //    rows are hidden and the direct-edit note is shown.
    replace_expr_text(&mut kit, "Type < 'Via'");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_none(),
        "rows must be hidden when expression uses non-representable operator"
    );
    assert!(
        kit.widget_tree().iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains("edit text directly"))
        }),
        "direct-edit note must be shown for non-representable operator; got: {:?}",
        kit.widget_tree()
            .iter()
            .filter_map(|n| n.name.as_deref())
            .collect::<Vec<_>>()
    );
    click_filter_and_wait(&mut kit, "Type < 'Via'");

    // 4. Property/operator combination not offered by menus (`Via_Type > 'a'`) is NOT coerced.
    replace_expr_text(&mut kit, "Via_Type > 'a'");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_none(),
        "rows must be hidden for non-representable operator on Str property"
    );
    click_filter_and_wait(&mut kit, "Via_Type > 'a'");

    // 5. Function call (`intersectsArea('a', 'b')`) hides rows and keeps text intact.
    replace_expr_text(&mut kit, "intersectsArea('a', 'b')");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_none(),
        "rows must be hidden for function-call expression"
    );
    assert!(
        kit.widget_tree().iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains("edit text directly"))
        }),
        "direct-edit note must be shown for function-call expression"
    );

    // 6. Parse error (`Type ==`) hides stale rows, shows direct-edit note, and disables Filter.
    replace_expr_text(&mut kit, "Type ==");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_none(),
        "stale rows must be hidden when text has a parse error"
    );
    assert!(
        kit.widget_tree().iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains("edit text directly"))
        }),
        "direct-edit note must be shown when text has a parse error"
    );
    let filter_btn = kit
        .find_all_by_name("Filter")
        .into_iter()
        .last()
        .expect("Filter button");
    assert!(
        filter_btn.disabled,
        "Filter button must be disabled on parse error"
    );

    // 7. Fixing the text restores the rows.
    replace_expr_text(&mut kit, "Type == 'Track'");
    kit.settle();
    assert!(
        kit.find_by_name("Add Row").is_some(),
        "rows must reappear once text is valid and representable"
    );
    click_filter_and_wait(&mut kit, "Type == 'Track'");
}

#[test]
fn apostrophe_in_str_value_and_non_representable_model() {
    let mut panel = QueryBuilderPanel::new();
    panel.set_group(QueryGroup {
        op: GroupOp::All,
        negated: false,
        children: vec![QueryNode::Condition(QueryCondition {
            property: "Net".into(),
            op: CmpOp::Eq,
            value: "O'Brien".into(),
        })],
    });
    assert_eq!(panel.expr_text(), "Net == \"O'Brien\"");
    assert!(panel.parse_error().is_none());

    panel.set_expr_text("Net == \"O'Brien\"".into());
    assert!(panel.rows_synced());
    assert!(panel.parse_error().is_none());
    assert_eq!(
        panel.group().children[0],
        QueryNode::Condition(QueryCondition {
            property: "Net".into(),
            op: CmpOp::Eq,
            value: "O'Brien".into(),
        })
    );

    panel.set_expr_text("Type < 'Via'".into());
    assert!(!panel.rows_synced());
    assert!(panel.parse_error().is_none());
    assert_eq!(panel.expr_text(), "Type < 'Via'");

    panel.set_expr_text("Via_Type > 'a'".into());
    assert!(!panel.rows_synced());
    assert!(panel.parse_error().is_none());
    assert_eq!(panel.expr_text(), "Via_Type > 'a'");
}

fn has_active_appearance_filter(kit: &ticad_ui::testkit::UiTestKit) -> bool {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.appearance().get().has_active_filter())
        })
        .expect("Registry with AppearanceHandle")
}

#[test]
fn clear_filter_button_clears_appearance_mask() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Query panel should be registered and showable"
    );
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    replace_expr_text(&mut kit, "Type == 'Via'");
    click_filter_and_wait(&mut kit, "Type == 'Via'");
    assert!(
        has_active_appearance_filter(&kit),
        "appearance filter must be active after clicking Filter"
    );

    let clear_btn = kit
        .find_all_by_name("Clear Filter")
        .into_iter()
        .last()
        .expect("Clear Filter button must be visible while filter is active");
    kit.click_pos(clear_btn.bounds.expect("Clear filter bounds").center());
    kit.settle();

    assert!(
        active_query_filter_expr(&kit).is_none(),
        "query filter handle must be cleared after clicking Clear filter"
    );
    assert!(
        !has_active_appearance_filter(&kit),
        "appearance filter mask must also be cleared after clicking Clear filter"
    );
}
