//! Board canvas widget: composited layer rendering, overlay pass, pointer-to-board tool
//! dispatch, wheel zoom, middle-drag pan, and UIG-041 focus frame (ARCH_UI_001, ARCH_UI_005,
//! ARCH_REND_002).

pub mod appearance_map;
pub mod pick_menu;
pub mod scrollbars;

use crate::app::{CanvasOverlaySlot, ShellState};
use ticad_edit::tool::{MouseButton, Overlay, OverlayColor, OverlayPrimitive};
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_model::to_mm;
use ticad_model::units::Point;
use ticad_render::overlay::{
    GlyphKind, LabelAnchor, OverlayList, OverlayPalette,
    OverlayPrimitive as RenderOverlayPrimitive,
};
use ticad_render::{
    CompositeParams, Gpu, GpuScene, LayerCache, PassStats, Target, View, ViewRequest,
};

/// Output from drawing the canvas widget for one frame.
pub(crate) struct CanvasFrameOutput {
    pub want_px: Option<(u32, u32)>,
    pub view: Option<View>,
    pub composite: Option<CompositeParams>,
    pub appearance_rev: u64,
    pub view_changed: bool,
    pub rect: egui::Rect,
    pub response: egui::Response,
}

#[derive(Clone, PartialEq)]
struct ViewKey {
    rev: u64,
    appearance_rev: u64,
    center_mm: (f64, f64),
    size_mm: (f64, f64),
    px: (u32, u32),
    layers: Vec<(ticad_render::SceneLayer, [f32; 4])>,
    classes: ticad_render::ClassTable,
    composite_layers: Vec<ticad_render::CompositeLayerParam>,
    background: [f32; 3],
    antialiasing: ticad_render::Antialiasing,
    /// The highlighted nets: a change of them alone redraws the layers.
    nets: ticad_render::NetTable,
}

impl ViewKey {
    fn new(rev: u64, appearance_rev: u64, view: &View, params: &CompositeParams) -> Self {
        Self {
            rev,
            appearance_rev,
            center_mm: view.center_mm,
            size_mm: view.size_mm,
            px: view.px,
            layers: view.layers.clone(),
            classes: view.classes.clone(),
            composite_layers: params.layers.clone(),
            background: params.background,
            antialiasing: view.antialiasing,
            nets: view.nets.clone(),
        }
    }
}

/// Manages the cached layer textures and offscreen compositing target for the board canvas.
#[derive(Default)]
pub(crate) struct CanvasRenderer {
    layer_cache: LayerCache,
    target: Option<(Target, egui::TextureId)>,
    last_view: Option<ViewKey>,
    rerender_pending: bool,
    last_stats: PassStats,
}

impl CanvasRenderer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn texture(&self) -> Option<(egui::TextureId, (u32, u32))> {
        self.target.as_ref().map(|(t, id)| (*id, t.size))
    }

    pub(crate) fn cached_layer_count(&self) -> usize {
        self.layer_cache.cached_layer_count()
    }

    pub(crate) fn last_stats(&self) -> PassStats {
        self.last_stats
    }

    pub(crate) fn is_rerender_pending(&self) -> bool {
        self.rerender_pending
    }

    /// Update the composited canvas texture without blocking on a full geometry rebuild during
    /// pan/zoom (UIG-108). Returns `true` if the canvas texture was updated this frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(
        &mut self,
        gpu: &Gpu,
        egui_renderer: &mut egui_wgpu::Renderer,
        scene: Option<&GpuScene>,
        view: Option<&View>,
        composite: Option<&CompositeParams>,
        appearance_rev: u64,
        scene_rev: Option<u64>,
        px: Option<(u32, u32)>,
        view_changed: bool,
    ) -> bool {
        let Some(px) = px.filter(|&(w, h)| w > 0 && h > 0) else {
            return false;
        };

        let mut dirty = false;
        let realloc = self.target.as_ref().is_none_or(|(t, _)| t.size != px);
        if realloc {
            // Re-render cached layers at the new target pixel grid (e.g. after initial layout
            // settle or pane/window resize) rather than resampling an old-size cache entry.
            self.layer_cache.invalidate();
            let t = gpu.target(px.0, px.1);
            let id = match self.target.take() {
                Some((_, id)) => {
                    egui_renderer.update_egui_texture_from_wgpu_texture(
                        &gpu.device,
                        &t.view,
                        wgpu::FilterMode::Nearest,
                        id,
                    );
                    id
                }
                None => egui_renderer.register_native_texture(
                    &gpu.device,
                    &t.view,
                    wgpu::FilterMode::Nearest,
                ),
            };
            self.target = Some((t, id));
            dirty = true;
        }

        let (Some(scene), Some(view), Some((target, _))) = (scene, view, &self.target) else {
            return dirty;
        };

        let mut v = view.clone();
        v.px = target.size;
        let params = composite
            .cloned()
            .unwrap_or_else(|| CompositeParams::from_view(&v));
        let key = ViewKey::new(scene_rev.unwrap_or(0), appearance_rev, &v, &params);
        let state_changed = self.last_view.as_ref() != Some(&key);

        if self.layer_cache.cached_layer_count() == 0 {
            self.last_stats = self.layer_cache.draw(gpu, scene, &v, &params, target);
            self.rerender_pending = false;
            self.last_view = Some(key);
            dirty = true;
        } else if view_changed {
            // UIG-108: present shifted/scaled previous cached textures immediately, defer full render.
            self.last_stats = self.layer_cache.draw_pending(gpu, &v, &params, target);
            self.rerender_pending = true;
            dirty = true;
        } else if self.rerender_pending || state_changed {
            let (stats, remaining) =
                self.layer_cache
                    .draw_budgeted(gpu, scene, &v, &params, target, 2);
            self.last_stats = stats;
            if remaining == 0 {
                self.rerender_pending = false;
                self.last_view = Some(key);
            } else {
                self.rerender_pending = true;
            }
            dirty = true;
        }

        dirty
    }
}

/// Select the overlay palette for the active canvas theme (UIG-051, UIG-129).
///
/// Both dark and light canvas themes supply their own `[overlay]` and `origin`
/// colours so overlays, gesture lines, and the focus frame contrast with that
/// theme's real canvas background.
pub fn canvas_overlay_palette(
    canvas_theme: &ticad_edit::canvas_theme::CanvasTheme,
) -> OverlayPalette {
    canvas_theme.to_overlay_palette()
}

