//! ticad's GPU UI: winit + wgpu, egui panels, and the board canvas drawn by the very same
//! renderer the AI `view` tool uses. Humans route through the same route-mode API as models,
//! and an agent pane runs the native harness on a branch you can accept or discard.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Instant;
use ticad_engine::Engine;
use ticad_model::{to_mm, Board, LayerId, Point};
use ticad_render::{Gpu, GpuScene, LayerFilter, Scene, Target, View, ViewRequest};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// Window-independent rendering core (shared by the windowed app and headless snapshots).
struct Core {
    gpu: Gpu,
    egui_ctx: egui::Context,
    egui_renderer: egui_wgpu::Renderer,
    canvas: Option<(Target, egui::TextureId)>,
    canvas_dirty: bool,
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    core: Core,
}

#[derive(PartialEq, Clone, Copy)]
enum Tool {
    Select,
    Route,
    Move,
}

/// Agent run control, shared with the agent thread.
const AGENT_RUN: u8 = 0;
const AGENT_PAUSE: u8 = 1;
const AGENT_STEP: u8 = 2;
const AGENT_STOP: u8 = 3;

enum AgentMsg {
    Log(String),
    Snapshot(Board),
    /// The region the agent last looked at (centre mm, size mm, vision tokens).
    View((f64, f64), (f64, f64), u32),
    Done(Board, String),
}

pub use ticad_core::latency;
mod live;
pub use live::Live;

struct Ui {
    engine: Engine,
    /// Other sessions this GUI serves, follows or watches.
    remote: Vec<live::Remote>,
    center: (f64, f64),
    mm_per_px: f64,
    fitted: bool,
    active: Option<LayerId>,
    filter: LayerFilter,
    highlight: Option<String>,
    tool: Tool,
    console: String,
    log: Vec<String>,
    hover: String,
    drc: Vec<String>,
    net_query: String,
    ratsnest: Vec<(Point, Point)>,
    ratsnest_rev: u64,
    /// Board being displayed instead of the session's (agent branch preview).
    preview: Option<(Board, Arc<GpuScene>)>,
    agent_goal: String,
    agent_rx: Option<Receiver<AgentMsg>>,
    agent_result: Option<Board>,
    frame_ms: f32,
    /// Placement density heatmap overlay, cached per (board revision, visible region).
    heat: bool,
    heat_cache: Option<((u64, i64, i64, i64), ticad_engine::HeatGrid)>,
    /// Inspector text for the item last clicked in Select mode.
    inspect: String,
    /// Footprint being dragged: (reference, pointer start mm, original position).
    moving: Option<(String, (f64, f64), Point)>,
    /// Pointer position while dragging (mm).
    drag_now: (f64, f64),
    selected_fp: Option<String>,
    ck_name: String,
    agent_ctl: Option<Arc<AtomicU8>>,
    agent_view: Option<((f64, f64), (f64, f64), u32)>,
}

pub struct App {
    gfx: Option<Gfx>,
    ui: Ui,
    probe: Option<(latency::LatencyProbe, PathBuf)>,
    /// Events received so far, and the first one not yet reported as presented.
    events_in: u64,
    events_out: u64,
}

impl App {
    pub fn new(board: Option<PathBuf>) -> App {
        Self::with_live(board, Live::default())
    }

    pub fn with_live(board: Option<PathBuf>, live: Live) -> App {
        // The system font index is scanned here, off the UI thread, so the first text in an
        // outline font does not pay for it in a preview.
        std::thread::spawn(|| ticad_model::font::FontDb::system().prepare());
        let mut engine = ticad_dsl::front_end_engine();
        let mut log = vec!["ticad — wheel: zoom, drag: pan, click: inspect. R: route tool, Esc: select.".to_string()];
        let has_board = board.is_some();
        if let Some(p) = board {
            match engine.open(&p) {
                Ok(info) => log.push(info),
                Err(e) => log.push(format!("open failed: {e}")),
            }
        }
        let mut remote = Vec::new();
        if let Some(port) = &live.serve {
            remote.push(live::Remote::serve(port));
            log.push(format!("serving this board on 127.0.0.1:{port}: `ticad send {port} < script.tl` edits what you see"));
        }
        if let Some(port) = &live.attach {
            remote.push(live::Remote::attach(port));
            log.push(format!("following `ticad serve {port}`: the board updates after every change there (edits here are not sent back)"));
        } else if live.watch && has_board {
            remote.push(live::Remote::watch());
        }
        let probe = live.latency_report.clone().map(|p| (latency::LatencyProbe::new(1 << 16), p));
        App {
            gfx: None,
            probe,
            events_in: 0,
            events_out: 0,
            ui: Ui {
                engine,
                remote,
                center: (0.0, 0.0),
                mm_per_px: 0.1,
                fitted: false,
                active: None,
                filter: LayerFilter::Default,
                highlight: None,
                tool: Tool::Select,
                console: String::new(),
                log,
                hover: String::new(),
                drc: Vec::new(),
                net_query: String::new(),
                ratsnest: Vec::new(),
                ratsnest_rev: u64::MAX,
                preview: None,
                agent_goal: "Route all unrouted connections without design-rule violations.".into(),
                agent_rx: None,
                agent_result: None,
                frame_ms: 0.0,
                heat: false,
                heat_cache: None,
                inspect: String::new(),
                moving: None,
                drag_now: (0.0, 0.0),
                selected_fp: None,
                ck_name: "ck1".into(),
                agent_ctl: None,
                agent_view: None,
            },
        }
    }
}

