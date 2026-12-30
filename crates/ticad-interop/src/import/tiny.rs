//! A tiny text board format (`#!ticad-test-board`) that exercises [`Importer`], [`LayerMap`],
//! and [`ImportReport`].

use std::collections::BTreeSet;
use std::path::Path;
use ticad_model::units::{mm_f64, parse_mm};
use ticad_model::{
    Board, Graphic, GraphicGeom, LayerDef, LayerId, NetId, Nm, Point, Shape, Track, TrackGeom,
};

use super::layermap::{auto_map, ForeignLayer, LayerFunction};
use super::report::ImportReport;
use super::{ImportError, ImportOptions, Importer, LayerPreview};

const MAGIC: &str = "#!ticad-test-board";

/// Importer for the tiny test board format (`#!ticad-test-board`).
pub struct TinyImporter;

impl Importer for TinyImporter {
    fn id(&self) -> &'static str {
        "tiny"
    }

    fn name(&self) -> &'static str {
        "Tiny Test Board"
    }

    fn probe(&self, head: &[u8]) -> bool {
        let s = std::str::from_utf8(head).unwrap_or("");
        let trimmed = s.trim_start_matches('\u{feff}').trim_start();
        trimmed.starts_with(MAGIC)
    }

    fn import(&self, path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), ImportError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        let file_label = path.display().to_string();
        import_tiny_str(&text, Some(&file_label), options).map_err(|e| ImportError(format!("{file_label}: {e}")))
    }

    fn layers(&self, path: &Path) -> Result<Vec<LayerPreview>, ImportError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
        let trimmed = text.trim_start_matches('\u{feff}');
        let declared = declared_layers(trimmed);
        let matched = auto_map(&declared);
        let mut layers: Vec<LayerPreview> = Vec::new();
        for fl in &declared {
            if layers.iter().all(|l| l.name != fl.name) {
                layers.push(LayerPreview {
                    name: fl.name.clone(),
                    matched: matched.resolve(&fl.name),
                    objects: 0,
                });
            }
        }
        for line in trimmed.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() != Some("track") {
                continue;
            }
            let Some(name) = parts.next() else { continue };
            match layers.iter_mut().find(|l| l.name == name) {
                Some(l) => l.objects += 1,
                // A track may name a native layer without a `layer` line.
                None => layers.push(LayerPreview {
                    name: name.to_owned(),
                    matched: LayerId::from_name(name),
                    objects: 1,
                }),
            }
        }
        Ok(layers)
    }
}

/// The layers named by the file's `layer` lines.
fn declared_layers(text: &str) -> Vec<ForeignLayer> {
    let mut foreign_layers = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if parts.next() == Some("layer")
            && let Some(name) = parts.next()
        {
            let mut fl = ForeignLayer::new(name);
            if let Some(func_str) = parts.next()
                && let Some(func) = parse_layer_function(func_str)
            {
                fl = fl.with_function(func);
            }
            foreign_layers.push(fl);
        }
    }
    foreign_layers
}

