//! One leg of a differential pair on its own (T3.129, REQ_RTE_049, REQ_RTE_050,
//! ARCH_ROUTE_004, ARCH_SIG_001).
//!
//! [`Route::begin_leg`] is the single-track router on one net of a pair: its rule width is the
//! pair's width, and the partner's copper is held, so neither a push nor a re-route moves it.
//! A drag of one leg holds the partner the same way ([`hold_partner`]).
//!
//! [`LegReadout`] is the uncoupled length of each leg and the rule's maximum while a leg is
//! routed or dragged, whether or not the partner is held. The lengths come from
//! [`ticad_signal::pair_profile`], the profile the pair checks read, of the board as it would be
//! with the pending copper.

use crate::locked::is_protected;
use std::borrow::Cow;
use std::sync::Arc;

use ticad_core::{ops, Op, Snapshot};
use ticad_geom::{ItemRef, Prim};
use ticad_model::units::fmt_mm;
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::drag::DragItem;
use crate::pair::pair_width;
use crate::session::{Route, RouteError, Start};
use crate::settings::{RouteSettings, WidthChoice};
use crate::shove::{Pushed, ShoveOptions};

/// The pair a routed leg belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    /// Positive net first.
    nets: [NetId; 2],
    /// The net of the other leg.
    partner: NetId,
}

impl Leg {
    /// The leg `net` is, when it is in a differential pair with both nets on the board.
    fn of(b: &Board, net: NetId) -> Option<Leg> {
        if net.is_none() {
            return None;
        }
        let pair = ticad_rules::diffpair::pair_of(b, b.net_name(net))?;
        let nets = [b.net(&pair.positive)?, b.net(&pair.negative)?];
        let partner = if nets[0] == net { nets[1] } else { nets[0] };
        Some(Leg { nets, partner })
    }
}

/// `b` with the copper of `net` locked, so that the router leaves it where it is.
fn locked(b: &Board, net: NetId) -> Board {
    let mut out = b.clone();
    let tracks: Vec<usize> = b.tracks.iter().enumerate().filter(|(_, t)| t.net == net && !is_protected(b, *t)).map(|(i, _)| i).collect();
    let vias: Vec<usize> = b.vias.iter().enumerate().filter(|(_, v)| v.net == net && !is_protected(b, *v)).map(|(i, _)| i).collect();
    for i in tracks {
        out.tracks[i].locked = true;
    }
    for i in vias {
        out.vias[i].locked = true;
    }
    out
}

impl Route {
    /// Start a route of one leg of a differential pair alone: [`Route::begin_on`] at the pair's
    /// width (unless `width` is given), with the partner's copper held.
    pub fn begin_leg(snap: Arc<Snapshot>, start: Start, layer: Option<LayerId>, width: Option<Nm>, mut settings: RouteSettings) -> Result<Route, RouteError> {
        // A width chosen for other routes does not apply to this one.
        settings.width_choice = WidthChoice::Rule;
        let mut route = Route::begin_on(snap.clone(), start, layer, width, settings)?;
        let b = &snap.board;
        if !route.hold_partner(b) {
            let what = if route.net.is_none() { "the start has no net".to_owned() } else { format!("net {} is not in a differential pair", b.net_name(route.net)) };
            return Err(RouteError(format!("single-leg routing: {what}")));
        }
        route.refresh_sizes(b);
        Ok(route)
    }

    /// Make this the route of a single leg; `false` when its net is in no pair.
    pub(crate) fn hold_partner(&mut self, b: &Board) -> bool {
        self.leg = Leg::of(b, self.net);
        self.leg.is_some()
    }

    /// Whether this route was started as a single leg of a pair.
    pub fn is_single_leg(&self) -> bool {
        self.leg.is_some()
    }

    /// The board to push copper on: for a single leg, `b` with the partner held.
    pub fn held_board<'a>(&self, b: &'a Board) -> Cow<'a, Board> {
        match &self.leg {
            Some(leg) => Cow::Owned(locked(b, leg.partner)),
            None => Cow::Borrowed(b),
        }
    }

    /// [`crate::shove::push_with_options`] on [`Route::held_board`].
    pub(crate) fn push_aside(&self, b: &Board, pending: &[Track], vias: &[Via], seg: &Track, options: ShoveOptions) -> Result<Pushed, String> {
        crate::shove::push_with_options(&self.held_board(b), pending, vias, seg, options)
    }

    /// The pair width at the head, for a single leg.
    pub(crate) fn leg_width(&self, b: &Board) -> Option<Nm> {
        let leg = self.leg.as_ref()?;
        Some(pair_width(b, &Resolver::new(b), leg.nets, self.layer, self.head))
    }

    /// The readout of this route when its net is a leg of a pair: the board of `snapshot` with
    /// the pending copper and `preview`.
    pub fn leg_readout(&self, snapshot: &Snapshot, preview: &[Track]) -> Option<LegReadout> {
        // Cheap for the nets that are in no pair, before the board is copied.
        Leg::of(&snapshot.board, self.net)?;
        let mut b = (*snapshot.board).clone();
        apply(&mut b, self.commit_ops());
        for t in preview.iter().filter(|t| t.net == self.net) {
            b.tracks.push(t.clone());
        }
        LegReadout::on(snapshot.rev, Arc::new(b), self.net, self.layer, self.head)
    }
}

