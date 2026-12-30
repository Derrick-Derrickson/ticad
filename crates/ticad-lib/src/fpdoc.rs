//! Footprint documents (T3.093, REQ_LIB_044, REQ_LIB_054, ARCH_LIB_002): a footprint opened as a
//! board holding that one footprint at the origin, and written back to its `.kicad_mod` file.
//!
//! What the board editor's tools work on is made a board item: the footprint's drawings become
//! board graphics, its user texts board texts, its zones board zones, and the dimensions, leaders,
//! tables and reference points of the file become the board's. The pads and fields stay in the
//! footprint.
//! Private layers are only a property of the footprint, so in the document their drawings are
//! drawn and edited like any other.
//!
//! Saving folds all of it back and compares it with the file as it is on disk: what did not change
//! keeps its text.

use crate::check::{check_footprint, LibRules};
use crate::library::LibError;
use crate::pretty::PrettyLibrary;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_drc::Violation;
use ticad_geom::ItemRef;
use ticad_model::annot::{Anchor, Dimension, Leader, Table, TextItem};
use ticad_model::{Board, Footprint, Graphic, GraphicGeom, LayerDef, LayerId, NetId, Point};
use ticad_sexpr::Sexpr;

/// The extension of a footprint file; a document of this file is a footprint document.
pub const FOOTPRINT_FILE_EXT: &str = "kicad_mod";

/// The file version whose syntax the document's board is written in.
const VERSION: u32 = 20241229;

/// Whether `path` names a footprint file.
pub fn is_footprint_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == FOOTPRINT_FILE_EXT)
}

/// The layers a footprint is drawn on: the two outer copper layers and the technical, user and
/// mechanical layers. A document adds the inner and private layers its footprint uses.
pub fn footprint_layers() -> Vec<LayerId> {
    let mut v = ticad_model::integrity::library_layers();
    for n in 1..=9 {
        if let Some(l) = LayerId::from_name(&format!("User.{n}"))
            && !v.contains(&l)
        {
            v.push(l);
        }
    }
    v
}

/// A footprint as a document.
#[derive(Debug)]
pub struct FootprintDoc {
    /// The footprint at the origin, with its drawings as board items.
    pub board: Board,
    /// The footprint file the document saves to.
    pub path: PathBuf,
}

impl FootprintDoc {
    /// Open `name` of `library`.
    pub fn open(library: &PrettyLibrary, name: &str) -> Result<FootprintDoc, LibError> {
        let source = library.load_tree(name)?;
        let loaded = Loaded::new(&source.1, Some(&source.0));
        Ok(FootprintDoc { board: loaded.board, path: library.item_path(name)? })
    }

    /// Open the footprint file `path`.
    pub fn open_file(path: &Path) -> Result<FootprintDoc, LibError> {
        let (library, name) = split(path)?;
        FootprintDoc::open(&library, &name)
    }

    /// The document of a footprint that is not read from a file, such as one placed on a board:
    /// it is turned to the front and put at the origin. It saves to `name` of `library`.
    pub fn from_footprint(library: &PrettyLibrary, name: &str, footprint: &Footprint) -> FootprintDoc {
        let mut front = footprint.clone();
        if front.layer == LayerId::B_CU {
            flip_footprint_in_place(&mut front, FlipAxis::LeftRight, &Board::new().layer_pairs);
        }
        let mut loaded = Loaded::new(&front, None);
        // Nets belong to the board it came from.
        for p in loaded.board.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()) {
            p.net = NetId::NONE;
        }
        for g in loaded.board.graphics.iter_mut() {
            g.net = NetId::NONE;
        }
        let path = library.dir().join(format!("{name}.{FOOTPRINT_FILE_EXT}"));
        FootprintDoc { board: loaded.board, path }
    }

    /// Write the document back to its file.
    pub fn save(&self) -> Result<(), String> {
        save_document(&self.board, &self.path, &self.path)
    }
}

