mod common;

use egui::accesskit::Role;
use ticad_engine::command::Params;
use ticad_ui::i18n::set_locale;
use ticad_ui::tr;

fn dialog_bounds_from_widgets(
    kit: &ticad_ui::testkit::UiTestKit,
    title: &str,
    anchors: &[&str],
) -> egui::Rect {
    let tree = kit.widget_tree();
    let title_node = tree
        .iter()
        .find(|n| n.name.as_deref() == Some(title) && n.bounds.is_some())
        .unwrap_or_else(|| {
            let named: Vec<_> = tree
                .iter()
                .filter_map(|n| n.name.as_deref().map(|s| format!("{:?}:{s}", n.role)))
                .collect();
            panic!("dialog title '{title}' not found; named={named:?}");
        });
    let mut rect = title_node.bounds.expect("title bounds");
    for &lbl in anchors {
        if let Some(n) = tree
            .iter()
            .find(|n| n.name.as_deref() == Some(lbl) && n.bounds.is_some())
        {
            rect = rect.union(n.bounds.expect("anchor bounds"));
        }
    }
    rect
}

fn find_button(
    kit: &ticad_ui::testkit::UiTestKit,
    label: &str,
) -> ticad_ui::testkit::AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| n.role == Role::Button && n.name.as_deref() == Some(label) && n.bounds.is_some())
        .unwrap_or_else(|| {
            let btns: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter(|n| n.role == Role::Button)
                .filter_map(|n| n.name)
                .collect();
            panic!("button '{label}' not found; buttons={btns:?}");
        })
}

fn assert_rect_inside(inner: egui::Rect, outer: egui::Rect, desc: &str) {
    let eps = 1.5;
    assert!(
        inner.min.x >= outer.min.x - eps
            && inner.min.y >= outer.min.y - eps
            && inner.max.x <= outer.max.x + eps
            && inner.max.y <= outer.max.y + eps,
        "{desc}: inner {inner:?} is not inside outer {outer:?}"
    );
}

fn assert_centered_in(inner: egui::Rect, outer: egui::Rect, desc: &str) {
    let dc = inner.center();
    let oc = outer.center();
    let dx = (dc.x - oc.x).abs();
    let dy = (dc.y - oc.y).abs();
    assert!(
        dx <= 24.0 && dy <= 24.0,
        "{desc}: dialog center {dc:?} is not centered in {oc:?} (dx={dx:.1}, dy={dy:.1})"
    );
}

fn open_each_dialog_and_check(
    size: [u32; 2],
    check: impl Fn(&mut ticad_ui::testkit::UiTestKit, &str, egui::Rect),
) {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", size);
    kit.settle();
    let dock_rect = kit.regions().dock_area.expect("dock_area rect recorded");
    let win_rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(size[0] as f32, size[1] as f32),
    );
    assert_rect_inside(dock_rect, win_rect, "dock_area inside window");

    // 1. Preferences
    kit.shell_mut().preferences.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Configure ticad", dock_rect);
    kit.shell_mut().preferences.close();
    kit.render_initial();
    kit.settle();

    // 2. Board Setup
    kit.shell_mut().board_setup.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Configure Board Setup", dock_rect);
    kit.shell_mut().board_setup.close();
    kit.render_initial();
    kit.settle();

    // 3. Shortcuts
    kit.shell_mut().shortcuts.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Configure Keyboard Shortcuts", dock_rect);
    kit.shell_mut().shortcuts.close();
    kit.render_initial();
    kit.settle();

    // 4. Toolbars
    kit.shell_mut().toolbars.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Configure Toolbars", dock_rect);
    kit.shell_mut().toolbars.close();
    kit.render_initial();
    kit.settle();

    // 5. DRC Prefill
    kit.shell_mut()
        .state
        .drc_prefill
        .open(2, Params::new(), false);
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Run DRC", dock_rect);
    kit.shell_mut().state.drc_prefill.close();
    kit.render_initial();
    kit.settle();

    // 6. Close confirmation
    if let Some(idx) = kit.shell().documents.active_index() {
        kit.shell_mut().documents.set_unsaved(idx, true);
        let _ = kit.shell_mut().documents.request_close(idx);
    }
    kit.render_initial();
    kit.settle();
    check(&mut kit, "Save Changes Before Closing?", dock_rect);
    kit.shell_mut().documents.cancel_close();
    kit.render_initial();
    kit.settle();
}

fn dialog_expected_buttons(title: &str) -> &'static [&'static str] {
    match title {
        "Configure ticad" => &["Reset Page to Defaults", "Close"],
        "Configure Board Setup" => &["Reset to Defaults", "Save", "Apply", "Cancel"],
        "Configure Keyboard Shortcuts" => &["Reset to Defaults", "Close"],
        "Configure Toolbars" => &["Reset to Defaults", "Close"],
        "Run DRC" => &["Refill and Run", "Run Anyway", "Cancel"],
        "Save Changes Before Closing?" => &["Save & Close", "Discard Changes", "Cancel"],
        other => panic!("unexpected dialog {other}"),
    }
}

// Infrastructure test, no requirement (T2.589: all six dialogs sit centered inside window, clear of chrome).
#[test]
fn dialogs_open_inside_window_clear_of_chrome() {
    set_locale("en");
    open_each_dialog_and_check([1280, 800], |kit, title, dock_rect| {
        let bounds = dialog_bounds_from_widgets(kit, title, dialog_expected_buttons(title));
        assert_rect_inside(bounds, dock_rect, &format!("{title} clear of chrome"));
        assert_centered_in(bounds, dock_rect, title);

        let regions = kit.regions();
        for (chrome_name, chrome_rect) in [
            ("menubar", regions.menubar),
            ("toolbar", regions.toolbar),
            ("tool_options", regions.tool_options),
            ("toolbox", regions.toolbox),
            ("command_line", regions.command_line),
            ("status_bar", regions.status_bar),
        ] {
            if let Some(cr) = chrome_rect {
                assert!(
                    !bounds.intersects(cr.shrink(1.0)),
                    "{title} ({bounds:?}) overlaps {chrome_name} ({cr:?})"
                );
            }
        }
    });
}

