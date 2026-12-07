//! Fabrication outputs: Gerber X2 (RS-274X) per layer and Excellon drill files, plus a small
//! Gerber reader/rasteriser used to verify output against KiCad's.
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.
//!
//! Every file of the set is one task ([`fab_files`]). A large layer is split into chunks of
//! consecutive drawing items, each chunk is turned into drawing operations in parallel, and the
//! chunks are numbered and written in order, so the bytes do not depend on the thread count
//! (ARCH_OUT_001, ARCH_CORE_009).

pub mod compose;
pub mod drill;
pub mod framework;
pub mod gerber;
pub mod gerber_read;
pub mod legacy;
pub mod origin;
pub mod outputs;
pub mod variant;

pub use gerber::{gerber_layer, gerber_layers};

use gerber::writer::{layer_gerber, work_items};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::*;

/// Excellon drill file (plated or non-plated holes), reading from [`drill::DrillTable`].
pub fn excellon(b: &Board, plated: bool) -> String {
    excellon_with_allowance(b, plated, 0)
}

/// Excellon drill file (plated or non-plated holes) with a plating allowance (in nm) added to
/// finished sizes for plated tools, using the absolute origin `(0, 0)`.
pub fn excellon_with_allowance(b: &Board, plated: bool, plating_allowance: Nm) -> String {
    excellon_with_origin(b, plated, plating_allowance, Point::ZERO)
}

/// Excellon drill file (plated or non-plated holes) with a plating allowance (in nm) and
/// coordinate `origin` (in model coordinates, top-view, Y down).
///
/// Coordinates are written in top-view millimetres with **Y increasing upward** (`-(p.y - origin.y)`).
///
/// Note: tools are merged and renumbered by `tool_size` (so `T` numbers here may differ from
/// `DrillTool::number` when tools differ only by tolerance or symbol), keeping corpus Excellon
/// output byte-identical. A drill-chart generator must either map by `tool_size` or use the
/// Excellon numbering when cross-referencing `.drl` tool numbers.
pub fn excellon_with_origin(b: &Board, plated: bool, plating_allowance: Nm, origin: Point) -> String {
    let table = drill::DrillTable::from_board(b, plating_allowance);
    let mut by_tool_size: BTreeMap<Nm, Vec<&drill::DrillHit>> = BTreeMap::new();
    for tool in table.tools() {
        if tool.plated != plated || tool.back_drill.is_some() {
            continue;
        }
        by_tool_size.entry(tool.tool_size).or_default().extend(tool.hits.iter());
    }
    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{},1,{},PTH", if plated { "Plated" } else { "NonPlated" }, b.copper_stack().len());
    s.push_str("FMAT,2\nMETRIC\n");
    for (idx, d) in by_tool_size.keys().enumerate() {
        let t = idx + 1;
        let _ = writeln!(s, "T{t}C{}", fmt_mm(*d));
    }
    s.push_str("%\nG90\nG05\n");
    let f = |n: Nm| fmt_mm(n);
    for (idx, mut hits) in by_tool_size.into_values().enumerate() {
        hits.sort_by_key(|h| h.order);
        let t = idx + 1;
        let _ = writeln!(s, "T{t}");
        for hit in hits {
            match hit.slot {
                None => {
                    let rel = origin::relative_point(hit.pos, origin);
                    let _ = writeln!(s, "X{}Y{}", f(rel.x), f(-rel.y));
                }
                Some((a, e)) => {
                    let ra = origin::relative_point(a, origin);
                    let re = origin::relative_point(e, origin);
                    let _ = writeln!(s, "X{}Y{}G85X{}Y{}", f(ra.x), f(-ra.y), f(re.x), f(-re.y));
                }
            }
        }
    }
    s.push_str("M30\n");
    s
}

/// Write a full fabrication set; returns the files written.
/// Natural order for references: R2 before R10.
pub(crate) fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