/// Write the footprint document `board` to the footprint file `target`. `source` is the file the
/// document was read from: what the document did not change keeps the text it has there. A missing
/// `source` writes the footprint from the document alone.
pub fn save_document(board: &Board, source: &Path, target: &Path) -> Result<(), String> {
    unsupported(board)?;
    let text = |e: LibError| e.to_string();
    let (from, from_name) = split(source).map_err(text)?;
    let (to, to_name) = split(target).map_err(text)?;
    let read = match from.load_tree(&from_name) {
        Ok(r) => Some(r),
        Err(LibError::NotFound(_)) => None,
        Err(e) => return Err(text(e)),
    };
    let loaded = match &read {
        Some((tree, fp)) => Loaded::new(fp, Some(tree)),
        None => Loaded::new(&empty_footprint(board, &from_name), None),
    };
    // Nothing to write: the file keeps even the layout this writer would not give it.
    if read.is_some() && source == target && unchanged(&loaded.board, board) {
        return Ok(());
    }
    let footprint = loaded.fold(board);
    let orig = read.as_ref().map(|(t, f)| (t, f));
    to.save_from(&to_name, &footprint, orig, &|tree| {
        write_extras(tree, &loaded.board, board);
        write_locks(tree, board);
    })
    .map_err(text)
}

/// Whether everything a footprint file holds is the same in both documents.
fn unchanged(a: &Board, b: &Board) -> bool {
    a.footprints == b.footprints
        && a.graphics == b.graphics
        && a.texts == b.texts
        && a.zones == b.zones
        && a.dimensions == b.dimensions
        && a.leaders == b.leaders
        && a.tables == b.tables
        && a.guides == b.guides
        && a.locks == b.locks
        && unsupported(b).is_ok()
}

/// The footprint checker (REQ_LIB_056) on a footprint document. The violations' items are those of
/// the document board.
pub fn check_document(board: &Board) -> Vec<Violation> {
    let Some(first) = board.footprints.iter().next() else {
        let mut v = check_footprint(&drawn(board, empty_footprint(board, "")), &LibRules::default());
        v.iter_mut().for_each(|v| v.items.clear());
        return v;
    };
    let kept = first.graphics.len() as u32;
    let graphics = board.graphics.len() as u32;
    let mut out = check_footprint(&drawn(board, first.clone()), &LibRules::default());
    for item in out.iter_mut().flat_map(|v| v.items.iter_mut()) {
        if let ItemRef::FpGraphic { idx, .. } = *item
            && idx >= kept
        {
            let i = idx - kept;
            *item = if i < graphics { ItemRef::Graphic(i) } else { ItemRef::Text(i - graphics) };
        }
    }
    out
}

/// `f` with the document's board graphics and texts as its drawings, after those it holds.
fn drawn(board: &Board, mut f: Footprint) -> Footprint {
    f.graphics.extend(board.graphics.iter().cloned());
    f.graphics.extend(board.texts.iter().map(|t| text_graphic(t, None)));
    f
}

fn split(path: &Path) -> Result<(PrettyLibrary, String), LibError> {
    let name = path.file_stem().and_then(|s| s.to_str());
    match name.filter(|_| is_footprint_file(path)) {
        Some(name) => {
            let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            Ok((PrettyLibrary::open(dir), name.to_owned()))
        }
        None => Err(LibError::InvalidId(path.display().to_string())),
    }
}

/// The footprint of a document whose footprint was deleted, or which has no file yet.
fn empty_footprint(board: &Board, name: &str) -> Footprint {
    let node = Sexpr::List(vec![Sexpr::Atom("footprint".into()), Sexpr::Str(name.to_owned())]);
    let read = ticad_model::read::read_footprint_file(&ticad_sexpr::to_compact(&node));
    let mut f = match (board.footprints.iter().next(), read) {
        (Some(f), _) => f.clone(),
        (None, Ok((f, _))) => f,
        (None, Err(_)) => unreachable!("an empty footprint node reads"),
    };
    // A made-up uuid of the document is not the footprint's.
    if is_fallback(&f.uuid) {
        f.uuid.clear();
    }
    f.pads.clear();
    f.zones.clear();
    f.graphics.clear();
    f
}