pub fn run(board: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    run_live(board, Live { watch: true, ..Default::default() })
}

/// The GUI, optionally serving tl, following a server, or watching its file (see [`Live`]).
pub fn run_live(board: Option<PathBuf>, live: Live) -> Result<(), Box<dyn std::error::Error>> {
    let el = EventLoop::new()?;
    let mut app = App::with_live(board, live);
    el.run_app(&mut app)?;
    Ok(())
}

impl ApplicationHandler for App {
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let Some((p, path)) = &self.probe {
            if let Err(e) = p.write_report(path) {
                eprintln!("ticad gui: latency report: {e}");
            }
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("ticad").with_inner_size(winit::dpi::LogicalSize::new(1500.0, 950.0))).expect("window"));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ticad-ui"),
            required_limits: wgpu::Limits { max_buffer_size: adapter.limits().max_buffer_size, ..wgpu::Limits::default() },
            ..Default::default()
        }))
        .expect("device");
        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let gpu = Gpu::from_device(device.clone(), queue.clone(), &adapter.get_info());
        self.ui.engine.set_gpu(gpu.clone());
        let _ = &queue;
        self.ui.log.push(format!("GPU: {}", gpu.adapter_name));
        let egui_ctx = egui::Context::default();
        egui_ctx.set_visuals(egui::Visuals::dark());
        let egui_state = egui_winit::State::new(egui_ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None);
        let egui_renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        self.gfx = Some(Gfx { window, surface, config, egui_state, core: Core { gpu, egui_ctx, egui_renderer, canvas: None, canvas_dirty: false } });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(g) = self.gfx.as_mut() else { return };
        let resp = g.egui_state.on_window_event(&g.window, &event);
        let is_input = matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Ime(_)
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::Touch(_)
        );
        if let (Some((p, _)), true) = (self.probe.as_mut(), is_input) {
            p.input(self.events_in);
            self.events_in += 1;
        }
        match event {
            WindowEvent::CloseRequested => {
                el.exit()
            }
            WindowEvent::Resized(s) => {
                g.config.width = s.width.max(1);
                g.config.height = s.height.max(1);
                g.surface.configure(&g.core.gpu.device, &g.config);
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                self.frame();
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            _ => {
                if resp.repaint {
                    g.window.request_redraw();
                }
            }
        }
    }
}

