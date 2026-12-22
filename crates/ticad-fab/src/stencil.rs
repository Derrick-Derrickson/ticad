//! Stencil data (REQ_OUT_089, REQ_OUT_090, ARCH_OUT_011): the paste layers as Gerber, the paste
//! openings as polygons ready for a DXF writer, the step-stencil layer and the stencil report.
//!
//! Every pad opening is the rule resolver's ([`Resolver::paste_opening`], and for the Gerber files
//! the Gerber writer, which asks the same resolver). Nothing here computes an expansion.

use std::fmt::Write as _;

use crate::compose::FileLayers;
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::gerber::writer::{layers_gerber_with_settings, work_items};
use crate::gerber::{resolve_layer_filenames, GerberSettings};
use ticad_geom::index::graphic_prims;
use ticad_geom::poly::{intersection, ring_area, union, union_all, Polys, Rule};
use ticad_geom::prim::{Prim, P};
use ticad_geom::ItemRef;
use ticad_model::{Board, GraphicGeom, LayerId, Nm, Point};
use ticad_rules::openings::prim_to_polys;
use ticad_rules::{Resolver, Side};

/// Closed rings in board coordinates (nm, y down). Outer rings and holes have opposite
/// orientation; a DXF writer draws each ring as one closed polyline.
pub type Rings = Vec<Vec<Point>>;

/// The paste opening of one pad.
#[derive(Clone, Debug, PartialEq)]
pub struct Aperture {
    pub reference: String,
    pub number: String,
    pub item: ItemRef,
    pub rings: Rings,
}

/// A pad on a paste layer whose resolved opening has no area, so the stencil has no hole for it.
#[derive(Clone, Debug, PartialEq)]
pub struct EmptyOpening {
    pub reference: String,
    pub number: String,
    pub item: ItemRef,
    /// The resolved expansion that left nothing, negative for a reduction.
    pub expansion: Nm,
}

/// One step-stencil zone on a side.
#[derive(Clone, Debug, PartialEq)]
pub struct StepZone {
    pub uuid: String,
    pub name: String,
    pub thickness: Nm,
    /// The boundary first, then the holes.
    pub outline: Rings,
}

/// The stencil of one board side.
#[derive(Clone, Debug, PartialEq)]
pub struct Stencil {
    pub side: Side,
    /// Pad openings in board order.
    pub apertures: Vec<Aperture>,
    /// Openings drawn on the paste layer itself: graphics and zone fills, merged.
    pub drawn: Rings,
    pub empty: Vec<EmptyOpening>,
    pub steps: Vec<StepZone>,
}

fn paste_layer(side: Side) -> LayerId {
    match side {
        Side::Top => LayerId::F_PASTE,
        Side::Bottom => LayerId::B_PASTE,
    }
}

fn rings_of(polys: &Polys) -> Rings {
    polys
        .rings()
        .into_iter()
        .map(|r| r.into_iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect())
        .collect()
}

fn area_of(polys: &Polys) -> f64 {
    polys.rings().iter().map(|r| ring_area(r)).sum::<f64>().abs()
}

/// The area covered by rings where an inner ring is a hole, whatever the rings' orientation.
fn region_polys(rings: &[Vec<Point>]) -> Polys {
    let mut p = Polys::new();
    for r in rings.iter().filter(|r| r.len() >= 3) {
        p.push_ring(&r.iter().copied().map(P::from).collect::<Vec<_>>());
    }
    union(p, Polys::new(), Rule::EvenOdd)
}

/// Graphics and zone fills on the paste layer `layer`, merged.
fn drawn_openings(b: &Board, layer: LayerId) -> Polys {
    let mut out = Polys::new();
    let footprint_graphics = b.footprints.iter().flat_map(|f| f.board_graphics().map(|(_, g)| g));
    for g in b.graphics.iter().chain(footprint_graphics) {
        if g.layer != layer || matches!(g.geom, GraphicGeom::Text { .. }) {
            continue;
        }
        for mut prim in graphic_prims(g) {
            // A filled outline must wind the same way as the strokes it is merged with.
            if let Prim::Poly { pts } = &mut prim
                && ring_area(pts) < 0.0
            {
                pts.reverse();
            }
            prim_to_polys(&prim, &mut out);
        }
    }
    for z in b.zones.iter() {
        for (l, pts) in z.fills.iter() {
            if *l == layer {
                out.extend(region_polys(std::slice::from_ref(pts)));
            }
        }
    }
    union_all(out)
}