/// What a footprint file cannot hold.
fn unsupported(b: &Board) -> Result<(), String> {
    let mut found = Vec::new();
    for (there, what) in [
        (b.footprints.len() > 1, "more than one footprint"),
        (!b.tracks.is_empty(), "tracks"),
        (!b.vias.is_empty(), "vias"),
        (!b.barcodes.is_empty(), "barcodes"),
        (!b.wire_bonds.is_empty(), "wire bonds"),
        (!b.groups.is_empty(), "groups"),
    ] {
        if there {
            found.push(what);
        }
    }
    if found.is_empty() {
        Ok(())
    } else {
        Err(format!("not saved, a footprint cannot hold {}: delete them first", found.join(", ")))
    }
}

/// How one drawing of the footprint as read stands in the document.
enum Slot {
    Graphic(Graphic),
    Text(TextItem),
    /// It stays in the footprint (a field's text).
    Kept,
}

/// A footprint as read, and the document made of it.
struct Loaded {
    /// The footprint as read, at the origin.
    read: Footprint,
    /// One entry per drawing of `read`.
    slots: Vec<Slot>,
    /// The document's uuid of each zone of `read`.
    zones: Vec<String>,
    board: Board,
}

/// The uuid the document knows the `index`th item of a list by: its own, unless the file names
/// none or an earlier item has it (KiCad's own libraries do), when a made-up one stands in.
fn distinct(seen: &mut HashSet<String>, own: &str, list: u32, index: usize) -> String {
    let uuid = if own.is_empty() || seen.contains(own) { fallback_uuid(list, index) } else { own.to_owned() };
    seen.insert(uuid.clone());
    uuid
}

/// The uuid to write for an item the document knows as `doc` and the file as `file`: the file's,
/// unless a dimension or leader hangs on the document's.
fn written(doc: &str, file: &str, anchored: &HashSet<String>) -> String {
    if is_fallback(doc) && !anchored.contains(doc) { file.to_owned() } else { doc.to_owned() }
}

/// A uuid for an item the file names none for, the same every time the file is read.
fn fallback_uuid(list: u32, index: usize) -> String {
    format!("f007{list:04x}-0000-4000-8000-{index:012x}")
}

fn is_fallback(uuid: &str) -> bool {
    uuid.starts_with("f007") && uuid[8..].starts_with("-0000-4000-8000-")
}

/// Put `f` at the origin, unrotated.
fn normalise(f: &mut Footprint) {
    if f.pos != Point::ZERO || f.angle != 0.0 {
        place_footprint_in_place(f, Point::ZERO, 0.0);
    }
}

/// Whether the node has a `locked` mark.
fn node_locked(n: &Sexpr) -> bool {
    n.child("locked").map_or_else(|| n.has_flag("locked"), |c| c.arg(0).and_then(|a| a.as_str()) != Some("no"))
}

