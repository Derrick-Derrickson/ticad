//! Automatic teardrop update (T3.069, REQ_RTE_100, ARCH_ROUTE_006, ARCH_CORE_003,
//! ARCH_MODEL_007): the teardrop generator as a follower of each commit.
//!
//! A teardrop is looked at only when the commit changed the track, pad or via it joins. It is then
//! rebuilt with its stored parameters, keeping the uuids of its zone and generated object, or
//! removed when the junction is gone. The result depends only on the boards before and after, and
//! a board that is up to date gives no operations, so there is no regeneration loop.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ticad_core::ops::ItemRef as OpRef;
use ticad_core::{ChangeSet, Op};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::board::{Board, Pad};
use ticad_model::group::Generated;
use ticad_model::{Item, ItemKind, Track};
use ticad_rules::Resolver;
use ticad_sexpr::Sexpr;

use super::teardrop::{
    build_teardrop_polygon, check_teardrop_region, collect_candidates, Candidate, TeardropParams,
};

/// What a teardrop was made from, as stored in its generated object.
struct Stored<'a> {
    g: &'a Generated,
    layer: &'a str,
    track: &'a str,
    target: &'a str,
}

impl<'a> Stored<'a> {
    fn of(g: &'a Generated) -> Option<Self> {
        if g.kind != "teardrop" {
            return None;
        }
        let get = |name: &str| {
            g.params.iter().find(|p| p.is(name)).and_then(|p| p.args().first()).and_then(Sexpr::as_str)
        };
        Some(Self {
            g,
            layer: get("layer")?,
            track: get("track")?,
            target: get("target")?,
        })
    }

    fn key(&self) -> Key {
        (self.track.to_owned(), self.target.to_owned(), self.layer.to_owned())
    }
}

/// Track, target and layer: one junction.
type Key = (String, String, String);

fn key_of(c: &Candidate) -> Key {
    (c.track_uuid.clone(), c.target_uuid.clone(), c.layer.name().to_owned())
}

/// The tracks, vias and pads of one board by uuid, so that each teardrop looks up only its own.
struct Lookup<'a> {
    board: &'a Board,
    pads: HashMap<&'a str, &'a Pad>,
}

impl<'a> Lookup<'a> {
    fn new(board: &'a Board) -> Self {
        let pads = board.footprints.iter().flat_map(|f| &f.pads).map(|p| (p.uuid.as_str(), p)).collect();
        Self { board, pads }
    }

