//! The shared fabrication model (ARCH_OUT_004). ticad builds it once from a snapshot, and each
//! intelligent-format writer and simulation export serialises it.
//!
//! # Coordinates
//!
//! Every coordinate and size is an integer number of nanometres in board coordinates, seen from
//! the top. X points right and **Y points down**. Bottom-side items are not mirrored. Each writer
//! applies the origin, units, and axis direction of the target format.
//!
//! # Layer contents
//!
//! A layer holds what the Gerber writer plots on that layer with default settings, in the same
//! order. Track arcs, graphic arcs, and circle outlines stay arcs here. Every feature also
//! carries attributes.
//!
//! # Determinism
//!
//! The builder cuts the work list into tiles with a fixed item count. It converts tiles in
//! parallel and concatenates them in tile order (ARCH_CORE_009).

use std::collections::BTreeMap;
use std::sync::Arc;

use ticad_geom::par::{par_items, NoCtx};
use ticad_model::fab::{self, FabParams};
use ticad_model::geom::arc_center;
use ticad_model::region::BoardRegion;
use ticad_model::stack::LayerStack;
use ticad_model::{
    Board, FabProperty, GraphicGeom, LayerId, MountType, NetId, Nm, Point, Shape, TrackGeom,
};

use crate::compose::LayerComposition;
use crate::drill::spans::{group_by_span, SpanKind};
use crate::drill::{BackDrillInfo, DrillSpan, DrillTable, HoleOrigin, HoleShape};
use crate::drill_cbore::PostMachiningInfo;
use crate::framework::{Settings, Snapshot};
use crate::gerber::writer::{
    fab_conn, work_items, work_ops, MacroDef, MacroPrim, Op, Work,
};
use crate::gerber::{options, GerberSettings};
use crate::natural_key;
use crate::variant::{components_for_board, NotFittedMode};

/// Sets the number of work items per tile. It is fixed, so the split depends only on the board.
const TILE: usize = 4096;

/// These documentation layers join the model when they hold a feature.
const DOCUMENTATION: [LayerId; 5] = [
    LayerId::F_FAB,
    LayerId::B_FAB,
    LayerId::F_CRTYD,
    LayerId::B_CRTYD,
    LayerId::DWGS_USER,
];

/// Selects what the builder puts in the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FabOptions {
    /// Names the assembly variant; `None` selects the active variant of the board.
    pub variant: Option<String>,
    /// Selects whether placements list not-fitted components (flagged) or omit them.
    pub not_fitted: NotFittedMode,
    /// The builder adds this to each plated finished size to give the tool size.
    pub plating_allowance: Nm,
}

/// Gives the board side of a layer or component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerSide {
    Top,
    Inner,
    Bottom,
}

/// Gives the purpose of a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerFunction {
    /// The top copper layer has `index` 1.
    Copper { index: usize, side: LayerSide },
    SolderMask(LayerSide),
    Legend(LayerSide),
    Paste(LayerSide),
    /// Holds the board outline and cut-outs.
    Profile,
    Assembly(LayerSide),
    Courtyard(LayerSide),
    Drawing,
}

/// Describes one part of a composite aperture, relative to the flash position.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AperturePart {
    Circle { center: Point, diameter: Nm },
    Polygon { points: Vec<Point> },
    /// Draws a straight stroke with round ends.
    Stroke { a: Point, b: Point, width: Nm },
}

/// Gives the shape of a flash, with orientation already applied.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Aperture {
    Circle { diameter: Nm },
    /// Covers the union of the parts.
    Composite(Vec<AperturePart>),
}

/// Gives the geometry of a feature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeatureShape {
    /// Draws a straight stroke with round ends.
    Line { a: Point, b: Point, width: Nm },
    /// Draws a circular stroke from `start` through `mid` to `end`.
    Arc { start: Point, mid: Point, end: Point, width: Nm },
    Flash { at: Point, aperture: Aperture },
    /// Fills a polygon. The last point does not repeat the first.
    Region { points: Vec<Point> },
}