impl Loaded {
    fn new(footprint: &Footprint, tree: Option<&Sexpr>) -> Loaded {
        let mut read = footprint.clone();
        normalise(&mut read);
        // The texts that are nodes of their own, and not the drawing of a field.
        let user_texts: Option<HashSet<&str>> = tree.map(|t| {
            t.args()
                .iter()
                .filter(|c| c.head().is_some_and(|h| h == "fp_text" || h == "fp_text_box"))
                .filter_map(|c| c.child_str("uuid"))
                .collect()
        });
        let mut doc = read.clone();
        // Commands find the footprint by its uuid; library files name none.
        if doc.uuid.is_empty() {
            doc.uuid = fallback_uuid(0, 0);
        }
        for (i, p) in doc.pads.iter_mut().enumerate() {
            if p.uuid.is_empty() {
                p.uuid = fallback_uuid(1, i);
            }
        }
        let mut graphics = Vec::new();
        let mut texts = Vec::new();
        let mut kept = Vec::new();
        let mut slots = Vec::new();
        let mut seen = HashSet::new();
        for (i, g) in read.graphics.iter().enumerate() {
            match &g.geom {
                GraphicGeom::Text { item, face } => {
                    let user = match &user_texts {
                        Some(u) => u.contains(g.uuid.as_str()),
                        None => !g.uuid.is_empty() && !read.fields.iter().any(|f| f.visible && f.text == item.text && f.layer == g.layer),
                    };
                    if user {
                        let mut item = item.clone();
                        item.uuid = distinct(&mut seen, &g.uuid, 4, i);
                        item.layer = g.layer;
                        item.font.clone_from(face);
                        texts.push(item.clone());
                        slots.push(Slot::Text(item));
                    } else {
                        kept.push(g.clone());
                        slots.push(Slot::Kept);
                    }
                }
                _ => {
                    let mut g = g.clone();
                    g.uuid = distinct(&mut seen, &g.uuid, 2, i);
                    graphics.push(g.clone());
                    slots.push(Slot::Graphic(g));
                }
            }
        }
        doc.graphics = kept;
        let zones: Vec<_> = std::mem::take(&mut doc.zones)
            .into_iter()
            .enumerate()
            .map(|(i, mut z)| {
                z.uuid = distinct(&mut seen, &z.uuid, 3, i);
                doc.zone_on_board(&z)
            })
            .collect();
        let zone_ids = zones.iter().map(|z| z.uuid.clone()).collect();

        let mut board = Board::new();
        board.version = VERSION;
        board.layers = layers_of(&read);
        for l in tree.map_or(&[][..], Sexpr::args) {
            if l.head().is_some_and(|h| h.starts_with("fp_"))
                && node_locked(l)
                && let Some(u) = l.child_str("uuid")
            {
                board.locks.insert(u.to_owned());
            }
        }
        board.footprints.push(doc);
        for g in graphics {
            board.graphics.push(g);
        }
        for t in texts {
            board.texts.push(t);
        }
        for z in zones {
            board.zones.push(z);
        }
        if let Some(tree) = tree {
            read_extras(&mut board, tree);
        }
        Loaded { read, slots, zones: zone_ids, board }
    }

    /// The footprint that the document `board`, made from this one and edited, stands for.
    fn fold(&self, board: &Board) -> Footprint {
        let anchored = anchored(board);
        let mut f = match board.footprints.iter().next() {
            Some(f) => f.clone(),
            None => empty_footprint(board, &self.read.lib_id),
        };
        rebase(&mut f);
        let shown: HashMap<&str, &Graphic> = board.graphics.iter().map(|g| (g.uuid.as_str(), g)).collect();
        let texts: HashMap<&str, &TextItem> = board.texts.iter().map(|t| (t.uuid.as_str(), t)).collect();
        let mut kept = std::mem::take(&mut f.graphics);
        let mut lifted: BTreeSet<&str> = BTreeSet::new();
        let mut out = Vec::with_capacity(self.read.graphics.len());
        for (slot, read) in self.slots.iter().zip(&self.read.graphics) {
            match slot {
                Slot::Graphic(was) => {
                    lifted.insert(&was.uuid);
                    let Some(&now) = shown.get(was.uuid.as_str()) else { continue };
                    let mut g = if now == was { read.clone() } else { now.clone() };
                    g.uuid = written(&now.uuid, &read.uuid, &anchored);
                    out.push(g);
                }
                Slot::Text(was) => {
                    lifted.insert(&was.uuid);
                    let Some(&now) = texts.get(was.uuid.as_str()) else { continue };
                    let mut g = if now == was { read.clone() } else { text_graphic(now, Some(read)) };
                    g.uuid = written(&now.uuid, &read.uuid, &anchored);
                    out.push(g);
                }
                Slot::Kept => {
                    if let Some(i) = kept.iter().position(|g| g.uuid == read.uuid) {
                        out.push(kept.remove(i));
                    }
                }
            }
        }
        out.append(&mut kept);
        // Drawings the file does not have yet. One that kept a made-up uuid from before the file
        // was last written is written without one again.
        for g in board.graphics.iter().filter(|g| !lifted.contains(g.uuid.as_str())) {
            out.push(Graphic { net: NetId::NONE, uuid: written(&g.uuid, "", &anchored), ..g.clone() });
        }
        for t in board.texts.iter().filter(|t| !lifted.contains(t.uuid.as_str())) {
            out.push(Graphic { uuid: written(&t.uuid, "", &anchored), ..text_graphic(t, None) });
        }
        f.graphics = out;
        for z in board.zones.iter() {
            let file = self.zones.iter().position(|u| *u == z.uuid).and_then(|i| self.read.zones.get(i));
            let uuid = written(&z.uuid, file.map_or("", |f| &f.uuid), &anchored);
            f.zones.push(ticad_model::Zone { net: NetId::NONE, uuid, ..z.clone() });
        }
        for p in &mut f.pads {
            p.net = NetId::NONE;
            if is_fallback(&p.uuid) && !anchored.contains(p.uuid.as_str()) {
                p.uuid.clear();
            }
        }
        f.uuid.clone_from(&self.read.uuid);
        f.lib_id.clone_from(&self.read.lib_id);
        f
    }
}

