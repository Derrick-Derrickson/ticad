//! Align, distribute, and move-to-grid operations (T2.440, REQ_BRD_095,
//! REQ_BRD_096, REQ_BRD_097, REQ_BRD_101, ARCH_PLACE_001).

use std::sync::Arc;
use ticad_core::{Op, Snapshot};
use ticad_model::board::Board;
use ticad_model::grid::GridObjectType;
use ticad_model::item::ItemKind;
use ticad_model::units::{Point, Rect};

use crate::transform::{collect_targets, find_target, item_anchor, item_bbox, move_one};
use crate::{courtyard, EngineError};

/// Alignment edge or centre line for `align.*` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignEdge {
    Left,
    Right,
    Top,
    Bottom,
    CentreX,
    CentreY,
}

/// Distribution axis for `distribute.*` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistributeAxis {
    Horizontal,
    Vertical,
}

/// Distribution spacing mode for `distribute.*` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistributeMode {
    Centres,
    Gaps,
}

/// Which extent source was used when computing alignment or distribution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtentKind {
    Courtyard,
    Bounds,
    Mixed,
}

impl ExtentKind {
    /// Human-readable label for command replies.
    pub fn describe(self) -> &'static str {
        match self {
            ExtentKind::Courtyard => "courtyard",
            ExtentKind::Bounds => "bounds",
            ExtentKind::Mixed => "courtyard and bounds",
        }
    }
}

/// Result of an `align.*` or `distribute.*` operation.
pub struct AlignOutcome {
    pub ops: Vec<Op>,
    pub extent_kind: ExtentKind,
    pub moved: usize,
}

/// Parse a distribution mode string (`centres`/`centers` or `gaps`).
pub fn parse_distribute_mode(raw: &str) -> Result<DistributeMode, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "centres" | "centers" | "centre" | "center" => Ok(DistributeMode::Centres),
        "gaps" | "gap" => Ok(DistributeMode::Gaps),
        other => Err(EngineError(format!(
            "mode must be 'centres' or 'gaps', not '{other}'"
        ))),
    }
}

fn item_extent(b: &Board, kind: ItemKind, uuid: &str) -> (Rect, bool) {
    if kind == ItemKind::Footprint {
        let f = &b.footprints[b.footprints.by_uuid(uuid).unwrap()];
        let cy = courtyard(f);
        if !cy.is_empty() {
            return (cy, true);
        }
    }
    (item_bbox(b, kind, uuid), false)
}

fn combine_extent_kind(used_courtyard: bool, used_bounds: bool) -> ExtentKind {
    match (used_courtyard, used_bounds) {
        (true, false) => ExtentKind::Courtyard,
        (true, true) => ExtentKind::Mixed,
        (false, _) => ExtentKind::Bounds,
    }
}

fn is_non_spatial(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Group
            | ItemKind::Pad
            | ItemKind::Stackup
            | ItemKind::Padstack
            | ItemKind::PadShape
            | ItemKind::Variant
            | ItemKind::FabNote
            | ItemKind::Area
    )
}

fn round_div_i128(num: i128, den: i128) -> i64 {
    debug_assert!(den > 0);
    if num >= 0 {
        ((num + den / 2) / den) as i64
    } else {
        ((num - den / 2) / den) as i64
    }
}

