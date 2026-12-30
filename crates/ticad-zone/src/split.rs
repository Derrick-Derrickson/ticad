//! Split planes (T2.466, REQ_RTE_133, ARCH_ZONE_002).
//!
//! Divides a copper plane layer's board area along graphic split lines into separate
//! positive copper zones, separated by a defined split gap.

use std::sync::Arc;
use ticad_geom::poly::{self, End, Island, Join, Polys, Rule};
use ticad_geom::prim::{ArcC, P};
use ticad_model::board::{Graphic, GraphicGeom, Shape, Zone};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{mm_f64, Nm, Point};
use ticad_model::Board;

/// Result of computing a split plane from board outline, split lines, gap, and net assignments.
#[derive(Clone, Debug)]
pub struct SplitResult {
    /// Positive copper zones for every region that has an assigned net.
    pub zones: Vec<Zone>,
    /// Total number of geometric regions produced by the split.
    pub region_count: usize,
    /// Centroids (in nm) of regions that had no net assigned and were therefore not filled.
    pub unassigned_centroids: Vec<Point>,
}

/// Resolve a graphic selector (exact UUID or unique UUID prefix) on `board`.
pub fn resolve_graphic<'a>(board: &'a Board, sel: &str) -> Result<&'a Graphic, String> {
    let s = sel.trim();
    if s.is_empty() {
        return Err("empty graphic selector".into());
    }
    if let Some(g) = board.graphics.iter().find(|g| g.uuid == s) {
        return Ok(g);
    }
    let matches: Vec<&Graphic> = board
        .graphics
        .iter()
        .filter(|g| g.uuid.starts_with(s))
        .collect();
    match matches.as_slice() {
        [g] => Ok(g),
        [] => Err(format!("no graphic matching '{s}' on the board")),
        _ => Err(format!("ambiguous graphic prefix '{s}' ({} matches)", matches.len())),
    }
}

/// Convert a graphic item into a polyline in nanometres for stroking as a split cut.
fn graphic_polyline(g: &Graphic) -> Result<Vec<P>, String> {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            if a == b {
                return Err(format!("split line {} has zero length", g.uuid));
            }
            Ok(vec![P::from(*a), P::from(*b)])
        }
        GraphicGeom::Poly(pts) => {
            if pts.len() < 2 {
                return Err(format!("split polyline {} needs at least 2 points", g.uuid));
            }
            Ok(pts.iter().copied().map(P::from).collect())
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            let Some(arc) = ArcC::from_3pts(P::from(*start), P::from(*mid), P::from(*end)) else {
                return Ok(vec![P::from(*start), P::from(*end)]);
            };
            let n = ((arc.sweep.abs() / (2.0 * (1.0 - crate::MAX_ERR / arc.r.max(crate::MAX_ERR * 2.0)).acos()))
                .ceil() as usize)
                .clamp(4, 360);
            Ok((0..=n).map(|i| arc.point(i as f64 / n as f64)).collect())
        }
        _ => Err(format!("graphic {} is not a line, polyline, or arc", g.uuid)),
    }
}

/// Signed-area centroid of a closed polygon ring; falls back to vertex average if degenerate.
fn ring_centroid(pts: &[P]) -> P {
    if pts.is_empty() {
        return P::new(0.0, 0.0);
    }
    let mut area2 = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let cross = a.x * b.y - b.x * a.y;
        area2 += cross;
        cx += (a.x + b.x) * cross;
        cy += (a.y + b.y) * cross;
    }
    if area2.abs() < 1e-3 {
        let n = pts.len() as f64;
        return P::new(
            pts.iter().map(|p| p.x).sum::<f64>() / n,
            pts.iter().map(|p| p.y).sum::<f64>() / n,
        );
    }
    P::new(cx / (3.0 * area2), cy / (3.0 * area2))
}

fn to_point(p: P) -> Point {
    Point::new(p.x.round() as i64, p.y.round() as i64)
}

enum NetSpec {
    Pinned(P, String),
    Positional(String),
}

fn parse_net_specs(nets: &[String]) -> Result<Vec<NetSpec>, String> {
    let mut out = Vec::with_capacity(nets.len());
    for raw in nets {
        let trimmed = raw.trim();
        if let Some((coords, net)) = trimmed.split_once('=') {
            let mut parts = coords.split(',').map(|s| s.trim().parse::<f64>());
            let Some(Ok(x)) = parts.next() else {
                return Err(format!("invalid point in net assignment '{trimmed}' (expected x,y=NET)"));
            };
            let Some(Ok(y)) = parts.next() else {
                return Err(format!("invalid point in net assignment '{trimmed}' (expected x,y=NET)"));
            };
            if parts.next().is_some() {
                return Err(format!("invalid point in net assignment '{trimmed}' (expected x,y=NET)"));
            }
            out.push(NetSpec::Pinned(
                P::new(mm_f64(x) as f64, mm_f64(y) as f64),
                net.trim().to_owned(),
            ));
        } else {
            out.push(NetSpec::Positional(trimmed.to_owned()));
        }
    }
    Ok(out)
}