/// Draw the board canvas, handle pan/zoom/tool input, paint overlays and the UIG-041 focus frame.
pub(crate) fn canvas_ui(
    ui: &mut egui::Ui,
    state: &mut ShellState,
    canvas_tex: Option<(egui::TextureId, (u32, u32))>,
    overlay_slot: &mut Option<CanvasOverlaySlot>,
) -> CanvasFrameOutput {
    let outer_rect = ui.available_rect_before_wrap();
    state.canvas_layer_id = Some(ui.layer_id());
    state.last_canvas_rect = Some(outer_rect);
    if state.editor.poll() {
        ui.ctx().request_repaint();
    }
    if state.editor.has_pending_work() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    let t_snap_bbox = std::time::Instant::now();
    let board_bbox = if !state.fitted || state.scrollbars {
        state.board_bbox()
    } else {
        ticad_model::units::Rect {
            min: Point::ZERO,
            max: Point::ZERO,
        }
    };
    state.frame_phases.snapshot_access_ns = state
        .frame_phases
        .snapshot_access_ns
        .saturating_add(t_snap_bbox.elapsed().as_nanos() as u64);
    let rect = if state.scrollbars {
        scrollbars::ScrollbarLayout::compute(outer_rect, &state.editor.view, board_bbox)
            .canvas_rect
    } else {
        outer_rect
    };
    let ppp = ui.ctx().pixels_per_point();
    state.scale.window_scale = ppp;
    let px = state.scale.canvas_target_px(rect.size());
    let viewport = ViewportSize::new(rect.width() as f64, rect.height() as f64);

    let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
    if response.has_focus() {
        if response.gained_focus() {
            // egui's set_focus_lock_filter requires had_focus_last_frame(id); request one more
            // frame so the filter is armed before an on-demand event loop goes idle.
            ui.ctx().request_repaint();
        }
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    escape: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    tab: false,
                },
            );
        });
    }
    ui.painter().rect_filled(rect, 0.0, state.ui_tokens.bg_view);

    let mut view_changed = false;
    if !state.fitted
        && rect.width() > 0.0
        && rect.height() > 0.0
        && let Some(snap) = &state.snapshot
    {
        state.editor.view = state
            .editor
            .view
            .fit_rect(snap.board.bbox(), viewport, 0.04);
        state.fitted = true;
        state.push_view_to_handle();
        view_changed = true;
    }

    if crate::view3d::is_open(state) {
        crate::view3d::view3d_ui(ui, state, rect, &response, px);
        return CanvasFrameOutput {
            want_px: None,
            view: None,
            composite: None,
            appearance_rev: state.appearance_and_theme().0.revision(),
            view_changed: false,
            rect,
            response,
        };
    }

    let pan_map = state.mouse_pan_map();
    let (hover_pos, events) = ui.input(|i| (i.pointer.hover_pos(), i.events.clone()));

    // Mouse-drag pan using the configured pan button (UIG-084, REQ_UI_027).
    let pan_button = match pan_map.drag_button {
        ticad_edit::view_pan::PanDragButton::Middle => {
            Some((egui::PointerButton::Middle, MouseButton::Middle))
        }
        ticad_edit::view_pan::PanDragButton::Right => {
            Some((egui::PointerButton::Secondary, MouseButton::Right))
        }
        ticad_edit::view_pan::PanDragButton::Left => {
            Some((egui::PointerButton::Primary, MouseButton::Left))
        }
        ticad_edit::view_pan::PanDragButton::None => None,
    };
    let pan_drag_active = pan_button.is_some_and(|(egui_btn, _)| {
        response.dragged_by(egui_btn) || response.drag_stopped_by(egui_btn)
    });

    // Dispatch pointer and wheel events through input router with press-time state (UIG-140).
    let t_ev = std::time::Instant::now();
    let mut gesture_changed = crate::input::dispatch_canvas_pointer_and_wheel(
        ui,
        &response,
        rect,
        viewport,
        &events,
        hover_pos,
        state,
        &pan_map,
        pan_drag_active,
    );

    if let Some((egui_btn, tool_btn)) = pan_button {
        if response.dragged_by(egui_btn) {
            let delta = response.drag_delta();
            if let Some(next) = pan_map.drag_pan(
                &state.editor.view,
                tool_btn,
                ScreenPoint::new(delta.x as f64, delta.y as f64),
            ) {
                state.editor.view = next;
                gesture_changed = true;
            }
        }
        if gesture_changed {
            state.record_view_gesture();
            view_changed = true;
        }
        if response.drag_stopped_by(egui_btn)
            && let Some(vh) = &state.view_handle
        {
            vh.settle_history();
        }
    } else if gesture_changed {
        state.record_view_gesture();
        view_changed = true;
    }
    state.frame_phases.event_handling_ns = state
        .frame_phases
        .event_handling_ns
        .saturating_add(t_ev.elapsed().as_nanos() as u64);

    let t_snap_view = std::time::Instant::now();
    let (appearance, canvas_theme) = state.appearance_and_theme();
    let palette = canvas_overlay_palette(&canvas_theme);
    let appearance_rev = appearance.revision();
    let mut composite_for_draw = None;
    let view = state.snapshot.as_ref().map(|snap| {
        let req = ViewRequest {
            center_mm: Some((
                to_mm(state.editor.view.center.x),
                to_mm(state.editor.view.center.y),
            )),
            size_mm: Some((
                viewport.width * state.editor.view.nm_per_px / 1_000_000.0,
                viewport.height * state.editor.view.nm_per_px / 1_000_000.0,
            )),
            tokens: None,
            px: Some(px),
            layers: state.filter.clone(),
            active: Some(appearance.active_layer()),
            highlight_net: None,
            grid: false,
            heat: false,
            labels: false,
        };
        let mut view = req.resolve(&snap.board, &state.tokens);
        let mapped = state
            .appearance_mapper
            .sync(&appearance, &canvas_theme, &snap.board, snap.rev);
        view.classes = mapped.classes.clone();
        view.layers = mapped.layers.clone();
        view.background = mapped.composite.background;
        view.antialiasing = state.antialiasing;
        let highlighted_nets = state.editor.highlighted_nets();
        if !highlighted_nets.is_empty() {
            for &net_id in highlighted_nets {
                view.nets.set_highlighted(net_id.0, true);
            }
            view.nets.set_highlight_color(Some([1.0, 1.0, 1.0, 1.0]));
            view.nets.set_dim_intensity(0.4);
        }
        composite_for_draw = Some(mapped.composite.clone());
        view
    });
    state.frame_phases.snapshot_access_ns = state
        .frame_phases
        .snapshot_access_ns
        .saturating_add(t_snap_view.elapsed().as_nanos() as u64);

    if let Some((id, size)) = canvas_tex
        && size == px
        && state.snapshot.is_some()
    {
        ui.painter().image(
            id,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            state.ui_tokens.image_tint,
        );
    }

    // Overlay pass on top of the board image.
    let t_ovl = std::time::Instant::now();
    let crosshair_active = state.editor.cursor().is_some()
        && (state.cursor_settings.get().always_visible || state.editor.operation_in_progress());
    if crosshair_active && !pan_drag_active && ui.rect_contains_pointer(rect) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
    }
    if let (Some(snap), Some(v)) = (state.snapshot.as_ref(), view.as_ref()) {
        let readout_cursor = if hover_pos.is_some() && ui.rect_contains_pointer(rect) {
            state.status.cursor
        } else {
            None
        };
        state.cursor_readout.set_cursor(readout_cursor);
        state.cursor_readout.set_units(state.status.units);
        state
            .cursor_readout
            .set_canvas_scale(state.scale.effective_canvas_scale());
        let now = std::time::Instant::now();
        let mut hover_settings = state.hover_settings.get();
        hover_settings.card_enabled &= !state.hover_card_suppressed;
        let pointer_on_canvas = ui.rect_contains_pointer(rect) && !pan_drag_active;
        let pointer_board = if pointer_on_canvas {
            state.editor.cursor().map(|c| c.raw)
        } else {
            None
        };
        let pointer_screen = if pointer_on_canvas {
            hover_pos.filter(|p| rect.contains(*p))
        } else {
            None
        };
        let select_filter = state.editor.select_filter().get();
        let display_unit = state.editor.display_unit();
        let (hover_line, wait_card) = state.hover_tracker.with_lock(|tr| {
            tr.update_pointer_for_canvas(
                response.id,
                snap,
                &appearance,
                &select_filter,
                pointer_board,
                pointer_screen,
                display_unit,
                now,
            );
            (
                tr.summary.as_ref().map(|s| s.status_line()),
                tr.time_until_card(hover_settings, now),
            )
        });
        state.status.hover_info = hover_line;
        if let Some(delay) = wait_card {
            ui.ctx().request_repaint_after(delay);
        }

        state.status.grid_hidden = crate::overlays::grid::is_grid_suppressed(
            snap,
            &state.editor,
            v,
            &state.grid_settings.get(),
        );
        let mut assembled = state.overlays.assemble(snap, &state.editor, v);
        state.pick_menu.preview_overlay(&snap.board, &mut assembled);
        ticad_edit::markup::overlay(&snap.board, &appearance, &mut assembled);
        pick_menu::outline_footprints(&snap.board, &state.reuse_highlight, &mut assembled);
        pick_menu::outline_items(&snap.board, state.highlight.items(), &mut assembled);
        if !assembled.is_empty() {
            let painter = ui.painter().with_clip_rect(rect);
            paint_overlay_list(
                &painter,
                rect,
                &state.editor.view,
                viewport,
                state.scale.effective_canvas_scale(),
                ppp,
                &assembled,
                &palette,
            );
        }
        // The card waits for a still pointer, which is how it rests while a menu is open.
        if !state.context_menu_open && !state.pick_menu.is_open() {
            state.hover_tracker.with_lock(|tr| {
                crate::overlays::hover::show_hover_card(
                    ui.ctx(),
                    rect,
                    tr,
                    snap,
                    display_unit,
                    hover_settings,
                    &state.ui_tokens,
                    now,
                );
            });
        }
    } else {
        state.hover_tracker.with_lock(|tr| tr.clear());
        state.status.hover_info = None;
        let preview = state.editor.preview();
        if !preview.is_empty() {
            let painter = ui.painter().with_clip_rect(rect);
            paint_overlay(&painter, rect, &state.editor.view, viewport, ppp, &preview);
        }
    }
    if let Some(slot) = overlay_slot {
        slot(ui.painter(), rect, ppp, state);
    }
    state.frame_phases.overlay_build_ns = state
        .frame_phases
        .overlay_build_ns
        .saturating_add(t_ovl.elapsed().as_nanos() as u64);

    if state.gesture_recorder.is_active() {
        let pts: Vec<egui::Pos2> = state
            .gesture_recorder
            .points()
            .iter()
            .map(|p| egui::pos2(rect.min.x + p.x as f32, rect.min.y + p.y as f32))
            .collect();
        if pts.len() >= 2 {
            let hover_color = crate::tokens::overlay_colour(palette.hover);
            let painter = ui.painter().with_clip_rect(rect);
            painter.circle_filled(pts[0], 4.0, hover_color);
            painter.add(egui::Shape::line(
                pts,
                egui::Stroke::new(2.5, hover_color),
            ));
        }
    }

    state
        .osd
        .draw(ui.painter(), rect, ui.ctx(), &state.ui_tokens);

    if state.rulers {
        let origins = state
            .snapshot
            .as_ref()
            .map(|s| s.board.origins)
            .unwrap_or_default();
        let readout_origin = state
            .prefs_handle
            .as_ref()
            .map(ticad_edit::origin::readout_origin)
            .unwrap_or_default();
        let y_axis = state
            .prefs_handle
            .as_ref()
            .map(ticad_edit::origin::y_axis_direction)
            .unwrap_or_default();
        let ruler_layout = crate::overlays::rulers::compute_rulers(
            rect,
            &state.editor.view,
            &origins,
            readout_origin,
            y_axis,
            state.editor.display_unit(),
            state.editor.cursor().map(|c| c.snapped),
        );
        crate::overlays::rulers::draw_rulers(
            &ui.painter().with_clip_rect(rect),
            &ruler_layout,
            &state.ui_tokens,
        );
    }

    // UIG-041: 2 px focus frame inside the canvas edge while it has keyboard focus.
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(2.0, crate::tokens::overlay_colour(palette.highlight)),
            egui::StrokeKind::Inside,
        );
    }

    if state.scrollbars {
        let layout = scrollbars::ScrollbarLayout::compute(
            outer_rect,
            &state.editor.view,
            board_bbox,
        );
        if let Some(next_view) =
            scrollbars::draw_and_interact(ui, &layout, &state.editor.view, &state.ui_tokens)
        {
            state.editor.view = next_view;
            state.record_view_gesture();
            view_changed = true;
        }
    }

    CanvasFrameOutput {
        want_px: Some(px),
        view,
        composite: composite_for_draw,
        appearance_rev,
        view_changed,
        rect,
        response,
    }
}