/// Names the net, component, and pin of a feature or hole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureAttrs {
    /// Index into [`FabModel::nets`].
    pub net: Option<u32>,
    /// Holds the reference designator.
    pub component: Option<Arc<str>>,
    /// Pad number; set only with `component`.
    pub pin: Option<Arc<str>>,
    pub pin_function: Option<Arc<str>>,
    /// Holds the fabrication property of a pad, such as fiducial or test point.
    pub property: FabProperty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FabFeature {
    pub shape: FeatureShape,
    pub attrs: FeatureAttrs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FabLayer {
    pub layer: LayerId,
    /// Holds the canonical layer name (`F.Cu`).
    pub name: String,
    /// Holds the user name of the layer, if any.
    pub user_name: Option<String>,
    pub function: LayerFunction,
    /// Features are in drawing order.
    pub features: Vec<FabFeature>,
}

/// Describes one drilled hole or slot.
#[derive(Clone, Debug, PartialEq)]
pub struct FabHole {
    /// Gives the centre of the hole or slot.
    pub at: Point,
    /// Gives the two end centres of a slot.
    pub slot: Option<(Point, Point)>,
    /// Tells whether a via or a pad made the hole.
    pub origin: HoleOrigin,
    pub attrs: FeatureAttrs,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FabDrillTool {
    /// Matches the tool number in every other drill output.
    pub number: usize,
    pub finished_size: Nm,
    pub tool_size: Nm,
    /// Holds `(plus, minus)`.
    pub tolerance: Option<(Nm, Nm)>,
    pub plated: bool,
    pub shape: HoleShape,
    pub back_drill: Option<BackDrillInfo>,
    /// Present for a counterbore or countersink. `finished_size` is then its diameter.
    pub post_machining: Option<PostMachiningInfo>,
    pub hits: Vec<FabHole>,
}

/// Groups the tools that drill between one pair of copper layers, or that machine one side of the
/// board. A [`SpanKind::PostMachining`] span has the outer copper layer of its side at both ends.
#[derive(Clone, Debug, PartialEq)]
pub struct FabDrillSpan {
    pub span: DrillSpan,
    pub kind: SpanKind,
    /// Tools are in number order.
    pub tools: Vec<FabDrillTool>,
}

/// Describes one pad of a placed component.
#[derive(Clone, Debug, PartialEq)]
pub struct FabComponentPin {
    pub number: String,
    pub at: Point,
    /// Index into [`FabModel::nets`].
    pub net: Option<u32>,
}

/// Describes one component placement, resolved for the assembly variant.
#[derive(Clone, Debug, PartialEq)]
pub struct FabComponent {
    pub reference: String,
    pub value: String,
    /// Holds the library identifier of the footprint.
    pub footprint: String,
    pub at: Point,
    /// Holds the board angle in degrees.
    pub angle: f64,
    pub side: LayerSide,
    pub mount: MountType,
    pub fitted: bool,
    pub exclude_from_bom: bool,
    pub exclude_from_pos_files: bool,
    pub fields: BTreeMap<String, String>,
    pub pins: Vec<FabComponentPin>,
}

/// Connects a net to one component pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabNetPin {
    pub component: Arc<str>,
    pub pin: Arc<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabNet {
    pub name: String,
    /// Pins are unique and follow the natural order of reference and pad number.
    pub pins: Vec<FabNetPin>,
}

/// Holds the layer stack and the fabrication parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct FabStack {
    pub layers: LayerStack,
    pub thickness: Nm,
    pub surface_finish: Option<String>,
    pub mask_colour: Option<String>,
    pub legend_colour: Option<String>,
    pub params: FabParams,
    /// Lists the board regions. Each region holds a separate stack.
    pub regions: Vec<BoardRegion>,
}

/// Holds all data for a fabrication or simulation writer, independent of file format.
#[derive(Clone, Debug, PartialEq)]
pub struct FabModel {
    pub name: String,
    /// Copper comes first, top to bottom, then mask, legend, paste, profile, and documentation.
    pub layers: Vec<FabLayer>,
    pub drills: Vec<FabDrillSpan>,
    /// Components follow the natural order of references.
    pub components: Vec<FabComponent>,
    /// Nets are sorted by name. They keep the pins of components that `components` omits.
    pub nets: Vec<FabNet>,
    pub stack: FabStack,
}

/// Maps a board `NetId` to a model net index.
struct NetMap(Vec<Option<u32>>);

impl NetMap {
    fn get(&self, n: NetId) -> Option<u32> {
        self.0.get(n.0 as usize).copied().flatten()
    }
}

impl FabModel {
    /// Builds the model of `snapshot`. It fails if the board lacks the requested variant.
    pub fn from_snapshot(snapshot: &Snapshot, options: &FabOptions) -> Result<FabModel, String> {
        let b: &Board = &snapshot.board;
        let (mut nets, net_map) = net_table(b);
        let components = components(b, options, &net_map)?;
        netlist(b, &net_map, &mut nets);
        Ok(FabModel {
            name: snapshot.name.clone(),
            layers: layers(b, &net_map),
            drills: drills(b, options.plating_allowance, &net_map),
            components,
            nets,
            stack: FabStack {
                layers: b.stack.clone(),
                thickness: b.thickness(),
                surface_finish: fab::surface_finish(b).map(str::to_string),
                mask_colour: fab::mask_colour(b).map(str::to_string),
                legend_colour: fab::legend_colour(b).map(str::to_string),
                params: b.fab.clone(),
                regions: b.regions.iter().cloned().collect(),
            },
        })
    }
}

fn net_table(b: &Board) -> (Vec<FabNet>, NetMap) {
    let mut named: Vec<(&str, usize)> = b
        .nets
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.is_empty())
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    named.sort_unstable();
    let mut map = vec![None; b.nets.len()];
    let nets = named
        .iter()
        .enumerate()
        .map(|(new, &(name, old))| {
            map[old] = Some(new as u32);
            FabNet {
                name: name.to_string(),
                pins: Vec::new(),
            }
        })
        .collect();
    (nets, NetMap(map))
}

