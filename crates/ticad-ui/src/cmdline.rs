//! Single-line monospace command line below the bottom dock
//! (T2.139, REQ_UI_199, REQ_UI_279, ARCH_UI_014, ARCH_API_002, UIG-014, UIG-082, UIG-083).

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::text::{CCursor, CCursorRange};
use ticad_dsl::Tl;
use ticad_edit::console_echo::ConsoleEchoRecord;
use ticad_edit::Registry;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::invocation::{with_origin, Origin};
use ticad_engine::Reply;

use crate::app::ShellState;
use crate::tr;

const MAX_HISTORY: usize = 200;
/// Persistent egui/AccessKit widget ID for the main-window command line input.
pub(crate) fn cmdline_input_id() -> egui::Id {
    egui::Id::NULL.with("cmdline_input")
}

#[derive(Clone, Debug)]
struct CompletionState {
    prefix_start: usize,
    matches: Vec<String>,
    index: usize,
}

/// Persistent state for the main-window command line.
#[derive(Clone, Debug, Default)]
pub struct CommandLineState {
    buffer: String,
    history: Vec<String>,
    history_index: Option<usize>,
    draft: String,
    inline_error: Option<String>,
    completion: Option<CompletionState>,
    move_cursor_to_end: bool,
}

impl CommandLineState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    pub fn set_buffer(&mut self, text: impl Into<String>) {
        self.buffer = text.into();
        self.completion = None;
        self.history_index = None;
        self.move_cursor_to_end = true;
    }

    pub fn inline_error(&self) -> Option<&str> {
        self.inline_error.as_deref()
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.inline_error = Some(msg.into());
    }

    pub fn clear_error(&mut self) {
        self.inline_error = None;
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    fn push_history(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.history.last().is_some_and(|last| last == trimmed) {
            self.history_index = None;
            self.draft.clear();
            return;
        }
        self.history.push(trimmed.to_owned());
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(..excess);
        }
        self.history_index = None;
        self.draft.clear();
    }

    fn history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_index {
            None => {
                self.draft = self.buffer.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(idx) => idx - 1,
        };
        self.history_index = Some(next_idx);
        self.buffer = self.history[next_idx].clone();
        self.completion = None;
        self.move_cursor_to_end = true;
    }

    fn history_down(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 < self.history.len() {
            let next_idx = idx + 1;
            self.history_index = Some(next_idx);
            self.buffer = self.history[next_idx].clone();
        } else {
            self.history_index = None;
            self.buffer = std::mem::take(&mut self.draft);
        }
        self.completion = None;
        self.move_cursor_to_end = true;
    }
}

struct TlParseAdapter {
    dispatcher: Option<Arc<dyn Dispatch>>,
    captured: Option<(String, Params)>,
}

impl Tl for TlParseAdapter {
    fn tl_invoke(&mut self, id: &str, params: Params) -> Reply {
        self.captured = Some((id.to_owned(), params));
        Reply::text("")
    }

    fn tl_registry(&mut self) -> Option<Arc<dyn Dispatch>> {
        self.dispatcher.clone()
    }

    fn tl_rev_path(&mut self) -> Option<(u64, String)> {
        None
    }

    fn tl_board_text(&mut self) -> Option<String> {
        None
    }
}

