//! Custom assertion rules DRC check (REQ_RUL_015, ARCH_DRC_001).

use ticad_geom::index::{graphic_prims, pad_prims, text_prims, track_prims};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::Prim;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, LayerSet, NetId, Point};
use ticad_rules::model::LayerSel;
use ticad_rules::scope::{Ctx as RuleCtx, Expr, Subject};
use ticad_rules::Severity;
use ticad_sexpr::Sexpr;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{anchor, par_chunks, Violation};

const ITEM_CHUNK: usize = 2000;
const FP_CHUNK: usize = 200;

/// Evaluates user-defined `(constraint assertion "expr")` rules against board objects.
pub struct AssertionCheck;

impl Check for AssertionCheck {
    fn id(&self) -> &'static str {
        "assertion"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        assertion_in(ctx.board, scope, ctx.task)
    }
}

/// Registers the custom assertion rules check.
pub fn register(reg: &mut Registry) {
    reg.register(AssertionCheck);
}

struct AssertionRule {
    label: String,
    layer: LayerSel,
    condition: Option<Expr>,
    expr: Expr,
    severity: Severity,
}

enum ItemLayers<'a> {
    Single(LayerId),
    Set(&'a LayerSet),
    AllCopper,
}

impl ItemLayers<'_> {
    fn matches(&self, sel: &LayerSel, b: &Board) -> bool {
        match sel {
            LayerSel::Any => true,
            LayerSel::Outer => self.any_layer(b, |l| l == LayerId::F_CU || l == LayerId::B_CU),
            LayerSel::Inner => {
                self.any_layer(b, |l| l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU && b.copper_layers().contains(l))
            }
            LayerSel::One(target) => self.any_layer(b, |l| l == *target),
        }
    }

    fn any_layer(&self, b: &Board, pred: impl Fn(LayerId) -> bool) -> bool {
        match self {
            ItemLayers::Single(l) => pred(*l),
            ItemLayers::Set(set) => set.iter().any(pred),
            ItemLayers::AllCopper => b.copper_layers().iter().any(pred),
        }
    }
}

fn blank_comments(src: &str) -> String {
    let mut b = src.as_bytes().to_vec();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                i += 1;
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    b[i] = b' ';
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    String::from_utf8(b).unwrap_or_else(|_| src.to_owned())
}

fn parse_layer_sel(r: &Sexpr) -> LayerSel {
    match r.child_str("layer") {
        None => LayerSel::Any,
        Some("outer") => LayerSel::Outer,
        Some("inner") => LayerSel::Inner,
        Some(name) => LayerId::from_name(name).map_or(LayerSel::Any, LayerSel::One),
    }
}

fn parse_severity(r: &Sexpr) -> Severity {
    match r.child_str("severity") {
        Some("ignore") => Severity::Ignore,
        Some("warning") => Severity::Warning,
        _ => Severity::Error,
    }
}

fn syntax_violation(b: &Board, label: impl Into<String>, severity: Severity) -> Violation {
    Violation::new(b, "assertion", label, Vec::new(), Point::ZERO, None, None, None).with_severity(severity)
}

fn parse_assertion_rules(b: &Board) -> (Vec<AssertionRule>, Vec<Violation>) {
    if b.custom_rules.trim().is_empty() {
        return (Vec::new(), Vec::new());
    }
    let wrapped = format!("(rules {})", blank_comments(&b.custom_rules));
    let root = match ticad_sexpr::parse(&wrapped) {
        Ok(r) => r,
        Err(e) => {
            return (Vec::new(), vec![syntax_violation(b, format!("custom_rules: {e}"), Severity::Error)]);
        }
    };

    let mut rules = Vec::new();
    let mut errors = Vec::new();

    for r in root.children("rule") {
        if r.child_str("enabled") == Some("no") {
            continue;
        }
        let severity = parse_severity(r);
        if severity == Severity::Ignore {
            continue;
        }
        let assertion_constraints: Vec<&Sexpr> = r
            .children("constraint")
            .filter(|c| c.arg(0).and_then(|a| a.as_str()) == Some("assertion"))
            .collect();
        if assertion_constraints.is_empty() {
            continue;
        }

        let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("");
        let layer = parse_layer_sel(r);
        let rule_msg = r.child_str("message");

        let condition = match r.child_str("condition") {
            None => None,
            Some(cond_str) => match Expr::parse(cond_str) {
                Ok(e) => Some(e),
                Err(e) => {
                    errors.push(syntax_violation(b, format!("{name}: condition {cond_str:?}: {e}"), severity));
                    continue;
                }
            },
        };

        for c in assertion_constraints {
            let expr_str = c.args().iter().skip(1).find_map(|a| a.as_str());
            let msg = c.child_str("message").or(rule_msg);
            let Some(expr_str) = expr_str else {
                errors.push(syntax_violation(b, format!("{name}: missing assertion expression"), severity));
                continue;
            };
            match Expr::parse(expr_str) {
                Ok(expr) => {
                    let label = match msg {
                        Some(m) if !m.is_empty() => format!("{name}: {m}"),
                        _ => name.to_owned(),
                    };
                    rules.push(AssertionRule { label, layer: layer.clone(), condition: condition.clone(), expr, severity });
                }
                Err(e) => {
                    errors.push(syntax_violation(b, format!("{name}: {e}"), severity));
                }
            }
        }
    }

    (rules, errors)
}

