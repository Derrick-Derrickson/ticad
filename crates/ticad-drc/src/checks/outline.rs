//! Board outline layer checks: text/dimensions on `Edge.Cuts` (`text_on_edge_cuts`, REQ_RUL_075)
//! and missing, unclosed, or invalid board outline (`invalid_outline`, REQ_RUL_076).

use ticad_geom::contour::{chain, DefectKind};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::{Board, GraphicGeom, LayerId, Point, Shape};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

const ITEM_CHUNK: usize = 2000;
const FOOTPRINT_CHUNK: usize = 200;

/// Flags text or dimensions placed on the board outline layer (`Edge.Cuts`, REQ_RUL_075).
pub struct TextOnEdgeCutsCheck;

impl Check for TextOnEdgeCutsCheck {
    fn id(&self) -> &'static str {
        "text_on_edge_cuts"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        text_on_edge_cuts_in(ctx.board, scope, ctx.task)
    }
}

/// Flags a board outline that is missing, unclosed, or otherwise invalid (REQ_RUL_076).
pub struct InvalidOutlineCheck;

impl Check for InvalidOutlineCheck {
    fn id(&self) -> &'static str {
        "invalid_outline"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        if ctx.task.cancelled() {
            return Err(Cancelled);
        }
        Ok(invalid_outline(ctx.board, scope))
    }
}

/// Registers outline DRC checks (`text_on_edge_cuts` and `invalid_outline`).
pub fn register(reg: &mut Registry) {
    reg.register(TextOnEdgeCutsCheck);
    reg.register(InvalidOutlineCheck);
}

fn text_violation(b: &Board, items: Vec<ItemRef>, pos: Point) -> Violation {
    Violation::new(
        b,
        "text_on_edge_cuts",
        "text or dimension on Edge.Cuts layer",
        items,
        pos,
        Some(LayerId::EDGE_CUTS),
        None,
        None,
    )
}

pub(crate) fn text_on_edge_cuts_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));

    let mut out = par_chunks(b.texts.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let t = &b.texts[i];
            if t.layer == LayerId::EDGE_CUTS && in_scope(t.at) {
                v.push(text_violation(b, vec![ItemRef::Text(i as u32)], t.at));
            }
        }
        v
    })?;

    out.extend(par_chunks(b.graphics.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let g = &b.graphics[i];
            if g.layer == LayerId::EDGE_CUTS
                && let GraphicGeom::Text { item, .. } = &g.geom
                && in_scope(item.at)
            {
                v.push(text_violation(b, vec![ItemRef::Graphic(i as u32)], item.at));
            }
        }
        v
    })?);

    for d in b.dimensions.iter() {
        if d.layer == LayerId::EDGE_CUTS && in_scope(d.last[0]) {
            let mut viol = text_violation(b, Vec::new(), d.last[0]);
            if !d.uuid.is_empty() {
                viol.item_uuids.push(d.uuid.clone());
            }
            out.push(viol);
        }
    }

    out.extend(par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for fi in range {
            let fp = &b.footprints[fi];
            for (gi, g) in fp.board_graphics() {
                if g.layer == LayerId::EDGE_CUTS
                    && let GraphicGeom::Text { item, .. } = &g.geom
                    && in_scope(item.at)
                {
                    v.push(text_violation(
                        b,
                        vec![ItemRef::FpGraphic {
                            fp: fi as u32,
                            idx: gi as u32,
                        }],
                        item.at,
                    ));
                }
            }
            for f in fp.fields.iter().filter(|f| !f.visible && f.layer == LayerId::EDGE_CUTS) {
                let pos = f.position.rotated(fp.angle) + fp.pos;
                if in_scope(pos) {
                    let mut viol = text_violation(b, Vec::new(), pos);
                    if !fp.uuid.is_empty() {
                        viol.item_uuids.push(fp.uuid.clone());
                    }
                    v.push(viol);
                }
            }
        }
        v
    })?);

    Ok(out)
}

pub(crate) fn invalid_outline(b: &Board, scope: Region) -> Vec<Violation> {
    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let outline = chain(b);
    let mut out = Vec::new();

    if !outline.defects.is_empty() {
        for defect in &outline.defects {
            let pos = Point::new(defect.pos.x.round() as i64, defect.pos.y.round() as i64);
            if !in_scope(pos) {
                continue;
            }
            let rule = match defect.kind {
                DefectKind::OpenEnd => "unclosed board outline",
                DefectKind::SelfIntersection => "self-intersecting board outline",
                DefectKind::Overlap => "overlapping segments in board outline",
            };
            let items = edge_items_at(b, pos);
            out.push(Violation::new(
                b,
                "invalid_outline",
                rule,
                items,
                pos,
                Some(LayerId::EDGE_CUTS),
                None,
                None,
            ));
        }
    } else if outline.bodies.is_empty() && in_scope(Point::ZERO) {
        out.push(Violation::new(
            b,
            "invalid_outline",
            "missing board outline",
            Vec::new(),
            Point::ZERO,
            Some(LayerId::EDGE_CUTS),
            None,
            None,
        ));
    }

    out
}

fn pt_seg_dist(p: Point, a: Point, b: Point) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
    let px = a.x as f64 + t * dx;
    let py = a.y as f64 + t * dy;
    ((p.x as f64 - px).powi(2) + (p.y as f64 - py).powi(2)).sqrt()
}

fn edge_items_at(b: &Board, pos: Point) -> Vec<ItemRef> {
    const TOL_NM: f64 = 10_000.0;
    let mut items = Vec::new();
    for (i, g) in b.graphics.iter().enumerate() {
        if g.layer != LayerId::EDGE_CUTS {
            continue;
        }
        let hit = match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => pt_seg_dist(pos, *a, *b) <= TOL_NM,
            GraphicGeom::Simple(Shape::Arc { start, end, .. }) => {
                start.dist(pos) <= TOL_NM || end.dist(pos) <= TOL_NM
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                (center.dist(pos) - *radius as f64).abs() <= TOL_NM
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let min_x = a.x.min(b.x) as f64 - TOL_NM;
                let max_x = a.x.max(b.x) as f64 + TOL_NM;
                let min_y = a.y.min(b.y) as f64 - TOL_NM;
                let max_y = a.y.max(b.y) as f64 + TOL_NM;
                let px = pos.x as f64;
                let py = pos.y as f64;
                px >= min_x && px <= max_x && py >= min_y && py <= max_y
            }
            GraphicGeom::Poly(pts) => pts.iter().any(|p| p.dist(pos) <= TOL_NM),
            GraphicGeom::Text { .. } => false,
        };
        if hit {
            items.push(ItemRef::Graphic(i as u32));
        }
    }
    items
}
