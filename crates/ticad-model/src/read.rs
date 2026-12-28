//! Build a [`Board`] from a parsed `.kicad_pcb` tree (+ optional `.kicad_pro`).

use crate::board::*;
use crate::item::Item;
use crate::footprint::{Field, FieldStyle};
use crate::integrity::{Finding, Kind};
use crate::layer::{LayerId, LayerSet};
use crate::par::{par_items, NoCtx};
use crate::units::{parse_mm, Nm, Point};
use std::path::Path;
use ticad_sexpr::Sexpr;

#[derive(Debug)]
pub enum ReadError {
    Io(std::io::Error),
    Parse(ticad_sexpr::ParseError),
    Format(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Io(e) => write!(f, "io: {e}"),
            ReadError::Parse(e) => write!(f, "{e}"),
            ReadError::Format(s) => write!(f, "format: {s}"),
        }
    }
}
impl std::error::Error for ReadError {}

/// Load a board file and, if present, its sibling `.kicad_pro` for netclasses/rules.
pub fn load(path: impl AsRef<Path>) -> Result<(Board, Sexpr), ReadError> {
    load_with_notes(path).map(|(b, t, _)| (b, t))
}

/// [`load`], also returning notes about repairs made while loading (duplicate uuids).
pub fn load_with_notes(path: impl AsRef<Path>) -> Result<(Board, Sexpr, Vec<String>), ReadError> {
    let path = path.as_ref();
    let src = std::fs::read_to_string(path).map_err(ReadError::Io)?;
    let mut tree = parse_parallel(&src).map_err(ReadError::Parse)?;
    let mut notes = Vec::new();
    let fixed = dedup_uuids(&mut tree);
    if !fixed.is_empty() {
        let mut ex: Vec<String> = fixed.iter().take(3).map(|f| f.object.clone()).collect();
        if fixed.len() > 3 {
            ex.push("...".into());
        }
        notes.push(format!(
            "WARNING: {} duplicate uuid(s) in the file ({}); each later copy got a fresh uuid, which is saved with the board. \
             (Copied footprints must not share uuids: KiCad and ticad find items by uuid.)",
            fixed.len(),
            ex.join(", ")
        ));
    }
    let b = board_from_tree(&tree, Some(path))?;
    Ok((b, tree, notes))
}

/// Parse a board file with its top-level elements parsed in parallel. The tree and the errors are
/// those of [`ticad_sexpr::parse`]: a file that does not split cleanly, or any element that fails,
/// is parsed again sequentially, so the reported error position is the whole-file position.
pub fn parse_parallel(src: &str) -> Result<Sexpr, ticad_sexpr::ParseError> {
    let Some(ranges) = ticad_sexpr::split_top(src) else { return ticad_sexpr::parse(src) };
    let parts = par_items(&ranges, &NoCtx, |_, r, _| ticad_sexpr::parse_range(src, r.clone())).expect("NoCtx never cancels");
    let mut items = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            Ok(e) => items.push(e),
            Err(_) => return ticad_sexpr::parse(src),
        }
    }
    Ok(Sexpr::List(items))
}

/// Build a board from a tree, with the project rules (`.kicad_pro`, `.kicad_dru`) next to `path`.
pub fn board_from_tree(tree: &Sexpr, path: Option<&Path>) -> Result<Board, ReadError> {
    let mut b = from_sexpr(tree)?;
    if let Some(path) = path {
        // One reader for the project files. Each file fails on its own: a malformed
        // `.kicad_pro` or `ticad.toml` leaves only that file's settings at the defaults.
        if let Ok(p) = ticad_project::Project::open_lenient(path) {
            apply_settings(&mut b, &p.settings());
            b.project_revision = p.revision_info();
            if let Some(r) = p.rules_text() {
                b.custom_rules = r.to_owned();
            }
        }
    }
    Ok(b)
}

/// Read a footprint library file (`.kicad_mod`). Duplicate uuids are repaired as in a board
/// (see [`dedup_uuids`]); the returned findings say which were repaired.
pub fn read_footprint_file(src: &str) -> Result<(Footprint, Vec<Finding>), ReadError> {
    let mut tree = ticad_sexpr::parse(src).map_err(ReadError::Parse)?;
    if !tree.is("footprint") {
        return Err(ReadError::Format("not a footprint file".into()));
    }
    let repaired = dedup_uuids(&mut tree);
    // The footprint reader needs a board for its layer table; a library has no board, so the
    // standard layers stand in for one.
    let mut b = Board::new();
    b.layers = crate::integrity::library_layers().into_iter().map(|id| LayerDef { id, kind: "signal".into(), user_name: None, function: None }).collect();
    let copper = b.copper_layers();
    let legacy = Default::default();
    let stack = b.stack.clone();
    let mut ctx = Ctx::new(copper, &legacy, &stack);
    let mut fp = read_footprint(&mut ctx, &tree);
    let map: Vec<NetId> = ctx.nets.iter().map(|n| b.intern_net(n)).collect();
    remap_footprint(&mut fp, &map);
    Ok((fp, repaired))
}

/// Read one top-level board element (a `footprint`, `segment`, `arc`, `via`, `zone`, `gr_*`,
/// group, text, dimension or table node) into an item of `b`. Its net names are interned in
/// `b`, so the item can be added to that board as it is. `legacy` maps the net numbers a numbered-net
/// file uses to the board's nets. None for a node that is not an item.
pub fn item_from_node(b: &mut Board, node: &Sexpr, legacy: &std::collections::HashMap<String, NetId>) -> Option<Item> {
    let copper = b.copper_layers();
    let piece = read_top(node, legacy, copper, &b.stack);
    let map: Vec<NetId> = piece.nets.iter().map(|n| b.intern_net(n)).collect();
    Some(match piece.item? {
        TopItem::Track(mut t) => {
            remap_track(&mut t, &map);
            Item::Track(t)
        }
        TopItem::Via(mut v) => {
            remap_via(&mut v, &map);
            Item::Via(v)
        }
        TopItem::Footprint(mut f) => {
            remap_footprint(&mut f, &map);
            Item::Footprint(f)
        }
        TopItem::Zone(mut z) => {
            remap_zone(&mut z, &map);
            Item::Zone(z)
        }
        TopItem::Graphic(mut g) => {
            remap_graphic(&mut g, &map);
            Item::Graphic(g)
        }
        TopItem::Group(g) => Item::Group(g),
        TopItem::Generated(g) => Item::Generated(g),
        TopItem::Text(t) => Item::Text(t),
        TopItem::Dimension(d) => Item::Dimension(d),
        TopItem::Table(t) => Item::Table(t),
        // A leader's target lives in the board's extension properties, not in its node, so a
        // leader node is not read as an item here (leaders are placed by `leader.add`).
        TopItem::Leader(_) => return None,
    })
}

