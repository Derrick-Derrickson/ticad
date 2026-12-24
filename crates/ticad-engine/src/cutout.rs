//! Internal cut-outs (`outline.cutout`) and routed slots (`outline.slot`) (T2.427, REQ_BRD_006, REQ_BRD_007).

use ticad_core::Op;
use ticad_geom::contour::chain;
use ticad_geom::poly::{difference, ring_area, stroke, End, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{Drill, DrillInfo, Footprint, Graphic, GraphicGeom, PadKind, PadShape, Shape, UnusedLayers};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Item, NetId};

use crate::{Engine, EngineError};

const EDGE_CUTS_STROKE_NM: Nm = 100_000;
const MIN_PLATED_SLOT_RING_NM: Nm = 150_000;

/// Closed shape for an internal board cut-out, in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub enum CutoutShape {
    Rect { x0: f64, y0: f64, x1: f64, y1: f64 },
    Circle { cx: f64, cy: f64, radius: f64 },
    Poly(Vec<(f64, f64)>),
}

fn circle_poly(cx: f64, cy: f64, radius_mm: f64) -> Polys {
    const N: usize = 64;
    let pts: Vec<P> = (0..N)
        .map(|i| {
            let ang = (i as f64) * std::f64::consts::TAU / (N as f64);
            P::from(Point::mm(cx + radius_mm * ang.cos(), cy + radius_mm * ang.sin()))
        })
        .collect();
    Polys::ring(&pts)
}

fn cutout_geometry(shape: &CutoutShape) -> Result<(GraphicGeom, Polys, &'static str), EngineError> {
    match shape {
        CutoutShape::Rect { x0, y0, x1, y1 } => {
            if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
                return Err(EngineError("cutout rectangle coordinates must be finite".into()));
            }
            if (x1 - x0).abs() <= 1e-4 || (y1 - y0).abs() <= 1e-4 {
                return Err(EngineError("cutout rectangle must have non-zero width and height".into()));
            }
            let poly = Polys::ring(&[
                P::from(Point::mm(*x0, *y0)),
                P::from(Point::mm(*x1, *y0)),
                P::from(Point::mm(*x1, *y1)),
                P::from(Point::mm(*x0, *y1)),
            ]);
            let geom = GraphicGeom::Simple(Shape::Rect {
                a: Point::mm(*x0, *y0),
                b: Point::mm(*x1, *y1),
            });
            Ok((geom, poly, "rectangle"))
        }
        CutoutShape::Circle { cx, cy, radius } => {
            if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() || *radius <= 1e-4 {
                return Err(EngineError("cutout circle radius must be positive".into()));
            }
            let r_nm = (*radius * 1e6).round() as Nm;
            let poly = circle_poly(*cx, *cy, *radius);
            let geom = GraphicGeom::Simple(Shape::Circle {
                center: Point::mm(*cx, *cy),
                radius: r_nm,
            });
            Ok((geom, poly, "circle"))
        }
        CutoutShape::Poly(pts) => {
            if pts.len() < 3 {
                return Err(EngineError("cutout polygon needs at least 3 points".into()));
            }
            for (x, y) in pts {
                if !x.is_finite() || !y.is_finite() {
                    return Err(EngineError("cutout polygon coordinates must be finite".into()));
                }
            }
            let mut area2 = 0.0_f64;
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                area2 += x0 * y1 - x1 * y0;
            }
            if area2.abs() <= 1e-6 {
                return Err(EngineError("cutout polygon has zero area".into()));
            }
            let samples: Vec<Point> = pts.iter().map(|&(x, y)| Point::mm(x, y)).collect();
            let poly_pts: Vec<P> = samples.iter().map(|&p| P::from(p)).collect();
            let geom = GraphicGeom::Poly(samples);
            Ok((geom, Polys::ring(&poly_pts), "polygon"))
        }
    }
}

fn shape_inside_some_body(b: &Board, shape: &Polys) -> Result<(), EngineError> {
    let outline = chain(b);
    if outline.bodies.is_empty() {
        return Err(EngineError("board has no closed outline body".into()));
    }
    let inside = outline.bodies.iter().any(|body| {
        let mut body_polys = Polys::ring(&body.outer);
        for hole in &body.holes {
            body_polys.push_ring(hole);
        }
        let outside = difference(shape.clone(), body_polys, Rule::EvenOdd);
        outside.rings().iter().map(|r| ring_area(r).abs()).sum::<f64>() <= 1.0
    });
    if !inside {
        return Err(EngineError("cutout lies outside every board body".into()));
    }
    Ok(())
}

