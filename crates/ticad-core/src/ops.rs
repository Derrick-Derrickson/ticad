//! Reversible edit operations.

use ticad_model::store::ItemId;
use ticad_model::*;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::padstack::Face;
use ticad_model::padshape::{CORNER_BL, CORNER_BR, CORNER_TL, CORNER_TR};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    AddTrack(Track),
    RemoveTrack { uuid: String },
    AddVia(Via),
    RemoveVia { uuid: String },
    /// Move/rotate a footprint to an absolute position and orientation.
    PlaceFootprint { reference: String, pos: Point, angle: f64 },
    /// Flip a footprint to the other side about its origin (REQ_LIB_040). Its own inverse.
    FlipFootprint { reference: String, axis: FlipAxis },
    /// Change a track's or via's net (by uuid).
    SetNet { uuid: String, net: String },
    /// Assign a pad's net ("U3", "7", net name).
    SetPadNet { reference: String, pad: String, net: String },
    /// Set a pad's netlist pin function and electrical pin type ("U3", "7"). Applies to every pad
    /// with that number. Its inverse is one `SetPadPin` when those pads held the same values, else
    /// one `SetPadPinAt` per pad, so undo restores each pad exactly.
    SetPadPin { reference: String, pad: String, function: Option<String>, pin_type: Option<String> },
    /// Set one pad's pin function and type by its index in the footprint's pad list ("U3", index).
    /// Used for the exact inverse of `SetPadPin`.
    SetPadPinAt { reference: String, index: usize, function: Option<String>, pin_type: Option<String> },
    /// Replace a zone's filled polygons (by zone uuid).
    /// The fills are shared: the inverse of a refill holds the fills it replaced, the same `Arc`,
    /// so an undo can be told from a refill by identity (the zone staleness stage relies on it).
    SetZoneFills { uuid: String, fills: std::sync::Arc<Vec<(LayerId, Vec<Point>)>> },
    /// Add an item of any kind (appended to its kind's list). The uuid must be set by the caller
    /// (an empty one is rejected) so the op replays identically on every peer.
    /// Pads belong to a footprint: use `AddPad`. Graphics added this way are board-level.
    Add(Item),
    /// Insert an item into its list after the item with uuid `after` (`None` = from the front),
    /// then past `skip_unnamed` further items that have no uuid (footprint property texts), so the
    /// position needs no index. Only pads and footprint graphics have a list position: for every
    /// other kind (all persistent stores) `after` must be `None` and `skip_unnamed` 0, and the item is
    /// appended, otherwise the op fails with an `OpError`. Use `slot` to put a store item back in place. `parent` is the uuid of the owning footprint for pads and
    /// footprint graphics, else `None`. This is the inverse of `Remove`: it restores list order.
    /// `slot` is set for tracks and vias, which live in a persistent store: the item goes back into
    /// that store slot (its old id), which restores its order; `after` is then only informative.
    /// `group` is set when the item was in a group when it was removed: it goes back into that group
    /// at its old member index.
    Insert { item: Item, parent: Option<String>, after: Option<String>, skip_unnamed: usize, slot: Option<u32>, group: Option<GroupSlot> },
    /// Remove the item with this kind and uuid. It also leaves the group that holds it, if any.
    Remove(ItemRef),
    /// Replace the item with the same kind and uuid by this value, in place.
    Replace(Item),
    /// Add a pad to the footprint with uuid `footprint`.
    AddPad { footprint: String, pad: Pad },
    /// Set a design setting by path ("rules.clearance", "board.thickness", ...).
    SetSetting { path: String, value: Value },
    /// Several ops applied in order as one step; the inverse is the same ops reversed. Used when
    /// one edit touches more than one item (a footprint and its variant overlay entries).
    Group(Vec<Op>),
    /// Replace every net group definition (groups and matched groups) of the board. Its inverse
    /// is the same op with the old definitions.
    SetNetGroups(ticad_model::netgroup::NetGroups),
    /// Replace the board's explicit differential pairs and pin pairs as a whole (REQ_RUL_035,
    /// REQ_RUL_039). Its inverse is the same op with the old lists.
    SetPairs { diff_pairs: Vec<ticad_model::diffpair::DiffPair>, pin_pairs: Vec<ticad_model::pinpair::PinPair> },
    /// Replace the board's net classes (values, patterns, their order) and its explicit net ->
    /// class assignments, as a whole. Its inverse is the same op with the old values.
    SetNetclasses { classes: Vec<ticad_model::NetClass>, net_to_class: std::collections::HashMap<String, Vec<usize>> },
    /// Replace one board-level part as a whole (the layer stack, the fabrication parameters, the
    /// layer definitions or the bend lines). Its inverse is the same op with the old value.
    SetBoardPart(BoardPart),
    /// Replace the room bindings of the board (REQ_BRD_140), keyed by the uuid of the room's
    /// keep-out zone, as a whole. Its inverse is the same op with the old bindings.
    SetRooms(std::collections::BTreeMap<String, ticad_model::area::RoomBinding>),
    /// Lock or unlock a set of items in one operation (T2.401). Its inverse unlocks or locks
    /// the items whose lock state actually changed.
    SetLocked { items: Vec<ItemRef>, locked: bool },
}

/// A board-level part that a stack, layer or region command replaces whole (REQ_BRD_031 to
/// REQ_BRD_055, REQ_OUT_181). The whole value is kept so the inverse restores it exactly.
#[derive(Clone, Debug, PartialEq)]
pub enum BoardPart {
    Stack(Box<ticad_model::stack::LayerStack>),
    Fab(ticad_model::fab::FabParams),
    Layers(Vec<ticad_model::board::LayerDef>),
    BendLines(Vec<ticad_model::region::BendLine>),
    /// The front/back layer pairs (REQ_BRD_056).
    LayerPairs(ticad_model::layerdefs::LayerPairs),
    /// The grid, auxiliary and drill origins (REQ_BRD_063).
    Origins(ticad_model::layerdefs::Origins),
    /// The ordered board grid list and active grid (REQ_UI_043, REQ_BRD_068).
    Grids(ticad_model::grid::GridList),
    /// Predefined track widths, via sizes and differential-pair dimensions (REQ_BRD_072).
    Sizes(ticad_model::defaults::PredefinedSizes),
    /// Per-layer-class text and graphics defaults (REQ_BRD_073).
    TextGraphicDefaults(ticad_model::defaults::TextGraphicDefaults),
    /// Per-layer zone cut-outs (REQ_RTE_124), keyed by zone uuid.
    ZoneCutouts(std::collections::BTreeMap<String, Vec<(LayerId, Vec<Point>)>>),
    /// Default properties applied to every new copper zone (REQ_BRD_079).
    ZoneDefaults(ticad_model::defaults::ZoneDefaults),
    /// Per-zone fill mode and hatch parameters (REQ_BRD_079), keyed by zone uuid.
    ZoneFillStyles(std::collections::BTreeMap<String, ticad_model::defaults::ZoneFillStyle>),
    /// Per-zone degassing parameters (REQ_RTE_149), keyed by zone uuid.
    ZoneDegassing(std::collections::BTreeMap<String, ticad_model::defaults::ZoneDegassing>),
    /// Back-annotation swap log (REQ_LIB_160).
    SwapLog(Vec<ticad_model::swap_log::SwapLogEntry>),
    /// Recorded library text poses (`ticad:lib_texts`), keyed by footprint uuid.
    LibTexts(std::collections::BTreeMap<String, ticad_model::footprint::LibTextDefaults>),
    /// Named routing layer pairs and active pair (REQ_RTE_021).
    RouteLayerPairs(ticad_model::layerdefs::RouteLayerPairs),
    /// DRC waivers (`ticad:waivers`, REQ_RUL_158..160).
    Waivers(String),
    /// Named guide lines and snap/reference points (REQ_UI_060, REQ_UI_061, REQ_BRD_231).
    Guides(ticad_model::guides::GuideSet),
    /// Named reusable via structures (T2.543).
    ViaStructures(ticad_model::via_structure::ViaStructureSet),
    /// Replacement footprint nodes (`Board::footprint_nodes`), keyed by footprint uuid.
    FootprintNodes(std::collections::BTreeMap<String, String>),
    /// UUIDs of footprints that have never been moved since they were added (`ticad:never_moved`).
    NeverMoved(std::collections::BTreeSet<String>),
    /// UUIDs of mechanically owned objects (`ticad:mechanical_owner`).
    MechanicalOwner(std::collections::BTreeSet<String>),
    /// Routing bundles (REQ_RTE_055).
    Bundles(Vec<ticad_model::bundle::Bundle>),
    /// The 3D model paths of footprints, keyed by footprint uuid (REQ_BRD_192).
    ModelPaths(std::collections::BTreeMap<String, Vec<String>>),
    /// The offset, rotation, scale, opacity and visibility of those models (REQ_LIB_115).
    ModelPoses(std::collections::BTreeMap<String, Vec<ticad_model::model_pose::ModelPose>>),
}

