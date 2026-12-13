//! Automated UI Design Guide conformance harness (T2.161, ARCH_UI_011, ARCH_UI_002).
//!
//! Groundwork for REQ_UI_280 (stage 5): registers screens by panel, dialog, and tool ID so later
//! stages add their screens to the same catalogue.

mod common;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use egui::accesskit::{Node, NodeId, Role, TreeUpdate};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_ui::app::HeadlessShell;
use ticad_ui::i18n::{command_title, locale, set_locale};
use ticad_ui::tokens::{contrast_ratio, ThemeMode, Tokens, PT_TO_PX};

static CONFORMANCE_LOCK: Mutex<()> = Mutex::new(());

/// Category of a registered UI screen in the conformance catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenKind {
    MainWindow,
    Panel,
    Dialog,
    Toolbar,
    Tool,
}

/// Registration entry for a single UI screen (window, panel, dialog, toolbar, or tool).
pub struct ScreenEntry {
    pub id: &'static str,
    pub kind: ScreenKind,
    pub title: &'static str,
    pub activate: fn(&mut HeadlessShell),
    pub deactivate: fn(&mut HeadlessShell),
}

/// Extensible catalogue of all application screens checked by the conformance harness.
pub struct ScreenCatalogue {
    entries: Vec<ScreenEntry>,
}

