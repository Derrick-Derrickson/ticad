//! The scene graph: one node per board body and per layer, its parts keyed by the uuid of the
//! object that drew them, then one per component model, per wire bond and per primitive body.
//!
//! A node is rebuilt part by part. [`Scene3d::update`] tessellates again only the layers the 2D
//! renderer would, and extrudes again only the parts whose shape, height or drill holes changed.
//! [`Scene3d::build`] is the same pass over an empty scene. All of it runs on the worker pool;
//! a UI uses [`Scene3d::spawn_build`] and [`Scene3d::spawn_update`] so that it never waits.
//!
//! Known limits:
//! - mask margins are not applied: a mask opens where the mask layer is drawn, as in the 2D view;
//! - every drill hole cuts the mask, so vias are never shown tented;
//! - silkscreen is not clipped by the mask openings;
//! - every body uses the board's main stack, not the stacks of board regions;
//! - a footprint in an embedded-component cavity has its models on the outer face;
//! - large boards give many triangles, mostly from round ends.

use std::any::Any;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc};

use rayon::prelude::*;
use ticad_core::{ChangeSet, Snapshot};
use ticad_geom::contour::chain;
use ticad_geom::index::graphic_prims;
use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::font::FontDb;
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, Rect};
use ticad_render::scene::{build_objects, SceneLayer};
use ticad_render::update::dirty_scene_layers;

use crate::extrude::{bbox, extrude, footprint, polys, rings, Mesh, Rings};
use crate::models::{self, Finish, MissingModel, Models, Placed, Transform};
use crate::primitive::{self, Made};
use crate::wire_bond::{self, Run};

/// Thickness given to silkscreen when the stack states none, nm.
pub const SILK_THICKNESS: i64 = 10_000;
/// Thickness given to paste (the stencil's) when the stack states none, nm.
pub const PASTE_THICKNESS: i64 = 100_000;

const MASKS: [LayerId; 2] = [LayerId::F_MASK, LayerId::B_MASK];
const SILKS_AND_PASTES: [LayerId; 4] = [LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_PASTE, LayerId::B_PASTE];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKey {
    /// One board body, in the order `bodies(snapshot)` gives them.
    Body(usize),
    /// A copper, mask, silkscreen or paste layer.
    Layer(LayerId),
    /// A component model: the footprint's place among the board's and the model's among its.
    Model(u32, u32),
    /// A wire bond, by its place among the board's.
    WireBond(u32),
    /// A primitive body: the footprint's place among the board's and the body's among its.
    Primitive(u32, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Bottom and top, nm above the back face of the board.
    pub z: (i64, i64),
    /// Meshes by source object uuid. A body and a solder mask sheet are one mesh under `""`.
    pub parts: BTreeMap<String, Arc<Mesh>>,
    /// Uuids of the objects the node is made from: the parts' objects; for a body its outline
    /// graphics and drill holes; for a mask the objects that open it.
    pub sources: BTreeSet<String>,
    /// Where the parts go, for meshes held in their own coordinates (component models, which
    /// share one mesh between instances); `None` when they are in the scene's.
    pub placement: Option<Transform>,
    /// The materials of a node that does not take its colour from its layer.
    pub finish: Option<Finish>,
}

impl Node {
    /// The lowest and highest corner of the placed parts, mm; `None` with no vertices.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let place = self.placement.unwrap_or(Transform::IDENTITY);
        let points = self.parts.values().flat_map(|m| m.positions.iter()).map(|p| place.apply(p.map(f64::from)));
        points.fold(None, |found, p| {
            let (lo, hi) = found.unwrap_or((p, p));
            Some((std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))))
        })
    }
}

/// The 2D shape of one object on one layer.
#[derive(Debug, PartialEq)]
struct Shape2 {
    rings: Rings,
    bbox: Rect,
}

#[derive(Debug, PartialEq)]
struct Hole {
    shape: Arc<Shape2>,
    /// The copper layers a blind or buried via joins; `None` goes through the board.
    span: Option<(LayerId, LayerId)>,
}

#[derive(Debug, PartialEq)]
struct BodyShape {
    rings: Rings,
    outline: BTreeSet<String>,
}