impl BoardPart {
    /// The name the part is recorded under in a change set.
    pub fn name(&self) -> &'static str {
        match self {
            BoardPart::Stack(_) => "stack",
            BoardPart::Fab(_) => "fab",
            BoardPart::Layers(_) => "layers",
            BoardPart::BendLines(_) => "bend_lines",
            BoardPart::LayerPairs(_) => "layer_pairs",
            BoardPart::Origins(_) => "origins",
            BoardPart::Grids(_) => "grids",
            BoardPart::Sizes(_) => "sizes",
            BoardPart::TextGraphicDefaults(_) => "text_graphic_defaults",
            BoardPart::ZoneCutouts(_) => "zone_cutouts",
            BoardPart::ZoneDefaults(_) => "zone_defaults",
            BoardPart::ZoneFillStyles(_) => "zone_fill_styles",
            BoardPart::ZoneDegassing(_) => "zone_degassing",
            BoardPart::SwapLog(_) => "swap_log",
            BoardPart::LibTexts(_) => "lib_texts",
            BoardPart::RouteLayerPairs(_) => "route_layer_pairs",
            BoardPart::Waivers(_) => "waivers",
            BoardPart::Guides(_) => "guides",
            BoardPart::ViaStructures(_) => "via_structures",
            BoardPart::NeverMoved(_) => "never_moved",
            BoardPart::FootprintNodes(_) => "footprint_nodes",
            BoardPart::MechanicalOwner(_) => "mechanical_owner",
            BoardPart::Bundles(_) => "bundles",
            BoardPart::ModelPaths(_) => "model_paths",
            BoardPart::ModelPoses(_) => "model_poses",
        }
    }
}

fn swap_board_part(b: &mut Board, part: BoardPart) -> BoardPart {
    match part {
        BoardPart::Stack(s) => BoardPart::Stack(Box::new(std::mem::replace(&mut b.stack, *s))),
        BoardPart::Fab(f) => BoardPart::Fab(std::mem::replace(&mut b.fab, f)),
        BoardPart::Layers(l) => BoardPart::Layers(std::mem::replace(&mut b.layers, l)),
        BoardPart::BendLines(v) => BoardPart::BendLines(std::mem::replace(&mut b.bend_lines, v)),
        BoardPart::LayerPairs(p) => BoardPart::LayerPairs(std::mem::replace(&mut b.layer_pairs, p)),
        BoardPart::Origins(o) => BoardPart::Origins(std::mem::replace(&mut b.origins, o)),
        BoardPart::Grids(g) => BoardPart::Grids(std::mem::replace(&mut b.grids, g)),
        BoardPart::Sizes(s) => BoardPart::Sizes(std::mem::replace(&mut b.sizes, s)),
        BoardPart::TextGraphicDefaults(d) => BoardPart::TextGraphicDefaults(std::mem::replace(&mut b.text_graphic_defaults, d)),
        BoardPart::ZoneCutouts(c) => BoardPart::ZoneCutouts(std::mem::replace(&mut b.zone_cutouts, c)),
        BoardPart::ZoneDefaults(d) => BoardPart::ZoneDefaults(std::mem::replace(&mut b.zone_defaults, d)),
        BoardPart::ZoneFillStyles(s) => BoardPart::ZoneFillStyles(std::mem::replace(&mut b.zone_fill_styles, s)),
        BoardPart::ZoneDegassing(d) => BoardPart::ZoneDegassing(std::mem::replace(&mut b.zone_degassing, d)),
        BoardPart::SwapLog(l) => BoardPart::SwapLog(std::mem::replace(&mut b.swap_log, l)),
        BoardPart::LibTexts(t) => BoardPart::LibTexts(std::mem::replace(&mut b.lib_texts, t)),
        BoardPart::RouteLayerPairs(p) => BoardPart::RouteLayerPairs(std::mem::replace(&mut b.route_layer_pairs, p)),
        BoardPart::Waivers(w) => BoardPart::Waivers(std::mem::replace(&mut b.waivers, w)),
        BoardPart::Guides(g) => BoardPart::Guides(std::mem::replace(&mut b.guides, g)),
        BoardPart::ViaStructures(v) => BoardPart::ViaStructures(std::mem::replace(&mut b.via_structures, v)),
        BoardPart::NeverMoved(n) => BoardPart::NeverMoved(std::mem::replace(&mut b.never_moved, n)),
        BoardPart::FootprintNodes(n) => BoardPart::FootprintNodes(std::mem::replace(&mut b.footprint_nodes, n)),
        BoardPart::MechanicalOwner(m) => BoardPart::MechanicalOwner(std::mem::replace(&mut b.mechanical_owner, m)),
        BoardPart::Bundles(v) => BoardPart::Bundles(std::mem::replace(&mut b.bundles, v)),
        BoardPart::ModelPaths(m) => BoardPart::ModelPaths(std::mem::replace(&mut b.model_paths, m)),
        BoardPart::ModelPoses(m) => BoardPart::ModelPoses(std::mem::replace(&mut b.model_poses, m)),
    }
}

/// The mirror a footprint flip applies, named as KiCad names its `FLIP_DIRECTION`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlipAxis {
    /// Mirror x about the footprint origin; the angle becomes 180 - angle (`FLIP_DIRECTION_LEFT_RIGHT`).
    LeftRight,
    /// Mirror y about the footprint origin; the angle becomes -angle (`FLIP_DIRECTION_TOP_BOTTOM`).
    TopBottom,
}

impl FlipAxis {
    /// The mirror of an absolute point about `origin`.
    pub fn mirror(self, p: Point, origin: Point) -> Point {
        match self {
            FlipAxis::LeftRight => Point::new(2 * origin.x - p.x, p.y),
            FlipAxis::TopBottom => Point::new(p.x, 2 * origin.y - p.y),
        }
    }
    /// The absolute angle of a footprint or pad after the mirror.
    pub fn angle(self, a: f64) -> f64 {
        norm_angle(match self {
            FlipAxis::LeftRight => 180.0 - a,
            FlipAxis::TopBottom => -a,
        })
    }
    /// The angle of a text (a footprint text or a field) after the mirror. KiCad flips texts with
    /// its own rule, the reverse of the footprint's: left-right gives -a and top-bottom 180 - a.
    /// KiCad stores a keep-upright text's angle modulo 180, so those compare modulo 180.
    pub fn text_angle(self, a: f64) -> f64 {
        norm_angle(match self {
            FlipAxis::LeftRight => -a,
            FlipAxis::TopBottom => 180.0 - a,
        })
    }
}

/// A point in the own frame of a footprint or pad (its origin, its angle). Either mirror maps the
/// frame's (x, y) to (x, -y): the mirrored frame is the same frame turned by the new angle.
pub fn flip_local(p: Point) -> Point {
    Point::new(p.x, -p.y)
}

/// Chamfer corners after the flip. The pad's own frame is mirrored top-bottom, so the top and
/// bottom corners trade places: top_left and bottom_left, top_right and bottom_right.
pub fn flip_corners(c: u8) -> u8 {
    ((c & (CORNER_TL | CORNER_TR)) << 2) | ((c & (CORNER_BL | CORNER_BR)) >> 2)
}

/// The flip of a footprint: the mirror, the layer pairs (copied from the board, so the mapping
/// reads the pairing data and no fixed front/back table) and the origin.
struct FlipXf {
    axis: FlipAxis,
    origin: Point,
    pairs: LayerPairs,
}

impl FlipXf {
    fn layer(&self, l: LayerId) -> LayerId {
        self.pairs.partner(l)
    }
    /// Whether the layer has a pair. Only side-specific layers mirror their texts when flipped:
    /// KiCad keeps the mirror flag of a text or field on a layer without a pair (a user layer).
    fn paired(&self, l: LayerId) -> bool {
        self.layer(l) != l
    }
    fn layers(&self, set: LayerSet) -> LayerSet {
        let mut out = LayerSet::EMPTY;
        for i in 0..=127u8 {
            if set.contains(LayerId(i)) {
                out.insert(self.layer(LayerId(i)));
            }
        }
        out
    }
    fn point(&self, p: Point) -> Point {
        self.axis.mirror(p, self.origin)
    }
    /// A graphic of a footprint or of a pad's custom shape (absolute coordinates).
    fn graphic(&self, g: &mut Graphic) {
        g.layer = self.layer(g.layer);
        match &mut g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) | GraphicGeom::Simple(Shape::Rect { a, b }) => {
                *a = self.point(*a);
                *b = self.point(*b);
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                *start = self.point(*start);
                *mid = self.point(*mid);
                *end = self.point(*end);
            }
            GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = self.point(*center),
            GraphicGeom::Poly(pts) => pts.iter_mut().for_each(|p| *p = self.point(*p)),
            GraphicGeom::Text { item, .. } => {
                let paired = self.paired(item.layer);
                item.at = self.point(item.at);
                item.angle = self.axis.text_angle(item.angle);
                item.layer = self.layer(item.layer);
                if paired {
                    item.style.mirrored = !item.style.mirrored;
                }
            }
        }
    }
    fn shape(&self, shape: &mut PadShape) {
        match shape {
            PadShape::Trapezoid { delta } => *delta = flip_local(*delta),
            PadShape::ChamferedRect { corners, .. } => *corners = flip_corners(*corners),
            PadShape::Custom { prims, .. } => prims.iter_mut().for_each(|g| self.graphic(g)),
            _ => {}
        }
    }
}

