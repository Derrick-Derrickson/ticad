//! Board view arrangement: tabs, side-by-side or stacked tiles, and detached top-level
//! windows via egui viewports (T2.137, REQ_UI_193, ARCH_UI_002).

use std::collections::{BTreeMap, HashMap};

use ticad_render::View;

use crate::app::{CanvasDrawState, ShellState};
use crate::documents::{DocumentId, Documents};

/// Arrangement mode for board views inside the main window's canvas area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewArrangement {
    /// One active board view shown at a time with a tab bar above (when >1 board is open).
    #[default]
    Tabs,
    /// Attached board views tiled side by side (left to right).
    TileHorizontal,
    /// Attached board views stacked vertically (top to bottom).
    TileVertical,
}

/// State of a board view detached into its own egui viewport (top-level native window).
#[derive(Clone, Debug, PartialEq)]
pub struct DetachedView {
    pub doc_id: DocumentId,
    pub title: String,
    pub viewport_id: egui::ViewportId,
    pub position: Option<egui::Pos2>,
    pub size: egui::Vec2,
}

/// Draw request produced for a non-active visible board view so `Core` renders its canvas texture.
pub(crate) struct ExtraCanvasDraw {
    pub doc_id: DocumentId,
    pub want_canvas: Option<(u32, u32)>,
    pub view_for_draw: Option<CanvasDrawState>,
    pub view_changed: bool,
}

/// Output produced while rendering tiled or detached board views for a frame.
#[derive(Default)]
pub(crate) struct ArrangeFrameOutput {
    pub focus_doc: Option<DocumentId>,
    pub focus_canvas_id: Option<egui::Id>,
    pub extra_draws: Vec<ExtraCanvasDraw>,
}

/// Manages board view arrangement (tabs, horizontal/vertical tiles, and detached viewports).
#[derive(Default)]
pub struct ViewArranger {
    arrangement: ViewArrangement,
    detached: BTreeMap<DocumentId, DetachedView>,
    last_detached_pos: HashMap<DocumentId, egui::Pos2>,
    tile_rects: HashMap<DocumentId, egui::Rect>,
    detached_canvas_ids: HashMap<DocumentId, egui::Id>,
    last_attached_doc: Option<DocumentId>,
    pending_focus: Option<DocumentId>,
    pending_close_detached: Vec<DocumentId>,
}

impl ViewArranger {
    /// Create a new view arranger in the default [`ViewArrangement::Tabs`] mode.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current arrangement of board views in the main window.
    pub fn arrangement(&self) -> ViewArrangement {
        self.arrangement
    }

    /// Switch to tabbed arrangement and return any detached views to the main window.
    pub fn set_tabs(&mut self) {
        self.arrangement = ViewArrangement::Tabs;
        self.detached.clear();
        self.pending_close_detached.clear();
    }

    /// Switch to tiled arrangement (`horizontal = true` for side by side, `false` for stacked).
    pub fn set_tile(&mut self, horizontal: bool) {
        self.arrangement = if horizontal {
            ViewArrangement::TileHorizontal
        } else {
            ViewArrangement::TileVertical
        };
    }

    /// Detach `doc_id` into its own top-level viewport window.
    pub fn detach(
        &mut self,
        doc_id: DocumentId,
        title: String,
        position: Option<egui::Pos2>,
    ) -> egui::ViewportId {
        let viewport_id = egui::ViewportId::from_hash_of(("ticad_detached_view", doc_id));
        let pos = position.or_else(|| self.last_detached_pos.get(&doc_id).copied());
        self.detached.insert(
            doc_id,
            DetachedView {
                doc_id,
                title,
                viewport_id,
                position: pos,
                size: egui::vec2(900.0, 650.0),
            },
        );
        self.pending_focus = Some(doc_id);
        viewport_id
    }

    /// Return a detached board view to the main window. Returns `true` if it was detached.
    pub fn reattach(&mut self, doc_id: DocumentId) -> bool {
        self.detached_canvas_ids.remove(&doc_id);
        self.detached.remove(&doc_id).is_some()
    }

    /// Returns `true` if `doc_id` is currently detached in its own window.
    pub fn is_detached(&self, doc_id: DocumentId) -> bool {
        self.detached.contains_key(&doc_id)
    }

    /// Metadata for a detached board view, if detached.
    pub fn detached_view(&self, doc_id: DocumentId) -> Option<&DetachedView> {
        self.detached.get(&doc_id)
    }

