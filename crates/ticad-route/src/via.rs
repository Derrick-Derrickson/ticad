//! Via types, permitted layer spans and rule-driven via style selection.

use ticad_core::Snapshot;
use ticad_geom::{ItemRef, Prim};
use ticad_model::stack::{LayerUid, StackKind, ViaKind};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Via};
use ticad_rules::{Resolver, Subject};

use crate::session::RouteError;

/// A via definition chosen for a net, layer span and board position.
#[derive(Clone, Debug, PartialEq)]
pub struct Padstack {
    pub kind: ViaKind,
    pub span_name: String,
    /// Copper span `(top, bottom)` in stack order.
    pub layers: (LayerId, LayerId),
    pub size: Nm,
    pub drill: Nm,
    pub padstack: ticad_model::padstack::Padstack,
}

impl Padstack {
    /// Materialise a [`Via`] at `pos` on `net`.
    pub fn to_via(&self, pos: Point, net: NetId, uuid: String) -> Via {
        Via {
            pos,
            size: self.size,
            drill: self.drill,
            layers: self.layers,
            net,
            locked: false,
            unused: Default::default(),
            padstack: self.padstack.clone(),
            uuid,
            drill_info: Default::default(),
        }
    }

    /// Copper layers crossed by this via, from `layers.0` to `layers.1` in `stack` order.
    pub fn span_layers(&self, stack: &[LayerId]) -> Vec<LayerId> {
        span_layers_of(stack, self.layers)
    }
}

/// Copper layers between `layers.0` and `layers.1` (inclusive) in `stack` order.
pub fn span_layers_of(stack: &[LayerId], layers: (LayerId, LayerId)) -> Vec<LayerId> {
    let a = stack.iter().position(|&l| l == layers.0);
    let b = stack.iter().position(|&l| l == layers.1);
    match (a, b) {
        (Some(i), Some(j)) => {
            let (lo, hi) = (i.min(j), i.max(j));
            stack[lo..=hi].to_vec()
        }
        _ => stack.to_vec(),
    }
}

/// Choose a through, blind, buried or micro via for `net` between `from_layer` and `to_layer`
/// at `position`, using the spans permitted by the layer stack and the via style the rule
/// resolver supplies.
pub fn via_for(
    snapshot: &Snapshot,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    position: Point,
) -> Result<Padstack, RouteError> {
    via_for_board(&snapshot.board, net, from_layer, to_layer, position)
}

pub(crate) fn via_for_board(
    b: &Board,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    position: Point,
) -> Result<Padstack, RouteError> {
    via_for_board_with_kind(b, net, from_layer, to_layer, position, None)
}

pub(crate) fn via_for_board_with_kind(
    b: &Board,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    position: Point,
    preferred_kind: Option<ViaKind>,
) -> Result<Padstack, RouteError> {
    let (kind, span_name, layers) = span_for_board(b, from_layer, to_layer, preferred_kind)?;
    let res = Resolver::new(b);
    let probe = [Prim::cap(position, position, 1)];
    let subject = Subject { item: ItemRef::Via(u32::MAX), net, prims: &probe };
    let style = res.via_style(b, subject);
    Ok(Padstack {
        kind,
        span_name,
        layers,
        size: style.size,
        drill: style.drill,
        padstack: ticad_model::padstack::Padstack::default(),
    })
}

pub(crate) fn copper_layers_in_stack(b: &Board) -> Vec<(LayerId, LayerUid, &str)> {
    b.stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .filter_map(|l| b.layer_by_name(&l.name).map(|id| (id, l.uid, l.name.as_str())))
        .collect()
}

pub(crate) fn format_permitted_spans(b: &Board, copper: &[(LayerId, LayerUid, &str)]) -> String {
    if b.stack.spans.is_empty() {
        if copper.len() >= 2 {
            return format!("through ({}..{}, through)", copper[0].2, copper[copper.len() - 1].2);
        }
        return "none".to_owned();
    }
    let layer_name = |uid: LayerUid| -> String {
        b.stack.layer_by_uid(uid).map_or_else(|| "?".to_owned(), |l| l.name.clone())
    };
    let valid: Vec<String> = b
        .stack
        .spans
        .iter()
        .filter(|s| b.stack.spans_between(s.from, s.to).iter().any(|v| v.name == s.name))
        .map(|s| format!("{} ({}..{}, {})", s.name, layer_name(s.from), layer_name(s.to), s.kind.as_str()))
        .collect();
    if valid.is_empty() {
        "none".to_owned()
    } else {
        valid.join(", ")
    }
}