fn netlist(b: &Board, map: &NetMap, nets: &mut [FabNet]) {
    for f in b.footprints.iter() {
        if f.reference.is_empty() {
            continue;
        }
        let component: Arc<str> = f.reference.as_str().into();
        for p in &f.pads {
            if let Some(n) = map.get(p.net) {
                nets[n as usize].pins.push(FabNetPin {
                    component: component.clone(),
                    pin: p.number.as_str().into(),
                });
            }
        }
    }
    for net in nets {
        net.pins.sort_by_cached_key(|p| {
            (
                natural_key(&p.component),
                p.component.clone(),
                natural_key(&p.pin),
                p.pin.clone(),
            )
        });
        net.pins.dedup();
    }
}

fn components(b: &Board, options: &FabOptions, map: &NetMap) -> Result<Vec<FabComponent>, String> {
    let mut settings = Settings::new();
    if let Some(v) = &options.variant {
        settings.set("variant", toml::Value::String(v.clone()));
    }
    let mode = match options.not_fitted {
        NotFittedMode::Omit => "omit",
        NotFittedMode::Flag => "flag",
    };
    settings.set("not_fitted", toml::Value::String(mode.into()));
    let mut out: Vec<FabComponent> = components_for_board(b, &settings)?
        .into_iter()
        .map(|c| {
            let f = c.footprint;
            FabComponent {
                pins: f
                    .pads
                    .iter()
                    .map(|p| FabComponentPin {
                        number: p.number.clone(),
                        at: p.pos,
                        net: map.get(p.net),
                    })
                    .collect(),
                reference: f.reference,
                value: f.value,
                footprint: f.lib_id,
                at: f.pos,
                angle: f.angle,
                side: if f.layer == LayerId::B_CU {
                    LayerSide::Bottom
                } else {
                    LayerSide::Top
                },
                mount: f.attrs.mount,
                fitted: c.fitted,
                exclude_from_bom: c.exclude_from_bom,
                exclude_from_pos_files: c.exclude_from_pos_files,
                fields: c.fields,
            }
        })
        .collect();
    // The sort is stable, so duplicate references stay in board order.
    out.sort_by_cached_key(|c| (natural_key(&c.reference), c.reference.clone()));
    Ok(out)
}

