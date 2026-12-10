//! Hug-and-push routing mode (`REQ_RTE_006`, `ARCH_ROUTE_002`).
//!
//! Built directly from [`crate::walk::around_board`] and [`crate::shove::push_with_options`]:
//! first walks around obstacles, hugging existing copper at minimum clearance without moving it,
//! and falls back to pushing only for the stretch where walking cannot complete the route.

use ticad_core::{new_uuid, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::{Board, Point, Track, TrackGeom};

use crate::session::{plan_waypoints, Blocker};
use crate::settings::RouteSettings;
use crate::shove::{self, Pushed, ShoveOptions};
use crate::walk::{self, Pending};

/// Result of [`around_or_push`] / [`around_or_push_board`].
#[derive(Clone, Debug, Default)]
pub struct Hugged {
    /// New track segments from `head` to the final reached point.
    pub tracks: Vec<Track>,
    /// Push-and-shove edits performed for the stretch where walking could not complete.
    pub shoves: Vec<Pushed>,
    /// Final head position (`target` when `reached` is `true`).
    pub head: Point,
    /// Whether `target` was legally reached.
    pub reached: bool,
    /// What blocked the route when `reached` is `false`.
    pub blocker: Option<Blocker>,
}

fn apply_pushed(board: &mut Board, pushed: &Pushed) {
    if !pushed.removed.is_empty() {
        board
            .tracks
            .retain(|t| !pushed.removed.iter().any(|u| u == &t.uuid));
    }
    if !pushed.removed_vias.is_empty() {
        board
            .vias
            .retain(|v| !pushed.removed_vias.iter().any(|u| u == &v.uuid));
    }
    for t in &pushed.added {
        board.tracks.push(t.clone());
    }
    for v in &pushed.added_vias {
        board.vias.push(v.clone());
    }
}

/// Route from `head` to `target`: walk around obstacles first, and push only for the stretch
/// where walking cannot complete the route.
pub fn around_or_push(
    snapshot: &Snapshot,
    pending: &Pending,
    head: Point,
    target: Point,
    settings: &RouteSettings,
) -> Hugged {
    if let Some(idx) = snapshot.index() {
        around_or_push_board(&snapshot.board, idx, pending, head, target, settings)
    } else {
        let idx = CopperIndex::build(&snapshot.board);
        around_or_push_board(&snapshot.board, &idx, pending, head, target, settings)
    }
}

fn push_stretch(
    b: &Board,
    pending: &Pending,
    prefix: Vec<Track>,
    from: Point,
    target: Point,
    settings: &RouteSettings,
    fallback_blocker: Option<Blocker>,
) -> Hugged {
    let wps = plan_waypoints(from, target, settings.corner_style, settings.posture);
    if wps.is_empty() {
        return Hugged {
            tracks: prefix,
            shoves: Vec::new(),
            head: from,
            reached: false,
            blocker: fallback_blocker,
        };
    }

    let shove_opts = ShoveOptions {
        max_lines: 6,
        shove_vias: settings.shove_vias,
    };
    let mut out_tracks = prefix;
    let mut shoves = Vec::new();
    let mut sim_tracks: Vec<Track> = pending.tracks.to_vec();
    sim_tracks.extend(out_tracks.iter().cloned());
    let mut work_board: Option<Board> = None;
    let mut cur = from;

    for wp in wps {
        if wp == cur {
            continue;
        }
        let seg = Track {
            geom: TrackGeom::Segment { a: cur, b: wp },
            width: pending.width,
            layer: pending.layer,
            net: pending.net,
            locked: false,
            uuid: new_uuid(),
        };
        let cb = work_board.as_ref().unwrap_or(b);
        match shove::push_with_options(cb, &sim_tracks, pending.vias, &seg, shove_opts) {
            Ok(pushed) => {
                if !pushed.removed.is_empty() || !pushed.removed_vias.is_empty() {
                    let wb = work_board.get_or_insert_with(|| b.clone());
                    apply_pushed(wb, &pushed);
                    shoves.push(pushed);
                }
                sim_tracks.push(seg.clone());
                out_tracks.push(seg);
                cur = wp;
            }
            Err(why) => {
                let mut blocker = fallback_blocker.unwrap_or(Blocker {
                    item: None,
                    what: String::new(),
                    required: 0,
                    actual: 0,
                    at: cur,
                });
                blocker.what = why;
                return Hugged {
                    tracks: out_tracks,
                    shoves,
                    head: cur,
                    reached: false,
                    blocker: Some(blocker),
                };
            }
        }
    }

    Hugged {
        tracks: out_tracks,
        shoves,
        head: target,
        reached: true,
        blocker: None,
    }
}

/// Like [`around_or_push`], using an explicit [`Board`] and [`CopperIndex`].
pub fn around_or_push_board(
    b: &Board,
    idx: &CopperIndex,
    pending: &Pending,
    head: Point,
    target: Point,
    settings: &RouteSettings,
) -> Hugged {
    let walked = walk::around_board(b, idx, pending, head, target, settings);
    if walked.reached {
        return Hugged {
            tracks: walked.tracks,
            shoves: Vec::new(),
            head: walked.head,
            reached: true,
            blocker: None,
        };
    }

    let first = push_stretch(
        b,
        pending,
        walked.tracks.clone(),
        walked.head,
        target,
        settings,
        walked.blocker.clone(),
    );
    if first.reached || walked.tracks.is_empty() {
        return first;
    }

    // `walk::around_board` ends with a `probe_seg` segment right up to `0.45 mm` in front of the
    // blocking obstacle; stepping back to its start gives `shove` room to reshape the obstacle.
    let mut trimmed = walked.tracks;
    let Some(last) = trimmed.pop() else {
        return first;
    };
    let prev_head = match last.geom {
        TrackGeom::Segment { a, .. } => a,
        TrackGeom::Arc { start, .. } => start,
    };
    let second = push_stretch(b, pending, trimmed, prev_head, target, settings, walked.blocker);
    if second.reached {
        second
    } else {
        first
    }
}
