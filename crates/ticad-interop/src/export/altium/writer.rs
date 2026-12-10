//! Altium Designer ASCII `.PcbDoc` writer (`REQ_LIB_190`, `ARCH_IO_008`).

use super::pour::{copper_layers_in_set, is_fill_zone, write_zones_and_cutouts, GraphicRegion};
use super::plane::{board_for_export, plane_net_names, plane_number, plane_pullback, plane_void, report_plane_void, PlaneVoid};
use super::records::{
    board_layer_display_name, board_layer_to_legacy_number, board_layer_to_v7_id, deterministic_altium_unique_id,
    deterministic_guid, from_board_pt_offset, board_layer_to_altium_name, pad_shape_to_altium,
    RecordBuilder,
};
use super::rules::write_classes_and_rules;
use super::identity;
use crate::export::{ExportError, ExportOptions, ExportReport, Exporter};
use crate::import::altium::keepout::{keepout_prim_for_zone, KeepoutPrim, RESTRICT_ALL};
use crate::import::altium::unions::union_indices;
use crate::import::altium::{ALTIUM_REGION_GRAPHIC_PREFIX, ALTIUM_VIA_MASK};
use std::collections::HashMap;
use std::path::Path;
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
    /// KEEPOUTRESTRICTIONS of a keep-out arc.
    keepout: Option<u8>,
    /// Altium's board-edge pull-back primitive on an internal plane (`POLYGON=-2`).
    plane_outline: bool,
    /// The union the primitive is in (`UNIONINDEX`), 0 for none.
    union: u32,
}

struct TrackItem {
    comp: Option<usize>,
    net: NetId,
    layer: LayerId,
    locked: bool,
    width: Nm,
    a: Point,
    b: Point,
    /// KEEPOUTRESTRICTIONS of a keep-out track.
    keepout: Option<u8>,
    /// Altium's board-edge pull-back primitive on an internal plane (`POLYGON=-2`).
    plane_outline: bool,
    /// The union the primitive is in (`UNIONINDEX`), 0 for none.
    union: u32,
}

