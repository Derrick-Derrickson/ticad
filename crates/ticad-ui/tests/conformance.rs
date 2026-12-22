//! Automated UI Design Guide conformance harness (T2.161, ARCH_UI_011, ARCH_UI_002).
//!
//! Groundwork for REQ_UI_280 (stage 5): registers screens by panel, dialog, and tool ID so later
//! stages add their screens to the same catalogue.

mod common;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use egui::accesskit::{Node, NodeId, Role, TreeUpdate};
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_ui::app::HeadlessShell;
use ticad_ui::i18n::{command_title, locale, set_locale};
use ticad_ui::tokens::{contrast_ratio, relative_luminance, user_colour, ThemeMode, Tokens, PT_TO_PX};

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

fn panel_id_for_screen(screen_id: &str) -> &str {
    match screen_id {
        "history.rows" => "history",
        other => other,
    }
}

impl ScreenEntry {
    /// Underlying registered panel ID for `ScreenKind::Panel` entries.
    pub fn panel_id(&self) -> &str {
        panel_id_for_screen(self.id)
    }
}

fn send_command_and_wait_rev(shell: &mut HeadlessShell, cmd: &str, params: Params) {
    let prev_rev = shell.shell.state.snapshot.as_ref().map(|sn| sn.rev);
    shell.shell.state.send_command(cmd, params);
    for _ in 0..200 {
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
        if shell.shell.state.snapshot.as_ref().map(|sn| sn.rev) != prev_rev {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("command {cmd:?} did not advance snapshot revision (rev={prev_rev:?})");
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
            activate: |s| s.shell.workspace.apply_shipped_preset("Routing"),
            deactivate: |s| s.shell.workspace.reset(),
        });
        entries.push(ScreenEntry {
            id: "empty_window",
            kind: ScreenKind::MainWindow,
            title: "Empty Window",
            activate: |_| {},
            deactivate: |_| {},
        });

        // Registered dockable panels (stage 2a + stage 3)
        let panel_specs: &[(&str, &str)] = &[
            ("console", "Console"),
            ("constraints", "Constraints"),
            ("design_status", "Design Status"),
            ("history", "History"),
            ("versions", "Versions"),
            ("layers", "Layers"),
            ("nets", "Nets"),
            ("object_list", "Object List"),
            ("overview", "Overview"),
            ("properties", "Properties"),
            ("query_builder", "Query Builder"),
            ("route_settings", "Route Settings"),
            ("search", "Search"),
            ("select_filter", "Selection Filter"),
            ("netlist_changes", "Netlist Changes"),
            ("unplaced", "Unplaced Components"),
            ("violations", "Violations"),
        ];
        for &(id, title) in panel_specs {
            entries.push(ScreenEntry {
                id,
                kind: ScreenKind::Panel,
                title,
                activate: match id {
                    "console" => |s| { s.shell.workspace.show_panel("console"); },
                    "constraints" => |s| { s.shell.workspace.show_panel("constraints"); },
                    "design_status" => |s| { s.shell.workspace.show_panel("design_status"); },
                    "history" => |s| { s.shell.workspace.show_panel("history"); },
                    "versions" => |s| { s.shell.workspace.show_panel("versions"); },
                    "layers" => |s| { s.shell.workspace.show_panel("layers"); },
                    "nets" => |s| { s.shell.workspace.show_panel("nets"); },
                    "object_list" => |s| { s.shell.workspace.show_panel("object_list"); },
                    "overview" => |s| {
                        s.shell.workspace.show_panel("overview");
                        for _ in 0..200 {
                            let rev = s.shell.state.snapshot.as_ref().map(|sn| sn.rev);
                            let ready = s
                                .shell
                                .workspace
                                .panel::<ticad_ui::panels::overview::OverviewPanel>(
                                    ticad_ui::panels::overview::PANEL_ID,
                                )
                                .is_some_and(|ov| rev.is_some_and(|r| ov.is_ready_for_rev(r)));
                            if ready {
                                break;
                            }
                            let _ = s.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    },
                    "properties" => |s| { s.shell.workspace.show_panel("properties"); },
                    "query_builder" => |s| { s.shell.workspace.show_panel("query_builder"); },
                    "route_settings" => |s| { s.shell.workspace.show_panel("route_settings"); },
                    "search" => |s| { s.shell.workspace.show_panel("search"); },
                    "select_filter" => |s| { s.shell.workspace.show_panel("select_filter"); },
                    "netlist_changes" => |s| { s.shell.workspace.show_panel("netlist_changes"); },
                    "unplaced" => |s| { s.shell.workspace.show_panel("unplaced"); },
                    "violations" => |s| { s.shell.workspace.show_panel("violations"); },
                    _ => unreachable!(),
                },
                deactivate: |s| {
                    s.shell.workspace.reset();
                },
            });
        }
        entries.push(ScreenEntry {
            id: "history.rows",
            kind: ScreenKind::Panel,
            title: "History (with rows)",
            activate: |s| {
                let orig_x = s
                    .shell
                    .state
                    .snapshot
                    .as_ref()
                    .and_then(|sn| sn.board.footprints.iter().find(|fp| fp.reference == "U1"))
                    .map(|fp| ticad_model::to_mm(fp.pos.x))
                    .unwrap_or(15.0);
                send_command_and_wait_rev(
                    s,
                    "place.move",
                    Params::new()
                        .text("reference", "U1")
                        .text("x", &format!("{:.3}mm", orig_x + 1.0)),
                );
                send_command_and_wait_rev(
                    s,
                    "place.move",
                    Params::new()
                        .text("reference", "U1")
                        .text("x", &format!("{:.3}mm", orig_x + 2.0)),
                );
                send_command_and_wait_rev(s, "edit.undo", Params::new());
                s.shell.workspace.show_panel("history");
                for _ in 0..200 {
                    let _ = s.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
                    let ready = s
                        .shell
                        .workspace
                        .panel::<ticad_ui::panels::history::HistoryPanel>(
                            ticad_ui::panels::history::PANEL_ID,
                        )
                        .is_some_and(|hp| hp.has_entries());
                    if ready {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            },
            deactivate: |s| {
                send_command_and_wait_rev(s, "edit.undo", Params::new());
                s.shell.state.status.transient = None;
                s.shell.workspace.reset();
            },
        });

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
            title: "Save Changes Before Closing?",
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
            activate: |s| {
                assert!(
                    s.shell.state.activate_interactive_tool("route"),
                    "activate route tool for tool_options"
                );
            },
            deactivate: clear_tool_and_selection,
        });

        // Registered tools (stage 2a; move, route and draw from T2.583; drag and vertex from T2.584)
        entries.push(ScreenEntry {
            id: "select",
            kind: ScreenKind::Tool,
            title: "Select",
            activate: activate_select_with_item,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "select.lasso",
            kind: ScreenKind::Tool,
            title: "Lasso Select",
            activate: activate_select_lasso_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "move",
            kind: ScreenKind::Tool,
            title: "Move",
            activate: activate_move_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "route",
            kind: ScreenKind::Tool,
            title: "Route",
            activate: activate_route_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "draw",
            kind: ScreenKind::Tool,
            title: "Draw",
            activate: activate_draw_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "drag",
            kind: ScreenKind::Tool,
            title: "Drag",
            activate: activate_drag_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "vertex",
            kind: ScreenKind::Tool,
            title: "Vertex Editor",
            activate: activate_vertex_mid_op,
            deactivate: clear_tool_and_selection,
        });
        entries.push(ScreenEntry {
            id: "measure",
            kind: ScreenKind::Tool,
            title: "Measure",
            activate: activate_measure_mid_op,
            deactivate: clear_tool_and_selection,
        });

        // Message bars and canvas violation marker (T2.584)
        entries.push(ScreenEntry {
            id: "recovery_bar",
            kind: ScreenKind::MainWindow,
            title: "Recovery Bar",
            activate: |s| {
                let status = ticad_engine::RecoveryStatus::Recovered {
                    journal_path: PathBuf::from("board.kicad_pcb.ticad-journal"),
                    commits_replayed: 3,
                    last_record_ms: Some(1_700_000_000_000),
                    last_tool_state: None,
                };
                ticad_ui::recovery::post_recovery_message(&mut s.shell.state, &status);
            },
            deactivate: |s| {
                s.shell
                    .state
                    .messages
                    .dismiss_key(ticad_ui::recovery::KEY_RECOVERY_RESTORED);
            },
        });
        entries.push(ScreenEntry {
            id: "file_change_bar",
            kind: ScreenKind::MainWindow,
            title: "File Change Bar",
            activate: |s| {
                let msg = ticad_ui::status::Message::info(ticad_ui::tr!(
                    "live-file-changed",
                    context: "Message bar prompt when the open board file changes on disk",
                    file = "board.kicad_pcb"
                ))
                .with_key("external-file-change")
                .with_action(
                    "file_change_reload",
                    ticad_ui::tr!(
                        "live-action-reload",
                        context: "Action button on external file change message bar to reload from disk"
                    ),
                )
                .with_action(
                    "file_change_keep",
                    ticad_ui::tr!(
                        "live-action-keep",
                        context: "Action button on external file change message bar to keep local in-memory edits"
                    ),
                );
                s.shell.state.notify(msg);
            },
            deactivate: |s| {
                s.shell.state.messages.dismiss_key("external-file-change");
            },
        });
        entries.push(ScreenEntry {
            id: "violation_marker",
            kind: ScreenKind::MainWindow,
            title: "Violation Marker",
            activate: |s| {
                let snap = s
                    .shell
                    .state
                    .snapshot
                    .clone()
                    .expect("violation_marker requires an open board snapshot");
                let markers = ticad_edit::overlays::markers::collect_markers(&snap);
                let m = markers
                    .first()
                    .expect("violation_marker requires at least one DRC marker");
                s.shell
                    .state
                    .trigger_pick_menu_violation_zoom(&m.key.to_string());
                s.shell.state.trigger_pick_menu_violation_inspect(&m.key);
                let status_text = s
                    .shell
                    .state
                    .status
                    .transient
                    .as_ref()
                    .map(|t| t.text.trim())
                    .unwrap_or("");
                assert!(
                    !status_text.is_empty(),
                    "violation_marker must show readable status bar text"
                );
            },
            deactivate: |s| {
                clear_tool_and_selection(s);
                let _ = ticad_dsl::exec_line(&mut &s.shell.state.handle, "view.zoom_fit_board");
                s.shell.state.poll_changes();
                s.shell.state.status.transient = None;
            },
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

fn board_to_egui_pos(shell: &HeadlessShell, x_mm: f64, y_mm: f64) -> egui::Pos2 {
    let canvas_rect = shell.regions().canvas.expect("canvas region rect");
    let viewport = ticad_edit::view::ViewportSize::new(
        canvas_rect.width() as f64,
        canvas_rect.height() as f64,
    );
    let sp = shell.shell.state.editor.view.board_to_screen(
        ticad_model::units::Point::mm(x_mm, y_mm),
        viewport,
    );
    egui::pos2(canvas_rect.min.x + sp.x as f32, canvas_rect.min.y + sp.y as f32)
}

static TEST_TIME_MS: AtomicU64 = AtomicU64::new(100);

fn next_time_ms() -> u64 {
    TEST_TIME_MS.fetch_add(16, Ordering::Relaxed) + 16
}

fn send_pointer_move(shell: &mut HeadlessShell, pos: egui::Pos2) {
    shell.step_input(
        egui::Event::PointerMoved(pos),
        Duration::from_millis(next_time_ms()),
    );
}

fn send_pointer_button(shell: &mut HeadlessShell, pos: egui::Pos2, pressed: bool) {
    shell.step_input(
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(next_time_ms()),
    );
}

fn pump_idle(shell: &mut HeadlessShell, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    for _ in 0..80 {
        if pred(shell) {
            return;
        }
        let _ = shell.step_idle(Duration::from_millis(next_time_ms()));
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn overlay_contains_near(
    overlay: &ticad_edit::tool::Overlay,
    target_mm: (f64, f64),
    tol_mm: f64,
) -> bool {
    let target = ticad_model::units::Point::mm(target_mm.0, target_mm.1);
    let tol_nm = (tol_mm * 1_000_000.0) as i64;
    let near = |p: ticad_model::units::Point| {
        (p.x - target.x).abs() <= tol_nm && (p.y - target.y).abs() <= tol_nm
    };
    overlay.primitives.iter().any(|prim| match prim {
        ticad_edit::tool::OverlayPrimitive::Line { a, b, .. } => near(*a) || near(*b),
        ticad_edit::tool::OverlayPrimitive::Polyline { points, .. } => {
            points.iter().any(|p| near(*p))
        }
        ticad_edit::tool::OverlayPrimitive::Rect { a, b, .. }
        | ticad_edit::tool::OverlayPrimitive::DashedRect { a, b, .. } => near(*a) || near(*b),
        ticad_edit::tool::OverlayPrimitive::Circle { center, .. }
        | ticad_edit::tool::OverlayPrimitive::Marker { at: center, .. }
        | ticad_edit::tool::OverlayPrimitive::Text { at: center, .. } => near(*center),
        ticad_edit::tool::OverlayPrimitive::Arc { start, mid, end, .. } => {
            near(*start) || near(*mid) || near(*end)
        }
    })
}

fn select_uuids(shell: &mut HeadlessShell, uuids: Vec<String>) {
    shell.shell.state.editor.selection.replace(uuids);
    if let Some(sh) = shell.shell.state.editor.shared_selection() {
        sh.replace(shell.shell.state.editor.selection.items().to_vec());
    }
}

fn clear_tool_and_selection(shell: &mut HeadlessShell) {
    shell.step_input(
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(next_time_ms()),
    );
    let _ = shell.shell.state.activate_interactive_tool("select");
    select_uuids(shell, Vec::new());
}

fn activate_select_with_item(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("select"),
        "activate select tool"
    );
    let (fx, fy) = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|snap| snap.board.footprints.iter().next())
        .map(|fp| {
            let p = fp.pads.first().map_or(fp.pos, |pad| pad.pos);
            (p.x as f64 / 1_000_000.0, p.y as f64 / 1_000_000.0)
        })
        .expect("board has footprint");
    let pos = board_to_egui_pos(shell, fx, fy);
    send_pointer_move(shell, pos);
    send_pointer_button(shell, pos, true);
    send_pointer_button(shell, pos, false);
    pump_idle(shell, |s| !s.shell.state.editor.selection.is_empty());
    assert!(
        !shell.shell.state.editor.selection.is_empty(),
        "select tool click at ({fx}, {fy}) must select an item"
    );
}

fn activate_move_mid_op(shell: &mut HeadlessShell) {
    let (uuid, fx, fy) = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|snap| snap.board.footprints.iter().next())
        .map(|fp| {
            (
                fp.uuid.clone(),
                fp.pos.x as f64 / 1_000_000.0,
                fp.pos.y as f64 / 1_000_000.0,
            )
        })
        .expect("board has footprint");
    select_uuids(shell, vec![uuid]);
    assert!(
        shell.shell.state.activate_interactive_tool("move"),
        "activate move tool"
    );
    let start = board_to_egui_pos(shell, fx, fy);
    let moved = board_to_egui_pos(shell, fx + 6.0, fy + 4.0);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_move(shell, moved);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress() && !t.preview().is_empty())
    });
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("move tool active");
    assert!(
        tool.operation_in_progress(),
        "move tool must have an active operation"
    );
    assert!(
        !tool.preview().is_empty(),
        "move tool must show a non-empty preview"
    );
}

fn activate_route_mid_op(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("route"),
        "activate route tool"
    );
    let (sx, sy) = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|snap| snap.board.footprints.iter().next())
        .and_then(|fp| {
            fp.pads.first().map(|pad| {
                (pad.pos.x as f64 / 1_000_000.0, pad.pos.y as f64 / 1_000_000.0)
            })
        })
        .expect("board has footprint pad");
    let start = board_to_egui_pos(shell, sx, sy);
    let mid = board_to_egui_pos(shell, 24.0, 27.0);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_button(shell, start, false);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress())
    });
    assert!(
        shell
            .shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress()),
        "route session must be active after clicking pad at ({sx}, {sy})"
    );
    send_pointer_move(shell, mid);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| !t.preview().is_empty())
    });
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("route tool active");
    let hint = tool
        .status_hint()
        .filter(|h| !h.is_empty())
        .expect("route tool must show a status hint");
    assert!(
        shell.shell.state.status.transient.is_none(),
        "transient status must be clear so the route hint is displayed (got {:?})",
        shell.shell.state.status.transient.as_ref().map(|t| &t.text)
    );
    assert_eq!(
        shell.shell.state.status.tool_hint.as_deref(),
        Some(ticad_ui::i18n::tool_hint(&hint).as_str()),
        "status bar must display the route tool's status hint"
    );
    assert!(
        !tool.preview().is_empty(),
        "route tool must show a rubber-band preview"
    );
}

fn activate_draw_mid_op(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("draw"),
        "activate draw tool"
    );
    let p0 = board_to_egui_pos(shell, 6.0, 6.0);
    let p1 = board_to_egui_pos(shell, 18.0, 14.0);
    send_pointer_move(shell, p0);
    send_pointer_button(shell, p0, true);
    send_pointer_button(shell, p0, false);
    send_pointer_move(shell, p1);
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("draw tool active");
    assert!(
        tool.operation_in_progress(),
        "draw tool must have an active operation"
    );
    assert!(
        !tool.preview().is_empty(),
        "draw tool must show a preview"
    );
}

fn activate_drag_mid_op(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("drag"),
        "activate drag tool"
    );
    let p0 = board_to_egui_pos(shell, 22.0, 20.0);
    let p1 = board_to_egui_pos(shell, 22.0, 25.0);
    send_pointer_move(shell, p0);
    send_pointer_button(shell, p0, true);
    send_pointer_move(shell, p1);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress() && !t.preview().is_empty())
    });
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("drag tool active");
    assert!(
        tool.operation_in_progress(),
        "drag tool must have an active operation"
    );
    let preview = tool.preview();
    assert!(!preview.is_empty(), "drag tool must show a preview");
    assert!(
        overlay_contains_near(&preview, (22.0, 25.0), 1.5),
        "drag preview must track (22, 25), got: {:?}",
        preview.primitives
    );
}

