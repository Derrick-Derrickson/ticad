//! Copper thieving patterns (REQ_RTE_147) and zone degassing voids (REQ_RTE_149).

use std::collections::HashSet;
use std::sync::Arc;

use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::defaults::{DegassingShape, ZoneDegassing};
use ticad_model::*;
use ticad_rules::{Resolver, Subject};

use crate::{board_inset_region, circle_segments, knock_margin, prim_shape};

/// Pattern shape for non-functional copper thieving (`thieving.add`, REQ_RTE_147).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThievingShape {
    Dots,
    Squares,
    Lines,
}

impl ThievingShape {
    pub fn name(self) -> &'static str {
        match self {
            ThievingShape::Dots => "dots",
            ThievingShape::Squares => "squares",
            ThievingShape::Lines => "lines",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dot" | "dots" | "circle" | "circles" => Some(ThievingShape::Dots),
            "square" | "squares" | "rect" | "rects" => Some(ThievingShape::Squares),
            "line" | "lines" => Some(ThievingShape::Lines),
            _ => None,
        }
    }
}

/// Generated plain copper items for one thieving pattern area.
#[derive(Debug, Default)]
pub struct ThievingOutput {
    pub zones: Vec<Zone>,
    pub tracks: Vec<Track>,
}

/// Returns the degassing configuration for `z` if one is set on `b`.
pub fn degassing_style(b: &Board, z: &Zone) -> Option<ZoneDegassing> {
    b.zone_degassing.get(&z.uuid).copied()
}

/// Punch a grid of degassing voids in large solid areas of `solid`, away from `pad_conns`
/// (REQ_RTE_149). Keeps a solid margin around the fill perimeter and pad connections so the
/// zone remains connected.
pub(crate) fn apply_degassing(solid: Polys, pad_conns: &Polys, style: ZoneDegassing) -> Polys {
    if solid.is_empty() || style.size <= 0 || style.pitch <= style.size {
        return solid;
    }
    let half_size = style.size as f64 / 2.0;
    // Keep at least half a void size + 200 µm solid copper around boundaries so voids stay
    // inside large solid areas and never sever the perimeter or create islands.
    let margin = (half_size + 200_000.0).max(style.pitch as f64 * 0.25);
    let mut safe = poly::offset(solid.clone(), -margin, Join::Round);
    if !pad_conns.is_empty() {
        safe = poly::difference(safe, pad_conns.clone(), Rule::NonZero);
    }
    let Some((min_x, max_x, min_y, max_y)) = poly_bbox(&safe) else {
        return solid;
    };

    let pitch = style.pitch;
    let start_x = ((min_x / pitch as f64).ceil() as i64) * pitch;
    let start_y = ((min_y / pitch as f64).ceil() as i64) * pitch;

    let mut voids = Polys::new();
    let mut y = start_y;
    while (y as f64) <= max_y {
        let mut x = start_x;
        while (x as f64) <= max_x {
            let center = P::new(x as f64, y as f64);
            if poly::contains(&safe, center) {
                let void_poly = match style.shape {
                    DegassingShape::Circle => circle_poly(center, half_size),
                    DegassingShape::Square => square_poly(center, half_size),
                };
                if poly::difference(void_poly.clone(), safe.clone(), Rule::NonZero).is_empty() {
                    voids.extend(void_poly);
                }
            }
            x += pitch;
        }
        y += pitch;
    }

    if voids.is_empty() {
        return solid;
    }
    let merged_voids = poly::union_all(voids);
    poly::difference(solid, merged_voids, Rule::NonZero)
}