/// The uuid that replaces the repeated id `id` of top-level element `k`. It is derived from the
/// position and the id, not drawn at random, so loading the same file always gives the same board
/// and the same saved bytes (FNV-1a, 128 bit).
fn repair_uuid(k: usize, id: &str) -> String {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in format!("{k}\u{0}{id}").bytes() {
        h ^= u128::from(byte);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    uuid::Uuid::from_u128(h).to_string()
}

/// Give a fresh uuid to every top-level item (footprint, track, via, zone, drawing) whose
/// uuid an earlier item already uses, and to ids inside a footprint that another footprint
/// already uses (copies of one library footprint). Ids repeated within one footprint are left
/// alone: KiCad writes stacked pads of the same number that way. In a footprint library file
/// the top-level items are the pads themselves, so pads of one number share an owner here too.
/// Returns one `DuplicateUuid` finding per duplicated id.
pub fn dedup_uuids(tree: &mut Sexpr) -> Vec<Finding> {
    use std::collections::{HashMap, HashSet};
    /// `(pad "N" ...)` gives the number N.
    fn pad_number(e: &Sexpr) -> Option<String> {
        if e.head() != Some("pad") {
            return None;
        }
        e.arg(0)?.as_str().map(str::to_owned)
    }
    fn id_of(e: &Sexpr) -> Option<String> {
        let l = e.as_list()?;
        match (l.first(), l.get(1), l.len()) {
            (Some(Sexpr::Atom(h)), Some(Sexpr::Str(s) | Sexpr::Atom(s)), 2) if h == "uuid" || h == "tstamp" => Some(s.clone()),
            _ => None,
        }
    }
    fn set_id(e: &mut Sexpr, v: &str) {
        if let Some(l) = e.as_list_mut() {
            l[1] = match &l[1] {
                Sexpr::Atom(_) => Sexpr::Atom(v.to_owned()),
                _ => Sexpr::Str(v.to_owned()),
            };
        }
    }
    /// Every id node below `e` (not `e`'s own direct id).
    fn inner_ids(e: &Sexpr, out: &mut Vec<String>) {
        if let Some(l) = e.as_list() {
            for c in l {
                if let Some(id) = id_of(c) {
                    out.push(id);
                } else {
                    inner_ids(c, out);
                }
            }
        }
    }
    fn rename(e: &mut Sexpr, map: &HashMap<String, String>) {
        if let Some(id) = id_of(e) {
            if let Some(n) = map.get(&id) {
                set_id(e, n);
            }
            return;
        }
        if let Some(l) = e.as_list_mut() {
            for c in l.iter_mut() {
                rename(c, map);
            }
        }
    }
    let Some(items) = tree.as_list_mut() else { return Vec::new() };
    let mut owner: HashMap<String, usize> = HashMap::new();
    let mut by_number: HashMap<String, usize> = HashMap::new();
    let mut dups: Vec<String> = Vec::new();
    for (k, it) in items.iter_mut().enumerate().skip(1) {
        // Stacked pads share the owner of the first pad with their number; anything else is
        // its own owner.
        let k = match pad_number(it) {
            Some(n) => *by_number.entry(n).or_insert(k),
            None => k,
        };
        let mut ids = Vec::new();
        inner_ids(it, &mut ids);
        let mut map: HashMap<String, String> = HashMap::new();
        let mut mine: HashSet<String> = HashSet::new();
        for id in ids {
            match owner.get(&id) {
                Some(&o) if o != k => {
                    if !map.contains_key(&id) {
                        map.insert(id.clone(), repair_uuid(k, &id));
                        if !dups.contains(&id) {
                            dups.push(id);
                        }
                    }
                }
                _ => {
                    mine.insert(id);
                }
            }
        }
        if !map.is_empty() {
            rename(it, &map);
        }
        for id in mine.into_iter().chain(map.into_values()) {
            owner.insert(id, k);
        }
    }
    dups.into_iter()
        .map(|id| Finding::new(Kind::DuplicateUuid, id, "repaired: a later copy got a fresh uuid"))
        .collect()
}


fn mm(e: Option<&Sexpr>) -> Nm {
    e.and_then(|e| e.as_str()).and_then(parse_mm).unwrap_or(0)
}

fn pt(e: &Sexpr) -> Point {
    Point::new(mm(e.arg(0)), mm(e.arg(1)))
}

/// A `(pts ...)` list: `(xy x y)` points and `(arc (start) (mid) (end))` segments, the latter
/// tessellated (1 µm chord error).
fn read_pts(pts: &Sexpr) -> Vec<Point> {
    let mut v: Vec<Point> = Vec::new();
    for c in pts.args() {
        match c.head() {
            Some("xy") => v.push(pt(c)),
            Some("arc") => {
                let (Some(s), Some(m), Some(e)) = (child_pt(c, "start"), child_pt(c, "mid"), child_pt(c, "end")) else { continue };
                let arc = crate::geom::arc_points(s, m, e, 1000.0);
                for p in arc {
                    if v.last() != Some(&p) {
                        v.push(p);
                    }
                }
            }
            _ => {}
        }
    }
    v
}

fn child_pt(e: &Sexpr, head: &str) -> Option<Point> {
    e.child(head).map(pt)
}

fn yes(e: &Sexpr, head: &str) -> bool {
    match e.child(head) {
        Some(c) => c.arg(0).and_then(|a| a.as_str()).is_none_or(|s| s == "yes"),
        None => e.has_flag(head),
    }
}

/// Bit marking a [`NetId`] that names an entry of the reading task's own net list (see [`Ctx`]).
const LOCAL_NET: u32 = 0x8000_0000;

/// Reading state of one top-level element. A task never touches the board: net names are
/// collected in the order the reader asks for them, and the caller interns them in file order.
struct Ctx<'a> {
    copper: LayerSet,
    /// Legacy numbered nets: number -> NetId (interned before the fan-out).
    legacy: &'a std::collections::HashMap<String, NetId>,
    /// The board's stack, read before the fan-out: back-drill stop layers resolve against it.
    stack: &'a crate::stack::LayerStack,
    /// Net names asked for, in call order; `NetId(LOCAL_NET | k)` stands for entry `k`.
    nets: Vec<String>,
}

impl<'a> Ctx<'a> {
    fn new(copper: LayerSet, legacy: &'a std::collections::HashMap<String, NetId>, stack: &'a crate::stack::LayerStack) -> Self {
        Ctx { copper, legacy, stack, nets: Vec::new() }
    }
    fn local_net(&mut self, name: &str) -> NetId {
        self.nets.push(name.to_owned());
        NetId(LOCAL_NET | (self.nets.len() as u32 - 1))
    }
    fn net(&mut self, e: &Sexpr) -> NetId {
        let Some(n) = e.child("net") else { return NetId::NONE };
        match (n.arg(0), n.arg(1)) {
            // (net "name")  -- KiCad 10
            (Some(Sexpr::Str(name)), None) => self.local_net(name),
            // (net 3 "name") -- legacy, name inline
            (Some(_), Some(name)) => self.local_net(name.as_str().unwrap_or("")),
            // (net 3) -- legacy, number only
            (Some(Sexpr::Atom(num)), None) => self.legacy.get(num).copied().unwrap_or(NetId::NONE),
            _ => NetId::NONE,
        }
    }
    fn layer(&self, e: &Sexpr) -> LayerId {
        e.child_str("layer").and_then(LayerId::from_name).unwrap_or(LayerId::DWGS_USER)
    }
    fn layers(&self, e: &Sexpr) -> LayerSet {
        let mut s = LayerSet::EMPTY;
        if let Some(l) = e.child("layers") {
            for a in l.args() {
                if let Some(t) = a.as_str() {
                    s.add_spec(t, self.copper);
                }
            }
        } else if let Some(l) = e.child_str("layer") {
            s.add_spec(l, self.copper);
        }
        s
    }
}

