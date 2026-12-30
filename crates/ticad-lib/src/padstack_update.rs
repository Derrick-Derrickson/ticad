//! Padstack update from the library (REQ_LIB_033, REQ_LIB_034, ARCH_LIB_003): every pad and via
//! that records a library padstack name is compared with the definition of that name and given it
//! again. [`update_padstacks`] returns the operations of one commit and a report of them.
//!
//! Applying a definition records it on the pad or via (`Padstack::applied`). A local override is
//! a property that no longer is what the recorded definition gives. Keeping overrides leaves
//! those as they are and takes every other property from the library, so a value the library
//! set earlier and changes now still follows it; replacing them gives the item the library's
//! definition, set or unset. A dimension that follows an expression is compared by the
//! expression, and is computed again from the size and drill the item ends with. Settings a
//! definition does not hold (clearance, zone connection) are never touched.
//!
//! An item that needs no property changed but records an older definition, as one does after its
//! change was saved back to the library, is given the current record: else what it shares with
//! the library would count as an override and stop following it. The report lists such items
//! apart from the changed padstacks.
//!
//! Without a record (a name set by hand) the only overrides that can be told apart are the
//! settings the item sets over the rules and board defaults: the margins, the paste ratio, the
//! thermal gap and spoke width, the drill tolerance and the protection.

use crate::padstack_expr;
use crate::padstack_lib::{slot_inside, PadstackDef, PadstackError, PadstackKind, PadstackLibs, PadstackScope};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use ticad_core::ops::Op;
use ticad_model::board::{Board, Via};
use ticad_model::footprint::Footprint;
use ticad_model::pad::Pad;
use ticad_model::padstack::{Dependent, Face, LayerExtra, LayerShape, Padstack, PostMachining, Protection};
use ticad_model::layer::LayerId;
use ticad_model::units::Nm;
use ticad_model::Item;

/// Which pads and vias an update looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateScope {
    /// Every pad and via of the board.
    Board,
    /// Those with these UUIDs; a footprint's UUID stands for its pads.
    Items(HashSet<String>),
}

impl UpdateScope {
    fn takes(&self, uuid: &str, footprint: Option<&str>) -> bool {
        match self {
            UpdateScope::Board => true,
            UpdateScope::Items(set) => set.contains(uuid) || footprint.is_some_and(|f| set.contains(f)),
        }
    }
}

/// A pad or via and the properties that changed (or were kept) on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemProperties {
    pub uuid: String,
    /// `U1.3` for a pad, `via UUID` for a via.
    pub item: String,
    pub properties: Vec<&'static str>,
}

/// A padstack the update changes, and the items it was on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedPadstack {
    pub name: String,
    /// The library its definition was read from.
    pub library: PadstackScope,
    pub items: Vec<ItemProperties>,
}

impl ChangedPadstack {
    /// The properties that changed on any item, in the order first met.
    pub fn properties(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        for p in self.items.iter().flat_map(|i| &i.properties) {
            if !out.contains(p) {
                out.push(*p);
            }
        }
        out
    }
}

/// A local override that was kept although the definition differs from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptOverride {
    pub name: String,
    pub uuid: String,
    pub item: String,
    pub properties: Vec<&'static str>,
}

/// An item with no property to change whose record of the definition was out of date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshedRecord {
    pub name: String,
    pub uuid: String,
    pub item: String,
}

/// A recorded name that no library has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingPadstack {
    pub name: String,
    pub items: Vec<String>,
}

/// An item whose definition was found but cannot be used on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedItem {
    pub name: String,
    pub item: String,
    pub reason: String,
}

/// What an update changes (REQ_LIB_034). The preview and the applied update give the same one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    /// By name.
    pub changed: Vec<ChangedPadstack>,
    pub kept: Vec<KeptOverride>,
    /// Items the update only brings the record of up to date.
    pub refreshed: Vec<RefreshedRecord>,
    /// By name.
    pub missing: Vec<MissingPadstack>,
    pub skipped: Vec<SkippedItem>,
}

