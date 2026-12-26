//! Deterministic shelf packer for arranging components in a rectangle, a room, or outside the
//! board outline (T3.022, REQ_BRD_124, REQ_BRD_125, REQ_BRD_126, ARCH_PLACE_002).

use std::collections::{HashMap, HashSet};
use ticad_core::lock::is_locked;
use ticad_core::mech_owner::is_owned;
use ticad_core::{Op, Snapshot};
use ticad_model::area::{within, RuleArea};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point, Rect};

use crate::transform::{item_bbox, move_one};
use crate::{courtyard, EngineError};

/// Target region for [`arrange_components`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrangeTarget {
    /// Pack inside a user-drawn rectangle.
    Rect(Rect),
    /// Pack each component inside its assigned room.
    Room,
    /// Pack into a compact block beside the board outline.
    Outside,
}

/// Grouping key used to keep related components together during packing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrangeGroupBy {
    #[default]
    Auto,
    Sheet,
    Room,
    Value,
    None,
}

impl ArrangeGroupBy {
    /// The `group_by` string that [`parse_arrange_group_by`] reads back as this key.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Sheet => "sheet",
            Self::Room => "room",
            Self::Value => "value",
            Self::None => "none",
        }
    }
}

/// Options for [`arrange_components`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrangeOptions {
    pub target: ArrangeTarget,
    pub spacing: Nm,
    pub group_by: ArrangeGroupBy,
}

/// Result of [`arrange_components`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArrangeOutcome {
    pub ops: Vec<Op>,
    pub moved: Vec<String>,
    pub unplaced: Vec<String>,
    pub locked: Vec<String>,
    /// Mechanically owned components, which stay where they are.
    pub owned: Vec<String>,
}

impl ArrangeOutcome {
    /// Human-readable summary of the arrangement result.
    pub fn describe(&self) -> String {
        let mut parts = vec![format!("arranged {} component(s)", self.moved.len())];
        if !self.locked.is_empty() {
            parts.push(format!(
                "{} locked stayed: {}",
                self.locked.len(),
                self.locked.join(", ")
            ));
        }
        if !self.owned.is_empty() {
            parts.push(format!(
                "{} mechanically owned stayed: {}",
                self.owned.len(),
                self.owned.join(", ")
            ));
        }
        if !self.unplaced.is_empty() {
            parts.push(format!(
                "{} did not fit: {}",
                self.unplaced.len(),
                self.unplaced.join(", ")
            ));
        }
        parts.join("; ")
    }
}

/// Parse a `group_by` string (`auto`, `sheet`, `room`, `value`, `none`).
pub fn parse_arrange_group_by(raw: &str) -> Result<ArrangeGroupBy, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(ArrangeGroupBy::Auto),
        "sheet" | "sheet_path" => Ok(ArrangeGroupBy::Sheet),
        "room" => Ok(ArrangeGroupBy::Room),
        "value" => Ok(ArrangeGroupBy::Value),
        "none" => Ok(ArrangeGroupBy::None),
        other => Err(EngineError(format!(
            "group_by must be 'auto', 'sheet', 'room', 'value', or 'none', not '{other}'"
        ))),
    }
}

#[derive(Clone)]
struct PackItem {
    uuid: String,
    reference: String,
    layer: LayerId,
    w: Nm,
    h: Nm,
    origin_offset: Point,
    group_key: String,
    room_idx: Option<usize>,
}

struct Obstacle {
    layer: LayerId,
    rect: Rect,
}

fn rects_too_close(a: Rect, b: Rect, spacing: Nm) -> bool {
    a.min.x < b.max.x.saturating_add(spacing)
        && b.min.x < a.max.x.saturating_add(spacing)
        && a.min.y < b.max.y.saturating_add(spacing)
        && b.min.y < a.max.y.saturating_add(spacing)
}

fn footprint_extent(board: &Board, f: &Footprint) -> Rect {
    let cy = courtyard(f);
    if !cy.is_empty() {
        return cy;
    }
    let bbox = item_bbox(board, ItemKind::Footprint, &f.uuid);
    if !bbox.is_empty() {
        return bbox;
    }
    Rect::from_points(f.pos, f.pos)
}

