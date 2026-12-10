//! Live ratsnest canvas overlay provider while objects move (ARCH_REND_004, ARCH_CONN_001,
//! REQ_UI_098, REQ_UI_099, REQ_BRD_106, REQ_RTE_163, REQ_RTE_165).
//!
//! Uses stage 1's [`DynamicRatsnest`] (cached per snapshot revision) fed by the active tool's
//! [`MoveContext`], caps emitted lines to the nearest few so 1,000-pin components stay within the
//! frame budget, and shares straight/curved + layer-colouring + local-selection rendering with
//! [`super::ratsnest::RatsnestProvider`].

use super::OverlayProvider;
use super::ratsnest::{
    LocalSelection, MovedItems, emit_ratsnest_edge, is_net_visible_cached, view_bounds_mm,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use ticad_conn::{DynamicRatsnest, RatsnestEdge};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::TrackEnd;
use ticad_geom::{CopperIndex, ItemIndex, ItemRef};
use ticad_model::NetId;
use ticad_model::board::TrackGeom;
use ticad_render::overlay::OverlayList;
use ticad_render::{ObjectClass, View};

/// Default cap on live ratsnest lines per frame so a 1,000-pin component falls back to the
/// nearest connections and stays well within the 5 ms frame budget.
pub const DEFAULT_MAX_LIVE_RATSNEST_LINES: usize = 256;

struct CachedDynamicRatsnest {
    rev: u64,
    dyn_ratsnest: DynamicRatsnest,
}

/// Overlay provider that draws live ratsnest lines for footprints and track ends being moved.
pub struct RatsnestLiveProvider {
    max_lines: usize,
    cache: Mutex<Option<CachedDynamicRatsnest>>,
}

impl Default for RatsnestLiveProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RatsnestLiveProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RatsnestLiveProvider")
            .field("max_lines", &self.max_lines)
            .finish_non_exhaustive()
    }
}

impl RatsnestLiveProvider {
    /// Create a provider with [`DEFAULT_MAX_LIVE_RATSNEST_LINES`].
    pub fn new() -> Self {
        Self {
            max_lines: DEFAULT_MAX_LIVE_RATSNEST_LINES,
            cache: Mutex::new(None),
        }
    }

    /// Override the per-frame emitted line cap.
    pub fn with_max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = max_lines;
        self
    }

    fn dynamic_lines(
        &self,
        snapshot: &Snapshot,
        moved_fps: &[u32],
        offset: ticad_model::Point,
    ) -> Vec<RatsnestEdge> {
        if moved_fps.is_empty() {
            return Vec::new();
        }
        let mut guard = self.cache.lock().unwrap();
        let needs_rebuild = guard.as_ref().is_none_or(|c| c.rev != snapshot.rev);
        if needs_rebuild {
            let Some(idx) = resolve_copper_index(snapshot) else {
                return Vec::new();
            };
            let dyn_ratsnest = DynamicRatsnest::new(&snapshot.board, &idx);
            *guard = Some(CachedDynamicRatsnest {
                rev: snapshot.rev,
                dyn_ratsnest,
            });
        }
        guard
            .as_ref()
            .expect("cache populated")
            .dyn_ratsnest
            .lines(&snapshot.board, moved_fps, offset)
    }
}

fn resolve_copper_index(snapshot: &Snapshot) -> Option<Arc<CopperIndex>> {
    snapshot.index().cloned().or_else(|| {
        snapshot
            .stage("index")
            .and_then(|v| v.downcast_ref::<ItemIndex>())
            .map(ItemIndex::copper_arc)
    })
}

impl OverlayProvider for RatsnestLiveProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if !view.classes.is_visible(ObjectClass::Ratsnest)
            || view.classes.opacity(ObjectClass::Ratsnest) <= 0.0
        {
            return;
        }
        let settings = editor.ratsnest().get();
        if !settings.visible {
            return;
        }
        let Some(move_ctx) = editor.move_context() else {
            return;
        };
        if move_ctx.footprints.is_empty() && move_ctx.track_ends.is_empty() {
            return;
        }
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };

        let board = &snapshot.board;
        let moved = MovedItems::from_context(board, &move_ctx);
        let mut edges = self.dynamic_lines(snapshot, &moved.fp_indices, move_ctx.offset);

        // Append live edges for any moved track endpoints.
        if !move_ctx.track_ends.is_empty()
            && let Some(conn) = snapshot.resolved_connectivity()
        {
            for mte in &move_ctx.track_ends {
                let Some((ti, trk)) = board
                    .tracks
                    .iter()
                    .enumerate()
                    .find(|(_, t)| t.uuid == mte.track_uuid)
                else {
                    continue;
                };
                let old_pos = match (&trk.geom, mte.end) {
                    (TrackGeom::Segment { a, .. }, TrackEnd::Start) => *a,
                    (TrackGeom::Segment { b, .. }, TrackEnd::End) => *b,
                    (TrackGeom::Arc { start, .. }, TrackEnd::Start) => *start,
                    (TrackGeom::Arc { end, .. }, TrackEnd::End) => *end,
                };
                let trk_ref = ItemRef::Track(ti as u32);
                for edge in &conn.ratsnest {
                    if edge.a_item == trk_ref && edge.a == old_pos {
                        let mut updated = edge.clone();
                        updated.a = mte.new_pos;
                        updated.length = mte.new_pos.dist(edge.b);
                        edges.push(updated);
                    } else if edge.b_item == trk_ref && edge.b == old_pos {
                        let mut updated = edge.clone();
                        updated.b = mte.new_pos;
                        updated.length = edge.a.dist(mte.new_pos);
                        edges.push(updated);
                    }
                }
            }
        }

        if edges.is_empty() {
            return;
        }

        let local_sel = settings
            .local_only
            .then(|| LocalSelection::from_board(board, &editor.selection));
        let mut net_vis_cache: HashMap<NetId, bool> = HashMap::new();
        edges.retain(|edge| {
            if let Some(ref sel) = local_sel
                && !sel.matches_edge(edge)
            {
                return false;
            }
            is_net_visible_cached(board, &settings, edge.net, &mut net_vis_cache)
        });

        if edges.len() > self.max_lines && self.max_lines > 0 {
            edges.select_nth_unstable_by(self.max_lines, |a, b| {
                a.length
                    .total_cmp(&b.length)
                    .then_with(|| a.net.0.cmp(&b.net.0))
            });
            edges.truncate(self.max_lines);
            edges.sort_by(|a, b| {
                a.length
                    .total_cmp(&b.length)
                    .then_with(|| a.net.0.cmp(&b.net.0))
                    .then_with(|| a.a.x.cmp(&b.a.x))
                    .then_with(|| a.a.y.cmp(&b.a.y))
            });
        } else if self.max_lines == 0 {
            return;
        }

        for edge in &edges {
            emit_ratsnest_edge(board, view, &settings, edge, bounds, out);
        }
    }
}