impl App {
    fn frame(&mut self) {
        let g = self.gfx.as_mut().unwrap();
        let raw = g.egui_state.take_egui_input(&g.window);
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                g.surface.configure(&g.core.gpu.device, &g.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let out = g.core.run(&mut self.ui, raw, &view, [g.config.width, g.config.height]);
        g.egui_state.handle_platform_output(&g.window, out);
        g.core.gpu.queue.present(frame);
        if let Some((p, _)) = self.probe.as_mut() {
            while self.events_out < self.events_in {
                p.presented(self.events_out);
                self.events_out += 1;
            }
        }
        if g.core.canvas_dirty {
            g.window.request_redraw();
        }
    }
}

impl Core {
    /// One UI frame: egui layout, board canvas draw, egui paint into `target_view`.
    fn run(&mut self, ui: &mut Ui, raw: egui::RawInput, target_view: &wgpu::TextureView, size: [u32; 2]) -> egui::PlatformOutput {
        let t0 = Instant::now();
        let canvas_tex = self.canvas.as_ref().map(|c| (c.1, c.0.size));
        let mut want_canvas: Option<(u32, u32)> = None;
        let mut view_for_draw: Option<View> = None;
        let out = self.egui_ctx.clone().run_ui(raw, |root| {
            let ctx = &root.ctx().clone();
            ui.pump_agent();
            ui.pump_remote();
            panels(root, ui);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(root, |p| {
                let rect = p.available_rect_before_wrap();
                let ppp = ctx.pixels_per_point();
                let px = ((rect.width() * ppp) as u32, (rect.height() * ppp) as u32);
                want_canvas = Some(px);
                let resp = p.allocate_rect(rect, egui::Sense::click_and_drag());
                if let Some(v) = ui.canvas(ctx, &resp, rect, ppp, px) {
                    view_for_draw = Some(v);
                }
                if let Some((id, size)) = canvas_tex {
                    if size == px {
                        p.painter().image(id, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                }
                ui.overlays(p.painter(), rect, ppp);
            });
        });
        self.canvas_dirty = false;
        if let Some(px) = want_canvas {
            if px.0 > 0 && px.1 > 0 {
                let realloc = self.canvas.as_ref().is_none_or(|c| c.0.size != px);
                if realloc {
                    let t = self.gpu.target(px.0, px.1);
                    let id = match self.canvas.take() {
                        Some((_, id)) => {
                            self.egui_renderer.update_egui_texture_from_wgpu_texture(&self.gpu.device, &t.view, wgpu::FilterMode::Nearest, id);
                            id
                        }
                        None => self.egui_renderer.register_native_texture(&self.gpu.device, &t.view, wgpu::FilterMode::Nearest),
                    };
                    self.canvas = Some((t, id));
                    self.canvas_dirty = true;
                }
                if let (Some(v), Some((t, _))) = (&view_for_draw, &self.canvas) {
                    if let Some(scene) = ui.scene_for_draw() {
                        let mut v = v.clone();
                        v.px = t.size;
                        self.gpu.draw(&scene, &v, t);
                    }
                }
            }
        }
        let jobs = self.egui_ctx.tessellate(out.shapes, out.pixels_per_point);
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: out.pixels_per_point };
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let extra = self.egui_renderer.update_buffers(&self.gpu.device, &self.gpu.queue, &mut enc, &jobs, &sd);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.02, g: 0.02, b: 0.03, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.egui_renderer.render(&mut pass, &jobs, &sd);
        }
        self.gpu.queue.submit(extra.into_iter().chain([enc.finish()]));
        for id in &out.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        ui.frame_ms = ui.frame_ms * 0.9 + t0.elapsed().as_secs_f32() * 100.0;
        out.platform_output
    }
}

/// Render the UI headlessly (no window) for `frames` frames and save a PNG — used to verify
/// the UI on machines without a display, and for docs.
pub fn snapshot(board: Option<PathBuf>, out: &std::path::Path, size: [u32; 2], tl: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let gpu = Gpu::new(None)?;
    let mut app = App::new(board);
    app.ui.engine.set_gpu(gpu.clone());
    for line in tl {
        if let Some(r) = ticad_dsl::exec_line(&mut app.ui.engine, line) {
            app.ui.log.push(ticad_dsl::summarize(&[r]).trim_end().to_owned());
        }
    }
    let egui_ctx = egui::Context::default();
    egui_ctx.set_visuals(egui::Visuals::dark());
    let fmt = wgpu::TextureFormat::Rgba8Unorm;
    let egui_renderer = egui_wgpu::Renderer::new(&gpu.device, fmt, egui_wgpu::RendererOptions::default());
    let mut core = Core { gpu: gpu.clone(), egui_ctx, egui_renderer, canvas: None, canvas_dirty: false };
    let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: fmt,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    for i in 0..4 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32))),
            time: Some(i as f64 * 0.016),
            ..Default::default()
        };
        core.run(&mut app.ui, raw, &view, size);
    }
    let img = ticad_render::gpu::read_texture(&gpu, &tex, size[0], size[1]);
    std::fs::write(out, img.to_png())?;
    Ok(())
}

impl Ui {
    fn board(&self) -> Option<&Board> {
        if let Some((b, _)) = &self.preview {
            return Some(b);
        }
        self.engine.board().ok()
    }

    fn scene_for_draw(&mut self) -> Option<Arc<GpuScene>> {
        if let Some((_, s)) = &self.preview {
            return Some(s.clone());
        }
        self.engine.gpu_scene().ok()
    }

    fn screen_to_mm(&self, rect: egui::Rect, ppp: f32, p: egui::Pos2) -> (f64, f64) {
        let dx = (p.x - rect.center().x) as f64 * ppp as f64 * self.mm_per_px;
        let dy = (p.y - rect.center().y) as f64 * ppp as f64 * self.mm_per_px;
        (self.center.0 + dx, self.center.1 + dy)
    }

    fn mm_to_screen(&self, rect: egui::Rect, ppp: f32, x: f64, y: f64) -> egui::Pos2 {
        egui::pos2(
            rect.center().x + ((x - self.center.0) / self.mm_per_px / ppp as f64) as f32,
            rect.center().y + ((y - self.center.1) / self.mm_per_px / ppp as f64) as f32,
        )
    }

