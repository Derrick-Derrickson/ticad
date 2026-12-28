//! Dimension override of a differential pair route (T3.128, REQ_RTE_048, ARCH_ROUTE_004).
//!
//! The width, gap and via gap of the pair being routed may be set. The values apply from the
//! next step, must lie within the pair's rules on the layer the pair is on, and are held by the
//! [`PairRoute`], so they end with it.
//!
//! - Width: the `diff_pair_width` rule of the pair and the `track_width` rules of both nets.
//! - Gap: the `diff_pair_gap` rule, never below the clearance between the two nets.
//! - Via gap: there is no via gap rule; the clearance between the two nets is its minimum.
//!
//! A new width or gap while the legs run side by side is reached by a 45 degree taper to the new
//! lanes, which counts as uncoupled length.

use std::fmt;

use ticad_geom::{ItemRef, Prim};
use ticad_model::units::to_mm;
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::line::pt;
use crate::pair::{pair_dims, Fail, PairDims, PairRoute, Phase};
use crate::session::next_route_rev;

/// The values set for one pair route; `None` leaves the value to the rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PairOverride {
    pub width: Option<Nm>,
    pub gap: Option<Nm>,
    pub via_gap: Option<Nm>,
}

/// The values the rules allow for one dimension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DimRange {
    pub min: Nm,
    /// `None` when no rule limits the value from above.
    pub max: Option<Nm>,
}

impl DimRange {
    pub fn contains(&self, v: Nm) -> bool {
        v >= self.min && self.max.is_none_or(|max| v <= max)
    }
}

impl fmt::Display for DimRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.max {
            Some(max) => write!(f, "{:.3} to {:.3} mm", to_mm(self.min), to_mm(max)),
            None => write!(f, "at least {:.3} mm", to_mm(self.min)),
        }
    }
}

/// The ranges of the three dimensions of a pair at one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairLimits {
    pub width: DimRange,
    pub gap: DimRange,
    pub via_gap: DimRange,
}

/// The ranges the rules allow the pair `nets` on `layer` at `at`.
pub fn pair_limits(b: &Board, nets: [NetId; 2], layer: LayerId, at: Point) -> PairLimits {
    let res = Resolver::new(b);
    let head = Prim::cap(at, at, 1);
    let prims = std::slice::from_ref(&head);
    let track = |net: NetId| Subject { item: ItemRef::Track(u32::MAX), net, prims };
    let via = |net: NetId| Subject { item: ItemRef::Via(u32::MAX), net, prims };
    let [a, c] = nets.map(track);
    let rule = |kind: RuleKind| res.pair_value(b, &kind, a, c, Some(layer)).unwrap_or_default();
    let (width, gap) = (rule(RuleKind::DiffPairWidth), rule(RuleKind::DiffPairGap));
    let tracks = [a, c].map(|s| res.item_limits(b, &RuleKind::TrackWidth, s, Some(layer)));
    let width_min = tracks.iter().filter_map(|t| t.0).chain(width.min).fold(b.rules.min_track_width.max(1), Nm::max);
    let width_max = tracks.iter().filter_map(|t| t.1).chain(width.max).min();
    PairLimits {
        width: DimRange { min: width_min, max: width_max },
        gap: DimRange { min: res.clearance(b, a, c, Some(layer)).max(gap.min.unwrap_or(0)), max: gap.max },
        via_gap: DimRange { min: res.clearance(b, via(nets[0]), via(nets[1]), Some(layer)), max: None },
    }
}

/// Refuse a value of `set` outside its range, naming the limits.
fn check(set: PairOverride, limits: &PairLimits, layer: LayerId) -> Result<(), String> {
    for (name, value, range) in [("width", set.width, limits.width), ("gap", set.gap, limits.gap), ("via gap", set.via_gap, limits.via_gap)] {
        if let Some(v) = value.filter(|&v| !range.contains(v)) {
            return Err(format!("differential pair {name} {:.3} mm is outside the rule limits on {layer}: {range}", to_mm(v)));
        }
    }
    Ok(())
}

/// The rule values `dims` with the values of `set` in their place. A pair with no via gap of its
/// own takes its gap as the via gap, so that follows a set gap.
fn overlay(b: &Board, nets: [NetId; 2], mut dims: PairDims, set: PairOverride) -> PairDims {
    if let Some(width) = set.width {
        dims.width = width;
    }
    if let Some(gap) = set.gap {
        dims.gap = gap;
        if nets.iter().filter_map(|&n| b.net_params(n)).all(|c| c.diff_pair_via_gap <= 0) {
            dims.via_gap = gap;
        }
    }
    if let Some(via_gap) = set.via_gap {
        dims.via_gap = via_gap;
    }
    dims
}

/// [`pair_dims`] with the values of `set`, each of which must be within its range there.
fn overridden_dims(b: &Board, nets: [NetId; 2], layer: LayerId, at: Point, set: PairOverride) -> Result<PairDims, String> {
    let dims = pair_dims(b, nets, layer, at)?;
    if set == PairOverride::default() {
        return Ok(dims);
    }
    check(set, &pair_limits(b, nets, layer, at), layer)?;
    Ok(overlay(b, nets, dims, set))
}