/// The board as meshes. Two scenes of the same revision of a board are equal.
#[derive(Debug, Default, PartialEq)]
pub struct Scene3d {
    rev: u64,
    nodes: BTreeMap<NodeKey, Node>,
    shapes: BTreeMap<(SceneLayer, String), Arc<Shape2>>,
    holes: BTreeMap<String, Hole>,
    bodies: Vec<BodyShape>,
    /// Where component models come from; `None` shows none.
    models: Attached,
    placed: BTreeMap<NodeKey, Placed>,
    missing: Vec<MissingModel>,
    wires: BTreeMap<NodeKey, Run>,
    primitives: BTreeMap<NodeKey, Made>,
}

/// The model source a scene keeps for its updates. It is not part of what the scene shows.
#[derive(Default)]
struct Attached(Option<Arc<Models>>);

impl fmt::Debug for Attached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() { "Models" } else { "None" })
    }
}

impl PartialEq for Attached {
    fn eq(&self, _: &Attached) -> bool {
        true
    }
}

/// A scene being built on the worker pool.
pub struct PendingScene3d {
    rx: mpsc::Receiver<Result<Scene3d, Failed>>,
    /// Set once a result has been taken: the worker may not have dropped its sender yet.
    given: Cell<bool>,
}

/// Why a scene did not come back from the worker pool. A scene given to [`Scene3d::spawn_update`]
/// is lost with it: build a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed(String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the 3D scene was not built: {}", self.0)
    }
}

impl std::error::Error for Failed {}

impl Failed {
    fn panicked(payload: Box<dyn Any + Send>) -> Failed {
        let text = payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        Failed(text.unwrap_or("an internal fault stopped the work").to_owned())
    }

    fn disconnected() -> Failed {
        Failed("the worker has no result to give".to_owned())
    }
}

impl PendingScene3d {
    /// The scene once it is ready, `Ok(None)` until then; never blocks. The scene or the failure
    /// is given once: asking again is an error.
    pub fn try_recv(&self) -> Result<Option<Scene3d>, Failed> {
        if self.given.get() {
            return Err(Failed("the scene was already given".to_owned()));
        }
        match self.rx.try_recv() {
            Ok(result) => {
                self.given.set(true);
                result.map(Some)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(Failed::disconnected()),
        }
    }

    /// Waits for the scene. Not for the UI thread.
    pub fn wait(self) -> Result<Scene3d, Failed> {
        self.rx.recv().map_err(|_| Failed::disconnected())?
    }

    fn spawn(f: impl FnOnce() -> Scene3d + Send + 'static) -> PendingScene3d {
        let (tx, rx) = mpsc::channel();
        rayon::spawn(move || {
            // A panic that left a job of the global pool would abort the program, so catch it.
            let _ = tx.send(catch_unwind(AssertUnwindSafe(f)).map_err(Failed::panicked));
        });
        PendingScene3d { rx, given: Cell::new(false) }
    }
}

impl Scene3d {
    /// The scene of `snapshot`'s board, without component models.
    pub fn build(snapshot: &Snapshot) -> Scene3d {
        Scene3d::from_source(snapshot, Attached::default())
    }

    /// The scene with the component models that `models` finds; updates keep them current. Loads
    /// model files, so not for the UI thread.
    pub fn build_with(snapshot: &Snapshot, models: Arc<Models>) -> Scene3d {
        Scene3d::from_source(snapshot, Attached(Some(models)))
    }

    fn from_source(snapshot: &Snapshot, models: Attached) -> Scene3d {
        let mut scene = Scene3d { models, ..Scene3d::default() };
        scene.refresh(&snapshot.board, None);
        scene.rev = snapshot.rev;
        scene
    }

    /// Brings the scene to `snapshot`, the board after `changes`. Change sets applied in order
    /// rebuild only what they touched; after a gap in the revisions everything is compared
    /// again. A snapshot no newer than the scene is ignored.
    pub fn update(&mut self, snapshot: &Snapshot, changes: &ChangeSet) {
        if snapshot.rev <= self.rev {
            return;
        }
        let next = changes.rev == self.rev + 1 && snapshot.rev == changes.rev;
        let dirty = next.then(|| dirty_scene_layers(changes)).flatten();
        self.refresh(&snapshot.board, dirty);
        self.rev = snapshot.rev;
    }

