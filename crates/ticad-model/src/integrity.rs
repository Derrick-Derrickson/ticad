//! Board and footprint integrity checks (ARCH_CORE_007).
//!
//! The checks only report. A repair is a separate step that turns findings into operations.
//! Duplicate uuids are also repaired at load (`read::dedup_uuids`), which reports them as
//! findings of the same kind.
//!
//! Net group members that do not exist (`Kind::GroupMemberMissing`) and group definitions that
//! cannot be used (`Kind::GroupDefinition`) are checked from `netgroup`. Board regions that
//! overlap (`Kind::RegionOverlap`) and bend lines that no flex region holds (`Kind::BendLine`)
//! are checked from `region`. Back-drills and post-machining that cannot be made
//! (`Kind::BackDrillImpossible`, `Kind::PostMachiningImpossible`) are checked by `check_drills`.

use crate::board::{Board, Footprint, NetId, PadKind};
use crate::footprint::is_data_field;
use crate::layer::{LayerId, LayerSet};
use crate::padstack::{self, BackDrillStop, Face, Padstack};
use crate::read::ReadError;
use crate::region;
use crate::stack::StackKind;
use crate::units::Nm;
use std::collections::{BTreeMap, HashMap};

/// What a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The same uuid on two objects.
    DuplicateUuid,
    /// A board item or footprint graphic on a layer the board does not define.
    ItemLayerMissing,
    /// A pad on a layer the board (or library) does not define.
    PadLayerMissing,
    /// A drill that cannot be made: zero or negative size, or larger than its pad.
    PadDrillImpossible,
    /// An item refers to a net that is not in the net table.
    NetUndefined,
    /// A net in the net table that no item uses.
    NetUnused,
    /// A variant holds an overlay for a footprint uuid that is not on the board.
    VariantOrphan,
    /// A net group member (net, differential pair or pin pair) that is not on the board.
    GroupMemberMissing,
    /// A net group or matched group definition that cannot be used: a duplicate group name, a
    /// matched group naming no group, a second matched group for one group, a negative tolerance.
    GroupDefinition,
    /// Two board regions whose outlines share some area: a point there has two stacks.
    RegionOverlap,
    /// A bend line whose region is missing, rigid, or does not hold the line.
    BendLine,
    /// A back-drill that cannot be made: a stub that is not positive or is longer than the
    /// barrel, a stop layer the stack does not have or that is not copper, cuts from both faces
    /// that leave no copper in the barrel, or a diameter not larger than the finished drill.
    BackDrillImpossible,
    /// A counterbore or countersink that cannot be made: a diameter or depth not positive, a
    /// depth deeper than the board, or a second one on the same face.
    PostMachiningImpossible,
}

/// One problem found. `object` names what it is about: a uuid, a net name, a footprint pad.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub kind: Kind,
    pub object: String,
    pub message: String,
}

impl Finding {
    pub fn new(kind: Kind, object: impl Into<String>, message: impl Into<String>) -> Finding {
        Finding { kind, object: object.into(), message: message.into() }
    }
}

/// The layers a footprint library may use: the standard KiCad layers, with no inner copper.
pub fn library_layers() -> Vec<LayerId> {
    const NAMES: [&str; 20] = [
        "F.Cu",
        "B.Cu",
        "F.Mask",
        "B.Mask",
        "F.Paste",
        "B.Paste",
        "F.SilkS",
        "B.SilkS",
        "F.Adhes",
        "B.Adhes",
        "F.CrtYd",
        "B.CrtYd",
        "F.Fab",
        "B.Fab",
        "Edge.Cuts",
        "Margin",
        "Dwgs.User",
        "Cmts.User",
        "Eco1.User",
        "Eco2.User",
    ];
    NAMES.iter().filter_map(|n| LayerId::from_name(n)).collect()
}

fn set_of(layers: &[LayerId]) -> LayerSet {
    layers.iter().fold(LayerSet::EMPTY, |mut s, &l| {
        s.insert(l);
        s
    })
}

fn names(set: LayerSet) -> String {
    set.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")
}

/// Uuids seen so far, each with the owner that holds it. Two objects with one uuid are a
/// duplicate when their owners differ. Items given the same owner are one object for this
/// purpose: all items of a board footprint, or the pads of one number (KiCad writes stacked
/// pads that way).
#[derive(Default)]
struct Uuids<'a> {
    seen: HashMap<&'a str, (usize, String)>,
    out: Vec<Finding>,
}

