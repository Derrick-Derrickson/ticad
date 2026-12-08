//! Area via stitching and stitching groups (T2.491, REQ_RTE_118, REQ_RTE_121).
//!
//! Fills a selected area or zone with a grid of stitching vias of a chosen net
//! at a given pitch, checking candidates in deterministic tile order through the
//! route step check and placing the accepted vias as one generated group.

use std::sync::Arc;

use ticad_core::ops::ItemRef as OpsItemRef;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_drc::DRC_EPSILON;
use ticad_geom::prim::{gap, pt_in_poly, pt_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::group::{Generated, Group};
use ticad_model::item::ItemKind;
use ticad_model::{Board, Item, LayerId, NetId, Nm, Point, Track, Via};
use ticad_rules::Resolver;
use ticad_sexpr::Sexpr;

use crate::session::{Route, RouteError, Start};
use crate::settings::RouteSettings;
use crate::via::{via_for_board, Padstack};

/// `Generated::kind` tag for area via-stitching groups.
pub const GENERATED_KIND: &str = "via_stitch";

/// Number of grid cells along each axis of a deterministic scan tile.
const TILE_CELLS: usize = 8;

/// Target region to fill with stitching vias.
#[derive(Clone, Debug, PartialEq)]
pub enum StitchTarget {
    /// Stitch inside the named or UUID-matched zone's outline (excluding cutouts).
    Zone(String),
    /// Stitch inside the given polygon rings (empty means the board outline).
    Area(Vec<Vec<Point>>),
}

/// Parameters controlling area via stitching.
#[derive(Clone, Debug, PartialEq)]
pub struct StitchOptions {
    /// Net name for the placed stitching vias.
    pub net: String,
    /// Grid pitch (centre-to-centre spacing, nm).
    pub pitch: Nm,
    /// Optional explicit via pad diameter (nm). `None` or `<= 0` uses the rule-selected size.
    pub via_size: Option<Nm>,
    /// Optional explicit via drill diameter (nm). `None` or `<= 0` uses the rule-selected drill.
    pub via_drill: Option<Nm>,
    /// Optional copper layer span `(from, to)`. `None` uses a through-board via.
    pub layers: Option<(LayerId, LayerId)>,
}

/// Edits to apply when regenerating an existing stitching group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StitchEdit {
    /// Replacement grid pitch (nm), if `Some`.
    pub pitch: Option<Nm>,
    /// Replacement via pad diameter (nm), if `Some`.
    pub via_size: Option<Nm>,
    /// Replacement via drill diameter (nm), if `Some`.
    pub via_drill: Option<Nm>,
    /// Replacement net name, if `Some`.
    pub net: Option<String>,
}

/// Result of [`stitch`] or [`regenerate_stitch`].
#[derive(Clone, Debug)]
pub struct StitchResult {
    /// Operations to apply in one commit.
    pub ops: Vec<Op>,
    /// The group owning all placed stitching vias (or microvia chain groups).
    pub group: Group,
    /// The generated object storing parameters and member via UUIDs.
    pub generated: Generated,
    /// Number of vias placed.
    pub placed: usize,
    /// Number of candidate grid points rejected by the step check.
    pub skipped: usize,
}

#[derive(Clone, Debug)]
struct ResolvedArea {
    outers: Vec<Vec<P>>,
    holes: Vec<Vec<P>>,
    bbox: (Nm, Nm, Nm, Nm),
}

/// Stitch `target` with a grid of vias on `opts.net` at `opts.pitch`, returning one generated group.
pub fn stitch(
    snap: &Arc<Snapshot>,
    target: &StitchTarget,
    opts: &StitchOptions,
) -> Result<StitchResult, RouteError> {
    let group_name = unique_stitch_group_name(&snap.board, &opts.net);
    let group_uuid = new_uuid();
    let gen_uuid = new_uuid();
    stitch_with_ids(snap, target, opts, group_name, group_uuid, gen_uuid, None)
}