fn activate_vertex_mid_op(shell: &mut HeadlessShell) {
    if let Some(snap) = shell.shell.state.snapshot.clone()
        && let Some(zone) = snap.board.zones.iter().next()
    {
        select_uuids(shell, vec![zone.uuid.clone()]);
    }
    assert!(
        shell.shell.state.activate_interactive_tool("vertex"),
        "activate vertex tool"
    );
    let p0 = board_to_egui_pos(shell, 5.0, 5.0);
    let p1 = board_to_egui_pos(shell, 8.0, 8.0);
    send_pointer_move(shell, p0);
    send_pointer_button(shell, p0, true);
    send_pointer_move(shell, p1);
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("vertex tool active");
    assert!(
        tool.operation_in_progress(),
        "vertex tool must have an active operation"
    );
    let preview = tool.preview();
    assert!(!preview.is_empty(), "vertex tool must show a preview");
    assert!(
        overlay_contains_near(&preview, (8.0, 8.0), 1.0),
        "vertex preview must track (8, 8), got: {:?}",
        preview.primitives
    );
}

fn activate_select_lasso_mid_op(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("select.lasso"),
        "activate select.lasso tool"
    );
    let p0 = board_to_egui_pos(shell, 6.0, 6.0);
    let p1 = board_to_egui_pos(shell, 18.0, 6.0);
    let p2 = board_to_egui_pos(shell, 14.0, 16.0);
    send_pointer_move(shell, p0);
    send_pointer_button(shell, p0, true);
    send_pointer_move(shell, p1);
    send_pointer_move(shell, p2);
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("select.lasso tool active");
    assert!(
        !tool.preview().is_empty(),
        "select.lasso tool must show a preview"
    );
}

fn activate_measure_mid_op(shell: &mut HeadlessShell) {
    assert!(
        shell.shell.state.activate_interactive_tool("measure"),
        "activate measure tool"
    );
    let p0 = board_to_egui_pos(shell, 6.0, 6.0);
    let p1 = board_to_egui_pos(shell, 18.0, 14.0);
    send_pointer_move(shell, p0);
    send_pointer_button(shell, p0, true);
    send_pointer_button(shell, p0, false);
    send_pointer_move(shell, p1);
    let tool = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("measure tool active");
    assert!(
        tool.operation_in_progress(),
        "measure tool must have an active operation"
    );
    assert!(
        !tool.preview().is_empty(),
        "measure tool must show a preview"
    );
}

fn capture_entry_png(shell: &HeadlessShell, entry: &ScreenEntry) -> Vec<u8> {
    let full_png = shell.screenshot_png();
    let crop_rect = match entry.id {
        "main_toolbar" => shell.regions().toolbar,
        "tool_options" => shell.regions().tool_options,
        _ => None,
    };
    if let Some(r) = crop_rect {
        let s = shell.scale_factor();
        let phys = egui::Rect::from_min_max(
            egui::pos2(r.min.x * s, r.min.y * s),
            egui::pos2(r.max.x * s, r.max.y * s),
        );
        let shot = ticad_ui::testkit::Screenshot::from_png(&full_png).expect("decode full png");
        let cropped = shot.crop(phys);
        if cropped.width > 0 && cropped.height > 0 {
            return cropped.to_png();
        }
    }
    full_png
}

fn ak_has_qps_string(ak: &AccessKitSnapshot) -> bool {
    ak.live_nodes().into_iter().any(|(_, node, _)| {
        node.label()
            .is_some_and(|l| l.contains('·') || (l.starts_with('[') && l.ends_with(']')))
    })
}

fn step_and_sync(shell: &mut HeadlessShell, ak: &mut AccessKitSnapshot) {
    shell.step_inputs(
        Vec::new(),
        Duration::from_millis(next_time_ms()),
    );
    if let Some(update) = shell.accesskit_update().cloned() {
        ak.apply(update);
    }
    for _ in 0..4 {
        if !shell.step_idle(Duration::from_millis(next_time_ms())) {
            break;
        }
        if let Some(update) = shell.accesskit_update().cloned() {
            ak.apply(update);
        }
    }
    // Let dialog fade-in animations (<= 200 ms, UIG-117) finish before screenshots.
    TEST_TIME_MS.fetch_add(250, Ordering::Relaxed);
    shell.render_frame(Duration::from_millis(next_time_ms()));
    if let Some(update) = shell.accesskit_update().cloned() {
        ak.apply(update);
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

fn set_language(shell: &mut HeadlessShell, lang: &str) {
    let mut params = Params::default();
    params.0.insert("language".into(), Value::Text(lang.into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("ui.language", params)
        .recv()
        .expect("ui.language reply");
    assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);
    set_locale(lang);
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

    let dialog_window_bounds: Vec<(String, egui::Rect)> = nodes
        .iter()
        .filter_map(|(_, node, _)| {
            if node.role() == Role::Window {
                node.bounds().map(|b| {
                    (
                        node.label().unwrap_or("").to_owned(),
                        egui::Rect::from_min_max(
                            egui::pos2(b.x0 as f32, b.y0 as f32),
                            egui::pos2(b.x1 as f32, b.y1 as f32),
                        ),
                    )
                })
            } else {
                None
            }
        })
        .collect();

    for (id, node, in_scroll) in &nodes {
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

        // UIG-132: dialog header/content labels must not overlap the dialog title bar.
        if role == Role::Label
            && !*in_scroll
            && let Some(r) = bounds
            && r.width() > 0.0
            && r.height() > 0.0
        {
            for (win_title, win_r) in &dialog_window_bounds {
                let title_bar = egui::Rect::from_min_max(
                    win_r.min,
                    egui::pos2(win_r.max.x, win_r.min.y + 22.0),
                );
                if r.intersects(title_bar) && win_r.contains(r.center()) {
                    clip_violations.push(format!(
                        "Label {:?} ({:.1},{:.1})..({:.1},{:.1}) overlaps Window {:?} title bar ({:.1}..{:.1})",
                        node.label().unwrap_or(""),
                        r.min.x,
                        r.min.y,
                        r.max.x,
                        r.max.y,
                        win_title,
                        title_bar.min.y,
                        title_bar.max.y
                    ));
                }
            }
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
                // UIG-132: dialog action buttons and non-scrolled interactive widgets at 200%
                // fixed-window must never lie outside the viewport.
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
                let is_main_window_chrome = screen_id == "main_window"
                    && mode_label == "scale_2.0_fixed_window"
                    && matches!(role, Role::MenuItem | Role::ComboBox | Role::TextInput);
                if (is_main_window_chrome
                    || is_dialog_action
                    || matches!(
                        label,
                        "Reset Page"
                            | "Reset"
                            | "Defaults"
                            | "Reset Page to Defaults"
                            | "Reset to Defaults"
                    )
                    || role == Role::Search)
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

fn send_key(shell: &mut HeadlessShell, key: egui::Key, shift: bool) {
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
        Duration::from_millis(next_time_ms()),
    );
}

fn check_tab_and_f6(
    shell: &mut HeadlessShell,
    screen_id: &str,
    check_f6: bool,
    findings: &mut Vec<String>,
) {
    if check_f6 {
        let mut f6_labels = Vec::new();
        let mut first_label: Option<String> = None;
        for _ in 0..10 {
            send_key(shell, egui::Key::F6, false);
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
                send_key(shell, egui::Key::F6, true);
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
        send_key(shell, egui::Key::Tab, false);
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
            send_key(shell, egui::Key::Tab, true);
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

fn check_status_bar_for_captured_screen(
    shell: &HeadlessShell,
    entry: &ScreenEntry,
    lang: &str,
    drc_x_by_lang: &mut HashMap<String, f32>,
    findings: &mut Vec<String>,
) {
    if entry.kind != ScreenKind::Tool
        && !matches!(
            entry.id,
            "violation_marker" | "recovery_bar" | "file_change_bar"
        )
    {
        return;
    }

    let Some(status_bar) = shell.regions().status_bar else {
        findings.push(format!("status_bar missing on {} ({lang})", entry.id));
        return;
    };
    let cells: Vec<&(String, egui::Rect, egui::Rect, bool)> = shell
        .last_frame_rendered_texts()
        .iter()
        .filter(|(text, rect, _, _)| !text.is_empty() && status_bar.intersects(*rect))
        .collect();

    let expected_grid = match (
        shell.shell.state.status.grid,
        shell.shell.state.status.grid_hidden,
    ) {
        (Some(g), true) => ticad_ui::tr!(
            "status-grid-hidden",
            context: "Active snap grid spacing in the status bar when grid is hidden",
            grid = ticad_ui::widgets::fields::format_length_readout(
                g,
                shell.shell.state.status.units
            )
        ),
        (Some(g), false) => ticad_ui::tr!(
            "status-grid",
            context: "Active snap grid spacing in the status bar",
            grid = ticad_ui::widgets::fields::format_length_readout(
                g,
                shell.shell.state.status.units
            )
        ),
        (None, _) => ticad_ui::tr!(
            "status-grid-off",
            context: "Status bar label when snap grid is disabled"
        ),
    };
    if !cells
        .iter()
        .any(|(text, rect, clip, elided)| text == &expected_grid && !*elided && rect.right() <= clip.right() + 0.5)
    {
        findings.push(format!(
            "Grid cell '{expected_grid}' missing or clipped on {} ({lang}); got {:?}",
            entry.id,
            cells.iter().map(|(t, _, _, _)| t.as_str()).collect::<Vec<_>>()
        ));
    }

    if shell.shell.state.status.delta.is_some() {
        let expected_delta = ticad_ui::status_fields::format_relative_readout(
            shell.shell.state.status.delta,
            shell.shell.state.status.units,
            shell.shell.state.status.polar_coords,
        );
        if !cells
            .iter()
            .any(|(text, rect, clip, elided)| text == &expected_delta && !*elided && rect.right() <= clip.right() + 0.5)
        {
            findings.push(format!(
                "Delta cell '{expected_delta}' missing or clipped on {} ({lang}); got {:?}",
                entry.id,
                cells.iter().map(|(t, _, _, _)| t.as_str()).collect::<Vec<_>>()
            ));
        }
    }

    if entry.kind == ScreenKind::Tool {
        let expected_drc = match shell.shell.state.status.rule_mode {
            ticad_edit::state::RuleMode::Block => ticad_ui::tr!(
                "status-drc-block",
                context: "Online DRC mode indicator in the status bar when violations block the edit"
            ),
            ticad_edit::state::RuleMode::Highlight => ticad_ui::tr!(
                "status-drc-highlight",
                context: "Online DRC mode indicator in the status bar when violations are highlighted"
            ),
            ticad_edit::state::RuleMode::Ignore => ticad_ui::tr!(
                "status-drc-ignore",
                context: "Online DRC mode indicator in the status bar when violations are ignored"
            ),
        };
        let middle_msg: Option<(bool, &str)> = shell
            .shell
            .state
            .status
            .transient
            .as_ref()
            .map(|m| m.text.as_str())
            .filter(|t| !t.is_empty())
            .map(|t| (false, t))
            .or_else(|| {
                shell
                    .shell
                    .state
                    .status
                    .tool_hint
                    .as_deref()
                    .filter(|h| !h.is_empty())
                    .map(|h| (true, h))
            })
            .or_else(|| {
                shell
                    .shell
                    .state
                    .status
                    .hover_info
                    .as_deref()
                    .filter(|h| !h.is_empty())
                    .map(|h| (false, h))
            });
        let first_hint_shown_whole = middle_msg.is_some_and(|(_, msg)| {
            let parts = ticad_ui::status_fields::split_hint_parts(msg);
            let first_part = parts[0];
            cells.iter().any(|(text, rect, clip, elided)| {
                !*elided
                    && rect.right() <= clip.right() + 0.5
                    && (text == first_part || text.starts_with(&format!("{first_part} · ")))
            })
        });
        if let Some((_, drc_rect, _, _)) = cells.iter().find(|(t, _, _, _)| t == &expected_drc) {
            let expected_x = *drc_x_by_lang
                .entry(lang.to_owned())
                .or_insert(drc_rect.min.x);
            if (drc_rect.min.x - expected_x).abs() > 0.5 {
                findings.push(format!(
                    "DRC cell shifted on {} ({lang}): x={} vs expected {expected_x}",
                    entry.id, drc_rect.min.x
                ));
            }
        } else if !(lang == "qps" && first_hint_shown_whole) {
            // Explicit exemption: in qps at 1280 px, the non-UIG-015 DRC indicator (priority 3)
            // may yield only when doing so makes the active tool hint's first part fit whole.
            findings.push(format!(
                "DRC cell '{expected_drc}' missing on {} ({lang})",
                entry.id
            ));
        }
    }

    let middle_msg: Option<(bool, &str)> = shell
        .shell
        .state
        .status
        .transient
        .as_ref()
        .map(|m| m.text.as_str())
        .filter(|t| !t.is_empty())
        .map(|t| (false, t))
        .or_else(|| {
            shell
                .shell
                .state
                .status
                .tool_hint
                .as_deref()
                .filter(|h| !h.is_empty())
                .map(|h| (true, h))
        })
        .or_else(|| {
            shell
                .shell
                .state
                .status
                .hover_info
                .as_deref()
                .filter(|h| !h.is_empty())
                .map(|h| (false, h))
        });
    if let Some((is_tool_hint, msg)) = middle_msg {
        let parts = ticad_ui::status_fields::split_hint_parts(msg);
        let first_part = parts[0];
        let shown_whole = cells.iter().any(|(text, rect, clip, elided)| {
            !*elided
                && rect.right() <= clip.right() + 0.5
                && (text == first_part || text.starts_with(&format!("{first_part} · ")))
        });
        let single_part_elided = is_tool_hint
            && parts.len() == 1
            && cells.iter().any(|(text, _, _, elided)| {
                *elided
                    && text.ends_with('…')
                    && first_part.starts_with(text.trim_end_matches('…'))
            });
        if !shown_whole && !single_part_elided {
            findings.push(format!(
                "first status message part '{first_part}' is elided or missing on {} ({lang}); cells={:?}",
                entry.id,
                cells
                    .iter()
                    .map(|(t, _, _, elided)| (t.as_str(), *elided))
                    .collect::<Vec<_>>()
            ));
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
    let mut drc_x_by_lang: HashMap<String, f32> = HashMap::new();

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
        let mut empty_dark_png = Vec::new();
        for (mode, suffix) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
            set_theme(&mut shell, mode);
            (empty_entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak);
            check_live_tree(empty_entry.id, suffix, &ak, [1280.0, 800.0], &mut findings);
            let png = capture_entry_png(&shell, empty_entry);
            screenshot_has_non_uniform_pixels(&png);
            if mode == ThemeMode::Dark {
                empty_dark_png = png.clone();
            }
            std::fs::write(
                shots_dir.path.join(format!("{}_{suffix}.png", empty_entry.id)),
                png,
            )
            .expect("write empty_window screenshot");
            (empty_entry.deactivate)(&mut shell);
        }

        set_theme(&mut shell, ThemeMode::Dark);
        set_language(&mut shell, "qps");
        assert_eq!(locale(), "qps");
        (empty_entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);
        check_live_tree(empty_entry.id, "qps", &ak, [1280.0, 800.0], &mut findings);
        let qps_png = capture_entry_png(&shell, empty_entry);
        screenshot_has_non_uniform_pixels(&qps_png);
        assert!(
            qps_png != empty_dark_png || ak_has_qps_string(&ak),
            "empty_window_qps.png must differ from empty_window_dark.png or have a qps string in AccessKit"
        );
        std::fs::write(
            shots_dir.path.join(format!("{}_qps.png", empty_entry.id)),
            qps_png,
        )
        .expect("write empty_window qps screenshot");
        (empty_entry.deactivate)(&mut shell);
        set_language(&mut shell, "en");
    }

    // 5. Open a board with tracks, a zone, and a DRC violation for main window, panels, tools, and dialogs.
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "conformance");

    // UIG-130: Tab/Shift+Tab and F6/Shift+F6 traversal on the main window.
    {
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
        check_tab_and_f6(&mut shell, "main_window", true, &mut findings);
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
        set_language(&mut shell, "en");
        shell.set_scale_factor(1.0);
        let mut dark_png = Vec::new();
        for (mode, suffix) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
            set_theme(&mut shell, mode);
            (entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak);
            check_live_tree(entry.id, suffix, &ak, [1280.0, 800.0], &mut findings);
            check_status_bar_for_captured_screen(
                &shell,
                entry,
                "en",
                &mut drc_x_by_lang,
                &mut findings,
            );
            let png = capture_entry_png(&shell, entry);
            screenshot_has_non_uniform_pixels(&png);
            if mode == ThemeMode::Dark {
                dark_png = png.clone();
            }
            std::fs::write(
                shots_dir.path.join(format!("{}_{suffix}.png", entry.id)),
                png,
            )
            .expect("write screenshot");
            (entry.deactivate)(&mut shell);
        }

        // Pseudo-locale (qps) check at 100% scale
        set_theme(&mut shell, ThemeMode::Dark);
        set_language(&mut shell, "qps");
        assert_eq!(locale(), "qps");
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);
        check_live_tree(entry.id, "qps", &ak, [1280.0, 800.0], &mut findings);
        check_status_bar_for_captured_screen(
            &shell,
            entry,
            "qps",
            &mut drc_x_by_lang,
            &mut findings,
        );
        let qps_png = capture_entry_png(&shell, entry);
        screenshot_has_non_uniform_pixels(&qps_png);
        assert!(
            qps_png != dark_png || ak_has_qps_string(&ak),
            "{}_qps.png must differ from {}_dark.png or have a qps string in AccessKit",
            entry.id, entry.id
        );
        std::fs::write(shots_dir.path.join(format!("{}_qps.png", entry.id)), qps_png)
            .expect("write qps screenshot");
        (entry.deactivate)(&mut shell);
        set_language(&mut shell, "en");
    }

    // 6a. UIG-130: Tab/Shift+Tab walk on every panel, dialog, and toolbar screen.
    set_language(&mut shell, "en");
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);
    for entry in catalogue.entries() {
        if entry.id == "empty_window" || entry.id == "main_window" {
            continue;
        }
        let mut ak = AccessKitSnapshot::default();
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);
        check_tab_and_f6(&mut shell, entry.id, false, &mut findings);
        (entry.deactivate)(&mut shell);
    }

    // 6b. 150% and 200% scale checks on high-DPI shells (1920x1200 @ 1.5x, 2560x1600 @ 2.0x -> 1280x800 logical)
    for (scale, phys, scale_suffix) in [
        (1.5_f32, [1920_u32, 1200], "150"),
        (2.0_f32, [2560, 1600], "200"),
    ] {
        let mut dpi_shell = HeadlessShell::new_with_adapter(None, phys, Some("software"))
            .expect("high-dpi headless shell starts");
        dpi_shell.shell.register_default_panels();
        dpi_shell.egui_ctx().enable_accesskit();
        dpi_shell.set_scale_factor(scale);
        let mut ak = AccessKitSnapshot::default();

        // Capture empty_window at 150% and 200% before opening the board.
        if let Some(empty_entry) = catalogue.entries().iter().find(|e| e.id == "empty_window") {
            (empty_entry.activate)(&mut dpi_shell);
            step_and_sync(&mut dpi_shell, &mut ak);
            check_live_tree(
                empty_entry.id,
                &format!("scale_{scale}"),
                &ak,
                [1280.0, 800.0],
                &mut findings,
            );
            let png = capture_entry_png(&dpi_shell, empty_entry);
            screenshot_has_non_uniform_pixels(&png);
            std::fs::write(
                shots_dir.path.join(format!("{}_{scale_suffix}.png", empty_entry.id)),
                png,
            )
            .expect("write empty_window high-dpi screenshot");
            (empty_entry.deactivate)(&mut dpi_shell);
        }

        let _dpi_board =
            common::TempBoard::open_with_tracks_and_violation(&mut dpi_shell, &format!("dpi-{scale}"));
        dpi_shell.render_initial();
        for entry in catalogue.entries() {
            if entry.id == "empty_window" {
                continue;
            }
            (entry.activate)(&mut dpi_shell);
            step_and_sync(&mut dpi_shell, &mut ak);
            check_live_tree(
                entry.id,
                &format!("scale_{scale}"),
                &ak,
                [1280.0, 800.0],
                &mut findings,
            );
            let png = capture_entry_png(&dpi_shell, entry);
            screenshot_has_non_uniform_pixels(&png);
            std::fs::write(
                shots_dir.path.join(format!("{}_{scale_suffix}.png", entry.id)),
                png,
            )
            .expect("write high-dpi screenshot");
            (entry.deactivate)(&mut dpi_shell);
        }
    }

    // 6c. 200% scale in a fixed 1280x800 physical window (640x400 logical) for main_window,
    //     preferences, and board_setup (UIG-132).
    run_200w_shots(&catalogue, &shots_dir, "w200", &mut findings);

    assert!(
        findings.is_empty(),
        "UI guide conformance findings ({}):\n{}",
        findings.len(),
        findings.join("\n")
    );

    // 7. Verify screenshot set is complete (every registered screen has all variants)
    // and no two screens in the same variant are byte-identical.
    assert_screenshot_set_complete_and_unique(
        &shots_dir.path,
        &catalogue,
        &["dark", "light", "150", "200", "qps"],
    );
}

fn assert_screenshot_set_complete_and_unique(
    dir: &std::path::Path,
    catalogue: &ScreenCatalogue,
    variants: &[&str],
) {
    for &suffix in variants {
        let mut seen: HashMap<Vec<u8>, &'static str> = HashMap::new();
        for entry in catalogue.entries() {
            let p = dir.join(format!("{}_{suffix}.png", entry.id));
            let bytes = std::fs::read(&p).unwrap_or_else(|e| {
                panic!("missing screenshot {}: {e}", p.display());
            });
            assert!(
                !bytes.is_empty(),
                "empty screenshot {}",
                p.display()
            );
            if let Some(prev_id) = seen.insert(bytes, entry.id) {
                panic!(
                    "duplicate screenshot in variant {suffix:?}: {:?} and {:?} produced byte-identical PNGs",
                    prev_id, entry.id
                );
            }
        }
    }
}

// Infrastructure test, no requirement (T2.584: every catalogued screen produces a distinct screenshot).
#[test]
fn screenshot_set_has_no_duplicate_screens() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let catalogue = ScreenCatalogue::stage2a();
    let dir = std::env::temp_dir().join(format!("ticad-uig-dup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dup dir");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let mut ak = AccessKitSnapshot::default();

    let empty_entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "empty_window")
        .expect("empty_window in catalogue");
    set_theme(&mut shell, ThemeMode::Dark);
    (empty_entry.activate)(&mut shell);
    step_and_sync(&mut shell, &mut ak);
    let empty_png = capture_entry_png(&shell, empty_entry);
    screenshot_has_non_uniform_pixels(&empty_png);
    std::fs::write(dir.join("empty_window_dark.png"), empty_png).expect("write empty_window_dark");
    (empty_entry.deactivate)(&mut shell);

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "conformance-dup");
    step_and_sync(&mut shell, &mut ak);

    for entry in catalogue.entries() {
        if entry.id == "empty_window" {
            continue;
        }
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);
        let png = capture_entry_png(&shell, entry);
        screenshot_has_non_uniform_pixels(&png);
        std::fs::write(dir.join(format!("{}_dark.png", entry.id)), png)
            .expect("write dark screenshot");
        (entry.deactivate)(&mut shell);
    }

    assert_screenshot_set_complete_and_unique(&dir, &catalogue, &["dark"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Infrastructure test, no requirement (T2.586: no panel text is clipped at 100% and 200% scale).
#[test]
fn no_panel_text_is_clipped_at_100_and_200_percent() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let catalogue = ScreenCatalogue::stage2a();
    let mut violations: Vec<String> = Vec::new();

    for (scale, phys) in [(1.0_f32, [1280_u32, 800]), (2.0_f32, [2560, 1600])] {
        let mut shell = HeadlessShell::new_with_adapter(None, phys, Some("software"))
            .expect("headless shell starts on lavapipe");
        shell.shell.register_default_panels();
        shell.set_scale_factor(scale);
        let _board =
            common::TempBoard::open_with_tracks_and_violation(&mut shell, &format!("clip-{scale}"));
        shell.render_initial();

        let mut ak = AccessKitSnapshot::default();
        set_theme(&mut shell, ThemeMode::Dark);

        for entry in catalogue.entries() {
            if entry.kind != ScreenKind::Panel {
                continue;
            }
            (entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak);
            // Allow background panel workers (Nets, Search, Object List, Versions) to finish.
            for _ in 0..8 {
                let _ = shell.step_idle(Duration::from_millis(next_time_ms()));
                std::thread::sleep(Duration::from_millis(10));
            }
            shell.render_frame(Duration::from_millis(next_time_ms()));

            let Some(&panel_rect) = shell.shell.regions.panel_rects.get(entry.panel_id()) else {
                violations.push(format!(
                    "[{}:{}%] missing panel_rect",
                    entry.id,
                    (scale * 100.0) as u32
                ));
                (entry.deactivate)(&mut shell);
                continue;
            };

            let cmd_rect = shell.shell.regions.command_line;
            if let Some(cmd_rect) = cmd_rect
                && panel_rect.max.y > cmd_rect.min.y + 0.5
            {
                violations.push(format!(
                    "[{}:{}%] panel overlaps command line: panel_max_y={:.1} > cmd_min_y={:.1}",
                    entry.id,
                    (scale * 100.0) as u32,
                    panel_rect.max.y,
                    cmd_rect.min.y
                ));
            }

            let mut scroll_row_ys: Vec<f32> = Vec::new();
            for (text, text_rect, clip_rect) in shell.last_frame_clipped_texts() {
                if text.trim().is_empty() || !clip_rect.is_positive() {
                    continue;
                }
                if !panel_rect.intersects(*text_rect) {
                    continue;
                }
                let eps = 1.0;
                let is_scroll_clip = shell.last_frame_scroll_clips().iter().any(|r| {
                    (r.min.distance(clip_rect.min) <= 1.5 && r.max.distance(clip_rect.max) <= 1.5)
                        || (r.expand(1.5).contains_rect(*clip_rect)
                            && ((clip_rect.min.y - r.min.y).abs() <= 1.5
                                || (clip_rect.max.y - r.max.y).abs() <= 1.5))
                });
                let horiz_clipped = text_rect.min.x < clip_rect.min.x - eps
                    || text_rect.max.x > clip_rect.max.x + eps
                    || text_rect.min.x < panel_rect.min.x - eps
                    || text_rect.max.x > panel_rect.max.x + eps;
                let vert_clipped = if is_scroll_clip {
                    clip_rect.min.y < panel_rect.min.y - eps
                        || clip_rect.max.y > panel_rect.max.y + eps
                } else {
                    text_rect.min.y < panel_rect.min.y - eps
                        || text_rect.max.y > panel_rect.max.y + eps
                        || text_rect.min.y < clip_rect.min.y - eps
                        || text_rect.max.y > clip_rect.max.y + eps
                };
                let in_scroll_area = is_scroll_clip
                    || shell
                        .last_frame_scroll_clips()
                        .iter()
                        .any(|r| r.expand(1.5).contains_rect(*clip_rect));
                if horiz_clipped || vert_clipped {
                    violations.push(format!(
                        "[{}:{}%] text {:?} ({:.1},{:.1}..{:.1},{:.1}) clipped by clip_rect ({:.1},{:.1}..{:.1},{:.1})",
                        entry.id,
                        (scale * 100.0) as u32,
                        text,
                        text_rect.min.x,
                        text_rect.min.y,
                        text_rect.max.x,
                        text_rect.max.y,
                        clip_rect.min.x,
                        clip_rect.min.y,
                        clip_rect.max.x,
                        clip_rect.max.y,
                    ));
                } else if in_scroll_area {
                    let wholly_inside_scroll = text_rect.min.y >= clip_rect.min.y - eps
                        && text_rect.max.y <= clip_rect.max.y + eps
                        && text_rect.min.y >= panel_rect.min.y - eps
                        && text_rect.max.y <= panel_rect.max.y + eps
                        && cmd_rect.is_none_or(|c| text_rect.max.y <= c.min.y + eps);
                    if wholly_inside_scroll {
                        let y = text_rect.center().y;
                        if !scroll_row_ys.iter().any(|existing| (*existing - y).abs() < 4.0) {
                            scroll_row_ys.push(y);
                        }
                    }
                }
            }

            let min_scroll_rows = match entry.id {
                // Violations is grouped by TypeAndRule, so row 0 is the group header and row 1+ is a data row.
                "violations" => 2,
                "object_list" | "console" => 1,
                _ => 0,
            };
            if scroll_row_ys.len() < min_scroll_rows {
                violations.push(format!(
                    "[{}:{}%] expected at least {min_scroll_rows} whole scroll row(s) inside panel_rect {:?}, found {}",
                    entry.id,
                    (scale * 100.0) as u32,
                    panel_rect,
                    scroll_row_ys.len(),
                ));
            }

            (entry.deactivate)(&mut shell);
        }
    }

    assert!(
        violations.is_empty(),
        "panel text clipping violations ({}):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

fn sample_rgb(rgba: &[u8], width: usize, height: usize, x: usize, y: usize) -> [u8; 3] {
    let x = x.min(width.saturating_sub(1));
    let y = y.min(height.saturating_sub(1));
    let idx = (y * width + x) * 4;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2]]
}

fn dominant_rgb_in_rect(
    rgba: &[u8],
    width: usize,
    height: usize,
    rect: egui::Rect,
) -> Option<[u8; 3]> {
    let x0 = (rect.min.x.floor().max(0.0) as usize).min(width);
    let y0 = (rect.min.y.floor().max(0.0) as usize).min(height);
    let x1 = (rect.max.x.ceil().max(0.0) as usize).min(width);
    let y1 = (rect.max.y.ceil().max(0.0) as usize).min(height);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut counts: HashMap<[u8; 3], usize> = HashMap::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let rgb = sample_rgb(rgba, width, height, x, y);
            *counts.entry(rgb).or_insert(0) += 1;
        }
    }
    counts.into_iter().max_by_key(|&(_, c)| c).map(|(rgb, _)| rgb)
}