impl<'a> Uuids<'a> {
    fn add(&mut self, uuid: &'a str, owner: usize, what: impl FnOnce() -> String) {
        if uuid.is_empty() {
            return;
        }
        match self.seen.get(uuid) {
            Some((o, first)) if *o != owner => {
                let msg = format!("used by {first} and {}", what());
                self.out.push(Finding::new(Kind::DuplicateUuid, uuid, msg));
            }
            Some(_) => {}
            None => {
                self.seen.insert(uuid, (owner, what()));
            }
        }
    }
}

/// Check a board. The board is not changed.
pub fn check_integrity(board: &Board) -> Vec<Finding> {
    let valid = set_of(&board.layers.iter().map(|l| l.id).collect::<Vec<_>>());
    let mut u = Uuids::default();
    let mut out = Vec::new();
    // (net, who uses it)
    let mut refs: Vec<(NetId, String)> = Vec::new();

    // One owner per top-level object; a footprint's items share the footprint's owner.
    let mut next = 0usize;
    let mut owner = || {
        next += 1;
        next
    };
    for t in board.tracks.iter() {
        u.add(&t.uuid, owner(), || format!("track on {}", t.layer));
        if !valid.contains(t.layer) {
            out.push(Finding::new(Kind::ItemLayerMissing, &t.uuid, format!("track on {}, a layer the board does not define", t.layer)));
        }
        refs.push((t.net, format!("track {}", t.uuid)));
    }
    for v in board.vias.iter() {
        u.add(&v.uuid, owner(), || "via".to_owned());
        for l in [v.layers.0, v.layers.1] {
            if !valid.contains(l) {
                out.push(Finding::new(Kind::ItemLayerMissing, &v.uuid, format!("via on {l}, a layer the board does not define")));
            }
        }
        refs.push((v.net, format!("via {}", v.uuid)));
    }
    for z in &board.zones {
        u.add(&z.uuid, owner(), || format!("zone {}", z.name));
        let missing = z.layers.iter().filter(|l| !valid.contains(*l)).fold(LayerSet::EMPTY, |mut s, l| {
            s.insert(l);
            s
        });
        if !missing.is_empty() {
            out.push(Finding::new(Kind::ItemLayerMissing, &z.uuid, format!("zone {} on {}, layers the board does not define", z.name, names(missing))));
        }
        refs.push((z.net, format!("zone {}", z.name)));
    }
    for r in board.regions.iter() {
        u.add(&r.uuid, owner(), || format!("region {}", r.name));
    }
    for g in &board.graphics {
        u.add(&g.uuid, owner(), || "graphic".to_owned());
        if !valid.contains(g.layer) {
            out.push(Finding::new(Kind::ItemLayerMissing, &g.uuid, format!("graphic on {}, a layer the board does not define", g.layer)));
        }
        refs.push((g.net, format!("graphic {}", g.uuid)));
    }
    let placed: std::collections::HashSet<&str> = board.footprints.iter().map(|f| f.uuid.as_str()).collect();
    for fp in &board.footprints {
        // Every item of one footprint is one owner: a copy of a footprint shares uuids with it.
        let o = owner();
        u.add(&fp.uuid, o, || format!("footprint {}", fp.reference));
        for p in &fp.pads {
            u.add(&p.uuid, o, || format!("{} pad {}", label(fp), p.number));
        }
        for g in &fp.graphics {
            u.add(&g.uuid, o, || format!("{} graphic", label(fp)));
        }
        out.extend(check_footprint(fp, &valid_list(&valid)));
        refs.extend(footprint_nets(fp));
    }
    out.append(&mut u.out);

    // A variant's overlay is keyed by footprint uuid; an entry for a footprint that is gone is
    // an orphan. The variant name says which variant holds it.
    for v in &board.variants {
        for component in v.overlay.keys() {
            if !placed.contains(component.as_str()) {
                out.push(Finding::new(Kind::VariantOrphan, component, format!("variant {} has an entry for a component not on the board", v.name)));
            }
        }
    }

    // A net group member (net, differential pair or pin pair) that is not on the board is kept in
    // the definition and reported here, with the group as the object.
    for (group, message) in crate::netgroup::missing_members(board) {
        out.push(Finding::new(Kind::GroupMemberMissing, group, message));
    }
    for (group, message) in crate::netgroup::definition_problems(board) {
        out.push(Finding::new(Kind::GroupDefinition, group, message));
    }

    out.extend(check_drills(board));

    // Regions partition the board: two regions that share area give a point two stacks. The
    // finding names the first region by uuid.
    let regions: Vec<&region::BoardRegion> = board.regions.iter().collect();
    for (i, a) in regions.iter().enumerate() {
        for b in &regions[i + 1..] {
            if region::outlines_overlap(&a.outline, &b.outline) {
                out.push(Finding::new(Kind::RegionOverlap, &a.uuid, format!("region {} overlaps region {} ({})", a.name, b.name, b.uuid)));
            }
        }
    }
    // A bend line is kept as the file has it; one that no flex region holds is reported here.
    for bl in &board.bend_lines {
        if let Some(e) = region::bend_line_problem(board, bl) {
            out.push(Finding::new(Kind::BendLine, &bl.region, format!("bend line on region {}: {e}", bl.region)));
        }
    }

    // Nets: an id past the table is undefined; a table entry nothing uses is unused.
    let n = board.nets.len();
    let mut used = vec![false; n];
    let mut undefined: BTreeMap<u32, String> = BTreeMap::new();
    for (id, who) in refs {
        match used.get_mut(id.0 as usize) {
            Some(slot) => *slot = true,
            None => {
                undefined.entry(id.0).or_insert(who);
            }
        }
    }
    for (id, who) in undefined {
        out.push(Finding::new(Kind::NetUndefined, format!("#{id}"), format!("{who} uses net {id}, which is not in the net table")));
    }
    for (i, name) in board.nets.iter().enumerate().skip(1) {
        if !used[i] {
            out.push(Finding::new(Kind::NetUnused, name.as_str(), "no item uses this net"));
        }
    }
    out.sort();
    out
}

