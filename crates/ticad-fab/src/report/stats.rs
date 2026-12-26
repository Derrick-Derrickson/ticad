//! Board statistics (REQ_RUL_181), of the whole board or of a selection.
//!
//! Rows are `Section, Item, Value, Unit`. Lengths are in mm and areas in mm², both with four
//! decimals (UIG-124..126). The copper area and the clearance of each copper layer are worked out
//! by one task per layer, so the figures do not depend on the thread count.
//!
//! What the figures mean:
//! - Width, height and area are those of the closed board outline (area without its cut-outs);
//!   for a selection, of the box around the selected objects.
//! - Copper area is the union of the copper on a layer, stored zone fills included, without the
//!   drilled holes.
//! - Minimum clearance is the smallest gap between a track and a track, via or pad of another net.
//! - Via types follow the layers a via joins; an outer layer to the next one is a micro via.
//! - Routing completion is the share of the pad-to-pad connections that are made. Loose copper
//!   does not count, so `Unrouted` can be lower than the ratsnest length `board.info` gives.

use std::collections::{HashMap, HashSet};

use ticad_conn::Connectivity;
use ticad_geom::contour::chain;
use ticad_geom::index::ARC_ERR;
use ticad_geom::par::{par_items, NoCtx};
use ticad_geom::poly::{difference, ring_area, stroke, union_all, End, Join, Polys, Rule};
use ticad_geom::{CopperIndex, ItemRef, Prim, P};
use ticad_model::board::PadKind;
use ticad_model::footprint::MountType;
use ticad_model::geom::graphic_bbox;
use ticad_model::padstack::PostMachiningMode;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::{Board, LayerId, NetId, Pad, Via};

use super::{Report, ReportKind};
use crate::drill::{DrillTable, HoleShape};

/// The value of a figure that does not exist (no track, so no minimum track width).
pub const NONE: &str = "-";

/// The statistics of `board`, or of the objects of it named by `selection` (item uuids).
pub fn statistics(board: &Board, selection: Option<&[String]>) -> Report {
    let index = CopperIndex::build(board);
    let connectivity = ticad_conn::compute(board, &index);
    statistics_with(board, &index, &connectivity, selection)
}

