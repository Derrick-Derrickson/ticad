//! A library from a board's footprints (T3.090, REQ_LIB_078, ARCH_LIB_001).
//!
//! The files are made from the board's own `footprint` nodes, which already hold the part in its
//! own frame, so 3D models, custom pads and nodes the model does not hold are kept, and no
//! coordinate is rounded. A node is turned to angle 0, a back-side one is mirrored to the front,
//! and what belongs to the placed instance (position, nets, sheet and symbol data, fields copied
//! from the symbol) is removed. [`normalise`] does the same to a model footprint.

use crate::library::{LibError, LibId};
use crate::ops;
use crate::pretty::PrettyLibrary;
use std::collections::{BTreeSet, HashMap, VecDeque};
use ticad_core::ops::{flip_footprint_in_place, norm_angle, place_footprint_in_place, FlipAxis};
use ticad_core::session::Session;
use ticad_model::ext;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::units::{fmt_mm, parse_mm};
use ticad_model::{Footprint, GraphicGeom, LayerId, NetId, PadShape, Point};
use ticad_sexpr::{FormatMode, Sexpr};

/// What to do when the library already has a different footprint under a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashPolicy {
    /// Leave the library's footprint and do not export the board's.
    Skip,
    /// Replace the library's footprint.
    Overwrite,
    /// Keep both: the board's is written as `name_2`, `name_3`, ...
    Rename,
}

impl ClashPolicy {
    pub fn parse(s: &str) -> Option<ClashPolicy> {
        match s.trim().to_ascii_lowercase().as_str() {
            "skip" => Some(ClashPolicy::Skip),
            "overwrite" => Some(ClashPolicy::Overwrite),
            "rename" => Some(ClashPolicy::Rename),
            _ => None,
        }
    }
}

/// A placed footprint and the library item that holds it.
#[derive(Clone, Debug)]
pub struct Placed {
    pub reference: String,
    pub name: String,
}