/// Check the back-drills and post-machining of the pads and vias of `board` against its stack and
/// their finished drills. The object is the pad or via.
fn check_drills(board: &Board) -> Vec<Finding> {
    let stack = &board.stack;
    let total = padstack::barrel_length(stack);
    // Each pad or via with its finished drill, if it has one: the long and the narrow side.
    let mut items: Vec<(String, &Padstack, Option<Nm>, Option<Nm>)> = Vec::new();
    for fp in &board.footprints {
        for p in &fp.pads {
            let drill = p.drill.as_ref().map(|d| d.size.0.max(d.size.1));
            let narrow = p.drill.as_ref().map(|d| d.size.0.min(d.size.1));
            items.push((format!("{} pad {}", label(fp), p.number), &p.padstack, drill, narrow));
        }
    }
    for v in &board.vias {
        items.push((format!("via {}", v.uuid), &v.padstack, Some(v.drill), Some(v.drill)));
    }

    let mut out = Vec::new();
    for (object, ps, drill, narrow) in items {
        for (side, cut) in [("top", &ps.back_drill.top), ("bottom", &ps.back_drill.bottom)] {
            let Some(cut) = cut else { continue };
            let bad = |m: String| Finding::new(Kind::BackDrillImpossible, &object, format!("{side} back-drill {m}"));
            match drill {
                None => out.push(bad("is cut in a pad with no hole".to_owned())),
                Some(d) if cut.size <= d => out.push(bad(format!("of {} nm is not larger than the finished drill of {d} nm", cut.size))),
                _ => {}
            }
            match cut.stop {
                BackDrillStop::Stub(l) if l <= 0 => out.push(bad(format!("has a stub of {l} nm, which is not positive"))),
                BackDrillStop::Stub(l) if l > total => out.push(bad(format!("has a stub of {l} nm, longer than the board's barrel of {total} nm"))),
                BackDrillStop::Layer(uid) => match stack.layer_by_uid(uid) {
                    None => out.push(bad("stops at a layer the stack does not have".to_owned())),
                    Some(l) if l.kind != StackKind::Copper => out.push(bad(format!("stops at {}, which is not a copper layer", l.name))),
                    _ => {}
                },
                BackDrillStop::Stub(_) => {}
            }
        }
        if !ps.back_drill.is_empty() && ps.copper_span_after_backdrill(stack).is_empty() {
            out.push(Finding::new(Kind::BackDrillImpossible, &object, "the back-drills leave no copper in the barrel"));
        }

        for (i, p) in ps.post_machining.iter().enumerate() {
            let side = match p.face {
                Face::Top => "top",
                Face::Bottom => "bottom",
            };
            let bad = |m: String| Finding::new(Kind::PostMachiningImpossible, &object, format!("{side} post-machining {m}"));
            if p.size <= 0 {
                out.push(bad(format!("has a diameter of {} nm, which is not positive", p.size)));
            }
            match p.machined_depth(narrow.unwrap_or(0)) {
                None => out.push(bad(format!("has a depth of {} nm, which is not positive", p.depth))),
                Some(d) if d > total => out.push(bad(format!("has a depth of {d} nm, deeper than the board's barrel of {total} nm"))),
                Some(_) => {}
            }
            if ps.post_machining[..i].iter().any(|q| q.face == p.face) {
                out.push(bad("is a second one on this face".to_owned()));
            }
        }
    }
    out
}