/// Component placement (pick-and-place) file in KiCad's CSV format: millimetres, top-view,
/// Y increasing upward, bottom-side parts first, references in natural order, relative to the
/// absolute origin `(0, 0)`. Footprints marked `exclude_from_pos_files` are left out (KiCad
/// keeps `board_only` ones).
pub fn position_csv(b: &Board) -> String {
    position_csv_with_origin(b, Point::ZERO)
}

/// Component placement (pick-and-place) file in KiCad's CSV format relative to `origin` (in
/// model coordinates, top-view, Y down). Output coordinates are in millimetres, top-view,
/// **Y increasing upward** (`-(pos.y - origin.y)`).
pub fn position_csv_with_origin(b: &Board, origin: Point) -> String {
    let comps = variant::components_for_board(b, &framework::Settings::new()).unwrap_or_default();
    position_csv_for_components(&comps, origin, false)
}

pub(crate) fn position_csv_for_components(
    components: &[variant::OutputComponent],
    origin: Point,
    include_fitted_col: bool,
) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut fps: Vec<&variant::OutputComponent> = components
        .iter()
        .filter(|c| !c.exclude_from_pos_files)
        .collect();
    fps.sort_by_cached_key(|c| (c.footprint.layer != LayerId::B_CU, natural_key(&c.footprint.reference)));
    // The rows are formatted in chunks, one task each, and joined in order.
    let chunks: Vec<&[&variant::OutputComponent]> = fps.chunks(512).collect();
    let rows: Vec<String> = par_items(&chunks, &NoCtx, |_, c, _| {
        let mut s = String::new();
        for comp in c.iter() {
            let f = &comp.footprint;
            let package = f.lib_id.rsplit(':').next().unwrap_or("");
            let mut rot = f.angle % 360.0;
            if rot > 180.0 {
                rot -= 360.0;
            } else if rot <= -180.0 {
                rot += 360.0;
            }
            let side = if f.layer == LayerId::B_CU { "bottom" } else { "top" };
            let rel = origin::relative_point(f.pos, origin);
            if include_fitted_col {
                let fitted = if comp.fitted { "yes" } else { "no" };
                s.push_str(&format!(
                    "{},{},{},{:.6},{:.6},{:.6},{side},{fitted}\n",
                    q(&f.reference),
                    q(&f.value),
                    q(package),
                    ticad_model::to_mm(rel.x),
                    -ticad_model::to_mm(rel.y),
                    rot
                ));
            } else {
                s.push_str(&format!(
                    "{},{},{},{:.6},{:.6},{:.6},{side}\n",
                    q(&f.reference),
                    q(&f.value),
                    q(package),
                    ticad_model::to_mm(rel.x),
                    -ticad_model::to_mm(rel.y),
                    rot
                ));
            }
        }
        s
    })
    .expect("no cancellation");
    let mut s = if include_fitted_col {
        String::from("Ref,Val,Package,PosX,PosY,Rot,Side,Fitted\n")
    } else {
        String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n")
    };
    for r in rows {
        s.push_str(&r);
    }
    s
}


/// One file of the fabrication set, rendered in memory.
pub struct FabFile {
    pub name: String,
    pub text: String,
}

/// The whole fabrication set as text, in the order `write_fab` lists it. Each file is one task
/// on the current rayon pool; results come back in file order, so the set is the same whatever
/// the pool size.
pub fn fab_files(b: &Board, name: &str) -> Vec<FabFile> {
    enum Kind {
        Layer(LayerId),
        Drill(bool),
        Position,
    }
    let mut layers: Vec<(LayerId, String)> = b.copper_stack().into_iter().map(|l| (l, l.name().replace('.', "_"))).collect();
    for (l, n) in [
        (LayerId::F_MASK, "F_Mask"),
        (LayerId::B_MASK, "B_Mask"),
        (LayerId::F_SILKS, "F_Silkscreen"),
        (LayerId::B_SILKS, "B_Silkscreen"),
        (LayerId::F_PASTE, "F_Paste"),
        (LayerId::B_PASTE, "B_Paste"),
        (LayerId::EDGE_CUTS, "Edge_Cuts"),
    ] {
        layers.push((l, n.to_string()));
    }
    let mut jobs: Vec<(String, Kind)> = layers.into_iter().map(|(l, n)| (format!("{name}-{n}.gbr"), Kind::Layer(l))).collect();
    jobs.push((format!("{name}-PTH.drl"), Kind::Drill(true)));
    jobs.push((format!("{name}-NPTH.drl"), Kind::Drill(false)));
    jobs.push((format!("{name}-pos.csv"), Kind::Position));
    let work = work_items(b);
    par_items(&jobs, &NoCtx, |_, (file, kind), _| FabFile {
        name: file.clone(),
        text: match kind {
            Kind::Layer(l) => layer_gerber(b, &work, *l, name),
            Kind::Drill(plated) => excellon(b, *plated),
            Kind::Position => position_csv(b),
        },
    })
    .expect("no cancellation")
}

