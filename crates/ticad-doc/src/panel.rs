//! The panel document (ARCH_OUT_008): placed instances of one or more source boards, and the
//! ordinary board they flatten to.
//!
//! A panel holds no board geometry of its own. Each [`Instance`] names a source board and where a
//! copy of it goes; the sources are read when the instance is added and are never written.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::ops::{FlipAxis, flip_footprint_in_place, flip_local, norm_angle, place_footprint_in_place};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::annot::{Anchor, DimKind, TextItem};
use ticad_model::geom::graphic_bbox;
use ticad_model::layerdefs::LayerPairs;
use ticad_model::netgroup::Member;
use ticad_model::padstack::{BackDrillStop, Face, Padstack};
use ticad_model::pinpair::PadKey;
use ticad_model::{Board, Footprint, Graphic, GraphicGeom, LayerId, LayerSet, NetClass, NetId, PadShape, Point, Rect, TrackGeom, Zone};
use ticad_project::board_hash;
use ticad_sexpr::Sexpr;

/// The most instances a panel holds.
const MAX_INSTANCES: usize = 10_000;
/// The largest coordinate of an offset or a spacing: 10 m, in nanometres.
const MAX_OFFSET: i64 = 10_000_000_000;

/// Why a panel could not be read, written or changed.
#[derive(Debug)]
pub struct PanelError(pub String);

impl std::fmt::Display for PanelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PanelError {}

/// Where a copy of a board goes. A source point is first mirrored left to right (x negated), then
/// turned by `rotation` about the source's origin, then moved by `offset`. A mirrored copy also
/// swaps its front and back layers and reverses its inner copper layers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    pub offset: Point,
    /// Degrees, positive counter-clockwise on screen.
    pub rotation: f64,
    pub mirror: bool,
}

impl Transform {
    fn linear(&self, p: Point) -> Point {
        let p = if self.mirror { Point::new(-p.x, p.y) } else { p };
        p.rotated(self.rotation)
    }

    fn point(&self, p: Point) -> Point {
        self.linear(p) + self.offset
    }

    fn checked(mut self) -> Result<Transform, PanelError> {
        if !self.rotation.is_finite() {
            return Err(PanelError("the rotation is not a number".to_owned()));
        }
        if self.offset.x.unsigned_abs().max(self.offset.y.unsigned_abs()) > MAX_OFFSET as u64 {
            return Err(PanelError("the offset is out of range".to_owned()));
        }
        self.rotation = norm_angle(self.rotation);
        Ok(self)
    }
}

/// One copy of a source board on the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Unique in the panel. It names the copy's nets (`P3:GND`) and references (`R1_3`) and seeds
    /// its UUIDs, so the other copies keep theirs when one is added or removed.
    pub id: u32,
    /// The source board's path, relative to the panel's directory.
    pub board: String,
    pub transform: Transform,
}

/// A manufacturing panel.
#[derive(Clone, Debug)]
pub struct Panel {
    dir: PathBuf,
    instances: Vec<Instance>,
    sources: BTreeMap<String, Arc<Board>>,
    /// Nodes of the panel file this version does not know, written back as they were.
    pub(crate) extra: Vec<Sexpr>,
}