fn valid_list(set: &LayerSet) -> Vec<LayerId> {
    set.iter().collect()
}

fn footprint_nets(fp: &Footprint) -> Vec<(NetId, String)> {
    let mut v: Vec<(NetId, String)> = fp.pads.iter().map(|p| (p.net, format!("{} pad {}", label(fp), p.number))).collect();
    v.extend(fp.graphics.iter().map(|g| (g.net, format!("{} graphic {}", label(fp), g.uuid))));
    v
}

fn label(fp: &Footprint) -> String {
    if fp.reference.is_empty() {
        fp.lib_id.clone()
    } else {
        fp.reference.clone()
    }
}

/// Check one footprint against the layers that exist where it is used. Repeated uuids within
/// the footprint are reported here, since its items all share one owner in a board.
pub fn check_footprint(fp: &Footprint, layers: &[LayerId]) -> Vec<Finding> {
    let valid = set_of(layers);
    let who = label(fp);
    let mut out = Vec::new();

    // Within a footprint, pads of one number share an owner (stacked pads); every other item
    // is its own owner.
    let mut u = Uuids::default();
    let mut next = 0usize;
    let mut owner = || {
        next += 1;
        next
    };
    u.add(&fp.uuid, owner(), || format!("{who} itself"));
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    for p in &fp.pads {
        let o = *numbers.entry(p.number.as_str()).or_insert_with(&mut owner);
        u.add(&p.uuid, o, || format!("{who} pad {}", p.number));
    }
    for g in &fp.graphics {
        u.add(&g.uuid, owner(), || format!("{who} graphic"));
    }
    out.append(&mut u.out);

    if !valid.contains(fp.layer) {
        out.push(Finding::new(Kind::ItemLayerMissing, &who, format!("{who} is placed on {}, a layer the board does not define", fp.layer)));
    }
    for p in &fp.pads {
        let object = format!("{who} pad {}", p.number);
        let missing = p.layers.iter().filter(|l| !valid.contains(*l)).fold(LayerSet::EMPTY, |mut s, l| {
            s.insert(l);
            s
        });
        if !missing.is_empty() {
            out.push(Finding::new(Kind::PadLayerMissing, &object, format!("pad on {}, layers the board does not define", names(missing))));
        }
        if let Some(d) = &p.drill {
            // A hole wider than the pad in both directions leaves no copper at all. Slots may be
            // longer than the pad's narrow side.
            let (dx, dy) = d.size;
            let too_big = p.kind == PadKind::ThruHole && dx.min(dy) > p.size.0.max(p.size.1);
            if dx <= 0 || dy <= 0 || too_big {
                out.push(Finding::new(Kind::PadDrillImpossible, &object, format!("drill {dx} x {dy} nm cannot be made in pad {}", p.number)));
            }
        }
    }
    for g in &fp.graphics {
        if !valid.contains(g.layer) {
            out.push(Finding::new(Kind::ItemLayerMissing, &g.uuid, format!("{who} graphic on {}, a layer the board does not define", g.layer)));
        }
    }
    for f in &fp.fields {
        // A data field is drawn nowhere: its layer need not exist.
        if !is_data_field(&f.name) && !valid.contains(f.layer) {
            let object = format!("{who} field {}", f.name);
            out.push(Finding::new(Kind::ItemLayerMissing, &object, format!("field on {}, a layer the board does not define", f.layer)));
        }
    }
    out.sort();
    out
}

/// Check a footprint library file (`.kicad_mod`). Duplicate uuids are repaired while reading,
/// as in a board, and reported; the other checks run on the repaired footprint.
pub fn check_library(src: &str) -> Result<Vec<Finding>, ReadError> {
    let (fp, mut out) = crate::read::read_footprint_file(src)?;
    out.extend(check_footprint(&fp, &library_layers()));
    out.sort();
    Ok(out)
}