    /// [`Scene3d::build`] on the worker pool.
    pub fn spawn_build(snapshot: Arc<Snapshot>) -> PendingScene3d {
        PendingScene3d::spawn(move || Scene3d::build(&snapshot))
    }

    /// [`Scene3d::build_with`] on the worker pool.
    pub fn spawn_build_with(snapshot: Arc<Snapshot>, models: Arc<Models>) -> PendingScene3d {
        PendingScene3d::spawn(move || Scene3d::build_with(&snapshot, models))
    }

    /// [`Scene3d::update`] on the worker pool; the scene comes back through the handle.
    pub fn spawn_update(mut self, snapshot: Arc<Snapshot>, changes: Arc<ChangeSet>) -> PendingScene3d {
        PendingScene3d::spawn(move || {
            self.update(&snapshot, &changes);
            self
        })
    }

    /// The board revision the scene shows.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn nodes(&self) -> &BTreeMap<NodeKey, Node> {
        &self.nodes
    }

    /// The shown model references that have no node, in footprint order.
    pub fn missing_models(&self) -> &[MissingModel] {
        &self.missing
    }

    /// Brings the parts into line with `b`. `dirty` is the layers that may have changed, `None`
    /// for all of them.
    fn refresh(&mut self, b: &Board, mut dirty: Option<BTreeSet<SceneLayer>>) {
        let mut wanted = scene_layers(b);
        if let Some(d) = dirty.as_mut() {
            d.extend(variable_layers(b));
            wanted.retain(|l| d.contains(l));
        }
        let is_dirty = |l: &SceneLayer| dirty.as_ref().is_none_or(|d| d.contains(l));

        let (previous, kept): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.shapes).into_iter().partition(|((l, _), _)| is_dirty(l));
        self.shapes = kept;
        let shaped: Vec<((SceneLayer, String), Arc<Shape2>)> = build_objects(b, FontDb::system(), Some(&wanted))
            .into_par_iter()
            .filter_map(|o| {
                let rings = footprint(&o.geom);
                let bbox = bbox(&rings);
                (!rings.is_empty()).then(|| ((o.layer, o.uuid), Arc::new(Shape2 { rings, bbox })))
            })
            .collect();
        // The objects whose shape on a layer appeared, went or changed.
        let mut reshaped: BTreeSet<(SceneLayer, String)> = previous.keys().cloned().collect();
        for (key, shape) in shaped {
            if previous.get(&key) == Some(&shape) {
                reshaped.remove(&key);
            } else {
                reshaped.insert(key.clone());
            }
            self.shapes.insert(key, shape);
        }

        let holes = holes(b, &self.shapes);
        // Where a drill hole appeared, went or changed, the parts under it are cut again.
        let recut: Vec<Rect> = changed(&self.holes, &holes).chain(changed(&holes, &self.holes)).map(|h| h.shape.bbox).collect();
        self.holes = holes;

        let mut bodies_changed = false;
        if is_dirty(&SceneLayer::Board(LayerId::EDGE_CUTS)) {
            let bodies = body_shapes(b);
            bodies_changed = bodies != self.bodies;
            self.bodies = bodies;
        }

        let mut old = std::mem::take(&mut self.nodes);
        let heights = Heights::new(&b.stack);
        let copper = b.copper_stack();

        self.body_nodes(&mut old, heights.body(), bodies_changed || !recut.is_empty());

        for &layer in copper.iter().chain(&SILKS_AND_PASTES) {
            let z = heights.of(layer);
            let before = old.remove(&NodeKey::Layer(layer)).filter(|n| n.z == z);
            let on = [SceneLayer::Board(layer), SceneLayer::ZoneFill(layer)];
            let parts: BTreeMap<String, Arc<Mesh>> = self
                .layer_shapes(layer)
                .into_par_iter()
                .filter_map(|(uuid, shapes)| {
                    let kept = before.as_ref().and_then(|n| n.parts.get(uuid)).filter(|_| {
                        !on.iter().any(|l| reshaped.contains(&(*l, uuid.to_owned())))
                            && !shapes.iter().any(|s| recut.iter().any(|r| r.intersects(&s.bbox)))
                    });
                    let mesh = match kept {
                        Some(mesh) => mesh.clone(),
                        None => Arc::new(self.cut_part(&copper, layer, &shapes, z)),
                    };
                    (!mesh.is_empty()).then(|| (uuid.to_owned(), mesh))
                })
                .collect();
            if !parts.is_empty() {
                let sources = parts.keys().cloned().collect();
                self.nodes.insert(NodeKey::Layer(layer), Node { z, parts, sources, placement: None, finish: None });
            }
        }