/// [`statistics`] from the copper index and connectivity the caller already has for `board`.
pub fn statistics_with(board: &Board, index: &CopperIndex, connectivity: &Connectivity, selection: Option<&[String]>) -> Report {
    let pick = Pick::new(board, selection);
    let picked = pick.board(board);
    let mut rows = Rows::default();

    let (width, height, area) = match selection {
        None => outline_size(board),
        Some(_) => extent(&picked),
    };
    let stack = board.copper_stack();
    rows.add("Board", "Width", opt_len(width), "mm");
    rows.add("Board", "Height", opt_len(height), "mm");
    rows.add("Board", "Area", area.map_or(NONE.to_owned(), square_mm), "mm²");
    rows.add("Board", "Stack thickness", len(board.thickness()), "mm");
    rows.count("Board", "Copper layers", stack.len());

    let mut total = 0;
    for (mount, mount_name) in [(MountType::ThroughHole, "THT"), (MountType::Smd, "SMD"), (MountType::Other, "Other")] {
        for (bottom, side) in [(false, "top"), (true, "bottom")] {
            let n = picked
                .footprints
                .iter()
                // A footprint kept only for its selected pads is not a selected component.
                .filter(|f| pick.has(&f.uuid) && f.attrs.mount == mount && (f.layer == LayerId::B_CU) == bottom)
                .count();
            total += n;
            rows.count("Components", &format!("{mount_name}, {side}"), n);
        }
    }
    rows.count("Components", "Total", total);

    let pads: Vec<&Pad> = picked.footprints.iter().flat_map(|f| f.pads.iter()).collect();
    for (kind, name) in [
        (PadKind::ThruHole, "Through-hole"),
        (PadKind::Smd, "SMD"),
        (PadKind::Connect, "Edge connector"),
        (PadKind::NpThruHole, "Non-plated hole"),
        (PadKind::Aperture, "Aperture only"),
    ] {
        rows.count("Pads", name, pads.iter().filter(|p| p.kind == kind).count());
    }
    rows.count("Pads", "Total", pads.len());

    let kinds: Vec<usize> = picked.vias.iter().map(|v| via_type(&stack, v)).collect();
    for (i, name) in ["Through", "Blind", "Buried", "Micro"].into_iter().enumerate() {
        rows.count("Vias", name, kinds.iter().filter(|k| **k == i).count());
    }
    rows.count("Vias", "Total", kinds.len());

    let nets: Option<HashSet<NetId>> = selection.map(|_| {
        picked
            .tracks
            .iter()
            .map(|t| t.net)
            .chain(picked.vias.iter().map(|v| v.net))
            .chain(picked.zones.iter().map(|z| z.net))
            .chain(pads.iter().map(|p| p.net))
            .filter(|n| !n.is_none())
            .collect()
    });
    rows.count("Nets", "Total", nets.as_ref().map_or(board.nets.len().saturating_sub(1), HashSet::len));

    let drills = DrillTable::from_board(&picked, 0);
    // Back drills, counterbores and countersinks work on a hole that is already counted.
    let holes = |plated: bool| {
        let drilled = drills.tools().iter().filter(|t| t.back_drill.is_none() && t.post_machining.is_none());
        drilled.filter(|t| t.plated == plated).map(|t| t.quantity).sum::<usize>()
    };
    rows.count("Holes", "Plated", holes(true));
    rows.count("Holes", "Non-plated", holes(false));
    rows.count("Holes", "Total", holes(true) + holes(false));

    // Tools that differ only in tolerance read the same here, so their quantities are added.
    let mut table: Vec<(String, usize)> = Vec::new();
    for t in drills.tools() {
        let item = match t.post_machining {
            Some(p) => {
                let mode = match p.mode {
                    PostMachiningMode::Counterbore => "counterbore",
                    PostMachiningMode::Countersink => "countersink",
                };
                format!("{mode} {} mm, {}", len(t.finished_size), t.span.start.name())
            }
            None => format!(
                "{} {}{} {} mm, {} to {}",
                if t.plated { "PTH" } else { "NPTH" },
                if t.back_drill.is_some() { "back drill " } else { "" },
                match t.shape {
                    HoleShape::Round => "round",
                    HoleShape::Slot => "slot width",
                    HoleShape::RectSlot => "rect slot width",
                },
                len(t.finished_size),
                t.span.start.name(),
                t.span.end.name(),
            ),
        };
        match table.iter_mut().find(|(i, _)| *i == item) {
            Some((_, n)) => *n += t.quantity,
            None => table.push((item, t.quantity)),
        }
    }
    for (item, n) in table {
        rows.count("Drill table", &item, n);
    }

    let layers = par_items(&stack, &NoCtx, |_, &layer, _| (copper_area(board, index, &pick, layer), min_clearance(board, index, &pick, layer)))
        .expect("no cancellation");
    for (layer, (area, _)) in stack.iter().zip(&layers) {
        rows.add("Copper area", &layer.name(), square_mm(*area), "mm²");
    }
    rows.add("Copper area", "Total", square_mm(layers.iter().map(|l| l.0).sum()), "mm²");

    let track_width = picked.tracks.iter().map(|t| t.width).min();
    let clearance = layers.iter().filter_map(|l| l.1).min_by(f64::total_cmp).map(|c| c.round() as Nm);
    let drill = drills.tools().iter().filter(|t| t.post_machining.is_none()).map(|t| t.finished_size).min();
    rows.add("Minimum used", "Track width", opt_len(track_width), "mm");
    rows.add("Minimum used", "Clearance", opt_len(clearance), "mm");
    rows.add("Minimum used", "Drill", opt_len(drill), "mm");

    // A connection is needed to join two pads of a net that do not touch without routing.
    let mut bare = board.clone();
    bare.tracks.clear();
    bare.vias.clear();
    bare.zones.clear();
    let bare_index = CopperIndex::build(&bare);
    let needed = open_connections(&bare_index, &ticad_conn::compute(&bare, &bare_index), nets.as_ref());
    let unrouted = open_connections(index, connectivity, nets.as_ref());
    let completion = if needed == 0 {
        100.0
    } else {
        100.0 * needed.saturating_sub(unrouted) as f64 / needed as f64
    };
    rows.count("Routing", "Connections", needed);
    rows.count("Routing", "Unrouted", unrouted);
    rows.add("Routing", "Completion", format!("{completion:.1}"), "%");

    Report { kind: ReportKind::Statistics, columns: vec!["Section", "Item", "Value", "Unit"], rows: rows.0, frozen_text: None }
}

