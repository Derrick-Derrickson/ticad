//! Interactive move tool: user-chosen anchor point, one-after-another (`edit.move_each`),
//! push/avoid background resolution, and optimal-position vector (T2.549, REQ_BRD_088,
//! REQ_BRD_090, REQ_BRD_107, ARCH_PLACE_001, ARCH_UI_006). The preview job runs in the
//! interactive class and also highlights courtyard overlaps ([`crate::tools::move_collision`],
//! T3.061, REQ_BRD_202).

use crate::appearance::AppearanceHandle;
use crate::params::{ParamSpec, ParamType};
use crate::pick::{pick, Filter};
use crate::selection::Selection;
use crate::snap::{SnapContext, Snapper};
use crate::tools::move_collision::{self, Collisions, PlacementQuery};
use crate::tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolStep,
};
use crate::units::{DisplayUnits, UnitsHandle};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::{Op, Snapshot};
use ticad_engine::command::{Params, Value};
use ticad_engine::courtyard;
use ticad_engine::place_modes::{parse_place_mode, resolve_move, PlaceMode};
use ticad_geom::ItemIndex;
use ticad_model::item::Item;
use ticad_model::read::translate_graphic;
use ticad_model::units::{to_mm, Nm, Point, Rect};
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, PadShape, Shape};

/// Stable tool identifier for the interactive move tool.
pub const MOVE_TOOL_ID: &str = "move";

/// Default upper bound on connected far-end pads sampled for the optimal-position centroid.
pub const DEFAULT_MAX_CENTROID_SAMPLES: usize = 512;

const DEFAULT_PICK_RADIUS_NM: Nm = 500_000;
const DEFAULT_DRAG_THRESHOLD_NM: Nm = 100_000;

static NEXT_JOB_KEY: AtomicU64 = AtomicU64::new(0);

const OUTLINE_COLOR: OverlayColor = OverlayColor::rgba(255, 200, 80, 220);
const COURTYARD_COLOR: OverlayColor = OverlayColor::rgba(140, 210, 255, 200);
const VECTOR_COLOR: OverlayColor = OverlayColor::rgba(110, 240, 170, 230);
const ANCHOR_COLOR: OverlayColor = OverlayColor::rgba(255, 240, 120, 240);
const TEXT_COLOR: OverlayColor = OverlayColor::rgba(240, 240, 245, 240);

/// Preview data for a single footprint currently being moved.
#[derive(Clone, Debug)]
pub struct MovedFootprintPreview {
    pub original_uuid: String,
    pub reference: String,
    pub new_pos: Point,
    pub delta: Point,
    pub footprint: Footprint,
    pub courtyard_overlap: bool,
    pub optimal_centroid: Option<Point>,
}

/// Structured preview state exposed by [`MoveTool`] for [`crate::overlays::move_overlay`].
#[derive(Clone, Debug)]
pub struct MovePreviewData {
    pub anchor: Point,
    pub current_anchor: Point,
    pub delta: Point,
    pub mode: PlaceMode,
    pub moved_footprints: Vec<MovedFootprintPreview>,
    pub non_footprint_uuids: Vec<String>,
    pub candidate_anchor: Option<Point>,
    pub move_each_progress: Option<(usize, usize)>,
}

#[derive(Clone)]
struct MoveSession {
    anchor: Point,
    grab_point: Point,
    current_anchor: Point,
    dragged: bool,
    click_place: bool,
    uuids: Vec<String>,
    /// Index of the active item when `move_each` is enabled.
    active_index: usize,
    /// Accumulated per-item deltas in `move_each` mode.
    recorded_deltas: Vec<Point>,
    /// Working board with all prior `move_each` placements (and any pushed items) applied.
    working_board: Board,
    /// Previews for items already placed in `move_each` mode.
    placed_footprints: Vec<MovedFootprintPreview>,
    /// Cached far-end centroids per footprint UUID (computed off the UI thread).
    centroids: HashMap<String, Option<Point>>,
    /// Latest resolved footprint previews from the background job (or synchronous fallback).
    moved_footprints: Vec<MovedFootprintPreview>,
    non_footprint_uuids: Vec<String>,
    snapshot: Arc<Snapshot>,
    /// Overlaps of the latest cursor position the background job answered.
    collisions: Collisions,
    /// Item index of `snapshot`, kept once built so no later job builds it again.
    index: Arc<OnceLock<Arc<ItemIndex>>>,
}

#[derive(Clone)]
enum MovePhase {
    Idle,
    PickAnchor {
        candidate: Option<Point>,
        uuids: Vec<String>,
    },
    Moving(Box<MoveSession>),
}

struct MoveJobResult {
    gen_id: u64,
    centroids: HashMap<String, Option<Point>>,
    moved_footprints: Vec<MovedFootprintPreview>,
    collisions: Collisions,
}

struct PendingMoveJob {
    /// The plain thread used without a job scheduler; a scheduled job has nothing to join.
    handle: Option<JoinHandle<()>>,
    rx: Mutex<mpsc::Receiver<MoveJobResult>>,
}

/// Compute the centroid of the far ends of all non-zero-net connections of `fp_uuid`.
///
/// Bounded by `max_samples` so large power/ground nets stay O(1)-capped.
pub fn compute_connection_centroid(
    board: &Board,
    fp_uuid: &str,
    max_samples: usize,
) -> Option<Point> {
    if max_samples == 0 {
        return None;
    }
    let fp = board.footprints.iter().find(|f| f.uuid == fp_uuid)?;
    let nets: HashSet<u32> = fp
        .pads
        .iter()
        .map(|p| p.net.0)
        .filter(|&n| n != 0)
        .collect();
    if nets.is_empty() {
        return None;
    }

    let mut sum_x: i128 = 0;
    let mut sum_y: i128 = 0;
    let mut count: usize = 0;

    'outer: for other in &board.footprints {
        if other.uuid == fp.uuid {
            continue;
        }
        for pad in &other.pads {
            if pad.net.0 != 0 && nets.contains(&pad.net.0) {
                sum_x += pad.pos.x as i128;
                sum_y += pad.pos.y as i128;
                count += 1;
                if count >= max_samples {
                    break 'outer;
                }
            }
        }
    }

    if count == 0 {
        None
    } else {
        Some(Point::new(
            (sum_x / count as i128) as Nm,
            (sum_y / count as i128) as Nm,
        ))
    }
}