        for layer in MASKS {
            // A board has a mask on a side when its stack does.
            if b.stack.layer(&layer.name()).is_none_or(|l| l.kind != StackKind::SolderMask) || self.bodies.is_empty() {
                continue;
            }
            let z = heights.of(layer);
            let on = [SceneLayer::Board(layer), SceneLayer::ZoneFill(layer)];
            let openings = self.layer_shapes(layer);
            let same = !bodies_changed && recut.is_empty() && !reshaped.iter().any(|(l, _)| on.contains(l));
            let before = old.remove(&NodeKey::Layer(layer)).filter(|n| same && n.z == z);
            let node = before.unwrap_or_else(|| {
                let mut removed = Polys::new();
                for shape in openings.values().flatten() {
                    removed.extend(polys(&shape.rings));
                }
                for hole in self.holes.values().filter(|h| reaches(&copper, h, layer)) {
                    removed.extend(polys(&hole.shape.rings));
                }
                let mut sheet = Polys::new();
                for body in &self.bodies {
                    sheet.extend(polys(&body.rings));
                }
                let mesh = extrude(&rings(&poly::difference(sheet, poly::union_all(removed), Rule::NonZero)), z);
                Node {
                    z,
                    parts: BTreeMap::from([(String::new(), Arc::new(mesh))]),
                    sources: openings.keys().map(|u| (*u).to_owned()).collect(),
                    placement: None,
                    finish: None,
                }
            });
            self.nodes.insert(NodeKey::Layer(layer), node);
        }

        // Models, wire bonds and primitive bodies stand on the outer copper. Each pass keeps the
        // nodes it would make again.
        let faces = (heights.of(LayerId::F_CU).1 as f64 / 1e6, heights.of(LayerId::B_CU).0 as f64 / 1e6);
        let (model_nodes, placed, missing) = match &self.models.0 {
            Some(source) => models::nodes(source, b, faces, &mut old, &self.placed),
            None => Default::default(),
        };
        let (wire_nodes, wires) = wire_bond::nodes(b, faces, &model_nodes, &mut old, &self.wires);
        let (body_nodes, primitives) = primitive::nodes(b, faces, &mut old, &self.primitives);
        (self.placed, self.missing, self.wires, self.primitives) = (placed, missing, wires, primitives);
        self.nodes.extend(model_nodes);
        self.nodes.extend(wire_nodes);
        self.nodes.extend(body_nodes);
    }

    /// The shapes on `layer`, its zone fills included, by source object.
    fn layer_shapes(&self, layer: LayerId) -> BTreeMap<&str, Vec<&Shape2>> {
        let mut out: BTreeMap<&str, Vec<&Shape2>> = BTreeMap::new();
        for ((l, uuid), shape) in &self.shapes {
            if matches!(l, SceneLayer::Board(x) | SceneLayer::ZoneFill(x) if *x == layer) {
                out.entry(uuid).or_default().push(shape);
            }
        }
        out
    }

    /// One object's mesh on `layer`: its shapes, less the drill holes that reach the layer.
    fn cut_part(&self, copper: &[LayerId], layer: LayerId, shapes: &[&Shape2], z: (i64, i64)) -> Mesh {
        let mut area = Polys::new();
        for shape in shapes {
            area.extend(polys(&shape.rings));
        }
        let mut drilled = Polys::new();
        for hole in self.holes.values().filter(|h| reaches(copper, h, layer)) {
            if shapes.iter().any(|s| s.bbox.intersects(&hole.shape.bbox)) {
                drilled.extend(polys(&hole.shape.rings));
            }
        }
        let area = poly::union_all(area);
        let area = if drilled.is_empty() { area } else { poly::difference(area, poly::union_all(drilled), Rule::NonZero) };
        extrude(&rings(&area), z)
    }

    /// One node per body: its outline less its cut-outs and the holes through the board.
    fn body_nodes(&mut self, old: &mut BTreeMap<NodeKey, Node>, z: (i64, i64), stale: bool) {
        for (i, body) in self.bodies.iter().enumerate() {
            let key = NodeKey::Body(i);
            if let Some(node) = old.remove(&key).filter(|n| !stale && n.z == z) {
                self.nodes.insert(key, node);
                continue;
            }
            let mut sources = body.outline.clone();
            let outline = polys(&body.rings);
            let area_of = bbox(&body.rings);
            let mut drilled = Polys::new();
            for (uuid, hole) in &self.holes {
                if hole.span.is_some() || !hole.shape.bbox.intersects(&area_of) {
                    continue;
                }
                // A castellation is centred on the edge and takes a bite out of it.
                let shape = polys(&hole.shape.rings);
                let at = hole.shape.bbox.center();
                if poly::contains(&outline, P::new(at.x as f64, at.y as f64))
                    || !poly::intersection(outline.clone(), shape.clone(), Rule::NonZero).is_empty()
                {
                    drilled.extend(shape);
                    sources.insert(uuid.clone());
                }
            }
            let area = poly::difference(outline, poly::union_all(drilled), Rule::NonZero);
            let parts = BTreeMap::from([(String::new(), Arc::new(extrude(&rings(&area), z)))]);
            self.nodes.insert(key, Node { z, parts, sources, placement: None, finish: None });
        }
    }
}

