//! Stacked and staggered microvia chains across build-up layers (T2.486, REQ_RTE_102).

use ticad_core::new_uuid;
use ticad_core::ops::{ItemRef, Op};
use ticad_core::Snapshot;
use ticad_geom::Prim;
use ticad_model::board::{Board, Track, TrackGeom, Via};
use ticad_model::group::Group;
use ticad_model::item::{Item, ItemKind};
use ticad_model::stack::{LayerUid, ViaKind};
use ticad_model::units::Point;
use ticad_model::{LayerId, NetId};
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::session::RouteError;
use crate::via::{copper_layers_in_stack, format_permitted_spans, span_for_board};

/// How a multi-layer microvia chain transitions across build-up layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicroviaStyle {
    /// All single-span microvias share the same `(x, y)` axis.
    Stacked,
    /// Consecutive microvias are offset by `offset` and joined by short link tracks on intermediate layers.
    Staggered,
}

/// A transition across two or more build-up layers made of single-span microvias,
/// optional intermediate link tracks (when staggered), and the [`Group`] that binds them.
#[derive(Clone, Debug, PartialEq)]
pub struct MicroviaChain {
    pub vias: Vec<Via>,
    pub tracks: Vec<Track>,
    pub group: Group,
    pub end_pos: Point,
    pub style: MicroviaStyle,
    pub layers: (LayerId, LayerId),
}

impl MicroviaChain {
    /// Operations that add the chain's vias, link tracks, and binding group in one commit.
    pub fn to_ops(&self) -> Vec<Op> {
        let mut ops = Vec::with_capacity(self.vias.len() + self.tracks.len() + 1);
        ops.extend(self.vias.iter().cloned().map(Op::AddVia));
        ops.extend(self.tracks.iter().cloned().map(Op::AddTrack));
        ops.push(Op::Add(Item::Group(self.group.clone())));
        ops
    }

    /// UUIDs of every via and link track in the chain.
    pub fn member_uuids(&self) -> &[String] {
        &self.group.members
    }
}

/// Build a stacked or staggered microvia chain between `from_layer` and `to_layer` at
/// `position`, using only spans permitted by the layer stack.
pub fn microvia_chain(
    snapshot: &Snapshot,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    position: Point,
    style: MicroviaStyle,
    offset: Point,
) -> Result<MicroviaChain, RouteError> {
    microvia_chain_board(&snapshot.board, net, from_layer, to_layer, position, style, offset)
}

fn adjacent_micro_spans_cover(
    b: &Board,
    copper: &[(LayerId, LayerUid, &str)],
    lo_idx: usize,
    hi_idx: usize,
) -> bool {
    (lo_idx..hi_idx).all(|k| {
        b.stack
            .spans_between(copper[k].1, copper[k + 1].1)
            .iter()
            .any(|s| s.kind == ViaKind::Micro)
    })
}

fn chain_span_permitted(
    b: &Board,
    copper: &[(LayerId, LayerUid, &str)],
    lo_idx: usize,
    hi_idx: usize,
    style: MicroviaStyle,
) -> bool {
    if b.stack.spans.is_empty() {
        return true;
    }
    let from_uid = copper[lo_idx].1;
    let to_uid = copper[hi_idx].1;
    let target_kind = match style {
        MicroviaStyle::Stacked => ViaKind::StackedMicro,
        MicroviaStyle::Staggered => ViaKind::StaggeredMicro,
    };
    if b.stack.spans_between(from_uid, to_uid).iter().any(|s| s.kind == target_kind) {
        return true;
    }
    adjacent_micro_spans_cover(b, copper, lo_idx, hi_idx)
}

/// If `from_layer..to_layer` on `b` needs a multi-microvia chain, returns the required
/// [`MicroviaStyle`]; otherwise `None`.
pub(crate) fn needs_microvia_chain(
    b: &Board,
    from_layer: LayerId,
    to_layer: LayerId,
) -> Option<MicroviaStyle> {
    needs_microvia_chain_with_kind(b, from_layer, to_layer, None)
}

