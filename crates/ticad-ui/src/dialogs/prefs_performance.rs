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

/// The role text of an adapter, translated.
pub fn role_text(role: Role) -> String {
    match role {
        Role::Render => crate::tr!("prefs-gpu-role-render", context: "Adapter role: draws the window only"),
        Role::Compute => crate::tr!("prefs-gpu-role-compute", context: "Adapter role: takes compute work only"),
        Role::RenderAndCompute => crate::tr!(
            "prefs-gpu-role-render-compute",
            context: "Adapter role: the only adapter, draws the window and computes between frames"
        ),
        Role::Unused => crate::tr!("prefs-gpu-role-unused", context: "Adapter role: present but not used"),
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
        ui.label(
            RichText::new(crate::tr!("prefs-gpu-adapters-title", context: "Heading of the list of graphics adapters on the Performance page"))
                .font(tokens.text_heading.clone())
                .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);
        let Some(adapters) = self.adapters() else {
            ui.label(
                RichText::new(crate::tr!("prefs-gpu-adapters-loading", context: "Shown while the graphics adapters are being read"))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        if adapters.is_empty() {
            ui.label(
                RichText::new(crate::tr!("prefs-gpu-adapters-none", context: "Shown when no graphics adapter was found"))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            return;
        }
        let display = display_key.and_then(|k| adapters.iter().position(|a| a.key == k));
        for line in describe_adapters(adapters, display, render_pref, compute_prefs) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&line.name).font(tokens.text_body.clone()).color(tokens.fg_text));
                ui.label(RichText::new(role_text(line.role)).font(tokens.text_body.clone()).color(tokens.fg_inactive));
            });
        }
        ui.add_space(tokens.space_s);
        ui.label(
            RichText::new(crate::tr!(
                "prefs-gpu-restart-note",
                context: "Note under the adapter list: which adapter changes apply at once and which need a restart"
            ))
            .font(tokens.text_body.clone())
            .color(tokens.fg_inactive),
        );
    }
}
