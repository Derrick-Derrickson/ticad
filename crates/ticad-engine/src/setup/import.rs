//! Import set-up categories from another board file (T2.424, REQ_BRD_081, ARCH_EDIT_001).

use crate::{mm, Engine, EngineError, R};
use std::collections::HashSet;
use std::path::Path;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::annot::{dimension, dimstyle};
use ticad_model::reflect::Value;
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::{Board, LayerDef, LayerId, Via};

/// The set-up categories that `setup.import` can inspect and copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Layers,
    Stack,
    Rules,
    Netclasses,
    Defaults,
}

impl Category {
    fn as_str(self) -> &'static str {
        match self {
            Category::Layers => "layers",
            Category::Stack => "stack",
            Category::Rules => "rules",
            Category::Netclasses => "netclasses",
            Category::Defaults => "defaults",
        }
    }
}

fn parse_categories(text: &str) -> Result<Vec<Category>, String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for tok in text
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let cat = match tok.to_ascii_lowercase().as_str() {
            "layers" => Category::Layers,
            "stack" => Category::Stack,
            "rules" => Category::Rules,
            "netclasses" => Category::Netclasses,
            "defaults" => Category::Defaults,
            other => {
                return Err(format!(
                    "setup.import: unknown category '{other}' (valid: layers, stack, rules, netclasses, defaults)"
                ));
            }
        };
        if seen.insert(cat) {
            out.push(cat);
        }
    }
    Ok(out)
}

fn layer_objects_on(b: &Board, id: LayerId) -> usize {
    let copper_pos = |layer: LayerId| -> Option<usize> {
        let name = layer.name();
        b.stack
            .layers
            .iter()
            .filter(|l| l.kind == StackKind::Copper)
            .position(|l| l.name == name)
    };
    let via_hits = |v: &Via| match (copper_pos(v.layers.0), copper_pos(v.layers.1), copper_pos(id)) {
        (Some(a), Some(c), Some(p)) => p >= a.min(c) && p <= a.max(c),
        _ => v.layers.0 == id || v.layers.1 == id,
    };
    b.tracks.iter().filter(|t| t.layer == id).count()
        + b.vias.iter().filter(|v| via_hits(v)).count()
        + b.zones.iter().filter(|z| z.layers.contains(id)).count()
        + b.graphics.iter().filter(|g| g.layer == id).count()
        + b.texts.iter().filter(|t| t.layer == id).count()
        + b.dimensions.iter().filter(|d| d.layer == id).count()
        + b.leaders.iter().filter(|l| l.callout.layer == id).count()
        + b.tables.iter().filter(|t| t.layer == id).count()
        + b.barcodes.iter().filter(|bc| bc.layer == id).count()
        + b.footprints
            .iter()
            .map(|f| {
                f.pads.iter().filter(|p| p.layers.contains(id)).count()
                    + f.graphics.iter().filter(|g| g.layer == id).count()
            })
            .sum::<usize>()
}

fn validate_layers(dst: &Board, src: &Board, importing_stack: bool) -> Result<(), String> {
    if src.layers.is_empty() {
        return Err("setup.import: source board has no layers".into());
    }
    let src_ids: HashSet<LayerId> = src.layers.iter().map(|l| l.id).collect();
    let mut blocking = Vec::new();
    for l in &dst.layers {
        if !src_ids.contains(&l.id) {
            let count = layer_objects_on(dst, l.id);
            if count > 0 {
                blocking.push(format!("{} ({count} item(s))", l.name()));
            }
        }
    }
    if !blocking.is_empty() {
        return Err(format!(
            "setup.import: cannot import layers: would remove layer(s) holding items: {}",
            blocking.join(", ")
        ));
    }
    if !importing_stack {
        let src_names: HashSet<String> = src.layers.iter().map(|l| l.name()).collect();
        for l in dst.stack.layers.iter().filter(|l| l.kind == StackKind::Copper) {
            if !src_names.contains(&l.name) {
                return Err(format!(
                    "setup.import: cannot import layers: current stack copper layer {} is missing from source layers",
                    l.name
                ));
            }
        }
    }
    Ok(())
}