impl ScreenCatalogue {
    pub fn stage2a() -> Self {
        let mut entries = Vec::new();

        // Main window states
        entries.push(ScreenEntry {
            id: "main_window",
            kind: ScreenKind::MainWindow,
            title: "Main Window",
            activate: |_| {},
            deactivate: |_| {},
        });
        entries.push(ScreenEntry {
            id: "empty_window",
            kind: ScreenKind::MainWindow,
            title: "Empty Window",
            activate: |_| {},
            deactivate: |_| {},
        });

        // Registered dockable panels (stage 2a)
        let panel_specs: &[(&str, &str)] = &[
            ("console", "Console"),
            ("design_status", "Design Status"),
            ("history", "History"),
            ("versions", "Versions"),
            ("layers", "Layers"),
            ("nets", "Nets"),
            ("object_list", "Objects"),
            ("overview", "Overview"),
            ("properties", "Properties"),
            ("query_builder", "Query Builder"),
            ("route_settings", "Route Settings"),
            ("search", "Search"),
            ("select_filter", "Selection Filter"),
            ("netlist_changes", "Netlist Changes"),
            ("violations", "Violations"),
        ];
        for &(id, title) in panel_specs {
            entries.push(ScreenEntry {
                id,
                kind: ScreenKind::Panel,
                title,
                activate: match id {
                    "console" => |s| { s.shell.workspace.show_panel("console"); },
                    "design_status" => |s| { s.shell.workspace.show_panel("design_status"); },
                    "history" => |s| { s.shell.workspace.show_panel("history"); },
                    "versions" => |s| { s.shell.workspace.show_panel("versions"); },
                    "layers" => |s| { s.shell.workspace.show_panel("layers"); },
                    "nets" => |s| { s.shell.workspace.show_panel("nets"); },
                    "object_list" => |s| { s.shell.workspace.show_panel("object_list"); },
                    "overview" => |s| { s.shell.workspace.show_panel("overview"); },
                    "properties" => |s| { s.shell.workspace.show_panel("properties"); },
                    "query_builder" => |s| { s.shell.workspace.show_panel("query_builder"); },
                    "route_settings" => |s| { s.shell.workspace.show_panel("route_settings"); },
                    "search" => |s| { s.shell.workspace.show_panel("search"); },
                    "select_filter" => |s| { s.shell.workspace.show_panel("select_filter"); },
                    "netlist_changes" => |s| { s.shell.workspace.show_panel("netlist_changes"); },
                    "violations" => |s| { s.shell.workspace.show_panel("violations"); },
                    _ => unreachable!(),
                },
                deactivate: |s| {
                    s.shell.workspace.reset();
                },
            });
        }

        // Registered dialogs (stage 2a)
        entries.push(ScreenEntry {
            id: "preferences",
            kind: ScreenKind::Dialog,
            title: "Configure ticad",
            activate: |s| s.shell.preferences.open(),
            deactivate: |s| s.shell.preferences.close(),
        });
        entries.push(ScreenEntry {
            id: "shortcuts",
            kind: ScreenKind::Dialog,
            title: "Configure Keyboard Shortcuts",
            activate: |s| s.shell.shortcuts.open(),
            deactivate: |s| s.shell.shortcuts.close(),
        });
        entries.push(ScreenEntry {
            id: "toolbars",
            kind: ScreenKind::Dialog,
            title: "Configure Toolbars",
            activate: |s| s.shell.toolbars.open(),
            deactivate: |s| s.shell.toolbars.close(),
        });
        entries.push(ScreenEntry {
            id: "board_setup",
            kind: ScreenKind::Dialog,
            title: "Board Setup",
            activate: |s| s.shell.board_setup.open(),
            deactivate: |s| s.shell.board_setup.close(),
        });
        entries.push(ScreenEntry {
            id: "drc_prefill",
            kind: ScreenKind::Dialog,
            title: "Run DRC",
            activate: |s| s.shell.state.drc_prefill.open(2, Params::new(), false),
            deactivate: |s| s.shell.state.drc_prefill.close(),
        });
        entries.push(ScreenEntry {
            id: "close_confirmation",
            kind: ScreenKind::Dialog,
            title: "Unsaved Changes",
            activate: |s| {
                if let Some(idx) = s.shell.documents.active_index() {
                    s.shell.documents.set_unsaved(idx, true);
                    let _ = s.shell.documents.request_close(idx);
                }
            },
            deactivate: |s| {
                s.shell.documents.cancel_close();
                if let Some(idx) = s.shell.documents.active_index() {
                    s.shell.documents.set_unsaved(idx, false);
                }
            },
        });

        // Registered toolbars (stage 2a)
        entries.push(ScreenEntry {
            id: "main_toolbar",
            kind: ScreenKind::Toolbar,
            title: "Main Toolbar",
            activate: |_| {},
            deactivate: |_| {},
        });
        entries.push(ScreenEntry {
            id: "tool_options",
            kind: ScreenKind::Toolbar,
            title: "Tool Options",
            activate: |_| {},
            deactivate: |_| {},
        });

        // Registered tools (stage 2a; move, route and draw from T2.583)
        entries.push(ScreenEntry {
            id: "select",
            kind: ScreenKind::Tool,
            title: "Select",
            activate: |_| {},
            deactivate: |_| {},
        });
        entries.push(ScreenEntry {
            id: "move",
            kind: ScreenKind::Tool,
            title: "Move",
            activate: |_| {},
            deactivate: |_| {},
        });
        entries.push(ScreenEntry {
            id: "route",
            kind: ScreenKind::Tool,
            title: "Route",
            activate: |_| {},
            deactivate: |_| {},
        });
        entries.push(ScreenEntry {
            id: "draw",
            kind: ScreenKind::Tool,
            title: "Draw",
            activate: |_| {},
            deactivate: |_| {},
        });

        Self { entries }
    }

    pub fn entries(&self) -> &[ScreenEntry] {
        &self.entries
    }

    pub fn ids_of(&self, kind: ScreenKind) -> HashSet<&'static str> {
        self.entries
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| e.id)
            .collect()
    }
}

#[derive(Default)]
struct AccessKitSnapshot {
    root: Option<NodeId>,
    nodes: HashMap<NodeId, Node>,
}

impl AccessKitSnapshot {
    fn apply(&mut self, update: TreeUpdate) {
        if let Some(tree) = update.tree {
            self.root = Some(tree.root);
        }
        for (id, node) in update.nodes {
            self.nodes.insert(id, node);
        }
    }

