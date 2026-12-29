//! Saving a selection as a design block (REQ_BRD_171, REQ_LIB_183, REQ_LIB_187,
//! ARCH_PLACE_003): the selected items become a small board about an anchor, with nets under
//! block-local names, and a description of them. The library it goes into is
//! `ticad_lib::blocks`. The open board is only read.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use ticad_core::ops::apply;
use ticad_lib::blocks::{self, BlockInfo, DesignBlock};
use ticad_lib::{LibId, Library};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::units::{Point, Rect};
use ticad_sexpr::{FormatMode, Sexpr};

use super::matching::natural;
use crate::clipboard::{board_tree, subset};
use crate::transform::{item_bbox, move_one, translate_footprint};
use crate::{Engine, EngineError};

/// The board file version whose syntax the writers produce, whatever the source board's.
const BLOCK_VERSION: u32 = 20260206;

/// The parameters of `block.save`.
#[derive(Clone, Copy, Debug)]
pub struct BlockRequest<'a> {
    /// `library:name`.
    pub target: &'a str,
    /// The selected items, by UUID; a group stands for its members.
    pub items: &'a [String],
    /// The component to put at the origin, by reference or UUID; empty for the block's present
    /// anchor, else the first component by reference.
    pub anchor: &'a str,
    /// `None` keeps the description of the block that is updated.
    pub description: Option<&'a str>,
    pub keywords: Option<&'a str>,
}

fn error(text: impl Into<String>) -> EngineError {
    EngineError(text.into())
}

/// The selected items with every group's members, and no pads: a block holds whole components.
fn expand(b: &Board, items: &[String]) -> Result<Vec<String>, EngineError> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let mut stack: Vec<&str> = items.iter().rev().map(String::as_str).collect();
    while let Some(uuid) = stack.pop() {
        if !seen.insert(uuid) {
            continue;
        }
        if let Some(f) = b.footprints.iter().find(|f| f.pads.iter().any(|p| p.uuid == uuid)) {
            return Err(error(format!("a design block holds whole components: select the component {}, not its pad", f.reference)));
        }
        if let Some(g) = b.groups.iter().find(|g| g.uuid == uuid) {
            stack.extend(g.members.iter().rev().map(String::as_str));
        }
        out.push(uuid.to_owned());
    }
    Ok(out)
}

/// The items of `sub` that have a position, footprints first.
fn placed(sub: &Board) -> Vec<(ItemKind, String)> {
    let mut out: Vec<(ItemKind, String)> = Vec::new();
    out.extend(sub.footprints.iter().map(|x| (ItemKind::Footprint, x.uuid.clone())));
    out.extend(sub.tracks.iter().map(|x| (ItemKind::Track, x.uuid.clone())));
    out.extend(sub.vias.iter().map(|x| (ItemKind::Via, x.uuid.clone())));
    out.extend(sub.zones.iter().map(|x| (ItemKind::Zone, x.uuid.clone())));
    out.extend(sub.graphics.iter().map(|x| (ItemKind::Graphic, x.uuid.clone())));
    out.extend(sub.texts.iter().map(|x| (ItemKind::Text, x.uuid.clone())));
    out.extend(sub.leaders.iter().map(|x| (ItemKind::Leader, x.uuid.clone())));
    out.extend(sub.tables.iter().map(|x| (ItemKind::Table, x.uuid.clone())));
    out.extend(sub.barcodes.iter().map(|x| (ItemKind::Barcode, x.uuid.clone())));
    out.extend(sub.regions.iter().map(|x| (ItemKind::Region, x.uuid.clone())));
    // Last: a dimension follows the objects it is anchored to.
    out.extend(sub.dimensions.iter().map(|x| (ItemKind::Dimension, x.uuid.clone())));
    out
}

/// The component to put at the origin.
fn anchor_of<'a>(sub: &'a Board, asked: &str, present: Option<&str>) -> Result<Option<&'a Footprint>, EngineError> {
    let named = |name: &str| sub.footprints.iter().filter(|f| f.reference == name || f.uuid == name).min_by_key(|f| &f.uuid);
    if !asked.is_empty() {
        return named(asked).map(Some).ok_or_else(|| error(format!("the anchor `{asked}` is not a component of the selection")));
    }
    let first = || sub.footprints.iter().min_by_key(|f| (natural(&f.reference), &f.uuid));
    Ok(present.and_then(named).or_else(first))
}

