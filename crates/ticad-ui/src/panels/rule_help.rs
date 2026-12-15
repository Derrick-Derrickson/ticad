//! Rule Help panel: the reference entry for a rule kind, object property or expression function
//! (T3.041, REQ_RUL_024, ARCH_UI_016, ARCH_RULE_002).
//!
//! The entries come from [`ticad_rules::docs`], the same table `rule.help` prints. The panel shows
//! the entry for the word under the text cursor of the last rule editor that reported its
//! cursor with [`follow_editor`] (the Query Builder's expression does), or for a topic typed into
//! its own field.

use egui::{Context, Id, RichText, TextEdit, Ui};
use ticad_rules::docs::{self, Entry};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show rule_help` (UIG-021).
pub const PANEL_ID: &str = "rule_help";

fn cursor_entry_id() -> Id {
    Id::unique("ticad_rule_help_cursor_entry")
}

/// The entry for the word under the cursor at character `cursor` of a rule editor's `text`,
/// kept for the Rule Help panel. A cursor off any documented word keeps the last entry, so the
/// help does not flicker while the user types between words.
pub fn publish_cursor(ctx: &Context, text: &str, cursor: usize) {
    if let Some(e) = docs::help_at(text, cursor) {
        ctx.data_mut(|d| d.insert_temp(cursor_entry_id(), e));
    }
}

/// Report the text cursor of the rule editor `field` (a text field showing `text`) to the Rule
/// Help panel, when the field has focus. Call it after the field is drawn.
pub fn follow_editor(ui: &Ui, field: &egui::Response, text: &str) {
    if !field.has_focus() {
        return;
    }
    let cursor = TextEdit::load_state(ui.ctx(), field.id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0);
    if let Some(c) = cursor {
        publish_cursor(ui.ctx(), text, c);
    }
}

/// The entry the last rule editor's cursor is on.
pub fn cursor_entry(ctx: &Context) -> Option<Entry> {
    ctx.data(|d| d.get_temp::<Entry>(cursor_entry_id()))
}

pub struct RuleHelpPanel {
    topic: String,
}

impl Default for RuleHelpPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl RuleHelpPanel {
    pub fn new() -> Self {
        Self { topic: String::new() }
    }

    /// Default placement: hidden on the trailing dock edge until opened.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Rule Help panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Show the entries for `topic` instead of following the editor (empty to follow it again).
    pub fn set_topic(&mut self, topic: &str) {
        self.topic = topic.to_owned();
    }

    /// The entries the panel shows: those for the typed topic, else the one under the last rule
    /// editor's cursor.
    pub fn shown(&self, ctx: &Context) -> Vec<Entry> {
        if !self.topic.trim().is_empty() {
            return docs::lookup(&self.topic);
        }
        cursor_entry(ctx).into_iter().collect()
    }
}

impl Panel for RuleHelpPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-rule-help-title", context: "Title of the Rule Help panel")
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let label = tr!("rule-help-topic", context: "Rule help panel: label of the field for a rule kind, property or function");
        ui.horizontal(|ui| {
            ui.label(&label);
            let resp = ui.add(
                TextEdit::singleline(&mut self.topic)
                    .hint_text(tr!("rule-help-topic-hint", context: "Rule help panel: placeholder of the topic field"))
                    .desired_width(f32::INFINITY),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &label);
        });
        ui.add_space(tokens.space_s);
        let shown = self.shown(ui.ctx());
        if shown.is_empty() {
            let msg = if self.topic.trim().is_empty() {
                tr!("rule-help-empty", context: "Rule help panel: shown before the cursor is on a documented word")
            } else {
                tr!("rule-help-not-found", context: "Rule help panel: the typed topic is not a rule kind, property or function")
            };
            ui.label(RichText::new(msg).font(tokens.text_body.clone()).color(tokens.fg_inactive));
            return;
        }
        for e in &shown {
            entry_ui(ui, &tokens, e);
            ui.add_space(tokens.space_m);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// One entry: the name and what it is, the summary, then syntax, units and example.
fn entry_ui(ui: &mut Ui, tokens: &Tokens, e: &Entry) {
    let topic = match e.topic {
        docs::Topic::RuleKind => tr!("rule-help-kind", context: "Rule help panel: the entry is a rule kind"),
        docs::Topic::Property => tr!("rule-help-property", context: "Rule help panel: the entry is an object property"),
        docs::Topic::Function => tr!("rule-help-function", context: "Rule help panel: the entry is an expression function"),
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(&e.name).strong().monospace());
        ui.label(RichText::new(topic).color(tokens.fg_inactive));
    });
    ui.add(egui::Label::new(&e.summary).wrap());
    egui::Grid::new(("rule_help_entry", &e.name, e.topic as u8)).num_columns(2).spacing([tokens.space_m, tokens.space_s]).show(ui, |ui| {
        ui.label(tr!("rule-help-syntax", context: "Rule help panel: form label of the syntax"));
        ui.add(egui::Label::new(RichText::new(&e.signature).monospace()).selectable(true));
        ui.end_row();
        ui.label(tr!("rule-help-units", context: "Rule help panel: form label of the units"));
        ui.add(egui::Label::new(&e.units).selectable(true));
        ui.end_row();
        ui.label(tr!("rule-help-example", context: "Rule help panel: form label of the example"));
        ui.add(egui::Label::new(RichText::new(&e.example).monospace()).selectable(true));
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // req: REQ_RUL_024
    #[test]
    fn panel_follows_the_editor_cursor_until_a_topic_is_typed() {
        let ctx = Context::default();
        let mut panel = RuleHelpPanel::new();
        assert!(panel.shown(&ctx).is_empty());
        let text = "A.NetClass == 'Power' && A.isPlated()";
        publish_cursor(&ctx, text, 4);
        assert_eq!(panel.shown(&ctx)[0].name, "NetClass");
        // Off a documented word, the last entry stays.
        publish_cursor(&ctx, text, text.find("'Power'").unwrap() - 2);
        assert_eq!(panel.shown(&ctx)[0].name, "NetClass");
        publish_cursor(&ctx, text, text.find("isPlated").unwrap() + 3);
        assert_eq!(panel.shown(&ctx)[0].name, "isPlated");
        // A typed topic wins over the editor; clearing it follows the editor again.
        panel.set_topic("track_width");
        assert_eq!(panel.shown(&ctx)[0].name, "track_width");
        panel.set_topic("");
        assert_eq!(panel.shown(&ctx)[0].name, "isPlated");
    }
}
