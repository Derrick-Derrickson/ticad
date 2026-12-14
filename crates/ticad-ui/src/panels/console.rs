//! Console panel with command echo and virtualised log
//! (T2.122, REQ_UI_200, ARCH_UI_014, UIG-066, UIG-139).

use std::path::PathBuf;

use egui::RichText;
use ticad_edit::console_echo::{ConsoleEchoHandle, PREF_CONSOLE_SHORT_NAMES};
use ticad_edit::prefs::PrefValue;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show console` (UIG-021).
pub const PANEL_ID: &str = "console";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisplayLineKind {
    Command,
    Reply,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DisplayLine {
    kind: DisplayLineKind,
    text: String,
}

/// Dockable Console panel showing echoed `tl` commands, messages, warnings, and errors.
pub struct ConsolePanel {
    title: String,
    hide_view_only: bool,
    last_echo_version: u64,
    last_hide_view_only: bool,
    last_use_short: bool,
    display_lines: Vec<DisplayLine>,
    scroll_to_bottom: bool,
    save_bar_open: bool,
    save_path: String,
    save_error: Option<String>,
}

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsolePanel {
    pub fn new() -> Self {
        Self {
            title: tr!("panel-console-title", context: "Title of the Console panel"),
            hide_view_only: false,
            last_echo_version: u64::MAX,
            last_hide_view_only: false,
            last_use_short: false,
            display_lines: Vec::new(),
            scroll_to_bottom: false,
            save_bar_open: false,
            save_path: "console.tl".to_owned(),
            save_error: None,
        }
    }

    /// Default placement: hidden in the bottom dock (shown via `View > Panels`, `panel.show console`, or `Agent` preset).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Bottom)
    }

    /// Register the Console panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn use_short_names(state: &ShellState) -> bool {
        state
            .prefs_handle
            .as_ref()
            .and_then(|p| p.get(PREF_CONSOLE_SHORT_NAMES))
            .is_some_and(|v| matches!(v, PrefValue::Bool(true)))
    }

    fn rebuild_display_lines(&mut self, echo: &ConsoleEchoHandle, use_short: bool) {
        self.display_lines.clear();
        for entry in echo.entries() {
            if self.hide_view_only && entry.read_only {
                continue;
            }
            let cmd_text = entry.display_line(use_short);
            self.display_lines.push(DisplayLine {
                kind: DisplayLineKind::Command,
                text: cmd_text.to_owned(),
            });
            if !entry.reply_text.is_empty() {
                let kind = if entry.is_error {
                    DisplayLineKind::Error
                } else {
                    DisplayLineKind::Reply
                };
                for line in entry.reply_text.lines() {
                    self.display_lines.push(DisplayLine {
                        kind,
                        text: format!("  {line}"),
                    });
                }
            }
            if let Some(warning) = &entry.warning {
                for line in warning.lines() {
                    self.display_lines.push(DisplayLine {
                        kind: DisplayLineKind::Warning,
                        text: format!("  {line}"),
                    });
                }
            }
        }
        self.last_echo_version = echo.version();
        self.last_hide_view_only = self.hide_view_only;
        self.last_use_short = use_short;
        self.scroll_to_bottom = true;
    }

    fn default_save_path(state: &ShellState) -> String {
        if let Some(board_path) = &state.board_path
            && let Some(dir) = board_path.parent()
        {
            return dir.join("console.tl").display().to_string();
        }
        "console.tl".to_owned()
    }

    fn draw_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        echo: &ConsoleEchoHandle,
        use_short: bool,
        tokens: &Tokens,
    ) {
        ui.horizontal_wrapped(|ui| {
            let filter_label = tr!(
                "console-hide-view-only",
                context: "Checkbox to hide read-only view commands in the Console panel"
            );
            ui.checkbox(&mut self.hide_view_only, filter_label);

            let copy_label = tr!(
                "console-copy",
                context: "Button to copy the Console log to the clipboard"
            );
            if ui.button(copy_label).clicked() {
                let text = echo.format_log_text(use_short, self.hide_view_only);
                ui.ctx().copy_text(text);
                state.status.set_transient(tr!(
                    "console-copied-status",
                    context: "Transient status message after copying the Console log"
                ));
            }

            let save_label = tr!(
                "console-save",
                context: "Button to save the Console log to a tl script file"
            );
            if ui.button(save_label).clicked() {
                if !self.save_bar_open {
                    self.save_path = Self::default_save_path(state);
                }
                self.save_bar_open = !self.save_bar_open;
                self.save_error = None;
            }

            let clear_label = tr!(
                "console-clear",
                context: "Button to clear the Console log"
            );
            if ui.button(clear_label).clicked() {
                echo.clear();
            }
        });

        if self.save_bar_open {
            ui.add_space(tokens.space_s);
            ui.horizontal(|ui| {
                let path_label = tr!(
                    "console-save-path-label",
                    context: "Accessible label for the save file path input in the Console panel"
                );
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.save_path)
                        .desired_width((ui.available_width() - 160.0).max(120.0))
                        .font(tokens.text_mono.clone()),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &path_label);

                let write_label = tr!(
                    "console-save-confirm",
                    context: "Button to write the Console log to the specified path"
                );
                if ui.button(write_label).clicked() {
                    let path = PathBuf::from(self.save_path.trim());
                    let text = echo.format_log_text(use_short, self.hide_view_only);
                    match std::fs::write(&path, text) {
                        Ok(()) => {
                            self.save_bar_open = false;
                            self.save_error = None;
                            let path_str = path.display().to_string();
                            state.status.set_transient(tr!(
                                "console-saved-status",
                                context: "Transient status message after saving the Console log",
                                path = path_str
                            ));
                        }
                        Err(err) => {
                            self.save_error = Some(err.to_string());
                        }
                    }
                }

                let cancel_label = tr!(
                    "console-save-cancel",
                    context: "Button to cancel saving the Console log"
                );
                if ui.button(cancel_label).clicked() {
                    self.save_bar_open = false;
                    self.save_error = None;
                }
            });
            if let Some(err) = &self.save_error {
                ui.label(
                    RichText::new(err)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_negative),
                );
            }
        }
    }
}

impl Panel for ConsolePanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        self.title = tr!("panel-console-title", context: "Title of the Console panel");
        let tokens = state.ui_tokens.clone();
        let Some(echo) = state.console_echo.clone() else {
            let msg = tr!(
                "console-unavailable",
                context: "Placeholder when no command echo log is attached"
            );
            ui.centered_and_justified(|ui| {
                let resp = ui.label(
                    RichText::new(msg.clone())
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_inactive),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &msg);
            });
            return;
        };

        let use_short = Self::use_short_names(state);
        if self.last_echo_version != echo.version()
            || self.last_hide_view_only != self.hide_view_only
            || self.last_use_short != use_short
        {
            self.rebuild_display_lines(&echo, use_short);
        }

        self.draw_toolbar(ui, state, &echo, use_short, &tokens);
        ui.separator();

        if self.display_lines.is_empty() {
            let msg = tr!(
                "console-empty",
                context: "Placeholder when the Console log has no matching entries"
            );
            ui.centered_and_justified(|ui| {
                let resp = ui.label(
                    RichText::new(msg.clone())
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_inactive),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &msg);
            });
            return;
        }

        let row_height = (tokens.text_mono.size + tokens.space_s).max(18.0);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("console_panel_scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true);
        if std::mem::take(&mut self.scroll_to_bottom) {
            scroll = scroll.vertical_scroll_offset(self.display_lines.len() as f32 * row_height);
        }
        scroll.show_rows(ui, row_height, self.display_lines.len(), |ui, range| {
                crate::a11y::record_scroll_clip(ui);
                ui.spacing_mut().item_spacing.y = 0.0;
                for idx in range {
                    let line = &self.display_lines[idx];
                    let color = match line.kind {
                        DisplayLineKind::Command => tokens.fg_text,
                        DisplayLineKind::Reply => tokens.fg_inactive,
                        DisplayLineKind::Warning => tokens.fg_neutral,
                        DisplayLineKind::Error => tokens.fg_negative,
                    };
                    let resp = ui
                        .allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), row_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&line.text)
                                            .font(tokens.text_mono.clone())
                                            .color(color),
                                    )
                                    .truncate(),
                                )
                            },
                        )
                        .inner;
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &line.text);
                }
            });
    }
}