impl fmt::Display for UpdateReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut lines = Vec::new();
        if self.changed.is_empty() && self.missing.is_empty() && self.skipped.is_empty() {
            if self.kept.is_empty() {
                lines.push("no padstack differs from its library definition".to_owned());
            } else if self.refreshed.is_empty() {
                lines.push("nothing to update".to_owned());
            }
        }
        for c in &self.changed {
            lines.push(format!("padstack {} ({} library): {}", c.name, c.library.as_str(), c.properties().join(", ")));
            lines.extend(c.items.iter().map(|i| format!("\t{}: {}", i.item, i.properties.join(", "))));
        }
        if !self.kept.is_empty() {
            lines.push("kept local overrides:".to_owned());
            lines.extend(self.kept.iter().map(|k| format!("\t{} ({}): {}", k.item, k.name, k.properties.join(", "))));
        }
        if !self.refreshed.is_empty() {
            lines.push("library record updated, no property changes:".to_owned());
            lines.extend(self.refreshed.iter().map(|r| format!("\t{} ({})", r.item, r.name)));
        }
        if !self.missing.is_empty() {
            lines.push("not found in any padstack library:".to_owned());
            lines.extend(self.missing.iter().map(|m| format!("\t{}: {}", m.name, m.items.join(", "))));
        }
        if !self.skipped.is_empty() {
            lines.push("not updated:".to_owned());
            lines.extend(self.skipped.iter().map(|s| format!("\t{} ({}): {}", s.item, s.name, s.reason)));
        }
        f.write_str(&lines.join("\n"))
    }
}

/// The definitions read so far, and the report being built.
struct Update<'a> {
    libs: &'a PadstackLibs,
    read: BTreeMap<String, Result<(PadstackScope, PadstackDef), PadstackError>>,
    changed: BTreeMap<String, ChangedPadstack>,
    missing: BTreeMap<String, Vec<String>>,
    kept: Vec<KeptOverride>,
    refreshed: Vec<RefreshedRecord>,
    skipped: Vec<SkippedItem>,
    ops: Vec<Op>,
}

/// What an item becomes, the overrides it kept, the properties that changed and whether its
/// record of the definition does.
struct Next {
    item: Item,
    kept: Vec<&'static str>,
    changed: Vec<&'static str>,
    stale: bool,
}

impl Update<'_> {
    /// Update the item `uuid`, called `label`, that records `name`; `make` gives what it becomes
    /// under a definition.
    fn item(&mut self, name: &str, uuid: &str, label: String, make: impl FnOnce(&PadstackDef) -> Result<Next, String>) {
        let libs = self.libs;
        let read = self.read.entry(name.to_owned()).or_insert_with(|| libs.resolve(name));
        let skip = |reason: String| SkippedItem { name: name.to_owned(), item: label.clone(), reason };
        let (scope, next) = match read {
            Ok((scope, def)) => (*scope, make(def)),
            Err(PadstackError::NotFound(_)) => return self.missing.entry(name.to_owned()).or_default().push(label),
            Err(e) => return self.skipped.push(skip(e.to_string())),
        };
        let next = match next {
            Ok(n) => n,
            Err(reason) => return self.skipped.push(skip(reason)),
        };
        if !next.kept.is_empty() {
            self.kept.push(KeptOverride { name: name.to_owned(), uuid: uuid.to_owned(), item: label.clone(), properties: next.kept });
        }
        if next.changed.is_empty() {
            if next.stale {
                self.refreshed.push(RefreshedRecord { name: name.to_owned(), uuid: uuid.to_owned(), item: label });
                self.ops.push(Op::Replace(next.item));
            }
            return;
        }
        let entry = self.changed.entry(name.to_owned()).or_insert_with(|| ChangedPadstack { name: name.to_owned(), library: scope, items: Vec::new() });
        entry.items.push(ItemProperties { uuid: uuid.to_owned(), item: label, properties: next.changed });
        self.ops.push(Op::Replace(next.item));
    }
}