    fn live_nodes(&self) -> Vec<(NodeId, &Node, bool)> {
        let Some(root) = self.root else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back((root, false));
        visited.insert(root);
        while let Some((id, in_scroll)) = queue.pop_front() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            out.push((id, node, in_scroll));
            let child_in_scroll = in_scroll || node.role() == Role::ScrollView;
            for &child in node.children() {
                if visited.insert(child) {
                    queue.push_back((child, child_in_scroll));
                }
            }
        }
        out
    }
}

fn is_interactive_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::ComboBox
            | Role::TextInput
            | Role::Slider
            | Role::Tab
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Switch
            | Role::SpinButton
    )
}

fn step_and_sync(shell: &mut HeadlessShell, ak: &mut AccessKitSnapshot, time_ms: &mut u64) {
    *time_ms += 16;
    shell.step_inputs(
        vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))],
        Duration::from_millis(*time_ms),
    );
    if let Some(update) = shell.accesskit_update().cloned() {
        ak.apply(update);
    }
    for _ in 0..4 {
        *time_ms += 16;
        if !shell.step_idle(Duration::from_millis(*time_ms)) {
            break;
        }
        if let Some(update) = shell.accesskit_update().cloned() {
            ak.apply(update);
        }
    }
}

fn set_theme(shell: &mut HeadlessShell, mode: ThemeMode) {
    let val = match mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    let mut params = Params::default();
    params.0.insert("theme".into(), Value::Text(val.into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("ui.theme", params)
        .recv()
        .expect("ui.theme reply");
    assert!(!reply.is_error, "ui.theme {val} failed: {}", reply.text);
}

fn check_tokens_and_styles() {
    let ctx = egui::Context::default();
    for tokens in [Tokens::dark(), Tokens::light()] {
        // UIG-028..030: spacing & inset tokens
        assert_eq!(tokens.space_s, 4.0, "space_s must be 4 px");
        assert_eq!(tokens.space_m, 6.0, "space_m must be 6 px");
        assert_eq!(tokens.space_l, 8.0, "space_l must be 8 px");
        assert!(tokens.row >= 24.0, "row height must be >= 24 px");
        assert!(tokens.control >= 24.0, "control height must be >= 24 px");

        tokens.apply(&ctx);
        let style = ctx.style_of(match tokens.mode {
            ThemeMode::Dark => egui::Theme::Dark,
            ThemeMode::Light => egui::Theme::Light,
        });
        assert_eq!(style.spacing.item_spacing, egui::vec2(tokens.space_s, tokens.space_s));
        assert_eq!(style.spacing.window_margin, egui::Margin::same(tokens.space_l as i8));
        assert!(
            style.spacing.interact_size.y >= 24.0,
            "interact_size.y ({}) must be >= 24.0 (UIG-032)",
            style.spacing.interact_size.y
        );

        // UIG-033: typography sizes
        assert!(
            tokens.text_small.size >= 8.0 * PT_TO_PX,
            "text_small ({}) must be >= 8 pt (UIG-033)",
            tokens.text_small.size
        );
        assert!(tokens.text_small.size <= tokens.text_body.size);
        assert!(tokens.text_body.size <= tokens.text_heading.size);
        assert!(tokens.text_heading.size <= tokens.text_title.size);

        // UIG-128: text contrast >= 4.5:1
        for (fg_name, fg) in [
            ("fg_text", tokens.fg_text),
            ("fg_inactive", tokens.fg_inactive),
            ("fg_link", tokens.fg_link),
            ("fg_negative", tokens.fg_negative),
            ("fg_neutral", tokens.fg_neutral),
            ("fg_positive", tokens.fg_positive),
        ] {
            for (bg_name, bg) in [
                ("bg_window", tokens.bg_window),
                ("bg_window_alt", tokens.bg_window_alt),
                ("bg_view", tokens.bg_view),
                ("bg_view_alt", tokens.bg_view_alt),
                ("bg_button", tokens.bg_button),
                ("bg_tooltip", tokens.bg_tooltip),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{:?} contrast {fg_name} on {bg_name} = {ratio:.2} < 4.5 (UIG-128)",
                    tokens.mode
                );
            }
        }
        let sel_ratio = contrast_ratio(tokens.sel_fg, tokens.sel_bg);
        assert!(
            sel_ratio >= 4.5,
            "{:?} selection contrast = {sel_ratio:.2} < 4.5 (UIG-128)",
            tokens.mode
        );

        // UIG-129: control border & focus contrast >= 3.0:1
        for (fg_name, fg) in [
            ("border_control", tokens.border_control),
            ("focus", tokens.focus),
        ] {
            for (bg_name, bg) in [
                ("bg_window", tokens.bg_window),
                ("bg_view", tokens.bg_view),
                ("bg_button", tokens.bg_button),
            ] {
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 3.0,
                    "{:?} non-text contrast {fg_name} on {bg_name} = {ratio:.2} < 3.0 (UIG-129)",
                    tokens.mode
                );
            }
        }
    }
}

