//! The 3D mode of the board view (T4.088, REQ_LIB_120, ARCH_3D_001).
//!
//! It is drawn in the canvas pane by the canvas's own device: [`view3d_ui`] shows the picture and
//! takes pointer input, [`handle_key`] the keys, and a [`View3dRenderer`] per view draws after
//! the UI pass, only when the camera, the scene, the colours or the size changed (UIG-109). The
//! pipelines are made and the scene is built and uploaded on the renderer's own thread, the scene
//! patched from the change sets, so the UI thread never waits for them (UIG-107); until a scene
//! arrives the previous picture stays.
//!
//! Pointer (UIG-085, UIG-088): drag orbits; drag with the pan button (and the middle button)
//! pans; the wheel and a pinch zoom about the pointer; Shift+wheel and Ctrl+wheel pan; a
//! touchpad scroll pans. Keys: arrows orbit, Shift+arrows pan, + and - (or Page Up and Page
//! Down) zoom, Home frames the board, Escape returns to 2D.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use ticad_3d::render::{Palette, Renderer3d, SceneBuffers, Target3d, BODY_COLOR};
use ticad_3d::{Camera, ModelCache, Models, Preset, Scene3d};
use ticad_core::{ChangeSet, Snapshot};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::commands::view3d::board_box;
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_edit::view_pan::{PanDragButton, WheelAction};
use ticad_model::{Board, LayerId};
use ticad_render::Gpu;

use crate::app::ShellState;

/// Degrees the camera turns per pixel dragged.
const DRAG_DEG_PER_PX: f64 = 0.5;
/// Degrees an arrow key turns the camera.
const KEY_ORBIT_DEG: f64 = 15.0;
/// The part of the view a Shift+arrow key pans by.
const KEY_PAN_FRACTION: f64 = 0.1;
/// The factor of a zoom key.
const KEY_ZOOM: f64 = 1.25;
/// The scale of the throw-away 2D view that the 2D wheel rules are applied to.
const PROBE_NM_PER_PX: f64 = 100_000.0;

/// What the shell keeps for the 3D view between the UI pass and the drawing after it.
#[derive(Default)]
pub(crate) struct View3dShown {
    /// The pixels the pane wants, while the view is in 3D.
    want_px: Option<(u32, u32)>,
    /// The picture drawn last.
    texture: Option<egui::TextureId>,
    /// The latest commit's change set.
    pub(crate) changes: Option<Arc<ChangeSet>>,
    /// Scenes asked for and not yet built.
    building: Option<Arc<AtomicUsize>>,
}

impl View3dShown {
    pub(crate) fn is_pending(&self) -> bool {
        self.building.as_ref().is_some_and(|n| n.load(Ordering::Acquire) > 0)
    }
}

/// Changes the 3D camera of `state`'s view; nothing while the view is in 2D.
fn steer(state: &ShellState, f: impl FnOnce(&mut Camera, (f64, f64))) {
    if let Some(view) = &state.view_handle
        && view.camera3d().is_some()
    {
        view.move_camera3d(f);
    }
}

fn close(state: &ShellState) {
    if let Some(view) = &state.view_handle {
        view.close_3d();
    }
}

fn show_preset(state: &ShellState, preset: Preset) {
    let bounds = state.snapshot.as_ref().and_then(|s| board_box(s));
    let margin = state
        .prefs_handle()
        .map_or(ticad_edit::view_fit::DEFAULT_FIT_MARGIN, ticad_edit::view_fit::fit_margin_from_prefs);
    steer(state, |camera, viewport| {
        camera.set_preset(preset);
        if preset == Preset::Fit
            && let Some((lo, hi)) = bounds
        {
            camera.fit(lo, hi, viewport, margin);
        }
    });
}

/// Whether `state`'s board view is in 3D.
pub fn is_open(state: &ShellState) -> bool {
    state.view_handle.as_ref().is_some_and(|v| v.camera3d().is_some())
}

