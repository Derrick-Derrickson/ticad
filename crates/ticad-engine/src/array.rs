//! Rectangular array duplication and arrangement with renumbering
//! (T2.441, REQ_BRD_162, REQ_BRD_163, REQ_BRD_164, ARCH_PLACE_001).

use std::collections::{HashMap, HashSet};
use ticad_core::{Op, Snapshot};
use ticad_model::board::{Board, Footprint, GraphicGeom};
use ticad_model::item::{Item, ItemKind};
use ticad_model::units::{Point, Rect};

use crate::duplicate::{
    board_has_uuid, duplicate_footprint, duplicate_non_footprints, split_reference,
};
use crate::transform::{collect_targets, find_target, item_anchor, item_bbox, move_one};
use crate::EngineError;

/// Maximum number of grid cells allowed in a single rectangular array.
pub const MAX_ARRAY_CELLS: usize = 10_000;

/// Whether `array.rect` duplicates the selection into a grid or arranges existing items into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrayMode {
    #[default]
    Duplicate,
    Arrange,
}

/// Numbering scheme for footprint references and pad numbers in an array.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NumberingScheme {
    None,
    #[default]
    Continue,
    ByRow,
    ByColumn,
    Alphanumeric,
}

/// Numbering configuration for [`RectArrayOptions`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberingOptions {
    pub scheme: NumberingScheme,
    pub start: Option<usize>,
    pub step: usize,
    pub skip_letters: String,
    pub renumber_pads: bool,
}

impl Default for NumberingOptions {
    fn default() -> Self {
        Self {
            scheme: NumberingScheme::Continue,
            start: None,
            step: 1,
            skip_letters: String::new(),
            renumber_pads: false,
        }
    }
}

/// Parameters for [`rectangular_array`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RectArrayOptions {
    pub rows: usize,
    pub cols: usize,
    pub dx: i64,
    pub dy: i64,
    pub stagger: usize,
    pub offset: Point,
    pub mode: ArrayMode,
    pub numbering: NumberingOptions,
}

fn build_alphabet(skip_letters: &str) -> Result<Vec<char>, EngineError> {
    let skip: HashSet<char> = skip_letters
        .chars()
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let alphabet: Vec<char> = ('A'..='Z').filter(|c| !skip.contains(c)).collect();
    if alphabet.is_empty() {
        return Err(EngineError(
            "skip_letters cannot exclude all A-Z letters".into(),
        ));
    }
    Ok(alphabet)
}

fn alpha_row_label(mut row: usize, alphabet: &[char]) -> String {
    let base = alphabet.len();
    let mut chars = Vec::new();
    loop {
        chars.push(alphabet[row % base]);
        if row < base {
            break;
        }
        row = row / base - 1;
    }
    chars.reverse();
    chars.into_iter().collect()
}

/// Compute the relative displacement for grid cell `(row, col)`.
fn cell_delta(row: usize, col: usize, opts: &RectArrayOptions) -> Point {
    let r = row as i64;
    let c = col as i64;
    let (ox, oy) = if opts.stagger >= 2 {
        let s = opts.stagger as i64;
        let phase = r % s;
        if opts.offset != Point::ZERO {
            (phase * opts.offset.x, phase * opts.offset.y)
        } else {
            (phase * (opts.dx / s), 0)
        }
    } else {
        (opts.offset.x, opts.offset.y)
    };
    Point::new(c * opts.dx + ox, r * opts.dy + oy)
}

struct Numberer {
    scheme: NumberingScheme,
    start: Option<usize>,
    step: usize,
    alphabet: Vec<char>,
    renumber_pads: bool,
    rows: usize,
    cols: usize,
    next_seq: HashMap<String, usize>,
}

