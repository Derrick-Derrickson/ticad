//! The default clearance table by object-type pair (REQ_RUL_031, ARCH_RULE_001).
//!
//! The table is symmetric: one cell per unordered pair of object types. An unset cell means
//! "no pair value": the resolver then uses the board clearance (or the netclass value) as before.
//! An empty table changes nothing, so KiCad parity holds when no cell is set.

use std::fmt;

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

    /// The name used in the table's text form.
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

/// The object type of an indexed item, or `None` for items the table does not key (footprint
/// graphics that are not on the outline, and items that do not exist on this board).
pub fn object_type(b: &Board, it: ItemRef) -> Option<ObjectType> {
    match it {
        ItemRef::Track(_) => Some(ObjectType::Track),
        ItemRef::Via(_) => Some(ObjectType::Via),
        ItemRef::Pad { fp, pad } => {
            let p = b.footprints.get(fp as usize)?.pads.get(pad as usize)?;
            let through = p.drill.is_some() && matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole);
            Some(if through { ObjectType::ThPad } else { ObjectType::SmdPad })
        }
        ItemRef::ZoneFill { .. } => Some(ObjectType::Zone),
        ItemRef::Graphic(i) => {
            let g = b.graphics.get(i as usize)?;
            (g.layer == LayerId::EDGE_CUTS).then_some(ObjectType::BoardOutline)
        }
        ItemRef::FpGraphic { fp, idx } => {
            let g = b.footprints.get(fp as usize)?.graphics.get(idx as usize)?;
            (g.layer == LayerId::EDGE_CUTS).then_some(ObjectType::BoardOutline)
        }
        ItemRef::Text(_) => Some(ObjectType::Text),
    }
}

/// Clearance per unordered pair of object types. Cells are stored symmetrically.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairTable {
    cells: [[Option<Nm>; 8]; 8],
}

impl PairTable {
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

    /// The table as text: one line `<type> <type> <nanometres>` per set unordered pair, in
    /// type order. `parse` reads it back to an equal table.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (i, a) in ObjectType::ALL.iter().enumerate() {
            for b in &ObjectType::ALL[i..] {
                if let Some(v) = self.get(*a, *b) {
                    out.push_str(&format!("{} {} {}\n", a.as_str(), b.as_str(), v));
                }
            }
        }
        out
    }

    /// Reads the text form. Blank lines and lines starting with `#` are ignored.
    pub fn parse(src: &str) -> Result<PairTable, PairError> {
        let mut t = PairTable::default();
        for (n, line) in src.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |reason: &str| PairError { line: n + 1, reason: reason.to_owned() };
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() != 3 {
                return Err(err("expected `<type> <type> <nanometres>`"));
            }
            let a = ObjectType::parse(f[0]).ok_or_else(|| err("unknown object type"))?;
            let b = ObjectType::parse(f[1]).ok_or_else(|| err("unknown object type"))?;
            let v: Nm = f[2].parse().map_err(|_| err("clearance is not an integer"))?;
            t.set(a, b, Some(v));
        }
        Ok(t)
    }
}

/// A line of the table text that does not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairError {
    pub line: usize,
    pub reason: String,
}

impl fmt::Display for PairError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "clearance table line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for PairError {}
