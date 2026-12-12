//! Altium Designer ASCII `.PcbDoc` polygon, poured region, keep-out, and cutout writer.

use super::records::{
    deterministic_altium_unique_id, deterministic_guid, from_board_pt_offset, board_layer_to_altium_name, RecordBuilder,
};
use super::plane::{plane_number, plane_void};
use crate::export::ExportReport;
use crate::import::altium::keepout::{keepout_prim_for_zone, KeepoutPrim, RESTRICT_ALL};
use crate::import::altium::{
    pour_fill_fingerprint, ALTIUM_FILL_ZONE_MARK, ALTIUM_POUR_FILL_PREFIX, ALTIUM_REGION_ZONE_PREFIX,
};
use std::collections::HashMap;
use ticad_geom::ItemRef;
use ticad_rules::Subject;
use ticad_model::defaults::ZoneFillMode;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, LayerSet, NetId, Nm, Point, Shape, Zone};

/// Collect copper layers present in `layers` in deterministic board/canonical order.
pub(super) fn copper_layers_in_set(board: &Board, layers: &LayerSet) -> Vec<LayerId> {
    let mut out = Vec::new();
    for l in &board.layers {
        if l.id.is_copper() && layers.contains(l.id) {
            out.push(l.id);
        }
    }
    if out.is_empty() {
        for lid in [LayerId::F_CU, LayerId::B_CU] {
            if layers.contains(lid) {
                out.push(lid);
            }
        }
        for i in 1..=30u8 {
            let lid = LayerId::inner(i);
            if layers.contains(lid) {
                out.push(lid);
            }
        }
    }
    out
}

fn all_board_copper_in_set(board: &Board, layers: &LayerSet) -> bool {
    let copper: Vec<LayerId> = board
        .layers
        .iter()
        .map(|l| l.id)
        .filter(|id| id.is_copper())
        .collect();
    copper.len() >= 2 && copper.iter().all(|id| layers.contains(*id))
}

/// A filled graphic that is not a rectangle, written as a free Region.
pub(super) struct GraphicRegion {
    pub comp: Option<usize>,
    pub net_idx: Option<usize>,
    pub layer_name: String,
    pub pts: Vec<Point>,
    /// A filled circle `(centre, radius)`, written as four arc edges; `pts` is then unused.
    pub circle: Option<(Point, Nm)>,
    /// A polygon cut-out (KIND=1) rather than copper or a graphic.
    pub cutout: bool,
    /// The union the region is in (`UNIONINDEX`), 0 for none.
    pub union: u32,
}

/// The zone was imported from an Altium copper Region or Fill: static copper that is
/// written as a Region or Fill record, not as a Polygon.
pub(super) fn is_static_copper_zone(board: &Board, zone: &Zone) -> bool {
    zone.keepout.is_none()
        && board
            .vars
            .user
            .contains_key(&format!("{ALTIUM_REGION_ZONE_PREFIX}{}", zone.uuid))
}

/// The zone was imported from an Altium copper Fill and is still a rectangle,
/// so it is written back as a Fill record rather than a Region.
pub(super) fn is_fill_zone(board: &Board, zone: &Zone) -> bool {
    // A Fill is on one layer: a zone on several goes back as a Region per layer.
    zone.keepout.is_none()
        && zone.outline.len() == 1
        && copper_layers_in_set(board, &zone.layers).len() == 1
        && board
            .vars
            .user
            .get(&format!("{ALTIUM_REGION_ZONE_PREFIX}{}", zone.uuid))
            .is_some_and(|v| v == ALTIUM_FILL_ZONE_MARK)
        && super::writer::fill_geometry(&zone.outline[0]).is_some()
}

/// The zone's fill is still the pour Altium saved when the board was imported.
pub(super) fn is_altium_pour(board: &Board, zone: &Zone) -> bool {
    !zone.fills.is_empty()
        && board
            .vars
            .user
            .get(&format!("{ALTIUM_POUR_FILL_PREFIX}{}", zone.uuid))
            .is_some_and(|v| *v == pour_fill_fingerprint(&zone.fills))
}

