//! Performance page of Preferences: the graphics adapters by name with the role each has
//! (REQ_UI_298, ARCH_REND_006, UIG-093, UIG-095). The settings themselves (`gpu.compute`,
//! `gpu.render_adapter`, `gpu.compute_adapters`) come from the schema form above the list.
//!
//! Adapters are enumerated on a background thread the first time the page is shown, so the UI
//! thread never waits on the driver (UIG-107).

use std::sync::mpsc::{channel, Receiver, TryRecvError};

use egui::RichText;
use ticad_gpu::pool::{describe_adapters, AdapterDesc, Role};
use ticad_gpu::GpuPool;

use crate::tokens::Tokens;

#[derive(Debug, Default)]
enum Load {
    #[default]
    Idle,
    Loading(Receiver<Vec<AdapterDesc>>),
    Ready(Vec<AdapterDesc>),
}

/// State for the Preferences -> Performance adapter list.
#[derive(Debug, Default)]
pub struct PerformancePage {
    load: Load,
}

/// An adapter's line, translated: its name as the driver reports it, then its role. One message
/// per role, so a translation can order the sentence as it needs.
pub fn adapter_text(name: &str, role: Role) -> String {
    let name = name.to_owned();
    match role {
        Role::Render => crate::tr!(
            "prefs-gpu-adapter-render",
            context: "Adapter line: this adapter draws the window only",
            name = name
        ),
        Role::Compute => crate::tr!(
            "prefs-gpu-adapter-compute",
            context: "Adapter line: this adapter takes compute work only",
            name = name
        ),
        Role::RenderAndCompute => crate::tr!(
            "prefs-gpu-adapter-render-compute",
            context: "Adapter line: the only adapter, draws the window and computes between frames",
            name = name
        ),
        Role::Unused => crate::tr!(
            "prefs-gpu-adapter-unused",
            context: "Adapter line: this adapter is present but not used",
            name = name
        ),
    }
}

impl PerformancePage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget the adapter list; it is read again the next time the page is shown.
    pub fn refresh(&mut self) {
        self.load = Load::Idle;
    }

    /// `true` while the adapter list is being read off the UI thread, so the page does not show
    /// it yet.
    pub fn is_loading(&self) -> bool {
        matches!(self.load, Load::Loading(_))
    }

    /// The adapters once enumerated; `None` while the background read runs.
    pub fn adapters(&mut self) -> Option<&[AdapterDesc]> {
        if matches!(self.load, Load::Idle) {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let list = GpuPool::enumerate_adapters().iter().map(AdapterDesc::from_entry).collect();
                let _ = tx.send(list);
            });
            self.load = Load::Loading(rx);
        }
        if let Load::Loading(rx) = &self.load {
            match rx.try_recv() {
                Ok(list) => self.load = Load::Ready(list),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.load = Load::Ready(Vec::new()),
            }
        }
        match &self.load {
            Load::Ready(list) => Some(list),
            _ => None,
        }
    }

    /// Draw the list. `display_key` is the physical key of the adapter the window is on.
    pub fn draw(&mut self, ui: &mut egui::Ui, display_key: Option<&str>, render_pref: &str, compute_prefs: &[String], tokens: &Tokens) {
        ui.add_space(tokens.space_m);
        named_label(
            ui,
            crate::tr!("prefs-gpu-adapters-title", context: "Heading of the list of graphics adapters on the Performance page"),
            tokens.text_heading.clone(),
            tokens.fg_text,
        );
        ui.add_space(tokens.space_s);
        let Some(adapters) = self.adapters() else {
            let text = crate::tr!("prefs-gpu-adapters-loading", context: "Shown while the graphics adapters are being read");
            named_label(ui, text, tokens.text_body.clone(), tokens.fg_inactive);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        if adapters.is_empty() {
            let text = crate::tr!("prefs-gpu-adapters-none", context: "Shown when no graphics adapter was found");
            named_label(ui, text, tokens.text_body.clone(), tokens.fg_inactive);
            return;
        }
        let display = display_key.and_then(|k| adapters.iter().position(|a| a.key == k));
        for line in describe_adapters(adapters, display, render_pref, compute_prefs) {
            let text = adapter_text(&line.name, line.role);
            named_label(ui, text, tokens.text_body.clone(), tokens.fg_text);
        }
        ui.add_space(tokens.space_s);
        let note = crate::tr!(
            "prefs-gpu-restart-note",
            context: "Note under the adapter list: which adapter changes apply at once and which need a restart"
        );
        named_label(ui, note, tokens.text_body.clone(), tokens.fg_inactive);
    }
}

/// A line of text that carries its own accessible name, as the form's labels do.
fn named_label(ui: &mut egui::Ui, text: String, font: egui::FontId, colour: egui::Color32) {
    let response = ui.label(RichText::new(&text).font(font).color(colour));
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}