    fn track(&self, uuid: &str) -> Option<&'a Track> {
        self.board.tracks.by_uuid(uuid).and_then(|i| self.board.tracks.get(i))
    }

    /// True when the item `uuid` has the same copper on both boards, or is on neither.
    fn same(&self, other: &Lookup, uuid: &str) -> bool {
        let track = |t: &Track| (t.geom.clone(), t.width, t.layer, t.net);
        if self.track(uuid).map(track) != other.track(uuid).map(track) {
            return false;
        }
        let via = |l: &Lookup| {
            let v = l.board.vias.by_uuid(uuid).and_then(|i| l.board.vias.get(i))?;
            let sizes: Vec<_> = l.board.copper_stack().into_iter().map(|layer| v.size_on(layer)).collect();
            Some((v.pos, v.layers, v.net, sizes))
        };
        if via(self) != via(other) {
            return false;
        }
        match (self.pads.get(uuid), other.pads.get(uuid)) {
            (Some(a), Some(b)) => {
                (a.pos, a.angle, a.size, &a.shape, a.layers, a.net, &a.padstack)
                    == (b.pos, b.angle, b.size, &b.shape, b.layers, b.net, &b.padstack)
            }
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

fn touches_routing(changes: &ChangeSet) -> bool {
    changes.added.iter().chain(&changes.removed).chain(&changes.modified).any(|r| {
        matches!(r.kind, ItemKind::Track | ItemKind::Via | ItemKind::Pad | ItemKind::Footprint)
    })
}

/// The operations that bring the teardrops of `after` up to date with a commit that took the
/// board from `before` and made `changes`. None when the board turns automatic update off.
pub fn teardrop_updates(before: &Board, after: &Board, changes: &ChangeSet) -> Vec<Op> {
    if after.teardrop_update_off || !touches_routing(changes) {
        return Vec::new();
    }
    // Teardrops the commit itself added have nothing to follow yet.
    let known: HashSet<&str> =
        before.generated.iter().filter(|g| g.kind == "teardrop").map(|g| g.uuid.as_str()).collect();
    if known.is_empty() {
        return Vec::new();
    }
    let all: Vec<Stored> = after.generated.iter().filter_map(Stored::of).collect();
    let (old, new) = (Lookup::new(before), Lookup::new(after));
    let mut claimed: HashSet<Key> = HashSet::new();
    let mut affected: Vec<&Stored> = Vec::new();
    for s in &all {
        let followed = known.contains(s.g.uuid.as_str())
            && !(old.same(&new, s.track) && old.same(&new, s.target));
        // A locked or mechanically owned teardrop stays as it is (REQ_LIB_152).
        let kept = s.g.members.iter().any(|m| ticad_core::lock::is_locked(after, m) || ticad_core::mech_owner::is_owned(after, m));
        if followed && !kept {
            affected.push(s);
        } else {
            claimed.insert(s.key());
        }
    }
    if affected.is_empty() {
        return Vec::new();
    }

    // The junctions to choose from: those of the teardrops' own tracks, and of every track this
    // commit added or reshaped (a drag or a reroute may replace a track).
    let mine: HashSet<&str> = affected.iter().map(|s| s.track).collect();
    let mut tracks = HashSet::new();
    let mut looked_at = HashSet::new();
    for (i, t) in after.tracks.iter().enumerate() {
        if mine.contains(t.uuid.as_str()) || !new.same(&old, &t.uuid) {
            tracks.insert(i);
            looked_at.insert(t.uuid.as_str());
        }
    }
    let tracks_before: HashSet<usize> = before
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| looked_at.contains(t.uuid.as_str()))
        .map(|(i, _)| i)
        .collect();
    let candidates = collect_candidates(after, Some(&tracks));
    let were: HashSet<Key> = collect_candidates(before, Some(&tracks_before)).iter().map(key_of).collect();

    // Teardrops whose junction is still there choose first, so that no other takes it from them.
    let mut chosen: Vec<Option<&Candidate>> = vec![None; affected.len()];
    for (slot, s) in chosen.iter_mut().zip(&affected) {
        let key = s.key();
        *slot = candidates.iter().find(|c| key_of(c) == key);
        if slot.is_some() {
            claimed.insert(key);
        }
    }
    for (slot, s) in chosen.iter_mut().zip(&affected) {
        if slot.is_some() {
            continue;
        }
        // The stored `type` parameter does not survive a reload (the generated object's own
        // `type` hides it), so the kind of junction comes from what the target is.
        let pad_or_via = before.tracks.by_uuid(s.target).is_none();
        *slot = candidates.iter().find(|c| {
            let takes_over = c.layer.name() == s.layer
                && c.is_pad_or_via == pad_or_via
                && (c.target_uuid == s.target || (!pad_or_via && c.track_uuid == s.track));
            takes_over && !were.contains(&key_of(c)) && !claimed.contains(&key_of(c))
        });
        if let Some(c) = slot {
            claimed.insert(key_of(c));
        }
    }

    // Copper pours are refilled around the teardrops, and the teardrops being rebuilt are about to
    // move: neither blocks a new shape.
    let rebuilt: HashSet<&str> =
        affected.iter().flat_map(|s| s.g.members.iter().map(String::as_str)).collect();
    let passable: Vec<bool> =
        after.zones.iter().map(|z| !z.teardrop || rebuilt.contains(z.uuid.as_str())).collect();
    let ignore = |item: ItemRef| match item {
        ItemRef::ZoneFill { zone, .. } => passable.get(zone as usize) == Some(&true),
        _ => false,
    };
    let idx = CopperIndex::build(after);
    let mut res = Resolver::new(after);
    let mut accepted = Vec::new();
    let mut ops = Vec::new();
    for (cand, s) in chosen.into_iter().zip(affected) {
        let zone = s
            .g
            .members
            .first()
            .and_then(|m| after.zones.by_uuid(m))
            .and_then(|i| after.zones.get(i));
        // A teardrop whose zone the commit removed is the user's business.
        let Some(zone) = zone else {
            continue;
        };
        let params = TeardropParams::from_nodes(&s.g.params);
        let shape = cand.and_then(|c| {
            let (pts, _) = build_teardrop_polygon(c, &params)?;
            let prim = Prim::Poly { pts: pts.iter().map(|p| P::from(*p)).collect() };
            let blocked = check_teardrop_region(
                after, &idx, &mut res, c.net, c.layer, c.junction, &prim, &accepted, &ignore,
            );
            if blocked.is_some() {
                return None;
            }
            accepted.push((c.layer, c.net, prim));
            Some((c, pts))
        });
        let Some((c, pts)) = shape else {
            ops.push(Op::Remove(OpRef::new(ItemKind::Generated, s.g.uuid.clone())));
            ops.push(Op::Remove(OpRef::new(ItemKind::Zone, zone.uuid.clone())));
            continue;
        };
        if zone.net != c.net || zone.outline != [pts.clone()] {
            let mut next = zone.clone();
            next.net = c.net;
            next.outline = vec![pts.clone()];
            next.fills = Arc::new(vec![(c.layer, pts)]);
            ops.push(Op::Replace(Item::Zone(next)));
        }
        if c.track_uuid != s.track || c.target_uuid != s.target {
            let mut next = s.g.clone();
            for p in &mut next.params {
                for (name, uuid) in [("track", &c.track_uuid), ("target", &c.target_uuid)] {
                    if p.is(name) {
                        *p = Sexpr::List(vec![Sexpr::atom(name), Sexpr::string(uuid)]);
                    }
                }
            }
            ops.push(Op::Replace(Item::Generated(next)));
        }
    }
    ops
}
