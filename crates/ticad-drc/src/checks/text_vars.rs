//! Unresolved text variable DRC check (`unresolved_variable`, REQ_RUL_117).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::annot::vars::{unresolved_vars, unresolved_vars_in_str};
use ticad_model::{Board, GraphicGeom, LayerId, Point};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Severity, Violation};

const TEXT_CHUNK: usize = 200;
const FOOTPRINT_CHUNK: usize = 100;

/// Flags text items, footprint texts/fields, barcodes, leaders, and tables containing a variable
/// or field reference that does not resolve.
pub struct UnresolvedTextVarsCheck;

impl Check for UnresolvedTextVarsCheck {
    fn id(&self) -> &'static str {
        "unresolved_variable"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        unresolved_text_vars_in(ctx.board, scope, ctx.task)
    }
}

/// Registers the unresolved text variable DRC check.
pub fn register(reg: &mut Registry) {
    reg.register(UnresolvedTextVarsCheck);
}

fn rule_message(vars: &[String]) -> String {
    format!("unresolved text variable: {}", vars.join(", "))
}

fn make_violation(
    b: &Board,
    items: Vec<ItemRef>,
    pos: Point,
    layer: Option<LayerId>,
    vars: &[String],
) -> Violation {
    Violation::new(b, "unresolved_variable", rule_message(vars), items, pos, layer, None, None)
        .with_severity(Severity::Error)
}

pub(crate) fn unresolved_text_vars_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let in_scope = |p: Point| scope.is_none_or(|r| r.contains(p));
    let mut out = Vec::new();

    out.extend(par_chunks(b.texts.len(), TEXT_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let t = &b.texts[i];
            if !in_scope(t.at) {
                continue;
            }
            let vars = unresolved_vars(b, t, None);
            if !vars.is_empty() {
                v.push(make_violation(b, vec![ItemRef::Text(i as u32)], t.at, Some(t.layer), &vars));
            }
        }
        v
    })?);

    for (i, g) in b.graphics.iter().enumerate() {
        if let GraphicGeom::Text { item, .. } = &g.geom
            && in_scope(item.at)
        {
            let vars = unresolved_vars(b, item, None);
            if !vars.is_empty() {
                out.push(make_violation(b, vec![ItemRef::Graphic(i as u32)], item.at, Some(g.layer), &vars));
            }
        }
    }

    for (i, c) in b.barcodes.iter().enumerate() {
        if !in_scope(c.at) {
            continue;
        }
        let vars = unresolved_vars_in_str(b, None, c.layer, &c.content);
        if !vars.is_empty() {
            out.push(make_violation(b, vec![ItemRef::Barcode(i as u32)], c.at, Some(c.layer), &vars));
        }
    }

    for l in b.leaders.iter() {
        if !in_scope(l.callout.at) {
            continue;
        }
        let vars = unresolved_vars(b, &l.callout, None);
        if !vars.is_empty() {
            let mut v = make_violation(b, Vec::new(), l.callout.at, Some(l.callout.layer), &vars);
            v.item_uuids = vec![l.uuid.clone()];
            out.push(v);
        }
    }

    for tbl in b.tables.iter() {
        if !in_scope(tbl.at) {
            continue;
        }
        let mut vars = Vec::new();
        for cell in &tbl.cells {
            if cell.span != (0, 0) {
                vars.extend(unresolved_vars_in_str(b, None, tbl.layer, &cell.text));
            }
        }
        if !vars.is_empty() {
            let mut v = make_violation(b, Vec::new(), tbl.at, Some(tbl.layer), &vars);
            v.item_uuids = vec![tbl.uuid.clone()];
            out.push(v);
        }
    }

    out.extend(par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for fi in range {
            let fp = &b.footprints[fi];
            for (gi, g) in fp.board_graphics() {
                if let GraphicGeom::Text { item, .. } = &g.geom
                    && in_scope(item.at)
                {
                    let vars = unresolved_vars(b, item, Some(fp));
                    if !vars.is_empty() {
                        v.push(make_violation(
                            b,
                            vec![ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }],
                            item.at,
                            Some(g.layer),
                            &vars,
                        ));
                    }
                }
            }
            // Visible properties are already represented in `fp.graphics`; check hidden fields here.
            if in_scope(fp.pos) {
                for field in fp.fields.iter().filter(|f| !f.visible) {
                    let vars = unresolved_vars_in_str(b, Some(fp), field.layer, &field.text);
                    if !vars.is_empty() {
                        let mut viol = make_violation(b, Vec::new(), fp.pos, Some(field.layer), &vars);
                        viol.item_uuids = vec![fp.uuid.clone()];
                        v.push(viol);
                    }
                }
            }
            for (bi, c) in fp.barcodes.iter().enumerate() {
                let pos = fp.pos + c.at;
                if !in_scope(pos) {
                    continue;
                }
                let vars = unresolved_vars_in_str(b, Some(fp), c.layer, &c.content);
                if !vars.is_empty() {
                    v.push(make_violation(
                        b,
                        vec![ItemRef::FpBarcode { fp: fi as u32, idx: bi as u32 }],
                        pos,
                        Some(c.layer),
                        &vars,
                    ));
                }
            }
        }
        v
    })?);

    Ok(out)
}
