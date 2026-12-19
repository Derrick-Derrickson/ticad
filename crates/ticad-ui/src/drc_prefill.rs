//! Prompt to refill out-of-date copper zones before running DRC
//! (T2.147, REQ_RUL_102, ARCH_UI_017, ARCH_ZONE_001, UIG-004, UIG-090, UIG-092).

use ticad_edit::commands::check::PREF_DRC_ALWAYS_REFILL;
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_engine::command::{Params, Value};

use crate::a11y;
use crate::app::ShellState;
use crate::tokens::Tokens;

/// User decision from the DRC pre-fill confirmation dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrcPrefillAction {
    RefillAndRun,
    RunAnyway,
    Cancel,
}

/// Modal decision dialog shown when running DRC from the GUI while zones are out of date.
#[derive(Debug, Default)]
pub struct DrcPrefillDialog {
    open: bool,
    stale_count: usize,
    pending_params: Params,
    from_hotkey: bool,
    always_refill: bool,
}

impl DrcPrefillDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open the prompt for a pending `check.drc` invocation with `stale_count` out-of-date zones.
    pub fn open(&mut self, stale_count: usize, params: Params, from_hotkey: bool) {
        self.open = true;
        self.stale_count = stale_count;
        self.pending_params = params;
        self.from_hotkey = from_hotkey;
        self.always_refill = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.stale_count = 0;
        self.pending_params = Params::new();
        self.from_hotkey = false;
        self.always_refill = false;
    }

    /// Whether the user preference to always refill zones before DRC without prompting is enabled.
    pub fn always_refill_enabled(prefs: Option<&PrefsHandle>) -> bool {
        prefs
            .and_then(|p| p.get(PREF_DRC_ALWAYS_REFILL))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Draw the modal dialog if open and return the chosen action, if any.
    pub fn draw_window(&mut self, ctx: &egui::Context, tokens: &Tokens) -> Option<DrcPrefillAction> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let title = crate::tr!(
            "drc-prefill-title",
            context: "Title of the prompt to refill out-of-date zones before running DRC"
        );
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(crate::tr!(
                        "drc-prefill-body",
                        context: "Body text asking whether to refill out-of-date zones before DRC",
                        count = self.stale_count
                    ))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_text),
                );
                ui.add_space(tokens.space_s);
                let always_lbl = crate::tr!(
                    "drc-prefill-always",
                    context: "Checkbox to always refill out-of-date zones before DRC"
                );
                let cb = ui.checkbox(&mut self.always_refill, &always_lbl);
                a11y::label_response(&cb, egui::accesskit::Role::CheckBox, always_lbl);
                ui.add_space(tokens.space_m);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let refill_lbl = crate::tr!(
                            "drc-prefill-refill-and-run",
                            context: "Action button to refill out-of-date zones and then run DRC"
                        );
                        let refill_btn = ui.button(&refill_lbl);
                        a11y::label_response(&refill_btn, egui::accesskit::Role::Button, refill_lbl);
                        if refill_btn.clicked() {
                            action = Some(DrcPrefillAction::RefillAndRun);
                        }

                        let anyway_lbl = crate::tr!(
                            "drc-prefill-run-anyway",
                            context: "Action button to run DRC without refilling out-of-date zones"
                        );
                        let anyway_btn = ui.button(&anyway_lbl);
                        a11y::label_response(&anyway_btn, egui::accesskit::Role::Button, anyway_lbl);
                        if anyway_btn.clicked() {
                            action = Some(DrcPrefillAction::RunAnyway);
                        }

                        let cancel_lbl = crate::tr!(
                            "drc-prefill-cancel",
                            context: "Cancel button in DRC zone refill prompt"
                        );
                        let cancel_btn = ui.button(&cancel_lbl);
                        a11y::label_response(&cancel_btn, egui::accesskit::Role::Button, cancel_lbl);
                        if cancel_btn.clicked() {
                            action = Some(DrcPrefillAction::Cancel);
                        }
                    });
                });
            });

        if action.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = Some(DrcPrefillAction::Cancel);
        }
        action
    }
}

/// Draw the DRC pre-fill dialog for `state` and dispatch the chosen action.
pub fn draw(state: &mut ShellState, ctx: &egui::Context) {
    let tokens = state.ui_tokens.clone();
    let Some(action) = state.drc_prefill.draw_window(ctx, &tokens) else {
        return;
    };
    let params = std::mem::take(&mut state.drc_prefill.pending_params);
    let from_hotkey = state.drc_prefill.from_hotkey;
    let always = state.drc_prefill.always_refill;
    state.drc_prefill.close();

    match action {
        DrcPrefillAction::RefillAndRun => {
            if always && let Some(ph) = &state.prefs_handle {
                let _ = ph.set(PREF_DRC_ALWAYS_REFILL, PrefValue::Bool(true));
            }
            let params = params.with("refill", Value::Bool(true));
            if from_hotkey {
                state.send_command_from_hotkey("check.drc", params);
            } else {
                state.send_command("check.drc", params);
            }
        }
        DrcPrefillAction::RunAnyway => {
            let params = params.with("refill", Value::Bool(false));
            if from_hotkey {
                state.send_command_from_hotkey("check.drc", params);
            } else {
                state.send_command("check.drc", params);
            }
        }
        DrcPrefillAction::Cancel => {}
    }
}