impl Numberer {
    fn new(opts: &RectArrayOptions) -> Result<Self, EngineError> {
        if opts.numbering.scheme != NumberingScheme::None && opts.numbering.step == 0 {
            return Err(EngineError(
                "numbering step must be at least 1".into(),
            ));
        }
        let alphabet = if opts.numbering.scheme == NumberingScheme::Alphanumeric {
            build_alphabet(&opts.numbering.skip_letters)?
        } else {
            Vec::new()
        };
        Ok(Self {
            scheme: opts.numbering.scheme,
            start: opts.numbering.start,
            step: opts.numbering.step.max(1),
            alphabet,
            renumber_pads: opts.numbering.renumber_pads,
            rows: opts.rows,
            cols: opts.cols,
            next_seq: HashMap::new(),
        })
    }

    fn cell_index(&self, row: usize, col: usize) -> usize {
        match self.scheme {
            NumberingScheme::ByColumn => col * self.rows + row,
            _ => row * self.cols + col,
        }
    }

    fn next_reference(
        &mut self,
        taken: &mut HashSet<String>,
        orig_ref: &str,
        row: usize,
        col: usize,
        slot: usize,
        prefix_count: usize,
    ) -> String {
        if self.scheme == NumberingScheme::None {
            return orig_ref.to_string();
        }
        let (prefix, orig_num) = split_reference(orig_ref);
        let count = prefix_count.max(1);
        match self.scheme {
            NumberingScheme::Continue => {
                let n = self
                    .next_seq
                    .entry(prefix.to_string())
                    .or_insert_with(|| self.start.unwrap_or_else(|| orig_num.saturating_add(self.step).max(1)));
                loop {
                    let candidate = format!("{prefix}{}", *n);
                    *n += self.step;
                    if taken.insert(candidate.clone()) {
                        return candidate;
                    }
                }
            }
            NumberingScheme::ByRow | NumberingScheme::ByColumn => {
                let start = self.start.unwrap_or(1);
                let mut n = start + (self.cell_index(row, col) * count + slot) * self.step;
                loop {
                    let candidate = format!("{prefix}{n}");
                    if taken.insert(candidate.clone()) {
                        return candidate;
                    }
                    n += self.step;
                }
            }
            NumberingScheme::Alphanumeric => {
                let row_lbl = alpha_row_label(row, &self.alphabet);
                let start = self.start.unwrap_or(1);
                let mut col_num = start + (col * count + slot) * self.step;
                loop {
                    let candidate = format!("{prefix}{row_lbl}{col_num}");
                    if taken.insert(candidate.clone()) {
                        return candidate;
                    }
                    col_num += self.step;
                }
            }
            NumberingScheme::None => orig_ref.to_string(),
        }
    }

    fn apply_pad_numbering(&self, fp: &mut Footprint, row: usize, col: usize, copy_seq: usize) {
        if !self.renumber_pads || self.scheme == NumberingScheme::None || fp.pads.is_empty() {
            return;
        }
        let pad_count = fp.pads.len();
        let start = self.start.unwrap_or(1);
        match self.scheme {
            NumberingScheme::Continue => {
                for (j, pad) in fp.pads.iter_mut().enumerate() {
                    let n = if let Some(s) = self.start {
                        s + (copy_seq * pad_count + j) * self.step
                    } else {
                        let base = pad.number.parse::<usize>().unwrap_or(j + 1);
                        base + (copy_seq + 1) * pad_count * self.step
                    };
                    pad.number = n.to_string();
                }
            }
            NumberingScheme::ByRow | NumberingScheme::ByColumn => {
                let idx = self.cell_index(row, col);
                for (j, pad) in fp.pads.iter_mut().enumerate() {
                    let n = start + (idx * pad_count + j) * self.step;
                    pad.number = n.to_string();
                }
            }
            NumberingScheme::Alphanumeric => {
                let row_lbl = alpha_row_label(row, &self.alphabet);
                for (j, pad) in fp.pads.iter_mut().enumerate() {
                    let col_num = start + (col * pad_count + j) * self.step;
                    pad.number = format!("{row_lbl}{col_num}");
                }
            }
            NumberingScheme::None => {}
        }
    }
}