/// Takes a key pressed on the canvas while the view is in 3D; `true` if it was one of the 3D
/// view's keys.
pub(crate) fn handle_key(state: &ShellState, key: egui::Key, modifiers: egui::Modifiers) -> bool {
    use egui::Key;
    if modifiers.ctrl || modifiers.alt || modifiers.mac_cmd || !is_open(state) {
        return false;
    }
    let arrow = match key {
        Key::ArrowLeft => Some((1.0, 0.0)),
        Key::ArrowRight => Some((-1.0, 0.0)),
        Key::ArrowUp => Some((0.0, -1.0)),
        Key::ArrowDown => Some((0.0, 1.0)),
        _ => None,
    };
    if let Some((x, y)) = arrow {
        steer(state, |camera, viewport| {
            if modifiers.shift {
                camera.pan(x * KEY_PAN_FRACTION * viewport.0, -y * KEY_PAN_FRACTION * viewport.1, viewport);
            } else {
                camera.orbit(x * KEY_ORBIT_DEG, y * KEY_ORBIT_DEG);
            }
        });
        return true;
    }
    match key {
        Key::Plus | Key::Equals | Key::PageUp => steer(state, |c, vp| c.zoom(KEY_ZOOM, vp)),
        Key::Minus | Key::PageDown => steer(state, |c, vp| c.zoom(1.0 / KEY_ZOOM, vp)),
        Key::Home => show_preset(state, Preset::Fit),
        Key::Escape => close(state),
        _ => return false,
    }
    true
}

fn pan_button(state: &ShellState) -> Option<egui::PointerButton> {
    match state.mouse_pan_map().drag_button {
        PanDragButton::Left => Some(egui::PointerButton::Primary),
        PanDragButton::Middle => Some(egui::PointerButton::Middle),
        PanDragButton::Right => Some(egui::PointerButton::Secondary),
        PanDragButton::None => None,
    }
}

fn drag(state: &ShellState, response: &egui::Response) {
    use egui::PointerButton::{Middle, Primary, Secondary};
    let pan = pan_button(state);
    let delta = response.drag_delta();
    if delta == egui::Vec2::ZERO {
        return;
    }
    let (dx, dy) = (f64::from(delta.x), f64::from(delta.y));
    for button in [Primary, Middle, Secondary] {
        if !response.dragged_by(button) {
            continue;
        }
        // The second button orbits when the first is taken for panning.
        let pans = pan == Some(button) || button == Middle || (button == Secondary && pan != Some(Primary));
        steer(state, |camera, viewport| {
            if pans {
                camera.pan(dx, dy, viewport);
            } else {
                camera.orbit(-dx * DRAG_DEG_PER_PX, dy * DRAG_DEG_PER_PX);
            }
        });
        break;
    }
}

