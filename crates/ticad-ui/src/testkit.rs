//! Deterministic headless UI test kit for `ticad-ui` (lavapipe + AccessKit + screenshots).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use egui::accesskit::{Node, NodeId, Role, TreeUpdate};
pub use ticad_render::gpu::DeviceKind;

pub mod a11y;

use crate::app::{HeadlessShell, RegionRects, Shell};

pub mod catalogue;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// A snapshot of an RGBA8 region or full window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Screenshot {
    /// Construct a `Screenshot` from raw RGBA8 bytes.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        assert_eq!(
            rgba.len(),
            (width as usize) * (height as usize) * 4,
            "RGBA buffer length mismatch"
        );
        Self {
            width,
            height,
            rgba,
        }
    }

    /// Return the RGBA8 pixel at `(x, y)`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// Crop a sub-rectangle (in logical pixels at scale 1.0), clamped to image bounds.
    pub fn crop(&self, rect: egui::Rect) -> Self {
        let x0 = (rect.min.x.floor().max(0.0) as u32).min(self.width);
        let y0 = (rect.min.y.floor().max(0.0) as u32).min(self.height);
        let x1 = (rect.max.x.ceil().max(0.0) as u32).min(self.width);
        let y1 = (rect.max.y.ceil().max(0.0) as u32).min(self.height);

        let w = x1.saturating_sub(x0);
        let h = y1.saturating_sub(y0);
        let mut out = Vec::with_capacity((w as usize) * (h as usize) * 4);
        for y in y0..y1 {
            let row_start = ((y * self.width + x0) * 4) as usize;
            let row_end = row_start + (w as usize) * 4;
            out.extend_from_slice(&self.rgba[row_start..row_end]);
        }
        Self {
            width: w,
            height: h,
            rgba: out,
        }
    }

    /// Encode this screenshot as an RGBA8 PNG.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut writer = enc.write_header().expect("png header");
            writer.write_image_data(&self.rgba).expect("png data");
        }
        out
    }

    /// Decode a PNG image into an RGBA8 `Screenshot`.
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("png decode header: {e}"))?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("unknown png buffer size")?];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("png decode frame: {e}"))?;
        let raw = &buf[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => raw.to_vec(),
            png::ColorType::Rgb => raw
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => raw
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[0], c[0], c[1]])
                .collect(),
            png::ColorType::Grayscale => raw.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => return Err(format!("unsupported PNG color type: {other:?}")),
        };
        Ok(Self {
            width: info.width,
            height: info.height,
            rgba,
        })
    }
}

/// Tolerance thresholds for comparing a screenshot region against a golden image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompareTolerance {
    /// Maximum per-channel absolute difference before a pixel counts as differing.
    pub max_channel_diff: u8,
    /// Maximum fraction of pixels (`0.0..=1.0`) allowed to exceed `max_channel_diff`.
    pub max_diff_fraction: f64,
}

impl Default for CompareTolerance {
    fn default() -> Self {
        Self {
            max_channel_diff: 2,
            max_diff_fraction: 0.005,
        }
    }
}

impl CompareTolerance {
    /// Exact pixel-for-pixel match tolerance.
    pub fn strict() -> Self {
        Self {
            max_channel_diff: 0,
            max_diff_fraction: 0.0,
        }
    }
}

/// Outcome of comparing two screenshots.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareResult {
    pub matches: bool,
    pub differing_pixels: usize,
    pub total_pixels: usize,
    pub diff_fraction: f64,
    pub max_channel_delta: u8,
    pub size_mismatch: Option<([u32; 2], [u32; 2])>,
}

/// Compare `actual` against `golden` under `tol`.
pub fn compare_screenshots(
    actual: &Screenshot,
    golden: &Screenshot,
    tol: &CompareTolerance,
) -> CompareResult {
    if actual.width != golden.width || actual.height != golden.height {
        return CompareResult {
            matches: false,
            differing_pixels: 0,
            total_pixels: (golden.width as usize) * (golden.height as usize),
            diff_fraction: 1.0,
            max_channel_delta: 255,
            size_mismatch: Some(([actual.width, actual.height], [golden.width, golden.height])),
        };
    }

    let total_pixels = (actual.width as usize) * (actual.height as usize);
    let mut differing_pixels = 0usize;
    let mut max_channel_delta = 0u8;

    for (a, g) in actual
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(golden.rgba.as_chunks::<4>().0.iter())
    {
        let delta = a[0]
            .abs_diff(g[0])
            .max(a[1].abs_diff(g[1]))
            .max(a[2].abs_diff(g[2]))
            .max(a[3].abs_diff(g[3]));
        if delta > max_channel_delta {
            max_channel_delta = delta;
        }
        if delta > tol.max_channel_diff {
            differing_pixels += 1;
        }
    }

    let diff_fraction = if total_pixels == 0 {
        0.0
    } else {
        differing_pixels as f64 / total_pixels as f64
    };

    CompareResult {
        matches: diff_fraction <= tol.max_diff_fraction,
        differing_pixels,
        total_pixels,
        diff_fraction,
        max_channel_delta,
        size_mismatch: None,
    }
}