fn measure_text_contrast_in_screenshot(
    rgba: &[u8],
    width: usize,
    height: usize,
    text_rect: egui::Rect,
) -> Option<(f32, [u8; 3], [u8; 3])> {
    let bg_rgb = dominant_rgb_in_rect(rgba, width, height, text_rect.expand(1.0))?;
    let bg = user_colour([bg_rgb[0], bg_rgb[1], bg_rgb[2], 255]);
    let x0 = (text_rect.min.x.floor().max(0.0) as usize).min(width);
    let y0 = (text_rect.min.y.floor().max(0.0) as usize).min(height);
    let x1 = (text_rect.max.x.ceil().max(0.0) as usize).min(width);
    let y1 = (text_rect.max.y.ceil().max(0.0) as usize).min(height);
    let mut best_ratio = 1.0_f32;
    let mut best_fg = bg_rgb;
    for y in y0..y1 {
        for x in x0..x1 {
            let rgb = sample_rgb(rgba, width, height, x, y);
            let fg = user_colour([rgb[0], rgb[1], rgb[2], 255]);
            let ratio = contrast_ratio(fg, bg);
            if ratio > best_ratio {
                best_ratio = ratio;
                best_fg = rgb;
            }
        }
    }
    Some((best_ratio, best_fg, bg_rgb))
}

// Infrastructure test, no requirement (T2.585: pane title and body text contrast >= 4.5:1 in both themes).
#[test]
fn light_theme_panels_use_light_fill() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let catalogue = ScreenCatalogue::stage2a();
    let mut shell = HeadlessShell::new_with_adapter(None, [2560, 1600], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.set_scale_factor(2.0);
    let _board =
        common::TempBoard::open_with_tracks_and_violation(&mut shell, "light-panel-fill");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    let mut violations: Vec<String> = Vec::new();

    for (mode, mode_name) in [(ThemeMode::Light, "light"), (ThemeMode::Dark, "dark")] {
        set_theme(&mut shell, mode);
        for entry in catalogue.entries() {
            if entry.kind != ScreenKind::Panel {
                continue;
            }
            (entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak);
            for _ in 0..8 {
                let _ = shell.step_idle(Duration::from_millis(next_time_ms()));
                std::thread::sleep(Duration::from_millis(10));
            }
            shell.render_frame(Duration::from_millis(next_time_ms()));

            let Some(&panel_rect) = shell.shell.regions.panel_rects.get(entry.panel_id()) else {
                violations.push(format!("[{}:{mode_name}] missing panel_rect", entry.id));
                (entry.deactivate)(&mut shell);
                continue;
            };

            let rgba = shell.screenshot_rgba();
            let (w, h) = (2560usize, 1600usize);
            assert_eq!(rgba.len(), w * h * 4);

            let phys_panel_rect = egui::Rect::from_min_max(
                panel_rect.min * 2.0,
                panel_rect.max * 2.0,
            );
            if let Some(dom_rgb) = dominant_rgb_in_rect(&rgba, w, h, phys_panel_rect) {
                let lum = relative_luminance(user_colour([dom_rgb[0], dom_rgb[1], dom_rgb[2], 255]));
                match mode {
                    ThemeMode::Light if lum < 0.5 => {
                        violations.push(format!(
                            "[{}:{mode_name}] panel background is not light: rgb={dom_rgb:?} lum={lum:.3}",
                            entry.id
                        ));
                    }
                    ThemeMode::Dark if lum > 0.2 => {
                        violations.push(format!(
                            "[{}:{mode_name}] dark panel background changed to light: rgb={dom_rgb:?} lum={lum:.3}",
                            entry.id
                        ));
                    }
                    _ => {}
                }
            }

            let mut checked_texts = 0usize;
            for (text, text_rect, clip_rect) in shell.last_frame_clipped_texts() {
                let trimmed = text.trim();
                if trimmed.is_empty()
                    || !panel_rect.contains_rect(*text_rect)
                    || !clip_rect.contains_rect(*text_rect)
                    || text_rect.width() < 2.0
                    || text_rect.height() < 8.0
                {
                    continue;
                }
                // Disabled button labels, input hint placeholders, and coloured severity chips
                // are intentionally dimmed or status-accented rather than pane title/body text.
                if matches!(
                    trimmed,
                    "Restore Version"
                        | "Show Differences"
                        | "Paste"
                        | "Apply Changes"
                        | "Discard"
                        | "Filter…"
                        | "Errors"
                        | "Warnings"
                ) {
                    continue;
                }
                let phys_text_rect = egui::Rect::from_min_max(
                    text_rect.min * 2.0,
                    text_rect.max * 2.0,
                );
                if let Some((ratio, fg, bg)) =
                    measure_text_contrast_in_screenshot(&rgba, w, h, phys_text_rect)
                {
                    checked_texts += 1;
                    if ratio < 4.5 {
                        violations.push(format!(
                            "[{}:{mode_name}] text {:?} contrast {ratio:.2}:1 < 4.5:1 (fg={fg:?}, bg={bg:?})",
                            entry.id, text
                        ));
                    }
                }
            }
            if checked_texts == 0 && entry.id != "overview" {
                violations.push(format!(
                    "[{}:{mode_name}] no visible panel texts measured inside {panel_rect:?}",
                    entry.id
                ));
            }

            (entry.deactivate)(&mut shell);
        }
    }

    assert!(
        violations.is_empty(),
        "theme panel fill / contrast violations ({}):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

// Infrastructure test, no requirement (T2.597: dialog fade-in finishes before conformance screenshots).
#[test]
fn screenshots_taken_after_animation() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "anim-settle");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    set_theme(&mut shell, ThemeMode::Dark);
    let catalogue = ScreenCatalogue::stage2a();
    let entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "board_setup")
        .expect("board_setup in catalogue");

    (entry.activate)(&mut shell);
    step_and_sync(&mut shell, &mut ak);
    let shot_at_capture = capture_entry_png(&shell, entry);

    // Advance an extra 500 ms; if fade-in was already complete, the frame is byte-identical.
    TEST_TIME_MS.fetch_add(500, Ordering::Relaxed);
    shell.render_frame(Duration::from_millis(next_time_ms()));
    let shot_later = capture_entry_png(&shell, entry);
    (entry.deactivate)(&mut shell);

    assert_eq!(
        shot_at_capture, shot_later,
        "dialog screenshot must be taken after fade-in animation finishes"
    );
}

// Infrastructure test, no requirement (T2.597: Console lines are left-aligned).
#[test]
fn console_lines_left_aligned() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "console-align");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    set_theme(&mut shell, ThemeMode::Dark);
    let _ = shell
        .shell
        .state
        .handle
        .invoke("edit.lock", Params::default())
        .recv();
    assert!(shell.shell.workspace.show_panel("console"));
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = *shell
        .shell
        .regions
        .panel_rects
        .get("console")
        .expect("console panel_rect");
    let tokens = shell.shell.state.ui_tokens.clone();
    let line_xs: Vec<f32> = shell
        .last_frame_clipped_texts()
        .iter()
        .filter(|(text, rect, _)| {
            panel_rect.intersects(*rect)
                && rect.min.y > panel_rect.min.y + 40.0
                && !text.trim().is_empty()
                && text.contains("edit.lock")
        })
        .map(|(_, rect, _)| rect.min.x)
        .collect();
    assert!(
        !line_xs.is_empty(),
        "expected at least one Console log line inside {panel_rect:?}"
    );
    let expected_left = panel_rect.min.x + tokens.space_m;
    for x in line_xs {
        assert!(
            x >= expected_left - 1.0 && x <= expected_left + 24.0,
            "Console line min.x={x:.1} should be left-aligned near {expected_left:.1} (panel_rect={panel_rect:?})"
        );
    }
}

