mod common;

use std::sync::Mutex;

use egui::accesskit::Role;
use ticad_engine::command::Params;
use ticad_ui::i18n::set_locale;
use ticad_ui::tr;

static LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogKind {
    Preferences,
    PreferencesUnavailable,
    BoardSetup,
    Shortcuts,
    Toolbars,
    DrcPrefill,
    CloseConfirm,
}

impl DialogKind {
    fn title(self) -> String {
        match self {
            Self::Preferences | Self::PreferencesUnavailable => tr!("dialog-preferences-title"),
            Self::BoardSetup => tr!("dialog-board-setup-title"),
            Self::Shortcuts => tr!("dialog-shortcuts-title"),
            Self::Toolbars => tr!("dialog-toolbars-title"),
            Self::DrcPrefill => tr!("drc-prefill-title"),
            Self::CloseConfirm => tr!("doc-close-confirm-title"),
        }
    }

    fn expected_buttons(self) -> Vec<String> {
        match self {
            Self::Preferences => vec![tr!("btn-prefs-reset-page"), tr!("btn-prefs-close")],
            Self::PreferencesUnavailable => vec![tr!("btn-prefs-close")],
            Self::BoardSetup => vec![
                tr!("btn-board-setup-reset-page"),
                tr!("btn-board-setup-save"),
                tr!("btn-board-setup-apply"),
                tr!("btn-board-setup-cancel"),
            ],
            Self::Shortcuts => vec![tr!("shortcuts-btn-reset-all"), tr!("shortcuts-btn-close")],
            Self::Toolbars => vec![tr!("toolbars-btn-reset"), tr!("toolbars-btn-close")],
            Self::DrcPrefill => vec![
                tr!("drc-prefill-refill-and-run"),
                tr!("drc-prefill-run-anyway"),
                tr!("drc-prefill-cancel"),
            ],
            Self::CloseConfirm => vec![
                tr!("doc-close-save"),
                tr!("doc-close-discard"),
                tr!("doc-close-cancel"),
            ],
        }
    }
}

fn dialog_frame_bounds(kit: &ticad_ui::testkit::UiTestKit, title: &str) -> egui::Rect {
    let tree = kit.widget_tree();
    tree.iter()
        .find(|n| n.role == Role::Window && n.name.as_deref() == Some(title) && n.bounds.is_some())
        .and_then(|n| n.bounds)
        .unwrap_or_else(|| {
            let windows: Vec<_> = tree
                .iter()
                .filter(|n| n.role == Role::Window)
                .map(|n| (n.name.clone(), n.bounds))
                .collect();
            panic!("dialog Window '{title}' not found in AccessKit tree; windows={windows:?}");
        })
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
    locale: &str,
    check: impl Fn(&mut ticad_ui::testkit::UiTestKit, DialogKind, egui::Rect),
) {
    set_locale(locale);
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
    check(&mut kit, DialogKind::Preferences, dock_rect);
    kit.shell_mut().preferences.close();
    kit.render_initial();
    kit.settle();

    // 2. Board Setup
    kit.shell_mut().board_setup.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, DialogKind::BoardSetup, dock_rect);
    kit.shell_mut().board_setup.close();
    kit.render_initial();
    kit.settle();

    // 3. Shortcuts
    kit.shell_mut().shortcuts.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, DialogKind::Shortcuts, dock_rect);
    kit.shell_mut().shortcuts.close();
    kit.render_initial();
    kit.settle();

    // 4. Toolbars
    kit.shell_mut().toolbars.open();
    kit.render_initial();
    kit.settle();
    check(&mut kit, DialogKind::Toolbars, dock_rect);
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
    check(&mut kit, DialogKind::DrcPrefill, dock_rect);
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
    check(&mut kit, DialogKind::CloseConfirm, dock_rect);
    kit.shell_mut().documents.cancel_close();
    kit.render_initial();
    kit.settle();

    drop(kit);

    // 7. No-board & unavailable-prefs variants
    let mut empty_kit = common::start_shell(size);
    empty_kit.settle();
    let empty_dock = empty_kit
        .regions()
        .dock_area
        .expect("dock_area rect recorded on empty shell");

    empty_kit.shell_mut().state.clear_prefs_handle();
    empty_kit.shell_mut().preferences.open();
    empty_kit.render_initial();
    empty_kit.settle();
    check(&mut empty_kit, DialogKind::PreferencesUnavailable, empty_dock);
    empty_kit.shell_mut().preferences.close();
    empty_kit.render_initial();
    empty_kit.settle();

    empty_kit.shell_mut().board_setup.open();
    empty_kit.render_initial();
    empty_kit.settle();
    check(&mut empty_kit, DialogKind::BoardSetup, empty_dock);
    empty_kit.shell_mut().board_setup.close();
    empty_kit.render_initial();
    empty_kit.settle();
}