/// Give every pad and via in `scope` that records a library padstack name the definition of that
/// name again, the project library's before the global one's (REQ_LIB_033). With
/// `keep_overrides` the items' local overrides stay (see the module's description), else the
/// definition replaces them. Returns the operations of one commit and the report of them
/// (REQ_LIB_034); nothing is changed until they are applied. An item that cannot take its
/// definition is reported and left as it is.
pub fn update_padstacks(board: &Board, libs: &PadstackLibs, scope: &UpdateScope, keep_overrides: bool) -> (Vec<Op>, UpdateReport) {
    let mut u = Update { libs, read: BTreeMap::new(), changed: BTreeMap::new(), missing: BTreeMap::new(), kept: Vec::new(), refreshed: Vec::new(), skipped: Vec::new(), ops: Vec::new() };
    for fp in board.footprints.iter() {
        for pad in &fp.pads {
            let name = pad.padstack.library.as_str();
            if name.is_empty() || !scope.takes(&pad.uuid, Some(&fp.uuid)) {
                continue;
            }
            u.item(name, &pad.uuid, format!("{}.{}", fp.reference, pad.number), |def| {
                let mut next = def.apply_to_footprint_pad(fp, pad, board).map_err(|e| e.to_string())?;
                replace_pad(def, &mut next);
                let kept = if keep_overrides { keep_pad(pad, &pad_base(fp, pad, board)?, &mut next) } else { Vec::new() };
                let next = padstack_expr::resolve(&next).map_err(|e| format!("padstack `{name}`: {e}"))?;
                let changed = pad_changes(pad, &next);
                let stale = next.padstack.applied != pad.padstack.applied;
                Ok(Next { item: Item::Pad(next), kept, changed, stale })
            });
        }
    }
    for via in board.vias.iter() {
        let name = via.padstack.library.as_str();
        if name.is_empty() || !scope.takes(&via.uuid, None) {
            continue;
        }
        u.item(name, &via.uuid, format!("via {}", via.uuid), |def| {
            let mut next = via.clone();
            def.apply_to_via(&mut next, board).map_err(|e| e.to_string())?;
            replace_via(def, &mut next);
            let kept = if keep_overrides { keep_via(via, &via_base(via, board)?, &mut next) } else { Vec::new() };
            let next = padstack_expr::resolve(&next).map_err(|e| format!("padstack `{name}`: {e}"))?;
            if !kept.is_empty() {
                hole_fits(&next)?;
            }
            let changed = via_changes(via, &next);
            let stale = next.padstack.applied != via.padstack.applied;
            Ok(Next { item: Item::Via(next), kept, changed, stale })
        });
    }
    let report = UpdateReport {
        changed: u.changed.into_values().collect(),
        kept: u.kept,
        refreshed: u.refreshed,
        missing: u.missing.into_iter().map(|(name, items)| MissingPadstack { name, items }).collect(),
        skipped: u.skipped,
    };
    (u.ops, report)
}

/// Put the definition's drill tolerance, also an unset one, where applying it keeps the item's.
fn replace_pad(def: &PadstackDef, next: &mut Pad) {
    if let Some(d) = next.drill.as_mut() {
        d.info.tolerance = def.drill.as_ref().and_then(|d| d.tolerance);
    }
}

fn replace_via(def: &PadstackDef, next: &mut Via) {
    next.drill_info.tolerance = def.drill.as_ref().and_then(|d| d.tolerance);
}

/// The definition an item records having been given.
fn recorded(p: &Padstack) -> Option<PadstackDef> {
    PadstackDef::from_text(&p.applied).ok().filter(|d| d.name == p.library)
}

