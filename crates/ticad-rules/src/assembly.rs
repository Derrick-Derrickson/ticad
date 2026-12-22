//! The assembly spacing matrix (REQ_RUL_055, ARCH_RULE_001, ARCH_DRC_005): the minimum body-to-body
//! spacing of two components by package class pair, board side and relative orientation.
//!
//! The matrix is a rule of kind `assembly_spacing`; each cell is one word of its `(allowed ...)`
//! list, so the rule is ordinary text in the rule file and round-trips through `write_rules`:
//!
//! ```text
//! (rule "dfa"
//!   (condition "A.Reference != 'X1'")
//!   (constraint assembly_spacing
//!     (allowed chip,chip,top,side_to_side,0.25mm
//!              chip,chip,top,end_to_end,0.5mm
//!              chip,chip,any,any,0.3mm
//!              *,connector,any,any,2mm)))
//! ```
//!
//! A cell is `CLASS_A,CLASS_B,SIDE,ORIENTATION,SPACING`:
//!
//! * a class is a component class of the footprint (`Footprint::component_class`, selected in
//!   scopes by `A.ComponentClass`) or `*` for any footprint, the package class of the matrix. The
//!   pair is unordered: a cell for (`chip`, `connector`) also covers (`connector`, `chip`).
//! * `SIDE` is `top`, `bottom` or `any`: the board side both components are on. Components on
//!   opposite sides are not compared.
//! * `ORIENTATION` is `side_to_side`, `end_to_end`, `side_to_end` or `any`.
//! * `SPACING` is a length (`0.3mm`, `12mil`): the least gap between the two bodies.
//!
//! Among all the cells of all enabled rules that fit a pair, the last one wins (later rules and
//! later cells override earlier ones); a winning rule of severity `ignore` lifts the check. A
//! rule's `condition`, if any, must hold for both components of the pair, each as side A of the
//! scope (so a rule area or a reference pattern limits the matrix to a region of the board).
//!
//! ## Orientation
//!
//! Each component has a long axis (see [`crate::assembly::Orientation::classify`]; the drc crate
//! finds it from the principal axis of the component's courtyard; a component that is not
//! elongated has none). The direction of a pair is the line from the centre of one body to the
//! centre of the other. A component presents its **end** to the other when the angle between its
//! long axis and that direction is below 45 degrees, and its **side** otherwise; a component with
//! no long axis always presents its side. Exactly 45 degrees (to 0.001 degree) is a side. Two
//! sides facing each other are `side_to_side`, two ends `end_to_end`, one of each `side_to_end`.

use crate::compclass::Side;
use crate::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
use crate::resolver::Resolver;
use crate::scope::{Ctx, Expr, Subject};
use ticad_geom::ItemRef;
use ticad_model::*;

/// The angle in degrees below which a component presents its end (see the module doc).
pub const END_LIMIT_DEG: f64 = 45.0;
/// Tolerance of the 45 degree comparison, in degrees: an angle within it of the limit is a side.
pub const ANGLE_EPS_DEG: f64 = 0.001;

/// How two neighbouring components face each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Orientation {
    SideToSide,
    EndToEnd,
    SideToEnd,
}

impl Orientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Orientation::SideToSide => "side_to_side",
            Orientation::EndToEnd => "end_to_end",
            Orientation::SideToEnd => "side_to_end",
        }
    }

    fn from_word(w: &str) -> Option<Orientation> {
        match w {
            "side_to_side" => Some(Orientation::SideToSide),
            "end_to_end" => Some(Orientation::EndToEnd),
            "side_to_end" => Some(Orientation::SideToEnd),
            _ => None,
        }
    }

    /// Whether a component whose long axis lies along `axis` degrees (a line: the direction and
    /// its opposite are the same; `None` for a component with no long axis) presents its end to a
    /// neighbour in direction `dir` degrees.
    pub fn faces_end(axis: Option<f64>, dir: f64) -> bool {
        let Some(axis) = axis else { return false };
        let d = (axis - dir).rem_euclid(180.0);
        d.min(180.0 - d) < END_LIMIT_DEG - ANGLE_EPS_DEG
    }

    /// The orientation of a pair whose bodies lie in direction `dir` degrees from one another
    /// (either way round) and whose long axes lie along `axis_a` and `axis_b` degrees.
    pub fn classify(axis_a: Option<f64>, axis_b: Option<f64>, dir: f64) -> Orientation {
        match (Orientation::faces_end(axis_a, dir), Orientation::faces_end(axis_b, dir)) {
            (false, false) => Orientation::SideToSide,
            (true, true) => Orientation::EndToEnd,
            _ => Orientation::SideToEnd,
        }
    }
}

/// One cell of the matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Package class of one component; `*` for any.
    pub class_a: String,
    /// Package class of the other component; `*` for any.
    pub class_b: String,
    /// The board side of both; `None` for either.
    pub side: Option<Side>,
    /// The orientation of the pair; `None` for any.
    pub orientation: Option<Orientation>,
    /// The least gap between the two bodies.
    pub min: Nm,
}