fn validate_stack(dst: &Board, src: &LayerStack, target_layers: &[LayerDef]) -> Result<(), String> {
    if src.layers.is_empty() {
        return Err("setup.import: source board has no layer stack".into());
    }
    let layer_names: HashSet<String> = target_layers.iter().map(|l| l.name()).collect();
    for l in src.layers.iter().filter(|l| l.kind == StackKind::Copper) {
        if !layer_names.contains(&l.name) {
            return Err(format!(
                "setup.import: cannot import stack: copper layer {} is not a layer on the target board",
                l.name
            ));
        }
    }
    let next_copper: HashSet<&str> = src
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .map(|l| l.name.as_str())
        .collect();
    let mut blocking = Vec::new();
    for l in dst.stack.layers.iter().filter(|l| l.kind == StackKind::Copper) {
        if !next_copper.contains(l.name.as_str())
            && let Some(id) = dst.layer_by_name(&l.name)
        {
            let count = layer_objects_on(dst, id);
            if count > 0 {
                blocking.push(format!("{} ({count} item(s))", l.name));
            }
        }
    }
    if !blocking.is_empty() {
        return Err(format!(
            "setup.import: cannot import stack: would remove copper layer(s) holding items: {}",
            blocking.join(", ")
        ));
    }
    Ok(())
}

fn describe_board(src: &Board) -> String {
    let copper_count = src
        .stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .count();
    let layer_names: Vec<String> = src.layers.iter().take(6).map(|l| l.name()).collect();
    let layer_more = if src.layers.len() > 6 {
        format!(", +{} more", src.layers.len() - 6)
    } else {
        String::new()
    };

    let nc_names: Vec<&str> = src.rules.netclasses().iter().map(|c| c.name.as_str()).collect();
    let nc_list = if nc_names.is_empty() {
        "(none)".to_owned()
    } else {
        nc_names.join(", ")
    };

    let custom_lines = src.custom_rules.lines().filter(|l| !l.trim().is_empty()).count();
    let tg = &src.text_graphic_defaults;

    [
        format!(
            "layers: {} layer(s) ({}{})",
            src.layers.len(),
            layer_names.join(", "),
            layer_more
        ),
        format!(
            "stack: {} layer(s) ({copper_count} copper), {}mm",
            src.stack.layers.len(),
            mm(src.stack.total_thickness())
        ),
        format!(
            "rules: clearance {}mm, track {}mm, via {}/{}mm, {} clearance pair(s), {} custom rule line(s)",
            mm(src.rules.clearance),
            mm(src.rules.track_width),
            mm(src.rules.via_size),
            mm(src.rules.via_drill),
            src.rules.clearance_pairs.len(),
            custom_lines
        ),
        format!("netclasses: {} net class(es) ({nc_list})", nc_names.len()),
        format!(
            "defaults: copper line {}mm, silk line {}mm, {} track/{} via/{} diffpair predefined size(s), dimension unit {}",
            mm(tg.copper.line_width),
            mm(tg.silk.line_width),
            src.sizes.track_widths.len(),
            src.sizes.via_sizes.len(),
            src.sizes.diff_pair_dimensions.len(),
            dimension::unit_name(src.dim_defaults.unit)
        ),
    ]
    .join("\n")
}

fn push_rules_ops(src: &Board, ops: &mut Vec<Op>) -> Result<(), String> {
    let r = &src.rules;
    let lengths = [
        ("rules.clearance", r.clearance),
        ("rules.track_width", r.track_width),
        ("rules.via_size", r.via_size),
        ("rules.via_drill", r.via_drill),
        ("rules.min_track_width", r.min_track_width),
        ("rules.min_clearance", r.min_clearance),
        ("rules.min_via_diameter", r.min_via_diameter),
        ("rules.min_through_hole", r.min_through_hole),
        ("rules.min_hole_clearance", r.min_hole_clearance),
        ("rules.min_copper_edge_clearance", r.min_copper_edge_clearance),
        ("rules.min_hole_to_hole", r.min_hole_to_hole),
        ("rules.min_annular_ring", r.min_annular_ring),
        ("rules.pad_to_mask", r.pad_to_mask),
        ("rules.min_silk_clearance", r.min_silk_clearance),
    ];
    for (path, val) in lengths {
        ops.push(Op::SetSetting { path: path.into(), value: Value::Length(val) });
    }
    ops.push(Op::SetSetting {
        path: "rules.min_resolved_spokes".into(),
        value: Value::Int(i64::from(r.min_resolved_spokes)),
    });
    let pairs_json = serde_json::to_string(&r.clearance_pairs).map_err(|e| e.to_string())?;
    ops.push(Op::SetSetting {
        path: "rules.clearance_pairs".into(),
        value: Value::Str(pairs_json),
    });
    ops.push(Op::SetSetting {
        path: "rules.custom_text".into(),
        value: Value::Str(src.custom_rules.clone()),
    });
    ops.push(Op::SetSetting {
        path: "rules.sets".into(),
        value: Value::Str(src.rule_sets.clone()),
    });
    Ok(())
}

