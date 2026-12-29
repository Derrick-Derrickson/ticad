//! Padstack validity (`padstack`, REQ_RUL_069) and items on disabled layers
//! (`item_on_disabled_layer`, REQ_RUL_074).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::{
    Board, Graphic, GraphicGeom, LayerId, LayerSet, Pad, PadKind, PadShape, Point, Shape,
};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

const FOOTPRINT_CHUNK: usize = 200;
const ITEM_CHUNK: usize = 2000;

/// Flags invalid padstacks: a plated hole without copper, a through-hole pad without a hole,
/// or a mismatched layer set (REQ_RUL_069).
pub struct PadstackValidityCheck;

impl Check for PadstackValidityCheck {
    fn id(&self) -> &'static str {
        "padstack"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        padstack_validity_in(ctx.board, scope, ctx.task)
    }
}

/// Flags objects placed on a layer that is not enabled in the board (REQ_RUL_074).
pub struct DisabledLayerCheck;

impl Check for DisabledLayerCheck {
    fn id(&self) -> &'static str {
        "item_on_disabled_layer"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        disabled_layer_in(ctx.board, scope, ctx.task)
    }
}

/// Registers padstack validity and disabled-layer DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(PadstackValidityCheck);
    reg.register(DisabledLayerCheck);
}

pub(crate) fn padstack_defect(p: &Pad) -> Option<&'static str> {
    if p.layers.is_empty() {
        return Some("pad has empty layer set");
    }

    match p.kind {
        PadKind::ThruHole => {
            let Some(drill) = &p.drill else {
                return Some("through-hole pad without a hole");
            };
            if drill.size.0 <= 0 || drill.size.1 <= 0 {
                return Some("through-hole pad without a hole");
            }
            let copper = p.layers.copper();
            if copper.is_empty() {
                return Some("plated hole without copper");
            }
            if !matches!(p.shape, PadShape::Custom { .. }) {
                let no_copper = copper.iter().all(|l| {
                    let sz = p.size_on(l);
                    sz.0 <= 0 || sz.1 <= 0 || drill.size.0 >= sz.0 || drill.size.1 >= sz.1
                });
                if no_copper {
                    return Some("plated hole without copper");
                }
            }
        }
        PadKind::NpThruHole => {
            let has_hole = p
                .drill
                .as_ref()
                .is_some_and(|d| d.size.0 > 0 && d.size.1 > 0);
            if !has_hole {
                return Some("through-hole pad without a hole");
            }
        }
        PadKind::Smd => {
            if p.drill.is_some() {
                return Some("SMD pad has a drill hole");
            }
            let copper = p.layers.copper();
            let front = copper.contains(LayerId::F_CU);
            let back = copper.contains(LayerId::B_CU);
            if front && back {
                return Some("SMD pad has copper on both sides");
            }
            if !front && !back {
                return Some("SMD pad has no outer copper layer");
            }
            let expected_cu = if front {
                LayerSet::single(LayerId::F_CU)
            } else {
                LayerSet::single(LayerId::B_CU)
            };
            if copper != expected_cu {
                return Some("SMD pad has inner copper layer");
            }
            let opposite_side_layers = if front {
                [LayerId::B_MASK, LayerId::B_PASTE, LayerId::B_ADHES]
            } else {
                [LayerId::F_MASK, LayerId::F_PASTE, LayerId::F_ADHES]
            };
            if opposite_side_layers.iter().any(|l| p.layers.contains(*l)) {
                return Some("SMD pad has copper and mask/paste on opposite sides");
            }
        }
        PadKind::Connect => {
            let copper = p.layers.copper();
            if copper.is_empty() {
                return Some("edge connector pad has no copper layer");
            }
            let front = copper.contains(LayerId::F_CU);
            let back = copper.contains(LayerId::B_CU);
            if !front && !back {
                return Some("edge connector pad has no outer copper layer");
            }
            if (p.layers.contains(LayerId::F_MASK) && !front)
                || (p.layers.contains(LayerId::B_MASK) && !back)
            {
                return Some("edge connector pad has mismatched mask layer");
            }
        }
        PadKind::Aperture => {
            if p.drill.is_some() {
                return Some("aperture pad has a drill hole");
            }
        }
    }

    None
}

pub(crate) fn padstack_validity_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fi in range {
            let fp = &b.footprints[fi];
            for (pi, pad) in fp.pads.iter().enumerate() {
                if let Some(region) = scope
                    && !region.contains(pad.pos)
                {
                    continue;
                }
                if let Some(defect) = padstack_defect(pad) {
                    out.push(Violation::new(
                        b,
                        "padstack",
                        defect,
                        vec![ItemRef::Pad {
                            fp: fi as u32,
                            pad: pi as u32,
                        }],
                        pad.pos,
                        None,
                        None,
                        None,
                    ));
                }
            }
        }
        out
    })
}