impl Entry {
    /// Reads one cell from its word (see the module doc); the error says what is wrong.
    pub fn parse(word: &str) -> Result<Entry, String> {
        let bad = |why: &str| format!("assembly spacing cell {word:?}: {why}");
        let parts: Vec<&str> = word.split(',').collect();
        let [a, b, side, orient, len] = parts[..] else {
            return Err(bad("expected CLASS_A,CLASS_B,SIDE,ORIENTATION,SPACING"));
        };
        if a.is_empty() || b.is_empty() {
            return Err(bad("a class is empty"));
        }
        let side = match side {
            "any" => None,
            "top" => Some(Side::Top),
            "bottom" => Some(Side::Bottom),
            _ => return Err(bad("side is not top, bottom or any")),
        };
        let orientation = match orient {
            "any" => None,
            o => Some(Orientation::from_word(o).ok_or_else(|| bad("orientation is not side_to_side, end_to_end, side_to_end or any"))?),
        };
        let min = crate::file::parse_len(len).filter(|&n| n >= 0).ok_or_else(|| bad("spacing is not a length"))?;
        Ok(Entry { class_a: a.to_owned(), class_b: b.to_owned(), side, orientation, min })
    }

    /// The word that reads back as this cell.
    pub fn word(&self) -> String {
        let side = match self.side {
            None => "any",
            Some(Side::Top) => "top",
            Some(Side::Bottom) => "bottom",
        };
        let orient = self.orientation.map_or("any", Orientation::as_str);
        format!("{},{},{side},{orient},{}", self.class_a, self.class_b, crate::file::mm_text(self.min))
    }

    fn fits(&self, classes_a: &[String], classes_b: &[String], side: Side, orientation: Orientation) -> bool {
        let in_class = |want: &str, classes: &[String]| want == "*" || classes.iter().any(|c| c == want);
        self.side.is_none_or(|s| s == side)
            && self.orientation.is_none_or(|o| o == orientation)
            && ((in_class(&self.class_a, classes_a) && in_class(&self.class_b, classes_b))
                || (in_class(&self.class_a, classes_b) && in_class(&self.class_b, classes_a)))
    }
}

/// An `assembly_spacing` rule as a rule of the rule set: the cells are its `choices`.
pub fn rule(name: &str, entries: &[Entry]) -> Rule {
    Rule {
        name: name.to_owned(),
        kind: RuleKind::AssemblySpacing,
        condition: None,
        values: LayerValues(vec![(LayerSel::Any, MinOptMax::default())]),
        choices: entries.iter().map(Entry::word).collect(),
        message: None,
        severity: Severity::Error,
        enabled: true,
        priority: 0,
    }
}

/// The matrix of one rule.
#[derive(Clone, Debug, PartialEq)]
pub struct MatrixRule {
    pub name: String,
    pub severity: Severity,
    /// Must hold for both components of a pair for the rule to apply to it.
    pub condition: Option<Expr>,
    pub entries: Vec<Entry>,
}

/// The spacing a pair must keep, and the rule that says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Required {
    pub min: Nm,
    pub rule: String,
    pub severity: Severity,
}

/// The assembly spacing matrix of a board: every enabled `assembly_spacing` rule, in rule order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssemblyMatrix {
    pub rules: Vec<MatrixRule>,
}

impl AssemblyMatrix {
    /// The matrix of the rules of `rs`. A cell that does not read is left out (the rule file
    /// reader drops it and says why).
    pub fn from_rules(rs: &RuleSet) -> AssemblyMatrix {
        let rules = rs
            .iter()
            .filter(|r| r.enabled && r.kind == RuleKind::AssemblySpacing)
            .map(|r| MatrixRule {
                name: r.name.clone(),
                severity: r.severity,
                condition: r.condition.clone(),
                entries: r.choices.iter().filter_map(|w| Entry::parse(w).ok()).collect(),
            })
            .filter(|m| !m.entries.is_empty())
            .collect();
        AssemblyMatrix { rules }
    }