fn check_dialog_inside_clear_of_chrome(
    kit: &mut ticad_ui::testkit::UiTestKit,
    kind: DialogKind,
    dock_rect: egui::Rect,
) {
    let title = kind.title();
    let bounds = dialog_frame_bounds(kit, &title);
    assert_rect_inside(bounds, dock_rect, &format!("{title} clear of chrome"));
    assert_centered_in(bounds, dock_rect, &title);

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
}

fn check_dialog_buttons_not_clipped(
    kit: &mut ticad_ui::testkit::UiTestKit,
    kind: DialogKind,
    dock_rect: egui::Rect,
) {
    let title = kind.title();
    let win_frame = dialog_frame_bounds(kit, &title);

    for btn_label in kind.expected_buttons() {
        let btn = find_button(kit, &btn_label);
        let btn_bounds = btn.bounds.expect("button bounds");
        assert!(
            btn_bounds.width() >= 30.0 && btn_bounds.height() >= 18.0,
            "{title} button '{btn_label}' has implausibly small bounds {btn_bounds:?}"
        );
        assert_rect_inside(
            btn_bounds,
            win_frame,
            &format!("{title} button '{btn_label}' inside dialog frame"),
        );
        assert_rect_inside(
            btn_bounds,
            dock_rect,
            &format!("{title} button '{btn_label}' inside dock_area"),
        );
    }

    if kind == DialogKind::Shortcuts {
        let viewport_rect = kit
            .shell()
            .shortcuts
            .table_viewport_rect()
            .expect("Shortcuts table scroll viewport rect recorded");

        // Shortcut column must be populated (bound commands appear with real shortcuts).
        let tree = kit.widget_tree();
        let row_nodes: Vec<_> = tree
            .iter()
            .filter(|n| {
                n.role == Role::Button
                    && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                    && n.bounds
                        .is_some_and(|b| b.height() > 1.0 && win_frame.contains_rect(b))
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

        // Every visible table row (especially the last visible row) must fit whole inside the
        // table's scroll viewport rect rather than being clipped at the bottom.
        let mut visible_rows: Vec<_> = row_nodes
            .into_iter()
            .filter(|n| n.bounds.is_some_and(|b| b.intersects(viewport_rect)))
            .collect();
        visible_rows.sort_by(|a, b| {
            a.bounds
                .unwrap()
                .min
                .y
                .total_cmp(&b.bounds.unwrap().min.y)
        });
        assert!(
            !visible_rows.is_empty(),
            "expected visible rows inside Shortcuts viewport {viewport_rect:?}"
        );
        for row in &visible_rows {
            let row_bounds = row.bounds.unwrap();
            assert_rect_inside(
                row_bounds,
                viewport_rect,
                &format!(
                    "Shortcuts row {:?} clipped by scroll viewport",
                    row.name.as_deref().unwrap_or("")
                ),
            );
        }
    }
}

// Infrastructure test, no requirement (T2.589: all six dialogs sit centered inside window, clear of chrome).
#[test]
fn dialogs_open_inside_window_clear_of_chrome() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    open_each_dialog_and_check([1280, 800], "en", check_dialog_inside_clear_of_chrome);
    open_each_dialog_and_check([800, 540], "en", check_dialog_inside_clear_of_chrome);
    open_each_dialog_and_check([1280, 800], "qps", check_dialog_inside_clear_of_chrome);
    set_locale("en");
}

// Infrastructure test, no requirement (T2.589: dialog buttons are not clipped and Shortcuts rows/column are whole).
#[test]
fn dialog_buttons_not_clipped() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    open_each_dialog_and_check([1280, 800], "en", check_dialog_buttons_not_clipped);
    open_each_dialog_and_check([800, 540], "en", check_dialog_buttons_not_clipped);
    open_each_dialog_and_check([1280, 800], "qps", check_dialog_buttons_not_clipped);
    set_locale("en");
}