/// Where an item sat in a group's member list when it was removed from that group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSlot {
    /// UUID of the group (never its index, so an op replays on any peer).
    pub uuid: String,
    /// Position in that group's member list.
    pub index: usize,
}

/// Names one item by kind and uuid (never by index, so an op replays on any peer).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemRef {
    pub kind: ItemKind,
    pub uuid: String,
}

impl ItemRef {
    pub fn new(kind: ItemKind, uuid: impl Into<String>) -> ItemRef {
        ItemRef { kind, uuid: uuid.into() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpError(pub String);
impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OpError {}

pub use ticad_model::uuids::{
    capture_uuid_sequence, new_uuid, set_uuid_sequence, uuid_sequence,
    with_captured_uuid_sequence, with_uuid_sequence, UuidSequence,
};

/// Apply one op, returning its inverse.
pub fn apply(b: &mut Board, op: Op) -> Result<Op, OpError> {
    // An op that removes or replaces an item may leave a dimension anchor unresolved. Store the
    // anchors' current positions first, so the dimension keeps where it was last drawn.
    if matches!(op, Op::Remove(_) | Op::RemoveTrack { .. } | Op::RemoveVia { .. } | Op::Replace(_)) {
        ticad_model::annot::dimension::refresh_all(b);
        ticad_model::annot::leader::refresh_all(b);
    }
    match op {
        Op::AddTrack(mut t) => {
            if t.uuid.is_empty() {
                t.uuid = new_uuid();
            }
            let inv = Op::RemoveTrack { uuid: t.uuid.clone() };
            b.tracks.push(t);
            Ok(inv)
        }
        Op::RemoveTrack { uuid } => {
            // Malformed boards with two live items sharing a UUID: only the first is indexed, so
            // after it is removed the duplicate is not findable (the old Vec scan would find it).
            let i = b.tracks.by_uuid(&uuid).ok_or_else(|| OpError(format!("no track {uuid}")))?;
            let group = detach_membership(b, &uuid);
            let t = b.tracks.remove(i).expect("indexed track is live");
            Ok(Op::Insert { item: Item::Track(t), parent: None, after: None, skip_unnamed: 0, slot: Some(i.0), group })
        }
        Op::AddVia(mut v) => {
            if v.uuid.is_empty() {
                v.uuid = new_uuid();
            }
            let inv = Op::RemoveVia { uuid: v.uuid.clone() };
            b.vias.push(v);
            Ok(inv)
        }
        Op::RemoveVia { uuid } => {
            let i = b.vias.by_uuid(&uuid).ok_or_else(|| OpError(format!("no via {uuid}")))?;
            let group = detach_membership(b, &uuid);
            let v = b.vias.remove(i).expect("indexed via is live");
            Ok(Op::Insert { item: Item::Via(v), parent: None, after: None, skip_unnamed: 0, slot: Some(i.0), group })
        }
        Op::FlipFootprint { reference, axis } => {
            let id = b.footprints.by_key(&reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            if b.footprints[id].locked {
                return Err(OpError(format!("{reference} is locked: unlock it first")));
            }
            let pairs = b.layer_pairs.clone();
            let f = b.footprints.get_mut(id).expect("indexed footprint is live");
            flip_footprint_in_place(f, axis, &pairs);
            Ok(Op::FlipFootprint { reference, axis })
        }
        Op::PlaceFootprint { reference, pos, angle } => {
            let id = b.footprints.by_key(&reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            if b.footprints[id].locked {
                return Err(OpError(format!("{reference} is locked: unlock it first")));
            }
            let f = b.footprints.get_mut(id).expect("indexed footprint is live");
            let inv = Op::PlaceFootprint { reference: reference.clone(), pos: f.pos, angle: f.angle };
            place_footprint_in_place(f, pos, angle);
            Ok(inv)
        }
        Op::SetPadNet { reference, pad, net } => {
            let id = b.intern_net(&net);
            let fid = b.footprints.by_key(&reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            if !b.footprints[fid].pads.iter().any(|p| p.number == pad) {
                return Err(OpError(format!("no pad {reference}.{pad}")));
            }
            let f = b.footprints.get_mut(fid).expect("indexed footprint is live");
            let mut old = None;
            for p in f.pads.iter_mut().filter(|p| p.number == pad) {
                old = Some(p.net);
                p.net = id;
            }
            let old = old.expect("checked above");
            Ok(Op::SetPadNet { reference, pad, net: b.net_name(old).to_owned() })
        }
        Op::SetPadPin { reference, pad, function, pin_type } => {
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            type OldPinProps = (usize, (Option<String>, Option<String>));
            let mut old: Vec<OldPinProps> = Vec::new();
            for (i, p) in f.pads.iter_mut().enumerate().filter(|(_, p)| p.number == pad) {
                old.push((i, (p.pin_function.clone(), p.pin_type.clone())));
                p.pin_function = function.clone();
                p.pin_type = pin_type.clone();
            }
            if old.is_empty() {
                return Err(OpError(format!("no pad {reference}.{pad}")));
            }
            if old.iter().all(|(_, v)| *v == old[0].1) {
                let (old_function, old_type) = old.swap_remove(0).1;
                return Ok(Op::SetPadPin { reference, pad, function: old_function, pin_type: old_type });
            }
            Ok(Op::Group(
                old.into_iter()
                    .map(|(index, (function, pin_type))| Op::SetPadPinAt { reference: reference.clone(), index, function, pin_type })
                    .collect(),
            ))
        }
        Op::SetPadPinAt { reference, index, function, pin_type } => {
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            let p = f.pads.get_mut(index).ok_or_else(|| OpError(format!("no pad {reference} #{index}")))?;
            let inv = Op::SetPadPinAt { reference, index, function: p.pin_function.clone(), pin_type: p.pin_type.clone() };
            p.pin_function = function;
            p.pin_type = pin_type;
            Ok(inv)
        }
        Op::SetZoneFills { uuid, fills } => {
            let id = b.zones.by_uuid(&uuid).ok_or_else(|| OpError(format!("no zone {uuid}")))?;
            let z = b.zones.get_mut(id).expect("indexed zone is live");
            let old = std::mem::replace(&mut z.fills, fills);
            Ok(Op::SetZoneFills { uuid, fills: old })
        }
        Op::Add(item) => insert_item(b, item, None, Pos::End),
        Op::Insert { item, parent, after, skip_unnamed, slot, group } => {
            let uuid = item.uuid().to_owned();
            let inv = match slot {
                Some(slot) => restore_store_item(b, item, slot)?,
                None => insert_item(b, item, parent, Pos::After(after, skip_unnamed))?,
            };
            if let Some(gs) = group
                && let Err(e) = join_group(b, &uuid, &gs) {
                    // Undo the insertion without touching groups: another group may hold this uuid now.
                    if let Op::Remove(r) = inv {
                        let _ = remove_unlinked(b, r);
                    }
                    return Err(e);
                }
            Ok(inv)
        }
        Op::Remove(r) => remove_item(b, r),
        Op::Replace(item) => replace_item(b, item),
        Op::AddPad { footprint, pad } => {
            insert_item(b, Item::Pad(pad), Some(footprint), Pos::End)
        }
        Op::SetSetting { path, value } => set_setting(b, &path, value),
        Op::SetNetGroups(groups) => {
            let old = std::mem::replace(&mut b.net_groups, groups);
            Ok(Op::SetNetGroups(old))
        }
        Op::SetPairs { diff_pairs, pin_pairs } => {
            let old_d = std::mem::replace(&mut b.diff_pairs, diff_pairs);
            let old_p = std::mem::replace(&mut b.pin_pairs, pin_pairs);
            Ok(Op::SetPairs { diff_pairs: old_d, pin_pairs: old_p })
        }
        Op::SetRooms(rooms) => {
            let old = std::mem::replace(&mut b.rooms, rooms);
            Ok(Op::SetRooms(old))
        }
        Op::SetNetclasses { classes, net_to_class } => {
            let rules = std::sync::Arc::make_mut(&mut b.rules);
            let old_classes = std::mem::replace(rules.netclasses_mut(), classes);
            let old_map = std::mem::replace(rules.net_to_class_mut(), net_to_class);
            // The Default class and the board rules hold the same four values (KiCad keeps the
            // board's in the Default class): a Default class value set here becomes the board's.
            //
            // Invariant: each value the Default class sets equals the board rule. Files are
            // read that way and every edit keeps it, and the inverses here and in
            // `set_setting` are exact only while it holds: an inverse `SetNetclasses` sets the
            // rules from the old Default class, so it restores them only if they matched. A
            // board built in memory with the two apart gets an undo that brings them together.
            let mut restore = Vec::new();
            if let Some(d) = rules.netclasses().iter().find(|c| c.name == "Default").cloned() {
                for (path, v) in default_class_values(&d) {
                    if let Some(n) = v {
                        let slot = board_default_slot(rules, path);
                        if *slot != n {
                            restore.push(Op::SetSetting { path: path.into(), value: Value::Length(std::mem::replace(slot, n)) });
                        }
                    }
                }
            }
            let inv = Op::SetNetclasses { classes: old_classes, net_to_class: old_map };
            if restore.is_empty() {
                Ok(inv)
            } else {
                // The settings go first: they touch the classes that `inv` then replaces.
                restore.push(inv);
                Ok(Op::Group(restore))
            }
        }
        Op::SetBoardPart(part) => Ok(Op::SetBoardPart(swap_board_part(b, part))),
        Op::Group(ops) => {
            let mut inv = Vec::with_capacity(ops.len());
            for op in ops {
                match apply(b, op) {
                    Ok(i) => inv.push(i),
                    Err(e) => {
                        for i in inv.into_iter().rev() {
                            let r = apply(b, i);
                            debug_assert!(r.is_ok(), "group rollback failed: {r:?}");
                        }
                        return Err(e);
                    }
                }
            }
            inv.reverse();
            Ok(Op::Group(inv))
        }
        Op::SetNet { uuid, net } => {
            let id = b.intern_net(&net);
            if let Some(t) = b.tracks.by_uuid(&uuid).and_then(|i| b.tracks.get_mut(i)) {
                let old = std::mem::replace(&mut t.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            if let Some(v) = b.vias.by_uuid(&uuid).and_then(|i| b.vias.get_mut(i)) {
                let old = std::mem::replace(&mut v.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            Err(OpError(format!("no track/via {uuid}")))
        }
        Op::SetLocked { items, locked } => {
            let mut changed = Vec::new();
            for r in items {
                if crate::lock::set_locked(b, &r.uuid, locked)? {
                    changed.push(r);
                }
            }
            Ok(Op::SetLocked { items: changed, locked: !locked })
        }
    }
}

macro_rules! item_vecs {
    ($m:ident) => {
        $m! {
            Track tracks, Via vias, Footprint footprints, Zone zones, Stackup stackups, Padstack padstacks,
            PadShape pad_shapes, Area areas, Variant variants, Group groups, Generated generated, FabNote fab_notes, Region regions,
            Text texts, Dimension dimensions, Table tables, Barcode barcodes, Leader leaders, WireBond wire_bonds
        }
    };
}

/// The kinds kept in plain `Vec`s (tracks and vias are in a persistent `Store`).
macro_rules! item_vec_only {
    ($m:ident) => {
        $m! {
            Footprint footprints, Zone zones, Stackup stackups, Padstack padstacks,
            PadShape pad_shapes, Area areas, Variant variants, Group groups, Generated generated, FabNote fab_notes, Region regions,
            Text texts, Dimension dimensions, Table tables, Barcode barcodes, WireBond wire_bonds
        }
    };
}

fn dup(kind: ItemKind, uuid: &str) -> OpError {
    OpError(format!("duplicate {} {uuid}", kind.name()))
}

fn missing(kind: ItemKind, uuid: &str) -> OpError {
    OpError(format!("no {} {uuid}", kind.name()))
}

/// A copy of the item `r` names, if the board has it.
pub fn find_item(b: &Board, r: &ItemRef) -> Option<Item> {
    macro_rules! find {
        ($($v:ident $f:ident),*) => {
            match r.kind {
                $(ItemKind::$v => b.$f.by_uuid(&r.uuid).and_then(|i| b.$f.get(i)).cloned().map(Item::$v),)*
                ItemKind::Pad => b.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid == r.uuid).cloned().map(Item::Pad),
                ItemKind::Graphic => b
                    .graphics
                    .iter()
                    .chain(b.footprints.iter().flat_map(|f| &f.graphics))
                    .find(|g| g.uuid == r.uuid)
                    .cloned()
                    .map(Item::Graphic),
            }
        };
    }
    item_vecs!(find)
}

/// The id of the first footprint for which `has` holds. An immutable scan: nothing is copied, and
/// the caller then takes `get_mut` on this one footprint only.
fn footprint_where(b: &Board, has: impl Fn(&Footprint) -> bool) -> Option<ItemId> {
    b.footprints.iter_ids().find(|(_, f)| has(f)).map(|(id, _)| id)
}

/// Where `insert_item` puts the item in its list.
enum Pos {
    End,
    /// After the item with this uuid (`None` = at the front), then past this many unnamed items.
    After(Option<String>, usize),
}

fn place<T>(v: &mut Vec<T>, x: T, pos: &Pos, uuid_of: impl Fn(&T) -> &str, what: &str) -> Result<(), OpError> {
    let i = match pos {
        Pos::End => v.len(),
        Pos::After(after, skip) => {
            let mut i = match after {
                None => 0,
                Some(u) => v.iter().position(|y| uuid_of(y) == u).ok_or_else(|| OpError(format!("no {what} {u} to insert after")))? + 1,
            };
            for _ in 0..*skip {
                if v.get(i).is_some_and(|y| uuid_of(y).is_empty()) {
                    i += 1;
                }
            }
            i
        }
    };
    v.insert(i, x);
    Ok(())
}

/// Where `v[i]` sits, as `Insert` fields: the nearest preceding item with a uuid, and how many
/// unnamed items lie between that one and `v[i]`.
fn pred<T>(v: &[T], i: usize, uuid_of: impl Fn(&T) -> &str) -> (Option<String>, usize) {
    let mut skip = 0;
    for j in (0..i).rev() {
        let u = uuid_of(&v[j]);
        if !u.is_empty() {
            return (Some(u.to_owned()), skip);
        }
        skip += 1;
    }
    (None, skip)
}

/// Pad and graphic uuids inside `f` must be unique on the board (except the footprint `f` replaces).
/// Within `f`, pads of one number may share a uuid: KiCad writes stacked pads that way, and the
/// reader keeps them (`dedup_uuids`).
fn check_footprint_children(b: &Board, f: &Footprint) -> Result<(), OpError> {
    use std::collections::{HashMap, HashSet};
    let others = || b.footprints.iter().filter(|o| o.uuid != f.uuid);
    let pads: HashSet<&str> = others().flat_map(|o| o.pads.iter().map(|p| p.uuid.as_str())).collect();
    let mut gfx: HashSet<&str> = b.graphics.iter().chain(others().flat_map(|o| &o.graphics)).map(|g| g.uuid.as_str()).collect();
    let mut own: HashMap<&str, &str> = HashMap::new();
    for p in &f.pads {
        if !p.uuid.is_empty() && (pads.contains(p.uuid.as_str()) || own.insert(&p.uuid, &p.number).is_some_and(|n| n != p.number)) {
            return Err(dup(ItemKind::Pad, &p.uuid));
        }
    }
    for g in &f.graphics {
        if !g.uuid.is_empty() && !gfx.insert(&g.uuid) {
            return Err(dup(ItemKind::Graphic, &g.uuid));
        }
    }
    Ok(())
}

fn validate_wire_bond(b: &Board, w: &mut ticad_model::wire_bond::WireBond) -> Result<(), OpError> {
    let pad_a = if w.die_pad.is_empty() {
        None
    } else {
        Some(
            ticad_model::wire_bond::locate_pad(b, &w.die_pad)
                .ok_or_else(|| OpError(format!("wire bond {}: unknown die pad '{}'", w.uuid, w.die_pad)))?,
        )
    };
    let pad_b = if w.finger_pad.is_empty() {
        None
    } else {
        Some(
            ticad_model::wire_bond::locate_pad(b, &w.finger_pad)
                .ok_or_else(|| OpError(format!("wire bond {}: unknown finger pad '{}'", w.uuid, w.finger_pad)))?,
        )
    };
    if let (Some((fi_a, pi_a)), Some((fi_b, pi_b))) = (pad_a, pad_b) {
        if w.die_pad == w.finger_pad {
            return Err(OpError("wire bond cannot join a pad to itself".into()));
        }
        let net_a = b.footprints[fi_a].pads[pi_a].net;
        let net_b = b.footprints[fi_b].pads[pi_b].net;
        if net_a != net_b {
            return Err(OpError(format!(
                "wire bond cannot join pads of different nets ('{}' and '{}')",
                b.net_name(net_a),
                b.net_name(net_b)
            )));
        }
        if w.net == NetId::NONE {
            w.net = net_a;
        } else if w.net != net_a {
            return Err(OpError(format!(
                "wire bond net '{}' does not match its pads' net '{}'",
                b.net_name(w.net),
                b.net_name(net_a)
            )));
        }
    } else if let Some((fi, pi)) = pad_a.or(pad_b) {
        let net = b.footprints[fi].pads[pi].net;
        if w.net == NetId::NONE {
            w.net = net;
        } else if w.net != net {
            return Err(OpError(format!(
                "wire bond net '{}' does not match its pad's net '{}'",
                b.net_name(w.net),
                b.net_name(net)
            )));
        }
    }
    Ok(())
}

fn insert_item(b: &mut Board, mut item: Item, parent: Option<String>, pos: Pos) -> Result<Op, OpError> {
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    if find_item(b, &ItemRef::new(kind, uuid.as_str())).is_some() {
        return Err(dup(kind, &uuid));
    }
    if let Item::Footprint(f) = &item {
        check_footprint_children(b, f)?;
    }
    if let Item::WireBond(w) = &mut item {
        validate_wire_bond(b, w)?;
    }
    // Only pads and footprint graphics have a position in a list. Every other kind is appended to
    // its persistent store, so a position in it cannot be honoured and is refused, not ignored.
    let in_list = kind == ItemKind::Pad || (kind == ItemKind::Graphic && parent.is_some());
    if let (false, Pos::After(after, skip)) = (in_list, &pos)
        && (after.is_some() || *skip > 0) {
            return Err(OpError(format!("a {} is kept in a store and is only appended; it has no position to insert after", kind.name())));
        }
    let owner = |b: &Board, parent: &Option<String>| -> Result<ItemId, OpError> {
        let p = parent.as_deref().ok_or_else(|| OpError(format!("a {} belongs to a footprint", kind.name())))?;
        footprint_where(b, |f| f.uuid == p).ok_or_else(|| OpError(format!("no footprint {p}")))
    };
    macro_rules! push {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => {
                b.$f.push(x);
            })*
                // Appended; an exact position comes only from `Insert { slot }` (see restore_store_item).
                Item::Track(x) => {
                    b.tracks.push(x);
                }
                Item::Via(x) => {
                    b.vias.push(x);
                }
                Item::Leader(x) => {
                    b.leaders.push(x);
                }
                Item::Graphic(x) => match &parent {
                    None => {
                        b.graphics.push(x);
                    }
                    Some(_) => {
                        let id = owner(b, &parent)?;
                        let f = b.footprints.get_mut(id).expect("owner is live");
                        place(&mut f.graphics, x, &pos, |y| y.uuid.as_str(), kind.name())?
                    }
                },
                Item::Pad(x) => {
                    let id = owner(b, &parent)?;
                    let f = b.footprints.get_mut(id).expect("owner is live");
                    place(&mut f.pads, x, &pos, |y| y.uuid.as_str(), kind.name())?
                }
            }
        };
    }
    item_vec_only!(push);
    if kind == ItemKind::Group
        && let Err(e) = b.check_groups() {
            if let Some(i) = b.group_index_of_uuid(&uuid) {
                let id = b.groups.id_at(i).expect("group index in range");
                b.groups.remove(id);
            }
            return Err(OpError(format!("group {uuid}: {e}")));
        }
    Ok(Op::Remove(ItemRef::new(kind, uuid)))
}

/// Takes `uuid` out of the group that holds it, if any, and says where it was.
fn detach_membership(b: &mut Board, uuid: &str) -> Option<GroupSlot> {
    let gi = b.group_of_uuid(uuid)?;
    let g = &mut b.groups[gi];
    let index = g.members.iter().position(|m| m == uuid)?;
    g.members.remove(index);
    Some(GroupSlot { uuid: g.uuid.clone(), index })
}

/// Puts `uuid` back into the group `gs` names, at its old index. Refused, and the group unchanged, if
/// the group is gone or the result breaks the group rules.
fn join_group(b: &mut Board, uuid: &str, gs: &GroupSlot) -> Result<(), OpError> {
    let gi = b.group_index_of_uuid(&gs.uuid).ok_or_else(|| OpError(format!("no group {} to rejoin", gs.uuid)))?;
    let members = &mut b.groups[gi].members;
    let at = gs.index.min(members.len());
    members.insert(at, uuid.to_owned());
    if let Err(e) = b.check_groups() {
        b.groups[gi].members.remove(at);
        return Err(OpError(format!("{uuid} cannot rejoin group {}: {e}", gs.uuid)));
    }
    Ok(())
}

/// Put a removed track or via back into its store slot (the inverse of `remove_item`).
fn restore_store_item(b: &mut Board, item: Item, slot: u32) -> Result<Op, OpError> {
    use ticad_model::store::ItemId as Slot;
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    // No duplicate check: this puts back the copy a removal took out, and undoing a repair that
    // renamed copies of a uuid restores a copy while the others still hold that uuid.
    let bad = || OpError(format!("store slot {slot} for {} {uuid} is not free", kind.name()));
    macro_rules! restore_kind {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => b.$f.restore(Slot(slot), x).map_err(|_| bad())?,)*
                _ => return Err(OpError(format!("a {} is not kept in a store slot", kind.name()))),
            }
        };
    }
    restore_kind!(Track tracks, Via vias, Footprint footprints, Zone zones, Stackup stackups, Padstack padstacks,
        PadShape pad_shapes, Area areas, Variant variants, Group groups, Generated generated, FabNote fab_notes, Region regions,
        Text texts, Dimension dimensions, Table tables, Barcode barcodes, Leader leaders, WireBond wire_bonds, Graphic graphics);
    Ok(Op::Remove(ItemRef::new(kind, uuid)))
}

/// Remove a footprint, its wire bonds, and its entry in every variant's overlay, as one step.
/// The inverse puts the footprint back in its place and restores each wire bond and overlay entry.
fn remove_footprint(b: &mut Board, uuid: &str) -> Result<Op, OpError> {
    let id = b.footprints.by_uuid(uuid).ok_or_else(|| missing(ItemKind::Footprint, uuid))?;
    let mut inv = Vec::new();
    let touched: Vec<ticad_model::variant::Variant> = b.variants.iter().filter(|v| v.overlay.contains_key(uuid)).cloned().collect();
    for mut v in touched {
        v.overlay.remove(uuid);
        inv.push(apply(b, Op::Replace(Item::Variant(v)))?);
    }
    let pad_uuids: Vec<String> = b
        .footprints
        .get(id)
        .map(|f| f.pads.iter().map(|p| p.uuid.clone()).filter(|u| !u.is_empty()).collect())
        .unwrap_or_default();
    let bond_uuids: Vec<String> = b
        .wire_bonds
        .iter()
        .filter(|w| pad_uuids.iter().any(|u| u == &w.die_pad || u == &w.finger_pad))
        .map(|w| w.uuid.clone())
        .collect();
    for bu in bond_uuids {
        inv.push(remove_item(b, ItemRef::new(ItemKind::WireBond, bu))?);
    }
    let f = b.footprints.remove(id).expect("indexed footprint exists");
    inv.push(Op::Insert { item: Item::Footprint(f), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None });
    inv.reverse();
    Ok(Op::Group(inv))
}

fn remove_item(b: &mut Board, r: ItemRef) -> Result<Op, OpError> {
    if r.uuid.is_empty() {
        return Err(OpError(format!("a {} is addressed by uuid; an empty uuid is not allowed", r.kind.name())));
    }
    let uuid = r.uuid.clone();
    let mut inv = remove_unlinked(b, r)?;
    let slot = detach_membership(b, &uuid);
    match &mut inv {
        Op::Insert { group, .. } => *group = slot,
        Op::Group(ops) => {
            if let Some(Op::Insert { group, .. }) = ops.iter_mut().find(|o| matches!(o, Op::Insert { .. })) {
                *group = slot;
            }
        }
        _ => {}
    }
    Ok(inv)
}

/// Removes the item from its list, without touching the groups.
fn remove_unlinked(b: &mut Board, r: ItemRef) -> Result<Op, OpError> {
    if r.kind == ItemKind::Footprint {
        return remove_footprint(b, &r.uuid);
    }
    macro_rules! remove {
        ($($v:ident $f:ident),*) => {
            match r.kind {
                $(ItemKind::$v => {
                    let id = b.$f.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let x = b.$f.remove(id).expect("indexed item exists");
                    Ok(Op::Insert { item: Item::$v(x), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None })
                })*
                ItemKind::Track => {
                    let id = b.tracks.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let t = b.tracks.remove(id).expect("indexed track exists");
                    Ok(Op::Insert { item: Item::Track(t), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None })
                }
                ItemKind::Via => {
                    let id = b.vias.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let v = b.vias.remove(id).expect("indexed via exists");
                    Ok(Op::Insert { item: Item::Via(v), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None })
                }
                ItemKind::Leader => {
                    let id = b.leaders.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let l = b.leaders.remove(id).expect("indexed leader exists");
                    Ok(Op::Insert { item: Item::Leader(l), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None })
                }
                ItemKind::Pad => {
                    let bond_uuids: Vec<String> = b
                        .wire_bonds
                        .iter()
                        .filter(|w| w.die_pad == r.uuid || w.finger_pad == r.uuid)
                        .map(|w| w.uuid.clone())
                        .collect();
                    let mut bond_invs = Vec::with_capacity(bond_uuids.len());
                    for bu in bond_uuids {
                        bond_invs.push(remove_item(b, ItemRef::new(ItemKind::WireBond, bu))?);
                    }
                    let fid = footprint_where(b, |f| f.pads.iter().any(|p| p.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let f = b.footprints.get_mut(fid).expect("owner is live");
                    let i = f.pads.iter().position(|p| p.uuid == r.uuid).unwrap();
                    let (after, skip_unnamed) = pred(&f.pads, i, |y| y.uuid.as_str());
                    let parent = Some(f.uuid.clone());
                    let pad_inv = Op::Insert { item: Item::Pad(f.pads.remove(i)), parent, after, skip_unnamed, slot: None, group: None };
                    if bond_invs.is_empty() {
                        Ok(pad_inv)
                    } else {
                        let mut ops = Vec::with_capacity(1 + bond_invs.len());
                        ops.push(pad_inv);
                        ops.extend(bond_invs.into_iter().rev());
                        Ok(Op::Group(ops))
                    }
                }
                ItemKind::Graphic => {
                    if let Some(id) = b.graphics.by_uuid(&r.uuid) {
                        let g = b.graphics.remove(id).expect("indexed graphic exists");
                        return Ok(Op::Insert { item: Item::Graphic(g), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0), group: None });
                    }
                    let fid = footprint_where(b, |f| f.graphics.iter().any(|g| g.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let f = b.footprints.get_mut(fid).expect("owner is live");
                    let i = f.graphics.iter().position(|g| g.uuid == r.uuid).unwrap();
                    let (after, skip_unnamed) = pred(&f.graphics, i, |y| y.uuid.as_str());
                    let parent = Some(f.uuid.clone());
                    Ok(Op::Insert { item: Item::Graphic(f.graphics.remove(i)), parent, after, skip_unnamed, slot: None, group: None })
                }
            }
        };
    }
    item_vec_only!(remove)
}

fn replace_item(b: &mut Board, mut item: Item) -> Result<Op, OpError> {
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    if let Item::Table(t) = &item {
        // A generated table's cells come from the board: an edit would be overwritten by the next
        // refresh, so it is refused here rather than lost.
        let id = b.tables.by_uuid(&uuid).ok_or_else(|| missing(kind, &uuid))?;
        let old = b.tables.get(id).expect("indexed table is live");
        // A replace that also changes the source (set, clear or switch it) may change the cells: that
        // is how undo and redo restore hand cells over a regenerated table.
        if old.source.is_generated() && old.source == t.source && old.cells != t.cells {
            let source = old.source;
            let name = match source {
                ticad_model::annot::TableSource::LayerStack => "layer stack",
                _ => "board characteristics",
            };
            return Err(OpError(format!("cells of a generated {name} table cannot be edited")));
        }
    }
    if let Item::Footprint(f) = &item {
        check_footprint_children(b, f)?;
    }
    if let Item::WireBond(w) = &mut item {
        validate_wire_bond(b, w)?;
    }
    if let Item::Group(g) = &item {
        let i = b.group_index_of_uuid(&uuid).ok_or_else(|| missing(kind, &uuid))?;
        let old = std::mem::replace(&mut b.groups[i], g.clone());
        if let Err(e) = b.check_groups() {
            b.groups[i] = old;
            return Err(OpError(format!("group {uuid}: {e}")));
        }
        return Ok(Op::Replace(Item::Group(old)));
    }
    macro_rules! replace {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => {
                    let id = b.$f.by_uuid(&uuid).ok_or_else(|| missing(kind, &uuid))?;
                    // `replace` keeps the indexes right if the item's key changed (a reference).
                    let old = b.$f.replace(id, x).expect("indexed item is live");
                    Ok(Op::Replace(Item::$v(old)))
                })*
                Item::Pad(x) => {
                    let fid = footprint_where(b, |f| f.pads.iter().any(|p| p.uuid == uuid)).ok_or_else(|| missing(kind, &uuid))?;
                    let f = b.footprints.get_mut(fid).expect("owner is live");
                    let s = f.pads.iter_mut().find(|p| p.uuid == uuid).expect("found above");
                    Ok(Op::Replace(Item::Pad(std::mem::replace(s, x))))
                }
                Item::Graphic(x) => {
                    if let Some(id) = b.graphics.by_uuid(&uuid) {
                        let old = b.graphics.replace(id, x).expect("indexed graphic is live");
                        return Ok(Op::Replace(Item::Graphic(old)));
                    }
                    let fid = footprint_where(b, |f| f.graphics.iter().any(|g| g.uuid == uuid)).ok_or_else(|| missing(kind, &uuid))?;
                    let f = b.footprints.get_mut(fid).expect("owner is live");
                    let s = f.graphics.iter_mut().find(|g| g.uuid == uuid).expect("found above");
                    Ok(Op::Replace(Item::Graphic(std::mem::replace(s, x))))
                }
            }
        };
    }
    item_vecs!(replace)
}

/// The board rule paths the Default net class also carries.
const BOARD_DEFAULT_PATHS: [&str; 4] = ["rules.clearance", "rules.track_width", "rules.via_size", "rules.via_drill"];

fn board_default_slot<'a>(rules: &'a mut Rules, path: &str) -> &'a mut Nm {
    match path {
        "rules.clearance" => &mut rules.clearance,
        "rules.track_width" => &mut rules.track_width,
        "rules.via_size" => &mut rules.via_size,
        _ => &mut rules.via_drill,
    }
}

fn default_class_slot<'a>(c: &'a mut NetClass, path: &str) -> &'a mut Option<Nm> {
    match path {
        "rules.clearance" => &mut c.clearance,
        "rules.track_width" => &mut c.track_width,
        "rules.via_size" => &mut c.via_diameter,
        _ => &mut c.via_drill,
    }
}