/// `pad` as its recorded definition gives it: where the two differ, the pad was changed since.
/// Without a record, `pad` with the settings it can hold over the rules cleared, so that only
/// those count as changed.
fn pad_base(fp: &Footprint, pad: &Pad, board: &Board) -> Result<Pad, String> {
    if let Some(def) = recorded(&pad.padstack) {
        let mut base = def.apply_to_footprint_pad(fp, pad, board).map_err(|e| e.to_string())?;
        replace_pad(&def, &mut base);
        return Ok(base);
    }
    let mut base = pad.clone();
    base.mask_margin = None;
    base.mask_paste.paste_margin = None;
    base.mask_paste.paste_ratio = None;
    base.thermal_gap = None;
    base.thermal_bridge_width = None;
    if let Some(d) = base.drill.as_mut() {
        d.info.tolerance = None;
    }
    base.padstack.protection = Protection::default();
    for d in [Dependent::Mask, Dependent::Paste, Dependent::ThermalGap] {
        base.padstack.sizing.remove(&d);
    }
    Ok(base)
}

/// [`pad_base`] for a via. Whether the stack still allows the recorded span does not matter.
fn via_base(via: &Via, board: &Board) -> Result<Via, String> {
    let mut base = via.clone();
    if let Some(def) = recorded(&via.padstack)
        && let PadstackKind::Via(layers) = def.kind
    {
        def.set_on_via(layers, &mut base, board).map_err(|e| e.to_string())?;
        replace_via(&def, &mut base);
        return padstack_expr::resolve(&base).map_err(|e| format!("padstack `{}`: {e}", def.name));
    }
    base.drill_info.tolerance = None;
    base.padstack.protection = Protection::default();
    Ok(base)
}

/// Was `mine` changed on the item, and does it differ from what the library gives now?
fn local<T: PartialEq>(mine: &T, base: &T, theirs: &T) -> bool {
    mine != base && mine != theirs
}

/// Keep `mine` in `slot` when it is a local override, and note `name`.
fn keep<T: PartialEq + Clone>(kept: &mut Vec<&'static str>, name: &'static str, mine: &T, base: &T, slot: &mut T) -> bool {
    let is = local(mine, base, slot);
    if is {
        *slot = mine.clone();
        note(kept, name);
    }
    is
}

fn note(kept: &mut Vec<&'static str>, name: &'static str) {
    if !kept.contains(&name) {
        kept.push(name);
    }
}

/// Give `to` the expression `from` has for `d`, or none.
fn copy_sizing(d: Dependent, from: &Padstack, to: &mut Padstack) {
    match from.sizing.get(&d) {
        Some(e) => to.sizing.insert(d, e.clone()),
        None => to.sizing.remove(&d),
    };
}