/// Wheel, touchpad and pinch input, by the rules of the 2D canvas.
fn scroll(ui: &egui::Ui, state: &ShellState, rect: egui::Rect) {
    let events = ui.input(|i| i.events.clone());
    let pointer = ui.input(|i| i.pointer.hover_pos()).unwrap_or_else(|| rect.center());
    let anchor = (f64::from(pointer.x - rect.min.x), f64::from(pointer.y - rect.min.y));
    let pan_map = state.mouse_pan_map();
    let touchpad = crate::touchpad::touchpad_settings(state);
    let zoom_settings = state.zoom_settings();
    let viewport = ViewportSize::new(f64::from(rect.width()), f64::from(rect.height()));
    let probe = ViewState { nm_per_px: PROBE_NM_PER_PX, ..ViewState::default() };
    let zoomed = |next: ViewState| probe.nm_per_px / next.nm_per_px;
    let wheel_factor = |scroll_y: f32| {
        zoomed(ticad_edit::view_zoom::wheel_zoom(
            &probe,
            f64::from(scroll_y),
            ScreenPoint::new(anchor.0, anchor.1),
            viewport,
            zoom_settings,
        ))
    };
    let zoom = |factor: f64| steer(state, |c, vp| c.zoom_at(factor, anchor, vp));
    for event in events {
        match event {
            egui::Event::MouseWheel { unit, delta, source, modifiers, .. } => {
                let scale = match unit {
                    egui::MouseWheelUnit::Point => 1.0,
                    egui::MouseWheelUnit::Line => 24.0,
                    egui::MouseWheelUnit::Page => rect.height(),
                };
                let mods = crate::input::map_tool_modifiers(modifiers);
                let from_touchpad = crate::touchpad::is_touchpad_source(source, unit);
                if from_touchpad && !mods.any() {
                    if let Some(by) = crate::touchpad::touchpad_pan_delta(delta, scale, touchpad) {
                        steer(state, |c, vp| c.pan(by.x, by.y, vp));
                    }
                } else if from_touchpad && mods.ctrl && !mods.shift && !mods.alt {
                    zoom(wheel_factor(delta.y * scale));
                } else {
                    match pan_map.resolve_wheel_action(mods) {
                        Some(WheelAction::Zoom) => zoom(wheel_factor(delta.y * scale)),
                        Some(WheelAction::Pan(_)) => {
                            let d = if delta.y != 0.0 { delta.y } else { delta.x };
                            let flat = ViewState { nm_per_px: PROBE_NM_PER_PX, ..ViewState::default() };
                            if let Some(next) = pan_map.wheel_pan(&flat, f64::from(d * scale), mods) {
                                // The 2D centre moved one way, so the picture moves the other.
                                let by = |v: i64| -(v as f64) / PROBE_NM_PER_PX;
                                steer(state, |c, vp| c.pan(by(next.center.x), by(next.center.y), vp));
                            }
                        }
                        None => {}
                    }
                }
            }
            egui::Event::Zoom(factor) => {
                if let Some(next) = crate::touchpad::apply_pinch_zoom(
                    &probe,
                    factor,
                    ScreenPoint::new(anchor.0, anchor.1),
                    viewport,
                    touchpad,
                ) {
                    zoom(zoomed(next));
                }
            }
            _ => {}
        }
    }
}

/// The buttons over the view: back to 2D and the preset views.
fn buttons(ui: &mut egui::Ui, state: &ShellState, rect: egui::Rect, view: &egui::Response) {
    let space = state.ui_tokens.space_m;
    let area = rect.shrink(space);
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        egui::Frame::new()
            .fill(state.ui_tokens.bg_window)
            .inner_margin(egui::Margin::same(state.ui_tokens.space_m.round() as i8 / 2))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let back = crate::tr!("view3d-2d", context: "Button that returns the 3D board view to 2D");
                    if ui.button(back).clicked() {
                        close(state);
                        view.request_focus();
                    }
                    ui.separator();
                    for preset in Preset::ALL {
                        let label = match preset {
                            Preset::Top => crate::tr!("view3d-top", context: "3D preset view button: from above"),
                            Preset::Bottom => crate::tr!("view3d-bottom", context: "3D preset view button: from below"),
                            Preset::Front => crate::tr!("view3d-front", context: "3D preset view button: from the front"),
                            Preset::Back => crate::tr!("view3d-back", context: "3D preset view button: from the back"),
                            Preset::Left => crate::tr!("view3d-left", context: "3D preset view button: from the left"),
                            Preset::Right => crate::tr!("view3d-right", context: "3D preset view button: from the right"),
                            Preset::Isometric => crate::tr!("view3d-isometric", context: "3D preset view button: isometric"),
                            Preset::Fit => crate::tr!("view3d-fit", context: "3D view button: frame the whole board"),
                        };
                        if ui.button(label).clicked() {
                            show_preset(state, preset);
                            view.request_focus();
                        }
                    }
                });
            });
    });
}

/// The canvas pane in 3D: the picture in `rect`, pointer input from `response`, the buttons.
pub(crate) fn view3d_ui(
    ui: &mut egui::Ui,
    state: &mut ShellState,
    rect: egui::Rect,
    response: &egui::Response,
    want_px: (u32, u32),
) {
    state.view3d.want_px = Some(want_px);
    state.editor.clear_cursor();
    if let Some(view) = &state.view_handle {
        view.set_context(ViewportSize::new(f64::from(rect.width()), f64::from(rect.height())), None);
    }
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    drag(state, response);
    if response.contains_pointer() {
        scroll(ui, state, rect);
    }
    if let Some(texture) = state.view3d.texture {
        ui.painter().image(
            texture,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            state.ui_tokens.image_tint,
        );
    }
    buttons(ui, state, rect, response);
}