// Infrastructure test, no requirement (T2.597, T2.605: every interactive tool checks its toolbox button).
#[test]
fn active_tool_button_checked_for_every_tool() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "toolbox-check");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    let tools = shell.shell.menus.tools().to_vec();
    let shared_ids = ticad_ui::menus::INTERACTIVE_TOOL_IDS;
    assert!(
        shared_ids.contains(&"drag") && shared_ids.contains(&"vertex"),
        "shared interactive tool list must include drag and vertex"
    );

    for &tool_id in shared_ids {
        let tool = tools
            .iter()
            .find(|t| t.id == tool_id)
            .unwrap_or_else(|| panic!("toolbox must include interactive tool {tool_id}"));
        assert!(
            shell.shell.state.activate_interactive_tool(tool_id),
            "activate tool {tool_id}"
        );
        step_and_sync(&mut shell, &mut ak);
        let toggled_buttons: Vec<String> = ak
            .live_nodes()
            .into_iter()
            .filter_map(|(_, node, _)| {
                if node.role() == egui::accesskit::Role::Button
                    && node.toggled() == Some(egui::accesskit::Toggled::True)
                {
                    let label = node.label().unwrap_or("");
                    if tools.iter().any(|t| t.title == label) {
                        return Some(label.to_owned());
                    }
                }
                None
            })
            .collect();
        assert_eq!(
            toggled_buttons,
            vec![tool.title.clone()],
            "when tool {tool_id} is active, exactly its toolbox button must be checked"
        );
    }
}

// Infrastructure test, no requirement (T2.605: every activatable tool is in the shared list).
#[test]
fn every_activatable_tool_is_in_the_list() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "tool-list-check");
    shell.render_initial();

    let shared_ids = ticad_ui::menus::INTERACTIVE_TOOL_IDS;
    let unique_shared: HashSet<&str> = shared_ids.iter().copied().collect();
    assert_eq!(
        unique_shared.len(),
        shared_ids.len(),
        "INTERACTIVE_TOOL_IDS must not contain duplicates"
    );

    for &tool_id in shared_ids {
        assert!(
            shell.shell.state.activate_interactive_tool(tool_id),
            "every id in INTERACTIVE_TOOL_IDS must activate ({tool_id})"
        );
    }

    for tool in shell.shell.menus.tools() {
        assert!(
            shared_ids.contains(&tool.id.as_str()),
            "toolbox tool {:?} must be in INTERACTIVE_TOOL_IDS",
            tool.id
        );
    }

    let catalogue = ScreenCatalogue::stage2a();
    for tool_id in catalogue.ids_of(ScreenKind::Tool) {
        assert!(
            shared_ids.contains(&tool_id),
            "catalogued tool {tool_id:?} must be in INTERACTIVE_TOOL_IDS"
        );
        assert!(
            shell.shell.state.activate_interactive_tool(tool_id),
            "catalogued tool {tool_id:?} must activate"
        );
    }

    assert!(
        !shell.shell.state.activate_interactive_tool("unknown.tool"),
        "unknown tool id must not activate"
    );
}

// Infrastructure test, no requirement (T2.605: every toolbox button has a distinct bundled icon).
#[test]
fn toolbox_icons_distinct() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let menus = ticad_ui::menus::MenuChrome::new();
    let loader = ticad_ui::icons::IconLoader::new();
    let mut seen: HashMap<String, String> = HashMap::new();

    for tool in menus.tools() {
        let icon = tool
            .icon
            .as_deref()
            .unwrap_or_else(|| panic!("toolbox tool {:?} must have an icon", tool.id));
        assert!(
            loader.has_icon(icon),
            "toolbox tool {:?} references missing bundled icon {icon:?}",
            tool.id
        );
        if let Some(prev_tool) = seen.insert(icon.to_owned(), tool.id.clone()) {
            panic!(
                "toolbox tools {prev_tool:?} and {:?} share icon {icon:?}",
                tool.id
            );
        }
    }
}

// Infrastructure test, no requirement (T2.597: panel titles match ScreenCatalogue).
#[test]
fn panel_titles_match_catalogue() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "panel-titles");
    shell.render_initial();

    let toggles = shell.shell.workspace.panel_toggles();
    let catalogue = ScreenCatalogue::stage2a();
    for entry in catalogue.entries() {
        if entry.kind != ScreenKind::Panel {
            continue;
        }
        let pid = entry.panel_id();
        let toggle = toggles
            .iter()
            .find(|t| t.id == pid)
            .unwrap_or_else(|| panic!("panel {:?} must be registered", pid));
        if entry.id == pid {
            assert_eq!(
                toggle.title,
                entry.title,
                "panel {:?} title must match catalogue",
                entry.id
            );
        }
    }

    // Also verify Object List kinds are title-cased.
    let mut ak = AccessKitSnapshot::default();
    assert!(shell.shell.workspace.show_panel("object_list"));
    step_and_sync(&mut shell, &mut ak);
    for _ in 0..8 {
        let _ = shell.step_idle(Duration::from_millis(next_time_ms()));
        std::thread::sleep(Duration::from_millis(10));
    }
    shell.render_frame(Duration::from_millis(next_time_ms()));
    let obj_rect = *shell
        .shell
        .regions
        .panel_rects
        .get("object_list")
        .expect("object_list panel_rect");
    let obj_texts: Vec<&str> = shell
        .last_frame_clipped_texts()
        .iter()
        .filter(|(_, rect, _)| obj_rect.intersects(*rect))
        .map(|(t, _, _)| t.as_str())
        .collect();
    assert!(
        obj_texts.iter().any(|&t| t == "Track" || t == "Via" || t == "Footprint"),
        "Object List should show title-cased kinds, got: {obj_texts:?}"
    );
    assert!(
        !obj_texts.iter().any(|&t| t == "track" || t == "via" || t == "footprint"),
        "Object List must not show lowercase kinds: {obj_texts:?}"
    );
}

// Infrastructure test, no requirement (T2.597: default trailing dock shows Layers names whole at 1280x800).
#[test]
fn default_trailing_dock_shows_layer_names_whole() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "trailing-layers");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    assert!(shell.shell.workspace.show_panel("layers"));
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = *shell
        .shell
        .regions
        .panel_rects
        .get("layers")
        .expect("layers panel_rect");
    let texts: Vec<&str> = shell
        .last_frame_clipped_texts()
        .iter()
        .filter(|(_, rect, _)| panel_rect.intersects(*rect))
        .map(|(t, _, _)| t.as_str())
        .collect();
    assert!(
        texts.contains(&"F.Silkscreen") && texts.contains(&"B.Silkscreen"),
        "Layers panel at 1280x800 must show F.Silkscreen and B.Silkscreen without elision; texts={texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains('…')),
        "Layers panel must not elide layer names at 1280x800: {texts:?}"
    );
}

// Infrastructure test, no requirement (T2.597: panel bodies are inset by space.m from dock edge).
#[test]
fn panel_bodies_inset_from_dock_edge() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "panel-inset");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    let space_m = shell.shell.state.ui_tokens.space_m;
    assert!(shell.shell.workspace.show_panel("query_builder"));
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = *shell
        .shell
        .regions
        .panel_rects
        .get("query_builder")
        .expect("query_builder panel_rect");
    let expr_node = ak
        .live_nodes()
        .into_iter()
        .find_map(|(_, node, _)| {
            if node.role() == egui::accesskit::Role::TextInput
                && node.label() == Some("Query expression")
            {
                node.bounds()
            } else {
                None
            }
        })
        .expect("Query Builder Expression text input in AccessKit");
    assert!(
        expr_node.x0 as f32 >= panel_rect.min.x + space_m - 1.0,
        "Expression box left {} should be inset by space.m ({space_m}) from panel left {}",
        expr_node.x0,
        panel_rect.min.x
    );
    assert!(
        expr_node.x1 as f32 <= panel_rect.max.x - space_m + 1.0,
        "Expression box right {} should be inset by space.m ({space_m}) from panel right {}",
        expr_node.x1,
        panel_rect.max.x
    );
}

// Infrastructure test, no requirement (T2.597: Violations filter field stays clear of command line in main_window).
#[test]
fn violations_filter_clear_of_command_line() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "viol-cmd-clear");
    shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    shell.shell.workspace.apply_shipped_preset("Routing");
    step_and_sync(&mut shell, &mut ak);

    let cmd_rect = shell
        .shell
        .regions
        .command_line
        .expect("command_line region");
    let filter_rect = ak
        .live_nodes()
        .into_iter()
        .find_map(|(_, node, _)| {
            if node.role() == egui::accesskit::Role::TextInput
                && node.label().is_some_and(|l| l.contains("Filter"))
            {
                node.bounds()
            } else {
                None
            }
        })
        .expect("Violations filter TextInput in AccessKit");
    assert!(
        filter_rect.y1 as f32 <= cmd_rect.min.y - 2.0,
        "Violations filter bottom {:.1} must stay clear above command line top {:.1}",
        filter_rect.y1,
        cmd_rect.min.y
    );
}

fn is_number_or_unit_token(tok: &str) -> bool {
    let tok = tok.trim_matches(|c: char| {
        matches!(
            c,
            ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | ':' | '/' | '×' | '±'
        )
    });
    if tok.is_empty() {
        return true;
    }
    let units = [
        "mm", "mil", "in", "µm", "um", "px", "Hz", "kHz", "MHz", "GHz", "dB", "deg", "ms", "µs",
        "ns", "%", "UTC",
    ];
    if units.contains(&tok) {
        return true;
    }
    // Strip a single trailing unit only when preceded by a digit (e.g. "0.25mm", "90deg").
    let core = units
        .iter()
        .find_map(|u| {
            tok.strip_suffix(u)
                .filter(|rest| rest.chars().last().is_some_and(|c| c.is_ascii_digit()))
        })
        .unwrap_or(tok);
    // Pure number, coordinate, percentage, angle, date ("12/14/26"), or time ("09:19:14").
    core.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | '%' | '°' | 'µ' | '/' | ':'))
        && core.chars().any(|c| c.is_ascii_digit())
}

fn is_kicad_layer_name(t: &str) -> bool {
    let exact = [
        "F.Cu",
        "B.Cu",
        "Edge.Cuts",
        "Margin",
        "Rescue",
        "F.Adhes",
        "B.Adhes",
        "F.Adhesive",
        "B.Adhesive",
        "F.Paste",
        "B.Paste",
        "F.SilkS",
        "B.SilkS",
        "F.Silkscreen",
        "B.Silkscreen",
        "F.Mask",
        "B.Mask",
        "Dwgs.User",
        "Cmts.User",
        "Eco1.User",
        "Eco2.User",
        "F.CrtYd",
        "B.CrtYd",
        "F.Fab",
        "B.Fab",
        "User.Drawings",
        "User.Comments",
        "User.Eco1",
        "User.Eco2",
    ];
    if exact.contains(&t) {
        return true;
    }
    if let Some(rest) = t.strip_prefix("In").and_then(|s| s.strip_suffix(".Cu")) {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    if let Some(rest) = t.strip_prefix("Dielectric ") {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn is_measurement_or_delta_readout(t: &str) -> bool {
    // Delta readouts on move/drag overlay: "ΔX +6.0000 mm, ΔY +4.0000 mm"
    if t.starts_with("ΔX ") || t.starts_with("ΔY ") {
        return t
            .split_whitespace()
            .all(|tok| matches!(tok, "ΔX" | "ΔY") || is_number_or_unit_token(tok));
    }
    // Measure tool readout: "d: 14.4222 mm  dx: 12.0000 mm  dy: 8.0000 mm  -33.7°"
    if t.starts_with("d: ") && t.contains("dx:") && t.contains("dy:") {
        return t
            .split_whitespace()
            .all(|tok| matches!(tok, "d:" | "dx:" | "dy:") || is_number_or_unit_token(tok));
    }
    false
}

fn is_fixture_board_data(screen_id: &str, s: &str) -> bool {
    let t = s.trim();
    // Fixture board net names, reference designators, footprint name, and stackup substrate.
    if matches!(t, "SIG_A" | "SIG_B" | "U1" | "U2" | "SMD2" | "FR4") {
        return true;
    }
    match screen_id {
        // Fixture board pad ref + net in select status readout.
        "select" => t == "U1.1 (SIG_A)",
        // Fixture board default netclass name on screens that display netclasses.
        "nets" | "board_setup" | "main_window" => t == "Default",
        // Fixture board DRC shorting/dangling violation rows produced by ticad-drc.
        "violations" => {
            t == "shorting_items"
                || ((t.contains("SIG_A") || t.contains("SIG_B"))
                    && (t.contains("shorting items")
                        || t.contains("shorting_items")
                        || t.starts_with("track [SIG_")
                        || t.starts_with("via [SIG_")))
        }
        // Fixture console command history & engine log lines from TempBoard / language switch.
        "console" => {
            matches!(
                t,
                "ui.language qps"
                    | "view.zoom_fit_board"
                    | "check.drc limit=30 report=all refill=false"
                    | "Zoomed to fit board outline."
                    | "ui language qps"
            ) || t.starts_with("board open requested ")
        }
        // Fixture Query Builder DSL operator & expression.
        "query_builder" => matches!(t, "==" | "Type == 'Track'"),
        // Shortcuts dialog keybindings and command IDs.
        "shortcuts" => {
            matches!(t, "Ctrl+N" | "Ctrl+O" | "Ctrl+S" | "board.new" | "board.open" | "board.save")
        }
        // TextEdit raw config tokens and colour hex values in Preferences.
        "preferences" => {
            matches!(
                t,
                "auto"
                    | "standard-dark"
                    | "down"
                    | "free"
                    | "page"
                    | "Ctrl"
                    | "Ctrl+Shift"
                    | "Shift"
                    | "footprints, tracks, vias, pads, zones, rule_areas, text, graphics, dimensions, points, locked, other"
            ) || (t.starts_with('#')
                && matches!(t.len(), 7 | 9)
                && t[1..].chars().all(|c| c.is_ascii_hexdigit()))
        }
        // Fixture netclass name in Constraints panel.
        "constraints" => t == "Default",
        _ => false,
    }
}

fn split_separator_outside_brackets<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ if depth == 0 && s[i..].starts_with(sep) => {
                parts.push(&s[start..i]);
                i += sep.len();
                start = i;
            }
            _ => {
                let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
    }
    parts.push(&s[start..]);
    parts
}

fn is_allowed_non_qps_string(screen_id: &str, s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return true;
    }
    for sep in [" · ", " — ", ": "] {
        let parts = split_separator_outside_brackets(t, sep);
        if parts.len() > 1 {
            return parts.into_iter().all(|part| is_allowed_non_qps_string(screen_id, part));
        }
    }
    // Already pseudo-localised (qps.ftl entries use [...]), optionally followed by a unit suffix like " (mm)",
    // a numeric group count like " (1)", or fixture net names like " (SIG_A, SIG_B)".
    if t.starts_with('[') && t.ends_with(']') {
        return true;
    }
    if let Some((prefix, suffix)) = t.rsplit_once(" (")
        && prefix.starts_with('[')
        && prefix.ends_with(']')
        && let Some(inner) = suffix.strip_suffix(')')
        && (matches!(inner, "mm" | "mil" | "in" | "um" | "Ω" | "B")
            || (!inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()))
            || inner
                .split(", ")
                .all(|part| is_fixture_board_data(screen_id, part)))
    {
        return true;
    }
    // Single-character symbols, numbers, or punctuation.
    if t.chars().count() <= 1 {
        return true;
    }
    if is_kicad_layer_name(t)
        || is_measurement_or_delta_readout(t)
        || is_fixture_board_data(screen_id, s)
    {
        return true;
    }
    // Numbers, dimensions, coordinates, timestamps, percentages, and unit tokens.
    t.split_whitespace().all(is_number_or_unit_token)
}

// Infrastructure test, no requirement (T2.596: every visible string in every _qps catalogue screen is pseudo-localised).
#[test]
fn qps_screens_have_no_english_words() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "qps-coverage");
    let catalogue = ScreenCatalogue::stage2a();

    set_language(&mut shell, "qps");
    assert_eq!(locale(), "qps");

    assert!(!is_allowed_non_qps_string("layers", "Drag failed: target is locked."));
    assert!(!is_allowed_non_qps_string("layers", "none"));
    assert!(!is_allowed_non_qps_string("layers", "apply"));
    assert!(!is_allowed_non_qps_string("layers", "DRAG"));
    assert!(!is_allowed_non_qps_string("layers", "Pin"));
    assert!(!is_allowed_non_qps_string(
        "route",
        "[Ćłīčķ ···] · Esc cancel · [Ēñŧēř ···]"
    ));

    let mut violations: Vec<String> = Vec::new();
    for entry in catalogue.entries() {
        if entry.id == "empty_window" {
            continue;
        }
        let mut ak = AccessKitSnapshot::default();
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        let mut bad_strings: Vec<String> = Vec::new();
        for s in shell.visible_strings() {
            if !is_allowed_non_qps_string(entry.id, s) {
                bad_strings.push(s.clone());
            }
        }
        bad_strings.sort();
        bad_strings.dedup();
        if !bad_strings.is_empty() {
            violations.push(format!("{} ({}): {:?}", entry.id, bad_strings.len(), bad_strings));
        }

        (entry.deactivate)(&mut shell);
    }

    set_language(&mut shell, "en");
    assert!(
        violations.is_empty(),
        "Found non-pseudo-localised strings in _qps catalogue screens:\n{}",
        violations.join("\n")
    );
}

fn has_non_ascii_letter(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic() && !c.is_ascii())
}