fn check_labels_and_titles(shell: &HeadlessShell, findings: &mut Vec<String>) {
    // UIG-021, UIG-104, UIG-118, UIG-120, UIG-121 on registered panels
    for toggle in shell.shell.workspace.panel_toggles() {
        let t = toggle.title.trim();
        if t.is_empty() {
            findings.push(format!("panel {} has empty title", toggle.id));
            continue;
        }
        if t.eq_ignore_ascii_case("advanced") {
            findings.push(format!(
                "panel {} title must not be 'Advanced' (UIG-104)",
                toggle.id
            ));
        }
        if t.contains("...") {
            findings.push(format!(
                "panel {} title {t:?} must not contain '...' (UIG-120)",
                toggle.id
            ));
        }
        let first = t.chars().next().unwrap();
        if !first.is_uppercase() {
            findings.push(format!(
                "panel {} title {t:?} must start with uppercase (UIG-021/UIG-118)",
                toggle.id
            ));
        }
    }

    // UIG-104, UIG-120, UIG-121 on registry commands in English
    set_locale("en");
    let reg = registry();
    for spec in reg.iter() {
        let title = command_title(spec);
        if title.trim().eq_ignore_ascii_case("advanced") {
            findings.push(format!(
                "command {} title must not be 'Advanced' (UIG-104)",
                spec.id
            ));
        }
        if title.contains("...") {
            findings.push(format!(
                "command {} title {title:?} must use '…' not '...' (UIG-120)",
                spec.id
            ));
        }
        if let Some(menu) = &spec.menu {
            for seg in menu.split('/').map(str::trim).filter(|s| !s.is_empty()) {
                if seg.eq_ignore_ascii_case("advanced") {
                    findings.push(format!(
                        "command {} menu {seg:?} must not be 'Advanced' (UIG-104)",
                        spec.id
                    ));
                }
                if seg.contains("...") {
                    findings.push(format!(
                        "command {} menu {seg:?} must use '…' not '...' (UIG-120)",
                        spec.id
                    ));
                }
                let words = seg.split_whitespace().count();
                let chars = seg.chars().count();
                if words > 4 || chars > 30 {
                    findings.push(format!(
                        "command {} menu {seg:?} exceeds 4 words or 30 chars ({words}w, {chars}c) (UIG-121)",
                        spec.id
                    ));
                }
            }
        }
    }
}