/// Gerbers, drill files and the KiCad-format position file, then the user-defined outputs of
/// `outputs` (BOMs, placement lists; see [`outputs`]).
pub fn write_fab(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    write_fab_with(b, dir, name, &[]).map_err(std::io::Error::other)
}

pub fn write_fab_with(b: &Board, dir: &Path, name: &str, outputs: &[outputs::OutputSpec]) -> Result<Vec<PathBuf>, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut out = write_fab_core(b, dir, name).map_err(io)?;
    for spec in outputs {
        let (file, text) = outputs::render_output(b, name, spec)?;
        let p = dir.join(file);
        write_if_changed(&p, text.as_bytes()).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(p);
    }
    Ok(out)
}

fn write_fab_core(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    // Each file is written by its own task; the paths come back in file order, and the first
    // write error in file order is the one reported.
    let files = fab_files(b, name);
    // The concurrent writes below are only race-free when every file name is distinct: two tasks
    // writing one path would make the result depend on thread timing. Refuse rather than race.
    let mut seen = std::collections::HashSet::new();
    if let Some(dup) = files.iter().find(|f| !seen.insert(f.name.as_str())) {
        return Err(std::io::Error::other(format!("duplicate fabrication file name {}", dup.name)));
    }
    let written = par_items(&files, &NoCtx, |_, f, _| {
        let p = dir.join(&f.name);
        write_if_changed(&p, f.text.as_bytes()).map(|()| p)
    })
    .expect("no cancellation");
    written.into_iter().collect()
}

/// Writes `bytes` unless the file already holds exactly those bytes, so an unchanged output keeps
/// its timestamp and downstream tools see no change.
pub(crate) fn write_if_changed(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(p).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(p, bytes)
}

#[cfg(test)]
mod grow_tests {
    use super::*;
    use crate::gerber::writer::copper_of;
    use std::borrow::Cow;
    use ticad_model::padstack::{LayerShape, Padstack, PadstackMode};

    const MM: Nm = 1_000_000;

    fn square_pad(shape: PadShape, size: (Nm, Nm)) -> Pad {
        Pad {
            mask_paste: Default::default(),
            number: "1".into(),
            kind: PadKind::Smd,
            shape,
            pos: Point::new(0, 0),
            angle: 0.0,
            size,
            drill: None,
            layers: LayerSet::EMPTY,
            net: NetId(1),
            clearance: None,
            mask_margin: None,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            fab_property: Default::default(),
            uuid: "p".into(),
        }
    }

    use ticad_rules::openings::{grow_pad_checked, grow_prim, grow_shape};