/// The drawing a text of the document stands for.
fn text_graphic(t: &TextItem, was: Option<&Graphic>) -> Graphic {
    Graphic {
        geom: GraphicGeom::Text { item: t.clone(), face: t.font.clone() },
        layer: t.layer,
        width: was.map_or(0, |g| g.width),
        filled: false,
        net: NetId::NONE,
        uuid: t.uuid.clone(),
    }
}

/// Make the origin the footprint's anchor again when the footprint was moved in the document:
/// nothing moves, the footprint's own coordinates become the document's.
fn rebase(f: &mut Footprint) {
    let (pos, angle) = (f.pos, f.angle);
    if pos == Point::ZERO && angle == 0.0 {
        return;
    }
    f.zones = f.zones.iter().map(|z| f.zone_on_board(z)).collect();
    for field in &mut f.fields {
        field.position = field.position.rotated(angle) + pos;
    }
    f.pos = Point::ZERO;
    f.angle = 0.0;
}

/// The uuids dimensions and leaders hang on.
fn anchored(b: &Board) -> HashSet<String> {
    let dims = b.dimensions.iter().flat_map(|d| [&d.a, &d.b, &d.c]);
    let leaders = b.leaders.iter().map(|l| &l.target);
    dims.chain(leaders)
        .flatten()
        .filter(|a| !matches!(a, Anchor::RefPoint { .. }))
        .map(|a| a.uuid().to_owned())
        .collect()
}

/// The document's layer table: the footprint layers, and every other layer the footprint uses.
fn layers_of(f: &Footprint) -> Vec<LayerDef> {
    let mut used: BTreeSet<LayerId> = footprint_layers().into_iter().collect();
    used.extend(f.graphics.iter().map(|g| g.layer));
    used.extend(f.private_layers.iter().copied());
    for p in &f.pads {
        used.extend((1..=30).map(LayerId::inner).filter(|&l| p.layers.contains(l) && !p.layers.contains(LayerId::F_CU)));
    }
    let inner = used.iter().copied().filter(|&l| l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU);
    let copper: Vec<LayerId> = [LayerId::F_CU].into_iter().chain(inner).chain([LayerId::B_CU]).collect();
    let others = used.iter().copied().filter(|l| !l.is_copper());
    let def = |id: LayerId| LayerDef { id, kind: if id.is_copper() { "signal" } else { "user" }.into(), user_name: None, function: None };
    copper.into_iter().chain(others).map(def).collect()
}

