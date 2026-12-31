//! The screen catalogue: every screen of the application and how to bring it up headlessly
//! (T5.018, ARCH_UI_011, ARCH_UI_002).
//!
//! [`ScreenCatalogue`] is the screen registration of the stage 2 conformance harness, which the
//! harness still checks against the UI guide. [`screens`] builds on it: it reads the panels,
//! dialogs, dialog pages, tools and toolbars from the running shell and adds tool states, context
//! menus, the palette and message bars, for the screenshots of the stage 5 UI reviews.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_edit::tool::Input;
use ticad_engine::command::{Params, Value};

use super::Screenshot;
use crate::app::{HeadlessShell, Shell};
use crate::dialogs::preferences::CANONICAL_PAGES;
use crate::status::{Message, MessageSeverity};
use crate::tokens::ThemeMode;

/// Category of a registered UI screen in the conformance catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenKind {
    MainWindow,
    Panel,
    Dialog,
    Toolbar,
    Tool,
    /// One page of a multi-page dialog.
    DialogPage,
    /// A right-click menu or the overlap chooser.
    ContextMenu,
    Palette,
    MessageBar,
    /// The empty-window placeholder.
    Placeholder,
}

/// Registration entry for a single UI screen (window, panel, dialog, toolbar, or tool).
pub struct ScreenEntry {
    pub id: &'static str,
    pub kind: ScreenKind,
    pub title: &'static str,
    pub activate: fn(&mut HeadlessShell),
    pub deactivate: fn(&mut HeadlessShell),
}