fn check_live_tree(
    screen_id: &str,
    mode_label: &str,
    ak: &AccessKitSnapshot,
    logical_size: [f32; 2],
    findings: &mut Vec<String>,
) {
    let nodes = ak.live_nodes();
    if nodes.is_empty() {
        findings.push(format!(
            "screen {screen_id} ({mode_label}) produced an empty AccessKit tree"
        ));
        return;
    }

    let mut target_violations = Vec::new();
    let mut name_violations = Vec::new();
    let mut clip_violations = Vec::new();
    let mut label_violations = Vec::new();

    for (id, node, _in_scroll) in &nodes {
        let role = node.role();
        let bounds = node.bounds().map(|b| {
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        });

        // UIG-132: top-level dialog windows must fit within the logical viewport.
        if role == Role::Window
            && let Some(r) = bounds
            && (r.min.x < -1.0
                || r.min.y < -1.0
                || r.max.x > logical_size[0] + 1.0
                || r.max.y > logical_size[1] + 1.0)
        {
            clip_violations.push(format!(
                "Window {:?} bounds=({:.1},{:.1})..({:.1},{:.1}) > {:?}",
                node.label().unwrap_or(""),
                r.min.x,
                r.min.y,
                r.max.x,
                r.max.y,
                logical_size
            ));
        }

        if is_interactive_role(role) {
            let label = node.label().unwrap_or("").trim();
            if label.is_empty() {
                name_violations.push(format!("{id:?} ({role:?})"));
            }
            if let Some(r) = bounds
                && r.width() > 0.0
                && r.height() > 0.0
            {
                // UIG-032: interactive targets >= 24x24 logical px
                // (exclude egui's built-in Window titlebar "Close window" 14x14 icon).
                let is_egui_window_close = role == Role::Button && label == "Close window";
                if !is_egui_window_close && (r.width() < 23.5 || r.height() < 23.5) {
                    target_violations.push(format!(
                        "{label:?} ({role:?}) = {:.1}x{:.1}",
                        r.width(),
                        r.height()
                    ));
                }
                // UIG-132: dialog action buttons must never clip outside viewport.
                let is_dialog_action = role == Role::Button
                    && matches!(
                        label,
                        "Close"
                            | "Cancel"
                            | "Apply"
                            | "OK"
                            | "Save"
                            | "Refill and Run"
                            | "Run Anyway"
                            | "Save & Close"
                            | "Discard"
                    );
                if is_dialog_action
                    && (r.min.x < -1.0
                        || r.min.y < -1.0
                        || r.max.x > logical_size[0] + 1.0
                        || r.max.y > logical_size[1] + 1.0)
                {
                    clip_violations.push(format!(
                        "{label:?} ({role:?}) bounds=({:.1},{:.1})..({:.1},{:.1}) > {:?}",
                        r.min.x, r.min.y, r.max.x, r.max.y, logical_size
                    ));
                }
            }

            // UIG-104 / UIG-118 / UIG-120 / UIG-121 on English interactive labels.
            if mode_label == "dark" && !label.is_empty() {
                if label.contains("...") {
                    label_violations.push(format!("{label:?} ({role:?}) uses '...' instead of '…' (UIG-120)"));
                }
                if label.eq_ignore_ascii_case("advanced") {
                    label_violations.push(format!("{label:?} ({role:?}) must not be 'Advanced' (UIG-104)"));
                }
                let is_chrome_label = matches!(
                    role,
                    Role::Tab | Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio
                ) || (role == Role::Button
                    && matches!(
                        label,
                        "Close"
                            | "Cancel"
                            | "Apply"
                            | "OK"
                            | "Save"
                            | "Refill and Run"
                            | "Run Anyway"
                            | "Save & Close"
                            | "Discard"
                    ));
                if is_chrome_label {
                    if let Some(first) = label.chars().next()
                        && first.is_alphabetic()
                        && !first.is_uppercase()
                    {
                        label_violations.push(format!("{label:?} ({role:?}) must start with uppercase (UIG-118)"));
                    }
                    let words = label.split_whitespace().count();
                    let chars = label.chars().count();
                    if words > 4 || chars > 30 {
                        label_violations.push(format!(
                            "{label:?} ({role:?}) exceeds 4 words or 30 chars ({words}w, {chars}c) (UIG-121)"
                        ));
                    }
                }
            }
        }
    }

    if !name_violations.is_empty() {
        findings.push(format!(
            "screen {screen_id} ({mode_label}) UIG-131 missing accessible names: {name_violations:?}"
        ));
    }
    if !target_violations.is_empty() {
        findings.push(format!(
            "screen {screen_id} ({mode_label}) UIG-032 targets < 24x24 px: {target_violations:?}"
        ));
    }
    if !clip_violations.is_empty() {
        findings.push(format!(
            "screen {screen_id} ({mode_label}) UIG-132 clipped outside viewport: {clip_violations:?}"
        ));
    }
    if !label_violations.is_empty() {
        findings.push(format!(
            "screen {screen_id} ({mode_label}) label violations: {label_violations:?}"
        ));
    }
}