pub fn from_sexpr(root: &Sexpr) -> Result<Board, ReadError> {
    if !root.is("kicad_pcb") {
        return Err(ReadError::Format("not a kicad_pcb file".into()));
    }
    let mut b = Board::new();
    b.version = root.child_str("version").and_then(|v| v.parse().ok()).unwrap_or(0);
    let general = root.child("general").map_or(1_600_000, |g| mm(g.child("thickness").and_then(|t| t.arg(0))));

    if let Some(ls) = root.child("layers") {
        for l in ls.args() {
            let (Some(name), Some(kind)) = (l.arg(0).and_then(|x| x.as_str()), l.arg(1).and_then(|x| x.as_str())) else {
                continue;
            };
            if let Some(id) = LayerId::from_name(name) {
                b.layers.push(LayerDef { id, kind: kind.to_owned(), user_name: l.arg(2).and_then(|x| x.as_str()).map(str::to_owned), function: None });
            }
        }
    }
    crate::layerdefs::read(&mut b, root);
    crate::grid::read(&mut b, root);
    crate::guides::read(&mut b, root);
    crate::bundle::read(&mut b, root);
    crate::via_structure::read(&mut b, root);
    crate::sheet::read(&mut b, root);
    crate::diffpair::read(&mut b, root);
    crate::netgroup::read(&mut b, root);
    crate::stack::read(&mut b, root, general);
    crate::fab::read(&mut b, root);
    crate::region::read(&mut b, root);
    crate::variant::read(&mut b, root);
    crate::annot::vars::read(&mut b, root);
    let copper = b.copper_layers();

    if let Some(setup) = root.child("setup") {
        if let Some(v) = setup.child("pad_to_mask_clearance") {
            std::sync::Arc::make_mut(&mut b.rules).pad_to_mask = mm(v.arg(0));
        }
        if let Some(v) = setup.child("solder_mask_min_width") {
            std::sync::Arc::make_mut(&mut b.rules).min_mask_web = mm(v.arg(0)).max(0);
        }
        if let Some(v) = setup.child("pad_to_paste_clearance") {
            std::sync::Arc::make_mut(&mut b.rules).pad_to_paste = mm(v.arg(0));
        }
        if let Some(r) = setup.child_f64("pad_to_paste_clearance_ratio") {
            std::sync::Arc::make_mut(&mut b.rules).pad_to_paste_ratio = r;
        }
        if let Some(t) = setup.child("tenting") {
            let r = std::sync::Arc::make_mut(&mut b.rules);
            let side = |name: &str| -> bool {
                match t.child_str(name) {
                    Some(v) => v == "yes",
                    None => t.args().iter().any(|a| a.as_str() == Some(name)),
                }
            };
            r.tent_vias_front = side("front");
            r.tent_vias_back = side("back");
        }
    }

    // Legacy top-level net table, interned before the fan-out.
    let mut legacy: std::collections::HashMap<String, NetId> = Default::default();
    for n in root.children("net") {
        if let (Some(Sexpr::Atom(num)), Some(name)) = (n.arg(0), n.arg(1)) {
            let id = b.intern_net(name.as_str().unwrap_or(""));
            legacy.insert(num.clone(), id);
        }
    }

    // Every top-level element is read by its own task; results come back in file order.
    let stack = &b.stack;
    let pieces = par_items(root.args(), &NoCtx, |_, item, _| read_top(item, &legacy, copper, stack)).expect("NoCtx never cancels");
    for piece in pieces {
        // Net names are interned in the order the reader asked for them, as a sequential read would.
        let map: Vec<NetId> = piece.nets.iter().map(|n| b.intern_net(n)).collect();
        match piece.item {
            Some(TopItem::Track(mut t)) => {
                remap_track(&mut t, &map);
                b.tracks.push(t);
            }
            Some(TopItem::Via(mut v)) => {
                remap_via(&mut v, &map);
                b.vias.push(v);
            }
            Some(TopItem::Footprint(mut f)) => {
                remap_footprint(&mut f, &map);
                b.footprints.push(f);
            }
            Some(TopItem::Zone(mut z)) => {
                remap_zone(&mut z, &map);
                if piece.locked && !z.uuid.is_empty() {
                    b.locks.insert(z.uuid.clone());
                }
                b.zones.push(z);
            }
            Some(TopItem::Graphic(mut g)) => {
                remap_graphic(&mut g, &map);
                if piece.locked && !g.uuid.is_empty() {
                    b.locks.insert(g.uuid.clone());
                }
                b.graphics.push(g);
            }
            Some(TopItem::Group(g)) => {
                if piece.locked && !g.uuid.is_empty() {
                    b.locks.insert(g.uuid.clone());
                }
                b.groups.push(g);
            }
            Some(TopItem::Generated(g)) => {
                if piece.locked && !g.uuid.is_empty() {
                    b.locks.insert(g.uuid.clone());
                }
                b.generated.push(g);
            }
            Some(TopItem::Text(t)) => {
                if piece.locked && !t.uuid.is_empty() {
                    b.locks.insert(t.uuid.clone());
                }
                b.texts.push(t);
            }
            Some(TopItem::Dimension(d)) => {
                if piece.locked && !d.uuid.is_empty() {
                    b.locks.insert(d.uuid.clone());
                }
                b.dimensions.push(d);
            }
            Some(TopItem::Leader(l)) => {
                if piece.locked && !l.uuid.is_empty() {
                    b.locks.insert(l.uuid.clone());
                }
                b.leaders.push(l);
            }
            Some(TopItem::Table(t)) => {
                if piece.locked && !t.uuid.is_empty() {
                    b.locks.insert(t.uuid.clone());
                }
                b.tables.push(t);
            }
            None => {}
        }
    }
    // After the table nodes are in: the items property restores each table's source.
    crate::items::read(&mut b, root);
    crate::area::read(&mut b, root);
    crate::footprint::read_lib_texts(&mut b, root);
    crate::footprint::read_never_moved(&mut b, root);
    crate::mech_owner::read(&mut b, root);
    crate::footprint::read_model_paths(&mut b, root);
    crate::defaults::read_zone_defaults(&mut b, root);
    crate::padstack::read_board(&mut b, root);
    crate::padstack::read_drills(&mut b, root);
    crate::drill_info::read(&mut b, root);
    // After the nets are interned: a pin pair names its net, which must be on the board.
    crate::pinpair::read(&mut b, root);
    crate::rule_sets::read(&mut b, root);
    crate::drc_config::read(&mut b, root);
    crate::sim_setup::read(&mut b, root);
    crate::rule_origins::read(&mut b, root);
    crate::swap_log::read(&mut b, root);
    crate::waivers::read(&mut b, root);
    crate::annot::dimension::read(&mut b, root);
    crate::annot::leader::read(&mut b, root);
    crate::wire_bond::read(&mut b, root);
    Ok(b)
}