/// Edit parameters of an existing stitching group and regenerate its vias in one commit.
pub fn regenerate_stitch(
    snap: &Arc<Snapshot>,
    group_or_uuid: &str,
    edit: &StitchEdit,
) -> Result<StitchResult, RouteError> {
    let b = &snap.board;
    let gen_obj = find_stitch_generated(b, group_or_uuid)?;
    let (group_uuid, mut target, mut opts) = decode_stitch_params(gen_obj)?;

    if let Some(p) = edit.pitch {
        opts.pitch = p;
    }
    if let Some(sz) = edit.via_size {
        opts.via_size = (sz > 0).then_some(sz);
    }
    if let Some(dr) = edit.via_drill {
        opts.via_drill = (dr > 0).then_some(dr);
    }
    if let Some(ref net) = edit.net
        && !net.trim().is_empty()
    {
        opts.net = net.trim().to_owned();
    }

    // If the target was a Zone by UUID/name, keep it as-is.
    if let StitchTarget::Zone(ref z) = target
        && b.zones.iter().all(|bz| bz.uuid != *z && !bz.name.eq_ignore_ascii_case(z))
    {
        return Err(RouteError(format!("stitch zone '{z}' no longer exists")));
    }

    let existing_group_uuid = group_uuid
        .or_else(|| {
            b.groups
                .iter()
                .find(|g| g.name == gen_obj.name)
                .map(|g| g.uuid.clone())
        })
        .unwrap_or_else(new_uuid);
    let group_name = b
        .groups
        .iter()
        .find(|g| g.uuid == existing_group_uuid)
        .map(|g| g.name.clone())
        .unwrap_or_else(|| gen_obj.name.clone());

    let old_members = collect_old_member_refs(b, &existing_group_uuid, gen_obj);
    let mut res = stitch_with_ids(
        snap,
        &target,
        &opts,
        group_name,
        existing_group_uuid.clone(),
        gen_obj.uuid.clone(),
        Some(&old_members),
    )?;

    // Prepend removal of old members and replace the existing Group and Generated nodes.
    let mut ops = Vec::with_capacity(old_members.len() + res.ops.len());
    if let Some(g) = b.groups.iter().find(|g| g.uuid == existing_group_uuid)
        && !g.members.is_empty()
    {
        let mut cleared = g.clone();
        cleared.members.clear();
        ops.push(Op::Replace(Item::Group(cleared)));
    }
    for r in old_members {
        ops.push(Op::Remove(r));
    }
    for op in res.ops {
        match op {
            Op::Add(Item::Group(g)) if g.uuid == existing_group_uuid && b.group_index_of_uuid(&existing_group_uuid).is_some() => {
                ops.push(Op::Replace(Item::Group(g)));
            }
            Op::Add(Item::Generated(g)) if g.uuid == gen_obj.uuid => {
                ops.push(Op::Replace(Item::Generated(g)));
            }
            other => ops.push(other),
        }
    }
    res.ops = ops;
    let _ = &mut target;
    Ok(res)
}

/// Remove a stitching group, its generated record, and all its member vias in one commit.
pub fn remove_stitch(board: &Board, group_or_uuid: &str) -> Result<Vec<Op>, RouteError> {
    let gen_obj = find_stitch_generated(board, group_or_uuid)?;
    let (group_uuid_opt, _, _) = decode_stitch_params(gen_obj)?;
    let group_uuid = group_uuid_opt.or_else(|| {
        board
            .groups
            .iter()
            .find(|g| g.name == gen_obj.name)
            .map(|g| g.uuid.clone())
    });

    let mut ops = Vec::new();
    if let Some(ref gu) = group_uuid
        && let Some(g) = board.groups.iter().find(|g| &g.uuid == gu)
    {
        if !g.members.is_empty() {
            let mut cleared = g.clone();
            cleared.members.clear();
            ops.push(Op::Replace(Item::Group(cleared)));
        }
        for r in collect_old_member_refs(board, gu, gen_obj) {
            ops.push(Op::Remove(r));
        }
        ops.push(Op::Remove(OpsItemRef::new(ItemKind::Group, gu.clone())));
    } else {
        for m in &gen_obj.members {
            if board.vias.iter().any(|v| v.uuid == *m) {
                ops.push(Op::Remove(OpsItemRef::new(ItemKind::Via, m.clone())));
            }
        }
    }
    ops.push(Op::Remove(OpsItemRef::new(
        ItemKind::Generated,
        gen_obj.uuid.clone(),
    )));
    Ok(ops)
}