/// Interactive move tool (`"move"`).
pub struct MoveTool {
    selection: Arc<Mutex<Selection>>,
    appearance: AppearanceHandle,
    units: UnitsHandle,
    snapper: Option<Arc<Snapper>>,
    pick_radius: Nm,
    drag_threshold: Nm,
    mode: PlaceMode,
    pick_anchor_first: bool,
    move_each: bool,
    max_centroid_samples: usize,
    phase: MovePhase,
    preview_cache: Arc<Mutex<Option<MovePreviewData>>>,
    job_generation: Arc<AtomicU64>,
    pending_job: Option<PendingMoveJob>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    jobs: Option<Arc<Jobs>>,
    /// Job key of this tool, so that only its own newer job supersedes an older one.
    job_key: String,
    queries: Vec<Arc<dyn PlacementQuery>>,
}

impl Default for MoveTool {
    fn default() -> Self {
        Self::new(
            Arc::new(Mutex::new(Selection::new())),
            AppearanceHandle::default(),
            UnitsHandle::default(),
        )
    }
}

impl MoveTool {
    /// Create a move tool bound to `selection`, `appearance`, and `units`.
    pub fn new(
        selection: Arc<Mutex<Selection>>,
        appearance: AppearanceHandle,
        units: UnitsHandle,
    ) -> Self {
        Self {
            selection,
            appearance,
            units,
            snapper: None,
            pick_radius: DEFAULT_PICK_RADIUS_NM,
            drag_threshold: DEFAULT_DRAG_THRESHOLD_NM,
            mode: PlaceMode::Free,
            pick_anchor_first: false,
            move_each: false,
            max_centroid_samples: DEFAULT_MAX_CENTROID_SAMPLES,
            phase: MovePhase::Idle,
            preview_cache: Arc::new(Mutex::new(None)),
            job_generation: Arc::new(AtomicU64::new(0)),
            pending_job: None,
            wake: None,
            jobs: None,
            job_key: format!("move.preview.{}", NEXT_JOB_KEY.fetch_add(1, Ordering::Relaxed)),
            queries: move_collision::default_queries(),
        }
    }

    /// Add a bounded placement query whose hits are highlighted with the courtyard overlaps.
    pub fn with_placement_query(mut self, query: Arc<dyn PlacementQuery>) -> Self {
        self.queries.push(query);
        self
    }

    pub fn with_snapper(mut self, snapper: Arc<Snapper>) -> Self {
        self.snapper = Some(snapper);
        self
    }