/// Draw the single-line monospace command line and inline error area (UIG-014, UIG-082, UIG-083).
pub fn show(ui: &mut egui::Ui, state: &mut ShellState) {
    let tokens = state.ui_tokens.clone();
    let id = cmdline_input_id();
    let has_focus = ui.ctx().memory(|m| m.has_focus(id));

    let tab_completion_active = wants_tab(state);
    let mut tab_pressed = false;
    let mut up_pressed = false;
    let mut down_pressed = false;
    let mut esc_pressed = false;
    let mut enter_pressed = false;
    if has_focus {
        ui.ctx().memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: tab_completion_active,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        ui.input_mut(|i| {
            tab_pressed =
                tab_completion_active && i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
            up_pressed = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            down_pressed = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            esc_pressed = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            enter_pressed = i.key_pressed(egui::Key::Enter);
        });
    }

    if esc_pressed {
        state.cmdline.clear_error();
        state.cmdline.completion = None;
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
    } else if up_pressed {
        state.cmdline.history_up();
    } else if down_pressed {
        state.cmdline.history_down();
    } else if tab_pressed {
        apply_tab_completion(state);
    }

    let hint = tr!(
        "cmdline-hint",
        context: "Placeholder hint in the main-window command line"
    );
    let a11y_label = tr!(
        "region-command-line",
        context: "Accessible name for the command line"
    );

    let prompt = tr!(
        "cmdline-prompt",
        context: "Prompt prefix in the main-window command line"
    );
    let mut submitted = false;
    // One 24 px row: still a full hit target (UIG-032), and the bar's height comes out of the
    // canvas, which must keep at least 60 % of the default layout.
    ui.spacing_mut().interact_size.y = 24.0;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(prompt)
                .font(tokens.text_mono.clone())
                .color(tokens.fg_inactive),
        );
        let edit = egui::TextEdit::singleline(&mut state.cmdline.buffer)
            .id(id)
            .font(tokens.text_mono.clone())
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(4, 0))
            .frame(egui::Frame::NONE);
        let output = edit.show(ui);
        crate::a11y::label_response(&output.response, egui::accesskit::Role::TextInput, a11y_label);

        if output.response.changed() {
            state.cmdline.completion = None;
            state.cmdline.history_index = None;
            state.cmdline.inline_error = None;
        }

        if state.cmdline.move_cursor_to_end {
            state.cmdline.move_cursor_to_end = false;
            let len = state.cmdline.buffer.chars().count();
            let mut te_state = output.state;
            te_state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(len))));
            te_state.store(ui.ctx(), id);
        }

        if output.response.has_focus() {
            if output.response.gained_focus() {
                ui.ctx().request_repaint();
            }
            let lock_tab = wants_tab(state);
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        tab: lock_tab,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        if tab_pressed || up_pressed || down_pressed {
            output.response.request_focus();
        }
        if has_focus && enter_pressed {
            submitted = true;
            output.response.request_focus();
        }
    });

    if submitted {
        submit_current_line(state);
    }

    if let Some(err) = state.cmdline.inline_error.clone() {
        ui.label(
            egui::RichText::new(err)
                .font(tokens.text_small)
                .color(tokens.fg_negative),
        );
    }
}

fn set_and_echo_error(state: &mut ShellState, raw: &str, err: impl Into<String>) {
    let err = err.into();
    state.cmdline.set_error(err.clone());
    if let Some(echo) = &state.console_echo {
        echo.record(ConsoleEchoRecord {
            command_id: String::new(),
            long_line: raw.to_owned(),
            short_line: None,
            read_only: false,
            reply_text: err,
            warning: None,
            is_error: true,
        });
    }
}

fn submit_current_line(state: &mut ShellState) {
    let raw = state.cmdline.buffer.trim().to_owned();
    if raw.is_empty() {
        state.cmdline.clear_error();
        return;
    }

    // While a tool is active, typed coordinates feed the tool's next pick point (UIG-083).
    if state.editor.active_tool().is_some()
        && ticad_edit::coord::parse_coord(&raw, state.editor.display_unit()).is_ok()
    {
        let Some(snap) = state.snapshot.clone() else {
            set_and_echo_error(
                state,
                &raw,
                tr!(
                    "cmdline-no-board",
                    context: "Command line error when entering a coordinate with no open board"
                ),
            );
            return;
        };
        let display = crate::status_fields::coord_display_for_state(state);
        match state.editor.submit_typed_coord(&raw, &display, &snap) {
            Ok((_pt, step)) => {
                state.cmdline.push_history(&raw);
                state.cmdline.buffer.clear();
                state.cmdline.completion = None;
                state.cmdline.clear_error();
                for cmd in step.commands {
                    state.send_command(&cmd.id, cmd.params);
                }
            }
            Err(err) => {
                set_and_echo_error(state, &raw, err);
            }
        }
        return;
    }

    state.cmdline.push_history(&raw);
    state.cmdline.buffer.clear();
    state.cmdline.completion = None;

    let mut adapter = TlParseAdapter {
        dispatcher: state.handle.dispatcher(),
        captured: None,
    };
    match ticad_dsl::exec_line(&mut adapter, &raw) {
        None => {
            state.cmdline.clear_error();
        }
        Some(res) => {
            if let Some((id, params)) = adapter.captured {
                state.cmdline.clear_error();
                with_origin(Origin::Tl, || state.send_command_from_cmdline(&id, params));
            } else if res.reply.is_error {
                set_and_echo_error(state, &raw, res.reply.text);
            } else {
                state.cmdline.clear_error();
            }
        }
    }
}

pub(crate) fn wants_tab(state: &ShellState) -> bool {
    if state.cmdline.buffer.trim().is_empty() {
        return false;
    }
    if state
        .cmdline
        .completion
        .as_ref()
        .is_some_and(|c| !c.matches.is_empty())
    {
        return true;
    }
    let (_prefix_start, token, is_first_token) = split_last_token(&state.cmdline.buffer);
    !collect_completions(state, token, is_first_token).is_empty()
}

