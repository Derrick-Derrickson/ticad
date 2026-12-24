//! Incremental scene update from `ChangeSet` and bounded per-frame GPU uploads (ARCH_REND_002, ARCH_CORE_005).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{mpsc, Arc};
use rayon::prelude::*;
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
///
/// Note: this inspects only `changes.layer_areas`, `changes.events`, and touched item kinds;
/// rendered text, tables, or graphics that resolve cross-item variables (such as `${R1:VALUE}`)
/// on an untouched layer are not automatically marked dirty when the referenced item changes.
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
                // Zone connectivity can add/remove unused-layer pads/vias on that copper layer.
                dirty.insert(SceneLayer::Board(*l));
            }
        }
    }

    let mut touches_holes = false;
    let mut touches_zone = false;
    let mut touches_bonds = false;
    for r in changes.added.iter().chain(&changes.removed).chain(&changes.modified) {
        match r.kind {
            ItemKind::Via => touches_holes = true,
            // A wire bond follows its pads.
            ItemKind::Pad | ItemKind::Footprint => {
                touches_holes = true;
                touches_bonds = true;
            }
            ItemKind::Zone => touches_zone = true,
            ItemKind::WireBond => touches_bonds = true,
            _ => {}
        }
    }
    if touches_holes {
        dirty.insert(SceneLayer::Holes);
    }
    if touches_bonds {
        dirty.insert(SceneLayer::WireBonds);
    }
    if touches_zone {
        for &layer in layer_areas.keys() {
            dirty.insert(SceneLayer::ZoneFill(layer));
        }
    }

    Some(dirty)
}

/// Tessellated layer geometry paired with worker-packed GPU vertex bytes.
#[derive(Debug, Clone)]
pub struct PreparedLayer {
    pub geom: LayerGeom,
    pub caps_bytes: Vec<u8>,
    pub caps_count: u32,
    pub outline_caps_bytes: Vec<u8>,
    pub outline_caps_count: u32,
    pub tris_bytes: Vec<u8>,
    pub tris_count: u32,
}

impl PreparedLayer {
    fn from_geom(mut geom: LayerGeom) -> Self {
        if geom.tiles.tiles.is_empty() && (!geom.caps.is_empty() || !geom.tris.is_empty()) {
            geom.tiles = crate::cull::TileIndex::build(&geom);
        }
        let caps_bytes = if geom.caps.is_empty() {
            Vec::new()
        } else {
            let mut bytes = Vec::with_capacity(geom.tiles.cap_order.len() * std::mem::size_of::<Capsule>());
            for &i in &geom.tiles.cap_order {
                bytes.extend_from_slice(bytemuck::bytes_of(&geom.caps[i as usize]));
            }
            bytes
        };
        let outline_caps_bytes = if geom.outline_caps.is_empty() {
            Vec::new()
        } else {
            bytemuck::cast_slice(&geom.outline_caps).to_vec()
        };
        let outline_caps_count = geom.outline_caps.len() as u32;
        let tris_bytes = if geom.tris.is_empty() {
            Vec::new()
        } else {
            let mut bytes = Vec::with_capacity(geom.tiles.tri_order.len() * 3 * std::mem::size_of::<TriVertex>());
            for &t_i in &geom.tiles.tri_order {
                let base = (t_i as usize) * 3;
                for k in 0..3 {
                    let v = TriVertex {
                        p: geom.tris[base + k],
                        net: geom.tri_nets[base + k],
                        class: geom.tri_classes[base + k],
                    };
                    bytes.extend_from_slice(bytemuck::bytes_of(&v));
                }
            }
            bytes
        };
        let caps_count = geom.tiles.cap_order.len() as u32;
        let tris_count = (geom.tiles.tri_order.len() * 3) as u32;
        Self {
            geom,
            caps_bytes,
            caps_count,
            outline_caps_bytes,
            outline_caps_count,
            tris_bytes,
            tris_count,
        }
    }

    fn is_empty(&self) -> bool {
        self.geom.caps.is_empty() && self.geom.tris.is_empty() && self.geom.outline_caps.is_empty()
    }
}

/// CPU-side tessellation delta and ready-to-upload GPU bytes prepared on the worker pool.
#[derive(Debug, Clone)]
pub struct SceneUpdate {
    pub rev: u64,
    pub bbox_mm: [f32; 4],
    pub layers: BTreeMap<SceneLayer, PreparedLayer>,
    pub whole_board: bool,
}