// Infrastructure test, no requirement (T2.601: multi-part tool hints translate each part and follow locale).
#[test]
fn tool_hints_follow_locale() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let hints = [
        "Click to add a corner · V via · / posture · W mode · U undo · Enter finish · Esc cancel",
        "Click a pad, via, track end, or ratsnest line to start routing · Esc cancel",
        "Drag to position · ctrl free-angle · Esc cancel",
        "Move selection · Esc cancel",
        "Click end point · Backspace undo · Esc cancel",
    ];

    set_locale("en");
    for hint in hints {
        assert_eq!(ticad_ui::i18n::tool_hint(hint), hint);
    }

    set_locale("qps");
    for hint in hints {
        let translated = ticad_ui::i18n::tool_hint(hint);
        assert_ne!(translated, hint, "hint must change in qps: {hint}");
        let orig_parts: Vec<&str> = hint.split(" · ").map(str::trim).collect();
        let qps_parts: Vec<&str> = translated.split(" · ").map(str::trim).collect();
        assert_eq!(
            orig_parts.len(),
            qps_parts.len(),
            "translated hint must preserve '·'-separated part count: {translated}"
        );
        for (orig, qps) in orig_parts.iter().zip(qps_parts.iter()) {
            assert!(
                qps.starts_with('[') && qps.ends_with(']'),
                "qps hint part must be bracketed: {qps:?} (from {orig:?})"
            );
            assert!(
                has_non_ascii_letter(qps),
                "qps hint part must be accented: {qps:?} (from {orig:?})"
            );
        }
    }

    set_locale("en");
    for hint in hints {
        assert_eq!(ticad_ui::i18n::tool_hint(hint), hint);
    }
}

// Infrastructure test, no requirement (T2.601: preferences qps strings are accented and keep the colon inside Fluent).
#[test]
fn preferences_qps_strings_accented() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "prefs-qps");

    set_language(&mut shell, "qps");
    let mut pages: Vec<String> = vec![
        "Display".to_owned(),
        "Editing".to_owned(),
        "Mouse".to_owned(),
        "Grids".to_owned(),
        "Colours".to_owned(),
        "Shortcuts".to_owned(),
        "Plugins".to_owned(),
    ];
    if let Some(prefs) = shell.shell.state.prefs_handle() {
        let (schema, _) = prefs.snapshot();
        for def in schema.iter() {
            let qps_title = ticad_ui::i18n::setting_title(&def.path, &def.title);
            assert!(
                qps_title.contains(':'),
                "preference {} missing qps.ftl entry with colon: {qps_title}",
                def.path
            );
        }
        for p in schema.pages() {
            if !pages.iter().any(|existing| existing == p) {
                pages.push(p.to_owned());
            }
        }
    }

    let mut bad: Vec<String> = Vec::new();
    for page in &pages {
        shell.shell.preferences.open_page(page);
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);

        for s in shell.visible_strings() {
            let t = s.trim();
            if !is_allowed_non_qps_string("preferences", s) {
                bad.push(format!("{page}: not-allowed: {t}"));
            } else if t.starts_with('[')
                && t.ends_with(']')
                && t.chars().any(|c| c.is_ascii_alphabetic())
                && !has_non_ascii_letter(t)
            {
                bad.push(format!("{page}: unaccented: {t}"));
            }
        }
    }
    bad.sort();
    bad.dedup();
    shell.shell.preferences.close();
    set_language(&mut shell, "en");

    assert!(
        bad.is_empty(),
        "Preferences qps strings must be accented with colon inside Fluent string:\n{bad:?}"
    );
}

// Infrastructure test, no requirement (T2.601: cached panel bodies and table headers rebuild on locale change).
#[test]
fn panel_headers_follow_locale_change() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "panel-locale");

    let panels = ["properties", "nets", "search", "versions", "violations"];
    let mut ak = AccessKitSnapshot::default();

    // Build all panels and shortcuts dialog in English first.
    for id in panels {
        shell.shell.workspace.show_panel(id);
        step_and_sync(&mut shell, &mut ak);
        shell.shell.workspace.reset();
    }
    shell.shell.shortcuts.open();
    step_and_sync(&mut shell, &mut ak);
    shell.shell.shortcuts.close();

    // Switch to qps and verify each rebuilds without leftover English strings.
    set_language(&mut shell, "qps");
    for id in panels {
        shell.shell.workspace.show_panel(id);
        step_and_sync(&mut shell, &mut ak);
        let bad: Vec<String> = shell
            .visible_strings()
            .iter()
            .filter(|s| !is_allowed_non_qps_string(id, s))
            .map(|s| (*s).clone())
            .collect();
        shell.shell.workspace.reset();
        assert!(
            bad.is_empty(),
            "Panel `{id}` kept English strings after switching en -> qps: {bad:?}"
        );
    }
    shell.shell.shortcuts.open();
    step_and_sync(&mut shell, &mut ak);
    let bad_shortcuts: Vec<String> = shell
        .visible_strings()
        .iter()
        .filter(|s| !is_allowed_non_qps_string("shortcuts", s))
        .map(|s| (*s).clone())
        .collect();
    shell.shell.shortcuts.close();
    assert!(
        bad_shortcuts.is_empty(),
        "Shortcuts dialog kept English strings after switching en -> qps: {bad_shortcuts:?}"
    );

    // Switch back to en and verify no qps bracketed strings remain.
    set_language(&mut shell, "en");
    for id in panels {
        shell.shell.workspace.show_panel(id);
        step_and_sync(&mut shell, &mut ak);
        let leftover_qps: Vec<String> = shell
            .visible_strings()
            .iter()
            .filter(|s| {
                let t = s.trim();
                t.starts_with('[') && t.ends_with(']') && has_non_ascii_letter(t)
            })
            .map(|s| (*s).clone())
            .collect();
        shell.shell.workspace.reset();
        assert!(
            leftover_qps.is_empty(),
            "Panel `{id}` kept qps strings after switching qps -> en: {leftover_qps:?}"
        );
    }
    shell.shell.shortcuts.open();
    step_and_sync(&mut shell, &mut ak);
    let leftover_shortcuts: Vec<String> = shell
        .visible_strings()
        .iter()
        .filter(|s| {
            let t = s.trim();
            t.starts_with('[') && t.ends_with(']') && has_non_ascii_letter(t)
        })
        .map(|s| (*s).clone())
        .collect();
    shell.shell.shortcuts.close();
    assert!(
        leftover_shortcuts.is_empty(),
        "Shortcuts dialog kept qps strings after switching qps -> en: {leftover_shortcuts:?}"
    );
}

fn find_container_for_widget(
    r: egui::Rect,
    screen_kind: ScreenKind,
    screen_id: &str,
    regions: &ticad_ui::app::RegionRects,
    dialog_rects: &[egui::Rect],
) -> Option<(&'static str, egui::Rect)> {
    let center = r.center();
    // Top bars and toolbox never overlap panels.
    let top_bars: &[(&str, Option<egui::Rect>)] = &[
        ("menubar", regions.menubar),
        ("toolbar", regions.toolbar),
        ("tool_options", regions.tool_options),
        ("toolbox", regions.toolbox),
    ];
    for &(name, maybe_rect) in top_bars {
        if let Some(bar) = maybe_rect {
            let matches_axis = if name == "toolbox" {
                bar.y_range().contains(center.y) && center.x <= bar.max.x + 24.0
            } else {
                bar.y_range().contains(center.y)
            };
            if matches_axis {
                return Some((name, bar));
            }
        }
    }
    if screen_kind == ScreenKind::Dialog {
        for &win in dialog_rects {
            if win.x_range().contains(center.x) && center.y >= win.min.y - 2.0 {
                return Some(("dialog", win));
            }
        }
    }
    if screen_kind == ScreenKind::Panel
        && let Some(&panel_rect) = regions.panel_rects.get(panel_id_for_screen(screen_id))
        && panel_rect.x_range().contains(center.x)
        && center.y >= panel_rect.min.y - 28.0
    {
        return Some(("panel", panel_rect));
    }
    let bottom_bars: &[(&str, Option<egui::Rect>)] = &[
        ("command_line", regions.command_line),
        ("status_bar", regions.status_bar),
    ];
    for &(name, maybe_rect) in bottom_bars {
        if let Some(bar) = maybe_rect
            && bar.y_range().contains(center.y)
        {
            return Some((name, bar));
        }
    }
    for &panel_rect in regions.panel_rects.values() {
        if panel_rect.expand(2.0).contains(center) {
            return Some(("panel", panel_rect));
        }
    }
    if let Some(canvas) = regions.canvas
        && canvas.expand(2.0).contains(center)
    {
        return Some(("canvas", canvas));
    }
    None
}

// Infrastructure test, no requirement (T2.604: every interactive widget rect lies inside its panel or bar in qps).
#[test]
fn no_control_outside_its_container_in_qps() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let catalogue = ScreenCatalogue::stage2a();
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "qps_containers");

    set_theme(&mut shell, ThemeMode::Dark);
    set_language(&mut shell, "qps");
    shell.set_scale_factor(1.0);

    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let mut violations = Vec::new();

    for entry in catalogue.entries() {
        if entry.id == "empty_window" {
            continue;
        }
        let mut ak = AccessKitSnapshot::default();
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        let regions = shell.regions().clone();
        let nodes = ak.live_nodes();
        let dialog_rects: Vec<egui::Rect> = nodes
            .iter()
            .filter(|(_, n, _)| n.role() == Role::Window)
            .filter_map(|(_, n, _)| {
                n.bounds().map(|b| {
                    egui::Rect::from_min_max(
                        egui::pos2(b.x0 as f32, b.y0 as f32),
                        egui::pos2(b.x1 as f32, b.y1 as f32),
                    )
                })
            })
            .collect();

        for (id, node, in_scroll) in &nodes {
            let role = node.role();
            if !is_interactive_role(role) {
                continue;
            }
            let Some(b) = node.bounds() else {
                continue;
            };
            let r = egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            if r.width() <= 0.0 || r.height() <= 0.0 {
                continue;
            }
            let label = node.label().unwrap_or("");
            if role == Role::Button && label == "Close window" {
                continue;
            }

            let is_horizontal_table_screen = matches!(
                entry.id,
                "main_window"
                    | "object_list"
                    | "netlist_changes"
                    | "versions"
                    | "board_setup"
                    | "nets"
                    | "search"
                    | "unplaced"
            );

            if let Some((cname, crect)) =
                find_container_for_widget(r, entry.kind, entry.id, &regions, &dialog_rects)
            {
                // Dock tab bar buttons sit just above `panel_rect` inside `dock_area` or `bottom_dock`.
                if cname == "panel" && r.max.y <= crect.min.y + 1.0 {
                    let in_dock = regions
                        .dock_area
                        .is_some_and(|d| d.expand(2.5).contains_rect(r))
                        || regions
                            .bottom_dock
                            .is_some_and(|d| d.expand(2.5).contains_rect(r));
                    if !in_dock {
                        violations.push(format!(
                            "[{}] {:?} ({:?}) rect=({:.1},{:.1})..({:.1},{:.1}) outside dock",
                            entry.id, label, role, r.min.x, r.min.y, r.max.x, r.max.y,
                        ));
                    }
                    continue;
                }
                let is_fixed_bar = matches!(
                    cname,
                    "menubar" | "toolbar" | "tool_options" | "toolbox" | "command_line" | "status_bar"
                );
                let fits = if is_fixed_bar {
                    crect.expand(2.5).contains_rect(r) && viewport.expand(2.5).contains_rect(r)
                } else if is_horizontal_table_screen {
                    // Horizontally scrolled tables (ItemTable) may extend horizontally inside ScrollView.
                    true
                } else {
                    // Vertical ScrollAreas in panels/dialogs clip vertically; check horizontal bounds
                    // for widgets within the visible vertical band.
                    let in_y_band = r.max.y >= crect.min.y - 2.5 && r.min.y <= crect.max.y + 2.5;
                    !in_y_band || (r.min.x >= crect.min.x - 2.5 && r.max.x <= crect.max.x + 2.5)
                };
                if !fits {
                    violations.push(format!(
                        "[{}] {:?} ({:?}) rect=({:.1},{:.1})..({:.1},{:.1}) outside {} rect=({:.1},{:.1})..({:.1},{:.1})",
                        entry.id,
                        label,
                        role,
                        r.min.x,
                        r.min.y,
                        r.max.x,
                        r.max.y,
                        cname,
                        crect.min.x,
                        crect.min.y,
                        crect.max.x,
                        crect.max.y,
                    ));
                }
            } else if !is_horizontal_table_screen && !*in_scroll && !viewport.expand(2.5).contains_rect(r) {
                violations.push(format!(
                    "[{}] {:?} ({:?}) {:?} outside viewport {:?}",
                    entry.id, label, id, r, viewport
                ));
            }
        }

        (entry.deactivate)(&mut shell);
    }

    set_language(&mut shell, "en");
    assert!(
        violations.is_empty(),
        "Interactive controls clipped outside their containers in qps:\n{}",
        violations.join("\n")
    );
}

// Infrastructure test, no requirement (T2.604: column headers in layers_qps and object_list_qps are not elided).
#[test]
fn headers_not_elided_in_qps() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "qps_headers");
    set_theme(&mut shell, ThemeMode::Dark);
    set_language(&mut shell, "qps");
    shell.set_scale_factor(1.0);

    let tokens = Tokens::for_theme(ThemeMode::Dark);
    let mut violations = Vec::new();

    // 1. layers_qps: check every ColumnHeader node emitted by LayersPanel::draw_header.
    {
        let mut ak = AccessKitSnapshot::default();
        shell.shell.workspace.show_panel("layers");
        step_and_sync(&mut shell, &mut ak);

        let expected_headers = [
            ticad_ui::tr!("layers-col-active"),
            ticad_ui::tr!("layers-col-visible"),
            ticad_ui::tr!("layers-col-color"),
            ticad_ui::tr!("layers-col-name"),
            ticad_ui::tr!("layers-col-type"),
            ticad_ui::tr!("layers-col-side"),
        ];
        let hdr_nodes: Vec<_> = ak
            .live_nodes()
            .into_iter()
            .filter(|(_, n, _)| n.role() == Role::ColumnHeader)
            .collect();
        if hdr_nodes.len() < 4 {
            violations.push(format!(
                "[layers_qps] expected at least 4 ColumnHeader nodes, found {}",
                hdr_nodes.len()
            ));
        }
        let pad = tokens.space_s * 0.5;
        for (_, node, _) in &hdr_nodes {
            let title = node.label().unwrap_or("");
            if !expected_headers.iter().any(|h| h == title) {
                continue;
            }
            let text_w = shell.egui_ctx().fonts_mut(|f| {
                f.layout_no_wrap(title.to_owned(), tokens.text_small.clone(), tokens.fg_inactive)
                    .size()
                    .x
            });
            let b = node.bounds().expect("header bounds");
            let col_w = (b.x1 - b.x0) as f32;
            if text_w > col_w - pad + 0.5 {
                violations.push(format!(
                    "[layers_qps] header {title:?} text_w={text_w:.1} > available={:.1} (col_w={col_w:.1})",
                    col_w - pad
                ));
            }
        }
        shell.shell.workspace.reset();
    }

    // 2. object_list_qps: check every column header button in ItemTable.
    {
        let mut ak = AccessKitSnapshot::default();
        shell.shell.workspace.show_panel("object_list");
        step_and_sync(&mut shell, &mut ak);

        let expected_headers = [
            ticad_ui::tr!("object-list-col-kind"),
            ticad_ui::tr!("object-list-col-summary"),
            ticad_ui::tr!("object-list-col-layer"),
            ticad_ui::tr!("object-list-col-net"),
            ticad_ui::tr!("object-list-col-locked"),
            ticad_ui::tr!("object-list-col-uuid"),
        ];
        let nodes = ak.live_nodes();
        for title in &expected_headers {
            let text_w = shell.egui_ctx().fonts_mut(|f| {
                f.layout_no_wrap(title.clone(), tokens.text_heading.clone(), tokens.fg_text)
                    .size()
                    .x
            });
            if let Some((_, node, _)) = nodes.iter().find(|(_, n, _)| {
                n.role() == Role::Button
                    && n.label().is_some_and(|l| l.starts_with(title.as_str()))
            }) {
                let b = node.bounds().expect("object_list header bounds");
                // ItemTable click_rect is (col_w - 6.0); text_rect is col_w - 2 * space_m.
                let col_w = (b.x1 - b.x0) as f32 + 6.0;
                let avail_w = col_w - tokens.space_m * 2.0;
                if text_w > avail_w + 0.5 {
                    violations.push(format!(
                        "[object_list_qps] header {title:?} text_w={text_w:.1} > available={avail_w:.1} (col_w={col_w:.1})"
                    ));
                }
            } else {
                violations.push(format!("[object_list_qps] missing header button for {title:?}"));
            }
        }
        shell.shell.workspace.reset();
    }

    set_language(&mut shell, "en");
    assert!(
        violations.is_empty(),
        "Column headers elided in qps:\n{}",
        violations.join("\n")
    );
}

// Infrastructure test, no requirement (T2.604: Apply Changes and Discard remain visible inside netlist_changes_qps).
#[test]
fn netlist_changes_actions_visible_in_qps() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "qps_eco_actions");
    set_theme(&mut shell, ThemeMode::Dark);
    set_language(&mut shell, "qps");
    shell.set_scale_factor(1.0);

    let mut ak = AccessKitSnapshot::default();
    shell
        .shell
        .workspace
        .dock_panel("netlist_changes", ticad_ui::panels::DockEdge::Bottom);
    shell.shell.workspace.show_panel("netlist_changes");
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = shell
        .regions()
        .panel_rects
        .get("netlist_changes")
        .copied()
        .expect("netlist_changes panel rect");
    let apply_label = ticad_ui::tr!("eco-btn-apply");
    let discard_label = ticad_ui::tr!("eco-btn-discard");

    for label in [&apply_label, &discard_label] {
        let (_, node, in_scroll) = ak
            .live_nodes()
            .into_iter()
            .find(|(_, n, _)| n.role() == Role::Button && n.label() == Some(label.as_str()))
            .unwrap_or_else(|| panic!("missing button {label:?} in netlist_changes_qps"));
        assert!(!in_scroll, "action button {label:?} must not be inside the scroll area");
        let b = node.bounds().expect("button bounds");
        let r = egui::Rect::from_min_max(
            egui::pos2(b.x0 as f32, b.y0 as f32),
            egui::pos2(b.x1 as f32, b.y1 as f32),
        );
        assert!(
            panel_rect.expand(1.5).contains_rect(r),
            "action button {label:?} rect={r:?} falls outside netlist_changes panel rect={panel_rect:?}"
        );
    }

    set_language(&mut shell, "en");
}