fn apply_tab_completion(state: &mut ShellState) {
    if let Some(comp) = &mut state.cmdline.completion
        && !comp.matches.is_empty()
    {
        comp.index = (comp.index + 1) % comp.matches.len();
        let choice = comp.matches[comp.index].clone();
        let prefix_start = comp.prefix_start.min(state.cmdline.buffer.len());
        state.cmdline.buffer.truncate(prefix_start);
        state.cmdline.buffer.push_str(&choice);
        state.cmdline.move_cursor_to_end = true;
        return;
    }

    let line = state.cmdline.buffer.clone();
    let (prefix_start, token, is_first_token) = split_last_token(&line);
    let matches = collect_completions(state, token, is_first_token);
    if matches.is_empty() {
        return;
    }
    let choice = matches[0].clone();
    state.cmdline.buffer.truncate(prefix_start);
    state.cmdline.buffer.push_str(&choice);
    state.cmdline.move_cursor_to_end = true;
    state.cmdline.completion = Some(CompletionState {
        prefix_start,
        matches,
        index: 0,
    });
}

fn split_last_token(line: &str) -> (usize, &str, bool) {
    let trimmed_end = line.trim_end();
    if trimmed_end.len() < line.len() {
        // Trailing whitespace: completing a fresh argument token unless line is only spaces.
        return (line.len(), "", trimmed_end.is_empty());
    }
    match line.rfind(char::is_whitespace) {
        Some(idx) => {
            let start = idx + line[idx..].chars().next().map_or(1, char::len_utf8);
            let before = line[..idx].trim();
            (start, &line[start..], before.is_empty())
        }
        None => (0, line, true),
    }
}

fn collect_completions(state: &ShellState, token: &str, is_first_token: bool) -> Vec<String> {
    let mut candidates = BTreeSet::new();

    if is_first_token {
        if let Some(disp) = state.handle.dispatcher()
            && let Some(reg) = disp.as_any().downcast_ref::<Registry>()
        {
            for spec in reg.iter() {
                candidates.insert(spec.id.clone());
                for alias in &spec.aliases {
                    candidates.insert(alias.clone());
                }
                if let Some(short) = &spec.tl_short {
                    candidates.insert(short.clone());
                }
            }
        }
        for sf in ticad_dsl::short::SHORT_FORMS {
            candidates.insert(sf.word.to_owned());
        }
        return filter_prefix(candidates, token);
    }

    let (key_prefix, val_prefix) = match token.split_once('=') {
        Some((k, v)) => (Some(k), v),
        None => (None, token),
    };

    if let Some(snap) = &state.snapshot {
        for layer in &snap.board.layers {
            let name = layer.name();
            if !name.is_empty() {
                candidates.insert(name.to_owned());
            }
        }
        for net in snap.board.nets.iter() {
            if !net.is_empty() {
                candidates.insert(net.clone());
            }
        }
        for fp in snap.board.footprints.iter() {
            if !fp.reference.is_empty() {
                candidates.insert(fp.reference.clone());
            }
        }
    }

    let mut out = filter_prefix(candidates, val_prefix);
    if let Some(k) = key_prefix {
        for item in &mut out {
            *item = format!("{k}={item}");
        }
    }
    out
}

fn filter_prefix(candidates: BTreeSet<String>, prefix: &str) -> Vec<String> {
    let prefix_lower = prefix.to_ascii_lowercase();
    let mut exact = Vec::new();
    let mut case_insensitive = Vec::new();
    for c in candidates {
        if c.starts_with(prefix) {
            exact.push(c);
        } else if c.to_ascii_lowercase().starts_with(&prefix_lower) {
            case_insensitive.push(c);
        }
    }
    exact.extend(case_insensitive);
    exact
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_navigation_preserves_draft() {
        let mut st = CommandLineState::new();
        st.push_history("view.fit");
        st.push_history("view.toggle_units");
        st.set_buffer("in_progress");

        st.history_up();
        assert_eq!(st.buffer(), "view.toggle_units");
        st.history_up();
        assert_eq!(st.buffer(), "view.fit");
        st.history_up();
        assert_eq!(st.buffer(), "view.fit");

        st.history_down();
        assert_eq!(st.buffer(), "view.toggle_units");
        st.history_down();
        assert_eq!(st.buffer(), "in_progress");
    }

    #[test]
    fn split_last_token_handles_first_and_args() {
        assert_eq!(split_last_token("view.f"), (0, "view.f", true));
        assert_eq!(split_last_token("place.move U"), (11, "U", false));
        assert_eq!(split_last_token("place.move "), (11, "", false));
    }

    #[test]
    fn filter_prefix_prefers_exact_case_then_insensitive() {
        let set: BTreeSet<String> = ["f.cu", "F.Cu", "B.Cu"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(filter_prefix(set, "F."), vec!["F.Cu", "f.cu"]);
    }
}