/// Build an incremental [`SceneUpdate`] for `changes` using worker-pool per-layer/per-tile
/// tessellation and byte packing (ARCH_CORE_009).
pub fn prepare_update(board: &Board, fonts: &FontDb, changes: &ChangeSet) -> SceneUpdate {
    let dirty = dirty_scene_layers(changes);
    let layers = build_layers(board, fonts, dirty.as_ref())
        .into_par_iter()
        .map(|(k, geom)| (k, PreparedLayer::from_geom(geom)))
        .collect();
    SceneUpdate {
        rev: changes.rev,
        bbox_mm: board_bbox_mm(board),
        layers,
        whole_board: dirty.is_none(),
    }
}

/// Non-blocking handle for a [`SceneUpdate`] running on the worker pool (ARCH_CORE_005).
pub struct PendingSceneUpdate {
    rx: mpsc::Receiver<SceneUpdate>,
}

impl PendingSceneUpdate {
    /// Poll for completion without blocking the UI thread.
    pub fn try_recv(&self) -> Option<SceneUpdate> {
        self.rx.try_recv().ok()
    }
}

/// Spawn [`prepare_update`] on the shared rayon worker pool; delivers the finished [`SceneUpdate`]
/// over a non-blocking channel (ARCH_CORE_005).
pub fn spawn_update(board: Arc<Board>, fonts: Arc<FontDb>, changes: Arc<ChangeSet>) -> PendingSceneUpdate {
    let (tx, rx) = mpsc::channel();
    rayon::spawn(move || {
        let upd = prepare_update(&board, &fonts, &changes);
        let _ = tx.send(upd);
    });
    PendingSceneUpdate { rx }
}

impl Scene {
    /// Apply a prepared [`SceneUpdate`] to this CPU [`Scene`], moving layer geometry without cloning.
    ///
    /// Returns `false` and ignores the update if `update.rev` is older than the last applied revision.
    pub fn apply_update(&mut self, update: SceneUpdate) -> bool {
        if self.last_rev.is_some_and(|r| update.rev < r) {
            return false;
        }
        self.last_rev = Some(update.rev);
        self.bbox_mm = update.bbox_mm;
        if update.whole_board {
            self.layers = update
                .layers
                .into_iter()
                .filter(|(_, l)| !l.is_empty())
                .map(|(k, l)| (k, l.geom))
                .collect();
            return true;
        }
        for (layer, prepared) in update.layers {
            if prepared.is_empty() {
                self.layers.remove(&layer);
            } else {
                self.layers.insert(layer, prepared.geom);
            }
        }
        true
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
    outline_caps_bytes: Vec<u8>,
    outline_caps_count: u32,
    outline_caps_buf: Option<wgpu::Buffer>,
    outline_caps_off: usize,
    tris_bytes: Vec<u8>,
    tris_count: u32,
    tris_buf: Option<wgpu::Buffer>,
    tris_off: usize,
    classes_present: u32,
    outline_classes_present: u32,
    tiles: Vec<crate::cull::Tile>,
}

impl PendingLayerUpload {
    fn from_prepared(key: SceneLayer, prepared: PreparedLayer) -> Self {
        Self {
            key,
            caps_bytes: prepared.caps_bytes,
            caps_count: prepared.caps_count,
            caps_buf: None,
            caps_off: 0,
            outline_caps_bytes: prepared.outline_caps_bytes,
            outline_caps_count: prepared.outline_caps_count,
            outline_caps_buf: None,
            outline_caps_off: 0,
            tris_bytes: prepared.tris_bytes,
            tris_count: prepared.tris_count,
            tris_buf: None,
            tris_off: 0,
            classes_present: prepared.geom.classes_present,
            outline_classes_present: prepared.geom.outline_classes_present,
            tiles: prepared.geom.tiles.tiles,
        }
    }

    fn is_complete(&self) -> bool {
        self.caps_off >= self.caps_bytes.len()
            && self.outline_caps_off >= self.outline_caps_bytes.len()
            && self.tris_off >= self.tris_bytes.len()
    }
}

/// Uploads a [`SceneUpdate`] to a [`GpuScene`] in byte-bounded pieces per frame.
pub struct SceneUploader {
    rev: u64,
    queue: VecDeque<PendingLayerUpload>,
    max_bytes_per_frame: usize,
    whole_board: bool,
    keep_layers: BTreeSet<SceneLayer>,
}

impl SceneUploader {
    /// Create an uploader with an explicit per-frame byte budget, moving pre-packed bytes from `update`
    /// in O(number of layers) time on the UI thread (UIG-107).
    pub fn new(update: SceneUpdate, max_bytes_per_frame: usize) -> Self {
        let budget = max_bytes_per_frame.max(std::mem::size_of::<Capsule>());
        let mut keep_layers = BTreeSet::new();
        let mut queue = VecDeque::with_capacity(update.layers.len());
        for (layer, prepared) in update.layers {
            if !prepared.is_empty() {
                keep_layers.insert(layer);
            }
            queue.push_back(PendingLayerUpload::from_prepared(layer, prepared));
        }
        Self {
            rev: update.rev,
            queue,
            max_bytes_per_frame: budget,
            whole_board: update.whole_board,
            keep_layers,
        }
    }

