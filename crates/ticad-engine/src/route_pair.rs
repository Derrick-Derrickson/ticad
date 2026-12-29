//! The engine side of differential pair routing (T3.065): `route_pair` starts a
//! [`PairRoute`], and the verbs of single-track routing drive it while it is active.

use std::fmt::Write as _;

use ticad_route::{ConflictMode, Outcome, PairOverride, PairRoute};

use crate::{mm, Engine, EngineError, Reply, R};
use ticad_model::{LayerId, Point};

impl Engine {
    /// Start a differential pair route at `from`, a pad of either net of the pair. It replaces
    /// any route in progress.
    pub fn route_pair(&mut self, from: &str, layer: Option<&str>) -> R<Reply> {
        let layer = match layer {
            Some(l) => Some(self.layer(l)?),
            None => None,
        };
        let snap = self.route_snapshot()?;
        let pair = PairRoute::begin(&snap, from.trim_start_matches('@'), layer, self.route_settings.clone()).map_err(EngineError)?;
        let b = &snap.board;
        let [p, n] = pair.nets();
        let dims = pair.dims();
        let r = &pair.routes()[0];
        let msg = format!(
            "pair route started at {} and {} on {} nets [{}] [{}] width {} gap {} via {}/{} via gap {}",
            pair.pads()[0],
            pair.pads()[1],
            pair.layer(),
            b.net_name(p),
            b.net_name(n),
            mm(dims.width),
            mm(dims.gap),
            mm(r.via_size),
            mm(r.via_drill),
            mm(dims.via_gap)
        );
        self.discard_route();
        self.pair_route = Some(pair);
        self.route_reply(msg, false)
    }

    /// Set the dimensions of the active pair route from its next step on, within the ranges of
    /// its rules; with no value in `change`, report them.
    pub fn route_pair_set(&mut self, change: PairOverride) -> R<Reply> {
        let snap = self.route_snapshot()?;
        let pair = self.pair_route.as_mut().ok_or_else(|| EngineError("no active differential pair route (start one with route.pair)".into()))?;
        pair.rebase(&snap);
        pair.set_override(change).map_err(EngineError)?;
        let (d, l) = (pair.next_dims(), pair.limits());
        Ok(Reply::text(format!(
            "pair dimensions on {} from the next step: width {} ({}), gap {} ({}), via gap {} ({})",
            pair.layer(),
            mm(d.width),
            l.width,
            mm(d.gap),
            l.gap,
            mm(d.via_gap),
            l.via_gap
        )))
    }

    /// Head of the route in progress: the centre line of a pair.
    pub fn route_head(&self) -> Option<Point> {
        self.route.as_ref().map(|r| r.head).or_else(|| self.pair_route.as_ref().map(PairRoute::head))
    }

    /// Copper layer of the route in progress.
    pub(crate) fn route_active_layer(&self) -> Option<LayerId> {
        self.route.as_ref().map(|r| r.layer).or_else(|| self.pair_route.as_ref().map(PairRoute::layer))
    }

    /// Run `step` on the active pair against the current board, with the current route
    /// settings, and report its outcome.
    pub(crate) fn pair_step(&mut self, step: impl FnOnce(&mut PairRoute) -> Outcome) -> R<Reply> {
        let settings = self.route_settings.clone();
        let snap = self.route_snapshot()?;
        let pair = self.pair_route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        pair.rebase(&snap);
        pair.set_settings(settings);
        let out = step(pair);
        let notes = pair.take_step_notes();
        let (head, layer) = (pair.head(), pair.layer());
        match out {
            Outcome::Accepted { reached_pad, .. } => {
                let mut m = format!("ACCEPT head {head} on {layer}");
                if let Some(p) = reached_pad {
                    let _ = write!(m, " | reached pads {p} (route_commit to finish)");
                }
                let mut reply = self.route_reply(m, false)?;
                for note in notes {
                    crate::add_note(&mut reply, note);
                }
                Ok(reply)
            }
            Outcome::Rejected { blocker, furthest } => {
                let mut m = format!("REJECT: {}", blocker.what);
                if blocker.required > 0 {
                    let _ = write!(m, " needs {} clearance, would be {}", mm(blocker.required), mm(blocker.actual));
                }
                let _ = write!(m, " | furthest legal point {furthest} | head stays {head} on {layer}");
                self.route_reply(m, true)
            }
        }
    }

    /// `route_to` for a pair, pushing other copper aside whatever the conflict mode is.
    pub(crate) fn pair_shove_to(&mut self, to: Point) -> R<Reply> {
        let saved = self.route_settings.conflict_mode;
        self.route_settings.conflict_mode = ConflictMode::Shove;
        let reply = self.pair_step(|p| p.to(to));
        self.route_settings.conflict_mode = saved;
        reply
    }

    pub(crate) fn pair_undo(&mut self, n: usize) -> R<Reply> {
        let pair = self.pair_route.as_mut().ok_or_else(|| EngineError("no active route".into()))?;
        let k = pair.undo(n);
        let m = format!("undid {k} step(s); head {} on {}", pair.head(), pair.layer());
        self.route_reply(m, false)
    }

    pub(crate) fn pair_commit(&mut self) -> R<String> {
        if self.pair_route.as_ref().is_some_and(|p| p.pending_len() == 0) {
            return Err(EngineError("nothing to commit: the route has no segments yet (add with route_to, or route_abort)".into()));
        }
        let pair = self.pair_route.take().ok_or_else(|| EngineError("no active route".into()))?;
        if let Err(e) = self.apply(pair.commit_ops()) {
            self.pair_route = Some(pair);
            return Err(e);
        }
        self.clear_tool_state_in_journal();
        let conn = self.connectivity()?;
        let nets = pair.nets();
        let left = nets.map(|net| conn.ratsnest.iter().filter(|e| e.net == net).count());
        let total = conn.ratsnest.len();
        let b = self.board()?;
        Ok(format!(
            "committed {} step(s) on [{}] [{}]; nets unrouted: {} {}; board unrouted: {total}",
            pair.pending_len(),
            b.net_name(nets[0]),
            b.net_name(nets[1]),
            left[0],
            left[1]
        ))
    }
}