fn send_key(shell: &mut HeadlessShell, key: egui::Key, shift: bool, time_ms: &mut u64) {
    *time_ms += 16;
    shell.step_inputs(
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: if shift {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            },
        }],
        Duration::from_millis(*time_ms),
    );
}

fn check_tab_and_f6(
    shell: &mut HeadlessShell,
    screen_id: &str,
    check_f6: bool,
    time_ms: &mut u64,
    findings: &mut Vec<String>,
) {
    if check_f6 {
        let mut f6_labels = Vec::new();
        let mut first_label: Option<String> = None;
        for _ in 0..10 {
            send_key(shell, egui::Key::F6, false, time_ms);
            let lbl = shell
                .focused_accesskit_node()
                .and_then(|n| n.label())
                .unwrap_or("")
                .to_owned();
            if first_label.as_ref() == Some(&lbl) && !f6_labels.is_empty() {
                break;
            }
            if first_label.is_none() {
                first_label = Some(lbl.clone());
            }
            f6_labels.push(lbl);
        }
        if f6_labels.len() < 2 {
            findings.push(format!(
                "screen {screen_id} UIG-130: F6 visited < 2 regions: {f6_labels:?}"
            ));
        } else {
            let mut rev_labels = Vec::new();
            for _ in 0..f6_labels.len() {
                send_key(shell, egui::Key::F6, true, time_ms);
                let lbl = shell
                    .focused_accesskit_node()
                    .and_then(|n| n.label())
                    .unwrap_or("")
                    .to_owned();
                rev_labels.push(lbl);
            }
            let expected_rev: Vec<String> = f6_labels.iter().rev().cloned().collect();
            if rev_labels != expected_rev {
                findings.push(format!(
                    "screen {screen_id} UIG-130: Shift+F6 {rev_labels:?} != reverse of F6 {expected_rev:?}"
                ));
            }
        }
    }

    // Tab traversal: find a cycle of focused controls, then verify Shift+Tab reverses it.
    let mut visited_ids = Vec::new();
    let mut visited_labels = Vec::new();
    let mut seen = HashSet::new();
    let mut wrapped = false;
    for _ in 0..120 {
        send_key(shell, egui::Key::Tab, false, time_ms);
        let Some(fid) = shell.focused_id() else {
            continue;
        };
        if !seen.insert(fid) {
            if visited_ids.first() == Some(&fid) {
                wrapped = true;
            }
            break;
        }
        visited_ids.push(fid);
        let lbl = shell
            .focused_accesskit_node()
            .and_then(|n| n.label())
            .unwrap_or("")
            .to_owned();
        visited_labels.push(lbl);
    }

    if visited_ids.is_empty() {
        findings.push(format!(
            "screen {screen_id} UIG-130: Tab did not focus any control"
        ));
        return;
    }

    if wrapped && visited_ids.len() >= 2 {
        let mut rev_ids = Vec::new();
        for _ in 0..visited_ids.len() {
            send_key(shell, egui::Key::Tab, true, time_ms);
            if let Some(fid) = shell.focused_id() {
                rev_ids.push(fid);
            }
        }
        if check_f6 {
            let expected_rev: Vec<egui::Id> = visited_ids.iter().rev().copied().collect();
            if rev_ids != expected_rev {
                findings.push(format!(
                    "screen {screen_id} UIG-130: Shift+Tab order did not reverse Tab order (forward count={}, labels={:?})",
                    visited_ids.len(),
                    visited_labels
                ));
            }
        } else if rev_ids.is_empty() {
            findings.push(format!(
                "screen {screen_id} UIG-130: Shift+Tab did not move focus"
            ));
        }
    }
}

fn screenshot_has_non_uniform_pixels(png_bytes: &[u8]) {
    assert!(!png_bytes.is_empty(), "screenshot PNG is empty");
    let shot = ticad_ui::testkit::Screenshot::from_png(png_bytes).expect("decode PNG screenshot");
    assert!(shot.width > 0 && shot.height > 0);
    let first = shot.pixel(0, 0);
    let differs = shot
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| *p != first);
    assert!(differs, "screenshot is a single solid colour");
}

