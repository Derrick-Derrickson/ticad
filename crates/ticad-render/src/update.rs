//! Incremental scene update from `ChangeSet` and bounded per-frame GPU uploads (ARCH_REND_002, ARCH_CORE_005).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{mpsc, Arc};
use ticad_core::changes::Event;
use ticad_core::ChangeSet;
use ticad_model::font::FontDb;
use ticad_model::{Board, ItemKind};

use crate::gpu::{Gpu, GpuScene, TriVertex};
use crate::scene::{board_bbox_mm, build_layers, Capsule, LayerGeom, Scene, SceneLayer};

/// Default per-frame GPU upload budget (256 KiB) to keep UI frame times bounded (UIG-107).
pub const DEFAULT_UPLOAD_BYTES_PER_FRAME: usize = 256 * 1024;

/// Determine which [`SceneLayer`]s are touched by `changes`.
///
/// Returns `None` when `changes` affects the whole board and every layer must be rebuilt.
pub fn dirty_scene_layers(changes: &ChangeSet) -> Option<BTreeSet<SceneLayer>> {
    if changes.is_whole_board() {
        return None;
    }

    let mut dirty = BTreeSet::new();
    let layer_areas = changes.layer_areas.as_ref()?;
    for &layer in layer_areas.keys() {
        dirty.insert(SceneLayer::Board(layer));
    }

    for ev in &changes.events {
        if let Event::Refill { old, new, .. } = ev {
            for (l, _) in old.iter().chain(new.iter()) {
                dirty.insert(SceneLayer::ZoneFill(*l));
            }
        }
    }

    let mut touches_holes = false;
    let mut touches_zone = false;
    for r in changes.added.iter().chain(&changes.removed).chain(&changes.modified) {
        match r.kind {
            ItemKind::Via | ItemKind::Pad | ItemKind::Footprint => touches_holes = true,
            ItemKind::Zone => touches_zone = true,
            _ => {}
        }
    }
    if touches_holes {
        dirty.insert(SceneLayer::Holes);
    }
    if touches_zone {
        for &layer in layer_areas.keys() {
            dirty.insert(SceneLayer::ZoneFill(layer));
        }
    }

    Some(dirty)
}

/// CPU-side tessellation delta prepared on the worker pool.
#[derive(Debug, Clone)]
pub struct SceneUpdate {
    pub rev: u64,
    pub bbox_mm: [f32; 4],
    pub layers: BTreeMap<SceneLayer, LayerGeom>,
    pub whole_board: bool,
}

/// Build an incremental [`SceneUpdate`] for `changes` using worker-pool per-layer/per-tile
/// tessellation (ARCH_CORE_009).
pub fn prepare_update(board: &Board, fonts: &FontDb, changes: &ChangeSet) -> SceneUpdate {
    let dirty = dirty_scene_layers(changes);
    let layers = build_layers(board, fonts, dirty.as_ref());
    SceneUpdate {
        rev: changes.rev,
        bbox_mm: board_bbox_mm(board),
        layers,
        whole_board: dirty.is_none(),
    }
}

/// Non-blocking handle for a [`SceneUpdate`] running off the UI thread (ARCH_CORE_005).
pub struct PendingSceneUpdate {
    rx: mpsc::Receiver<SceneUpdate>,
}

impl PendingSceneUpdate {
    /// Poll for completion without blocking the UI thread.
    pub fn try_recv(&self) -> Option<SceneUpdate> {
        self.rx.try_recv().ok()
    }
}

/// Spawn [`prepare_update`] off the UI thread; the worker pool performs the per-layer/per-tile
/// tessellation and delivers the finished [`SceneUpdate`].
pub fn spawn_update(board: Arc<Board>, fonts: &'static FontDb, changes: Arc<ChangeSet>) -> PendingSceneUpdate {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let upd = prepare_update(&board, fonts, &changes);
        let _ = tx.send(upd);
    });
    PendingSceneUpdate { rx }
}

impl Scene {
    /// Apply a prepared [`SceneUpdate`] to this CPU [`Scene`].
    pub fn apply_update(&mut self, update: &SceneUpdate) {
        self.bbox_mm = update.bbox_mm;
        if update.whole_board {
            self.layers = update
                .layers
                .iter()
                .filter(|(_, g)| !g.caps.is_empty() || !g.tris.is_empty())
                .map(|(k, g)| (*k, g.clone()))
                .collect();
            return;
        }
        for (layer, geom) in &update.layers {
            if geom.caps.is_empty() && geom.tris.is_empty() {
                self.layers.remove(layer);
            } else {
                self.layers.insert(*layer, geom.clone());
            }
        }
    }
}

/// Result of one frame's bounded upload step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadStepStats {
    pub bytes_uploaded: usize,
    pub layers_completed: usize,
    pub done: bool,
}