/// One top-level element as read by its task, with the net names it asked for.
struct Piece {
    item: Option<TopItem>,
    nets: Vec<String>,
    locked: bool,
}

#[allow(clippy::large_enum_variant)] // short-lived private parser enum
enum TopItem {
    Track(Track),
    Via(Via),
    Footprint(Footprint),
    Zone(Zone),
    Graphic(Graphic),
    Group(crate::group::Group),
    Generated(crate::group::Generated),
    Text(crate::annot::TextItem),
    Dimension(crate::annot::Dimension),
    Leader(crate::annot::Leader),
    Table(crate::annot::Table),
}

fn read_top(item: &Sexpr, legacy: &std::collections::HashMap<String, NetId>, copper: LayerSet, stack: &crate::stack::LayerStack) -> Piece {
    let mut ctx = Ctx::new(copper, legacy, stack);
    let locked = yes(item, "locked");
    let built = match item.head() {
        Some("segment") => Some(TopItem::Track(Track {
            geom: TrackGeom::Segment { a: child_pt(item, "start").unwrap_or_default(), b: child_pt(item, "end").unwrap_or_default() },
            width: mm(item.child("width").and_then(|w| w.arg(0))),
            layer: ctx.layer(item),
            net: ctx.net(item),
            locked: yes(item, "locked"),
            uuid: item.child_str("uuid").unwrap_or("").to_owned(),
        })),
        Some("arc") => Some(TopItem::Track(Track {
            geom: TrackGeom::Arc {
                start: child_pt(item, "start").unwrap_or_default(),
                mid: child_pt(item, "mid").unwrap_or_default(),
                end: child_pt(item, "end").unwrap_or_default(),
            },
            width: mm(item.child("width").and_then(|w| w.arg(0))),
            layer: ctx.layer(item),
            net: ctx.net(item),
            locked: yes(item, "locked"),
            uuid: item.child_str("uuid").unwrap_or("").to_owned(),
        })),
        Some("via") => {
            let ls: Vec<LayerId> = item
                .child("layers")
                .map(|l| l.args().iter().filter_map(|a| a.as_str().and_then(LayerId::from_name)).collect())
                .unwrap_or_default();
            Some(TopItem::Via(Via {
                pos: child_pt(item, "at").unwrap_or_default(),
                size: mm(item.child("size").and_then(|w| w.arg(0))),
                drill: mm(item.child("drill").and_then(|w| w.arg(0))),
                layers: (*ls.first().unwrap_or(&LayerId::F_CU), *ls.get(1).unwrap_or(&LayerId::B_CU)),
                net: ctx.net(item),
                locked: yes(item, "locked"),
                unused: unused_layers(item),
                padstack: via_padstack(item, ctx.stack),
                uuid: item.child_str("uuid").unwrap_or("").to_owned(),
                drill_info: DrillInfo::default(),
            }))
        }
        Some("footprint") => Some(TopItem::Footprint(read_footprint(&mut ctx, item))),
        Some("zone") => Some(TopItem::Zone(read_zone(&mut ctx, item))),
        Some("group") => Some(TopItem::Group(crate::group::Group::from_node(item))),
        Some("generated") => crate::group::Generated::from_node(item).map(TopItem::Generated),
        Some("gr_text") | Some("gr_text_box") => crate::annot::TextItem::from_node(item).map(TopItem::Text),
        Some("dimension") => match crate::annot::Leader::from_node(item) {
            Some(l) => Some(TopItem::Leader(l)),
            None => crate::annot::Dimension::from_node(item).map(TopItem::Dimension),
        },
        Some("table") => crate::annot::Table::from_node(item).map(TopItem::Table),
        Some(h) if h.starts_with("gr_") => read_graphic(&mut ctx, item, None).map(TopItem::Graphic),
        _ => None,
    };
    Piece { item: built, nets: ctx.nets, locked }
}

/// The padstack of a via node: its per-layer sizes and its back-drill and post-machining nodes.
fn via_padstack(item: &Sexpr, stack: &crate::stack::LayerStack) -> crate::padstack::Padstack {
    let mut p = item.child("padstack").map(|n| crate::padstack::Padstack::from_node(n, &PadShape::Circle)).unwrap_or_default();
    p.read_drill_nodes(item, stack);
    p.protection = crate::padstack::Protection::from_node(item);
    p
}

/// Replace the task-local net references of a read item by the board's ids.
fn remap_net(n: &mut NetId, map: &[NetId]) {
    if n.0 & LOCAL_NET != 0 {
        *n = map[(n.0 & !LOCAL_NET) as usize];
    }
}

fn remap_track(t: &mut Track, map: &[NetId]) {
    remap_net(&mut t.net, map);
}

fn remap_via(v: &mut Via, map: &[NetId]) {
    remap_net(&mut v.net, map);
    remap_padstack(&mut v.padstack, map);
}

fn remap_zone(z: &mut Zone, map: &[NetId]) {
    remap_net(&mut z.net, map);
}

fn remap_graphic(g: &mut Graphic, map: &[NetId]) {
    remap_net(&mut g.net, map);
}

fn remap_shape(s: &mut PadShape, map: &[NetId]) {
    if let PadShape::Custom { prims, .. } = s {
        for g in prims {
            remap_graphic(g, map);
        }
    }
}

fn remap_padstack(p: &mut crate::padstack::Padstack, map: &[NetId]) {
    for (_, ls) in &mut p.layers {
        remap_shape(&mut ls.shape, map);
    }
}

fn remap_footprint(f: &mut Footprint, map: &[NetId]) {
    for p in &mut f.pads {
        remap_net(&mut p.net, map);
        remap_shape(&mut p.shape, map);
        remap_padstack(&mut p.padstack, map);
    }
    for g in f.graphics.iter_mut() {
        remap_graphic(g, map);
    }
}

/// Transform from footprint-local to board coordinates.
#[derive(Clone, Copy)]
struct Xf {
    pos: Point,
    angle: f64,
}
impl Xf {
    fn apply(&self, p: Point) -> Point {
        p.rotated(self.angle) + self.pos
    }
}

