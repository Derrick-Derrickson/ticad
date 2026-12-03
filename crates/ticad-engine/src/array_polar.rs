//! Circular (polar) array duplication and arrangement
//! (T2.442, REQ_BRD_165, REQ_BRD_166, ARCH_PLACE_001).

use std::collections::{HashMap, HashSet};
use ticad_core::{Op, Snapshot};
use ticad_model::board::{Board, Footprint};
use ticad_model::item::Item;
use ticad_model::units::Point;

use crate::array::{collect_arrange_items, ArrayMode, MAX_ARRAY_CELLS};
use crate::duplicate::{
    board_has_uuid, duplicate_footprint, duplicate_non_footprints, next_free_reference,
    split_reference,
};
use crate::transform::{collect_targets, move_one, rotate_about, rotate_item_about, selection_centre};
use crate::EngineError;

/// Parameters for [`polar_array`].
#[derive(Clone, Debug, PartialEq)]
pub struct PolarArrayOptions {
    pub centre: Point,
    pub step_deg: f64,
    pub count: usize,
    pub start_deg: f64,
    pub mode: ArrayMode,
    pub rotate_items: bool,
}

fn angle_for_index(start_deg: f64, step_deg: f64, idx: usize) -> f64 {
    let raw = start_deg + (idx as f64) * step_deg;
    let rem = raw.rem_euclid(360.0);
    // Snap angles within 1e-9 deg of 0/360 so a full circle closes exactly.
    if rem < 1e-9 || (360.0 - rem) < 1e-9 {
        0.0
    } else {
        raw
    }
}

fn validate_options(selection: &[String], opts: &PolarArrayOptions) -> Result<(), EngineError> {
    if opts.count == 0 {
        return Err(EngineError("count must be at least 1".into()));
    }
    if opts.count > MAX_ARRAY_CELLS {
        return Err(EngineError(format!(
            "array count {} exceeds maximum of {MAX_ARRAY_CELLS}",
            opts.count
        )));
    }
    if !opts.step_deg.is_finite() || !opts.start_deg.is_finite() {
        return Err(EngineError("step and start angles must be finite".into()));
    }
    if selection.is_empty() {
        return Err(EngineError(
            "nothing selected; select objects or pass their UUIDs or references".into(),
        ));
    }
    Ok(())
}

/// Build operations for a single commit that duplicates or arranges `selection` (UUIDs) into a
/// circular array around `opts.centre`.
pub fn polar_array(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &PolarArrayOptions,
) -> Result<Vec<Op>, EngineError> {
    validate_options(selection, opts)?;
    match opts.mode {
        ArrayMode::Duplicate => polar_duplicate(snapshot, selection, opts),
        ArrayMode::Arrange => polar_arrange(snapshot, selection, opts),
    }
}

fn selection_anchor(b: &Board, selection: &[String]) -> Result<Point, EngineError> {
    let items = collect_arrange_items(b, selection)?;
    if items.len() == 1 {
        return Ok(items[0].anchor);
    }
    let targets = collect_targets(b, selection)?;
    Ok(selection_centre(b, &targets))
}

fn polar_duplicate(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &PolarArrayOptions,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;
    let mut selected = HashSet::with_capacity(selection.len());
    for uuid in selection {
        if !board_has_uuid(b, uuid) {
            return Err(EngineError(format!("no board object {uuid}")));
        }
        selected.insert(uuid.as_str());
    }

    let anchor = if opts.rotate_items {
        Point::ZERO
    } else {
        selection_anchor(b, selection)?
    };

    let mut fps: Vec<&Footprint> = b
        .footprints
        .iter()
        .filter(|f| selected.contains(f.uuid.as_str()))
        .collect();
    fps.sort_by(|a, c| {
        let (pa, na) = split_reference(&a.reference);
        let (pc, nc) = split_reference(&c.reference);
        (pa, na, a.reference.as_str(), a.uuid.as_str())
            .cmp(&(pc, nc, c.reference.as_str(), c.uuid.as_str()))
    });

    let mut taken: HashSet<String> = b.footprints.iter().map(|f| f.reference.clone()).collect();
    let mut ops = Vec::new();

    for idx in 0..opts.count {
        let angle = angle_for_index(opts.start_deg, opts.step_deg, idx);
        if idx == 0 && angle == 0.0 {
            continue;
        }
        let delta = if opts.rotate_items {
            Point::ZERO
        } else {
            rotate_about(anchor, opts.centre, angle) - anchor
        };

        let mut uuid_map = HashMap::new();
        let mut copy_ops = Vec::new();
        for f in &fps {
            let new_ref = next_free_reference(&mut taken, &f.reference);
            let fc = duplicate_footprint(f, new_ref, delta);
            uuid_map.insert(f.uuid.clone(), fc.uuid.clone());
            copy_ops.push(Op::Add(Item::Footprint(fc)));
        }
        duplicate_non_footprints(b, &selected, delta, &mut uuid_map, &mut copy_ops);

        if opts.rotate_items && angle != 0.0 {
            for op in &mut copy_ops {
                if let Op::Add(item) = op {
                    rotate_item_about(item, opts.centre, angle);
                }
            }
        }
        ops.extend(copy_ops);
    }

    Ok(ops)
}

fn polar_arrange(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &PolarArrayOptions,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;
    let items = collect_arrange_items(b, selection)?;
    if items.len() > opts.count {
        return Err(EngineError(format!(
            "selection has {} items, which exceeds the {} array capacity",
            items.len(),
            opts.count
        )));
    }

    let base_vec = items[0].anchor - opts.centre;
    let mut ops = Vec::new();

    for (idx, item) in items.iter().enumerate() {
        let angle = angle_for_index(opts.start_deg, opts.step_deg, idx);
        let target_pos = opts.centre + base_vec.rotated(angle);
        let delta = target_pos - item.anchor;

        for (kind, uuid) in &item.members {
            let mut op = move_one(b, *kind, uuid, delta);
            if opts.rotate_items
                && angle != 0.0
                && let Op::Replace(ref mut it) = op
            {
                rotate_item_about(it, target_pos, angle);
            }
            ops.push(op);
        }
    }

    Ok(ops)
}