fn outline_bbox(outline: &[Vec<Point>]) -> Rect {
    let mut r = Rect::EMPTY;
    for ring in outline {
        for &p in ring {
            r.add_point(p);
        }
    }
    r
}

fn rect_corners(r: Rect) -> [Point; 4] {
    [
        Point::new(r.min.x, r.min.y),
        Point::new(r.max.x, r.min.y),
        Point::new(r.max.x, r.max.y),
        Point::new(r.min.x, r.max.y),
    ]
}

fn group_key_for(
    f: &Footprint,
    room_label: Option<&str>,
    mode: ArrangeGroupBy,
) -> String {
    match mode {
        ArrangeGroupBy::None => String::new(),
        ArrangeGroupBy::Sheet => f.sheet_path().unwrap_or_default(),
        ArrangeGroupBy::Room => room_label.unwrap_or("").to_owned(),
        ArrangeGroupBy::Value => f.value.clone(),
        ArrangeGroupBy::Auto => {
            if let Some(r) = room_label.filter(|s| !s.is_empty()) {
                return format!("0:{r}");
            }
            if let Some(s) = f.sheet_path().filter(|s| !s.is_empty()) {
                return format!("1:{s}");
            }
            format!("2:{}", f.value)
        }
    }
}

struct PackState {
    ops: Vec<Op>,
    moved: Vec<String>,
    unplaced: Vec<(String, String)>,
}

fn pack_into_region(
    board: &Board,
    mut items: Vec<PackItem>,
    bounds: Rect,
    polygon: Option<&[Vec<Point>]>,
    spacing: Nm,
    obstacles: &[Obstacle],
    state: &mut PackState,
) {
    items.sort_by(|a, b| {
        a.group_key
            .cmp(&b.group_key)
            .then_with(|| b.h.cmp(&a.h))
            .then_with(|| b.w.cmp(&a.w))
            .then_with(|| a.reference.cmp(&b.reference))
            .then_with(|| a.uuid.cmp(&b.uuid))
    });

    let bounds_w = bounds.max.x.saturating_sub(bounds.min.x);
    let bounds_h = bounds.max.y.saturating_sub(bounds.min.y);

    let mut cursor_x = bounds.min.x;
    let mut cursor_y = bounds.min.y;
    let mut shelf_h: Nm = 0;

    for item in items {
        if item.w > bounds_w || item.h > bounds_h {
            state.unplaced.push((item.uuid, item.reference));
            continue;
        }

        let mut placed_pos: Option<Point> = None;
        let step_x = (item.w / 4).max(500_000);
        let step_y = (item.h / 4).max(500_000);

        loop {
            if cursor_x > bounds.min.x && cursor_x.saturating_add(item.w) > bounds.max.x {
                cursor_x = bounds.min.x;
                let dy = if shelf_h > 0 {
                    shelf_h.saturating_add(spacing)
                } else {
                    spacing.max(step_y).max(1)
                };
                cursor_y = cursor_y.saturating_add(dy);
                shelf_h = 0;
            }
            if cursor_y.saturating_add(item.h) > bounds.max.y {
                break;
            }
            if cursor_x.saturating_add(item.w) > bounds.max.x {
                break;
            }

            let cand = Rect::from_points(
                Point::new(cursor_x, cursor_y),
                Point::new(cursor_x + item.w, cursor_y + item.h),
            );

            if let Some(hit) = obstacles
                .iter()
                .find(|ob| ob.layer == item.layer && rects_too_close(cand, ob.rect, spacing))
            {
                cursor_x = hit.rect.max.x.saturating_add(spacing).max(cursor_x + 1);
                continue;
            }

            if let Some(outline) = polygon
                && !within(outline, &rect_corners(cand))
            {
                cursor_x = cursor_x.saturating_add(step_x);
                continue;
            }

            placed_pos = Some(Point::new(cursor_x, cursor_y));
            cursor_x = cursor_x.saturating_add(item.w).saturating_add(spacing);
            shelf_h = shelf_h.max(item.h);
            break;
        }

        match placed_pos {
            Some(slot_min) => {
                let idx = board.footprints.by_uuid(&item.uuid).unwrap();
                let f = &board.footprints[idx];
                let new_pos = Point::new(
                    slot_min.x + item.origin_offset.x,
                    slot_min.y + item.origin_offset.y,
                );
                let delta = new_pos - f.pos;
                if delta != Point::ZERO {
                    state
                        .ops
                        .push(move_one(board, ItemKind::Footprint, &item.uuid, delta));
                }
                state.moved.push(item.reference);
            }
            None => {
                state.unplaced.push((item.uuid, item.reference));
            }
        }
    }
}

