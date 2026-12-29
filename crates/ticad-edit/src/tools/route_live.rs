//! What a [`super::route::RouteTool`] session drives: one track, or both legs of a differential
//! pair (T3.065). The verbs are the same for both.

use crate::overlays::route::RouteOverlayState;
use ticad_core::Snapshot;
use ticad_model::{LayerId, Point, Track, TrackGeom};
use ticad_route::endpoints::HeadRatsnest;
use ticad_route::{Blocker, LegReadout, Outcome, PairRoute, Route, RouteSettings};

/// Where a preview or a step goes.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Point(Point),
    /// A pad of the pair, to finish on it and its partner (pair routes only).
    Pad(String),
}

#[derive(Clone)]
pub(super) enum Live {
    Single(Box<Route>),
    Pair(Box<PairRoute>),
}

impl Live {
    pub(super) fn single(&self) -> Option<&Route> {
        match self {
            Live::Single(r) => Some(r),
            Live::Pair(_) => None,
        }
    }

    pub(super) fn pair(&self) -> Option<&PairRoute> {
        match self {
            Live::Single(_) => None,
            Live::Pair(p) => Some(p),
        }
    }

    /// The route head: the centre line of a pair.
    pub(super) fn head(&self) -> Point {
        match self {
            Live::Single(r) => r.head,
            Live::Pair(p) => p.head(),
        }
    }

    pub(super) fn layer(&self) -> LayerId {
        match self {
            Live::Single(r) => r.layer,
            Live::Pair(p) => p.layer(),
        }
    }

    /// The member sessions: the track, or the two legs.
    fn legs(&self) -> &[Route] {
        match self {
            Live::Single(r) => std::slice::from_ref(&**r),
            Live::Pair(p) => p.routes(),
        }
    }

    /// Whether the session routes one leg of a differential pair, so that it has a readout.
    pub(super) fn routes_a_leg(&self, snap: &Snapshot) -> bool {
        self.single().is_some_and(|r| !r.net.is_none() && ticad_rules::diffpair::pair_of(&snap.board, snap.board.net_name(r.net)).is_some())
    }

    /// The uncoupled lengths with `preview` added, when one leg of a pair is being routed.
    pub(super) fn leg_readout(&self, snap: &Snapshot, preview: &[Track]) -> Option<LegReadout> {
        self.single()?.leg_readout(snap, preview)
    }

    pub(super) fn record_cursor(&mut self, target: &Target) {
        if let (Live::Single(r), Target::Point(p)) = (self, target) {
            r.record_cursor(*p);
        }
    }

    pub(super) fn preview(&self, target: &Target) -> Result<Vec<Track>, (Blocker, Point)> {
        match (self, target) {
            (Live::Single(r), Target::Point(p)) => r.preview(*p),
            (Live::Single(_), Target::Pad(_)) => Ok(Vec::new()),
            (Live::Pair(pair), Target::Point(p)) => pair.preview(*p),
            (Live::Pair(pair), Target::Pad(pad)) => pair.preview_to_pads(pad),
        }
    }

    pub(super) fn step(&mut self, snap: &Snapshot, target: &Target) -> Outcome {
        match (self, target) {
            (Live::Single(r), Target::Point(p)) => {
                if let Some(idx) = snap.index() {
                    r.to(&snap.board, idx, *p)
                } else if let Some(route_snap) = r.snapshot().cloned() {
                    let idx = route_snap
                        .index()
                        .expect("Route::begin_on attaches copper index");
                    r.to(&snap.board, idx, *p)
                } else {
                    r.step(*p)
                }
            }
            (Live::Single(r), Target::Pad(_)) => Outcome::Accepted {
                head: r.head,
                reached_pad: None,
            },
            (Live::Pair(pair), Target::Point(p)) => {
                pair.rebase(snap);
                pair.to(*p)
            }
            (Live::Pair(pair), Target::Pad(pad)) => {
                pair.rebase(snap);
                pair.to_pads(pad)
            }
        }
    }

    pub(super) fn via(&mut self, snap: &Snapshot, layer: LayerId) -> Outcome {
        match self {
            Live::Single(r) => match snap.index() {
                Some(idx) => r.via(&snap.board, idx, layer),
                None => r.via_on_snapshot(layer),
            },
            Live::Pair(pair) => {
                pair.rebase(snap);
                pair.via(layer)
            }
        }
    }

    pub(super) fn undo_step(&mut self) {
        match self {
            Live::Single(r) => {
                if r.pending_len() > 0 {
                    r.undo(1);
                }
            }
            Live::Pair(pair) => {
                pair.undo(1);
            }
        }
    }

    pub(super) fn apply_settings(&mut self, settings: &RouteSettings) {
        match self {
            Live::Single(r) => {
                r.set_conflict_mode(settings.conflict_mode);
                r.settings = settings.clone();
            }
            Live::Pair(pair) => pair.set_settings(settings.clone()),
        }
    }

    /// The remaining ratsnest from the head of each leg.
    pub(super) fn head_ratsnests(&self) -> Vec<Option<HeadRatsnest>> {
        self.legs().iter().map(Route::head_ratsnest).collect()
    }

    /// The straight piece to draw up to the furthest legal point of a rejected single track; a
    /// rejected pair step keeps the head where it is.
    pub(super) fn rejected_stub(&self, furthest: Point) -> Vec<Track> {
        match self {
            Live::Single(r) if furthest != r.head => vec![Track {
                geom: TrackGeom::Segment {
                    a: r.head,
                    b: furthest,
                },
                width: r.width,
                layer: r.layer,
                net: r.net,
                locked: false,
                uuid: String::new(),
            }],
            _ => Vec::new(),
        }
    }

    /// One overlay state per leg; the rejection is shown once.
    pub(super) fn overlay_states(
        &self,
        preview: &[Track],
        rejection: Option<&(Blocker, Point)>,
        ratsnests: &[Option<HeadRatsnest>],
    ) -> Vec<RouteOverlayState> {
        let single = self.single().is_some();
        self.legs()
            .iter()
            .enumerate()
            .map(|(i, r)| RouteOverlayState {
                head: r.head,
                layer: r.layer,
                width_nm: r.width,
                clearance_nm: r.clearance,
                pending_tracks: r.tracks.clone(),
                pending_vias: r.vias.clone(),
                preview_tracks: preview
                    .iter()
                    .filter(|t| single || t.net == r.net)
                    .cloned()
                    .collect(),
                rejection: rejection.filter(|_| i == 0).cloned(),
                violations: r.violations(),
                head_ratsnest: ratsnests.get(i).cloned().flatten(),
            })
            .collect()
    }
}