struct PendingLayerUpload {
    key: SceneLayer,
    caps_bytes: Vec<u8>,
    caps_count: u32,
    caps_buf: Option<wgpu::Buffer>,
    caps_off: usize,
    tris_bytes: Vec<u8>,
    tris_count: u32,
    tris_buf: Option<wgpu::Buffer>,
    tris_off: usize,
}

impl PendingLayerUpload {
    fn from_geom(key: SceneLayer, geom: &LayerGeom) -> Self {
        let caps_bytes = if geom.caps.is_empty() {
            Vec::new()
        } else {
            bytemuck::cast_slice(&geom.caps).to_vec()
        };
        let tris_bytes = if geom.tris.is_empty() {
            Vec::new()
        } else {
            let verts: Vec<TriVertex> = geom
                .tris
                .iter()
                .zip(&geom.tri_nets)
                .map(|(p, n)| TriVertex { p: *p, net: *n })
                .collect();
            bytemuck::cast_slice(&verts).to_vec()
        };
        Self {
            key,
            caps_bytes,
            caps_count: geom.caps.len() as u32,
            caps_buf: None,
            caps_off: 0,
            tris_bytes,
            tris_count: geom.tris.len() as u32,
            tris_buf: None,
            tris_off: 0,
        }
    }

    fn is_complete(&self) -> bool {
        self.caps_off >= self.caps_bytes.len() && self.tris_off >= self.tris_bytes.len()
    }
}

/// Uploads a [`SceneUpdate`] to a [`GpuScene`] in byte-bounded pieces per frame.
pub struct SceneUploader {
    queue: VecDeque<PendingLayerUpload>,
    max_bytes_per_frame: usize,
    whole_board: bool,
    keep_layers: BTreeSet<SceneLayer>,
}

impl SceneUploader {
    /// Create an uploader with an explicit per-frame byte budget.
    pub fn new(update: SceneUpdate, max_bytes_per_frame: usize) -> Self {
        let budget = max_bytes_per_frame.max(std::mem::size_of::<Capsule>());
        let mut keep_layers = BTreeSet::new();
        let mut queue = VecDeque::with_capacity(update.layers.len());
        for (layer, geom) in &update.layers {
            if !geom.caps.is_empty() || !geom.tris.is_empty() {
                keep_layers.insert(*layer);
            }
            queue.push_back(PendingLayerUpload::from_geom(*layer, geom));
        }
        Self {
            queue,
            max_bytes_per_frame: budget,
            whole_board: update.whole_board,
            keep_layers,
        }
    }

    /// Upload up to `max_bytes_per_frame` bytes to `target` and commit any completed layers.
    pub fn step(&mut self, gpu: &Gpu, target: &mut GpuScene) -> UploadStepStats {
        let mut bytes_uploaded = 0usize;
        let mut layers_completed = 0usize;

        while let Some(front) = self.queue.front_mut() {
            if front.caps_off < front.caps_bytes.len() {
                let remaining = self.max_bytes_per_frame.saturating_sub(bytes_uploaded);
                let elem = std::mem::size_of::<Capsule>();
                let chunk = (remaining / elem) * elem;
                if chunk == 0 {
                    break;
                }
                let buf = front.caps_buf.get_or_insert_with(|| {
                    gpu.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("caps"),
                        size: front.caps_bytes.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                });
                let end = (front.caps_off + chunk).min(front.caps_bytes.len());
                gpu.queue.write_buffer(buf, front.caps_off as u64, &front.caps_bytes[front.caps_off..end]);
                bytes_uploaded += end - front.caps_off;
                front.caps_off = end;
            }

            if front.caps_off >= front.caps_bytes.len() && front.tris_off < front.tris_bytes.len() {
                let remaining = self.max_bytes_per_frame.saturating_sub(bytes_uploaded);
                let elem = std::mem::size_of::<TriVertex>();
                let chunk = (remaining / elem) * elem;
                if chunk == 0 {
                    break;
                }
                let buf = front.tris_buf.get_or_insert_with(|| {
                    gpu.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("tris"),
                        size: front.tris_bytes.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                });
                let end = (front.tris_off + chunk).min(front.tris_bytes.len());
                gpu.queue.write_buffer(buf, front.tris_off as u64, &front.tris_bytes[front.tris_off..end]);
                bytes_uploaded += end - front.tris_off;
                front.tris_off = end;
            }

            if front.is_complete() {
                let done_layer = self.queue.pop_front().expect("front exists");
                let caps = done_layer.caps_buf.map(|b| (b, done_layer.caps_count));
                let tris = done_layer.tris_buf.map(|b| (b, done_layer.tris_count));
                target.set_layer(done_layer.key, caps, tris);
                layers_completed += 1;
            } else {
                break;
            }
        }

        if self.queue.is_empty() && self.whole_board {
            target.retain_layers(&self.keep_layers);
        }

        UploadStepStats {
            bytes_uploaded,
            layers_completed,
            done: self.queue.is_empty(),
        }
    }
}
