//! Numeric move and rotate commands: `edit.move`, `edit.rotate`, `edit.rotate_by`
//! (T2.438, REQ_BRD_089, REQ_BRD_091, REQ_BRD_092).

use super::object::{resolve, Target};
use super::reply;
use crate::context::{ContextSpec, SelectionState};
use crate::rotation::{rotation_step, RotationContext};
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use std::collections::HashSet;
use ticad_core::mech_owner::skip_owned;
use ticad_engine::command::Value;
use ticad_engine::place_modes::{parse_place_mode, resolve_move, PlaceMode};
use ticad_engine::transform::{
    move_items_skipping_owned, parse_move_target_with_unit, rotate_by_increment_skipping_owned,
    rotate_items_skipping_owned, MoveTarget, RotateDirection, RotatePivot, TransformPlan,
};
use ticad_engine::{Engine, EngineError};
use ticad_route::drag_component::{drag_component, parse_track_move_mode, TrackMoveMode};
use ticad_route::ConflictMode;

pub(super) fn resolve_uuids(
    e: &Engine,
    selection: &SelectionHandle,
    raw_items: &str,
) -> Result<Vec<String>, EngineError> {
    let tokens: Vec<&str> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        let sel = selection.items();
        if sel.is_empty() {
            return Err(EngineError(
                "nothing selected; select objects or pass their UUIDs or references".into(),
            ));
        }
        return Ok(sel);
    }
    let b = e.board()?;
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match resolve(b, tok).map_err(EngineError)? {
            Target::Object(r) => {
                if seen.insert(r.uuid.clone()) {
                    out.push(r.uuid);
                }
            }
            _ => return Err(EngineError(format!("'{tok}' is not a board object"))),
        }
    }
    Ok(out)
}

/// The part of a reply that names the mechanically owned objects a group edit left in place.
pub(super) fn owned_note(owned: &[String]) -> String {
    if owned.is_empty() {
        return String::new();
    }
    format!("; {} mechanically owned stayed: {}", owned.len(), owned.join(", "))
}

fn parse_pivot(raw: &str) -> Result<RotatePivot, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "origin" => Ok(RotatePivot::Origin),
        "centre" | "center" => Ok(RotatePivot::Centre),
        other => Err(EngineError(format!(
            "about must be 'origin' or 'centre', not '{other}'"
        ))),
    }
}