    fn grow_pad<'a>(p: &'a Pad, layer: LayerId, d: Nm) -> Cow<'a, Pad> {
        grow_pad_checked(p, layer, d).expect("non-empty pad in test")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn rounded_corner_keeps_its_radius_plus_the_margin() {
        // 2 x 1 mm with a 0.125 mm radius (0.125 of the short side): a 0.1 mm margin makes the
        // radius 0.225 mm on a 2.2 x 1.2 mm pad, a ratio of 0.1875 (not 0.125 of the new size).
        let (shape, size) = grow_shape(&PadShape::RoundRect { rratio: 0.125 }, (2 * MM, MM), MM / 10);
        assert_eq!(size, (2_200_000, 1_200_000));
        let PadShape::RoundRect { rratio } = shape else { panic!("shape kept") };
        assert!(close(rratio, 0.225 / 1.2), "{rratio}");
    }

    #[test]
    fn sharp_corners_stay_sharp_and_absolute_radius_grows() {
        let (shape, size) = grow_shape(&PadShape::Rect, (MM, MM), MM / 10);
        assert_eq!((shape, size), (PadShape::Rect, (1_200_000, 1_200_000)));
        let (shape, _) = grow_shape(&PadShape::RoundRectAbs { radius: 100_000 }, (MM, MM), 50_000);
        assert_eq!(shape, PadShape::RoundRectAbs { radius: 150_000 });
        let (shape, _) = grow_shape(&PadShape::RoundRectAbs { radius: 100_000 }, (MM, MM), -200_000);
        assert_eq!(shape, PadShape::RoundRectAbs { radius: 0 }, "a shrink below zero is sharp");
    }

    #[test]
    fn chamfer_leg_grows_by_the_offset_of_its_cut() {
        // Each 45-degree cut moves out by d * sqrt 2 and its corner moves in by d, so the leg
        // grows by d * (2 - sqrt 2) on a sharp-cornered chamfer.
        let (shape, size) = grow_shape(&PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: 0.2, corners: 15 }, (MM, MM), MM / 10);
        assert_eq!(size, (1_200_000, 1_200_000));
        let PadShape::ChamferedRect { rratio, chamfer_ratio, corners } = shape else { panic!("shape kept") };
        assert_eq!((rratio, corners), (0.0, 15));
        let leg = 200_000.0 + 100_000.0 * (2.0 - std::f64::consts::SQRT_2);
        assert!(close(chamfer_ratio, leg / 1.2e6), "{chamfer_ratio}");
    }

    #[test]
    fn custom_outline_and_polygon_grow_as_their_offset() {
        let outline = |geom: GraphicGeom, width: Nm, filled: bool| Graphic {
            geom,
            layer: LayerId::F_CU,
            width,
            filled,
            net: NetId::NONE,
            uuid: "g".into(),
        };
        // A stroked segment grows in width by 2d.
        let seg = outline(GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(MM, 0) }), 200_000, false);
        let g = grow_prim(&seg, 100_000);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].width, 400_000);
        // A filled rectangle is offset as a polygon: its bounding box grows by d on each side.
        let rect = outline(GraphicGeom::Simple(Shape::Rect { a: Point::new(0, 0), b: Point::new(MM, MM) }), 0, true);
        let g = grow_prim(&rect, 100_000);
        assert!(!g.is_empty());
        let pts: Vec<Point> = g.iter().flat_map(|x| match &x.geom {
            GraphicGeom::Poly(p) => p.clone(),
            _ => vec![],
        }).collect();
        let minx = pts.iter().map(|p| p.x).min().unwrap();
        let maxy = pts.iter().map(|p| p.y).max().unwrap();
        assert_eq!((minx, maxy), (-100_000, MM + 100_000));
        // A filled circle's radius grows by d.
        let circle = outline(GraphicGeom::Simple(Shape::Circle { center: Point::new(0, 0), radius: 500_000 }), 0, true);
        match &grow_prim(&circle, 100_000)[0].geom {
            GraphicGeom::Simple(Shape::Circle { radius, .. }) => assert_eq!(*radius, 600_000),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn custom_pad_outline_grows_in_the_shape_and_its_primitives() {
        let prim = Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(MM, 0) }),
            layer: LayerId::F_CU,
            width: 200_000,
            filled: false,
            net: NetId::NONE,
            uuid: "g".into(),
        };
        let pad = square_pad(PadShape::Custom { anchor_circle: false, prims: vec![prim] }, (MM, MM));
        let grown = grow_pad(&pad, LayerId::F_MASK, MM / 10);
        assert_eq!(grown.size, (1_200_000, 1_200_000), "the anchor grows");
        let PadShape::Custom { prims, .. } = &grown.shape else { panic!("custom kept") };
        assert_eq!(prims[0].width, 400_000, "the primitive grows too");
    }

    #[test]
    fn mask_and_paste_follow_the_shape_of_their_copper_layer() {
        // Normal rectangular pad, but the front copper is a 2 mm circle in its padstack.
        let mut pad = square_pad(PadShape::Rect, (MM, MM));
        pad.padstack = Padstack {
            uuid: String::new(),
            mode: PadstackMode::Custom,
            layers: vec![(LayerId::F_CU, LayerShape { shape: PadShape::Circle, size: (2 * MM, 2 * MM) })],
            extra: vec![],
            back_drill: Default::default(),
            post_machining: vec![],
            protection: Default::default(),
            test_point: None,
        };
        let front = grow_pad(&pad, copper_of(LayerId::F_MASK), 0);
        assert_eq!((front.shape.clone(), front.size), (PadShape::Circle, (2 * MM, 2 * MM)));
        let grown = grow_pad(&pad, copper_of(LayerId::F_PASTE), MM / 10);
        assert_eq!((grown.shape.clone(), grown.size), (PadShape::Circle, (2_200_000, 2_200_000)));
        // The back has no entry: the pad's own shape applies.
        let back = grow_pad(&pad, copper_of(LayerId::B_MASK), 0);
        assert_eq!((back.shape.clone(), back.size), (PadShape::Rect, (MM, MM)));
    }
}