/// Queue a keep-out track or arc, or with `keepout` false a plane void (a plain primitive on
/// an internal plane; `plane_outline` for a board-edge pull-back track).
/// Queue `zone` (in board coordinates) as the plain primitive of an internal-plane void when
/// it is one, owned by component `comp`; false when it is not a plane void.
#[allow(clippy::too_many_arguments)]
fn push_plane_void(
    board: &Board,
    zone: &ticad_model::Zone,
    comp: Option<usize>,
    union: u32,
    tracks: &mut Vec<TrackItem>,
    arcs: &mut Vec<ArcItem>,
    fills: &mut Vec<FillItem>,
    report: &mut ExportReport,
) -> bool {
    let Some((layer, void)) = plane_void(board, zone) else {
        return false;
    };
    report_plane_void(board, zone, report);
    let uuid = zone.uuid.clone();
    match void {
        PlaneVoid::Prim { prim, outline } => push_keepout_prim(prim, layer, comp, false, outline, union, tracks, arcs),
        PlaneVoid::Fill { p1, p2, rotation } => fills.push(FillItem {
            comp,
            net: NetId(0),
            layer,
            shape: FillShape::Rect { p1, p2, rotation, outline: Vec::new() },
            uuid,
        }),
        PlaneVoid::Region(pts) => fills.push(FillItem { comp, net: NetId(0), layer, shape: FillShape::Region(pts), uuid }),
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn push_keepout_prim(
    prim: KeepoutPrim,
    layer: LayerId,
    comp: Option<usize>,
    keepout: bool,
    plane_outline: bool,
    union: u32,
    tracks: &mut Vec<TrackItem>,
    arcs: &mut Vec<ArcItem>,
) {
    match prim {
        KeepoutPrim::Track { a, b, width, restrictions } => tracks.push(TrackItem {
            comp,
            net: NetId(0),
            layer,
            locked: false,
            width,
            a,
            b,
            keepout: keepout.then_some(restrictions),
            plane_outline,
            union,
        }),
        KeepoutPrim::Arc { center, radius, start_deg, end_deg, width, restrictions } => {
            arcs.push(ArcItem {
                comp,
                net: NetId(0),
                layer,
                locked: false,
                width,
                center,
                radius,
                start_deg,
                end_deg,
                keepout: keepout.then_some(restrictions),
                plane_outline,
                union,
            })
        }
    }
}

struct FillItem {
    comp: Option<usize>,
    net: NetId,
    layer: LayerId,
    shape: FillShape,
    /// The graphic's UUID, to find Altium import marks.
    uuid: String,
}

/// A filled graphic is either an Altium Fill (a rectangle, possibly rotated)
/// or, for any other outline, a free Region.
enum FillShape {
    /// Unrotated corners in board coordinates and the rotation about their centre, plus
    /// the original outline for when the rectangle must be written as a Region.
    Rect {
        p1: Point,
        p2: Point,
        rotation: f64,
        outline: Vec<Point>,
    },
    Region(Vec<Point>),
    Circle { center: Point, radius: Nm },
}

/// The pieces of an Altium Fill record: the unrotated corners (board coordinates) and the
/// rotation about their centre, or `None` when `pts` is not a rectangle.
pub(super) fn fill_geometry(pts: &[Point]) -> Option<(Point, Point, f64)> {
    if let Some((p1, p2)) = axis_aligned_rect_bounds(pts) {
        return Some((p1, p2, 0.0));
    }
    let [c0, c1, c2, c3] = <[Point; 4]>::try_from(pts).ok()?;
    let (e1x, e1y) = ((c1.x - c0.x) as f64, (c1.y - c0.y) as f64);
    let (e2x, e2y) = ((c2.x - c1.x) as f64, (c2.y - c1.y) as f64);
    let (l1, l2) = (e1x.hypot(e1y), e2x.hypot(e2y));
    if l1 < 1.0 || l2 < 1.0 || ((e1x * e2x + e1y * e2y) / (l1 * l2)).abs() > 1e-4 {
        return None;
    }
    // The fourth corner must close the rectangle (allow a few nm of rounding).
    let (ex, ey) = ((c0.x + c2.x - c1.x - c3.x) as f64, (c0.y + c2.y - c1.y - c3.y) as f64);
    if ex.hypot(ey) > 10.0 {
        return None;
    }
    let center = Point::new((c0.x + c2.x) / 2, (c0.y + c2.y) / 2);
    let (hx, hy) = ((l1 / 2.0).round() as Nm, (l2 / 2.0).round() as Nm);
    // Point::rotated is counter-clockwise on screen, so undo its Y-down sign.
    let rotation = (-e1y).atan2(e1x).to_degrees().rem_euclid(360.0);
    Some((
        Point::new(center.x - hx, center.y - hy),
        Point::new(center.x + hx, center.y + hy),
        rotation,
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextRole {
    Normal,
    Designator,
    Comment,
}

struct TextData {
    comp: Option<usize>,
    role: TextRole,
    uuid: String,
    text: String,
    at: Point,
    angle: f64,
    layer: LayerId,
    size: (Nm, Nm),
    thickness: Nm,
    mirrored: bool,
    bold: bool,
    italic: bool,
}

/// The HEIGHT a text is written with.
fn altium_text_height(t: &TextData) -> Nm {
    t.size.1.max(t.size.0).max(100_000)
}

/// The stroke WIDTH a text is written with.
fn altium_text_width(t: &TextData) -> Nm {
    t.thickness.max(50_000)
}

/// The box Altium gives a stroke-font text of `height` and stroke `width`, relative to its
/// anchor (along the text, then up): a capital or digit advances one height and is two thirds
/// of one wide, descenders reach a third of the height below the baseline, and the box takes a
/// whole stroke width more on every side. As Altium's own `X1`..`Y2` for its default font,
/// where narrower characters (lower case, punctuation) make Altium's box shorter.
fn altium_stroke_text_extent(text: &str, height: Nm, width: Nm) -> (Nm, Nm, Nm, Nm) {
    let n = text.chars().count().max(1) as Nm;
    let descends = text.chars().any(|c| matches!(c, 'g' | 'j' | 'p' | 'q' | 'y' | ',' | ';'));
    let below = if descends { height / 3 } else { 0 };
    (-width, n * height - height / 3 + width, -width - below, height + width)
}

/// The board area a copper text covers in Altium, which pours must clear. Altium's stroke
/// font is wider than ticad's, so a pour filled around ticad's glyphs runs into the text in
/// Altium. The box is Altium's text box, one third of a character longer to cover its widest
/// glyphs.
fn altium_text_clear_box(t: &TextData) -> Vec<Point> {
    let h = altium_text_height(t);
    let (u0, u1, v0, v1) = altium_stroke_text_extent(&t.text, h, altium_text_width(t));
    let (u0, u1) = if t.mirrored { (-(u1 + h / 3), -u0) } else { (u0, u1 + h / 3) };
    let (sin, cos) = t.angle.to_radians().sin_cos();
    // Altium's frame is y-up; the board's is y-down.
    [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
        .into_iter()
        .map(|(u, v)| {
            let (u, v) = (u as f64, v as f64);
            Point::new(
                t.at.x + (u * cos - v * sin).round() as Nm,
                t.at.y - (u * sin + v * cos).round() as Nm,
            )
        })
        .collect()
}

/// 1,000 mil margin (exact integer multiple of 1 mil = 25,400 nm) for shifting
/// negative-coordinate native boards into Altium's positive workspace.
const ALTIUM_WORKSPACE_MARGIN_NM: Nm = 25_400_000;
const MIL_NM: Nm = 25_400;

fn observe_pt(min_x: &mut Nm, min_y_up: &mut Nm, pt: Point) {
    if pt.x < *min_x {
        *min_x = pt.x;
    }
    let y_up = pt.y.saturating_neg();
    if y_up < *min_y_up {
        *min_y_up = y_up;
    }
}

fn observe_geom(min_x: &mut Nm, min_y_up: &mut Nm, geom: &GraphicGeom) {
    match geom {
        GraphicGeom::Simple(Shape::Segment { a, b } | Shape::Rect { a, b }) => {
            observe_pt(min_x, min_y_up, *a);
            observe_pt(min_x, min_y_up, *b);
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            observe_pt(min_x, min_y_up, *start);
            observe_pt(min_x, min_y_up, *mid);
            observe_pt(min_x, min_y_up, *end);
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            observe_pt(min_x, min_y_up, Point::new(center.x - *radius, center.y - *radius));
            observe_pt(min_x, min_y_up, Point::new(center.x + *radius, center.y + *radius));
        }
        GraphicGeom::Poly(pts) => {
            for p in pts {
                observe_pt(min_x, min_y_up, *p);
            }
        }
        GraphicGeom::Text { item, .. } => observe_pt(min_x, min_y_up, item.at),
    }
}

/// Compute the deterministic `(dx, dy)` translation in Altium Y-up nanometres
/// that places every coordinate of `board` inside Altium's positive workspace.
///
/// A board imported from Altium keeps its coordinates: Altium placed it, and objects outside
/// the positive quadrant (some boards have mechanical drawings there) are where Altium had them.
/// Moving it would move the board against its origin and sheet.
pub fn compute_workspace_offset(board: &Board) -> (Nm, Nm) {
    if board.vars.user.keys().any(|k| k.starts_with("altium:board.")) {
        return (0, 0);
    }
    let mut min_x = board.origins.aux.x;
    let mut min_y_up = board.origins.aux.y.saturating_neg();

    for g in &board.graphics {
        observe_geom(&mut min_x, &mut min_y_up, &g.geom);
    }
    for t in &board.tracks {
        match t.geom {
            TrackGeom::Segment { a, b } => {
                observe_pt(&mut min_x, &mut min_y_up, a);
                observe_pt(&mut min_x, &mut min_y_up, b);
            }
            TrackGeom::Arc { start, mid, end } => {
                observe_pt(&mut min_x, &mut min_y_up, start);
                observe_pt(&mut min_x, &mut min_y_up, mid);
                observe_pt(&mut min_x, &mut min_y_up, end);
            }
        }
    }
    for v in &board.vias {
        observe_pt(&mut min_x, &mut min_y_up, v.pos);
    }
    for txt in &board.texts {
        observe_pt(&mut min_x, &mut min_y_up, txt.at);
    }
    for fp in &board.footprints {
        observe_pt(&mut min_x, &mut min_y_up, fp.pos);
        for p in &fp.pads {
            observe_pt(&mut min_x, &mut min_y_up, p.pos);
        }
        for (_, g) in fp.board_graphics() {
            observe_geom(&mut min_x, &mut min_y_up, &g.geom);
        }
        for f in &fp.fields {
            if f.name == "Reference" || f.name == "Value" {
                observe_pt(
                    &mut min_x,
                    &mut min_y_up,
                    fp.pos + f.position.rotated(fp.angle),
                );
            }
        }
    }

    let round_up_mil = |delta: Nm| -> Nm {
        if delta <= 0 {
            0
        } else {
            ((delta + MIL_NM - 1) / MIL_NM) * MIL_NM
        }
    };

    let dx = if min_x < 0 {
        round_up_mil(ALTIUM_WORKSPACE_MARGIN_NM - min_x)
    } else {
        0
    };
    let dy = if min_y_up < 0 {
        round_up_mil(ALTIUM_WORKSPACE_MARGIN_NM - min_y_up)
    } else {
        0
    };
    (dx, dy)
}

/// Serialize `board` into Altium Designer ASCII `.PcbDoc` bytes and an [`ExportReport`].
pub fn write_pcbdoc_ascii(
    board: &Board,
    _options: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport), ExportError> {
    let mut out = Vec::with_capacity(16 * 1024);
    let mut report = ExportReport::new("altium");
    let board = &*board_for_export(board, &mut report);
    let offset = compute_workspace_offset(board);
    let unions = union_indices(board);
    let union_of = |uuid: &str| unions.get(uuid).copied().unwrap_or(0);
    for g in board.generated.iter().filter(|g| g.kind == "tuning_pattern") {
        if g.members.iter().any(|m| unions.contains_key(m)) {
            report.approx_object(
                format!("tuning_pattern:{}", g.uuid),
                "tuning pattern exported as a union of its tracks: an ASCII PcbDoc cannot carry its length-tuning settings",
            );
        }
    }

    // 1. Board records (header + origin + outline, V9 stack, legacy layer names) + cutouts.
    let cutout_regions = write_board_records(board, offset, &mut out, &mut report);

    // 2. Net records (skip NetId(0) which is "").
    // TODO(REQ_LIB_191): preserve Net UNIQUEID once the Altium importer stores net identities.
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
        match identity::net_extras(board, name) {
            // The net's own Altium keys: UNIQUEID, colour, routing widths, ...
            Some(extras) => {
                for (k, v) in &extras {
                    rec.kv(k, v);
                }
            }
            None => {
                rec.bool("VISIBLE", true);
                rec.int("COLOR", 7_709_086);
                rec.bool("LOOPREMOVAL", true);
                rec.bool("OVERRIDECOLORFORDRAW", false);
            }
        }
        rec.finish(&mut out);
        net_idx += 1;
        report.exported_objects += 1;
    }

    // 2b. Classes (Net & Component) and Design Rules (board, netclass, custom, verbatim).
    write_classes_and_rules(board, &mut out, &mut report);

    // 2c. The board's explicit differential pairs (inferred pairs are ticad's, not the design's),
    // with the Altium keys they were imported with.
    identity::write_diff_pairs(board, &mut out, &mut report);

    // 3. Component records (in deterministic board.footprints order).
    let drop_identity = identity::check_identities(board, &mut report);
    let mut fp_to_comp_idx: Vec<Option<usize>> = Vec::with_capacity(board.footprints.len());
    let mut comp_idx = 0usize;
    for (fi, fp) in board.footprints.iter().enumerate() {
        if fp.lib_id == "altium:free_pads" {
            fp_to_comp_idx.push(None);
            continue;
        }
        fp_to_comp_idx.push(Some(comp_idx));
        write_component_record(fp, comp_idx, offset, drop_identity[fi], &mut out);
        comp_idx += 1;
        report.exported_objects += 1;
    }

    // Collect primitives in Altium's canonical record order:
    // Arc -> Pad -> Via -> Track -> Text -> Fill -> Region (cutouts).
    let mut arcs: Vec<ArcItem> = Vec::new();
    let mut tracks: Vec<TrackItem> = Vec::new();
    let mut fills: Vec<FillItem> = Vec::new();
    let mut texts: Vec<TextData> = Vec::new();
    // Footprint rule areas that keep pours out, written as component polygon cut-outs.
    let mut fp_cutouts: Vec<GraphicRegion> = Vec::new();

    // Footprint graphics (excluding private layers) & component Designator/Comment texts.
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        let comp = fp_to_comp_idx[fp_idx];
        let mut found_designator = false;
        let mut found_comment = false;
        let mut empty_fields = empty_field_layers(fp);
        for (_, g) in fp.board_graphics() {
            // An empty Reference or Value draws nothing and has no Altium counterpart (the
            // Designator and Comment are the component's own); empty user texts still go out.
            if let GraphicGeom::Text { item, .. } = &g.geom
                && item.text.is_empty()
                && let Some(i) = empty_fields.iter().position(|l| *l == g.layer)
            {
                empty_fields.swap_remove(i);
                continue;
            }
            collect_graphic(
                g,
                comp,
                fp,
                &mut found_designator,
                &mut found_comment,
                &mut arcs,
                &mut tracks,
                &mut fills,
                &mut texts,
                &mut report,
            );
        }
        if let Some(ci) = comp {
            let is_altium_imported = fp.lib_id.starts_with("altium:");
            if !found_designator && !fp.reference.is_empty() && !is_altium_imported {
                texts.push(field_to_text_data(
                    fp,
                    ci,
                    "Reference",
                    &fp.reference,
                    TextRole::Designator,
                    if fp.layer == LayerId::B_CU {
                        LayerId::B_SILKS
                    } else {
                        LayerId::F_SILKS
                    },
                ));
            }
            if !found_comment && !fp.value.is_empty() && !is_altium_imported {
                texts.push(field_to_text_data(
                    fp,
                    ci,
                    "Value",
                    &fp.value,
                    TextRole::Comment,
                    if fp.layer == LayerId::B_CU {
                        LayerId::B_FAB
                    } else {
                        LayerId::F_FAB
                    },
                ));
            }
        }
        for b in &fp.barcodes {
            report.drop_object(
                format!("barcode:{}", b.content),
                "barcodes are not supported in Altium ASCII export",
            );
        }
        for z in &fp.zones {
            let bz = fp.zone_on_board(z);
            if push_plane_void(board, &bz, comp, 0, &mut tracks, &mut arcs, &mut fills, &mut report) {
                continue;
            }
            if let Some((prim, layer)) = keepout_prim_for_zone(board, &bz) {
                push_keepout_prim(prim, layer, comp, true, false, 0, &mut tracks, &mut arcs);
                continue;
            }
            if let Some(ko) = &z.keepout
                && ko.copperpour
                && !(ko.tracks || ko.vias || ko.pads || ko.footprints)
                && ko.keep_in.is_none()
                && let Some(ring) = fp.zone_on_board(z).outline.first().filter(|r| r.len() >= 3)
            {
                for layer_name in super::pour::zone_altium_layers(board, z, &mut report) {
                    fp_cutouts.push(GraphicRegion { comp, net_idx: None, layer_name, pts: ring.clone(), circle: None, cutout: true, union: 0 });
                }
                continue;
            }
            report.drop_object(
                format!("footprint_zone:{}", z.uuid),
                "footprint zones/polygons are not written by this exporter",
            );
        }
    }

    // Keep-out areas imported from Altium keep-out tracks and arcs go back as those primitives.
    // On an internal plane a keep-out is a void, written as a plain primitive.
    for z in &board.zones {
        let union = union_of(&z.uuid);
        if push_plane_void(board, z, None, union, &mut tracks, &mut arcs, &mut fills, &mut report) {
            continue;
        }
        if let Some((prim, layer)) = keepout_prim_for_zone(board, z) {
            push_keepout_prim(prim, layer, None, true, false, union, &mut tracks, &mut arcs);
        }
    }

    // Board-level tracks & arcs.
    for t in &board.tracks {
        let union = union_of(&t.uuid);
        match t.geom {
            TrackGeom::Segment { a, b } => {
                tracks.push(TrackItem {
                    keepout: None,
                    plane_outline: false,
                    union,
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
                        keepout: None,
                        plane_outline: false,
                        union,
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
                        keepout: None,
                        plane_outline: false,
                        union,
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

    // Board-level graphics (Edge.Cuts already handled in write_board_records).
    for g in &board.graphics {
        if g.layer == LayerId::EDGE_CUTS {
            continue;
        }
        collect_board_graphic(
            g,
            union_of(&g.uuid),
            &mut arcs,
            &mut tracks,
            &mut fills,
            &mut texts,
            &mut report,
        );
    }

    // Board-level texts.
    for txt in board.texts.iter() {
        texts.push(TextData {
            comp: None,
            role: TextRole::Normal,
            uuid: txt.uuid.clone(),
            text: txt.text.clone(),
            at: txt.at,
            angle: txt.angle,
            layer: txt.layer,
            size: txt.size,
            thickness: txt.thickness,
            mirrored: txt.style.mirrored,
            bold: txt.style.bold,
            italic: txt.style.italic,
        });
    }

    // Report board-level object types not yet mapped in this task.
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
    // Arc centres and radii by Arc record index, for radial dimension references.
    let mut arc_refs: Vec<(Point, Nm)> = Vec::with_capacity(arcs.len());
    for (idx, item) in arcs.into_iter().enumerate() {
        let Some(lname) = board_layer_to_altium_name(board, item.layer) else {
            report.drop_object(
                format!("arc:{idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let (cx, cy) = from_board_pt_offset(item.center, offset);
        let mut rec = RecordBuilder::new("Arc");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(&ni) = net_map.get(&item.net) {
            rec.int("NET", ni);
        }
        if item.plane_outline {
            rec.int("POLYGON", -2);
        }
        rec.int("INDEXFORSAVE", arc_refs.len());
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", item.locked);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        // Altium saves everything on its keep-out layer as a keep-out.
        let keepout = item.keepout.or_else(|| (lname == "KEEPOUT").then_some(RESTRICT_ALL));
        if keepout.is_some() {
            rec.bool("KEEPOUT", true);
        }
        rec.int("UNIONINDEX", item.union);
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        if let Some(r) = keepout {
            rec.int("KEEPOUTRESTRICTIONS", r as usize);
        }
        rec.mil("LOCATION.X", cx);
        rec.mil("LOCATION.Y", cy);
        rec.mil("RADIUS", item.radius);
        rec.angle("STARTANGLE", item.start_deg);
        rec.angle("ENDANGLE", item.end_deg);
        rec.mil("WIDTH", item.width);
        rec.int("SUBPOLYINDEX", 0);
        rec.finish(&mut out);
        report.exported_objects += 1;
        arc_refs.push((item.center, item.radius));
    }

    // 5. Pads
    let mut pad_idx = 0usize;
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        let comp = fp_to_comp_idx[fp_idx];
        for pad in &fp.pads {
            write_pad_record(
                board,
                fp,
                pad,
                comp,
                pad_idx,
                offset,
                &net_map,
                &mut out,
                &mut report,
            );
            pad_idx += 1;
            report.exported_objects += 1;
        }
    }

    // 6. Vias
    for (idx, via) in board.vias.iter().enumerate() {
        let start_name = match board_layer_to_altium_name(board, via.layers.0) {
            Some(n) => n,
            None => {
                report.approx_object(
                    format!("via:{}", via.uuid),
                    format!(
                        "unmapped via start layer {}, defaulted to TOP",
                        via.layers.0.name()
                    ),
                );
                "TOP"
            }
        };
        let end_name = match board_layer_to_altium_name(board, via.layers.1) {
            Some(n) => n,
            None => {
                report.approx_object(
                    format!("via:{}", via.uuid),
                    format!(
                        "unmapped via end layer {}, defaulted to BOTTOM",
                        via.layers.1.name()
                    ),
                );
                "BOTTOM"
            }
        };
        let (vx, vy) = from_board_pt_offset(via.pos, offset);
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
        rec.int("UNIONINDEX", union_of(&via.uuid));
        write_via_mask(board, via, &mut rec);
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
    // Track ends by Track record index, for dimension references.
    let mut track_ends: Vec<(Point, Point)> = Vec::with_capacity(tracks.len());
    for (idx, item) in tracks.into_iter().enumerate() {
        let Some(lname) = board_layer_to_altium_name(board, item.layer) else {
            report.drop_object(
                format!("track:{idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let (x1, y1) = from_board_pt_offset(item.a, offset);
        let (x2, y2) = from_board_pt_offset(item.b, offset);
        let mut rec = RecordBuilder::new("Track");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(&ni) = net_map.get(&item.net) {
            rec.int("NET", ni);
        }
        if item.plane_outline {
            rec.int("POLYGON", -2);
        }
        rec.int("INDEXFORSAVE", track_ends.len());
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", item.locked);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        // Altium saves everything on its keep-out layer as a keep-out.
        let keepout = item.keepout.or_else(|| (lname == "KEEPOUT").then_some(RESTRICT_ALL));
        if keepout.is_some() {
            rec.bool("KEEPOUT", true);
        }
        rec.int("UNIONINDEX", item.union);
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        if let Some(r) = keepout {
            rec.int("KEEPOUTRESTRICTIONS", r as usize);
        }
        rec.mil("X1", x1);
        rec.mil("Y1", y1);
        rec.mil("X2", x2);
        rec.mil("Y2", y2);
        rec.mil("WIDTH", item.width);
        rec.int("SUBPOLYINDEX", 0);
        rec.finish(&mut out);
        report.exported_objects += 1;
        track_ends.push((item.a, item.b));
    }

    // 7b. Linear dimensions, as Altium's ASCII `Embedded` dimension records. Altium draws
    // their lines, arrows and text itself.
    write_dimensions(board, offset, &track_ends, &arc_refs, &mut out, &mut report);

    // Copper texts as Altium draws them, for the pours to clear.
    let text_boxes: Vec<(LayerId, Vec<Point>)> = texts
        .iter()
        .filter(|t| t.layer.is_copper())
        .map(|t| (t.layer, altium_text_clear_box(t)))
        .collect();

    // 8. Texts
    for (idx, txt) in texts.into_iter().enumerate() {
        let Some(lname) = board_layer_to_altium_name(board, txt.layer) else {
            report.drop_object(
                format!("text:{}", txt.uuid),
                format!("unmapped layer {}", txt.layer.name()),
            );
            continue;
        };
        let (tx, ty) = from_board_pt_offset(txt.at, offset);
        let height = altium_text_height(&txt);
        let (u0, u1, v0, v1) = altium_stroke_text_extent(&txt.text, height, altium_text_width(&txt));
        let (x1, y1, x2, y2) = (tx + u0, ty + v0, tx + u1, ty + v1);

        let mut rec = RecordBuilder::new("Text");
        if let Some(ci) = txt.comp {
            rec.int("COMPONENT", ci);
        }
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", union_of(&txt.uuid));
        rec.mil("X1", x1);
        rec.mil("Y1", y1);
        rec.mil("X2", x2);
        rec.mil("Y2", y2);
        rec.angle("ROTATION", txt.angle);
        rec.mil("X", tx);
        rec.mil("Y", ty);
        rec.mil("HEIGHT", height);
        rec.kv("FONT", "DEFAULT");
        rec.bool("MIRROR", txt.mirrored);
        rec.kv("TEXT", &txt.text);
        rec.mil("WIDTH", altium_text_width(&txt));
        rec.bool("USETTFONTS", false);
        rec.bool("BOLD", txt.bold);
        rec.bool("ITALIC", txt.italic);
        rec.bool("INVERTED", false);
        rec.kv("FONTNAME", "Arial");
        rec.mil("TEXTBORDERMARGIN", 0);
        rec.mil("INVERTEDTTTEXTBORDER", 0);
        rec.bool("USEINVERTEDRECTANGLE", false);
        rec.int("TEXTKIND", 0);
        rec.bool("ADVANCESNAPPING", false);
        match txt.role {
            TextRole::Designator => rec.kv("DESIGNATOR", "True"),
            TextRole::Comment => rec.kv("COMMENT", "True"),
            TextRole::Normal => {}
        }
        rec.finish(&mut out);
        report.exported_objects += 1;
    }

    // 9. Fills. Copper zones imported from Altium Fills go back as Fills too.
    for zone in &board.zones {
        if is_fill_zone(board, zone)
            && let Some(lid) = copper_layers_in_set(board, &zone.layers).first().copied()
            && let Some(outline) = zone.outline.first()
            && let Some((p1, p2, rotation)) = fill_geometry(outline)
        {
            fills.push(FillItem {
                comp: None,
                net: zone.net,
                layer: lid,
                shape: FillShape::Rect {
                    p1,
                    p2,
                    rotation,
                    outline: outline.clone(),
                },
                uuid: zone.uuid.clone(),
            });
        }
    }
    let mut graphic_regions: Vec<GraphicRegion> = fp_cutouts;
    let mut fill_idx = 0usize;
    for item in fills {
        let Some(lname) = board_layer_to_altium_name(board, item.layer) else {
            report.drop_object(
                format!("fill:{fill_idx}"),
                format!("unmapped layer {}", item.layer.name()),
            );
            continue;
        };
        let net_idx = net_map.get(&item.net).copied();
        // A graphic imported from an Altium Region goes back as a Region even when it is a
        // rectangle.
        let from_region = board
            .vars
            .user
            .contains_key(&format!("{ALTIUM_REGION_GRAPHIC_PREFIX}{}", item.uuid));
        let (p1, p2, rotation) = match item.shape {
            FillShape::Rect {
                p1, p2, rotation, ..
            } if !from_region => (p1, p2, rotation),
            FillShape::Rect { outline: pts, .. } | FillShape::Region(pts) => {
                graphic_regions.push(GraphicRegion {
                    comp: item.comp,
                    net_idx,
                    layer_name: lname.to_owned(),
                    pts,
                    circle: None,
                    cutout: false,
                    union: union_of(&item.uuid),
                });
                continue;
            }
            FillShape::Circle { center, radius } => {
                graphic_regions.push(GraphicRegion {
                    comp: item.comp,
                    net_idx,
                    layer_name: lname.to_owned(),
                    pts: Vec::new(),
                    circle: Some((center, radius)),
                    cutout: false,
                    union: union_of(&item.uuid),
                });
                continue;
            }
        };
        let (x1, y1) = from_board_pt_offset(p1, offset);
        let (x2, y2) = from_board_pt_offset(p2, offset);
        let mut rec = RecordBuilder::new("Fill");
        if let Some(ci) = item.comp {
            rec.int("COMPONENT", ci);
        }
        if let Some(ni) = net_idx {
            rec.int("NET", ni);
        }
        rec.int("INDEXFORSAVE", fill_idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", union_of(&item.uuid));
        rec.kv("SOLDERMASKEXPANSIONMODE", "None");
        rec.kv("PASTEMASKEXPANSIONMODE", "None");
        rec.mil("X1", x1.min(x2));
        rec.mil("Y1", y1.min(y2));
        rec.mil("X2", x1.max(x2));
        rec.mil("Y2", y1.max(y2));
        rec.angle("ROTATION", rotation);
        rec.finish(&mut out);
        report.exported_objects += 1;
        fill_idx += 1;
    }

    // 10. Polygons, poured Regions, keep-out Regions, and board cutout Regions.
    write_zones_and_cutouts(
        board,
        offset,
        &net_map,
        graphic_regions,
        cutout_regions,
        &text_boxes,
        &unions,
        &mut out,
        &mut report,
    );

    // 11. The kept 3D bodies (last, as Altium writes them).
    identity::write_bodies(board, &fp_to_comp_idx, offset, &mut out, &mut report);

    Ok((out, report))
}

#[derive(Clone)]
struct OutlineVertex {
    pt: Point,
    /// `(center, radius, start_deg, end_deg)` when this edge is an arc (`KIND=1`).
    arc: Option<(Point, Nm, f64, f64)>,
}

fn write_board_records(
    board: &Board,
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) -> Vec<Vec<Point>> {
    // Board record 0: header, origin, and main board outline (with KIND=0 lines and KIND=1 arcs).
    let mut rec = RecordBuilder::new("Board");
    rec.bool("SELECTION", false);
    rec.kv("LAYER", "UNKNOWN");
    rec.bool("LOCKED", false);
    rec.bool("POLYGONOUTLINE", false);
    rec.bool("USERROUTED", true);
    rec.int("UNIONINDEX", 0);
    rec.kv("KIND", "Protel_Advanced_PCB");
    rec.kv("VERSION", "5.01");

    let (ox, oy) = from_board_pt_offset(board.origins.aux, offset);
    rec.mil("ORIGINX", ox);
    rec.mil("ORIGINY", oy);

    // Preserve non-geometry Altium board metadata (REQ_LIB_191), or assign a stable ID for native boards.
    let mut board_meta: Vec<(&str, &str)> = board
        .vars
        .user
        .iter()
        .filter_map(|(k, v)| {
            let key = k.strip_prefix("altium:board.")?;
            let skip = matches!(
                key,
                "RECORD"
                    | "KIND"
                    | "VERSION"
                    | "ORIGINX"
                    | "ORIGINY"
                    | "SELECTION"
                    | "LAYER"
                    | "LOCKED"
                    | "POLYGONOUTLINE"
                    | "USERROUTED"
                    | "UNIONINDEX"
            ) || is_plane_net_key(key)
                || key.starts_with("VX")
                || key.starts_with("VY")
                || key.starts_with("CX")
                || key.starts_with("CY")
                || key.starts_with("SA")
                || key.starts_with("EA")
                || key.starts_with("V9_")
                || key.starts_with("LAYER")
                || (key.starts_with('R') && key[1..].bytes().all(|b| b.is_ascii_digit()));
            if skip || v.is_empty() {
                None
            } else {
                Some((key, v.as_str()))
            }
        })
        .collect();
    board_meta.sort_by_key(|(k, _)| *k);
    let has_board_altium = board
        .vars
        .user
        .keys()
        .any(|k| k.starts_with("altium:board."));
    for (k, v) in &board_meta {
        rec.kv(k, v);
    }
    // The net of each internal plane, from the board's planes as they are now.
    for (n, net) in plane_net_names(board) {
        rec.kv(&format!("PLANE{n}NETNAME"), &net);
    }
    if !has_board_altium {
        let uid = deterministic_altium_unique_id(&format!("board:{}", board.vars.title));
        rec.kv("UNIQUEID", &uid);
    }

    let (mut main_outline, cutouts) = extract_board_outlines(board, report);
    // Altium stores the board outline as a closed vertex list: the last entry repeats the
    // first. Without it Altium drops the last real vertex (a rectangle loads as a triangle).
    // The repeat is a plain vertex: given the first vertex's arc data, Altium draws that arc
    // edge twice.
    if let Some(first) = main_outline.first().cloned() {
        main_outline.push(OutlineVertex { arc: None, ..first });
    }
    for (i, v) in main_outline.iter().enumerate() {
        let (vx, vy) = from_board_pt_offset(v.pt, offset);
        if let Some((center, radius, sa, ea)) = v.arc {
            // Note: `arc_from_three_points` normalises `(sa, ea)` to a CCW (Y-up) sweep,
            // whereas the edge chainer sets `v.pt` (`VX`/`VY`) to whichever endpoint the
            // traversal entered from (which may be the `ea` point when traversed CW).
            // Altium `KIND=1` stores CCW `(SA, EA)` alongside the chained `(VX, VY)` vertex.
            let (cx, cy) = from_board_pt_offset(center, offset);
            rec.int(&format!("KIND{i}"), 1);
            rec.mil(&format!("VX{i}"), vx);
            rec.mil(&format!("VY{i}"), vy);
            rec.mil(&format!("CX{i}"), cx);
            rec.mil(&format!("CY{i}"), cy);
            rec.angle(&format!("SA{i}"), sa);
            rec.angle(&format!("EA{i}"), ea);
            rec.mil(&format!("R{i}"), radius);
        } else {
            rec.int(&format!("KIND{i}"), 0);
            rec.mil(&format!("VX{i}"), vx);
            rec.mil(&format!("VY{i}"), vy);
            rec.mil(&format!("CX{i}"), 0);
            rec.mil(&format!("CY{i}"), 0);
            rec.angle(&format!("SA{i}"), 0.0);
            rec.angle(&format!("EA{i}"), 0.0);
            rec.mil(&format!("R{i}"), 0);
        }
    }
    rec.finish_continued(out);
    report.exported_objects += 1;

    // Board record parts 1 and 2: the V9 layer stack and the legacy LAYERn definitions.
    let stack = altium_stack_entries(board);
    write_v9_stack(&stack, out);
    write_legacy_layers(board, &stack, out);

    cutouts
}

/// `PLANE<n>NETNAME`, which the writer works out from the planes rather than copying.
fn is_plane_net_key(key: &str) -> bool {
    key.strip_prefix("PLANE")
        .and_then(|r| r.strip_suffix("NETNAME"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// One layer of the board stack as Altium describes it, top to bottom.
struct AltiumStackEntry {
    name: String,
    kind: StackKind,
    /// The ticad layer for copper, mask, overlay and paste entries.
    layer: Option<LayerId>,
    /// Altium V7/V9 layer ID (`V9_STACK_LAYERn_LAYERID`).
    v7_id: Option<u32>,
    thickness: Nm,
    /// 1 core, 2 prepreg, 3 solder mask.
    diel_type: u8,
    diel_const: f64,
    material: String,
    /// The pull-back of an internal plane.
    pullback: Option<Nm>,
}

/// Altium's V7 layer ID for the `n`-th dielectric layer of the stack (1-based).
const ALTIUM_DIELECTRIC_ID_BASE: u32 = 0x0104_0000;

/// Altium display name of a layer: the user's name when the board has one (an Altium import
/// keeps names such as `Top` or `Signal Layer 1`), else Altium's default name.
fn altium_layer_display_name(board: &Board, layer: LayerId) -> String {
    board
        .layers
        .iter()
        .find(|l| l.id == layer)
        .and_then(|l| l.user_name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| board_layer_display_name(board, layer))
}

/// Build the layer stack, top to bottom, from the board's physical stack, or for a board
/// without one, from its copper layers with dielectrics between them.
fn altium_stack_entries(board: &Board) -> Vec<AltiumStackEntry> {
    let mut entries = Vec::new();
    let mut diel_n = 0u32;
    let mut push_diel = |entries: &mut Vec<AltiumStackEntry>,
                         name: String,
                         thickness: Nm,
                         core: bool,
                         er: Option<f64>,
                         material: &str| {
        diel_n += 1;
        entries.push(AltiumStackEntry {
            name,
            kind: StackKind::Dielectric,
            layer: None,
            v7_id: Some(ALTIUM_DIELECTRIC_ID_BASE + diel_n),
            thickness,
            diel_type: if core { 1 } else { 2 },
            diel_const: er.unwrap_or(4.2),
            material: material.to_owned(),
            pullback: None,
        });
    };
    let side_layer = |name: &str, kind: StackKind| -> Option<LayerId> {
        let top = name.starts_with("F.") || name.to_ascii_lowercase().contains("top");
        match kind {
            StackKind::SolderMask => Some(if top { LayerId::F_MASK } else { LayerId::B_MASK }),
            StackKind::Paste => Some(if top { LayerId::F_PASTE } else { LayerId::B_PASTE }),
            StackKind::Silkscreen => Some(if top { LayerId::F_SILKS } else { LayerId::B_SILKS }),
            _ => None,
        }
    };

    if board.stack.layers.iter().any(|l| l.kind == StackKind::Copper) {
        for sl in &board.stack.layers {
            match sl.kind {
                StackKind::Copper => {
                    let layer = LayerId::from_name(&sl.name)
                        .or_else(|| board.layers.iter().find(|l| l.id.name() == sl.name).map(|l| l.id))
                        .filter(|l| l.is_copper());
                    let Some(layer) = layer else { continue };
                    entries.push(AltiumStackEntry {
                        name: altium_layer_display_name(board, layer),
                        kind: StackKind::Copper,
                        layer: Some(layer),
                        v7_id: board_layer_to_v7_id(board, layer),
                        thickness: sl.slab.thickness,
                        diel_type: 0,
                        diel_const: 0.0,
                        material: String::new(),
                        pullback: plane_number(board, layer).map(|_| plane_pullback(board, layer)),
                    });
                }
                StackKind::Dielectric => {
                    push_diel(
                        &mut entries,
                        sl.name.clone(),
                        sl.slab.thickness,
                        sl.sub_type.eq_ignore_ascii_case("core"),
                        sl.slab.epsilon_r,
                        &sl.slab.material,
                    );
                }
                StackKind::SolderMask | StackKind::Paste | StackKind::Silkscreen => {
                    let Some(layer) = side_layer(&sl.name, sl.kind) else { continue };
                    let mask = sl.kind == StackKind::SolderMask;
                    entries.push(AltiumStackEntry {
                        name: altium_layer_display_name(board, layer),
                        kind: sl.kind,
                        layer: Some(layer),
                        v7_id: board_layer_to_v7_id(board, layer),
                        thickness: if mask { sl.slab.thickness } else { 0 },
                        diel_type: if mask { 3 } else { 0 },
                        diel_const: if mask { sl.slab.epsilon_r.unwrap_or(3.5) } else { 0.0 },
                        material: if !mask {
                            String::new()
                        } else if sl.slab.material.is_empty() {
                            "Solder Resist".to_owned()
                        } else {
                            sl.slab.material.clone()
                        },
                        pullback: None,
                    });
                }
                _ => {}
            }
        }
        // Altium always lists paste and overlay layers; add any the ticad stack leaves out.
        for (layer, kind, top) in [
            (LayerId::F_PASTE, StackKind::Paste, true),
            (LayerId::F_SILKS, StackKind::Silkscreen, true),
            (LayerId::B_SILKS, StackKind::Silkscreen, false),
            (LayerId::B_PASTE, StackKind::Paste, false),
        ] {
            if entries.iter().any(|e| e.layer == Some(layer)) {
                continue;
            }
            let entry = AltiumStackEntry {
                name: altium_layer_display_name(board, layer),
                kind,
                layer: Some(layer),
                v7_id: board_layer_to_v7_id(board, layer),
                thickness: 0,
                diel_type: 0,
                diel_const: 0.0,
                material: String::new(),
                pullback: None,
            };
            if top {
                let at = usize::from(layer == LayerId::F_SILKS && entries.first().is_some_and(|e| e.layer == Some(LayerId::F_PASTE)));
                entries.insert(at, entry);
            } else if layer == LayerId::B_SILKS
                && let Some(at) = entries.iter().position(|e| e.layer == Some(LayerId::B_PASTE))
            {
                entries.insert(at, entry);
            } else {
                entries.push(entry);
            }
        }
        return entries;
    }

    // No physical stack: copper layers in order with 10 mil FR-4 dielectrics between them.
    let mut copper: Vec<LayerId> = board
        .layers
        .iter()
        .map(|l| l.id)
        .filter(|l| l.is_copper())
        .collect();
    for must in [LayerId::F_CU, LayerId::B_CU] {
        if !copper.contains(&must) {
            copper.push(must);
        }
    }
    copper.sort_by_key(|l| match *l {
        LayerId::F_CU => 0,
        LayerId::B_CU => u32::MAX,
        other => u32::from(other.0),
    });
    let fixed = |layer: LayerId, kind: StackKind| AltiumStackEntry {
        name: altium_layer_display_name(board, layer),
        kind,
        layer: Some(layer),
        v7_id: board_layer_to_v7_id(board, layer),
        thickness: if kind == StackKind::SolderMask { 10_160 } else { 0 },
        diel_type: if kind == StackKind::SolderMask { 3 } else { 0 },
        diel_const: if kind == StackKind::SolderMask { 3.5 } else { 0.0 },
        material: if kind == StackKind::SolderMask {
            "Solder Resist".to_owned()
        } else {
            String::new()
        },
        pullback: None,
    };
    entries.push(fixed(LayerId::F_PASTE, StackKind::Paste));
    entries.push(fixed(LayerId::F_SILKS, StackKind::Silkscreen));
    entries.push(fixed(LayerId::F_MASK, StackKind::SolderMask));
    for (i, &layer) in copper.iter().enumerate() {
        if i > 0 {
            push_diel(&mut entries, format!("Dielectric {i}"), 254_000, i % 2 == 1, Some(4.8), "FR-4");
        }
        entries.push(AltiumStackEntry {
            name: altium_layer_display_name(board, layer),
            kind: StackKind::Copper,
            layer: Some(layer),
            v7_id: board_layer_to_v7_id(board, layer),
            thickness: 35_560,
            diel_type: 0,
            diel_const: 0.0,
            material: String::new(),
            pullback: plane_number(board, layer).map(|_| plane_pullback(board, layer)),
        });
    }
    entries.push(fixed(LayerId::B_MASK, StackKind::SolderMask));
    entries.push(fixed(LayerId::B_SILKS, StackKind::Silkscreen));
    entries.push(fixed(LayerId::B_PASTE, StackKind::Paste));
    entries
}

/// Write the V9 layer stack Board part, with the keys Altium Designer 20 itself writes. Altium
/// ignores a stack whose layers lack the per-sub-stack `CONTEXT` keys or whose dielectrics have
/// no `LAYERID`, and falls back to a single "Top Layer".
fn write_v9_stack(stack: &[AltiumStackEntry], out: &mut Vec<u8>) {
    let mut rec = RecordBuilder::new("Board");
    let master_id = deterministic_guid("masterstack");
    let sub_id = deterministic_guid("substack0");
    rec.int("V9_MASTERSTACK_STYLE", 0);
    rec.kv("V9_MASTERSTACK_ID", &master_id);
    rec.kv("V9_MASTERSTACK_NAME", "Master layer stack");
    rec.bool("V9_MASTERSTACK_SHOWTOPDIELECTRIC", false);
    rec.bool("V9_MASTERSTACK_SHOWBOTTOMDIELECTRIC", false);
    rec.bool("V9_MASTERSTACK_ISFLEX", false);
    rec.kv("V9_SUBSTACK0_ID", &sub_id);
    rec.kv("V9_SUBSTACK0_NAME", "Board Layer Stack");
    rec.bool("V9_SUBSTACK0_SHOWTOPDIELECTRIC", false);
    rec.bool("V9_SUBSTACK0_SHOWBOTTOMDIELECTRIC", false);
    rec.bool("V9_SUBSTACK0_ISFLEX", false);
    rec.bool("V9_SUBSTACK0_SERVICE", false);
    rec.bool("V9_SUBSTACK0_USEDBYPRIMS", false);
    rec.int("V9_SUBSTACK0_TYPE", 1);
    let last_copper = stack.iter().rposition(|e| e.kind == StackKind::Copper);
    let first_copper = stack.iter().position(|e| e.kind == StackKind::Copper);
    for (i, e) in stack.iter().enumerate() {
        let p = format!("V9_STACK_LAYER{i}");
        rec.int(&format!("{p}_{sub_id}CONTEXT"), 0);
        rec.bool(&format!("{p}_{sub_id}USEDBYPRIMS"), false);
        rec.kv(
            &format!("{p}_ID"),
            &deterministic_guid(&format!("v9_layer_{i}_{}", e.name)),
        );
        rec.kv(&format!("{p}_NAME"), &e.name);
        if let Some(id) = e.v7_id {
            rec.int(&format!("{p}_LAYERID"), id);
        }
        rec.bool(&format!("{p}_USEDBYPRIMS"), e.kind == StackKind::Copper);
        match e.kind {
            StackKind::Copper if e.pullback.is_some() => {
                rec.mil(&format!("{p}_COPTHICK"), e.thickness);
                rec.mil(&format!("{p}_PULLBACKDISTANCE"), e.pullback.unwrap_or_default());
            }
            StackKind::Copper => {
                rec.mil(&format!("{p}_COPTHICK"), e.thickness);
                let placement = if Some(i) == first_copper {
                    1
                } else if Some(i) == last_copper {
                    2
                } else {
                    0
                };
                rec.int(&format!("{p}_COMPONENTPLACEMENT"), placement);
            }
            StackKind::Dielectric | StackKind::SolderMask => {
                rec.int(&format!("{p}_DIELTYPE"), e.diel_type);
                rec.kv(&format!("{p}_DIELCONST"), &format!("{:.3}", e.diel_const));
                rec.mil(&format!("{p}_DIELHEIGHT"), e.thickness);
                rec.kv(&format!("{p}_DIELMATERIAL"), &e.material);
                if e.kind == StackKind::SolderMask {
                    rec.mil(&format!("{p}_COVERLAY_EXPANSION"), 0);
                }
            }
            _ => {}
        }
    }
    rec.finish_continued(out);
}

/// Write the legacy (pre-V9) `LAYERn*` Board part: the copper chain with `PREV`/`NEXT` links
/// and the dielectric below each copper layer, plus the names of mask, overlay and paste layers.
fn write_legacy_layers(board: &Board, stack: &[AltiumStackEntry], out: &mut Vec<u8>) {
    let mut rec = RecordBuilder::new("Board");
    let copper: Vec<(usize, LayerId)> = stack
        .iter()
        .enumerate()
        .filter_map(|(i, e)| (e.kind == StackKind::Copper).then_some((i, e.layer?)))
        .filter(|(_, l)| board_layer_to_legacy_number(board, *l).is_some())
        .collect();
    for (ci, &(si, layer)) in copper.iter().enumerate() {
        let Some(num) = board_layer_to_legacy_number(board, layer) else { continue };
        let prev = ci
            .checked_sub(1)
            .and_then(|p| board_layer_to_legacy_number(board, copper[p].1))
            .unwrap_or(0);
        let next = copper
            .get(ci + 1)
            .and_then(|n| board_layer_to_legacy_number(board, n.1))
            .unwrap_or(0);
        let e = &stack[si];
        rec.kv(&format!("LAYER{num}NAME"), &e.name);
        rec.int(&format!("LAYER{num}PREV"), prev);
        rec.int(&format!("LAYER{num}NEXT"), next);
        rec.bool(&format!("LAYER{num}MECHENABLED"), false);
        rec.mil(&format!("LAYER{num}COPTHICK"), e.thickness);
        // The dielectric below this copper layer (none below the bottom layer).
        let below = copper.get(ci + 1).and_then(|&(next_si, _)| {
            stack[si + 1..next_si]
                .iter()
                .find(|d| d.kind == StackKind::Dielectric)
        });
        if let Some(d) = below {
            rec.int(&format!("LAYER{num}DIELTYPE"), d.diel_type);
            rec.kv(&format!("LAYER{num}DIELCONST"), &format!("{:.3}", d.diel_const));
            rec.mil(&format!("LAYER{num}DIELHEIGHT"), d.thickness);
            rec.kv(&format!("LAYER{num}DIELMATERIAL"), &d.material);
        }
    }
    for layer in [
        LayerId::F_SILKS,
        LayerId::B_SILKS,
        LayerId::F_PASTE,
        LayerId::B_PASTE,
        LayerId::F_MASK,
        LayerId::B_MASK,
    ] {
        let Some(num) = board_layer_to_legacy_number(board, layer) else { continue };
        let name = stack
            .iter()
            .find(|e| e.layer == Some(layer))
            .map(|e| e.name.clone())
            .unwrap_or_else(|| altium_layer_display_name(board, layer));
        rec.kv(&format!("LAYER{num}NAME"), &name);
        rec.bool(&format!("LAYER{num}MECHENABLED"), false);
    }
    write_mechanical_layer_names(board, &mut rec);
    for (layer, key) in [(LayerId::F_MASK, "TOP"), (LayerId::B_MASK, "BOTTOM")] {
        if let Some(m) = stack.iter().find(|e| e.layer == Some(layer)) {
            rec.int(&format!("{key}TYPE"), 3);
            rec.kv(&format!("{key}CONST"), &format!("{:.3}", m.diel_const));
            rec.mil(&format!("{key}HEIGHT"), m.thickness);
            rec.kv(&format!("{key}MATERIAL"), &m.material);
        }
    }
    rec.finish(out);
}

/// Name and enable the mechanical layers the board's non-copper layers go to: `LAYER{56+N}`
/// keys for layers 1 to 16 and the V7 layer list (`LAYERV7_k`) above that. A layer is named
/// by its user name; failing that, a board imported from Altium keeps Altium's default name and
/// any other board names it after the ticad layer ("F.Fab"), so it can be told apart in Altium.
fn write_mechanical_layer_names(board: &Board, rec: &mut RecordBuilder) {
    const V7_MECHANICAL_BASE: u32 = 0x0102_0000;
    let from_altium = board.vars.user.keys().any(|k| k.starts_with("altium:"));
    let mut named: Vec<u32> = Vec::new();
    let mut v7 = 0u32;
    for def in &board.layers {
        if def.id.is_copper() {
            continue;
        }
        let Some(n) = board_layer_to_altium_name(board, def.id)
            .and_then(|a| a.strip_prefix("MECHANICAL"))
            .and_then(|r| r.parse::<u32>().ok())
        else {
            continue;
        };
        if named.contains(&n) {
            continue;
        }
        named.push(n);
        let name = def
            .user_name
            .clone()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| if from_altium { format!("Mechanical {n}") } else { def.id.name() });
        if n <= 16 {
            rec.kv(&format!("LAYER{}NAME", 56 + n), &name);
            rec.bool(&format!("LAYER{}MECHENABLED", 56 + n), true);
        } else {
            rec.int(&format!("LAYERV7_{v7}LAYERID"), i64::from(V7_MECHANICAL_BASE + n));
            rec.kv(&format!("LAYERV7_{v7}NAME"), &name);
            rec.bool(&format!("LAYERV7_{v7}MECHENABLED"), true);
            v7 += 1;
        }
    }
}

/// A via's solder mask: tented sides, and the board's via mask expansion as imported from
/// Altium ([`ALTIUM_VIA_MASK`]), or the solder mask rule's.
fn write_via_mask(board: &Board, via: &ticad_model::Via, rec: &mut RecordBuilder) {
    let p = via.padstack.protection;
    let tented = |s: Option<ticad_model::padstack::SideProtection>| s.is_some_and(|s| !s.open);
    match board.vars.user.get(ALTIUM_VIA_MASK).map(|v| v.split('|').collect::<Vec<_>>()).as_deref() {
        Some(["Manual", expansion, from_hole]) => {
            rec.kv("SOLDERMASKEXPANSIONMODE", "Manual");
            rec.kv("SOLDERMASKEXPANSION_MANUAL", expansion);
            rec.int("CSEV", 2);
            rec.kv("CSE", expansion);
            if *from_hole == "TRUE" {
                rec.bool("SOLDERMASKEXPANSIONFROMHOLEEDGE", true);
            }
        }
        _ => rec.kv("SOLDERMASKEXPANSIONMODE", "Rule"),
    }
    if tented(p.top) {
        rec.bool("TENTINGTOP", true);
    }
    if tented(p.bottom) {
        rec.bool("TENTINGBOTTOM", true);
    }
}

fn points_close(a: Point, b: Point, tol: Nm) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol
}

fn loop_bbox_area(verts: &[OutlineVertex]) -> i128 {
    if verts.is_empty() {
        return 0;
    }
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for v in verts {
        min_x = min_x.min(v.pt.x);
        max_x = max_x.max(v.pt.x);
        min_y = min_y.min(v.pt.y);
        max_y = max_y.max(v.pt.y);
        if let Some((c, r, _, _)) = v.arc {
            min_x = min_x.min(c.x.saturating_sub(r));
            max_x = max_x.max(c.x.saturating_add(r));
            min_y = min_y.min(c.y.saturating_sub(r));
            max_y = max_y.max(c.y.saturating_add(r));
        }
    }
    (max_x as i128 - min_x as i128).saturating_mul(max_y as i128 - min_y as i128)
}

fn linearize_loop_for_cutout(
    verts: &[OutlineVertex],
    report: &mut ExportReport,
    idx: usize,
) -> Vec<Point> {
    let mut pts = Vec::with_capacity(verts.len());
    let mut had_arc = false;
    for v in verts {
        pts.push(v.pt);
        if let Some((center, radius, sa_deg, ea_deg)) = v.arc {
            had_arc = true;
            let sa_rad = sa_deg.to_radians();
            let ea_rad = ea_deg.to_radians();
            let sa_x = center.x as f64 + radius as f64 * sa_rad.cos();
            let sa_y = center.y as f64 - radius as f64 * sa_rad.sin();
            let ea_x = center.x as f64 + radius as f64 * ea_rad.cos();
            let ea_y = center.y as f64 - radius as f64 * ea_rad.sin();
            let d_sa = (v.pt.x as f64 - sa_x).hypot(v.pt.y as f64 - sa_y);
            let d_ea = (v.pt.x as f64 - ea_x).hypot(v.pt.y as f64 - ea_y);
            let reverse = d_ea < d_sa;

            let sweep = (ea_deg - sa_deg).rem_euclid(360.0);
            let sweep = if sweep < 1e-6 { 360.0 } else { sweep };
            let steps = 16usize;
            for s in 1..steps {
                let frac = (s as f64) / (steps as f64);
                let deg = if reverse {
                    ea_deg - sweep * frac
                } else {
                    sa_deg + sweep * frac
                };
                let ang = deg.to_radians();
                let ax = center.x + (radius as f64 * ang.cos()).round() as Nm;
                let ay = center.y - (radius as f64 * ang.sin()).round() as Nm;
                pts.push(Point::new(ax, ay));
            }
        }
    }
    if had_arc {
        report.approx_object(
            format!("edge_cuts_cutout:{idx}"),
            "arc in Edge.Cuts cutout linearized into polygon vertices",
        );
    }
    pts
}

fn extract_board_outlines(
    board: &Board,
    report: &mut ExportReport,
) -> (Vec<OutlineVertex>, Vec<Vec<Point>>) {
    struct EdgeCandidate {
        gfx_idx: usize,
        a: Point,
        b: Point,
        arc: Option<(Point, Nm, f64, f64)>,
    }

    let mut consumed = vec![false; board.graphics.len()];
    let mut loops: Vec<Vec<OutlineVertex>> = Vec::new();
    let mut edges: Vec<EdgeCandidate> = Vec::new();

    for (gfx_idx, g) in board.graphics.iter().enumerate() {
        if g.layer != LayerId::EDGE_CUTS {
            continue;
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                edges.push(EdgeCandidate {
                    gfx_idx,
                    a: *a,
                    b: *b,
                    arc: None,
                });
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                if let Some((center, radius, sa, ea)) = arc_from_three_points(*start, *mid, *end) {
                    edges.push(EdgeCandidate {
                        gfx_idx,
                        a: *start,
                        b: *end,
                        arc: Some((center, radius, sa, ea)),
                    });
                } else {
                    edges.push(EdgeCandidate {
                        gfx_idx,
                        a: *start,
                        b: *end,
                        arc: None,
                    });
                    report.approx_object(
                        format!("edge_cuts_arc:{}", g.uuid),
                        "collinear Edge.Cuts arc exported as straight segment",
                    );
                }
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                consumed[gfx_idx] = true;
                loops.push(vec![
                    OutlineVertex { pt: *a, arc: None },
                    OutlineVertex {
                        pt: Point::new(b.x, a.y),
                        arc: None,
                    },
                    OutlineVertex { pt: *b, arc: None },
                    OutlineVertex {
                        pt: Point::new(a.x, b.y),
                        arc: None,
                    },
                ]);
            }
            GraphicGeom::Poly(pts) if pts.len() >= 3 => {
                consumed[gfx_idx] = true;
                let mut end = pts.len();
                if pts.first() == pts.last() {
                    end -= 1;
                }
                if end >= 3 {
                    loops.push(
                        pts[..end]
                            .iter()
                            .map(|&pt| OutlineVertex { pt, arc: None })
                            .collect(),
                    );
                }
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) if *radius > 0 => {
                consumed[gfx_idx] = true;
                let p_right = Point::new(center.x.saturating_add(*radius), center.y);
                let p_left = Point::new(center.x.saturating_sub(*radius), center.y);
                loops.push(vec![
                    OutlineVertex {
                        pt: p_right,
                        arc: Some((*center, *radius, 0.0, 180.0)),
                    },
                    OutlineVertex {
                        pt: p_left,
                        arc: Some((*center, *radius, 180.0, 360.0)),
                    },
                ]);
            }
            _ => {}
        }
    }

    // Chain segment/arc edges into as many closed loops as possible.
    let mut edge_used = vec![false; edges.len()];
    for start_idx in 0..edges.len() {
        if edge_used[start_idx] {
            continue;
        }
        let mut chain_indices = vec![start_idx];
        let mut chain_verts = vec![OutlineVertex {
            pt: edges[start_idx].a,
            arc: edges[start_idx].arc,
        }];
        let start_pt = edges[start_idx].a;
        let mut cur = edges[start_idx].b;
        edge_used[start_idx] = true;

        let mut closed = false;
        loop {
            if points_close(cur, start_pt, 1_000) && chain_verts.len() >= 2 {
                closed = true;
                break;
            }
            // Prefer exact match first, then 1 um tolerance.
            let mut found = None;
            for tol in [0, 1_000] {
                for (i, e) in edges.iter().enumerate() {
                    if edge_used[i] {
                        continue;
                    }
                    if points_close(e.a, cur, tol) {
                        found = Some((i, e.a, e.b, e.arc));
                        break;
                    } else if points_close(e.b, cur, tol) {
                        found = Some((i, e.b, e.a, e.arc));
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            match found {
                Some((i, pt_start, pt_next, arc)) => {
                    edge_used[i] = true;
                    chain_indices.push(i);
                    chain_verts.push(OutlineVertex { pt: pt_start, arc });
                    cur = pt_next;
                }
                None => break,
            }
        }

        if closed {
            for ei in chain_indices {
                consumed[edges[ei].gfx_idx] = true;
            }
            loops.push(chain_verts);
        } else {
            // Release edges so they are not falsely marked used, and leave consumed=false to report.
            for ei in chain_indices {
                edge_used[ei] = false;
            }
        }
    }

    // Report every Edge.Cuts graphic that was not written as part of an outline or cutout.
    for (gfx_idx, g) in board.graphics.iter().enumerate() {
        if g.layer == LayerId::EDGE_CUTS && !consumed[gfx_idx] {
            report.drop_object(
                format!("edge_cuts:{}", g.uuid),
                "Edge.Cuts graphic is not part of a closed outline or cutout",
            );
        }
    }

    if loops.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // Largest bounding-box area loop is the main board outline; others are cutouts.
    let main_idx = loops
        .iter()
        .enumerate()
        .max_by_key(|(_, l)| loop_bbox_area(l))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let main_outline = loops.swap_remove(main_idx);
    let cutouts = loops
        .iter()
        .enumerate()
        .map(|(i, l)| linearize_loop_for_cutout(l, report, i))
        .filter(|pts| pts.len() >= 3)
        .collect();

    (main_outline, cutouts)
}

fn write_component_record(
    fp: &Footprint,
    comp_idx: usize,
    offset: (Nm, Nm),
    drop_identity: bool,
    out: &mut Vec<u8>,
) {
    let (x, y) = from_board_pt_offset(fp.pos, offset);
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
    // The other kept Component keys (CHANNELOFFSET, FOOTPRINTDESCRIPTION, ...).
    for (k, v) in identity::component_extras(fp) {
        if !k.eq_ignore_ascii_case("SOURCEDESIGNATOR") {
            rec.kv(&k, &v);
        }
    }

    // An imported component keeps its UNIQUEID (some have none); a new one, or a copy whose
    // identity is not written, gets a fresh one.
    let is_imported =
        fp.lib_id.starts_with("altium:") || fp.fields.iter().any(|f| f.name.starts_with("altium:"));
    let needs_uid = drop_identity || !is_imported;
    let mut altium_identities: Vec<(&str, &str)> = fp
        .fields
        .iter()
        .filter(|_| !drop_identity)
        .filter_map(|f| {
            let key = f.name.strip_prefix("altium:")?;
            if (key == "UNIQUEID" || key.starts_with("SOURCE")) && !f.text.is_empty() {
                Some((key, f.text.as_str()))
            } else {
                None
            }
        })
        .collect();
    altium_identities.sort_by_key(|(k, _)| *k);

    let has_source_desig = altium_identities
        .iter()
        .any(|(k, _)| *k == "SOURCEDESIGNATOR");
    if !has_source_desig {
        rec.kv("SOURCEDESIGNATOR", &fp.reference);
    }
    for (k, v) in &altium_identities {
        rec.kv(k, v);
    }
    if needs_uid {
        let uid = deterministic_altium_unique_id(&format!("comp:{}", fp.uuid));
        rec.kv("UNIQUEID", &uid);
    }

    if !fp.value.is_empty() {
        rec.kv("COMMENT", &fp.value);
    }
    rec.finish(out);
}

/// The Altium layer of a pad without a hole: its copper layer, top first; otherwise the
/// non-mask, non-paste layer it is on, such as an overlay (Altium pads drawn on silkscreen).
fn pad_layer_name(board: &Board, fp: &Footprint, pad: &Pad, report: &mut ExportReport) -> &'static str {
    let mask_or_paste = [LayerId::F_MASK, LayerId::B_MASK, LayerId::F_PASTE, LayerId::B_PASTE];
    let layer = [LayerId::F_CU, LayerId::B_CU]
        .into_iter()
        .find(|&l| pad.layers.contains(l))
        .or_else(|| pad.layers.iter().find(|l| l.is_copper()))
        .or_else(|| pad.layers.iter().find(|l| !mask_or_paste.contains(l)))
        // A pad with only paste or mask layers (an Altium TOPPASTE pad, say) stays on that layer.
        .or_else(|| mask_or_paste.into_iter().find(|&l| pad.layers.contains(l)));
    match layer {
        Some(l) => board_layer_to_altium_name(board, l).unwrap_or_else(|| {
            report.approx_object(
                format!("pad:{}.{}", fp.reference, pad.number),
                format!("pad on unmapped layer {}, written on TOP", l.name()),
            );
            "TOP"
        }),
        None => "TOP",
    }
}

#[allow(clippy::too_many_arguments)]
fn write_pad_record(
    board: &Board,
    fp: &Footprint,
    pad: &Pad,
    comp_idx: Option<usize>,
    pad_idx: usize,
    offset: (Nm, Nm),
    net_map: &HashMap<NetId, usize>,
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let (px, py) = from_board_pt_offset(pad.pos, offset);
    let is_thru = matches!(pad.kind, PadKind::ThruHole | PadKind::NpThruHole)
        || pad.drill.is_some();
    let layer_name = if is_thru {
        "MULTILAYER"
    } else {
        pad_layer_name(board, fp, pad, report)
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

    let (hole_size, hole_width, is_slot, hole_rotation) = match &pad.drill {
        Some(d) if d.size.0 != d.size.1 => {
            let rot = if d.size.1 > d.size.0 { 90.0 } else { 0.0 };
            (d.size.0.min(d.size.1), d.size.0.max(d.size.1), true, rot)
        }
        Some(d) => (d.size.0, 0, false, 0.0),
        None => (0, 0, false, 0.0),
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

    // Altium takes a manual expansion from CPE/CSE (with CPEV/CSEV = 2); the *_MANUAL keys
    // alone are not enough for it.
    if paste_manual {
        rec.int("CPEV", 2);
    }
    if mask_manual {
        rec.int("CSEV", 2);
    }
    if paste_manual {
        rec.mil("CPE", mp.paste_margin);
    }
    if mask_manual {
        rec.mil("CSE", mp.mask_margin);
    }
    rec.int("PADMODE", 0);
    rec.int("DRILLTYPE", 0);
    rec.int("HOLETYPE", if is_slot { 2 } else { 0 });
    rec.mil("HOLEWIDTH", hole_width);
    rec.angle("HOLEROTATION", hole_rotation);
    rec.finish(out);
}

fn field_to_text_data(
    fp: &Footprint,
    comp_idx: usize,
    field_name: &str,
    fallback_text: &str,
    role: TextRole,
    default_layer: LayerId,
) -> TextData {
    if let Some(f) = fp.field(field_name) {
        TextData {
            comp: Some(comp_idx),
            role,
            uuid: format!("{}:{field_name}", fp.uuid),
            text: if f.text.is_empty() {
                fallback_text.to_owned()
            } else {
                f.text.clone()
            },
            at: fp.pos + f.position.rotated(fp.angle),
            angle: f.style.angle,
            layer: f.layer,
            size: f.size,
            thickness: f.style.thickness,
            mirrored: f.style.mirror,
            bold: f.style.bold,
            italic: f.style.italic,
        }
    } else {
        TextData {
            comp: Some(comp_idx),
            role,
            uuid: format!("{}:{field_name}", fp.uuid),
            text: fallback_text.to_owned(),
            at: fp.pos,
            angle: fp.angle,
            layer: default_layer,
            size: (1_000_000, 1_000_000),
            thickness: 150_000,
            mirrored: fp.layer == LayerId::B_CU,
            bold: false,
            italic: false,
        }
    }
}

/// The layers of `fp`'s visible, empty Reference and Value fields, whose texts are not
/// exported. A legacy footprint (`fp_text reference/value`, no field entries) records neither
/// layer nor visibility, so its empty texts are kept rather than guessed at.
fn empty_field_layers(fp: &Footprint) -> Vec<LayerId> {
    [("Reference", &fp.reference), ("Value", &fp.value)]
        .into_iter()
        .filter(|(_, text)| text.is_empty())
        .filter_map(|(name, _)| {
            let f = fp.fields.iter().find(|f| f.name == name)?;
            (f.visible && f.text.is_empty()).then_some(f.layer)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn collect_graphic(
    g: &Graphic,
    comp: Option<usize>,
    fp: &Footprint,
    found_designator: &mut bool,
    found_comment: &mut bool,
    arcs: &mut Vec<ArcItem>,
    tracks: &mut Vec<TrackItem>,
    fills: &mut Vec<FillItem>,
    texts: &mut Vec<TextData>,
    report: &mut ExportReport,
) {
    if let GraphicGeom::Text { item, .. } = &g.geom {
        let role = if !*found_designator && !fp.reference.is_empty() && item.text == fp.reference {
            *found_designator = true;
            TextRole::Designator
        } else if !*found_comment && !fp.value.is_empty() && item.text == fp.value {
            *found_comment = true;
            TextRole::Comment
        } else {
            TextRole::Normal
        };
        texts.push(TextData {
            comp,
            role,
            uuid: item.uuid.clone(),
            text: item.text.clone(),
            at: item.at,
            angle: item.angle,
            layer: item.layer,
            size: item.size,
            thickness: item.thickness,
            mirrored: item.style.mirrored,
            bold: item.style.bold,
            italic: item.style.italic,
        });
        return;
    }
    collect_non_text_graphic(g, comp, 0, arcs, tracks, fills, report);
}

fn collect_board_graphic(
    g: &Graphic,
    union: u32,
    arcs: &mut Vec<ArcItem>,
    tracks: &mut Vec<TrackItem>,
    fills: &mut Vec<FillItem>,
    texts: &mut Vec<TextData>,
    report: &mut ExportReport,
) {
    if let GraphicGeom::Text { item, .. } = &g.geom {
        texts.push(TextData {
            comp: None,
            role: TextRole::Normal,
            uuid: item.uuid.clone(),
            text: item.text.clone(),
            at: item.at,
            angle: item.angle,
            layer: item.layer,
            size: item.size,
            thickness: item.thickness,
            mirrored: item.style.mirrored,
            bold: item.style.bold,
            italic: item.style.italic,
        });
        return;
    }
    collect_non_text_graphic(g, None, union, arcs, tracks, fills, report);
}

fn collect_non_text_graphic(
    g: &Graphic,
    comp: Option<usize>,
    union: u32,
    arcs: &mut Vec<ArcItem>,
    tracks: &mut Vec<TrackItem>,
    fills: &mut Vec<FillItem>,
    report: &mut ExportReport,
) {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            tracks.push(TrackItem {
                keepout: None,
                plane_outline: false,
                union,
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
                    keepout: None,
                    plane_outline: false,
                    union,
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
                    keepout: None,
                    plane_outline: false,
                    union,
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
        GraphicGeom::Simple(Shape::Circle { center, radius }) if g.filled => {
            fills.push(FillItem {
                comp,
                net: g.net,
                layer: g.layer,
                shape: FillShape::Circle {
                    center: *center,
                    radius: *radius,
                },
                uuid: g.uuid.clone(),
            });
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            arcs.push(ArcItem {
                keepout: None,
                plane_outline: false,
                union,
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
                    shape: FillShape::Rect {
                        p1: *a,
                        p2: *b,
                        rotation: 0.0,
                        outline: vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)],
                    },
                    uuid: g.uuid.clone(),
                });
            } else {
                let p1 = *a;
                let p2 = Point::new(b.x, a.y);
                let p3 = *b;
                let p4 = Point::new(a.x, b.y);
                for (u, v) in [(p1, p2), (p2, p3), (p3, p4), (p4, p1)] {
                    tracks.push(TrackItem {
                        keepout: None,
                        plane_outline: false,
                        union,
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
                let shape = match fill_geometry(pts) {
                    Some((p1, p2, rotation)) => FillShape::Rect {
                        p1,
                        p2,
                        rotation,
                        outline: pts.clone(),
                    },
                    None if pts.len() >= 3 => FillShape::Region(pts.clone()),
                    None => {
                        report.drop_object(
                            format!("poly:{}", g.uuid),
                            "filled polygon has fewer than 3 vertices",
                        );
                        return;
                    }
                };
                fills.push(FillItem {
                    comp,
                    net: g.net,
                    layer: g.layer,
                    shape,
                    uuid: g.uuid.clone(),
                });
            } else if pts.len() >= 2 {
                for w in pts.windows(2) {
                    tracks.push(TrackItem {
                        keepout: None,
                        plane_outline: false,
                        union,
                        comp,
                        net: g.net,
                        layer: g.layer,
                        locked: false,
                        width: g.width,
                        a: w[0],
                        b: w[1],
                    });
                }
                if pts.len() >= 3 && pts.first() != pts.last() {
                    tracks.push(TrackItem {
                        keepout: None,
                        plane_outline: false,
                        union,
                        comp,
                        net: g.net,
                        layer: g.layer,
                        locked: false,
                        width: g.width,
                        a: pts[pts.len() - 1],
                        b: pts[0],
                    });
                }
            }
        }
        GraphicGeom::Text { .. } => {}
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
pub(super) fn arc_from_three_points(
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

/// One Altium dimension reference: the primitive index, its object id and name, the point and
/// the anchor (Track: 1 start, 2 end; Arc: 2; none: -1).
type DimReference = (i64, i64, &'static str, (i64, i64), i64);

/// Write each linear dimension (aligned, horizontal, vertical) as an Altium linear dimension
/// (`Embedded` record, DIMENSIONKIND=1) and each radius as a radial one (DIMENSIONKIND=3),
/// keyed as Altium Designer 20 saves them. Other kinds are reported as dropped.
fn write_dimensions(
    board: &Board,
    offset: (Nm, Nm),
    track_ends: &[(Point, Point)],
    arc_refs: &[(Point, Nm)],
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    use ticad_model::annot::DimKind;
    use ticad_model::numeric::LengthUnit;
    let mut idx = 0usize;
    for d in board.dimensions.iter() {
        if !matches!(d.kind, DimKind::Aligned | DimKind::Horizontal | DimKind::Vertical | DimKind::Radius) {
            report.drop_object(
                format!("dimension:{}", d.uuid),
                "only linear and radius dimensions are written to Altium",
            );
            continue;
        }
        let Some(lname) = board_layer_to_altium_name(board, d.layer) else {
            report.drop_object(format!("dimension:{}", d.uuid), "dimension layer has no Altium layer");
            continue;
        };
        let to = |pt: Point| from_board_pt_offset(pt, offset);
        let [p, q] = d.last;
        // Per kind: DIMENSIONKIND, the dimension-line ends (X1..Y2), the points of the
        // bounding box, the text position, the references, ANGLE (linear only), and the text
        // and arrow positions.
        let kind_code: i64;
        let (x1y1, x2y2, text_at, text_angle, angle);
        let mut bbox: Vec<(i64, i64)>;
        let refs: [DimReference; 2];
        let (text_position, arrow_position, prefix);
        if d.kind == DimKind::Radius {
            // Altium measures a radial dimension from the Arc record its first reference
            // names (anchor 2: the centre); the second reference is the leader end, `height`
            // beyond the rim (see the import).
            let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
            let r = dx.hypot(dy);
            // ticad keeps arcs as three points, so the centre and radius may be a few nm off.
            let off = |&(c, ar): &(Point, Nm)| {
                ((c.x - p.x) as f64).hypot((c.y - p.y) as f64) + (ar as f64 - r).abs()
            };
            let Some(arc_idx) = (0..arc_refs.len())
                .filter(|&i| off(&arc_refs[i]) <= 100.0)
                .min_by(|&i, &j| off(&arc_refs[i]).total_cmp(&off(&arc_refs[j])))
            else {
                report.drop_object(
                    format!("dimension:{}", d.uuid),
                    "radius dimension is not on an arc; Altium needs a referenced arc",
                );
                continue;
            };
            let s = if r > 0.0 { (r + d.height as f64) / r } else { 0.0 };
            let leader = Point::new(p.x + (dx * s).round() as Nm, p.y + (dy * s).round() as Nm);
            // The reference sits on the centre of the Arc record as written.
            let (ac, ar) = arc_refs[arc_idx];
            let (c, l) = (to(ac), to(leader));
            kind_code = 3;
            (x1y1, x2y2, text_at, text_angle, angle) = (l, l, l, 0.0, None);
            bbox = vec![(c.0 - ar, c.1 - ar), (c.0 + ar, c.1 + ar)];
            bbox.push(l);
            refs = [(arc_idx as i64, 1, "Arc", c, 2), (-1, -1, "NoObject", l, -1)];
            (text_position, arrow_position) = ("UniDirectional", "Outside");
            prefix = if d.style.prefix.is_empty() { "R".to_owned() } else { d.style.prefix.clone() };
        } else {
            // Dimension-line ends, as ticad draws them (see `Dimension::layout`).
            let (p2, q2) = match d.kind {
                DimKind::Horizontal => {
                    let y = p.y + d.height;
                    (Point::new(p.x, y), Point::new(q.x, y))
                }
                DimKind::Vertical => {
                    let x = p.x + d.height;
                    (Point::new(x, p.y), Point::new(x, q.y))
                }
                _ => {
                    let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                    let len = dx.hypot(dy);
                    if len == 0.0 {
                        report.drop_object(format!("dimension:{}", d.uuid), "zero-length dimension");
                        continue;
                    }
                    let h = d.height as f64;
                    let off = Point::new((-dy / len * h).round() as Nm, (dx / len * h).round() as Nm);
                    (p + off, q + off)
                }
            };
            // Altium rebuilds a dimension from its references: each must name the Track whose
            // end it sits on (ANCHOR 1 = start, 2 = end). Unvalidated references raise a warning
            // and missing ones make Altium draw the dimension wrongly, so such dimensions are dropped.
            let track_at = |pt: Point| {
                track_ends.iter().enumerate().find_map(|(ti, &(a, b))| {
                    if a == pt {
                        Some((ti as i64, 1))
                    } else if b == pt {
                        Some((ti as i64, 2))
                    } else {
                        None
                    }
                })
            };
            let (Some(ref0), Some(ref1)) = (track_at(p), track_at(q)) else {
                report.drop_object(
                    format!("dimension:{}", d.uuid),
                    "dimension points are not on track ends; Altium needs a referenced track",
                );
                continue;
            };
            let (ap, aq, ap2, aq2) = (to(p), to(q), to(p2), to(q2));
            // Altium measures along ANGLE and keeps the dimension line on the right of it.
            let mut a = match d.kind {
                DimKind::Horizontal => 0.0,
                DimKind::Vertical => 90.0,
                _ => ((aq.1 - ap.1) as f64).atan2((aq.0 - ap.0) as f64).to_degrees(),
            };
            let (ox, oy) = ((ap2.0 - ap.0) as f64, (ap2.1 - ap.1) as f64);
            let (s, c) = a.to_radians().sin_cos();
            if ox * s - oy * c < 0.0 {
                a += 180.0;
            }
            let a = a.rem_euclid(360.0);
            let ta = if (a - 90.0).abs() < 45.0 || (a - 270.0).abs() < 45.0 { 90.0 } else { 0.0 };
            kind_code = 1;
            let mid = ((ap2.0 + aq2.0) / 2, (ap2.1 + aq2.1) / 2);
            (x1y1, x2y2, text_at, text_angle, angle) = (ap2, aq2, mid, ta, Some(a));
            bbox = vec![ap, aq, ap2, aq2];
            refs = [(ref0.0, 4, "Track", ap, ref0.1), (ref1.0, 4, "Track", aq, ref1.1)];
            (text_position, arrow_position) = ("Auto", "Inside");
            prefix = d.style.prefix.clone();
        }
        let text_h = if d.style.text_size > 0 { d.style.text_size } else { 2_540_000 };
        let unit = match d.style.unit {
            LengthUnit::Mm | LengthUnit::Um => "Millimeters",
            LengthUnit::Mil => "Mils",
            LengthUnit::In => "Inches",
        };

        let mut rec = RecordBuilder::new("Embedded");
        rec.int("INDEXFORSAVE", idx);
        rec.bool("SELECTION", false);
        rec.kv("LAYER", "MULTILAYER");
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.kv("NAME", "");
        rec.bool("SELECTION", false);
        rec.kv("LAYER", lname);
        rec.bool("LOCKED", false);
        rec.bool("POLYGONOUTLINE", false);
        rec.bool("USERROUTED", true);
        rec.int("UNIONINDEX", 0);
        rec.bool("PRIMITIVELOCK", true);
        rec.kv("DIMENSIONLAYER", lname);
        rec.bool("DIMENSIONLOCKED", false);
        rec.int("OBJECTID", 13);
        rec.int("DIMENSIONKIND", kind_code);
        rec.bool("DRCERROR", false);
        rec.int("VINDEXFORSAVE", idx);
        rec.mil("LX", bbox.iter().map(|b| b.0).min().unwrap());
        rec.mil("LY", bbox.iter().map(|b| b.1).min().unwrap());
        rec.mil("HX", bbox.iter().map(|b| b.0).max().unwrap());
        rec.mil("HY", bbox.iter().map(|b| b.1).max().unwrap());
        rec.mil("X1", x1y1.0);
        rec.mil("Y1", x1y1.1);
        rec.mil("X2", x2y2.0);
        rec.mil("Y2", x2y2.1);
        rec.mil("TEXTX", text_at.0);
        rec.mil("TEXTY", text_at.1);
        rec.mil("HEIGHT", 254_000);
        rec.mil("LINEWIDTH", 254_000);
        rec.mil("TEXTHEIGHT", text_h);
        rec.mil("TEXTWIDTH", 152_400);
        rec.kv("FONT", "DEFAULT");
        rec.kv("STYLE", "None");
        rec.mil("TEXTLINEWIDTH", 127_000);
        rec.kv("TEXTPOSITION", text_position);
        rec.mil("TEXTGAP", 635_000);
        rec.int("TEXTFORMAT", 10);
        rec.kv("TEXTDIMENSIONUNIT", unit);
        rec.int("TEXTPRECISION", d.style.precision.unwrap_or(2));
        rec.kv("TEXTPREFIX", &prefix);
        rec.kv("TEXTSUFFIX", &d.style.suffix);
        rec.mil("ARROWSIZE", 1_270_000);
        rec.mil("ARROWLINEWIDTH", 127_000);
        rec.mil("ARROWLENGTH", 2_540_000);
        rec.kv("ARROWPOSITION", arrow_position);
        rec.mil("EXTENSIONOFFSET", 1_270_000);
        rec.mil("EXTENSIONLINEWIDTH", 127_000);
        rec.mil("EXTENSIONPICKGAP", 635_000);
        rec.int("REFERENCES_COUNT", 2);
        for (i, (prim, objid, objstr, r, anchor)) in refs.into_iter().enumerate() {
            rec.int(&format!("REFERENCE{i}PRIM"), prim);
            rec.int(&format!("REFERENCE{i}OBJECTID"), objid);
            rec.kv(&format!("REFERENCE{i}OBJECTSTRING"), objstr);
            rec.mil(&format!("REFERENCE{i}POINTX"), r.0);
            rec.mil(&format!("REFERENCE{i}POINTY"), r.1);
            rec.int(&format!("REFERENCE{i}ANCHOR"), anchor);
        }
        rec.mil("TEXT1X", text_at.0);
        rec.mil("TEXT1Y", text_at.1);
        rec.angle("TEXT1ANGLE", text_angle);
        rec.bool("TEXT1MIRROR", false);
        rec.bool("USETTFONTS", true);
        rec.bool("BOLD", false);
        rec.bool("ITALIC", false);
        rec.kv("FONTNAME", "Arial");
        match angle {
            Some(a) => rec.angle("ANGLE", a),
            None => rec.angle("ANGLESTEP", 45.0),
        }
        rec.finish(out);
        report.exported_objects += 1;
        idx += 1;
    }
}
