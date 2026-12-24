//! Spatial-index picking and candidate ranking (REQ_UI_107, ARCH_UI_008, ARCH_GEOM_002).

use crate::appearance::{Appearance, ObjectClass, ZoneDisplayMode};
use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_core::lock::is_locked;
use ticad_core::Snapshot;
use ticad_engine::pipeline::index::KEY as INDEX_STAGE_KEY;
use ticad_geom::prim::{gap, pt_in_poly, Prim, P};
use ticad_geom::{ItemIndex, ItemKind as ExtraKind, ItemRef};
use ticad_model::geom::{graphic_bbox, pad_bbox};
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::wire_bond::bond_ends;
use ticad_model::{Board, Footprint, LayerId, LayerSet, Nm, PadKind, Point, Rect};

/// Board-side restriction for selection filtering (REQ_BRD_119).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SideFilter {
    #[default]
    All,
    Front,
    Back,
}

impl SideFilter {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "any" | "" => Ok(Self::All),
            "front" | "top" | "f" => Ok(Self::Front),
            "back" | "bottom" | "b" => Ok(Self::Back),
            other => Err(format!("unknown side '{other}' (expected all, front, or back)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Front => "front",
            Self::Back => "back",
        }
    }

    pub fn matches_layer(self, layer: LayerId) -> bool {
        match self {
            Self::All => true,
            Self::Front => layer.is_front(),
            Self::Back => layer.is_back(),
        }
    }
}

/// Locked-state restriction for selection filtering (REQ_BRD_119).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LockedFilter {
    #[default]
    All,
    Unlocked,
    Locked,
}

impl LockedFilter {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "any" | "" => Ok(Self::All),
            "unlocked" => Ok(Self::Unlocked),
            "locked" => Ok(Self::Locked),
            other => Err(format!("unknown locked filter '{other}' (expected all, unlocked, or locked)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unlocked => "unlocked",
            Self::Locked => "locked",
        }
    }
}

/// Filter controlling which object kinds, side, layer, and locked state [`pick`] may return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub tracks: bool,
    pub vias: bool,
    pub pads: bool,
    pub footprints: bool,
    pub zones: bool,
    pub rule_areas: bool,
    pub text: bool,
    pub graphics: bool,
    pub dimensions: bool,
    pub points: bool,
    pub other: bool,
    pub barcodes: bool,
    pub include_locked: bool,
    pub locked: LockedFilter,
    pub side: SideFilter,
    /// Optional single-layer restriction.
    pub layer: Option<LayerId>,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            tracks: true,
            vias: true,
            pads: true,
            footprints: true,
            zones: true,
            rule_areas: true,
            text: true,
            graphics: true,
            dimensions: true,
            points: true,
            other: true,
            barcodes: true,
            include_locked: true,
            locked: LockedFilter::All,
            side: SideFilter::All,
            layer: None,
        }
    }
}

impl Filter {
    /// A permissive filter allowing all object kinds, sides, layers, and locked items.
    pub fn all() -> Self {
        Self::default()
    }

    /// Return `true` if `layer` satisfies both `self.layer` and `self.side`.
    pub fn matches_layer(&self, layer: LayerId) -> bool {
        self.layer.is_none_or(|fl| fl == layer) && self.side.matches_layer(layer)
    }

    /// Return `true` if any layer in `layers` satisfies `matches_layer`.
    pub fn matches_layers(&self, layers: LayerSet) -> bool {
        if let Some(fl) = self.layer {
            return layers.contains(fl) && self.side.matches_layer(fl);
        }
        match self.side {
            SideFilter::All => true,
            SideFilter::Front => layers.iter().any(LayerId::is_front),
            SideFilter::Back => layers.iter().any(LayerId::is_back),
        }
    }

    /// Return `true` if an item with `is_locked` may be selected under `self.include_locked`
    /// and `self.locked`.
    pub fn matches_locked(&self, is_locked: bool) -> bool {
        if is_locked && !self.include_locked {
            return false;
        }
        match self.locked {
            LockedFilter::All => true,
            LockedFilter::Unlocked => !is_locked,
            LockedFilter::Locked => is_locked,
        }
    }
}

/// One object under the pick point, ranked with most likely candidates first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Stable object UUID (matching [`crate::Selection`]).
    pub uuid: String,
    /// Board item identifier.
    pub id: ItemId,
    /// Item kind (`id.kind`).
    pub kind: ItemKind,
    /// Visible layer on which the candidate was picked (active layer preferred if multi-layer).
    pub layer: LayerId,
    /// Whether the object is locked on the board.
    pub locked: bool,
    /// Whether the candidate lies on `appearance.active_layer()`.
    pub on_active_layer: bool,
    /// Bounding-box area in nm², used to rank smaller objects before larger ones.
    pub area_nm2: u128,
}

