//! Board canvas widget: composited layer rendering, overlay pass, pointer-to-board tool
//! dispatch, wheel zoom, middle-drag pan, and UIG-041 focus frame (ARCH_UI_001, ARCH_UI_005,
//! ARCH_REND_002).

use crate::app::{CanvasOverlaySlot, ShellState};
use ticad_edit::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive,
};
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_model::to_mm;
use ticad_model::units::Point;
use ticad_render::overlay::{
    GlyphKind, OverlayList, OverlayPalette, OverlayPrimitive as RenderOverlayPrimitive,
    OverlayTheme,
};
use ticad_render::{
    CompositeParams, Gpu, GpuScene, LayerCache, PassStats, Target, View, ViewRequest,
};

/// Output from drawing the canvas widget for one frame.
pub(crate) struct CanvasFrameOutput {
    pub want_px: Option<(u32, u32)>,
    pub view: Option<View>,
    pub view_changed: bool,
    pub rect: egui::Rect,
    pub response: egui::Response,
}

#[derive(Clone, PartialEq)]
struct ViewKey {
    rev: u64,
    center_mm: (f64, f64),
    size_mm: (f64, f64),
    px: (u32, u32),
    layers: Vec<(ticad_render::SceneLayer, [f32; 4])>,
    antialiasing: ticad_render::Antialiasing,
}

impl ViewKey {
    fn new(rev: u64, view: &View) -> Self {
        Self {
            rev,
            center_mm: view.center_mm,
            size_mm: view.size_mm,
            px: view.px,
            layers: view.layers.clone(),
            antialiasing: view.antialiasing,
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
        snap_rev: Option<u64>,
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
        let key = ViewKey::new(snap_rev.unwrap_or(0), &v);
        let state_changed = self.last_view.as_ref() != Some(&key);
        let params = CompositeParams::from_view(&v);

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
            self.last_stats = self.layer_cache.draw(gpu, scene, &v, &params, target);
            self.rerender_pending = false;
            self.last_view = Some(key);
            dirty = true;
        }

        dirty
    }
}