/// The stencil of `side`: every pad opening from the rule resolver, the pads left without one,
/// the drawn openings and the step zones. A step zone is on the top when its layers hold F.Paste
/// or F.Cu, and on the bottom when they hold B.Paste or B.Cu.
pub fn stencil(b: &Board, side: Side) -> Stencil {
    let resolver = Resolver::new(b);
    let layer = paste_layer(side);
    let mut apertures = Vec::new();
    let mut empty = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            let Some(expansion) = resolver.paste_expansion_for(b, item, side) else { continue };
            let polys = union_all(resolver.paste_opening(b, item, side));
            let (reference, number) = (f.reference.clone(), p.number.clone());
            if area_of(&polys) <= 0.0 {
                empty.push(EmptyOpening { reference, number, item, expansion });
            } else {
                apertures.push(Aperture { reference, number, item, rings: rings_of(&polys) });
            }
        }
    }
    let cu = match side {
        Side::Top => LayerId::F_CU,
        Side::Bottom => LayerId::B_CU,
    };
    let steps = b
        .step_stencil_zones()
        .into_iter()
        .filter(|(a, _)| a.layers.contains(layer) || a.layers.contains(cu))
        .map(|(a, thickness)| StepZone { uuid: a.uuid, name: a.name, thickness, outline: a.outline })
        .collect();
    Stencil { side, apertures, drawn: rings_of(&drawn_openings(b, layer)), empty, steps }
}

fn mm(v: Nm) -> f64 {
    v as f64 / 1e6
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Top => "Top",
        Side::Bottom => "Bot",
    }
}

fn outer_area(z: &StepZone) -> f64 {
    z.outline.first().map_or(0.0, |r| ring_area(&r.iter().copied().map(P::from).collect::<Vec<_>>()).abs())
}

/// The step-stencil layer of one side as Gerber (mm, 4.6, y up): one region per zone, holes
/// cleared. Larger zones come first, so a zone inside another's hole is not cleared with it.
pub fn step_gerber(s: &Stencil) -> String {
    let mut out = format!(
        "%TF.GenerationSoftware,ticad,ticad,{}*%\n%TF.FileFunction,Other,StencilStep,{}*%\n%TF.FilePolarity,Positive*%\n%FSLAX46Y46*%\n%MOMM*%\nG01*\n",
        env!("CARGO_PKG_VERSION"),
        side_name(s.side)
    );
    let region = |out: &mut String, ring: &[Point]| {
        let Some(first) = ring.first() else { return };
        let _ = writeln!(out, "G36*\nX{}Y{}D02*", first.x, -first.y);
        for p in ring.iter().skip(1).chain([first]) {
            let _ = writeln!(out, "X{}Y{}D01*", p.x, -p.y);
        }
        out.push_str("G37*\n");
    };
    let mut zones: Vec<&StepZone> = s.steps.iter().collect();
    zones.sort_by(|a, b| outer_area(b).total_cmp(&outer_area(a)));
    for z in zones {
        let _ = writeln!(out, "G04 stencil thickness {} mm*", mm(z.thickness));
        for (i, ring) in z.outline.iter().enumerate() {
            out.push_str(if i == 0 { "%LPD*%\n" } else { "%LPC*%\n" });
            region(&mut out, ring);
        }
    }
    out.push_str("M02*\n");
    out
}

/// Pairs of step zones (indices into `s.steps`) whose areas overlap.
fn overlapping(s: &Stencil) -> Vec<(usize, usize)> {
    let areas: Vec<Polys> = s.steps.iter().map(|z| region_polys(&z.outline)).collect();
    let mut out = Vec::new();
    for i in 0..areas.len() {
        for j in i + 1..areas.len() {
            if area_of(&intersection(areas[i].clone(), areas[j].clone(), Rule::NonZero)) > 0.0 {
                out.push((i, j));
            }
        }
    }
    out
}