#[test]
fn measure_readout_clear_of_line() {
    use ticad_edit::tools::measure::MeasureTool;
    use ticad_edit::tool::{Input, MouseButton, Modifiers, Tool};
    use ticad_model::units::Point;
    use ticad_render::overlay::{LabelAnchor, OverlayPrimitive};
    use ticad_ui::overlays::{OverlayProvider, ToolPreviewProvider, segment_intersects_rect};

    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "measure-clear");
    let snap = shell.shell.state.snapshot.clone().expect("snapshot open");
    let view = ticad_render::ViewRequest::default().resolve(&snap.board, &shell.shell.state.tokens);

    for (ax, ay, bx, by) in [
        (6.0, 6.0, 18.0, 14.0),   // diagonal down-right (same as activate_measure_mid_op)
        (6.0, 14.0, 18.0, 6.0),   // diagonal up-right
        (6.0, 10.0, 18.0, 10.0),  // horizontal
        (10.0, 6.0, 10.0, 18.0),  // vertical
    ] {
        let mut tool = MeasureTool::new(ticad_edit::appearance::AppearanceHandle::default());
        tool.on_input(
            &Input::PointerDown {
                point: Point::mm(ax, ay),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            &snap,
        );
        tool.on_input(
            &Input::PointerMove {
                point: Point::mm(bx, by),
                modifiers: Modifiers::default(),
            },
            &snap,
        );
        let mut editor = ticad_edit::state::EditorState::default();
        editor.activate_tool(Box::new(tool), &snap);
        let provider = ToolPreviewProvider::default();
        let mut list = ticad_render::overlay::OverlayList::new();
        provider.build(&snap, &editor, &view, &mut list);

        let line = list
            .primitives
            .iter()
            .find_map(|p| match p {
                OverlayPrimitive::Line { a_mm, b_mm, .. } => Some((*a_mm, *b_mm)),
                _ => None,
            })
            .expect("measure preview emits line");
        let label = list
            .primitives
            .iter()
            .find_map(|p| match p {
                OverlayPrimitive::TextLabel {
                    at_mm,
                    offset_px,
                    text,
                    scale,
                    anchor,
                    ..
                } => Some((*at_mm, *offset_px, text.clone(), *scale, *anchor)),
                _ => None,
            })
            .expect("measure preview emits text readout");

        let (pa_x, pa_y) = view.mm_to_px(line.0 .0, line.0 .1);
        let (pb_x, pb_y) = view.mm_to_px(line.1 .0, line.1 .1);
        let pa = egui::pos2(pa_x as f32, pa_y as f32);
        let pb = egui::pos2(pb_x as f32, pb_y as f32);

        let (tx, ty) = view.mm_to_px(label.0 .0, label.0 .1);
        let anchor_pt = egui::pos2(tx as f32 + label.1 .0 as f32, ty as f32 + label.1 .1 as f32);
        let font_pt = 8.0 * label.3 as f32;
        let w = (label.2.chars().count() as f32) * font_pt * 0.6;
        let h = font_pt * 1.25;
        let min_x = match label.4 {
            LabelAnchor::TopLeft | LabelAnchor::BottomLeft => anchor_pt.x,
            LabelAnchor::TopRight | LabelAnchor::BottomRight => anchor_pt.x - w,
        };
        let min_y = match label.4 {
            LabelAnchor::TopLeft | LabelAnchor::TopRight => anchor_pt.y,
            LabelAnchor::BottomLeft | LabelAnchor::BottomRight => anchor_pt.y - h,
        };
        let label_rect = egui::Rect::from_min_size(egui::pos2(min_x, min_y), egui::vec2(w, h));
        assert!(
            !segment_intersects_rect(pa, pb, label_rect),
            "measure readout {label_rect:?} intersects line ({pa:?} -> {pb:?}) for ({ax},{ay})->({bx},{by})"
        );
    }
}

#[test]
fn move_snap_label_clear_of_vector() {
    use ticad_edit::tool::OverlayPrimitive as ToolPrimitive;
    use ticad_render::overlay::OverlayPrimitive as RenderOverlayPrimitive;
    use ticad_ui::overlays::{
        choose_glyph_label_placement, clamp_glyph_size_px, collect_glyph_obstacles,
        segment_intersects_rect,
    };

    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "move-clear");
    shell.render_initial();
    activate_move_mid_op(&mut shell);

    let snap = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("snapshot open")
        .clone();
    let canvas_rect = shell.regions().canvas.expect("canvas region rect");
    let vs = &shell.shell.state.editor.view;
    let view = ticad_render::ViewRequest {
        center_mm: Some((
            vs.center.x as f64 / 1_000_000.0,
            vs.center.y as f64 / 1_000_000.0,
        )),
        size_mm: Some((
            canvas_rect.width() as f64 * vs.nm_per_px / 1_000_000.0,
            canvas_rect.height() as f64 * vs.nm_per_px / 1_000_000.0,
        )),
        px: Some((
            (canvas_rect.width().round() as u32).max(1),
            (canvas_rect.height().round() as u32).max(1),
        )),
        ..Default::default()
    }
    .resolve(&snap.board, &shell.shell.state.tokens);
    let list = shell
        .shell
        .state
        .overlays
        .assemble(&snap, &shell.shell.state.editor, &view);

    let to_screen = |pt: (f64, f64)| board_to_egui_pos(&shell, pt.0, pt.1);
    let obstacles = collect_glyph_obstacles(&list, to_screen);

    let (at_mm, size_px, label_text) = list
        .primitives
        .iter()
        .find_map(|p| match p {
            RenderOverlayPrimitive::GlyphMarker {
                at_mm,
                size_px,
                label: Some(txt),
                ..
            } => Some((*at_mm, *size_px, txt.clone())),
            _ => None,
        })
        .expect("assembled move overlays include a labeled snap glyph");

    let p = to_screen(at_mm);
    let half = clamp_glyph_size_px(size_px) * 0.5;
    let label_size = shell.egui_ctx().fonts_mut(|f| {
        f.layout_no_wrap(
            label_text.clone(),
            egui::FontId::proportional(11.0),
            egui::Color32::WHITE,
        )
        .size()
    });
    let (label_pos, align) = choose_glyph_label_placement(p, half, label_size, &obstacles);
    let label_rect = align.anchor_size(label_pos, label_size);

    let tool_preview = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("move tool active")
        .preview();
    let vector_lines: Vec<(egui::Pos2, egui::Pos2)> = tool_preview
        .primitives
        .iter()
        .filter_map(|prim| match prim {
            ToolPrimitive::Line { a, b, .. } => Some((
                to_screen((a.x as f64 / 1_000_000.0, a.y as f64 / 1_000_000.0)),
                to_screen((b.x as f64 / 1_000_000.0, b.y as f64 / 1_000_000.0)),
            )),
            _ => None,
        })
        .collect();
    assert!(
        !vector_lines.is_empty(),
        "move tool preview must emit vector Line segments"
    );
    for (va, vb) in vector_lines {
        assert!(
            !segment_intersects_rect(va, vb, label_rect),
            "snap label '{label_text}' rect {label_rect:?} intersects move vector segment ({va:?} -> {vb:?})"
        );
    }
}

#[test]
fn overview_drawn_in_first_screenshot() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts");
    shell.shell.register_default_panels();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "overview-first");
    shell.render_initial();

    // Activate Overview and capture immediately (with harness wait).
    let cat = ScreenCatalogue::stage2a();
    let ov_entry = cat
        .entries()
        .iter()
        .find(|e| e.id == "overview")
        .expect("overview in catalogue");
    (ov_entry.activate)(&mut shell);
    let mut ak = AccessKitSnapshot::default();
    step_and_sync(&mut shell, &mut ak);

    let rev = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .map(|s| s.rev)
        .expect("snapshot open");
    let ready = shell
        .shell
        .workspace
        .panel::<ticad_ui::panels::overview::OverviewPanel>(ticad_ui::panels::overview::PANEL_ID)
        .is_some_and(|ov| ov.is_ready_for_rev(rev));
    assert!(ready, "Overview texture must be ready in the first screenshot");

    let png = capture_entry_png(&shell, ov_entry);
    let shot = ticad_ui::testkit::Screenshot::from_png(&png).expect("decode overview png");
    let panel_rect = shell
        .shell
        .regions
        .panel_rects
        .get(ticad_ui::panels::overview::PANEL_ID)
        .copied()
        .expect("overview panel rect recorded");
    let cropped = shot.crop(panel_rect);
    let mut distinct = HashSet::new();
    for px in cropped.rgba.as_chunks::<4>().0 {
        distinct.insert((px[0], px[1], px[2]));
        if distinct.len() > 8 {
            break;
        }
    }
    assert!(
        distinct.len() > 8,
        "Overview panel must draw the board thumbnail in the first screenshot"
    );
}

fn run_200w_shots(
    catalogue: &ScreenCatalogue,
    shots_dir: &ShotsDir,
    board_tag: &str,
    findings: &mut Vec<String>,
) {
    let mut w200_shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("200% fixed-window headless shell starts");
    w200_shell.shell.register_default_panels();
    w200_shell.egui_ctx().enable_accesskit();
    w200_shell.set_scale_factor(2.0);
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut w200_shell, board_tag);
    w200_shell.render_initial();

    let mut ak = AccessKitSnapshot::default();
    for id in ["main_window", "preferences", "board_setup"] {
        let entry = catalogue
            .entries()
            .iter()
            .find(|e| e.id == id)
            .expect("200w screen in catalogue");
        (entry.activate)(&mut w200_shell);
        step_and_sync(&mut w200_shell, &mut ak);
        check_live_tree(
            id,
            "scale_2.0_fixed_window",
            &ak,
            [640.0, 400.0],
            findings,
        );
        let png = capture_entry_png(&w200_shell, entry);
        screenshot_has_non_uniform_pixels(&png);
        let out_path = shots_dir.path.join(format!("{id}_200w.png"));
        std::fs::write(&out_path, &png).expect("write _200w screenshot");
        assert!(out_path.exists(), "missing {}", out_path.display());
        (entry.deactivate)(&mut w200_shell);
    }
}

#[test]
fn conformance_writes_200w_shots() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let shots_dir = ShotsDir::open();
    let catalogue = ScreenCatalogue::stage2a();
    let mut findings = Vec::new();
    run_200w_shots(&catalogue, &shots_dir, "w200-test", &mut findings);
    assert!(
        findings.is_empty(),
        "200% fixed-window conformance findings ({}):\n{}",
        findings.len(),
        findings.join("\n")
    );
}

#[test]
fn uig_checklist_catalogue_matches_conformance_catalogue() {
    let checklist_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/plan/checklists/stage2a-uig.md");
    let text = std::fs::read_to_string(&checklist_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", checklist_path.display()));

    let mut parsed: Vec<(String, String, String)> = Vec::new();
    let mut in_table = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("| Screen ID |") {
            in_table = true;
            continue;
        }
        if in_table {
            if trimmed.starts_with("|---") {
                continue;
            }
            if !trimmed.starts_with('|') {
                break;
            }
            let cols: Vec<&str> = trimmed
                .split('|')
                .map(|c| c.trim())
                .filter(|c| !c.is_empty())
                .collect();
            assert!(
                cols.len() >= 3,
                "malformed Screen Catalogue row in stage2a-uig.md: {trimmed}"
            );
            let id = cols[0].trim_matches('`').to_owned();
            let kind = cols[1].to_owned();
            let title = cols[2].to_owned();
            parsed.push((id, kind, title));
        }
    }

    let catalogue = ScreenCatalogue::stage2a();
    let expected: Vec<(String, String, String)> = catalogue
        .entries()
        .iter()
        .map(|e| {
            let kind = match e.kind {
                ScreenKind::MainWindow => "MainWindow",
                ScreenKind::Panel => "Panel",
                ScreenKind::Dialog => "Dialog",
                ScreenKind::Toolbar => "Toolbar",
                ScreenKind::Tool => "Tool",
            };
            (e.id.to_owned(), kind.to_owned(), e.title.to_owned())
        })
        .collect();

    let parsed_map: HashMap<String, (String, String)> = parsed
        .iter()
        .map(|(id, k, t)| (id.clone(), (k.clone(), t.clone())))
        .collect();
    assert_eq!(
        parsed.len(),
        parsed_map.len(),
        "duplicate screen IDs in stage2a-uig.md"
    );

    for (id, kind, title) in &expected {
        let got = parsed_map
            .get(id)
            .unwrap_or_else(|| panic!("screen `{id}` missing from stage2a-uig.md catalogue"));
        assert_eq!(
            got,
            &(kind.clone(), title.clone()),
            "screen `{id}` mismatch between stage2a-uig.md and conformance.rs"
        );
    }
    assert_eq!(
        parsed.len(),
        expected.len(),
        "extra screens in stage2a-uig.md not in conformance.rs"
    );
}

// ---------------------------------------------------------------------------
// T2.606 Third-review text and panel polish tests
// ---------------------------------------------------------------------------

#[test]
fn no_banned_glossary_terms_in_en() {
    let en_ftl = include_str!("../locales/en.ftl");
    let banned = [
        "stackup",
        "airwire",
        "airwires",
        "keepout",
        "keep-in",
        "land pattern",
        "decal",
        "package symbol",
        "edge cuts",
        "board shape",
        "pcb document",
        "spacing rule",
        "reuse block",
    ];
    let mut hits = Vec::new();
    for (idx, line) in en_ftl.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let val_lower = val.trim().to_ascii_lowercase();
        let tokens: Vec<String> = val_lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
            .filter(|t| !t.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        for term in banned {
            let matched = if term.contains(' ') {
                val_lower.contains(term)
            } else {
                tokens.iter().any(|t| t == term)
            };
            if matched {
                hits.push(format!("line {}: {} = {} (banned: {term})", idx + 1, key.trim(), val.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "banned glossary terms found in en.ftl:\n{}",
        hits.join("\n")
    );
}

#[test]
fn capitalisation_rules_hold_in_en() {
    let en_ftl = include_str!("../locales/en.ftl");
    let minor_words = ["and", "or", "of", "the", "to", "for", "in", "on", "a", "an"];
    let allowed_caps_in_sentence = ["Console", "DRC", "px", "ID", "KiCad", "USB", "CAD", "URL", "X", "Y", "3D", "IPC", "BOM", "SMD", "THT", "BGA", "MCP", "ODB++"];
    let mut issues = Vec::new();

    for (idx, line) in en_ftl.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if val.is_empty() {
            continue;
        }

        // Combo option values must start with uppercase (or digit) and contain no raw underscores.
        if (key.starts_with("pref-") && key.contains("-opt-")) || key.starts_with("tool-choice-") {
            let first = val.chars().next().unwrap();
            if first.is_ascii_lowercase() || val.contains('_') {
                issues.push(format!("line {}: combo option `{key}` = `{val}` must be title case without underscores", idx + 1));
            }
        }

        // Section headings must be Title Case (UIG-118).
        if key.contains("-sec-") || key.contains("-section-") || key.contains("-heading") || key == "board-setup-stack-preview" {
            for word in val.split_whitespace() {
                if word.starts_with('{') || word.starts_with('$') || word.ends_with('}') {
                    continue;
                }
                let clean = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                if clean.is_empty() {
                    continue;
                }
                if !minor_words.contains(&clean.to_ascii_lowercase().as_str())
                    && clean.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                {
                    issues.push(format!("line {}: heading `{key}` = `{val}` has lowercase word `{clean}`", idx + 1));
                }
            }
        }

        // Preference form labels must be sentence case (UIG-095, UIG-118).
        if key.starts_with("pref-") && key.ends_with("-title") {
            let words: Vec<&str> = val.trim_end_matches(':').split_whitespace().collect();
            for word in words.iter().skip(1) {
                let clean = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                if clean.is_empty() || allowed_caps_in_sentence.contains(&clean) {
                    continue;
                }
                if clean.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                    issues.push(format!("line {}: form label `{key}` = `{val}` should be sentence case (`{clean}`)", idx + 1));
                }
            }
        }

        // Netlist Changes empty message must name the command in Title Case.
        if key == "eco-no-plan" && val.contains("Plan netlist update") {
            issues.push(format!("line {}: `{key}` names command in sentence case: `{val}`", idx + 1));
        }
    }

    assert!(
        issues.is_empty(),
        "capitalisation rule violations in en.ftl:\n{}",
        issues.join("\n")
    );
}

#[test]
fn option_values_translated() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "opt-translated");

    // Check en: route tool options and route settings must not show raw "none" or "rule".
    let catalogue = ScreenCatalogue::stage2a();
    let mut ak = AccessKitSnapshot::default();
    step_and_sync(&mut shell, &mut ak);
    for screen_id in ["route_settings", "tool_options", "preferences", "shortcuts"] {
        if screen_id == "tool_options" {
            assert!(shell.shell.state.activate_interactive_tool("route"));
        } else {
            let entry = catalogue
                .entries()
                .iter()
                .find(|e| e.id == screen_id)
                .unwrap_or_else(|| panic!("missing screen {screen_id}"));
            (entry.activate)(&mut shell);
        }
        step_and_sync(&mut shell, &mut ak);
        let strings = shell.visible_strings();
        for s in strings {
            assert_ne!(s.trim(), "none", "raw 'none' shown on {screen_id} in en");
            assert_ne!(s.trim(), "rule", "raw 'rule' shown on {screen_id} in en");
            assert_ne!(s.trim(), "high", "raw 'high' shown on {screen_id} in en");
            assert!(
                !s.contains("Preset: custom"),
                "raw 'Preset: custom' shown on {screen_id} in en: {s}"
            );
        }
    }
}

#[test]
fn dialog_buttons_right_aligned() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    // DRC prefill dialog
    kit.shell_mut()
        .state
        .drc_prefill
        .open(2, ticad_engine::command::Params::new(), false);
    kit.render_initial();
    kit.settle();

    let drc_title = ticad_ui::tr!("drc-prefill-title");
    let tree = kit.widget_tree();
    let win_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Window && n.name.as_deref() == Some(&drc_title))
        .and_then(|n| n.bounds)
        .expect("DRC prefill window bounds");
    let refill_lbl = ticad_ui::tr!("drc-prefill-refill-and-run");
    let refill_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name.as_deref() == Some(&refill_lbl))
        .and_then(|n| n.bounds)
        .expect("DRC prefill refill button");
    let right_gap = (win_rect.max.x - refill_rect.max.x).abs();
    assert!(
        right_gap <= 24.0,
        "DRC prefill buttons should be right-aligned: win={win_rect:?} refill={refill_rect:?} gap={right_gap}"
    );
    kit.shell_mut().state.drc_prefill.close();
    kit.render_initial();
    kit.settle();

    // Close confirmation dialog
    if let Some(idx) = kit.shell().documents.active_index() {
        kit.shell_mut().documents.set_unsaved(idx, true);
        let _ = kit.shell_mut().documents.request_close(idx);
    }
    kit.render_initial();
    kit.settle();

    let close_title = ticad_ui::tr!("doc-close-confirm-title");
    let tree = kit.widget_tree();
    let win_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Window && n.name.as_deref() == Some(&close_title))
        .and_then(|n| n.bounds)
        .expect("Close confirm window bounds");
    let save_lbl = ticad_ui::tr!("doc-close-save");
    let save_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name.as_deref() == Some(&save_lbl))
        .and_then(|n| n.bounds)
        .expect("Close confirm save button");
    let right_gap = (win_rect.max.x - save_rect.max.x).abs();
    assert!(
        right_gap <= 24.0,
        "Close confirmation buttons should be right-aligned: win={win_rect:?} save={save_rect:?} gap={right_gap}"
    );
    kit.shell_mut().documents.cancel_close();
}