    /// All currently detached board views.
    pub fn detached_views(&self) -> impl Iterator<Item = &DetachedView> {
        self.detached.values()
    }

    /// Set the screen position of a detached window (e.g., to place it on another monitor).
    pub fn set_detached_position(&mut self, doc_id: DocumentId, pos: egui::Pos2) {
        self.last_detached_pos.insert(doc_id, pos);
        if let Some(entry) = self.detached.get_mut(&doc_id) {
            entry.position = Some(pos);
        }
    }

    /// Simulate or request closing a detached window so the view returns to the main window.
    pub fn request_close_detached(&mut self, doc_id: DocumentId) {
        if self.detached.contains_key(&doc_id) && !self.pending_close_detached.contains(&doc_id) {
            self.pending_close_detached.push(doc_id);
        }
    }

    /// Last rendered canvas rect for `doc_id` in tiled mode.
    pub fn tile_rect(&self, doc_id: DocumentId) -> Option<egui::Rect> {
        self.tile_rects.get(&doc_id).copied()
    }

    /// Prune detached/tile state for documents that have been closed and refresh detached titles.
    pub fn sync_documents(&mut self, documents: &Documents) {
        let open_ids: Vec<DocumentId> = documents.slots().iter().map(|s| s.id).collect();
        self.detached.retain(|id, _| open_ids.contains(id));
        self.tile_rects.retain(|id, _| open_ids.contains(id));
        self.detached_canvas_ids
            .retain(|id, _| open_ids.contains(id));
        if let Some(id) = self.last_attached_doc
            && !open_ids.contains(&id)
        {
            self.last_attached_doc = None;
        }
        for (idx, slot) in documents.slots().iter().enumerate() {
            if let Some(dv) = self.detached.get_mut(&slot.id) {
                dv.title = format!(
                    "{} — {}",
                    documents.display_label(idx),
                    crate::tr!("app-title", context: "Main window title")
                );
            }
        }
    }