impl Panel {
    /// An empty panel (`panel.new`) whose source paths are relative to `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Panel {
        Panel { dir: dir.into(), instances: Vec::new(), sources: BTreeMap::new(), extra: Vec::new() }
    }

    /// The directory the source paths are relative to.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// The source board read from `board`, when an instance uses it.
    pub fn source(&self, board: &str) -> Option<&Board> {
        self.sources.get(board).map(Arc::as_ref)
    }

    /// Reads the source `board`, or returns the copy already held. Every source of one panel must
    /// have the same copper layers, since a panel is made from one stack.
    fn read_source(&self, board: &str) -> Result<Arc<Board>, PanelError> {
        if let Some(b) = self.sources.get(board) {
            return Ok(b.clone());
        }
        let path: &Path = &self.dir.join(board);
        let source = ticad_model::load(path).map_err(|e| PanelError(format!("{}: {e}", path.display())))?.0;
        if self.sources.values().any(|other| other.copper_stack() != source.copper_stack()) {
            return Err(PanelError(format!("{board} does not have the copper layers of the panel's other boards")));
        }
        Ok(Arc::new(source))
    }

    /// Adds an instance with its own id.
    pub(crate) fn insert(&mut self, mut instance: Instance) -> Result<(), PanelError> {
        if instance.id == 0 || self.instances.iter().any(|i| i.id == instance.id) {
            return Err(PanelError(format!("instance id {} is zero or repeated", instance.id)));
        }
        if self.instances.len() >= MAX_INSTANCES {
            return Err(PanelError(format!("a panel holds at most {MAX_INSTANCES} instances")));
        }
        instance.transform = instance.transform.checked()?;
        let source = self.read_source(&instance.board)?;
        self.sources.insert(instance.board.clone(), source);
        self.instances.push(instance);
        Ok(())
    }

    fn next_id(&self) -> Result<u32, PanelError> {
        let last = self.instances.iter().map(|i| i.id).max().unwrap_or(0);
        last.checked_add(1).ok_or_else(|| PanelError("no instance id is left".to_owned()))
    }

    /// Places one copy of `board` (`panel.add_instance`) and returns its id.
    pub fn add_instance(&mut self, board: &str, transform: Transform) -> Result<u32, PanelError> {
        let id = self.next_id()?;
        self.insert(Instance { id, board: board.to_owned(), transform })?;
        Ok(id)
    }

    /// Step and repeat (`panel.array`): `rows` by `columns` copies of `board`, `spacing` apart
    /// from outline to outline (x between columns, y between rows), with the top-left corner of
    /// the first outline at `at`. The ids are returned row by row. Nothing changes on an error.
    pub fn array(&mut self, board: &str, rows: u32, columns: u32, spacing: Point, at: Point) -> Result<Vec<u32>, PanelError> {
        let count = u64::from(rows) * u64::from(columns);
        if count == 0 || count > (MAX_INSTANCES - self.instances.len()) as u64 {
            return Err(PanelError(format!("an array needs 1 to {MAX_INSTANCES} copies in the panel, not {count} more")));
        }
        let range = 0..=MAX_OFFSET;
        if !range.contains(&spacing.x) || !range.contains(&spacing.y) {
            return Err(PanelError("the spacing is negative or out of range".to_owned()));
        }
        if at.x.unsigned_abs().max(at.y.unsigned_abs()) > MAX_OFFSET as u64 {
            return Err(PanelError("the position is out of range".to_owned()));
        }
        let size = outline_of(&*self.read_source(board)?, &Transform::default());
        if size.is_empty() {
            return Err(PanelError(format!("{board} is empty")));
        }
        let (w, h) = (size.max.x - size.min.x, size.max.y - size.min.y);
        let mut panel = self.clone();
        let mut ids = Vec::new();
        for row in 0..i64::from(rows) {
            for column in 0..i64::from(columns) {
                let step = Point::new(column.saturating_mul(w + spacing.x), row.saturating_mul(h + spacing.y));
                let offset = at + step - size.min;
                ids.push(panel.add_instance(board, Transform { offset, ..Transform::default() })?);
            }
        }
        *self = panel;
        Ok(ids)
    }

    /// Turns or mirrors a copy where it stands: the top-left corner of its outline's box stays.
    pub fn orient(&mut self, id: u32, rotation: f64, mirror: bool) -> Result<(), PanelError> {
        let missing = || PanelError(format!("no instance {id}"));
        let before = self.outline(id).ok_or_else(missing)?;
        let i = self.instances.iter_mut().find(|i| i.id == id).ok_or_else(missing)?;
        let source = self.sources.get(&i.board).ok_or_else(missing)?;
        let mut t = Transform { offset: Point::ZERO, rotation, mirror }.checked()?;
        t.offset = before.min - outline_of(source, &t).min;
        i.transform = t.checked()?;
        Ok(())
    }

    /// The box of a copy's board outline on the panel.
    pub fn outline(&self, id: u32) -> Option<Rect> {
        let i = self.instances.iter().find(|i| i.id == id)?;
        Some(outline_of(self.sources.get(&i.board)?, &i.transform))
    }

    /// The panel as one ordinary board, for checking and output. Every object gets a UUID made
    /// from the instance id and its source UUID; nets and references are named per instance.
    ///
    /// Board-wide settings (stack, rules, custom rules, text variables) are those of the first
    /// instance's board. Net classes of all sources are merged and assigned net by net.
    pub fn flatten(&self) -> Board {
        let mut out = Board::new();
        let Some(first) = self.instances.first().and_then(|i| self.sources.get(&i.board)) else { return out };
        settings(&mut out, first);
        for i in &self.instances {
            if let Some(source) = self.sources.get(&i.board) {
                Copy::new(i, source, first).add_to(&mut out);
            }
        }
        out
    }
}