fn read_graphic(ctx: &mut Ctx, e: &Sexpr, xf: Option<Xf>) -> Option<Graphic> {
    let head = e.head()?;
    let kind = head.split_once('_').map_or(head, |(_, k)| k);
    let t = |p: Point| xf.map_or(p, |x| x.apply(p));
    let width = e
        .child("stroke")
        .and_then(|s| s.child("width"))
        .or_else(|| e.child("width"))
        .map_or(0, |w| mm(w.arg(0)));
    let filled = match e.child("fill") {
        Some(f) => matches!(f.arg(0).and_then(|a| a.as_str()), Some("yes" | "solid")) || f.child_str("type") == Some("solid"),
        None => false,
    };
    let geom = match kind {
        "line" => GraphicGeom::Simple(Shape::Segment { a: t(child_pt(e, "start")?), b: t(child_pt(e, "end")?) }),
        "rect" => {
            let (a, b) = (child_pt(e, "start")?, child_pt(e, "end")?);
            if xf.is_some_and(|x| x.angle.rem_euclid(90.0) != 0.0) {
                let c = [a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)];
                GraphicGeom::Poly(c.into_iter().map(t).collect())
            } else {
                GraphicGeom::Simple(Shape::Rect { a: t(a), b: t(b) })
            }
        }
        "circle" => {
            let c = child_pt(e, "center")?;
            let end = child_pt(e, "end")?;
            GraphicGeom::Simple(Shape::Circle { center: t(c), radius: c.dist(end).round() as Nm })
        }
        "arc" => {
            let start = child_pt(e, "start")?;
            let end = child_pt(e, "end")?;
            let mid = match child_pt(e, "mid") {
                Some(m) => m,
                None => {
                    // Legacy: (start=center) (end=start point) (angle deg)
                    let ang = e.child_f64("angle")?;
                    let (c, s) = (start, end);
                    let half = (s - c).rotated(-ang / 2.0) + c;
                    let fin = (s - c).rotated(-ang) + c;
                    return Some(Graphic {
                        geom: GraphicGeom::Simple(Shape::Arc { start: t(s), mid: t(half), end: t(fin) }),
                        layer: ctx.layer(e),
                        width,
                        filled: false,
                        net: NetId::NONE,
                        uuid: e.child_str("uuid").unwrap_or("").to_owned(),
                    });
                }
            };
            GraphicGeom::Simple(Shape::Arc { start: t(start), mid: t(mid), end: t(end) })
        }
        "poly" => {
            let pts = e.child("pts")?;
            GraphicGeom::Poly(read_pts(pts).into_iter().map(t).collect())
        }
        "text" | "text_box" | "property" => {
            // fp_text reference/value, user text and fields share one reader (TextItem::from_fp_node).
            if head == "property" && (e.child_str("hide") == Some("yes") || e.has_flag("hide")) {
                return None;
            }
            let eff = e.child("effects");
            if eff.is_some_and(|f| f.has_flag("hide")) || e.child_str("hide") == Some("yes") {
                return None;
            }
            // An empty text is kept: it draws nothing, but it is part of the footprint (an
            // Altium board can carry one, and its save would otherwise lose it).
            let mut item = crate::annot::TextItem::from_fp_node(e)?;
            // Footprint-local to board coordinates; the upright rule stays in the layout. KiCad
            // writes the text angle as the absolute on-screen angle (the footprint's rotation is
            // already included), so only the anchor moves.
            if let Some(x) = xf {
                item.at = x.apply(item.at);
            }
            // The render cache is in absolute board coordinates; make it relative to the anchor.
            item.anchor_outline();
            let font = eff.and_then(|f| f.child("font"));
            GraphicGeom::Text { item, face: font.and_then(|f| f.child_str("face")).map(str::to_owned) }
        }
        _ => return None,
    };
    Some(Graphic { geom, layer: ctx.layer(e), width, filled, net: ctx.net(e), uuid: e.child_str("uuid").unwrap_or("").to_owned() })
}

/// A `(property "Name" "text" (at x y [rot]) (layer ..) [(hide yes)] (effects ...))` node.
fn read_field(ctx: &Ctx, p: &Sexpr, name: &str, text: String) -> Field {
    let at = p.child("at");
    let eff = p.child("effects");
    let font = eff.and_then(|f| f.child("font"));
    let justify = eff.and_then(|f| f.child("justify"));
    let flag = |n: &Sexpr, w: &str| n.has_flag(w) || n.child(w).is_some_and(|c| c.arg(0).and_then(|a| a.as_str()).is_none_or(|s| s == "yes"));
    Field {
        name: name.to_owned(),
        text,
        layer: ctx.layer(p),
        position: at.map(pt).unwrap_or_default(),
        size: font.and_then(|f| f.child("size")).map_or((1_000_000, 1_000_000), |s| (mm(s.arg(0)), mm(s.arg(1)))),
        style: FieldStyle {
            thickness: font.and_then(|f| f.child("thickness")).map_or(150_000, |s| mm(s.arg(0))),
            bold: font.is_some_and(|f| flag(f, "bold")),
            italic: font.is_some_and(|f| flag(f, "italic")),
            mirror: justify.is_some_and(|j| j.has_flag("mirror")),
            justify: justify.map(|j| j.args().iter().filter_map(|a| a.as_str()).filter(|s| *s != "mirror").collect::<Vec<_>>().join(" ")).unwrap_or_default(),
            angle: at.and_then(|a| a.arg(2)).and_then(|a| a.as_f64()).unwrap_or(0.0),
            face: font.and_then(|f| f.child_str("face")).map(str::to_owned),
        },
        visible: !(flag(p, "hide") || eff.is_some_and(|f| flag(f, "hide"))),
    }
}

fn read_footprint(ctx: &mut Ctx, e: &Sexpr) -> Footprint {
    let mut f = read_footprint_body(ctx, e);
    crate::padstack::read_footprint(e, &mut f);
    crate::footprint::read_heights(e, &mut f);
    crate::footprint::read_embed(e, &mut f);
    f
}