/// Align the selected items on `edge`, optionally relative to `anchor` (leaving `anchor` unmoved).
pub fn align_items(
    snap: &Arc<Snapshot>,
    selection: &[String],
    edge: AlignEdge,
    anchor: Option<&str>,
) -> Result<AlignOutcome, EngineError> {
    let b = &snap.board;
    let anchor_uuid = anchor.map(str::trim).filter(|s| !s.is_empty());

    let mut used_courtyard = false;
    let mut used_bounds = false;

    let (targets, target_coord) = if let Some(au) = anchor_uuid {
        let Some(akind) = find_target(b, au)? else {
            return Err(EngineError(format!("no board object {au}")));
        };
        if is_non_spatial(akind) {
            return Err(EngineError(format!("cannot align to {} {au}", akind.name())));
        }
        let (arect, is_cy) = item_extent(b, akind, au);
        if is_cy {
            used_courtyard = true;
        } else {
            used_bounds = true;
        }

        let coord = match edge {
            AlignEdge::Left => arect.min.x,
            AlignEdge::Right => arect.max.x,
            AlignEdge::Top => arect.min.y,
            AlignEdge::Bottom => arect.max.y,
            AlignEdge::CentreX => arect.center().x,
            AlignEdge::CentreY => arect.center().y,
        };

        let filtered: Vec<String> = selection
            .iter()
            .filter(|u| u.as_str() != au)
            .cloned()
            .collect();
        let targets = if filtered.is_empty() {
            if selection.is_empty() {
                return Err(EngineError(
                    "nothing selected; select objects or pass their UUIDs or references".into(),
                ));
            }
            Vec::new()
        } else {
            collect_targets(b, &filtered)?
        };
        (targets, coord)
    } else {
        let targets = collect_targets(b, selection)?;
        let mut union = Rect::EMPTY;
        for (kind, uuid) in &targets {
            let (r, is_cy) = item_extent(b, *kind, uuid);
            if is_cy {
                used_courtyard = true;
            } else {
                used_bounds = true;
            }
            union = union.union(&r);
        }
        let coord = match edge {
            AlignEdge::Left => union.min.x,
            AlignEdge::Right => union.max.x,
            AlignEdge::Top => union.min.y,
            AlignEdge::Bottom => union.max.y,
            AlignEdge::CentreX => union.center().x,
            AlignEdge::CentreY => union.center().y,
        };
        (targets, coord)
    };

    let mut ops = Vec::new();
    for (kind, uuid) in &targets {
        if anchor_uuid == Some(uuid.as_str()) {
            continue;
        }
        let (r, is_cy) = item_extent(b, *kind, uuid);
        if is_cy {
            used_courtyard = true;
        } else {
            used_bounds = true;
        }
        let delta = match edge {
            AlignEdge::Left => Point::new(target_coord - r.min.x, 0),
            AlignEdge::Right => Point::new(target_coord - r.max.x, 0),
            AlignEdge::Top => Point::new(0, target_coord - r.min.y),
            AlignEdge::Bottom => Point::new(0, target_coord - r.max.y),
            AlignEdge::CentreX => Point::new(target_coord - r.center().x, 0),
            AlignEdge::CentreY => Point::new(0, target_coord - r.center().y),
        };
        if delta != Point::ZERO {
            ops.push(move_one(b, *kind, uuid, delta));
        }
    }

    let moved = ops.len();
    Ok(AlignOutcome {
        ops,
        extent_kind: combine_extent_kind(used_courtyard, used_bounds),
        moved,
    })
}