/// Draw the board canvas, handle pan/zoom/tool input, paint overlays and the UIG-041 focus frame.
pub(crate) fn canvas_ui(
    ui: &mut egui::Ui,
    state: &mut ShellState,
    canvas_tex: Option<(egui::TextureId, (u32, u32))>,
    overlay_slot: &mut Option<CanvasOverlaySlot>,
    suppress_tool_keys: bool,
) -> CanvasFrameOutput {
    let rect = ui.available_rect_before_wrap();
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

    let pointer_on_canvas = ui.rect_contains_pointer(rect);

    let pan_map = state.mouse_pan_map();

    // Mouse wheel zoom about the cursor or modified-wheel pan (UIG-085, REQ_UI_029).
    let (zoom_scroll_y, pan_wheel_events, hover_pos, events) = ui.input(|i| {
        let mut sy = 0.0f32;
        let mut pan_events: Vec<(f64, Modifiers)> = Vec::new();
        for ev in &i.events {
            if let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = ev
            {
                let scale = match unit {
                    egui::MouseWheelUnit::Point => 1.0,
                    egui::MouseWheelUnit::Line => 24.0,
                    egui::MouseWheelUnit::Page => rect.height(),
                };
                let mods = map_modifiers(*modifiers);
                match pan_map.resolve_wheel_action(mods) {
                    Some(ticad_edit::view_pan::WheelAction::Zoom) => {
                        sy += delta.y * scale;
                    }
                    Some(ticad_edit::view_pan::WheelAction::Pan(_)) => {
                        let d = if delta.y != 0.0 { delta.y } else { delta.x };
                        if d != 0.0 {
                            pan_events.push(((d * scale) as f64, mods));
                        }
                    }
                    None => {}
                }
            }
        }
        (sy, pan_events, i.pointer.hover_pos(), i.events.clone())
    });

    if let Some(vh) = &state.view_handle {
        let cursor = if pointer_on_canvas {
            hover_pos.map(|p| to_screen_point(p, rect))
        } else {
            None
        };
        vh.set_context(viewport, cursor);
    }

    let mut gesture_changed = false;
    if zoom_scroll_y != 0.0 && pointer_on_canvas {
        let anchor_pos = hover_pos.unwrap_or_else(|| rect.center());
        let anchor = to_screen_point(anchor_pos, rect);
        let zoom_settings = state.zoom_settings();
        state.editor.view = ticad_edit::view_zoom::wheel_zoom(
            &state.editor.view,
            zoom_scroll_y as f64,
            anchor,
            viewport,
            zoom_settings,
        );
        gesture_changed = true;
    }
    if pointer_on_canvas {
        for (delta_px, mods) in pan_wheel_events {
            if let Some(next) = pan_map.wheel_pan(&state.editor.view, delta_px, mods) {
                state.editor.view = next;
                gesture_changed = true;
            }
        }
    }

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

    let pan_drag_active = pan_button.is_some_and(|(egui_btn, _)| {
        response.dragged_by(egui_btn) || response.drag_stopped_by(egui_btn)
    });

    // Dispatch pointer and keyboard events through the view transform to the active tool.
    dispatch_tool_events(
        ui,
        &response,
        rect,
        viewport,
        &events,
        state,
        suppress_tool_keys,
        &pan_map,
        pan_drag_active,
    );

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
            active: None,
            highlight_net: None,
            grid: false,
            heat: false,
            labels: false,
        };
        let mut view = req.resolve(&snap.board, &state.tokens);
        view.antialiasing = state.antialiasing;
        view
    });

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
    if let (Some(snap), Some(v)) = (state.snapshot.as_ref(), view.as_ref()) {
        let assembled = state.overlays.assemble(snap, &state.editor, v);
        if !assembled.is_empty() {
            let theme = match state.ui_tokens.mode {
                crate::tokens::ThemeMode::Dark => OverlayTheme::Dark,
                crate::tokens::ThemeMode::Light => OverlayTheme::Light,
            };
            let palette = OverlayPalette::for_theme(theme);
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
    } else {
        let preview = state.editor.preview();
        if !preview.is_empty() {
            let painter = ui.painter().with_clip_rect(rect);
            paint_overlay(&painter, rect, &state.editor.view, viewport, ppp, &preview);
        }
    }
    if let Some(slot) = overlay_slot {
        slot(ui.painter(), rect, ppp, state);
    }

    // UIG-041: 2 px focus frame inside the canvas edge while it has keyboard focus.
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(2.0, state.ui_tokens.focus),
            egui::StrokeKind::Inside,
        );
    }

    CanvasFrameOutput {
        want_px: Some(px),
        view,
        view_changed,
        rect,
        response,
    }
}