fn stitch_with_ids(
    snap: &Arc<Snapshot>,
    target: &StitchTarget,
    opts: &StitchOptions,
    group_name: String,
    group_uuid: String,
    gen_uuid: String,
    ignore_old: Option<&[OpsItemRef]>,
) -> Result<StitchResult, RouteError> {
    let b = &snap.board;
    if opts.pitch <= 0 {
        return Err(RouteError("stitch pitch must be positive".into()));
    }
    let net_id = b
        .net(&opts.net)
        .ok_or_else(|| RouteError(format!("unknown net '{}'", opts.net)))?;

    let stack = b.copper_stack();
    if stack.is_empty() {
        return Err(RouteError("board has no copper layers".into()));
    }
    let (from_layer, to_layer) = opts
        .layers
        .unwrap_or_else(|| (stack[0], stack[stack.len() - 1]));

    let area = resolve_area(b, target)?;
    let candidates = grid_candidates_tile_order(&area, opts.pitch);
    if candidates.is_empty() {
        return Err(RouteError("no candidate points inside stitch area".into()));
    }

    let route = Route::begin_on(
        snap.clone(),
        Start::Point {
            at: Point::new(0, 0),
            layer: from_layer,
            net: Some(&opts.net),
        },
        None,
        None,
        RouteSettings::default(),
    )?;
    let built_idx;
    let idx = match snap.index() {
        Some(i) => i,
        None => {
            built_idx = CopperIndex::build(b);
            &built_idx
        }
    };

    let ignored_uuids: std::collections::HashSet<&str> = ignore_old
        .map(|refs| refs.iter().map(|r| r.uuid.as_str()).collect())
        .unwrap_or_default();

    let existing_holes: Vec<_> = ticad_drc::holes(b)
        .into_iter()
        .filter(|(r, _, _, _)| {
            if ignored_uuids.is_empty() {
                return true;
            }
            match *r {
                ItemRef::Via(i) => b
                    .vias
                    .nth(i as usize)
                    .is_none_or(|v| !ignored_uuids.contains(v.uuid.as_str())),
                _ => true,
            }
        })
        .collect();
    let edges = ticad_drc::edge_prims(b);
    let res = Resolver::new(b);
    let min_h2h = b.rules.min_hole_to_hole as f64;
    let hole_edge_req = res.edge_clearance(b, ItemRef::Via(u32::MAX), true) as f64;

    let mut placed_vias: Vec<Via> = Vec::new();
    let mut placed_tracks: Vec<Track> = Vec::new();
    let mut chain_groups: Vec<Group> = Vec::new();
    let mut skipped = 0usize;
    let chain_style = crate::microvia::needs_microvia_chain(b, from_layer, to_layer);

    for pos in candidates {
        if let Some(style) = chain_style {
            let offset = match style {
                crate::microvia::MicroviaStyle::Stacked => Point::ZERO,
                crate::microvia::MicroviaStyle::Staggered => {
                    crate::microvia::default_stagger_offset(b, net_id, pos)
                }
            };
            let mut chain = crate::microvia::microvia_chain_board(
                b, net_id, from_layer, to_layer, pos, style, offset,
            )?;
            for v in &mut chain.vias {
                if let Some(sz) = opts.via_size.filter(|&s| s > 0) {
                    v.size = sz;
                }
                if let Some(dr) = opts.via_drill.filter(|&d| d > 0) {
                    v.drill = dr;
                }
            }
            let ok = chain.vias.iter().all(|v| {
                let via_layers = crate::via::span_layers_of(&stack, v.layers);
                let prim = Prim::cap(v.pos, v.pos, v.size / 2);
                crate::limits_net::check_via_limit(b, &res, net_id, &placed_vias, v.pos, &prim)
                    .is_none()
                    && check_item_ignoring(&route, b, idx, &prim, &via_layers, true, &ignored_uuids)
                    && (hole_edge_req <= 0.0 || {
                        let hp = Prim::cap(v.pos, v.pos, v.drill / 2);
                        edges
                            .iter()
                            .all(|e| gap(&hp, e) >= hole_edge_req - DRC_EPSILON)
                    })
                    && {
                        let hp = P::from(v.pos);
                        let my_r = v.drill as f64 / 2.0;
                        existing_holes.iter().all(|&(_, a, c, r)| {
                            pt_seg(hp, a, c) - r - my_r >= min_h2h - DRC_EPSILON
                        }) && placed_vias.iter().all(|pv| {
                            let vp = P::from(pv.pos);
                            let r = pv.drill as f64 / 2.0;
                            hp.sub(vp).len() - r - my_r >= min_h2h - DRC_EPSILON
                        })
                    }
            }) && chain.tracks.iter().all(|t| {
                let (a, c) = t.endpoints();
                let prim = Prim::cap(a, c, t.width / 2);
                check_item_ignoring(&route, b, idx, &prim, &[t.layer], false, &ignored_uuids)
            });
            if ok {
                placed_vias.extend(chain.vias);
                placed_tracks.extend(chain.tracks);
                chain_groups.push(chain.group);
            } else {
                skipped += 1;
            }
        } else if check_via_candidate(
            b,
            idx,
            &route,
            &res,
            &edges,
            &existing_holes,
            min_h2h,
            hole_edge_req,
            &stack,
            net_id,
            from_layer,
            to_layer,
            opts,
            pos,
            &placed_vias,
            &ignored_uuids,
        ) {
            let pad = resolve_padstack(b, net_id, from_layer, to_layer, pos, opts)?;
            placed_vias.push(pad.to_via(pos, net_id, new_uuid()));
        } else {
            skipped += 1;
        }
    }

    let via_uuids: Vec<String> = placed_vias.iter().map(|v| v.uuid.clone()).collect();
    let group_members: Vec<String> = if chain_groups.is_empty() {
        via_uuids.clone()
    } else {
        chain_groups.iter().map(|g| g.uuid.clone()).collect()
    };

    let group = Group {
        name: group_name.clone(),
        uuid: group_uuid.clone(),
        members: group_members,
    };
    let generated = Generated {
        uuid: gen_uuid,
        kind: GENERATED_KIND.to_owned(),
        name: group_name,
        params: encode_stitch_params(&group_uuid, target, opts),
        members: via_uuids,
    };

    let mut ops = Vec::with_capacity(
        placed_vias.len() + placed_tracks.len() + chain_groups.len() + 2,
    );
    for v in &placed_vias {
        ops.push(Op::AddVia(v.clone()));
    }
    for t in &placed_tracks {
        ops.push(Op::AddTrack(t.clone()));
    }
    for cg in &chain_groups {
        ops.push(Op::Add(Item::Group(cg.clone())));
    }
    if !placed_vias.is_empty() {
        ops.push(Op::Add(Item::Group(group.clone())));
        ops.push(Op::Add(Item::Generated(generated.clone())));
    }

    Ok(StitchResult {
        placed: placed_vias.len(),
        skipped,
        ops,
        group,
        generated,
    })
}