    /// Upload up to `max_bytes_per_frame` bytes to `target` and commit any completed layers.
    ///
    /// Stale updates (`self.rev` older than `target.last_rev`) are discarded immediately.
    pub fn step(&mut self, gpu: &Gpu, target: &mut GpuScene) -> UploadStepStats {
        if target.last_rev.is_some_and(|r| self.rev < r) {
            self.queue.clear();
            return UploadStepStats {
                bytes_uploaded: 0,
                layers_completed: 0,
                done: true,
            };
        }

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

            if front.caps_off >= front.caps_bytes.len() && front.outline_caps_off < front.outline_caps_bytes.len() {
                let remaining = self.max_bytes_per_frame.saturating_sub(bytes_uploaded);
                let elem = std::mem::size_of::<Capsule>();
                let chunk = (remaining / elem) * elem;
                if chunk == 0 {
                    break;
                }
                let buf = front.outline_caps_buf.get_or_insert_with(|| {
                    gpu.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("outline_caps"),
                        size: front.outline_caps_bytes.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                });
                let end = (front.outline_caps_off + chunk).min(front.outline_caps_bytes.len());
                gpu.queue.write_buffer(buf, front.outline_caps_off as u64, &front.outline_caps_bytes[front.outline_caps_off..end]);
                bytes_uploaded += end - front.outline_caps_off;
                front.outline_caps_off = end;
            }

            if front.caps_off >= front.caps_bytes.len()
                && front.outline_caps_off >= front.outline_caps_bytes.len()
                && front.tris_off < front.tris_bytes.len()
            {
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
                let outline_caps = done_layer.outline_caps_buf.map(|b| (b, done_layer.outline_caps_count));
                let tris = done_layer.tris_buf.map(|b| (b, done_layer.tris_count));
                target.set_layer(
                    done_layer.key,
                    caps,
                    outline_caps,
                    tris,
                    done_layer.classes_present,
                    done_layer.outline_classes_present,
                    done_layer.tiles,
                );
                layers_completed += 1;
            } else {
                break;
            }
        }

        if self.queue.is_empty() {
            if self.whole_board {
                target.retain_layers(&self.keep_layers);
            }
            target.last_rev = Some(target.last_rev.map_or(self.rev, |r| r.max(self.rev)));
        }

        UploadStepStats {
            bytes_uploaded,
            layers_completed,
            done: self.queue.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

    #[test]
    fn apply_update_rejects_stale_rev() {
        let mut board = Board::new();
        let net = board.intern_net("N1");
        board.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(10.0, 0.0) },
            width: 200_000,
            layer: LayerId::F_CU,
            net,
            locked: false,
            uuid: "t1".into(),
        });
        let fonts = FontDb::none();

        let mut scene = Scene::default();
        let u2 = prepare_update(&board, &fonts, &ChangeSet::whole_board(2));
        assert!(scene.apply_update(u2));
        assert_eq!(scene.last_rev, Some(2));
        let expected_layers = scene.layers.clone();

        // Older rev 1 on an empty board must be rejected and leave the scene untouched.
        let empty = Board::new();
        let u1 = prepare_update(&empty, &fonts, &ChangeSet::whole_board(1));
        assert!(!scene.apply_update(u1));
        assert_eq!(scene.last_rev, Some(2));
        assert_eq!(scene.layers, expected_layers);
    }

    #[test]
    fn spawn_update_packs_bytes_on_pool() {
        let mut board = Board::new();
        board.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(5.0, 5.0) },
            width: 200_000,
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: "t2".into(),
        });
        let fonts = Arc::new(FontDb::none());
        let changes = Arc::new(ChangeSet::whole_board(1));
        let pending = spawn_update(Arc::new(board), fonts, changes);

        let start = std::time::Instant::now();
        let upd = loop {
            if let Some(u) = pending.try_recv() {
                break u;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "spawn_update timed out");
            std::thread::yield_now();
        };

        let fcu = upd.layers.get(&SceneLayer::Board(LayerId::F_CU)).expect("F.Cu layer");
        assert_eq!(fcu.caps_count as usize, fcu.geom.caps.len());
        assert_eq!(fcu.caps_bytes.len(), fcu.geom.caps.len() * std::mem::size_of::<Capsule>());
        assert_eq!(fcu.tris_count as usize, fcu.geom.tris.len());
        assert_eq!(fcu.tris_bytes.len(), fcu.geom.tris.len() * std::mem::size_of::<TriVertex>());
    }
}