/// Resolve the permitted via span between `from_layer` and `to_layer` against `b.stack`.
pub(crate) fn span_for_board(
    b: &Board,
    from_layer: LayerId,
    to_layer: LayerId,
    preferred_kind: Option<ViaKind>,
) -> Result<(ViaKind, String, (LayerId, LayerId)), RouteError> {
    let copper = copper_layers_in_stack(b);
    let pos = |layer: LayerId| copper.iter().position(|(id, _, _)| *id == layer);
    let Some(from_idx) = pos(from_layer) else {
        return Err(RouteError(format!(
            "{} is not a copper layer in the stack; permitted spans: {}",
            b.layer_name(from_layer),
            format_permitted_spans(b, &copper)
        )));
    };
    let Some(to_idx) = pos(to_layer) else {
        return Err(RouteError(format!(
            "{} is not a copper layer in the stack; permitted spans: {}",
            b.layer_name(to_layer),
            format_permitted_spans(b, &copper)
        )));
    };
    if from_idx == to_idx {
        return Err(RouteError(format!(
            "via requires two distinct layers (got {}); permitted spans: {}",
            b.layer_name(from_layer),
            format_permitted_spans(b, &copper)
        )));
    }
    let (lo_idx, hi_idx) = (from_idx.min(to_idx), from_idx.max(to_idx));

    if b.stack.spans.is_empty() {
        if let Some(kind) = preferred_kind
            && kind != ViaKind::Through
        {
            return Err(RouteError(format!(
                "via type '{}' is not permitted; permitted spans: {}",
                kind.as_str(),
                format_permitted_spans(b, &copper)
            )));
        }
        // With no explicit span table (e.g. imported KiCad boards), a through via connects
        // every copper layer and spans the outermost top and bottom copper layers.
        let outer = (copper[0].0, copper[copper.len() - 1].0);
        return Ok((ViaKind::Through, "through".to_owned(), outer));
    }

    let from_uid = copper[from_idx].1;
    let to_uid = copper[to_idx].1;
    let matching = b.stack.spans_between(from_uid, to_uid);
    if let Some(span) = matching.iter().find(|s| preferred_kind.is_none_or(|k| s.kind == k)) {
        return Ok((span.kind, span.name.clone(), (copper[lo_idx].0, copper[hi_idx].0)));
    }

    // Fall back to the smallest permitted span that covers both layers (a through span
    // covers all copper layers).
    let pos_uid = |uid: LayerUid| copper.iter().position(|(_, u, _)| *u == uid);
    let covering = b
        .stack
        .spans
        .iter()
        .filter(|s| preferred_kind.is_none_or(|k| s.kind == k))
        .filter(|s| b.stack.spans_between(s.from, s.to).iter().any(|v| std::ptr::eq(*v, *s)))
        .filter_map(|s| {
            let (a, c) = (pos_uid(s.from)?, pos_uid(s.to)?);
            let (s_lo, s_hi) = (a.min(c), a.max(c));
            (s_lo <= lo_idx && hi_idx <= s_hi).then_some((s_hi - s_lo, s, s_lo, s_hi))
        })
        .min_by_key(|(len, _, _, _)| *len);
    if let Some((_, span, s_lo, s_hi)) = covering {
        return Ok((span.kind, span.name.clone(), (copper[s_lo].0, copper[s_hi].0)));
    }

    Err(RouteError(format!(
        "via span {}..{} is not permitted by the layer stack; permitted spans: {}",
        b.layer_name(copper[lo_idx].0),
        b.layer_name(copper[hi_idx].0),
        format_permitted_spans(b, &copper)
    )))
}