/// Summary of a live node in the AccessKit widget tree.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessibleNode {
    pub id: NodeId,
    pub name: Option<String>,
    pub role: Role,
    pub bounds: Option<egui::Rect>,
    pub disabled: bool,
    pub toggled: Option<bool>,
    pub expanded: Option<bool>,
}

/// Incremental AccessKit tree state maintained across frames.
#[derive(Default)]
struct AccessKitTree {
    root: Option<NodeId>,
    focus: Option<NodeId>,
    nodes: HashMap<NodeId, Node>,
}

impl AccessKitTree {
    fn apply(&mut self, update: TreeUpdate) {
        if let Some(tree) = update.tree {
            self.root = Some(tree.root);
        }
        self.focus = Some(update.focus);
        for (id, node) in update.nodes {
            self.nodes.insert(id, node);
        }
    }

    fn live_nodes(&self) -> Vec<AccessibleNode> {
        let Some(root) = self.root else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(root);
        visited.insert(root);

        while let Some(id) = queue.pop_front() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let bounds = node.bounds().map(|b| {
                egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                )
            });
            out.push(AccessibleNode {
                id,
                name: node.label().map(str::to_owned),
                role: node.role(),
                bounds,
                disabled: node.is_disabled(),
                toggled: node.toggled().map(|t| t == egui::accesskit::Toggled::True),
                expanded: node.is_expanded(),
            });
            for &child in node.children() {
                if visited.insert(child) {
                    queue.push_back(child);
                }
            }
        }
        out
    }
}

/// Deterministic headless UI test driver wrapping [`HeadlessShell`].
pub struct UiTestKit {
    headless: HeadlessShell,
    size: [u32; 2],
    time_ms: u64,
    tree: AccessKitTree,
    temp_dir: Option<PathBuf>,
}