/// Generate non-functional copper thieving (`dots`, `squares`, or `lines`) in the empty parts
/// of `area` on `layer`, clear of other copper and the board edge (REQ_RTE_147).
#[allow(clippy::too_many_arguments)]
pub fn generate_thieving(
    b: &Board,
    area: &[Vec<Point>],
    layer: LayerId,
    shape: ThievingShape,
    size: Nm,
    pitch: Nm,
    clearance: Nm,
    ignore_uuids: &HashSet<&str>,
) -> Result<ThievingOutput, String> {
    if !layer.is_copper() {
        return Err(format!("{} is not a copper layer", layer.name()));
    }
    if size <= 0 {
        return Err("thieving size must be positive".into());
    }
    if pitch <= size {
        return Err("thieving pitch must be greater than size".into());
    }
    if clearance < 0 {
        return Err("thieving clearance cannot be negative".into());
    }

    let edge_clear = (clearance as f64).max(b.rules.min_copper_edge_clearance as f64);
    let board_inset = board_inset_region(b, edge_clear);
    let region = if area.is_empty() {
        board_inset.ok_or_else(|| "board has no closed Edge.Cuts outline".to_string())?
    } else {
        let rings: Vec<Vec<P>> = area
            .iter()
            .map(|r| r.iter().map(|p| P::from(*p)).collect())
            .collect();
        let r = poly::union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
        if let Some(bd) = board_inset {
            poly::intersection(r, bd, Rule::NonZero)
        } else {
            r
        }
    };
    let Some((r_min_x, r_max_x, r_min_y, r_max_y)) = poly_bbox(&region) else {
        return Ok(ThievingOutput::default());
    };

    let mut zb = Rect::EMPTY;
    zb.add_point(Point::new(r_min_x.floor() as Nm, r_min_y.floor() as Nm));
    zb.add_point(Point::new(r_max_x.ceil() as Nm, r_max_y.ceil() as Nm));

    let idx = CopperIndex::build(b);
    let res = Resolver::new(b);
    let max_clear = clearance
        .max(res.max_clearance(b))
        .max(b.rules.min_copper_edge_clearance)
        .max(5_000_000);
    let none_subj = Subject {
        item: ItemRef::Graphic(0),
        net: NetId::NONE,
        prims: &[],
    };

    let mut obstacles = Polys::new();
    for j in idx.query_items(layer, &zb.inflate(max_clear)) {
        let it = &idx.items[j as usize];
        if let Some(u) = copper_item_uuid(b, it.item)
            && ignore_uuids.contains(u)
        {
            continue;
        }
        let them = Subject {
            item: it.item,
            net: it.net,
            prims: &it.prims,
        };
        let rule_clr = res.clearance(b, none_subj, them, Some(layer));
        let zone_clr = match it.item {
            ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map_or(0, |z| z.clearance),
            _ => 0,
        };
        let clr = (clearance as f64).max(rule_clr as f64).max(zone_clr as f64);
        for pr in &it.prims {
            obstacles.extend(prim_shape(pr, clr));
        }
        if let Some(fill) = &it.fill {
            if clr > 0.0 {
                obstacles.extend(poly::offset_ring(&fill.pts, clr + knock_margin()));
            } else {
                obstacles.extend(Polys::ring(&fill.pts));
            }
        }
    }

    // Keepout zones on this layer that forbid copper pour or tracks.
    for z in &b.zones {
        if let Some(k) = &z.keepout
            && z.layers.contains(layer)
            && (!k.copperpour || !k.tracks)
        {
            let ko_rings: Vec<Vec<P>> = z
                .outline
                .iter()
                .map(|r| r.iter().map(|p| P::from(*p)).collect())
                .collect();
            let ko = poly::union(Polys::from(ko_rings), Polys::new(), Rule::EvenOdd);
            obstacles.extend(poly::offset(ko, clearance as f64 + knock_margin(), Join::Round));
        }
    }

    // Drilled holes (vias and footprint pads) with hole clearance.
    let hole_clr = (clearance as f64).max(b.rules.min_hole_clearance as f64);
    for (vi, v) in b.vias.iter().enumerate() {
        if ignore_uuids.contains(v.uuid.as_str()) || v.drill <= 0 {
            continue;
        }
        let r = (v.drill as f64 / 2.0 + hole_clr + knock_margin()) as Nm;
        let _ = vi;
        obstacles.extend(prim_shape(&Prim::cap(v.pos, v.pos, r), 0.0));
    }
    for fp in &b.footprints {
        for p in &fp.pads {
            if let Some(drill) = &p.drill {
                let d = drill.size.0.max(drill.size.1);
                if d > 0 {
                    obstacles.extend(prim_shape(&Prim::cap(p.pos, p.pos, d / 2), hole_clr));
                }
            }
        }
    }

    let merged_obs = if obstacles.is_empty() {
        Polys::new()
    } else {
        poly::union_all(obstacles)
    };
    let empty = poly::difference(region, merged_obs, Rule::NonZero);
    let Some((min_x, max_x, min_y, max_y)) = poly_bbox(&empty) else {
        return Ok(ThievingOutput::default());
    };

    let start_x = ((min_x / pitch as f64).ceil() as i64) * pitch;
    let start_y = ((min_y / pitch as f64).ceil() as i64) * pitch;

    let mut out = ThievingOutput::default();
    match shape {
        ThievingShape::Dots => {
            let r = size as f64 / 2.0;
            let safe = poly::offset(empty, -(r + 500.0), Join::Round);
            let mut y = start_y;
            while (y as f64) <= max_y {
                let mut x = start_x;
                while (x as f64) <= max_x {
                    let center = P::new(x as f64, y as f64);
                    if poly::contains(&safe, center) {
                        let ring = circle_ring(center, r);
                        out.zones.push(thieving_zone(layer, ring, clearance));
                    }
                    x += pitch;
                }
                y += pitch;
            }
        }
        ThievingShape::Squares => {
            let hs = size as f64 / 2.0;
            let safe = poly::offset(empty.clone(), -(hs + 500.0), Join::Miter);
            let mut y = start_y;
            while (y as f64) <= max_y {
                let mut x = start_x;
                while (x as f64) <= max_x {
                    let center = P::new(x as f64, y as f64);
                    if poly::contains(&safe, center) {
                        let sq = square_poly(center, hs);
                        if poly::difference(sq, empty.clone(), Rule::NonZero).is_empty() {
                            let ring = square_ring(center, hs);
                            out.zones.push(thieving_zone(layer, ring, clearance));
                        }
                    }
                    x += pitch;
                }
                y += pitch;
            }
        }
        ThievingShape::Lines => {
            let r = size as f64 / 2.0;
            let safe = poly::offset(empty, -(r + 500.0), Join::Round);
            let mut y = start_y;
            while (y as f64) <= max_y {
                let strip = Polys::ring(&[
                    P::new(min_x - 1_000.0, y as f64 - 50.0),
                    P::new(max_x + 1_000.0, y as f64 - 50.0),
                    P::new(max_x + 1_000.0, y as f64 + 50.0),
                    P::new(min_x - 1_000.0, y as f64 + 50.0),
                ]);
                let spans = poly::intersection(strip, safe.clone(), Rule::NonZero);
                for ring in spans.rings() {
                    let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
                    for pt in ring {
                        x0 = x0.min(pt.x);
                        x1 = x1.max(pt.x);
                    }
                    if x1 - x0 >= size as f64 {
                        out.tracks.push(Track {
                            geom: TrackGeom::Segment {
                                a: Point::new(x0.ceil() as Nm, y),
                                b: Point::new(x1.floor() as Nm, y),
                            },
                            width: size,
                            layer,
                            net: NetId::NONE,
                            locked: false,
                            uuid: ticad_core::new_uuid(),
                        });
                    }
                }
                y += pitch;
            }
        }
    }

    Ok(out)
}