fn next_slot_reference(b: &Board) -> String {
    let mut n = 1usize;
    loop {
        let candidate = format!("SLOT{n}");
        if !b.footprints.iter().any(|f| f.reference == candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn copper_layers(b: &Board) -> LayerSet {
    let mut set = LayerSet::EMPTY;
    for l in &b.stack.layers {
        if let Some(id) = LayerId::from_name(&l.name)
            && id.is_copper()
        {
            set.insert(id);
        }
    }
    if set.is_empty() {
        LayerSet::all_copper()
    } else {
        set
    }
}

impl Engine {
    /// Add a closed internal cut-out shape on `Edge.Cuts` inside an existing board body.
    pub fn add_cutout(&mut self, shape: CutoutShape) -> Result<String, EngineError> {
        let (geom, poly, kind_name) = cutout_geometry(&shape)?;
        {
            let b = self.board()?;
            shape_inside_some_body(b, &poly)?;
        }
        let uuid = ticad_core::new_uuid();
        let g = Graphic {
            geom,
            layer: LayerId::EDGE_CUTS,
            width: EDGE_CUTS_STROKE_NM,
            filled: false,
            net: NetId::NONE,
            uuid,
        };
        self.apply(vec![Op::Add(Item::Graphic(g))])?;
        Ok(format!("added {kind_name} cut-out"))
    }

    /// Add a routed slot from `start` to `end` (in mm) with `width_nm` and `plated` attribute.
    ///
    /// Stored as a board-only footprint with a single oval `thru_hole` (if plated, with copper
    /// ring) or `np_thru_hole` (if unplated) pad so it appears once in fabrication data and
    /// survives the KiCad `.kicad_pcb` round trip.
    pub fn add_slot(
        &mut self,
        start: (f64, f64),
        end: (f64, f64),
        width_nm: Nm,
        plated: bool,
    ) -> Result<String, EngineError> {
        if !start.0.is_finite() || !start.1.is_finite() || !end.0.is_finite() || !end.1.is_finite() {
            return Err(EngineError("slot endpoints must be finite".into()));
        }
        if width_nm <= 0 {
            return Err(EngineError("slot width must be positive".into()));
        }
        let p0 = Point::mm(start.0, start.1);
        let p1 = Point::mm(end.0, end.1);

        let slot_poly = if p0 == p1 {
            circle_poly(start.0, start.1, (width_nm as f64) / 2e6)
        } else {
            stroke(&[P::from(p0), P::from(p1)], (width_nm as f64) * 0.5, Join::Round, End::Round)
        };

        let (reference, copper, ring) = {
            let b = self.board()?;
            shape_inside_some_body(b, &slot_poly)?;
            let ref_name = next_slot_reference(b);
            let copper = copper_layers(b);
            let ring = b.rules.min_annular_ring.max(MIN_PLATED_SLOT_RING_NM);
            (ref_name, copper, ring)
        };

        let center = Point::new((p0.x + p1.x) / 2, (p0.y + p1.y) / 2);
        let dx = (p1.x - p0.x) as f64;
        let dy = (p1.y - p0.y) as f64;
        let seg_len = (dx * dx + dy * dy).sqrt().round() as Nm;
        let angle = if seg_len == 0 {
            0.0
        } else {
            (-dy).atan2(dx).to_degrees().rem_euclid(360.0)
        };

        let drill_len = seg_len + width_nm;
        let drill = Drill {
            size: (drill_len, width_nm),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        };

        let mask_layers = LayerSet::single(LayerId::F_MASK).union(LayerSet::single(LayerId::B_MASK));
        let (kind, pad_size, layers, lib_id, value) = if plated {
            (
                PadKind::ThruHole,
                (drill_len + 2 * ring, width_nm + 2 * ring),
                copper.union(mask_layers),
                "ticad:Slot_Plated",
                "PlatedSlot",
            )
        } else {
            (
                PadKind::NpThruHole,
                (drill_len, width_nm),
                copper.union(mask_layers),
                "ticad:Slot_Unplated",
                "UnplatedSlot",
            )
        };

        let pad = Pad {
            number: "1".into(),
            kind,
            shape: PadShape::Oval,
            pos: center,
            angle,
            size: pad_size,
            drill: Some(drill),
            layers,
            net: NetId::NONE,
            clearance: None,
            mask_margin: None,
            mask_paste: MaskPaste::default(),
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: FabProperty::None,
            uuid: ticad_core::new_uuid(),
        };

        let fp = Footprint {
            lib_id: lib_id.to_owned(),
            reference: reference.clone(),
            value: value.to_owned(),
            pos: center,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![pad],
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs {
                mount: MountType::Other,
                board_only: true,
                exclude_from_pos_files: true,
                exclude_from_bom: true,
                ..Attrs::default()
            },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: ticad_core::new_uuid(),
        };

        self.apply(vec![Op::Add(Item::Footprint(fp))])?;
        let kind_label = if plated { "plated" } else { "unplated" };
        Ok(format!(
            "added {kind_label} slot {reference} from ({}, {}) to ({}, {}), width {}",
            start.0,
            start.1,
            end.0,
            end.1,
            crate::mm(width_nm)
        ))
    }
}