fn side_of(l: LayerId) -> LayerSide {
    match l {
        LayerId::B_CU
        | LayerId::B_MASK
        | LayerId::B_SILKS
        | LayerId::B_PASTE
        | LayerId::B_FAB
        | LayerId::B_CRTYD => LayerSide::Bottom,
        _ => LayerSide::Top,
    }
}

fn function_of(l: LayerId, copper: &[LayerId]) -> LayerFunction {
    if l.is_copper() {
        let side = match l {
            LayerId::F_CU => LayerSide::Top,
            LayerId::B_CU => LayerSide::Bottom,
            _ => LayerSide::Inner,
        };
        let index = copper.iter().position(|x| *x == l).unwrap_or(0) + 1;
        return LayerFunction::Copper { index, side };
    }
    match l {
        LayerId::F_MASK | LayerId::B_MASK => LayerFunction::SolderMask(side_of(l)),
        LayerId::F_SILKS | LayerId::B_SILKS => LayerFunction::Legend(side_of(l)),
        LayerId::F_PASTE | LayerId::B_PASTE => LayerFunction::Paste(side_of(l)),
        LayerId::EDGE_CUTS => LayerFunction::Profile,
        LayerId::F_FAB | LayerId::B_FAB => LayerFunction::Assembly(side_of(l)),
        LayerId::F_CRTYD | LayerId::B_CRTYD => LayerFunction::Courtyard(side_of(l)),
        _ => LayerFunction::Drawing,
    }
}

fn layers(b: &Board, map: &NetMap) -> Vec<FabLayer> {
    let copper = b.copper_stack();
    let fabrication: Vec<LayerId> = LayerComposition::default_for_board(b)
        .files
        .into_iter()
        .flat_map(|f| f.layers)
        .collect();
    let ids: Vec<LayerId> = fabrication
        .iter()
        .copied()
        .chain(DOCUMENTATION)
        .collect();
    let settings = GerberSettings::default();
    let work = work_items(b);
    let conn = fab_conn(b);
    let tiles: Vec<&[Work]> = work.chunks(TILE).collect();

    let built = par_items(&ids, &NoCtx, |_, &l, _| {
        let openings = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) {
            options::via_mask_openings(b, l, &settings)
        } else {
            Vec::new()
        };
        let parts = par_items(&tiles, &NoCtx, |_, tile, _| {
            let mut out = Vec::new();
            let mut ops = Vec::new();
            for w in tile.iter() {
                if is_empty_polygon(w) || push_arcs(b, w, l, map, &mut out) {
                    continue;
                }
                work_ops(w, b, conn.as_ref(), l, &openings, &settings, &mut ops);
                if !ops.is_empty() {
                    push_ops(&mut ops, attrs_of(b, w, l, map), &mut out);
                }
            }
            out
        })
        .expect("no cancellation");
        parts.into_iter().flatten().collect::<Vec<FabFeature>>()
    })
    .expect("no cancellation");

    ids.iter()
        .zip(built)
        .filter(|(l, features)| fabrication.contains(l) || !features.is_empty())
        .map(|(&l, features)| FabLayer {
            layer: l,
            name: l.name().to_string(),
            user_name: b
                .layers
                .iter()
                .find(|d| d.id == l)
                .and_then(|d| d.user_name.clone()),
            function: function_of(l, &copper),
            features,
        })
        .collect()
}

