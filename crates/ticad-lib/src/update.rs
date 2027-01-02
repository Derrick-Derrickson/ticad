//! Placed footprints replaced by their current library versions (T3.155, `ARCH_LIB_005`,
//! `REQ_BRD_178` to `REQ_BRD_180`, `REQ_LIB_107`).
//!
//! The new footprint is made from the library file's own node, so custom pads, 3D models and what
//! the model does not hold arrive with it. Position, rotation, side, reference, value and the data
//! of the placed instance stay, pads are matched by number so that their nets survive, and [`Keep`]
//! says which of the user's changes stay. The node is kept in `Board::footprint_nodes`, from which
//! a save writes it; one undo step brings the old footprint back.

use crate::compare::{compare_with_pairs, Tolerance};
use crate::harvest::{atom, canonical, children_mut, mirror, nodes_by_uuid, normalise_with, retain, swap_padstack, swap_sides, text_arg};
use crate::library::FootprintLibs;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use ticad_core::lock::is_locked;
use ticad_core::ops::{norm_angle, BoardPart, Op};
use ticad_core::session::Session;
use ticad_model::board::glob_match;
use ticad_model::ext;
use ticad_model::item::Item;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::units::{fmt_mm, parse_mm};
use ticad_model::footprint::{LibTextDefaults, LibTextPose};
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, NetId, Point};
use ticad_sexpr::{FormatMode, Sexpr};

/// Which placed footprints to update. The patterns are comma-separated globs (`R*,C1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// Footprint uuids.
    Selection(BTreeSet<String>),
    Reference(String),
    Value(String),
    LibraryId(String),
}

impl Scope {
    fn holds(&self, f: &Footprint) -> bool {
        let any = |patterns: &str, s: &str| patterns.split(',').any(|p| glob_match(p.trim(), s));
        match self {
            Scope::All => true,
            Scope::Selection(uuids) => uuids.contains(&f.uuid),
            Scope::Reference(p) => any(p, &f.reference),
            Scope::Value(p) => any(p, &f.value),
            Scope::LibraryId(p) => any(p, &f.lib_id),
        }
    }
}

/// What of the placed footprint stays; anything not kept is reset to the library's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keep {
    /// Where the fields and texts are.
    pub text_positions: bool,
    /// The words of the library's own fields and texts (never the reference or value).
    pub text_content: bool,
    /// Layers, size, style and visibility of fields and texts.
    pub text_effects: bool,
    /// Attributes (mount type, exclusions) and pad fabrication properties. Do-not-populate and
    /// board-only belong to the design and always stay.
    pub fabrication: bool,
    /// Clearance, mask, paste, zone connection and thermal overrides of the footprint and pads.
    pub overrides: bool,
    /// 3D models.
    pub models: bool,
}

impl Default for Keep {
    /// Keep the user's layout work and overrides; take the library's attributes and models.
    fn default() -> Self {
        Keep { text_positions: true, text_content: true, text_effects: true, fabrication: false, overrides: true, models: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub keep: Keep,
    /// Remove the fields and texts that the library footprint does not have.
    pub remove_missing: bool,
}

/// One difference an update makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub item: String,
    pub property: String,
    /// The value on the board now; empty when the update adds the item.
    pub current: String,
    /// The value after the update; empty when the update removes the item.
    pub new: String,
}

/// A pad number the library footprint no longer has. Its copper stays on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostPad {
    pub number: String,
    /// Empty when the pad had no net.
    pub net: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub uuid: String,
    pub reference: String,
    pub lib_id: String,
    pub differences: Vec<Line>,
    pub lost_pads: Vec<LostPad>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Locked,
    /// The footprint names no library item.
    Unlinked,
    /// The library item was not found.
    Missing,
    Unreadable(String),
    /// The footprint has no uuid of its own to find it by.
    NoUuid,
}

impl std::fmt::Display for SkipReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SkipReason::Locked => f.write_str("locked"),
            SkipReason::Unlinked => f.write_str("names no library item"),
            SkipReason::Missing => f.write_str("library item not found"),
            SkipReason::Unreadable(why) => write!(f, "library item unreadable: {why}"),
            SkipReason::NoUuid => f.write_str("has no uuid of its own"),
        }
    }
}

/// What an update does: the footprints it changes, and the ops that change them.
#[derive(Clone, Debug, Default)]
pub struct Update {
    pub changed: Vec<Changed>,
    /// Footprints in scope that already are as the library has them.
    pub unchanged: usize,
    /// (reference, why) of the footprints in scope that were left alone.
    pub skipped: Vec<(String, SkipReason)>,
    /// The ops of one commit; empty when nothing changes.
    pub ops: Vec<Op>,
}

/// The update of the footprints of `session` that `scope` holds. Nothing is changed: applying
/// `ops` as one commit does it, and without that the result is the preview.
pub fn update(session: &Session, libs: &FootprintLibs, scope: &Scope, options: &Options) -> Update {
    replace(session, libs, &|f| scope.holds(f), None, options)
}