/// Parse a tiny test board from text.
pub fn import_tiny_str(
    text: &str,
    source_name: Option<&str>,
    options: &ImportOptions,
) -> Result<(Board, ImportReport), ImportError> {
    let trimmed = text.trim_start_matches('\u{feff}');
    let mut lines = trimmed.lines().enumerate();
    let Some((_, first)) = lines.find(|(_, l)| !l.trim().is_empty()) else {
        return Err(ImportError("empty tiny test board".into()));
    };
    if !first.trim().starts_with(MAGIC) {
        return Err(ImportError(format!(
            "expected '{MAGIC}' header, found '{}'",
            first.trim()
        )));
    }

    // First pass: collect foreign layers so auto_map can resolve them.
    let foreign_layers = declared_layers(trimmed);

    let mut resolved_map = if options.auto_map_unlisted {
        auto_map(&foreign_layers)
    } else {
        Default::default()
    };
    resolved_map.apply_overrides(&options.layer_map);

    let mut board = Board::new();
    let mut report = ImportReport::new("tiny");
    if let Some(src) = source_name {
        report = report.with_source(src);
    }

    // Ensure standard layers and all mapped layers exist on the board.
    let mut defined_layers: BTreeSet<LayerId> = BTreeSet::new();
    for id in [LayerId::F_CU, LayerId::B_CU, LayerId::EDGE_CUTS] {
        defined_layers.insert(id);
    }
    for fl in &foreign_layers {
        if let Some(id) = resolved_map.resolve(&fl.name) {
            defined_layers.insert(id);
        }
    }
    for &id in &defined_layers {
        let kind = if id.is_copper() { "signal" } else { "user" };
        board.layers.push(LayerDef {
            id,
            kind: kind.to_owned(),
            user_name: None,
            function: None,
        });
    }

    let mut uuid_seq = 1u64;
    let mut next_uuid = || {
        let id = format!("00000000-0000-4000-8000-{uuid_seq:012x}");
        uuid_seq += 1;
        id
    };

    let loc = |line_no: usize, item_path: &str| {
        let mut l = crate::loss::SourceLocation::line(line_no).with_item_path(item_path);
        if let Some(src) = source_name {
            l = l.in_file(src);
        }
        l
    };

    for (idx, raw) in trimmed.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks[0] {
            "layer" => {
                let Some(name) = toks.get(1) else {
                    return Err(ImportError(format!("line {line_no}: expected layer name")));
                };
                if resolved_map.is_dropped(name) {
                    report.drop_object(
                        format!("layer:{name}"),
                        loc(line_no, &format!("layer/{name}")),
                        "layer explicitly dropped by layer mapping",
                    );
                } else if resolved_map.resolve(name).is_none() {
                    report.drop_object(
                        format!("layer:{name}"),
                        loc(line_no, &format!("layer/{name}")),
                        "foreign layer has no native layer mapping",
                    );
                }
            }
            "net" => {
                let Some(name) = toks.get(1) else {
                    return Err(ImportError(format!("line {line_no}: expected net name")));
                };
                board.intern_net(name);
                report.imported_objects += 1;
            }
            "track" => {
                if toks.len() < 7 {
                    return Err(ImportError(format!(
                        "line {line_no}: expected 'track <layer> <x1> <y1> <x2> <y2> <width> [net]'"
                    )));
                }
                let layer_name = toks[1];
                let Some(layer) = resolved_map.resolve(layer_name).or_else(|| {
                    LayerId::from_name(layer_name)
                        .filter(|_| !resolved_map.is_dropped(layer_name))
                }) else {
                    report.drop_object(
                        format!("track:{layer_name}"),
                        loc(line_no, &format!("track/{layer_name}")),
                        format!("track on unmapped or dropped layer '{layer_name}'"),
                    );
                    continue;
                };
                if !defined_layers.contains(&layer) {
                    let kind = if layer.is_copper() { "signal" } else { "user" };
                    board.layers.push(LayerDef {
                        id: layer,
                        kind: kind.to_owned(),
                        user_name: None,
                        function: None,
                    });
                    defined_layers.insert(layer);
                }
                let x1 = parse_mm_tok(toks[2], line_no)?;
                let y1 = parse_mm_tok(toks[3], line_no)?;
                let x2 = parse_mm_tok(toks[4], line_no)?;
                let y2 = parse_mm_tok(toks[5], line_no)?;
                let width = parse_mm_tok(toks[6], line_no)?;
                let net = match toks.get(7) {
                    Some(n) => board.intern_net(n),
                    None => NetId::NONE,
                };
                board.tracks.push(Track {
                    geom: TrackGeom::Segment {
                        a: Point::new(x1, y1),
                        b: Point::new(x2, y2),
                    },
                    width,
                    layer,
                    net,
                    locked: false,
                    uuid: next_uuid(),
                });
                report.imported_objects += 1;
            }
            "outline" => {
                if toks.len() < 5 {
                    return Err(ImportError(format!(
                        "line {line_no}: expected 'outline <x1> <y1> <x2> <y2>'"
                    )));
                }
                let x1 = parse_mm_tok(toks[1], line_no)?;
                let y1 = parse_mm_tok(toks[2], line_no)?;
                let x2 = parse_mm_tok(toks[3], line_no)?;
                let y2 = parse_mm_tok(toks[4], line_no)?;
                board.graphics.push(Graphic {
                    geom: GraphicGeom::Simple(Shape::Rect {
                        a: Point::new(x1, y1),
                        b: Point::new(x2, y2),
                    }),
                    layer: LayerId::EDGE_CUTS,
                    width: mm_f64(0.1),
                    filled: false,
                    net: NetId::NONE,
                    uuid: next_uuid(),
                });
                report.imported_objects += 1;
            }
            "rule" => {
                let name = toks.get(1).copied().unwrap_or("unnamed");
                if name == "clearance"
                    && let Some(val_str) = toks.get(2)
                    && let Some(nm) = parse_mm(val_str.trim_end_matches("mm"))
                {
                    std::sync::Arc::make_mut(&mut board.rules).clearance = nm;
                    report.imported_rules += 1;
                } else {
                    let reason = if toks.len() > 2 {
                        toks[2..].join(" ")
                    } else {
                        "unsupported design rule".to_owned()
                    };
                    report.drop_rule(name, loc(line_no, &format!("rule/{name}")), reason);
                }
            }
            "approx_object" => {
                let item = toks.get(1).copied().unwrap_or("object");
                let reason = if toks.len() > 2 {
                    toks[2..].join(" ")
                } else {
                    "approximated on import".to_owned()
                };
                report.approx_object(item, loc(line_no, &format!("object/{item}")), reason);
            }
            "approx_rule" => {
                let item = toks.get(1).copied().unwrap_or("rule");
                let reason = if toks.len() > 2 {
                    toks[2..].join(" ")
                } else {
                    "approximated design rule".to_owned()
                };
                report.approx_rule(item, loc(line_no, &format!("rule/{item}")), reason);
            }
            other => {
                let reason = if toks.len() > 1 {
                    format!("unsupported item '{}': {}", other, toks[1..].join(" "))
                } else {
                    format!("unsupported item '{other}'")
                };
                report.drop_object(other, loc(line_no, &format!("object/{other}")), reason);
            }
        }
    }

    Ok((board, report))
}