/// Tells whether `w` is a polygon without points. It draws nothing, and the Gerber conversion
/// cannot take one with a stroke width.
fn is_empty_polygon(w: &Work) -> bool {
    matches!(w, Work::Graphic(g) if matches!(&g.geom, GraphicGeom::Poly(pts) if pts.is_empty()))
}

/// Returns the attributes for features that `w` draws on layer `l`.
fn attrs_of(b: &Board, w: &Work, l: LayerId, map: &NetMap) -> FeatureAttrs {
    let net = |n: NetId| FeatureAttrs {
        net: map.get(n),
        ..FeatureAttrs::default()
    };
    match w {
        Work::Zone(_, n, _) => net(*n),
        Work::Track(t) => net(t.net),
        Work::Via(v, _) => net(v.net),
        Work::Graphic(g) if l.is_copper() => net(g.net),
        Work::Pad(p, _, item) => {
            let component = match *item {
                ticad_geom::ItemRef::Pad { fp, .. } => {
                    let f = &b.footprints[fp as usize];
                    (!f.reference.is_empty()).then(|| Arc::<str>::from(f.reference.as_str()))
                }
                _ => None,
            };
            pad_attrs(p, component, map)
        }
        _ => FeatureAttrs::default(),
    }
}

fn pad_attrs(p: &ticad_model::Pad, component: Option<Arc<str>>, map: &NetMap) -> FeatureAttrs {
    FeatureAttrs {
        net: map.get(p.net),
        pin: component.as_ref().map(|_| p.number.as_str().into()),
        pin_function: component
            .as_ref()
            .and(p.pin_function.as_deref())
            .filter(|s| !s.is_empty())
            .map(Into::into),
        component,
        property: p.fab_property,
    }
}

/// Adds arcs for a track arc, graphic arc, or circle outline on layer `l`. It returns false
/// for every other item, and the caller then converts the drawing operations.
fn push_arcs(b: &Board, w: &Work, l: LayerId, map: &NetMap, out: &mut Vec<FabFeature>) -> bool {
    let mut push = |start: Point, mid: Point, end: Point, width: Nm| {
        out.push(FabFeature {
            shape: FeatureShape::Arc { start, mid, end, width },
            attrs: attrs_of(b, w, l, map),
        });
    };
    match w {
        Work::Track(t) if l.is_copper() && t.layer == l => match t.geom {
            TrackGeom::Arc { start, mid, end } if arc_center(start, mid, end).is_some() => {
                push(start, mid, end, t.width);
                true
            }
            _ => false,
        },
        Work::Graphic(g) if g.layer == l => match &g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end })
                if arc_center(*start, *mid, *end).is_some() =>
            {
                push(*start, *mid, *end, g.width.max(1));
                true
            }
            GraphicGeom::Simple(Shape::Circle { center: c, radius: r })
                if !g.filled && *r > 0 =>
            {
                let east = Point::new(c.x + r, c.y);
                let west = Point::new(c.x - r, c.y);
                push(east, Point::new(c.x, c.y + r), west, g.width.max(1));
                push(west, Point::new(c.x, c.y - r), east, g.width.max(1));
                true
            }
            _ => false,
        },
        _ => false,
    }
}