fn update_footprint_reference(fp: &mut Footprint, new_ref: String) {
    let old_ref = fp.reference.clone();
    fp.reference = new_ref.clone();
    if let Some(rf) = fp.field_mut("Reference") {
        rf.text = new_ref.clone();
    }
    for g in &mut fp.graphics {
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && !old_ref.is_empty()
            && item.text == old_ref
        {
            item.text = new_ref.clone();
        }
    }
}

/// Build operations for a single commit that duplicates or arranges `selection` (UUIDs) into a
/// rectangular array according to `opts`.
pub fn rectangular_array(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &RectArrayOptions,
) -> Result<Vec<Op>, EngineError> {
    if opts.rows == 0 || opts.cols == 0 {
        return Err(EngineError(
            "rows and cols must both be at least 1".into(),
        ));
    }
    if opts.rows.checked_mul(opts.cols).is_none_or(|c| c > MAX_ARRAY_CELLS) {
        return Err(EngineError(format!(
            "array size {}x{} exceeds maximum of {MAX_ARRAY_CELLS} cells",
            opts.rows, opts.cols
        )));
    }
    if selection.is_empty() {
        return Err(EngineError(
            "nothing selected; select objects or pass their UUIDs or references".into(),
        ));
    }

    let mut numberer = Numberer::new(opts)?;
    match opts.mode {
        ArrayMode::Duplicate => rectangular_duplicate(snapshot, selection, opts, &mut numberer),
        ArrayMode::Arrange => rectangular_arrange(snapshot, selection, opts, &mut numberer),
    }
}

fn rectangular_duplicate(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &RectArrayOptions,
    numberer: &mut Numberer,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;
    let mut selected = HashSet::with_capacity(selection.len());
    for uuid in selection {
        if !board_has_uuid(b, uuid) {
            return Err(EngineError(format!("no board object {uuid}")));
        }
        selected.insert(uuid.as_str());
    }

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

    let mut prefix_counts: HashMap<&str, usize> = HashMap::new();
    for f in &fps {
        let (prefix, _) = split_reference(&f.reference);
        *prefix_counts.entry(prefix).or_insert(0) += 1;
    }

    let mut taken: HashSet<String> = b.footprints.iter().map(|f| f.reference.clone()).collect();
    let mut ops = Vec::new();
    let mut copy_seq = 0usize;

    for row in 0..opts.rows {
        for col in 0..opts.cols {
            let delta = cell_delta(row, col, opts);
            if row == 0 && col == 0 && delta == Point::ZERO {
                continue;
            }
            let mut uuid_map = HashMap::new();
            let mut prefix_slots: HashMap<&str, usize> = HashMap::new();
            for f in &fps {
                let (prefix, _) = split_reference(&f.reference);
                let count = prefix_counts.get(prefix).copied().unwrap_or(1);
                let slot = prefix_slots.entry(prefix).or_insert(0);
                let new_ref =
                    numberer.next_reference(&mut taken, &f.reference, row, col, *slot, count);
                *slot += 1;
                let mut fc = duplicate_footprint(f, new_ref, delta);
                numberer.apply_pad_numbering(&mut fc, row, col, copy_seq);
                uuid_map.insert(f.uuid.clone(), fc.uuid.clone());
                ops.push(Op::Add(Item::Footprint(fc)));
            }
            duplicate_non_footprints(b, &selected, delta, &mut uuid_map, &mut ops);
            copy_seq += 1;
        }
    }

    Ok(ops)
}

pub(crate) struct ArrangeItem {
    pub(crate) anchor: Point,
    pub(crate) members: Vec<(ItemKind, String)>,
}