fn default_class_value(c: &NetClass, path: &str) -> Option<Nm> {
    match path {
        "rules.clearance" => c.clearance,
        "rules.track_width" => c.track_width,
        "rules.via_size" => c.via_diameter,
        _ => c.via_drill,
    }
}

fn default_class_values(c: &NetClass) -> [(&'static str, Option<Nm>); 4] {
    let [p0, p1, p2, p3] = BOARD_DEFAULT_PATHS;
    [(p0, c.clearance), (p1, c.track_width), (p2, c.via_diameter), (p3, c.via_drill)]
}

fn set_setting(b: &mut Board, path: &str, value: Value) -> Result<Op, OpError> {
    let bad = |what: &str| OpError(format!("setting {path}: {what}"));
    macro_rules! length {
        ($slot:expr) => {{
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            Value::Length(std::mem::replace(&mut $slot, n))
        }};
    }
    let old = match path {
        "rules.clearance" | "rules.track_width" | "rules.via_size" | "rules.via_drill" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            let rules = std::sync::Arc::make_mut(&mut b.rules);
            let old = std::mem::replace(board_default_slot(rules, path), n);
            // Keep the Default class, which carries these in the project file, the same. The
            // class list is only touched (which drops the per-net class table) when it changes.
            let Some(i) = rules.netclasses().iter().position(|c| c.name == "Default") else {
                return Ok(Op::SetSetting { path: path.into(), value: Value::Length(old) });
            };
            if default_class_value(&rules.netclasses()[i], path) == Some(old) {
                // The invariant holds (see `SetNetclasses`): this inverse sets both back.
                if old != n {
                    *default_class_slot(&mut rules.netclasses_mut()[i], path) = Some(n);
                }
                return Ok(Op::SetSetting { path: path.into(), value: Value::Length(old) });
            }
            // The class did not hold the board value: undo restores the classes as they were.
            let classes = rules.netclasses().to_vec();
            let net_to_class = rules.net_to_class().clone();
            *default_class_slot(&mut rules.netclasses_mut()[i], path) = Some(n);
            return Ok(Op::Group(vec![Op::SetSetting { path: path.into(), value: Value::Length(old) }, Op::SetNetclasses { classes, net_to_class }]));
        }
        "rules.min_track_width" => length!(std::sync::Arc::make_mut(&mut b.rules).min_track_width),
        "rules.min_clearance" => length!(std::sync::Arc::make_mut(&mut b.rules).min_clearance),
        "rules.min_via_diameter" => length!(std::sync::Arc::make_mut(&mut b.rules).min_via_diameter),
        "rules.min_through_hole" => length!(std::sync::Arc::make_mut(&mut b.rules).min_through_hole),
        "rules.min_hole_clearance" => length!(std::sync::Arc::make_mut(&mut b.rules).min_hole_clearance),
        "rules.min_copper_edge_clearance" => length!(std::sync::Arc::make_mut(&mut b.rules).min_copper_edge_clearance),
        "rules.min_hole_to_hole" => length!(std::sync::Arc::make_mut(&mut b.rules).min_hole_to_hole),
        "rules.min_annular_ring" => length!(std::sync::Arc::make_mut(&mut b.rules).min_annular_ring),
        "rules.pad_to_mask" => length!(std::sync::Arc::make_mut(&mut b.rules).pad_to_mask),
        "rules.min_mask_web" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n < 0 {
                return Err(bad("minimum mask web must be non-negative"));
            }
            Value::Length(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).min_mask_web, n))
        }
        "rules.mask_to_copper_clearance" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n < 0 {
                return Err(bad("mask-to-copper clearance must be non-negative"));
            }
            Value::Length(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).mask_to_copper_clearance, n))
        }
        "rules.pad_to_paste" => length!(std::sync::Arc::make_mut(&mut b.rules).pad_to_paste),
        "rules.pad_to_paste_ratio" => {
            let Value::Float(r) = value else { return Err(bad("expected a number")) };
            if !r.is_finite() || !(-1.0..=1.0).contains(&r) {
                return Err(bad(&format!("paste clearance ratio must be between -1.0 and 1.0, got {r}")));
            }
            Value::Float(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).pad_to_paste_ratio, r))
        }
        "rules.tent_vias_front" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).tent_vias_front, v))
        }
        "rules.tent_vias_back" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).tent_vias_back, v))
        }
        "rules.min_silk_clearance" => length!(std::sync::Arc::make_mut(&mut b.rules).min_silk_clearance),
        "board.thickness" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            let old = b.stack.total_thickness();
            if !b.stack.set_total_thickness(n) {
                return Err(bad("the layer stack cannot be made that thick"));
            }
            Value::Length(old)
        }
        "stack.copper_finish" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.stack.copper_finish, text))
        }
        "stack.via_plating" => length!(b.stack.via_plating),
        "stack.symmetric" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut b.stack.symmetric, v))
        }
        // The board's custom design rules (`.kicad_dru` text), replaced as a whole.
        "rules.custom_text" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.custom_rules, text))
        }
        // The project revision and its history (`.kicad_pro`), as JSON text.
        "project.revision" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            let json = serde_json::from_str(&text).map_err(|e| bad(&e.to_string()))?;
            let next = ticad_model::RevisionInfo::from_json(&json);
            Value::Str(std::mem::replace(&mut b.project_revision, next).to_json().to_string())
        }
        // The named rule sets and their assignments, as JSON text, replaced as a whole.
        "rules.sets" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.rule_sets, text))
        }
        // Per-check and per-rule online/batch DRC enables (REQ_RUL_013), as JSON text.
        "drc.config" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.drc_config, text))
        }
        // Simulation setup records (ARCH_SIG_005), as JSON text, replaced as a whole.
        "sim.setup" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.sim_setup, text))
        }
        // Per-violation-type severities (REQ_RUL_014), as JSON text (`{kind: "error"|"warning"|"ignore"}`).
        "rules.severities" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            let next: std::collections::BTreeMap<String, String> =
                serde_json::from_str(&text).map_err(|e| bad(&e.to_string()))?;
            let rules = std::sync::Arc::make_mut(&mut b.rules);
            let old = std::mem::replace(&mut rules.rule_severities, next);
            rules.ignored = rules
                .rule_severities
                .iter()
                .filter(|(_, v)| v.as_str() == "ignore")
                .map(|(k, _)| k.clone())
                .collect();
            rules.ignored.sort();
            Value::Str(serde_json::to_string(&old).map_err(|e| bad(&e.to_string()))?)
        }
        // Schematic-originated rule names (REQ_RUL_025), as JSON text, replaced as a whole.
        "rules.schematic_origins" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.schematic_rule_origins, text))
        }
        // The object-pair clearance table (REQ_RUL_031) as JSON text, `[[a, b, nanometres], ...]`,
        // replaced as a whole.
        "rules.clearance_pairs" => {
            let Value::Str(text) = value else { return Err(bad("expected text")) };
            let next: Vec<(String, String, Nm)> = serde_json::from_str(&text).map_err(|e| bad(&e.to_string()))?;
            let old = std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).clearance_pairs, next);
            Value::Str(serde_json::to_string(&old).map_err(|e| bad(&e.to_string()))?)
        }
        "rules.min_resolved_spokes" => {
            let Value::Int(n) = value else { return Err(bad("expected an integer")) };
            let n = u32::try_from(n).map_err(|_| bad("out of range"))?;
            Value::Int(std::mem::replace(&mut std::sync::Arc::make_mut(&mut b.rules).min_resolved_spokes, n) as i64)
        }
        // The board's default dimension style (REQ_OUT_106), copied into each new dimension.
        "dimension.unit" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let u = ticad_model::annot::dimension::unit_from_name(&s).ok_or_else(|| bad("unknown unit"))?;
            let old = std::mem::replace(&mut b.dim_defaults.unit, u);
            Value::Str(ticad_model::annot::dimension::unit_name(old).to_owned())
        }
        "dimension.precision" => {
            let Value::Int(n) = value else { return Err(bad("expected an integer")) };
            let p = ticad_model::annot::dimension::precision_from_int(n).ok_or_else(|| bad("out of range"))?;
            Value::Int(ticad_model::annot::dimension::precision_int(std::mem::replace(&mut b.dim_defaults.precision, p)))
        }
        "dimension.prefix" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.dim_defaults.prefix, s))
        }
        "dimension.suffix" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            Value::Str(std::mem::replace(&mut b.dim_defaults.suffix, s))
        }
        "dimension.arrow" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let k = ticad_model::annot::dimstyle::arrow_from_name(&s).ok_or_else(|| bad("unknown arrow (closed, tick or none)"))?;
            let old = std::mem::replace(&mut b.dim_defaults.arrow, k);
            Value::Str(ticad_model::annot::dimstyle::arrow_name(old).to_owned())
        }
        "dimension.text_orientation" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let o = ticad_model::annot::dimstyle::orientation_from_name(&s).ok_or_else(|| bad("unknown orientation (aligned or horizontal)"))?;
            let old = std::mem::replace(&mut b.dim_defaults.text_orientation, o);
            Value::Str(ticad_model::annot::dimstyle::orientation_name(old).to_owned())
        }
        "dimension.arrow_size" => length!(b.dim_defaults.arrow_size),
        "dimension.text_size" => length!(b.dim_defaults.text_size),
        "dimension.text_offset" => length!(b.dim_defaults.text_offset),
        "dimension.ext_offset" => length!(b.dim_defaults.ext_offset),
        p if p.starts_with("defaults.zone.") => apply_zone_default(b, p, value)?,
        p if p.starts_with("defaults.") => apply_tg_default(b, p, value)?,
        "zones.auto_refill" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut b.auto_refill, v))
        }
        "teardrops.auto_update" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(!std::mem::replace(&mut b.teardrop_update_off, !v))
        }
        "sheet.size" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let next = ticad_model::sheet::Sheet::parse(&s).map_err(|e| bad(&e))?;
            let old = std::mem::replace(&mut b.sheet, next);
            Value::Str(old.format())
        }
        "board.extents" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let next = ticad_model::sheet::parse_extents(&s).map_err(|e| bad(&e))?;
            let old = std::mem::replace(&mut b.extents, next);
            Value::Str(ticad_model::sheet::format_extents(old))
        }
        p if stack_layer_setting(p).is_some() => {
            let name = stack_layer_setting(p).unwrap_or_default();
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            let layer = b.stack.layer_mut(name).ok_or_else(|| bad("no such stack layer"))?;
            if layer.slab.thickness_locked {
                return Err(bad("the layer's thickness is locked"));
            }
            Value::Length(std::mem::replace(&mut layer.slab.thickness, n))
        }
        _ => return Err(bad("unknown setting")),
    };
    Ok(Op::SetSetting { path: path.to_owned(), value: old })
}