impl PairRoute {
    /// The ranges of the dimensions at the head, on the active layer.
    pub fn limits(&self) -> PairLimits {
        self.limits
    }

    /// The values set for this route.
    pub fn dim_override(&self) -> PairOverride {
        self.dim_override
    }

    /// The dimensions the next step uses. [`PairRoute::dims`] are those of the last one.
    pub fn next_dims(&self) -> PairDims {
        overlay(&self.snap.board, self.nets, self.dims, self.dim_override)
    }

    /// Set the dimensions given in `change` from the next step on; the others stay as they were.
    /// A value outside its range refuses the whole change.
    pub fn set_override(&mut self, change: PairOverride) -> Result<(), String> {
        if self.phase == Phase::Finished {
            return Err("the pair has reached its target pads: commit the route".into());
        }
        check(change, &self.limits, self.layer())?;
        let old = self.dim_override;
        let new = PairOverride { width: change.width.or(old.width), gap: change.gap.or(old.gap), via_gap: change.via_gap.or(old.via_gap) };
        if new != old {
            self.dim_override = new;
            self.rev = next_route_rev();
        }
        Ok(())
    }

    /// Resolve the ranges again: the head, the layer or the board has changed.
    pub(crate) fn refresh_limits(&mut self) {
        let cur = self.current();
        let b: &Board = cur.as_ref().map_or(&self.snap.board, |c| &c.0);
        self.limits = pair_limits(b, self.nets, self.layer(), self.head());
    }

    /// The dimensions of the pair on `layer` at `at`, with the values set for this route.
    pub(crate) fn dims_on(&self, b: &Board, layer: LayerId, at: Point) -> Result<PairDims, String> {
        overridden_dims(b, self.nets, layer, at, self.dim_override)
    }

    /// Take up the set values before a step. Legs that run side by side taper to the new lanes;
    /// separate leg ends (the start pads, a via pair) need no copper for it.
    pub(crate) fn retune(&mut self) -> Result<(), Fail> {
        if self.dim_override == PairOverride::default() {
            return Ok(());
        }
        let cur = self.current();
        let b: &Board = cur.as_ref().map_or(&self.snap.board, |c| &c.0);
        let next = self.dims_on(b, self.layer(), self.head()).map_err(Fail::Geometry)?;
        if next == self.dims {
            return Ok(());
        }
        if self.phase == Phase::Coupled {
            return self.taper(next);
        }
        self.dims = next;
        self.set_leg_width(next.width);
        Ok(())
    }

    /// [`PairRoute::retune`] before a step to the centre-line point `to`, which the taper must
    /// not have passed.
    pub(crate) fn retune_towards(&mut self, to: Point) -> Result<(), Fail> {
        let from = self.head();
        self.retune()?;
        let head = self.head();
        match self.dir {
            Some(d) if head != from && ((to.x - head.x) as f64) * d.0 + ((to.y - head.y) as f64) * d.1 < -100.0 => Err(Fail::Geometry(format!(
                "the point is too close: the change of pair dimensions needs {:.3} mm along the pair",
                from.dist(head) / 1e6
            ))),
            _ => Ok(()),
        }
    }

    /// Run each leg from its lane to the lane of `next` at 45 degrees, then straight for one
    /// lane spacing, which gives a following corner room for its mitre.
    fn taper(&mut self, next: PairDims) -> Result<(), Fail> {
        let dir = self.dir.expect("a coupled pair has a direction");
        let n = (-dir.1, dir.0);
        let sep = next.width + next.gap;
        let old: [Nm; 2] = [self.multi.offsets()[0], self.multi.offsets()[1]];
        let offs = old.map(|o| o.signum() * ((sep + 1) / 2));
        let shift = (offs[0] - old[0]).abs().max((offs[1] - old[1]).abs()) as f64;
        // The same spacing: only the width changes, and no copper is needed.
        if shift < 100.0 {
            self.dims = next;
            self.set_leg_width(next.width);
            return Ok(());
        }
        let centre = self.head();
        let lanes = |along: f64| {
            offs.map(|o| pt((centre.x as f64 + dir.0 * along + n.0 * o as f64, centre.y as f64 + dir.1 * along + n.1 * o as f64)))
        };
        let (mid, end) = (lanes(shift), lanes(shift + sep as f64));
        self.add_uncoupled([shift * std::f64::consts::SQRT_2; 2])?;
        // The narrower width on the diagonal keeps the legs no closer than either gap.
        self.set_leg_width(next.width.min(self.dims.width));
        let diagonals = std::array::from_fn(|i| vec![self.routes()[i].head, mid[i]]);
        self.lay(&diagonals, None).map_err(Fail::Breakout)?;
        self.set_leg_width(next.width);
        let straight = std::array::from_fn(|i| vec![mid[i], end[i]]);
        self.lay(&straight, None).map_err(Fail::Breakout)?;
        self.multi.set_offsets(offs.to_vec()).expect("two members");
        let along = shift + sep as f64;
        self.multi.place(pt((centre.x as f64 + dir.0 * along, centre.y as f64 + dir.1 * along)), Some(dir));
        self.dims = next;
        Ok(())
    }
}