/// The renderer's layers that the 3D scene draws from.
fn scene_layers(b: &Board) -> BTreeSet<SceneLayer> {
    let mut out = BTreeSet::from([SceneLayer::Holes]);
    for l in b.copper_stack().into_iter().chain(MASKS).chain(SILKS_AND_PASTES) {
        out.extend([SceneLayer::Board(l), SceneLayer::ZoneFill(l)]);
    }
    out
}

/// Layers holding text with a variable: it can change with an object on another layer, which the
/// change set does not say.
fn variable_layers(b: &Board) -> BTreeSet<SceneLayer> {
    let has_variable = |g: &Graphic| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text.contains("${"));
    let graphics = b.graphics.iter().chain(b.footprints.iter().flat_map(|f| f.graphics.iter()));
    graphics
        .filter(|g| has_variable(g))
        .map(|g| g.layer)
        .chain(b.texts.iter().filter(|t| t.text.contains("${")).map(|t| t.layer))
        .chain(b.tables.iter().map(|t| t.layer))
        .map(SceneLayer::Board)
        .collect()
}

/// The entries of `a` that `b` does not hold.
fn changed<'a>(a: &'a BTreeMap<String, Hole>, b: &'a BTreeMap<String, Hole>) -> impl Iterator<Item = &'a Hole> {
    a.iter().filter(|(k, v)| b.get(*k) != Some(*v)).map(|(_, v)| v)
}

fn holes(b: &Board, shapes: &BTreeMap<(SceneLayer, String), Arc<Shape2>>) -> BTreeMap<String, Hole> {
    let through = [Some(&LayerId::F_CU), Some(&LayerId::B_CU)];
    shapes
        .iter()
        .filter(|((l, _), _)| *l == SceneLayer::Holes)
        .map(|((_, uuid), shape)| {
            let via = b.vias.by_uuid(uuid).and_then(|i| b.vias.get(i));
            let span = via.map(|v| v.layers).filter(|(a, z)| {
                let ends = [Some(a), Some(z)];
                ends != through && ends != [through[1], through[0]]
            });
            (uuid.clone(), Hole { shape: shape.clone(), span })
        })
        .collect()
}

/// Whether `hole` is drilled through `layer`. A blind via opens the mask, silkscreen and paste of
/// the outer side it starts on.
fn reaches(copper: &[LayerId], hole: &Hole, layer: LayerId) -> bool {
    let Some((a, b)) = hole.span else { return true };
    let at = |l: LayerId| {
        let l = if l.is_copper() { l } else if l.is_front() { LayerId::F_CU } else { LayerId::B_CU };
        copper.iter().position(|c| *c == l)
    };
    match (at(a), at(b), at(layer)) {
        (Some(a), Some(b), Some(l)) => (a.min(b)..=a.max(b)).contains(&l),
        _ => false,
    }
}

