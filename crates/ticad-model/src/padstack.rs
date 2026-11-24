//! Padstack definition: the copper shape and size of a pad or via on each copper layer.
//!
//! KiCad's `(padstack ...)` node has three modes. In `normal` mode the pad's own shape and
//! size apply on every copper layer and no node is written. In `front_inner_back` mode the
//! stack lists the top, one shared inner and the bottom layer. In `custom` mode every copper
//! layer is listed. One definition serves pads and vias.

use crate::board::PadShape;
use crate::layer::LayerId;
use crate::units::{fmt_mm, parse_mm, Nm};
use ticad_sexpr::Sexpr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadstackMode {
    /// The same shape and size on all copper layers (the owner's own shape and size).
    #[default]
    Normal,
    /// Top, one shared inner shape, and bottom.
    FrontInnerBack,
    /// Fully per layer.
    Custom,
}

impl PadstackMode {
    pub fn name(self) -> &'static str {
        match self {
            PadstackMode::Normal => "normal",
            PadstackMode::FrontInnerBack => "front_inner_back",
            PadstackMode::Custom => "custom",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "normal" => Some(PadstackMode::Normal),
            "front_inner_back" => Some(PadstackMode::FrontInnerBack),
            "custom" => Some(PadstackMode::Custom),
            _ => None,
        }
    }
}

/// Copper shape and size on one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerShape {
    pub shape: PadShape,
    pub size: (Nm, Nm),
}

/// Padstack definition. `layers` is empty in `Normal` mode; in `FrontInnerBack` mode it holds
/// entries keyed `F.Cu`, `In1.Cu` (standing for every inner layer) and `B.Cu`; in `Custom`
/// mode one entry per copper layer (a layer without an entry falls back to the owner's shape).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Padstack {
    pub uuid: String,
    pub mode: PadstackMode,
    pub layers: Vec<(LayerId, LayerShape)>,
}

impl Padstack {
    /// The per-layer entry that applies on `layer`, or `None` when the owner's own shape does.
    pub fn layer_shape(&self, layer: LayerId) -> Option<&LayerShape> {
        let key = match self.mode {
            PadstackMode::Normal => return None,
            PadstackMode::Custom => layer,
            PadstackMode::FrontInnerBack => {
                if layer == LayerId::F_CU || layer == LayerId::B_CU {
                    layer
                } else {
                    LayerId::inner(1)
                }
            }
        };
        self.layers.iter().find(|(l, _)| *l == key).map(|(_, s)| s)
    }

    /// Is this a non-normal padstack with entries (so the owner's own shape is not used on
    /// every layer)? Entries equal to the owner's shape still count.
    pub fn is_per_layer(&self) -> bool {
        self.mode != PadstackMode::Normal && !self.layers.is_empty()
    }

    /// Read a KiCad `(padstack ...)` node.
    /// A missing `(shape)` falls back to the owner's shape, `fallback` (KiCad's via form has
    /// no shape; a pad entry may omit it too).
    pub fn from_node(e: &Sexpr, fallback: &PadShape) -> Padstack {
        let mode = e.child_str("mode").and_then(PadstackMode::from_name).unwrap_or_default();
        let mut layers = Vec::new();
        for c in e.children("layer") {
            let name = c.arg(0).and_then(|a| a.as_str()).unwrap_or("");
            let l = if name == "Inner" { Some(LayerId::inner(1)) } else { LayerId::from_name(name) };
            let Some(l) = l else { continue };
            let size = c.child("size").map_or((0, 0), |s| {
                let x = s.arg(0).and_then(|a| a.as_str()).and_then(parse_mm).unwrap_or(0);
                let y = s.arg(1).and_then(|a| a.as_str()).and_then(parse_mm).unwrap_or(x);
                (x, y)
            });
            let shape = match c.child_str("shape") {
                Some("circle") => PadShape::Circle,
                Some("oval") => PadShape::Oval,
                Some("roundrect") => PadShape::RoundRect { rratio: c.child_f64("roundrect_rratio").unwrap_or(0.25) },
                Some("chamfered_rect") => PadShape::ChamferedRect {
                    rratio: c.child_f64("roundrect_rratio").unwrap_or(0.0),
                    chamfer_ratio: c.child_f64("chamfer_ratio").unwrap_or(0.2),
                    corners: 0,
                },
                Some("rect") => PadShape::Rect,
                _ => fallback.clone(),
            };
            layers.push((l, LayerShape { shape, size }));
        }
        Padstack { uuid: String::new(), mode, layers }
    }

    /// The KiCad `(padstack ...)` node for a pad, or `None` in `Normal` mode (KiCad writes none).
    pub fn to_node(&self) -> Option<Sexpr> {
        self.node(false)
    }

    /// The KiCad `(padstack ...)` node for a via: one size per layer and no shape.
    pub fn to_via_node(&self) -> Option<Sexpr> {
        self.node(true)
    }

    fn node(&self, via: bool) -> Option<Sexpr> {
        if !self.is_per_layer() {
            return None;
        }
        let a = |s: &str| Sexpr::Atom(s.to_owned());
        let l = Sexpr::List;
        let mut v = vec![a("padstack"), l(vec![a("mode"), a(self.mode.name())])];
        for (layer, s) in &self.layers {
            let lname = if self.mode == PadstackMode::FrontInnerBack && *layer == LayerId::inner(1) { "Inner".to_owned() } else { layer.name() };
            if via {
                v.push(l(vec![a("layer"), Sexpr::Str(lname), l(vec![a("size"), a(&fmt_mm(s.size.0.max(s.size.1)))])]));
                continue;
            }
            let (name, extra) = match &s.shape {
                PadShape::Circle => ("circle", vec![]),
                PadShape::Oval => ("oval", vec![]),
                PadShape::RoundRect { rratio } => ("roundrect", vec![l(vec![a("roundrect_rratio"), a(&fmt_f(*rratio))])]),
                PadShape::ChamferedRect { rratio, chamfer_ratio, .. } => (
                    "chamfered_rect",
                    vec![l(vec![a("roundrect_rratio"), a(&fmt_f(*rratio))]), l(vec![a("chamfer_ratio"), a(&fmt_f(*chamfer_ratio))])],
                ),
                _ => ("rect", vec![]),
            };
            let mut n = vec![a("layer"), Sexpr::Str(lname), l(vec![a("shape"), a(name)]), l(vec![a("size"), a(&fmt_mm(s.size.0)), a(&fmt_mm(s.size.1))])];
            n.extend(extra);
            v.push(l(n));
        }
        Some(l(v))
    }
}

/// A ratio the way KiCad writes it: up to six decimals, trailing zeros trimmed.
fn fmt_f(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}