pub(crate) fn needs_microvia_chain_with_kind(
    b: &Board,
    from_layer: LayerId,
    to_layer: LayerId,
    preferred_kind: Option<ViaKind>,
) -> Option<MicroviaStyle> {
    match preferred_kind {
        Some(ViaKind::StackedMicro) => return Some(MicroviaStyle::Stacked),
        Some(ViaKind::StaggeredMicro) => return Some(MicroviaStyle::Staggered),
        Some(_) => return None,
        None => {}
    }
    match span_for_board(b, from_layer, to_layer, None) {
        Ok((ViaKind::StackedMicro, _, _)) => Some(MicroviaStyle::Stacked),
        Ok((ViaKind::StaggeredMicro, _, _)) => Some(MicroviaStyle::Staggered),
        Ok(_) => None,
        Err(_) => {
            let copper = copper_layers_in_stack(b);
            let from_idx = copper.iter().position(|(id, _, _)| *id == from_layer)?;
            let to_idx = copper.iter().position(|(id, _, _)| *id == to_layer)?;
            let (lo_idx, hi_idx) = (from_idx.min(to_idx), from_idx.max(to_idx));
            (hi_idx - lo_idx >= 2 && !b.stack.spans.is_empty() && adjacent_micro_spans_cover(b, &copper, lo_idx, hi_idx))
                .then_some(MicroviaStyle::Stacked)
        }
    }
}

/// Default stagger offset along +X that satisfies both `microvia_stagger` and `hole_to_hole` rules.
pub(crate) fn default_stagger_offset(b: &Board, net: NetId, pos: Point) -> Point {
    let res = Resolver::new(b);
    let probe = [Prim::cap(pos, pos, 1)];
    let subject = Subject { item: ticad_geom::ItemRef::Via(u32::MAX), net, prims: &probe };
    let style = res.via_style(b, subject);
    let stagger_kind = RuleKind::Other("microvia_stagger".into());
    let (stagger_min, _, _, _) = res.item_limits_rule(b, &stagger_kind, subject, None);
    let hole_min = b.rules.min_hole_to_hole + style.drill;
    let step = stagger_min.unwrap_or(style.size).max(style.size).max(hole_min).max(1);
    Point::new(step, 0)
}