fn check_item_ignoring(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    prim: &Prim,
    layers: &[LayerId],
    is_via: bool,
    ignored_uuids: &std::collections::HashSet<&str>,
) -> bool {
    match route.check_item(b, idx, prim, layers, is_via) {
        None => true,
        Some(hit) if !ignored_uuids.is_empty() => {
            // If the hit is one of the old vias being replaced during regeneration, ignore it.
            match hit.item {
                Some(ItemRef::Via(i)) => b
                    .vias
                    .nth(i as usize)
                    .is_some_and(|v| ignored_uuids.contains(v.uuid.as_str())),
                Some(ItemRef::Track(i)) => b
                    .tracks
                    .nth(i as usize)
                    .is_some_and(|t| ignored_uuids.contains(t.uuid.as_str())),
                _ => false,
            }
        }
        Some(_) => false,
    }
}

fn resolve_area(b: &Board, target: &StitchTarget) -> Result<ResolvedArea, RouteError> {
    let mut outers: Vec<Vec<P>> = Vec::new();
    let mut holes: Vec<Vec<P>> = Vec::new();

    match target {
        StitchTarget::Zone(key) => {
            let z = b
                .zones
                .iter()
                .find(|z| {
                    (!z.name.is_empty() && z.name.eq_ignore_ascii_case(key))
                        || z.uuid == *key
                        || z.uuid.starts_with(key)
                })
                .ok_or_else(|| RouteError(format!("unknown zone '{key}'")))?;
            for ring in &z.outline {
                if ring.len() >= 3 {
                    outers.push(ring.iter().copied().map(P::from).collect());
                }
            }
        }
        StitchTarget::Area(rings) => {
            if rings.is_empty() {
                for body in ticad_drc::board_bodies(b) {
                    if body.outer.len() >= 3 {
                        outers.push(body.outer);
                    }
                    for h in body.holes {
                        if h.len() >= 3 {
                            holes.push(h);
                        }
                    }
                }
            } else {
                for ring in rings {
                    if ring.len() >= 3 {
                        outers.push(ring.iter().copied().map(P::from).collect());
                    }
                }
            }
        }
    }

    if outers.is_empty() {
        return Err(RouteError("stitch area has no valid polygon".into()));
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for ring in &outers {
        for p in ring {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    }

    Ok(ResolvedArea {
        outers,
        holes,
        bbox: (
            min_x.round() as Nm,
            min_y.round() as Nm,
            max_x.round() as Nm,
            max_y.round() as Nm,
        ),
    })
}

fn area_contains(area: &ResolvedArea, pt: Point) -> bool {
    let p = P::from(pt);
    let inside_outer = area.outers.iter().any(|r| pt_in_poly(p, r));
    if !inside_outer {
        return false;
    }
    !area.holes.iter().any(|h| pt_in_poly(p, h))
}

/// Generate grid candidates over `area` in deterministic `(ty, tx, dy, dx)` tile order.
fn grid_candidates_tile_order(area: &ResolvedArea, pitch: Nm) -> Vec<Point> {
    let (min_x, min_y, max_x, max_y) = area.bbox;
    if max_x <= min_x || max_y <= min_y || pitch <= 0 {
        return Vec::new();
    }

    let xs: Vec<Nm> = axis_coords(min_x, max_x, pitch);
    let ys: Vec<Nm> = axis_coords(min_y, max_y, pitch);
    if xs.is_empty() || ys.is_empty() {
        return Vec::new();
    }

    let nx_tiles = xs.len().div_ceil(TILE_CELLS);
    let ny_tiles = ys.len().div_ceil(TILE_CELLS);
    let mut out = Vec::new();

    for ty in 0..ny_tiles {
        let y_start = ty * TILE_CELLS;
        let y_end = ((ty + 1) * TILE_CELLS).min(ys.len());
        for tx in 0..nx_tiles {
            let x_start = tx * TILE_CELLS;
            let x_end = ((tx + 1) * TILE_CELLS).min(xs.len());
            for &y in &ys[y_start..y_end] {
                for &x in &xs[x_start..x_end] {
                    let pt = Point::new(x, y);
                    if area_contains(area, pt) {
                        out.push(pt);
                    }
                }
            }
        }
    }
    out
}

fn axis_coords(min: Nm, max: Nm, pitch: Nm) -> Vec<Nm> {
    let span = max - min;
    if span < pitch {
        return vec![min + span / 2];
    }
    let mut coords = Vec::new();
    let mut v = min + pitch / 2;
    while v < max {
        coords.push(v);
        v += pitch;
    }
    coords
}

fn resolve_padstack(
    b: &Board,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    pos: Point,
    opts: &StitchOptions,
) -> Result<Padstack, RouteError> {
    let mut pad = via_for_board(b, net, from_layer, to_layer, pos)?;
    if let Some(sz) = opts.via_size.filter(|&s| s > 0) {
        pad.size = sz;
    }
    if let Some(dr) = opts.via_drill.filter(|&d| d > 0) {
        pad.drill = dr;
    }
    Ok(pad)
}

#[allow(clippy::too_many_arguments)]
fn check_via_candidate(
    b: &Board,
    idx: &CopperIndex,
    route: &Route,
    res: &Resolver,
    edges: &[Prim],
    existing_holes: &[(ItemRef, P, P, f64)],
    min_h2h: f64,
    hole_edge_req: f64,
    stack: &[LayerId],
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    opts: &StitchOptions,
    pos: Point,
    placed_vias: &[Via],
    ignored_uuids: &std::collections::HashSet<&str>,
) -> bool {
    let Ok(pad) = resolve_padstack(b, net, from_layer, to_layer, pos, opts) else {
        return false;
    };
    let via_layers = pad.span_layers(stack);
    let prim = Prim::cap(pos, pos, pad.size / 2);

    if crate::limits_net::check_via_limit(b, res, net, placed_vias, pos, &prim).is_some() {
        return false;
    }
    if !check_item_ignoring(route, b, idx, &prim, &via_layers, true, ignored_uuids) {
        return false;
    }

    if hole_edge_req > 0.0 {
        let hole_prim = Prim::cap(pos, pos, pad.drill / 2);
        for e in edges {
            if gap(&hole_prim, e) < hole_edge_req - DRC_EPSILON {
                return false;
            }
        }
    }

    let hp = P::from(pos);
    let my_r = pad.drill as f64 / 2.0;
    for &(_, a, c, r) in existing_holes {
        let d = pt_seg(hp, a, c) - r - my_r;
        if d < min_h2h - DRC_EPSILON {
            return false;
        }
    }
    for pv in placed_vias {
        let vp = P::from(pv.pos);
        let r = pv.drill as f64 / 2.0;
        let d = hp.sub(vp).len() - r - my_r;
        if d < min_h2h - DRC_EPSILON {
            return false;
        }
    }

    true
}

fn unique_stitch_group_name(b: &Board, net: &str) -> String {
    let base = if net.is_empty() {
        "stitch".to_owned()
    } else {
        format!("stitch_{net}")
    };
    let mut n = 1usize;
    loop {
        let candidate = format!("{base}_{n}");
        if !b.groups.iter().any(|g| g.name == candidate)
            && !b.generated.iter().any(|g| g.name == candidate)
        {
            return candidate;
        }
        n += 1;
    }
}

fn find_stitch_generated<'a>(b: &'a Board, key: &str) -> Result<&'a Generated, RouteError> {
    if let Some(g) = b
        .generated
        .iter()
        .find(|g| g.kind == GENERATED_KIND && (g.uuid == key || g.name == key))
    {
        return Ok(g);
    }
    // Also match by Group UUID.
    for g in &b.generated {
        if g.kind == GENERATED_KIND
            && g.params.iter().any(|p| {
                p.is("group_uuid") && p.arg(0).and_then(Sexpr::as_str) == Some(key)
            })
        {
            return Ok(g);
        }
    }
    Err(RouteError(format!("unknown stitching group '{key}'")))
}

