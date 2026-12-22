//! Item kinds, item ids and the `Item` enum: one variant per kind of thing a board holds.

use crate::annot::{Barcode, Dimension, Leader, Table, TextItem};
use crate::area::Area;
use crate::board::{Board, Footprint, Graphic, Pad, Track, Via, Zone};
use crate::fab::FabNote;
use crate::group::{Generated, Group};
use crate::padshape::PadShapeDef;
use crate::padstack::Padstack;
use crate::region::BoardRegion;
use crate::stack::Stackup;
use crate::variant::Variant;
use crate::wire_bond::WireBond;

/// Every kind of item a board holds. One `Board` field (or, for pads, one footprint field) each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemKind {
    Track,
    Via,
    Pad,
    Footprint,
    Zone,
    Graphic,
    Stackup,
    Padstack,
    PadShape,
    Area,
    Variant,
    Group,
    Generated,
    FabNote,
    Region,
    Text,
    Dimension,
    Table,
    Barcode,
    Leader,
    WireBond,
}

impl ItemKind {
    pub const ALL: [ItemKind; 21] = [
        ItemKind::Track,
        ItemKind::Via,
        ItemKind::Pad,
        ItemKind::Footprint,
        ItemKind::Zone,
        ItemKind::Graphic,
        ItemKind::Stackup,
        ItemKind::Padstack,
        ItemKind::PadShape,
        ItemKind::Area,
        ItemKind::Variant,
        ItemKind::Group,
        ItemKind::Generated,
        ItemKind::FabNote,
        ItemKind::Region,
        ItemKind::Text,
        ItemKind::Dimension,
        ItemKind::Table,
        ItemKind::Barcode,
        ItemKind::Leader,
        ItemKind::WireBond,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ItemKind::Track => "track",
            ItemKind::Via => "via",
            ItemKind::Pad => "pad",
            ItemKind::Footprint => "footprint",
            ItemKind::Zone => "zone",
            ItemKind::Graphic => "graphic",
            ItemKind::Stackup => "stackup",
            ItemKind::Padstack => "padstack",
            ItemKind::PadShape => "pad_shape",
            ItemKind::Area => "area",
            ItemKind::Variant => "variant",
            ItemKind::Group => "group",
            ItemKind::Generated => "generated",
            ItemKind::FabNote => "fab_note",
            ItemKind::Region => "region",
            ItemKind::Text => "text",
            ItemKind::Dimension => "dimension",
            ItemKind::Table => "table",
            ItemKind::Barcode => "barcode",
            ItemKind::Leader => "leader",
            ItemKind::WireBond => "wire_bond",
        }
    }
}

/// Names one item of a board by kind and position in the kind's array. For pads `index` is the
/// footprint and `sub` the pad within it; for every other kind `sub` is 0. Limit: it cannot name
/// a footprint graphic (`ItemRef::FpGraphic`), so `Item::Graphic` is reachable only for
/// board-level graphics until a later task extends the id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId {
    pub kind: ItemKind,
    pub index: u32,
    pub sub: u32,
}

impl ItemId {
    pub fn new(kind: ItemKind, index: u32) -> ItemId {
        ItemId { kind, index, sub: 0 }
    }
    pub fn pad(footprint: u32, pad: u32) -> ItemId {
        ItemId { kind: ItemKind::Pad, index: footprint, sub: pad }
    }
}

/// An owned copy of one item of any kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Track(Track),
    Via(Via),
    Pad(Pad),
    Footprint(Footprint),
    Zone(Zone),
    Graphic(Graphic),
    Stackup(Stackup),
    Padstack(Padstack),
    PadShape(PadShapeDef),
    Area(Area),
    Variant(Variant),
    Group(Group),
    Generated(Generated),
    FabNote(FabNote),
    Region(BoardRegion),
    Text(TextItem),
    Dimension(Dimension),
    Table(Table),
    Barcode(Barcode),
    Leader(Leader),
    WireBond(WireBond),
}

impl Item {
    pub fn kind(&self) -> ItemKind {
        match self {
            Item::Track(_) => ItemKind::Track,
            Item::Via(_) => ItemKind::Via,
            Item::Pad(_) => ItemKind::Pad,
            Item::Footprint(_) => ItemKind::Footprint,
            Item::Zone(_) => ItemKind::Zone,
            Item::Graphic(_) => ItemKind::Graphic,
            Item::Stackup(_) => ItemKind::Stackup,
            Item::Padstack(_) => ItemKind::Padstack,
            Item::PadShape(_) => ItemKind::PadShape,
            Item::Area(_) => ItemKind::Area,
            Item::Variant(_) => ItemKind::Variant,
            Item::Group(_) => ItemKind::Group,
            Item::Generated(_) => ItemKind::Generated,
            Item::FabNote(_) => ItemKind::FabNote,
            Item::Region(_) => ItemKind::Region,
            Item::Text(_) => ItemKind::Text,
            Item::Dimension(_) => ItemKind::Dimension,
            Item::Table(_) => ItemKind::Table,
            Item::Barcode(_) => ItemKind::Barcode,
            Item::Leader(_) => ItemKind::Leader,
            Item::WireBond(_) => ItemKind::WireBond,
        }
    }