/// Settings that touch no copper layers or copper-derived data (sheet, extents, mask/paste/tenting).
pub(crate) fn is_non_copper_setting(path: &str) -> bool {
    matches!(
        path,
        "sheet.size"
            | "sim.setup"
            | "board.extents"
            | "rules.pad_to_mask"
            | "rules.min_mask_web"
            | "rules.mask_to_copper_clearance"
            | "rules.pad_to_paste"
            | "rules.pad_to_paste_ratio"
            | "rules.tent_vias_front"
            | "rules.tent_vias_back"
            | "zones.auto_refill"
            | "teardrops.auto_update"
    )
}

/// The stack layer named by a `stack.<name>.thickness` setting path (the main slab's thickness).
fn stack_layer_setting(path: &str) -> Option<&str> {
    path.strip_prefix("stack.")?.strip_suffix(".thickness").filter(|n| !n.is_empty())
}

fn apply_tg_default(b: &mut Board, path: &str, value: Value) -> Result<Value, OpError> {
    let bad = |msg: &str| OpError(format!("set {path}: {msg}"));
    let d = &mut b.text_graphic_defaults;
    if path == "defaults.courtyard.line_width" {
        let Value::Length(n) = value else { return Err(bad("expected a length")) };
        return Ok(Value::Length(std::mem::replace(&mut d.courtyard_line_width, n)));
    }
    if path == "defaults.board_outline.line_width" {
        let Value::Length(n) = value else { return Err(bad("expected a length")) };
        return Ok(Value::Length(std::mem::replace(&mut d.board_outline_line_width, n)));
    }
    let rest = path.strip_prefix("defaults.").ok_or_else(|| bad("unknown setting"))?;
    let (cls_name, field) = rest.split_once('.').ok_or_else(|| bad("unknown setting"))?;
    let cls = match cls_name {
        "copper" => &mut d.copper,
        "silk" => &mut d.silk,
        "fab" => &mut d.fab,
        "other" => &mut d.other,
        _ => return Err(bad("unknown layer class")),
    };
    Ok(match field {
        "line_width" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            Value::Length(std::mem::replace(&mut cls.line_width, n))
        }
        "text_size" => {
            let Value::Size(h, w) = value else { return Err(bad("expected a size")) };
            let old = std::mem::replace(&mut cls.text_size, (h, w));
            Value::Size(old.0, old.1)
        }
        "text_thickness" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            Value::Length(std::mem::replace(&mut cls.text_thickness, n))
        }
        "italic" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut cls.italic, v))
        }
        "keep_upright" => {
            let Value::Bool(v) = value else { return Err(bad("expected true or false")) };
            Value::Bool(std::mem::replace(&mut cls.keep_upright, v))
        }
        _ => return Err(bad("unknown setting")),
    })
}