/// The dimensions, leaders, tables and reference points of a footprint node, as board items.
fn read_extras(board: &mut Board, tree: &Sexpr) {
    for c in tree.args() {
        match c.head() {
            Some("dimension") => {
                if let Some(l) = Leader::from_node(c) {
                    board.leaders.push(l);
                } else if let Some(d) = Dimension::from_node(c) {
                    board.dimensions.push(d);
                }
            }
            Some("table") => {
                if let Some(t) = Table::from_node(c) {
                    board.tables.push(t);
                }
            }
            _ => {}
        }
    }
    ticad_model::guides::read(board, tree);
    ticad_model::annot::dimension::read(board, tree);
    ticad_model::annot::leader::read(board, tree);
}

/// The extension properties that carry what the dimension, leader and table nodes cannot.
fn is_extra_key(k: &str) -> bool {
    k.starts_with("dim") || k.starts_with("leader.") || k == "guides"
}

fn extra_property(c: &Sexpr) -> bool {
    c.is("property")
        && c.arg(0)
            .and_then(|a| a.as_str())
            .and_then(|k| k.strip_prefix(ticad_model::ext::PREFIX))
            .is_some_and(is_extra_key)
}

fn is_extra_node(c: &Sexpr) -> bool {
    c.head().is_some_and(|h| h == "dimension" || h == "table")
}

/// Bring the dimension, leader and table nodes and their properties in the footprint node `tree`
/// from what `loaded` holds to what `board` holds. The board writer does the work, on a board
/// node made of just those children.
fn write_extras(tree: &mut Sexpr, loaded: &Board, board: &Board) {
    let mut fake = vec![Sexpr::Atom("kicad_pcb".into())];
    fake.extend(tree.args().iter().filter(|c| is_extra_node(c) || extra_property(c)).cloned());
    let out = ticad_core::save::update_tree(&Sexpr::List(fake), loaded, board);

    let new: Vec<Sexpr> = out.args().iter().filter(|c| is_extra_node(c)).cloned().collect();
    let old: Vec<Sexpr> = tree.args().iter().filter(|c| is_extra_node(c)).cloned().collect();
    if new != old
        && let Some(v) = tree.as_list_mut()
    {
        let first = v.iter().position(is_extra_node);
        v.retain(|c| !is_extra_node(c));
        let at = first.unwrap_or_else(|| {
            v.iter()
                .position(|c| c.head().is_some_and(|h| h == "pad" || h == "zone" || h == "group" || h == "model"))
                .unwrap_or(v.len())
        });
        let at = at.min(v.len());
        v.splice(at..at, new);
    }
    let keys: BTreeSet<String> =
        ticad_model::ext::keys(tree).into_iter().chain(ticad_model::ext::keys(&out)).filter(|k| is_extra_key(k)).collect();
    for k in keys {
        let want = ticad_model::ext::get(&out, &k);
        if ticad_model::ext::get(tree, &k) == want {
            continue;
        }
        match want {
            // A footprint node takes properties.
            Some(v) => {
                let _ = ticad_model::ext::set(tree, &k, &v);
            }
            None => {
                ticad_model::ext::remove(tree, &k);
            }
        }
    }
}

/// Mark the drawings of `tree` locked or not as the document has them.
fn write_locks(tree: &mut Sexpr, board: &Board) {
    let held: HashSet<&str> =
        board.graphics.iter().map(|g| g.uuid.as_str()).chain(board.texts.iter().map(|t| t.uuid.as_str())).collect();
    let Some(children) = tree.as_list_mut() else { return };
    for c in children.iter_mut().filter(|c| c.head().is_some_and(|h| h.starts_with("fp_"))) {
        let Some(uuid) = c.child_str("uuid").map(str::to_owned) else { continue };
        let want = board.locks.contains(&uuid);
        if !held.contains(uuid.as_str()) || node_locked(c) == want {
            continue;
        }
        if let Some(v) = c.as_list_mut() {
            v.retain(|x| !x.is("locked") && x.as_str() != Some("locked"));
            if want {
                let at = v.iter().position(|x| x.is("uuid")).unwrap_or(v.len());
                v.insert(at, Sexpr::List(vec![Sexpr::Atom("locked".into()), Sexpr::Atom("yes".into())]));
            }
        }
    }
}
