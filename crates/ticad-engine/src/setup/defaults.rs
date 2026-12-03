//! Predefined routing sizes (`setup.sizes`) and per-layer-class text/graphics defaults
//! (T2.422, REQ_BRD_072, REQ_BRD_073).

use crate::{mm, Engine, EngineError, R};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::annot::{TextItem, TextStyle};
use ticad_model::board::{Graphic, GraphicGeom, Shape};
use ticad_model::defaults::{DiffPairSize, LayerClassDefaults, ViaSize};
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{Nm, Point};
use ticad_model::{LayerId, NetId};

fn parse_len(s: &str) -> Result<Nm, String> {
    parse_length(s.trim(), LengthUnit::Mm).map_err(|e| e.to_string())
}

fn split_parts(text: &str) -> Vec<&str> {
    text.trim()
        .split(|c: char| c == '/' || c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_via(text: &str) -> Result<ViaSize, String> {
    let parts = split_parts(text);
    let [d, r] = parts.as_slice() else {
        return Err(format!("expected via diameter/drill (e.g. 0.6/0.3mm), got '{text}'"));
    };
    Ok(ViaSize { diameter: parse_len(d)?, drill: parse_len(r)? })
}

fn parse_diffpair(text: &str) -> Result<DiffPairSize, String> {
    let parts = split_parts(text);
    match parts.as_slice() {
        [w, g] => Ok(DiffPairSize { width: parse_len(w)?, gap: parse_len(g)?, via_gap: 0 }),
        [w, g, vg] => Ok(DiffPairSize { width: parse_len(w)?, gap: parse_len(g)?, via_gap: parse_len(vg)? }),
        _ => Err(format!("expected diffpair width/gap[/via_gap] (e.g. 0.2/0.15/0.4mm), got '{text}'")),
    }
}

fn format_sizes(sizes: &ticad_model::defaults::PredefinedSizes, kind: Option<&str>) -> Result<String, String> {
    let tracks = sizes.track_widths.iter().map(|w| format!("{}mm", mm(*w))).collect::<Vec<_>>().join(", ");
    let vias = sizes
        .via_sizes
        .iter()
        .map(|v| format!("{}/{}mm", mm(v.diameter), mm(v.drill)))
        .collect::<Vec<_>>()
        .join(", ");
    let dps = sizes
        .diff_pair_dimensions
        .iter()
        .map(|d| format!("{}/{}/{}mm", mm(d.width), mm(d.gap), mm(d.via_gap)))
        .collect::<Vec<_>>()
        .join(", ");
    let show = |label: &str, items: &str| {
        if items.is_empty() { format!("{label}: (none)") } else { format!("{label}: {items}") }
    };
    Ok(match kind {
        None | Some("") => [show("tracks", &tracks), show("vias", &vias), show("diffpairs", &dps)].join("\n"),
        Some("track") | Some("tracks") => show("tracks", &tracks),
        Some("via") | Some("vias") => show("vias", &vias),
        Some("diffpair") | Some("diffpairs") => show("diffpairs", &dps),
        Some(other) => return Err(format!("unknown size kind '{other}' (expected track, via, or diffpair)")),
    })
}

impl Engine {
    /// Manage the board's predefined track widths, via sizes, and differential-pair dimensions
    /// (`setup.sizes add|remove|list [kind] [value]`).
    pub fn setup_sizes(&mut self, action: &str, kind: Option<&str>, value: Option<&str>) -> R<String> {
        let act = action.trim().to_ascii_lowercase();
        if act == "list" {
            let b = self.board()?;
            return format_sizes(&b.sizes, kind).map_err(EngineError);
        }
        let kind_str = kind.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
            EngineError("setup.sizes: kind is required for add/remove (track, via, or diffpair)".into())
        })?;
        let val_str = value.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
            EngineError("setup.sizes: value is required for add/remove".into())
        })?;
        let mut next = self.board()?.sizes.clone();
        let msg = match (act.as_str(), kind_str) {
            ("add", "track" | "tracks") => {
                let w = parse_len(val_str).map_err(EngineError)?;
                let added = next.add_track_width(w).map_err(EngineError)?;
                if added { format!("added track width {}mm", mm(w)) } else { format!("track width {}mm already in list", mm(w)) }
            }
            ("remove", "track" | "tracks") => {
                let w = parse_len(val_str).map_err(EngineError)?;
                if !next.remove_track_width(w) {
                    return Err(EngineError(format!("track width {}mm not in list", mm(w))));
                }
                format!("removed track width {}mm", mm(w))
            }
            ("add", "via" | "vias") => {
                let v = parse_via(val_str).map_err(EngineError)?;
                let added = next.add_via_size(v).map_err(EngineError)?;
                if added {
                    format!("added via size {}/{}mm", mm(v.diameter), mm(v.drill))
                } else {
                    format!("via size {}/{}mm already in list", mm(v.diameter), mm(v.drill))
                }
            }
            ("remove", "via" | "vias") => {
                let v = parse_via(val_str).map_err(EngineError)?;
                if !next.remove_via_size(v) {
                    return Err(EngineError(format!("via size {}/{}mm not in list", mm(v.diameter), mm(v.drill))));
                }
                format!("removed via size {}/{}mm", mm(v.diameter), mm(v.drill))
            }
            ("add", "diffpair" | "diffpairs") => {
                let dp = parse_diffpair(val_str).map_err(EngineError)?;
                let added = next.add_diff_pair(dp).map_err(EngineError)?;
                if added {
                    format!("added diffpair {}/{}/{}mm", mm(dp.width), mm(dp.gap), mm(dp.via_gap))
                } else {
                    format!("diffpair {}/{}/{}mm already in list", mm(dp.width), mm(dp.gap), mm(dp.via_gap))
                }
            }
            ("remove", "diffpair" | "diffpairs") => {
                let dp = parse_diffpair(val_str).map_err(EngineError)?;
                if !next.remove_diff_pair(dp) {
                    return Err(EngineError(format!("diffpair {}/{}/{}mm not in list", mm(dp.width), mm(dp.gap), mm(dp.via_gap))));
                }
                format!("removed diffpair {}/{}/{}mm", mm(dp.width), mm(dp.gap), mm(dp.via_gap))
            }
            ("add" | "remove", other) => {
                return Err(EngineError(format!("unknown size kind '{other}' (expected track, via, or diffpair)")));
            }
            (other, _) => {
                return Err(EngineError(format!("unknown action '{other}' (expected add, remove, or list)")));
            }
        };
        self.apply(vec![Op::SetBoardPart(BoardPart::Sizes(next))])?;
        Ok(msg)
    }

    /// Effective text and graphics defaults for `layer`.
    pub fn defaults_for_layer(&self, layer: LayerId) -> R<LayerClassDefaults> {
        Ok(self.board()?.text_graphic_defaults.for_layer(layer))
    }

    /// Build a new `TextItem` on `layer` taking the board's layer-class defaults.
    pub fn new_text_with_defaults(&self, uuid: &str, text: &str, at: Point, layer: LayerId) -> R<TextItem> {
        let d = self.defaults_for_layer(layer)?;
        Ok(TextItem {
            uuid: uuid.to_owned(),
            text: text.to_owned(),
            at,
            layer,
            size: d.text_size,
            thickness: d.text_thickness,
            style: TextStyle { italic: d.italic, keep_upright: d.keep_upright, ..TextStyle::default() },
            ..TextItem::default()
        })
    }

    /// Build a new `Graphic` on `layer` taking the board's layer-class default line width.
    pub fn new_graphic_with_defaults(&self, uuid: &str, layer: LayerId) -> R<Graphic> {
        let d = self.defaults_for_layer(layer)?;
        Ok(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: Point::ZERO, b: Point::ZERO }),
            layer,
            width: d.line_width,
            filled: false,
            net: NetId::NONE,
            uuid: uuid.to_owned(),
        })
    }
}