/// Converts the drawing operations of one item and leaves `ops` empty.
fn push_ops(ops: &mut Vec<Op>, attrs: FeatureAttrs, out: &mut Vec<FabFeature>) {
    for op in ops.drain(..) {
        let mut push = |shape| {
            out.push(FabFeature {
                shape,
                attrs: attrs.clone(),
            });
        };
        match op {
            Op::Line { a, b, w } => push(FeatureShape::Line { a, b, width: w.max(1) }),
            Op::Polyline { pts, w } => {
                for s in pts.windows(2) {
                    push(FeatureShape::Line { a: s[0], b: s[1], width: w.max(1) });
                }
            }
            Op::Flash { c, dia } => push(FeatureShape::Flash {
                at: c,
                aperture: Aperture::Circle { diameter: dia.max(1) },
            }),
            Op::MacroFlash { c, macro_def } => push(FeatureShape::Flash {
                at: c,
                aperture: composite(macro_def),
            }),
            Op::Region { pts } => push(FeatureShape::Region { points: pts }),
            // These are Gerber format attributes; `FeatureAttrs` replaces them.
            Op::Function(_) | Op::ObjectAttrsStart(_) | Op::ObjectAttrsEnd(_) => {}
        }
    }
}

fn composite(def: MacroDef) -> Aperture {
    Aperture::Composite(
        def.prims
            .into_iter()
            .map(|p| match p {
                MacroPrim::Circle { center, dia } => AperturePart::Circle {
                    center,
                    diameter: dia,
                },
                MacroPrim::Outline { pts } => AperturePart::Polygon { points: pts },
                MacroPrim::Line { a, b, width } => AperturePart::Stroke { a, b, width },
            })
            .collect(),
    )
}

/// Returns the attributes of every hole in [`DrillTable::from_board`] numbering order.
fn hole_attrs(b: &Board, map: &NetMap) -> Vec<(Point, HoleOrigin, FeatureAttrs)> {
    let mut out = Vec::new();
    for v in b.vias.iter().filter(|v| v.drill > 0) {
        let attrs = FeatureAttrs {
            net: map.get(v.net),
            ..FeatureAttrs::default()
        };
        out.push((v.pos, HoleOrigin::Via, attrs));
    }
    for f in b.footprints.iter() {
        let component: Option<Arc<str>> =
            (!f.reference.is_empty()).then(|| f.reference.as_str().into());
        for p in &f.pads {
            let Some(d) = &p.drill else { continue };
            if d.size.0 <= 0 || d.size.1 <= 0 {
                continue;
            }
            let at = p.pos + d.offset.rotated(p.angle);
            out.push((at, HoleOrigin::Pad, pad_attrs(p, component.clone(), map)));
        }
    }
    out
}

fn drills(b: &Board, allowance: Nm, map: &NetMap) -> Vec<FabDrillSpan> {
    let table = DrillTable::from_board(b, allowance);
    let attrs = hole_attrs(b, map);
    // Back-drill and post-machining hits carry no order number, so each matches its hole by position.
    let mut by_place: BTreeMap<(Point, HoleOrigin), usize> = BTreeMap::new();
    for (i, (at, origin, _)) in attrs.iter().enumerate() {
        by_place.entry((*at, *origin)).or_insert(i);
    }
    let mut spans: Vec<FabDrillSpan> = Vec::new();
    // Groups arrive in (post-machining, span, back-drill) order, which keeps the output deterministic.
    for group in group_by_span(b, &table) {
        let tools = group.tools.iter().map(|t| FabDrillTool {
            number: t.number,
            finished_size: t.finished_size,
            tool_size: t.tool_size,
            tolerance: t.tolerance,
            plated: t.plated,
            shape: t.shape,
            back_drill: t.back_drill.clone(),
            post_machining: t.post_machining,
            hits: t
                .hits
                .iter()
                .map(|h| {
                    let i = attrs
                        .get(h.order)
                        .map(|_| h.order)
                        .or_else(|| by_place.get(&(h.pos, h.origin)).copied());
                    FabHole {
                        at: h.pos,
                        slot: h.slot,
                        origin: h.origin,
                        attrs: i.map(|i| attrs[i].2.clone()).unwrap_or_default(),
                    }
                })
                .collect(),
        });
        spans.push(FabDrillSpan {
            span: group.span,
            kind: group.kind,
            tools: tools.collect(),
        });
    }
    spans
}
