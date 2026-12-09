//! Altium Designer ASCII `.PcbDoc` writer (`REQ_LIB_190`, `ARCH_IO_008`).

use super::records::{
    from_board_pt, layer_to_altium_name, layer_to_v7_id, pad_shape_to_altium, RecordBuilder,
};
use crate::export::{ExportError, ExportOptions, ExportReport, Exporter};
use std::collections::HashMap;
use std::path::Path;
use ticad_model::annot::TextItem;
use ticad_model::pad::resolve_mask_paste;
use ticad_model::stack::StackKind;
use ticad_model::{
    Board, Footprint, Graphic, GraphicGeom, LayerId, NetId, Nm, Pad, PadKind, Point, Shape,
    TrackGeom,
};

/// Exporter for Altium Designer ASCII `.PcbDoc` files (`REQ_LIB_190`).
pub struct AltiumExporter;

impl Exporter for AltiumExporter {
    fn id(&self) -> &'static str {
        "altium"
    }

    fn name(&self) -> &'static str {
        "Altium Designer ASCII PcbDoc"
    }

    fn export(
        &self,
        board: &Board,
        path: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let (bytes, mut report) = write_pcbdoc_ascii(board, options)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| ExportError(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(path, &bytes).map_err(|e| ExportError(format!("{}: {e}", path.display())))?;
        report = report.with_target(path.display().to_string());
        Ok(report)
    }
}

struct ArcItem {
    comp: Option<usize>,
    net: NetId,
    layer: LayerId,
    locked: bool,
    width: Nm,
    center: Point,
    radius: Nm,
    start_deg: f64,
    end_deg: f64,
}

struct TrackItem {
    comp: Option<usize>,
    net: NetId,
    layer: LayerId,
    locked: bool,
    width: Nm,
    a: Point,
    b: Point,
}

struct FillItem {
    comp: Option<usize>,
    net: NetId,
    layer: LayerId,
    p1: Point,
    p2: Point,
}

