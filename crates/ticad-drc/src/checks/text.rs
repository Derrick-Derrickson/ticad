//! Text dimension (REQ_RUL_088) and text mirroring per side (REQ_RUL_089) checks.

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::annot::vars::resolved_text;
use ticad_model::annot::TextItem;
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, NetId, Nm};
use ticad_rules::{Resolver, RuleKind};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, rules, Severity, Violation, DRC_EPSILON};

const TEXT_CHUNK: usize = 512;
const FOOTPRINT_CHUNK: usize = 128;

#[derive(Clone, Copy)]
enum DimKind {
    Height,
    Thickness,
}

#[derive(Clone, Copy)]
enum MirrorSide {
    Front,
    Back,
}

/// Checks silkscreen and copper text height against resolved `text_height` limits (REQ_RUL_088).
pub struct TextHeightCheck;

impl Check for TextHeightCheck {
    fn id(&self) -> &'static str {
        "text_height"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        check_dim_in(ctx.board, ctx.task, DimKind::Height)
    }
}

/// Checks silkscreen and copper text stroke thickness against resolved `text_thickness` limits (REQ_RUL_088).
pub struct TextThicknessCheck;

impl Check for TextThicknessCheck {
    fn id(&self) -> &'static str {
        "text_thickness"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        check_dim_in(ctx.board, ctx.task, DimKind::Thickness)
    }
}

/// Checks for mirrored text on front board layers (REQ_RUL_089).
pub struct MirroredTextOnFrontLayerCheck;

impl Check for MirroredTextOnFrontLayerCheck {
    fn id(&self) -> &'static str {
        "mirrored_text_on_front_layer"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        check_mirror_in(ctx.board, ctx.task, MirrorSide::Front)
    }
}

/// Checks for unmirrored text on back board layers (REQ_RUL_089).
pub struct NonMirroredTextOnBackLayerCheck;

impl Check for NonMirroredTextOnBackLayerCheck {
    fn id(&self) -> &'static str {
        "nonmirrored_text_on_back_layer"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        check_mirror_in(ctx.board, ctx.task, MirrorSide::Back)
    }
}

/// Registers the text dimension and mirroring DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(TextHeightCheck);
    reg.register(TextThicknessCheck);
    reg.register(MirroredTextOnFrontLayerCheck);
    reg.register(NonMirroredTextOnBackLayerCheck);
}

fn is_silk_or_copper(layer: LayerId) -> bool {
    layer.is_copper() || layer == LayerId::F_SILKS || layer == LayerId::B_SILKS
}

/// Matches `TextItem::layout`'s effective pen thickness (clamped to `min(h, w) / 4`).
fn effective_thickness(item: &TextItem) -> Nm {
    let m = item.size.0.min(item.size.1).max(0);
    let w = item.size.1.max(0);
    let raw_pen = if item.thickness > 0 {
        item.thickness
    } else if item.style.bold {
        w / 5
    } else {
        w / 8
    };
    raw_pen.min(m / 4)
}

fn for_each_visible_text_in(
    b: &Board,
    ctx: &dyn TaskCtx,
    f: impl Fn(ItemRef, Option<&Footprint>, LayerId, &TextItem, &mut Vec<Violation>) + Sync,
) -> Result<Vec<Violation>, Cancelled> {
    let mut out = par_chunks(b.texts.len(), TEXT_CHUNK, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let t = &b.texts[i];
            if !t.text.is_empty() {
                f(ItemRef::Text(i as u32), None, t.layer, t, &mut v);
            }
        }
        v
    })?;

    out.extend(par_chunks(b.graphics.len(), TEXT_CHUNK, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let g = &b.graphics[i];
            if let GraphicGeom::Text { item, .. } = &g.geom
                && !item.text.is_empty()
            {
                f(ItemRef::Graphic(i as u32), None, g.layer, item, &mut v);
            }
        }
        v
    })?);

    out.extend(par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |r| {
        let mut v = Vec::new();
        for fi in r {
            let fp = &b.footprints[fi];
            for (gi, g) in fp.board_graphics() {
                if let GraphicGeom::Text { item, .. } = &g.geom
                    && !item.text.is_empty()
                {
                    f(
                        ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 },
                        Some(fp),
                        g.layer,
                        item,
                        &mut v,
                    );
                }
            }
        }
        v
    })?);

    Ok(out)
}

fn check_dim_in(b: &Board, ctx: &dyn TaskCtx, kind: DimKind) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let (rule_kind_name, check_id, min_label, max_label) = match kind {
        DimKind::Height => ("text_height", "text_height", "minimum text height", "maximum text height"),
        DimKind::Thickness => (
            "text_thickness",
            "text_thickness",
            "minimum text thickness",
            "maximum text thickness",
        ),
    };
    let rule_kind = RuleKind::Other(rule_kind_name.to_owned());

    for_each_visible_text_in(b, ctx, |it, fp, layer, item, out| {
        if !is_silk_or_copper(layer) {
            return;
        }
        // Pen-width thickness applies only to stroke-font text; outline fonts ignore `item.thickness`.
        if matches!(kind, DimKind::Thickness) && item.font.is_some() {
            return;
        }
        let prims = ticad_geom::index::text_prims(&resolved_text(b, fp, item));
        let s = rules::Subject { item: it, net: NetId(0), prims: &prims };
        let (min, max, custom_rule, sev) = res.item_limits_rule(b, &rule_kind, s, Some(layer));
        let actual = match kind {
            DimKind::Height => item.size.0,
            DimKind::Thickness => effective_thickness(item),
        };
        let bad_min = min.is_some_and(|m| (actual as f64) < m as f64 - DRC_EPSILON);
        let bad_max = max.is_some_and(|m| (actual as f64) > m as f64 + DRC_EPSILON);
        if (bad_min || bad_max) && sev != Severity::Ignore {
            let rule = custom_rule.unwrap_or(if bad_min { min_label } else { max_label });
            out.push(
                Violation::new(
                    b,
                    check_id,
                    rule,
                    vec![it],
                    item.at,
                    Some(layer),
                    if bad_min { min } else { max },
                    Some(actual),
                )
                .with_severity(sev),
            );
        }
    })
}

fn check_mirror_in(
    b: &Board,
    ctx: &dyn TaskCtx,
    side: MirrorSide,
) -> Result<Vec<Violation>, Cancelled> {
    for_each_visible_text_in(b, ctx, |it, _fp, layer, item, out| {
        let (check_id, rule, matches) = match side {
            MirrorSide::Front => (
                "mirrored_text_on_front_layer",
                "mirrored text on front layer",
                layer.is_front() && item.style.mirrored,
            ),
            MirrorSide::Back => (
                "nonmirrored_text_on_back_layer",
                "non-mirrored text on back layer",
                layer.is_back() && !item.style.mirrored,
            ),
        };
        if matches {
            out.push(
                Violation::new(b, check_id, rule, vec![it], item.at, Some(layer), None, None)
                    .with_severity(Severity::Warning),
            );
        }
    })
}
