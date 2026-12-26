//! Deterministic drill table computed once per snapshot from padstacks and via spans.
//!
//! One tool is created per `(post_machining, finished_size, tolerance, plated, span, shape,
//! back_drill)` in total-order sorted key order (never hash order), so tool numbering and symbols
//! are identical across runs and thread counts.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::drill_cbore::{face_span, post_machined, PostMachiningInfo};
use crate::framework::Snapshot;
use ticad_model::board::{Board, DrillInfo};
use ticad_model::layer::LayerId;
use ticad_model::padstack::{barrel_length, BackDrillCut, BackDrillStop, Face, Padstack, SlotShape};
use ticad_model::units::{Nm, Point};

/// Default drill-chart symbols assigned deterministically when a hole has no explicit symbol.
const DEFAULT_SYMBOLS: &[&str] = &[
    "+", "X", "O", "*", "#", "@", "A", "B", "C", "D", "E", "F", "G", "H", "J", "K", "L", "M",
    "N", "P", "Q", "R", "S", "T", "U", "V", "W", "Y", "Z",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoleShape {
    Round,
    Slot,
    /// A slot with square corners (REQ_LIB_038). Its drill path is that of a slot: a round bit
    /// cannot cut a square corner, so Excellon and Gerber drill files give it round ends, and
    /// only the drill report names it rectangular.
    RectSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoleOrigin {
    Via,
    Pad,
}

/// Normalized copper layer span of a hole, in board stack order (topmost layer first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrillSpan {
    pub start: LayerId,
    pub end: LayerId,
}

impl DrillSpan {
    fn normalized(stack: &[LayerId], a: LayerId, b: LayerId) -> Self {
        let pos = |l: LayerId| stack.iter().position(|&x| x == l);
        let (start, end) = match (pos(a), pos(b)) {
            (Some(ia), Some(ib)) => {
                if ia <= ib {
                    (a, b)
                } else {
                    (b, a)
                }
            }
            _ => {
                if a <= b {
                    (a, b)
                } else {
                    (b, a)
                }
            }
        };
        Self { start, end }
    }
}

/// Back-drill metadata for a back-drilled tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackDrillInfo {
    pub face: Face,
    pub stop_layer: Option<String>,
    pub depth: Option<Nm>,
    pub stub: Option<Nm>,
}

impl BackDrillInfo {
    fn face_rank(&self) -> u8 {
        match self.face {
            Face::Top => 0,
            Face::Bottom => 1,
        }
    }
}

impl Ord for BackDrillInfo {
    fn cmp(&self, other: &Self) -> Ordering {
        self.face_rank()
            .cmp(&other.face_rank())
            .then_with(|| self.stop_layer.cmp(&other.stop_layer))
            .then_with(|| self.depth.cmp(&other.depth))
            .then_with(|| self.stub.cmp(&other.stub))
    }
}