/// Put back on `next`, which has the library's definition, what `old` overrides of `base`.
fn keep_pad(old: &Pad, base: &Pad, next: &mut Pad) -> Vec<&'static str> {
    let mut kept = Vec::new();
    if keep(&mut kept, "Pad_Type", &old.kind, &base.kind, &mut next.kind) {
        // The layers, net and hole belong to the type.
        (next.layers, next.net, next.pos) = (old.layers, old.net, old.pos);
        next.drill = old.drill.clone();
    }
    keep(&mut kept, "Shape", &old.shape, &base.shape, &mut next.shape);
    keep(&mut kept, "Size", &old.size, &base.size, &mut next.size);
    if let (Some(mine), Some(was), Some(theirs)) = (&old.drill, &base.drill, next.drill.as_mut()) {
        keep(&mut kept, "Drill", &mine.size, &was.size, &mut theirs.size);
        if keep(&mut kept, "Drill_Offset", &mine.offset, &was.offset, &mut theirs.offset) {
            // The copper stays where it is about the hole.
            next.pos = old.pos;
        }
        keep(&mut kept, "Drill_Tolerance", &mine.info.tolerance, &was.info.tolerance, &mut theirs.info.tolerance);
    }
    let mut dimension = |name, d, mine: Option<Nm>, was: Option<Nm>, slot: &mut Option<Nm>, ps: &mut Padstack| {
        // One that follows an expression is what its expression says, not its number.
        fn given(v: Option<Nm>, e: Option<&String>) -> (Option<Nm>, Option<&String>) {
            (if e.is_some() { None } else { v }, e)
        }
        let is = local(&given(mine, old.padstack.sizing.get(&d)), &given(was, base.padstack.sizing.get(&d)), &given(*slot, ps.sizing.get(&d)));
        if is {
            *slot = mine;
            copy_sizing(d, &old.padstack, ps);
            note(&mut kept, name);
        }
    };
    dimension("Mask_Margin", Dependent::Mask, old.mask_margin, base.mask_margin, &mut next.mask_margin, &mut next.padstack);
    dimension("Paste_Margin", Dependent::Paste, old.mask_paste.paste_margin, base.mask_paste.paste_margin, &mut next.mask_paste.paste_margin, &mut next.padstack);
    dimension("Thermal_Gap", Dependent::ThermalGap, old.thermal_gap, base.thermal_gap, &mut next.thermal_gap, &mut next.padstack);
    keep(&mut kept, "Paste_Ratio", &old.mask_paste.paste_ratio, &base.mask_paste.paste_ratio, &mut next.mask_paste.paste_ratio);
    keep(&mut kept, "Thermal_Width", &old.thermal_bridge_width, &base.thermal_bridge_width, &mut next.thermal_bridge_width);
    keep_padstack(&mut kept, &old.padstack, &base.padstack, &mut next.padstack);
    kept
}

fn keep_via(old: &Via, base: &Via, next: &mut Via) -> Vec<&'static str> {
    let mut kept = Vec::new();
    keep(&mut kept, "Size", &old.size, &base.size, &mut next.size);
    keep(&mut kept, "Drill", &old.drill, &base.drill, &mut next.drill);
    keep(&mut kept, "Drill_Tolerance", &old.drill_info.tolerance, &base.drill_info.tolerance, &mut next.drill_info.tolerance);
    keep(&mut kept, "Layers", &old.layers, &base.layers, &mut next.layers);
    keep_padstack(&mut kept, &old.padstack, &base.padstack, &mut next.padstack);
    // A slot is drilled with its width.
    if kept.contains(&"Slot")
        && let Some(s) = next.padstack.slot
    {
        next.drill = s.width;
    }
    kept
}

/// The kept and the library's settings of a via must still leave copper around the hole.
fn hole_fits(via: &Via) -> Result<(), String> {
    let pad = via.padstack.layers.iter().map(|(_, s)| s.size.0.min(s.size.1)).fold(via.size, Nm::min);
    if via.drill >= pad {
        return Err("the drill would not be smaller than the pad with the local overrides kept".to_owned());
    }
    if let Some(s) = via.padstack.slot {
        if s.width != via.drill {
            return Err("the drill would not be the slot's width with the local overrides kept".to_owned());
        }
        if !slot_inside(s, pad) {
            return Err("the slot would not be inside the pad with the local overrides kept".to_owned());
        }
    }
    Ok(())
}

fn layer_size(p: &Padstack, l: LayerId) -> Option<&LayerShape> {
    p.layers.iter().find(|(x, _)| *x == l).map(|(_, s)| s)
}

fn extra(p: &Padstack, l: LayerId) -> LayerExtra {
    p.extra.iter().find(|(x, _)| *x == l).map(|(_, e)| e.clone()).unwrap_or_default()
}

/// A per-layer shape as it is compared: the size an expression gives is the expression's.
fn given_shape(shape: Option<&LayerShape>, expr: Option<&String>) -> (Option<LayerShape>, Option<String>) {
    let shape = shape.cloned().map(|s| if expr.is_some() { LayerShape { size: (0, 0), ..s } } else { s });
    (shape, expr.cloned())
}