/// The box of the board's outline lines (without their width) after `t`; of every item when the
/// board has no outline.
fn outline_of(b: &Board, t: &Transform) -> Rect {
    let footprint_graphics = b.footprints.iter().flat_map(|f| f.board_graphics().map(|(_, g)| g));
    let mut edges: Vec<Graphic> = b.graphics.iter().chain(footprint_graphics).filter(|g| g.layer == LayerId::EDGE_CUTS).cloned().collect();
    edges.iter_mut().for_each(|g| g.width = 0);
    if edges.is_empty() {
        let r = b.items_bbox();
        if r.is_empty() {
            return r;
        }
        let mut out = Rect::EMPTY;
        for p in [r.min, Point::new(r.max.x, r.min.y), r.max, Point::new(r.min.x, r.max.y)] {
            out.add_point(t.point(p));
        }
        return out;
    }
    // Edge.Cuts has no partner layer, so no layer pairs are needed.
    transform_graphics(edges, t, &LayerPairs::default()).iter().fold(Rect::EMPTY, |r, g| r.union(&graphic_bbox(g)))
}

/// A footprint with nothing in it, at the origin: the carrier that lets board-level graphics go
/// through the footprint flip and placement, so that they transform exactly as footprints do.
fn carrier(graphics: Vec<Graphic>) -> Footprint {
    let mut f = ticad_model::read::read_footprint_file("(footprint \"carrier\")").expect("a constant footprint reads").0;
    f.graphics = graphics;
    f.fields.clear();
    f
}

fn transform_graphics(graphics: Vec<Graphic>, t: &Transform, pairs: &LayerPairs) -> Vec<Graphic> {
    let mut f = carrier(graphics);
    if t.mirror {
        flip_footprint_in_place(&mut f, FlipAxis::LeftRight, pairs);
    }
    let angle = f.angle + t.rotation;
    place_footprint_in_place(&mut f, t.offset, angle);
    f.graphics
}

/// Keeps an outline-font text's glyphs, which the plain flip would drop for the stroke font:
/// mirrored with the text, and marked as belonging to its new shape.
fn carry_text_outline(was: &TextItem, now: &mut TextItem) {
    let Some(mut cache) = was.outline.clone().filter(|c| c.key == was.shape_key()) else { return };
    if now.style.mirrored != was.style.mirrored {
        cache.angle = norm_angle(-cache.angle);
        cache.polygons.iter_mut().flatten().for_each(|p| p.x = -p.x);
    }
    cache.key = now.shape_key();
    now.outline = Some(cache);
}

fn carry_outline(was: &Graphic, now: &mut Graphic) {
    if let (GraphicGeom::Text { item: was, .. }, GraphicGeom::Text { item: now, .. }) = (&was.geom, &mut now.geom) {
        carry_text_outline(was, now);
    }
}

/// Copies the settings that a board has once, from the first source.
fn settings(out: &mut Board, first: &Board) {
    out.version = first.version;
    out.layers = first.layers.clone();
    out.layer_pairs = first.layer_pairs.clone();
    out.route_layer_pairs = first.route_layer_pairs.clone();
    out.grids = first.grids.clone();
    out.stack = first.stack.clone();
    out.fab = first.fab.clone();
    out.sizes = first.sizes.clone();
    out.vars = first.vars.clone();
    out.dim_defaults = first.dim_defaults.clone();
    out.text_graphic_defaults = first.text_graphic_defaults.clone();
    out.zone_defaults = first.zone_defaults;
    out.drc_config = first.drc_config.clone();
    out.custom_rules = first.custom_rules.clone();
    out.rules = first.rules.clone();
    let rules = Arc::make_mut(&mut out.rules);
    rules.netclasses_mut().clear();
    rules.net_to_class_mut().clear();
}

/// A UUID that depends only on the instance and on what it is a copy of.
fn derive(instance: u32, old: &str) -> String {
    let h = board_hash(format!("ticad-panel\0{instance}\0{old}").as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h[..16]);
    // A version 8 (custom) UUID.
    b[6] = (b[6] & 0x0f) | 0x80;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The work of adding one instance to the flattened board.
struct Copy<'a> {
    id: u32,
    t: Transform,
    source: &'a Board,
    /// The layer each layer goes to when mirrored.
    pairs: LayerPairs,
    /// Board text variables are resolved now when the panel's differ from this source's.
    resolve: bool,
    /// Flattened net of each source net.
    nets: Vec<NetId>,
    /// How often each source UUID has named an item. A source file may repeat one.
    seen: RefCell<BTreeMap<String, u32>>,
}