/// Make each footprint that `holds` accepts from a library item: the one it names, or `to` for a
/// change of footprint (`crate::swap`), which leaves those already naming it alone.
pub(crate) fn replace(session: &Session, libs: &FootprintLibs, holds: &dyn Fn(&Footprint) -> bool, to: Option<&str>, options: &Options) -> Update {
    let board = &session.board;
    let mut out = Update::default();
    let tree = session.current_tree();
    let nodes = nodes_by_uuid(&tree);
    let pairs = board.layer_pairs.clone();
    let mut scratch = board.clone();
    let mut cache: HashMap<&str, Result<(Sexpr, Footprint), SkipReason>> = HashMap::new();
    let mut replaced = board.footprint_nodes.clone();
    let mut lib_texts = board.lib_texts.clone();
    let mut model_paths = board.model_paths.clone();
    let mut model_poses = board.model_poses.clone();
    for f in board.footprints.iter().filter(|f| holds(f)) {
        let mut skip = |why| out.skipped.push((f.reference.clone(), why));
        if is_locked(board, &f.uuid) {
            skip(SkipReason::Locked);
            continue;
        }
        if to == Some(f.lib_id.as_str()) {
            out.unchanged += 1;
            continue;
        }
        let lib_id = to.unwrap_or(&f.lib_id);
        if lib_id.is_empty() {
            skip(SkipReason::Unlinked);
            continue;
        }
        let (lib_node, lib_fp) = match cache.entry(lib_id).or_insert_with(|| load(libs, lib_id)) {
            Ok(item) => item,
            Err(why) => {
                skip(why.clone());
                continue;
            }
        };
        let old_node = match nodes.get(f.uuid.as_str()) {
            Some(n) if n.len() == 1 && !f.uuid.is_empty() => n[0],
            _ => {
                skip(SkipReason::NoUuid);
                continue;
            }
        };
        let (mut old_node, mut placed) = (Cow::Borrowed(old_node), Cow::Borrowed(f));
        if to.is_some() {
            old_node = Cow::Owned(crate::swap::leave_footprint(&old_node, &f.lib_id, lib_id));
            placed.to_mut().lib_id = lib_id.to_owned();
        }
        let node = placed_node(lib_node, lib_fp, &old_node, &placed, &pairs, options);
        let Some(Item::Footprint(mut new)) = ticad_model::read::item_from_node(&mut scratch, &node, &Default::default()) else {
            skip(SkipReason::Unreadable("the footprint made from it cannot be read".into()));
            continue;
        };
        let lost_pads = keep_instance(&mut new, f, board, options);

        let mut lines = differences(f, &new, &pairs);
        if to.is_some() {
            lines.push(Line { item: "footprint".into(), property: "library item".into(), current: f.lib_id.clone(), new: lib_id.to_owned() });
        }
        let (was, now) = (models(&old_node), models(&node));
        if was.0 != now.0 {
            lines.push(Line { item: "3D models".into(), property: "item".into(), current: was.1, new: now.1 });
        }
        if lines.is_empty() {
            out.unchanged += 1;
            continue;
        }
        if lib_texts.contains_key(&f.uuid) {
            lib_texts.insert(f.uuid.clone(), library_poses(lib_fp, f, &pairs));
        }
        let paths = ticad_model::footprint::model_paths_of(&node);
        if paths.is_empty() {
            model_paths.remove(&f.uuid);
            model_poses.remove(&f.uuid);
        } else {
            model_paths.insert(f.uuid.clone(), paths);
            model_poses.insert(f.uuid.clone(), ticad_model::model_pose::poses_of(&node));
        }
        replaced.insert(f.uuid.clone(), ticad_sexpr::to_kicad_string(&node, FormatMode::Normal));
        out.changed.push(Changed {
            uuid: f.uuid.clone(),
            reference: f.reference.clone(),
            lib_id: lib_id.to_owned(),
            differences: lines,
            lost_pads,
        });
        out.ops.push(Op::Replace(Item::Footprint(new)));
    }
    if !out.ops.is_empty() {
        out.ops.push(Op::SetBoardPart(BoardPart::FootprintNodes(replaced)));
        if lib_texts != board.lib_texts {
            out.ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
        }
        if model_paths != board.model_paths {
            out.ops.push(Op::SetBoardPart(BoardPart::ModelPaths(model_paths)));
        }
        if model_poses != board.model_poses {
            out.ops.push(Op::SetBoardPart(BoardPart::ModelPoses(model_poses)));
        }
    }
    out
}

/// The node and model of a library item.
pub(crate) fn load(libs: &FootprintLibs, lib_id: &str) -> Result<(Sexpr, Footprint), SkipReason> {
    let path = libs.find(lib_id).map_err(|_| SkipReason::Missing)?;
    let unreadable = |e: String| SkipReason::Unreadable(e);
    let src = std::fs::read_to_string(&path).map_err(|e| unreadable(e.to_string()))?;
    let (model, _) = ticad_model::read::read_footprint_file(&src).map_err(|e| unreadable(e.to_string()))?;
    let mut node = ticad_sexpr::parse(&src).map_err(|e| unreadable(e.to_string()))?;
    ticad_model::read::dedup_uuids(&mut node);
    Ok((node, model))
}

/// Where the library puts the reference and value of `f`, for a later text reset.
fn library_poses(lib: &Footprint, f: &Footprint, pairs: &LayerPairs) -> LibTextDefaults {
    let mut placed = lib.clone();
    if f.layer == LayerId::B_CU {
        ticad_core::ops::flip_footprint_in_place(&mut placed, ticad_core::ops::FlipAxis::TopBottom, pairs);
    }
    ticad_core::ops::place_footprint_in_place(&mut placed, f.pos, f.angle);
    LibTextDefaults {
        reference: placed.field("Reference").map(LibTextPose::from_field),
        value: placed.field("Value").map(LibTextPose::from_field),
    }
}