fn item_fits_target(item: &PackItem, rooms: &[RuleArea], target: ArrangeTarget) -> bool {
    match target {
        ArrangeTarget::Rect(rect) => {
            let rw = rect.max.x.saturating_sub(rect.min.x);
            let rh = rect.max.y.saturating_sub(rect.min.y);
            item.w <= rw && item.h <= rh
        }
        ArrangeTarget::Room => {
            let Some(ri) = item.room_idx else {
                return false;
            };
            let bounds = outline_bbox(&rooms[ri].outline);
            if bounds.is_empty() {
                return false;
            }
            let rw = bounds.max.x.saturating_sub(bounds.min.x);
            let rh = bounds.max.y.saturating_sub(bounds.min.y);
            item.w <= rw && item.h <= rh
        }
        ArrangeTarget::Outside => true,
    }
}

fn run_pack_pass(
    board: &Board,
    items: &[PackItem],
    rooms: &[RuleArea],
    options: &ArrangeOptions,
    obstacles: &[Obstacle],
) -> PackState {
    let mut state = PackState {
        ops: Vec::new(),
        moved: Vec::new(),
        unplaced: Vec::new(),
    };

    match options.target {
        ArrangeTarget::Rect(rect) => {
            pack_into_region(
                board,
                items.to_vec(),
                rect,
                None,
                options.spacing,
                obstacles,
                &mut state,
            );
        }
        ArrangeTarget::Room => {
            let mut by_room: HashMap<usize, Vec<PackItem>> = HashMap::new();
            for item in items {
                if let Some(ri) = item.room_idx {
                    by_room.entry(ri).or_default().push(item.clone());
                } else {
                    state.unplaced.push((item.uuid.clone(), item.reference.clone()));
                }
            }
            let mut room_indices: Vec<usize> = by_room.keys().copied().collect();
            room_indices.sort_unstable();
            for ri in room_indices {
                let room_items = by_room.remove(&ri).unwrap_or_default();
                let room = &rooms[ri];
                let bounds = outline_bbox(&room.outline);
                if bounds.is_empty() {
                    for it in room_items {
                        state.unplaced.push((it.uuid, it.reference));
                    }
                    continue;
                }
                pack_into_region(
                    board,
                    room_items,
                    bounds,
                    Some(&room.outline),
                    options.spacing,
                    obstacles,
                    &mut state,
                );
            }
        }
        ArrangeTarget::Outside => {
            let b_box = board.bbox();
            let margin = options.spacing.max(2_000_000);
            let start_x = if b_box.is_empty() {
                0
            } else {
                b_box.max.x.saturating_add(margin)
            };
            let start_y = if b_box.is_empty() { 0 } else { b_box.min.y };

            let total_area: f64 = items
                .iter()
                .map(|it| {
                    (it.w.saturating_add(options.spacing)) as f64
                        * (it.h.saturating_add(options.spacing)) as f64
                })
                .sum();
            let max_w = items.iter().map(|it| it.w).max().unwrap_or(0);
            let target_w = (total_area.sqrt() * 1.25).ceil() as Nm;
            let block_w = target_w.max(max_w).max(1);
            let bounds = Rect::from_points(
                Point::new(start_x, start_y),
                Point::new(start_x.saturating_add(block_w), i64::MAX / 2),
            );
            pack_into_region(
                board,
                items.to_vec(),
                bounds,
                None,
                options.spacing,
                obstacles,
                &mut state,
            );
        }
    }

    state
}