impl<'a> Copy<'a> {
    fn new(i: &Instance, source: &'a Board, first: &Board) -> Copy<'a> {
        // No pairs: a copy that is not mirrored keeps every layer.
        let mut pairs = LayerPairs(Vec::new());
        if i.transform.mirror {
            // Inner copper reverses with the board; these come first, so they win over the
            // source's own pairs.
            let copper = source.copper_stack();
            let half = copper.len() / 2;
            pairs.0.extend(copper.iter().take(half).zip(copper.iter().rev()).map(|(a, b)| (*a, *b)));
            pairs.0.extend(source.layer_pairs.0.iter().copied());
        }
        Copy { id: i.id, t: i.transform, source, pairs, resolve: source.vars != first.vars, nets: Vec::new(), seen: RefCell::default() }
    }

    fn uuid(&self, old: &str) -> String {
        derive(self.id, old)
    }

    /// The new UUID of an item; one without a UUID is named by its kind and position. A repeat of
    /// a source UUID gets its own; what refers to that UUID refers to the first item.
    fn item(&self, old: &str, kind: &str, index: usize) -> String {
        let name = if old.is_empty() { format!("#{kind}/{index}") } else { old.to_owned() };
        let mut seen = self.seen.borrow_mut();
        let n = seen.entry(name.clone()).or_insert(0);
        *n += 1;
        if *n == 1 { self.uuid(&name) } else { self.uuid(&format!("{name}#{n}")) }
    }

    fn net_name(&self, name: &str) -> String {
        if name.is_empty() { String::new() } else { format!("P{}:{name}", self.id) }
    }

    fn name(&self, name: &str) -> String {
        if name.is_empty() { String::new() } else { format!("{name}_{}", self.id) }
    }

    fn net(&self, n: NetId) -> NetId {
        self.nets.get(n.0 as usize).copied().unwrap_or(NetId::NONE)
    }

    fn point(&self, p: Point) -> Point {
        self.t.point(p)
    }

    fn layer(&self, l: LayerId) -> LayerId {
        self.pairs.partner(l)
    }

    fn layers(&self, set: LayerSet) -> LayerSet {
        let mut out = LayerSet::EMPTY;
        set.iter().for_each(|l| out.insert(self.layer(l)));
        out
    }

    /// The angle of a text or barcode.
    fn angle(&self, a: f64) -> f64 {
        let a = if self.t.mirror { FlipAxis::LeftRight.text_angle(a) } else { a };
        norm_angle(a + self.t.rotation)
    }

    fn add_to(mut self, out: &mut Board) {
        for l in &self.source.layers {
            for id in [l.id, self.layer(l.id)] {
                if !out.layers.iter().any(|d| d.id == id)
                    && let Some(def) = self.source.layers.iter().find(|d| d.id == id)
                {
                    out.layers.push(def.clone());
                }
            }
        }
        self.nets = self.source.nets.iter().map(|n| out.intern_net(&self.net_name(n))).collect();
        self.net_classes(out);
        self.footprints(out);
        self.copper(out);
        self.drawings(out);
        self.definitions(out);
    }

    /// Adds this source's net classes and assigns each of its nets the classes it had there. The
    /// patterns are dropped: they were written for the old net names.
    fn net_classes(&self, out: &mut Board) {
        let classes = self.source.rules.netclasses();
        let rules = Arc::make_mut(&mut out.rules);
        let mut index = vec![0; classes.len()];
        // Default goes last, so that a renamed one does not outrank the source's other classes.
        let mut order: Vec<usize> = (0..classes.len()).collect();
        order.sort_by_key(|&i| classes[i].name == "Default");
        for i in order {
            let mut class = NetClass { patterns: Vec::new(), ..classes[i].clone() };
            let same_name = rules.netclasses().iter().position(|c| c.name == class.name);
            index[i] = match same_name {
                Some(at) if rules.netclasses()[at] == class => at,
                _ => {
                    if same_name.is_some() {
                        class.name = format!("{} (P{})", class.name, self.id);
                        // An identical copy of an earlier rename is shared.
                        let shared = rules.netclasses().iter().position(|c| {
                            c.name.starts_with(&format!("{} (P", classes[i].name)) && *c == NetClass { name: c.name.clone(), ..class.clone() }
                        });
                        if let Some(at) = shared {
                            index[i] = at;
                            continue;
                        }
                    }
                    rules.netclasses_mut().push(class);
                    rules.netclasses().len() - 1
                }
            };
        }
        for name in self.source.nets.iter().filter(|n| !n.is_empty()) {
            let assigned: Vec<usize> = ticad_model::netclass::classes_of(self.source, name).into_iter().map(|i| index[i]).collect();
            if !assigned.is_empty() {
                rules.net_to_class_mut().insert(self.net_name(name), assigned);
            }
        }
    }

    fn graphic_fields(&self, g: &mut Graphic, key: &str, index: usize) {
        g.uuid = self.item(&g.uuid, key, index);
        g.net = self.net(g.net);
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.uuid.clone_from(&g.uuid);
        }
    }