/// Pick all visible, filter-matching objects within `radius` of `point` using the spatial index,
/// ranked so the most likely object is first:
/// 1. Unlocked before locked
/// 2. Foreground items (pads, vias, tracks, text, barcodes, graphics) before containers/areas
///    (footprints, zones, rule areas)
/// 3. Active layer before other visible layers
/// 4. Pads and vias before other foreground items
/// 5. Smaller objects before larger ones
/// 6. Deterministic tie-break by kind, [`ItemId`], and UUID
pub fn pick(
    point: Point,
    radius: Nm,
    filter: &Filter,
    appearance: &Appearance,
    snapshot: &Snapshot,
) -> Vec<Candidate> {
    let board = &snapshot.board;
    let idx = snapshot
        .stage(INDEX_STAGE_KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(board)));

    let r = radius.max(0);
    let query_rect = Rect::from_points(point, point).inflate(r);
    let pp = P::from(point);
    let probe = Prim::Cap { a: pp, b: pp, r: r as f64 };
    let active_layer = appearance.active_layer();

    let mut map: BTreeMap<ItemId, Candidate> = BTreeMap::new();
    let copper_count = idx.copper_count();
    let areas = board.areas();

    for layer in appearance.visible_layers() {
        if !appearance.effective_layer_visible(layer) || !filter.matches_layer(layer) {
            continue;
        }
        let ids = idx.query(layer, &query_rect);
        for item_idx in ids {
            if (item_idx as usize) < copper_count {
                let citem = &idx.copper().items[item_idx as usize];
                if idx.copper().gap_prims_item(
                    std::slice::from_ref(&probe),
                    layer,
                    item_idx,
                    r as f64 + 10.0,
                ) > 0.0
                {
                    continue;
                }
                collect_copper_item(
                    board,
                    citem.item,
                    &citem.bbox,
                    layer,
                    active_layer,
                    filter,
                    appearance,
                    &mut map,
                );
            } else {
                let extra = &idx.extra()[item_idx as usize - copper_count];
                let prim_hit = extra.prims.iter().any(|q| gap(&probe, q) <= 0.0);
                let inside_hit = !prim_hit
                    && match extra.kind {
                        ExtraKind::FpGraphic { fp, .. }
                            if layer == LayerId::F_CRTYD || layer == LayerId::B_CRTYD =>
                        {
                            board
                                .footprints
                                .nth(fp as usize)
                                .is_some_and(|f| courtyard_contains(f, layer, point))
                        }
                        ExtraKind::Area(ai) => area_contains(&areas, ai, point),
                        _ => false,
                    };
                if !prim_hit && !inside_hit {
                    continue;
                }
                collect_extra_item(
                    board,
                    &areas,
                    extra.kind,
                    &extra.bbox,
                    layer,
                    active_layer,
                    filter,
                    appearance,
                    &mut map,
                );
            }
        }
    }

    if filter.dimensions && appearance.is_class_visible(ObjectClass::Text) {
        for (i, dim) in board.dimensions.iter().enumerate() {
            if !appearance.effective_layer_visible(dim.layer) || !filter.matches_layer(dim.layer) {
                continue;
            }
            let layout = dim.layout(board);
            let mut hit = false;
            let mut bb = Rect::EMPTY;
            for (a, b) in &layout.lines {
                bb = bb.union(&Rect::from_points(*a, *b));
                let seg = Prim::Cap { a: P::from(*a), b: P::from(*b), r: 0.0 };
                if gap(&probe, &seg) <= 0.0 {
                    hit = true;
                }
            }
            if hit {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Dimension, i as u32),
                    dim.uuid.clone(),
                    dim.layer,
                    dim.layer == active_layer,
                    rect_area_nm2(&bb),
                    filter,
                    appearance,
                    &mut map,
                );
            }
        }
    }

    // Wire bonds run above the layers and are picked like tracks.
    if filter.tracks && appearance.is_class_visible(ObjectClass::WireBond) {
        for (i, (bond, ends)) in board.wire_bonds.iter().zip(bond_ends(board)).enumerate() {
            let Some(e) = ends else { continue };
            if !filter.matches_layer(e.die_layer) {
                continue;
            }
            let seg = Prim::Cap {
                a: P::from(e.die),
                b: P::from(e.finger),
                r: bond.diameter as f64 / 2.0,
            };
            if gap(&probe, &seg) <= 0.0 {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::WireBond, i as u32),
                    bond.uuid.clone(),
                    e.die_layer,
                    e.die_layer == active_layer,
                    rect_area_nm2(&Rect::from_points(e.die, e.finger)),
                    filter,
                    appearance,
                    &mut map,
                );
            }
        }
    }

    let mut out: Vec<Candidate> = map.into_values().collect();
    out.sort_by(|a, b| {
        (
            a.locked,
            tier(a.kind),
            !a.on_active_layer,
            foreground_rank(a.kind),
            a.area_nm2,
            kind_rank(a.kind),
            a.id,
        )
            .cmp(&(
                b.locked,
                tier(b.kind),
                !b.on_active_layer,
                foreground_rank(b.kind),
                b.area_nm2,
                kind_rank(b.kind),
                b.id,
            ))
            .then_with(|| a.uuid.cmp(&b.uuid))
    });
    out
}