fn read_footprint_body(ctx: &mut Ctx, e: &Sexpr) -> Footprint {
    let at = e.child("at");
    let pos = at.map(pt).unwrap_or_default();
    let angle = at.and_then(|a| a.arg(2)).and_then(|a| a.as_f64()).unwrap_or(0.0);
    let xf = Xf { pos, angle };
    let mut reference = String::new();
    let mut value = String::new();
    let mut fields = Vec::new();
    for p in e.children("property") {
        let Some(name) = p.arg(0).and_then(|a| a.as_str()).filter(|n| {
            !n.starts_with("ticad:")
                || *n == crate::footprint::REVISION_PROP
                || *n == "ticad:fiducial_for"
        }) else { continue };
        let text = p.arg(1).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        match name {
            "Reference" => reference = text.clone(),
            "Value" => value = text.clone(),
            _ => {}
        }
        fields.push(read_field(ctx, p, name, text));
    }
    // Legacy fp_text reference/value.
    for t in e.children("fp_text") {
        let txt = t.arg(1).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        match t.arg(0).and_then(|a| a.as_str()) {
            Some("reference") if reference.is_empty() => reference = txt,
            Some("value") if value.is_empty() => value = txt,
            _ => {}
        }
    }
    let mut graphics = Vec::new();
    let mut pads = Vec::new();
    // Footprint-level overrides stay on the footprint and apply to its pads through
    // `Pad::effective` (REQ_LIB_053); they are not copied onto the pads.
    for c in e.args() {
        match c.head() {
            Some("pad") => pads.push(read_pad(ctx, c, xf)),
            Some(h) if h.starts_with("fp_") || h == "property" => {
                if let Some(g) = read_graphic(ctx, c, Some(xf)) {
                    graphics.push(g);
                }
            }
            _ => {}
        }
    }
    // A property's value by name (case-insensitive); empty and KiCad's "~" placeholder count as absent.
    let prop_of = |name: &str| {
        e.children("property")
            .find(|p| p.arg(0).and_then(|a| a.as_str()).is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|p| p.arg(1))
            .and_then(|a| a.as_str())
            .map(str::to_owned)
            .filter(|s| !s.is_empty() && s != "~")
    };
    // Pad-to-die lengths and per-side mask and paste switches are footprint extension properties
    // keyed by pad uuid (see pad.rs).
    for p in pads.iter_mut().filter(|p: &&mut Pad| !p.uuid.is_empty()) {
        if let Some(crate::ext::Value::Length(n)) = crate::ext::get_value(e, &crate::pad::pad_to_die_key(&p.uuid)) {
            p.pad_to_die = Some(n);
        }
        if let Some(v) = crate::ext::get_value(e, &crate::pad::pad_sides_key(&p.uuid)) {
            (p.mask_paste.mask_on, p.mask_paste.paste_on) = crate::pad::sides_from_value(&v);
        }
    }
    // The footprint's own margins (KiCad nodes) and switches (extension property).
    let (fp_mask_on, fp_paste_on) = crate::ext::get_value(e, crate::pad::FOOTPRINT_SIDES_KEY)
        .map(|v| crate::pad::sides_from_value(&v))
        .unwrap_or_default();
    // KiCad 9 jumper groups; `duplicate_pad_numbers_are_jumpers yes` adds one group per number
    // that more than one pad carries.
    let mut jumper_groups = crate::footprint::read_jumper_groups(e);
    if yes(e, "duplicate_pad_numbers_are_jumpers") {
        jumper_groups.extend(crate::footprint::duplicate_number_groups(&pads));
    }
    Footprint {
        barcodes: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        jumper_groups,
        overrides: crate::footprint::read_overrides(e),
        mask_paste: crate::pad::MaskPaste {
            paste_ratio: paste_ratio(e),
            mask_on: fp_mask_on,
            paste_on: fp_paste_on,
            ..Default::default()
        },
        sheet_path: e.child_str("sheetname").unwrap_or("").to_owned(),
        symbol_path: e.child_str("path").unwrap_or("").to_owned(),
        lib_id: e.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned(),
        reference,
        value,
        pos,
        angle,
        layer: ctx.layer(e),
        locked: yes(e, "locked"),
        pads,
        graphics,
        private_layers: e.child("private_layers").map(|l| l.args().iter().filter_map(|a| a.as_str()).filter_map(LayerId::from_name).collect()).unwrap_or_default(),
        net_tie_groups: e
            .child("net_tie_pad_groups")
            .map(|g| g.args().iter().filter_map(|a| a.as_str()).map(|s| s.split(',').map(|x| x.trim().to_owned()).collect()).collect())
            .unwrap_or_default(),
        attrs: e.child("attr").map(|a| crate::footprint::Attrs::from_words(a.args().iter().filter_map(|x| x.as_str()))).unwrap_or_default(),
        description: e.child_str("descr").map(str::to_owned).or_else(|| prop_of("Description")).unwrap_or_default(),
        keywords: e.child_str("tags").map(str::to_owned).unwrap_or_default(),
        datasheet: prop_of("Datasheet").unwrap_or_default(),
        fields,
        // KiCad 9: `(component_classes (class "X") (class "Y"))`; the name is the first argument.
        component_class: e
            .child("component_classes")
            .map(|cc| cc.children("class").filter_map(|c| c.arg(0).and_then(|a| a.as_str()).map(str::to_owned)).collect())
            .unwrap_or_default(),
        // Zones and rule areas are stored in the footprint's frame (see `Footprint::zones`); the
        // file holds them in board coordinates, as KiCad writes them.
        zones: e.children("zone").map(|z| zone_to_footprint_frame(read_zone(ctx, z), xf)).collect(),
        uuid: e.child_str("uuid").unwrap_or("").to_owned(),
    }
}

/// A paste margin ratio (`solder_paste_margin_ratio`; KiCad's footprint-level `solder_paste_ratio`
/// is read the same way).
fn paste_ratio(e: &Sexpr) -> Option<f64> {
    e.child_f64("solder_paste_margin_ratio").or_else(|| e.child_f64("solder_paste_ratio"))
}