    /// The swaps a mirrored copy needs beyond layers and positions.
    fn padstack(&self, stack: &mut Padstack) {
        if !stack.uuid.is_empty() {
            stack.uuid = self.uuid(&stack.uuid);
        }
        if !self.t.mirror {
            return;
        }
        std::mem::swap(&mut stack.protection.top, &mut stack.protection.bottom);
        std::mem::swap(&mut stack.back_drill.top, &mut stack.back_drill.bottom);
        for cut in [&mut stack.back_drill.top, &mut stack.back_drill.bottom].into_iter().flatten() {
            if let BackDrillStop::Layer(uid) = &mut cut.stop
                && let Some(old) = self.source.stack.layer_by_uid(*uid)
                && let Some(new) = LayerId::from_name(&old.name).and_then(|l| self.source.stack.layer(&self.layer(l).name()))
            {
                *uid = new.uid;
            }
        }
        for p in &mut stack.post_machining {
            p.face = match p.face {
                Face::Top => Face::Bottom,
                Face::Bottom => Face::Top,
            };
        }
        if let Some(t) = &mut stack.test_point {
            t.layer = self.layer(t.layer);
        }
    }

    fn zone(&self, z: &mut Zone, index: usize) {
        z.uuid = self.item(&z.uuid, "zone", index);
        z.net = self.net(z.net);
        z.layers = self.layers(z.layers);
        if self.t.mirror
            && let Some(h) = z.keepout.as_mut().and_then(|k| k.height.as_mut())
        {
            std::mem::swap(&mut h.top, &mut h.bottom);
        }
    }

    fn map_zone(&self, z: &mut Zone, point: impl Fn(Point) -> Point) {
        z.outline.iter_mut().flatten().for_each(|p| *p = point(*p));
        // A mirror turns a ring's winding round, which the copper checks read.
        let ring = |ring: &[Point]| {
            let mut out: Vec<Point> = ring.iter().map(|&p| point(p)).collect();
            if self.t.mirror {
                out.reverse();
            }
            out
        };
        z.fills = Arc::new(z.fills.iter().map(|(l, r)| (self.layer(*l), ring(r))).collect());
    }