fn zone_label(z: &StepZone) -> &str {
    if z.name.is_empty() {
        &z.uuid
    } else {
        &z.name
    }
}

/// The stencil report: per side the opening count, the pads whose opening has no area and the
/// step-stencil zones with their thickness.
pub fn report(sides: &[Stencil]) -> String {
    let mut out = String::from("Stencil report\n");
    for s in sides {
        let _ = writeln!(out, "\n{} side", if s.side == Side::Top { "Top" } else { "Bottom" });
        let _ = writeln!(out, "Pad openings: {}", s.apertures.len());
        let _ = writeln!(out, "Pads with no opening: {}", s.empty.len());
        for e in &s.empty {
            let _ = writeln!(
                out,
                "  WARNING {} pad {}: paste expansion {} mm leaves a zero-area or negative opening",
                e.reference,
                e.number,
                mm(e.expansion)
            );
        }
        let _ = writeln!(out, "Step-stencil zones: {}", s.steps.len());
        for z in &s.steps {
            let pts = z.outline.first().map(Vec::as_slice).unwrap_or_default();
            let span = |f: fn(&Point) -> Nm| {
                pts.iter().map(f).max().unwrap_or(0) - pts.iter().map(f).min().unwrap_or(0)
            };
            let _ = writeln!(
                out,
                "  {}: thickness {} mm, {} x {} mm",
                zone_label(z),
                mm(z.thickness),
                mm(span(|p| p.x)),
                mm(span(|p| p.y))
            );
        }
        for (i, j) in overlapping(s) {
            let _ = writeln!(
                out,
                "  WARNING zones {} and {} overlap",
                zone_label(&s.steps[i]),
                zone_label(&s.steps[j])
            );
        }
    }
    out
}

/// Stencil generator (`"stencil"`): `F_Paste` and `B_Paste` Gerbers, a `*_Stencil_Step` Gerber for
/// each side with step zones, and `<name>-stencil-report.txt`.
pub struct StencilGenerator;

impl Generator for StencilGenerator {
    fn id(&self) -> &str {
        "stencil"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("naming", SettingKind::Text, "Paste file naming: standard (default), protel, or pattern")
            .field("pattern", SettingKind::Text, "Custom filename pattern with {board}, {layer}, and {ext} placeholders")
            .field("units", SettingKind::Text, "Paste coordinate units: mm (default) or inch")
            .field("integer_digits", SettingKind::Int, "Paste coordinate integer digits")
            .field("decimal_digits", SettingKind::Int, "Paste coordinate decimal digits")
            .field("x2", SettingKind::Bool, "Write X2 attributes in the paste files")
            .field("aperture_macros", SettingKind::Bool, "Use aperture macros for pad shapes")
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let b = &snapshot.board;
        let name = &snapshot.name;
        let parsed = GerberSettings::from_settings(settings)?;
        let files: Vec<FileLayers> = [(LayerId::F_PASTE, "F_Paste"), (LayerId::B_PASTE, "B_Paste")]
            .into_iter()
            .map(|(l, stem)| FileLayers { stem: stem.to_string(), layers: vec![l] })
            .collect();
        let filenames = resolve_layer_filenames(&parsed.naming, name, &files)?;
        let work = work_items(b);
        for (f, file) in files.iter().zip(filenames) {
            sink.push_text(file, layers_gerber_with_settings(b, &work, &f.layers, name, None, &parsed)?);
        }
        let sides = [stencil(b, Side::Top), stencil(b, Side::Bottom)];
        for (s, stem) in sides.iter().zip(["F_Stencil_Step", "B_Stencil_Step"]) {
            if !s.steps.is_empty() {
                sink.push_text(format!("{name}-{stem}.gbr"), step_gerber(s));
            }
        }
        sink.push_text(format!("{name}-stencil-report.txt"), report(&sides));
        Ok(())
    }
}