    pub fn uuid(&self) -> &str {
        match self {
            Item::Track(x) => &x.uuid,
            Item::Via(x) => &x.uuid,
            Item::Pad(x) => &x.uuid,
            Item::Footprint(x) => &x.uuid,
            Item::Zone(x) => &x.uuid,
            Item::Graphic(x) => &x.uuid,
            Item::Stackup(x) => &x.uuid,
            Item::Padstack(x) => &x.uuid,
            Item::PadShape(x) => &x.uuid,
            Item::Area(x) => &x.uuid,
            Item::Variant(x) => &x.uuid,
            Item::Group(x) => &x.uuid,
            Item::Generated(x) => &x.uuid,
            Item::FabNote(x) => &x.uuid,
            Item::Region(x) => &x.uuid,
            Item::Text(x) => &x.uuid,
            Item::Dimension(x) => &x.uuid,
            Item::Table(x) => &x.uuid,
            Item::Barcode(x) => &x.uuid,
            Item::Leader(x) => &x.uuid,
            Item::WireBond(x) => &x.uuid,
        }
    }
}

impl Board {
    /// Ids of every item of one kind, in storage order.
    pub fn item_ids(&self, kind: ItemKind) -> Vec<ItemId> {
        let n = |len: usize| (0..len as u32).map(move |i| ItemId::new(kind, i)).collect::<Vec<_>>();
        match kind {
            ItemKind::Track => n(self.tracks.len()),
            ItemKind::Via => n(self.vias.len()),
            ItemKind::Pad => self
                .footprints
                .iter()
                .enumerate()
                .flat_map(|(f, fp)| (0..fp.pads.len() as u32).map(move |p| ItemId::pad(f as u32, p)))
                .collect(),
            ItemKind::Footprint => n(self.footprints.len()),
            ItemKind::Zone => n(self.zones.len()),
            ItemKind::Graphic => n(self.graphics.len()),
            ItemKind::Stackup => n(self.stackups.len()),
            ItemKind::Padstack => n(self.padstacks.len()),
            ItemKind::PadShape => n(self.pad_shapes.len()),
            ItemKind::Area => n(self.areas.len()),
            ItemKind::Variant => n(self.variants.len()),
            ItemKind::Group => n(self.groups.len()),
            ItemKind::Generated => n(self.generated.len()),
            ItemKind::FabNote => n(self.fab_notes.len()),
            ItemKind::Region => n(self.regions.len()),
            ItemKind::Text => n(self.texts.len()),
            ItemKind::Dimension => n(self.dimensions.len()),
            ItemKind::Table => n(self.tables.len()),
            ItemKind::Barcode => n(self.barcodes.len()),
            ItemKind::Leader => n(self.leaders.len()),
            ItemKind::WireBond => n(self.wire_bonds.len()),
        }
    }

    /// A copy of the item an id names, or None if it is out of range.
    pub fn item(&self, id: ItemId) -> Option<Item> {
        let i = id.index as usize;
        Some(match id.kind {
            ItemKind::Track => Item::Track(self.tracks.nth(i)?.clone()),
            ItemKind::Via => Item::Via(self.vias.nth(i)?.clone()),
            ItemKind::Pad => Item::Pad(self.footprints.nth(i)?.pads.get(id.sub as usize)?.clone()),
            ItemKind::Footprint => Item::Footprint(self.footprints.nth(i)?.clone()),
            ItemKind::Zone => Item::Zone(self.zones.nth(i)?.clone()),
            ItemKind::Graphic => Item::Graphic(self.graphics.nth(i)?.clone()),
            ItemKind::Stackup => Item::Stackup(self.stackups.nth(i)?.clone()),
            ItemKind::Padstack => Item::Padstack(self.padstacks.nth(i)?.clone()),
            ItemKind::PadShape => Item::PadShape(self.pad_shapes.nth(i)?.clone()),
            ItemKind::Area => Item::Area(self.areas.nth(i)?.clone()),
            ItemKind::Variant => Item::Variant(self.variants.nth(i)?.clone()),
            ItemKind::Group => Item::Group(self.groups.nth(i)?.clone()),
            ItemKind::Generated => Item::Generated(self.generated.nth(i)?.clone()),
            ItemKind::FabNote => Item::FabNote(self.fab_notes.nth(i)?.clone()),
            ItemKind::Region => Item::Region(self.regions.nth(i)?.clone()),
            ItemKind::Text => Item::Text(self.texts.nth(i)?.clone()),
            ItemKind::Dimension => Item::Dimension(self.dimensions.nth(i)?.clone()),
            ItemKind::Table => Item::Table(self.tables.nth(i)?.clone()),
            ItemKind::Barcode => Item::Barcode(self.barcodes.nth(i)?.clone()),
            ItemKind::Leader => Item::Leader(self.leaders.nth(i)?.clone()),
            ItemKind::WireBond => Item::WireBond(self.wire_bonds.nth(i)?.clone()),
        })
    }
}