    fn footprints(&self, out: &mut Board) {
        for (n, source) in self.source.footprints.iter().enumerate() {
            let mut f = source.clone();
            // Keep-upright would turn a turned copy's text about its anchor, so that it no longer
            // covers what it covers on the source. The copy keeps the direction the source shows.
            if self.t.mirror || self.t.rotation != 0.0 {
                for g in &mut f.graphics {
                    if let GraphicGeom::Text { item, .. } = &mut g.geom
                        && item.frame.is_none()
                        && item.style.keep_upright
                    {
                        let a = item.angle.rem_euclid(360.0);
                        if a > 90.0 && a <= 270.0 {
                            item.angle = norm_angle(item.angle + 180.0);
                        }
                        item.style.keep_upright = false;
                    }
                }
            }
            // Zones and barcodes are in the footprint's frame, which a mirror turns over.
            for (i, z) in f.zones.iter_mut().enumerate() {
                self.zone(z, i);
                if self.t.mirror {
                    self.map_zone(z, flip_local);
                }
            }
            for (i, b) in f.barcodes.iter_mut().enumerate() {
                b.uuid = self.item(&b.uuid, "footprint barcode", i);
                if self.t.mirror {
                    b.at = flip_local(b.at);
                    b.angle = norm_angle(180.0 - b.angle);
                    b.layer = self.layer(b.layer);
                }
            }
            if self.t.mirror {
                flip_footprint_in_place(&mut f, FlipAxis::LeftRight, &self.pairs);
                for p in &mut f.pads {
                    std::mem::swap(&mut p.mask_paste.mask_on.front, &mut p.mask_paste.mask_on.back);
                    std::mem::swap(&mut p.mask_paste.paste_on.front, &mut p.mask_paste.paste_on.back);
                }
                std::mem::swap(&mut f.mask_paste.mask_on.front, &mut f.mask_paste.mask_on.back);
                std::mem::swap(&mut f.mask_paste.paste_on.front, &mut f.mask_paste.paste_on.back);
                f.embed_orientation = f.embed_orientation.map(|o| match o {
                    ticad_model::footprint::EmbedOrientation::Up => ticad_model::footprint::EmbedOrientation::Down,
                    ticad_model::footprint::EmbedOrientation::Down => ticad_model::footprint::EmbedOrientation::Up,
                });
            }
            let (from, to, angle) = (source.pos, self.point(source.pos), f.angle + self.t.rotation);
            place_footprint_in_place(&mut f, to, angle);

            let key = self.item(&source.uuid, "footprint", n);
            f.reference = self.name(&source.reference);
            for field in f.fields.iter_mut().filter(|f| f.name == "Reference") {
                field.text.clone_from(&f.reference);
            }
            for (i, p) in f.pads.iter_mut().enumerate() {
                p.uuid = self.item(&p.uuid, &format!("{key}/pad"), i);
                p.net = self.net(p.net);
                self.padstack(&mut p.padstack);
                if let PadShape::Custom { prims, .. } = &mut p.shape {
                    for (j, g) in prims.iter_mut().enumerate() {
                        self.graphic_fields(g, &format!("{key}/pad {i}/shape"), j);
                    }
                }
                // Custom shapes of single layers are in board coordinates too; the flip has
                // mirrored them about the footprint, the placement has not moved them.
                for (_, shape) in &mut p.padstack.layers {
                    if let PadShape::Custom { prims, .. } = &mut shape.shape {
                        let mut moved = carrier(std::mem::take(prims));
                        moved.pos = from;
                        place_footprint_in_place(&mut moved, to, self.t.rotation);
                        *prims = moved.graphics;
                    }
                }
            }
            // The artwork keeps the board's own designators: variables such as ${REFERENCE} are
            // resolved against the source footprint, so every copy prints the same silkscreen.
            for (i, (g, was)) in f.graphics.iter_mut().zip(&source.graphics).enumerate() {
                if let (GraphicGeom::Text { item, .. }, GraphicGeom::Text { item: resolved, .. }) =
                    (&mut g.geom, &resolved_graphic(self.source, Some(source), was).geom)
                {
                    item.text.clone_from(&resolved.text);
                }
                carry_outline(was, g);
                self.graphic_fields(g, &format!("{key}/graphic"), i);
            }
            // The artwork holds the source's designator as a plain text, so the reference field is
            // hidden: shown, a saved board would print both.
            f.fields.iter_mut().filter(|f| f.name == "Reference").for_each(|f| f.visible = false);
            f.uuid = key;
            out.footprints.push(f);
        }
    }

    fn copper(&self, out: &mut Board) {
        for (n, t) in self.source.tracks.iter().enumerate() {
            let mut t = t.clone();
            match &mut t.geom {
                TrackGeom::Segment { a, b } => (*a, *b) = (self.point(*a), self.point(*b)),
                TrackGeom::Arc { start, mid, end } => (*start, *mid, *end) = (self.point(*start), self.point(*mid), self.point(*end)),
            }
            t.layer = self.layer(t.layer);
            t.net = self.net(t.net);
            t.uuid = self.item(&t.uuid, "track", n);
            out.tracks.push(t);
        }
        let stack = self.source.copper_stack();
        let depth = |l: LayerId| stack.iter().position(|&s| s == l);
        for (n, v) in self.source.vias.iter().enumerate() {
            let mut v = v.clone();
            v.pos = self.point(v.pos);
            v.net = self.net(v.net);
            v.uuid = self.item(&v.uuid, "via", n);
            v.layers = (self.layer(v.layers.0), self.layer(v.layers.1));
            if depth(v.layers.0) > depth(v.layers.1) {
                v.layers = (v.layers.1, v.layers.0);
            }
            v.unused.zone_connections = self.layers(v.unused.zone_connections);
            v.padstack.layers.iter_mut().for_each(|(l, _)| *l = self.layer(*l));
            v.padstack.extra.iter_mut().for_each(|(l, _)| *l = self.layer(*l));
            self.padstack(&mut v.padstack);
            out.vias.push(v);
        }
        for (n, z) in self.source.zones.iter().enumerate() {
            let mut z = z.clone();
            let old = z.uuid.clone();
            self.zone(&mut z, n);
            self.map_zone(&mut z, |p| self.point(p));
            if let Some(room) = self.source.rooms.get(&old) {
                out.rooms.insert(z.uuid.clone(), room.clone());
            }
            if let Some(style) = self.source.zone_fill_styles.get(&old) {
                out.zone_fill_styles.insert(z.uuid.clone(), *style);
            }
            if let Some(d) = self.source.zone_degassing.get(&old) {
                out.zone_degassing.insert(z.uuid.clone(), *d);
            }
            if let Some(cutouts) = self.source.zone_cutouts.get(&old) {
                let moved = cutouts.iter().map(|(l, ring)| (self.layer(*l), ring.iter().map(|&p| self.point(p)).collect())).collect();
                out.zone_cutouts.insert(z.uuid.clone(), moved);
            }
            out.zones.push(z);
        }
        for (n, w) in self.source.wire_bonds.iter().enumerate() {
            let mut w = w.clone();
            w.uuid = self.item(&w.uuid, "wire bond", n);
            w.die_pad = self.uuid(&w.die_pad);
            w.finger_pad = self.uuid(&w.finger_pad);
            w.net = self.net(w.net);
            w.loop_profile.points.iter_mut().for_each(|p| *p = self.point(*p));
            out.wire_bonds.push(w);
        }
    }