fn graphic_pos(g: &Graphic) -> Point {
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, .. }) => *a,
        GraphicGeom::Simple(Shape::Arc { start, .. }) => *start,
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center,
        GraphicGeom::Simple(Shape::Rect { a, .. }) => *a,
        GraphicGeom::Poly(pts) => pts.first().copied().unwrap_or_default(),
        GraphicGeom::Text { item, .. } => item.at,
    }
}

fn disabled_layer_violation(
    b: &Board,
    items: Vec<ItemRef>,
    pos: Point,
    layer: LayerId,
) -> Violation {
    Violation::new(
        b,
        "item_on_disabled_layer",
        format!("item on disabled layer {layer}"),
        items,
        pos,
        Some(layer),
        None,
        None,
    )
}

pub(crate) fn disabled_layer_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.layers.is_empty() {
        return Ok(Vec::new());
    }
    let mut enabled = LayerSet::EMPTY;
    for l in &b.layers {
        enabled.insert(l.id);
    }

    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));

    let mut out = par_chunks(b.tracks.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let t = &b.tracks[i];
            if !enabled.contains(t.layer) {
                let pos = t.endpoints().0;
                if in_scope(pos) {
                    v.push(disabled_layer_violation(
                        b,
                        vec![ItemRef::Track(i as u32)],
                        pos,
                        t.layer,
                    ));
                }
            }
        }
        v
    })?;

    for (i, via) in b.vias.iter().enumerate() {
        let bad_layer = if !enabled.contains(via.layers.0) {
            Some(via.layers.0)
        } else if !enabled.contains(via.layers.1) {
            Some(via.layers.1)
        } else {
            None
        };
        if let Some(layer) = bad_layer
            && in_scope(via.pos)
        {
            out.push(disabled_layer_violation(
                b,
                vec![ItemRef::Via(i as u32)],
                via.pos,
                layer,
            ));
        }
    }

    for (i, z) in b.zones.iter().enumerate() {
        if let Some(layer) = z.layers.iter().find(|l| !enabled.contains(*l)) {
            let pos = z.outline.first().and_then(|r| r.first()).copied().unwrap_or_default();
            if in_scope(pos) {
                out.push(disabled_layer_violation(
                    b,
                    vec![ItemRef::ZoneFill {
                        zone: i as u32,
                        fill: 0,
                    }],
                    pos,
                    layer,
                ));
            }
        }
    }

    for (i, g) in b.graphics.iter().enumerate() {
        if !enabled.contains(g.layer) {
            let pos = graphic_pos(g);
            if in_scope(pos) {
                out.push(disabled_layer_violation(
                    b,
                    vec![ItemRef::Graphic(i as u32)],
                    pos,
                    g.layer,
                ));
            }
        }
    }

    for (i, t) in b.texts.iter().enumerate() {
        if !enabled.contains(t.layer) && in_scope(t.at) {
            out.push(disabled_layer_violation(
                b,
                vec![ItemRef::Text(i as u32)],
                t.at,
                t.layer,
            ));
        }
    }

    for (i, c) in b.barcodes.iter().enumerate() {
        if !enabled.contains(c.layer) && in_scope(c.at) {
            out.push(disabled_layer_violation(
                b,
                vec![ItemRef::Barcode(i as u32)],
                c.at,
                c.layer,
            ));
        }
    }

    for d in b.dimensions.iter() {
        if !enabled.contains(d.layer) && in_scope(d.last[0]) {
            out.push(disabled_layer_violation(b, Vec::new(), d.last[0], d.layer));
        }
    }

    out.extend(par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for fi in range {
            let fp = &b.footprints[fi];
            for (pi, pad) in fp.pads.iter().enumerate() {
                if let Some(layer) = pad.layers.iter().find(|l| !enabled.contains(*l))
                    && in_scope(pad.pos)
                {
                    v.push(disabled_layer_violation(
                        b,
                        vec![ItemRef::Pad {
                            fp: fi as u32,
                            pad: pi as u32,
                        }],
                        pad.pos,
                        layer,
                    ));
                }
            }
            for (gi, g) in fp.graphics.iter().enumerate() {
                if !enabled.contains(g.layer) {
                    let pos = graphic_pos(g);
                    if in_scope(pos) {
                        v.push(disabled_layer_violation(
                            b,
                            vec![ItemRef::FpGraphic {
                                fp: fi as u32,
                                idx: gi as u32,
                            }],
                            pos,
                            g.layer,
                        ));
                    }
                }
            }
            for (bi, c) in fp.barcodes.iter().enumerate() {
                if !enabled.contains(c.layer) && in_scope(c.at) {
                    v.push(disabled_layer_violation(
                        b,
                        vec![ItemRef::FpBarcode {
                            fp: fi as u32,
                            idx: bi as u32,
                        }],
                        c.at,
                        c.layer,
                    ));
                }
            }
        }
        v
    })?);

    Ok(out)
}
