//! The default clearance table by object-type pair (REQ_RUL_031, ARCH_RULE_001).
//!
//! The table is symmetric: one cell per unordered pair of object types. It is stored on the board
//! rules as `(type, type, clearance)` entries (read from the project file, see
//! `ticad_project::Settings::clearance_pairs`), and [`crate::Resolver::new`] builds it from there.
//! An unset cell means "no pair value": the resolver then uses the board default as before, so an
//! empty table is KiCad parity.

use ticad_geom::ItemRef;
use ticad_model::*;

/// The object types a clearance cell is keyed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectType {
    Track,
    SmdPad,
    ThPad,
    Via,
    Zone,
    Hole,
    Text,
    BoardOutline,
}

impl ObjectType {
    pub const ALL: [ObjectType; 8] = [
        ObjectType::Track,
        ObjectType::SmdPad,
        ObjectType::ThPad,
        ObjectType::Via,
        ObjectType::Zone,
        ObjectType::Hole,
        ObjectType::Text,
        ObjectType::BoardOutline,
    ];

    /// The name used in the project file.
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectType::Track => "track",
            ObjectType::SmdPad => "smd_pad",
            ObjectType::ThPad => "th_pad",
            ObjectType::Via => "via",
            ObjectType::Zone => "zone",
            ObjectType::Hole => "hole",
            ObjectType::Text => "text",
            ObjectType::BoardOutline => "board_outline",
        }
    }

    pub fn parse(s: &str) -> Option<ObjectType> {
        ObjectType::ALL.into_iter().find(|t| t.as_str() == s)
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The object type of an indexed item. A non-plated (NPTH) pad is a hole. Drilled portions of
/// vias and pads are typed by the caller as [`ObjectType::Hole`] (their index items carry
/// `hole_only`). `None` for items the table does not key (footprint graphics that are not on the
/// outline, and items that do not exist on this board).
pub fn object_type(b: &Board, it: ItemRef) -> Option<ObjectType> {
    match it {
        ItemRef::Track(_) => Some(ObjectType::Track),
        ItemRef::Via(_) => Some(ObjectType::Via),
        ItemRef::Pad { fp, pad } => {
            let p = b.footprints.nth(fp as usize)?.pads.get(pad as usize)?;
            Some(match (p.kind, p.drill.is_some()) {
                (PadKind::NpThruHole, _) => ObjectType::Hole,
                (PadKind::ThruHole, true) => ObjectType::ThPad,
                _ => ObjectType::SmdPad,
            })
        }
        ItemRef::ZoneFill { .. } => Some(ObjectType::Zone),
        ItemRef::Graphic(i) => {
            let g = b.graphics.nth(i as usize)?;
            (g.layer == LayerId::EDGE_CUTS).then_some(ObjectType::BoardOutline)
        }
        ItemRef::FpGraphic { fp, idx } => {
            let g = b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?;
            (g.layer == LayerId::EDGE_CUTS).then_some(ObjectType::BoardOutline)
        }
        ItemRef::Text(_) => Some(ObjectType::Text),
        // Barcodes are not keyed by the pair table (their clearance is the default).
        ItemRef::Barcode(_) | ItemRef::FpBarcode { .. } | ItemRef::Footprint(_) => None,
    }
}

/// Clearance per unordered pair of object types. Cells are stored symmetrically.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairTable {
    cells: [[Option<Nm>; 8]; 8],
}

impl PairTable {
    /// The table the board's rules define. Entries naming an unknown type are skipped (the
    /// project reader cannot know the type names, so it passes them through unchecked).
    pub fn from_board(b: &Board) -> PairTable {
        let mut t = PairTable::default();
        for (a, c, v) in &b.rules.clearance_pairs {
            if let (Some(a), Some(c)) = (ObjectType::parse(a), ObjectType::parse(c)) {
                t.set(a, c, Some(*v));
            }
        }
        t
    }

    /// True when no cell is set.
    pub fn is_empty(&self) -> bool {
        self.cells.iter().flatten().all(Option::is_none)
    }

    /// The clearance set for the pair `(a, b)`, in either order.
    pub fn get(&self, a: ObjectType, b: ObjectType) -> Option<Nm> {
        self.cells[a.index()][b.index()]
    }

    /// Sets (or with `None` unsets) the cell for the pair `(a, b)`, in both directions.
    pub fn set(&mut self, a: ObjectType, b: ObjectType, v: Option<Nm>) {
        self.cells[a.index()][b.index()] = v;
        self.cells[b.index()][a.index()] = v;
    }

    /// The largest value in the row of `a`; 0 when none is set. A sound bound for filters.
    pub fn max_for(&self, a: ObjectType) -> Nm {
        self.cells[a.index()].iter().flatten().copied().max().unwrap_or(0)
    }

    /// The largest value in the whole table; 0 when none is set.
    pub fn max_all(&self) -> Nm {
        self.cells.iter().flatten().flatten().copied().max().unwrap_or(0)
    }
}
