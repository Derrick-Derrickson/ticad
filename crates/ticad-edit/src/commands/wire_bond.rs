//! Wire bond commands: `place.wire_bond`, `edit.wire_bond`, `place.wire_bonds_auto` (T3.193, REQ_RUL_220).

use std::collections::HashSet;

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::Op;
use ticad_core::new_uuid;
use ticad_engine::command::Value;
use ticad_engine::EngineError;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::fmt_mm;
use ticad_model::wire_bond::{locate_pad, LoopProfile, WireBond, DEFAULT_DIAMETER_NM};
use ticad_model::{Board, Item, NetId};

/// Resolve a pad argument: either a pad UUID directly, or `REF:PAD` / `REF.PAD`.
pub(super) fn resolve_pad_uuid(board: &Board, spec: &str) -> Result<(String, NetId), EngineError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(EngineError("pad identifier cannot be empty".into()));
    }
    if let Some((fi, pi)) = locate_pad(board, trimmed) {
        let p = &board.footprints[fi].pads[pi];
        return Ok((p.uuid.clone(), p.net));
    }
    let split = trimmed.split_once(':').or_else(|| trimmed.split_once('.'));
    if let Some((reference, pad_num)) = split {
        let fp = board
            .footprints
            .iter()
            .find(|f| f.reference == reference.trim())
            .ok_or_else(|| EngineError(format!("no footprint '{}'", reference.trim())))?;
        let pad = fp
            .pads
            .iter()
            .find(|p| p.number == pad_num.trim())
            .ok_or_else(|| EngineError(format!("footprint '{}' has no pad '{}'", fp.reference, pad_num.trim())))?;
        if pad.uuid.is_empty() {
            return Err(EngineError(format!("pad '{}.{}' has no uuid", fp.reference, pad.number)));
        }
        return Ok((pad.uuid.clone(), pad.net));
    }
    Err(EngineError(format!("unknown pad '{trimmed}'")))
}

fn parse_diameter(raw: &str, default_unit: LengthUnit) -> Result<Option<i64>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let nm = parse_length(trimmed, default_unit).map_err(|e| EngineError(format!("diameter '{trimmed}': {e}")))?;
    if nm <= 0 {
        return Err(EngineError("wire bond diameter must be positive".into()));
    }
    Ok(Some(nm))
}