/// Give `new`, read from the placed node, what only the old model holds, and list the pad numbers
/// that are gone.
fn keep_instance(new: &mut Footprint, old: &Footprint, board: &Board, options: &Options) -> Vec<LostPad> {
    // The net ids of the board as it is, not those the node was read with.
    for p in &mut new.pads {
        // Stacked pads can share a uuid, so the nearest of its holders is the one.
        let apart = |o: &ticad_model::Pad| {
            let d = o.pos - p.pos;
            i128::from(d.x) * i128::from(d.x) + i128::from(d.y) * i128::from(d.y)
        };
        let same = old.pads.iter().filter(|o| !p.uuid.is_empty() && o.uuid == p.uuid).min_by_key(|o| apart(o));
        let from = same.or_else(|| old.pads.iter().find(|o| o.number == p.number));
        p.net = from.map_or(NetId::NONE, |o| o.net);
    }
    new.locked = old.locked;
    if !options.remove_missing {
        new.barcodes.clone_from(&old.barcodes);
    }
    let mut lost: Vec<LostPad> = Vec::new();
    for o in old.pads.iter().filter(|o| !new.pads.iter().any(|p| p.number == o.number)) {
        let pad = LostPad { number: o.number.clone(), net: board.net_name(o.net).to_owned() };
        if !lost.contains(&pad) {
            lost.push(pad);
        }
    }
    lost
}

// ---- the differences ----

/// Every difference between a footprint and what an update makes of it, except its 3D models,
/// which the model does not hold.
pub fn differences(current: &Footprint, new: &Footprint, pairs: &LayerPairs) -> Vec<Line> {
    let mut out: Vec<Line> = compare_with_pairs(current, new, pairs, &Tolerance::default())
        .into_iter()
        .map(|d| {
            let (new, current) = d.values();
            let (current, new) = (current.to_owned(), new.to_owned());
            Line { item: d.item, property: d.property, current, new }
        })
        .collect();
    // What the library comparison leaves to the instance, and an update can still change.
    let mut add = |item: String, property: &str, current: String, new: String| {
        if current != new && !out.iter().any(|l| l.item == item && l.property == property) {
            out.push(Line { item, property: property.into(), current, new });
        }
    };
    let (was, now) = (current.fields_for_save(), new.fields_for_save());
    let mut names: Vec<&str> = Vec::new();
    for f in was.iter().chain(&now) {
        if f.name != ticad_model::footprint::REVISION_PROP && !names.contains(&f.name.as_str()) {
            names.push(&f.name);
        }
    }
    for name in names {
        let item = format!("field {name}");
        let show = |f: &ticad_model::footprint::Field| format!("\"{}\"", f.text);
        match (was.iter().find(|f| f.name == name), now.iter().find(|f| f.name == name)) {
            (Some(a), None) => add(item, "item", show(a), String::new()),
            (None, Some(b)) => add(item, "item", String::new(), show(b)),
            (Some(a), Some(b)) => {
                add(item.clone(), "text", show(a), show(b));
                let at = |p: Point| format!("({}, {}) mm", fmt_mm(p.x), fmt_mm(p.y));
                // Rotating a footprint back rounds its coordinates.
                if (a.position.x - b.position.x).abs() > 10 || (a.position.y - b.position.y).abs() > 10 {
                    add(item.clone(), "position", at(a.position), at(b.position));
                }
                let angle = |v: f64| format!("{} deg", (norm_angle(v) * 100.0).round() / 100.0);
                add(item.clone(), "angle", angle(a.style.angle), angle(b.style.angle));
                add(item.clone(), "layer", a.layer.name(), b.layer.name());
                let size = |f: &ticad_model::footprint::Field| format!("{} x {} mm, {} mm", fmt_mm(f.size.0), fmt_mm(f.size.1), fmt_mm(f.style.thickness));
                add(item.clone(), "size", size(a), size(b));
                let style = |f: &ticad_model::footprint::Field| {
                    let s = &f.style;
                    let words = [(s.bold, "bold"), (s.italic, "italic"), (s.mirror, "mirrored")];
                    let mut out: Vec<&str> = words.iter().filter_map(|(on, w)| on.then_some(*w)).collect();
                    let mut justify: Vec<&str> = s.justify.split_whitespace().filter(|w| *w != "mirror").collect();
                    justify.sort_unstable();
                    out.extend(justify);
                    out.extend(s.face.as_deref());
                    out.join(" ")
                };
                add(item.clone(), "style", style(a), style(b));
                let visible = |v: bool| if v { "shown" } else { "hidden" }.to_owned();
                add(item, "visibility", visible(a.visible), visible(b.visible));
            }
            (None, None) => {}
        }
    }
    let styles = |f: &Footprint| {
        let mut v: Vec<String> = f
            .graphics
            .iter()
            .filter_map(|g| match &g.geom {
                GraphicGeom::Text { item, .. } => {
                    let s = item.style;
                    let words = [(s.bold, " bold"), (s.italic, " italic"), (s.knockout, " knockout")];
                    let words: String = words.iter().filter_map(|(on, w)| on.then_some(*w)).collect();
                    (!words.is_empty()).then(|| format!("\"{}\"{words}", item.text))
                }
                _ => None,
            })
            .collect();
        v.sort();
        v.join(", ")
    };
    add("texts".into(), "style", styles(current), styles(new));
    let heights = |f: &Footprint| format!("{:?}", f.heights);
    add("footprint".into(), "heights", heights(current), heights(new));
    add("footprint".into(), "component classes", current.component_class.join(", "), new.component_class.join(", "));
    add("footprint".into(), "barcodes", current.barcodes.len().to_string(), new.barcodes.len().to_string());
    out
}

