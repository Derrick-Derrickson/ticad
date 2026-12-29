//! How each placed footprint is associated with its library source and its netlist symbol
//! (T3.157, `ARCH_LIB_005`, `REQ_LIB_111`, `REQ_RUL_187`).
//!
//! The library side is [`crate::compare`]'s result; the netlist side is the components of the
//! last imported netlist, matched to footprints as netlist import matches them. Both are given by
//! the caller: this module reads no file.

use std::collections::{BTreeMap, BTreeSet};

use ticad_model::Board;

use crate::compare::FootprintStatus;

/// The report's columns.
pub const COLUMNS: [&str; 7] =
    ["reference", "library item", "library", "symbol path", "netlist footprint", "netlist", "match"];

/// One component of a netlist, as far as the association needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetlistComponent {
    pub reference: String,
    pub symbol_path: String,
    /// The footprint the netlist asks for; empty if it gives none.
    pub footprint: String,
}

/// The netlist the board is held against.
#[derive(Clone, Copy, Debug)]
pub enum NetlistSource<'a> {
    /// No netlist is stored.
    None,
    /// One is stored and cannot be read.
    Unreadable,
    Read(&'a [NetlistComponent]),
}

/// Whether the footprint's library identifier resolves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryState {
    Found,
    NotFound,
    Unreadable,
    NoLibraryId,
}

impl LibraryState {
    pub fn label(self) -> &'static str {
        match self {
            LibraryState::Found => "found",
            LibraryState::NotFound => "not found",
            LibraryState::Unreadable => "unreadable",
            LibraryState::NoLibraryId => "no library id",
        }
    }
}

/// How the footprint stands against its netlist symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetlistState {
    Agrees,
    /// The netlist asks for another footprint.
    Differs,
    /// The netlist has the component and names no footprint for it.
    NoFootprint,
    NotInNetlist,
    /// Not in the netlist, and marked as having no symbol.
    BoardOnly,
    NoNetlist,
    NetlistUnreadable,
}

impl NetlistState {
    pub fn label(self) -> &'static str {
        match self {
            NetlistState::Agrees => "agrees",
            NetlistState::Differs => "differs",
            NetlistState::NoFootprint => "no footprint given",
            NetlistState::NotInNetlist => "not in netlist",
            NetlistState::BoardOnly => "board only",
            NetlistState::NoNetlist => "no netlist",
            NetlistState::NetlistUnreadable => "netlist unreadable",
        }
    }
}

/// Whether the footprint matches its library item by [`crate::compare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchState {
    Same,
    /// The number of differences `lib.compare` lists.
    Differs(usize),
    /// There is no library item to compare with.
    NotCompared,
}

impl MatchState {
    pub fn label(self) -> String {
        match self {
            MatchState::Same => "same".to_owned(),
            MatchState::Differs(n) => format!("differs ({n})"),
            MatchState::NotCompared => "not compared".to_owned(),
        }
    }
}

/// One placed footprint's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Association {
    pub reference: String,
    pub uuid: String,
    pub lib_id: String,
    pub library: LibraryState,
    /// The footprint's link to its schematic symbol; empty if it has none.
    pub symbol_path: String,
    /// The footprint the netlist asks for; empty if it asks for none.
    pub netlist_footprint: String,
    pub netlist: NetlistState,
    pub matched: MatchState,
}

impl Association {
    /// The row's cells, in the order of [`COLUMNS`].
    pub fn cells(&self) -> Vec<String> {
        vec![
            self.reference.clone(),
            self.lib_id.clone(),
            self.library.label().to_owned(),
            self.symbol_path.clone(),
            self.netlist_footprint.clone(),
            self.netlist.label().to_owned(),
            self.matched.label(),
        ]
    }
}

/// The footprint (by index) of each component given as (reference, symbol path): the persistent
/// symbol path first when `by_symbol_path`, then the reference, each footprint taken once.
pub fn match_components<'a>(
    board: &Board,
    components: impl Iterator<Item = (&'a str, &'a str)>,
    by_symbol_path: bool,
) -> Vec<Option<usize>> {
    let components: Vec<(&str, &str)> = components.collect();
    let mut by_path: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_ref: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, f) in board.footprints.iter().enumerate() {
        if !f.symbol_path().is_empty() {
            by_path.entry(f.symbol_path()).or_insert(index);
        }
        if !f.reference.is_empty() {
            by_ref.entry(f.reference.as_str()).or_insert(index);
        }
    }
    let mut matched: Vec<Option<usize>> = vec![None; components.len()];
    let mut used: BTreeSet<usize> = BTreeSet::new();
    if by_symbol_path {
        for (slot, (_, path)) in matched.iter_mut().zip(&components) {
            if !path.is_empty()
                && let Some(&index) = by_path.get(path)
                && used.insert(index)
            {
                *slot = Some(index);
            }
        }
    }
    for (slot, (reference, _)) in matched.iter_mut().zip(&components) {
        if slot.is_none()
            && let Some(&index) = by_ref.get(reference)
            && used.insert(index)
        {
            *slot = Some(index);
        }
    }
    matched
}

/// Whether a footprint from `board_lib_id` is what a netlist asking for `netlist_footprint`
/// wants: the identifier itself, or the same item name under a library.
pub fn netlist_footprint_agrees(board_lib_id: &str, netlist_footprint: &str) -> bool {
    if netlist_footprint.is_empty() || netlist_footprint == board_lib_id {
        return true;
    }
    let short = netlist_footprint.rsplit(':').next().unwrap_or("");
    board_lib_id.ends_with(&format!(":{short}"))
}