struct ShotsDir {
    path: PathBuf,
    cleanup: bool,
}

impl ShotsDir {
    fn open() -> Self {
        if let Ok(dir) = std::env::var("TICAD_UIG_SHOTS_DIR") {
            let path = PathBuf::from(dir);
            std::fs::create_dir_all(&path).expect("create TICAD_UIG_SHOTS_DIR");
            Self {
                path,
                cleanup: false,
            }
        } else {
            let path = std::env::temp_dir().join(format!("ticad-uig-shots-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp shots dir");
            Self {
                path,
                cleanup: true,
            }
        }
    }
}

impl Drop for ShotsDir {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

// Infrastructure test, no requirement (T2.161: UI guide conformance check over all stage 2a screens).
#[test]
fn layouts_follow_ui_guide() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    // 1. Token, spacing, typography, and WCAG contrast checks.
    check_tokens_and_styles();

    let catalogue = ScreenCatalogue::stage2a();
    let shots_dir = ShotsDir::open();
    let mut time_ms = 100u64;

    // 2. Start HeadlessShell with a real board and register default panels.
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    // Verify catalogue completeness against registered panels and tools.
    let registered_panels: HashSet<String> = shell
        .shell
        .workspace
        .registered_panel_ids()
        .iter()
        .cloned()
        .collect();
    let catalogued_panels = catalogue.ids_of(ScreenKind::Panel);
    for pid in &registered_panels {
        assert!(
            catalogued_panels.contains(pid.as_str()),
            "registered panel {pid:?} is missing from ScreenCatalogue"
        );
    }
    for tool in shell.shell.menus.tools() {
        let catalogued_tools = catalogue.ids_of(ScreenKind::Tool);
        assert!(
            catalogued_tools.contains(tool.id.as_str()),
            "registered tool {:?} is missing from ScreenCatalogue",
            tool.id
        );
    }
    let catalogued_dialogs = catalogue.ids_of(ScreenKind::Dialog);
    for &did in ticad_ui::app::Shell::DIALOG_IDS {
        assert!(
            catalogued_dialogs.contains(did),
            "registered dialog {did:?} is missing from ScreenCatalogue"
        );
    }
    let catalogued_toolbars = catalogue.ids_of(ScreenKind::Toolbar);
    for &tid in ticad_ui::app::Shell::TOOLBAR_IDS {
        assert!(
            catalogued_toolbars.contains(tid),
            "registered toolbar {tid:?} is missing from ScreenCatalogue"
        );
    }

    let mut findings = Vec::new();

    // 3. Label & title rules across panels and registry commands.
    check_labels_and_titles(&shell, &mut findings);

    // 4. Empty-window placeholder check & screenshots before opening a board.
    {
        let empty_entry = catalogue
            .entries()
            .iter()
            .find(|e| e.id == "empty_window")
            .expect("empty_window in catalogue");
        let mut ak = AccessKitSnapshot::default();
        for (mode, suffix) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
            set_theme(&mut shell, mode);
            (empty_entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak, &mut time_ms);
            check_live_tree(empty_entry.id, suffix, &ak, [1280.0, 800.0], &mut findings);
            let png = shell.screenshot_png();
            screenshot_has_non_uniform_pixels(&png);
            std::fs::write(
                shots_dir.path.join(format!("{}_{suffix}.png", empty_entry.id)),
                png,
            )
            .expect("write empty_window screenshot");
            (empty_entry.deactivate)(&mut shell);
        }
    }

    // 5. Open a board for main window, panels, and dialogs.
    let _board = common::TempBoard::open_in(&mut shell, "conformance");