/// The 3D models of a footprint node: comparable text, and the file names to show.
fn models(node: &Sexpr) -> (Vec<String>, String) {
    let nodes: Vec<&Sexpr> = node.args().iter().filter(|c| c.is("model")).collect();
    let files: Vec<&str> = nodes.iter().map(|m| text_arg(m, 0)).collect();
    (nodes.iter().map(|m| canonical(m, 1)).collect(), files.join(", "))
}

// ---- the new node ----

fn str_node(head: &str, value: &str) -> Sexpr {
    Sexpr::List(vec![atom(head), Sexpr::Str(value.to_owned())])
}

/// Replace the children of `node` named in `heads` with those of `from`.
fn take_children(node: &mut Sexpr, from: &Sexpr, heads: &[&str]) {
    retain(node, |c| !c.head().is_some_and(|h| heads.contains(&h)));
    if let Some(list) = node.as_list_mut() {
        list.extend(from.args().iter().filter(|c| c.head().is_some_and(|h| heads.contains(&h))).cloned());
    }
}

/// Insert `new` before the first child that `before` accepts, or at the end.
fn insert_before(node: &mut Sexpr, before: impl Fn(&Sexpr) -> bool, new: Vec<Sexpr>) {
    if let Some(list) = node.as_list_mut() {
        let at = (1..list.len()).find(|&i| before(&list[i])).unwrap_or(list.len());
        list.splice(at..at, new);
    }
}

fn is_drawn(c: &Sexpr) -> bool {
    c.head().is_some_and(|h| h.starts_with("fp_") || matches!(h, "pad" | "zone" | "group" | "model" | "dimension" | "image"))
}

/// An old `fp_text reference|value` as the property it is today, and a bare `hide` as a node.
fn modern_text(c: &mut Sexpr) {
    if !matches!(c.head(), Some("fp_text" | "property")) {
        return;
    }
    let name = match (c.head(), text_arg(c, 0)) {
        (Some("fp_text"), "reference") => Some("Reference"),
        (Some("fp_text"), "value") => Some("Value"),
        _ => None,
    };
    let Some(list) = c.as_list_mut() else { return };
    if let Some(name) = name {
        list[0] = atom("property");
        list[1] = Sexpr::Str(name.into());
    }
    for child in list.iter_mut().skip(3) {
        if matches!(child, Sexpr::Atom(a) if a == "hide") {
            *child = Sexpr::List(vec![atom("hide"), atom("yes")]);
        }
    }
}

/// Turn an angle of the library frame into the board's, for a pad or for a text.
fn board_angle(lib: f64, angle: f64, back: bool, pad: bool) -> f64 {
    norm_angle(match (back, pad) {
        (false, _) => angle + lib,
        (true, true) => angle - lib,
        // KiCad's text rule (`FlipAxis::text_angle`).
        (true, false) => angle + 180.0 - lib,
    })
}

/// Give a pad or text of the library frame its absolute angle.
fn rotate(node: &mut Sexpr, angle: f64, back: bool) {
    let pad = node.is("pad");
    if node.is("fp_text_box") {
        let lib = node.child("angle").and_then(|a| a.arg(0)).and_then(|a| a.as_f64()).unwrap_or(0.0);
        retain(node, |c| !c.is("angle"));
        let turned = board_angle(lib, angle, back, false);
        if turned != 0.0
            && let Some(list) = node.as_list_mut()
        {
            list.push(Sexpr::List(vec![atom("angle"), atom(turned.to_string())]));
        }
        return;
    }
    let Some(at) = node.child_mut("at").and_then(Sexpr::as_list_mut) else { return };
    let turned = board_angle(at.get(3).and_then(|a| a.as_f64()).unwrap_or(0.0), angle, back, pad);
    at.truncate(3);
    if turned != 0.0 || !pad {
        at.push(atom(turned.to_string()));
    }
}

/// Move a footprint zone's points from the footprint's frame into board coordinates.
fn globalise(node: &mut Sexpr, pos: Point, angle: f64) {
    if matches!(node.head(), Some("xy" | "start" | "mid" | "end"))
        && let (Some(x), Some(y)) = (parse_mm(text_arg(node, 0)), parse_mm(text_arg(node, 1)))
        && let Some(list) = node.as_list_mut()
    {
        let p = Point::new(x, y).rotated(angle) + pos;
        (list[1], list[2]) = (atom(fmt_mm(p.x)), atom(fmt_mm(p.y)));
    }
    for c in children_mut(node) {
        globalise(c, pos, angle);
    }
}

/// The local position of a node's `at`.
fn local_at(node: &Sexpr) -> Point {
    let at = |i: usize| node.child("at").and_then(|a| parse_mm(text_arg(a, i))).unwrap_or(0);
    Point::new(at(0), at(1))
}

