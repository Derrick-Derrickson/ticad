//! Overview panel: whole-board mini-map with interactive view rectangle
//! (T2.081, REQ_UI_035, REQ_UI_036, REQ_UI_037, ARCH_UI_005, ARCH_REND_005).

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ticad_edit::view::{MAX_NM_PER_PX, MIN_NM_PER_PX, ScreenPoint, ViewState, ViewportSize};
use ticad_model::Board;
use ticad_model::units::{Point, mm_f64, to_mm};
use ticad_render::{LayerFilter, TokenModel, View, ViewRequest};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show overview` (UIG-021).
pub const PANEL_ID: &str = "overview";

/// Token budget for the offscreen overview render (ARCH_REND_005).
const OVERVIEW_TOKENS: u32 = 128;

/// Low-priority debounce after a board commit before refreshing the overview image.
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(80);

/// Hit-test radius in logical pixels for corner/edge resize handles on the view rectangle.
const HANDLE_HIT_RADIUS: f32 = 7.0;

/// Half-size in logical pixels of drawn corner handle squares.
const HANDLE_DRAW_HALF: f32 = 3.0;

/// Minimum board span (1 µm) when resizing the view rectangle.
const MIN_RESIZE_SPAN_NM: i64 = 1_000;

/// Compute the offscreen [`View`] covering the whole board for the Overview pane.
pub fn overview_view_for_board(board: &Board, tokens: &TokenModel) -> View {
    ViewRequest {
        center_mm: None,
        size_mm: None,
        tokens: Some(OVERVIEW_TOKENS),
        px: None,
        layers: LayerFilter::Default,
        active: None,
        highlight_net: None,
        grid: false,
        heat: false,
        labels: false,
    }
    .resolve(board, tokens)
}

/// Compute the aspect-preserving rectangle inside `avail` for displaying `ov`.
pub fn compute_image_rect(avail: egui::Rect, ov: &View, padding: f32) -> egui::Rect {
    let inner = avail.shrink(padding);
    let avail_w = inner.width().max(1.0);
    let avail_h = inner.height().max(1.0);
    let aspect = (ov.size_mm.0 / ov.size_mm.1.max(1e-6)) as f32;
    let (w, h) = if avail_w / avail_h > aspect {
        (avail_h * aspect, avail_h)
    } else {
        (avail_w, avail_w / aspect.max(1e-6))
    };
    egui::Rect::from_center_size(inner.center(), egui::vec2(w, h))
}

/// Map a board point (integer nanometres) into Overview screen coordinates within `img_rect`.
pub fn board_to_overview(point: Point, ov: &View, img_rect: egui::Rect) -> egui::Pos2 {
    let x_mm = to_mm(point.x);
    let y_mm = to_mm(point.y);
    let left_mm = ov.center_mm.0 - ov.size_mm.0 * 0.5;
    let top_mm = ov.center_mm.1 - ov.size_mm.1 * 0.5;
    let u = ((x_mm - left_mm) / ov.size_mm.0.max(1e-6)) as f32;
    let v = ((y_mm - top_mm) / ov.size_mm.1.max(1e-6)) as f32;
    egui::pos2(
        img_rect.min.x + u * img_rect.width(),
        img_rect.min.y + v * img_rect.height(),
    )
}

/// Map an Overview screen coordinate within `img_rect` to a board point (integer nanometres).
pub fn overview_to_board(pos: egui::Pos2, ov: &View, img_rect: egui::Rect) -> Point {
    let u = ((pos.x - img_rect.min.x) / img_rect.width().max(1.0)) as f64;
    let v = ((pos.y - img_rect.min.y) / img_rect.height().max(1.0)) as f64;
    let left_mm = ov.center_mm.0 - ov.size_mm.0 * 0.5;
    let top_mm = ov.center_mm.1 - ov.size_mm.1 * 0.5;
    let x_mm = left_mm + u * ov.size_mm.0;
    let y_mm = top_mm + v * ov.size_mm.1;
    Point::new(mm_f64(x_mm), mm_f64(y_mm))
}

/// Project the 4 corners of the main canvas viewport into Overview screen coordinates.
///
/// Uses [`ViewState::screen_to_board`] so flipped (`mirrored`) and rotated views are
/// represented accurately on the unflipped overview map.
pub fn view_corners_in_overview(
    view: &ViewState,
    viewport: ViewportSize,
    ov: &View,
    img_rect: egui::Rect,
) -> [egui::Pos2; 4] {
    let screen_corners = [
        ScreenPoint::new(0.0, 0.0),
        ScreenPoint::new(viewport.width, 0.0),
        ScreenPoint::new(viewport.width, viewport.height),
        ScreenPoint::new(0.0, viewport.height),
    ];
    screen_corners.map(|sp| {
        let board_pt = view.screen_to_board(sp, viewport);
        board_to_overview(board_pt, ov, img_rect)
    })
}

/// Axis-aligned bounding rectangle of the main canvas view in Overview screen coordinates.
pub fn view_rect_in_overview(
    view: &ViewState,
    viewport: ViewportSize,
    ov: &View,
    img_rect: egui::Rect,
) -> egui::Rect {
    let corners = view_corners_in_overview(view, viewport, ov, img_rect);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for c in corners {
        min_x = min_x.min(c.x);
        min_y = min_y.min(c.y);
        max_x = max_x.max(c.x);
        max_y = max_y.max(c.y);
    }
    egui::Rect::from_min_max(egui::pos2(min_x, min_y), egui::pos2(max_x, max_y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResizeHandle {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
    Left,
    Right,
    Top,
    Bottom,
}

impl ResizeHandle {
    fn cursor(self) -> egui::CursorIcon {
        match self {
            Self::TopLeft | Self::BottomRight => egui::CursorIcon::ResizeNwSe,
            Self::TopRight | Self::BottomLeft => egui::CursorIcon::ResizeNeSw,
            Self::Left | Self::Right => egui::CursorIcon::ResizeHorizontal,
            Self::Top | Self::Bottom => egui::CursorIcon::ResizeVertical,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    Pan {
        start_center: Point,
        start_pointer_board: Point,
    },
    Resize {
        handle: ResizeHandle,
        anchor_board: Point,
    },
}

struct PendingRender {
    rev: u64,
    view: View,
    rx: Receiver<Option<egui::ColorImage>>,
}

/// Dockable Overview panel showing the whole board and interactive view rectangle (REQ_UI_035–037).
pub struct OverviewPanel {
    texture: Option<egui::TextureHandle>,
    rendered_view: Option<View>,
    rendered_rev: Option<u64>,
    last_seen_rev: Option<u64>,
    commit_settled_at: Option<Instant>,
    pending_render: Option<PendingRender>,
    drag_mode: Option<DragMode>,
}

impl Default for OverviewPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl OverviewPanel {
    /// Create a new Overview panel.
    pub fn new() -> Self {
        Self {
            texture: None,
            rendered_view: None,
            rendered_rev: None,
            last_seen_rev: None,
            commit_settled_at: None,
            pending_render: None,
            drag_mode: None,
        }
    }

    /// Default placement: hidden on the leading edge until opened via `panel.show overview`
    /// or `View > Panels > Overview`.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Leading)
    }

    /// Register the Overview panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Whether the overview thumbnail texture is loaded for snapshot revision `rev`.
    pub fn is_ready_for_rev(&self, rev: u64) -> bool {
        self.texture.is_some() && self.rendered_rev == Some(rev)
    }

    /// Poll any in-flight overview render and schedule one after commits settle,
    /// even while the panel is hidden.
    pub fn background_tick(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        self.poll_pending_render(ctx);
        self.maybe_schedule_render(ctx, state, false);
    }

    fn poll_pending_render(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_render else {
            return;
        };
        match pending.rx.try_recv() {
            Ok(Some(color_image)) => {
                let tex = match &mut self.texture {
                    Some(existing) => {
                        existing.set(color_image, egui::TextureOptions::LINEAR);
                        existing.clone()
                    }
                    None => ctx.load_texture(
                        "overview-board",
                        color_image,
                        egui::TextureOptions::LINEAR,
                    ),
                };
                self.texture = Some(tex);
                self.rendered_rev = Some(pending.rev);
                self.rendered_view = Some(pending.view.clone());
                self.pending_render = None;
                ctx.request_repaint();
            }
            Ok(None) | Err(TryRecvError::Disconnected) => {
                self.pending_render = None;
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn maybe_schedule_render(
        &mut self,
        ctx: &egui::Context,
        state: &mut ShellState,
        allow_immediate: bool,
    ) {
        let Some(snap) = state.snapshot.clone() else {
            self.texture = None;
            self.rendered_view = None;
            self.rendered_rev = None;
            self.last_seen_rev = None;
            self.commit_settled_at = None;
            self.pending_render = None;
            return;
        };

        let rev = snap.rev;
        if self.last_seen_rev != Some(rev) {
            self.last_seen_rev = Some(rev);
            self.commit_settled_at = Some(Instant::now());
        }

        if self.rendered_rev == Some(rev) {
            return;
        }
        if self.pending_render.as_ref().is_some_and(|p| p.rev == rev) {
            return;
        }
        if self.pending_render.is_some() {
            return;
        }

        // When visible, the first render fires immediately; hidden pre-renders and subsequent
        // commit refreshes wait for commits to settle so the overview render never delays
        // startup frames, active edits, or the canvas.
        let ready = if allow_immediate && self.rendered_rev.is_none() {
            true
        } else if let Some(t) = self.commit_settled_at {
            let elapsed = t.elapsed();
            if elapsed >= REFRESH_DEBOUNCE {
                true
            } else {
                ctx.request_repaint_after(REFRESH_DEBOUNCE - elapsed);
                false
            }
        } else {
            true
        };
        if !ready {
            return;
        }

        let ov = overview_view_for_board(&snap.board, &state.tokens);
        let (img_tx, img_rx) = mpsc::channel();
        let wakeup_ctx = ctx.clone();

        // While an auto-routing run's branch is on the canvas, its scene is not the board's
        // (UIG-023): the engine renders the board instead.
        if let Some(gpu) = state.gpu.clone().filter(|_| state.route_branch.is_none())
            && let Some(drawn) = state.scene_for_draw(&gpu)
        {
            if !drawn.is_board {
                // SceneWorker is still building the board of `rev`: try again rather than keep
                // another board's drawing as this revision's thumbnail.
                ctx.request_repaint_after(Duration::from_millis(16));
                return;
            }
            let scene = drawn.scene;
            let ov_render = ov.clone();
            std::thread::Builder::new()
                .name("ticad-overview-render".into())
                .spawn(move || {
                    let img = gpu.render(&scene, &ov_render);
                    let _ = img_tx.send(Some(image_to_color_image(img)));
                    wakeup_ctx.request_repaint();
                })
                .ok();
        } else {
            let req = ViewRequest {
                center_mm: None,
                size_mm: None,
                tokens: Some(OVERVIEW_TOKENS),
                px: None,
                layers: LayerFilter::Default,
                active: None,
                highlight_net: None,
                grid: false,
                heat: false,
                labels: false,
            };

            let reply_rx = state.handle.render_view(req);
            std::thread::Builder::new()
                .name("ticad-overview-decode".into())
                .spawn(move || {
                    let decoded = reply_rx.recv().ok().flatten().map(image_to_color_image);
                    let _ = img_tx.send(decoded);
                    wakeup_ctx.request_repaint();
                })
                .ok();
        }

        self.pending_render = Some(PendingRender {
            rev,
            view: ov,
            rx: img_rx,
        });
    }
}

impl Panel for OverviewPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-overview-title",
            context: "Title of the Overview dockable panel"
        )
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        self.poll_pending_render(ui.ctx());
        self.maybe_schedule_render(ui.ctx(), state, true);

        let tokens = state.ui_tokens.clone();
        let avail = ui.available_rect_before_wrap();

        let Some(snap) = state.snapshot.clone() else {
            draw_overview_placeholder(
                ui,
                avail,
                &tokens,
                &tr!(
                    "overview-no-board",
                    context: "Empty state in Overview panel when no board is open"
                ),
            );
            return;
        };

        if board_is_empty(&snap) {
            draw_overview_placeholder(
                ui,
                avail,
                &tokens,
                &tr!(
                    "overview-empty-board",
                    context: "Empty state in Overview panel when the open board has no items"
                ),
            );
            return;
        }

        let ov = self
            .rendered_view
            .clone()
            .unwrap_or_else(|| overview_view_for_board(&snap.board, &state.tokens));
        let img_rect = compute_image_rect(avail, &ov, tokens.space_s);

        let response = ui.allocate_rect(avail, egui::Sense::click_and_drag());
        let painter = ui.painter();
        painter.rect_filled(img_rect, 0.0, tokens.bg_view);

        if let Some(tex) = &self.texture {
            painter.image(
                tex.id(),
                img_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                tokens.image_tint,
            );
        }
        painter.rect_stroke(
            img_rect,
            0.0,
            egui::Stroke::new(1.0, tokens.border_subtle),
            egui::StrokeKind::Inside,
        );

        let viewport = active_viewport(state, avail);
        let view_rect = view_rect_in_overview(&state.editor.view, viewport, &ov, img_rect);
        let corners = view_corners_in_overview(&state.editor.view, viewport, &ov, img_rect);

        // Draw view rectangle / polygon clipped to the overview image area.
        let clipped = painter.with_clip_rect(img_rect);
        let rect_stroke = egui::Stroke::new(1.5, tokens.accent);
        let rect_fill = tokens.accent.gamma_multiply(0.12);
        if state.editor.view.rotation_deg.abs() < 1e-6 {
            clipped.rect(
                view_rect,
                0.0,
                rect_fill,
                rect_stroke,
                egui::StrokeKind::Middle,
            );
        } else {
            clipped.add(egui::Shape::convex_polygon(
                corners.to_vec(),
                rect_fill,
                rect_stroke,
            ));
        }

        // Draw corner resize handles when the rectangle is large enough to show them clearly.
        for corner in [
            view_rect.left_top(),
            view_rect.right_top(),
            view_rect.right_bottom(),
            view_rect.left_bottom(),
        ] {
            let handle_rect = egui::Rect::from_center_size(
                corner,
                egui::vec2(HANDLE_DRAW_HALF * 2.0, HANDLE_DRAW_HALF * 2.0),
            );
            clipped.rect_filled(handle_rect, 0.0, tokens.accent);
            clipped.rect_stroke(
                handle_rect,
                0.0,
                egui::Stroke::new(1.0, tokens.bg_view),
                egui::StrokeKind::Outside,
            );
        }

        // Hover cursor feedback.
        if let Some(hover_pos) = response.hover_pos() {
            if let Some(handle) = hit_test_resize_handle(hover_pos, view_rect) {
                ui.ctx().set_cursor_icon(handle.cursor());
            } else if view_rect.contains(hover_pos) {
                ui.ctx().set_cursor_icon(if self.drag_mode.is_some() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
        }

        // Drag start: resize handle > pan inside view_rect.
        if response.drag_started_by(egui::PointerButton::Primary) {
            let press_pos = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            if let Some(pos) = press_pos {
                if let Some(handle) = hit_test_resize_handle(pos, view_rect) {
                    let anchor_pos = opposite_anchor_pos(handle, view_rect);
                    self.drag_mode = Some(DragMode::Resize {
                        handle,
                        anchor_board: overview_to_board(anchor_pos, &ov, img_rect),
                    });
                } else if view_rect.contains(pos) {
                    self.drag_mode = Some(DragMode::Pan {
                        start_center: state.editor.view.center,
                        start_pointer_board: overview_to_board(pos, &ov, img_rect),
                    });
                } else {
                    self.drag_mode = None;
                }
            }
        }

        // Active drag: pan or resize-zoom.
        if response.dragged_by(egui::PointerButton::Primary)
            && let (Some(mode), Some(pos)) = (self.drag_mode, response.interact_pointer_pos())
        {
            match mode {
                DragMode::Pan {
                    start_center,
                    start_pointer_board,
                } => {
                    let cur_board = overview_to_board(pos, &ov, img_rect);
                    let next_center =
                        pan_center_from_drag(start_center, start_pointer_board, cur_board);
                    state.editor.view = state.editor.view.center_on(next_center);
                    state.record_view_gesture();
                    ui.ctx().request_repaint();
                }
                DragMode::Resize {
                    handle,
                    anchor_board,
                } => {
                    let cur_board = overview_to_board(pos, &ov, img_rect);
                    let (new_center, new_nm_per_px) = resize_view_from_drag(
                        handle,
                        anchor_board,
                        cur_board,
                        viewport,
                        state.editor.view.nm_per_px,
                    );
                    state.editor.view.center = new_center;
                    state.editor.view.nm_per_px = new_nm_per_px;
                    state.record_view_gesture();
                    ui.ctx().request_repaint();
                }
            }
        }

        if response.drag_stopped_by(egui::PointerButton::Primary)
            && self.drag_mode.take().is_some()
            && let Some(vh) = &state.view_handle
        {
            vh.settle_history();
        }

        // Click without drag centres the view on the clicked board point.
        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
            && img_rect.contains(pos)
        {
            let target = overview_to_board(pos, &ov, img_rect);
            state.editor.view = state.editor.view.center_on(target);
            state.push_view_to_handle();
            ui.ctx().request_repaint();
        }
    }
}

fn board_is_empty(snap: &ticad_core::Snapshot) -> bool {
    let board = &snap.board;
    ticad_edit::view_fit::board_outline_bounds(snap).is_none()
        && board.footprints.is_empty()
        && board.tracks.is_empty()
        && board.vias.is_empty()
        && board.zones.is_empty()
        && board.graphics.is_empty()
        && board.texts.is_empty()
}

fn draw_overview_placeholder(
    ui: &mut egui::Ui,
    avail: egui::Rect,
    tokens: &crate::tokens::Tokens,
    msg: &str,
) {
    ui.allocate_rect(avail, egui::Sense::hover());
    let inner = avail.shrink(tokens.space_m);
    if inner.width() > 4.0 && inner.height() > 4.0 {
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.centered_and_justified(|ui| {
                let resp = ui.add(
                    egui::Label::new(
                        egui::RichText::new(msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                    )
                    .wrap(),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
            });
        });
    }
}

fn active_viewport(state: &ShellState, fallback_rect: egui::Rect) -> ViewportSize {
    state
        .view_handle()
        .map(|vh| vh.context().0)
        .filter(|v| v.width > 0.0 && v.height > 0.0)
        .unwrap_or_else(|| {
            ViewportSize::new(
                fallback_rect.width().max(1.0) as f64,
                fallback_rect.height().max(1.0) as f64,
            )
        })
}

fn pan_center_from_drag(
    start_center: Point,
    start_pointer_board: Point,
    cur_pointer_board: Point,
) -> Point {
    let dx = cur_pointer_board.x.saturating_sub(start_pointer_board.x);
    let dy = cur_pointer_board.y.saturating_sub(start_pointer_board.y);
    Point::new(
        start_center.x.saturating_add(dx),
        start_center.y.saturating_add(dy),
    )
}

fn hit_test_resize_handle(pos: egui::Pos2, rect: egui::Rect) -> Option<ResizeHandle> {
    let corners = [
        (ResizeHandle::TopLeft, rect.left_top()),
        (ResizeHandle::TopRight, rect.right_top()),
        (ResizeHandle::BottomRight, rect.right_bottom()),
        (ResizeHandle::BottomLeft, rect.left_bottom()),
    ];
    let mut best: Option<(ResizeHandle, f32)> = None;
    for (h, p) in corners {
        let d = pos.distance(p);
        if d <= HANDLE_HIT_RADIUS && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((h, d));
        }
    }
    if let Some((h, _)) = best {
        return Some(h);
    }

    if pos.y >= rect.min.y - HANDLE_HIT_RADIUS && pos.y <= rect.max.y + HANDLE_HIT_RADIUS {
        if (pos.x - rect.min.x).abs() <= HANDLE_HIT_RADIUS {
            return Some(ResizeHandle::Left);
        }
        if (pos.x - rect.max.x).abs() <= HANDLE_HIT_RADIUS {
            return Some(ResizeHandle::Right);
        }
    }
    if pos.x >= rect.min.x - HANDLE_HIT_RADIUS && pos.x <= rect.max.x + HANDLE_HIT_RADIUS {
        if (pos.y - rect.min.y).abs() <= HANDLE_HIT_RADIUS {
            return Some(ResizeHandle::Top);
        }
        if (pos.y - rect.max.y).abs() <= HANDLE_HIT_RADIUS {
            return Some(ResizeHandle::Bottom);
        }
    }
    None
}

fn opposite_anchor_pos(handle: ResizeHandle, rect: egui::Rect) -> egui::Pos2 {
    match handle {
        ResizeHandle::TopLeft => rect.right_bottom(),
        ResizeHandle::TopRight => rect.left_bottom(),
        ResizeHandle::BottomRight => rect.left_top(),
        ResizeHandle::BottomLeft => rect.right_top(),
        ResizeHandle::Left => egui::pos2(rect.max.x, rect.center().y),
        ResizeHandle::Right => egui::pos2(rect.min.x, rect.center().y),
        ResizeHandle::Top => egui::pos2(rect.center().x, rect.max.y),
        ResizeHandle::Bottom => egui::pos2(rect.center().x, rect.min.y),
    }
}

fn resize_view_from_drag(
    handle: ResizeHandle,
    anchor_board: Point,
    cur_board: Point,
    viewport: ViewportSize,
    fallback_nm_per_px: f64,
) -> (Point, f64) {
    let vw = viewport.width.max(1.0);
    let vh = viewport.height.max(1.0);
    let new_nm_per_px = match handle {
        ResizeHandle::TopLeft => {
            let dx = (anchor_board.x - cur_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            let dy = (anchor_board.y - cur_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            (dx / vw).max(dy / vh)
        }
        ResizeHandle::TopRight => {
            let dx = (cur_board.x - anchor_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            let dy = (anchor_board.y - cur_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            (dx / vw).max(dy / vh)
        }
        ResizeHandle::BottomRight => {
            let dx = (cur_board.x - anchor_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            let dy = (cur_board.y - anchor_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            (dx / vw).max(dy / vh)
        }
        ResizeHandle::BottomLeft => {
            let dx = (anchor_board.x - cur_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            let dy = (cur_board.y - anchor_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            (dx / vw).max(dy / vh)
        }
        ResizeHandle::Left => {
            let dx = (anchor_board.x - cur_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            dx / vw
        }
        ResizeHandle::Right => {
            let dx = (cur_board.x - anchor_board.x).max(MIN_RESIZE_SPAN_NM) as f64;
            dx / vw
        }
        ResizeHandle::Top => {
            let dy = (anchor_board.y - cur_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            dy / vh
        }
        ResizeHandle::Bottom => {
            let dy = (cur_board.y - anchor_board.y).max(MIN_RESIZE_SPAN_NM) as f64;
            dy / vh
        }
    };

    let scale = if new_nm_per_px.is_finite() && new_nm_per_px > 0.0 {
        new_nm_per_px.clamp(MIN_NM_PER_PX, MAX_NM_PER_PX)
    } else {
        fallback_nm_per_px
    };

    let half_w = (vw * scale * 0.5).round() as i64;
    let half_h = (vh * scale * 0.5).round() as i64;
    let center = match handle {
        ResizeHandle::TopLeft => Point::new(
            anchor_board.x.saturating_sub(half_w),
            anchor_board.y.saturating_sub(half_h),
        ),
        ResizeHandle::TopRight => Point::new(
            anchor_board.x.saturating_add(half_w),
            anchor_board.y.saturating_sub(half_h),
        ),
        ResizeHandle::BottomRight => Point::new(
            anchor_board.x.saturating_add(half_w),
            anchor_board.y.saturating_add(half_h),
        ),
        ResizeHandle::BottomLeft => Point::new(
            anchor_board.x.saturating_sub(half_w),
            anchor_board.y.saturating_add(half_h),
        ),
        ResizeHandle::Left => Point::new(anchor_board.x.saturating_sub(half_w), anchor_board.y),
        ResizeHandle::Right => Point::new(anchor_board.x.saturating_add(half_w), anchor_board.y),
        ResizeHandle::Top => Point::new(anchor_board.x, anchor_board.y.saturating_sub(half_h)),
        ResizeHandle::Bottom => Point::new(anchor_board.x, anchor_board.y.saturating_add(half_h)),
    };
    (center, scale)
}

fn image_to_color_image(img: ticad_render::Image) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [img.width as usize, img.height as usize],
        &img.rgba,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_overview_view() -> View {
        ViewRequest {
            center_mm: Some((50.0, 40.0)),
            size_mm: Some((100.0, 80.0)),
            px: Some((200, 160)),
            grid: false,
            ..Default::default()
        }
        .resolve(&Board::new(), &TokenModel::default())
    }

    #[test]
    fn board_overview_round_trip() {
        let ov = sample_overview_view();
        let img_rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 160.0));
        let pt = Point::new(mm_f64(35.0), mm_f64(60.0));
        let pos = board_to_overview(pt, &ov, img_rect);
        let back = overview_to_board(pos, &ov, img_rect);
        assert!(
            (back.x - pt.x).abs() <= 1_000,
            "x mismatch: {back:?} vs {pt:?}"
        );
        assert!(
            (back.y - pt.y).abs() <= 1_000,
            "y mismatch: {back:?} vs {pt:?}"
        );
    }

    #[test]
    fn view_rect_follows_flipped_view() {
        let ov = sample_overview_view();
        let img_rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 160.0));
        let viewport = ViewportSize::new(800.0, 600.0);
        let mut vs = ViewState {
            center: Point::new(mm_f64(50.0), mm_f64(40.0)),
            nm_per_px: 50_000.0,
            rotation_deg: 0.0,
            mirrored: false,
        };
        let r_normal = view_rect_in_overview(&vs, viewport, &ov, img_rect);
        vs.mirrored = true;
        let r_flipped = view_rect_in_overview(&vs, viewport, &ov, img_rect);
        assert!((r_normal.min.x - r_flipped.min.x).abs() < 1e-3);
        assert!((r_normal.max.x - r_flipped.max.x).abs() < 1e-3);

        vs.center.x += mm_f64(10.0);
        let r_shifted = view_rect_in_overview(&vs, viewport, &ov, img_rect);
        assert!(
            r_shifted.center().x > r_flipped.center().x + 15.0,
            "flipped view rect must follow +X board center shift"
        );
    }

    #[test]
    fn drag_pan_and_resize_zoom_math() {
        let start_center = Point::new(mm_f64(50.0), mm_f64(40.0));
        let p0 = Point::new(mm_f64(48.0), mm_f64(39.0));
        let p1 = Point::new(mm_f64(58.0), mm_f64(44.0));
        let panned = pan_center_from_drag(start_center, p0, p1);
        assert_eq!(panned, Point::new(mm_f64(60.0), mm_f64(45.0)));

        let viewport = ViewportSize::new(800.0, 600.0);
        let anchor = Point::new(mm_f64(20.0), mm_f64(10.0));
        let smaller = Point::new(mm_f64(40.0), mm_f64(25.0));
        let (_, scale_in) = resize_view_from_drag(
            ResizeHandle::BottomRight,
            anchor,
            smaller,
            viewport,
            50_000.0,
        );
        let larger = Point::new(mm_f64(80.0), mm_f64(55.0));
        let (_, scale_out) = resize_view_from_drag(
            ResizeHandle::BottomRight,
            anchor,
            larger,
            viewport,
            50_000.0,
        );
        assert!(scale_in < scale_out);
    }
}