pub fn panel_id_for_screen(screen_id: &str) -> &str {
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

pub fn send_command_and_wait_rev(shell: &mut HeadlessShell, cmd: &str, params: Params) {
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

/// A chip resistor footprint for the Libraries screen.
macro_rules! chip {
    ($name:literal, $size:literal, $x:literal) => {
        (
            $name,
            concat!(
                "(footprint \"", $name, "\" (layer \"F.Cu\") (descr \"Chip resistor ", $size, "\")",
                " (tags \"resistor chip\") (attr smd)",
                " (fp_line (start -", $x, " -1) (end ", $x, " -1) (stroke (width 0.12) (type solid)) (layer \"F.SilkS\"))",
                " (fp_line (start -", $x, " 1) (end ", $x, " 1) (stroke (width 0.12) (type solid)) (layer \"F.SilkS\"))",
                " (pad \"1\" smd rect (at -", $x, " 0) (size 0.9 1.2) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))",
                " (pad \"2\" smd rect (at ", $x, " 0) (size 0.9 1.2) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\")))",
            ),
        )
    };
}

/// Show the Project panel and wait for its two threads to read the project.
fn show_project(s: &mut HeadlessShell) {
    use crate::panels::project::{ProjectPanel, PANEL_ID};
    s.shell.workspace.show_panel(PANEL_ID);
    for _ in 0..1000 {
        let _ = s.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
        let open = s.shell.state.board_path.is_some();
        let ready = s.shell.workspace.panel::<ProjectPanel>(PANEL_ID).is_some_and(ProjectPanel::is_loaded);
        if !open || ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Show the Output Jobs panel and wait for its thread to read the job files.
fn show_output_jobs(s: &mut HeadlessShell) {
    use crate::panels::jobs::{JobsPanel, PANEL_ID};
    s.shell.workspace.show_panel(PANEL_ID);
    for _ in 0..1000 {
        let _ = s.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
        let open = s.shell.state.board_path.is_some() && s.shell.state.snapshot.is_some();
        let ready = s.shell.workspace.panel::<JobsPanel>(PANEL_ID).is_some_and(JobsPanel::is_loaded);
        if !open || ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Show the Libraries panel on fixed libraries: the machine's own differ from one reviewer to
/// the next, and a CI runner has none.
fn show_fixture_libraries(s: &mut HeadlessShell) {
    use crate::panels::library::{FixtureLibrary, LibrariesPanel, PANEL_ID};
    const LIBRARIES: [FixtureLibrary; 2] = [
        FixtureLibrary {
            nickname: "Connectors",
            footprints: &[(
                "Header_1x02",
                "(footprint \"Header_1x02\" (layer \"F.Cu\") (descr \"Pin header\") (attr through_hole)\
                 (pad \"1\" thru_hole rect (at 0 0) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\"))\
                 (pad \"2\" thru_hole circle (at 0 2.54) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\")))",
            )],
        },
        FixtureLibrary {
            nickname: "Resistors",
            footprints: &[chip!("R_0603", "0603", "0.8"), chip!("R_0805", "0805", "1")],
        },
    ];
    s.shell.workspace.show_panel(PANEL_ID);
    if let Some(panel) = s.shell.workspace.panel_mut::<LibrariesPanel>(PANEL_ID) {
        let selected = ticad_lib::LibId::new("Resistors", "R_0603");
        panel.show_fixture(&LIBRARIES, "Resistors", selected);
    }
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
            ("import_report", "Import Report"),
            ("versions", "Versions"),
            ("output_jobs", "Output Jobs"),
            ("layers", "Layers"),
            ("libraries", "Libraries"),
            ("library_browser", "Library Browser"),
            ("model_paths", "Model Paths"),
            ("nets", "Nets"),
            ("object_list", "Object List"),
            ("overview", "Overview"),
            ("padstack_editor", "Padstack Editor"),
            ("project", "Project"),
            ("properties", "Properties"),
            ("query_builder", "Query Builder"),
            ("route_settings", "Route Settings"),
            ("search", "Search"),
            ("select_filter", "Selection Filter"),
            ("netlist_changes", "Netlist Changes"),
            ("unplaced", "Unplaced Components"),
            ("violations", "Violations"),
            // Last: its taller bottom dock stays for the screens shown after it.
            ("analysis", "Analysis"),
        ];
        for &(id, title) in panel_specs {
            entries.push(ScreenEntry {
                id,
                kind: ScreenKind::Panel,
                title,
                activate: match id {
                    "analysis" => |s| { s.shell.workspace.show_panel("analysis"); },
                    "console" => |s| { s.shell.workspace.show_panel("console"); },
                    "constraints" => |s| { s.shell.workspace.show_panel("constraints"); },
                    "design_status" => |s| { s.shell.workspace.show_panel("design_status"); },
                    "history" => |s| { s.shell.workspace.show_panel("history"); },
                    "import_report" => |s| { s.shell.workspace.show_panel("import_report"); },
                    "versions" => |s| { s.shell.workspace.show_panel("versions"); },
                    "output_jobs" => show_output_jobs,
                    "layers" => |s| { s.shell.workspace.show_panel("layers"); },
                    "libraries" => show_fixture_libraries,
                    "library_browser" => |s| { s.shell.workspace.show_panel("library_browser"); },
                    "model_paths" => |s| { s.shell.workspace.show_panel("model_paths"); },
                    "nets" => |s| { s.shell.workspace.show_panel("nets"); },
                    "object_list" => |s| { s.shell.workspace.show_panel("object_list"); },
                    "overview" => |s| {
                        s.shell.workspace.show_panel("overview");
                        for _ in 0..200 {
                            let rev = s.shell.state.snapshot.as_ref().map(|sn| sn.rev);
                            let ready = s
                                .shell
                                .workspace
                                .panel::<crate::panels::overview::OverviewPanel>(
                                    crate::panels::overview::PANEL_ID,
                                )
                                .is_some_and(|ov| rev.is_some_and(|r| ov.is_ready_for_rev(r)));
                            if ready {
                                break;
                            }
                            let _ = s.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    },
                    "padstack_editor" => |s| { s.shell.workspace.show_panel("padstack_editor"); },
                    "project" => show_project,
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
                        .panel::<crate::panels::history::HistoryPanel>(
                            crate::panels::history::PANEL_ID,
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
            id: "import_board",
            kind: ScreenKind::Dialog,
            title: "Import Board",
            activate: |s| s.shell.import_board.open(&s.shell.state, None, None),
            deactivate: |s| s.shell.import_board.close(),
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
            id: "sketch_route",
            kind: ScreenKind::Tool,
            title: "Sketch Route",
            activate: activate_sketch_route_mid_op,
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
        entries.push(ScreenEntry {
            id: "wire_bond",
            kind: ScreenKind::Tool,
            title: "Wire Bond",
            activate: activate_wire_bond_mid_op,
            deactivate: deactivate_wire_bond,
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
                crate::recovery::post_recovery_message(&mut s.shell.state, &status);
            },
            deactivate: |s| {
                s.shell
                    .state
                    .messages
                    .dismiss_key(crate::recovery::KEY_RECOVERY_RESTORED);
            },
        });
        entries.push(ScreenEntry {
            id: "file_change_bar",
            kind: ScreenKind::MainWindow,
            title: "File Change Bar",
            activate: |s| {
                let msg = crate::status::Message::info(crate::tr!(
                    "live-file-changed",
                    context: "Message bar prompt when the open board file changes on disk",
                    file = "board.kicad_pcb"
                ))
                .with_key("external-file-change")
                .with_action(
                    "file_change_reload",
                    crate::tr!(
                        "live-action-reload",
                        context: "Action button on external file change message bar to reload from disk"
                    ),
                )
                .with_action(
                    "file_change_keep",
                    crate::tr!(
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

pub fn board_to_egui_pos(shell: &HeadlessShell, x_mm: f64, y_mm: f64) -> egui::Pos2 {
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

thread_local! {
    static CLOCK_MS: Cell<u64> = const { Cell::new(100) };
}

/// Advance this thread's frame clock by `ms` and return the new time in milliseconds.
pub fn advance_time(ms: u64) -> u64 {
    CLOCK_MS.with(|c| {
        c.set(c.get() + ms);
        c.get()
    })
}

fn set_time(ms: u64) {
    CLOCK_MS.with(|c| c.set(ms));
}

/// The time of the next simulated 16 ms frame on this thread.
pub fn next_time_ms() -> u64 {
    advance_time(16)
}

pub fn send_pointer_move(shell: &mut HeadlessShell, pos: egui::Pos2) {
    shell.step_input(
        egui::Event::PointerMoved(pos),
        Duration::from_millis(next_time_ms()),
    );
}

pub fn send_pointer_button(shell: &mut HeadlessShell, pos: egui::Pos2, pressed: bool) {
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

/// The longest [`pump_idle`] waits for background work, far above what a loaded machine needs.
const PUMP_LIMIT: Duration = Duration::from_secs(60);

/// Run idle frames until `pred` holds or [`PUMP_LIMIT`] has passed. The limit is wall-clock time:
/// a count of polls gives up too early when a slow machine is still working on the answer.
pub fn pump_idle(shell: &mut HeadlessShell, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    let start = Instant::now();
    while !pred(shell) && start.elapsed() < PUMP_LIMIT {
        let _ = shell.step_idle(Duration::from_millis(next_time_ms()));
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn overlay_contains_near(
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

pub fn select_uuids(shell: &mut HeadlessShell, uuids: Vec<String>) {
    shell.shell.state.editor.selection.replace(uuids);
    if let Some(sh) = shell.shell.state.editor.shared_selection() {
        sh.replace(shell.shell.state.editor.selection.items().to_vec());
    }
}

pub fn clear_tool_and_selection(shell: &mut HeadlessShell) {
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

pub fn activate_move_mid_op(shell: &mut HeadlessShell) {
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
        Some(crate::i18n::tool_hint(&hint).as_str()),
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

/// Choose a die pad, so the finger pads of its net are highlighted.
fn activate_wire_bond_mid_op(shell: &mut HeadlessShell) {
    activate_tool(shell, "wire_bond");
    let die = pad_mm(shell, "U1", "1");
    let die = board_to_egui_pos(shell, die.0, die.1);
    click(shell, die);
    let finger = pad_mm(shell, "U2", "1");
    let finger = board_to_egui_pos(shell, finger.0, finger.1);
    send_pointer_move(shell, finger);
    let tool = shell.shell.state.editor.active_tool().expect("wire bond tool active");
    assert!(
        tool.operation_in_progress() && !preview_shows_error(shell),
        "a die pad must be chosen"
    );
}

/// Leave the tool with the pointer off the finger pad, so the next screen shows no hover
/// readout for it.
fn deactivate_wire_bond(shell: &mut HeadlessShell) {
    clear_tool_and_selection(shell);
    let empty = board_to_egui_pos(shell, 45.0, 35.0);
    send_pointer_move(shell, empty);
}

/// Bond a die pad to a pad of another net.
fn reject_wire_bond(shell: &mut HeadlessShell) {
    activate_wire_bond_mid_op(shell);
    let other = pad_mm(shell, "U2", "2");
    let other = board_to_egui_pos(shell, other.0, other.1);
    send_pointer_move(shell, other);
    click(shell, other);
    expect_error_preview(shell);
}

// ---------------------------------------------------------------------------
// The full screen list
// ---------------------------------------------------------------------------

/// Display scales, in percent, at which every screen is captured.
pub const SCALES: [u32; 3] = [100, 150, 200];

/// Themes in which every screen is captured.
pub const THEMES: [ThemeMode; 2] = [ThemeMode::Dark, ThemeMode::Light];

/// Logical window size of every capture.
const WINDOW: [u32; 2] = [1280, 800];

/// Tools that never refuse input, so they have no rejected state.
const TOOLS_WITHOUT_REJECTION: [&str; 3] = ["select", "select.lasso", "measure"];

/// One screen, in one state, with the routine that brings it up.
pub struct Screen {
    /// Stable ID, also the screenshot file name stem.
    pub id: String,
    pub kind: ScreenKind,
    /// Source file that draws the screen, relative to the repository root.
    pub module: &'static str,
    /// The stage 5 UI review task that owns the screen.
    pub review_task: &'static str,
    activate: Box<dyn Fn(&mut HeadlessShell)>,
}

impl Screen {
    /// Whether the screen is shown over the sample board (all but the empty window).
    pub fn needs_board(&self) -> bool {
        self.kind != ScreenKind::Placeholder
    }
}

/// Screens that plugins contribute are not ticad's to review, so the catalogue leaves them out.
/// Plugin IDs are always `plugin.<name>`.
pub fn is_plugin_screen(id: &str) -> bool {
    id.starts_with("plugin.")
}

/// The source file and review task of the screen `id`, or `None` for a screen nobody has listed.
fn ownership(id: &str) -> Option<(&'static str, &'static str)> {
    macro_rules! ui {
        ($file:literal, $task:literal) => {
            (concat!("crates/ticad-ui/src/", $file), $task)
        };
    }
    macro_rules! tool {
        ($file:literal, $task:literal) => {
            (concat!("crates/ticad-edit/src/tools/", $file), $task)
        };
    }
    Some(match id {
        "main_window" | "empty_window" => ui!("app.rs", "T5.056"),
        "main_toolbar" => ui!("menus.rs", "T5.056"),
        "close_confirmation" => ui!("documents.rs", "T5.056"),
        "tool_options" => ui!("tool_options.rs", "T5.057"),
        "recovery_bar" => ui!("recovery.rs", "T5.058"),
        "file_change_bar" => ui!("live.rs", "T5.058"),
        "message.info" | "message.warning" | "message.error" => ui!("status.rs", "T5.058"),
        "analysis" => ui!("panels/analysis.rs", "T5.063"),
        "console" => ui!("panels/console.rs", "T5.059"),
        "palette" | "palette.search" => ui!("palette.rs", "T5.059"),
        "properties" => ui!("panels/properties.rs", "T5.060"),
        "layers" => ui!("panels/layers.rs", "T5.061"),
        "libraries" => ui!("panels/library.rs", "T5.066"),
        "library_browser" => ui!("panels/library_filter.rs", "T5.066"),
        "history" | "history.rows" => ui!("panels/history.rs", "T5.062"),
        "versions" => ui!("panels/history_versions.rs", "T5.062"),
        "output_jobs" => ui!("panels/jobs.rs", "T5.062"),
        "model_paths" => ui!("panels/model_paths.rs", "T5.062"),
        "nets" => ui!("panels/nets.rs", "T5.062"),
        "object_list" => ui!("panels/object_list.rs", "T5.062"),
        "overview" => ui!("panels/overview.rs", "T5.062"),
        "padstack_editor" => ui!("panels/padstack_editor.rs", "T5.066"),
        "project" => ui!("panels/project.rs", "T5.067"),
        "query_builder" => ui!("panels/query_builder.rs", "T5.062"),
        "search" => ui!("panels/search.rs", "T5.062"),
        "select_filter" => ui!("panels/select_filter.rs", "T5.062"),
        "unplaced" => ui!("panels/unplaced.rs", "T5.062"),
        "constraints" => ui!("panels/constraints.rs", "T5.063"),
        "design_status" => ui!("panels/design_status.rs", "T5.063"),
        "violations" => ui!("panels/violations.rs", "T5.063"),
        "violation_marker" => ui!("overlays/markers.rs", "T5.063"),
        "context.violations_row" => ui!("panels/violations_actions.rs", "T5.063"),
        "drc_prefill" => ui!("drc_prefill.rs", "T5.063"),
        "preferences" => ui!("dialogs/preferences.rs", "T5.068"),
        "shortcuts" => ui!("dialogs/shortcuts.rs", "T5.068"),
        "toolbars" => ui!("dialogs/toolbars.rs", "T5.068"),
        "board_setup" => ui!("dialogs/board_setup.rs", "T5.069"),
        "import_board" | "import_report" => ui!("dialogs/import_board.rs", "T5.070"),
        "netlist_changes" => ui!("panels/eco_review.rs", "T5.070"),
        "context.canvas.empty" | "context.canvas.pad" | "context.canvas.track"
        | "context.canvas.via" | "context.canvas.zone" | "context.panel"
        | "context.panel_actions" => {
            ui!("menus.rs", "T5.073")
        }
        "context.pick_menu" => ui!("canvas/pick_menu.rs", "T5.073"),
        "select" => tool!("select.rs", "T5.073"),
        "select.lasso" => tool!("select_shapes.rs", "T5.073"),
        "route" => tool!("route.rs", "T5.074"),
        "route_settings" => ui!("panels/route_settings.rs", "T5.074"),
        "sketch_route" => tool!("sketch_route.rs", "T5.074"),
        "move" => tool!("move_tool.rs", "T5.075"),
        "drag" => tool!("drag.rs", "T5.075"),
        "draw" => tool!("draw.rs", "T5.075"),
        "vertex" => tool!("vertex.rs", "T5.075"),
        "measure" => tool!("measure.rs", "T5.075"),
        "wire_bond" => tool!("wire_bond.rs", "T5.075"),
        _ if id.starts_with("preferences.") => ui!("dialogs/preferences.rs", "T5.068"),
        _ if id.starts_with("board_setup.") => ui!("dialogs/board_setup.rs", "T5.069"),
        "shortcuts.panel" | "shortcuts.text_field" => ui!("dialogs/shortcuts.rs", "T5.068"),
        "toolbars.menu" => ui!("dialogs/toolbars.rs", "T5.068"),
        _ => return None,
    })
}

/// A shell set up as the application sets one up, to read the screen registries from.
pub fn registry_shell() -> Result<HeadlessShell, Box<dyn std::error::Error>> {
    let mut shell = HeadlessShell::new_with_adapter_and_jobs(
        None,
        WINDOW,
        Some("software"),
        Arc::new(ticad_core::jobs::Jobs::new(2)),
    )?;
    shell.shell.register_default_panels();
    Ok(shell)
}

/// Every panel, dialog, dialog page, toolbar and tool that `shell` has registered, without the
/// ones plugins contribute.
pub fn registered_screens(shell: &HeadlessShell) -> Vec<(ScreenKind, String)> {
    let mut out = Vec::new();
    for id in shell.shell.workspace.registered_panel_ids() {
        out.push((ScreenKind::Panel, id.clone()));
    }
    for &id in Shell::DIALOG_IDS {
        out.push((ScreenKind::Dialog, id.to_owned()));
    }
    for page in preferences_pages(shell) {
        out.push((ScreenKind::DialogPage, preferences_page_id(&page)));
    }
    for page in shell.shell.board_setup.pages() {
        out.push((ScreenKind::DialogPage, format!("board_setup.{}", page.id())));
    }
    for &id in Shell::TOOLBAR_IDS {
        out.push((ScreenKind::Toolbar, id.to_owned()));
    }
    for tool in shell.shell.menus.tools() {
        out.push((ScreenKind::Tool, tool.id.clone()));
    }
    out.retain(|(_, id)| !is_plugin_screen(id));
    out
}

/// The pages in the sidebar of Configure ticad: the canonical ones, then any other page that the
/// preferences schema declares, as the dialog itself lists them.
fn preferences_pages(shell: &HeadlessShell) -> Vec<String> {
    let mut pages: Vec<String> = CANONICAL_PAGES.map(str::to_owned).to_vec();
    if let Some(prefs) = shell.shell.state.prefs_handle.as_ref() {
        let (schema, _) = prefs.snapshot();
        for page in schema.pages() {
            if !pages.iter().any(|p| p == page) {
                pages.push(page.to_owned());
            }
        }
    }
    pages
}

fn preferences_page_id(page: &str) -> String {
    format!("preferences.{}", page.to_ascii_lowercase().replace(' ', "_"))
}

/// The registered screens that have no entry in `screens`. A tool needs its idle and in-progress
/// states, and its rejected state unless it is known to have none.
pub fn missing_screens(shell: &HeadlessShell, screens: &[Screen]) -> Vec<String> {
    let have: HashSet<&str> = screens.iter().map(|s| s.id.as_str()).collect();
    let mut missing = Vec::new();
    for (kind, id) in registered_screens(shell) {
        let wanted = if kind == ScreenKind::Tool {
            let mut states = vec![format!("{id}.idle"), format!("{id}.busy")];
            if !TOOLS_WITHOUT_REJECTION.contains(&id.as_str()) {
                states.push(format!("{id}.rejected"));
            }
            states
        } else {
            vec![id]
        };
        missing.extend(wanted.into_iter().filter(|w| !have.contains(w.as_str())));
    }
    missing
}

/// Every screen of the catalogue, sorted by ID. A registered screen that the catalogue does not
/// know how to bring up, or that has no owner, is left out and shows in [`missing_screens`].
pub fn screens(shell: &HeadlessShell) -> Vec<Screen> {
    let stage2 = ScreenCatalogue::stage2a();
    let entry = |id: &str| stage2.entries().iter().find(|e| e.id == id);
    let mut out: Vec<Screen> = Vec::new();
    // `owner` is the ID that carries the ownership: the screen itself, or a tool's ID.
    let mut add = |id: String,
                   owner: &str,
                   kind: ScreenKind,
                   activate: Box<dyn Fn(&mut HeadlessShell)>| {
        if let Some((module, review_task)) = ownership(owner) {
            out.push(Screen { id, kind, module, review_task, activate });
        }
    };

    for (kind, id) in registered_screens(shell) {
        match kind {
            ScreenKind::Panel => {
                let activate: Box<dyn Fn(&mut HeadlessShell)> = match entry(&id) {
                    Some(e) => Box::new(e.activate),
                    None => {
                        let panel = id.clone();
                        Box::new(move |s| {
                            s.shell.workspace.show_panel(&panel);
                        })
                    }
                };
                add(id.clone(), &id, kind, activate);
            }
            ScreenKind::Dialog | ScreenKind::Toolbar => {
                if let Some(e) = entry(&id) {
                    add(id.clone(), &id, kind, Box::new(e.activate));
                }
            }
            ScreenKind::DialogPage => {
                let activate: Box<dyn Fn(&mut HeadlessShell)> =
                    if let Some(page) = id.strip_prefix("board_setup.") {
                        let page = page.to_owned();
                        Box::new(move |s| {
                            s.shell.board_setup.open_page(&page);
                            assert_eq!(s.shell.board_setup.selected_page_id(), page);
                        })
                    } else {
                        let page = preferences_pages(shell)
                            .into_iter()
                            .find(|p| preferences_page_id(p) == id)
                            .expect("preferences page");
                        Box::new(move |s| s.shell.preferences.open_page(&page))
                    };
                add(id.clone(), &id, kind, activate);
            }
            ScreenKind::Tool => {
                let tool = id.clone();
                add(
                    format!("{id}.idle"),
                    &id,
                    kind,
                    Box::new(move |s| activate_idle(s, &tool)),
                );
                // The harness's drag is one the tool refuses, so drag has its own here.
                let busy: Option<fn(&mut HeadlessShell)> = if id == "drag" {
                    Some(drag_in_progress)
                } else {
                    entry(&id).map(|e| e.activate)
                };
                if let Some(activate) = busy {
                    add(format!("{id}.busy"), &id, kind, Box::new(activate));
                }
                if let Some(activate) = rejected_state(&id) {
                    add(format!("{id}.rejected"), &id, kind, Box::new(activate));
                }
            }
            _ => {}
        }
    }

    // Screens that have no registry to read: windows, message bars, menus and the palette.
    for (id, kind) in [
        ("main_window", ScreenKind::MainWindow),
        ("empty_window", ScreenKind::Placeholder),
        ("history.rows", ScreenKind::Panel),
        ("recovery_bar", ScreenKind::MessageBar),
        ("file_change_bar", ScreenKind::MessageBar),
        ("violation_marker", ScreenKind::MainWindow),
    ] {
        if let Some(e) = entry(id) {
            add(id.to_owned(), id, kind, Box::new(e.activate));
        }
    }
    for severity in [
        MessageSeverity::Info,
        MessageSeverity::Warning,
        MessageSeverity::Error,
    ] {
        // Exhaustive, so that a new severity does not compile until it is named here.
        let id = match severity {
            MessageSeverity::Info => "message.info",
            MessageSeverity::Warning => "message.warning",
            MessageSeverity::Error => "message.error",
        };
        add(
            id.to_owned(),
            id,
            ScreenKind::MessageBar,
            Box::new(move |s| {
                s.shell.state.notify(Message::new(severity, "Sample message"));
            }),
        );
    }
    for target in ["empty", "pad", "track", "via", "zone"] {
        let id = format!("context.canvas.{target}");
        add(
            id.clone(),
            &id,
            ScreenKind::ContextMenu,
            Box::new(move |s| open_canvas_menu(s, target)),
        );
    }
    let menus: [(&str, Activate); 4] = [
        ("context.panel", open_panel_menu),
        ("context.panel_actions", open_panel_actions_menu),
        ("context.violations_row", open_violations_menu),
        ("context.pick_menu", open_pick_menu),
    ];
    for (id, activate) in menus {
        add(id.to_owned(), id, ScreenKind::ContextMenu, Box::new(activate));
    }
    // The tabs of the two dialogs that have them. No registry records these.
    let tabs: [(&str, Activate); 3] = [
        ("shortcuts.panel", |s| {
            s.shell.shortcuts.open();
            open_tab(s, &crate::tr!("shortcuts-context-panel", context: "Panel keymap context"));
        }),
        ("shortcuts.text_field", |s| {
            s.shell.shortcuts.open();
            open_tab(
                s,
                &crate::tr!("shortcuts-context-text-field", context: "Text field keymap context"),
            );
        }),
        ("toolbars.menu", |s| {
            s.shell.toolbars.open();
            open_tab(
                s,
                &crate::tr!(
                    "toolbars-target-menu",
                    context: "Target selector option for menus"
                ),
            );
        }),
    ];
    for (id, activate) in tabs {
        add(id.to_owned(), id, ScreenKind::DialogPage, Box::new(activate));
    }
    add(
        "palette".to_owned(),
        "palette",
        ScreenKind::Palette,
        Box::new(|s| s.shell.palette.open()),
    );
    add(
        "palette.search".to_owned(),
        "palette.search",
        ScreenKind::Palette,
        Box::new(|s| s.shell.palette.open_with("zoom")),
    );

    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The contents of `docs/release/uig/screens.csv`.
pub fn screens_csv(screens: &[Screen]) -> String {
    let mut csv = String::from("screen_id,kind,source_module,review_task\n");
    for s in screens {
        csv.push_str(&format!(
            "{},{:?},{},{}\n",
            s.id, s.kind, s.module, s.review_task
        ));
    }
    csv
}

// ---------------------------------------------------------------------------
// Tool states and menus
// ---------------------------------------------------------------------------

/// A routine that brings a screen up.
type Activate = fn(&mut HeadlessShell);

fn frame(shell: &mut HeadlessShell) {
    let _ = shell.step_inputs(Vec::new(), Duration::from_millis(next_time_ms()));
}

fn send_key(shell: &mut HeadlessShell, key: egui::Key) {
    for pressed in [true, false] {
        shell.step_input(
            egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            Duration::from_millis(next_time_ms()),
        );
    }
}

fn click(shell: &mut HeadlessShell, pos: egui::Pos2) {
    send_pointer_move(shell, pos);
    send_pointer_button(shell, pos, true);
    send_pointer_button(shell, pos, false);
}

/// Whether the active tool's preview draws anything in its error red or the canvas error token.
fn preview_shows_error(shell: &HeadlessShell) -> bool {
    use ticad_edit::tool::OverlayPrimitive as P;
    let Some(tool) = shell.shell.state.editor.active_tool() else {
        return false;
    };
    tool.preview().primitives.iter().any(|p| {
        let color = match p {
            P::Line { color, .. }
            | P::Polyline { color, .. }
            | P::Rect { color, .. }
            | P::DashedRect { color, .. }
            | P::Circle { color, .. }
            | P::Arc { color, .. }
            | P::Marker { color, .. }
            | P::Text { color, .. } => color,
        };
        // The canvas error token, which the canvas draws in the theme's error colour, or a
        // tool's own red.
        *color == ticad_edit::tool::OverlayColor::CANVAS_ERROR
            || (color.r >= 200 && color.g < 100 && color.b < 100)
    })
}

/// Wait for the tool to draw its refusal.
fn expect_error_preview(shell: &mut HeadlessShell) {
    pump_idle(shell, preview_shows_error);
    assert!(preview_shows_error(shell), "the preview shows no refusal");
}

fn set_tool_option(shell: &mut HeadlessShell, name: &str, value: &str) {
    let snapshot = shell.shell.state.snapshot.clone().expect("board open");
    let _ = shell.shell.state.editor.on_input(
        &Input::Value {
            name: name.to_owned(),
            value: Value::Text(value.to_owned()),
        },
        &snapshot,
    );
}

/// Position of pad `number` of footprint `reference` in millimetres.
fn pad_mm(shell: &HeadlessShell, reference: &str, number: &str) -> (f64, f64) {
    let snapshot = shell.shell.state.snapshot.as_ref().expect("board open");
    let pad = snapshot
        .board
        .footprints
        .iter()
        .find(|f| f.reference == reference)
        .and_then(|f| f.pads.iter().find(|p| p.number == number))
        .unwrap_or_else(|| panic!("sample board has pad {reference}.{number}"));
    (
        ticad_model::to_mm(pad.pos.x),
        ticad_model::to_mm(pad.pos.y),
    )
}

fn footprint(shell: &HeadlessShell, reference: &str) -> (String, f64, f64) {
    let snapshot = shell.shell.state.snapshot.as_ref().expect("board open");
    let fp = snapshot
        .board
        .footprints
        .iter()
        .find(|f| f.reference == reference)
        .unwrap_or_else(|| panic!("sample board has footprint {reference}"));
    (
        fp.uuid.clone(),
        ticad_model::to_mm(fp.pos.x),
        ticad_model::to_mm(fp.pos.y),
    )
}

fn activate_tool(shell: &mut HeadlessShell, tool: &str) {
    assert!(
        shell.shell.state.activate_interactive_tool(tool),
        "activate {tool} tool"
    );
}

fn activate_idle(shell: &mut HeadlessShell, tool: &str) {
    // The vertex editor shows handles only for a selected outline, so idle has a zone selected.
    if tool == "vertex" {
        let zone = shell
            .shell
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.zones.iter().next().map(|z| z.uuid.clone()))
            .expect("sample board has a zone");
        select_uuids(shell, vec![zone]);
    }
    activate_tool(shell, tool);
}

/// How to make `tool` refuse input, or `None` for a tool without a routine.
fn rejected_state(tool: &str) -> Option<fn(&mut HeadlessShell)> {
    Some(match tool {
        "route" => reject_route,
        "drag" => reject_drag,
        "sketch_route" => reject_sketch_route,
        "draw" => reject_draw,
        "move" => reject_move,
        "vertex" => reject_vertex,
        "wire_bond" => reject_wire_bond,
        _ => return None,
    })
}

/// Route from one net into the pad of another in `reject` mode.
fn reject_route(shell: &mut HeadlessShell) {
    activate_tool(shell, "route");
    set_tool_option(shell, "mode", "reject");
    let from = pad_mm(shell, "U1", "1");
    let onto = pad_mm(shell, "U2", "2");
    let start = board_to_egui_pos(shell, from.0, from.1);
    let end = board_to_egui_pos(shell, onto.0, onto.1);
    click(shell, start);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress())
    });
    send_pointer_move(shell, end);
    expect_error_preview(shell);
}

/// Click the first two points of a sketch, so the path and its channel follow the pointer.
fn activate_sketch_route_mid_op(shell: &mut HeadlessShell) {
    activate_tool(shell, "sketch_route");
    let from = pad_mm(shell, "U1", "1");
    let from = board_to_egui_pos(shell, from.0, from.1);
    click(shell, from);
    let corner = board_to_egui_pos(shell, 20.0, 30.0);
    click(shell, corner);
    let next = board_to_egui_pos(shell, 34.0, 30.0);
    send_pointer_move(shell, next);
    let tool = shell.shell.state.editor.active_tool().expect("sketch tool active");
    assert!(tool.operation_in_progress() && !tool.preview().is_empty(), "a path must be under way");
}

/// Sketch from empty board, so there is nothing to route.
fn reject_sketch_route(shell: &mut HeadlessShell) {
    activate_tool(shell, "sketch_route");
    let start = board_to_egui_pos(shell, 30.0, 34.0);
    let end = board_to_egui_pos(shell, 42.0, 34.0);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_move(shell, end);
    send_pointer_button(shell, end, false);
    expect_error_preview(shell);
}

/// Drag the lower track away from everything else.
fn drag_in_progress(shell: &mut HeadlessShell) {
    activate_tool(shell, "drag");
    let start = board_to_egui_pos(shell, 28.0, 20.2);
    let end = board_to_egui_pos(shell, 28.0, 24.0);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_move(shell, end);
    pump_idle(shell, |s| {
        s.shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.operation_in_progress() && !t.preview().is_empty())
    });
    let tool = shell.shell.state.editor.active_tool().expect("drag tool active");
    assert!(tool.operation_in_progress() && !preview_shows_error(shell), "legal drag");
}

/// Drag a track across the pads of another net.
fn reject_drag(shell: &mut HeadlessShell) {
    activate_tool(shell, "drag");
    let onto = pad_mm(shell, "U2", "2");
    let start = board_to_egui_pos(shell, 22.0, 20.0);
    let end = board_to_egui_pos(shell, onto.0, onto.1);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_move(shell, end);
    expect_error_preview(shell);
}

/// Finish a polygon that has too few points.
fn reject_draw(shell: &mut HeadlessShell) {
    activate_tool(shell, "draw");
    set_tool_option(shell, "shape", "polygon");
    for (x, y) in [(6.0, 30.0), (18.0, 34.0)] {
        let pos = board_to_egui_pos(shell, x, y);
        click(shell, pos);
    }
    send_key(shell, egui::Key::Enter);
    let hint = shell.shell.state.status.tool_hint.as_deref().unwrap_or_default();
    assert!(hint.contains("at least 3 points"), "draw refusal, got {hint:?}");
}

/// Move one footprint on top of another.
fn reject_move(shell: &mut HeadlessShell) {
    let (uuid, x, y) = footprint(shell, "U1");
    let (_, ux, uy) = footprint(shell, "U2");
    select_uuids(shell, vec![uuid]);
    activate_tool(shell, "move");
    let start = board_to_egui_pos(shell, x, y);
    let end = board_to_egui_pos(shell, ux, uy);
    send_pointer_move(shell, start);
    send_pointer_button(shell, start, true);
    send_pointer_move(shell, end);
    expect_error_preview(shell);
}

/// Delete a vertex of a triangle, which the engine refuses. The application reports that only in
/// the Console, so the screen shows it.
fn reject_vertex(shell: &mut HeadlessShell) {
    let zone = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .and_then(|s| s.board.zones.iter().next().map(|z| z.uuid.clone()))
        .expect("sample board has a zone");
    // Cut the rectangular zone down to a triangle first.
    send_command_and_wait_rev(
        shell,
        "vertex.delete",
        Params::new().text("item", &zone).with("index", Value::Int(2)),
    );
    shell.shell.state.status.transient = None;
    select_uuids(shell, vec![zone]);
    shell.shell.workspace.show_panel("console");
    frame(shell);
    activate_tool(shell, "vertex");
    let corner = board_to_egui_pos(shell, 5.0, 5.0);
    send_pointer_move(shell, corner);
    // The Delete key, given to the tool directly: the keymap binds it on the canvas to `edit.delete_at`.
    let snapshot = shell.shell.state.snapshot.clone().expect("board open");
    let step = shell.shell.state.editor.on_input(
        &Input::Key {
            key: ticad_edit::tool::Key::Delete,
            modifiers: ticad_edit::tool::Modifiers::NONE,
        },
        &snapshot,
    );
    for cmd in step.commands {
        shell.shell.state.send_command(&cmd.id, cmd.params);
    }
    let refused = |s: &HeadlessShell| {
        s.shell
            .state
            .log
            .iter()
            .any(|line| line.contains("at least 3 vertices"))
    };
    pump_idle(shell, refused);
    assert!(refused(shell), "the Console shows no vertex refusal");
}

fn open_canvas_menu(shell: &mut HeadlessShell, target: &str) {
    let (x, y) = match target {
        "pad" => pad_mm(shell, "U2", "1"),
        "track" => (28.0, 19.95),
        "via" => (22.0, 20.0),
        "zone" => (7.0, 8.0),
        _ => (42.0, 34.0),
    };
    let pos = board_to_egui_pos(shell, x, y);
    let canvas = shell.regions().canvas.expect("canvas region");
    send_pointer_move(shell, pos);
    shell
        .shell
        .menus
        .open_canvas_context_menu(pos, canvas, &shell.shell.state);
    frame(shell);
    assert!(shell.shell.menus.is_context_menu_open());
}

fn secondary_click(shell: &mut HeadlessShell, pos: egui::Pos2) {
    send_pointer_move(shell, pos);
    for pressed in [true, false] {
        shell.step_input(
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
            Duration::from_millis(next_time_ms()),
        );
    }
}

/// The centre of the highest text in the last frame that reads `label` and lies inside `within`.
fn text_pos(shell: &HeadlessShell, within: egui::Rect, label: &str) -> egui::Pos2 {
    shell
        .last_frame_rendered_texts()
        .iter()
        .filter(|(text, rect, _, _)| text == label && within.contains(rect.center()))
        .map(|(_, rect, _, _)| rect.center())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("no text {label:?} on screen"))
}

/// Switch the open dialog to the tab labelled `label`.
fn open_tab(shell: &mut HeadlessShell, label: &str) {
    for _ in 0..3 {
        frame(shell);
    }
    let pos = text_pos(shell, egui::Rect::EVERYTHING, label);
    click(shell, pos);
}

/// The History panel, which is docked in the default workspace.
fn history_panel_rect(shell: &mut HeadlessShell) -> egui::Rect {
    for _ in 0..3 {
        frame(shell);
    }
    *shell
        .shell
        .regions
        .panel_rects
        .get("history")
        .expect("history panel rect")
}

/// Right-click in the body of a panel.
fn open_panel_menu(shell: &mut HeadlessShell) {
    let panel = history_panel_rect(shell);
    secondary_click(shell, panel.center());
    frame(shell);
    assert!(shell.shell.menus.is_context_menu_open());
}

/// Open the actions menu of a panel (float, hide, dock) with the button at the end of its title
/// bar.
fn open_panel_actions_menu(shell: &mut HeadlessShell) {
    let panel = history_panel_rect(shell);
    let title = crate::tr!("panel-history-title", context: "Title of the Undo History panel");
    let y = text_pos(shell, panel, &title).y;
    // The button is 24 points wide and sits inside the title bar's margin.
    let inset = shell.shell.state.ui_tokens.space_m + 12.0;
    click(shell, egui::pos2(panel.right() - inset, y));
    frame(shell);
    let float = crate::tr!("panel-action-float", context: "Panel menu: float window");
    text_pos(shell, egui::Rect::EVERYTHING, &float);
}

fn open_violations_menu(shell: &mut HeadlessShell) {
    shell.shell.workspace.show_panel("violations");
    for _ in 0..5 {
        frame(shell);
    }
    let panel = *shell
        .shell
        .regions
        .panel_rects
        .get("violations")
        .expect("violations panel rect");
    // The last severity cell of the table is a violation row.
    let row = shell
        .last_frame_rendered_texts()
        .iter()
        .filter(|(text, rect, _, _)| {
            panel.contains(rect.center()) && (text == "Error" || text == "Warning")
        })
        .map(|(_, rect, _, _)| rect.center())
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .expect("violations panel lists a violation");
    secondary_click(shell, row);
}

/// Click where the two tracks overlap, which opens the overlap chooser.
fn open_pick_menu(shell: &mut HeadlessShell) {
    activate_tool(shell, "select");
    let pos = board_to_egui_pos(shell, 28.0, 20.1);
    click(shell, pos);
    pump_idle(shell, |s| s.shell.state.pick_menu.is_open());
    assert!(shell.shell.state.pick_menu.is_open(), "overlap chooser opens");
}

// ---------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------

/// Run idle frames until background work has finished, then draw the last frame at a fixed time
/// so that animations and timers look the same in every run. `frame_pause` stalls each of those
/// last frames, as a slow machine does.
fn settle(shell: &mut HeadlessShell, frame_pause: Duration) {
    wait_until_quiet(shell);
    // The hover card appears once the pointer has rested for its delay of wall-clock time, so
    // whether a slow run shows it is chance. No screen shows the card: date the last move ahead,
    // so that the wait cannot run out however long the frames below take.
    let never = Instant::now() + Duration::from_secs(3600);
    shell
        .shell
        .state
        .hover_tracker
        .with_lock(|t| t.last_move_at = never);
    // The status bar shows the size of the recovery journal, which a thread of its own writes
    // behind the commands. Wait for it, so that the size does not depend on how far it has got.
    let state = &mut shell.shell.state;
    state.handle.flush_journal();
    state.journal_size = state.handle.journal_size();
    state.status.journal_bytes = state.journal_size;
    for time in [1_000_000, 1_001_000] {
        set_time(time);
        std::thread::sleep(frame_pause);
        shell.render_frame(Duration::from_millis(time));
    }
    shell.wait_gpu();
}

/// Whether an answer the screen depends on is still being worked out off the UI thread.
fn has_background_work(shell: &HeadlessShell) -> bool {
    shell.is_async_render_pending()
        || shell.shell.state.has_pending_replies()
        || shell
            .shell
            .state
            .editor
            .active_tool()
            .is_some_and(|t| t.has_pending_work())
}

/// Run idle frames until there is no background work and nothing has redrawn for a while. A
/// slow machine can leave an answer outstanding for longer than any quiet spell, so background
/// work is waited for up to [`PUMP_LIMIT`]. Redraws are only followed for a fixed number of
/// frames, and so is a panel's load: a panel hidden while loading never takes its answer.
fn wait_until_quiet(shell: &mut HeadlessShell) {
    let start = Instant::now();
    let (mut frames, mut quiet) = (0, 0);
    while quiet < 10 && start.elapsed() < PUMP_LIMIT {
        let drew = shell.step_idle(Duration::from_millis(next_time_ms()));
        let working = has_background_work(shell);
        frames += 1;
        if frames >= 400 && !working {
            break;
        }
        let redrawing =
            drew || shell.is_canvas_rerender_pending() || shell.is_panel_fetch_pending();
        quiet = if working || redrawing { 0 } else { quiet + 1 };
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn open_board(shell: &mut HeadlessShell, board: &Path) {
    let run = |shell: &mut HeadlessShell, line: &str| {
        let result = ticad_dsl::exec_line(&mut &shell.shell.state.handle, line)
            .expect("command line runs");
        assert!(!result.reply.is_error, "{line}: {}", result.reply.text);
    };
    run(shell, &format!("board.open path=\"{}\"", board.display()));
    let start = Instant::now();
    while shell.shell.state.snapshot.is_none() && start.elapsed() < PUMP_LIMIT {
        shell.shell.state.poll_changes();
        shell.shell.poll_documents();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(shell.shell.state.snapshot.is_some(), "no snapshot");
    run(shell, "check.drc");
    run(shell, "view.zoom_fit_board");
    shell.shell.state.poll_changes();
    shell.shell.state.status.transient = None;
}

/// Bring `screen` up in a new headless shell on lavapipe and capture it as a PNG.
///
/// `board` is a scratch copy of the sample board (see `tests/screens.rs`): some screens edit it.
/// Every capture starts from a new shell, so no screen depends on the ones captured before it.
pub fn capture(
    screen: &Screen,
    board: &Path,
    theme: ThemeMode,
    scale: u32,
) -> Result<Screenshot, Box<dyn std::error::Error>> {
    capture_paced(screen, board, theme, scale, Duration::ZERO)
}

/// [`capture`] with a stall of `frame_pause` before each of the last frames, to check that a slow
/// machine takes the same picture.
pub fn capture_paced(
    screen: &Screen,
    board: &Path,
    theme: ThemeMode,
    scale: u32,
    frame_pause: Duration,
) -> Result<Screenshot, Box<dyn std::error::Error>> {
    let engine = ticad_dsl::front_end_engine();
    capture_on(screen, board, theme, scale, frame_pause, engine)
}

/// [`capture`] on an engine the caller prepared, to check that a slow disk takes the same picture.
pub fn capture_with_engine(
    screen: &Screen,
    board: &Path,
    theme: ThemeMode,
    scale: u32,
    engine: ticad_engine::Engine,
) -> Result<Screenshot, Box<dyn std::error::Error>> {
    capture_on(screen, board, theme, scale, Duration::ZERO, engine)
}

fn capture_on(
    screen: &Screen,
    board: &Path,
    theme: ThemeMode,
    scale: u32,
    frame_pause: Duration,
    mut engine: ticad_engine::Engine,
) -> Result<Screenshot, Box<dyn std::error::Error>> {
    set_time(100);
    let factor = scale as f32 / 100.0;
    engine.set_jobs(Arc::new(ticad_core::jobs::Jobs::new(2)));
    let mut shell = HeadlessShell::new_with_engine(engine, WINDOW.map(|side| side * scale / 100))?;
    shell.shell.register_default_panels();
    shell.egui_ctx().all_styles_mut(|s| s.visuals.text_cursor.blink = false);
    shell.shell.state.hover_card_suppressed = true;
    shell.set_scale_factor(factor);
    let mut params = Params::default();
    let name = match theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    params.0.insert("theme".into(), Value::Text(name.into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("ui.theme", params)
        .recv()?;
    if reply.is_error {
        return Err(reply.text.into());
    }
    if screen.needs_board() {
        open_board(&mut shell, board);
    }
    shell.render_initial();
    (screen.activate)(&mut shell);
    frame(&mut shell);
    settle(&mut shell, frame_pause);

    let shot = Screenshot::from_png(&shell.screenshot_png())?;
    let region = match screen.id.as_str() {
        "main_toolbar" => shell.regions().toolbar,
        "tool_options" => shell.regions().tool_options,
        _ => None,
    };
    Ok(match region {
        Some(r) => shot.crop(egui::Rect::from_min_max(
            (r.min.to_vec2() * factor).to_pos2(),
            (r.max.to_vec2() * factor).to_pos2(),
        )),
        None => shot,
    })
}