fn to_screen_point(pos: egui::Pos2, rect: egui::Rect) -> ScreenPoint {
    ScreenPoint::new((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64)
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

fn map_modifiers(m: egui::Modifiers) -> Modifiers {
    Modifiers {
        shift: m.shift,
        ctrl: m.ctrl || m.command,
        alt: m.alt,
    }
}

fn map_button(b: egui::PointerButton) -> Option<MouseButton> {
    match b {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => None,
        _ => None,
    }
}

fn map_key(k: egui::Key) -> Option<Key> {
    match k {
        egui::Key::Escape => Some(Key::Escape),
        egui::Key::Enter => Some(Key::Enter),
        egui::Key::Backspace => Some(Key::Backspace),
        egui::Key::Delete => Some(Key::Delete),
        egui::Key::Tab => Some(Key::Tab),
        egui::Key::ArrowUp => Some(Key::Up),
        egui::Key::ArrowDown => Some(Key::Down),
        egui::Key::ArrowLeft => Some(Key::Left),
        egui::Key::ArrowRight => Some(Key::Right),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_tool_events(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: egui::Rect,
    viewport: ViewportSize,
    events: &[egui::Event],
    state: &mut ShellState,
    suppress_tool_keys: bool,
    pan_map: &ticad_edit::view_pan::MousePanMap,
    pan_drag_active: bool,
) {
    let modifiers = map_modifiers(ui.input(|i| i.modifiers));
    let pointer_on_canvas = ui.rect_contains_pointer(rect);
    let mut commands = Vec::new();

    for ev in events {
        match ev {
            egui::Event::PointerMoved(pos) => {
                if !pan_drag_active
                    && ((rect.contains(*pos) && pointer_on_canvas) || response.dragged())
                {
                    let point = state
                        .editor
                        .view
                        .screen_to_board(to_screen_point(*pos, rect), viewport);
                    if let Some(snap) = &state.snapshot {
                        let step = state
                            .editor
                            .on_input(&Input::PointerMove { point, modifiers }, snap);
                        commands.extend(step.commands);
                    }
                }
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: ev_mods,
            } => {
                if rect.contains(*pos) && pointer_on_canvas {
                    if *pressed {
                        response.request_focus();
                    }
                    if let Some(mb) = map_button(*button)
                        && !pan_map.is_pan_drag_button(mb)
                    {
                        let point = state
                            .editor
                            .view
                            .screen_to_board(to_screen_point(*pos, rect), viewport);
                        let mods = map_modifiers(*ev_mods);
                        let input = if *pressed {
                            Input::PointerDown {
                                point,
                                button: mb,
                                modifiers: mods,
                            }
                        } else {
                            Input::PointerUp {
                                point,
                                button: mb,
                                modifiers: mods,
                            }
                        };
                        if let Some(snap) = &state.snapshot {
                            let step = state.editor.on_input(&input, snap);
                            state.sync_tool_back_handler();
                            commands.extend(step.commands);
                        }
                    }
                }
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers: ev_mods,
                ..
            } if response.has_focus() && !suppress_tool_keys => {
                if let Some(mapped) = map_key(*key)
                    && let Some(snap) = &state.snapshot
                {
                    let step = state.editor.on_input(
                        &Input::Key {
                            key: mapped,
                            modifiers: map_modifiers(*ev_mods),
                        },
                        snap,
                    );
                    state.sync_tool_back_handler();
                    commands.extend(step.commands);
                }
            }
            _ => {}
        }
    }

    for cmd in commands {
        state.send_command(&cmd.id, cmd.params);
    }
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
                        txt,
                        egui::FontId::proportional(11.0),
                        c,
                    );
                }
            }
            OverlayPrimitive::Text { at, text, color } => {
                let p = to_egui_pos(*at, view, viewport, rect);
                painter.text(
                    p,
                    egui::Align2::LEFT_TOP,
                    text,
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
    for prim in &list.primitives {
        match prim {
            RenderOverlayPrimitive::Line {
                a_mm,
                b_mm,
                color,
                width_px,
                ..
            } => {
                let pa = to_egui_pos(Point::mm(a_mm.0, a_mm.1), view, viewport, rect);
                let pb = to_egui_pos(Point::mm(b_mm.0, b_mm.1), view, viewport, rect);
                let c = crate::tokens::overlay_colour(color.resolve(palette));
                painter.line_segment(
                    [pa, pb],
                    egui::Stroke::new(overlay_stroke_width_pt(*width_px, scale_factor, ppp), c),
                );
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
            } => {
                let p = to_egui_pos(Point::mm(at_mm.0, at_mm.1), view, viewport, rect)
                    + egui::vec2(
                        offset_px.0 as f32 / scale_factor,
                        offset_px.1 as f32 / scale_factor,
                    );
                let px_h = overlay_label_font_pt(*scale);
                let fg = crate::tokens::overlay_colour(color.resolve(palette));
                let galley =
                    painter.layout_no_wrap(text.clone(), egui::FontId::proportional(px_h), fg);
                if let Some(bg) = bg_color {
                    let bg_c = crate::tokens::overlay_colour(bg.resolve(palette));
                    let bg_rect = egui::Rect::from_min_size(p, galley.size()).expand(2.0);
                    painter.rect_filled(bg_rect, 0.0, bg_c);
                }
                painter.galley(p, galley, fg);
            }
            RenderOverlayPrimitive::GlyphMarker {
                at_mm,
                kind,
                color,
                size_px,
                label,
            } => {
                let p = to_egui_pos(Point::mm(at_mm.0, at_mm.1), view, viewport, rect);
                let c = crate::tokens::overlay_colour(color.resolve(palette));
                let half = crate::overlays::clamp_glyph_size_px(*size_px) * 0.5;
                let stroke = egui::Stroke::new(1.5, c);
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
                }
                if let Some(txt) = label {
                    painter.text(
                        p + egui::vec2(half + 3.0, -4.0),
                        egui::Align2::LEFT_BOTTOM,
                        txt,
                        egui::FontId::proportional(11.0),
                        c,
                    );
                }
            }
        }
    }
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
            &ToolPreviewProvider,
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
}