impl Drop for UiTestKit {
    fn drop(&mut self) {
        if let Some(dir) = self.temp_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

impl UiTestKit {
    /// Standard deterministic test window size.
    pub const DEFAULT_SIZE: [u32; 2] = [1280, 800];

    fn preferred_adapter() -> String {
        std::env::var("TICAD_GPU")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "software".to_owned())
    }

    /// Start the real application shell headlessly at `scale = 1.0`, honouring `TICAD_GPU`
    /// (defaulting to the software lavapipe adapter when unset).
    pub fn new(board: Option<&Path>, size: [u32; 2]) -> Result<Self, Box<dyn std::error::Error>> {
        let adapter = Self::preferred_adapter();
        let headless = HeadlessShell::new_with_adapter(
            board.map(Path::to_path_buf),
            size,
            Some(adapter.as_str()),
        )?;
        Self::from_headless(headless, size)
    }

    /// Start the real application shell headlessly with an explicit `state_dir` for session and
    /// workspace persistence across restarts, honouring `TICAD_GPU` (defaulting to software).
    pub fn with_state_dir(
        board: Option<&Path>,
        size: [u32; 2],
        state_dir: PathBuf,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let adapter = Self::preferred_adapter();
        let live = crate::Live {
            state_dir: Some(state_dir),
            ..Default::default()
        };
        let headless = HeadlessShell::new_with_live_and_adapter(
            board.map(Path::to_path_buf),
            size,
            live,
            Some(adapter.as_str()),
        )?;
        Self::from_headless(headless, size)
    }

    /// Start the real application shell headlessly with a caller-supplied [`ticad_engine::Engine`].
    pub fn with_engine(
        engine: ticad_engine::Engine,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let headless = HeadlessShell::new_with_engine(engine, size)?;
        Self::from_headless(headless, size)
    }

    fn from_headless(
        headless: HeadlessShell,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        headless.egui_ctx().enable_accesskit();
        headless.egui_ctx().set_pixels_per_point(1.0);
        Ok(Self {
            headless,
            size,
            time_ms: 0,
            tree: AccessKitTree::default(),
            temp_dir: None,
        })
    }

    /// Copy a read-only corpus board into a temporary directory and open the copy.
    pub fn with_corpus_board(
        corpus_pcb: &Path,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::on_board_copy(corpus_pcb, |copy| Self::new(Some(copy), size))
    }

    /// [`Self::with_corpus_board`] with a scheduler of its own, so that jobs of other tests in the
    /// process (which the shell shows, and which disable controls) do not reach this shell.
    pub fn with_corpus_board_private_jobs(
        corpus_pcb: &Path,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::on_board_copy(corpus_pcb, |copy| {
            let adapter = Self::preferred_adapter();
            let headless = HeadlessShell::new_with_adapter_and_jobs(
                Some(copy.to_path_buf()),
                size,
                Some(adapter.as_str()),
                std::sync::Arc::new(ticad_core::jobs::Jobs::new(2)),
            )?;
            Self::from_headless(headless, size)
        })
    }

    /// Start a kit on a copy of `corpus_pcb` in a temporary directory that the kit removes.
    fn on_board_copy(
        corpus_pcb: &Path,
        start: impl FnOnce(&Path) -> Result<Self, Box<dyn std::error::Error>>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let temp_dir = std::env::temp_dir().join(format!("ticad-ui-testkit-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir)?;

        let file_name = corpus_pcb
            .file_name()
            .ok_or("corpus board path has no file name")?;
        let copy_path = temp_dir.join(file_name);
        std::fs::copy(corpus_pcb, &copy_path)?;

        let mut kit = match start(&copy_path) {
            Ok(kit) => kit,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&temp_dir);
                return Err(e);
            }
        };
        kit.temp_dir = Some(temp_dir);
        Ok(kit)
    }

    /// Render the initial frames until layout settles and capture the initial AccessKit tree.
    pub fn render_initial(&mut self) {
        self.headless.render_initial();
        // Its frames advance the clock too; later steps must not go back before them.
        self.time_ms = self
            .time_ms
            .max(self.headless.frame_time().as_millis() as u64);
        self.sync_accesskit();
        // Ensure at least one frame runs with AccessKit enabled and populates the tree.
        if self.tree.root.is_none() {
            self.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
            self.settle();
        }
    }

    fn sync_accesskit(&mut self) {
        if let Some(update) = self.headless.take_accesskit_update() {
            self.tree.apply(update);
        }
    }

    /// Access the underlying [`Shell`] for registering test menus, toolbars, or panels.
    pub fn shell(&self) -> &Shell {
        &self.headless.shell
    }

    /// Mutably access the underlying [`Shell`].
    pub fn shell_mut(&mut self) -> &mut Shell {
        &mut self.headless.shell
    }

    /// Return the layout rects recorded during the last frame.
    pub fn regions(&self) -> &RegionRects {
        self.headless.regions()
    }

    /// Return the GPU adapter kind (`DeviceKind::Software` for lavapipe).
    pub fn adapter_kind(&self) -> DeviceKind {
        self.headless.adapter_kind()
    }

    /// Return the GPU adapter name.
    pub fn adapter_name(&self) -> &str {
        self.headless.adapter_name()
    }

    /// Advance one idle frame (16 ms) if a repaint is pending, updating the widget tree.
    pub fn step_frame(&mut self) -> bool {
        self.time_ms += 16;
        let presented = self.headless.step_idle(Duration::from_millis(self.time_ms));
        if presented {
            self.sync_accesskit();
        }
        presented
    }

    /// Advance up to `count` idle frames.
    pub fn step_frames(&mut self, count: usize) {
        for _ in 0..count {
            self.step_frame();
        }
    }

    /// Drain pending egui settle frames (bounded to 16 frames per pass), then keep stepping
    /// while the scene, an overlay or a filtered table is still being built off the UI thread or
    /// the canvas is still redrawing its layers, so screenshots show the settled board (bounded
    /// to 30 s).
    pub fn settle(&mut self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let pending = |shell: &HeadlessShell| {
            shell.is_async_render_pending() || shell.is_table_filter_pending()
        };
        loop {
            // Workers wake the shell before they stop counting as pending, so a result that
            // finished before this sample is drawn by the pass below.
            let was_pending = pending(&self.headless);
            let mut frames = 0;
            while frames < 16 && self.step_frame() {
                frames += 1;
            }
            let now_pending = pending(&self.headless);
            // A layer redraw spread over frames keeps presenting; idle means the canvas is hidden.
            let canvas_busy = frames == 16 && self.headless.is_canvas_rerender_pending();
            if (!was_pending && !now_pending && !canvas_busy)
                || std::time::Instant::now() >= deadline
            {
                break;
            }
            if now_pending {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Feed a single input event, advance 16 ms, present a frame, and update the widget tree.
    pub fn feed_event(&mut self, event: egui::Event) -> bool {
        self.feed_events(vec![event])
    }

    /// Feed a batch of input events in one frame, advance 16 ms, and update the widget tree.
    pub fn feed_events(&mut self, events: Vec<egui::Event>) -> bool {
        self.time_ms += 16;
        let presented = self
            .headless
            .step_inputs(events, Duration::from_millis(self.time_ms));
        if presented {
            self.sync_accesskit();
        }
        presented
    }

    /// Move the pointer to `pos`, press and release the primary mouse button, and settle.
    pub fn click_pos(&mut self, pos: egui::Pos2) {
        self.feed_event(egui::Event::PointerMoved(pos));
        self.feed_event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        self.feed_event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        self.settle();
    }

    /// Find a widget by accessible `name` and click the center of its bounding box.
    ///
    /// When multiple widgets share `name` (for example a background `tool_options`
    /// field and a foreground modal dialog button), the last (topmost) interactive
    /// widget is preferred over static labels and background widgets.
    pub fn click_by_name(&mut self, name: &str) -> Result<AccessibleNode, String> {
        let nodes = self.find_all_by_name(name);
        if nodes.is_empty() {
            return Err(format!("accessible widget {name:?} not found in widget tree"));
        }
        let node = nodes
            .iter()
            .rfind(|n| n.role != egui::accesskit::Role::Label)
            .or_else(|| nodes.last())
            .cloned()
            .expect("nodes is non-empty");
        let bounds = node
            .bounds
            .ok_or_else(|| format!("accessible widget {name:?} has no bounding rect"))?;
        self.click_pos(bounds.center());
        Ok(node)
    }

    /// Return the currently focused live node in the current AccessKit widget tree, if any.
    pub fn focused_node(&self) -> Option<AccessibleNode> {
        let focus = self.tree.focus?;
        self.widget_tree().into_iter().find(|n| n.id == focus)
    }

    /// Return all live nodes in the current AccessKit widget tree.
    pub fn widget_tree(&self) -> Vec<AccessibleNode> {
        self.tree.live_nodes()
    }

    /// Find the first live widget whose accessible name equals `name`.
    pub fn find_by_name(&self, name: &str) -> Option<AccessibleNode> {
        self.tree
            .live_nodes()
            .into_iter()
            .find(|n| n.name.as_deref() == Some(name))
    }

    /// Find all live widgets whose accessible name equals `name`.
    pub fn find_all_by_name(&self, name: &str) -> Vec<AccessibleNode> {
        self.tree
            .live_nodes()
            .into_iter()
            .filter(|n| n.name.as_deref() == Some(name))
            .collect()
    }

    /// Most recent text placed on the clipboard via `OutputCommand::CopyText`, if any.
    pub fn copied_text(&self) -> Option<&str> {
        self.headless.last_copied_text()
    }

    /// Capture the full window screenshot as RGBA8.
    pub fn screenshot(&self) -> Screenshot {
        let rgba = self.headless.screenshot_rgba();
        Screenshot::from_rgba(self.size[0], self.size[1], rgba)
    }

    /// Capture a cropped region of the current window screenshot.
    pub fn screenshot_region(&self, rect: egui::Rect) -> Screenshot {
        self.screenshot().crop(rect)
    }

    /// Compare a region of the current screenshot against a golden PNG file within `tol`.
    pub fn compare_region_with_golden(
        &self,
        rect: egui::Rect,
        golden_png_path: &Path,
        tol: &CompareTolerance,
    ) -> Result<CompareResult, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(golden_png_path)?;
        let golden = Screenshot::from_png(&bytes)?;
        let actual = self.screenshot_region(rect);
        Ok(compare_screenshots(&actual, &golden, tol))
    }
}