fn parse_direction(raw: &str) -> Result<RotateDirection, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cw" | "clockwise" => Ok(RotateDirection::Cw),
        "" | "ccw" | "counter-clockwise" | "counterclockwise" => Ok(RotateDirection::Ccw),
        other => Err(EngineError(format!(
            "direction must be 'cw' or 'ccw', not '{other}'"
        ))),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let ctx = ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    };

    let sel_move = r.selection();
    let units_move = r.units();
    let mut s = CommandSpec::new("edit.move", "Move Selection Numerically");
    s.description = "Move the selected objects to an absolute position (X,Y or R<ANGLE) or by a relative offset (+DX,+DY or +R<ANGLE).".into();
    s.keywords = vec![
        "move".into(),
        "offset".into(),
        "polar".into(),
        "cartesian".into(),
        "translate".into(),
    ];
    s.menu = Some("Edit/Move".into());
    s.mcp_name = Some("edit_move".into());
    s.example = Some("edit.move +5,+0 items=U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("Target coordinates: X,Y (absolute), +DX,+DY (relative Cartesian), or +R<ANGLE (relative polar)."),
        ParamSpec::optional("relative", ParamType::Bool, Value::Bool(false))
            .doc("Treat unprefixed coordinates as a relative offset (default false)."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("free".into()))
            .doc("Placement mode: 'free' (default), 'push', or 'avoid'."),
        ParamSpec::optional("tracks", ParamType::Text, Value::Text("leave".into()))
            .doc("Attached track handling: 'leave' (default), 'stretch', or 'reroute'."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_move, p.str("items").unwrap_or(""))?;
                let target_str = p.str("target").unwrap_or("");
                let force_relative = p.bool("relative").unwrap_or(false);
                let target = if let Some(pt) =
                    crate::guides::resolve_ref_point(e.board()?, target_str).map_err(EngineError)?
                {
                    if force_relative {
                        return Err(EngineError(
                            "ref:NAME cannot be used with relative=true".into(),
                        ));
                    }
                    ticad_engine::transform::MoveTarget::Absolute(pt)
                } else {
                    parse_move_target_with_unit(target_str, force_relative, units_move.get().unit)?
                };
                let mode = parse_place_mode(p.str("mode").unwrap_or("free"))?;
                let track_mode =
                    parse_track_move_mode(p.str("tracks").unwrap_or("leave")).map_err(EngineError)?;
                let snap = e.snapshot()?;
                let TransformPlan { mut ops, partly_outside, owned } = if mode == PlaceMode::Free {
                    move_items_skipping_owned(&snap, &uuids, target)?
                } else {
                    if uuids.len() != 1 {
                        return Err(EngineError(
                            "push and avoid modes apply to a single component".into(),
                        ));
                    }
                    let Some(fp_idx) = snap.board.footprints.by_uuid(&uuids[0]) else {
                        return Err(EngineError(
                            "push and avoid modes apply to a single component".into(),
                        ));
                    };
                    let target_pos = match target {
                        MoveTarget::Absolute(pt) => pt,
                        MoveTarget::Relative(d) => snap.board.footprints[fp_idx].pos + d,
                    };
                    TransformPlan {
                        ops: resolve_move(&snap, &uuids[0], target_pos, mode)?,
                        partly_outside: Vec::new(),
                        owned: Vec::new(),
                    }
                };
                let mut track_warnings = Vec::new();
                if track_mode != TrackMoveMode::Leave {
                    let mut fp_deltas = Vec::new();
                    let mut moved_tracks = HashSet::new();
                    for op in &ops {
                        match op {
                            ticad_core::Op::Replace(ticad_model::item::Item::Footprint(new_fp)) => {
                                if let Some(idx) = snap.board.footprints.by_uuid(&new_fp.uuid) {
                                    let delta = new_fp.pos - snap.board.footprints[idx].pos;
                                    if delta != ticad_model::units::Point::ZERO {
                                        fp_deltas.push((new_fp.uuid.clone(), delta));
                                    }
                                }
                            }
                            ticad_core::Op::Replace(ticad_model::item::Item::Track(t)) => {
                                moved_tracks.insert(t.uuid.clone());
                            }
                            _ => {}
                        }
                    }
                    if !fp_deltas.is_empty() {
                        let drag_res = drag_component(
                            &snap,
                            &fp_deltas,
                            &moved_tracks,
                            track_mode,
                            ConflictMode::Shove,
                        )
                        .map_err(EngineError)?;
                        ops.extend(drag_res.ops);
                        track_warnings = drag_res.warnings;
                    }
                }
                let n = ops.len();
                e.apply(ops)?;
                let mut msg = format!("moved {n} object(s)");
                if !partly_outside.is_empty() {
                    msg.push_str(&format!(
                        "; {} item(s) partly outside stayed: {}",
                        partly_outside.len(),
                        partly_outside.join(", ")
                    ));
                }
                msg.push_str(&owned_note(&owned));
                if !track_warnings.is_empty() {
                    msg.push_str(&format!("; {}", track_warnings.join("; ")));
                }
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let sel_move_each = r.selection();
    let units_move_each = r.units();
    let mut s = CommandSpec::new("edit.move_each", "Move Each Selected Item One After Another");
    s.description = "Move each selected object in turn to its corresponding target position in one command and one undo step.".into();
    s.keywords = vec![
        "move".into(),
        "each".into(),
        "individual".into(),
        "sequential".into(),
    ];
    s.menu = Some("Edit/Move Individually".into());
    s.mcp_name = Some("edit_move_each".into());
    s.example = Some("edit.move_each \"+5,+0 +0,+5\" relative=true items=\"U1 U3\"".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("targets", ParamType::PointList)
            .doc("Target coordinates [[x, y], ...] or 'x,y x,y ...' in mm, one per item in order."),
        ParamSpec::optional("relative", ParamType::Bool, Value::Bool(false))
            .doc("Treat unprefixed coordinates as relative offsets (default false)."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("free".into()))
            .doc("Placement mode: 'free' (default), 'push', or 'avoid'."),
        ParamSpec::optional("tracks", ParamType::Text, Value::Text("leave".into()))
            .doc("Attached track handling: 'leave' (default), 'stretch', or 'reroute'."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_move_each, p.str("items").unwrap_or(""))?;
                let targets_raw = p.str("targets").unwrap_or("");
                let force_relative = p.bool("relative").unwrap_or(false);
                let default_unit = units_move_each.get().unit;
                let targets: Vec<MoveTarget> = targets_raw
                    .split_whitespace()
                    .map(|tok| parse_move_target_with_unit(tok, force_relative, default_unit))
                    .collect::<Result<Vec<_>, _>>()?;
                if targets.len() != uuids.len() {
                    return Err(EngineError(format!(
                        "expected {} target(s) for {} item(s), got {}",
                        uuids.len(),
                        uuids.len(),
                        targets.len()
                    )));
                }
                let mode = parse_place_mode(p.str("mode").unwrap_or("free"))?;
                let snap = e.snapshot()?;
                let mut all_ops = Vec::new();
                let mut partly_outside = Vec::new();
                // Owned objects take no part, so that the others still move (REQ_LIB_152).
                let mut moves: Vec<(String, MoveTarget)> = uuids.into_iter().zip(targets).collect();
                let mut owned = skip_owned(&snap.board, &mut moves, |(uuid, _)| uuid);
                if mode == PlaceMode::Free {
                    for (uuid, target) in &moves {
                        let plan = move_items_skipping_owned(&snap, std::slice::from_ref(uuid), *target)?;
                        all_ops.extend(plan.ops);
                        partly_outside.extend(plan.partly_outside);
                        owned.extend(plan.owned);
                    }
                } else {
                    let mut working_board = (*snap.board).clone();
                    for (uuid, target) in &moves {
                        let working_snap =
                            ticad_core::Snapshot::new(snap.rev, std::sync::Arc::new(working_board.clone()));
                        let Some(fp_idx) = working_snap.board.footprints.by_uuid(uuid) else {
                            return Err(EngineError(
                                "push and avoid modes apply to footprints".into(),
                            ));
                        };
                        let target_pos = match *target {
                            MoveTarget::Absolute(pt) => pt,
                            MoveTarget::Relative(d) => working_snap.board.footprints[fp_idx].pos + d,
                        };
                        let ops = resolve_move(&working_snap, uuid, target_pos, mode)?;
                        for op in &ops {
                            if let ticad_core::Op::Replace(ticad_model::item::Item::Footprint(fp)) =
                                op
                                && let Some(idx) = working_board.footprints.by_uuid(&fp.uuid)
                            {
                                working_board.footprints.replace(idx, fp.clone());
                            }
                        }
                        all_ops.extend(ops);
                    }
                }
                let n = all_ops.len();
                e.apply(all_ops)?;
                let mut msg = format!("moved {n} object(s)");
                if !partly_outside.is_empty() {
                    msg.push_str(&format!(
                        "; {} item(s) partly outside stayed: {}",
                        partly_outside.len(),
                        partly_outside.join(", ")
                    ));
                }
                msg.push_str(&owned_note(&owned));
                Ok(msg)
            })();
            reply(res)
        }),
    )?;

    let sel_rot = r.selection();
    let prefs_rot = r.prefs();
    let mut s = CommandSpec::new("edit.rotate", "Rotate Selection");
    s.description = "Rotate the selected objects clockwise or counter-clockwise by the configured rotation increment.".into();
    s.keywords = vec![
        "rotate".into(),
        "turn".into(),
        "cw".into(),
        "ccw".into(),
        "increment".into(),
    ];
    s.menu = Some("Edit/Rotate".into());
    s.mcp_name = Some("edit_rotate".into());
    s.example = Some("edit.rotate cw items=U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("direction", ParamType::Text, Value::Text("ccw".into()))
            .doc("Rotation direction: 'cw' (clockwise) or 'ccw' (counter-clockwise, default)."),
        ParamSpec::optional("about", ParamType::Text, Value::Text("origin".into()))
            .doc("Pivot: 'origin' (each item's own origin, default) or 'centre' (selection bounding-box centre)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_rot, p.str("items").unwrap_or(""))?;
                let dir = parse_direction(p.str("direction").unwrap_or("ccw"))?;
                let pivot = parse_pivot(p.str("about").unwrap_or("origin"))?;
                let place_step = rotation_step(&prefs_rot, RotationContext::Placement);
                let gfx_step = rotation_step(&prefs_rot, RotationContext::Graphics);
                let snap = e.snapshot()?;
                let TransformPlan { ops, owned, .. } =
                    rotate_by_increment_skipping_owned(&snap, &uuids, dir, place_step, gfx_step, pivot)?;
                let n = ops.len();
                e.apply(ops)?;
                Ok(format!("rotated {n} object(s){}", owned_note(&owned)))
            })();
            reply(res)
        }),
    )?;

    let sel_rot_by = r.selection();
    let mut s = CommandSpec::new("edit.rotate_by", "Rotate Selection by Angle");
    s.description = "Rotate the selected objects by an entered angle in degrees about each item's own origin or the selection centre.".into();
    s.keywords = vec![
        "rotate".into(),
        "angle".into(),
        "origin".into(),
        "centre".into(),
    ];
    s.menu = Some("Edit/Rotate by angle".into());
    s.mcp_name = Some("edit_rotate_by".into());
    s.example = Some("edit.rotate_by 90 about=origin items=U1".into());
    s.context = Some(ctx);
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("angle", ParamType::Angle)
            .unit("deg")
            .doc("Rotation angle in degrees (positive = counter-clockwise)."),
        ParamSpec::optional("about", ParamType::Text, Value::Text("origin".into()))
            .doc("Pivot: 'origin' (each item's own origin, default) or 'centre' (selection bounding-box centre)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_rot_by, p.str("items").unwrap_or(""))?;
                let angle = p
                    .num("angle")
                    .ok_or_else(|| EngineError("missing angle".into()))?;
                let pivot = parse_pivot(p.str("about").unwrap_or("origin"))?;
                let snap = e.snapshot()?;
                let TransformPlan { ops, owned, .. } = rotate_items_skipping_owned(&snap, &uuids, angle, pivot)?;
                let n = ops.len();
                e.apply(ops)?;
                Ok(format!("rotated {n} object(s) by {angle} deg{}", owned_note(&owned)))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