/// Move everything on `sub` by `delta`.
fn translate(sub: &mut Board, delta: Point) -> Result<(), EngineError> {
    for (kind, uuid) in placed(sub) {
        let op = match kind {
            ItemKind::Footprint => sub.footprints.iter().find(|f| f.uuid == uuid).map(|f| translate_footprint(f, delta)),
            _ => Some(move_one(sub, kind, &uuid, delta)),
        };
        if let Some(op) = op {
            apply(sub, op).map_err(|e| error(format!("cannot move {uuid} to the block's origin: {e}")))?;
        }
    }
    for layers in sub.zone_cutouts.values_mut() {
        for p in layers.iter_mut().flat_map(|(_, ring)| ring.iter_mut()) {
            *p = *p + delta;
        }
    }
    Ok(())
}

/// The sheet all the components that name one are on, or below.
fn common_sheet(sub: &Board) -> Option<String> {
    let mut common: Option<Vec<String>> = None;
    for path in sub.footprints.iter().filter_map(Footprint::sheet_path) {
        let parts: Vec<String> = path.split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect();
        common = Some(match common {
            None => parts,
            Some(c) => c.into_iter().zip(parts).take_while(|(a, b)| a == b).map(|(a, _)| a).collect(),
        });
    }
    common.map(|parts| parts.iter().fold("/".to_owned(), |path, p| path + p + "/"))
}

/// Block-local names of `nets`: global nets keep theirs, a net of the source sheet or below loses
/// the sheet's path, and a net of another sheet keeps its last part. Clashes are numbered, in that
/// order of precedence.
fn local_names(nets: &BTreeSet<&str>, sheet: Option<&str>) -> BTreeMap<String, String> {
    let mut ranked: Vec<(u8, &str, &str)> = nets
        .iter()
        .filter(|n| !n.is_empty())
        .map(|&net| {
            let (rank, local) = if !net.starts_with('/') {
                (0, net)
            } else if let Some(rest) = sheet.and_then(|s| net.strip_prefix(s)) {
                (1, rest)
            } else {
                (2, net.rsplit('/').next().unwrap_or(net))
            };
            (rank, net, if local.is_empty() { net } else { local })
        })
        .collect();
    ranked.sort_unstable();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut out = BTreeMap::new();
    for (_, net, local) in ranked {
        let mut name = local.to_owned();
        let mut n = 1;
        while !taken.insert(name.clone()) {
            n += 1;
            name = format!("{local}_{n}");
        }
        out.insert(net.to_owned(), name);
    }
    out
}

/// A pad's name after its natural sort key.
type PadKey = (Vec<(String, u64, usize)>, String);

/// The pads of every net of the block, by block-local name.
fn netlist(sub: &Board) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, BTreeSet<PadKey>> =
        sub.nets.iter().filter(|n| !n.is_empty()).map(|n| (n.clone(), BTreeSet::new())).collect();
    for f in sub.footprints.iter() {
        for p in &f.pads {
            if let Some(pads) = out.get_mut(sub.net_name(p.net)) {
                let pad = format!("{}.{}", f.reference, p.number);
                pads.insert((natural(&pad), pad));
            }
        }
    }
    out.into_iter().map(|(net, pads)| (net, pads.into_iter().map(|(_, pad)| pad).collect())).collect()
}