pub(crate) fn microvia_chain_board(
    b: &Board,
    net: NetId,
    from_layer: LayerId,
    to_layer: LayerId,
    position: Point,
    style: MicroviaStyle,
    offset: Point,
) -> Result<MicroviaChain, RouteError> {
    let copper = copper_layers_in_stack(b);
    let pos_of = |layer: LayerId| copper.iter().position(|(id, _, _)| *id == layer);
    let Some(from_idx) = pos_of(from_layer) else {
        return Err(RouteError(format!(
            "{} is not a copper layer in the stack; permitted spans: {}",
            b.layer_name(from_layer),
            format_permitted_spans(b, &copper)
        )));
    };
    let Some(to_idx) = pos_of(to_layer) else {
        return Err(RouteError(format!(
            "{} is not a copper layer in the stack; permitted spans: {}",
            b.layer_name(to_layer),
            format_permitted_spans(b, &copper)
        )));
    };
    if from_idx == to_idx {
        return Err(RouteError(format!(
            "microvia chain requires two distinct layers (got {}); permitted spans: {}",
            b.layer_name(from_layer),
            format_permitted_spans(b, &copper)
        )));
    }
    let (lo_idx, hi_idx) = (from_idx.min(to_idx), from_idx.max(to_idx));
    let steps = hi_idx - lo_idx;
    if steps < 2 {
        return Err(RouteError(format!(
            "microvia chain requires at least two build-up layer spans (got {}..{})",
            b.layer_name(from_layer),
            b.layer_name(to_layer)
        )));
    }
    if style == MicroviaStyle::Staggered && offset == Point::ZERO {
        return Err(RouteError(
            "staggered microvia chain requires a non-zero offset".to_owned(),
        ));
    }
    if !chain_span_permitted(b, &copper, lo_idx, hi_idx, style) {
        let kind_name = match style {
            MicroviaStyle::Stacked => "stacked",
            MicroviaStyle::Staggered => "staggered",
        };
        return Err(RouteError(format!(
            "{kind_name} microvia chain {}..{} is not permitted by the layer stack; permitted spans: {}",
            b.layer_name(copper[lo_idx].0),
            b.layer_name(copper[hi_idx].0),
            format_permitted_spans(b, &copper)
        )));
    }

    let res = Resolver::new(b);
    let dir: isize = if to_idx > from_idx { 1 } else { -1 };
    let mut vias = Vec::with_capacity(steps);
    let mut tracks = Vec::with_capacity(if style == MicroviaStyle::Staggered { steps - 1 } else { 0 });
    let mut members = Vec::with_capacity(steps * 2 - 1);
    let mut prev_pos = position;

    for step in 0..steps {
        let idx_a = (from_idx as isize + step as isize * dir) as usize;
        let idx_b = (from_idx as isize + (step as isize + 1) * dir) as usize;
        let (step_lo, step_hi) = (idx_a.min(idx_b), idx_a.max(idx_b));
        let via_layers = (copper[step_lo].0, copper[step_hi].0);
        let via_pos = match style {
            MicroviaStyle::Stacked => position,
            MicroviaStyle::Staggered => {
                Point::new(position.x + offset.x * step as i64, position.y + offset.y * step as i64)
            }
        };

        let probe = [Prim::cap(via_pos, via_pos, 1)];
        let subject = Subject { item: ticad_geom::ItemRef::Via(u32::MAX), net, prims: &probe };
        let via_style = res.via_style(b, subject);
        let via_uuid = new_uuid();
        members.push(via_uuid.clone());
        vias.push(Via {
            pos: via_pos,
            size: via_style.size,
            drill: via_style.drill,
            layers: via_layers,
            net,
            locked: false,
            unused: Default::default(),
            padstack: ticad_model::padstack::Padstack::default(),
            uuid: via_uuid,
            drill_info: Default::default(),
        });

        if style == MicroviaStyle::Staggered && step > 0 {
            let link_layer = copper[idx_a].0;
            let width = res
                .value_extended(b, &RuleKind::TrackWidth, subject, Some(link_layer))
                .preferred()
                .unwrap_or(b.rules.min_track_width)
                .max(b.rules.min_track_width);
            let track_uuid = new_uuid();
            members.push(track_uuid.clone());
            tracks.push(Track {
                geom: TrackGeom::Segment { a: prev_pos, b: via_pos },
                width,
                layer: link_layer,
                net,
                locked: false,
                uuid: track_uuid,
            });
        }
        prev_pos = via_pos;
    }

    let group_uuid = new_uuid();
    let short = &group_uuid[..group_uuid.len().min(8)];
    let group = Group {
        name: format!("microvia-{short}"),
        uuid: group_uuid,
        members,
    };

    Ok(MicroviaChain {
        vias,
        tracks,
        group,
        end_pos: prev_pos,
        style,
        layers: (copper[lo_idx].0, copper[hi_idx].0),
    })
}

/// Return all member UUIDs of the microvia chain group containing `uuid` (either a member UUID or
/// the group's own UUID).
pub fn chain_members(b: &Board, uuid: &str) -> Option<Vec<String>> {
    let idx = b
        .group_index_of_uuid(uuid)
        .or_else(|| b.group_of_uuid(uuid))?;
    Some(b.members_deep(idx))
}

/// Build the operations to remove an entire microvia chain (all member vias, link tracks, and the
/// binding group) in a single commit, given any member UUID or the group UUID.
pub fn remove_chain_ops(b: &Board, uuid: &str) -> Result<Vec<Op>, RouteError> {
    let idx = b
        .group_index_of_uuid(uuid)
        .or_else(|| b.group_of_uuid(uuid))
        .ok_or_else(|| RouteError(format!("no microvia chain group for '{uuid}'")))?;
    let group_uuid = b.groups[idx].uuid.clone();
    let members = b.members_deep(idx);
    let mut ops = Vec::with_capacity(members.len() + 1);
    for m in members {
        if b.vias.by_uuid(&m).is_some() {
            ops.push(Op::RemoveVia { uuid: m });
        } else if b.tracks.by_uuid(&m).is_some() {
            ops.push(Op::RemoveTrack { uuid: m });
        }
    }
    ops.push(Op::Remove(ItemRef::new(ItemKind::Group, group_uuid)));
    Ok(ops)
}