/// Serialize `board` into Altium Designer ASCII `.PcbDoc` bytes and an [`ExportReport`].
pub fn write_pcbdoc_ascii(
    board: &Board,
    _options: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport), ExportError> {
    let mut out = Vec::with_capacity(16 * 1024);
    let mut report = ExportReport::new("altium");

    // 1. Board record (header, origin, outline, V9 layer stack).
    write_board_record(board, &mut out, &mut report);

    // 2. Net records (skip NetId(0) which is "").
    let mut net_map: HashMap<NetId, usize> = HashMap::new();
    let mut net_idx = 0usize;
    for (i, name) in board.nets.iter().enumerate() {
        if i == 0 || name.is_empty() {
            continue;
        }
        let nid = NetId(i as u32);
        net_map.insert(nid, net_idx);
        let mut rec = RecordBuilder::new("Net");
        rec.int("ID", net_idx);
        rec.int("INDEXFORSAVE", net_idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", "TOP");
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.bool("PRIMITIVELOCK", false);
        rec.kv("NAME", name);
        rec.bool("VISIBLE", true);
        rec.int("COLOR", 7_709_086);
        rec.bool("LOOPREMOVAL", true);
        rec.bool("OVERRIDECOLORFORDRAW", false);
        rec.finish(&mut out);
        net_idx += 1;
        report.exported_objects += 1;
    }

    // 3. Component records (in deterministic board.footprints order).
    let mut fp_to_comp_idx: Vec<Option<usize>> = Vec::with_capacity(board.footprints.len());
    let mut comp_idx = 0usize;
    for fp in board.footprints.iter() {
        if fp.lib_id == "altium:free_pads" {
            fp_to_comp_idx.push(None);
            continue;
        }
        fp_to_comp_idx.push(Some(comp_idx));
        write_component_record(fp, comp_idx, &mut out);
        comp_idx += 1;
        report.exported_objects += 1;
    }

    // Collect primitives in Altium's canonical record order:
    // Arc -> Pad -> Via -> Track -> Text -> Fill.
    let mut arcs: Vec<ArcItem> = Vec::new();
    let mut tracks: Vec<TrackItem> = Vec::new();
    let mut fills: Vec<FillItem> = Vec::new();
    let mut texts: Vec<(Option<usize>, &TextItem)> = Vec::new();

    // Footprint graphics & texts.
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        let comp = fp_to_comp_idx[fp_idx];
        for g in &fp.graphics {
            collect_graphic(
                g,
                comp,
                &mut arcs,
                &mut tracks,
                &mut fills,
                &mut texts,
                &mut report,
            );
        }
        for b in &fp.barcodes {
            report.drop_object(
                format!("barcode:{}", b.content),
                "barcodes are not supported in Altium ASCII export",
            );
        }
        for z in &fp.zones {
            report.drop_object(
                format!("footprint_zone:{}", z.uuid),
                "footprint zones/polygons are not written by this exporter",
            );
        }
    }

    // Board-level tracks & arcs.
    for t in &board.tracks {
        match t.geom {
            TrackGeom::Segment { a, b } => {
                tracks.push(TrackItem {
                    comp: None,
                    net: t.net,
                    layer: t.layer,
                    locked: t.locked,
                    width: t.width,
                    a,
                    b,
                });
            }
            TrackGeom::Arc { start, mid, end } => {
                if let Some((center, radius, sa, ea)) = arc_from_three_points(start, mid, end) {
                    arcs.push(ArcItem {
                        comp: None,
                        net: t.net,
                        layer: t.layer,
                        locked: t.locked,
                        width: t.width,
                        center,
                        radius,
                        start_deg: sa,
                        end_deg: ea,
                    });
                } else {
                    tracks.push(TrackItem {
                        comp: None,
                        net: t.net,
                        layer: t.layer,
                        locked: t.locked,
                        width: t.width,
                        a: start,
                        b: end,
                    });
                    report.approx_object(
                        format!("track_arc:{}", t.uuid),
                        "collinear arc exported as straight track",
                    );
                }
            }
        }
    }

    // Board-level graphics (excluding Edge.Cuts which is in the Board outline).
    for g in &board.graphics {
        if g.layer == LayerId::EDGE_CUTS {
            continue;
        }
        collect_graphic(
            g,
            None,
            &mut arcs,
            &mut tracks,
            &mut fills,
            &mut texts,
            &mut report,
        );
    }

    // Board-level texts.
    for txt in board.texts.iter() {
        texts.push((None, txt));
    }

    // Report board-level object types not yet mapped in this task.
    for z in board.zones.iter() {
        report.drop_object(
            format!("zone:{}", z.uuid),
            "copper/keepout zones are not written by this exporter",
        );
    }
    for d in board.dimensions.iter() {
        report.drop_object(
            format!("dimension:{}", d.uuid),
            "dimensions are not written by this exporter",
        );
    }
    for l in board.leaders.iter() {
        report.drop_object(
            format!("leader:{}", l.uuid),
            "leaders are not written by this exporter",
        );
    }
    for t in board.tables.iter() {
        report.drop_object(
            format!("table:{}", t.uuid),
            "tables are not written by this exporter",
        );
    }
    for b in board.barcodes.iter() {
        report.drop_object(
            format!("barcode:{}", b.content),
            "barcodes are not written by this exporter",
        );
    }

    // 4. Arcs
    for (idx, item) in arcs.into_iter().enumerate() {
        let Some(lname) = layer_to_altium_name(item.layer) else {
            report.drop_object(
                format!("arc:{idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let (cx, cy) = from_board_pt(item.center);
        let mut rec = RecordBuilder::new("Arc");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(&ni) = net_map.get(&item.net) {
            rec.int("NET", ni);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", item.locked);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        rec.mil("LOCATION.X", cx);
        rec.mil("LOCATION.Y", cy);
        rec.mil("RADIUS", item.radius);
        rec.angle("STARTANGLE", item.start_deg);
        rec.angle("ENDANGLE", item.end_deg);
        rec.mil("WIDTH", item.width);
        rec.int("SUBPOLYINDEX", 0);
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    // 5. Pads
    let mut pad_idx = 0usize;
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        let comp = fp_to_comp_idx[fp_idx];
        for pad in &fp.pads {
            write_pad_record(board, fp, pad, comp, pad_idx, &net_map, &mut out, &mut report);
            pad_idx += 1;
            report.exported_objects += 1;
        }
    }

    // 6. Vias
    for (idx, via) in board.vias.iter().enumerate() {
        let start_name = layer_to_altium_name(via.layers.0).unwrap_or("TOP");
        let end_name = layer_to_altium_name(via.layers.1).unwrap_or("BOTTOM");
        let (vx, vy) = from_board_pt(via.pos);
        let mut rec = RecordBuilder::new("Via");
        if let Some(&ni) = net_map.get(&via.net) {
            rec.int("NET", ni);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", "MULTILAYER");
        rec.bool("LOCKED", via.locked);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.kv("SOLDERMASKEXPANSIONMODE", "Rule");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        rec.mil("X", vx);
        rec.mil("Y", vy);
        rec.mil("DIAMETER", via.size);
        rec.mil("HOLESIZE", via.drill);
        rec.kv("STARTLAYER", start_name);
        rec.kv("ENDLAYER", end_name);
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    // 7. Tracks
    for (idx, item) in tracks.into_iter().enumerate() {
        let Some(lname) = layer_to_altium_name(item.layer) else {
            report.drop_object(
                format!("track:{idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let (x1, y1) = from_board_pt(item.a);
        let (x2, y2) = from_board_pt(item.b);
        let mut rec = RecordBuilder::new("Track");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(&ni) = net_map.get(&item.net) {
            rec.int("NET", ni);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", item.locked);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        rec.mil("X1", x1);
        rec.mil("Y1", y1);
        rec.mil("X2", x2);
        rec.mil("Y2", y2);
        rec.mil("WIDTH", item.width);
        rec.int("SUBPOLYINDEX", 0);
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    // 8. Texts
    for (idx, (comp, txt)) in texts.into_iter().enumerate() {
        let Some(lname) = layer_to_altium_name(txt.layer) else {
            report.drop_object(format!("text:{}", txt.uuid), format!("unmapped layer {}", txt.layer.name()));
            continue;
        };
        let (tx, ty) = from_board_pt(txt.at);
        let mut rec = RecordBuilder::new("Text");
        if let Some(ci) = comp {
            rec.int("COMPONENT", ci);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.mil("X", tx);
        rec.mil("Y", ty);
        rec.mil("HEIGHT", txt.size.1.max(txt.size.0));
        rec.kv("FONT", "DEFAULT");
        rec.angle("ROTATION", txt.angle);
        rec.bool("MIRROR", txt.style.mirrored);
        rec.kv("TEXT", &txt.text);
        rec.mil("WIDTH", txt.thickness);
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    // 9. Fills
    for (idx, item) in fills.into_iter().enumerate() {
        let Some(lname) = layer_to_altium_name(item.layer) else {
            report.drop_object(
                format!("fill:{idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let (x1, y1) = from_board_pt(item.p1);
        let (x2, y2) = from_board_pt(item.p2);
        let mut rec = RecordBuilder::new("Fill");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(&ni) = net_map.get(&item.net) {
            rec.int("NET", ni);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        rec.mil("X1", x1.min(x2));
        rec.mil("Y1", y1.min(y2));
        rec.mil("X2", x1.max(x2));
        rec.mil("Y2", y1.max(y2));
        rec.angle("ROTATION", 0.0);
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    Ok((out, report))
}

fn write_board_record(board: &Board, out: &mut Vec<u8>, report: &mut ExportReport) {
    let mut rec = RecordBuilder::new("Board");
    rec.bool("SELECTION", false);
    rec.kv("LAYER", "UNKNOWN");
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    rec.kv("KIND", "Protel_Advanced_PCB");
    rec.kv("VERSION", "5.01");

    let (ox, oy) = from_board_pt(board.origins.aux);
    rec.mil("ORIGINX", ox);
    rec.mil("ORIGINY", oy);

    // Board outline from Edge.Cuts graphics.
    let outline_pts = extract_board_outline(board);
    for (i, pt) in outline_pts.iter().enumerate() {
        let (vx, vy) = from_board_pt(*pt);
        rec.int(&format!("KIND{i}"), 0);
        rec.mil(&format!("VX{i}"), vx);
        rec.mil(&format!("VY{i}"), vy);
        rec.mil(&format!("CX{i}"), 0);
        rec.mil(&format!("CY{i}"), 0);
        rec.angle(&format!("SA{i}"), 0.0);
        rec.angle(&format!("EA{i}"), 0.0);
        rec.mil(&format!("R{i}"), 0);
    }

    // Layer stack (V9_MASTERSTACK / V9_STACK_LAYER*).
    rec.int("V9_MASTERSTACK_STYLE", 0);
    rec.kv("V9_MASTERSTACK_NAME", "Master layer stack");
    rec.kv("V9_SUBSTACK0_NAME", "Board Layer Stack");

    if !board.stack.layers.is_empty() {
        for (i, sl) in board.stack.layers.iter().enumerate() {
            let prefix = format!("V9_STACK_LAYER{i}");
            rec.kv(&format!("{prefix}_NAME"), &sl.name);
            if let Some(lid) = stack_layer_v7_id(board, &sl.name, sl.kind) {
                rec.int(&format!("{prefix}_LAYERID"), lid);
            }
            match sl.kind {
                StackKind::Copper => {
                    rec.mil(&format!("{prefix}_COPTHICK"), sl.slab.thickness);
                }
                StackKind::Dielectric | StackKind::SolderMask | StackKind::Coverlay => {
                    let diel_type = if sl.kind == StackKind::SolderMask {
                        3
                    } else if sl.sub_type.eq_ignore_ascii_case("core") {
                        1
                    } else {
                        2
                    };
                    rec.int(&format!("{prefix}_DIELTYPE"), diel_type);
                    rec.kv(
                        &format!("{prefix}_DIELCONST"),
                        &format!("{:.3}", sl.slab.epsilon_r.unwrap_or(4.5)),
                    );
                    rec.mil(&format!("{prefix}_DIELHEIGHT"), sl.slab.thickness);
                    let mat = if sl.slab.material.is_empty() {
                        if sl.kind == StackKind::SolderMask {
                            "Solder Resist"
                        } else {
                            "FR-4"
                        }
                    } else {
                        sl.slab.material.as_str()
                    };
                    rec.kv(&format!("{prefix}_DIELMATERIAL"), mat);
                }
                _ => {}
            }
        }
    } else {
        // Synthesize minimal V9 stack from board.layers so copper & mask layers are represented.
        let mut idx = 0usize;
        for l in &board.layers {
            if let Some(lid) = layer_to_v7_id(l.id) {
                let prefix = format!("V9_STACK_LAYER{idx}");
                rec.kv(&format!("{prefix}_NAME"), &l.id.name());
                rec.int(&format!("{prefix}_LAYERID"), lid);
                if l.id.is_copper() {
                    rec.mil(&format!("{prefix}_COPTHICK"), 35_000);
                }
                idx += 1;
            }
        }
    }

    rec.finish(out);
    report.exported_objects += 1;
}

fn stack_layer_v7_id(board: &Board, name: &str, kind: StackKind) -> Option<u32> {
    if let Some(ld) = board.layers.iter().find(|l| l.id.name() == name)
        && let Some(id) = layer_to_v7_id(ld.id)
    {
        return Some(id);
    }
    match kind {
        StackKind::Copper => {
            if name.eq_ignore_ascii_case("F.Cu") {
                Some(0x0100_0001)
            } else if name.eq_ignore_ascii_case("B.Cu") {
                Some(0x0100_FFFF)
            } else {
                None
            }
        }
        StackKind::SolderMask => {
            if name.starts_with("F.") || name.to_ascii_lowercase().contains("top") {
                Some(0x0103_000A)
            } else {
                Some(0x0103_000B)
            }
        }
        StackKind::Paste => {
            if name.starts_with("F.") || name.to_ascii_lowercase().contains("top") {
                Some(0x0103_0008)
            } else {
                Some(0x0103_0009)
            }
        }
        StackKind::Silkscreen => {
            if name.starts_with("F.") || name.to_ascii_lowercase().contains("top") {
                Some(0x0103_0006)
            } else {
                Some(0x0103_0007)
            }
        }
        _ => None,
    }
}

fn extract_board_outline(board: &Board) -> Vec<Point> {
    let mut segs: Vec<(Point, Point)> = Vec::new();
    for g in &board.graphics {
        if g.layer != LayerId::EDGE_CUTS {
            continue;
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => segs.push((*a, *b)),
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                return vec![
                    *a,
                    Point::new(b.x, a.y),
                    *b,
                    Point::new(a.x, b.y),
                ];
            }
            GraphicGeom::Poly(pts) if pts.len() >= 3 => return pts.clone(),
            _ => {}
        }
    }
    if segs.is_empty() {
        return Vec::new();
    }
    let mut used = vec![false; segs.len()];
    let mut loop_pts = vec![segs[0].0, segs[0].1];
    used[0] = true;
    loop {
        let cur = *loop_pts.last().unwrap();
        if cur == loop_pts[0] && loop_pts.len() > 2 {
            loop_pts.pop();
            break;
        }
        let mut found = None;
        for (i, (a, b)) in segs.iter().enumerate() {
            if used[i] {
                continue;
            }
            if *a == cur {
                found = Some((i, *b));
                break;
            } else if *b == cur {
                found = Some((i, *a));
                break;
            }
        }
        match found {
            Some((i, next)) => {
                used[i] = true;
                loop_pts.push(next);
            }
            None => break,
        }
    }
    if loop_pts.len() >= 3 {
        loop_pts
    } else {
        Vec::new()
    }
}

fn write_component_record(fp: &Footprint, comp_idx: usize, out: &mut Vec<u8>) {
    let (x, y) = from_board_pt(fp.pos);
    let layer_name = if fp.layer == LayerId::B_CU {
        "BOTTOM"
    } else {
        "TOP"
    };
    let pattern = fp.lib_id.strip_prefix("altium:").unwrap_or(&fp.lib_id);
    let name_on = fp.field("Reference").is_none_or(|f| f.visible);
    let comment_on = fp.field("Value").is_some_and(|f| f.visible);
    let height_nm = fp.heights.footprint.as_ref().map(|h| h.max).unwrap_or(0);

    let mut rec = RecordBuilder::new("Component");
    rec.int("ID", comp_idx);
    rec.int("INDEXFORSAVE", comp_idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", fp.locked);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.bool("PRIMITIVELOCK", true);
    rec.mil("X", x);
    rec.mil("Y", y);
    rec.kv("PATTERN", pattern);
    rec.bool("NAMEON", name_on);
    rec.bool("COMMENTON", comment_on);
    rec.int("GROUPNUM", 0);
    rec.int("COUNT", 0);
    rec.angle("ROTATION", fp.angle);
    rec.mil("HEIGHT", height_nm);
    rec.kv("SOURCEDESIGNATOR", &fp.reference);
    if !fp.value.is_empty() {
        rec.kv("COMMENT", &fp.value);
    }
    rec.finish(out);
}

#[allow(clippy::too_many_arguments)]
fn write_pad_record(
    board: &Board,
    fp: &Footprint,
    pad: &Pad,
    comp_idx: Option<usize>,
    pad_idx: usize,
    net_map: &HashMap<NetId, usize>,
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let (px, py) = from_board_pt(pad.pos);
    let is_thru = matches!(pad.kind, PadKind::ThruHole | PadKind::NpThruHole | PadKind::Connect)
        || pad.drill.is_some();
    let layer_name = if is_thru {
        "MULTILAYER"
    } else if pad.layers.contains(LayerId::B_CU) && !pad.layers.contains(LayerId::F_CU) {
        "BOTTOM"
    } else {
        "TOP"
    };

    let (shape_str, shape_approx) = pad_shape_to_altium(&pad.shape);
    if shape_approx {
        report.approx_object(
            format!("pad:{}.{}", fp.reference, pad.number),
            "custom/chamfered/trapezoid pad shape approximated as RECTANGLE",
        );
    }

    let mp = resolve_mask_paste(board, fp, pad);
    let mask_manual = pad.mask_margin.is_some();
    let paste_manual = pad.mask_paste.paste_margin.is_some();

    let (hole_size, hole_width, is_slot) = match &pad.drill {
        Some(d) if d.size.0 != d.size.1 => (d.size.0.min(d.size.1), d.size.0.max(d.size.1), true),
        Some(d) => (d.size.0, 0, false),
        None => (0, 0, false),
    };

    let mut rec = RecordBuilder::new("Pad");
    if let Some(ci) = comp_idx {
        rec.int("COMPONENT", ci);
    }
    if let Some(&ni) = net_map.get(&pad.net) {
        rec.int("NET", ni);
    }
    rec.int("INDEXFORSAVE", pad_idx);
    rec.bool("SELECTION", false);
    rec.kv("LAYER", layer_name);
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);

    if mask_manual {
        rec.kv("SOLDERMASKEXPANSIONMODE", "Manual");
        rec.mil("SOLDERMASKEXPANSION_MANUAL", mp.mask_margin);
    } else {
        rec.kv("SOLDERMASKEXPANSIONMODE", "Rule");
    }
    if paste_manual {
        rec.kv("PASTEMASKEXPANSIONMODE", "Manual");
        rec.mil("PASTEMASKEXPANSION_MANUAL", mp.paste_margin);
    } else {
        rec.kv("PASTEMASKEXPANSIONMODE", "Rule");
    }

    rec.kv("NAME", &pad.number);
    rec.mil("X", px);
    rec.mil("Y", py);
    rec.mil("XSIZE", pad.size.0);
    rec.mil("YSIZE", pad.size.1);
    rec.kv("SHAPE", shape_str);
    rec.mil("HOLESIZE", hole_size);
    rec.angle("ROTATION", pad.angle);
    rec.bool("PLATED", pad.kind != PadKind::NpThruHole);

    // Per-layer padstack sizes/shapes if non-empty.
    if let Some((_, mid)) = pad
        .padstack
        .layers
        .iter()
        .find(|(lid, _)| lid.0 >= 4 && lid.0 <= 62 && lid.0.is_multiple_of(2))
    {
        let (ms, _) = pad_shape_to_altium(&mid.shape);
        rec.mil("XMIDSIZE", mid.size.0);
        rec.mil("YMIDSIZE", mid.size.1);
        rec.kv("MIDSHAPE", ms);
    }
    if let Some((_, bot)) = pad
        .padstack
        .layers
        .iter()
        .find(|(lid, _)| *lid == LayerId::B_CU)
    {
        let (bs, _) = pad_shape_to_altium(&bot.shape);
        rec.mil("XBOTSIZE", bot.size.0);
        rec.mil("YBOTSIZE", bot.size.1);
        rec.kv("BOTSHAPE", bs);
    }

    rec.int("PADMODE", 0);
    rec.int("DRILLTYPE", 0);
    rec.int("HOLETYPE", if is_slot { 2 } else { 0 });
    rec.mil("HOLEWIDTH", hole_width);
    rec.angle("HOLEROTATION", 0.0);
    rec.finish(out);
}

fn collect_graphic<'a>(
    g: &'a Graphic,
    comp: Option<usize>,
    arcs: &mut Vec<ArcItem>,
    tracks: &mut Vec<TrackItem>,
    fills: &mut Vec<FillItem>,
    texts: &mut Vec<(Option<usize>, &'a TextItem)>,
    report: &mut ExportReport,
) {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            tracks.push(TrackItem {
                comp,
                net: g.net,
                layer: g.layer,
                locked: false,
                width: g.width,
                a: *a,
                b: *b,
            });
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            if let Some((center, radius, sa, ea)) = arc_from_three_points(*start, *mid, *end) {
                arcs.push(ArcItem {
                    comp,
                    net: g.net,
                    layer: g.layer,
                    locked: false,
                    width: g.width,
                    center,
                    radius,
                    start_deg: sa,
                    end_deg: ea,
                });
            } else {
                tracks.push(TrackItem {
                    comp,
                    net: g.net,
                    layer: g.layer,
                    locked: false,
                    width: g.width,
                    a: *start,
                    b: *end,
                });
                report.approx_object(
                    format!("arc:{}", g.uuid),
                    "collinear arc exported as straight track",
                );
            }
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            arcs.push(ArcItem {
                comp,
                net: g.net,
                layer: g.layer,
                locked: false,
                width: g.width,
                center: *center,
                radius: *radius,
                start_deg: 0.0,
                end_deg: 360.0,
            });
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            if g.filled {
                fills.push(FillItem {
                    comp,
                    net: g.net,
                    layer: g.layer,
                    p1: *a,
                    p2: *b,
                });
            } else {
                let p1 = *a;
                let p2 = Point::new(b.x, a.y);
                let p3 = *b;
                let p4 = Point::new(a.x, b.y);
                for (u, v) in [(p1, p2), (p2, p3), (p3, p4), (p4, p1)] {
                    tracks.push(TrackItem {
                        comp,
                        net: g.net,
                        layer: g.layer,
                        locked: false,
                        width: g.width,
                        a: u,
                        b: v,
                    });
                }
            }
        }
        GraphicGeom::Poly(pts) => {
            if g.filled {
                if let Some((p1, p2)) = axis_aligned_rect_bounds(pts) {
                    fills.push(FillItem {
                        comp,
                        net: g.net,
                        layer: g.layer,
                        p1,
                        p2,
                    });
                } else {
                    report.drop_object(
                        format!("poly:{}", g.uuid),
                        "non-rectangular filled polygon is not supported in Fill export",
                    );
                }
            } else if pts.len() >= 2 {
                for w in pts.windows(2) {
                    tracks.push(TrackItem {
                        comp,
                        net: g.net,
                        layer: g.layer,
                        locked: false,
                        width: g.width,
                        a: w[0],
                        b: w[1],
                    });
                }
            }
        }
        GraphicGeom::Text { item, .. } => {
            texts.push((comp, item));
        }
    }
}

fn axis_aligned_rect_bounds(pts: &[Point]) -> Option<(Point, Point)> {
    if pts.len() != 4 {
        return None;
    }
    let min_x = pts.iter().map(|p| p.x).min()?;
    let max_x = pts.iter().map(|p| p.x).max()?;
    let min_y = pts.iter().map(|p| p.y).min()?;
    let max_y = pts.iter().map(|p| p.y).max()?;
    let all_corners = pts
        .iter()
        .all(|p| (p.x == min_x || p.x == max_x) && (p.y == min_y || p.y == max_y));
    all_corners.then_some((Point::new(min_x, min_y), Point::new(max_x, max_y)))
}

/// Recover `(center_board, radius, start_angle_deg, end_angle_deg)` in Altium Y-up angles
/// from a ticad 3-point arc (board Y-down coordinates).
fn arc_from_three_points(
    start: Point,
    mid: Point,
    end: Point,
) -> Option<(Point, Nm, f64, f64)> {
    // Convert to Y-up floating point for circumcenter and CCW angles.
    let (ax, ay) = (start.x as f64, -(start.y as f64));
    let (bx, by) = (mid.x as f64, -(mid.y as f64));
    let (cx, cy) = (end.x as f64, -(end.y as f64));

    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1e-3 {
        return None;
    }
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ux = (a2 * (by - cy) + b2 * (cy - ay) + c2 * (ay - by)) / d;
    let uy = (a2 * (cx - bx) + b2 * (ax - cx) + c2 * (bx - ax)) / d;

    let r = ((ax - ux).hypot(ay - uy)).round() as Nm;
    let center = Point::new(ux.round() as Nm, (-uy).round() as Nm);

    let a_start = (ay - uy).atan2(ax - ux).to_degrees().rem_euclid(360.0);
    let a_mid = (by - uy).atan2(bx - ux).to_degrees().rem_euclid(360.0);
    let a_end = (cy - uy).atan2(cx - ux).to_degrees().rem_euclid(360.0);

    // Check if mid lies on the CCW sweep from start to end.
    let sweep_se = (a_end - a_start).rem_euclid(360.0);
    let sweep_sm = (a_mid - a_start).rem_euclid(360.0);
    if sweep_sm <= sweep_se {
        Some((center, r, a_start, a_end))
    } else {
        Some((center, r, a_end, a_start))
    }
}

impl Default for AltiumExporter {
    fn default() -> Self {
        Self
    }
}