/// The colours of the 3D view: the canvas theme's layer colours.
fn palette(theme: &CanvasTheme, board: &Board) -> Palette {
    let layers = board.copper_stack().into_iter().chain([
        LayerId::F_MASK,
        LayerId::B_MASK,
        LayerId::F_SILKS,
        LayerId::B_SILKS,
        LayerId::F_PASTE,
        LayerId::B_PASTE,
    ]);
    Palette {
        body: BODY_COLOR,
        layers: layers.map(|l| (l, theme.layer_color(l).to_f32_rgba())).collect(),
    }
}

struct Job {
    snapshot: Arc<Snapshot>,
    changes: Option<Arc<ChangeSet>>,
    palette: Palette,
    path: Option<PathBuf>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// What a scene was asked for: the same again needs no new one.
#[derive(PartialEq)]
struct Asked {
    board: *const Board,
    rev: u64,
    palette: Palette,
}

/// The thread that makes the renderer of one view, keeps its scene and uploads it.
struct Worker {
    /// Set before the first scene is built.
    renderer: Arc<OnceLock<Arc<Renderer3d>>>,
    tx: Sender<Job>,
    rx: Receiver<Arc<SceneBuffers>>,
    /// Jobs sent and not finished. The thread wakes the UI before it counts one down.
    building: Arc<AtomicUsize>,
}

impl Worker {
    fn new(gpu: Gpu) -> Worker {
        let shared = Arc::new(OnceLock::new());
        let made_renderer = shared.clone();
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel();
        let building = Arc::new(AtomicUsize::new(0));
        let counter = building.clone();
        let _ = std::thread::Builder::new().name("ticad-scene3d".into()).spawn(move || {
            // Shader and pipeline creation can take longer than a frame.
            let renderer = made_renderer.get_or_init(|| Arc::new(Renderer3d::new(&gpu))).clone();
            let cache = Arc::new(ModelCache::default());
            let mut kept: Option<(Scene3d, Arc<Snapshot>, Option<PathBuf>)> = None;
            let mut buffers: Option<Arc<SceneBuffers>> = None;
            while let Ok(mut job) = jobs.recv() {
                let mut taken = 1;
                while let Ok(newer) = jobs.try_recv() {
                    job = newer;
                    taken += 1;
                }
                let made = catch_unwind(AssertUnwindSafe(|| {
                    // A scene of another board, or of a later revision, is built again.
                    let old = kept.take().filter(|(scene, shown, path)| {
                        *path == job.path
                            && (Arc::ptr_eq(&shown.board, &job.snapshot.board) || job.snapshot.rev > scene.rev())
                    });
                    let scene = match (old, &job.changes) {
                        (Some((scene, shown, _)), _) if Arc::ptr_eq(&shown.board, &job.snapshot.board) => scene,
                        (Some((mut scene, ..)), Some(changes)) => {
                            scene.update(&job.snapshot, changes);
                            scene
                        }
                        _ => {
                            let models = Arc::new(Models::with_cache(job.path.as_deref(), cache.clone()));
                            Scene3d::build_with(&job.snapshot, models)
                        }
                    };
                    let uploaded = Arc::new(renderer.upload(&gpu, &scene, &job.palette, buffers.as_deref()));
                    (scene, uploaded)
                }));
                if let Ok((scene, uploaded)) = made {
                    kept = Some((scene, job.snapshot.clone(), job.path.clone()));
                    buffers = Some(uploaded.clone());
                    if done.send(uploaded).is_err() {
                        break;
                    }
                }
                (job.wake)();
                counter.fetch_sub(taken, Ordering::AcqRel);
            }
        });
        Worker { renderer: shared, tx, rx, building }
    }
}

/// What the picture shows: the same again needs no drawing.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    scene: Option<u64>,
    camera: Camera,
    size: (u32, u32),
    background: [f32; 3],
}