fn push_defaults_ops(src: &Board, ops: &mut Vec<Op>) {
    ops.push(Op::SetBoardPart(BoardPart::TextGraphicDefaults(
        src.text_graphic_defaults.clone(),
    )));
    ops.push(Op::SetBoardPart(BoardPart::Sizes(src.sizes.clone())));
    let d = &src.dim_defaults;
    let dim_settings = [
        ("dimension.unit", Value::Str(dimension::unit_name(d.unit).to_owned())),
        ("dimension.precision", Value::Int(dimension::precision_int(d.precision))),
        ("dimension.prefix", Value::Str(d.prefix.clone())),
        ("dimension.suffix", Value::Str(d.suffix.clone())),
        ("dimension.arrow", Value::Str(dimstyle::arrow_name(d.arrow).to_owned())),
        ("dimension.arrow_size", Value::Length(d.arrow_size)),
        ("dimension.text_size", Value::Length(d.text_size)),
        ("dimension.text_offset", Value::Length(d.text_offset)),
        (
            "dimension.text_orientation",
            Value::Str(dimstyle::orientation_name(d.text_orientation).to_owned()),
        ),
        ("dimension.ext_offset", Value::Length(d.ext_offset)),
    ];
    for (path, value) in dim_settings {
        ops.push(Op::SetSetting { path: path.into(), value });
    }
}

impl Engine {
    /// Inspect or import selected set-up categories (`layers`, `stack`, `rules`, `netclasses`,
    /// `defaults`) from another board file opened read-only (`setup.import FILE [CATEGORIES]`).
    /// When `categories` is omitted or empty, lists what the source board holds in each category.
    pub fn setup_import(&mut self, file: &Path, categories: Option<&str>) -> R<String> {
        if file.as_os_str().is_empty() {
            return Err(EngineError("setup.import: file path must not be empty".into()));
        }
        // Ensure a target board is open before doing any work.
        let _ = self.board()?;
        // Read the source board read-only (no session, no journal, no writes).
        let (src, _) = ticad_model::read::load(file)
            .map_err(|e| EngineError(format!("setup.import: {}: {e}", file.display())))?;

        let cats_raw = categories.map(str::trim).filter(|s| !s.is_empty());
        let Some(cats_str) = cats_raw else {
            return Ok(describe_board(&src));
        };
        let cats = parse_categories(cats_str).map_err(EngineError)?;
        let importing_layers = cats.contains(&Category::Layers);
        let importing_stack = cats.contains(&Category::Stack);

        // Validate all requested categories against the target board before building ops, so
        // an incompatible category is refused whole and nothing is half-applied.
        let dst = self.board()?;
        if importing_layers {
            validate_layers(dst, &src, importing_stack).map_err(EngineError)?;
        }
        if importing_stack {
            let target_layers = if importing_layers { &src.layers } else { &dst.layers };
            validate_stack(dst, &src.stack, target_layers).map_err(EngineError)?;
        }

        let mut ops = Vec::new();
        for cat in &cats {
            match cat {
                Category::Layers => {
                    ops.push(Op::SetBoardPart(BoardPart::Layers(src.layers.clone())));
                }
                Category::Stack => {
                    ops.push(Op::SetBoardPart(BoardPart::Stack(Box::new(src.stack.clone()))));
                }
                Category::Rules => {
                    push_rules_ops(&src, &mut ops).map_err(EngineError)?;
                }
                Category::Netclasses => {
                    let mut classes = src.rules.netclasses().to_vec();
                    // The Default class carries the board's clearance, track width and via
                    // size, which are the rules category: without it they stay the board's.
                    if !cats.contains(&Category::Rules)
                        && let Some(d) = classes.iter_mut().find(|c| c.name == "Default")
                    {
                        let r = &dst.rules;
                        d.clearance = Some(r.clearance);
                        d.track_width = Some(r.track_width);
                        d.via_diameter = Some(r.via_size);
                        d.via_drill = Some(r.via_drill);
                    }
                    ops.push(Op::SetNetclasses { classes, net_to_class: src.rules.net_to_class().clone() });
                }
                Category::Defaults => {
                    push_defaults_ops(&src, &mut ops);
                }
            }
        }

        self.apply(ops)?;
        let names: Vec<&str> = cats.iter().map(|c| c.as_str()).collect();
        Ok(format!(
            "imported {} from {}",
            names.join(", "),
            file.display()
        ))
    }
}