fn apply_zone_default(b: &mut Board, path: &str, value: Value) -> Result<Value, OpError> {
    use ticad_model::defaults::{zone_connection_from_name, zone_connection_name, ZoneFillMode};
    use ticad_model::numeric::UDEG_PER_DEG;
    let bad = |msg: &str| OpError(format!("set {path}: {msg}"));
    let field = path.strip_prefix("defaults.zone.").ok_or_else(|| bad("unknown setting"))?;
    let d = &mut b.zone_defaults;
    Ok(match field {
        "clearance" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n < 0 {
                return Err(bad("clearance must be non-negative"));
            }
            Value::Length(std::mem::replace(&mut d.clearance, n))
        }
        "min_width" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n <= 0 {
                return Err(bad("min_width must be positive"));
            }
            Value::Length(std::mem::replace(&mut d.min_width, n))
        }
        "pad_connection" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let next = zone_connection_from_name(&s).ok_or_else(|| bad("expected thermal, solid, none, or thru_hole_only"))?;
            let old = std::mem::replace(&mut d.pad_connection, next);
            Value::Str(zone_connection_name(old).into())
        }
        "thermal_gap" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n < 0 {
                return Err(bad("thermal_gap must be non-negative"));
            }
            Value::Length(std::mem::replace(&mut d.thermal_gap, n))
        }
        "thermal_bridge_width" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n <= 0 {
                return Err(bad("thermal_bridge_width must be positive"));
            }
            Value::Length(std::mem::replace(&mut d.thermal_bridge_width, n))
        }
        "fill_mode" => {
            let Value::Str(s) = value else { return Err(bad("expected text")) };
            let next = ZoneFillMode::from_name(&s).ok_or_else(|| bad("expected solid or hatch"))?;
            let old = std::mem::replace(&mut d.fill_mode, next);
            Value::Str(old.name().into())
        }
        "hatch_width" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n <= 0 {
                return Err(bad("hatch_width must be positive"));
            }
            Value::Length(std::mem::replace(&mut d.hatch_width, n))
        }
        "hatch_gap" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            if n <= 0 {
                return Err(bad("hatch_gap must be positive"));
            }
            Value::Length(std::mem::replace(&mut d.hatch_gap, n))
        }
        "hatch_orientation" => {
            let Value::Angle(deg) = value else { return Err(bad("expected an angle")) };
            let next = (deg * UDEG_PER_DEG as f64).round() as i64;
            let old = std::mem::replace(&mut d.hatch_orientation, next);
            Value::Angle(old as f64 / UDEG_PER_DEG as f64)
        }
        "hatch_offset" => {
            let Value::Point(pt) = value else { return Err(bad("expected a point")) };
            let old = std::mem::replace(&mut d.hatch_offset, (pt.x, pt.y));
            Value::Point(Point::new(old.0, old.1))
        }
        _ => return Err(bad("unknown setting")),
    })
}