impl PartialOrd for BackDrillInfo {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One hole hit belonging to a [`DrillTool`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrillHit {
    pub pos: Point,
    /// Endpoints of a slot in board coordinates, or `None` for a round hole.
    pub slot: Option<(Point, Point)>,
    pub origin: HoleOrigin,
    /// Traversal index in `from_board` (vias then footprint pads) for stable hit ordering.
    pub(crate) order: usize,
}

/// One tool in the [`DrillTable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrillTool {
    /// 1-based tool number, assigned in deterministic sort order.
    pub number: usize,
    /// Drill-chart symbol (from `DrillInfo::symbol` if set, otherwise assigned deterministically).
    pub symbol: String,
    /// Drill bit diameter (`finished_size + plating_allowance` for plated holes; `finished_size` for non-plated).
    pub tool_size: Nm,
    /// Finished hole diameter after plating (minor diameter for slots).
    pub finished_size: Nm,
    /// Hole size tolerance as `(plus, minus)` in nanometres, if specified.
    pub tolerance: Option<(Nm, Nm)>,
    pub plated: bool,
    pub span: DrillSpan,
    pub shape: HoleShape,
    /// Number of holes using this tool (always equals `hits.len()`).
    pub quantity: usize,
    /// Present for back-drilled holes: depth and/or stop layer.
    pub back_drill: Option<BackDrillInfo>,
    /// Present for counterbores and countersinks; `finished_size` is then their diameter.
    pub post_machining: Option<PostMachiningInfo>,
    /// Individual hole hits in deterministic board order.
    pub hits: Vec<DrillHit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrillTable {
    pub tools: Vec<DrillTool>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ToolKey {
    /// First, so that the features are numbered after all the holes.
    post_machining: Option<PostMachiningInfo>,
    finished_size: Nm,
    tolerance: Option<(Nm, Nm)>,
    plated: bool,
    span: DrillSpan,
    shape: HoleShape,
    back_drill: Option<BackDrillInfo>,
}

struct ToolAcc {
    tool_size: Nm,
    symbol: String,
    hits: Vec<DrillHit>,
}

struct HoleSpec<'a> {
    finished_size: Nm,
    info: &'a DrillInfo,
    plated: bool,
    span: DrillSpan,
    shape: HoleShape,
    back_drill: Option<BackDrillInfo>,
    post_machining: Option<PostMachiningInfo>,
    hit: DrillHit,
}

fn push_hole(groups: &mut BTreeMap<ToolKey, ToolAcc>, allowance: Nm, spec: HoleSpec<'_>) {
    let tool_size = if spec.plated {
        spec.finished_size.saturating_add(allowance)
    } else {
        spec.finished_size
    };
    let key = ToolKey {
        post_machining: spec.post_machining,
        finished_size: spec.finished_size,
        tolerance: spec.info.tolerance,
        plated: spec.plated,
        span: spec.span,
        shape: spec.shape,
        back_drill: spec.back_drill,
    };
    let acc = groups.entry(key).or_insert_with(|| ToolAcc {
        tool_size,
        symbol: String::new(),
        hits: Vec::new(),
    });
    if acc.symbol.is_empty() && !spec.info.symbol.is_empty() {
        acc.symbol = spec.info.symbol.clone();
    }
    acc.hits.push(spec.hit);
}

fn push_backdrills(
    groups: &mut BTreeMap<ToolKey, ToolAcc>,
    board: &Board,
    copper: &[LayerId],
    allowance: Nm,
    pos: Point,
    origin: HoleOrigin,
    padstack: &Padstack,
) {
    if padstack.back_drill.is_empty() {
        return;
    }
    let (top_end, bottom_end) = padstack.back_drill.ends(&board.stack);
    let total = barrel_length(&board.stack);
    let cuts: [(Face, Option<&BackDrillCut>, Option<Nm>); 2] = [
        (Face::Top, padstack.back_drill.top.as_ref(), top_end),
        (
            Face::Bottom,
            padstack.back_drill.bottom.as_ref(),
            bottom_end.map(|e| total.saturating_sub(e)),
        ),
    ];
    for (face, cut_opt, depth) in cuts {
        let Some(cut) = cut_opt else { continue };
        if cut.size <= 0 {
            continue;
        }
        let outer = match face {
            Face::Top => copper.first().copied().unwrap_or(LayerId::F_CU),
            Face::Bottom => copper.last().copied().unwrap_or(LayerId::B_CU),
        };
        let (stop_layer, stub, stop_id) = match cut.stop {
            BackDrillStop::Layer(uid) => {
                let name = board.stack.layer_by_uid(uid).map(|l| l.name.clone());
                let id = name.as_deref().and_then(LayerId::from_name).unwrap_or(outer);
                (name, None, id)
            }
            BackDrillStop::Stub(s) => (None, Some(s), outer),
        };
        let bd = BackDrillInfo {
            face,
            stop_layer,
            depth,
            stub,
        };
        let span = DrillSpan::normalized(copper, outer, stop_id);
        let empty_info = DrillInfo::default();
        push_hole(
            groups,
            allowance,
            HoleSpec {
                finished_size: cut.size,
                info: &empty_info,
                plated: false,
                span,
                shape: HoleShape::Round,
                back_drill: Some(bd),
                post_machining: None,
                hit: DrillHit {
                    pos,
                    slot: None,
                    origin,
                    order: usize::MAX,
                },
            },
        );
    }
}

fn push_post_machining(
    groups: &mut BTreeMap<ToolKey, ToolAcc>,
    pos: Point,
    origin: HoleOrigin,
    padstack: &Padstack,
    hole: Nm,
) {
    let info = DrillInfo::default();
    for (size, post) in post_machined(padstack, hole) {
        push_hole(
            groups,
            0,
            HoleSpec {
                finished_size: size,
                info: &info,
                plated: false,
                span: face_span(post.face),
                shape: HoleShape::Round,
                back_drill: None,
                post_machining: Some(post),
                hit: DrillHit {
                    pos,
                    slot: None,
                    origin,
                    order: usize::MAX,
                },
            },
        );
    }
}

impl DrillTable {
    /// Build a [`DrillTable`] from a board snapshot and a plating allowance (in nm).
    pub fn from_snapshot(snapshot: &Snapshot, plating_allowance: Nm) -> Self {
        Self::from_board(&snapshot.board, plating_allowance)
    }

    /// Build a [`DrillTable`] from `board` with `plating_allowance` (in nm) added to plated tool sizes.
    pub fn from_board(board: &Board, plating_allowance: Nm) -> Self {
        let copper = board.copper_stack();
        let through_span = DrillSpan::normalized(
            &copper,
            copper.first().copied().unwrap_or(LayerId::F_CU),
            copper.last().copied().unwrap_or(LayerId::B_CU),
        );
        let allowance = plating_allowance.max(0);
        let mut groups: BTreeMap<ToolKey, ToolAcc> = BTreeMap::new();
        let mut next_order = 0usize;

        for v in &board.vias {
            if v.drill <= 0 {
                continue;
            }
            let span = DrillSpan::normalized(&copper, v.layers.0, v.layers.1);
            let order = next_order;
            next_order += 1;
            // A slotted hole (REQ_LIB_038) is cut by a tool of its width along its length.
            let (finished_size, shape, slot) = match v.padstack.slot {
                Some(s) if s.length > s.width && s.width > 0 => {
                    let half = Point::new((s.length - s.width) / 2, 0).rotated(s.rotation);
                    let shape = match s.shape {
                        SlotShape::Oval => HoleShape::Slot,
                        SlotShape::Rect => HoleShape::RectSlot,
                    };
                    (s.width, shape, Some((v.pos - half, v.pos + half)))
                }
                _ => (v.drill, HoleShape::Round, None),
            };
            push_hole(
                &mut groups,
                allowance,
                HoleSpec {
                    finished_size,
                    info: &v.drill_info,
                    plated: true,
                    span,
                    shape,
                    back_drill: None,
                    post_machining: None,
                    hit: DrillHit {
                        pos: v.pos,
                        slot,
                        origin: HoleOrigin::Via,
                        order,
                    },
                },
            );
            push_backdrills(&mut groups, board, &copper, allowance, v.pos, HoleOrigin::Via, &v.padstack);
            push_post_machining(&mut groups, v.pos, HoleOrigin::Via, &v.padstack, v.drill);
        }

        for f in &board.footprints {
            for p in &f.pads {
                let Some(d) = &p.drill else { continue };
                let (w, h) = d.size;
                if w <= 0 || h <= 0 {
                    continue;
                }
                let c = p.pos + d.offset.rotated(p.angle);
                let plated = p.is_plated();
                let (finished_size, shape, slot) = if w == h {
                    (w, HoleShape::Round, None)
                } else {
                    let min_d = w.min(h);
                    let half = Point::new((w - min_d) / 2, (h - min_d) / 2).rotated(p.angle);
                    (min_d, HoleShape::Slot, Some((c - half, c + half)))
                };
                let order = next_order;
                next_order += 1;
                push_hole(
                    &mut groups,
                    allowance,
                    HoleSpec {
                        finished_size,
                        info: &d.info,
                        plated,
                        span: through_span,
                        shape,
                        back_drill: None,
                        post_machining: None,
                        hit: DrillHit {
                            pos: c,
                            slot,
                            origin: HoleOrigin::Pad,
                            order,
                        },
                    },
                );
                push_backdrills(&mut groups, board, &copper, allowance, c, HoleOrigin::Pad, &p.padstack);
                push_post_machining(&mut groups, c, HoleOrigin::Pad, &p.padstack, finished_size);
            }
        }

        let mut used_symbols: BTreeSet<String> = groups
            .values()
            .filter(|a| !a.symbol.is_empty())
            .map(|a| a.symbol.clone())
            .collect();
        let mut next_sym_idx = 0usize;
        let mut tools = Vec::with_capacity(groups.len());
        for (idx, (key, acc)) in groups.into_iter().enumerate() {
            let number = idx + 1;
            let symbol = if !acc.symbol.is_empty() {
                acc.symbol
            } else {
                let mut chosen = None;
                while next_sym_idx < DEFAULT_SYMBOLS.len() {
                    let cand = DEFAULT_SYMBOLS[next_sym_idx];
                    next_sym_idx += 1;
                    if used_symbols.insert(cand.to_owned()) {
                        chosen = Some(cand.to_owned());
                        break;
                    }
                }
                chosen.unwrap_or_else(|| format!("T{number}"))
            };
            let quantity = acc.hits.len();
            tools.push(DrillTool {
                number,
                symbol,
                tool_size: acc.tool_size,
                finished_size: key.finished_size,
                tolerance: key.tolerance,
                plated: key.plated,
                span: key.span,
                shape: key.shape,
                quantity,
                back_drill: key.back_drill,
                post_machining: key.post_machining,
                hits: acc.hits,
            });
        }

        Self { tools }
    }

    pub fn tools(&self) -> &[DrillTool] {
        &self.tools
    }

    pub fn total_holes(&self) -> usize {
        self.tools.iter().map(|t| t.quantity).sum()
    }
}