/// Distribute three or more selected items along `axis` with equal centre spacing or equal gaps,
/// leaving the two extreme end items unmoved.
pub fn distribute_items(
    snap: &Arc<Snapshot>,
    selection: &[String],
    axis: DistributeAxis,
    mode: DistributeMode,
) -> Result<AlignOutcome, EngineError> {
    let b = &snap.board;
    let targets = collect_targets(b, selection)?;
    if targets.len() < 3 {
        return Err(EngineError(
            "distribute requires at least 3 selected items".into(),
        ));
    }

    let mut used_courtyard = false;
    let mut used_bounds = false;
    let mut entries: Vec<(ItemKind, String, Rect)> = Vec::with_capacity(targets.len());
    for (kind, uuid) in targets {
        let (r, is_cy) = item_extent(b, kind, &uuid);
        if is_cy {
            used_courtyard = true;
        } else {
            used_bounds = true;
        }
        entries.push((kind, uuid, r));
    }

    entries.sort_by(|a, c| {
        let key_a = match axis {
            DistributeAxis::Horizontal => (a.2.center().x, a.2.min.x),
            DistributeAxis::Vertical => (a.2.center().y, a.2.min.y),
        };
        let key_c = match axis {
            DistributeAxis::Horizontal => (c.2.center().x, c.2.min.x),
            DistributeAxis::Vertical => (c.2.center().y, c.2.min.y),
        };
        key_a.cmp(&key_c).then_with(|| a.1.cmp(&c.1))
    });

    let n = entries.len();
    let intervals = (n - 1) as i128;
    let mut ops = Vec::new();

    match mode {
        DistributeMode::Centres => {
            let first_c = match axis {
                DistributeAxis::Horizontal => entries[0].2.center().x as i128,
                DistributeAxis::Vertical => entries[0].2.center().y as i128,
            };
            let last_c = match axis {
                DistributeAxis::Horizontal => entries[n - 1].2.center().x as i128,
                DistributeAxis::Vertical => entries[n - 1].2.center().y as i128,
            };
            let span = last_c - first_c;
            for (i, (kind, uuid, r)) in entries.iter().enumerate().take(n - 1).skip(1) {
                let target_c = first_c as i64 + round_div_i128(span * (i as i128), intervals);
                let delta = match axis {
                    DistributeAxis::Horizontal => Point::new(target_c - r.center().x, 0),
                    DistributeAxis::Vertical => Point::new(0, target_c - r.center().y),
                };
                if delta != Point::ZERO {
                    ops.push(move_one(b, *kind, uuid, delta));
                }
            }
        }
        DistributeMode::Gaps => {
            let start_edge = match axis {
                DistributeAxis::Horizontal => entries[0].2.max.x as i128,
                DistributeAxis::Vertical => entries[0].2.max.y as i128,
            };
            let end_edge = match axis {
                DistributeAxis::Horizontal => entries[n - 1].2.min.x as i128,
                DistributeAxis::Vertical => entries[n - 1].2.min.y as i128,
            };
            let middle_size: i128 = entries[1..n - 1]
                .iter()
                .map(|(_, _, r)| match axis {
                    DistributeAxis::Horizontal => r.width() as i128,
                    DistributeAxis::Vertical => r.height() as i128,
                })
                .sum();
            let total_gap = (end_edge - start_edge) - middle_size;

            let mut acc_size = 0i128;
            for (i, (kind, uuid, r)) in entries.iter().enumerate().take(n - 1).skip(1) {
                let target_min =
                    (start_edge + acc_size) as i64 + round_div_i128(total_gap * (i as i128), intervals);
                let (size, delta) = match axis {
                    DistributeAxis::Horizontal => (r.width() as i128, Point::new(target_min - r.min.x, 0)),
                    DistributeAxis::Vertical => (r.height() as i128, Point::new(0, target_min - r.min.y)),
                };
                acc_size += size;
                if delta != Point::ZERO {
                    ops.push(move_one(b, *kind, uuid, delta));
                }
            }
        }
    }

    let moved = ops.len();
    Ok(AlignOutcome {
        ops,
        extent_kind: combine_extent_kind(used_courtyard, used_bounds),
        moved,
    })
}

/// Snap the origin of every selected component (or item anchor) to the nearest point on the
/// placement grid (`GridObjectType::Components` override if enabled, else the active grid).
pub fn align_to_grid(snap: &Arc<Snapshot>, selection: &[String]) -> Result<Vec<Op>, EngineError> {
    let b = &snap.board;
    let targets = collect_targets(b, selection)?;
    let grid = b
        .grids
        .override_grid(GridObjectType::Components)
        .or_else(|| b.grids.active_grid())
        .ok_or_else(|| EngineError("board has no active or placement grid".into()))?;

    let mut ops = Vec::new();
    for (kind, uuid) in targets {
        let origin = item_anchor(b, kind, &uuid);
        let snapped = grid.nearest(origin);
        let delta = snapped - origin;
        if delta != Point::ZERO {
            ops.push(move_one(b, kind, &uuid, delta));
        }
    }
    Ok(ops)
}