fn parse_mm_tok(tok: &str, line_no: usize) -> Result<Nm, ImportError> {
    parse_mm(tok.trim_end_matches("mm"))
        .ok_or_else(|| ImportError(format!("line {line_no}: invalid mm value '{tok}'")))
}

fn parse_layer_function(s: &str) -> Option<LayerFunction> {
    match s {
        "TopCopper" => Some(LayerFunction::TopCopper),
        "BottomCopper" => Some(LayerFunction::BottomCopper),
        "TopSolderMask" => Some(LayerFunction::TopSolderMask),
        "BottomSolderMask" => Some(LayerFunction::BottomSolderMask),
        "TopSilkscreen" => Some(LayerFunction::TopSilkscreen),
        "BottomSilkscreen" => Some(LayerFunction::BottomSilkscreen),
        "TopPaste" => Some(LayerFunction::TopPaste),
        "BottomPaste" => Some(LayerFunction::BottomPaste),
        "TopCourtyard" => Some(LayerFunction::TopCourtyard),
        "BottomCourtyard" => Some(LayerFunction::BottomCourtyard),
        "TopFab" => Some(LayerFunction::TopFab),
        "BottomFab" => Some(LayerFunction::BottomFab),
        "Outline" => Some(LayerFunction::Outline),
        "Margin" => Some(LayerFunction::Margin),
        "Drawings" => Some(LayerFunction::Drawings),
        "Comments" => Some(LayerFunction::Comments),
        "Mechanical" => Some(LayerFunction::Mechanical),
        _ => {
            if let Some(n) = s
                .strip_prefix("InnerCopper(")
                .and_then(|r| r.strip_suffix(')'))
                && let Ok(idx) = n.parse::<u8>()
            {
                return Some(LayerFunction::InnerCopper(idx));
            }
            None
        }
    }
}