#[test]
fn empty_window_placeholder_centred() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut kit = common::start_shell([1280, 800]);
    kit.render_initial();
    kit.settle();

    let canvas_rect = kit
        .regions()
        .dock_area
        .expect("dock_area rect recorded on empty shell");
    let open_lbl = ticad_ui::tr!("placeholder-open-board");
    let new_lbl = ticad_ui::tr!("placeholder-new-board");
    let tree = kit.widget_tree();
    let open_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name.as_deref() == Some(&open_lbl))
        .and_then(|n| n.bounds)
        .expect("placeholder open button bounds");
    let new_rect = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Button && n.name.as_deref() == Some(&new_lbl))
        .and_then(|n| n.bounds)
        .expect("placeholder new button bounds");

    let top_margin = open_rect.min.y - canvas_rect.min.y;
    assert!(
        top_margin > 120.0,
        "placeholder card should be centred in canvas, not against tool options bar: top_margin={top_margin}, canvas={canvas_rect:?}, open={open_rect:?}"
    );
    let card_center_x = open_rect.union(new_rect).center().x;
    assert!(
        (card_center_x - canvas_rect.center().x).abs() <= 120.0,
        "placeholder card should be horizontally centred: card_center_x={card_center_x}, canvas_center_x={}",
        canvas_rect.center().x
    );
}

#[test]
fn filter_fields_full_width() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    // Shortcuts dialog filter field
    kit.shell_mut().shortcuts.open();
    kit.render_initial();
    kit.settle();
    let sc_title = ticad_ui::tr!("dialog-shortcuts-title");
    let filter_hint = ticad_ui::tr!("table-filter-hint");
    let tree = kit.widget_tree();
    let sc_win = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Window && n.name.as_deref() == Some(&sc_title))
        .and_then(|n| n.bounds)
        .expect("Shortcuts window bounds");
    let sc_filter = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.name.as_deref() == Some(&filter_hint))
        .and_then(|n| n.bounds)
        .expect("Shortcuts filter input bounds");
    assert!(
        sc_filter.width() >= sc_win.width() - 48.0,
        "Shortcuts filter field should span dialog width: filter={}, win={}",
        sc_filter.width(),
        sc_win.width()
    );
    kit.shell_mut().shortcuts.close();
    kit.render_initial();
    kit.settle();

    // Nets panel filter field
    let mut p = ticad_engine::command::Params::new();
    p.0.insert(
        "id".into(),
        ticad_engine::command::Value::Text(ticad_ui::panels::nets::PANEL_ID.into()),
    );
    kit.shell_mut().state.send_command("panel.show", p);
    kit.render_initial();
    kit.settle();
    let nets_title = ticad_ui::tr!("panel-nets-title");
    let tree = kit.widget_tree();
    let nets_panel = tree
        .iter()
        .find(|n| n.name.as_deref() == Some(&nets_title) && n.bounds.is_some_and(|b| b.height() > 100.0))
        .and_then(|n| n.bounds);
    let nets_filter = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.name.as_deref() == Some(&filter_hint))
        .and_then(|n| n.bounds)
        .expect("Nets filter input bounds");
    if let Some(panel_rect) = nets_panel {
        assert!(
            nets_filter.width() >= panel_rect.width() - 40.0,
            "Nets filter field should span panel width: filter={}, panel={}",
            nets_filter.width(),
            panel_rect.width()
        );
    } else {
        assert!(
            nets_filter.width() >= 220.0,
            "Nets filter field too narrow: {}",
            nets_filter.width()
        );
    }
}

#[test]
fn draw_options_hide_net_for_graphic_target() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "draw-opts");

    assert!(
        shell.shell.state.activate_interactive_tool("draw"),
        "activate draw tool"
    );
    let mut ak = AccessKitSnapshot::default();
    step_and_sync(&mut shell, &mut ak);

    let opt_names: Vec<String> = shell
        .shell
        .state
        .editor
        .active_tool()
        .expect("draw tool active")
        .options()
        .options
        .iter()
        .map(|o| o.name.clone())
        .collect();
    assert!(opt_names.iter().any(|n| n == "layer"));
    assert!(!opt_names.iter().any(|n| n == "layers"));
    assert!(!opt_names.iter().any(|n| n == "net"));
    assert!(!opt_names.iter().any(|n| n == "settings"));

    let strings = shell.visible_strings();
    let layer_lbl = ticad_ui::tr!("tool-opt-layer");
    let layers_lbl = ticad_ui::tr!("tool-opt-layers");
    let net_lbl = ticad_ui::tr!("tool-opt-net");
    let settings_lbl = ticad_ui::tr!("tool-opt-settings");
    assert!(strings.iter().any(|s| s == &layer_lbl), "graphic target should show Layer");
    assert!(!strings.iter().any(|s| s == &layers_lbl), "graphic target should hide Layers");
    assert!(!strings.iter().any(|s| s == &net_lbl), "graphic target should hide Net");
    assert!(
        strings.iter().filter(|s| *s == &settings_lbl).count() <= 1,
        "graphic target should hide Settings in tool options bar (only menubar item allowed)"
    );
}

#[test]
fn versions_dates_iso() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.shell.state.messages.dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();
    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "versions-iso");

    shell.shell.state.send_command("history.save_version", ticad_engine::command::Params::new());
    let mut ak = AccessKitSnapshot::default();
    for _ in 0..4 {
        step_and_sync(&mut shell, &mut ak);
    }
    let mut p = ticad_engine::command::Params::new();
    p.0.insert(
        "id".into(),
        ticad_engine::command::Value::Text(ticad_ui::panels::history_versions::PANEL_ID.into()),
    );
    shell.shell.state.send_command("panel.show", p);
    step_and_sync(&mut shell, &mut ak);

    let strings = shell.visible_strings();
    let has_iso = strings.iter().any(|s| {
        let b = s.as_bytes();
        b.len() >= 10
            && b[0..4].iter().all(|c| c.is_ascii_digit())
            && b[4] == b'-'
            && b[5..7].iter().all(|c| c.is_ascii_digit())
            && b[7] == b'-'
            && b[8..10].iter().all(|c| c.is_ascii_digit())
    });
    assert!(
        has_iso,
        "Versions panel should format dates in ISO YYYY-MM-DD form; visible={strings:?}"
    );
}

#[test]
fn nets_group_label_beside_combo() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");

    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    let mut p = ticad_engine::command::Params::new();
    p.0.insert(
        "id".into(),
        ticad_engine::command::Value::Text(ticad_ui::panels::nets::PANEL_ID.into()),
    );
    kit.shell_mut().state.send_command("panel.show", p);
    kit.render_initial();
    kit.settle();

    let group_lbl = ticad_ui::tr!("nets-panel-group-label");
    let tree = kit.widget_tree();
    let lbl_node = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::Label && n.name.as_deref() == Some(&group_lbl))
        .and_then(|n| n.bounds)
        .expect("Group: label bounds in Nets panel");
    let combo_node = tree
        .iter()
        .find(|n| n.role == egui::accesskit::Role::ComboBox && n.name.as_deref() == Some(&group_lbl))
        .and_then(|n| n.bounds)
        .expect("Group combo bounds in Nets panel");

    assert!(
        (lbl_node.center().y - combo_node.center().y).abs() <= 8.0,
        "Group: label and combo must be on the same row: lbl={lbl_node:?}, combo={combo_node:?}"
    );
    let gap = combo_node.min.x - lbl_node.max.x;
    assert!(
        (0.0..=24.0).contains(&gap),
        "Group: label must sit right beside its combo: gap={gap}, lbl={lbl_node:?}, combo={combo_node:?}"
    );
}

// Infrastructure test, no requirement (T2.609: no ItemTable column header is elided in en or qps).
#[test]
fn no_item_table_header_elided() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t2609_headers");
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);

    let tokens = Tokens::for_theme(ThemeMode::Dark);
    let mut violations = Vec::new();

    let check_headers = |ctx_name: &str,
                         ak: &AccessKitSnapshot,
                         expected: &[String],
                         shell: &mut HeadlessShell,
                         violations: &mut Vec<String>| {
        let nodes = ak.live_nodes();
        for title in expected {
            let text_w = shell.egui_ctx().fonts_mut(|f| {
                f.layout_no_wrap(title.clone(), tokens.text_heading.clone(), tokens.fg_text)
                    .size()
                    .x
            });
            if let Some((_, node, _)) = nodes.iter().find(|(_, n, _)| {
                n.role() == Role::Button
                    && n.label().is_some_and(|l| {
                        let base = l
                            .strip_suffix(" (ascending)")
                            .or_else(|| l.strip_suffix(" (descending)"))
                            .unwrap_or(l);
                        base == title.as_str()
                    })
            }) {
                let b = node.bounds().expect("header bounds");
                // ItemTable click_rect is (col_w - 6.0); text_rect is col_w - 2 * space_m.
                let col_w = (b.x1 - b.x0) as f32 + 6.0;
                let avail_w = col_w - tokens.space_m * 2.0;
                if text_w > avail_w + 0.5 {
                    violations.push(format!(
                        "[{ctx_name}] header {title:?} text_w={text_w:.1} > avail_w={avail_w:.1} (col_w={col_w:.1})"
                    ));
                }
            } else {
                violations.push(format!("[{ctx_name}] missing header button for {title:?}"));
            }
        }
    };

    for loc in ["en", "qps"] {
        set_language(&mut shell, loc);

        let panel_cases: Vec<(&str, Vec<String>)> = vec![
            (
                "object_list",
                vec![
                    ticad_ui::tr!("object-list-col-kind"),
                    ticad_ui::tr!("object-list-col-summary"),
                    ticad_ui::tr!("object-list-col-layer"),
                    ticad_ui::tr!("object-list-col-net"),
                    ticad_ui::tr!("object-list-col-locked"),
                    ticad_ui::tr!("object-list-col-uuid"),
                ],
            ),
            (
                "search",
                vec![
                    ticad_ui::tr!("search-col-reference"),
                    ticad_ui::tr!("search-col-value"),
                    ticad_ui::tr!("search-col-footprint"),
                    ticad_ui::tr!("search-col-layer"),
                    format!("{} (mm)", ticad_ui::tr!("search-col-x")),
                    format!("{} (mm)", ticad_ui::tr!("search-col-y")),
                    format!("{} (°)", ticad_ui::tr!("search-col-rotation")),
                    ticad_ui::tr!("search-col-pads"),
                ],
            ),
            (
                "nets",
                vec![
                    ticad_ui::tr!("nets-col-name"),
                    ticad_ui::tr!("nets-col-class"),
                    ticad_ui::tr!("nets-col-pads"),
                    ticad_ui::tr!("nets-col-vias"),
                    format!("{} (mm)", ticad_ui::tr!("nets-col-routed-length")),
                    ticad_ui::tr!("nets-col-unrouted"),
                ],
            ),
            (
                "violations",
                vec![
                    ticad_ui::tr!("violations-col-type"),
                    ticad_ui::tr!("violations-col-rule"),
                    ticad_ui::tr!("violations-col-severity"),
                    ticad_ui::tr!("violations-col-objects"),
                    format!("{} (mm)", ticad_ui::tr!("violations-col-location")),
                    ticad_ui::tr!("violations-col-waived"),
                ],
            ),
            (
                "netlist_changes",
                vec![
                    ticad_ui::tr!("eco-col-include"),
                    ticad_ui::tr!("eco-col-kind"),
                    ticad_ui::tr!("eco-col-reference"),
                    ticad_ui::tr!("eco-col-what"),
                    ticad_ui::tr!("eco-col-from"),
                    ticad_ui::tr!("eco-col-to"),
                ],
            ),
            (
                "versions",
                vec![
                    ticad_ui::tr!("versions-col-time"),
                    ticad_ui::tr!("versions-col-kind"),
                    format!("{} (B)", ticad_ui::tr!("versions-col-size")),
                    ticad_ui::tr!("versions-col-summary"),
                ],
            ),
        ];

        for (panel_id, expected) in &panel_cases {
            let mut ak = AccessKitSnapshot::default();
            shell.shell.workspace.show_panel(panel_id);
            step_and_sync(&mut shell, &mut ak);
            check_headers(&format!("{panel_id}_{loc}"), &ak, expected, &mut shell, &mut violations);
            shell.shell.workspace.reset();
        }

        // Shortcuts dialog.
        {
            let mut ak = AccessKitSnapshot::default();
            shell.shell.shortcuts.open();
            step_and_sync(&mut shell, &mut ak);
            let expected = vec![
                ticad_ui::tr!("shortcuts-col-command"),
                ticad_ui::tr!("shortcuts-col-id"),
                ticad_ui::tr!("shortcuts-col-shortcut"),
                ticad_ui::tr!("shortcuts-col-notes"),
            ];
            check_headers(&format!("shortcuts_{loc}"), &ak, &expected, &mut shell, &mut violations);
            shell.shell.shortcuts.close();
        }

        // Board Setup dialog pages with ItemTable.
        let board_setup_cases: Vec<(&str, Vec<String>)> = vec![
            (
                "layer_stack",
                vec![
                    ticad_ui::tr!("board-setup-col-layer"),
                    ticad_ui::tr!("board-setup-col-type"),
                    ticad_ui::tr!("board-setup-col-material"),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-col-thickness")),
                    ticad_ui::tr!("board-setup-col-epsilon-r"),
                    ticad_ui::tr!("board-setup-col-loss-tangent"),
                ],
            ),
            (
                "layers",
                vec![
                    ticad_ui::tr!("board-setup-col-layer"),
                    ticad_ui::tr!("board-setup-col-user-name"),
                    ticad_ui::tr!("board-setup-col-type"),
                    ticad_ui::tr!("board-setup-col-function"),
                ],
            ),
            (
                "design_rules",
                vec![
                    ticad_ui::tr!("board-setup-col-enabled"),
                    ticad_ui::tr!("board-setup-col-rule"),
                    ticad_ui::tr!("board-setup-col-kind"),
                    ticad_ui::tr!("board-setup-col-scope"),
                    ticad_ui::tr!("board-setup-col-values"),
                ],
            ),
            (
                "net_classes",
                vec![
                    ticad_ui::tr!("board-setup-col-netclass"),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-clearance")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-track-width")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-via-size")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-via-drill")),
                    ticad_ui::tr!("board-setup-col-patterns"),
                ],
            ),
            (
                "predefined_sizes",
                vec![
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-track-width")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-via-size")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-via-drill")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-dp-width")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-dp-gap")),
                    format!("{} (mm)", ticad_ui::tr!("board-setup-field-dp-via-gap")),
                ],
            ),
        ];

        for (page_id, expected) in &board_setup_cases {
            let mut ak = AccessKitSnapshot::default();
            shell.shell.board_setup.open_page(page_id);
            step_and_sync(&mut shell, &mut ak);
            check_headers(
                &format!("board_setup_{page_id}_{loc}"),
                &ak,
                expected,
                &mut shell,
                &mut violations,
            );
        }
        shell.shell.board_setup.close();
    }

    set_language(&mut shell, "en");
    assert!(
        violations.is_empty(),
        "ItemTable column headers elided:\n{}",
        violations.join("\n")
    );
}

// Infrastructure test, no requirement (T2.609: Netlist Changes empty-state text is not cut by buttons in qps).
#[test]
fn netlist_changes_empty_state_whole_in_qps() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t2609_eco_empty");
    set_theme(&mut shell, ThemeMode::Dark);
    set_language(&mut shell, "qps");
    shell.set_scale_factor(1.0);

    let mut ak = AccessKitSnapshot::default();
    shell
        .shell
        .workspace
        .dock_panel("netlist_changes", ticad_ui::panels::DockEdge::Bottom);
    shell.shell.workspace.show_panel("netlist_changes");
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = shell
        .regions()
        .panel_rects
        .get("netlist_changes")
        .copied()
        .expect("netlist_changes panel rect");
    let empty_msg = ticad_ui::tr!("eco-no-plan");
    let (_, empty_node, _) = ak
        .live_nodes()
        .into_iter()
        .find(|(_, n, _)| n.role() == Role::Label && n.label() == Some(empty_msg.as_str()))
        .unwrap_or_else(|| panic!("missing empty-state label {empty_msg:?} in netlist_changes_qps"));
    let eb = empty_node.bounds().expect("empty-state bounds");
    let empty_rect = egui::Rect::from_min_max(
        egui::pos2(eb.x0 as f32, eb.y0 as f32),
        egui::pos2(eb.x1 as f32, eb.y1 as f32),
    );

    // Check that the rendered empty-state text is not clipped by any scroll/clip rect.
    let eps = 1.5;
    let clipped: Vec<_> = shell
        .last_frame_clipped_texts()
        .iter()
        .filter(|(txt, text_rect, clip_rect)| {
            txt == &empty_msg
                && (text_rect.min.x < clip_rect.min.x - eps
                    || text_rect.max.x > clip_rect.max.x + eps
                    || text_rect.min.y < clip_rect.min.y - eps
                    || text_rect.max.y > clip_rect.max.y + eps)
        })
        .collect();
    assert!(
        clipped.is_empty(),
        "empty-state text in netlist_changes_qps was clipped: {clipped:?}"
    );

    // Also verify it does not overlap the Apply / Discard buttons.
    for btn_key in ["eco-btn-apply", "eco-btn-discard"] {
        let label = ticad_ui::tr!(btn_key);
        let (_, btn_node, _) = ak
            .live_nodes()
            .into_iter()
            .find(|(_, n, _)| n.role() == Role::Button && n.label() == Some(label.as_str()))
            .unwrap_or_else(|| panic!("missing button {label:?} in netlist_changes_qps"));
        let bb = btn_node.bounds().expect("button bounds");
        let btn_rect = egui::Rect::from_min_max(
            egui::pos2(bb.x0 as f32, bb.y0 as f32),
            egui::pos2(bb.x1 as f32, bb.y1 as f32),
        );
        assert!(
            !empty_rect.intersects(btn_rect),
            "empty-state text {empty_rect:?} overlaps button {label:?} {btn_rect:?}"
        );
        assert!(
            empty_rect.max.y <= btn_rect.min.y + 0.5,
            "empty-state text {empty_rect:?} extends below button {label:?} top {btn_rect:?} (panel_rect={panel_rect:?})"
        );
    }

    set_language(&mut shell, "en");
}