#[allow(clippy::too_many_arguments)]
fn collect_copper_item(
    board: &Board,
    item_ref: ItemRef,
    bbox: &Rect,
    layer: LayerId,
    active_layer: LayerId,
    filter: &Filter,
    appearance: &Appearance,
    map: &mut BTreeMap<ItemId, Candidate>,
) {
    match item_ref {
        ItemRef::Track(i) => {
            if !filter.tracks || !appearance.is_class_visible(ObjectClass::Track) {
                return;
            }
            if let Some(t) = board.tracks.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Track, i),
                    t.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::Via(i) => {
            if !filter.vias || !appearance.is_class_visible(ObjectClass::Via) {
                return;
            }
            if let Some(v) = board.vias.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Via, i),
                    v.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::Pad { fp, pad } => {
            if let Some(f) = board.footprints.nth(fp as usize) {
                if filter.pads
                    && let Some(p) = f.pads.get(pad as usize)
                {
                    let cls = pad_class(p);
                    if appearance.is_class_visible(cls) {
                        insert_candidate(
                            board,
                            ItemId::pad(fp, pad),
                            p.uuid.clone(),
                            layer,
                            layer == active_layer,
                            rect_area_nm2(bbox),
                            filter,
                            appearance,
                            map,
                        );
                    }
                }
                insert_footprint_candidate(board, fp, f, active_layer, filter, appearance, map);
            }
        }
        ItemRef::ZoneFill { zone, .. } => {
            if !filter.zones
                || !appearance.is_class_visible(ObjectClass::Zone)
                || appearance.zone_display() == ZoneDisplayMode::Hidden
            {
                return;
            }
            if let Some(z) = board.zones.nth(zone as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Zone, zone),
                    z.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::Graphic(i) => {
            if !filter.graphics || !appearance.is_class_visible(ObjectClass::Graphic) {
                return;
            }
            if let Some(g) = board.graphics.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Graphic, i),
                    g.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::Text(i) => {
            if !filter.text || !appearance.is_class_visible(ObjectClass::Text) {
                return;
            }
            if let Some(t) = board.texts.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Text, i),
                    t.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::Barcode(i) => {
            if !filter.other || !filter.barcodes || !appearance.is_class_visible(ObjectClass::Graphic) {
                return;
            }
            if let Some(b) = board.barcodes.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Barcode, i),
                    b.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } | ItemRef::Footprint(fp) => {
            if let Some(f) = board.footprints.nth(fp as usize) {
                insert_footprint_candidate(board, fp, f, active_layer, filter, appearance, map);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_extra_item(
    board: &Board,
    areas: &[ticad_model::area::RuleArea],
    kind: ExtraKind,
    bbox: &Rect,
    layer: LayerId,
    active_layer: LayerId,
    filter: &Filter,
    appearance: &Appearance,
    map: &mut BTreeMap<ItemId, Candidate>,
) {
    match kind {
        ExtraKind::BoardGraphic(i) => {
            if !filter.graphics || !appearance.is_class_visible(ObjectClass::Graphic) {
                return;
            }
            if let Some(g) = board.graphics.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Graphic, i),
                    g.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ExtraKind::FpGraphic { fp, .. } => {
            if let Some(f) = board.footprints.nth(fp as usize) {
                insert_footprint_candidate(board, fp, f, active_layer, filter, appearance, map);
            }
        }
        // The footprint is picked through its courtyard graphics (`FpGraphic`).
        ExtraKind::Courtyard { .. } => {}
        ExtraKind::Text(i) => {
            if !filter.text || !appearance.is_class_visible(ObjectClass::Text) {
                return;
            }
            if let Some(t) = board.texts.nth(i as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Text, i),
                    t.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
        ExtraKind::Area(ai) => {
            if !filter.rule_areas || !appearance.is_class_visible(ObjectClass::Zone) {
                return;
            }
            if let Some(a) = areas.get(ai as usize) {
                insert_candidate(
                    board,
                    ItemId::new(ItemKind::Area, ai),
                    a.uuid.clone(),
                    layer,
                    layer == active_layer,
                    rect_area_nm2(bbox),
                    filter,
                    appearance,
                    map,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn insert_candidate(
    board: &Board,
    id: ItemId,
    uuid: String,
    layer: LayerId,
    on_active_layer: bool,
    area_nm2: u128,
    filter: &Filter,
    appearance: &Appearance,
    map: &mut BTreeMap<ItemId, Candidate>,
) {
    if appearance.is_item_masked(&uuid) {
        return;
    }
    let locked = is_locked(board, &uuid);
    if !filter.matches_locked(locked) {
        return;
    }
    map.entry(id)
        .and_modify(|existing| {
            if on_active_layer && !existing.on_active_layer {
                existing.on_active_layer = true;
                existing.layer = layer;
            }
            existing.area_nm2 = existing.area_nm2.min(area_nm2);
        })
        .or_insert(Candidate {
            uuid,
            id,
            kind: id.kind,
            layer,
            locked,
            on_active_layer,
            area_nm2,
        });
}

fn insert_footprint_candidate(
    board: &Board,
    fp: u32,
    f: &Footprint,
    active_layer: LayerId,
    filter: &Filter,
    appearance: &Appearance,
    map: &mut BTreeMap<ItemId, Candidate>,
) {
    if !filter.footprints
        || !filter.matches_layer(f.layer)
        || !appearance.effective_layer_visible(f.layer)
        || !appearance.is_class_visible(footprint_class(f))
    {
        return;
    }
    insert_candidate(
        board,
        ItemId::new(ItemKind::Footprint, fp),
        f.uuid.clone(),
        f.layer,
        f.layer == active_layer,
        rect_area_nm2(&footprint_bbox(f)),
        filter,
        appearance,
        map,
    );
}

fn tier(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Footprint | ItemKind::Zone | ItemKind::Area => 1,
        _ => 0,
    }
}

fn foreground_rank(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Pad | ItemKind::Via => 0,
        _ => 1,
    }
}

fn kind_rank(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Pad => 0,
        ItemKind::Via => 1,
        ItemKind::Track | ItemKind::WireBond => 2,
        ItemKind::Text => 3,
        ItemKind::Dimension => 4,
        ItemKind::Barcode => 5,
        ItemKind::Graphic => 6,
        ItemKind::Footprint => 7,
        ItemKind::Zone => 8,
        ItemKind::Area => 9,
        _ => 10,
    }
}

fn rect_area_nm2(r: &Rect) -> u128 {
    if r.is_empty() {
        return u128::MAX;
    }
    let w = (r.max.x as i128 - r.min.x as i128).max(0) as u128;
    let h = (r.max.y as i128 - r.min.y as i128).max(0) as u128;
    w.saturating_mul(h)
}

fn footprint_bbox(f: &Footprint) -> Rect {
    let mut r = Rect::EMPTY;
    for p in &f.pads {
        r = r.union(&pad_bbox(p));
    }
    for (_, g) in f.board_graphics() {
        r = r.union(&graphic_bbox(g));
    }
    r
}

fn pad_class(p: &ticad_model::board::Pad) -> ObjectClass {
    match p.kind {
        PadKind::ThruHole | PadKind::NpThruHole => ObjectClass::PadThru,
        _ if p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU) => {
            ObjectClass::PadBack
        }
        _ => ObjectClass::PadFront,
    }
}

fn footprint_class(f: &Footprint) -> ObjectClass {
    if f.layer == LayerId::B_CU {
        ObjectClass::FootprintBack
    } else {
        ObjectClass::FootprintFront
    }
}

fn courtyard_contains(f: &Footprint, layer: LayerId, point: Point) -> bool {
    let Some(poly) = f.courtyard(layer) else {
        return false;
    };
    rings_contain(&poly.rings, point)
}

fn area_contains(areas: &[ticad_model::area::RuleArea], ai: u32, point: Point) -> bool {
    let Some(a) = areas.get(ai as usize) else {
        return false;
    };
    rings_contain(&a.outline, point)
}

fn rings_contain(rings: &[Vec<Point>], point: Point) -> bool {
    let pp = P::from(point);
    let mut inside = false;
    for ring in rings {
        if ring.len() < 3 {
            continue;
        }
        let pts: Vec<P> = ring.iter().copied().map(P::from).collect();
        if pt_in_poly(pp, &pts) {
            inside = !inside;
        }
    }
    inside
}