/// How many connections are missing between the pads of `nets` (all nets when `None`): for each
/// net, one less than the number of connected groups its pads fall into.
fn open_connections(index: &CopperIndex, connectivity: &Connectivity, nets: Option<&HashSet<NetId>>) -> usize {
    let mut seen = HashSet::new();
    let mut groups: HashMap<NetId, HashSet<u32>> = HashMap::new();
    for (i, it) in index.items.iter().enumerate() {
        if let ItemRef::Pad { fp, pad } = it.item
            && !it.net.is_none()
            && !it.hole_only
            && nets.is_none_or(|n| n.contains(&it.net))
            && seen.insert((fp, pad))
        {
            groups.entry(it.net).or_default().insert(connectivity.cluster[i]);
        }
    }
    groups.values().map(|g| g.len() - 1).sum()
}

#[derive(Default)]
struct Rows(Vec<Vec<String>>);

impl Rows {
    fn add(&mut self, section: &str, item: &str, value: String, unit: &str) {
        self.0.push(vec![section.to_owned(), item.to_owned(), value, unit.to_owned()]);
    }

    fn count(&mut self, section: &str, item: &str, n: usize) {
        self.add(section, item, n.to_string(), "");
    }
}

fn len(v: Nm) -> String {
    format!("{:.4}", v as f64 / 1e6)
}

fn opt_len(v: Option<Nm>) -> String {
    v.map_or(NONE.to_owned(), len)
}

/// An area in nm² as mm².
fn square_mm(v: f64) -> String {
    format!("{:.4}", v / 1e12)
}

/// Which objects the statistics are of: all, or those with a selected uuid.
struct Pick<'a>(Option<HashSet<&'a str>>);

impl<'a> Pick<'a> {
    /// A selected group stands for its members, those of its nested groups included.
    fn new(board: &'a Board, selection: Option<&'a [String]>) -> Pick<'a> {
        Pick(selection.map(|selection| {
            let mut picked = HashSet::new();
            let mut open: Vec<&str> = selection.iter().map(String::as_str).collect();
            while let Some(uuid) = open.pop() {
                if picked.insert(uuid)
                    && let Some(g) = board.groups.iter().find(|g| g.uuid == uuid)
                {
                    open.extend(g.members.iter().map(String::as_str));
                }
            }
            picked
        }))
    }

    fn has(&self, uuid: &str) -> bool {
        self.0.as_ref().is_none_or(|s| s.contains(uuid))
    }

    /// `board` with only the picked tracks, vias, zones, graphics, texts, footprints and pads.
    fn board(&self, board: &Board) -> Board {
        let mut b = board.clone();
        if self.0.is_none() {
            return b;
        }
        b.tracks.retain(|t| self.has(&t.uuid));
        b.vias.retain(|v| self.has(&v.uuid));
        b.zones.retain(|z| self.has(&z.uuid));
        b.graphics.retain(|g| self.has(&g.uuid));
        b.texts.retain(|t| self.has(&t.uuid));
        b.footprints.retain(|f| self.has(&f.uuid) || f.pads.iter().any(|p| self.has(&p.uuid)));
        for f in b.footprints.iter_mut() {
            if !self.has(&f.uuid) {
                f.pads.retain(|p| self.has(&p.uuid));
                f.graphics.clear();
            }
        }
        b
    }

    /// Whether the copper item `item` of the index of `b` is picked.
    fn item(&self, b: &Board, item: ItemRef) -> bool {
        if self.0.is_none() {
            return true;
        }
        match item {
            ItemRef::Track(i) => self.has(&b.tracks[i as usize].uuid),
            ItemRef::Via(i) => self.has(&b.vias[i as usize].uuid),
            ItemRef::Pad { fp, pad } => {
                let f = &b.footprints[fp as usize];
                self.has(&f.uuid) || self.has(&f.pads[pad as usize].uuid)
            }
            ItemRef::ZoneFill { zone, .. } => self.has(&b.zones[zone as usize].uuid),
            ItemRef::Graphic(i) => self.has(&b.graphics[i as usize].uuid),
            ItemRef::Text(i) => self.has(&b.texts[i as usize].uuid),
            ItemRef::Barcode(i) => self.has(&b.barcodes[i as usize].uuid),
            ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } | ItemRef::Footprint(fp) => self.has(&b.footprints[fp as usize].uuid),
        }
    }
}