// Infrastructure test, no requirement (T3.198: indicators give way so transient/hover messages show their first part whole).
#[test]
fn transient_message_first_part_whole() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let catalogue = ScreenCatalogue::stage2a();
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t3198_transient");
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);
    {
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
    }

    for screen_id in ["select", "violation_marker"] {
        let entry = catalogue
            .entries()
            .iter()
            .find(|e| e.id == screen_id)
            .unwrap_or_else(|| panic!("missing catalogue entry {screen_id}"));
        for lang in ["en", "qps"] {
            set_language(&mut shell, lang);
            let mut ak = AccessKitSnapshot::default();
            (entry.activate)(&mut shell);
            step_and_sync(&mut shell, &mut ak);

            let status_bar = shell
                .regions()
                .status_bar
                .expect("status bar region present");
            let msg = match screen_id {
                "select" => shell
                    .shell
                    .state
                    .status
                    .hover_info
                    .clone()
                    .expect("select screen sets hover_info"),
                "violation_marker" => shell
                    .shell
                    .state
                    .status
                    .transient
                    .as_ref()
                    .map(|m| m.text.clone())
                    .expect("violation_marker screen sets transient message"),
                _ => unreachable!(),
            };
            let first_part = ticad_ui::status_fields::split_hint_parts(&msg)[0];
            let cells: Vec<&(String, egui::Rect, egui::Rect, bool)> = shell
                .last_frame_rendered_texts()
                .iter()
                .filter(|(text, rect, _, _)| !text.is_empty() && status_bar.intersects(*rect))
                .collect();
            let shown_whole = cells.iter().any(|(text, rect, clip, elided)| {
                !*elided
                    && rect.right() <= clip.right() + 0.5
                    && (text == first_part || text.starts_with(&format!("{first_part} · ")))
            });
            assert!(
                shown_whole,
                "first part '{first_part}' of {screen_id} ({lang}) was elided or missing; cells={:?}",
                cells
                    .iter()
                    .map(|(t, _, _, elided)| (t.as_str(), *elided))
                    .collect::<Vec<_>>()
            );
            (entry.deactivate)(&mut shell);
        }
    }

    set_language(&mut shell, "en");
}

// Infrastructure test, no requirement (T3.198: Measure hint puts translated next input first in ·-separated parts).
#[test]
fn measure_hint_next_input_shown() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let catalogue = ScreenCatalogue::stage2a();
    let entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "measure")
        .expect("missing measure entry");

    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t3198_measure");
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);
    {
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
    }

    for lang in ["en", "qps"] {
        set_language(&mut shell, lang);
        let mut ak = AccessKitSnapshot::default();
        (entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        let hint = shell
            .shell
            .state
            .status
            .tool_hint
            .as_deref()
            .expect("measure tool sets tool_hint");
        let parts = ticad_ui::status_fields::split_hint_parts(hint);
        assert!(
            parts.len() >= 2,
            "measure hint ({lang}) must be split into · parts, got: {hint:?}"
        );
        let expected_next = ticad_ui::i18n::tool_hint("Click second point");
        assert_eq!(
            parts[0], expected_next,
            "measure hint ({lang}) must put next expected input first, got: {hint:?}"
        );
        if lang == "qps" {
            assert_ne!(
                expected_next, "Click second point",
                "measure next-input hint must be translated in qps"
            );
        }

        let status_bar = shell
            .regions()
            .status_bar
            .expect("status bar region present");
        let cells: Vec<&(String, egui::Rect, egui::Rect, bool)> = shell
            .last_frame_rendered_texts()
            .iter()
            .filter(|(text, rect, _, _)| !text.is_empty() && status_bar.intersects(*rect))
            .collect();
        let shown_whole = cells.iter().any(|(text, rect, clip, elided)| {
            !*elided
                && rect.right() <= clip.right() + 0.5
                && (text == parts[0] || text.starts_with(&format!("{} · ", parts[0])))
        });
        assert!(
            shown_whole,
            "measure next input '{}' not shown whole in {lang}; cells={:?}",
            parts[0],
            cells
                .iter()
                .map(|(t, _, _, elided)| (t.as_str(), *elided))
                .collect::<Vec<_>>()
        );

        (entry.deactivate)(&mut shell);
    }

    set_language(&mut shell, "en");
}

// ---------------------------------------------------------------------------
// T3.199 Stage 2 UI polish: remaining review findings
// ---------------------------------------------------------------------------

#[test]
fn canvas_labels_clear_at_every_scale() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let catalogue = ScreenCatalogue::stage2a();
    let vm_entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "violation_marker")
        .expect("violation_marker in catalogue");
    let move_entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "move")
        .expect("move in catalogue");

    for (scale, phys) in [
        (1.0_f32, [1280_u32, 800]),
        (1.5_f32, [1920_u32, 1200]),
        (2.0_f32, [2560_u32, 1600]),
    ] {
        let mut shell = HeadlessShell::new_with_adapter(None, phys, Some("software"))
            .expect("headless shell starts on lavapipe");
        shell.shell.register_default_panels();
        shell.egui_ctx().enable_accesskit();
        set_theme(&mut shell, ThemeMode::Dark);
        set_language(&mut shell, "en");
        shell.set_scale_factor(scale);

        let _board = common::TempBoard::open_with_tracks_and_violation(
            &mut shell,
            &format!("t3199_canvas_{scale}"),
        );
        shell.render_initial();

        // 1. violation_marker: net labels and marker label must not overlap, and marker label
        //    must stay clear of the marker glyph.
        let mut ak = AccessKitSnapshot::default();
        (vm_entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        let canvas = shell.regions().canvas.expect("canvas region present");
        let labels: Vec<&(String, egui::Rect, egui::Rect, bool)> = shell
            .last_frame_rendered_texts()
            .iter()
            .filter(|(text, rect, _, _)| !text.is_empty() && canvas.intersects(*rect))
            .collect();

        assert!(
            labels.iter().any(|(t, _, _, _)| t == "SIG_A"),
            "SIG_A net label missing at scale {scale}"
        );
        assert!(
            labels.iter().any(|(t, _, _, _)| t == "SIG_B"),
            "SIG_B net label missing at scale {scale}"
        );
        assert!(
            labels.iter().any(|(t, _, _, _)| t.contains("mm")),
            "marker measured value label missing at scale {scale}; labels={:?}",
            labels.iter().map(|(t, r, _, _)| (t.as_str(), *r)).collect::<Vec<_>>()
        );

        for i in 0..labels.len() {
            for j in (i + 1)..labels.len() {
                assert!(
                    !labels[i].1.intersects(labels[j].1),
                    "canvas labels overlap at scale {scale}: {:?} ({:?}) vs {:?} ({:?})",
                    labels[i].0,
                    labels[i].1,
                    labels[j].0,
                    labels[j].1
                );
            }
        }

        let snapshot = shell.shell.state.snapshot.as_ref().expect("snapshot");
        let markers = ticad_edit::overlays::markers::collect_markers(snapshot);
        assert!(!markers.is_empty(), "expected at least one marker");
        let m = &markers[0];
        let glyph_pt = board_to_egui_pos(
            &shell,
            ticad_model::to_mm(m.pos.x),
            ticad_model::to_mm(m.pos.y),
        );
        let glyph_half = 14.0_f32 * 0.5;
        let glyph_rect = egui::Rect::from_center_size(
            glyph_pt,
            egui::vec2(glyph_half * 2.0, glyph_half * 2.0),
        );
        let value_label = labels
            .iter()
            .find(|(t, _, _, _)| t.contains("mm"))
            .expect("marker value label");
        assert!(
            !value_label.1.intersects(glyph_rect),
            "marker label {:?} ({:?}) touches glyph {:?} at scale {scale}",
            value_label.0,
            value_label.1,
            glyph_rect
        );

        (vm_entry.deactivate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        // 2. move: Grid snap label must not overlap offset readout or other canvas labels.
        (move_entry.activate)(&mut shell);
        step_and_sync(&mut shell, &mut ak);

        let canvas = shell.regions().canvas.expect("canvas region present");
        let labels: Vec<&(String, egui::Rect, egui::Rect, bool)> = shell
            .last_frame_rendered_texts()
            .iter()
            .filter(|(text, rect, _, _)| !text.is_empty() && canvas.intersects(*rect))
            .collect();

        let grid_lbl = labels
            .iter()
            .find(|(t, _, _, _)| t == "Grid")
            .unwrap_or_else(|| {
                panic!(
                    "move Grid snap label missing at scale {scale}; labels={:?}",
                    labels
                        .iter()
                        .map(|(t, r, _, _)| (t.as_str(), *r))
                        .collect::<Vec<_>>()
                )
            });
        for other in &labels {
            if std::ptr::eq(*other, *grid_lbl) {
                continue;
            }
            assert!(
                !grid_lbl.1.intersects(other.1),
                "move Grid label {:?} overlaps {:?} ({:?}) at scale {scale}",
                grid_lbl.1,
                other.0,
                other.1
            );
        }
        let tool = shell
            .shell
            .state
            .editor
            .active_tool()
            .expect("move tool active");
        let outline_rects: Vec<egui::Rect> = tool
            .preview()
            .primitives
            .iter()
            .filter_map(|p| match p {
                ticad_edit::tool::OverlayPrimitive::Rect {
                    a, b, filled: false, ..
                } => {
                    let p0 = board_to_egui_pos(
                        &shell,
                        ticad_model::to_mm(a.x),
                        ticad_model::to_mm(a.y),
                    );
                    let p1 = board_to_egui_pos(
                        &shell,
                        ticad_model::to_mm(b.x),
                        ticad_model::to_mm(b.y),
                    );
                    Some(egui::Rect::from_two_pos(p0, p1))
                }
                _ => None,
            })
            .collect();
        assert!(
            !outline_rects.is_empty(),
            "move tool preview must include footprint outline rect at scale {scale}"
        );
        for outline_rect in &outline_rects {
            assert!(
                !grid_lbl.1.intersects(*outline_rect),
                "move Grid label {:?} overlaps footprint outline {:?} at scale {scale}",
                grid_lbl.1,
                outline_rect
            );
        }

        (move_entry.deactivate)(&mut shell);
    }
}

#[test]
fn status_cells_stable_without_board() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();
    set_theme(&mut shell, ThemeMode::Dark);
    shell.set_scale_factor(1.0);

    let mut empty_positions = Vec::new();
    for lang in ["en", "qps"] {
        set_language(&mut shell, lang);
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
        let sb_empty = shell.regions().status_bar.expect("status bar");
        let empty_cells: Vec<(String, egui::Rect)> = shell
            .last_frame_rendered_texts()
            .iter()
            .filter(|(t, r, _, _)| !t.is_empty() && sb_empty.intersects(*r))
            .map(|(t, r, _, _)| (t.clone(), *r))
            .collect();

        assert!(
            empty_cells.iter().any(|(t, _)| t == "--"),
            "zoom/layer placeholder '--' missing in empty_window ({lang}): {empty_cells:?}"
        );

        let unit_label = "mm";
        let mode_select = ticad_ui::tr!(
            "status-mode-select",
            context: "Default active tool or mode label in the status bar when no tool is active"
        );
        let empty_units_x = empty_cells
            .iter()
            .find(|(t, _)| t == unit_label)
            .map(|(_, r)| r.min.x)
            .expect("units cell in empty_window");
        let mode_prefix = mode_select.trim_end_matches(['·', ']', ' ']);
        let empty_mode_x = empty_cells
            .iter()
            .find(|(t, _)| t == &mode_select || t.starts_with(mode_prefix))
            .map(|(_, r)| r.min.x)
            .unwrap_or_else(|| {
                panic!("mode cell {mode_select:?} missing in empty_window ({lang}): {empty_cells:?}")
            });
        empty_positions.push((lang, empty_units_x, empty_mode_x));
    }

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t3199_status");
    for (lang, empty_units_x, empty_mode_x) in empty_positions {
        set_language(&mut shell, lang);
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
        let sb_board = shell.regions().status_bar.expect("status bar");
        let board_cells: Vec<(String, egui::Rect)> = shell
            .last_frame_rendered_texts()
            .iter()
            .filter(|(t, r, _, _)| !t.is_empty() && sb_board.intersects(*r))
            .map(|(t, r, _, _)| (t.clone(), *r))
            .collect();

        let unit_label = "mm";
        let mode_select = ticad_ui::tr!(
            "status-mode-select",
            context: "Default active tool or mode label in the status bar when no tool is active"
        );
        let board_units_x = board_cells
            .iter()
            .find(|(t, _)| t == unit_label)
            .map(|(_, r)| r.min.x)
            .expect("units cell with board");
        let mode_prefix = mode_select.trim_end_matches(['·', ']', ' ']);
        let board_mode_x = board_cells
            .iter()
            .find(|(t, _)| t == &mode_select || t.starts_with(mode_prefix))
            .map(|(_, r)| r.min.x)
            .expect("mode cell with board");

        assert!(
            (empty_units_x - board_units_x).abs() <= 0.5,
            "units cell shifted without board ({lang}): empty={empty_units_x} board={board_units_x}"
        );
        assert!(
            (empty_mode_x - board_mode_x).abs() <= 0.5,
            "mode cell shifted without board ({lang}): empty={empty_mode_x} board={board_mode_x}"
        );
    }

    set_language(&mut shell, "en");
}

#[test]
fn layer_swatch_matches_canvas_colour() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();
    set_language(&mut shell, "en");
    shell.set_scale_factor(1.0);

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t3199_swatch");
    shell.shell.workspace.show_panel("layers");

    let fmask_a11y = ticad_ui::tr!(
        "layers-a11y-color",
        context: "Accessible label for layer colour swatch",
        layer = "F.Mask"
    );

    let mut sample_rgb = |theme: ThemeMode| -> [u8; 3] {
        set_theme(&mut shell, theme);
        let mut ak = AccessKitSnapshot::default();
        step_and_sync(&mut shell, &mut ak);
        let (_, node, _) = ak
            .live_nodes()
            .into_iter()
            .find(|(_, n, _)| n.label() == Some(fmask_a11y.as_str()))
            .expect("F.Mask swatch a11y node");
        let bounds = node.bounds().expect("F.Mask swatch bounds");
        let cx = ((bounds.x0 + bounds.x1) * 0.5).round() as u32;
        let cy = ((bounds.y0 + bounds.y1) * 0.5).round() as u32;
        let png = shell.screenshot_png();
        let shot = ticad_ui::testkit::Screenshot::from_png(&png).expect("decode PNG");
        let px = shot.pixel(cx, cy);
        [px[0], px[1], px[2]]
    };

    let dark_rgb = sample_rgb(ThemeMode::Dark);
    let light_rgb = sample_rgb(ThemeMode::Light);
    assert_eq!(
        dark_rgb, light_rgb,
        "F.Mask swatch differs between dark ({dark_rgb:?}) and light ({light_rgb:?}) themes"
    );

    let (appearance, theme) = shell.shell.state.appearance_and_theme();
    let snap = shell.shell.state.snapshot.as_ref().expect("snapshot");
    let rows = ticad_ui::panels::layers::layer_rows_from_board(&snap.board, &appearance, &theme);
    let fmask_row = rows
        .iter()
        .find(|r| r.canonical_name == "F.Mask")
        .expect("F.Mask row in layers");
    let bg = theme.background;
    let fg = fmask_row.color;
    let a = fg.a as f32 / 255.0;
    let expected = [
        (fg.r as f32 * a + bg.r as f32 * (1.0 - a)).round() as u8,
        (fg.g as f32 * a + bg.g as f32 * (1.0 - a)).round() as u8,
        (fg.b as f32 * a + bg.b as f32 * (1.0 - a)).round() as u8,
    ];
    for c in 0..3 {
        assert!(
            dark_rgb[c].abs_diff(expected[c]) <= 6,
            "F.Mask swatch {dark_rgb:?} differs from blended canvas colour {expected:?} (fg={fg:?}, bg={bg:?})"
        );
    }
}

#[test]
fn history_rows_screen_in_catalogue() {
    let _guard = CONFORMANCE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new_with_adapter(None, [1280, 800], Some("software"))
        .expect("headless shell starts on lavapipe");
    shell.shell.register_default_panels();
    shell.egui_ctx().enable_accesskit();
    set_theme(&mut shell, ThemeMode::Dark);
    set_language(&mut shell, "en");
    shell.set_scale_factor(1.0);

    let _board = common::TempBoard::open_with_tracks_and_violation(&mut shell, "t3199_history_rows");
    shell.render_initial();

    let orig_u1_pos = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|sn| sn.board.footprints.iter().find(|fp| fp.reference == "U1"))
        .map(|fp| fp.pos)
        .expect("U1 footprint");

    let catalogue = ScreenCatalogue::stage2a();
    let entry = catalogue
        .entries()
        .iter()
        .find(|e| e.id == "history.rows")
        .expect("history.rows screen in ScreenCatalogue::stage2a");

    let mut ak = AccessKitSnapshot::default();
    (entry.activate)(&mut shell);
    step_and_sync(&mut shell, &mut ak);

    let panel_rect = *shell
        .regions()
        .panel_rects
        .get("history")
        .expect("history panel rect");
    let texts: Vec<&str> = shell
        .last_frame_rendered_texts()
        .iter()
        .filter(|(t, r, _, _)| !t.is_empty() && panel_rect.intersects(*r))
        .map(|(t, _, _, _)| t.as_str())
        .collect();

    let has_entries = shell
        .shell
        .workspace
        .panel::<ticad_ui::panels::history::HistoryPanel>(
            ticad_ui::panels::history::PANEL_ID,
        )
        .is_some_and(|hp| hp.has_entries());
    assert!(
        has_entries,
        "HistoryPanel::has_entries() must be true after activating history.rows (rev={:?}, texts={texts:?})",
        shell.shell.state.snapshot.as_ref().map(|s| s.rev),
    );

    let current_marker = ticad_ui::tr!(
        "history-current-marker",
        context: "Marker line showing current undo position"
    );
    assert!(
        texts.iter().any(|t| *t == current_marker),
        "history.rows must render current-step marker {current_marker:?}, got: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("— user ")),
        "history.rows must render at least one entry label, got: {texts:?}"
    );

    (entry.deactivate)(&mut shell);
    let restored_u1_pos = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|sn| sn.board.footprints.iter().find(|fp| fp.reference == "U1"))
        .map(|fp| fp.pos)
        .expect("U1 footprint after deactivate");
    assert_eq!(
        restored_u1_pos, orig_u1_pos,
        "history.rows deactivate must restore U1 to its original position"
    );
}