// Infrastructure test, no requirement (T2.589: dialog buttons are not clipped and Shortcuts rows/column are whole).
#[test]
fn dialog_buttons_not_clipped() {
    set_locale("en");
    open_each_dialog_and_check([1280, 800], |kit, title, dock_rect| {
        let expected_buttons = dialog_expected_buttons(title);
        let win_bounds = dialog_bounds_from_widgets(kit, title, expected_buttons);

        for &btn_label in expected_buttons {
            let btn = find_button(kit, btn_label);
            let btn_bounds = btn.bounds.expect("button bounds");
            assert!(
                btn_bounds.width() >= 30.0 && btn_bounds.height() >= 18.0,
                "{title} button '{btn_label}' has implausibly small bounds {btn_bounds:?}"
            );
            assert_rect_inside(
                btn_bounds,
                dock_rect,
                &format!("{title} button '{btn_label}' inside dock_area"),
            );
        }

        if title == "Configure Keyboard Shortcuts" {
            // Shortcut column must be populated (bound commands appear with real shortcuts).
            let tree = kit.widget_tree();
            let row_nodes: Vec<_> = tree
                .iter()
                .filter(|n| {
                    n.role == Role::Button
                        && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                        && n.bounds
                            .is_some_and(|b| b.height() > 1.0 && win_bounds.contains_rect(b))
                })
                .collect();
            let has_shortcut_binding = row_nodes.iter().any(|n| {
                n.name.as_deref().is_some_and(|s| {
                    let parts: Vec<&str> = s.split(" | ").collect();
                    parts.get(2).is_some_and(|sc| !sc.is_empty() && *sc != "—")
                })
            });
            assert!(
                has_shortcut_binding,
                "Shortcuts dialog should show populated shortcut bindings in the visible rows; rows={:?}",
                row_nodes.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>()
            );

            // Every visible table row must be whole (not clipped at the bottom of its table).
            if let Some(first_h) = row_nodes.first().and_then(|n| n.bounds.map(|b| b.height())) {
                for row in &row_nodes {
                    let h = row.bounds.unwrap().height();
                    assert!(
                        (h - first_h).abs() <= 1.0,
                        "Shortcuts table row height {h:.1} differs from {first_h:.1} (clipped row?)"
                    );
                }
            }
        }
    });
}

// Infrastructure test, no requirement (T2.589: counts use Fluent plural forms instead of '(s)').
#[test]
fn counts_use_plural_forms() {
    for loc in ["en", "qps"] {
        set_locale(loc);

        let drc_one = tr!("drc-prefill-body", count = 1usize);
        let drc_two = tr!("drc-prefill-body", count = 2usize);
        assert!(!drc_one.contains("(s)"), "{loc} drc-prefill-body(1): {drc_one}");
        assert!(!drc_two.contains("(s)"), "{loc} drc-prefill-body(2): {drc_two}");
        assert_ne!(drc_one, drc_two, "{loc} drc-prefill-body should differ for 1 vs 2");

        let rec_one = tr!("recovery-restored-msg", count = 1usize, time = "12:00");
        let rec_two = tr!("recovery-restored-msg", count = 2usize, time = "12:00");
        assert!(!rec_one.contains("(s)"), "{loc} recovery-restored-msg(1): {rec_one}");
        assert!(!rec_two.contains("(s)"), "{loc} recovery-restored-msg(2): {rec_two}");
        assert_ne!(rec_one, rec_two, "{loc} recovery-restored-msg should differ for 1 vs 2");

        let rec_nt_one = tr!("recovery-restored-msg-notime", count = 1usize);
        let rec_nt_two = tr!("recovery-restored-msg-notime", count = 2usize);
        assert!(!rec_nt_one.contains("(s)"), "{loc} recovery-restored-msg-notime(1): {rec_nt_one}");
        assert!(!rec_nt_two.contains("(s)"), "{loc} recovery-restored-msg-notime(2): {rec_nt_two}");
        assert_ne!(rec_nt_one, rec_nt_two, "{loc} recovery-restored-msg-notime should differ for 1 vs 2");

        let ro_one = tr!("board-setup-readonly-reason", count = 1usize, cmds = "board.setup");
        let ro_two = tr!("board-setup-readonly-reason", count = 2usize, cmds = "board.setup, rule.set");
        assert!(!ro_one.contains("(s)"), "{loc} board-setup-readonly-reason(1): {ro_one}");
        assert!(!ro_two.contains("(s)"), "{loc} board-setup-readonly-reason(2): {ro_two}");
        assert_ne!(ro_one, ro_two, "{loc} board-setup-readonly-reason should differ for 1 vs 2");
    }

    set_locale("en");
    assert_eq!(
        tr!("doc-close-confirm-title"),
        "Save Changes Before Closing?"
    );

    let root = common::workspace_root();
    for rel in ["crates/ticad-ui/locales/en.ftl", "crates/ticad-ui/locales/qps.ftl"] {
        let text = std::fs::read_to_string(root.join(rel)).expect("read ftl");
        assert!(
            !text.contains("(s)"),
            "{rel} still contains '(s)' instead of Fluent plural forms"
        );
    }
}