/// Width, height and area of the closed board outline; none without one.
fn outline_size(board: &Board) -> (Option<Nm>, Option<Nm>, Option<f64>) {
    let outline = chain(board);
    if outline.bodies.is_empty() {
        return (None, None, None);
    }
    let mut bb = Rect::EMPTY;
    let mut area = 0.0;
    for body in &outline.bodies {
        for p in &body.outer {
            bb.add_point(Point::new(p.x.round() as Nm, p.y.round() as Nm));
        }
        area += ring_area(&body.outer).abs();
        area -= body.holes.iter().map(|h| ring_area(h).abs()).sum::<f64>();
    }
    (Some(bb.width()), Some(bb.height()), Some(area))
}

/// Width, height and area of the box around the objects of `b`.
fn extent(b: &Board) -> (Option<Nm>, Option<Nm>, Option<f64>) {
    let mut r = b.items_bbox();
    for f in &b.footprints {
        for (_, g) in f.board_graphics() {
            r = r.union(&graphic_bbox(g));
        }
    }
    for z in &b.zones {
        for p in z.outline.iter().flatten() {
            r.add_point(*p);
        }
    }
    if r.is_empty() {
        return (None, None, None);
    }
    (Some(r.width()), Some(r.height()), Some(r.width() as f64 * r.height() as f64))
}

/// 0 through, 1 blind, 2 buried, 3 micro.
fn via_type(stack: &[LayerId], v: &Via) -> usize {
    let at = |l: LayerId| stack.iter().position(|x| *x == l);
    let (Some(a), Some(b)) = (at(v.layers.0), at(v.layers.1)) else {
        return 0;
    };
    let outer = |p: usize| p == 0 || p + 1 == stack.len();
    match (outer(a), outer(b)) {
        (true, true) => 0,
        (false, false) => 2,
        _ if a.abs_diff(b) == 1 => 3,
        _ => 1,
    }
}

/// Add `ring` with positive orientation, so that a non-zero union never cancels two rings.
fn push_ring(out: &mut Polys, ring: &[P]) {
    if ring.len() < 3 {
        return;
    }
    if ring_area(ring) < 0.0 {
        out.push_ring(&ring.iter().rev().copied().collect::<Vec<_>>());
    } else {
        out.push_ring(ring);
    }
}