fn collect_old_member_refs(
    b: &Board,
    group_uuid: &str,
    gen_obj: &Generated,
) -> Vec<OpsItemRef> {
    let mut refs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_uuid = |u: &str| {
        if !seen.insert(u.to_owned()) {
            return;
        }
        if b.vias.iter().any(|v| v.uuid == u) {
            refs.push(OpsItemRef::new(ItemKind::Via, u));
        } else if b.tracks.iter().any(|t| t.uuid == u) {
            refs.push(OpsItemRef::new(ItemKind::Track, u));
        } else if b.groups.iter().any(|g| g.uuid == u) {
            refs.push(OpsItemRef::new(ItemKind::Group, u));
        }
    };

    if let Some(g) = b.groups.iter().find(|g| g.uuid == group_uuid) {
        for m in &g.members {
            if let Some(cg) = b.groups.iter().find(|sub| sub.uuid == *m) {
                for sm in &cg.members {
                    push_uuid(sm);
                }
            }
            push_uuid(m);
        }
    }
    for m in &gen_obj.members {
        push_uuid(m);
    }
    refs
}

fn encode_stitch_params(
    group_uuid: &str,
    target: &StitchTarget,
    opts: &StitchOptions,
) -> Vec<Sexpr> {
    let mut out = vec![
        Sexpr::List(vec![Sexpr::atom("group_uuid"), Sexpr::string(group_uuid)]),
        Sexpr::List(vec![Sexpr::atom("net"), Sexpr::string(&opts.net)]),
        Sexpr::List(vec![Sexpr::atom("pitch"), Sexpr::atom(opts.pitch.to_string())]),
    ];
    if let Some(sz) = opts.via_size {
        out.push(Sexpr::List(vec![Sexpr::atom("via_size"), Sexpr::atom(sz.to_string())]));
    }
    if let Some(dr) = opts.via_drill {
        out.push(Sexpr::List(vec![Sexpr::atom("via_drill"), Sexpr::atom(dr.to_string())]));
    }
    if let Some((from, to)) = opts.layers {
        out.push(Sexpr::List(vec![
            Sexpr::atom("layers"),
            Sexpr::string(from.name()),
            Sexpr::string(to.name()),
        ]));
    }
    match target {
        StitchTarget::Zone(z) => {
            out.push(Sexpr::List(vec![Sexpr::atom("target_zone"), Sexpr::string(z)]));
        }
        StitchTarget::Area(rings) => {
            for ring in rings {
                let mut pts = vec![Sexpr::atom("pts")];
                for p in ring {
                    pts.push(Sexpr::List(vec![
                        Sexpr::atom("xy"),
                        Sexpr::atom(p.x.to_string()),
                        Sexpr::atom(p.y.to_string()),
                    ]));
                }
                out.push(Sexpr::List(vec![Sexpr::atom("area"), Sexpr::List(pts)]));
            }
        }
    }
    out
}