/// The 3D view of one board view: its scene thread and its picture.
#[derive(Default)]
pub(crate) struct View3dRenderer {
    worker: Option<Worker>,
    asked: Option<(Asked, Arc<Board>)>,
    buffers: Option<Arc<SceneBuffers>>,
    target: Option<(Target3d, egui::TextureId)>,
    drawn: Option<Drawn>,
}

impl View3dRenderer {
    /// Frees the picture.
    pub(crate) fn release(&mut self, egui_renderer: &mut egui_wgpu::Renderer) {
        if let Some((_, id)) = self.target.take() {
            egui_renderer.free_texture(&id);
        }
        self.drawn = None;
    }

    /// After a UI pass: asks for the scene of the state's snapshot and draws the view. Returns
    /// `true` if the picture changed, so that another frame shows it.
    pub(crate) fn frame(&mut self, gpu: &Gpu, egui_renderer: &mut egui_wgpu::Renderer, state: &mut ShellState) -> bool {
        let want_px = state.view3d.want_px.take();
        let Some(camera) = state.view_handle.as_ref().and_then(|v| v.camera3d()) else {
            self.release(egui_renderer);
            state.view3d.texture = None;
            return false;
        };
        let Some(snapshot) = state.snapshot.clone() else {
            return false;
        };
        let worker = self.worker.get_or_insert_with(|| Worker::new(gpu.clone()));
        state.view3d.building = Some(worker.building.clone());

        let (_, theme) = state.appearance_and_theme();
        let background = theme.to_background_rgb();
        let asked = Asked {
            board: Arc::as_ptr(&snapshot.board),
            rev: snapshot.rev,
            palette: palette(&theme, &snapshot.board),
        };
        if self.asked.as_ref().is_none_or(|(a, _)| *a != asked) {
            let job = Job {
                snapshot: snapshot.clone(),
                changes: state.view3d.changes.clone(),
                palette: asked.palette.clone(),
                path: state.board_path.clone(),
                wake: state.async_wake(),
            };
            worker.building.fetch_add(1, Ordering::AcqRel);
            if worker.tx.send(job).is_err() {
                worker.building.fetch_sub(1, Ordering::AcqRel);
            }
            self.asked = Some((asked, snapshot.board.clone()));
        }
        while let Ok(buffers) = worker.rx.try_recv() {
            self.buffers = Some(buffers);
        }

        // The first scene's wake draws, once the thread has made the renderer.
        let Some(renderer) = worker.renderer.get() else {
            return false;
        };

        // A view that is not on screen keeps its scene current and its picture as it was.
        let Some((width, height)) = want_px.filter(|&(w, h)| w > 0 && h > 0) else {
            return false;
        };
        let resized = self.target.as_ref().is_none_or(|(t, _)| t.size() != (width, height));
        if resized {
            let target = renderer.target(gpu, width, height);
            let id = match self.target.take() {
                Some((_, id)) => {
                    egui_renderer.update_egui_texture_from_wgpu_texture(
                        &gpu.device,
                        target.view(),
                        wgpu::FilterMode::Nearest,
                        id,
                    );
                    id
                }
                None => egui_renderer.register_native_texture(&gpu.device, target.view(), wgpu::FilterMode::Nearest),
            };
            self.target = Some((target, id));
            self.drawn = None;
        }
        let Some((target, id)) = &self.target else {
            return false;
        };
        let first_shown = state.view3d.texture != Some(*id);
        state.view3d.texture = Some(*id);
        let drawn = Drawn {
            scene: self.buffers.as_ref().map(|b| b.serial()),
            camera,
            size: (width, height),
            background,
        };
        if self.drawn == Some(drawn) {
            return first_shown;
        }
        renderer.draw(gpu, self.buffers.as_deref(), &camera, background, target);
        self.drawn = Some(drawn);
        state.view3d_draws += 1;
        true
    }
}