/// The area covered by a disc of radius `r` moved along `pts`.
fn push_stroke(out: &mut Polys, pts: &[P], r: f64) {
    if r <= 0.0 {
        return;
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    if pts.len() == 2 && (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() < 1.0 {
        let step = 2.0 * (1.0 - ARC_ERR / r.max(ARC_ERR * 2.0)).acos();
        let n = ((std::f64::consts::TAU / step).ceil() as usize).clamp(16, 720);
        let ring: Vec<P> = (0..n)
            .map(|i| {
                let t = std::f64::consts::TAU * i as f64 / n as f64;
                P::new(a.x + r * t.cos(), a.y + r * t.sin())
            })
            .collect();
        push_ring(out, &ring);
    } else {
        out.extend(stroke(pts, r, Join::Round, End::Round));
    }
}

fn push_prim(out: &mut Polys, prim: &Prim) {
    match prim {
        Prim::Poly { pts } => push_ring(out, pts),
        Prim::Cap { a, b, r } => push_stroke(out, &[*a, *b], *r),
        Prim::Arc { w, .. } => match prim.arc_c() {
            Some(c) => {
                let step = 2.0 * (1.0 - ARC_ERR / c.r.max(ARC_ERR * 2.0)).acos();
                let n = ((c.sweep.abs() / step).ceil() as usize).clamp(2, 720);
                let pts: Vec<P> = (0..=n).map(|i| c.point(i as f64 / n as f64)).collect();
                push_stroke(out, &pts, *w);
            }
            None => {
                let (a, b) = prim.ends();
                push_stroke(out, &[a, b], *w);
            }
        },
    }
}

/// The drilled holes that go through `layer`.
fn hole_polys(b: &Board, layer: LayerId) -> Polys {
    let stack = b.copper_stack();
    let at = |l: LayerId| stack.iter().position(|x| *x == l);
    let mut out = Polys::new();
    for v in b.vias.iter().filter(|v| v.drill > 0) {
        let (from, to) = (at(v.layers.0).unwrap_or(0), at(v.layers.1).unwrap_or(stack.len() - 1));
        if at(layer).is_some_and(|l| l >= from.min(to) && l <= from.max(to)) {
            push_stroke(&mut out, &[P::from(v.pos), P::from(v.pos)], v.drill as f64 / 2.0);
        }
    }
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()) {
        let Some(d) = &p.drill else { continue };
        let c = p.pos + d.offset.rotated(p.angle);
        let (w, h) = d.size;
        let half = Point::new((w - w.min(h)) / 2, (h - w.min(h)) / 2).rotated(p.angle);
        push_stroke(&mut out, &[P::from(c - half), P::from(c + half)], w.min(h) as f64 / 2.0);
    }
    out
}

/// The picked copper area of `layer` in nm².
fn copper_area(b: &Board, index: &CopperIndex, pick: &Pick, layer: LayerId) -> f64 {
    let mut copper = Polys::new();
    for it in index.items.iter().filter(|it| !it.hole_only && it.layers.contains(layer) && pick.item(b, it.item)) {
        match &it.fill {
            Some(fill) => push_ring(&mut copper, &fill.pts),
            None => it.prims.iter().for_each(|p| push_prim(&mut copper, p)),
        }
    }
    if copper.is_empty() {
        return 0.0;
    }
    let copper = difference(union_all(copper), union_all(hole_polys(b, layer)), Rule::NonZero);
    copper.rings().iter().map(|r| ring_area(r)).sum::<f64>().abs()
}

/// The smallest gap on `layer` between a picked track and a track, via or pad of another net.
fn min_clearance(b: &Board, index: &CopperIndex, pick: &Pick, layer: LayerId) -> Option<f64> {
    let mut best: Option<f64> = None;
    let mut found = Vec::new();
    let mut board_box = Rect::EMPTY;
    for it in &index.items {
        board_box = board_box.union(&it.bbox);
    }
    // A track is checked against each neighbour once per pair of nets it could improve on.
    let mut others: HashMap<u32, f64> = HashMap::new();
    // Nets whose tracks have nothing of another net anywhere on the layer.
    let mut alone: HashSet<NetId> = HashSet::new();
    for (i, it) in index.items.iter().enumerate() {
        if !matches!(it.item, ItemRef::Track(_)) || !it.layers.contains(layer) || !pick.item(b, it.item) || alone.contains(&it.net) {
            continue;
        }
        others.clear();
        let mut reach = best.map_or(250_000, |d| d.ceil() as Nm + 1);
        loop {
            let around = it.bbox.inflate(reach);
            found.clear();
            index.query_nonfill(layer, &around, &mut found);
            for &(j, _) in &found {
                let other = &index.items[j as usize];
                if j as usize == i
                    || other.hole_only
                    || !matches!(other.item, ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::Pad { .. })
                    || other.net == it.net
                    || it.has_net(other.net)
                    || other.has_net(it.net)
                {
                    continue;
                }
                let limit = best.unwrap_or(reach as f64);
                let gap = *others.entry(j).or_insert_with(|| index.gap_items(i as u32, j, layer, limit));
                if gap <= reach as f64 && best.is_none_or(|d| gap < d) {
                    best = Some(gap.max(0.0));
                }
            }
            let done = best.is_some_and(|d| d <= reach as f64)
                || (around.contains(board_box.min) && around.contains(board_box.max));
            if done {
                if best.is_none() {
                    alone.insert(it.net);
                }
                break;
            }
            reach *= 4;
            others.clear();
        }
    }
    best
}
