//! Overlapping zone outlines check (`zones_intersect`, REQ_RUL_048, ARCH_DRC_002).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::poly::{self, Polys, Rule as PolyRule};
use ticad_geom::prim::P;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, LayerSet, Point, Rect};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, sort_violations_in, Violation};

const PAIR_CHUNK: usize = 64;
const MIN_OVERLAP_AREA_NM2: f64 = 1.0;

/// Checks for overlapping outlines of copper zones belonging to different nets on the same layer.
pub struct ZoneOverlapCheck;

impl Check for ZoneOverlapCheck {
    fn id(&self) -> &'static str {
        "zones_intersect"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        zone_overlap_in(ctx.board, scope, ctx.task)
    }
}

/// Registers the overlapping zone outlines check.
pub fn register(reg: &mut Registry) {
    reg.register(ZoneOverlapCheck);
}

struct PreparedZone {
    idx: u32,
    net: ticad_model::NetId,
    priority: u32,
    copper_layers: LayerSet,
    bbox: Rect,
    polys: Polys,
}

fn prepare_zones(b: &Board) -> Vec<PreparedZone> {
    let mut out = Vec::new();
    for (idx, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() || z.outline.is_empty() || z.outline[0].len() < 3 {
            continue;
        }
        let mut copper_layers = LayerSet::EMPTY;
        for l in z.layers.iter() {
            if l.is_copper() {
                copper_layers.insert(l);
            }
        }
        if copper_layers.is_empty() {
            continue;
        }
        let mut bbox = Rect::EMPTY;
        for &p in &z.outline[0] {
            bbox.add_point(p);
        }
        let mut polys = Polys::new();
        for ring in &z.outline {
            if ring.len() >= 3 {
                let pts: Vec<P> = ring.iter().copied().map(P::from).collect();
                polys.push_ring(&pts);
            }
        }
        if polys.is_empty() {
            continue;
        }
        out.push(PreparedZone {
            idx: idx as u32,
            net: z.net,
            priority: z.priority,
            copper_layers,
            bbox,
            polys,
        });
    }
    out
}

fn intersection_point(inter: &Polys) -> Option<Point> {
    let islands = poly::islands(inter);
    let isl = islands
        .iter()
        .find(|i| poly::ring_area(&i.0).abs() > MIN_OVERLAP_AREA_NM2)?;
    let p = isl.0.first()?;
    Some(Point::new(p.x.round() as i64, p.y.round() as i64))
}

fn zone_overlap_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let zones = prepare_zones(b);
    if zones.len() < 2 {
        return Ok(Vec::new());
    }

    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for i in 0..zones.len() {
        for j in (i + 1)..zones.len() {
            let (za, zb) = (&zones[i], &zones[j]);
            if za.net == zb.net {
                continue;
            }
            if za.priority != zb.priority {
                continue;
            }
            if za.copper_layers.intersect(zb.copper_layers).is_empty() {
                continue;
            }
            if !za.bbox.intersects(&zb.bbox) {
                continue;
            }
            pairs.push((i, j));
        }
    }

    let mut out = par_chunks(pairs.len(), PAIR_CHUNK, ctx, |range| {
        let mut local = Vec::new();
        for &(i, j) in &pairs[range] {
            let (za, zb) = (&zones[i], &zones[j]);
            let inter = poly::intersection(za.polys.clone(), zb.polys.clone(), PolyRule::EvenOdd);
            let Some(pos) = intersection_point(&inter) else {
                continue;
            };
            if scope.is_some_and(|r| !r.contains(pos)) {
                continue;
            }
            let item_a = ItemRef::ZoneFill {
                zone: za.idx,
                fill: 0,
            };
            let item_b = ItemRef::ZoneFill {
                zone: zb.idx,
                fill: 0,
            };
            let shared: Vec<LayerId> = za.copper_layers.intersect(zb.copper_layers).iter().collect();
            for l in shared {
                local.push(Violation::new(
                    b,
                    "zones_intersect",
                    "overlapping zone outlines",
                    vec![item_a, item_b],
                    pos,
                    Some(l),
                    None,
                    None,
                ));
            }
        }
        local
    })?;

    sort_violations_in(b, &mut out, ctx)?;
    Ok(out)
}