/// One row for each footprint of `statuses`, ordered by reference (numbers as numbers) and then
/// uuid, whatever order the board has them in.
pub fn associations(
    board: &Board,
    statuses: &[(usize, FootprintStatus)],
    netlist: NetlistSource,
) -> Vec<Association> {
    let components: &[NetlistComponent] = match netlist {
        NetlistSource::Read(c) => c,
        NetlistSource::None | NetlistSource::Unreadable => &[],
    };
    let matched = match_components(
        board,
        components.iter().map(|c| (c.reference.as_str(), c.symbol_path.as_str())),
        true,
    );
    let component_of: BTreeMap<usize, &NetlistComponent> =
        matched.iter().zip(components).filter_map(|(index, c)| index.map(|i| (i, c))).collect();
    let footprints: Vec<_> = board.footprints.iter().collect();

    let mut rows: Vec<Association> = statuses
        .iter()
        .filter_map(|(index, status)| {
            let f = footprints.get(*index)?;
            let component = component_of.get(index).copied();
            let state = match (netlist, component) {
                (NetlistSource::None, _) => NetlistState::NoNetlist,
                (NetlistSource::Unreadable, _) => NetlistState::NetlistUnreadable,
                (_, None) if f.is_board_only() => NetlistState::BoardOnly,
                (_, None) => NetlistState::NotInNetlist,
                (_, Some(c)) if c.footprint.is_empty() => NetlistState::NoFootprint,
                (_, Some(c)) if netlist_footprint_agrees(&f.lib_id, &c.footprint) => NetlistState::Agrees,
                (_, Some(_)) => NetlistState::Differs,
            };
            let (library, matched) = match status {
                FootprintStatus::Unlinked => (LibraryState::NoLibraryId, MatchState::NotCompared),
                FootprintStatus::Same => (LibraryState::Found, MatchState::Same),
                FootprintStatus::Differs(d) => (LibraryState::Found, MatchState::Differs(d.len())),
                FootprintStatus::Missing => (LibraryState::NotFound, MatchState::NotCompared),
                FootprintStatus::Unreadable(_) => (LibraryState::Unreadable, MatchState::NotCompared),
            };
            Some(Association {
                reference: f.reference.clone(),
                uuid: f.uuid.clone(),
                lib_id: f.lib_id.clone(),
                library,
                symbol_path: f.symbol_path().to_owned(),
                netlist_footprint: component.map(|c| c.footprint.clone()).unwrap_or_default(),
                netlist: state,
                matched,
            })
        })
        .collect();
    rows.sort_by_cached_key(|r| (reference_key(&r.reference), r.reference.clone(), r.uuid.clone()));
    rows
}

/// A reference as runs of text and the number after each, so that `R2` sorts before `R10`.
fn reference_key(reference: &str) -> Vec<(String, u128)> {
    let mut key = Vec::new();
    let mut rest = reference;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let (text, after) = rest.split_at(digits);
        let end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
        let (number, tail) = after.split_at(end);
        // Text alone sorts before the same text with a number; an absurdly long number sorts last.
        let number = if number.is_empty() { 0 } else { number.parse::<u128>().map_or(u128::MAX, |n| n.saturating_add(1)) };
        key.push((text.to_owned(), number));
        rest = tail;
    }
    key
}

/// The rows as the text of a reply: a summary line, `notes`, a header and at most `limit` rows.
pub fn report(rows: &[Association], notes: &[String], limit: usize) -> String {
    // One cell, whatever its text holds.
    let cell = |s: &str| s.replace(char::is_control, " ");
    let library = rows.iter().filter(|r| matches!(r.matched, MatchState::Differs(_))).count();
    let netlist = rows.iter().filter(|r| r.netlist == NetlistState::Differs).count();
    let unusable =
        rows.iter().filter(|r| matches!(r.library, LibraryState::NotFound | LibraryState::Unreadable)).count();
    let mut lines = vec![format!(
        "{} footprints: {library} differ from their library source, {netlist} differ from the netlist, {unusable} library items not found or unreadable",
        rows.len()
    )];
    lines.extend(notes.iter().map(|n| cell(n)));
    lines.push(COLUMNS.join("\t"));
    lines.extend(rows.iter().take(limit).map(|r| r.cells().iter().map(|c| cell(c)).collect::<Vec<_>>().join("\t")));
    if rows.len() > limit {
        lines.push(format!("{} more footprints; raise `limit` to list them", rows.len() - limit));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_order_numbers_as_numbers() {
        let mut v = vec!["R10", "R2", "R", "C1", "R2A", "#PWR1", "R02"];
        v.sort_by_key(|r| (reference_key(r), r.to_string()));
        assert_eq!(v, ["#PWR1", "C1", "R", "R02", "R2", "R2A", "R10"]);
    }

    #[test]
    fn netlist_footprint_agrees_by_identifier_or_item_name() {
        assert!(netlist_footprint_agrees("L:R_0603", "L:R_0603"));
        assert!(netlist_footprint_agrees("L:R_0603", "R_0603"));
        assert!(netlist_footprint_agrees("L:R_0603", ""));
        assert!(!netlist_footprint_agrees("L:R_0603", "L:R_0805"));
        assert!(!netlist_footprint_agrees("", "L:R_0603"));
    }
}