fn island_to_polys(island: &Island) -> Polys {
    let mut p = Polys::ring(&island.0);
    for hole in &island.1 {
        p = poly::difference(p, Polys::ring(hole), Rule::NonZero);
    }
    p
}

/// Split `layer`'s board area along `line_uuids` with `gap` nm separation, assigning `nets`
/// to the resulting regions. Regions without an assigned net are reported in
/// [`SplitResult::unassigned_centroids`] and are not turned into zones.
pub fn split_plane(
    board: &Board,
    layer: LayerId,
    gap: Nm,
    line_uuids: &[String],
    nets: &[String],
) -> Result<SplitResult, String> {
    if !board.copper_stack().contains(&layer) {
        return Err(format!("{layer} is not a copper layer"));
    }
    if gap < 0 {
        return Err("split gap must be non-negative".into());
    }
    if line_uuids.is_empty() {
        return Err("give at least one split line".into());
    }

    let Some(board_area) = crate::board_inset_region(board, 0.0) else {
        return Err("board has no closed Edge.Cuts outline".into());
    };
    if board_area.is_empty() {
        return Err("board Edge.Cuts outline has zero area".into());
    }

    let half_w = (gap as f64 / 2.0).max(1.0);
    let mut cuts = Polys::new();
    for sel in line_uuids {
        let g = resolve_graphic(board, sel)?;
        let pts = graphic_polyline(g)?;
        let stroked = poly::stroke(&pts, half_w, Join::Round, End::Round);
        cuts = if cuts.is_empty() {
            stroked
        } else {
            poly::union(cuts, stroked, Rule::NonZero)
        };
    }

    let regions_polys = poly::difference(board_area, cuts, Rule::NonZero);
    let mut islands = poly::islands(&regions_polys);
    if islands.is_empty() {
        return Err("split lines removed the entire board area".into());
    }

    // Deterministic ordering by (centroid_x, centroid_y).
    islands.sort_by_key(|isl| {
        let c = ring_centroid(&isl.0);
        (c.x.round() as i64, c.y.round() as i64)
    });

    let specs = parse_net_specs(nets)?;
    let mut pinned = Vec::new();
    let mut positional = Vec::new();
    for spec in specs {
        match spec {
            NetSpec::Pinned(pt, net) => {
                if !net.is_empty() && board.net(&net).is_none() {
                    return Err(format!("no net '{net}' on the board (import the netlist first)"));
                }
                pinned.push((pt, net));
            }
            NetSpec::Positional(net) => {
                if !net.is_empty() && board.net(&net).is_none() {
                    return Err(format!("no net '{net}' on the board (import the netlist first)"));
                }
                positional.push(net);
            }
        }
    }

    let region_count = islands.len();
    let mut zones = Vec::new();
    let mut unassigned_centroids = Vec::new();
    let mut pos_idx = 0usize;
    let defaults = &board.zone_defaults;

    for (idx, island) in islands.iter().enumerate() {
        let centroid = to_point(ring_centroid(&island.0));
        let island_poly = island_to_polys(island);
        let pinned_net = pinned
            .iter()
            .find(|(pt, _)| poly::contains(&island_poly, *pt))
            .map(|(_, net)| net.as_str());

        let net_name = match pinned_net {
            Some(n) => n,
            None => {
                let n = positional.get(pos_idx).map(String::as_str).unwrap_or("");
                pos_idx += 1;
                n
            }
        };

        if net_name.is_empty() {
            unassigned_centroids.push(centroid);
            continue;
        }

        let net_id = board
            .net(net_name)
            .ok_or_else(|| format!("no net '{net_name}' on the board (import the netlist first)"))?;

        let mut outline = Vec::with_capacity(1 + island.1.len());
        outline.push(island.0.iter().copied().map(to_point).collect());
        for hole in &island.1 {
            outline.push(hole.iter().copied().map(to_point).collect());
        }

        zones.push(Zone {
            net: net_id,
            layers: LayerSet::single(layer),
            name: format!("split_{layer}_{net_name}_{idx}"),
            priority: 0,
            outline,
            fills: Arc::new(Vec::new()),
            clearance: defaults.clearance,
            min_thickness: defaults.min_width,
            thermal_gap: defaults.thermal_gap,
            thermal_bridge_width: defaults.thermal_bridge_width,
            keepout: None,
            pad_connection: defaults.pad_connection,
            island_removal: 0,
            min_island_area: 10.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid: ticad_core::new_uuid(),
        });
    }

    if zones.is_empty() {
        return Err(format!(
            "split plane produced {region_count} region(s) with no nets assigned"
        ));
    }

    Ok(SplitResult {
        zones,
        region_count,
        unassigned_centroids,
    })
}