fn to_egui_pos(
    pt: Point,
    view: &ViewState,
    viewport: ViewportSize,
    rect: egui::Rect,
) -> egui::Pos2 {
    let sp = view.board_to_screen(pt, viewport);
    egui::pos2(rect.min.x + sp.x as f32, rect.min.y + sp.y as f32)
}

fn overlay_color(c: OverlayColor) -> egui::Color32 {
    crate::tokens::overlay_colour([c.r, c.g, c.b, c.a])
}

fn stroke_px(width_nm: i64, view: &ViewState, ppp: f32) -> f32 {
    if width_nm <= 0 {
        1.5
    } else {
        let min_px = crate::scale::one_physical_pixel(ppp) as f64;
        (width_nm as f64 / view.nm_per_px).max(min_px) as f32
    }
}

fn paint_overlay(
    painter: &egui::Painter,
    rect: egui::Rect,
    view: &ViewState,
    viewport: ViewportSize,
    ppp: f32,
    overlay: &Overlay,
) {
    for prim in &overlay.primitives {
        match prim {
            OverlayPrimitive::Line {
                a,
                b,
                width_nm,
                color,
            } => {
                let pa = to_egui_pos(*a, view, viewport, rect);
                let pb = to_egui_pos(*b, view, viewport, rect);
                painter.line_segment(
                    [pa, pb],
                    egui::Stroke::new(stroke_px(*width_nm, view, ppp), overlay_color(*color)),
                );
            }
            OverlayPrimitive::Polyline {
                points,
                closed,
                width_nm,
                color,
            } => {
                if points.len() >= 2 {
                    let pts: Vec<egui::Pos2> = points
                        .iter()
                        .map(|p| to_egui_pos(*p, view, viewport, rect))
                        .collect();
                    let stroke =
                        egui::Stroke::new(stroke_px(*width_nm, view, ppp), overlay_color(*color));
                    if *closed {
                        painter.add(egui::Shape::closed_line(pts, stroke));
                    } else {
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
            }
            OverlayPrimitive::Rect {
                a,
                b,
                filled,
                color,
            } => {
                let pa = to_egui_pos(*a, view, viewport, rect);
                let pb = to_egui_pos(*b, view, viewport, rect);
                let r = egui::Rect::from_two_pos(pa, pb);
                let c = overlay_color(*color);
                if *filled {
                    painter.rect_filled(r, 0.0, c);
                } else {
                    painter.rect_stroke(
                        r,
                        0.0,
                        egui::Stroke::new(1.5, c),
                        egui::StrokeKind::Middle,
                    );
                }
            }
            OverlayPrimitive::DashedRect { a, b, color } => {
                let pa = to_egui_pos(*a, view, viewport, rect);
                let pb = to_egui_pos(*b, view, viewport, rect);
                let r = egui::Rect::from_two_pos(pa, pb);
                let stroke = egui::Stroke::new(1.5, overlay_color(*color));
                let corners = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ];
                for i in 0..4 {
                    let p0 = corners[i];
                    let p1 = corners[(i + 1) % 4];
                    painter.add(egui::Shape::dashed_line(&[p0, p1], stroke, 6.0, 4.0));
                }
            }
            OverlayPrimitive::Circle {
                center,
                radius,
                filled,
                color,
            } => {
                let pc = to_egui_pos(*center, view, viewport, rect);
                let rad_px = (*radius as f64 / view.nm_per_px).max(1.0) as f32;
                let c = overlay_color(*color);
                if *filled {
                    painter.circle_filled(pc, rad_px, c);
                } else {
                    painter.circle_stroke(pc, rad_px, egui::Stroke::new(1.5, c));
                }
            }
            OverlayPrimitive::Arc {
                start,
                mid,
                end,
                width_nm,
                color,
            } => {
                let p0 = to_egui_pos(*start, view, viewport, rect);
                let p1 = to_egui_pos(*mid, view, viewport, rect);
                let p2 = to_egui_pos(*end, view, viewport, rect);
                painter.add(egui::Shape::line(
                    vec![p0, p1, p2],
                    egui::Stroke::new(stroke_px(*width_nm, view, ppp), overlay_color(*color)),
                ));
            }
            OverlayPrimitive::Marker { at, label, color } => {
                let p = to_egui_pos(*at, view, viewport, rect);
                let c = overlay_color(*color);
                let r = 5.0;
                painter.line_segment(
                    [p - egui::vec2(r, 0.0), p + egui::vec2(r, 0.0)],
                    egui::Stroke::new(1.5, c),
                );
                painter.line_segment(
                    [p - egui::vec2(0.0, r), p + egui::vec2(0.0, r)],
                    egui::Stroke::new(1.5, c),
                );
                if let Some(txt) = label {
                    painter.text(
                        p + egui::vec2(6.0, -6.0),
                        egui::Align2::LEFT_BOTTOM,
                        crate::i18n::overlay_label(txt),
                        egui::FontId::proportional(11.0),
                        c,
                    );
                }
            }
            OverlayPrimitive::Text {
                at,
                text,
                color,
                cursor_anchored,
            } => {
                let offset = if *cursor_anchored {
                    let pt = crate::overlays::tool_preview::CURSOR_READOUT_OFFSET_PT;
                    egui::vec2(pt, pt)
                } else {
                    egui::Vec2::ZERO
                };
                let p = to_egui_pos(*at, view, viewport, rect) + offset;
                painter.text(
                    p,
                    egui::Align2::LEFT_TOP,
                    crate::i18n::overlay_text(text),
                    egui::FontId::proportional(12.0),
                    overlay_color(*color),
                );
            }
        }
    }
}

fn overlay_stroke_width_pt(width_px: f32, canvas_scale: f32, ppp: f32) -> f32 {
    let scale = canvas_scale.max(crate::scale::MIN_SCALE_FACTOR);
    let min_pt = crate::scale::one_physical_pixel(ppp);
    (width_px / scale).max(min_pt)
}

fn overlay_label_font_pt(scale: i64) -> f32 {
    ((scale.max(1) as f32) * 8.0).max(12.0)
}

fn paint_glyph_shape(
    painter: &egui::Painter,
    p: egui::Pos2,
    half: f32,
    kind: GlyphKind,
    stroke: egui::Stroke,
) {
    match kind {
        GlyphKind::Cross => {
            painter.line_segment(
                [p - egui::vec2(half, 0.0), p + egui::vec2(half, 0.0)],
                stroke,
            );
            painter.line_segment(
                [p - egui::vec2(0.0, half), p + egui::vec2(0.0, half)],
                stroke,
            );
        }
        GlyphKind::Diamond => {
            let pts = vec![
                p + egui::vec2(0.0, -half),
                p + egui::vec2(half, 0.0),
                p + egui::vec2(0.0, half),
                p + egui::vec2(-half, 0.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.line_segment(
                [
                    p + egui::vec2(0.0, -half * 0.45),
                    p + egui::vec2(0.0, half * 0.15),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    p + egui::vec2(0.0, half * 0.35),
                    p + egui::vec2(0.0, half * 0.45),
                ],
                stroke,
            );
        }
        GlyphKind::Triangle => {
            let pts = vec![
                p + egui::vec2(0.0, -half),
                p + egui::vec2(half * 0.866, half * 0.65),
                p + egui::vec2(-half * 0.866, half * 0.65),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        GlyphKind::Circle => {
            painter.circle_stroke(p, half, stroke);
        }
        GlyphKind::Square => {
            let r = egui::Rect::from_center_size(p, egui::vec2(half * 2.0, half * 2.0));
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
        }
        GlyphKind::Lock => {
            let body = egui::Rect::from_min_max(
                p + egui::vec2(-half * 0.65, -half * 0.05),
                p + egui::vec2(half * 0.65, half * 0.85),
            );
            painter.rect_stroke(body, 0.0, stroke, egui::StrokeKind::Middle);
            let shackle = vec![
                p + egui::vec2(-half * 0.4, -half * 0.05),
                p + egui::vec2(-half * 0.4, -half * 0.65),
                p + egui::vec2(half * 0.4, -half * 0.65),
                p + egui::vec2(half * 0.4, -half * 0.05),
            ];
            painter.add(egui::Shape::line(shackle, stroke));
            painter.line_segment(
                [
                    p + egui::vec2(0.0, half * 0.25),
                    p + egui::vec2(0.0, half * 0.55),
                ],
                stroke,
            );
        }
    }
}

fn add_mesh_quad(
    mesh: &mut egui::epaint::Mesh,
    p0: egui::Pos2,
    p1: egui::Pos2,
    perp: egui::Vec2,
    color: egui::Color32,
) {
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(p0 - perp, color);
    mesh.colored_vertex(p1 - perp, color);
    mesh.colored_vertex(p1 + perp, color);
    mesh.colored_vertex(p0 + perp, color);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
}

const MAX_BATCHED_ELEMENTS_PER_LINE: usize = 4096;

/// Clip a 2D segment `[pa, pb]` to `rect` expanded by `margin` in parameter space.
/// Returns `Some((t0, t1))` as distances from `pa` along `(pb - pa)` within `[0, len]`,
/// or `None` if the segment lies completely outside the expanded rect.
fn clip_segment_to_rect(
    pa: egui::Pos2,
    pb: egui::Pos2,
    rect: egui::Rect,
    margin: f32,
) -> Option<(f32, f32)> {
    if !pa.x.is_finite() || !pa.y.is_finite() || !pb.x.is_finite() || !pb.y.is_finite() {
        return None;
    }
    let clip = rect.expand(margin);
    let delta = pb - pa;
    let len = delta.length();
    if len <= 0.0 {
        return clip.contains(pa).then_some((0.0, 0.0));
    }
    let mut u0 = 0.0_f32;
    let mut u1 = 1.0_f32;
    for (p0, d, min_v, max_v) in [
        (pa.x, delta.x, clip.min.x, clip.max.x),
        (pa.y, delta.y, clip.min.y, clip.max.y),
    ] {
        if d.abs() <= 1e-9 {
            if p0 < min_v || p0 > max_v {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t_min = (min_v - p0) * inv;
            let mut t_max = (max_v - p0) * inv;
            if t_min > t_max {
                std::mem::swap(&mut t_min, &mut t_max);
            }
            u0 = u0.max(t_min);
            u1 = u1.min(t_max);
            if u0 > u1 {
                return None;
            }
        }
    }
    Some((u0 * len, u1 * len))
}

#[allow(clippy::too_many_arguments)]
fn paint_overlay_list(
    painter: &egui::Painter,
    rect: egui::Rect,
    view: &ViewState,
    viewport: ViewportSize,
    canvas_scale: f32,
    ppp: f32,
    list: &OverlayList,
    palette: &OverlayPalette,
) {
    let scale_factor = canvas_scale.max(crate::scale::MIN_SCALE_FACTOR);
    let has_glyph_label = list.primitives.iter().any(|p| {
        matches!(
            p,
            RenderOverlayPrimitive::GlyphMarker {
                label: Some(_),
                ..
            }
        )
    });
    let mut glyph_avoid_segments = if has_glyph_label {
        let measure_fg = crate::tokens::overlay_colour(
            ticad_render::overlay::OverlayColor::from(ticad_render::overlay::OverlayToken::Cursor)
                .resolve(palette),
        );
        crate::overlays::collect_glyph_obstacles_with_text(
            list,
            |pt| to_egui_pos(Point::mm(pt.0, pt.1), view, viewport, rect),
            scale_factor,
            |text, px_h| {
                painter
                    .layout_no_wrap(text.to_owned(), egui::FontId::monospace(px_h), measure_fg)
                    .size()
            },
        )
    } else {
        Vec::new()
    };
    let mut batch_mesh = egui::epaint::Mesh::default();
    let flush_batch = |painter: &egui::Painter, mesh: &mut egui::epaint::Mesh| {
        if !mesh.is_empty() {
            painter.add(egui::Shape::mesh(std::mem::take(mesh)));
        }
    };
    for prim in &list.primitives {
        if !matches!(
            prim,
            RenderOverlayPrimitive::Line {
                pattern: ticad_render::overlay::StrokePattern::Dotted { .. }
                    | ticad_render::overlay::StrokePattern::Dashed { .. },
                ..
            }
        ) {
            flush_batch(painter, &mut batch_mesh);
        }
        match prim {
            RenderOverlayPrimitive::Line {
                a_mm,
                b_mm,
                color,
                width_px,
                pattern,
            } => {
                let pa = to_egui_pos(Point::mm(a_mm.0, a_mm.1), view, viewport, rect);
                let pb = to_egui_pos(Point::mm(b_mm.0, b_mm.1), view, viewport, rect);
                let c = crate::tokens::overlay_colour(color.resolve(palette));
                let stroke_w = overlay_stroke_width_pt(*width_px, scale_factor, ppp);
                match pattern {
                    ticad_render::overlay::StrokePattern::Solid => {
                        painter.line_segment([pa, pb], egui::Stroke::new(stroke_w, c));
                    }
                    ticad_render::overlay::StrokePattern::Dashed { dash_px, gap_px } => {
                        let dash_pt = (*dash_px / ppp).max(1.0);
                        let gap_pt = (*gap_px / ppp).max(0.5);
                        let half_w = (stroke_w * 0.5).max(0.5);
                        let Some((t0, t1)) = clip_segment_to_rect(pa, pb, rect, half_w + 2.0)
                        else {
                            continue;
                        };
                        let delta = pb - pa;
                        let len = delta.length();
                        if len <= 0.0 {
                            let dot_size = egui::vec2(half_w * 2.0, half_w * 2.0);
                            batch_mesh.add_colored_rect(
                                egui::Rect::from_center_size(pa, dot_size),
                                c,
                            );
                        } else {
                            let dir = delta / len;
                            let perp = egui::vec2(-dir.y, dir.x) * half_w;
                            let period = dash_pt + gap_pt;
                            let start_idx = (t0 / period).floor().max(0.0) as usize;
                            let end_idx = (t1 / period).ceil().max(0.0) as usize;
                            let count = end_idx
                                .saturating_sub(start_idx)
                                .min(MAX_BATCHED_ELEMENTS_PER_LINE);
                            for k in 0..count {
                                let i = start_idx.saturating_add(k);
                                let start = i as f32 * period;
                                if start >= t1 {
                                    break;
                                }
                                let end = (start + dash_pt).min(t1);
                                if end <= t0 {
                                    continue;
                                }
                                let seg_start = start.max(t0);
                                add_mesh_quad(
                                    &mut batch_mesh,
                                    pa + dir * seg_start,
                                    pa + dir * end,
                                    perp,
                                    c,
                                );
                            }
                        }
                    }
                    ticad_render::overlay::StrokePattern::Dotted { step_px } => {
                        let step_pt = (*step_px / ppp).max(1.0);
                        let r = (stroke_w * 0.5).max(0.75);
                        let dot_size = egui::vec2(r * 2.0, r * 2.0);
                        let Some((t0, t1)) = clip_segment_to_rect(pa, pb, rect, r + 2.0) else {
                            continue;
                        };
                        let delta = pb - pa;
                        let len = delta.length();
                        if len <= 0.0 {
                            batch_mesh.add_colored_rect(
                                egui::Rect::from_center_size(pa, dot_size),
                                c,
                            );
                        } else {
                            let dir = delta / len;
                            let start_idx = (t0 / step_pt).floor().max(0.0) as usize;
                            let end_idx = (t1 / step_pt).floor().max(0.0) as usize;
                            let count = end_idx
                                .saturating_sub(start_idx)
                                .saturating_add(1)
                                .min(MAX_BATCHED_ELEMENTS_PER_LINE);
                            for k in 0..count {
                                let i = start_idx.saturating_add(k);
                                let t = i as f32 * step_pt;
                                if t > t1 {
                                    break;
                                }
                                if t < t0 {
                                    continue;
                                }
                                let pos = pa + dir * t;
                                batch_mesh.add_colored_rect(
                                    egui::Rect::from_center_size(pos, dot_size),
                                    c,
                                );
                            }
                        }
                    }
                }
            }
            RenderOverlayPrimitive::Polyline {
                points_mm,
                closed,
                color,
                width_px,
                ..
            } => {
                if points_mm.len() >= 2 {
                    let pts: Vec<egui::Pos2> = points_mm
                        .iter()
                        .map(|p| to_egui_pos(Point::mm(p.0, p.1), view, viewport, rect))
                        .collect();
                    let c = crate::tokens::overlay_colour(color.resolve(palette));
                    let stroke =
                        egui::Stroke::new(overlay_stroke_width_pt(*width_px, scale_factor, ppp), c);
                    if *closed {
                        painter.add(egui::Shape::closed_line(pts, stroke));
                    } else {
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
            }
            RenderOverlayPrimitive::Rect {
                min_mm,
                max_mm,
                stroke,
                fill,
                width_px,
                ..
            } => {
                let pa = to_egui_pos(Point::mm(min_mm.0, min_mm.1), view, viewport, rect);
                let pb = to_egui_pos(Point::mm(max_mm.0, max_mm.1), view, viewport, rect);
                let r = egui::Rect::from_two_pos(pa, pb);
                if let Some(fc) = fill {
                    painter.rect_filled(r, 0.0, crate::tokens::overlay_colour(fc.resolve(palette)));
                }
                if let Some(sc) = stroke {
                    painter.rect_stroke(
                        r,
                        0.0,
                        egui::Stroke::new(
                            overlay_stroke_width_pt(*width_px, scale_factor, ppp),
                            crate::tokens::overlay_colour(sc.resolve(palette)),
                        ),
                        egui::StrokeKind::Middle,
                    );
                }
            }
            RenderOverlayPrimitive::Circle {
                center_mm,
                radius_mm,
                stroke,
                fill,
                width_px,
                ..
            } => {
                let pc = to_egui_pos(Point::mm(center_mm.0, center_mm.1), view, viewport, rect);
                let rad_px = ((*radius_mm * 1_000_000.0) / view.nm_per_px).max(1.0) as f32;
                if let Some(fc) = fill {
                    painter.circle_filled(
                        pc,
                        rad_px,
                        crate::tokens::overlay_colour(fc.resolve(palette)),
                    );
                }
                if let Some(sc) = stroke {
                    painter.circle_stroke(
                        pc,
                        rad_px,
                        egui::Stroke::new(
                            overlay_stroke_width_pt(*width_px, scale_factor, ppp),
                            crate::tokens::overlay_colour(sc.resolve(palette)),
                        ),
                    );
                }
            }
            RenderOverlayPrimitive::TextLabel {
                at_mm,
                offset_px,
                text,
                color,
                bg_color,
                scale,
                anchor,
            } => {
                let p = to_egui_pos(Point::mm(at_mm.0, at_mm.1), view, viewport, rect)
                    + egui::vec2(
                        offset_px.0 as f32 / scale_factor,
                        offset_px.1 as f32 / scale_factor,
                    );
                let px_h = overlay_label_font_pt(*scale);
                let fg = crate::tokens::overlay_colour(color.resolve(palette));
                let galley =
                    painter.layout_no_wrap(text.clone(), egui::FontId::monospace(px_h), fg);
                let sz = galley.size();
                let min_pos = egui::pos2(
                    match anchor {
                        LabelAnchor::TopLeft | LabelAnchor::BottomLeft => p.x,
                        LabelAnchor::TopRight | LabelAnchor::BottomRight => p.x - sz.x,
                    },
                    match anchor {
                        LabelAnchor::TopLeft | LabelAnchor::TopRight => p.y,
                        LabelAnchor::BottomLeft | LabelAnchor::BottomRight => p.y - sz.y,
                    },
                );
                if let Some(bg) = bg_color {
                    let bg_c = crate::tokens::overlay_colour(bg.resolve(palette));
                    let bg_rect = egui::Rect::from_min_size(min_pos, sz).expand(2.0);
                    painter.rect_filled(bg_rect, 0.0, bg_c);
                }
                painter.galley(min_pos, galley, fg);
            }
            RenderOverlayPrimitive::GlyphMarker {
                at_mm,
                kind,
                color,
                size_px,
                label,
                halo,
            } => {
                let p = to_egui_pos(Point::mm(at_mm.0, at_mm.1), view, viewport, rect);
                let c = crate::tokens::overlay_colour(color.resolve(palette));
                let half = crate::overlays::clamp_glyph_size_px(*size_px) * 0.5;
                if *halo {
                    let halo_color = crate::tokens::glyph_halo_colour(c);
                    let halo_stroke = egui::Stroke::new(4.5, halo_color);
                    paint_glyph_shape(painter, p, half, *kind, halo_stroke);
                }
                let fg_stroke = egui::Stroke::new(1.5, c);
                paint_glyph_shape(painter, p, half, *kind, fg_stroke);
                if let Some(txt) = label {
                    let galley = painter.layout_no_wrap(
                        txt.clone(),
                        egui::FontId::proportional(11.0),
                        c,
                    );
                    let (label_pos, align) = crate::overlays::choose_glyph_label_placement(
                        p,
                        half,
                        galley.size(),
                        &glyph_avoid_segments,
                    );
                    let text_rect = align.anchor_size(label_pos, galley.size());
                    painter.galley(text_rect.min, galley, c);
                    glyph_avoid_segments.push(crate::overlays::GlyphObstacle::Rect(text_rect));
                }
            }
        }
    }
    flush_batch(painter, &mut batch_mesh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlays::ToolPreviewProvider;
    use ticad_edit::state::EditorState;
    use ticad_edit::tool::{
        Input, Overlay as ToolOverlay, OverlayColor as ToolColor,
        OverlayPrimitive as ToolPrimitive, Tool, ToolStep,
    };
    use ticad_render::overlay::{OverlayList, OverlayPalette, OverlayTheme, OverlayToken};
    use ticad_render::{TokenModel, ViewRequest};

    struct StaticPreviewTool(ToolOverlay);

    impl Tool for StaticPreviewTool {
        fn id(&self) -> &str {
            "test.static_preview"
        }

        fn on_input(&mut self, _input: &Input, _snapshot: &ticad_core::Snapshot) -> ToolStep {
            ToolStep::cont()
        }

        fn cancel(&mut self) -> ToolStep {
            ToolStep::cont()
        }

        fn preview(&self) -> ToolOverlay {
            self.0.clone()
        }
    }

    #[test]
    fn hidpi_overlay_strokes_match_logical_width_and_one_physical_px_min() {
        let dir =
            std::env::temp_dir().join(format!("ticad-ui-canvas-hidpi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pcb = dir.join("board.kicad_pcb");

        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&pcb, 2, &[], None).expect("new board");
        let handle = ticad_engine::handle::EngineHandle::spawn(engine);
        let snap = handle.latest().expect("snapshot");

        let mut editor = EditorState::new();
        editor.view = ViewState {
            center: Point::mm(25.0, 25.0),
            nm_per_px: 500_000.0, // 0.5 mm per logical point
            ..ViewState::default()
        };

        // Track preview of width 2.0 mm (= 4.0 logical points) + hairline 0.01 mm (< 1 px).
        let mut preview = ToolOverlay::new();
        preview.push(ToolPrimitive::Line {
            a: Point::mm(10.0, 10.0),
            b: Point::mm(40.0, 10.0),
            width_nm: 2_000_000,
            color: ToolColor::rgb(0, 255, 128),
        });
        preview.push(ToolPrimitive::Polyline {
            points: vec![Point::mm(10.0, 20.0), Point::mm(40.0, 20.0)],
            closed: false,
            width_nm: 10_000,
            color: ToolColor::rgb(255, 200, 0),
        });
        preview.push(ToolPrimitive::Text {
            at: Point::mm(20.0, 30.0),
            text: "2.00 mm".to_string(),
            color: ToolColor::rgb(255, 255, 255),
            cursor_anchored: false,
        });
        editor.activate_tool(Box::new(StaticPreviewTool(preview)), &snap);

        let canvas_scale = 2.0f32;
        let ppp = 2.0f32;
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        let viewport = ViewportSize::new(rect.width() as f64, rect.height() as f64);
        let px = (
            (rect.width() * canvas_scale).round() as u32,
            (rect.height() * canvas_scale).round() as u32,
        );
        let view = ViewRequest {
            center_mm: Some((to_mm(editor.view.center.x), to_mm(editor.view.center.y))),
            size_mm: Some((
                viewport.width * editor.view.nm_per_px / 1_000_000.0,
                viewport.height * editor.view.nm_per_px / 1_000_000.0,
            )),
            px: Some(px),
            ..Default::default()
        }
        .resolve(&snap.board, &TokenModel::default());

        let mut list = OverlayList::new();
        crate::overlays::OverlayProvider::build(
            &ToolPreviewProvider::default(),
            &snap,
            &editor,
            &view,
            &mut list,
        );
        // Also add a label with a background colour to verify TextLabel bg_color is painted.
        list.text_label(
            (15.0, 15.0),
            (4, 4),
            "BG".to_string(),
            OverlayToken::Info.into(),
            Some(ticad_render::overlay::OverlayColor::Rgba([0, 0, 0, 180])),
            1,
        );

        let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let painter = ui.painter().with_clip_rect(rect);
                    paint_overlay_list(
                        &painter,
                        rect,
                        &editor.view,
                        viewport,
                        canvas_scale,
                        ppp,
                        &list,
                        &palette,
                    );
                });
        });

        let mut line_widths = Vec::new();
        let mut text_heights = Vec::new();
        let mut bg_rect_count = 0usize;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::epaint::Shape::LineSegment { stroke, .. } => {
                    line_widths.push(stroke.width);
                }
                egui::epaint::Shape::Path(path) => {
                    line_widths.push(path.stroke.width);
                }
                egui::epaint::Shape::Text(t) => {
                    text_heights.push(t.galley.size().y);
                }
                egui::epaint::Shape::Rect(r) if r.fill.a() > 0 => {
                    bg_rect_count += 1;
                }
                _ => {}
            }
        }
        output.textures_delta.clear();

        assert!(
            line_widths.iter().any(|w| (*w - 4.0).abs() < 1e-3),
            "2 mm track at 0.5 mm/pt and 2x scale must draw at 4.0 logical pt, got {line_widths:?}"
        );
        assert!(
            line_widths.iter().any(|w| (*w - 0.5).abs() < 1e-3),
            "hairline at 2x scale must clamp to 1 physical pixel (0.5 logical pt), got {line_widths:?}"
        );
        assert!(
            text_heights.iter().all(|h| *h >= 11.0),
            "scale-1 TextLabel must not shrink to 8 pt; got galley heights {text_heights:?}"
        );
        assert!(
            bg_rect_count >= 1,
            "TextLabel bg_color must be painted on canvas"
        );

        drop(handle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlay_stroke_and_label_helpers_at_fractional_scale() {
        assert!((overlay_stroke_width_pt(6.0, 1.5, 1.5) - 4.0).abs() < 1e-6);
        assert!((overlay_stroke_width_pt(0.5, 2.0, 2.0) - 0.5).abs() < 1e-6);
        assert!((overlay_label_font_pt(1) - 12.0).abs() < 1e-6);
        assert!((overlay_label_font_pt(2) - 16.0).abs() < 1e-6);
    }

    #[test]
    fn readout_cursor_clears_when_pointer_leaves_canvas() {
        let dir =
            std::env::temp_dir().join(format!("ticad_canvas_readout_leave_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.kicad_pcb");
        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&path, 2, &[], None).expect("new board");
        let handle = ticad_engine::handle::EngineHandle::spawn(engine);
        let snap = handle.latest().expect("snapshot");
        let mut state = ShellState::new(handle.clone(), crate::Live::default());
        state.snapshot = Some(snap);
        state.status.cursor = Some(Point::mm(10.0, 10.0));
        state.cursor_readout.set_cursor(state.status.cursor);

        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let ctx = egui::Context::default();

        // Pointer outside the canvas rect -> readout cursor must be cleared to None.
        let raw_outside = egui::RawInput {
            screen_rect: Some(rect),
            events: vec![egui::Event::PointerMoved(egui::pos2(500.0, 500.0))],
            ..Default::default()
        };
        let mut slot = None;
        let mut out = ctx.run_ui(raw_outside, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    canvas_ui(ui, &mut state, None, &mut slot);
                });
        });
        out.textures_delta.clear();
        assert_eq!(
            state.cursor_readout.get().cursor,
            None,
            "readout cursor must clear when pointer is outside canvas"
        );

        // Pointer inside the canvas rect -> readout cursor is populated.
        let raw_inside = egui::RawInput {
            screen_rect: Some(rect),
            events: vec![egui::Event::PointerMoved(egui::pos2(200.0, 200.0))],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_inside, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    canvas_ui(ui, &mut state, None, &mut slot);
                });
        });
        out.textures_delta.clear();
        assert!(
            state.cursor_readout.get().cursor.is_some(),
            "readout cursor must be set when pointer hovers canvas"
        );

        // Pointer leaves window (PointerGone) -> readout cursor clears again.
        let raw_gone = egui::RawInput {
            screen_rect: Some(rect),
            events: vec![egui::Event::PointerGone],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw_gone, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    canvas_ui(ui, &mut state, None, &mut slot);
                });
        });
        out.textures_delta.clear();
        assert_eq!(
            state.cursor_readout.get().cursor,
            None,
            "readout cursor must clear on PointerGone"
        );

        drop(handle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn route_hud_lines_do_not_overlap_on_canvas_at_scale_1_and_2() {
        use ticad_edit::route_status::{RouteStatus, RouteViaStatus};
        use ticad_edit::state::EditorState;
        use ticad_model::units::Point;
        use ticad_render::overlay::{OverlayList, OverlayPalette, OverlayTheme};

        let dir = std::env::temp_dir().join(format!(
            "ticad-canvas-route-hud-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pcb = dir.join("board.kicad_pcb");
        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&pcb, 2, &[], None).expect("new board");
        let handle = ticad_engine::handle::EngineHandle::spawn(engine);
        let snapshot = handle.latest().expect("snapshot");

        let mut editor = EditorState::new();
        editor.view.center = Point::mm(20.0, 20.0);
        editor.view.nm_per_px = 50_000.0;

        let viewport = ViewportSize {
            width: 800.0,
            height: 800.0,
        };
        let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 800.0));

        for (label, head) in [
            ("centered", Point::mm(20.0, 20.0)),
            ("bottom-right", Point::mm(39.0, 39.0)),
        ] {
            editor.set_route_status(RouteStatus {
                head,
                net: "USB_DP".to_string(),
                layer: "F.Cu".to_string(),
                width_nm: 250_000,
                via: Some(RouteViaStatus {
                    kind: "Thru".to_string(),
                    diameter_nm: 600_000,
                    drill_nm: 300_000,
                }),
                mode: "Shove".to_string(),
                routed_length_nm: 12_345_000,
                target_length_nm: Some(25_000_000),
            });

            let head_pos = to_egui_pos(head, &editor.view, viewport, rect);

            for scale_factor in [1.0f32, 2.0f32] {
                let view = ticad_render::View {
                    center_mm: (20.0, 20.0),
                    size_mm: (40.0, 40.0),
                    px: (
                        (800.0 * scale_factor).round() as u32,
                        (800.0 * scale_factor).round() as u32,
                    ),
                    layers: Vec::new(),
                    background: [0.1, 0.1, 0.12],
                    nets: Default::default(),
                    classes: Default::default(),
                    antialiasing: Default::default(),
                };
                let mut list = OverlayList::default();
                use crate::overlays::OverlayProvider;
                crate::overlays::RouteHudProvider.build(&snapshot, &editor, &view, &mut list);

                let ctx = egui::Context::default();
                let raw = egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            let painter = ui.painter().with_clip_rect(rect);
                            paint_overlay_list(
                                &painter,
                                rect,
                                &editor.view,
                                viewport,
                                scale_factor,
                                scale_factor,
                                &list,
                                &palette,
                            );
                        });
                });

                let mut row_rects: Vec<egui::Rect> = Vec::new();
                let mut bg_rects: Vec<egui::Rect> = Vec::new();
                for clipped in &output.shapes {
                    match &clipped.shape {
                        egui::epaint::Shape::Text(t) => {
                            for row in &t.galley.rows {
                                row_rects.push(row.rect().translate(t.pos.to_vec2()));
                            }
                        }
                        egui::epaint::Shape::Rect(r) if r.fill.a() > 0 => {
                            bg_rects.push(r.rect);
                        }
                        _ => {}
                    }
                }
                output.textures_delta.clear();

                assert_eq!(
                    row_rects.len(),
                    6,
                    "expected 6 HUD lines ({label}) at scale {scale_factor}, got {}",
                    row_rects.len()
                );
                for pair in row_rects.windows(2) {
                    assert!(
                        pair[0].max.y <= pair[1].min.y + 1e-3,
                        "HUD line rects must not overlap ({label}) at scale {scale_factor}: {:?} vs {:?}",
                        pair[0],
                        pair[1]
                    );
                }
                assert_eq!(
                    bg_rects.len(),
                    1,
                    "expected 1 HUD background rect ({label}) at scale {scale_factor}, got {}",
                    bg_rects.len()
                );
                assert!(
                    !bg_rects[0].contains(head_pos),
                    "HUD background rect {:?} must not cover head {:?} ({label}) at scale {scale_factor}",
                    bg_rects[0],
                    head_pos
                );
            }
        }

        drop(handle);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn assert_batched_grid_style_bounded(style: crate::overlays::grid::GridStyle, label: &str) {
        use crate::overlays::OverlayProvider;
        use crate::overlays::grid::{GridProvider, GridSettings, GridSettingsHandle};

        let settings = GridSettingsHandle::new(GridSettings {
            style,
            min_spacing_px: 8.0,
            ..GridSettings::default()
        });
        let provider = GridProvider::with_handle(settings);

        let mut board = ticad_model::Board::default();
        board.grids.grids = vec![ticad_model::grid::Grid {
            name: "1mm".into(),
            spacing_x: 1_000_000,
            spacing_y: 1_000_000,
            origin: Point::ZERO,
            kind: ticad_model::grid::GridKind::Cartesian,
        }];
        board.grids.active = 0;
        let snap = ticad_core::Snapshot::new(1, std::sync::Arc::new(board));
        let editor = EditorState::new();
        let viewport = ViewportSize::new(2560.0, 1440.0);
        // 1 mm = 8 px (125_000 nm/px) -> 2560x1440 covers 320x180 mm (320x180 markers at 8 px spacing).
        let view_state = ViewState {
            nm_per_px: 125_000.0,
            ..ViewState::default()
        };
        let view = View {
            center_mm: (0.0, 0.0),
            size_mm: (320.0, 180.0),
            px: (2560, 1440),
            layers: Vec::new(),
            background: [0.1, 0.1, 0.12],
            nets: Default::default(),
            classes: Default::default(),
            antialiasing: Default::default(),
        };

        let mut list = OverlayList::default();
        provider.build(&snap, &editor, &view, &mut list);
        assert!(
            !list.primitives.is_empty(),
            "{label} grid must emit primitives"
        );

        let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2560.0, 1440.0));
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let painter = ui.painter().with_clip_rect(rect);
                    paint_overlay_list(
                        &painter,
                        rect,
                        &view_state,
                        viewport,
                        1.0,
                        1.0,
                        &list,
                        &palette,
                    );
                });
        });

        let mesh_shapes: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .collect();
        let circle_shapes = output
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, egui::epaint::Shape::Circle(_)))
            .count();

        assert_eq!(
            circle_shapes, 0,
            "{label} grid must not emit one Shape::Circle per marker"
        );
        assert_eq!(
            mesh_shapes.len(),
            1,
            "all {label} grid lines must batch into a single Shape::Mesh, got {} total shapes",
            output.shapes.len()
        );
        assert!(
            output.shapes.len() <= 4,
            "{label} grid must emit a bounded number of shapes, got {}",
            output.shapes.len()
        );
        assert!(
            mesh_shapes[0].vertices.len() >= 10_000,
            "expected thousands of {label} vertices on a 2560x1440 view, got {}",
            mesh_shapes[0].vertices.len()
        );
        output.textures_delta.clear();
    }

    #[test]
    fn dotted_grid_paints_bounded_shapes_on_large_view() {
        assert_batched_grid_style_bounded(crate::overlays::grid::GridStyle::Dots, "dotted");
    }

    #[test]
    fn crosses_grid_paints_bounded_shapes_on_large_view() {
        assert_batched_grid_style_bounded(crate::overlays::grid::GridStyle::Crosses, "crosses");
    }

    #[test]
    fn long_partly_offscreen_dashed_line_emits_quads_inside_rect() {
        use ticad_render::overlay::{
            OverlayList, OverlayPalette, OverlayTheme, OverlayToken, StrokePattern,
        };

        let viewport = ViewportSize::new(200.0, 200.0);
        // 1 um/px (1_000 nm/px) -> 1 mm = 1_000 px.
        let view_state = ViewState {
            nm_per_px: 1_000.0,
            ..ViewState::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0));

        // (-40 mm, 0) is at x = -39,900 px; (1 mm, 0) is at x = +1,100 px.
        // With period 6 pt (3 dash + 3 gap), the visible span [0, 200] sits beyond 6,600 periods.
        let mut list = OverlayList::default();
        list.line(
            (-40.0, 0.0),
            (1.0, 0.0),
            OverlayToken::Info.into(),
            1.0,
            StrokePattern::Dashed {
                dash_px: 3.0,
                gap_px: 3.0,
            },
        );

        let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let painter = ui.painter().with_clip_rect(rect);
                    paint_overlay_list(
                        &painter,
                        rect,
                        &view_state,
                        viewport,
                        1.0,
                        1.0,
                        &list,
                        &palette,
                    );
                });
        });

        let mesh_shapes: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Mesh(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(
            mesh_shapes.len(),
            1,
            "dashed line must batch into a single Shape::Mesh"
        );
        let mesh = mesh_shapes[0];
        let verts_inside_rect = mesh
            .vertices
            .iter()
            .filter(|v| rect.contains(v.pos))
            .count();
        assert!(
            verts_inside_rect >= 100,
            "expected dashed quads inside rect beyond 4096 periods, got {verts_inside_rect} vertices"
        );
        output.textures_delta.clear();
    }
}