fn read_pad(ctx: &mut Ctx, e: &Sexpr, fp: Xf) -> Pad {
    let at = e.child("at");
    let local = at.map(pt).unwrap_or_default();
    let angle = at.and_then(|a| a.arg(2)).and_then(|a| a.as_f64()).unwrap_or(0.0);
    let pos = fp.apply(local);
    let layers = ctx.layers(e);
    let kind = match e.arg(1).and_then(|a| a.as_str()) {
        Some("thru_hole") => PadKind::ThruHole,
        Some("np_thru_hole") => PadKind::NpThruHole,
        Some("connect") => PadKind::Connect,
        // An SMD pad with no copper layer is an aperture (paste or mask opening only).
        _ if !layers.is_empty() && layers.copper().is_empty() => PadKind::Aperture,
        _ => PadKind::Smd,
    };
    let fab_property = e.child("property").and_then(|p| p.arg(0)).and_then(|a| a.as_str()).and_then(FabProperty::from_kicad).unwrap_or_default();
    let rratio = e.child_f64("roundrect_rratio").unwrap_or(0.25);
    let shape = match e.arg(2).and_then(|a| a.as_str()) {
        Some("circle") => PadShape::Circle,
        Some("rect") => PadShape::Rect,
        Some("oval") => PadShape::Oval,
        Some("roundrect") => PadShape::RoundRect { rratio },
        Some("trapezoid") => PadShape::Trapezoid { delta: child_pt(e, "rect_delta").unwrap_or_default() },
        Some("chamfered_rect") | Some("chamfered") => PadShape::ChamferedRect {
            rratio: e.child_f64("roundrect_rratio").unwrap_or(0.0),
            chamfer_ratio: e.child_f64("chamfer_ratio").unwrap_or(0.0),
            corners: 0,
        },
        Some("custom") => {
            let pxf = Xf { pos, angle };
            let prims = e
                .child("primitives")
                .map(|p| p.args().iter().filter_map(|g| read_graphic(ctx, g, Some(pxf))).collect())
                .unwrap_or_default();
            let anchor_circle = e.child("options").and_then(|o| o.child_str("anchor")) == Some("circle");
            PadShape::Custom { anchor_circle, prims }
        }
        _ => PadShape::Rect,
    };
    // Chamfers turn a rect/roundrect into a chamfered rect (KiCad does the same on load).
    let corners = e.child("chamfer").map_or(0u8, |c| {
        c.args().iter().filter_map(|a| a.as_str()).fold(0, |m, t| {
            m | match t {
                "top_left" => 1,
                "top_right" => 2,
                "bottom_left" => 4,
                "bottom_right" => 8,
                _ => 0,
            }
        })
    });
    let shape = match shape {
        PadShape::RoundRect { rratio } | PadShape::ChamferedRect { rratio, .. } if corners != 0 => {
            PadShape::ChamferedRect { rratio, chamfer_ratio: e.child_f64("chamfer_ratio").unwrap_or(0.2), corners }
        }
        PadShape::Rect if corners != 0 => PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: e.child_f64("chamfer_ratio").unwrap_or(0.2), corners },
        s => s,
    };
    let size = e.child("size").map_or((0, 0), |s| (mm(s.arg(0)), mm(s.arg(1))));
    let drill = e.child("drill").and_then(|d| {
        let oval = d.has_flag("oval");
        let nums: Vec<Nm> = d.args().iter().filter_map(|a| match a {
            Sexpr::Atom(s) if s != "oval" => parse_mm(s),
            _ => None,
        }).collect();
        let x = *nums.first()?;
        let y = if oval { *nums.get(1).unwrap_or(&x) } else { x };
        Some(Drill { size: (x, y), offset: child_pt(d, "offset").unwrap_or_default(), info: DrillInfo::default() })
    });
    // KiCad: the drill offset moves the *copper shape* away from the hole (PAD::ShapePos).
    // We store the shape position in `pos` and the hole offset relative to it.
    let (pos, drill, shape) = match drill {
        Some(mut d) if d.offset != Point::ZERO => {
            let delta = d.offset.rotated(angle);
            d.offset = -d.offset;
            let shape = match shape {
                PadShape::Custom { anchor_circle, mut prims } => {
                    for g in &mut prims {
                        translate_graphic(g, delta);
                    }
                    PadShape::Custom { anchor_circle, prims }
                }
                s => s,
            };
            (pos + delta, Some(d), shape)
        }
        d => (pos, d, shape),
    };
    let mut padstack = e.child("padstack").map(|n| crate::padstack::Padstack::from_node(n, &shape)).unwrap_or_default();
    padstack.read_drill_nodes(e, ctx.stack);
    padstack.protection = crate::padstack::Protection::from_node(e);
    Pad {
        number: e.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned(),
        kind,
        shape,
        pos,
        angle,
        size,
        drill,
        layers,
        net: ctx.net(e),
        clearance: e.child("clearance").map(|c| mm(c.arg(0))),
        mask_margin: e.child("solder_mask_margin").map(|c| mm(c.arg(0))),
        mask_paste: crate::pad::MaskPaste {
            paste_margin: e.child("solder_paste_margin").map(|c| mm(c.arg(0))),
            paste_ratio: paste_ratio(e),
            ..Default::default()
        },
        unused: unused_layers(e),
        padstack,
        zone_connect: e.child("zone_connect").and_then(|z| z.arg(0)).and_then(|a| a.as_str()).and_then(|t| t.parse().ok()).map(ZoneConnection::from_pad_code),
        thermal_gap: e.child("thermal_gap").map(|c| mm(c.arg(0))),
        thermal_bridge_width: e.child("thermal_bridge_width").or_else(|| e.child("thermal_width")).map(|c| mm(c.arg(0))),
        thermal_bridge_angle: e.child_f64("thermal_bridge_angle"),
        pin_function: e.child_str("pinfunction").map(str::to_owned),
        pin_type: e.child_str("pintype").map(str::to_owned),
        pad_to_die: e.child("die_length").map(|c| mm(c.arg(0))),
        pad_to_die_delay: e.child_f64("die_delay").map(|ps| (ps * 1000.0).round() as i64),
        fab_property,
        uuid: e.child_str("uuid").unwrap_or("").to_owned(),
    }
}

pub fn translate_graphic(g: &mut Graphic, d: Point) {
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) | GraphicGeom::Simple(Shape::Rect { a, b }) => {
            *a = *a + d;
            *b = *b + d;
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            *start = *start + d;
            *mid = *mid + d;
            *end = *end + d;
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = *center + d,
        GraphicGeom::Poly(pts) => pts.iter_mut().for_each(|p| *p = *p + d),
        GraphicGeom::Text { item, .. } => item.at = item.at + d,
    }
}

fn unused_layers(e: &Sexpr) -> UnusedLayers {
    let mut zc = LayerSet::EMPTY;
    if let Some(z) = e.child("zone_layer_connections") {
        for a in z.args() {
            if let Some(l) = a.as_str().and_then(LayerId::from_name) {
                zc.insert(l);
            }
        }
    }
    UnusedLayers { remove: yes(e, "remove_unused_layers"), keep_end_layers: yes(e, "keep_end_layers"), zone_connections: zc }
}

/// A zone read from a footprint node, with its board-coordinate outline and fills mapped into
/// the footprint's frame (the inverse of `Footprint::zone_on_board`). A `.kicad_mod` footprint
/// sits at the origin, so the mapping is the identity there.
fn zone_to_footprint_frame(mut z: Zone, xf: Xf) -> Zone {
    let inv = |p: Point| (p - xf.pos).rotated(-xf.angle);
    for ring in &mut z.outline {
        for p in ring.iter_mut() {
            *p = inv(*p);
        }
    }
    if !z.fills.is_empty() {
        z.fills = std::sync::Arc::new(z.fills.iter().map(|(l, r)| (*l, r.iter().map(|&p| inv(p)).collect())).collect());
    }
    z
}

fn read_zone(ctx: &mut Ctx, e: &Sexpr) -> Zone {
    let mut layers = ctx.layers(e);
    if layers.is_empty()
        && let Some(l) = e.child_str("layer") {
            layers.add_spec(l, ctx.copper);
        }
    let outline = e
        .children("polygon")
        .filter_map(|p| p.child("pts"))
        .map(read_pts)
        .collect();
    let fills = e
        .children("filled_polygon")
        .filter_map(|fp| {
            let l = fp.child_str("layer").and_then(LayerId::from_name)?;
            Some((l, read_pts(fp.child("pts")?)))
        })
        .collect::<Vec<_>>()
        .into();
    let fill = e.child("fill");
    let keepout = e.child("keepout").map(|k| {
        let allowed = |h: &str| k.child_str(h) == Some("allowed");
        Keepout {
            tracks: !allowed("tracks"),
            vias: !allowed("vias"),
            pads: !allowed("pads"),
            copperpour: !allowed("copperpour"),
            footprints: !allowed("footprints"),
            keep_in: None,
            height: None,
            stencil: None,
        }
    });
    let cp = e.child("connect_pads");
    let pad_connection = match cp.and_then(|c| c.arg(0)).and_then(|a| a.as_str()) {
        Some("yes") => ZoneConnection::Full,
        Some("no") => ZoneConnection::None,
        Some("thru_hole_only") => ZoneConnection::ThtThermal,
        _ => ZoneConnection::Thermal,
    };
    let island_removal = fill.and_then(|f| f.child_str("island_removal_mode")).and_then(|v| v.parse().ok()).unwrap_or(0);
    let min_island_area = fill.and_then(|f| f.child_f64("island_area_min")).unwrap_or(10.0);
    let filled = fill.is_some_and(|f| f.arg(0).and_then(|a| a.as_str()) == Some("yes"));
    let teardrop = e.child("attr").is_some_and(|a| a.child("teardrop").is_some());
    let smoothing = fill.and_then(|f| {
        let k = f.child_str("smoothing")?;
        let r = f.child("radius").map_or(0, |c| mm(c.arg(0)));
        (k != "none" && r > 0).then(|| (k.to_owned(), r))
    });
    Zone {
        smoothing,
        teardrop,
        pad_connection,
        island_removal,
        min_island_area,
        filled,
        net: ctx.net(e),
        layers,
        name: e.child_str("name").unwrap_or("").to_owned(),
        priority: e.child_str("priority").and_then(|p| p.parse().ok()).unwrap_or(0),
        outline,
        fills,
        clearance: e.child("connect_pads").and_then(|c| c.child("clearance")).map_or(0, |c| mm(c.arg(0))),
        min_thickness: e.child("min_thickness").map_or(0, |c| mm(c.arg(0))),
        thermal_gap: fill.and_then(|f| f.child("thermal_gap")).map_or(0, |c| mm(c.arg(0))),
        thermal_bridge_width: fill.and_then(|f| f.child("thermal_bridge_width")).map_or(0, |c| mm(c.arg(0))),
        keepout,
        uuid: e.child_str("uuid").unwrap_or("").to_owned(),
    }
}