    /// Indices of documents that are attached to the main window (not detached).
    pub fn attached_indices(&self, documents: &Documents) -> Vec<usize> {
        documents
            .slots()
            .iter()
            .enumerate()
            .filter(|(_, s)| !self.detached.contains_key(&s.id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Draw the main window's canvas area when views are tiled or all views are detached.
    /// Returns `true` if `view_arranger` handled drawing the canvas area; returns `false` to
    /// fall back to the standard single-canvas / tabbed path.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_tiled_or_detached_placeholder(
        &mut self,
        ui: &mut egui::Ui,
        active_state: &mut ShellState,
        documents: &mut Documents,
        active_tex: Option<(egui::TextureId, (u32, u32))>,
        extra_textures: &HashMap<DocumentId, (egui::TextureId, (u32, u32))>,
        active_want_canvas: &mut Option<(u32, u32)>,
        active_view_for_draw: &mut Option<(View, ticad_render::CompositeParams, u64)>,
        active_view_changed: &mut bool,
        active_canvas_rect: &mut Option<egui::Rect>,
        active_canvas_id: &mut Option<egui::Id>,
        out: &mut ArrangeFrameOutput,
    ) -> bool {
        self.tile_rects.clear();
        if documents.is_empty() {
            return false;
        }
        let active_idx = documents.active_index();
        let attached = self.attached_indices(documents);
        if attached.is_empty() {
            let rect = ui.available_rect_before_wrap();
            ui.painter()
                .rect_filled(rect, 0.0, active_state.ui_tokens.bg_view);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(crate::tr!(
                            "view-all-detached",
                            context: "Message when all board views are detached to separate windows"
                        ));
                        ui.add_space(8.0);
                        if ui
                            .button(crate::tr!(
                                "view-reattach-all",
                                context: "Button to return all detached board views to main window"
                            ))
                            .clicked()
                        {
                            self.set_tabs();
                        }
                    });
                });
            });
            *active_canvas_rect = Some(rect);
            return true;
        }

        let active_attached = active_idx.is_some_and(|i| attached.contains(&i));
        if active_attached {
            self.last_attached_doc = active_idx.map(|i| documents.slots()[i].id);
        }

        if self.arrangement == ViewArrangement::Tabs || attached.len() < 2 {
            if active_attached {
                return false;
            }
            let doc_idx = self
                .last_attached_doc
                .and_then(|id| {
                    attached
                        .iter()
                        .copied()
                        .find(|&i| documents.slots()[i].id == id)
                })
                .unwrap_or_else(|| *attached.last().expect("attached is non-empty"));
            let doc_id = documents.slots()[doc_idx].id;
            let tex = extra_textures.get(&doc_id).copied();
            let mut dummy_overlay = None;
            if let Some(slot_state) = documents.slots_mut()[doc_idx].state.as_mut() {
                let c = crate::canvas::canvas_ui(ui, slot_state, tex, &mut dummy_overlay);
                if c.response.clicked() {
                    c.response.request_focus();
                }
                *active_canvas_rect = Some(c.rect);
                *active_canvas_id = Some(c.response.id);
                self.tile_rects.insert(doc_id, c.rect);
                if c.response.clicked()
                    || (c.response.gained_focus()
                        && ui.ctx().input(|i| i.viewport().focused != Some(false)))
                {
                    out.focus_doc = Some(doc_id);
                    out.focus_canvas_id = Some(c.response.id);
                }
                out.extra_draws.push(ExtraCanvasDraw {
                    doc_id,
                    want_canvas: c.want_px,
                    view_for_draw: to_draw_state(&c),
                    view_changed: c.view_changed,
                });
                return true;
            }
            return false;
        }

        let area = ui.available_rect_before_wrap();
        let n = attached.len() as f32;
        let gap = 4.0_f32;
        let total_gap = gap * (attached.len().saturating_sub(1) as f32);
        let horizontal = self.arrangement == ViewArrangement::TileHorizontal;

        for (tile_i, &doc_idx) in attached.iter().enumerate() {
            let tile_rect = if horizontal {
                let w = ((area.width() - total_gap) / n).max(32.0);
                let x0 = area.min.x + tile_i as f32 * (w + gap);
                egui::Rect::from_min_size(egui::pos2(x0, area.min.y), egui::vec2(w, area.height()))
            } else {
                let h = ((area.height() - total_gap) / n).max(32.0);
                let y0 = area.min.y + tile_i as f32 * (h + gap);
                egui::Rect::from_min_size(egui::pos2(area.min.x, y0), egui::vec2(area.width(), h))
            };

            let doc_id = documents.slots()[doc_idx].id;
            let title = documents.display_label(doc_idx);
            let is_active = active_idx == Some(doc_idx);
            let tokens = active_state.ui_tokens.clone();

            ui.scope_builder(egui::UiBuilder::new().max_rect(tile_rect), |ui| {
                ui.push_id(("ticad_board_tile", doc_id), |ui| {
                    let header_h = 22.0_f32;
                    let (header_rect, body_rect) = tile_rect.split_top_bottom_at_y(
                        (tile_rect.min.y + header_h).min(tile_rect.max.y),
                    );
                    let header_fill = if is_active {
                        tokens.bg_window
                    } else {
                        tokens.bg_window_alt
                    };
                    ui.painter().rect_filled(header_rect, 0.0, header_fill);
                    let header_resp = ui.scope_builder(
                        egui::UiBuilder::new().max_rect(header_rect.shrink2(egui::vec2(6.0, 2.0))),
                        |ui| {
                            ui.horizontal(|ui| {
                                let label_resp = ui.selectable_label(is_active, &title);
                                if label_resp.clicked() && !is_active {
                                    out.focus_doc = Some(doc_id);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let detach_label = crate::tr!(
                                            "view-tile-detach",
                                            context: "Tooltip for button to detach a board tile to a window"
                                        );
                                        let detach_resp = ui.add(
                                            egui::Button::new(String::new())
                                                .min_size(egui::vec2(18.0, 16.0)),
                                        );
                                        let c = detach_resp.rect.center();
                                        let stroke = egui::Stroke::new(1.5, tokens.fg_text);
                                        let tip = egui::pos2(c.x + 3.5, c.y - 3.5);
                                        ui.painter().line_segment(
                                            [egui::pos2(c.x - 3.5, c.y + 3.5), tip],
                                            stroke,
                                        );
                                        ui.painter().line_segment(
                                            [tip, egui::pos2(c.x - 0.5, c.y - 3.5)],
                                            stroke,
                                        );
                                        ui.painter().line_segment(
                                            [tip, egui::pos2(c.x + 3.5, c.y + 0.5)],
                                            stroke,
                                        );
                                        crate::a11y::label_response(
                                            &detach_resp,
                                            egui::accesskit::Role::Button,
                                            &detach_label,
                                        );
                                        if detach_resp.on_hover_text(detach_label).clicked() {
                                            let full_title = format!(
                                                "{title} — {}",
                                                crate::tr!("app-title", context: "Main window title")
                                            );
                                            self.detach(doc_id, full_title, None);
                                        }
                                    },
                                );
                            });
                        },
                    );
                    let _ = header_resp;

                    ui.scope_builder(egui::UiBuilder::new().max_rect(body_rect), |ui| {
                        let tex = if is_active {
                            active_tex
                        } else {
                            extra_textures.get(&doc_id).copied()
                        };
                        let mut dummy_overlay = None;
                        let canvas_out = if is_active {
                            let c = crate::canvas::canvas_ui(
                                ui,
                                active_state,
                                tex,
                                &mut dummy_overlay,
                            );
                            *active_want_canvas = c.want_px;
                            *active_view_for_draw = to_draw_state(&c);
                            *active_view_changed = c.view_changed;
                            *active_canvas_rect = Some(c.rect);
                            *active_canvas_id = Some(c.response.id);
                            c
                        } else if let Some(slot_state) = documents.slots_mut()[doc_idx].state.as_mut()
                        {
                            let c = crate::canvas::canvas_ui(
                                ui,
                                slot_state,
                                tex,
                                &mut dummy_overlay,
                            );
                            out.extra_draws.push(ExtraCanvasDraw {
                                doc_id,
                                want_canvas: c.want_px,
                                view_for_draw: to_draw_state(&c),
                                view_changed: c.view_changed,
                            });
                            c
                        } else {
                            return;
                        };
                        self.tile_rects.insert(doc_id, canvas_out.rect);
                        if canvas_out.response.clicked() {
                            canvas_out.response.request_focus();
                        }
                        if canvas_out.response.clicked()
                            || (canvas_out.response.gained_focus()
                                && ui.ctx().input(|i| i.viewport().focused != Some(false)))
                        {
                            if !is_active {
                                out.focus_doc = Some(doc_id);
                            }
                            out.focus_canvas_id = Some(canvas_out.response.id);
                        }
                        let border_color = if is_active {
                            tokens.accent
                        } else {
                            tokens.border_subtle
                        };
                        ui.painter().rect_stroke(
                            tile_rect,
                            0.0,
                            egui::Stroke::new(if is_active { 1.5 } else { 1.0 }, border_color),
                            egui::StrokeKind::Inside,
                        );
                    });
                });
            });
        }

        true
    }

    /// Render all detached board views as independent egui viewports (top-level native windows).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_detached_viewports(
        &mut self,
        ctx: &egui::Context,
        active_state: &mut ShellState,
        documents: &mut Documents,
        active_tex: Option<(egui::TextureId, (u32, u32))>,
        extra_textures: &HashMap<DocumentId, (egui::TextureId, (u32, u32))>,
        active_want_canvas: &mut Option<(u32, u32)>,
        active_view_for_draw: &mut Option<(View, ticad_render::CompositeParams, u64)>,
        active_view_changed: &mut bool,
        out: &mut ArrangeFrameOutput,
    ) {
        let detached_ids: Vec<DocumentId> = self.detached.keys().copied().collect();
        let mut to_reattach = Vec::new();
        for id in self.pending_close_detached.drain(..) {
            if self.detached.contains_key(&id) {
                to_reattach.push(id);
            }
        }

        let active_idx = documents.active_index();

        for doc_id in detached_ids {
            if to_reattach.contains(&doc_id) {
                continue;
            }
            let Some(dv) = self.detached.get(&doc_id).cloned() else {
                continue;
            };
            let Some(doc_idx) = documents.index_of_id(doc_id) else {
                to_reattach.push(doc_id);
                continue;
            };
            let is_active = active_idx == Some(doc_idx);
            let focus_this = if self.pending_focus == Some(doc_id) {
                self.pending_focus = None;
                true
            } else {
                false
            };

            let tex = if is_active {
                active_tex
            } else {
                extra_textures.get(&doc_id).copied()
            };

            let prev_canvas_id = self.detached_canvas_ids.get(&doc_id).copied();
            let mut observed_pos: Option<egui::Pos2> = None;
            let mut new_canvas_id: Option<egui::Id> = prev_canvas_id;
            let mut viewport_focused = false;
            let mut canvas_clicked = false;

            let render_inner = |ui: &mut egui::Ui,
                                doc_state: &mut ShellState,
                                canvas_id_out: &mut Option<egui::Id>,
                                clicked_out: &mut bool|
             -> crate::canvas::CanvasFrameOutput {
                let mut dummy_overlay = None;
                let c = crate::canvas::canvas_ui(ui, doc_state, tex, &mut dummy_overlay);
                *canvas_id_out = Some(c.response.id);
                if c.response.clicked() {
                    c.response.request_focus();
                    *clicked_out = true;
                }
                c
            };

            if ctx.embed_viewports() {
                let mut open = true;
                let mut win = egui::Window::new(&dv.title)
                    .id(egui::Id::unique(("ticad_detached_view", doc_id)))
                    .collapsible(false)
                    .default_size(dv.size)
                    .open(&mut open);
                if let Some(pos) = dv.position
                    && ctx.viewport_rect().contains(pos)
                {
                    win = win.default_pos(pos);
                }
                let resp = win.show(ctx, |ui| {
                    let c = if is_active {
                        render_inner(ui, active_state, &mut new_canvas_id, &mut canvas_clicked)
                    } else if let Some(slot_state) = documents.slots_mut()[doc_idx].state.as_mut() {
                        render_inner(ui, slot_state, &mut new_canvas_id, &mut canvas_clicked)
                    } else {
                        return;
                    };
                    if is_active {
                        *active_want_canvas = c.want_px;
                        *active_view_for_draw = to_draw_state(&c);
                        *active_view_changed = c.view_changed;
                    } else {
                        out.extra_draws.push(ExtraCanvasDraw {
                            doc_id,
                            want_canvas: c.want_px,
                            view_for_draw: to_draw_state(&c),
                            view_changed: c.view_changed,
                        });
                    }
                });
                if let Some(inner) = resp {
                    observed_pos = Some(inner.response.rect.min);
                }
                if !open {
                    to_reattach.push(doc_id);
                }
            } else {
                let mut builder = egui::ViewportBuilder::default()
                    .with_title(dv.title)
                    .with_inner_size(dv.size);
                if let Some(pos) = dv.position {
                    builder = builder.with_position(pos);
                }
                ctx.show_viewport_immediate(dv.viewport_id, builder, |ui, _class| {
                    if focus_this {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    if let Some(rect) = ui.ctx().input(|i| i.viewport().outer_rect) {
                        observed_pos = Some(rect.min);
                    }
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        to_reattach.push(doc_id);
                        return;
                    }
                    if ui.ctx().input(|i| i.viewport().focused == Some(true)) {
                        viewport_focused = true;
                    }
                    if is_active {
                        crate::input::dispatch_key_events(
                            ui.ctx(),
                            active_state,
                            prev_canvas_id,
                            false,
                        );
                        let c =
                            render_inner(ui, active_state, &mut new_canvas_id, &mut canvas_clicked);
                        *active_want_canvas = c.want_px;
                        *active_view_for_draw = to_draw_state(&c);
                        *active_view_changed = c.view_changed;
                    } else if let Some(slot_state) = documents.slots_mut()[doc_idx].state.as_mut() {
                        crate::input::dispatch_key_events(
                            ui.ctx(),
                            slot_state,
                            prev_canvas_id,
                            false,
                        );
                        let c =
                            render_inner(ui, slot_state, &mut new_canvas_id, &mut canvas_clicked);
                        out.extra_draws.push(ExtraCanvasDraw {
                            doc_id,
                            want_canvas: c.want_px,
                            view_for_draw: to_draw_state(&c),
                            view_changed: c.view_changed,
                        });
                    }
                });
            }

            if let Some(cid) = new_canvas_id {
                self.detached_canvas_ids.insert(doc_id, cid);
            }
            if let Some(pos) = observed_pos {
                self.last_detached_pos.insert(doc_id, pos);
                if let Some(entry) = self.detached.get_mut(&doc_id) {
                    entry.position = Some(pos);
                }
            }
            if (viewport_focused || canvas_clicked) && !is_active {
                out.focus_doc = Some(doc_id);
                ctx.memory_mut(|m| {
                    if let Some(fid) = m.focused() {
                        m.surrender_focus(fid);
                    }
                });
            }
        }

        for id in to_reattach {
            self.reattach(id);
            out.focus_doc = Some(id);
        }
    }
}

fn to_draw_state(c: &crate::canvas::CanvasFrameOutput) -> Option<CanvasDrawState> {
    c.view.clone().map(|v| {
        let comp = c
            .composite
            .clone()
            .unwrap_or_else(|| ticad_render::CompositeParams::from_view(&v));
        (v, comp, c.appearance_rev)
    })
}