/// The nets with pads outside the block, and those whose tracks, vias, zones and copper graphics
/// are partly inside and partly outside it. Teardrops follow their routing and do not count.
fn cut_nets(b: &Board, taken: &HashSet<&str>) -> (BTreeSet<String>, BTreeSet<String>) {
    let copper = || {
        let tracks = b.tracks.iter().map(|t| (t.net, t.uuid.as_str()));
        let vias = b.vias.iter().map(|v| (v.net, v.uuid.as_str()));
        let zones = b.zones.iter().filter(|z| !z.teardrop).map(|z| (z.net, z.uuid.as_str()));
        let graphics = b.graphics.iter().map(|g| (g.net, g.uuid.as_str()));
        tracks.chain(vias).chain(zones).chain(graphics).filter(|(net, _)| !b.net_name(*net).is_empty())
    };
    let outside: BTreeSet<&str> =
        b.footprints.iter().filter(|f| !taken.contains(f.uuid.as_str())).flat_map(|f| &f.pads).map(|p| b.net_name(p.net)).collect();
    let inside: BTreeSet<&str> = copper().filter(|(_, u)| taken.contains(u)).map(|(n, _)| b.net_name(n)).collect();
    let partial =
        copper().filter(|(n, u)| !taken.contains(u) && inside.contains(b.net_name(*n))).map(|(n, _)| b.net_name(n).to_owned()).collect();
    (outside.into_iter().map(str::to_owned).collect(), partial)
}

/// Give the block's footprints the nodes of the source file the model does not hold (3D models,
/// the sheet file), and return the sheet file they share.
fn keep_unmodelled(block: &mut Sexpr, source: &Sexpr) -> Option<String> {
    let nodes: BTreeMap<&str, &Sexpr> = source.children("footprint").filter_map(|f| Some((f.child_str("uuid")?, f))).collect();
    let mut sheet_files: BTreeSet<String> = BTreeSet::new();
    let Sexpr::List(items) = block else { return None };
    for item in items.iter_mut().filter(|i| i.is("footprint")) {
        let Some(orig) = item.child_str("uuid").and_then(|u| nodes.get(u)) else { continue };
        if let Some(file) = orig.child_str("sheetfile") {
            sheet_files.insert(file.to_owned());
        }
        let missing: Vec<Sexpr> = ["sheetfile", "model"]
            .into_iter()
            .filter(|head| item.child(head).is_none())
            .flat_map(|head| orig.children(head).cloned())
            .collect();
        if let Sexpr::List(children) = item {
            children.extend(missing);
        }
    }
    if sheet_files.len() == 1 { sheet_files.pop_first() } else { None }
}

/// The selection as a block, and how many selected objects a block cannot hold.
fn build(engine: &Engine, request: &BlockRequest, present_anchor: Option<&str>) -> Result<(DesignBlock, usize), EngineError> {
    let snapshot = engine.snapshot()?;
    let b = &*snapshot.board;
    let items = expand(b, request.items)?;
    let plain = subset(b, &items, &str::to_owned);
    let held = placed(&plain).len() + plain.groups.len() + plain.areas.len() + plain.fab_notes.len();
    if held == 0 {
        return Err(error("the selection holds nothing a design block can store"));
    }
    let taken: HashSet<&str> = items.iter().map(String::as_str).collect();

    let sheet = common_sheet(&plain);
    let names = local_names(&plain.nets.iter().map(String::as_str).collect(), sheet.as_deref());
    let local = |net: &str| names.get(net).cloned().unwrap_or_default();
    let mut sub = subset(b, &items, &local);
    sub.version = sub.version.max(BLOCK_VERSION);
    sub.origins = Board::new().origins;
    let zones: Vec<String> = sub.zones.iter().map(|z| z.uuid.clone()).collect();
    for uuid in &zones {
        if let Some(v) = b.zone_cutouts.get(uuid) {
            sub.zone_cutouts.insert(uuid.clone(), v.clone());
        }
        if let Some(v) = b.zone_fill_styles.get(uuid) {
            sub.zone_fill_styles.insert(uuid.clone(), *v);
        }
        if let Some(v) = b.zone_degassing.get(uuid) {
            sub.zone_degassing.insert(uuid.clone(), *v);
        }
        if let Some(v) = b.rooms.get(uuid) {
            sub.rooms.insert(uuid.clone(), v.clone());
        }
    }

    let anchor = anchor_of(&sub, request.anchor, present_anchor)?.map(|f| (f.reference.clone(), f.pos));
    let origin = match &anchor {
        Some((_, pos)) => *pos,
        None => {
            let bounds = placed(&sub).iter().fold(Rect::EMPTY, |r, (kind, uuid)| r.union(&item_bbox(&sub, *kind, uuid)));
            if bounds.is_empty() { Point::ZERO } else { bounds.center() }
        }
    };
    translate(&mut sub, Point::ZERO - origin)?;

    let (outside, partial) = cut_nets(b, &taken);
    let in_block = |set: &BTreeSet<String>| -> Vec<String> {
        let mut out: Vec<String> = set.iter().filter_map(|n| names.get(n).cloned()).collect();
        out.sort_unstable();
        out
    };
    let mut tree = board_tree(&sub);
    let schematic = keep_unmodelled(&mut tree, &engine.s()?.current_tree());
    let info = BlockInfo {
        anchor: anchor.map(|(reference, _)| reference),
        source_sheet: sheet,
        schematic,
        netlist: netlist(&sub),
        boundary_nets: in_block(&outside),
        partial_nets: in_block(&partial),
        ..BlockInfo::default()
    };
    let stored: HashSet<String> = placed(&sub)
        .into_iter()
        .map(|(_, u)| u)
        .chain(sub.groups.iter().map(|g| g.uuid.clone()))
        .chain(sub.areas.iter().map(|a| a.uuid.clone()))
        .chain(sub.fab_notes.iter().map(|n| n.uuid.clone()))
        .collect();
    let skipped = items.iter().filter(|u| !stored.contains(*u)).count();
    let board = ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal);
    Ok((DesignBlock { info, board }, skipped))
}