/// The layers either padstack has an entry or an expression for, `entries` giving the former.
fn layers_of(all: [&Padstack; 3], entries: impl Fn(&Padstack) -> Vec<LayerId>, expr: impl Fn(Dependent) -> Option<LayerId>) -> BTreeMap<u8, LayerId> {
    all.iter().flat_map(|p| entries(p).into_iter().chain(p.sizing.keys().filter_map(|d| expr(*d)))).map(|l| (l.0, l)).collect()
}

/// [`keep_pad`] for what both kinds hold in their padstack.
fn keep_padstack(kept: &mut Vec<&'static str>, old: &Padstack, base: &Padstack, next: &mut Padstack) {
    keep_layer_sizes(kept, old, base, next);
    keep_extra(kept, old, base, next);
    keep(kept, "Back_Drill", &old.back_drill.top, &base.back_drill.top, &mut next.back_drill.top);
    keep(kept, "Back_Drill", &old.back_drill.bottom, &base.back_drill.bottom, &mut next.back_drill.bottom);
    for face in [Face::Top, Face::Bottom] {
        let mine = machining(old, face);
        if local(&mine, &machining(base, face), &machining(next, face)) {
            next.post_machining.retain(|m| m.face != face);
            next.post_machining.extend(mine.into_iter().cloned());
            note(kept, "Post_Machining");
        }
    }
    keep(kept, "Protection", &old.protection.top, &base.protection.top, &mut next.protection.top);
    keep(kept, "Protection", &old.protection.bottom, &base.protection.bottom, &mut next.protection.bottom);
    keep(kept, "Slot", &old.slot, &base.slot, &mut next.slot);
}

fn machining(p: &Padstack, face: Face) -> Vec<&PostMachining> {
    p.post_machining.iter().filter(|m| m.face == face).collect()
}

/// The padstack mode and the per-layer sizes. A mode of the item's own keeps its layers too, and
/// so does a layer of its own that the library's mode could not hold.
fn keep_layer_sizes(kept: &mut Vec<&'static str>, old: &Padstack, base: &Padstack, next: &mut Padstack) {
    let layers = layers_of(
        [old, base, next],
        |p| p.layers.iter().map(|(l, _)| *l).collect(),
        |d| match d {
            Dependent::LayerSize(l) => Some(l),
            _ => None,
        },
    );
    let given = |p: &Padstack, l: LayerId| given_shape(layer_size(p, l), p.sizing.get(&Dependent::LayerSize(l)));
    let mine: Vec<LayerId> = layers.values().copied().filter(|l| local(&given(old, *l), &given(base, *l), &given(next, *l))).collect();
    let whole = local(&old.mode, &base.mode, &next.mode) || (!mine.is_empty() && old.mode != next.mode);
    if whole {
        if old.mode != next.mode {
            note(kept, "Pad_Mode");
        }
        if layers.values().any(|l| given(old, *l) != given(next, *l)) {
            note(kept, "Layer_Size");
        }
        next.mode = old.mode;
        next.layers = old.layers.clone();
        for l in layers.values() {
            copy_sizing(Dependent::LayerSize(*l), old, next);
        }
        return;
    }
    for l in mine {
        next.layers.retain(|(x, _)| *x != l);
        next.layers.extend(layer_size(old, l).map(|s| (l, s.clone())));
        copy_sizing(Dependent::LayerSize(l), old, next);
        note(kept, "Layer_Size");
    }
}

/// The anti-pad, thermal and keep-out shapes, layer by layer.
fn keep_extra(kept: &mut Vec<&'static str>, old: &Padstack, base: &Padstack, next: &mut Padstack) {
    let layers = layers_of(
        [old, base, next],
        |p| p.extra.iter().map(|(l, _)| *l).collect(),
        |d| match d {
            Dependent::AntiPad(l) => Some(l),
            _ => None,
        },
    );
    for &l in layers.values() {
        let (mine, was, mut slot) = (extra(old, l), extra(base, l), extra(next, l));
        let anti = |e: &LayerExtra, p: &Padstack| given_shape(e.anti_pad.as_ref(), p.sizing.get(&Dependent::AntiPad(l)));
        if local(&anti(&mine, old), &anti(&was, base), &anti(&slot, next)) {
            slot.anti_pad = mine.anti_pad.clone();
            copy_sizing(Dependent::AntiPad(l), old, next);
            note(kept, "Anti_Pad");
        }
        keep(kept, "Thermal_Shape", &mine.thermal, &was.thermal, &mut slot.thermal);
        keep(kept, "Keepout", &mine.keepout, &was.keepout, &mut slot.keepout);
        next.extra.retain(|(x, _)| *x != l);
        if slot != LayerExtra::default() {
            next.extra.push((l, slot));
        }
    }
}