fn node_uuid(node: &Sexpr) -> Option<&str> {
    node.child_str("uuid").or_else(|| node.child_str("tstamp"))
}

fn set_uuid(node: &mut Sexpr, uuid: &str) {
    retain(node, |c| !c.is("uuid") && !c.is("tstamp"));
    if let Some(list) = node.as_list_mut() {
        list.push(str_node("uuid", uuid));
    }
}

/// Uuids for the items a library brings, the same each time (FNV-1a, 128 bit).
struct Uuids<'a> {
    owner: &'a str,
    used: HashSet<String>,
    next: usize,
}

impl Uuids<'_> {
    fn fresh(&mut self) -> String {
        loop {
            self.next += 1;
            let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
            for byte in format!("{}\u{0}{}", self.owner, self.next).bytes() {
                h ^= u128::from(byte);
                h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
            }
            let x = format!("{h:032x}");
            let uuid = format!("{}-{}-{}-{}-{}", &x[..8], &x[8..12], &x[12..16], &x[16..20], &x[20..]);
            if self.used.insert(uuid.clone()) {
                return uuid;
            }
        }
    }
}

fn prop_name(c: &Sexpr) -> Option<&str> {
    c.is("property").then(|| text_arg(c, 0))
}

fn is_ext_prop(c: &Sexpr) -> bool {
    prop_name(c).is_some_and(|n| n.starts_with(ext::PREFIX))
}

/// The children of a field or text node that say how it looks.
const EFFECTS: [&str; 4] = ["layer", "effects", "hide", "unlocked"];
/// The children that say where it is.
const PLACE: [&str; 5] = ["at", "start", "end", "pts", "angle"];