/// What a saved block holds, for the reply.
fn summary(block: &DesignBlock, sub_counts: &[(&str, usize)]) -> String {
    let counts: Vec<String> = sub_counts.iter().filter(|(_, n)| *n > 0).map(|(what, n)| format!("{what} {n}")).collect();
    let info = &block.info;
    let mut text = counts.join(", ");
    if !info.netlist.is_empty() {
        text.push_str(&format!("; nets {} ({} leave the block)", info.netlist.len(), info.boundary_nets.len()));
    }
    if !info.partial_nets.is_empty() {
        text.push_str(&format!("; only part of the copper of {} is in the block", info.partial_nets.join(", ")));
    }
    if let Some(anchor) = &info.anchor {
        text.push_str(&format!("; anchor {anchor}"));
    }
    text
}

/// Write the selection as a new design block, or as the next revision of the block of that name.
/// The library is not part of the board: there is no undo entry.
pub fn save_block(engine: &Engine, request: &BlockRequest) -> Result<String, EngineError> {
    let id = LibId::parse(request.target).map_err(|e| error(e.to_string()))?;
    if id.nickname.is_empty() {
        return Err(error(format!("give the block as library:name, not `{}`", request.target)));
    }
    let fail = |e: ticad_lib::LibError| error(e.to_string());
    let path = engine.board_path();
    let located = blocks::locate(path.as_deref(), &id.nickname).map_err(fail)?;
    let library = located.library;
    let present = if library.contains(&id.name) { library.load(&id.name).map_err(fail)?.info.anchor } else { None };
    let (block, skipped) = build(engine, request, present.as_deref())?;

    let tree = ticad_sexpr::parse(&block.board).map_err(|e| error(format!("the block's board cannot be read back: {e}")))?;
    let count = |head: &str| tree.children(head).count();
    let contents = summary(
        &block,
        &[
            ("components", count("footprint")),
            ("tracks", count("segment") + count("arc")),
            ("vias", count("via")),
            ("zones", count("zone")),
            ("graphics", tree.as_list().unwrap_or(&[]).iter().filter(|n| n.head().is_some_and(|h| h.starts_with("gr_"))).count()),
        ],
    );
    let done = library.publish(&id.name, block, request.description, request.keywords).map_err(fail)?;
    if let Some(board) = path.as_deref().filter(|_| located.unlisted) {
        blocks::add_project_row(board, &id.nickname).map_err(|e| error(format!("the block is saved, but its library is not listed: {e}")))?;
    }
    let what = if done.updated { "updated" } else { "saved" };
    let mut text = format!("{what} design block `{id}` (revision {}): {contents}", done.revision);
    if skipped > 0 {
        text.push_str(&format!("; selected objects a block cannot hold, left out: {skipped}"));
    }
    Ok(text)
}