    /// Handle canvas input and produce the view to draw.
    fn canvas(&mut self, ctx: &egui::Context, resp: &egui::Response, rect: egui::Rect, ppp: f32, px: (u32, u32)) -> Option<View> {
        let b = self.board()?.clone();
        if !self.fitted && px.0 > 0 {
            let bb = b.bbox();
            self.center = (to_mm(bb.center().x), to_mm(bb.center().y));
            self.mm_per_px = (to_mm(bb.width()) / px.0 as f64).max(to_mm(bb.height()) / px.1 as f64) * 1.08;
            self.fitted = true;
        }
        if resp.dragged_by(egui::PointerButton::Middle) || (resp.dragged_by(egui::PointerButton::Primary) && self.tool == Tool::Select) {
            let d = resp.drag_delta();
            self.center.0 -= d.x as f64 * ppp as f64 * self.mm_per_px;
            self.center.1 -= d.y as f64 * ppp as f64 * self.mm_per_px;
        }
        if let Some(hp) = resp.hover_pos() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let before = self.screen_to_mm(rect, ppp, hp);
                self.mm_per_px *= (-(scroll as f64) * 0.0025).exp();
                self.mm_per_px = self.mm_per_px.clamp(1e-5, 10.0);
                let after = self.screen_to_mm(rect, ppp, hp);
                self.center.0 += before.0 - after.0;
                self.center.1 += before.1 - after.1;
            }
            let (x, y) = self.screen_to_mm(rect, ppp, hp);
            let h = format!("{x:.3}, {y:.3} mm");
            if h != self.hover && std::env::var("TICAD_UI_TRACE").is_ok() {
                eprintln!("HOVER px {:.1},{:.1} mm {x:.4},{y:.4}", hp.x, hp.y);
            }
            self.hover = h;
        }
        if !ctx.egui_wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::R)) {
                // R rotates the selected footprint in Move mode, else switches to routing.
                if self.tool == Tool::Move {
                    if let Some(r) = self.selected_fp.clone() {
                        let a = b.footprint(&r).map_or(0.0, |f| f.angle);
                        let res = self.engine.place(&r, None, None, Some((a + 90.0) % 360.0));
                        self.say(res);
                    }
                } else {
                    self.tool = Tool::Route;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::M)) {
                self.tool = Tool::Move;
            }
        }
        // Move tool: drag a footprint (picked by pad or courtyard under the pointer).
        if self.tool == Tool::Move {
            if resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(cp) = resp.interact_pointer_pos() {
                    let (x, y) = self.screen_to_mm(rect, ppp, cp);
                    let at = Point::mm(x, y);
                    let hit = b
                        .footprints
                        .iter()
                        .find(|f| f.pads.iter().any(|p| ticad_model::geom::pad_bbox(p).contains(at)))
                        .or_else(|| b.footprints.iter().filter(|f| ticad_engine::courtyard(f).contains(at)).min_by_key(|f| ticad_engine::courtyard(f).width()));
                    if let Some(f) = hit {
                        self.moving = Some((f.reference.clone(), (x, y), f.pos));
                        self.selected_fp = Some(f.reference.clone());
                        self.drag_now = (x, y);
                    }
                }
            }
            if self.moving.is_some() {
                if let Some(cp) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                    self.drag_now = self.screen_to_mm(rect, ppp, cp);
                }
            }
            if resp.drag_stopped() {
                if let Some((r, start, orig)) = self.moving.take() {
                    let (dx, dy) = (self.drag_now.0 - start.0, self.drag_now.1 - start.1);
                    let res = self.engine.place(&r, Some(to_mm(orig.x) + dx), Some(to_mm(orig.y) + dy), None);
                    self.say(res);
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.engine.route.is_some() {
                let r = self.engine.route_abort();
                self.say(r);
            }
            self.tool = Tool::Select;
        }
        if self.tool == Tool::Route && !ctx.egui_wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) && self.engine.route.is_some() {
                let r = self.engine.route_commit();
                self.say(r);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::V)) && self.engine.route.is_some() {
                let cur = self.engine.route.as_ref().unwrap().layer;
                let other = if cur == LayerId::F_CU { "B.Cu" } else { "F.Cu" };
                let r = self.engine.route_via(other).map(|r| r.text);
                self.say(r);
            }
        }
        if resp.clicked() {
            if let Some(cp) = resp.interact_pointer_pos() {
                let (x, y) = self.screen_to_mm(rect, ppp, cp);
                if std::env::var("TICAD_UI_TRACE").is_ok() {
                    eprintln!("CLICK px {:.1},{:.1} mm {x:.4},{y:.4}", cp.x, cp.y);
                }
                match self.tool {
                    Tool::Select | Tool::Move => {
                        let r = self.engine.probe(Point::mm(x, y), self.active, 0);
                        if let Ok(t) = &r {
                            self.inspect = t.clone();
                            // Highlight the net of the first item found ("... [NET] ...").
                            if let Some(n) = t.split('[').nth(1).and_then(|s| s.split(']').next()) {
                                if b.net(n).is_some() {
                                    self.highlight = Some(n.to_owned());
                                    self.net_query = n.to_owned();
                                }
                            }
                        }
                        self.say(r);
                    }
                    Tool::Route => {
                        if self.engine.route.is_none() {
                            // Start at the pad under the cursor, else at the point.
                            let pad = b.footprints.iter().find_map(|f| {
                                f.pads.iter().find(|p| ticad_model::geom::pad_bbox(p).contains(Point::mm(x, y))).map(|p| format!("{}.{}", f.reference, p.number))
                            });
                            let from = pad.unwrap_or(format!("{x:.4},{y:.4}"));
                            let layer = self.active.map(|l| l.name());
                            let r = self.engine.route_begin(&from, layer.as_deref(), None, None).map(|r| r.text);
                            self.say(r);
                        } else if ctx.input(|i| i.modifiers.shift) {
                            // Shift+click: push other nets' tracks aside to make room.
                            let r = self.engine.route_to_shove(x, y).map(|r| r.text);
                            self.say(r);
                        } else {
                            let r = self.engine.route_to(x, y).map(|r| r.text);
                            self.say(r);
                        }
                    }
                }
            }
        }
        let hl = self.highlight.as_ref().and_then(|n| b.net(n)).map(|n| n.0);
        let req = ViewRequest {
            center_mm: Some(self.center),
            size_mm: Some((px.0 as f64 * self.mm_per_px, px.1 as f64 * self.mm_per_px)),
            tokens: None,
            px: Some(px),
            layers: self.filter.clone(),
            active: self.active.or(self.engine.route.as_ref().map(|r| r.layer)),
            highlight_net: hl,
            grid: false,
            heat: false,
            labels: false,
        };
        Some(req.resolve(&b, &self.engine.tokens))
    }

    fn overlays(&mut self, painter: &egui::Painter, rect: egui::Rect, ppp: f32) {
        // Ratsnest (refreshed when the board changes).
        let rev = self.engine.session.as_ref().map(|s| s.rev()).unwrap_or(0);
        if self.ratsnest_rev != rev || self.preview.is_some() {
            if let Some(b) = self.board() {
                self.ratsnest = ticad_engine::ratsnest_lines(b);
            }
            self.ratsnest_rev = if self.preview.is_some() { u64::MAX } else { rev };
        }
        if self.heat {
            let (tl, br) = (self.screen_to_mm(rect, ppp, rect.left_top()), self.screen_to_mm(rect, ppp, rect.right_bottom()));
            let key = (rev, (tl.0 * 10.0) as i64, (tl.1 * 10.0) as i64, ((br.0 - tl.0) * 10.0) as i64);
            if self.heat_cache.as_ref().is_none_or(|(k, _)| *k != key) {
                if let Some(b) = self.board() {
                    let g = ticad_engine::HeatGrid::build(b, tl.0, tl.1, br.0 - tl.0, br.1 - tl.1);
                    self.heat_cache = Some((key, g));
                }
            }
            if let Some((_, g)) = &self.heat_cache {
                for (x0, y0, x1, y1, v) in g.cells() {
                    let c = ticad_engine::HeatGrid::colour(v);
                    let r = egui::Rect::from_two_pos(self.mm_to_screen(rect, ppp, x0, y0), self.mm_to_screen(rect, ppp, x1, y1));
                    painter.rect_filled(r, 0.0, egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (60.0 + 80.0 * v) as u8));
                }
            }
        }
        let stroke = egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 230, 80, 170));
        for (a, b) in &self.ratsnest {
            let pa = self.mm_to_screen(rect, ppp, to_mm(a.x), to_mm(a.y));
            let pb = self.mm_to_screen(rect, ppp, to_mm(b.x), to_mm(b.y));
            if rect.intersects(egui::Rect::from_two_pos(pa, pb)) {
                painter.line_segment([pa, pb], stroke);
            }
        }
        if let Some(r) = &self.engine.route {
            let h = self.mm_to_screen(rect, ppp, to_mm(r.head.x), to_mm(r.head.y));
            painter.circle_stroke(h, 6.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(0, 255, 255)));
        }
        // Footprint being moved: its courtyard at the new position, red if it would overlap.
        if let (Some((r, start, _)), Some(b)) = (&self.moving, self.board()) {
            if let Some(f) = b.footprint(r) {
                let cy = ticad_engine::courtyard(f);
                if !cy.is_empty() {
                    let (dx, dy) = (self.drag_now.0 - start.0, self.drag_now.1 - start.1);
                    let (x0, y0, x1, y1) = (to_mm(cy.min.x) + dx, to_mm(cy.min.y) + dy, to_mm(cy.max.x) + dx, to_mm(cy.max.y) + dy);
                    let moved = ticad_model::Rect::from_points(Point::mm(x0, y0), Point::mm(x1, y1));
                    let hit = b.footprints.iter().any(|o| o.reference != *r && o.layer == f.layer && ticad_engine::courtyard(o).intersects(&moved));
                    let c = if hit { egui::Color32::from_rgb(255, 80, 80) } else { egui::Color32::from_rgb(120, 255, 140) };
                    let sr = egui::Rect::from_two_pos(self.mm_to_screen(rect, ppp, x0, y0), self.mm_to_screen(rect, ppp, x1, y1));
                    painter.rect_stroke(sr, 0.0, egui::Stroke::new(2.0, c), egui::StrokeKind::Middle);
                    painter.text(sr.left_top() - egui::vec2(0.0, 14.0), egui::Align2::LEFT_TOP, format!("{r} {:+.2},{:+.2} mm", dx, dy), egui::FontId::monospace(12.0), c);
                }
            }
        }
        // What the agent is looking at, with its vision-token budget.
        if let Some(((cx, cy), (w, h), tok)) = self.agent_view {
            let sr = egui::Rect::from_two_pos(self.mm_to_screen(rect, ppp, cx - w / 2.0, cy - h / 2.0), self.mm_to_screen(rect, ppp, cx + w / 2.0, cy + h / 2.0));
            let c = egui::Color32::from_rgb(255, 160, 60);
            painter.rect_stroke(sr, 0.0, egui::Stroke::new(2.0, c), egui::StrokeKind::Middle);
            painter.text(sr.left_top() + egui::vec2(4.0, 2.0), egui::Align2::LEFT_TOP, format!("agent view ~{tok} tokens"), egui::FontId::monospace(12.0), c);
        }
        let mode = match self.tool {
            Tool::Select => "SELECT (click: inspect)",
            Tool::Route => "ROUTE (click: begin/extend, Shift+click: push tracks aside, V: via, Enter: commit, Esc: abort)",
            Tool::Move => "MOVE (drag a footprint, R: rotate selected)",
        };
        painter.text(rect.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, format!("{mode}   {}   {:.1} ms/frame", self.hover, self.frame_ms / 10.0), egui::FontId::monospace(13.0), egui::Color32::LIGHT_GRAY);
        if self.preview.is_some() {
            painter.text(rect.right_top() + egui::vec2(-8.0, 6.0), egui::Align2::RIGHT_TOP, "AGENT BRANCH PREVIEW", egui::FontId::proportional(16.0), egui::Color32::from_rgb(255, 160, 60));
        }
    }

    fn say(&mut self, r: Result<String, ticad_engine::EngineError>) {
        if std::env::var("TICAD_UI_TRACE").is_ok() {
            match &r {
                Ok(s) => eprintln!("SAY {}", s.lines().next().unwrap_or("")),
                Err(e) => eprintln!("SAY error: {e}"),
            }
        }
        match r {
            Ok(s) => self.log.push(s),
            Err(e) => self.log.push(format!("error: {e}")),
        }
        if self.log.len() > 400 {
            self.log.drain(..100);
        }
    }

    fn start_agent(&mut self) {
        let Some(s) = self.engine.session.as_ref() else { return };
        let tmp = std::env::temp_dir().join(format!("ticad-agent-{}.kicad_pcb", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, s.to_kicad_string()) {
            self.log.push(format!("agent: {e}"));
            return;
        }
        if let Some(src) = &s.path {
            let _ = std::fs::copy(src.with_extension("kicad_pro"), tmp.with_extension("kicad_pro"));
            let _ = std::fs::copy(src.with_extension("kicad_dru"), tmp.with_extension("kicad_dru"));
        }
        let model = match ticad_agent::model::Anthropic::from_env() {
            Ok(m) => m,
            Err(e) => {
                self.log.push(format!("agent: {e}"));
                return;
            }
        };
        let goal = self.agent_goal.clone();
        let (tx, rx) = channel();
        self.agent_rx = Some(rx);
        let ctl = Arc::new(AtomicU8::new(AGENT_RUN));
        self.agent_ctl = Some(ctl.clone());
        self.agent_view = None;
        std::thread::spawn(move || {
            let mut e = ticad_dsl::front_end_engine();
            if let Err(err) = e.open(&tmp) {
                let _ = tx.send(AgentMsg::Log(format!("agent open: {err}")));
                return;
            }
            let mut agent = ticad_agent::Agent::new(model, ticad_agent::AgentConfig::default(), &e, &goal);
            let tx2 = tx.clone();
            let mut last = Instant::now();
            // Run turn by turn so snapshots stream to the UI.
            let max = agent.cfg.max_turns;
            agent.cfg.max_turns = 1;
            let mut seen_view = None;
            for _ in 0..max {
                // Pause / step / stop between turns.
                loop {
                    match ctl.load(Ordering::Relaxed) {
                        AGENT_PAUSE => std::thread::sleep(std::time::Duration::from_millis(50)),
                        _ => break,
                    }
                }
                if ctl.load(Ordering::Relaxed) == AGENT_STOP {
                    let _ = tx.send(AgentMsg::Log("agent stopped by user".into()));
                    break;
                }
                let stepping = ctl.load(Ordering::Relaxed) == AGENT_STEP;
                let st = agent.run(&mut e, &mut |s| {
                    let _ = tx2.send(AgentMsg::Log(s.to_owned()));
                });
                if stepping {
                    ctl.store(AGENT_PAUSE, Ordering::Relaxed);
                }
                if let Some(v) = &e.last_view {
                    let key = (v.center_mm, v.size_mm, v.px);
                    if seen_view != Some(key) {
                        seen_view = Some(key);
                        let _ = tx.send(AgentMsg::View(v.center_mm, v.size_mm, e.tokens.tokens_for_px(v.px.0, v.px.1)));
                    }
                }
                if last.elapsed().as_millis() > 300 {
                    let _ = tx.send(AgentMsg::Snapshot(e.board().unwrap().clone()));
                    last = Instant::now();
                }
                if st.finished || st.stop != "max turns" {
                    break;
                }
            }
            let st = format!("{:?}", agent.stats);
            let _ = tx.send(AgentMsg::Done(e.board().unwrap().clone(), st));
        });
        self.log.push("agent started on a branch; its edits stream into the preview".into());
    }

    fn pump_agent(&mut self) {
        let Some(rx) = &self.agent_rx else { return };
        let mut msgs = Vec::new();
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
        for m in msgs {
            match m {
                AgentMsg::Log(s) => self.log.push(s),
                AgentMsg::Snapshot(b) => self.show_preview(b),
                AgentMsg::View(c, sz, t) => self.agent_view = Some((c, sz, t)),
                AgentMsg::Done(b, st) => {
                    self.log.push(format!("agent finished: {st}"));
                    self.agent_result = Some(b.clone());
                    self.show_preview(b);
                    self.agent_rx = None;
                    self.agent_ctl = None;
                    break;
                }
            }
        }
    }

    fn show_preview(&mut self, b: Board) {
        if let Ok(gpu) = self.engine.gpu() {
            let s = Arc::new(gpu.upload(&Scene::build(&b, ticad_model::font::FontDb::system())));
            self.preview = Some((b, s));
        }
    }
}