/// Write a single `|RECORD=Region|...` record.
#[allow(clippy::too_many_arguments)]
fn write_region_record(
    idx: usize,
    comp: Option<usize>,
    layer_name: &str,
    net_idx: Option<usize>,
    name: &str,
    is_board_cutout: bool,
    is_keepout: bool,
    polygon_cutout: bool,
    pts: &[Point],
    circle: Option<(Point, Nm)>,
    union: u32,
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut rec = RecordBuilder::new("Region");
    if let Some(ci) = comp {
        rec.int("COMPONENT", ci);
    }
    if let Some(ni) = net_idx {
        rec.int("NET", ni);
    }
    rec.int("INDEXFORSAVE", idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", union);
    rec.int("KIND", i32::from(polygon_cutout));
    // Altium saves free and component regions as shape-based with SUBPOLYINDEX=-1 (pour
    // fragments, see `write_pour_fragment`, carry neither). Without ISSHAPEBASED Altium's
    // board clearance check reports copper regions as touching the board edge.
    rec.int("SUBPOLYINDEX", -1);
    if !name.is_empty() {
        rec.kv("NAME", name);
    }
    if is_board_cutout {
        rec.bool("ISBOARDCUTOUT", true);
    }
    if is_keepout {
        rec.bool("KEEPOUT", true);
    }
    rec.kv("ARCRESOLUTION", "0.5mil");
    rec.bool("ISSHAPEBASED", true);
    if let Some((center, radius)) = circle {
        // Altium's own disc: four quarter arcs, each edge running clockwise from its vertex.
        let (cx, cy) = from_board_pt_offset(center, offset);
        rec.int("MAINCONTOURVERTEXCOUNT", 4);
        for (vi, (vx, vy, sa)) in [
            (cx, cy - radius, 180.0),
            (cx - radius, cy, 90.0),
            (cx, cy + radius, 0.0),
            (cx + radius, cy, 270.0),
        ]
        .into_iter()
        .enumerate()
        {
            rec.int(&format!("KIND{vi}"), 1);
            rec.mil(&format!("VX{vi}"), vx);
            rec.mil(&format!("VY{vi}"), vy);
            rec.mil(&format!("CX{vi}"), cx);
            rec.mil(&format!("CY{vi}"), cy);
            rec.angle(&format!("SA{vi}"), sa);
            rec.angle(&format!("EA{vi}"), sa + 90.0);
            rec.mil(&format!("R{vi}"), radius);
        }
    } else {
        rec.int("MAINCONTOURVERTEXCOUNT", pts.len());
        for (vi, pt) in pts.iter().enumerate() {
            let (vx, vy) = from_board_pt_offset(*pt, offset);
            rec.mil(&format!("VX{vi}"), vx);
            rec.mil(&format!("VY{vi}"), vy);
        }
    }
    rec.int("HOLECOUNT", 0);
    rec.finish(out);
    report.exported_objects += 1;
}

/// Altium internal units squared per mm² (`1 internal unit = 1e-4 mil = 2.54 nm`).
const INTERNAL_UNITS_SQ_PER_MM2: f64 = (1_000_000.0 / 2.54) * (1_000_000.0 / 2.54);

/// Return the exported Altium polygon `NAME` for `zone`, generating a stable
/// deterministic name when `zone.name` is empty so rules can scope it via `InNamedPolygon`.
pub(super) fn polygon_export_name(zone: &Zone, zone_idx: usize) -> String {
    if !zone.name.is_empty() {
        return zone.name.clone();
    }
    let key = if zone.uuid.is_empty() {
        format!("zone:{zone_idx}")
    } else {
        format!("zone:{}", zone.uuid)
    };
    format!("Zone_{}", deterministic_altium_unique_id(&key))
}

/// Write a single `|RECORD=Polygon|...` record for a copper zone on `layer`.
#[allow(clippy::too_many_arguments)]
fn write_polygon_record(
    poly_idx: usize,
    pour_index: usize,
    poly_name: &str,
    zone: &Zone,
    layer_name: &str,
    net_idx: Option<usize>,
    board: &Board,
    pts: &[Point],
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let style = board.zone_fill_styles.get(&zone.uuid);
    let (hatch_style, grid_size, track_width) = match style {
        Some(s) if s.fill_mode == ZoneFillMode::Hatch => {
            let hatch = if (s.hatch_orientation / 1_000_000).abs() == 45 {
                "45Degree"
            } else {
                "90Degree"
            };
            let width = s.hatch_width.max(25_400);
            // Altium GRIDSIZE is the center-to-center line pitch (gap + track width).
            let pitch = s.hatch_gap.saturating_add(width).max(25_400);
            (hatch, pitch, width)
        }
        _ => (
            "Solid",
            508_000, // 20mil
            zone.min_thickness.max(25_400),
        ),
    };

    let remove_dead = zone.island_removal != 1;
    let remove_by_area = zone.island_removal == 2;

    let mut rec = RecordBuilder::new("Polygon");
    rec.int("ID", poly_idx);
    if let Some(ni) = net_idx {
        rec.int("NET", ni);
    }
    rec.int("INDEXFORSAVE", poly_idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    rec.bool("PRIMITIVELOCK", true);
    rec.kv("POLYGONTYPE", "Polygon");
    rec.bool("POUROVER", true);
    rec.int("POUROVERSTYLE", 1);
    rec.bool("REMOVEDEAD", remove_dead);
    rec.bool("REMOVEISLANDSBYAREA", remove_by_area);
    if remove_by_area {
        let area_internal_sq = zone.min_island_area.max(0.0) * INTERNAL_UNITS_SQ_PER_MM2;
        rec.kv("AREATHRESHOLD", &format!("{area_internal_sq:.6}"));
    }
    rec.bool("REMOVENECKS", true);
    rec.mil("NECKWIDTHTHRESHOLD", zone.min_thickness.max(25_400));
    rec.mil("GRIDSIZE", grid_size);
    rec.mil("TRACKWIDTH", track_width);
    rec.kv("HATCHSTYLE", hatch_style);
    rec.bool("USEOCTAGONS", false);
    rec.mil("MINPRIMLENGTH", 76_200); // 3mil
    rec.int("POURINDEX", pour_index);
    rec.bool("IGNOREVIOLATIONS", false);
    rec.kv("NAME", poly_name);
    // Altium stores a polygon outline closed: the last vertex repeats the first.
    let closed = pts.first().filter(|first| pts.last() != Some(first));
    for (vi, pt) in pts.iter().chain(closed).enumerate() {
        let (vx, vy) = from_board_pt_offset(*pt, offset);
        rec.int(&format!("KIND{vi}"), 0);
        rec.mil(&format!("VX{vi}"), vx);
        rec.mil(&format!("VY{vi}"), vy);
        rec.mil(&format!("CX{vi}"), 0);
        rec.mil(&format!("CY{vi}"), 0);
        rec.angle(&format!("SA{vi}"), 0.0);
        rec.angle(&format!("EA{vi}"), 0.0);
        rec.mil(&format!("R{vi}"), 0);
    }
    rec.finish(out);
    report.exported_objects += 1;
}

/// Write a `|RECORD=Polygon|...` split plane of `zone` on an internal plane, with the keys
/// Altium itself writes for one.
#[allow(clippy::too_many_arguments)]
fn write_split_plane_record(
    poly_idx: usize,
    name: &str,
    layer_name: &str,
    net_idx: Option<usize>,
    pts: &[Point],
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut rec = RecordBuilder::new("Polygon");
    rec.int("ID", poly_idx);
    if let Some(ni) = net_idx {
        rec.int("NET", ni);
    }
    rec.int("INDEXFORSAVE", poly_idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    rec.bool("PRIMITIVELOCK", true);
    rec.kv("POLYGONTYPE", "Split Plane");
    if !name.is_empty() {
        rec.kv("NAME", name);
    }
    let closed = pts.first().filter(|first| pts.last() != Some(first));
    for (vi, pt) in pts.iter().chain(closed).enumerate() {
        let (vx, vy) = from_board_pt_offset(*pt, offset);
        rec.int(&format!("KIND{vi}"), 0);
        rec.mil(&format!("VX{vi}"), vx);
        rec.mil(&format!("VY{vi}"), vy);
        rec.mil(&format!("CX{vi}"), 0);
        rec.mil(&format!("CY{vi}"), 0);
        rec.angle(&format!("SA{vi}"), 0.0);
        rec.angle(&format!("EA{vi}"), 0.0);
        rec.mil(&format!("R{vi}"), 0);
    }
    rec.finish(out);
    report.exported_objects += 1;
}

/// Split a fill ring in KiCad's fractured form (holes joined to the outline by zero-width
/// cuts) back into outlines with holes. Altium's board-outline clearance check fails on the
/// cuts' touching vertices, so pour fragments are written with real holes. `cut` is taken out
/// of the fill first.
/// A pour fragment: its outline and holes.
type Fragment = (Vec<Point>, Vec<Vec<Point>>);

/// Also returns the copper area (nm squared) that `cut` removed.
fn unfracture(ring: &[Point], cut: &ticad_geom::poly::Polys) -> (Vec<Fragment>, f64) {
    use ticad_geom::poly::{difference, intersection, islands, ring_area, union_all, Polys, Rule};
    use ticad_geom::P;
    let to_p = |r: &[Point]| r.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect::<Vec<P>>();
    let to_pt = |r: Vec<P>| r.into_iter().map(|q| Point::new(q.x.round() as Nm, q.y.round() as Nm)).collect::<Vec<_>>();
    let mut fill = union_all(Polys::from(vec![to_p(ring)]));
    let mut removed = 0.0;
    if !cut.is_empty() {
        let lost = intersection(fill.clone(), cut.clone(), Rule::NonZero);
        removed = lost.rings().iter().map(|r| ring_area(r)).sum::<f64>().abs();
        fill = difference(fill, cut.clone(), Rule::NonZero);
    }
    let parts = islands(&fill)
        .into_iter()
        .filter(|(outer, _)| outer.len() >= 3)
        .map(|(outer, holes)| (to_pt(outer), holes.into_iter().map(to_pt).collect()))
        .collect();
    (parts, removed)
}

/// The areas a pour on `layer` must stay clear of in Altium: copper-pour keep-outs and the
/// copper texts (`text_boxes`, as Altium draws them) on the layer, grown by the clearance
/// `clearance` gives. Altium keeps pours a clearance away from
/// keep-outs, where ticad (like KiCad) fills up to the keep-out itself; Altium's DRC flags that
/// as a violation.
fn keepout_clearance(
    board: &Board,
    layer: LayerId,
    text_boxes: &[(LayerId, Vec<Point>)],
    clearance: impl FnOnce() -> Nm,
) -> ticad_geom::poly::Polys {
    use ticad_geom::poly::{offset, union, Join, Polys, Rule};
    use ticad_geom::P;
    let on_board = board.footprints.iter().flat_map(|fp| fp.zones.iter().map(|z| fp.zone_on_board(z)));
    let mut area = Polys::new();
    for z in board.zones.iter().cloned().chain(on_board) {
        if !(z.keepout.as_ref().is_some_and(|k| k.copperpour && k.keep_in.is_none()) && z.layers.contains(layer)) {
            continue;
        }
        let rings: Vec<Vec<P>> = z
            .outline
            .iter()
            .filter(|r| r.len() >= 3)
            .map(|r| r.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect())
            .collect();
        if !rings.is_empty() {
            // Outline and holes of one zone, then merged with the other zones.
            let zone_area = union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
            area = union(area, zone_area, Rule::NonZero);
        }
    }
    // Tracks and arcs on Altium's keep-out layer (ticad's Margin) keep pours away on every
    // copper layer.
    if layer.is_copper() {
        let fp_graphics = board.footprints.iter().flat_map(|fp| fp.board_graphics().map(|(_, g)| g));
        for g in board.graphics.iter().chain(fp_graphics).filter(|g| g.layer == LayerId::MARGIN) {
            if let Some(prim) = margin_keepout_prim(g) {
                let rings: Vec<Vec<P>> = prim
                    .outline()
                    .iter()
                    .map(|r| r.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect())
                    .collect();
                if !rings.is_empty() {
                    area = union(area, union(Polys::from(rings), Polys::new(), Rule::EvenOdd), Rule::NonZero);
                }
            }
        }
    }
    // Copper texts, as Altium draws them.
    for (_, pts) in text_boxes.iter().filter(|(l, _)| *l == layer) {
        let ring: Vec<P> = pts.iter().map(|q| P::new(q.x as f64, q.y as f64)).collect();
        area = union(area, Polys::from(vec![ring]), Rule::NonZero);
    }
    if area.is_empty() {
        return area;
    }
    // Round corners become chords, which sit inside the true clearance: add a little, or
    // Altium reports "0.254mm < 0.254mm".
    const MARGIN: Nm = 5_000;
    offset(area, (clearance() + MARGIN) as f64, Join::Round)
}

/// A track or arc graphic on the Margin layer as the Altium keep-out primitive it is written
/// as.
pub(super) fn margin_keepout_prim(g: &Graphic) -> Option<KeepoutPrim> {
    let restrictions = RESTRICT_ALL;
    let width = g.width;
    match g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => Some(KeepoutPrim::Track { a, b, width, restrictions }),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            let (center, radius, start_deg, end_deg) = super::writer::arc_from_three_points(start, mid, end)?;
            Some(KeepoutPrim::Arc { center, radius, start_deg, end_deg, width, restrictions })
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            Some(KeepoutPrim::Arc { center, radius, start_deg: 0.0, end_deg: 360.0, width, restrictions })
        }
        _ => None,
    }
}

/// Altium internal units (1e-4 mil = 2.54 nm), as pour fragments store their contours.
fn internal_units(nm: Nm) -> String {
    format!("{:.6}", nm as f64 / 2.54)
}

/// Write one poured fragment of a Polygon as Altium saves it: contour and holes in internal
/// units (`MVX`/`MVY`, `HnVX`/`HnVY`).
fn write_pour_fragment(
    idx: usize,
    pr: &PouredRegion,
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut rec = RecordBuilder::new("Region");
    if let Some(ni) = pr.net_idx {
        rec.int("NET", ni);
    }
    rec.int("POLYGON", pr.poly_idx);
    rec.int("INDEXFORSAVE", idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", &pr.layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    rec.int("KIND", 0);
    rec.int("SUBPOLYINDEX", pr.subpoly_idx);
    rec.kv("ARCRESOLUTION", "0.5mil");
    rec.int("MAINCONTOURVERTEXCOUNT", pr.pts.len());
    for (vi, pt) in pr.pts.iter().enumerate() {
        let (x, y) = from_board_pt_offset(*pt, offset);
        rec.kv(&format!("MVX{vi}"), &internal_units(x));
        rec.kv(&format!("MVY{vi}"), &internal_units(y));
    }
    rec.int("HOLECOUNT", pr.holes.len());
    for (hi, hole) in pr.holes.iter().enumerate() {
        rec.int(&format!("HOLE{hi}VERTEXCOUNT"), hole.len());
        for (vi, pt) in hole.iter().enumerate() {
            let (x, y) = from_board_pt_offset(*pt, offset);
            rec.kv(&format!("H{hi}VX{vi}"), &internal_units(x));
            rec.kv(&format!("H{hi}VY{vi}"), &internal_units(y));
        }
    }
    rec.finish(out);
    report.exported_objects += 1;
}

struct PouredRegion {
    poly_idx: usize,
    layer_name: String,
    net_idx: Option<usize>,
    subpoly_idx: usize,
    pts: Vec<Point>,
    holes: Vec<Vec<Point>>,
}

/// The Altium layers a zone goes to: MULTILAYER for all copper layers, else each of its
/// copper layers.
pub(super) fn zone_altium_layers(board: &Board, zone: &Zone, report: &mut ExportReport) -> Vec<String> {
    if all_board_copper_in_set(board, &zone.layers) {
        return vec!["MULTILAYER".to_owned()];
    }
    let mut out = Vec::new();
    for lid in copper_layers_in_set(board, &zone.layers) {
        match board_layer_to_altium_name(board, lid) {
            Some(n) => out.push(n.to_owned()),
            None => report.drop_object(format!("zone:{}", zone.uuid), format!("unmapped layer {}", lid.name())),
        }
    }
    out
}

/// Write all board zones (copper polygons + poured regions, keep-outs, rule areas)
/// and board cutout regions.
#[allow(clippy::too_many_arguments)]
pub(super) fn write_zones_and_cutouts(
    board: &Board,
    offset: (Nm, Nm),
    net_map: &HashMap<NetId, usize>,
    mut graphic_regions: Vec<GraphicRegion>,
    cutout_regions: Vec<Vec<Point>>,
    text_boxes: &[(LayerId, Vec<Point>)],
    unions: &HashMap<String, u32>,
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut poly_idx = 0usize;
    let mut region_idx = 0usize;
    let mut poured_regions: Vec<PouredRegion> = Vec::new();
    let mut keepout_regions: Vec<(String, String, Vec<Point>, u32)> = Vec::new();
    // Layer, net, name, outline and union of each static copper Region.
    type CopperRegion = (String, Option<usize>, String, Vec<Point>, u32);
    let mut copper_regions: Vec<CopperRegion> = Vec::new();
    let union_of = |uuid: &str| unions.get(uuid).copied().unwrap_or(0);

    // Rank copper pours by descending ticad priority (higher fills first) -> ascending Altium
    // POURINDEX. Static copper (Fills and Regions) is not poured.
    let mut copper_order: Vec<(usize, u32)> = board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.keepout.is_none() && !is_static_copper_zone(board, z))
        .map(|(i, z)| (i, z.priority))
        .collect();
    copper_order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut pour_index_by_zone: HashMap<usize, usize> = HashMap::new();
    for (rank, (zone_idx, _)) in copper_order.iter().enumerate() {
        pour_index_by_zone.insert(*zone_idx, rank);
    }

    let mut resolver: Option<ticad_rules::Resolver> = None;
    for (zone_idx, zone) in board.zones.iter().enumerate() {
        if keepout_prim_for_zone(board, zone).is_some() || plane_void(board, zone).is_some() {
            // Written back as the Altium keep-out track or arc it came from, or as the
            // primitive a void on an internal plane is.
            continue;
        }
        let Some(outline) = zone.outline.first().filter(|pts| pts.len() >= 3) else {
            report.drop_object(
                format!("zone:{}", zone.uuid),
                "zone has fewer than 3 outline vertices",
            );
            continue;
        };

        if let Some(ko) = &zone.keepout {
            if ko.keep_in.is_some() {
                report.drop_object(
                    format!("zone:{}", zone.uuid),
                    "keep-in rule area is not supported in Altium export",
                );
                continue;
            }
            if ko.height.is_some() {
                report.approx_object(
                    format!("zone:{}", zone.uuid),
                    "height rule area exported without room-scoped Height constraint",
                );
            }
            if !(ko.tracks || ko.vias || ko.pads || ko.copperpour || ko.footprints) {
                report.drop_object(
                    format!("zone:{}", zone.uuid),
                    "rule area has no active keep-out flags",
                );
                continue;
            }
            if ko.copperpour && !(ko.tracks || ko.vias || ko.pads || ko.footprints) {
                // Keeps pours out only: an Altium polygon cut-out.
                if zone.outline.len() > 1 {
                    report.approx_object(format!("zone:{}", zone.uuid), "polygon cut-out interior holes omitted");
                }
                for layer_name in zone_altium_layers(board, zone, report) {
                    graphic_regions.push(GraphicRegion { comp: None, net_idx: None, layer_name, pts: outline.clone(), circle: None, cutout: true, union: union_of(&zone.uuid) });
                }
                continue;
            }
            if ko.footprints
                || !(ko.tracks && ko.vias && ko.pads && ko.copperpour)
            {
                report.approx_object(
                    format!("zone:{}", zone.uuid),
                    "selective keep-out flags exported as general Altium KEEPOUT region",
                );
            }
            if zone.outline.len() > 1 {
                report.approx_object(
                    format!("zone:{}", zone.uuid),
                    "keep-out region interior holes omitted",
                );
            }
            if all_board_copper_in_set(board, &zone.layers) {
                keepout_regions.push(("MULTILAYER".to_owned(), zone.name.clone(), outline.clone(), union_of(&zone.uuid)));
            } else {
                for lid in copper_layers_in_set(board, &zone.layers) {
                    if let Some(lname) = board_layer_to_altium_name(board, lid) {
                        keepout_regions.push((
                            lname.to_owned(),
                            zone.name.clone(),
                            outline.clone(),
                            union_of(&zone.uuid),
                        ));
                    } else {
                        report.drop_object(
                            format!("zone:{}", zone.uuid),
                            format!("unmapped keep-out layer {}", lid.name()),
                        );
                    }
                }
            }
            continue;
        }

        // Zone imported from an Altium copper Fill -> written with the Fills.
        if is_fill_zone(board, zone) {
            continue;
        }

        // Zone imported from an Altium copper Region -> a plain Region per layer again.
        if board
            .vars
            .user
            .contains_key(&format!("{ALTIUM_REGION_ZONE_PREFIX}{}", zone.uuid))
        {
            let net_idx = net_map.get(&zone.net).copied();
            for lid in copper_layers_in_set(board, &zone.layers) {
                match board_layer_to_altium_name(board, lid) {
                    Some(lname) => {
                        copper_regions.push((lname.to_owned(), net_idx, zone.name.clone(), outline.clone(), union_of(&zone.uuid)))
                    }
                    None => report.drop_object(
                        format!("zone:{}", zone.uuid),
                        format!("unmapped copper region layer {}", lid.name()),
                    ),
                }
            }
            if zone.outline.len() > 1 {
                report.approx_object(
                    format!("zone:{}", zone.uuid),
                    "copper region interior holes omitted",
                );
            }
            continue;
        }

        // Copper zone -> Polygon per layer + poured Regions linked by POLYGONINDEX.
        if zone.outline.len() > 1 {
            report.approx_object(
                format!("zone:{}", zone.uuid),
                "copper zone outline interior holes omitted on Polygon",
            );
        }
        let net_idx = net_map.get(&zone.net).copied();
        let layers = copper_layers_in_set(board, &zone.layers);
        if layers.is_empty() {
            report.drop_object(
                format!("zone:{}", zone.uuid),
                "copper zone has no mapped copper layers",
            );
            continue;
        }
        let pour_index = pour_index_by_zone.get(&zone_idx).copied().unwrap_or(0);
        let poly_name = polygon_export_name(zone, zone_idx);
        for lid in layers {
            let Some(lname) = board_layer_to_altium_name(board, lid) else {
                report.drop_object(
                    format!("zone:{}", zone.uuid),
                    format!("unmapped copper zone layer {}", lid.name()),
                );
                continue;
            };
            if plane_number(board, lid).is_some() {
                // A split plane: Altium works out the plane copper itself.
                write_split_plane_record(
                    poly_idx, &zone.name, lname, net_idx, outline, offset, out, report);
                poly_idx += 1;
                continue;
            }
            let current_poly = poly_idx;
            write_polygon_record(
                current_poly,
                pour_index,
                &poly_name,
                zone,
                lname,
                net_idx,
                board,
                outline,
                offset,
                out,
                report,
            );
            poly_idx += 1;

            let mut subpoly_idx = 0usize;
            // The clearance the rules give the pour against a keep-out (no net), as Altium
            // applies its clearance rules, at least the zone's own and the board's. Altium's own
            // pour, unchanged since import, already keeps it.
            let cut = if is_altium_pour(board, zone) {
                ticad_geom::poly::Polys::new()
            } else {
                keepout_clearance(board, lid, text_boxes, || {
                let res = resolver.get_or_insert_with(|| ticad_rules::Resolver::new(board));
                let pour = Subject { item: ItemRef::ZoneFill { zone: zone_idx as u32, fill: 0 }, net: zone.net, prims: &[] };
                let other = Subject { item: ItemRef::ZoneFill { zone: zone_idx as u32, fill: 0 }, net: NetId(0), prims: &[] };
                res.clearance(board, pour, other, Some(lid)).max(zone.clearance).max(board.rules.clearance)
                })
            };
            let mut removed = 0.0;
            for (fill_layer, fill_pts) in zone.fills.iter() {
                if *fill_layer == lid && fill_pts.len() >= 3 {
                    let (parts, lost) = unfracture(fill_pts, &cut);
                    removed += lost;
                    for (pts, holes) in parts {
                        poured_regions.push(PouredRegion {
                            poly_idx: current_poly,
                            layer_name: lname.to_owned(),
                            net_idx,
                            subpoly_idx,
                            pts,
                            holes,
                        });
                        subpoly_idx += 1;
                    }
                }
            }
            // Ignore slivers below 1 um^2 (polygon round-off).
            if removed > 1e6 {
                report.approx_object(
                    format!("zone:{}", zone.uuid),
                    format!(
                        "pour on {lname} cut back {:.4} mm^2 to clear keep-outs and texts, as Altium does",
                        removed / 1e12
                    ),
                );
            }
        }
    }

    // Write Regions: the board region, poured polygon fills, copper regions, filled
    // graphics, keep-outs, then board cutouts.
    // Altium ties the board shape to the layer stack through one BoardRegion; without it
    // Altium adds "Layer Stack Region 1" itself on load.
    let mut rec = RecordBuilder::new("Region");
    rec.int("INDEXFORSAVE", region_idx);
    rec.kv("V7_LAYER", "MULTILAYER");
    rec.kv("NAME", "Layer Stack Region 1");
    rec.kv("LAYER", "KEEPOUT");
    rec.bool("KEEPOUT", true);
    rec.bool("ISBOARDCUTOUT", true);
    rec.int("KIND", 0);
    rec.int("SUBPOLYINDEX", -1);
    rec.int("UNIONINDEX", 0);
    rec.kv("OBJECTKIND", "BoardRegion");
    // Same id as V9_SUBSTACK0_ID in the Board record.
    rec.kv("LAYERSTACKID", &deterministic_guid("substack0"));
    rec.finish(out);
    region_idx += 1;

    for pr in &poured_regions {
        write_pour_fragment(region_idx, pr, offset, out, report);
        region_idx += 1;
    }

    for (lname, net_idx, name, pts, union) in copper_regions {
        write_region_record(
            region_idx, None, &lname, net_idx, &name, false, false, false, &pts, None, union, offset,
            out, report,
        );
        region_idx += 1;
    }

    for gr in graphic_regions {
        write_region_record(
            region_idx,
            gr.comp,
            &gr.layer_name,
            gr.net_idx,
            "",
            false,
            false,
            gr.cutout,
            &gr.pts,
            gr.circle,
            gr.union,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }

    for (lname, name, pts, union) in keepout_regions {
        write_region_record(
            region_idx,
            None,
            &lname,
            None,
            &name,
            false,
            true,
            false,
            &pts,
            None,
            union,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }

    for cutout in cutout_regions {
        write_region_record(
            region_idx,
            None,
            "MULTILAYER",
            None,
            "",
            true,
            false,
            false,
            &cutout,
            None,
            0,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }
}