/// Collect top-level items to arrange: a selected group stays a single item anchored at its
/// bounding-box centre so all of its members move together by one delta.
pub(crate) fn collect_arrange_items(
    b: &Board,
    selection: &[String],
) -> Result<Vec<ArrangeItem>, EngineError> {
    let mut seen_top = HashSet::new();
    let mut seen_members = HashSet::new();
    let mut items = Vec::new();

    for uuid in selection {
        if !seen_top.insert(uuid.clone()) {
            continue;
        }
        let Some(kind) = find_target(b, uuid)? else {
            return Err(EngineError(format!("no board object {uuid}")));
        };
        let raw_members = collect_targets(b, std::slice::from_ref(uuid))?;
        let members: Vec<(ItemKind, String)> = raw_members
            .into_iter()
            .filter(|(_, u)| seen_members.insert(u.clone()))
            .collect();
        if members.is_empty() {
            continue;
        }
        let anchor = if kind == ItemKind::Group {
            let mut bbox = Rect::EMPTY;
            for (k, u) in &members {
                bbox = bbox.union(&item_bbox(b, *k, u));
            }
            if bbox.is_empty() {
                item_anchor(b, members[0].0, &members[0].1)
            } else {
                bbox.center()
            }
        } else {
            item_anchor(b, members[0].0, &members[0].1)
        };
        items.push(ArrangeItem { anchor, members });
    }

    if items.is_empty() {
        return Err(EngineError("selection contains no movable objects".into()));
    }
    Ok(items)
}

fn rectangular_arrange(
    snapshot: &Snapshot,
    selection: &[String],
    opts: &RectArrayOptions,
    numberer: &mut Numberer,
) -> Result<Vec<Op>, EngineError> {
    let b = &snapshot.board;
    let items = collect_arrange_items(b, selection)?;
    let capacity = opts.rows.saturating_mul(opts.cols);
    if items.len() > capacity {
        return Err(EngineError(format!(
            "selection has {} items, which exceeds the {}x{} ({capacity}) array capacity",
            items.len(),
            opts.rows,
            opts.cols
        )));
    }

    let origin = items[0].anchor;
    let arranged_fp_uuids: HashSet<&str> = items
        .iter()
        .flat_map(|it| it.members.iter())
        .filter(|(k, _)| *k == ItemKind::Footprint)
        .map(|(_, u)| u.as_str())
        .collect();
    let mut taken: HashSet<String> = b
        .footprints
        .iter()
        .filter(|f| !arranged_fp_uuids.contains(f.uuid.as_str()))
        .map(|f| f.reference.clone())
        .collect();

    let mut ops = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let row = idx / opts.cols;
        let col = idx % opts.cols;
        let target_pos = origin + cell_delta(row, col, opts);
        let delta = target_pos - item.anchor;

        let mut prefix_counts: HashMap<String, usize> = HashMap::new();
        if numberer.scheme != NumberingScheme::None {
            for (kind, uuid) in &item.members {
                if *kind == ItemKind::Footprint
                    && let Some(i) = b.footprints.by_uuid(uuid)
                {
                    let (prefix, _) = split_reference(&b.footprints[i].reference);
                    *prefix_counts.entry(prefix.to_string()).or_insert(0) += 1;
                }
            }
        }
        let mut prefix_slots: HashMap<String, usize> = HashMap::new();

        for (kind, uuid) in &item.members {
            let op = move_one(b, *kind, uuid, delta);
            let op = if let Op::Replace(Item::Footprint(mut fp)) = op {
                if numberer.scheme != NumberingScheme::None {
                    let (prefix, _) = split_reference(&fp.reference);
                    let count = prefix_counts.get(prefix).copied().unwrap_or(1);
                    let slot = prefix_slots.entry(prefix.to_string()).or_insert(0);
                    let new_ref =
                        numberer.next_reference(&mut taken, &fp.reference, row, col, *slot, count);
                    *slot += 1;
                    update_footprint_reference(&mut fp, new_ref);
                    numberer.apply_pad_numbering(&mut fp, row, col, idx);
                }
                Op::Replace(Item::Footprint(fp))
            } else {
                op
            };
            ops.push(op);
        }
    }

    Ok(ops)
}