fn panels(root: &mut egui::Ui, ui: &mut Ui) {
    egui::Panel::left("left").default_size(230.0).show(root, |p| {
        p.heading("ticad");
        if let Some(s) = ui.engine.session.as_ref() {
            p.label(s.path.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).unwrap_or_default());
        }
        p.separator();
        p.label("Layers");
        p.horizontal(|h| {
            for (name, f) in [("default", LayerFilter::Default), ("copper", LayerFilter::Copper), ("all", LayerFilter::All)] {
                if h.selectable_label(ui.filter == f, name).clicked() {
                    ui.filter = f;
                }
            }
        });
        if let Ok(b) = ui.engine.board() {
            let stack = b.copper_stack();
            p.label("Active copper layer");
            for l in stack {
                let sel = ui.active == Some(l);
                if p.selectable_label(sel, l.name()).clicked() {
                    ui.active = Some(l);
                }
            }
        }
        p.separator();
        p.label("Highlight net");
        p.text_edit_singleline(&mut ui.net_query);
        if p.button("highlight").clicked() {
            ui.highlight = (!ui.net_query.is_empty()).then(|| ui.net_query.clone());
        }
        p.checkbox(&mut ui.heat, "Placement heatmap");
        if p.button("Placement score").clicked() {
            let r = ui.engine.placement_score(8);
            ui.say(r);
        }
        p.separator();
        p.horizontal(|h| {
            if h.selectable_label(ui.tool == Tool::Select, "Select").clicked() {
                ui.tool = Tool::Select;
            }
            if h.selectable_label(ui.tool == Tool::Route, "Route (R)").clicked() {
                ui.tool = Tool::Route;
            }
            if h.selectable_label(ui.tool == Tool::Move, "Move (M)").clicked() {
                ui.tool = Tool::Move;
            }
        });
        p.horizontal(|h| {
            if h.button("Undo").clicked() {
                let r = ui.engine.undo();
                ui.say(r);
            }
            if h.button("Redo").clicked() {
                let r = ui.engine.redo();
                ui.say(r);
            }
            if h.button("Save").clicked() {
                let r = ui.engine.save(None);
                ui.say(r);
            }
        });
        if p.button("Run DRC").clicked() {
            match ui.engine.drc(None, 200) {
                Ok(s) => ui.drc = s.lines().map(str::to_owned).collect(),
                Err(e) => ui.drc = vec![e.0],
            }
        }
        egui::ScrollArea::vertical().id_salt("drc").max_height(200.0).show(p, |s| {
            for l in &ui.drc {
                s.label(egui::RichText::new(l).monospace().size(11.0));
            }
        });
        p.separator();
        p.label("Inspector");
        egui::ScrollArea::vertical().id_salt("inspect").max_height(140.0).show(p, |s| {
            s.label(egui::RichText::new(if ui.inspect.is_empty() { "click an item in Select mode" } else { &ui.inspect }).monospace().size(11.0));
        });
        p.separator();
        p.label("Checkpoints");
        let mut action: Option<(char, String)> = None;
        p.horizontal(|h| {
            h.add(egui::TextEdit::singleline(&mut ui.ck_name).desired_width(90.0));
            if h.button("Create").clicked() {
                action = Some(('c', ui.ck_name.clone()));
            }
        });
        if let Some(s) = ui.engine.session.as_ref() {
            let names: Vec<String> = s.checkpoints().map(str::to_owned).collect();
            for n in names {
                p.horizontal(|h| {
                    h.label(&n);
                    if h.small_button("restore").clicked() {
                        action = Some(('r', n.clone()));
                    }
                    if h.small_button("diff").clicked() {
                        action = Some(('d', n.clone()));
                    }
                });
            }
        }
        match action {
            Some(('c', n)) => {
                let r = ui.engine.checkpoint(&n);
                ui.say(r);
            }
            Some(('r', n)) => {
                let r = ui.engine.restore(&n);
                ui.say(r);
            }
            Some(('d', n)) => {
                let r = ui.engine.diff(&n);
                ui.say(r);
            }
            _ => {}
        }
        if let Some(s) = ui.engine.session.as_ref() {
            let hist = s.history();
            p.label(format!("History ({} undo, {} redo)", hist.len(), s.redo_len()));
            egui::ScrollArea::vertical().id_salt("hist").max_height(120.0).stick_to_bottom(true).show(p, |sc| {
                for (i, l) in hist.iter().enumerate() {
                    sc.label(egui::RichText::new(format!("{:>3} {l}", i + 1)).monospace().size(11.0));
                }
            });
        }
    });
    egui::Panel::bottom("console").resizable(true).default_size(230.0).show(root, |p| {
        p.horizontal(|h| {
            h.label("tl>");
            let r = h.add(egui::TextEdit::singleline(&mut ui.console).desired_width(500.0).font(egui::TextStyle::Monospace));
            if r.lost_focus() && h.input(|i| i.key_pressed(egui::Key::Enter)) {
                let line = std::mem::take(&mut ui.console);
                for l in line.split(';') {
                    if let Some(res) = ticad_dsl::exec_line(&mut ui.engine, l) {
                        ui.log.push(ticad_dsl::summarize(&[res]).trim_end().to_owned());
                    }
                }
                r.request_focus();
            }
            h.separator();
            h.label("Agent goal:");
            h.add(egui::TextEdit::singleline(&mut ui.agent_goal).desired_width(380.0));
            let running = ui.agent_rx.is_some();
            if h.add_enabled(!running, egui::Button::new("Run agent")).clicked() {
                ui.start_agent();
            }
            if let Some(ctl) = ui.agent_ctl.clone() {
                let paused = ctl.load(Ordering::Relaxed) == AGENT_PAUSE;
                if h.button(if paused { "Resume" } else { "Pause" }).clicked() {
                    ctl.store(if paused { AGENT_RUN } else { AGENT_PAUSE }, Ordering::Relaxed);
                }
                if h.add_enabled(paused, egui::Button::new("Step")).clicked() {
                    ctl.store(AGENT_STEP, Ordering::Relaxed);
                }
                if h.button("Stop").clicked() {
                    ctl.store(AGENT_STOP, Ordering::Relaxed);
                }
            }
            if ui.preview.is_some() && !running {
                if h.button("Accept branch").clicked() {
                    if let (Some(b), Some(s)) = (ui.agent_result.take(), ui.engine.session.as_mut()) {
                        s.checkpoint("before-agent");
                        s.replace_board(b);
                        ui.log.push("accepted agent branch (checkpoint 'before-agent' kept)".into());
                    }
                    ui.preview = None;
                }
                if h.button("Discard").clicked() {
                    ui.preview = None;
                    ui.agent_result = None;
                }
            }
        });
        egui::ScrollArea::vertical().stick_to_bottom(true).show(p, |s| {
            for l in &ui.log {
                s.label(egui::RichText::new(l).monospace().size(12.0));
            }
        });
    });
}