/// Apply netclasses and design-rule minimums from the typed project settings (read through
/// `ticad-project`, which owns the project files).
pub fn apply_settings(b: &mut Board, s: &ticad_project::Settings) {
    b.auto_refill = s.auto_refill;
    b.teardrop_update_off = s.teardrop_update_off;
    let mm = crate::units::mm_f64;
    let rules = std::sync::Arc::make_mut(&mut b.rules);
    rules.ignored = s.ignored_checks.to_vec();
    rules.rule_severities = s.rule_severities.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let m = &s.minimums;
    let set = |dst: &mut Nm, v: Option<f64>| {
        if let Some(n) = v {
            *dst = mm(n);
        }
    };
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_clearance, m.clearance);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_track_width, m.track_width);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_via_diameter, m.via_diameter);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_through_hole, m.through_hole);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_hole_clearance, m.hole_clearance);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_copper_edge_clearance, m.copper_edge_clearance);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_hole_to_hole, m.hole_to_hole);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_annular_ring, m.annular_ring);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_silk_clearance, m.silk_clearance);
    set(&mut std::sync::Arc::make_mut(&mut b.rules).min_connection, m.min_connection);
    if b.rules.min_mask_web == 0 {
        set(&mut std::sync::Arc::make_mut(&mut b.rules).min_mask_web, m.solder_mask_min_width);
    }
    set(&mut std::sync::Arc::make_mut(&mut b.rules).mask_to_copper_clearance, m.solder_mask_to_copper_clearance);
    if let Some(n) = m.resolved_spokes {
        std::sync::Arc::make_mut(&mut b.rules).min_resolved_spokes = n;
    }
    std::sync::Arc::make_mut(&mut b.rules).clearance_pairs = s.clearance_pairs.iter().map(|c| (c.a.clone(), c.b.clone(), mm(c.clearance))).collect();
    let nm = |v: Option<f64>| v.map(mm);
    let classes = std::sync::Arc::make_mut(&mut b.rules).netclasses_mut();
    for c in &s.net_classes {
        classes.push(NetClass {
            name: c.name.clone(),
            clearance: nm(c.clearance),
            track_width: nm(c.track_width),
            via_diameter: nm(c.via_diameter),
            via_drill: nm(c.via_drill),
            diff_pair_gap: nm(c.diff_pair_gap),
            microvia_diameter: nm(c.microvia_diameter),
            microvia_drill: nm(c.microvia_drill),
            diff_pair_width: nm(c.diff_pair_width),
            diff_pair_via_gap: nm(c.diff_pair_via_gap),
            priority: c.priority,
            patterns: c.patterns.clone(),
        });
    }
    for (net, cls) in &s.assignments {
        if let Some(i) = b.rules.netclasses().iter().position(|c| c.name == *cls) {
            std::sync::Arc::make_mut(&mut b.rules).net_to_class_mut().entry(net.clone()).or_default().push(i);
        }
    }
    if let Some(d) = b.rules.netclasses().iter().find(|c| c.name == "Default").cloned() {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.clearance = d.clearance.unwrap_or(r.clearance);
        r.track_width = d.track_width.unwrap_or(r.track_width);
        r.via_size = d.via_diameter.unwrap_or(r.via_size);
        r.via_drill = d.via_drill.unwrap_or(r.via_drill);
    }
    b.sizes.track_widths = s.track_widths.iter().map(|w| mm(*w)).collect();
    b.sizes.via_sizes = s
        .via_dimensions
        .iter()
        .map(|(d, r)| crate::defaults::ViaSize { diameter: mm(*d), drill: mm(*r) })
        .collect();
    b.sizes.diff_pair_dimensions = s
        .diff_pair_dimensions
        .iter()
        .map(|(w, g, vg)| crate::defaults::DiffPairSize { width: mm(*w), gap: mm(*g), via_gap: mm(*vg) })
        .collect();
    let apply_cls = |dst: &mut crate::defaults::LayerClassDefaults, src: &ticad_project::ProLayerClassDefaults| {
        if let Some(w) = src.line_width {
            dst.line_width = mm(w);
        }
        if let Some(h) = src.text_size_v {
            dst.text_size.0 = mm(h);
        }
        if let Some(w) = src.text_size_h {
            dst.text_size.1 = mm(w);
        }
        if let Some(t) = src.text_thickness {
            dst.text_thickness = mm(t);
        }
        if let Some(i) = src.italic {
            dst.italic = i;
        }
        if let Some(u) = src.keep_upright {
            dst.keep_upright = u;
        }
    };
    apply_cls(&mut b.text_graphic_defaults.copper, &s.text_graphic_defaults.copper);
    apply_cls(&mut b.text_graphic_defaults.silk, &s.text_graphic_defaults.silk);
    apply_cls(&mut b.text_graphic_defaults.fab, &s.text_graphic_defaults.fab);
    apply_cls(&mut b.text_graphic_defaults.other, &s.text_graphic_defaults.other);
    if let Some(w) = s.text_graphic_defaults.courtyard_line_width {
        b.text_graphic_defaults.courtyard_line_width = mm(w);
    }
    if let Some(w) = s.text_graphic_defaults.board_outline_line_width {
        b.text_graphic_defaults.board_outline_line_width = mm(w);
    }
    let d = &s.dim_defaults;
    if let Some(u) = d.unit {
        b.dim_defaults.unit = match u {
            0 => crate::numeric::LengthUnit::In,
            1 => crate::numeric::LengthUnit::Mil,
            // 2 = Mm, 3 = Automatic in KiCad's DIM_UNITS_MODE.
            _ => crate::numeric::LengthUnit::Mm,
        };
    }
    if let Some(p) = d.precision
        && (0..=9).contains(&p)
    {
        let p = p as u32;
        b.dim_defaults.precision = Some(if p > 5 { p - 4 } else { p });
    }
    if let Some(a) = d.arrow_length_nm {
        b.dim_defaults.arrow_size = a;
    }
    if let Some(e) = d.extension_offset_nm {
        b.dim_defaults.ext_offset = e;
    }
    if let Some(k) = d.keep_text_aligned {
        b.dim_defaults.text_orientation = if k {
            crate::annot::TextOrientation::Aligned
        } else {
            crate::annot::TextOrientation::Horizontal
        };
    }
}