fn body_shapes(b: &Board) -> Vec<BodyShape> {
    // Where each outline graphic starts and ends, to tell which body it belongs to.
    let mut ends: Vec<(&str, [P; 2])> = Vec::new();
    let mut add = |g: &Graphic, uuid| {
        let mut g = g.clone();
        g.width = 0;
        g.filled = false;
        ends.extend(graphic_prims(&g).iter().map(|p| {
            let (a, z) = p.ends();
            (uuid, [a, z])
        }));
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        add(&resolved_graphic(b, None, g), g.uuid.as_str());
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            let uuid = if g.uuid.is_empty() { &f.uuid } else { &g.uuid };
            add(&resolved_graphic(b, Some(f), g), uuid.as_str());
        }
    }
    chain(b)
        .bodies
        .iter()
        .map(|body| {
            let mut area = Polys::ring(&body.outer);
            for hole in &body.holes {
                area.push_ring(hole);
            }
            let vertices: Vec<P> = std::iter::once(&body.outer).chain(&body.holes).flatten().copied().collect();
            // The outline chainer joins ends that are within 10 um.
            let on_body = |p: &P| vertices.iter().any(|v| (v.x - p.x).abs() < 10_000.0 && (v.y - p.y).abs() < 10_000.0);
            let outline = ends.iter().filter(|(_, e)| e.iter().any(on_body)).map(|(u, _)| (*u).to_owned()).collect();
            let rings = rings(&poly::union_all(area));
            BodyShape { rings, outline }
        })
        .collect()
}

/// Where each layer lies, from the layer stack: `z` is 0 at the back face of the board.
struct Heights<'a> {
    stack: &'a LayerStack,
    /// Bottom and top of the layers that make up the board's thickness, by stack position.
    slabs: BTreeMap<usize, (i64, i64)>,
    total: i64,
}

impl<'a> Heights<'a> {
    fn new(stack: &'a LayerStack) -> Heights<'a> {
        let mut total = 0;
        let mut slabs = BTreeMap::new();
        for (i, l) in stack.layers.iter().enumerate().rev() {
            if matches!(l.kind, StackKind::Copper | StackKind::Dielectric | StackKind::SolderMask) {
                slabs.insert(i, (total, total + l.thickness()));
                total += l.thickness();
            }
        }
        Heights { stack, slabs, total }
    }

    /// The body: from the bottom of the lowest dielectric to the top of the highest.
    fn body(&self) -> (i64, i64) {
        let dielectrics = || self.slabs.iter().filter(|(i, _)| self.stack.layers[**i].kind == StackKind::Dielectric).map(|(_, z)| *z);
        match (dielectrics().map(|z| z.0).min(), dielectrics().map(|z| z.1).max()) {
            (Some(lo), Some(hi)) => (lo, hi),
            _ => (0, self.total),
        }
    }

    /// Silkscreen lies on the outer faces and paste on the outer copper; the rest have the place
    /// the stack gives them.
    fn of(&self, layer: LayerId) -> (i64, i64) {
        let named = self.stack.layer(&layer.name());
        let given = |nominal| named.map(|l| l.thickness()).filter(|t| *t > 0).unwrap_or(nominal);
        match layer {
            LayerId::F_SILKS => (self.total, self.total + given(SILK_THICKNESS)),
            LayerId::B_SILKS => (-given(SILK_THICKNESS), 0),
            LayerId::F_PASTE => {
                let top = self.of(LayerId::F_CU).1;
                (top, top + given(PASTE_THICKNESS))
            }
            LayerId::B_PASTE => {
                let bottom = self.of(LayerId::B_CU).0;
                (bottom - given(PASTE_THICKNESS), bottom)
            }
            _ => self
                .stack
                .layers
                .iter()
                .position(|l| l.name == layer.name())
                .and_then(|i| self.slabs.get(&i).copied())
                .unwrap_or((0, self.total)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_worker_panic_is_reported() {
        let failed = PendingScene3d::spawn(|| panic!("bad outline")).wait().unwrap_err();
        assert_eq!(failed.to_string(), "the 3D scene was not built: bad outline");

        // A polling caller sees the failure too, not a build that never ends.
        let pending = PendingScene3d::spawn(|| panic!("{} outline", "bad"));
        let polled = loop {
            match pending.try_recv() {
                Ok(None) => std::thread::yield_now(),
                other => break other,
            }
        };
        assert_eq!(polled, Err(failed));
        assert!(pending.try_recv().is_err());
    }
}