fn single_layer(set: &LayerSet) -> Option<LayerId> {
    let mut it = set.iter();
    let first = it.next()?;
    it.next().is_none().then_some(first)
}

#[allow(clippy::too_many_arguments)]
fn eval_item(
    b: &Board,
    rules: &[AssertionRule],
    scope: Region,
    item: ItemRef,
    net: NetId,
    prims: &[Prim],
    pos: Point,
    layer: Option<LayerId>,
    layers: &ItemLayers<'_>,
    out: &mut Vec<Violation>,
) {
    if let Some(reg) = scope
        && !reg.contains(pos)
    {
        return;
    }
    let rctx = RuleCtx {
        b,
        a: Subject { item, net, prims },
        bb: None,
        layer,
        cache: None,
        maybe: None,
    };
    for rule in rules {
        if !layers.matches(&rule.layer, b) {
            continue;
        }
        if let Some(cond) = &rule.condition
            && !rctx.matches(cond)
        {
            continue;
        }
        if rctx.matches(&rule.expr) {
            out.push(
                Violation::new(b, "assertion", rule.label.as_str(), vec![item], pos, layer, None, None)
                    .with_severity(rule.severity),
            );
        }
    }
}

pub(crate) fn assertion_in(b: &Board, scope: Region, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let (rules, mut out) = parse_assertion_rules(b);
    if let Some(reg) = scope {
        out.retain(|v| reg.contains(v.pos));
    }
    if rules.is_empty() {
        return Ok(out);
    }

    out.extend(par_chunks(b.tracks.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let t = &b.tracks[i];
            let prims = track_prims(t);
            let pos = t.endpoints().0;
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::Track(i as u32),
                t.net,
                &prims,
                pos,
                Some(t.layer),
                &ItemLayers::Single(t.layer),
                &mut v,
            );
        }
        v
    })?);

    out.extend(par_chunks(b.vias.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let via = &b.vias[i];
            let prim = [Prim::Cap { a: via.pos.into(), b: via.pos.into(), r: via.size as f64 / 2.0 }];
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::Via(i as u32),
                via.net,
                &prim,
                via.pos,
                None,
                &ItemLayers::AllCopper,
                &mut v,
            );
        }
        v
    })?);

    out.extend(par_chunks(b.footprints.len(), FP_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            for (pad_idx, pad) in fp.pads.iter().enumerate() {
                let prims = pad_prims(pad);
                let layer = single_layer(&pad.layers);
                eval_item(
                    b,
                    &rules,
                    scope,
                    ItemRef::Pad { fp: fp_idx as u32, pad: pad_idx as u32 },
                    pad.net,
                    &prims,
                    pad.pos,
                    layer,
                    &ItemLayers::Set(&pad.layers),
                    &mut v,
                );
            }
            for (g_idx, g) in fp.graphics.iter().enumerate() {
                let prims = graphic_prims(g);
                let pos = anchor(&prims);
                eval_item(
                    b,
                    &rules,
                    scope,
                    ItemRef::FpGraphic { fp: fp_idx as u32, idx: g_idx as u32 },
                    g.net,
                    &prims,
                    pos,
                    Some(g.layer),
                    &ItemLayers::Single(g.layer),
                    &mut v,
                );
            }
            for (c_idx, c) in fp.barcodes.iter().enumerate() {
                eval_item(
                    b,
                    &rules,
                    scope,
                    ItemRef::FpBarcode { fp: fp_idx as u32, idx: c_idx as u32 },
                    NetId::NONE,
                    &[],
                    c.at,
                    Some(c.layer),
                    &ItemLayers::Single(c.layer),
                    &mut v,
                );
            }
        }
        v
    })?);

    out.extend(par_chunks(b.zones.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let z = &b.zones[i];
            let pos = z.outline.first().and_then(|ring| ring.first()).copied().unwrap_or(Point::ZERO);
            let layer = single_layer(&z.layers);
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::ZoneFill { zone: i as u32, fill: 0 },
                z.net,
                &[],
                pos,
                layer,
                &ItemLayers::Set(&z.layers),
                &mut v,
            );
        }
        v
    })?);

    out.extend(par_chunks(b.graphics.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let g = &b.graphics[i];
            let prims = graphic_prims(g);
            let pos = anchor(&prims);
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::Graphic(i as u32),
                g.net,
                &prims,
                pos,
                Some(g.layer),
                &ItemLayers::Single(g.layer),
                &mut v,
            );
        }
        v
    })?);

    out.extend(par_chunks(b.texts.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let t = &b.texts[i];
            let prims = text_prims(t);
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::Text(i as u32),
                NetId::NONE,
                &prims,
                t.at,
                Some(t.layer),
                &ItemLayers::Single(t.layer),
                &mut v,
            );
        }
        v
    })?);

    out.extend(par_chunks(b.barcodes.len(), ITEM_CHUNK, ctx, |range| {
        let mut v = Vec::new();
        for i in range {
            let c = &b.barcodes[i];
            eval_item(
                b,
                &rules,
                scope,
                ItemRef::Barcode(i as u32),
                NetId::NONE,
                &[],
                c.at,
                Some(c.layer),
                &ItemLayers::Single(c.layer),
                &mut v,
            );
        }
        v
    })?);

    Ok(out)
}