    // UIG-130: Tab/Shift+Tab and F6/Shift+F6 traversal on the main window.
    {
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak, &mut time_ms);
        check_tab_and_f6(&mut shell, "main_window", true, &mut time_ms, &mut findings);
    }

    // 6. Check every remaining registered screen across:
    //    - Dark & Light themes + screenshot set
    //    - 100%, 150%, 200% scale (no clipping, >= 24px targets, accessible names)
    //    - Pseudo-locale (qps) at 100% scale (no clipping)
    for entry in catalogue.entries() {
        if entry.id == "empty_window" {
            continue;
        }
        let mut ak = AccessKitSnapshot::default();

        // Dark and Light theme screenshots + live checks at 100%
        set_locale("en");
        shell.set_scale_factor(1.0);
        for (mode, suffix) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
            set_theme(&mut shell, mode);
            (entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak, &mut time_ms);
            check_live_tree(entry.id, suffix, &ak, [1280.0, 800.0], &mut findings);
            let png = shell.screenshot_png();
            screenshot_has_non_uniform_pixels(&png);
            std::fs::write(
                shots_dir.path.join(format!("{}_{suffix}.png", entry.id)),
                png,
            )
            .expect("write screenshot");
            (entry.deactivate)(&mut shell);
        }

        // Pseudo-locale (qps) check at 100% scale
        set_locale("qps");
        assert_eq!(locale(), "qps");
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak, &mut time_ms);
        check_live_tree(entry.id, "qps", &ak, [1280.0, 800.0], &mut findings);
        (entry.deactivate)(&mut shell);
        set_locale("en");
    }

    // 6a. UIG-130: Tab/Shift+Tab walk on every panel, dialog, and toolbar screen.
    set_locale("en");
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);
    for entry in catalogue.entries() {
        if entry.id == "empty_window" || entry.id == "main_window" {
            continue;
        }
        let mut ak = AccessKitSnapshot::default();
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak, &mut time_ms);
        check_tab_and_f6(&mut shell, entry.id, false, &mut time_ms, &mut findings);
        (entry.deactivate)(&mut shell);
    }

    // 6b. 150% and 200% scale checks on high-DPI shells (1920x1200 @ 1.5x, 2560x1600 @ 2.0x -> 1280x800 logical)
    for (scale, phys) in [(1.5_f32, [1920_u32, 1200]), (2.0_f32, [2560, 1600])] {
        let mut dpi_shell = HeadlessShell::new_with_adapter(None, phys, Some("software"))
            .expect("high-dpi headless shell starts");
        dpi_shell.shell.register_default_panels();
        dpi_shell.egui_ctx().enable_accesskit();
        dpi_shell.set_scale_factor(scale);
        let _dpi_board = common::TempBoard::open_in(&mut dpi_shell, &format!("dpi-{scale}"));
        dpi_shell.render_initial();
        let mut dpi_time = 100u64;
        let mut ak = AccessKitSnapshot::default();
        for entry in catalogue.entries() {
            if entry.id == "empty_window" {
                continue;
            }
            (entry.activate)(&mut dpi_shell);
            step_and_sync(&mut dpi_shell, &mut ak, &mut dpi_time);
            check_live_tree(
                entry.id,
                &format!("scale_{scale}"),
                &ak,
                [1280.0, 800.0],
                &mut findings,
            );
            // The UI guide review covers 100 % and 200 % scale, so keep the 200 % screenshots too.
            if scale == 2.0 {
                let png = dpi_shell.screenshot_png();
                screenshot_has_non_uniform_pixels(&png);
                std::fs::write(shots_dir.path.join(format!("{}_200.png", entry.id)), png)
                    .expect("write 200 % screenshot");
            }
            (entry.deactivate)(&mut dpi_shell);
        }
    }

    assert!(
        findings.is_empty(),
        "UI guide conformance findings ({}):\n{}",
        findings.len(),
        findings.join("\n")
    );

    // 7. Verify screenshot set is complete (every registered screen has both dark & light PNGs).
    for entry in catalogue.entries() {
        for suffix in ["dark", "light"] {
            let p = shots_dir.path.join(format!("{}_{suffix}.png", entry.id));
            assert!(
                p.exists() && std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false),
                "missing screenshot {}",
                p.display()
            );
        }
    }
}