pub fn norm_angle(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    let r = if r > 180.0 { r - 360.0 } else { r };
    // Clean float noise.
    (r * 1e6).round() / 1e6
}

fn transform_graphic(g: &mut Graphic, xf: &impl Fn(Point) -> Point, delta: f64) {
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            *a = xf(*a);
            *b = xf(*b);
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            if delta.rem_euclid(90.0) == 0.0 {
                *a = xf(*a);
                *b = xf(*b);
            } else {
                let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
                g.geom = GraphicGeom::Poly(c.into_iter().map(xf).collect());
            }
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            *start = xf(*start);
            *mid = xf(*mid);
            *end = xf(*end);
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = xf(*center),
        GraphicGeom::Poly(pts) => {
            for p in pts {
                *p = xf(*p);
            }
        }
        GraphicGeom::Text { item, .. } => {
            item.at = xf(item.at);
            item.angle = norm_angle(item.angle + delta);
        }
    }
}

/// Flip a footprint in place about its origin using `axis` and `pairs`, matching `Op::FlipFootprint`.
pub fn flip_footprint_in_place(f: &mut Footprint, axis: FlipAxis, pairs: &LayerPairs) {
    let xf = FlipXf { axis, origin: f.pos, pairs: pairs.clone() };
    for p in &mut f.pads {
        p.pos = xf.point(p.pos);
        p.angle = axis.angle(p.angle);
        p.layers = xf.layers(p.layers);
        xf.shape(&mut p.shape);
        if let Some(d) = &mut p.drill {
            d.offset = flip_local(d.offset);
        }
        for (l, shape) in &mut p.padstack.layers {
            *l = xf.layer(*l);
            xf.shape(&mut shape.shape);
        }
        for (l, extra) in &mut p.padstack.extra {
            *l = xf.layer(*l);
            for s in [&mut extra.anti_pad, &mut extra.thermal, &mut extra.keepout].into_iter().flatten() {
                xf.shape(&mut s.shape);
            }
        }
        p.padstack.map_sizing_layers(|d| d.on_layer(|l| xf.layer(l)));
        p.unused.zone_connections = xf.layers(p.unused.zone_connections);
        // A counterbore or countersink moves to the other face with its pad, as in KiCad.
        for m in &mut p.padstack.post_machining {
            m.face = match m.face {
                Face::Top => Face::Bottom,
                Face::Bottom => Face::Top,
            };
        }
    }
    for g in &mut f.graphics {
        xf.graphic(g);
    }
    for l in &mut f.private_layers {
        *l = xf.layer(*l);
    }
    for fl in &mut f.fields {
        // A field's angle is written as an absolute board angle and flipped with the text
        // rule (see `FlipAxis::text_angle`); the mirror flag only changes on a paired layer.
        let paired = xf.paired(fl.layer);
        fl.layer = xf.layer(fl.layer);
        fl.position = flip_local(fl.position);
        fl.style.angle = axis.text_angle(fl.style.angle);
        if paired {
            fl.style.mirror = !fl.style.mirror;
        }
    }
    f.layer = xf.layer(f.layer);
    f.angle = axis.angle(f.angle);
}

/// Move and rotate a footprint in place from its current `(pos, angle)` to `(pos, angle)`,
/// transforming its pads, graphics, and absolute field angles to match `Op::PlaceFootprint`.
pub fn place_footprint_in_place(f: &mut Footprint, pos: Point, angle: f64) {
    let (old_pos, old_angle) = (f.pos, f.angle);
    let delta = angle - old_angle;
    let xf = |p: Point| (p - old_pos).rotated(delta) + pos;
    for p in &mut f.pads {
        p.pos = xf(p.pos);
        p.angle = norm_angle(p.angle + delta);
        if let PadShape::Custom { prims, .. } = &mut p.shape {
            for g in prims {
                transform_graphic(g, &xf, delta);
            }
        }
    }
    for g in f.graphics.iter_mut() {
        transform_graphic(g, &xf, delta);
    }
    for fl in &mut f.fields {
        fl.style.angle = norm_angle(fl.style.angle + delta);
    }
    f.pos = pos;
    f.angle = norm_angle(angle);
}