/// Apply `edits` to a scratch board. An edit that no longer fits (the board moved on under the
/// route) is left out of the readout.
fn apply(b: &mut Board, edits: Vec<Op>) {
    for op in edits {
        let _ = ops::apply(b, op);
    }
}

/// The coupling figures shown while one leg of a pair is routed or dragged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegReadout {
    /// Net names, positive first.
    pub nets: [String; 2],
    /// Uncoupled length of each leg.
    pub uncoupled: [Nm; 2],
    /// The pair rule's longest uncoupled length, when a rule sets one.
    pub max: Option<Nm>,
}

impl LegReadout {
    /// The readout of the pair of `net` on the board of `snapshot`, with the maximum that applies
    /// on `layer` at `at`; `None` when the net is in no pair.
    pub fn of(snapshot: &Snapshot, net: NetId, layer: LayerId, at: Point) -> Option<LegReadout> {
        Self::on(snapshot.rev, snapshot.board.clone(), net, layer, at)
    }

    /// The readout of `net`'s pair on the board of `snapshot` with `edits` applied.
    pub fn with_edits(snapshot: &Snapshot, edits: Vec<Op>, net: NetId, layer: LayerId, at: Point) -> Option<LegReadout> {
        Leg::of(&snapshot.board, net)?;
        let mut b = (*snapshot.board).clone();
        apply(&mut b, edits);
        Self::on(snapshot.rev, Arc::new(b), net, layer, at)
    }

    fn on(rev: u64, b: Arc<Board>, net: NetId, layer: LayerId, at: Point) -> Option<LegReadout> {
        let leg = Leg::of(&b, net)?;
        let pair = ticad_rules::diffpair::pair_of(&b, b.net_name(net))?;
        let head = Prim::cap(at, at, 1);
        let prims = std::slice::from_ref(&head);
        let subject = |net: NetId| Subject { item: ItemRef::Track(u32::MAX), net, prims };
        let max = Resolver::new(&b)
            .pair_value(&b, &RuleKind::DiffPairUncoupled, subject(leg.nets[0]), subject(leg.nets[1]), Some(layer))
            .and_then(|v| v.max);
        let profile = ticad_signal::pair_profile(&Snapshot::new(rev, b), &pair);
        Some(LegReadout { nets: [pair.positive, pair.negative], uncoupled: profile.uncoupled, max })
    }

    /// Whether a leg is over the rule's maximum.
    pub fn over_limit(&self) -> bool {
        self.max.is_some_and(|max| self.uncoupled.iter().any(|&u| u > max))
    }

    /// The line a command reply carries.
    pub fn reply_line(&self) -> String {
        let max = self.max.map_or("no maximum".to_owned(), |m| format!("max {} mm", fmt_mm(m)));
        let [p, n] = &self.nets;
        format!("uncoupled {p} {} mm, {n} {} mm ({max})", fmt_mm(self.uncoupled[0]), fmt_mm(self.uncoupled[1]))
    }
}

/// The leg a drag of `items` edits: their net, with a layer and a point of the dragged copper,
/// when all of them are on one net of a pair.
pub fn dragged_leg(b: &Board, items: &[DragItem]) -> Option<(NetId, LayerId, Point)> {
    let mut found: Option<(NetId, LayerId, Point)> = None;
    for item in items {
        let at = match item {
            DragItem::Segment(uuid) => b.tracks.iter().find(|t| &t.uuid == uuid).map(|t| (t.net, t.layer, t.endpoints().0)),
            DragItem::Via(uuid) => b.vias.iter().find(|v| &v.uuid == uuid).map(|v| (v.net, v.layers.0, v.pos)),
            DragItem::Corner { pos, layer, net } => b
                .tracks
                .iter()
                .find(|t| {
                    let (a, c) = t.endpoints();
                    (a == *pos || c == *pos) && layer.is_none_or(|l| l == t.layer) && net.is_none_or(|n| n == t.net)
                })
                .map(|t| (t.net, t.layer, *pos)),
        }?;
        if found.is_some_and(|(net, ..)| net != at.0) {
            return None;
        }
        found = Some(at);
    }
    found.filter(|&(net, ..)| Leg::of(b, net).is_some())
}

/// `snap` with the partner of the pair net `net` held, to drag that leg alone.
pub fn hold_partner(snap: &Snapshot, net: NetId) -> Snapshot {
    let mut out = snap.clone();
    if let Some(leg) = Leg::of(&snap.board, net) {
        out.board = Arc::new(locked(&snap.board, leg.partner));
    }
    out
}