    /// A board-level text through the same transform as graphics.
    fn text(&self, item: &TextItem) -> TextItem {
        let was = item;
        let item = if self.resolve { resolved_text(self.source, None, item).into_owned() } else { item.clone() };
        let g = Graphic {
            layer: item.layer,
            width: 0,
            filled: false,
            net: NetId::NONE,
            uuid: item.uuid.clone(),
            geom: GraphicGeom::Text { item: item.clone(), face: None },
        };
        match transform_graphics(vec![g], &self.t, &self.pairs).pop().map(|g| g.geom) {
            Some(GraphicGeom::Text { item: mut moved, .. }) => {
                carry_text_outline(was, &mut moved);
                moved
            }
            _ => item,
        }
    }

    fn anchor(&self, a: &Anchor) -> Anchor {
        let mut a = a.clone();
        match &mut a {
            Anchor::Pad { uuid } | Anchor::TrackEnd { uuid, .. } | Anchor::Vertex { uuid, .. } | Anchor::ArcCentre { uuid } => {
                *uuid = self.uuid(uuid);
            }
            Anchor::RefPoint { name } => *name = self.name(name),
        }
        a
    }

    /// Graphics, texts and annotations.
    fn drawings(&self, out: &mut Board) {
        let graphics = self.source.graphics.iter().map(|g| {
            if self.resolve { resolved_graphic(self.source, None, g).into_owned() } else { g.clone() }
        });
        for (n, (mut g, was)) in transform_graphics(graphics.collect(), &self.t, &self.pairs).into_iter().zip(&self.source.graphics).enumerate() {
            carry_outline(was, &mut g);
            self.graphic_fields(&mut g, "graphic", n);
            out.graphics.push(g);
        }
        for (n, t) in self.source.texts.iter().enumerate() {
            let mut t = self.text(t);
            t.uuid = self.item(&t.uuid, "text", n);
            out.texts.push(t);
        }
        for (n, d) in self.source.dimensions.iter().enumerate() {
            let mut d = d.clone();
            d.uuid = self.item(&d.uuid, "dimension", n);
            d.layer = self.layer(d.layer);
            for a in [&mut d.a, &mut d.b, &mut d.c] {
                *a = a.as_ref().map(|a| self.anchor(a));
            }
            d.last = d.last.map(|p| self.point(p));
            d.last_c = self.point(d.last_c);
            match d.kind {
                // The offset of an orthogonal dimension is along one axis, which a quarter turn
                // swaps and a mirror may negate.
                DimKind::Horizontal | DimKind::Vertical | DimKind::OrdinateX | DimKind::OrdinateY => {
                    let across = matches!(d.kind, DimKind::Horizontal | DimKind::OrdinateX);
                    let offset = self.t.linear(if across { Point::new(0, d.height) } else { Point::new(d.height, 0) });
                    if offset.x == 0 || offset.y == 0 {
                        let now_across = if d.height == 0 { across != (self.t.rotation.abs() == 90.0) } else { offset.x == 0 };
                        let ordinate = matches!(d.kind, DimKind::OrdinateX | DimKind::OrdinateY);
                        d.kind = match (now_across, ordinate) {
                            (true, false) => DimKind::Horizontal,
                            (false, false) => DimKind::Vertical,
                            (true, true) => DimKind::OrdinateX,
                            (false, true) => DimKind::OrdinateY,
                        };
                        d.height = if now_across { offset.y } else { offset.x };
                    }
                }
                DimKind::Aligned if self.t.mirror => d.height = -d.height,
                _ => {}
            }
            out.dimensions.push(d);
        }
        for (n, l) in self.source.leaders.iter().enumerate() {
            let mut l = l.clone();
            l.uuid = self.item(&l.uuid, "leader", n);
            l.target = l.target.as_ref().map(|a| self.anchor(a));
            l.last = self.point(l.last);
            l.callout = self.text(&l.callout);
            l.callout.uuid = self.item(&l.callout.uuid, "leader text", n);
            out.leaders.push(l);
        }
        // A table cannot turn: it keeps its rows level and moves to where its box lands.
        for (n, t) in self.source.tables.iter().enumerate() {
            let mut t = t.clone();
            t.uuid = self.item(&t.uuid, "table", n);
            t.layer = self.layer(t.layer);
            let (w, h) = (t.column_widths.iter().sum(), t.row_heights.iter().sum());
            let mut r = Rect::EMPTY;
            for corner in [Point::ZERO, Point::new(w, 0), Point::new(0, h), Point::new(w, h)] {
                r.add_point(self.point(t.at + corner));
            }
            t.at = r.min;
            out.tables.push(t);
        }
        for (n, b) in self.source.barcodes.iter().enumerate() {
            let mut b = b.clone();
            b.uuid = self.item(&b.uuid, "barcode", n);
            b.at = self.point(b.at);
            b.angle = self.angle(b.angle);
            b.layer = self.layer(b.layer);
            out.barcodes.push(b);
        }
        for p in &self.source.guides.points {
            let mut p = p.clone();
            p.name = self.name(&p.name);
            p.pos = self.point(p.pos);
            out.guides.points.push(p);
        }
    }