fn parse_loop(raw: &str) -> Result<Option<LoopProfile>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    LoopProfile::parse(trimmed)
        .map(Some)
        .ok_or_else(|| EngineError(format!("invalid loop profile '{trimmed}'")))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();

    // place.wire_bond DIE_PAD FINGER_PAD [diameter] [material] [loop]
    let mut s = CommandSpec::new("place.wire_bond", "Place Wire Bond");
    s.description = "Place a wire bond joining a die pad to a substrate bond-finger pad of the same net.".into();
    s.keywords = vec!["wire".into(), "bond".into(), "place".into(), "die".into(), "finger".into()];
    s.menu = Some("Place/Wire Bond…".into());
    s.mcp_name = Some("place_wire_bond".into());
    s.example = Some("place.wire_bond U1:1 J1:1 0.025mm gold standard:0.15mm".into());
    s.params = vec![
        ParamSpec::required("die_pad", ParamType::Text).doc("Die pad UUID or REF:PAD."),
        ParamSpec::required("finger_pad", ParamType::Text).doc("Bond-finger pad UUID or REF:PAD."),
        ParamSpec::optional("diameter", ParamType::Text, Value::Text(String::new())).doc("Optional wire diameter (default 0.025mm)."),
        ParamSpec::optional("material", ParamType::Text, Value::Text(String::new())).doc("Optional wire material (default gold)."),
        ParamSpec::optional("loop", ParamType::Text, Value::Text(String::new())).doc("Optional loop profile, e.g. 'standard:0.15mm'."),
    ];
    let units_place = units.clone();
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units_place.get().unit;
                let die_spec = p.str("die_pad").unwrap_or("");
                let finger_spec = p.str("finger_pad").unwrap_or("");
                let snap = e.snapshot()?;
                let (die_pad, net_a) = resolve_pad_uuid(&snap.board, die_spec)?;
                let (finger_pad, net_b) = resolve_pad_uuid(&snap.board, finger_spec)?;
                if die_pad == finger_pad {
                    return Err(EngineError("wire bond cannot join a pad to itself".into()));
                }
                if net_a != net_b {
                    return Err(EngineError(format!(
                        "wire bond cannot join pads of different nets ('{}' and '{}')",
                        snap.board.net_name(net_a),
                        snap.board.net_name(net_b)
                    )));
                }
                let diameter = parse_diameter(p.str("diameter").unwrap_or(""), default_unit)?.unwrap_or(DEFAULT_DIAMETER_NM);
                let mat_str = p.str("material").unwrap_or("").trim();
                let material = if mat_str.is_empty() { "gold".to_owned() } else { mat_str.to_owned() };
                let loop_profile = parse_loop(p.str("loop").unwrap_or(""))?.unwrap_or_default();

                let uuid = new_uuid();
                let wb = WireBond {
                    uuid: uuid.clone(),
                    die_pad,
                    finger_pad,
                    diameter,
                    material: material.clone(),
                    loop_profile,
                    net: net_a,
                };
                e.apply(vec![Op::Add(Item::WireBond(wb))])?;
                Ok(format!(
                    "placed wire bond {uuid} (diameter {}mm, {material}, net '{}')",
                    fmt_mm(diameter),
                    snap.board.net_name(net_a)
                ))
            })();
            reply(res)
        }),
    )?;

    // edit.wire_bond UUID [diameter] [material] [loop] [die_pad] [finger_pad]
    let mut s = CommandSpec::new("edit.wire_bond", "Edit Wire Bond");
    s.description = "Edit properties of an existing wire bond.".into();
    s.keywords = vec!["wire".into(), "bond".into(), "edit".into()];
    s.menu = Some("Edit/Edit Wire Bond…".into());
    s.mcp_name = Some("edit_wire_bond".into());
    s.example = Some("edit.wire_bond <uuid> diameter=0.03mm material=copper".into());
    s.params = vec![
        ParamSpec::required("uuid", ParamType::Text).doc("UUID of the wire bond to edit."),
        ParamSpec::optional("diameter", ParamType::Text, Value::Text(String::new())).doc("New wire diameter."),
        ParamSpec::optional("material", ParamType::Text, Value::Text(String::new())).doc("New wire material."),
        ParamSpec::optional("loop", ParamType::Text, Value::Text(String::new())).doc("New loop profile."),
        ParamSpec::optional("die_pad", ParamType::Text, Value::Text(String::new())).doc("New die pad UUID or REF:PAD."),
        ParamSpec::optional("finger_pad", ParamType::Text, Value::Text(String::new())).doc("New finger pad UUID or REF:PAD."),
    ];
    let units_edit = units.clone();
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units_edit.get().unit;
                let uuid = p.str("uuid").unwrap_or("").trim();
                let snap = e.snapshot()?;
                let id = snap
                    .board
                    .wire_bonds
                    .by_uuid(uuid)
                    .or_else(|| uuid.parse::<usize>().ok().and_then(|i| snap.board.wire_bonds.id_at(i)))
                    .ok_or_else(|| EngineError(format!("no wire bond '{uuid}'")))?;
                let mut wb = snap.board.wire_bonds[id].clone();
                let actual_uuid = wb.uuid.clone();
                let mut pad_changed = false;

                if let Some(d) = parse_diameter(p.str("diameter").unwrap_or(""), default_unit)? {
                    wb.diameter = d;
                }
                let mat = p.str("material").unwrap_or("").trim();
                if !mat.is_empty() {
                    wb.material = mat.to_owned();
                }
                if let Some(lp) = parse_loop(p.str("loop").unwrap_or(""))? {
                    wb.loop_profile = lp;
                }
                let die_str = p.str("die_pad").unwrap_or("").trim();
                if !die_str.is_empty() {
                    let (dp, _) = resolve_pad_uuid(&snap.board, die_str)?;
                    wb.die_pad = dp;
                    pad_changed = true;
                }
                let finger_str = p.str("finger_pad").unwrap_or("").trim();
                if !finger_str.is_empty() {
                    let (fp, _) = resolve_pad_uuid(&snap.board, finger_str)?;
                    wb.finger_pad = fp;
                    pad_changed = true;
                }
                if pad_changed {
                    let (_, net_a) = resolve_pad_uuid(&snap.board, &wb.die_pad)?;
                    let (_, net_b) = resolve_pad_uuid(&snap.board, &wb.finger_pad)?;
                    if net_a != net_b {
                        return Err(EngineError(format!(
                            "wire bond cannot join pads of different nets ('{}' and '{}')",
                            snap.board.net_name(net_a),
                            snap.board.net_name(net_b)
                        )));
                    }
                    wb.net = net_a;
                }
                e.apply(vec![Op::Replace(Item::WireBond(wb))])?;
                Ok(format!("updated wire bond {actual_uuid}"))
            })();
            reply(res)
        }),
    )?;

    // place.wire_bonds_auto DIE_REF [diameter] [material] [loop]
    let mut s = CommandSpec::new("place.wire_bonds_auto", "Auto-Bond Die Pads");
    s.description = "Connect each unbonded netted pad of DIE_REF to the nearest free pad of the same net on another footprint.".into();
    s.keywords = vec!["wire".into(), "bond".into(), "auto".into(), "die".into()];
    s.menu = Some("Place/Auto-Bond Die Pads…".into());
    s.mcp_name = Some("place_wire_bonds_auto".into());
    s.example = Some("place.wire_bonds_auto U1".into());
    s.params = vec![
        ParamSpec::required("die_ref", ParamType::Text).doc("Reference designator of the die footprint."),
        ParamSpec::optional("diameter", ParamType::Text, Value::Text(String::new())).doc("Optional wire diameter (default 0.025mm)."),
        ParamSpec::optional("material", ParamType::Text, Value::Text(String::new())).doc("Optional wire material (default gold)."),
        ParamSpec::optional("loop", ParamType::Text, Value::Text(String::new())).doc("Optional loop profile."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units.get().unit;
                let die_ref = p.str("die_ref").unwrap_or("").trim();
                let snap = e.snapshot()?;
                let die_fp = snap
                    .board
                    .footprints
                    .iter()
                    .find(|f| f.reference == die_ref)
                    .ok_or_else(|| EngineError(format!("no footprint '{die_ref}'")))?;

                let diameter = parse_diameter(p.str("diameter").unwrap_or(""), default_unit)?.unwrap_or(DEFAULT_DIAMETER_NM);
                let mat_str = p.str("material").unwrap_or("").trim();
                let material = if mat_str.is_empty() { "gold".to_owned() } else { mat_str.to_owned() };
                let loop_profile = parse_loop(p.str("loop").unwrap_or(""))?.unwrap_or_default();

                let mut used_pads: HashSet<String> = HashSet::new();
                for w in snap.board.wire_bonds.iter() {
                    used_pads.insert(w.die_pad.clone());
                    used_pads.insert(w.finger_pad.clone());
                }

                let mut ops = Vec::new();
                for dp in &die_fp.pads {
                    if dp.uuid.is_empty() || dp.net.is_none() || used_pads.contains(&dp.uuid) {
                        continue;
                    }
                    let mut best: Option<(i128, String)> = None;
                    for fp in snap.board.footprints.iter() {
                        if fp.uuid == die_fp.uuid {
                            continue;
                        }
                        for cand in &fp.pads {
                            if cand.uuid.is_empty() || cand.net != dp.net || used_pads.contains(&cand.uuid) {
                                continue;
                            }
                            let dx = (cand.pos.x - dp.pos.x) as i128;
                            let dy = (cand.pos.y - dp.pos.y) as i128;
                            let dist2 = dx * dx + dy * dy;
                            let better = match &best {
                                None => true,
                                Some((b_d2, b_uuid)) => (dist2, &cand.uuid) < (*b_d2, b_uuid),
                            };
                            if better {
                                best = Some((dist2, cand.uuid.clone()));
                            }
                        }
                    }
                    if let Some((_, finger_uuid)) = best {
                        used_pads.insert(dp.uuid.clone());
                        used_pads.insert(finger_uuid.clone());
                        ops.push(Op::Add(Item::WireBond(WireBond {
                            uuid: new_uuid(),
                            die_pad: dp.uuid.clone(),
                            finger_pad: finger_uuid,
                            diameter,
                            material: material.clone(),
                            loop_profile: loop_profile.clone(),
                            net: dp.net,
                        })));
                    }
                }
                if ops.is_empty() {
                    return Err(EngineError(format!("no unbonded die pads with matching free finger pads on '{die_ref}'")));
                }
                let count = ops.len();
                e.apply(ops)?;
                Ok(format!("placed {count} wire bond(s) on {die_ref}"))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