/// Arrange `uuids` (footprints) according to `options` in one deterministic commit.
pub fn arrange_components(
    snapshot: &Snapshot,
    uuids: &[String],
    options: ArrangeOptions,
) -> Result<ArrangeOutcome, EngineError> {
    if uuids.is_empty() {
        return Err(EngineError("select components to arrange".into()));
    }
    if options.spacing < 0 {
        return Err(EngineError("spacing must not be negative".into()));
    }
    if let ArrangeTarget::Rect(rect) = options.target
        && (rect.is_empty() || rect.max.x <= rect.min.x || rect.max.y <= rect.min.y)
    {
        return Err(EngineError(
            "target rectangle must have positive width and height".into(),
        ));
    }

    let board = &snapshot.board;
    let rooms: Vec<RuleArea> = board
        .areas()
        .into_iter()
        .filter(|a| a.room.is_some())
        .collect();

    let mut fp_to_room: HashMap<String, usize> = HashMap::new();
    for (idx, room) in rooms.iter().enumerate() {
        for fp_uuid in room.components(board) {
            fp_to_room.entry(fp_uuid).or_insert(idx);
        }
    }

    let mut seen = HashSet::new();
    let mut active_items = Vec::new();
    let mut locked = Vec::new();
    let mut owned = Vec::new();
    let mut unplaced = Vec::new();

    for raw_uuid in uuids {
        if !seen.insert(raw_uuid.clone()) {
            continue;
        }
        let Some(fp_idx) = board.footprints.by_uuid(raw_uuid) else {
            return Err(EngineError(format!("unknown footprint '{raw_uuid}'")));
        };
        let f = &board.footprints[fp_idx];
        if is_locked(board, &f.uuid) {
            locked.push(f.reference.clone());
            continue;
        }
        if is_owned(board, &f.uuid) {
            owned.push(f.reference.clone());
            continue;
        }

        let ext = footprint_extent(board, f);
        let room_idx = fp_to_room.get(&f.uuid).copied();
        let room_label = room_idx.map(|i| {
            if rooms[i].name.is_empty() {
                rooms[i].uuid.as_str()
            } else {
                rooms[i].name.as_str()
            }
        });
        let group_key = group_key_for(f, room_label, options.group_by);

        let item = PackItem {
            uuid: f.uuid.clone(),
            reference: f.reference.clone(),
            layer: f.layer,
            w: (ext.max.x - ext.min.x).max(0),
            h: (ext.max.y - ext.min.y).max(0),
            origin_offset: Point::new(f.pos.x - ext.min.x, f.pos.y - ext.min.y),
            group_key,
            room_idx,
        };
        if item_fits_target(&item, &rooms, options.target) {
            active_items.push(item);
        } else {
            unplaced.push(item.reference);
        }
    }

    let final_state = loop {
        let active_uuids: HashSet<&str> = active_items.iter().map(|it| it.uuid.as_str()).collect();
        let obstacles: Vec<Obstacle> = board
            .footprints
            .iter()
            .filter(|f| !active_uuids.contains(f.uuid.as_str()))
            .map(|f| Obstacle {
                layer: f.layer,
                rect: footprint_extent(board, f),
            })
            .collect();

        let state = run_pack_pass(board, &active_items, &rooms, &options, &obstacles);
        if state.unplaced.is_empty() {
            break state;
        }

        let mut newly_unplaced = HashSet::new();
        for (uuid, reference) in state.unplaced {
            newly_unplaced.insert(uuid);
            unplaced.push(reference);
        }
        active_items.retain(|it| !newly_unplaced.contains(&it.uuid));
    };

    locked.sort();
    owned.sort();
    unplaced.sort();

    Ok(ArrangeOutcome {
        ops: final_state.ops,
        moved: final_state.moved,
        unplaced,
        locked,
        owned,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_group_by_variants() {
        assert_eq!(parse_arrange_group_by("").unwrap(), ArrangeGroupBy::Auto);
        assert_eq!(parse_arrange_group_by("auto").unwrap(), ArrangeGroupBy::Auto);
        assert_eq!(parse_arrange_group_by("sheet").unwrap(), ArrangeGroupBy::Sheet);
        assert_eq!(parse_arrange_group_by("room").unwrap(), ArrangeGroupBy::Room);
        assert_eq!(parse_arrange_group_by("value").unwrap(), ArrangeGroupBy::Value);
        assert_eq!(parse_arrange_group_by("none").unwrap(), ArrangeGroupBy::None);
        assert!(parse_arrange_group_by("invalid").is_err());
        use ArrangeGroupBy::{Auto, None, Room, Sheet, Value};
        for key in [Auto, Sheet, Room, Value, None] {
            assert_eq!(parse_arrange_group_by(key.as_str()).unwrap(), key);
        }
    }
}