    /// Everything that names other objects: groups, locks, variants, pairs, net groups and the
    /// flexible regions.
    fn definitions(&self, out: &mut Board) {
        for g in &self.source.groups {
            let mut g = g.clone();
            g.uuid = self.uuid(&g.uuid);
            g.name = self.name(&g.name);
            g.members.iter_mut().for_each(|m| *m = self.uuid(m));
            out.groups.push(g);
        }
        out.locks.extend(self.source.locks.iter().map(|u| self.uuid(u)));
        out.never_moved.extend(self.source.never_moved.iter().map(|u| self.uuid(u)));
        for v in &self.source.variants {
            let overlay = v.overlay.iter().map(|(u, o)| (self.uuid(u), o.clone()));
            let existing = out.variants.iter_ids().find(|(_, o)| o.name == v.name).map(|(id, _)| id);
            match existing.and_then(|id| out.variants.get_mut(id)) {
                Some(o) => o.overlay.extend(overlay),
                None => {
                    let mut new = v.clone();
                    // A variant's UUID is its name's, whichever copy brought it first.
                    new.uuid = derive(0, &v.name);
                    new.active &= !out.variants.iter().any(|o| o.active);
                    new.overlay = overlay.collect();
                    out.variants.push(new);
                }
            }
        }
        for p in &self.source.diff_pairs {
            let mut p = p.clone();
            p.name = self.net_name(&p.name);
            p.positive = self.net_name(&p.positive);
            p.negative = self.net_name(&p.negative);
            out.diff_pairs.push(p);
        }
        let pad = |k: &PadKey| PadKey { reference: self.name(&k.reference), number: k.number.clone(), uuid: self.uuid(&k.uuid) };
        for p in &self.source.pin_pairs {
            let mut p = p.clone();
            p.name = self.name(&p.name);
            p.net = self.net_name(&p.net);
            (p.from, p.to) = (pad(&p.from), pad(&p.to));
            out.pin_pairs.push(p);
        }
        for g in &self.source.net_groups.groups {
            let mut g = g.clone();
            g.name = self.name(&g.name);
            for m in &mut g.members {
                match m {
                    Member::Net(n) | Member::DiffPair(n) => *n = self.net_name(n),
                    Member::PinPair { net, from, to } => {
                        *net = self.net_name(net);
                        (*from, *to) = (pad(from), pad(to));
                    }
                }
            }
            out.net_groups.groups.push(g);
        }
        for m in &self.source.net_groups.matched {
            let mut m = m.clone();
            m.group = self.name(&m.group);
            out.net_groups.matched.push(m);
        }
        for r in &self.source.regions {
            let mut r = r.clone();
            r.uuid = self.uuid(&r.uuid);
            r.name = self.name(&r.name);
            r.outline.iter_mut().for_each(|p| *p = self.point(*p));
            out.regions.push(r);
        }
        for b in &self.source.bend_lines {
            let mut b = b.clone();
            b.region = self.uuid(&b.region);
            b.line = (self.point(b.line.0), self.point(b.line.1));
            if self.t.mirror {
                b.angle = -b.angle;
            }
            out.bend_lines.push(b);
        }
    }
}