    /// The matrix of the custom rules of `b`.
    pub fn from_board(b: &Board) -> AssemblyMatrix {
        if !b.custom_rules.contains("assembly_spacing") {
            return AssemblyMatrix::default();
        }
        AssemblyMatrix::from_rules(&Resolver::new(b).custom)
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The largest spacing any cell asks for: no pair farther apart than this can violate the
    /// matrix, so it bounds the neighbourhood a query visits.
    pub fn reach(&self) -> Nm {
        self.rules.iter().flat_map(|r| &r.entries).map(|e| e.min).max().unwrap_or(0)
    }

    /// The spacing footprints `fa` and `fb` (indices into `b.footprints`) must keep when they are
    /// on `side` and face each other as `orientation`, or `None` when no cell fits. The last
    /// fitting cell of the last applicable rule wins.
    pub fn required(&self, b: &Board, fa: u32, fb: u32, side: Side, orientation: Orientation) -> Option<Required> {
        let (a, c) = (b.footprints.nth(fa as usize)?, b.footprints.nth(fb as usize)?);
        let mut winner = None;
        for r in &self.rules {
            let Some(e) = r.entries.iter().rev().find(|e| e.fits(&a.component_class, &c.component_class, side, orientation)) else {
                continue;
            };
            if r.condition.as_ref().is_none_or(|x| holds(b, fa, x) && holds(b, fb, x)) {
                winner = Some(Required { min: e.min, rule: r.name.clone(), severity: r.severity });
            }
        }
        winner
    }
}

/// The board side of a footprint layer.
pub fn side_of(layer: LayerId) -> Side {
    if layer == LayerId::B_CU {
        Side::Bottom
    } else {
        Side::Top
    }
}

/// Whether `cond` holds for footprint `fp` as side A: the subject is its first pad, or the
/// footprint itself when it has none (as for the placement limits).
fn holds(b: &Board, fp: u32, cond: &Expr) -> bool {
    let Some(f) = b.footprints.nth(fp as usize) else { return false };
    let (item, net) = match f.pads.first() {
        Some(pad) => (ItemRef::Pad { fp, pad: 0 }, pad.net),
        None => (ItemRef::FpGraphic { fp, idx: 0 }, NetId::NONE),
    };
    let ctx = Ctx { b, a: Subject { item, net, prims: &[] }, bb: None, layer: None, cache: None, maybe: None };
    ctx.matches(cond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_read_and_write_back() {
        let e = Entry::parse("chip,connector,top,end_to_end,0.5mm").unwrap();
        assert_eq!(e.min, 500_000);
        assert_eq!(e.side, Some(Side::Top));
        assert_eq!(e.orientation, Some(Orientation::EndToEnd));
        assert_eq!(Entry::parse(&e.word()).unwrap(), e);
        let any = Entry::parse("*,*,any,any,12mil").unwrap();
        assert_eq!(any.min, 304_800);
        assert!(Entry::parse("a,b,left,any,1mm").is_err());
        assert!(Entry::parse("a,b,top,diagonal,1mm").is_err());
        assert!(Entry::parse("a,b,top,any,wide").is_err());
        assert!(Entry::parse("a,b,top,any,-1mm").is_err());
        assert!(Entry::parse("a,top,any,1mm").is_err());
    }

    #[test]
    fn orientation_is_classified_from_the_long_axes_and_the_pair_direction() {
        let x = Some(0.0);
        // Both long along x: neighbours along x meet end to end, neighbours along y side to side.
        assert_eq!(Orientation::classify(x, x, 0.0), Orientation::EndToEnd);
        assert_eq!(Orientation::classify(x, x, 180.0), Orientation::EndToEnd);
        assert_eq!(Orientation::classify(x, x, 90.0), Orientation::SideToSide);
        assert_eq!(Orientation::classify(x, x, -90.0), Orientation::SideToSide);
        // One along x, one along y, neighbours along x: end of the first meets side of the second.
        assert_eq!(Orientation::classify(x, Some(90.0), 0.0), Orientation::SideToEnd);
        // A component with no long axis always presents its side.
        assert_eq!(Orientation::classify(None, None, 0.0), Orientation::SideToSide);
        assert_eq!(Orientation::classify(x, None, 0.0), Orientation::SideToEnd);
    }

    #[test]
    fn the_45_degree_direction_is_a_side() {
        let x = Some(0.0);
        assert_eq!(Orientation::classify(x, x, 45.0), Orientation::SideToSide);
        assert_eq!(Orientation::classify(x, x, 135.0), Orientation::SideToSide);
        assert_eq!(Orientation::classify(x, x, 44.0), Orientation::EndToEnd);
        assert_eq!(Orientation::classify(x, x, 46.0), Orientation::SideToSide);
        // A long axis at 45 degrees faces the diagonal with its end only when the angle is below 45.
        assert_eq!(Orientation::classify(Some(45.0), Some(45.0), 45.0), Orientation::EndToEnd);
        assert_eq!(Orientation::classify(Some(45.0), Some(45.0), 0.0), Orientation::SideToSide);
        assert_eq!(Orientation::classify(Some(45.0), Some(45.0), 90.0), Orientation::SideToSide);
    }

    #[test]
    fn rule_reads_from_the_file_and_bad_cells_drop_the_constraint() {
        let rs = RuleSet::parse(
            "(version 1)\n(rule \"dfa\"\n\t(constraint assembly_spacing (allowed chip,chip,top,side_to_side,0.25mm *,*,any,any,1mm)))\n\
             (rule \"bad\"\n\t(constraint assembly_spacing (allowed chip,chip,sideways,any,1mm)))\n",
        );
        assert_eq!(rs.len(), 1);
        let m = AssemblyMatrix::from_rules(&rs);
        assert_eq!(m.rules.len(), 1);
        assert_eq!(m.rules[0].entries.len(), 2);
        assert_eq!(m.reach(), 1_000_000);
    }
}