fn decode_stitch_params(
    g: &Generated,
) -> Result<(Option<String>, StitchTarget, StitchOptions), RouteError> {
    let mut group_uuid = None;
    let mut net = None;
    let mut pitch = None;
    let mut via_size = None;
    let mut via_drill = None;
    let mut layers = None;
    let mut zone = None;
    let mut rings: Vec<Vec<Point>> = Vec::new();

    for p in &g.params {
        match p.head() {
            Some("group_uuid") => {
                group_uuid = p.arg(0).and_then(Sexpr::as_str).map(str::to_owned);
            }
            Some("net") => {
                net = p.arg(0).and_then(Sexpr::as_str).map(str::to_owned);
            }
            Some("pitch") => {
                pitch = p.arg(0).and_then(|s| s.as_str()?.parse::<Nm>().ok());
            }
            Some("via_size") => {
                via_size = p.arg(0).and_then(|s| s.as_str()?.parse::<Nm>().ok());
            }
            Some("via_drill") => {
                via_drill = p.arg(0).and_then(|s| s.as_str()?.parse::<Nm>().ok());
            }
            Some("layers") => {
                if let (Some(f), Some(t)) = (
                    p.arg(0).and_then(Sexpr::as_str).and_then(LayerId::from_name),
                    p.arg(1).and_then(Sexpr::as_str).and_then(LayerId::from_name),
                ) {
                    layers = Some((f, t));
                }
            }
            Some("target_zone") => {
                zone = p.arg(0).and_then(Sexpr::as_str).map(str::to_owned);
            }
            Some("area") => {
                if let Some(pts) = p.child("pts") {
                    let mut ring = Vec::new();
                    for xy in pts.args() {
                        if xy.is("xy")
                            && let (Some(x), Some(y)) = (
                                xy.arg(0).and_then(|s| s.as_str()?.parse::<Nm>().ok()),
                                xy.arg(1).and_then(|s| s.as_str()?.parse::<Nm>().ok()),
                            )
                        {
                            ring.push(Point::new(x, y));
                        }
                    }
                    if !ring.is_empty() {
                        rings.push(ring);
                    }
                }
            }
            _ => {}
        }
    }

    let net = net.ok_or_else(|| RouteError("stitch generated object missing net".into()))?;
    let pitch = pitch.ok_or_else(|| RouteError("stitch generated object missing pitch".into()))?;
    let target = match zone {
        Some(z) => StitchTarget::Zone(z),
        None => StitchTarget::Area(rings),
    };

    Ok((
        group_uuid,
        target,
        StitchOptions {
            net,
            pitch,
            via_size,
            via_drill,
            layers,
        },
    ))
}