    pub fn with_mode(mut self, mode: PlaceMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_pick_anchor(mut self, pick_anchor: bool) -> Self {
        self.pick_anchor_first = pick_anchor;
        self
    }

    pub fn with_move_each(mut self, move_each: bool) -> Self {
        self.move_each = move_each;
        self
    }

    pub fn with_pick_radius(mut self, radius: Nm) -> Self {
        self.pick_radius = radius.max(0);
        self
    }

    pub fn with_drag_threshold(mut self, threshold: Nm) -> Self {
        self.drag_threshold = threshold.max(0);
        self
    }

    pub fn with_max_centroid_samples(mut self, max: usize) -> Self {
        self.max_centroid_samples = max;
        self
    }

    pub fn selection(&self) -> &Arc<Mutex<Selection>> {
        &self.selection
    }

    pub fn current_mode(&self) -> PlaceMode {
        self.mode
    }

    pub fn is_moving(&self) -> bool {
        !matches!(self.phase, MovePhase::Idle)
    }

    /// Shared handle to the latest [`MovePreviewData`] for headless overlay rendering and tests.
    pub fn preview_handle(&self) -> Arc<Mutex<Option<MovePreviewData>>> {
        self.preview_cache.clone()
    }

    /// Snapshot of the current preview data, if a move or anchor pick is active.
    pub fn preview_data(&self) -> Option<MovePreviewData> {
        self.preview_cache.lock().unwrap().clone()
    }

    /// Attach a footprint by UUID directly to the cursor for click-to-place positioning
    /// (used by `place.pick` and `place.find`, REQ_BRD_086, REQ_BRD_087).
    pub fn attach_footprint(
        &mut self,
        uuid: &str,
        cursor: Option<Point>,
        snapshot: &Snapshot,
    ) -> Result<ToolStep, String> {
        let fp = snapshot
            .board
            .footprints
            .iter()
            .find(|f| f.uuid == uuid)
            .ok_or_else(|| format!("footprint '{uuid}' not found on board"))?;
        let reference = fp.reference.clone();
        let anchor = fp.pos;
        let target = cursor.unwrap_or(anchor);
        self.selection.lock().unwrap().replace([uuid.to_owned()]);
        self.start_session(anchor, anchor, true, vec![uuid.to_owned()], snapshot);
        if target != anchor {
            let delta = target - anchor;
            if let MovePhase::Moving(session) = &mut self.phase {
                session.current_anchor = target;
                for fp_prev in &mut session.moved_footprints {
                    if let Some(orig) = session
                        .working_board
                        .footprints
                        .iter()
                        .find(|f| f.uuid == fp_prev.original_uuid)
                    {
                        fp_prev.footprint = shift_footprint(orig, delta);
                        fp_prev.new_pos = fp_prev.footprint.pos;
                        fp_prev.delta = delta;
                    }
                }
            }
            self.schedule_preview_job();
            self.sync_preview_cache();
        }
        Ok(ToolStep::cont().with_hint(format!(
            "Place {reference} · click to place · Esc cancel"
        )))
    }

    fn snap_point(&self, raw: Point, modifiers: Modifiers, snapshot: &Snapshot) -> Point {
        snap_point_with(&self.snapper, raw, modifiers, snapshot)
    }

    fn snap_moved_point(
        &self,
        anchor: Point,
        raw_delta: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> Point {
        snap_moved_with(&self.snapper, anchor, raw_delta, modifiers, snapshot)
    }

    fn resolve_target_uuids(&self, point: Point, snapshot: &Snapshot) -> Vec<String> {
        let sel = self.selection.lock().unwrap();
        if !sel.is_empty() {
            let mut seen = std::collections::HashSet::new();
            let resolved: Vec<String> = sel
                .items()
                .iter()
                .filter(|u| !u.is_empty())
                .map(|u| {
                    resolve_footprint_uuid(u, &snapshot.board).unwrap_or_else(|| u.clone())
                })
                .filter(|u| seen.insert(u.clone()))
                .collect();
            if !resolved.is_empty() {
                return resolved;
            }
        }
        drop(sel);

        let app = self.appearance.get();
        let filter = Filter::all();
        let cands = pick(point, self.pick_radius, &filter, &app, snapshot);
        if let Some(first) = cands.first() {
            let uuid = resolve_footprint_uuid(&first.uuid, &snapshot.board)
                .unwrap_or_else(|| first.uuid.clone());
            self.selection.lock().unwrap().replace([uuid.clone()]);
            vec![uuid]
        } else {
            Vec::new()
        }
    }

    fn start_session(
        &mut self,
        anchor: Point,
        grab_point: Point,
        click_place: bool,
        uuids: Vec<String>,
        snapshot: &Snapshot,
    ) {
        let snap_arc = Arc::new(snapshot.clone());
        let working_board = (*snap_arc.board).clone();
        let active_uuids = if self.move_each && !uuids.is_empty() {
            vec![uuids[0].clone()]
        } else {
            uuids.clone()
        };
        let (moved_footprints, non_footprint_uuids) =
            build_initial_previews(&working_board, &active_uuids, Point::ZERO);
        let session = MoveSession {
            anchor,
            grab_point,
            current_anchor: anchor,
            dragged: false,
            click_place,
            uuids,
            active_index: 0,
            recorded_deltas: Vec::new(),
            working_board,
            placed_footprints: Vec::new(),
            centroids: HashMap::new(),
            moved_footprints,
            non_footprint_uuids,
            snapshot: snap_arc,
            collisions: Collisions::default(),
            index: Arc::default(),
        };
        self.phase = MovePhase::Moving(Box::new(session));
        self.schedule_preview_job();
        self.sync_preview_cache();
    }

    fn sync_preview_cache(&self) {
        let data = match &self.phase {
            MovePhase::Idle => None,
            MovePhase::PickAnchor { candidate, .. } => Some(MovePreviewData {
                anchor: candidate.unwrap_or(Point::ZERO),
                current_anchor: candidate.unwrap_or(Point::ZERO),
                delta: Point::ZERO,
                mode: self.mode,
                moved_footprints: Vec::new(),
                non_footprint_uuids: Vec::new(),
                candidate_anchor: *candidate,
                move_each_progress: None,
            }),
            MovePhase::Moving(s) => Some(MovePreviewData {
                anchor: s.anchor,
                current_anchor: s.current_anchor,
                delta: s.current_anchor - s.anchor,
                mode: self.mode,
                moved_footprints: s.moved_footprints.clone(),
                non_footprint_uuids: s.non_footprint_uuids.clone(),
                candidate_anchor: None,
                move_each_progress: if self.move_each {
                    Some((s.active_index, s.uuids.len()))
                } else {
                    None
                },
            }),
        };
        *self.preview_cache.lock().unwrap() = data;
    }

    fn schedule_preview_job(&mut self) {
        let MovePhase::Moving(session) = &self.phase else {
            return;
        };
        let gen_id = self.job_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let working_snap = if session.placed_footprints.is_empty() {
            session.snapshot.clone()
        } else {
            Arc::new(Snapshot::new(
                session.snapshot.rev,
                Arc::new(session.working_board.clone()),
            ))
        };
        let placed_footprints = session.placed_footprints.clone();
        let active_uuids: Vec<String> = if self.move_each {
            session
                .uuids
                .get(session.active_index)
                .cloned()
                .into_iter()
                .collect()
        } else {
            session.uuids.clone()
        };
        let delta = session.current_anchor - session.anchor;
        let mode = self.mode;
        let cached_centroids = session.centroids.clone();
        let max_samples = self.max_centroid_samples;
        let gen_ref = self.job_generation.clone();
        let wake = self.wake.clone();
        let base = session.snapshot.clone();
        let index_cell = session.index.clone();
        let queries = self.queries.clone();
        let (tx, rx) = mpsc::channel();

        let run = move |cancelled: &dyn Fn() -> bool| {
            // A result for an older cursor position is dropped.
            let stale = || cancelled() || gen_ref.load(Ordering::Acquire) != gen_id;
            if stale() {
                return;
            }

            let mut centroids = cached_centroids;
            let mut moved_footprints = placed_footprints;

            // Resolve push/avoid when moving a single footprint.
            let mut resolved_map: HashMap<String, Footprint> = HashMap::new();
            if mode != PlaceMode::Free
                && active_uuids.len() == 1
                && let Some(fp) = working_snap
                    .board
                    .footprints
                    .iter()
                    .find(|f| f.uuid == active_uuids[0])
                && let Ok(ops) = resolve_move(&working_snap, &fp.uuid, fp.pos + delta, mode)
            {
                for op in ops {
                    if let Op::Replace(Item::Footprint(updated)) = op {
                        resolved_map.insert(updated.uuid.clone(), updated);
                    }
                }
            }

            for uuid in &active_uuids {
                if stale() {
                    return;
                }
                let Some(orig_fp) = working_snap
                    .board
                    .footprints
                    .iter()
                    .find(|f| f.uuid == *uuid)
                else {
                    continue;
                };
                let moved_fp = resolved_map
                    .remove(uuid)
                    .unwrap_or_else(|| shift_footprint(orig_fp, delta));
                let eff_delta = moved_fp.pos - orig_fp.pos;
                let centroid = *centroids.entry(uuid.clone()).or_insert_with(|| {
                    compute_connection_centroid(&working_snap.board, uuid, max_samples)
                });

                upsert_moved_preview(
                    &mut moved_footprints,
                    MovedFootprintPreview {
                        original_uuid: orig_fp.uuid.clone(),
                        reference: orig_fp.reference.clone(),
                        new_pos: moved_fp.pos,
                        delta: eff_delta,
                        footprint: moved_fp,
                        courtyard_overlap: false,
                        optimal_centroid: centroid,
                    },
                );
            }

            // Include any additional footprints pushed by `resolve_move`.
            for (pushed_uuid, pushed_fp) in resolved_map {
                let Some(orig_fp) = working_snap
                    .board
                    .footprints
                    .iter()
                    .find(|f| f.uuid == pushed_uuid)
                else {
                    continue;
                };
                let eff_delta = pushed_fp.pos - orig_fp.pos;
                upsert_moved_preview(
                    &mut moved_footprints,
                    MovedFootprintPreview {
                        original_uuid: orig_fp.uuid.clone(),
                        reference: orig_fp.reference.clone(),
                        new_pos: pushed_fp.pos,
                        delta: eff_delta,
                        footprint: pushed_fp,
                        courtyard_overlap: false,
                        optimal_centroid: None,
                    },
                );
            }

            // Courtyard overlaps of every footprint at its trial position, through the index of
            // the unchanged board.
            let index = index_cell.get().cloned().unwrap_or_else(|| {
                let built = ticad_engine::pipeline::index::of(&base);
                let _ = index_cell.set(built.clone());
                built
            });
            let at_trial: Vec<&Footprint> = moved_footprints.iter().map(|p| &p.footprint).collect();
            let collisions = move_collision::find(
                &base.board,
                &index,
                &at_trial,
                &active_uuids,
                &queries,
                delta,
                &stale,
            );
            for preview in &mut moved_footprints {
                preview.courtyard_overlap = collisions.involves(&preview.original_uuid);
            }

            if stale() {
                return;
            }
            let _ = tx.send(MoveJobResult {
                gen_id,
                centroids,
                moved_footprints,
                collisions,
            });
            if let Some(w) = wake {
                w();
            }
        };

        let handle = match &self.jobs {
            Some(jobs) => {
                // The result comes back on the channel, so the job handle is not kept.
                drop(jobs.spawn_titled(
                    JobClass::Interactive,
                    self.job_key.clone(),
                    "move.preview",
                    move |ctx| run(&|| ctx.cancelled()),
                ));
                None
            }
            None => Some(std::thread::spawn(move || run(&|| false))),
        };

        self.pending_job = Some(PendingMoveJob {
            handle,
            rx: Mutex::new(rx),
        });
    }

    fn finish_pending_job(&mut self) {
        if let Some(handle) = self.pending_job.take().and_then(|job| job.handle) {
            let _ = handle.join();
        }
    }

    fn commit_session(&mut self, mut session: Box<MoveSession>) -> ToolStep {
        let delta = session.current_anchor - session.anchor;
        if self.move_each {
            session.recorded_deltas.push(delta);
            if session.active_index + 1 < session.uuids.len() {
                let prev_uuid = session.uuids[session.active_index].clone();
                if self.mode == PlaceMode::Free {
                    if let Some(idx) = session.working_board.footprints.by_uuid(&prev_uuid) {
                        let orig_fp = session.working_board.footprints[idx].clone();
                        let moved_fp = shift_footprint(&orig_fp, delta);
                        // The next preview job asks again for the placed footprint.
                        let overlap = session.collisions.involves(&orig_fp.uuid);
                        session.working_board.footprints.replace(idx, moved_fp.clone());
                        upsert_moved_preview(
                            &mut session.placed_footprints,
                            MovedFootprintPreview {
                                original_uuid: orig_fp.uuid,
                                reference: orig_fp.reference,
                                new_pos: moved_fp.pos,
                                delta,
                                footprint: moved_fp,
                                courtyard_overlap: overlap,
                                optimal_centroid: None,
                            },
                        );
                    } else if let Some(idx) = session.working_board.vias.by_uuid(&prev_uuid) {
                        let mut via = session.working_board.vias[idx].clone();
                        via.pos = via.pos + delta;
                        session.working_board.vias.replace(idx, via);
                    }
                } else {
                    let working_snap = Snapshot::new(
                        session.snapshot.rev,
                        Arc::new(session.working_board.clone()),
                    );
                    if let Some(fp_idx) = working_snap.board.footprints.by_uuid(&prev_uuid) {
                        let target_pos = working_snap.board.footprints[fp_idx].pos + delta;
                        if let Ok(ops) =
                            resolve_move(&working_snap, &prev_uuid, target_pos, self.mode)
                        {
                            for op in ops {
                                if let Op::Replace(Item::Footprint(updated)) = op
                                    && let Some(idx) =
                                        session.working_board.footprints.by_uuid(&updated.uuid)
                                {
                                    let orig_pos = session.working_board.footprints[idx].pos;
                                    session
                                        .working_board
                                        .footprints
                                        .replace(idx, updated.clone());
                                    upsert_moved_preview(
                                        &mut session.placed_footprints,
                                        MovedFootprintPreview {
                                            original_uuid: updated.uuid.clone(),
                                            reference: updated.reference.clone(),
                                            new_pos: updated.pos,
                                            delta: updated.pos - orig_pos,
                                            footprint: updated,
                                            courtyard_overlap: false,
                                            optimal_centroid: None,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }

                session.active_index += 1;
                let next_uuid = session.uuids[session.active_index].clone();
                let next_anchor = item_anchor(&session.working_board, &next_uuid)
                    .unwrap_or(session.current_anchor);
                session.anchor = next_anchor;
                session.grab_point = next_anchor;
                session.current_anchor = next_anchor;
                session.dragged = false;
                session.click_place = true;
                session.collisions = Collisions::default();
                let (next_moved_fps, non_fps) =
                    build_initial_previews(&session.working_board, &[next_uuid], Point::ZERO);
                let mut moved_fps = session.placed_footprints.clone();
                for p in next_moved_fps {
                    upsert_moved_preview(&mut moved_fps, p);
                }
                session.moved_footprints = moved_fps;
                session.non_footprint_uuids = non_fps;
                let progress = (session.active_index + 1, session.uuids.len());
                self.phase = MovePhase::Moving(session);
                self.schedule_preview_job();
                self.sync_preview_cache();
                return ToolStep::cont().with_hint(format!(
                    "Place item {} of {} · Esc cancel",
                    progress.0, progress.1
                ));
            }
            self.finish_pending_job();
            self.phase = MovePhase::Idle;
            self.sync_preview_cache();

            if session.recorded_deltas.iter().all(|d| *d == Point::ZERO) {
                return ToolStep::cont();
            }
            let targets_str = session
                .recorded_deltas
                .iter()
                .map(|d| format!("{:.6},{:.6}", to_mm(d.x), to_mm(d.y)))
                .collect::<Vec<_>>()
                .join(" ");
            let items_str = session.uuids.join(" ");
            return ToolStep::cont().with_command(ToolCommand::new(
                "edit.move_each",
                Params::new()
                    .text("targets", &targets_str)
                    .with("relative", Value::Bool(true))
                    .text("mode", place_mode_str(self.mode))
                    .text("items", &items_str),
            ));
        }

        self.finish_pending_job();
        self.phase = MovePhase::Idle;
        self.sync_preview_cache();

        if delta == Point::ZERO {
            return ToolStep::cont();
        }
        let target_str = format!("{:.6}mm,{:.6}mm", to_mm(delta.x), to_mm(delta.y));
        let items_str = session.uuids.join(" ");
        ToolStep::cont().with_command(ToolCommand::new(
            "edit.move",
            Params::new()
                .text("target", &target_str)
                .with("relative", Value::Bool(true))
                .text("mode", place_mode_str(self.mode))
                .text("items", &items_str),
        ))
    }

    fn handle_pointer_down(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let phase = std::mem::replace(&mut self.phase, MovePhase::Idle);
        match phase {
            MovePhase::Idle => {
                let uuids = self.resolve_target_uuids(point, snapshot);
                if uuids.is_empty() {
                    self.sync_preview_cache();
                    return ToolStep::cont();
                }
                let anchor = self.snap_point(point, modifiers, snapshot);
                let click_place = self.pick_anchor_first;
                self.start_session(anchor, point, click_place, uuids, snapshot);
                ToolStep::cont().with_hint("Move selection · Esc cancel")
            }
            MovePhase::PickAnchor { uuids, .. } => {
                let targets = if uuids.is_empty() {
                    self.resolve_target_uuids(point, snapshot)
                } else {
                    uuids
                };
                if targets.is_empty() {
                    self.sync_preview_cache();
                    return ToolStep::cont();
                }
                let anchor = self.snap_point(point, modifiers, snapshot);
                self.start_session(anchor, point, true, targets, snapshot);
                ToolStep::cont().with_hint("Move to target and click to place · Esc cancel")
            }
            MovePhase::Moving(mut session) => {
                let raw_delta = point - session.grab_point;
                session.current_anchor =
                    self.snap_moved_point(session.anchor, raw_delta, modifiers, snapshot);
                self.commit_session(session)
            }
        }
    }

    fn handle_pointer_move(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let snapper = self.snapper.clone();
        let drag_threshold = self.drag_threshold;
        match &mut self.phase {
            MovePhase::Idle => ToolStep::cont(),
            MovePhase::PickAnchor { candidate, .. } => {
                *candidate = Some(snap_point_with(&snapper, point, modifiers, snapshot));
                self.sync_preview_cache();
                ToolStep::cont()
            }
            MovePhase::Moving(session) => {
                if !session.dragged && past_threshold(session.grab_point, point, drag_threshold) {
                    session.dragged = true;
                }
                let raw_delta = point - session.grab_point;
                let snapped =
                    snap_moved_with(&snapper, session.anchor, raw_delta, modifiers, snapshot);
                if snapped == session.current_anchor {
                    return ToolStep::cont();
                }
                session.current_anchor = snapped;
                let delta = session.current_anchor - session.anchor;
                let active_uuid = if self.move_each {
                    session.uuids.get(session.active_index).map(String::as_str)
                } else {
                    None
                };
                for fp_prev in &mut session.moved_footprints {
                    if let Some(active) = active_uuid
                        && fp_prev.original_uuid != active
                    {
                        continue;
                    }
                    if let Some(orig) = session
                        .working_board
                        .footprints
                        .iter()
                        .find(|f| f.uuid == fp_prev.original_uuid)
                    {
                        fp_prev.footprint = shift_footprint(orig, delta);
                        fp_prev.new_pos = fp_prev.footprint.pos;
                        fp_prev.delta = delta;
                    }
                }
                self.schedule_preview_job();
                self.sync_preview_cache();
                ToolStep::cont()
            }
        }
    }

    fn handle_pointer_up(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        snapshot: &Snapshot,
    ) -> ToolStep {
        let MovePhase::Moving(mut session) =
            std::mem::replace(&mut self.phase, MovePhase::Idle)
        else {
            return ToolStep::cont();
        };
        if session.click_place || !session.dragged {
            session.click_place = true;
            self.phase = MovePhase::Moving(session);
            self.sync_preview_cache();
            return ToolStep::cont();
        }
        let raw_delta = point - session.grab_point;
        session.current_anchor =
            self.snap_moved_point(session.anchor, raw_delta, modifiers, snapshot);
        self.commit_session(session)
    }

    fn handle_point(&mut self, point: Point, snapshot: &Snapshot) -> ToolStep {
        let phase = std::mem::replace(&mut self.phase, MovePhase::Idle);
        match phase {
            MovePhase::Idle => {
                let uuids = self.resolve_target_uuids(point, snapshot);
                if uuids.is_empty() {
                    self.sync_preview_cache();
                    return ToolStep::cont();
                }
                let anchor = self.snap_point(point, Modifiers::NONE, snapshot);
                self.start_session(anchor, point, true, uuids, snapshot);
                ToolStep::cont()
            }
            MovePhase::PickAnchor { uuids, .. } => {
                let targets = if uuids.is_empty() {
                    self.resolve_target_uuids(point, snapshot)
                } else {
                    uuids
                };
                if targets.is_empty() {
                    self.sync_preview_cache();
                    return ToolStep::cont();
                }
                let anchor = self.snap_point(point, Modifiers::NONE, snapshot);
                self.start_session(anchor, point, true, targets, snapshot);
                ToolStep::cont()
            }
            MovePhase::Moving(mut session) => {
                let raw_delta = point - session.grab_point;
                session.current_anchor =
                    self.snap_moved_point(session.anchor, raw_delta, Modifiers::NONE, snapshot);
                self.commit_session(session)
            }
        }
    }
}

impl Tool for MoveTool {
    fn id(&self) -> &str {
        MOVE_TOOL_ID
    }

    fn title(&self) -> &str {
        "Move"
    }

    fn options(&self) -> Schema {
        Schema::new()
            .with(
                ParamSpec::optional("mode", ParamType::Text, Value::Text("free".into()))
                    .choices(["free", "push", "avoid"])
                    .doc("Placement mode: free, push, or avoid"),
            )
            .with(
                ParamSpec::optional("pick_anchor", ParamType::Bool, Value::Bool(false))
                    .doc("Pick a custom anchor snap point before dragging"),
            )
            .with(
                ParamSpec::optional("move_each", ParamType::Bool, Value::Bool(false))
                    .doc("Move each item of a multi-item selection one after another"),
            )
    }

    fn on_input(&mut self, input: &Input, snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_down(*point, *modifiers, snapshot),
            Input::PointerMove { point, modifiers } => {
                self.handle_pointer_move(*point, *modifiers, snapshot)
            }
            Input::PointerUp {
                point,
                button: MouseButton::Left,
                modifiers,
            } => self.handle_pointer_up(*point, *modifiers, snapshot),
            Input::Point(point) => self.handle_point(*point, snapshot),
            Input::Key {
                key: Key::Char('a'),
                ..
            } if matches!(self.phase, MovePhase::Idle) => {
                let uuids = self.selection.lock().unwrap().items().to_vec();
                self.phase = MovePhase::PickAnchor {
                    candidate: None,
                    uuids,
                };
                self.sync_preview_cache();
                ToolStep::cont().with_hint("Pick anchor point · Esc cancel")
            }
            Input::Value { name, value } => {
                match (name.as_str(), value) {
                    ("mode", Value::Text(raw)) => {
                        if let Ok(m) = parse_place_mode(raw) {
                            self.mode = m;
                            self.schedule_preview_job();
                            self.sync_preview_cache();
                        }
                    }
                    ("pick_anchor", Value::Bool(b)) => {
                        self.pick_anchor_first = *b;
                        if *b && matches!(self.phase, MovePhase::Idle) {
                            let uuids = self.selection.lock().unwrap().items().to_vec();
                            self.phase = MovePhase::PickAnchor {
                                candidate: None,
                                uuids,
                            };
                            self.sync_preview_cache();
                        }
                    }
                    ("move_each", Value::Bool(b)) => {
                        self.move_each = *b;
                    }
                    _ => {}
                }
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn poll(&mut self) -> bool {
        let Some(job) = &self.pending_job else {
            return false;
        };
        let mut latest: Option<MoveJobResult> = None;
        let mut closed = false;
        if let Ok(rx) = job.rx.lock() {
            loop {
                match rx.try_recv() {
                    Ok(res) => latest = Some(res),
                    Err(e) => {
                        closed = e == mpsc::TryRecvError::Disconnected;
                        break;
                    }
                }
            }
        }
        let Some(res) = latest else {
            // A job cancelled from the status bar ends without a result.
            if closed {
                self.finish_pending_job();
            }
            return false;
        };
        self.finish_pending_job();
        let current_gen = self.job_generation.load(Ordering::Acquire);
        if res.gen_id != current_gen {
            return false;
        }
        if let MovePhase::Moving(session) = &mut self.phase {
            session.centroids = res.centroids;
            session.moved_footprints = res.moved_footprints;
            session.collisions = res.collisions;
            self.sync_preview_cache();
            return true;
        }
        false
    }

    fn preview(&self) -> Overlay {
        let mut ov = Overlay::new();
        let Some(data) = self.preview_data() else {
            return ov;
        };
        if let Some(cand) = data.candidate_anchor {
            ov.push(OverlayPrimitive::Marker {
                at: cand,
                label: Some("anchor".into()),
                color: ANCHOR_COLOR,
            });
            return ov;
        }
        for fp_prev in &data.moved_footprints {
            // New outline
            let bbox = footprint_outline_rect(&fp_prev.footprint);
            if !bbox.is_empty() {
                ov.push(OverlayPrimitive::Rect {
                    a: bbox.min,
                    b: bbox.max,
                    filled: false,
                    color: OUTLINE_COLOR,
                });
            }
            // New courtyard
            let crtyd = courtyard(&fp_prev.footprint);
            if !crtyd.is_empty() && !fp_prev.courtyard_overlap {
                ov.push(OverlayPrimitive::DashedRect {
                    a: crtyd.min,
                    b: crtyd.max,
                    color: COURTYARD_COLOR,
                });
            }
            // Optimal-position vector (dashed segments + arrowhead wings, UIG-045)
            if let Some(centroid) = fp_prev.optimal_centroid {
                push_dashed_vector(&mut ov, fp_prev.new_pos, centroid);
            }
        }
        // Overlapping courtyards, the moved ones and the others, hatched (UIG-060).
        if let MovePhase::Moving(session) = &self.phase {
            session.collisions.draw(&mut ov, data.delta);
        }
        // Offset readout (UIG-060)
        let readout = format_delta(data.delta, self.units.get());
        ov.push(OverlayPrimitive::Text {
            at: data.current_anchor,
            text: readout,
            color: TEXT_COLOR,
            cursor_anchored: true,
        });
        ov.push(OverlayPrimitive::Marker {
            at: data.current_anchor,
            label: None,
            color: ANCHOR_COLOR,
        });
        ov
    }

    fn status_hint(&self) -> Option<String> {
        match &self.phase {
            MovePhase::Idle => Some("Move: click or drag selection · A pick anchor · Esc exit".into()),
            MovePhase::PickAnchor { .. } => Some("Pick anchor point · Esc cancel".into()),
            MovePhase::Moving(s) => {
                let step = if self.move_each {
                    format!("Place item {} of {}", s.active_index + 1, s.uuids.len())
                } else {
                    "Move selection".to_owned()
                };
                Some(match s.collisions.hint() {
                    Some(overlap) => format!("{step} · {overlap} · Esc cancel"),
                    None => format!("{step} · Esc cancel"),
                })
            }
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if !matches!(self.phase, MovePhase::Idle) {
            self.job_generation.fetch_add(1, Ordering::AcqRel);
            self.finish_pending_job();
            self.phase = MovePhase::Idle;
            self.sync_preview_cache();
            ToolStep::cont().with_hint("Cancelled")
        } else {
            ToolStep::cancel()
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.is_moving() || self.pending_job.is_some()
    }

    fn has_pending_work(&self) -> bool {
        self.pending_job.is_some()
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn set_jobs(&mut self, jobs: Arc<Jobs>) {
        self.jobs = Some(jobs);
    }

    fn persist(&self) -> Option<crate::tool_state::ToolState> {
        let MovePhase::Moving(session) = &self.phase else {
            return None;
        };
        let offset = session.current_anchor - session.anchor;
        let mode = match self.mode {
            PlaceMode::Free => "free",
            PlaceMode::Push => "push",
            PlaceMode::Avoid => "avoid",
        };
        Some(crate::tool_state::ToolState::Move(
            crate::tool_state::MoveToolState {
                item_uuids: session.uuids.clone(),
                anchor: [session.anchor.x, session.anchor.y],
                offset: [offset.x, offset.y],
                mode: mode.to_owned(),
                move_each: self.move_each,
                active_index: session.active_index,
                recorded_deltas: session
                    .recorded_deltas
                    .iter()
                    .map(|p| [p.x, p.y])
                    .collect(),
            },
        ))
    }

    fn resume(
        &mut self,
        state: crate::tool_state::ToolState,
        snapshot: &Snapshot,
    ) -> Result<(), String> {
        let crate::tool_state::ToolState::Move(m) = state else {
            return Err("expected Move tool state".into());
        };
        if m.item_uuids.is_empty() {
            return Err("move state has no item UUIDs".into());
        }
        let any_exists = m.item_uuids.iter().any(|u| {
            let b = &snapshot.board;
            b.footprints.iter().any(|x| x.uuid == *u)
                || b.tracks.iter().any(|x| x.uuid == *u)
                || b.vias.iter().any(|x| x.uuid == *u)
                || b.zones.iter().any(|x| x.uuid == *u)
                || b.graphics.iter().any(|x| x.uuid == *u)
                || b.texts.iter().any(|x| x.uuid == *u)
        });
        if !any_exists {
            return Err("none of the moved item UUIDs exist on the board".into());
        }
        if let Ok(mode) = parse_place_mode(&m.mode) {
            self.mode = mode;
        }
        self.move_each = m.move_each;
        let anchor = Point::new(m.anchor[0], m.anchor[1]);
        let offset = Point::new(m.offset[0], m.offset[1]);
        let current_anchor = anchor + offset;
        let snap_arc = Arc::new(snapshot.clone());
        let working_board = (*snap_arc.board).clone();
        let active_uuids = if self.move_each && m.active_index < m.item_uuids.len() {
            vec![m.item_uuids[m.active_index].clone()]
        } else {
            m.item_uuids.clone()
        };
        let (moved_footprints, non_footprint_uuids) =
            build_initial_previews(&working_board, &active_uuids, offset);
        let session = MoveSession {
            anchor,
            grab_point: anchor,
            current_anchor,
            dragged: offset != Point::ZERO,
            click_place: true,
            uuids: m.item_uuids,
            active_index: m.active_index,
            recorded_deltas: m
                .recorded_deltas
                .into_iter()
                .map(|[x, y]| Point::new(x, y))
                .collect(),
            working_board,
            placed_footprints: Vec::new(),
            centroids: HashMap::new(),
            moved_footprints,
            non_footprint_uuids,
            snapshot: snap_arc,
            collisions: Collisions::default(),
            index: Arc::default(),
        };
        self.phase = MovePhase::Moving(Box::new(session));
        self.sync_preview_cache();
        Ok(())
    }
}

fn upsert_moved_preview(list: &mut Vec<MovedFootprintPreview>, item: MovedFootprintPreview) {
    if let Some(existing) = list
        .iter_mut()
        .find(|p| p.original_uuid == item.original_uuid)
    {
        *existing = item;
    } else {
        list.push(item);
    }
}

fn push_dashed_vector(ov: &mut Overlay, from: Point, to: Point) {
    let dx = (to.x - from.x) as f64;
    let dy = (to.y - from.y) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1.0 {
        let ux = dx / len;
        let uy = dy / len;
        // Dash + gap segments so ToolPreviewProvider renders a dashed pattern
        // distinct from solid ratsnest lines (UIG-045).
        let dash = (len / 10.0).clamp(400_000.0, 1_500_000.0).min(len * 0.4);
        let gap = (dash * 0.6).max(200_000.0);
        let stride = dash + gap;
        let mut t = 0.0;
        while t < len {
            let t_end = (t + dash).min(len);
            if t_end - t > 1.0 {
                let ax = from.x as f64 + ux * t;
                let ay = from.y as f64 + uy * t;
                let bx = from.x as f64 + ux * t_end;
                let by = from.y as f64 + uy * t_end;
                ov.push(OverlayPrimitive::Line {
                    a: Point::new(ax.round() as Nm, ay.round() as Nm),
                    b: Point::new(bx.round() as Nm, by.round() as Nm),
                    width_nm: 0,
                    color: VECTOR_COLOR,
                });
            }
            t += stride;
        }

        // Arrowhead wings at `to` so direction is clear without relying on colour alone.
        let arrow = (len * 0.2).clamp(400_000.0, 1_500_000.0).min(len * 0.35);
        let back_x = to.x as f64 - ux * arrow;
        let back_y = to.y as f64 - uy * arrow;
        let perp_x = -uy * arrow * 0.45;
        let perp_y = ux * arrow * 0.45;
        ov.push(OverlayPrimitive::Line {
            a: to,
            b: Point::new((back_x + perp_x).round() as Nm, (back_y + perp_y).round() as Nm),
            width_nm: 0,
            color: VECTOR_COLOR,
        });
        ov.push(OverlayPrimitive::Line {
            a: to,
            b: Point::new((back_x - perp_x).round() as Nm, (back_y - perp_y).round() as Nm),
            width_nm: 0,
            color: VECTOR_COLOR,
        });
    }

    ov.push(OverlayPrimitive::Marker {
        at: to,
        label: None,
        color: VECTOR_COLOR,
    });
}

fn past_threshold(a: Point, b: Point, threshold: Nm) -> bool {
    let dx = (b.x - a.x) as i128;
    let dy = (b.y - a.y) as i128;
    let t = threshold as i128;
    dx * dx + dy * dy >= t * t
}

fn place_mode_str(mode: PlaceMode) -> &'static str {
    match mode {
        PlaceMode::Free => "free",
        PlaceMode::Push => "push",
        PlaceMode::Avoid => "avoid",
    }
}

fn resolve_footprint_uuid(uuid: &str, board: &Board) -> Option<String> {
    board
        .footprints
        .iter()
        .find(|f| f.uuid == uuid || f.pads.iter().any(|p| p.uuid == uuid))
        .map(|f| f.uuid.clone())
}

fn item_anchor(board: &Board, uuid: &str) -> Option<Point> {
    board
        .footprints
        .iter()
        .find(|f| f.uuid == uuid)
        .map(|f| f.pos)
        .or_else(|| board.vias.iter().find(|v| v.uuid == uuid).map(|v| v.pos))
}

fn shift_footprint(fp: &Footprint, delta: Point) -> Footprint {
    if delta == Point::ZERO {
        return fp.clone();
    }
    let mut f = fp.clone();
    f.pos = f.pos + delta;
    for p in &mut f.pads {
        p.pos = p.pos + delta;
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            for g in prims {
                translate_graphic(g, delta);
            }
        }
    }
    for g in &mut f.graphics {
        translate_graphic(g, delta);
    }
    f
}

fn build_initial_previews(
    board: &Board,
    uuids: &[String],
    delta: Point,
) -> (Vec<MovedFootprintPreview>, Vec<String>) {
    let mut fps = Vec::new();
    let mut others = Vec::new();
    let mut seen = BTreeSet::new();
    for uuid in uuids {
        if !seen.insert(uuid.clone()) {
            continue;
        }
        if let Some(fp) = board.footprints.iter().find(|f| f.uuid == *uuid) {
            let moved = shift_footprint(fp, delta);
            fps.push(MovedFootprintPreview {
                original_uuid: fp.uuid.clone(),
                reference: fp.reference.clone(),
                new_pos: moved.pos,
                delta,
                footprint: moved,
                courtyard_overlap: false,
                optimal_centroid: None,
            });
        } else {
            others.push(uuid.clone());
        }
    }
    (fps, others)
}

pub(crate) fn footprint_outline_rect(fp: &Footprint) -> Rect {
    let mut r = Rect::EMPTY;
    for g in &fp.graphics {
        if matches!(
            g.layer,
            LayerId::F_SILKS | LayerId::B_SILKS | LayerId::F_FAB | LayerId::B_FAB
        ) {
            match &g.geom {
                GraphicGeom::Simple(Shape::Rect { a, b, .. })
                | GraphicGeom::Simple(Shape::Segment { a, b }) => {
                    r.add_point(*a);
                    r.add_point(*b);
                }
                GraphicGeom::Simple(Shape::Circle { center, radius, .. }) => {
                    r.add_point(Point::new(center.x - radius, center.y - radius));
                    r.add_point(Point::new(center.x + radius, center.y + radius));
                }
                GraphicGeom::Poly(pts) => {
                    for p in pts {
                        r.add_point(*p);
                    }
                }
                _ => {}
            }
        }
    }
    if r.is_empty() {
        for p in &fp.pads {
            r.add_point(Point::new(p.pos.x - p.size.0 / 2, p.pos.y - p.size.1 / 2));
            r.add_point(Point::new(p.pos.x + p.size.0 / 2, p.pos.y + p.size.1 / 2));
        }
    }
    r
}

pub(crate) fn format_delta(delta: Point, units: DisplayUnits) -> String {
    format!(
        "ΔX {}, ΔY {}",
        units.format_readout_signed(delta.x),
        units.format_readout_signed(delta.y)
    )
}

fn snap_point_with(
    snapper: &Option<Arc<Snapper>>,
    raw: Point,
    modifiers: Modifiers,
    snapshot: &Snapshot,
) -> Point {
    match snapper {
        Some(s) => s.snap(raw, &SnapContext::cursor(modifiers), snapshot).point,
        None => raw,
    }
}

fn snap_moved_with(
    snapper: &Option<Arc<Snapper>>,
    anchor: Point,
    raw_delta: Point,
    modifiers: Modifiers,
    snapshot: &Snapshot,
) -> Point {
    match snapper {
        Some(s) => {
            s.snap_moved(
                anchor,
                raw_delta,
                &SnapContext::for_move(None, anchor, modifiers),
                snapshot,
            )
            .point
        }
        None => anchor + raw_delta,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_testkit::boards::BoardBuilder;

    #[test]
    fn resolve_target_uuids_deduplicates_pads_of_same_footprint_preserving_order() {
        let engine = BoardBuilder::new()
            .layers(2)
            .outline(0.0, 0.0, 50.0, 40.0)
            .smd2("R1", 10.0, 10.0)
            .smd2("R2", 20.0, 10.0)
            .build();
        let snap = engine.snapshot().unwrap();
        let r1_uuid = snap.board.footprints[0].uuid.clone();
        let r1_pad1 = snap.board.footprints[0].pads[0].uuid.clone();
        let r1_pad2 = snap.board.footprints[0].pads[1].uuid.clone();
        let r2_uuid = snap.board.footprints[1].uuid.clone();
        let r2_pad1 = snap.board.footprints[1].pads[0].uuid.clone();

        let selection = Arc::new(Mutex::new(Selection::default()));
        selection
            .lock()
            .unwrap()
            .replace([r1_pad1, r2_pad1, r1_pad2]);
        let tool = MoveTool::new(
            selection,
            AppearanceHandle::default(),
            UnitsHandle::default(),
        );
        let uuids = tool.resolve_target_uuids(Point::ZERO, &snap);
        assert_eq!(uuids, vec![r1_uuid, r2_uuid]);
    }
}