/// The names of the pairs that differ.
fn differing(list: &[(&'static str, bool)]) -> Vec<&'static str> {
    list.iter().filter(|(_, same)| !same).map(|(name, _)| *name).collect()
}

fn pad_changes(a: &Pad, b: &Pad) -> Vec<&'static str> {
    let drill = |p: &Pad| p.drill.as_ref().map(|d| (d.size, d.offset, d.info.tolerance));
    let (x, y) = (drill(a), drill(b));
    let mut out = differing(&[
        ("Pad_Type", a.kind == b.kind),
        ("Shape", a.shape == b.shape),
        ("Size", a.size == b.size),
        ("Position", a.pos == b.pos),
        ("Drill", x.map(|d| d.0) == y.map(|d| d.0)),
        ("Drill_Offset", x.map(|d| d.1) == y.map(|d| d.1)),
        ("Drill_Tolerance", x.and_then(|d| d.2) == y.and_then(|d| d.2)),
        ("Layers", a.layers == b.layers),
        ("Net", a.net == b.net),
        ("Mask_Margin", a.mask_margin == b.mask_margin),
        ("Paste_Margin", a.mask_paste.paste_margin == b.mask_paste.paste_margin),
        ("Paste_Ratio", a.mask_paste.paste_ratio == b.mask_paste.paste_ratio),
        ("Thermal_Gap", a.thermal_gap == b.thermal_gap),
        ("Thermal_Width", a.thermal_bridge_width == b.thermal_bridge_width),
    ]);
    out.extend(padstack_changes(&a.padstack, &b.padstack));
    out
}

fn via_changes(a: &Via, b: &Via) -> Vec<&'static str> {
    let mut out = differing(&[
        ("Size", a.size == b.size),
        ("Drill", a.drill == b.drill),
        ("Drill_Tolerance", a.drill_info.tolerance == b.drill_info.tolerance),
        ("Layers", a.layers == b.layers),
    ]);
    out.extend(padstack_changes(&a.padstack, &b.padstack));
    out
}

/// What differs between two padstacks. The order of the per-layer entries says nothing.
fn padstack_changes(a: &Padstack, b: &Padstack) -> Vec<&'static str> {
    let layers = |p: &Padstack| -> BTreeMap<u8, LayerShape> { p.layers.iter().map(|(l, s)| (l.0, s.clone())).collect() };
    let extra = |p: &Padstack, pick: usize| -> BTreeMap<u8, LayerShape> {
        p.extra.iter().filter_map(|(l, e)| [&e.anti_pad, &e.thermal, &e.keepout][pick].clone().map(|s| (l.0, s))).collect()
    };
    differing(&[
        ("Pad_Mode", a.mode == b.mode),
        ("Layer_Size", layers(a) == layers(b)),
        ("Anti_Pad", extra(a, 0) == extra(b, 0)),
        ("Thermal_Shape", extra(a, 1) == extra(b, 1)),
        ("Keepout", extra(a, 2) == extra(b, 2)),
        ("Back_Drill", a.back_drill == b.back_drill),
        ("Post_Machining", [Face::Top, Face::Bottom].iter().all(|f| machining(a, *f) == machining(b, *f))),
        ("Protection", a.protection == b.protection),
        ("Slot", a.slot == b.slot),
        ("Sizing", a.sizing == b.sizing),
    ])
}