fn copper_item_uuid(b: &Board, item: ItemRef) -> Option<&str> {
    match item {
        ItemRef::Track(i) => b.tracks.nth(i as usize).map(|t| t.uuid.as_str()),
        ItemRef::Via(i) => b.vias.nth(i as usize).map(|v| v.uuid.as_str()),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map(|z| z.uuid.as_str()),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize).map(|g| g.uuid.as_str()),
        ItemRef::Pad { fp, .. } => b.footprints.nth(fp as usize).map(|f| f.uuid.as_str()),
        _ => None,
    }
}

fn thieving_zone(layer: LayerId, ring: Vec<Point>, clearance: Nm) -> Zone {
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(layer),
        name: String::new(),
        priority: 0,
        outline: vec![ring.clone()],
        fills: Arc::new(vec![(layer, ring)]),
        clearance,
        min_thickness: 0,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: ticad_core::new_uuid(),
    }
}

fn poly_bbox(p: &Polys) -> Option<(f64, f64, f64, f64)> {
    let (mut x0, mut x1, mut y0, mut y1) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for ring in p.rings() {
        for pt in ring {
            x0 = x0.min(pt.x);
            x1 = x1.max(pt.x);
            y0 = y0.min(pt.y);
            y1 = y1.max(pt.y);
        }
    }
    x0.is_finite().then_some((x0, x1, y0, y1))
}

fn circle_ring(center: P, r: f64) -> Vec<Point> {
    let n = circle_segments(r);
    (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            Point::new((center.x + r * t.cos()).round() as Nm, (center.y + r * t.sin()).round() as Nm)
        })
        .collect()
}

fn circle_poly(center: P, r: f64) -> Polys {
    let n = circle_segments(r);
    let pts: Vec<P> = (0..n)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / n as f64;
            P::new(center.x + r * t.cos(), center.y + r * t.sin())
        })
        .collect();
    Polys::ring(&pts)
}

fn square_ring(center: P, hs: f64) -> Vec<Point> {
    let x0 = (center.x - hs).round() as Nm;
    let x1 = (center.x + hs).round() as Nm;
    let y0 = (center.y - hs).round() as Nm;
    let y1 = (center.y + hs).round() as Nm;
    vec![
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

fn square_poly(center: P, hs: f64) -> Polys {
    Polys::ring(&[
        P::new(center.x - hs, center.y - hs),
        P::new(center.x + hs, center.y - hs),
        P::new(center.x + hs, center.y + hs),
        P::new(center.x - hs, center.y + hs),
    ])
}