/// The library footprint `lib` (its node and model) placed as `old` is, with what `options` keeps
/// of the old node.
fn placed_node(lib: &Sexpr, lib_fp: &Footprint, old: &Sexpr, fp: &Footprint, pairs: &LayerPairs, options: &Options) -> Sexpr {
    let keep = options.keep;
    let back = fp.layer == LayerId::B_CU;
    let mut old = old.clone();
    children_mut(&mut old).for_each(modern_text);
    let mut n = lib.clone();
    retain(&mut n, |c| {
        const DROP: [&str; 13] = ["version", "generator", "generator_version", "tedit", "uuid", "tstamp", "at", "locked", "placed", "path", "sheetname", "sheetfile", "units"];
        !c.head().is_some_and(|h| DROP.contains(&h)) && !matches!(c, Sexpr::Atom(a) if a == "locked" || a == "placed")
    });
    if let Some(list) = n.as_list_mut() {
        list[0] = atom("footprint");
        if let Some(name) = list.get_mut(1) {
            *name = Sexpr::Str(fp.lib_id.clone());
        }
    }
    children_mut(&mut n).for_each(modern_text);
    if back {
        for c in children_mut(&mut n) {
            if is_ext_prop(c) {
                swap_sides(c);
            } else if c.is("pad") {
                swap_padstack(c);
            }
        }
        mirror(&mut n, pairs);
        if n.args().iter().any(|c| prop_name(c).is_some_and(|p| p.starts_with("ticad:padstack"))) {
            let mut flipped = lib_fp.clone();
            flipped.layer = LayerId::B_CU;
            let _ = ticad_model::padstack::write_footprint(&mut n, &normalise_with(&flipped, pairs));
        }
    }
    for c in children_mut(&mut n) {
        match c.head() {
            Some("pad" | "property" | "fp_text" | "fp_text_box") if c.is("fp_text_box") || c.child("at").is_some() => rotate(c, fp.angle, back),
            Some("zone") => globalise(c, fp.pos, fp.angle),
            _ => {}
        }
    }

    // Uuids of the old node's items: what is matched keeps its own.
    let used: HashSet<String> = old.args().iter().filter_map(node_uuid).map(str::to_owned).chain([fp.uuid.clone()]).collect();
    let mut uuids = Uuids { owner: &fp.uuid, used, next: 0 };
    // Old library uuid to new uuid, for groups and per-pad extension data.
    let mut renamed: HashMap<String, String> = HashMap::new();
    let pad_uuids = merge_pads(&mut n, &old, keep, &mut uuids, &mut renamed);
    merge_fields(&mut n, &old, fp, options, &mut uuids, &mut renamed);
    merge_texts(&mut n, &old, options, &mut uuids, &mut renamed);
    merge_drawings(&mut n, &old, &mut uuids, &mut renamed);
    merge_ext(&mut n, &old, keep, &pad_uuids, &renamed);
    for group in children_mut(&mut n).filter(|c| c.is("group")) {
        if let Some(members) = group.child_mut("members").and_then(Sexpr::as_list_mut) {
            for m in members.iter_mut().skip(1) {
                if let Some(new) = m.as_str().and_then(|u| renamed.get(u)) {
                    *m = Sexpr::Str(new.clone());
                }
            }
        }
    }

    // The footprint's own settings.
    if keep.overrides {
        const HEADS: [&str; 6] = ["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "solder_paste_ratio", "zone_connect"];
        retain(&mut n, |c| !c.head().is_some_and(|h| HEADS.contains(&h)));
        let kept: Vec<Sexpr> = old.args().iter().filter(|c| c.head().is_some_and(|h| HEADS.contains(&h))).cloned().collect();
        insert_before(&mut n, is_drawn, kept);
    }
    let attr = if keep.fabrication {
        old.child("attr").cloned()
    } else {
        let mut words: Vec<Sexpr> = n.child("attr").map(|a| a.args().to_vec()).unwrap_or_default();
        for design in ["board_only", "dnp"] {
            words.retain(|w| w.as_str() != Some(design));
            if old.child("attr").is_some_and(|a| a.args().iter().any(|w| w.as_str() == Some(design))) {
                words.push(atom(design));
            }
        }
        (!words.is_empty()).then(|| Sexpr::List([vec![atom("attr")], words].concat()))
    };
    retain(&mut n, |c| !c.is("attr"));
    insert_before(&mut n, is_drawn, attr.into_iter().collect());
    if keep.models {
        const HEADS: [&str; 2] = ["model", "embedded_files"];
        take_children(&mut n, &old, &HEADS);
    }
    for head in ["descr", "tags"] {
        if n.child(head).is_none() {
            let kept = old.child(head).cloned();
            insert_before(&mut n, |c| c.is("property") || c.is("attr") || is_drawn(c), kept.into_iter().collect());
        }
    }
    if old.child("component_classes").is_some() {
        retain(&mut n, |c| !c.is("component_classes"));
    }
    let instance: Vec<Sexpr> = old
        .args()
        .iter()
        .filter(|c| c.head().is_some_and(|h| matches!(h, "component_classes" | "path" | "sheetname" | "sheetfile" | "units" | "placed")))
        .cloned()
        .collect();
    insert_before(&mut n, |c| c.is("attr") || is_drawn(c), instance);

    let mut at = vec![atom("at"), atom(fmt_mm(fp.pos.x)), atom(fmt_mm(fp.pos.y))];
    if fp.angle != 0.0 {
        at.push(atom(fp.angle.to_string()));
    }
    let mut head = Vec::new();
    head.extend(n.child("layer").cloned().or_else(|| Some(str_node("layer", &fp.layer.name()))));
    head.push(str_node("uuid", &fp.uuid));
    head.push(Sexpr::List(at));
    if fp.locked {
        head.insert(0, Sexpr::List(vec![atom("locked"), atom("yes")]));
    }
    retain(&mut n, |c| !c.is("layer"));
    if let Some(list) = n.as_list_mut() {
        list.splice(2..2, head);
    }
    n
}

/// Match the pads by number and keep their uuids, nets and, as `keep` says, settings. Returns the
/// (old, new) uuid of each matched pad.
fn merge_pads(n: &mut Sexpr, old: &Sexpr, keep: Keep, uuids: &mut Uuids<'_>, renamed: &mut HashMap<String, String>) -> Vec<(String, String)> {
    let old_pads: Vec<&Sexpr> = old.args().iter().filter(|c| c.is("pad")).collect();
    let mut taken = vec![false; old_pads.len()];
    let mut matched = Vec::new();
    for pad in children_mut(n).filter(|c| c.is("pad")) {
        let number = text_arg(pad, 0).to_owned();
        let at = local_at(pad);
        let found = (0..old_pads.len())
            .filter(|&i| !taken[i] && text_arg(old_pads[i], 0) == number)
            .min_by_key(|&i| {
                let d = local_at(old_pads[i]) - at;
                i128::from(d.x) * i128::from(d.x) + i128::from(d.y) * i128::from(d.y)
            });
        // A further pad of a number takes the net of the first old one.
        let source = found.map(|i| old_pads[i]).or_else(|| old_pads.iter().copied().find(|p| text_arg(p, 0) == number));
        let lib_uuid = node_uuid(pad).map(str::to_owned);
        let uuid = match found.and_then(|i| {
            taken[i] = true;
            node_uuid(old_pads[i])
        }) {
            Some(u) => u.to_owned(),
            None => uuids.fresh(),
        };
        if let Some(lib_uuid) = lib_uuid {
            renamed.insert(lib_uuid, uuid.clone());
        }
        set_uuid(pad, &uuid);
        let Some(source) = source else { continue };
        if let Some(u) = found.and_then(|i| node_uuid(old_pads[i])) {
            matched.push((u.to_owned(), uuid));
        }
        take_children(pad, source, &["net", "pinfunction", "pintype"]);
        let Some(i) = found else { continue };
        let was = old_pads[i];
        take_children(pad, was, &["teardrops", "zone_layer_connections"]);
        if pad.child("die_length").is_none() {
            take_children(pad, was, &["die_length"]);
        }
        if keep.overrides {
            take_children(
                pad,
                was,
                &["clearance", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "zone_connect", "thermal_bridge_width", "thermal_width", "thermal_bridge_angle", "thermal_gap"],
            );
        }
        if keep.fabrication {
            take_children(pad, was, &["property"]);
        }
    }
    matched
}

/// Merge the fields (`property` nodes other than the extension ones) by name.
fn merge_fields(n: &mut Sexpr, old: &Sexpr, fp: &Footprint, options: &Options, uuids: &mut Uuids<'_>, renamed: &mut HashMap<String, String>) {
    let Options { keep, remove_missing } = *options;
    let old_fields: Vec<&Sexpr> = old.args().iter().filter(|c| c.is("property") && !is_ext_prop(c)).collect();
    let mut taken = vec![false; old_fields.len()];
    for field in children_mut(n).filter(|c| c.is("property") && !is_ext_prop(c)) {
        let name = text_arg(field, 0).to_owned();
        let found = (0..old_fields.len()).find(|&i| !taken[i] && text_arg(old_fields[i], 0) == name);
        let library = text_arg(field, 1).to_owned();
        let was = found.map(|i| {
            taken[i] = true;
            old_fields[i]
        });
        let text = was.map(|w| text_arg(w, 1).to_owned());
        let text = match name.as_str() {
            "Reference" => fp.reference.clone(),
            "Value" => fp.value.clone(),
            "Datasheet" | "Description" | "Footprint" => text.filter(|t| !t.is_empty()).unwrap_or(library),
            _ => text.filter(|_| keep.text_content || library.is_empty()).unwrap_or(library),
        };
        if let Some(v) = field.as_list_mut().and_then(|l| l.get_mut(2)) {
            *v = Sexpr::Str(text);
        }
        let lib_uuid = node_uuid(field).map(str::to_owned);
        let uuid = was.and_then(node_uuid).map_or_else(|| uuids.fresh(), str::to_owned);
        if let Some(lib_uuid) = lib_uuid {
            renamed.insert(lib_uuid, uuid.clone());
        }
        if let Some(was) = was {
            if keep.text_positions {
                take_children(field, was, &["at"]);
            }
            if keep.text_effects {
                take_children(field, was, &EFFECTS);
            }
        }
        set_uuid(field, &uuid);
    }
    let added: Vec<Sexpr> = old_fields
        .iter()
        .zip(&taken)
        .filter(|(f, taken)| {
            let name = text_arg(f, 0);
            // The part's own data, which no library gives.
            let protected = matches!(name, "Reference" | "Value" | "Datasheet" | "Description" | "Footprint" | "UNIQUEID" | "Sheetname" | "Sheetfile" | "Sheet name" | "Sheet file")
                || name.starts_with("SOURCE")
                || ticad_model::component::is_record_name(name);
            !**taken && (protected || !remove_missing)
        })
        .map(|(f, _)| (*f).clone())
        .collect();
    insert_before(n, |c| c.is("attr") || is_drawn(c), added);
}

fn is_user_text(c: &Sexpr) -> bool {
    c.is("fp_text") || c.is("fp_text_box")
}

fn words(c: &Sexpr) -> &str {
    c.args().iter().filter_map(|a| if let Sexpr::Str(s) = a { Some(s.as_str()) } else { None }).next().unwrap_or_default()
}

/// Merge the footprint's own texts, matched by layer, words and place.
fn merge_texts(n: &mut Sexpr, old: &Sexpr, options: &Options, uuids: &mut Uuids<'_>, renamed: &mut HashMap<String, String>) {
    let Options { keep, remove_missing } = *options;
    let olds: Vec<&Sexpr> = old.args().iter().filter(|c| is_user_text(c)).collect();
    let news: Vec<usize> = n.as_list().map_or_else(Vec::new, |l| (0..l.len()).filter(|&i| is_user_text(&l[i])).collect());
    let mut taken = vec![false; olds.len()];
    let mut pairs: HashMap<usize, usize> = HashMap::new();
    let layer = |c: &Sexpr| c.child_str("layer").unwrap_or_default().to_owned();
    let place = |c: &Sexpr| {
        let p = c.child("at").or_else(|| c.child("start"));
        (p.and_then(|a| parse_mm(text_arg(a, 0))), p.and_then(|a| parse_mm(text_arg(a, 1))))
    };
    // Which of layer, words and place must agree, from the closest match to the loosest.
    for (by_layer, by_words, by_place) in [(true, true, true), (true, true, false), (true, false, true), (false, true, true)] {
        for &k in &news {
            let Some(new) = n.as_list().map(|l| &l[k]) else { continue };
            if pairs.contains_key(&k) {
                continue;
            }
            let found = (0..olds.len()).find(|&i| {
                !taken[i]
                    && olds[i].head() == new.head()
                    && (!by_layer || layer(olds[i]) == layer(new))
                    && (!by_words || words(olds[i]) == words(new))
                    && (!by_place || place(olds[i]) == place(new))
            });
            if let Some(i) = found {
                taken[i] = true;
                pairs.insert(k, i);
            }
        }
    }
    let Some(list) = n.as_list_mut() else { return };
    for &k in &news {
        let node = &mut list[k];
        let was = pairs.get(&k).map(|&i| olds[i]);
        let lib_uuid = node_uuid(node).map(str::to_owned);
        let uuid = was.and_then(node_uuid).map_or_else(|| uuids.fresh(), str::to_owned);
        if let Some(lib_uuid) = lib_uuid {
            renamed.insert(lib_uuid, uuid.clone());
        }
        if let Some(was) = was {
            if keep.text_content
                && let Some(Sexpr::Str(s)) = node.as_list_mut().and_then(|l| l.iter_mut().find(|a| matches!(a, Sexpr::Str(_))))
            {
                words(was).clone_into(s);
            }
            if keep.text_positions {
                take_children(node, was, &PLACE);
            }
            if keep.text_effects {
                take_children(node, was, &EFFECTS);
            }
        }
        set_uuid(node, &uuid);
    }
    if !remove_missing {
        let added: Vec<Sexpr> = olds.iter().zip(&taken).filter(|(_, taken)| !**taken).map(|(t, _)| (*t).clone()).collect();
        insert_before(n, |c| c.is("pad") || c.head().is_some_and(|h| matches!(h, "zone" | "group" | "model")), added);
    }
}

/// A drawing or zone that has not changed keeps its old node; a changed zone keeps its net.
fn merge_drawings(n: &mut Sexpr, old: &Sexpr, uuids: &mut Uuids<'_>, renamed: &mut HashMap<String, String>) {
    let drawing = |c: &Sexpr| !is_user_text(c) && c.head().is_some_and(|h| h.starts_with("fp_") || matches!(h, "zone" | "dimension" | "image"));
    let comparable = |c: &Sexpr| {
        let mut c = c.clone();
        if c.is("zone") {
            retain(&mut c, |w| !w.head().is_some_and(|h| matches!(h, "net" | "net_name" | "filled_polygon" | "fill_segments")));
        }
        canonical(&c, 1)
    };
    let mut olds: BTreeMap<String, Vec<&Sexpr>> = BTreeMap::new();
    for c in old.args().iter().rev().filter(|c| drawing(c)) {
        olds.entry(comparable(c)).or_default().push(c);
    }
    let old_zones: Vec<&Sexpr> = old.args().iter().filter(|c| c.is("zone")).collect();
    let mut zone = 0;
    for c in children_mut(n).filter(|c| drawing(c)) {
        let lib_uuid = node_uuid(c).map(str::to_owned);
        if let Some(was) = olds.get_mut(&comparable(c)).and_then(Vec::pop) {
            *c = was.clone();
        } else {
            if c.is("zone")
                && let Some(was) = old_zones.get(zone)
            {
                take_children(c, was, &["net", "net_name"]);
            }
            let uuid = uuids.fresh();
            set_uuid(c, &uuid);
        }
        zone += usize::from(c.is("zone"));
        if let (Some(lib_uuid), Some(uuid)) = (lib_uuid, node_uuid(c)) {
            renamed.insert(lib_uuid, uuid.to_owned());
        }
    }
}

/// Merge the `ticad:` extension properties: maps and keys by pad uuid follow the pads.
fn merge_ext(n: &mut Sexpr, old: &Sexpr, keep: Keep, pads: &[(String, String)], renamed: &HashMap<String, String>) {
    const BY_PAD: [&str; 2] = ["ticad:pad_to_die.", "ticad:mask_paste."];
    let new_of = |uuid: &str| renamed.get(uuid).map_or(uuid, String::as_str).to_owned();
    // The library's data under the new pad uuids.
    for p in children_mut(n).filter(|c| is_ext_prop(c)) {
        let name = text_arg(p, 0).to_owned();
        if let Some((prefix, uuid)) = BY_PAD.iter().find_map(|k| name.strip_prefix(k).map(|u| (*k, u))) {
            if let Some(v) = p.as_list_mut().and_then(|l| l.get_mut(1)) {
                *v = Sexpr::Str(format!("{prefix}{}", new_of(uuid)));
            }
        } else if name.starts_with("ticad:padstack")
            && let Some(ext::Value::Map(map)) = ext::Value::decode(text_arg(p, 1))
            && let Some(v) = p.as_list_mut().and_then(|l| l.get_mut(2))
        {
            let map = ext::Value::Map(map.into_iter().map(|(k, value)| (new_of(&k), value)).collect());
            *v = Sexpr::Str(map.encode());
        }
    }
    let new_pad = |old_uuid: &str| pads.iter().find(|(o, _)| o == old_uuid).map(|(_, n)| n.as_str());
    let mut kept = Vec::new();
    for p in old.args().iter().filter(|c| is_ext_prop(c)) {
        let name = text_arg(p, 0);
        let (wanted, key) = if let Some(uuid) = name.strip_prefix(BY_PAD[0]) {
            (false, new_pad(uuid).map(|u| format!("{}{u}", BY_PAD[0])))
        } else if let Some(uuid) = name.strip_prefix(BY_PAD[1]) {
            (keep.overrides, new_pad(uuid).map(|u| format!("{}{u}", BY_PAD[1])))
        } else if name == "ticad:mask_paste" {
            (keep.overrides, Some(name.to_owned()))
        } else if name == ticad_model::footprint::REVISION_PROP || name.starts_with("ticad:padstack") || name == "ticad:heights" || name == ticad_model::footprint::BODIES_PROP {
            (false, Some(name.to_owned()))
        } else {
            (true, Some(name.to_owned()))
        };
        let Some(key) = key else { continue };
        let library = n.args().iter().any(|c| prop_name(c) == Some(key.as_str()));
        // Data the library does not give stays, unless it is the part's own to give.
        let own = name == "ticad:heights" || name == ticad_model::footprint::BODIES_PROP || name.starts_with(BY_PAD[0]);
        if wanted || (own && !library) {
            retain(n, |c| prop_name(c) != Some(key.as_str()));
            let mut p = p.clone();
            if let Some(v) = p.as_list_mut().and_then(|l| l.get_mut(1)) {
                *v = Sexpr::Str(key);
            }
            kept.push(p);
        }
    }
    insert_before(n, |c| c.is("attr") || is_drawn(c), kept);
}
