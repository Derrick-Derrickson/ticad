//! Altium Designer ASCII `.PcbDoc` polygon, poured region, keep-out, and cutout writer.

use super::records::{
    deterministic_altium_unique_id, from_board_pt_offset, layer_to_altium_name, RecordBuilder,
};
use crate::export::ExportReport;
use std::collections::HashMap;
use ticad_model::defaults::ZoneFillMode;
use ticad_model::{Board, LayerId, LayerSet, NetId, Nm, Point, Zone};

/// Collect copper layers present in `layers` in deterministic board/canonical order.
fn copper_layers_in_set(board: &Board, layers: &LayerSet) -> Vec<LayerId> {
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

/// Write a single `|RECORD=Region|...` record.
#[allow(clippy::too_many_arguments)]
fn write_region_record(
    idx: usize,
    layer_name: &str,
    net_idx: Option<usize>,
    polygon_idx: Option<usize>,
    subpoly_idx: Option<usize>,
    name: &str,
    is_board_cutout: bool,
    is_keepout: bool,
    pts: &[Point],
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut rec = RecordBuilder::new("Region");
    if let Some(ni) = net_idx {
        rec.int("NET", ni);
    }
    rec.int("INDEXFORSAVE", idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    if let Some(pi) = polygon_idx {
        rec.int("POLYGON", pi);
    }
    rec.int("KIND", 0);
    if let Some(spi) = subpoly_idx {
        rec.int("SUBPOLYINDEX", spi);
    }
    if !name.is_empty() {
        rec.kv("NAME", name);
    }
    if is_board_cutout {
        rec.bool("ISBOARDCUTOUT", true);
    }
    if is_keepout {
        rec.bool("KEEPOUT", true);
    }
    rec.int("MAINCONTOURVERTEXCOUNT", pts.len());
    for (vi, pt) in pts.iter().enumerate() {
        let (vx, vy) = from_board_pt_offset(*pt, offset);
        rec.mil(&format!("VX{vi}"), vx);
        rec.mil(&format!("VY{vi}"), vy);
    }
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
    for (vi, pt) in pts.iter().enumerate() {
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

struct PouredRegion {
    poly_idx: usize,
    layer_name: String,
    net_idx: Option<usize>,
    subpoly_idx: usize,
    pts: Vec<Point>,
}

/// Write all board zones (copper polygons + poured regions, keep-outs, rule areas)
/// and board cutout regions.
pub fn write_zones_and_cutouts(
    board: &Board,
    offset: (Nm, Nm),
    net_map: &HashMap<NetId, usize>,
    cutout_regions: Vec<Vec<Point>>,
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut poly_idx = 0usize;
    let mut region_idx = 0usize;
    let mut poured_regions: Vec<PouredRegion> = Vec::new();
    let mut keepout_regions: Vec<(String, String, Vec<Point>)> = Vec::new();

    // Rank copper zones by descending ticad priority (higher fills first) -> ascending Altium POURINDEX.
    let mut copper_order: Vec<(usize, u32)> = board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.keepout.is_none())
        .map(|(i, z)| (i, z.priority))
        .collect();
    copper_order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut pour_index_by_zone: HashMap<usize, usize> = HashMap::new();
    for (rank, (zone_idx, _)) in copper_order.iter().enumerate() {
        pour_index_by_zone.insert(*zone_idx, rank);
    }

    for (zone_idx, zone) in board.zones.iter().enumerate() {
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
                keepout_regions.push(("MULTILAYER".to_owned(), zone.name.clone(), outline.clone()));
            } else {
                for lid in copper_layers_in_set(board, &zone.layers) {
                    if let Some(lname) = layer_to_altium_name(lid) {
                        keepout_regions.push((
                            lname.to_owned(),
                            zone.name.clone(),
                            outline.clone(),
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
            let Some(lname) = layer_to_altium_name(lid) else {
                report.drop_object(
                    format!("zone:{}", zone.uuid),
                    format!("unmapped copper zone layer {}", lid.name()),
                );
                continue;
            };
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
            for (fill_layer, fill_pts) in zone.fills.iter() {
                if *fill_layer == lid && fill_pts.len() >= 3 {
                    poured_regions.push(PouredRegion {
                        poly_idx: current_poly,
                        layer_name: lname.to_owned(),
                        net_idx,
                        subpoly_idx,
                        pts: fill_pts.clone(),
                    });
                    subpoly_idx += 1;
                }
            }
        }
    }

    // Write Regions: poured polygon fills, then keep-outs, then board cutouts.
    for pr in poured_regions {
        write_region_record(
            region_idx,
            &pr.layer_name,
            pr.net_idx,
            Some(pr.poly_idx),
            Some(pr.subpoly_idx),
            "",
            false,
            false,
            &pr.pts,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }

    for (lname, name, pts) in keepout_regions {
        write_region_record(
            region_idx,
            &lname,
            None,
            None,
            None,
            &name,
            false,
            true,
            &pts,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }

    for cutout in cutout_regions {
        write_region_record(
            region_idx,
            "MULTILAYER",
            None,
            None,
            None,
            "",
            true,
            false,
            &cutout,
            offset,
            out,
            report,
        );
        region_idx += 1;
    }
}