// Infrastructure test, no requirement (the kit's frame clock never runs backwards: egui would
// run the dialog's animations in reverse and leave it placed for a title-bar-only height).
#[test]
fn render_initial_after_idle_steps_keeps_dialog_whole() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [800, 540]);
    kit.settle();
    kit.shell_mut().preferences.open();
    kit.render_initial();
    kit.settle();

    // A slow runner steps many idle ticks while a worker builds the scene, so the kit's clock
    // is far ahead of zero when the next frames are drawn.
    kit.step_frames(500);
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    kit.render_initial();
    kit.settle();

    let dock_rect = kit.regions().dock_area.expect("dock_area rect recorded");
    check_dialog_buttons_not_clipped(&mut kit, DialogKind::Preferences, dock_rect);
}

// Infrastructure test, no requirement (T2.589: counts use Fluent plural forms instead of '(s)').
#[test]
fn counts_use_plural_forms() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for loc in ["en", "qps"] {
        set_locale(loc);

        let drc_one = tr!("drc-prefill-body", count = 1usize);
        let drc_two = tr!("drc-prefill-body", count = 2usize);
        assert!(
            !drc_one.contains("(s)") && !drc_one.contains("(ş)"),
            "{loc} drc-prefill-body(1): {drc_one}"
        );
        assert!(
            !drc_two.contains("(s)") && !drc_two.contains("(ş)"),
            "{loc} drc-prefill-body(2): {drc_two}"
        );
        assert_ne!(drc_one, drc_two, "{loc} drc-prefill-body should differ for 1 vs 2");

        let rec_one = tr!("recovery-restored-msg", count = 1usize, time = "12:00");
        let rec_two = tr!("recovery-restored-msg", count = 2usize, time = "12:00");
        assert!(
            !rec_one.contains("(s)") && !rec_one.contains("(ş)"),
            "{loc} recovery-restored-msg(1): {rec_one}"
        );
        assert!(
            !rec_two.contains("(s)") && !rec_two.contains("(ş)"),
            "{loc} recovery-restored-msg(2): {rec_two}"
        );
        assert_ne!(rec_one, rec_two, "{loc} recovery-restored-msg should differ for 1 vs 2");

        let rec_nt_one = tr!("recovery-restored-msg-notime", count = 1usize);
        let rec_nt_two = tr!("recovery-restored-msg-notime", count = 2usize);
        assert!(
            !rec_nt_one.contains("(s)") && !rec_nt_one.contains("(ş)"),
            "{loc} recovery-restored-msg-notime(1): {rec_nt_one}"
        );
        assert!(
            !rec_nt_two.contains("(s)") && !rec_nt_two.contains("(ş)"),
            "{loc} recovery-restored-msg-notime(2): {rec_nt_two}"
        );
        assert_ne!(rec_nt_one, rec_nt_two, "{loc} recovery-restored-msg-notime should differ for 1 vs 2");

        let ro_one = tr!("board-setup-readonly-reason", count = 1usize, cmds = "board.setup");
        let ro_two = tr!("board-setup-readonly-reason", count = 2usize, cmds = "board.setup, rule.set");
        assert!(
            !ro_one.contains("(s)") && !ro_one.contains("(ş)"),
            "{loc} board-setup-readonly-reason(1): {ro_one}"
        );
        assert!(
            !ro_two.contains("(s)") && !ro_two.contains("(ş)"),
            "{loc} board-setup-readonly-reason(2): {ro_two}"
        );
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
            !text.contains("(s)") && !text.contains("(ş)"),
            "{rel} still contains '(s)' or '(ş)' instead of Fluent plural forms"
        );
    }
}