#[cfg(test)]
mod barcode_plot_tests {
    use super::*;
    use crate::gerber::writer::{work_ops, Op};
    use ticad_geom::prim::Prim;
    use ticad_geom::{CopperIndex, ItemRef};
    use ticad_model::annot::{Barcode, BarcodeKind};

    /// A board with one QR code on F.Cu at the origin, inverted or not.
    fn board(inverted: bool) -> Board {
        let mut b = Board::new();
        b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
        b.barcodes.push(Barcode {
            uuid: "bc".into(),
            kind: BarcodeKind::QrCode,
            content: "SN-1".into(),
            layer: LayerId::F_CU,
            inverted,
            ..Default::default()
        });
        b
    }

    /// The regions the Gerber writer draws on F.Cu, one per ring.
    fn plotted(b: &Board) -> Vec<Vec<(i64, i64)>> {
        let stack = b.copper_stack();
        let mut ops = Vec::new();
        for w in &work_items(b) {
            work_ops(w, LayerId::F_CU, &stack, &[], &mut ops);
        }
        let mut rings: Vec<Vec<(i64, i64)>> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Region { pts } => Some(pts.iter().map(|p| (p.x, p.y)).collect()),
                _ => None,
            })
            .collect();
        rings.sort();
        rings
    }

    /// The copper index's rings of the barcode items (the DRC outline), rounded to nm.
    fn drc_rings(b: &Board) -> Vec<Vec<(i64, i64)>> {
        let idx = CopperIndex::build(b);
        let mut rings: Vec<Vec<(i64, i64)>> = idx
            .items
            .iter()
            .filter(|it| matches!(it.item, ItemRef::Barcode(_) | ItemRef::FpBarcode { .. }))
            .flat_map(|it| it.prims.iter())
            .filter_map(|p| match p {
                Prim::Poly { pts } => Some(pts.iter().map(|q| (q.x.round() as i64, q.y.round() as i64)).collect()),
                _ => None,
            })
            .collect();
        rings.sort();
        rings
    }

    // req: REQ_OUT_126
    #[test]
    fn copper_qr_plotted_regions_are_the_drc_cells() {
        for inverted in [false, true] {
            let b = board(inverted);
            let plot = plotted(&b);
            let drc = drc_rings(&b);
            assert!(!drc.is_empty(), "the copper index holds the barcode (inverted {inverted})");
            assert_eq!(plot, drc, "plotted regions equal the DRC cells (inverted {inverted})");
            let gbr = gerber_layer(&b, LayerId::F_CU, "b");
            assert_eq!(gbr.matches("G36*").count(), drc.len(), "one Gerber region per DRC cell (inverted {inverted})");
        }
    }
}