/// A footprint written under another name than its own.
#[derive(Clone, Debug)]
pub struct Renamed {
    pub from: String,
    pub to: String,
    /// The placed footprints it came from.
    pub references: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct HarvestReport {
    /// Items written, one for each distinct footprint.
    pub written: Vec<String>,
    /// Items the library already held with the same content.
    pub unchanged: Vec<String>,
    /// Names not exported because of [`ClashPolicy::Skip`].
    pub skipped: Vec<String>,
    pub renamed: Vec<Renamed>,
    /// References that could not be exported, and why.
    pub failed: Vec<(String, String)>,
    /// The footprints now in the library, in board order.
    pub placed: Vec<Placed>,
}

/// The name a placed footprint takes as a library item.
fn item_name(f: &Footprint) -> String {
    let own = LibId::split(&f.lib_id).1;
    let own = if own.trim().is_empty() { f.value.as_str() } else { own };
    let clean: String = own.chars().map(|c| if c.is_control() || "/\\:<>\"|?*".contains(c) { '_' } else { c }).collect();
    match clean.trim() {
        "" | "." | ".." => "footprint".to_owned(),
        s => s.to_owned(),
    }
}

/// `placed` as a library footprint: at the origin, unrotated, on the front, without instance data.
/// Pad uuids are kept. Front and back layers are paired as KiCad pairs them.
pub fn normalise(placed: &Footprint) -> Footprint {
    normalise_with(placed, &LayerPairs::default())
}

pub(crate) fn normalise_with(placed: &Footprint, pairs: &LayerPairs) -> Footprint {
    let mut f = placed.clone();
    if f.layer == LayerId::B_CU {
        flip_footprint_in_place(&mut f, FlipAxis::TopBottom, pairs);
        // What the board flip does not carry over.
        for z in &mut f.zones {
            z.layers = z.layers.iter().fold(Default::default(), |mut set: ticad_model::LayerSet, l| {
                set.insert(pairs.partner(l));
                set
            });
            for p in z.outline.iter_mut().flatten() {
                p.y = -p.y;
            }
        }
        for b in &mut f.barcodes {
            (b.at.y, b.angle, b.layer) = (-b.at.y, norm_angle(-b.angle), pairs.partner(b.layer));
        }
        let swap = |s: &mut ticad_model::pad::SideSetting| std::mem::swap(&mut s.front, &mut s.back);
        swap(&mut f.mask_paste.mask_on);
        swap(&mut f.mask_paste.paste_on);
        for p in &mut f.pads {
            swap(&mut p.mask_paste.mask_on);
            swap(&mut p.mask_paste.paste_on);
            std::mem::swap(&mut p.padstack.protection.top, &mut p.padstack.protection.bottom);
            // The pad's own shape is the front one.
            if let Some((l, other)) = p.padstack.layers.iter_mut().find(|(l, _)| *l == LayerId::F_CU) {
                std::mem::swap(&mut p.shape, &mut other.shape);
                std::mem::swap(&mut p.size, &mut other.size);
                *l = LayerId::B_CU;
            }
        }
    }
    place_footprint_in_place(&mut f, Point::default(), 0.0);

    let name = item_name(&f);
    let linked = !f.symbol_path.is_empty();
    if linked {
        // These come from the schematic symbol.
        if f.field("Description").is_some_and(|d| d.text == f.description) {
            f.description.clear();
        }
        f.datasheet.clear();
    }
    let mut texts = Vec::new();
    f.fields.retain_mut(|field| {
        let new = match field.name.as_str() {
            "Reference" => Some("REF**".to_owned()),
            "Value" => Some(name.clone()),
            ticad_model::footprint::REVISION_PROP => None,
            // The bodies are part of the footprint, not of the instance.
            ticad_model::footprint::BODIES_PROP => Some(field.text.clone()),
            "Datasheet" | "Description" if linked => Some(String::new()),
            _ if linked => None,
            _ => Some(field.text.clone()),
        };
        texts.push((field.layer, field.text.clone(), new.clone()));
        if let Some(t) = &new {
            field.text.clone_from(t);
        }
        new.is_some()
    });
    // A visible field is also a text among the graphics.
    f.graphics.retain_mut(|g| {
        g.net = NetId::NONE;
        let GraphicGeom::Text { item, .. } = &mut g.geom else { return true };
        match texts.iter().find(|(layer, old, _)| *layer == g.layer && *old == item.text) {
            Some((_, _, Some(new))) => item.text.clone_from(new),
            Some((_, _, None)) => return false,
            None => {}
        }
        true
    });
    for p in &mut f.pads {
        p.net = NetId::NONE;
        p.pin_function = None;
        p.pin_type = None;
        p.unused.zone_connections = Default::default();
    }
    for z in &mut f.zones {
        z.net = NetId::NONE;
        z.fills = Default::default();
    }
    f.reference = "REF**".to_owned();
    f.value.clone_from(&name);
    f.lib_id = name;
    f.locked = false;
    f.attrs.dnp = false;
    f.component_class.clear();
    f.embed_orientation = None;
    f.sheet_path.clear();
    f.symbol_path.clear();
    f.uuid.clear();
    f
}

// ---- the same on the s-expression node ----

pub(crate) fn atom(s: impl Into<String>) -> Sexpr {
    Sexpr::Atom(s.into())
}

pub(crate) fn text_arg(node: &Sexpr, i: usize) -> &str {
    node.arg(i).and_then(|a| a.as_str()).unwrap_or_default()
}

pub(crate) fn retain(node: &mut Sexpr, keep: impl FnMut(&Sexpr) -> bool) {
    if let Some(list) = node.as_list_mut() {
        list.retain(keep);
    }
}

pub(crate) fn children_mut(node: &mut Sexpr) -> impl Iterator<Item = &mut Sexpr> {
    node.as_list_mut().into_iter().flatten()
}

/// Move a footprint zone's points from board coordinates into the footprint's frame.
pub(crate) fn localise(node: &mut Sexpr, pos: Point, angle: f64) {
    if matches!(node.head(), Some("xy" | "start" | "mid" | "end"))
        && let (Some(x), Some(y)) = (parse_mm(text_arg(node, 0)), parse_mm(text_arg(node, 1)))
        && let Some(list) = node.as_list_mut()
    {
        let p = (Point::new(x, y) - pos).rotated(-angle);
        (list[1], list[2]) = (atom(fmt_mm(p.x)), atom(fmt_mm(p.y)));
    }
    for c in children_mut(node) {
        localise(c, pos, angle);
    }
}

/// Make the absolute angle of a pad or text relative to the footprint, mirrored for the back.
fn unrotate(node: &mut Sexpr, angle: f64, back: bool) {
    let pad = node.is("pad");
    let turn = |a: f64| {
        let r = norm_angle(a - angle);
        norm_angle(match (back, pad) {
            (false, _) => r,
            (true, true) => -r,
            // KiCad's text rule (`FlipAxis::text_angle`).
            (true, false) => 180.0 - r,
        })
    };
    if node.is("fp_text_box") {
        let a = node.child("angle").and_then(|a| a.arg(0)).and_then(|a| a.as_f64()).unwrap_or(0.0);
        retain(node, |c| !c.is("angle"));
        if turn(a) != 0.0
            && let Some(list) = node.as_list_mut()
        {
            list.push(Sexpr::List(vec![atom("angle"), atom(turn(a).to_string())]));
        }
        return;
    }
    let Some(at) = node.child_mut("at").and_then(Sexpr::as_list_mut) else { return };
    let old = at.get(3).and_then(|a| a.as_f64());
    let new = turn(old.unwrap_or(0.0));
    if old.is_some() {
        at.remove(3);
    }
    if new != 0.0 || (old.is_some() && !pad) {
        at.insert(3.min(at.len()), atom(new.to_string()));
    }
}

/// Exchange the pad's own shape with its back-side padstack entry.
pub(crate) fn swap_padstack(pad: &mut Sexpr) {
    const PARTS: [&str; 5] = ["size", "roundrect_rratio", "chamfer_ratio", "chamfer", "rect_delta"];
    let part = |c: &Sexpr| c.head().is_some_and(|h| PARTS.contains(&h));
    let Some(list) = pad.as_list_mut() else { return };
    let Some(stack) = list.iter().position(|c| c.is("padstack")) else { return };
    let Some(entry) = list[stack].as_list_mut().and_then(|l| l.iter_mut().find(|c| c.is("layer") && text_arg(c, 0) == "B.Cu")) else { return };
    let Some(mut other) = entry.as_list().map(<[Sexpr]>::to_vec) else { return };
    let theirs: Vec<Sexpr> = other.iter().filter(|c| part(c)).cloned().collect();
    other.retain(|c| !part(c));
    let ours: Vec<Sexpr> = list.iter().filter(|c| part(c)).cloned().collect();
    if let Some(shape) = other.iter_mut().find(|c| c.is("shape")).and_then(Sexpr::as_list_mut)
        && shape.len() > 1
        && list.len() > 3
    {
        std::mem::swap(&mut shape[1], &mut list[3]);
    }
    other.extend(ours);
    if let Some(entry) = list[stack].as_list_mut().and_then(|l| l.iter_mut().find(|c| c.is("layer") && text_arg(c, 0) == "B.Cu")) {
        *entry = Sexpr::List(other);
    }
    list.retain(|c| !part(c));
    list.extend(theirs);
}

fn toggle_mirror(text: &mut Sexpr) {
    if text.child("effects").is_none()
        && let Some(list) = text.as_list_mut()
    {
        list.push(Sexpr::List(vec![atom("effects")]));
    }
    let Some(effects) = text.child_mut("effects") else { return };
    if effects.child("justify").is_none()
        && let Some(list) = effects.as_list_mut()
    {
        list.push(Sexpr::List(vec![atom("justify")]));
    }
    if let Some(justify) = effects.child_mut("justify").and_then(Sexpr::as_list_mut) {
        let n = justify.len();
        justify.retain(|w| w.as_str() != Some("mirror"));
        if justify.len() == n {
            justify.push(atom("mirror"));
        }
    }
    retain(effects, |c| !(c.is("justify") && c.args().is_empty()));
}

/// Mirror a node of a back-side footprint to the front: y is negated in its own frame and the
/// front and back layers trade places. 3D models stay as they are, as in KiCad.
pub(crate) fn mirror(node: &mut Sexpr, pairs: &LayerPairs) {
    let Some(head) = node.head().map(str::to_owned) else { return };
    let partner = |s: &str| LayerId::from_name(s).map(|l| pairs.partner(l));
    match head.as_str() {
        "model" => return,
        // The `layer` entries of a padstack keep their names: their contents are mirrored.
        "padstack" => {
            for entry in children_mut(node).filter(|c| c.is("layer")) {
                children_mut(entry).for_each(|c| mirror(c, pairs));
            }
            return;
        }
        "at" | "start" | "end" | "mid" | "center" | "xy" | "offset" | "rect_delta" => {
            if let Some(y) = node.as_list_mut().and_then(|l| l.get_mut(2))
                && let Some(v) = y.as_str()
                && v.parse::<f64>().is_ok_and(|v| v != 0.0)
            {
                *y = atom(v.strip_prefix('-').map_or_else(|| format!("-{v}"), str::to_owned));
            }
        }
        "layer" | "layers" | "private_layers" | "zone_layer_connections" => {
            for c in children_mut(node).skip(1) {
                match c {
                    Sexpr::Atom(s) | Sexpr::Str(s) => {
                        if let Some(l) = partner(s) {
                            *s = l.name();
                        }
                    }
                    Sexpr::List(_) => {}
                }
            }
        }
        "chamfer" => {
            for c in children_mut(node).skip(1) {
                if let Sexpr::Atom(s) = c {
                    *s = match s.split_once('_') {
                        Some(("top", side)) => format!("bottom_{side}"),
                        Some(("bottom", side)) => format!("top_{side}"),
                        _ => s.clone(),
                    };
                }
            }
        }
        "front_post_machining" | "back_post_machining" => {
            if let Some(h) = node.as_list_mut().and_then(|l| l.first_mut()) {
                *h = atom(if head == "front_post_machining" { "back_post_machining" } else { "front_post_machining" });
            }
        }
        "margins" => {
            if let Some(list) = node.as_list_mut().filter(|l| l.len() > 4) {
                list.swap(2, 4);
            }
        }
        // KiCad exchanges the ends of an arc when it mirrors it.
        "fp_arc" | "gr_arc" => {
            if let (Some(a), Some(b)) = (node.child("start").map(|c| c.args().to_vec()), node.child("end").map(|c| c.args().to_vec())) {
                for (name, args) in [("start", b), ("end", a)] {
                    if let Some(c) = node.child_mut(name) {
                        *c = Sexpr::List([vec![atom(name)], args].concat());
                    }
                }
            }
        }
        "fp_text" | "fp_text_box" | "property" => {
            let paired = node.child_str("layer").and_then(|s| LayerId::from_name(s).map(|l| pairs.partner(l) != l));
            if paired == Some(true) {
                toggle_mirror(node);
            }
        }
        _ => {}
    }
    children_mut(node).for_each(|c| mirror(c, pairs));
}

/// Exchange the front and back switches held in an extension property.
pub(crate) fn swap_sides(property: &mut Sexpr) {
    let Some(ext::Value::Map(map)) = ext::Value::decode(text_arg(property, 1)) else { return };
    let other = |k: String| match k.split_once('_') {
        Some((what, "front")) => format!("{what}_back"),
        Some((what, "back")) => format!("{what}_front"),
        _ => k,
    };
    let swapped = ext::Value::Map(map.into_iter().map(|(k, v)| (other(k), v)).collect());
    if let Some(v) = property.as_list_mut().and_then(|l| l.get_mut(2)) {
        *v = Sexpr::Str(swapped.encode());
    }
}

/// The library form of `node`, the board node of the placed footprint `fp`. Its name and value are
/// given by [`named`].
fn library_node(node: &Sexpr, fp: &Footprint, pairs: &LayerPairs, version: u32) -> Sexpr {
    let back = fp.layer == LayerId::B_CU;
    let linked = !fp.symbol_path.is_empty();
    let mut n = node.clone();
    ops::strip_instance_data(&mut n);
    retain(&mut n, |c| {
        const DROP: [&str; 10] = ["locked", "placed", "uuid", "tstamp", "tedit", "component_classes", "units", "variant", "version", "generator"];
        !c.head().is_some_and(|h| DROP.contains(&h) || h == "generator_version") && !matches!(c.as_str(), Some("locked" | "placed"))
    });
    let from_symbol = n.children("property").find(|p| text_arg(p, 0) == "Description").map(|p| text_arg(p, 1).to_owned());
    retain(&mut n, |c| {
        if linked && c.is("descr") {
            return Some(text_arg(c, 0)) != from_symbol.as_deref();
        }
        if !c.is("property") {
            return true;
        }
        match text_arg(c, 0) {
            "ticad:revision" | "ticad:embed" | "Sheetname" | "Sheetfile" | "Sheet name" | "Sheet file" => false,
            name => !linked || name.starts_with(ext::PREFIX) || matches!(name, "Reference" | "Value" | "Datasheet" | "Description"),
        }
    });
    for c in children_mut(&mut n) {
        match c.head() {
            Some("property") if linked && matches!(text_arg(c, 0), "Datasheet" | "Description") => {
                if let Some(v) = c.as_list_mut().and_then(|l| l.get_mut(2)) {
                    *v = Sexpr::Str(String::new());
                }
            }
            Some("property") if back && text_arg(c, 0).starts_with(ext::PREFIX) => swap_sides(c),
            Some("attr") => retain(c, |w| w.as_str() != Some("dnp")),
            Some("pad") => retain(c, |w| !w.is("teardrops") && !w.is("zone_layer_connections")),
            Some("zone") => {
                retain(c, |w| !w.head().is_some_and(|h| matches!(h, "net" | "net_name" | "filled_polygon" | "fill_segments")));
                localise(c, fp.pos, fp.angle);
            }
            _ => {}
        }
        // A text box has no `at`, and no `angle` when it is zero.
        let turned = c.is("fp_text_box") || (matches!(c.head(), Some("pad" | "property" | "fp_text")) && c.child("at").is_some());
        if turned && (back || fp.angle != 0.0) {
            unrotate(c, fp.angle, back);
        }
        if back && c.is("pad") {
            swap_padstack(c);
        }
    }
    retain(&mut n, |c| !(c.is("attr") && c.args().is_empty()));
    if back {
        mirror(&mut n, pairs);
        // The per-pad extension properties that hold layers or sides.
        let _ = ticad_model::padstack::write_footprint(&mut n, &normalise_with(fp, pairs));
    }
    if let Some(list) = n.as_list_mut() {
        list[0] = atom("footprint");
        let at = 2.min(list.len());
        list.insert(at, Sexpr::List(vec![atom("generator"), Sexpr::Str("ticad".into())]));
        list.insert(at, Sexpr::List(vec![atom("version"), atom(version.to_string())]));
    }
    n
}

/// The file of `node` under the item name `name`, which is also its value.
fn named(node: &Sexpr, name: &str) -> String {
    let mut n = node.clone();
    if let Some(v) = n.as_list_mut().and_then(|l| l.get_mut(1)) {
        *v = Sexpr::Str(name.to_owned());
    }
    for c in children_mut(&mut n) {
        let value = (c.is("property") && text_arg(c, 0) == "Value") || (c.is("fp_text") && text_arg(c, 0) == "value");
        if value && let Some(v) = c.as_list_mut().and_then(|l| l.get_mut(2)) {
            *v = Sexpr::Str(name.to_owned());
        }
    }
    ticad_sexpr::to_kicad_string(&n, FormatMode::Normal)
}

// ---- what makes two footprints the same ----

/// A node as comparable text: no uuids, numbers to 100 nm (KiCad's own rounding when it turns a
/// part is smaller), and the parts of the footprint and of each child in sorted order.
pub(crate) fn canonical(node: &Sexpr, depth: usize) -> String {
    let list = match node {
        Sexpr::Atom(s) => return s.parse::<f64>().map_or_else(|_| s.clone(), |v| ((v * 1e4).round() as i64).to_string()),
        Sexpr::Str(s) => return format!("{s:?}"),
        Sexpr::List(l) => l,
    };
    let mut node = node.clone();
    let head = node.head().unwrap_or_default().to_owned();
    match head.as_str() {
        "layers" => {
            let mut names: Vec<String> = list.iter().skip(1).map(|a| canonical(a, depth + 1)).collect();
            names.sort();
            return format!("(layers {})", names.join(" "));
        }
        "pad" | "fp_text" | "fp_text_box" => {
            // A text is kept upright, so half a turn does not tell two apart.
            let turn = if head == "pad" { 360.0 } else { 180.0 };
            if let Some(at) = node.child_mut("at").and_then(Sexpr::as_list_mut)
                && let Some(a) = at.get(3).and_then(|a| a.as_f64())
            {
                at[3] = atom(a.rem_euclid(turn).to_string());
                if a.rem_euclid(turn) == 0.0 {
                    at.remove(3);
                }
            }
        }
        _ => {}
    }
    let ends = |h: &str| h.ends_with("_line") || h.ends_with("_arc") || h.ends_with("_rect");
    let mut parts: Vec<String> = Vec::new();
    let mut atoms = vec![];
    let mut pair = vec![];
    for c in node.as_list().unwrap_or_default() {
        let ignored = matches!(c.head(), Some("uuid" | "tstamp" | "version" | "generator" | "generator_version" | "locked" | "group"))
            || (c.is("property") && depth == 0)
            || (c.is("fp_text") && matches!(text_arg(c, 0), "reference" | "value"))
            || (matches!(c.head(), Some("remove_unused_layers" | "keep_end_layers")) && text_arg(c, 0) == "no");
        match c {
            _ if ignored => {}
            Sexpr::List(_) if ends(&head) && matches!(c.head(), Some("start" | "end")) => {
                pair.push(c.args().iter().map(|a| canonical(a, depth + 1)).collect::<Vec<_>>().join(" "));
            }
            Sexpr::List(_) => parts.push(canonical(c, depth + 1)),
            _ => atoms.push(canonical(c, depth + 1)),
        }
    }
    // The order of the points of an outline matters; the order of a node's settings does not.
    if depth < 2 && head != "pts" {
        parts.sort();
    }
    pair.sort();
    format!("({} {} {})", atoms.join(" "), pair.join(","), parts.join(""))
}

/// The content of a footprint file: two files with one key hold the same footprint.
fn content_key(text: &str) -> Result<String, String> {
    let tree = ticad_sexpr::parse(text).map_err(|e| e.to_string())?;
    let (f, _) = ticad_model::read::read_footprint_file(text).map_err(|e| e.to_string())?;
    // The extension properties are keyed by pad uuid, so their content is taken from the model.
    let pads: Vec<_> = f.pads.iter().map(|p| (&p.padstack.extra, &p.padstack.protection, &p.mask_paste, p.pad_to_die)).collect();
    let mut node = tree;
    if let Some(name) = node.as_list_mut().and_then(|l| l.get_mut(1)) {
        *name = Sexpr::Str(String::new());
    }
    Ok(format!("{}{:?}{:?}{pads:?}", canonical(&node, 0), f.heights, f.mask_paste))
}

// ---- the export ----

struct Variant {
    key: String,
    node: Sexpr,
    /// The placed footprints with this content: their place on the board and their reference.
    members: Vec<(usize, String)>,
}

/// The footprint nodes of a board tree by uuid, in file order where uuids repeat.
pub(crate) fn nodes_by_uuid(tree: &Sexpr) -> HashMap<&str, VecDeque<&Sexpr>> {
    let mut map: HashMap<&str, VecDeque<&Sexpr>> = HashMap::new();
    for node in tree.args().iter().filter(|c| c.is("footprint") || c.is("module")) {
        map.entry(node.child_str("uuid").unwrap_or("")).or_default().push_back(node);
    }
    map
}

/// Write each distinct footprint of the board (only those whose uuid is in `only`, when given)
/// into `lib`, which must exist and be writable. Footprints of one name and different content are
/// all kept, under `name_2` and so on. The files are written together, or none of them.
pub fn harvest(session: &Session, only: Option<&BTreeSet<String>>, lib: &PrettyLibrary, clash: ClashPolicy) -> Result<HarvestReport, LibError> {
    ops::check_editable(lib)?;
    let board = &session.board;
    let tree = session.current_tree();
    let mut nodes = nodes_by_uuid(&tree);
    let mut loaded = nodes_by_uuid(session.tree());
    let mut report = HarvestReport::default();
    let mut groups: Vec<(String, Vec<Variant>)> = Vec::new();
    let mut group_of: HashMap<String, usize> = HashMap::new();
    for (index, fp) in board.footprints.iter().enumerate() {
        let node = nodes.get_mut(fp.uuid.as_str()).and_then(VecDeque::pop_front);
        let as_loaded = loaded.get_mut(fp.uuid.as_str()).and_then(VecDeque::pop_front);
        if only.is_some_and(|o| !o.contains(&fp.uuid)) {
            continue;
        }
        let Some(node) = node else {
            report.failed.push((fp.reference.clone(), "it is not in the board file".to_owned()));
            continue;
        };
        // A save cannot write new custom shapes, so the node does not hold those of a footprint
        // added or flipped since the board was loaded.
        let custom = fp.pads.iter().any(|p| matches!(p.shape, PadShape::Custom { .. }));
        if custom && as_loaded.and_then(|n| n.child_str("layer")) != node.child_str("layer") {
            report.failed.push((fp.reference.clone(), "its custom pad shapes were added or flipped since the board was opened".to_owned()));
            continue;
        }
        let name = item_name(fp);
        let node = library_node(node, fp, &board.layer_pairs, board.version);
        let key = match content_key(&named(&node, &name)) {
            Ok(k) => k,
            Err(why) => {
                report.failed.push((fp.reference.clone(), why));
                continue;
            }
        };
        // Names that differ only in case are one file on some systems.
        let i = *group_of.entry(name.to_lowercase()).or_insert_with(|| {
            groups.push((name, Vec::new()));
            groups.len() - 1
        });
        match groups[i].1.iter_mut().find(|v| v.key == key) {
            Some(v) => v.members.push((index, fp.reference.clone())),
            None => groups[i].1.push(Variant { key, node, members: vec![(index, fp.reference.clone())] }),
        }
    }

    // What the library holds under a name: `None` if nothing, else its key if it can be read.
    let held = |name: &str| -> Option<Option<String>> {
        let file = lib.dir().join(format!("{name}.kicad_mod"));
        file.exists().then(|| std::fs::read_to_string(&file).ok().and_then(|t| content_key(&t).ok()))
    };
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    let mut files = Vec::new();
    let mut placed = Vec::new();
    for (base, variants) in &groups {
        let there = held(base);
        let same = there.as_ref().and_then(|k| variants.iter().position(|v| Some(&v.key) == k.as_ref()));
        if there.is_some() && same.is_none() && clash == ClashPolicy::Skip {
            report.skipped.push(base.clone());
            continue;
        }
        let mut base_free = same.is_none() && (there.is_none() || clash == ClashPolicy::Overwrite);
        for (i, v) in variants.iter().enumerate() {
            let (name, write) = if same == Some(i) {
                (base.clone(), false)
            } else if std::mem::take(&mut base_free) {
                (base.clone(), true)
            } else {
                let mut n = 2;
                loop {
                    let name = format!("{base}_{n}");
                    let lower = name.to_lowercase();
                    n += 1;
                    if group_of.contains_key(&lower) || claimed.contains(&lower) {
                        continue;
                    }
                    match held(&name) {
                        None => break (name, true),
                        Some(Some(k)) if k == v.key => break (name, false),
                        Some(_) => {}
                    }
                }
            };
            claimed.insert(name.to_lowercase());
            if name != *base {
                let references = v.members.iter().map(|(_, r)| r.clone()).collect();
                report.renamed.push(Renamed { from: base.clone(), to: name.clone(), references });
            }
            placed.extend(v.members.iter().map(|(at, r)| (*at, Placed { reference: r.clone(), name: name.clone() })));
            if write {
                files.push((lib.dir().join(format!("{name}.kicad_mod")), named(&v.node, &name).into_bytes()));
                report.written.push(name);
            } else {
                report.unchanged.push(name);
            }
        }
    }
    ops::write_files(&files)?;
    placed.sort_by_key(|(at, _)| *at);
    report.placed = placed.into_iter().map(|(_, p)| p).collect();
    Ok(report)
}
