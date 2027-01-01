//! EasyEDA board importer (`ARCH_IO_003`, `REQ_LIB_169`, `REQ_LIB_172`).
//!
//! Reads two kinds of file from disk:
//!
//! * standard edition: a JSON document whose `shape` array holds `~`-separated records, in
//!   units of 10 mil with y down;
//! * professional edition: a project archive (`.epro`, a ZIP) whose `PCB/*.epcb` and
//!   `FOOTPRINT/*.efoo` entries hold one JSON array per line, in mil with y up.
//!
//! Nothing is downloaded and no part is looked up by its identifier: a footprint the archive
//! does not hold is reported. Input is untrusted: sizes, entry counts and coordinates are
//! bounded, and archive entries are read into memory, never extracted to disk.

use super::{auto_map, ForeignLayer, ImportError, ImportOptions, ImportReport, Importer, LayerPreview};
use super::{LayerFunction, LayerMap};
use crate::loss::SourceLocation;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use ticad_geom::poly::{self, Polys};
use ticad_geom::prim::P;
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::padstack::Padstack;
use ticad_model::stack::LayerStack;
use ticad_model::{
    mm_f64, Drill, Field, Footprint, Graphic, GraphicGeom, Keepout, LayerDef, LayerId, LayerSet,
    NetClass, NetId, Nm, Pad, PadKind, PadShape, Point, Shape, Track, TrackGeom, Via, Zone,
    ZoneConnection, Board,
};

/// Largest file or archive entry read, in bytes.
const MAX_BYTES: u64 = 128 << 20;
/// Largest total of all entries read from one archive.
const MAX_ARCHIVE_BYTES: u64 = 256 << 20;
const MAX_ENTRIES: usize = 50_000;
/// Largest number of objects on an imported board. Components share footprint entries, so a
/// small archive could otherwise expand without bound.
const MAX_OBJECTS: usize = 2_000_000;
/// Largest number of points of one outline.
const MAX_POINTS: usize = 1_000_000;
/// Coordinates and sizes beyond 2 m are rejected.
const MAX_NM: f64 = 2.0e9;
/// Zone priority KiCad gives a standard edition solid region.
const SOLID_PRIORITY: u32 = 100;
/// Zone priority KiCad gives a professional edition fill. A pour's is this less its order.
const FILL_PRIORITY: u32 = 500;
/// Standard edition canvas unit: 10 mil.
const STD_UNIT_NM: f64 = 254_000.0;
/// Professional edition PCB unit: 1 mil.
const PRO_UNIT_NM: f64 = 25_400.0;

/// Importer for EasyEDA standard (JSON) and professional (project archive) board files.
pub struct EasyEdaImporter;

impl Importer for EasyEdaImporter {
    fn id(&self) -> &'static str {
        "easyeda"
    }

    fn name(&self) -> &'static str {
        "EasyEDA (standard and professional)"
    }

    fn probe(&self, head: &[u8]) -> bool {
        let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
        if head.starts_with(b"PK\x03\x04") {
            return has(b"project.json") || has(b".epcb") || has(b".efoo") || has(b".esch") || has(b".esym");
        }
        let text = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
        text.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
            && has(b"\"docType\"")
            && (has(b"\"head\"") || has(b"\"editorVersion\""))
    }

    fn import(&self, path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), ImportError> {
        let data = read_file(path)?;
        let source = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if data.starts_with(b"PK") {
            import_pro(&data, options, source)
        } else {
            import_std(&data, options, source)
        }
    }

    fn layers(&self, path: &Path) -> Result<Vec<LayerPreview>, ImportError> {
        let data = read_file(path)?;
        let (layers, objects) = if data.starts_with(b"PK") { pro_preview(&data)? } else { std_preview(&data)? };
        let foreign: Vec<SourceLayer> = layers.values().cloned().collect();
        let matched = auto_map(&foreign_layers(&foreign));
        Ok(layers
            .into_iter()
            .map(|(id, (name, _))| LayerPreview {
                matched: matched.resolve(&name),
                objects: objects.get(&id).copied().unwrap_or(0),
                name,
            })
            .collect())
    }
}

/// The bytes of the file at `path`, up to [`MAX_BYTES`].
fn read_file(path: &Path) -> Result<Vec<u8>, ImportError> {
    let err = |e: std::io::Error| ImportError(format!("{}: {e}", path.display()));
    let mut data = Vec::new();
    std::fs::File::open(path).map_err(err)?.take(MAX_BYTES + 1).read_to_end(&mut data).map_err(err)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(ImportError(format!("{}: file is larger than {MAX_BYTES} bytes", path.display())));
    }
    Ok(data)
}

// ---------------------------------------------------------------------------------------------
// Common builder
// ---------------------------------------------------------------------------------------------

/// Source layer: the name used for layer mapping and its function.
type SourceLayer = (String, LayerFunction);

/// The source layers of a file by their number, and the number of objects on each.
type Preview = (BTreeMap<u32, SourceLayer>, BTreeMap<u32, usize>);

fn foreign_layers(layers: &[SourceLayer]) -> Vec<ForeignLayer> {
    layers.iter().map(|(name, f)| ForeignLayer::new(name.clone()).with_function(*f)).collect()
}

struct Builder {
    board: Board,
    report: ImportReport,
    map: LayerMap,
    source: String,
    uuid: u64,
}

impl Builder {
    fn new(layers: &[SourceLayer], options: &ImportOptions, source: String) -> Self {
        let foreign = foreign_layers(layers);
        let mut map = if options.auto_map_unlisted { auto_map(&foreign) } else { LayerMap::new() };
        map.apply_overrides(&options.layer_map);
        let mut report = ImportReport::new("easyeda").with_source(source.clone());
        for (name, _) in layers {
            if map.is_dropped(name) {
                report.drop_object(
                    format!("layer:{name}"),
                    SourceLocation::with_path(format!("layer/{name}")).in_file(source.clone()),
                    "layer dropped by layer mapping",
                );
            }
        }
        Builder { board: Board::new(), report, map, source, uuid: 0 }
    }

    fn next_uuid(&mut self) -> String {
        self.uuid += 1;
        format!("00000000-0000-4000-8000-{:012x}", self.uuid)
    }

    fn loc(&self, item: &str) -> SourceLocation {
        SourceLocation::with_path(item).in_file(self.source.clone())
    }

    fn dropped(&mut self, item: &str, reason: &str) {
        let loc = self.loc(item);
        self.report.drop_object(item, loc, reason);
    }

    fn approx(&mut self, item: &str, reason: &str) {
        let loc = self.loc(item);
        self.report.approx_object(item, loc, reason);
    }

    fn net(&mut self, name: &str) -> NetId {
        if name.is_empty() {
            NetId::NONE
        } else {
            self.board.intern_net(name)
        }
    }

    /// The native layer of source layer `name`, reporting `item` when there is none.
    fn layer(&mut self, name: Option<&str>, item: &str) -> Option<LayerId> {
        let layer = name.and_then(|n| self.map.resolve(n));
        if layer.is_none() {
            let reason = format!("layer '{}' is not imported", name.unwrap_or("unknown"));
            self.dropped(item, &reason);
        }
        layer
    }

    fn count(&mut self) {
        self.report.imported_objects += 1;
    }

    /// A line or arc: copper becomes a track, every other layer a graphic.
    fn stroke(&mut self, shape: Shape, width: Nm, layer: LayerId, net: &str) {
        let uuid = self.next_uuid();
        if layer.is_copper() {
            let geom = match shape {
                Shape::Segment { a, b } => TrackGeom::Segment { a, b },
                Shape::Arc { start, mid, end } => TrackGeom::Arc { start, mid, end },
                // Circles and rectangles on copper are drawings, not tracks.
                _ => return self.graphic(GraphicGeom::Simple(shape), width, layer, false, net),
            };
            let net = self.net(net);
            self.board.tracks.push(Track { geom, width, layer, net, locked: false, uuid });
        } else {
            self.board.graphics.push(Graphic {
                geom: GraphicGeom::Simple(shape),
                layer,
                width,
                filled: false,
                net: NetId::NONE,
                uuid,
            });
        }
        self.count();
    }

    fn graphic(&mut self, geom: GraphicGeom, width: Nm, layer: LayerId, filled: bool, net: &str) {
        let net = if layer.is_copper() { self.net(net) } else { NetId::NONE };
        let uuid = self.next_uuid();
        self.board.graphics.push(Graphic { geom, layer, width, filled, net, uuid });
        self.count();
    }

    fn via(&mut self, pos: Point, size: Nm, drill: Nm, net: &str) {
        if drill <= 0 || size < drill {
            return self.dropped("via", "via drill is zero or larger than its pad");
        }
        let net = self.net(net);
        let padstack = Padstack { uuid: self.next_uuid(), ..Default::default() };
        let uuid = self.next_uuid();
        self.board.vias.push(Via {
            pos,
            size,
            drill,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net,
            locked: false,
            unused: Default::default(),
            padstack,
            uuid,
            drill_info: Default::default(),
        });
        self.count();
    }

    fn zone(&mut self, outline: Vec<Point>, layer: LayerId, net: &str, name: &str) -> Zone {
        let net = self.net(net);
        let d = &self.board.zone_defaults;
        let (thermal_gap, thermal_bridge_width) = (d.thermal_gap, d.thermal_bridge_width);
        Zone {
            net,
            layers: LayerSet::single(layer),
            name: name.to_owned(),
            priority: 0,
            outline: vec![outline],
            fills: Default::default(),
            clearance: self.board.rules.clearance,
            min_thickness: mm_f64(0.25),
            thermal_gap,
            thermal_bridge_width,
            keepout: None,
            pad_connection: ZoneConnection::Thermal,
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid: self.next_uuid(),
        }
    }

    fn push_zone(&mut self, zone: Zone) {
        self.board.zones.push(zone);
        self.count();
    }

    /// A rule area that keeps zone fills out of `outline`.
    fn keepout_pour(&mut self, outline: Vec<Point>, layer: LayerId) -> Zone {
        let mut z = self.zone(outline, layer, "", "cutout");
        z.filled = false;
        z.keepout = Some(Keepout { copperpour: true, ..Keepout::default() });
        z
    }

    /// A zone that holds a filled area of the file, as KiCad makes of one. The fill is the area
    /// inside `rings` by the even-odd rule. `rings` is also the outline, unless one ring lies
    /// outside the first: a zone reads every further outline ring as a hole, so the outline is
    /// then the bounding box, as in KiCad's import of a professional edition fill.
    fn solid_zone(&mut self, rings: Vec<Vec<Point>>, layer: LayerId, net: &str, priority: u32) -> Option<Zone> {
        let pts: Vec<Vec<P>> = rings.iter().map(|r| r.iter().map(|&p| P::from(p)).collect()).collect();
        let area = poly::union(Polys::from(pts), Polys::new(), poly::Rule::EvenOdd);
        let fills: Vec<(LayerId, Vec<Point>)> = poly::fracture(&area)
            .into_iter()
            .map(|r| (layer, r.into_iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect()))
            .collect();
        let first = rings.first()?.clone();
        let net = if layer.is_copper() { net } else { "" };
        let mut z = self.zone(first, layer, net, "");
        let outer = Polys::ring(&z.outline[0].iter().map(|&p| P::from(p)).collect::<Vec<_>>());
        if rings[1..].iter().flatten().all(|&p| poly::contains(&outer, P::from(p))) {
            z.outline = rings;
        } else {
            let (mut min, mut max) = (z.outline[0][0], z.outline[0][0]);
            for p in rings.iter().flatten() {
                min = Point::new(min.x.min(p.x), min.y.min(p.y));
                max = Point::new(max.x.max(p.x), max.y.max(p.y));
            }
            z.outline = vec![vec![min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)]];
        }
        z.priority = priority;
        z.fills = Arc::new(fills);
        Some(z)
    }

    /// Report what differs for a filled area that became a zone on a layer without copper.
    fn non_copper_zone(&mut self, layer: LayerId, item: &str) {
        if layer == LayerId::EDGE_CUTS {
            let reason = "a filled area on the board outline is a zone on Edge.Cuts, as in KiCad: \
                          it is not part of the outline";
            self.approx(item, reason);
        }
        if !layer.is_copper() {
            let reason = "a zone on a layer without copper: refilling zones removes its fill";
            self.approx(item, reason);
        }
    }

    fn text_item(&mut self, t: &TextSpec, layer: LayerId) -> TextItem {
        let mut item = TextItem::default();
        item.uuid = self.next_uuid();
        item.text = t.text.clone();
        item.at = t.at;
        item.angle = t.angle;
        item.layer = layer;
        item.size = (t.height, t.height);
        item.thickness = t.thickness;
        item.h = t.h;
        item.v = t.v;
        item.style = TextStyle { mirrored: t.mirrored, keep_upright: true, ..item.style };
        item
    }

    fn text(&mut self, t: &TextSpec, layer: LayerId) {
        let item = self.text_item(t, layer);
        self.board.texts.push(item);
        self.count();
    }

    /// Fail when the objects and report entries so far exceed [`MAX_OBJECTS`].
    fn check_size(&self) -> Result<(), ImportError> {
        if self.report.imported_objects + self.report.losses.len() > MAX_OBJECTS {
            return Err(ImportError(format!("the board has more than {MAX_OBJECTS} objects")));
        }
        Ok(())
    }

    /// A class that leaves a value unset would otherwise give its nets zero for it, so the
    /// board defaults are also the `Default` class.
    fn default_class(&mut self) {
        let classes = self.board.rules.netclasses();
        if classes.is_empty() || classes.iter().any(|c| c.name == "Default") {
            return;
        }
        let r = &self.board.rules;
        let class = netclass(
            "Default",
            &RuleValues {
                clearance: Some(r.clearance),
                track_width: Some(r.track_width),
                via_diameter: Some(r.via_size),
                via_drill: Some(r.via_drill),
            },
        );
        // Appended last, so the member indices of the other classes hold.
        Arc::make_mut(&mut self.board.rules).netclasses_mut().push(class);
    }

    /// Define every layer in use, the stack and the outline check. `inner` is the number of
    /// inner copper layers of the source, used or not.
    fn finish(mut self, thickness: Option<Nm>, inner: u8) -> (Board, ImportReport) {
        self.default_class();
        if self.board.footprints.iter().any(|f| !f.pads.is_empty()) {
            self.approx("pads", "per-pad solder mask and paste expansions are not read");
        }
        if self.board.zones.iter().any(|z| z.keepout.is_none() && z.fills.is_empty()) {
            self.approx("zones", "saved pour fills are not imported: refill the zones");
        }
        if self.report.imported_objects > 0 {
            self.approx("locks", "locked flags are not read");
        }
        let mut used: BTreeSet<LayerId> = [
            LayerId::F_CU,
            LayerId::B_CU,
            LayerId::F_MASK,
            LayerId::B_MASK,
            LayerId::F_PASTE,
            LayerId::B_PASTE,
            LayerId::F_SILKS,
            LayerId::B_SILKS,
            LayerId::F_FAB,
            LayerId::B_FAB,
            LayerId::F_CRTYD,
            LayerId::B_CRTYD,
            LayerId::EDGE_CUTS,
        ]
        .into();
        let b = &self.board;
        used.extend(b.tracks.iter().map(|t| t.layer));
        used.extend(b.zones.iter().flat_map(|z| z.layers.iter()));
        used.extend(b.footprints.iter().flat_map(|f| &f.zones).flat_map(|z| z.layers.iter()));
        used.extend(b.graphics.iter().map(|g| g.layer));
        used.extend(b.texts.iter().map(|t| t.layer));
        for fp in &b.footprints {
            used.extend(fp.graphics.iter().map(|g| g.layer));
        }
        // Inner layers are contiguous: a stack with In2.Cu also has In1.Cu.
        let used_inner = (1..=30u8).rev().find(|&n| used.contains(&LayerId::inner(n))).unwrap_or(0);
        // A board has an even number of copper layers: KiCad does not open any other.
        let top_inner = used_inner.max(inner).next_multiple_of(2);
        used.extend((1..=top_inner).map(LayerId::inner));
        for &id in &used {
            let kind = if id.is_copper() { "signal" } else { "user" };
            self.board.layers.push(LayerDef { id, kind: kind.to_owned(), user_name: None, function: None });
        }
        let mut copper = vec!["F.Cu".to_owned()];
        copper.extend((1..=top_inner).map(|n| LayerId::inner(n).name()));
        copper.push("B.Cu".to_owned());
        self.board.stack = LayerStack::default_for(&copper, thickness.unwrap_or(mm_f64(1.6)));
        if !self.board.graphics.iter().any(|g| g.layer == LayerId::EDGE_CUTS) {
            self.dropped("outline", "the file has no board outline");
        }
        (self.board, self.report)
    }
}

struct TextSpec {
    text: String,
    at: Point,
    angle: f64,
    height: Nm,
    thickness: Nm,
    mirrored: bool,
    h: HAlign,
    v: VAlign,
}

/// A pad in board coordinates, common to both editions.
struct PadSpec {
    number: String,
    at: Point,
    angle: f64,
    size: (Nm, Nm),
    shape: PadShape,
    /// `None`: through all copper layers; else the one copper layer of an SMD pad.
    side: Option<LayerId>,
    /// (x, y) hole size in the pad's frame; zero when there is no hole.
    hole: (Nm, Nm),
    plated: bool,
    net: String,
}

impl Builder {
    fn pad(&mut self, p: PadSpec, inner: u8) -> Option<Pad> {
        let item = format!("pad/{}", p.number);
        let has_hole = p.hole.0 > 0 && p.hole.1 > 0;
        let mut layers = LayerSet::EMPTY;
        let kind = match p.side {
            Some(cu) => {
                layers.insert(cu);
                if cu == LayerId::F_CU {
                    layers.insert(LayerId::F_PASTE);
                    layers.insert(LayerId::F_MASK);
                } else if cu == LayerId::B_CU {
                    layers.insert(LayerId::B_PASTE);
                    layers.insert(LayerId::B_MASK);
                }
                PadKind::Smd
            }
            None => {
                if !has_hole {
                    self.dropped(&item, "a multi-layer pad without a hole");
                    return None;
                }
                for n in 1..=inner {
                    layers.insert(LayerId::inner(n));
                }
                for l in [LayerId::F_CU, LayerId::B_CU, LayerId::F_MASK, LayerId::B_MASK] {
                    layers.insert(l);
                }
                if p.plated { PadKind::ThruHole } else { PadKind::NpThruHole }
            }
        };
        let mut size = (p.size.0.max(1), p.size.1.max(1));
        let custom = matches!(p.shape, PadShape::Custom { .. });
        if kind == PadKind::NpThruHole {
            size = (size.0.max(p.hole.0), size.1.max(p.hole.1));
        } else if kind == PadKind::ThruHole && !custom && (p.hole.0 > size.0 || p.hole.1 > size.1) {
            self.approx(&item, "pad smaller than its hole, enlarged to the hole");
            size = (size.0.max(p.hole.0), size.1.max(p.hole.1));
        }
        let drill = (kind != PadKind::Smd && has_hole)
            .then(|| Drill { size: p.hole, offset: Point::ZERO, info: Default::default() });
        let net = if kind == PadKind::NpThruHole { NetId::NONE } else { self.net(&p.net) };
        let padstack = Padstack { uuid: self.next_uuid(), ..Default::default() };
        self.count();
        Some(Pad {
            number: p.number,
            kind,
            shape: p.shape,
            pos: p.at,
            angle: p.angle,
            size,
            drill,
            layers,
            net,
            clearance: None,
            mask_margin: None,
            mask_paste: Default::default(),
            unused: Default::default(),
            padstack,
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: self.next_uuid(),
        })
    }

    /// A filled polygon pad: a tiny anchor circle plus the outline.
    fn polygon_pad(&mut self, points: Vec<Point>, anchor: Nm) -> (PadShape, (Nm, Nm)) {
        let prim = Graphic {
            geom: GraphicGeom::Poly(points),
            layer: LayerId::F_CU,
            width: 0,
            filled: true,
            net: NetId::NONE,
            uuid: self.next_uuid(),
        };
        let anchor = anchor.max(10_000);
        (PadShape::Custom { anchor_circle: true, prims: vec![prim] }, (anchor, anchor))
    }

    #[allow(clippy::too_many_arguments)]
    fn footprint(
        &mut self,
        package: &str,
        reference: String,
        value: String,
        pos: Point,
        angle: f64,
        bottom: bool,
        pads: Vec<Pad>,
        graphics: Vec<Graphic>,
        mut zones: Vec<Zone>,
    ) {
        // Footprint zones are in the footprint's frame.
        for z in &mut zones {
            for p in z.outline.iter_mut().flatten() {
                *p = (*p - pos).rotated(-angle);
            }
        }
        let (layer, silk, fab) = if bottom {
            (LayerId::B_CU, LayerId::B_SILKS, LayerId::B_FAB)
        } else {
            (LayerId::F_CU, LayerId::F_SILKS, LayerId::F_FAB)
        };
        let field = |name: &str, text: &str, layer, visible| {
            let mut f = Field::user(name, text);
            f.layer = layer;
            f.visible = visible;
            f
        };
        let fields = vec![field("Reference", &reference, silk, true), field("Value", &value, fab, false)];
        let uuid = self.next_uuid();
        self.board.footprints.push(Footprint {
            lib_id: format!("easyeda:{package}"),
            reference,
            value,
            pos,
            angle,
            layer,
            locked: false,
            pads,
            graphics,
            barcodes: Vec::new(),
            mask_paste: Default::default(),
            zones,
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Default::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields,
            component_class: Vec::new(),
            heights: Default::default(),
            embed_orientation: None,
            overrides: Default::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid,
        });
        self.count();
    }

    /// Set the board defaults (`name` = `None`) or add a net class with its member nets.
    fn rule(&mut self, name: Option<&str>, v: RuleValues, members: &[String]) {
        let shown = name.unwrap_or("Default").to_owned();
        if v == RuleValues::default() {
            let loc = self.loc(&format!("rule/{shown}"));
            self.report.drop_rule(&shown, loc, "no value of this rule has an equivalent");
            return;
        }
        let rules = Arc::make_mut(&mut self.board.rules);
        match name {
            None => {
                rules.clearance = v.clearance.unwrap_or(rules.clearance);
                rules.track_width = v.track_width.unwrap_or(rules.track_width);
                rules.via_size = v.via_diameter.unwrap_or(rules.via_size);
                rules.via_drill = v.via_drill.unwrap_or(rules.via_drill);
            }
            Some(name) => {
                let idx = rules.netclasses().len();
                rules.netclasses_mut().push(netclass(name, &v));
                for net in members {
                    rules.net_to_class_mut().entry(net.clone()).or_default().push(idx);
                }
                if members.is_empty() {
                    let loc = self.loc(&format!("rule/{shown}"));
                    self.report.approx_rule(&shown, loc, "net class imported without member nets: the file lists none");
                }
            }
        }
        self.report.imported_rules += 1;
    }
}

fn netclass(name: &str, v: &RuleValues) -> NetClass {
    NetClass {
        name: name.to_owned(),
        clearance: v.clearance,
        track_width: v.track_width,
        via_diameter: v.via_diameter,
        via_drill: v.via_drill,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    }
}

#[derive(Default, PartialEq)]
struct RuleValues {
    clearance: Option<Nm>,
    track_width: Option<Nm>,
    via_diameter: Option<Nm>,
    via_drill: Option<Nm>,
}

// ---------------------------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------------------------

fn scaled(v: f64, unit: f64) -> Option<Nm> {
    let nm = v * unit;
    (nm.is_finite() && nm.abs() <= MAX_NM).then(|| nm.round() as Nm)
}

/// `p` rotated by `deg`, counter-clockwise in a y-up frame.
fn rotate(p: (f64, f64), deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

/// Centre, start angle and sweep (radians) of the SVG arc from `a` to `b` with equal radii.
fn svg_arc(a: (f64, f64), b: (f64, f64), r: f64, large: bool, sweep: bool) -> Option<((f64, f64), f64, f64, f64)> {
    let (hx, hy) = ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
    let h2 = hx * hx + hy * hy;
    if h2 <= 0.0 || !r.is_finite() || r <= 0.0 {
        return None;
    }
    // A radius too small for the chord is scaled up to half the chord, as SVG does.
    let r = r.max(h2.sqrt());
    let k = ((r * r - h2).max(0.0) / h2).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = ((a.0 + b.0) / 2.0 + k * hy, (a.1 + b.1) / 2.0 - k * hx);
    let t0 = (a.1 - c.1).atan2(a.0 - c.0);
    let mut dt = (b.1 - c.1).atan2(b.0 - c.0) - t0;
    if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    } else if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    }
    Some((c, r, t0, dt))
}

fn arc_at(c: (f64, f64), r: f64, t: f64) -> (f64, f64) {
    (c.0 + r * t.cos(), c.1 + r * t.sin())
}

/// Midpoint of the arc from `a` to `b` turning `deg` (positive: counter-clockwise, y up).
fn arc_mid(a: (f64, f64), b: (f64, f64), deg: f64) -> (f64, f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let k = (deg.to_radians() / 4.0).tan() / 2.0;
    ((a.0 + b.0) / 2.0 + k * dy, (a.1 + b.1) / 2.0 - k * dx)
}

/// One piece of a path, in source coordinates.
#[derive(Clone, Copy)]
enum Piece {
    Line((f64, f64), (f64, f64)),
    /// Start, middle, end.
    Arc((f64, f64), (f64, f64), (f64, f64)),
}

/// Points of the closed polygon that `pieces` describe, with arcs split into chords.
fn polygon(pieces: &[Piece], to: &dyn Fn((f64, f64)) -> Option<Point>) -> Option<Vec<Point>> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for piece in pieces {
        if out.len() > MAX_POINTS {
            return None;
        }
        match *piece {
            Piece::Line(a, b) => out.extend([a, b]),
            Piece::Arc(a, m, b) => {
                // Circle through the three points.
                let d = 2.0 * (a.0 * (m.1 - b.1) + m.0 * (b.1 - a.1) + b.0 * (a.1 - m.1));
                if d.abs() < 1e-9 {
                    out.extend([a, m, b]);
                    continue;
                }
                let sq = |p: (f64, f64)| p.0 * p.0 + p.1 * p.1;
                let c = (
                    (sq(a) * (m.1 - b.1) + sq(m) * (b.1 - a.1) + sq(b) * (a.1 - m.1)) / d,
                    (sq(a) * (b.0 - m.0) + sq(m) * (a.0 - b.0) + sq(b) * (m.0 - a.0)) / d,
                );
                let r = (a.0 - c.0).hypot(a.1 - c.1);
                let angle = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0);
                let t0 = angle(a);
                let tau = std::f64::consts::TAU;
                let to_mid = (angle(m) - t0).rem_euclid(tau);
                let mut dt = (angle(b) - t0).rem_euclid(tau);
                if to_mid > dt {
                    dt -= tau;
                }
                const STEPS: u32 = 32;
                out.extend((0..=STEPS).map(|i| arc_at(c, r, t0 + dt * f64::from(i) / f64::from(STEPS))));
            }
        }
    }
    let mut pts = out.into_iter().map(to).collect::<Option<Vec<_>>>()?;
    pts.dedup();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    (pts.len() >= 3).then_some(pts)
}

fn piece_shape(piece: Piece, to: &dyn Fn((f64, f64)) -> Option<Point>) -> Option<Shape> {
    Some(match piece {
        Piece::Line(a, b) => Shape::Segment { a: to(a)?, b: to(b)? },
        Piece::Arc(a, m, b) => Shape::Arc { start: to(a)?, mid: to(m)?, end: to(b)? },
    })
}

// ---------------------------------------------------------------------------------------------
// Standard edition
// ---------------------------------------------------------------------------------------------

fn parse_json(data: &[u8]) -> Result<Value, ImportError> {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    serde_json::from_slice(data).map_err(|e| ImportError(format!("invalid EasyEDA JSON: {e}")))
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).filter(|f| f.is_finite())
}

/// Find the PCB documents (docType 3) in a saved file: the file itself, a `dataStr` wrapper or
/// the list of a saved project.
fn std_pcb_docs(v: Value, depth: u8, out: &mut Vec<Value>) -> Result<(), ImportError> {
    if depth > 4 {
        return Ok(());
    }
    if v.get("shape").is_some_and(Value::is_array) {
        let doc_type = v.pointer("/head/docType").or_else(|| v.get("docType")).and_then(number);
        if doc_type == Some(3.0) {
            out.push(v);
        }
        return Ok(());
    }
    let Value::Object(mut map) = v else { return Ok(()) };
    if let Some(data) = map.remove("dataStr") {
        let data = match data {
            Value::String(s) => parse_json(s.as_bytes())?,
            other => other,
        };
        return std_pcb_docs(data, depth + 1, out);
    }
    for key in ["result", "schematics"] {
        match map.remove(key) {
            Some(Value::Array(items)) => {
                for item in items {
                    std_pcb_docs(item, depth + 1, out)?;
                }
            }
            Some(item) => std_pcb_docs(item, depth + 1, out)?,
            None => {}
        }
    }
    Ok(())
}

fn std_layer(id: u32, inner: &BTreeMap<u32, u8>) -> Option<SourceLayer> {
    use LayerFunction as F;
    let (name, f) = match id {
        1 => ("TopLayer", F::TopCopper),
        2 => ("BottomLayer", F::BottomCopper),
        3 => ("TopSilkLayer", F::TopSilkscreen),
        4 => ("BottomSilkLayer", F::BottomSilkscreen),
        5 => ("TopPasteMaskLayer", F::TopPaste),
        6 => ("BottomPasteMaskLayer", F::BottomPaste),
        7 => ("TopSolderMaskLayer", F::TopSolderMask),
        8 => ("BottomSolderMaskLayer", F::BottomSolderMask),
        10 => ("BoardOutLine", F::Outline),
        12 => ("Document", F::Drawings),
        13 => ("TopAssembly", F::TopFab),
        14 => ("BottomAssembly", F::BottomFab),
        15 => ("Mechanical", F::Mechanical),
        99 => ("ComponentShapeLayer", F::TopCourtyard),
        100 => ("LeadShapeLayer", F::Comments),
        101 => ("ComponentPolarityLayer", F::Eco1),
        _ => {
            let n = *inner.get(&id)?;
            return Some((format!("Inner{n}"), F::InnerCopper(n)));
        }
    };
    Some((name.to_owned(), f))
}

/// Field of a `~` record that holds its layer number.
fn std_layer_field(kind: &str) -> Option<usize> {
    Some(match kind {
        "TRACK" | "ARC" | "COPPERAREA" => 2,
        "SOLIDREGION" => 1,
        "CIRCLE" | "RECT" => 5,
        "PAD" => 6,
        "TEXT" => 7,
        _ => return None,
    })
}

struct Std {
    b: Builder,
    origin: (f64, f64),
    layers: BTreeMap<u32, SourceLayer>,
    inner: u8,
}

/// The parts of one footprint while its records are read.
#[derive(Default)]
struct Parts {
    pads: Vec<Pad>,
    graphics: Vec<Graphic>,
    zones: Vec<Zone>,
    reference: String,
    value: String,
    bottom_text: bool,
}

/// SVG path data (`M`, `L`, `H`, `V`, `A`, `Z`) as sub-paths. `None` for anything else.
fn svg_path(d: &str) -> Option<Vec<Vec<Piece>>> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    for c in d.chars().chain([' ']) {
        let command = c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E');
        let sign = c == '-' && !word.ends_with(['e', 'E']);
        if (command || sign || c == ',' || c.is_whitespace()) && !word.is_empty() {
            tokens.push(std::mem::take(&mut word));
        }
        if command {
            tokens.push(c.to_string());
        } else if c != ',' && !c.is_whitespace() {
            word.push(c);
        }
    }
    let mut it = tokens.iter().peekable();
    let mut paths: Vec<Vec<Piece>> = vec![Vec::new()];
    let (mut at, mut start, mut cmd) = ((0.0, 0.0), (0.0, 0.0), ' ');
    while let Some(t) = it.peek() {
        if let Some(c) = t.chars().next().filter(|c| c.is_ascii_alphabetic()) {
            cmd = c;
            it.next();
            if cmd == 'Z' || cmd == 'z' {
                if at != start {
                    paths.last_mut()?.push(Piece::Line(at, start));
                }
                at = start;
                continue;
            }
        }
        let mut num = || it.next()?.parse::<f64>().ok().filter(|f| f.is_finite());
        match cmd {
            'M' => {
                at = (num()?, num()?);
                start = at;
                if paths.last().is_some_and(|p| !p.is_empty()) {
                    paths.push(Vec::new());
                }
                cmd = 'L';
            }
            'L' | 'H' | 'V' => {
                let to = match cmd {
                    'H' => (num()?, at.1),
                    'V' => (at.0, num()?),
                    _ => (num()?, num()?),
                };
                paths.last_mut()?.push(Piece::Line(at, to));
                at = to;
            }
            'A' => {
                let (rx, ry, _rotation) = (num()?, num()?, num()?);
                let (large, sweep) = (num()? != 0.0, num()? != 0.0);
                let to = (num()?, num()?);
                if (rx - ry).abs() > 1e-3 * rx.abs().max(1.0) {
                    return None;
                }
                if let Some((c, r, t0, dt)) = svg_arc(at, to, rx, large, sweep) {
                    paths.last_mut()?.push(Piece::Arc(at, arc_at(c, r, t0 + dt / 2.0), to));
                }
                at = to;
            }
            _ => return None,
        }
    }
    paths.retain(|p| !p.is_empty());
    Some(paths)
}

impl Std {
    fn point(&self, p: (f64, f64)) -> Option<Point> {
        Some(Point::new(
            scaled(p.0 - self.origin.0, STD_UNIT_NM)?,
            scaled(p.1 - self.origin.1, STD_UNIT_NM)?,
        ))
    }

    /// One record; `parts` is set inside a footprint. `None` means a field was unusable.
    fn record(&mut self, f: &[&str], mut parts: Option<&mut Parts>, item: &str) -> Option<()> {
        let s = |i: usize| f.get(i).copied().unwrap_or("");
        let num = |i: usize| s(i).trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let len = |i: usize| scaled(num(i)?, STD_UNIT_NM).filter(|&v| v >= 0);
        let point = |i: usize, j: usize| self.point((num(i)?, num(j)?));
        let layer_name = std_layer_field(f[0])
            .and_then(|i| s(i).trim().parse::<u32>().ok())
            .and_then(|id| self.layers.get(&id))
            .map(|l| l.0.clone());
        let layer_name = layer_name.as_deref();
        match f[0] {
            "TRACK" => {
                let width = len(1)?;
                let coords = s(4)
                    .split_whitespace()
                    .map(|v| v.parse::<f64>().ok())
                    .collect::<Option<Vec<_>>>()?;
                let pts = coords.as_chunks::<2>().0.iter().map(|c| self.point((c[0], c[1]))).collect::<Option<Vec<_>>>()?;
                if pts.len() < 2 {
                    return None;
                }
                if pts.len() > MAX_POINTS {
                    return None;
                }
                let layer = self.b.layer(layer_name, item);
                let Some(layer) = layer else { return Some(()) };
                for w in pts.windows(2) {
                    let shape = Shape::Segment { a: w[0], b: w[1] };
                    self.stroke(shape, width, layer, s(3), parts.as_deref_mut());
                }
            }
            "ARC" => {
                let width = len(1)?;
                let paths = svg_path(s(4))?;
                let shapes = paths
                    .iter()
                    .flatten()
                    .map(|&p| piece_shape(p, &|q| self.point(q)))
                    .collect::<Option<Vec<_>>>()?;
                let Some(layer) = self.b.layer(layer_name, item) else { return Some(()) };
                for shape in shapes {
                    // As in KiCad, a copper arc of this edition is a drawing, not a track.
                    if parts.is_none() && layer.is_copper() {
                        self.b.graphic(GraphicGeom::Simple(shape), width, layer, false, s(3));
                    } else {
                        self.stroke(shape, width, layer, s(3), parts.as_deref_mut());
                    }
                }
            }
            "CIRCLE" => {
                let (center, radius, width) = (point(1, 2)?, len(3)?, len(4)?);
                let Some(layer) = self.b.layer(layer_name, item) else { return Some(()) };
                self.stroke(Shape::Circle { center, radius }, width, layer, "", parts);
            }
            "RECT" => {
                let a = point(1, 2)?;
                let b = self.point((num(1)? + num(3)?, num(2)? + num(4)?))?;
                let width = len(8).unwrap_or(0);
                let Some(layer) = self.b.layer(layer_name, item) else { return Some(()) };
                // A rectangle without a stroke width is a filled one.
                let (geom, filled) = (GraphicGeom::Simple(Shape::Rect { a, b }), width == 0);
                match parts {
                    Some(p) => {
                        let uuid = self.b.next_uuid();
                        p.graphics.push(Graphic { geom, layer, width, filled, net: NetId::NONE, uuid });
                        self.b.count();
                    }
                    None => self.b.graphic(geom, width, layer, filled, ""),
                }
            }
            "VIA" => {
                let (pos, size) = (point(1, 2)?, len(3)?);
                let drill = scaled(num(5)? * 2.0, STD_UNIT_NM)?;
                self.b.via(pos, size, drill, s(4));
            }
            "HOLE" => {
                let (at, d) = (point(1, 2)?, scaled(num(3)? * 2.0, STD_UNIT_NM).filter(|&d| d > 0)?);
                let spec = PadSpec {
                    number: String::new(),
                    at,
                    angle: 0.0,
                    size: (d, d),
                    shape: PadShape::Circle,
                    side: None,
                    hole: (d, d),
                    plated: false,
                    net: String::new(),
                };
                let pad = self.b.pad(spec, self.inner)?;
                match parts {
                    Some(p) => p.pads.push(pad),
                    None => self.free_pad(pad),
                }
            }
            "PAD" => {
                let at = point(2, 3)?;
                let (w, h) = (len(4)?, len(5)?);
                let angle = num(11).unwrap_or(0.0);
                let side = match s(6).trim() {
                    "11" => None,
                    _ => match self.b.layer(layer_name, item) {
                        Some(l) if l.is_copper() => Some(l),
                        Some(_) => {
                            self.b.dropped(item, "pad on a layer without copper");
                            return Some(());
                        }
                        None => return Some(()),
                    },
                };
                let d = scaled(num(9).unwrap_or(0.0) * 2.0, STD_UNIT_NM)?.max(0);
                let slot = len(13).unwrap_or(0);
                let mut hole = (d, d);
                if slot > d && d > 0 {
                    // The slot's centre line, in the pad's own frame, picks its long axis.
                    let ends: Vec<f64> = s(14).split_whitespace().filter_map(|v| v.parse().ok()).collect();
                    let along_x = match ends[..] {
                        [x1, y1, x2, y2] => {
                            let local = rotate((x2 - x1, y2 - y1), angle);
                            local.0.abs() >= local.1.abs()
                        }
                        _ => w >= h,
                    };
                    hole = if along_x { (slot, d) } else { (d, slot) };
                }
                let (shape, size) = match s(1) {
                    "ELLIPSE" if w == h => (PadShape::Circle, (w, h)),
                    "ELLIPSE" | "OVAL" => (PadShape::Oval, (w, h)),
                    "RECT" => (PadShape::Rect, (w, h)),
                    "POLYGON" => {
                        let coords: Vec<f64> =
                            s(10).split_whitespace().filter_map(|v| v.parse().ok()).collect();
                        let pts = coords
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| self.point((c[0], c[1])))
                            .collect::<Option<Vec<_>>>()?;
                        if pts.len() < 3 {
                            return None;
                        }
                        // The points are absolute, so the pad itself is not turned again.
                        let anchor = if side.is_none() { hole.0.max(hole.1).max(w.min(h)) } else { 0 };
                        self.b.polygon_pad(pts, anchor)
                    }
                    _ => return None,
                };
                let angle = if matches!(shape, PadShape::Custom { .. }) { 0.0 } else { angle };
                let spec = PadSpec {
                    number: s(8).to_owned(),
                    at,
                    angle,
                    size,
                    shape,
                    side,
                    hole,
                    plated: s(15) != "N",
                    net: s(7).to_owned(),
                };
                let Some(pad) = self.b.pad(spec, self.inner) else { return Some(()) };
                match parts {
                    Some(p) => p.pads.push(pad),
                    None => self.free_pad(pad),
                }
            }
            "TEXT" => {
                let text = s(10).to_owned();
                let bottom = matches!(s(7).trim(), "2" | "4" | "14");
                if let Some(p) = parts.as_deref_mut() {
                    // The designator and the name of a footprint are its fields.
                    match s(1) {
                        "P" => {
                            p.bottom_text = bottom;
                            p.reference = text;
                            return Some(());
                        }
                        "N" => {
                            p.value = text;
                            return Some(());
                        }
                        _ => {}
                    }
                }
                if s(12) == "none" || text.is_empty() {
                    return Some(());
                }
                let spec = TextSpec {
                    text,
                    at: point(2, 3)?,
                    angle: num(5).unwrap_or(0.0),
                    height: len(9).filter(|&v| v > 0)?,
                    thickness: len(4)?,
                    mirrored: bottom || s(6) == "1",
                    // The anchor of a standard edition text is the left end of its baseline.
                    h: HAlign::Left,
                    v: VAlign::Bottom,
                };
                let Some(layer) = self.b.layer(layer_name, item) else { return Some(()) };
                match parts {
                    Some(p) => {
                        let text = self.b.text_item(&spec, layer);
                        let uuid = self.b.next_uuid();
                        p.graphics.push(Graphic {
                            geom: GraphicGeom::Text { item: text, face: None },
                            layer,
                            width: spec.thickness,
                            filled: false,
                            net: NetId::NONE,
                            uuid,
                        });
                        self.b.count();
                    }
                    None => self.b.text(&spec, layer),
                }
            }
            "COPPERAREA" => {
                let paths = svg_path(s(4))?;
                let outline = polygon(paths.first()?, &|q| self.point(q))?;
                let clearance = len(5);
                let Some(layer) = self.b.layer(layer_name, item) else { return Some(()) };
                if !layer.is_copper() {
                    self.b.dropped(item, "copper area on a layer without copper");
                    return Some(());
                }
                let mut z = self.b.zone(outline, layer, s(3), s(7));
                z.clearance = clearance.unwrap_or(z.clearance);
                z.filled = s(6) != "none";
                if s(8) == "direct" {
                    z.pad_connection = ZoneConnection::Full;
                }
                if s(9) == "yes" {
                    z.island_removal = 1;
                }
                if paths.len() > 1 {
                    self.b.approx(item, "only the first outline of the copper area is imported");
                }
                self.b.push_zone(z);
            }
            "SOLIDREGION" => {
                let paths = svg_path(s(3))?;
                let polys = paths
                    .iter()
                    .map(|p| polygon(p, &|q| self.point(q)))
                    .collect::<Option<Vec<_>>>()?;
                let kind = s(4);
                let layer = if kind == "npth" {
                    Some(LayerId::EDGE_CUTS)
                } else {
                    self.b.layer(layer_name, item)
                };
                let Some(layer) = layer else { return Some(()) };
                // KiCad makes a rule area of a cut-out and a zone of a solid region.
                if kind == "cutout" {
                    for pts in polys {
                        let mut z = self.b.keepout_pour(pts, layer);
                        z.priority = SOLID_PRIORITY;
                        match parts.as_deref_mut() {
                            Some(p) => {
                                p.zones.push(z);
                                self.b.count();
                            }
                            None => self.b.push_zone(z),
                        }
                    }
                } else if kind == "solid" && parts.is_none() {
                    let mut z = self.b.solid_zone(polys, layer, s(2), SOLID_PRIORITY)?;
                    z.clearance = 0;
                    z.min_thickness = 0;
                    z.pad_connection = ZoneConnection::Full;
                    self.b.push_zone(z);
                    self.b.non_copper_zone(layer, item);
                } else {
                    let outline = layer == LayerId::EDGE_CUTS;
                    if kind == "solid" {
                        // A footprint zone is neither filled nor plotted, so the area would be lost.
                        self.b.approx(item, "a solid region of a footprint is a filled drawing, not a zone");
                    }
                    for pts in polys {
                        let width = if outline { mm_f64(0.1) } else { 0 };
                        let geom = GraphicGeom::Poly(pts);
                        match parts.as_deref_mut() {
                            Some(p) => {
                                let uuid = self.b.next_uuid();
                                p.graphics.push(Graphic { geom, layer, width, filled: !outline, net: NetId::NONE, uuid });
                                self.b.count();
                            }
                            None => self.b.graphic(geom, width, layer, !outline, s(2)),
                        }
                    }
                }
            }
            "SVGNODE" => self.b.dropped(item, "3D models and vector images are not imported"),
            other => {
                let reason = format!("unsupported record '{other}'");
                self.b.dropped(item, &reason);
            }
        }
        Some(())
    }

    fn stroke(&mut self, shape: Shape, width: Nm, layer: LayerId, net: &str, parts: Option<&mut Parts>) {
        match parts {
            Some(p) => {
                let net = if layer.is_copper() { self.b.net(net) } else { NetId::NONE };
                let uuid = self.b.next_uuid();
                p.graphics.push(Graphic { geom: GraphicGeom::Simple(shape), layer, width, filled: false, net, uuid });
                self.b.count();
            }
            None => self.b.stroke(shape, width, layer, net),
        }
    }

    /// A pad or hole outside any footprint gets a footprint of its own.
    fn free_pad(&mut self, pad: Pad) {
        let (at, reference) = (pad.pos, format!("PAD{}", self.b.board.footprints.len() + 1));
        self.b.footprint("free_pad", reference, String::new(), at, 0.0, false, vec![pad], Vec::new(), Vec::new());
    }

    fn library(&mut self, record: &str, item: &str) -> Option<()> {
        let mut records = record.split("#@$");
        let head: Vec<&str> = records.next()?.split('~').collect();
        let num = |i: usize| head.get(i).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
        let pos = self.point((num(1)?, num(2)?))?;
        let angle = num(4).unwrap_or(0.0);
        let params: Vec<&str> = head.get(3).copied().unwrap_or("").split('`').collect();
        let param = |key: &str| params.as_chunks::<2>().0.iter().find(|c| c[0] == key).map(|c| c[1]);
        let mut parts = Parts::default();
        for (i, sub) in records.enumerate() {
            // The caller reports the error; stop growing here.
            if self.b.check_size().is_err() {
                break;
            }
            let f: Vec<&str> = sub.split('~').collect();
            let item = format!("{item}/{}#{i}", f[0]);
            if self.record(&f, Some(&mut parts), &item).is_none() {
                self.b.dropped(&item, "malformed record");
            }
        }
        let smd_on = |l| parts.pads.iter().any(|p| p.kind == PadKind::Smd && p.layers.contains(l));
        // The header names the footprint's side; without it, the pads and the designator do.
        let bottom = match head.get(7).map(|v| v.trim()) {
            Some("1") => false,
            Some("2") => true,
            _ => !smd_on(LayerId::F_CU) && (smd_on(LayerId::B_CU) || parts.bottom_text),
        };
        // The file mirrors a bottom footprint left to right. ticad, like KiCad, flips top to
        // bottom, which is the same after a half turn. Pads and drawings are already placed.
        let angle = if bottom { (angle + 180.0).rem_euclid(360.0) } else { angle };
        let package = param("package").unwrap_or("unknown");
        let value = param("value").map_or(parts.value, str::to_owned);
        self.b.footprint(package, parts.reference, value, pos, angle, bottom, parts.pads, parts.graphics, parts.zones);
        Some(())
    }

    fn rules(&mut self, rules: &serde_json::Map<String, Value>) {
        const EDITOR: [&str; 4] =
            ["isRealtime", "isDrcOnRoutingOrPlaceVia", "checkObjectToCopperarea", "showDRCRangeLine"];
        for (name, entry) in rules {
            let Some(entry) = entry.as_object() else {
                if !EDITOR.contains(&name.as_str()) {
                    let loc = self.b.loc(&format!("rule/{name}"));
                    self.b.report.drop_rule(name, loc, "unsupported design rule setting");
                }
                continue;
            };
            let mut v = RuleValues::default();
            let mut members = Vec::new();
            for (key, value) in entry {
                let size = number(value).and_then(|n| scaled(n, STD_UNIT_NM)).filter(|&n| n > 0);
                let slot = match key.as_str() {
                    "trackWidth" => &mut v.track_width,
                    "clearance" => &mut v.clearance,
                    "viaHoleDiameter" => &mut v.via_diameter,
                    "viaHoleD" => &mut v.via_drill,
                    "nets" => {
                        members.extend(value.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(str::to_owned)));
                        continue;
                    }
                    _ => &mut None,
                };
                match size {
                    Some(size) if matches!(key.as_str(), "trackWidth" | "clearance" | "viaHoleDiameter" | "viaHoleD") => {
                        *slot = Some(size);
                    }
                    _ => {
                        let what = format!("{name}.{key}");
                        let loc = self.b.loc(&format!("rule/{what}"));
                        self.b.report.drop_rule(&what, loc, "unsupported or unusable rule value");
                    }
                }
            }
            self.b.rule((name != "Default").then_some(name.as_str()), v, &members);
        }
    }
}

/// The first PCB document of a standard edition file, its source layers, the number of inner
/// copper layers, and the number of further PCB documents.
fn std_source(data: &[u8]) -> Result<(Value, BTreeMap<u32, SourceLayer>, u8, usize), ImportError> {
    let mut docs = Vec::new();
    std_pcb_docs(parse_json(data)?, 0, &mut docs)?;
    let others = docs.len().saturating_sub(1);
    let Some(doc) = docs.into_iter().next() else {
        return Err(ImportError("no EasyEDA PCB document (docType 3) in the file".to_owned()));
    };

    // Source layers in use, and the inner layers that are in use or enabled.
    let mut used: BTreeSet<u32> = std_records(&doc).filter_map(|f| std_record_layer(&f)).collect();
    for line in doc["layers"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let f: Vec<&str> = line.split('~').collect();
        if f.get(5) == Some(&"true")
            && let Some(id) = f[0].parse::<u32>().ok().filter(|id| (21..=50).contains(id))
        {
            used.insert(id);
        }
    }
    let inner: BTreeMap<u32, u8> = used.iter().filter(|id| (21..=50).contains(*id)).copied().zip(1u8..).collect();
    let mut layers: BTreeMap<u32, SourceLayer> = BTreeMap::new();
    for &id in [1, 2, 10].iter().chain(&used) {
        if let Some(l) = std_layer(id, &inner) {
            layers.insert(id, l);
        }
    }
    Ok((doc, layers, inner.len() as u8, others))
}

/// The fields of every record of a document, those inside footprints included.
fn std_records(doc: &Value) -> impl Iterator<Item = Vec<&str>> {
    let shapes = doc["shape"].as_array().into_iter().flatten().filter_map(Value::as_str);
    shapes.flat_map(|s| s.split("#@$")).map(|r| r.split('~').collect())
}

fn std_record_layer(f: &[&str]) -> Option<u32> {
    std_layer_field(f[0]).and_then(|i| f.get(i)).and_then(|v| v.trim().parse().ok())
}

fn std_preview(data: &[u8]) -> Result<Preview, ImportError> {
    let (doc, layers, _, _) = std_source(data)?;
    let mut objects = BTreeMap::new();
    for f in std_records(&doc) {
        // The designator and name of a footprint are its fields, not texts on a layer.
        if f[0] == "TEXT" && matches!(f.get(1), Some(&("P" | "N"))) {
            continue;
        }
        if let Some(id) = std_record_layer(&f) {
            *objects.entry(id).or_default() += 1;
        }
    }
    Ok((layers, objects))
}

fn import_std(data: &[u8], options: &ImportOptions, source: String) -> Result<(Board, ImportReport), ImportError> {
    let (doc, layers, inner, others) = std_source(data)?;
    let shapes: Vec<&str> = doc["shape"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let foreign: Vec<SourceLayer> = layers.values().cloned().collect();
    let origin = (
        doc.pointer("/head/x").and_then(number).unwrap_or(0.0),
        doc.pointer("/head/y").and_then(number).unwrap_or(0.0),
    );
    let mut std = Std { b: Builder::new(&foreign, options, source), origin, layers, inner };
    if others > 0 {
        std.b.dropped("document", "only the first PCB document of the file is imported");
    }
    // Rules first: copper areas take the board clearance.
    match doc.get("DRCRULE").and_then(Value::as_object) {
        Some(rules) => std.rules(rules),
        None => {
            let loc = std.b.loc("rule/DRCRULE");
            std.b.report.drop_rule("DRCRULE", loc, "the file holds no design rules");
        }
    }
    for (i, shape) in shapes.iter().enumerate() {
        let kind = shape.split('~').next().unwrap_or("");
        let item = format!("shape#{i}/{kind}");
        let ok = if kind == "LIB" {
            std.library(shape, &item)
        } else {
            let f: Vec<&str> = shape.split('~').collect();
            std.record(&f, None, &item)
        };
        if ok.is_none() {
            std.b.dropped(&item, "malformed record");
        }
        std.b.check_size()?;
    }
    let inner = std.inner;
    Ok(std.b.finish(None, inner))
}

// ---------------------------------------------------------------------------------------------
// Professional edition
// ---------------------------------------------------------------------------------------------

/// The text entries of a project archive (`project.json`, boards and footprints), read from the
/// central directory into memory. Only stored and deflated entries are supported.
fn read_archive(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ImportError> {
    let bad = |what: &str| ImportError(format!("invalid project archive: {what}"));
    let bytes = |at: usize, n: usize| {
        at.checked_add(n).and_then(|end| data.get(at..end)).ok_or_else(|| bad("truncated"))
    };
    let u16_at = |at: usize| bytes(at, 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    let u32_at = |at: usize| bytes(at, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // The end record is 22 bytes plus a comment of at most 65535.
    let last = data.len().checked_sub(22).ok_or_else(|| bad("too short"))?;
    let end = (last.saturating_sub(65_535)..=last)
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or_else(|| bad("no central directory"))?;
    let count = u16_at(end + 10)?;
    if count > MAX_ENTRIES {
        return Err(bad("too many entries"));
    }
    let mut at = u32_at(end + 16)?;
    let mut total = 0u64;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        if bytes(at, 4)? != b"PK\x01\x02" {
            return Err(bad("damaged central directory"));
        }
        let (flags, method, crc) = (u16_at(at + 8)?, u16_at(at + 10)?, u32_at(at + 16)?);
        let (packed, size) = (u32_at(at + 20)?, u32_at(at + 24)? as u64);
        let (name_len, extra, comment) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?);
        let local = u32_at(at + 42)?;
        let name = String::from_utf8_lossy(bytes(at + 46, name_len)?).replace('\\', "/");
        at += 46 + name_len + extra + comment;
        if !(name == "project.json" || name.ends_with(".epcb") || name.ends_with(".efoo")) {
            continue;
        }
        if flags & 1 != 0 {
            return Err(bad("encrypted entry"));
        }
        total += size;
        if size > MAX_BYTES || total > MAX_ARCHIVE_BYTES {
            return Err(bad("entries are too large"));
        }
        if bytes(local, 4)? != b"PK\x03\x04" {
            return Err(bad("damaged entry header"));
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let raw = bytes(start, packed)?;
        let content = match method {
            0 => raw.to_vec(),
            8 => {
                let mut v = Vec::new();
                flate2::read::DeflateDecoder::new(raw)
                    .take(size + 1)
                    .read_to_end(&mut v)
                    .map_err(|_| bad("damaged compressed entry"))?;
                v
            }
            _ => return Err(bad("unsupported compression method")),
        };
        let mut check = flate2::Crc::new();
        check.update(&content);
        if content.len() as u64 != size || check.sum() as usize != crc {
            return Err(bad("entry size or checksum does not match"));
        }
        out.insert(name, content);
    }
    Ok(out)
}

/// The records of a `.epcb` or `.efoo` entry and the number of lines that are not records.
fn pro_records(data: &[u8]) -> (Vec<Vec<Value>>, usize) {
    let mut bad = 0;
    let records = String::from_utf8_lossy(data)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match serde_json::from_str::<Value>(l) {
            Ok(Value::Array(a)) if a.first().is_some_and(Value::is_string) => Some(a),
            _ => {
                bad += 1;
                None
            }
        })
        .collect();
    (records, bad)
}

fn text_of(r: &[Value], i: usize) -> &str {
    r.get(i).and_then(Value::as_str).unwrap_or("")
}

fn num_of(r: &[Value], i: usize) -> Option<f64> {
    r.get(i).and_then(number)
}

fn pro_layer(id: u32) -> Option<SourceLayer> {
    use LayerFunction as F;
    let (name, f) = match id {
        1 => ("TopLayer", F::TopCopper),
        2 => ("BottomLayer", F::BottomCopper),
        3 => ("TopSilkLayer", F::TopSilkscreen),
        4 => ("BottomSilkLayer", F::BottomSilkscreen),
        5 => ("TopSolderMaskLayer", F::TopSolderMask),
        6 => ("BottomSolderMaskLayer", F::BottomSolderMask),
        7 => ("TopPasteMaskLayer", F::TopPaste),
        8 => ("BottomPasteMaskLayer", F::BottomPaste),
        9 => ("TopAssembly", F::TopFab),
        10 => ("BottomAssembly", F::BottomFab),
        11 => ("BoardOutLine", F::Outline),
        13 => ("Document", F::Drawings),
        14 => ("Mechanical", F::Mechanical),
        15..=44 => {
            let n = (id - 14) as u8;
            return Some((format!("Inner{n}"), F::InnerCopper(n)));
        }
        48 => ("ComponentShapeLayer", F::TopCourtyard),
        49 => ("ComponentPolarityLayer", F::Eco1),
        50 => ("LeadShapeLayer", F::Comments),
        _ => return None,
    };
    Some((name.to_owned(), f))
}

/// The layer on the other side of the board.
fn flipped(id: u32) -> u32 {
    match id {
        1 | 3 | 5 | 7 | 9 => id + 1,
        2 | 4 | 6 | 8 | 10 => id - 1,
        _ => id,
    }
}

/// Where a footprint's records sit on the board.
#[derive(Clone, Copy)]
struct Placement {
    at: (f64, f64),
    angle: f64,
    bottom: bool,
}

impl Placement {
    const BOARD: Placement = Placement { at: (0.0, 0.0), angle: 0.0, bottom: false };

    /// A footprint point in source board coordinates (y up).
    fn apply(&self, p: (f64, f64)) -> (f64, f64) {
        // The professional edition flips a bottom footprint top to bottom, as ticad does.
        let p = if self.bottom { (p.0, -p.1) } else { p };
        let r = rotate(p, self.angle);
        (self.at.0 + r.0, self.at.1 + r.1)
    }

    fn turn(&self, a: f64) -> f64 {
        if self.bottom { self.angle - a } else { self.angle + a }
    }
}

fn pro_point(p: (f64, f64)) -> Option<Point> {
    Some(Point::new(scaled(p.0, PRO_UNIT_NM)?, scaled(-p.1, PRO_UNIT_NM)?))
}

/// Whether `v` holds a `["R", x, y, w, h, angle, radius]` path with rounded corners.
fn rounded_rect(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        let rounded = a.first().and_then(Value::as_str) == Some("R") && a.get(6).and_then(number).is_some_and(|r| r > 0.0);
        rounded || a.iter().any(rounded_rect)
    })
}

/// A path: `[x, y, "L", x, y, …, "ARC", angle, x, y, …]`, `["CIRCLE", cx, cy, r]` or
/// `["R", x, y, w, h, angle]` (x, y: the top-left corner). A list of paths gives each.
fn pro_paths(v: &Value, place: Placement) -> Option<Vec<Vec<Piece>>> {
    let a = v.as_array()?;
    if a.first()?.is_array() {
        let mut out = Vec::new();
        for sub in a {
            out.extend(pro_paths(sub, place)?);
        }
        return Some(out);
    }
    let num = |i: usize| a.get(i).and_then(number);
    let p = |q: (f64, f64)| place.apply(q);
    match a.first()?.as_str() {
        Some("CIRCLE") => {
            let (x, y, r) = (num(1)?, num(2)?, num(3)?);
            let [e, n, w, s] = [(x + r, y), (x, y + r), (x - r, y), (x, y - r)].map(p);
            Some(vec![vec![Piece::Arc(e, n, w), Piece::Arc(w, s, e)]])
        }
        Some("R") => {
            let (x, y, w, h, angle) = (num(1)?, num(2)?, num(3)?, num(4)?, num(5).unwrap_or(0.0));
            let c = [(0.0, 0.0), (w, 0.0), (w, -h), (0.0, -h)].map(|q| {
                let r = rotate(q, angle);
                p((x + r.0, y + r.1))
            });
            Some(vec![(0..4).map(|i| Piece::Line(c[i], c[(i + 1) % 4])).collect()])
        }
        _ => {
            let mut at = (num(0)?, num(1)?);
            let mut i = 2;
            let mut mode = "L";
            let mut out = Vec::new();
            while i < a.len() {
                if let Some(word) = a[i].as_str() {
                    mode = word;
                    i += 1;
                }
                match mode {
                    "L" => {
                        let to = (num(i)?, num(i + 1)?);
                        out.push(Piece::Line(p(at), p(to)));
                        at = to;
                        i += 2;
                    }
                    "ARC" | "CARC" => {
                        let (angle, to) = (num(i)?, (num(i + 1)?, num(i + 2)?));
                        out.push(Piece::Arc(p(at), p(arc_mid(at, to, angle)), p(to)));
                        at = to;
                        i += 3;
                    }
                    _ => return None,
                }
            }
            Some(vec![out])
        }
    }
}

/// The strokes of the path or paths in `v`. A circle stays one circle.
fn pro_shapes(v: &Value, place: Placement) -> Option<Vec<Shape>> {
    let a = v.as_array()?;
    if a.first()?.is_array() {
        let mut out = Vec::new();
        for sub in a {
            out.extend(pro_shapes(sub, place)?);
        }
        return Some(out);
    }
    if a.first()?.as_str() == Some("CIRCLE") {
        let num = |i: usize| a.get(i).and_then(number);
        let center = pro_point(place.apply((num(1)?, num(2)?)))?;
        let radius = scaled(num(3)?, PRO_UNIT_NM).filter(|&r| r > 0)?;
        return Some(vec![Shape::Circle { center, radius }]);
    }
    pro_paths(v, place)?.into_iter().flatten().map(|p| piece_shape(p, &pro_point)).collect()
}

struct Pro {
    b: Builder,
    layers: BTreeMap<u32, SourceLayer>,
    inner: u8,
    /// Nets of component pads: (component id, pad number).
    pad_nets: HashMap<(String, String), String>,
}

impl Pro {
    fn layer(&mut self, id: Option<f64>, item: &str) -> Option<LayerId> {
        let name = id.and_then(|id| self.layers.get(&(id as u32))).map(|l| l.0.clone());
        self.b.layer(name.as_deref(), item)
    }

    fn pad(&mut self, r: &[Value], place: Placement, net: String, item: &str) -> Option<Option<Pad>> {
        let id = num_of(r, 4)? as u32;
        let source = (num_of(r, 6)?, num_of(r, 7)?);
        let at = pro_point(place.apply(source))?;
        let angle = place.turn(num_of(r, 8).unwrap_or(0.0));
        let len = |v: Option<f64>| v.and_then(|v| scaled(v, PRO_UNIT_NM)).filter(|&v| v >= 0);
        let side = match id {
            12 => None,
            _ => {
                let id = if place.bottom { flipped(id) } else { id };
                match self.layer(Some(f64::from(id)), item) {
                    Some(l) if l.is_copper() => Some(l),
                    _ => return Some(None),
                }
            }
        };
        let hole = match r.get(9).and_then(Value::as_array) {
            Some(h) => {
                let x = len(num_of(h, 1))?;
                (x, len(num_of(h, 2)).unwrap_or(x))
            }
            None => (0, 0),
        };
        let shape = r.get(10)?.as_array()?;
        let (shape, size) = match text_of(shape, 0) {
            "ELLIPSE" | "OVAL" => {
                let (w, h) = (len(num_of(shape, 1))?, len(num_of(shape, 2))?);
                (if w == h { PadShape::Circle } else { PadShape::Oval }, (w, h))
            }
            "RECT" => {
                let (w, h) = (len(num_of(shape, 1))?, len(num_of(shape, 2))?);
                // The fourth value is the corner radius as a percentage of the short side; as in
                // KiCad, half the short side is the most.
                let round = num_of(shape, 3).unwrap_or(0.0).clamp(0.0, 50.0);
                if round > 0.0 {
                    (PadShape::RoundRect { rratio: round / 100.0 }, (w, h))
                } else {
                    (PadShape::Rect, (w, h))
                }
            }
            "POLY" | "POLYGON" => {
                // The points are in the footprint's frame and, as in KiCad, the pad's angle
                // turns them about the pad.
                let paths = pro_paths(shape.get(1)?, Placement::BOARD)?;
                let turn = num_of(r, 8).unwrap_or(0.0);
                let pts = polygon(paths.first()?, &|q| {
                    let d = rotate((q.0 - source.0, q.1 - source.1), turn);
                    pro_point(place.apply((source.0 + d.0, source.1 + d.1)))
                })?;
                let anchor = if side.is_none() { hole.0.max(hole.1) } else { 0 };
                self.b.polygon_pad(pts, anchor)
            }
            _ => return None,
        };
        let angle = if matches!(shape, PadShape::Custom { .. }) { 0.0 } else { angle };
        let spec = PadSpec {
            number: text_of(r, 5).to_owned(),
            at,
            angle,
            size,
            shape,
            side,
            hole,
            plated: num_of(r, 15) != Some(0.0),
            net,
        };
        Some(self.b.pad(spec, self.inner))
    }

    fn footprint(&mut self, comp: &[Value], attrs: &BTreeMap<String, String>, package: &str, records: &[Vec<Value>]) -> Option<()> {
        let id = text_of(comp, 1).to_owned();
        let place = Placement {
            at: (num_of(comp, 4)?, num_of(comp, 5)?),
            angle: num_of(comp, 6).unwrap_or(0.0),
            bottom: num_of(comp, 3) == Some(2.0),
        };
        let pos = pro_point(place.at)?;
        let mut pads = Vec::new();
        let mut graphics = Vec::new();
        for (i, r) in records.iter().enumerate() {
            let kind = text_of(r, 0);
            let item = format!("component/{id}/{kind}#{i}");
            let ok = match kind {
                "PAD" => {
                    let net = self.pad_nets.get(&(id.clone(), text_of(r, 5).to_owned())).cloned();
                    self.pad(r, place, net.unwrap_or_default(), &item).map(|p| pads.extend(p))
                }
                "POLY" | "FILL" => self.footprint_graphic(r, place, &mut graphics, &item),
                "DOCTYPE" | "HEAD" | "CANVAS" | "LAYER" | "LAYER_PHYS" | "ACTIVE_LAYER" | "ATTR" | "NET"
                | "PRIMITIVE" | "CONNECT" | "FONT" => Some(()),
                _ => {
                    self.b.dropped(&item, "unsupported footprint record");
                    Some(())
                }
            };
            if ok.is_none() {
                self.b.dropped(&item, "malformed record");
            }
        }
        let attr = |k: &str| attrs.get(k).cloned().unwrap_or_default();
        let value = attrs.get("Value").or_else(|| attrs.get("Name")).cloned().unwrap_or_default();
        self.b.footprint(package, attr("Designator"), value, pos, place.angle, place.bottom, pads, graphics, Vec::new());
        Some(())
    }

    fn footprint_graphic(&mut self, r: &[Value], place: Placement, out: &mut Vec<Graphic>, item: &str) -> Option<()> {
        let fill = text_of(r, 0) == "FILL";
        let id = num_of(r, 4)? as u32;
        // A fill on layer 12 (multi) is a hole through the board.
        let cutout = fill && id == 12;
        let layer = if cutout {
            Some(LayerId::EDGE_CUTS)
        } else {
            self.layer(Some(f64::from(if place.bottom { flipped(id) } else { id })), item)
        };
        let Some(layer) = layer else { return Some(()) };
        let width = if cutout { mm_f64(0.1) } else { scaled(num_of(r, 5)?, PRO_UNIT_NM)? };
        let geoms: Vec<GraphicGeom> = if cutout {
            pro_shapes(r.get(7)?, place)?.into_iter().map(GraphicGeom::Simple).collect()
        } else if fill {
            pro_paths(r.get(7)?, place)?
                .iter()
                .map(|path| polygon(path, &pro_point).map(GraphicGeom::Poly))
                .collect::<Option<Vec<_>>>()?
        } else {
            pro_shapes(r.get(6)?, place)?.into_iter().map(GraphicGeom::Simple).collect()
        };
        for geom in geoms {
            let uuid = self.b.next_uuid();
            out.push(Graphic { geom, layer, width, filled: fill && !cutout, net: NetId::NONE, uuid });
            self.b.count();
        }
        Some(())
    }

    /// A record of the board itself. `None` means a field was unusable.
    fn record(&mut self, r: &[Value], item: &str) -> Option<()> {
        let len = |i: usize| scaled(num_of(r, i)?, PRO_UNIT_NM).filter(|&v| v >= 0);
        let point = |i: usize| pro_point((num_of(r, i)?, num_of(r, i + 1)?));
        match text_of(r, 0) {
            "LINE" => {
                let (a, b, width) = (point(5)?, point(7)?, len(9)?);
                let layer = self.layer(num_of(r, 4), item);
                if let Some(layer) = layer {
                    self.b.stroke(Shape::Segment { a, b }, width, layer, text_of(r, 3));
                }
            }
            "ARC" => {
                let (a, b) = ((num_of(r, 5)?, num_of(r, 6)?), (num_of(r, 7)?, num_of(r, 8)?));
                let mid = arc_mid(a, b, num_of(r, 9)?);
                let shape = Shape::Arc { start: pro_point(a)?, mid: pro_point(mid)?, end: pro_point(b)? };
                let width = len(10)?;
                if let Some(layer) = self.layer(num_of(r, 4), item) {
                    self.b.stroke(shape, width, layer, text_of(r, 3));
                }
            }
            "VIA" => {
                let (pos, drill, size) = (point(5)?, len(7)?, len(8)?);
                self.b.via(pos, size, drill, text_of(r, 3));
            }
            "PAD" => {
                if let Some(pad) = self.pad(r, Placement::BOARD, text_of(r, 3).to_owned(), item)? {
                    let (at, n) = (pad.pos, self.b.board.footprints.len() + 1);
                    self.b.footprint("free_pad", format!("PAD{n}"), String::new(), at, 0.0, false, vec![pad], Vec::new(), Vec::new());
                }
            }
            "POLY" => {
                let shapes = pro_shapes(r.get(6)?, Placement::BOARD)?;
                let width = len(5)?;
                if let Some(layer) = self.layer(num_of(r, 4), item) {
                    for shape in shapes {
                        self.b.stroke(shape, width, layer, text_of(r, 3));
                    }
                }
            }
            "FILL" => {
                let polys = pro_paths(r.get(7)?, Placement::BOARD)?
                    .iter()
                    .map(|p| polygon(p, &pro_point))
                    .collect::<Option<Vec<_>>>()?;
                // Layer 12 (multi) holds board cut-outs.
                let layer = if num_of(r, 4) == Some(12.0) {
                    Some(LayerId::EDGE_CUTS)
                } else {
                    self.layer(num_of(r, 4), item)
                };
                if let Some(layer) = layer {
                    // As in KiCad, one zone for each fill of the board.
                    let z = self.b.solid_zone(polys, layer, text_of(r, 3), FILL_PRIORITY)?;
                    self.b.push_zone(z);
                    self.b.non_copper_zone(layer, item);
                }
            }
            "POUR" => {
                let paths = pro_paths(r.get(8)?, Placement::BOARD)?;
                let outline = polygon(paths.first()?, &pro_point)?;
                let Some(layer) = self.layer(num_of(r, 4), item) else { return Some(()) };
                if !layer.is_copper() {
                    self.b.dropped(item, "copper pour on a layer without copper");
                    return Some(());
                }
                if paths.len() > 1 {
                    self.b.approx(item, "only the first outline of the copper pour is imported");
                }
                let mut z = self.b.zone(outline, layer, text_of(r, 3), text_of(r, 6));
                // EasyEDA pours lower orders first; in ticad the higher priority wins.
                z.priority = FILL_PRIORITY.saturating_sub(num_of(r, 7).unwrap_or(0.0) as u32);
                self.b.push_zone(z);
            }
            "STRING" => {
                // The origin counts down each column of the text box, left column first.
                let origin = num_of(r, 12).map_or(3, |v| v as u32);
                let (h, v) = match origin {
                    1..=9 => (
                        [HAlign::Left, HAlign::Center, HAlign::Right][(origin as usize - 1) / 3],
                        [VAlign::Top, VAlign::Center, VAlign::Bottom][(origin as usize - 1) % 3],
                    ),
                    _ => (HAlign::Left, VAlign::Bottom),
                };
                // A text on a bottom layer reads from that side unless its mirror flag is set.
                let back = matches!(num_of(r, 3).map(|v| v as u32), Some(2 | 4 | 6 | 8 | 10));
                let spec = TextSpec {
                    text: text_of(r, 6).to_owned(),
                    at: point(4)?,
                    angle: num_of(r, 13).unwrap_or(0.0),
                    height: len(8).filter(|&v| v > 0)?,
                    thickness: len(9)?,
                    mirrored: back != (num_of(r, 16) == Some(1.0)),
                    h,
                    v,
                };
                if let Some(layer) = self.layer(num_of(r, 3), item) {
                    self.b.text(&spec, layer);
                }
            }
            "DOCTYPE" | "HEAD" | "CANVAS" | "LAYER" | "LAYER_PHYS" | "ACTIVE_LAYER" | "NET" | "PAD_NET"
            | "COMPONENT" | "ATTR" | "RULE" | "RULE_SELECTOR" | "RULE_TEMPLATE" | "PRIMITIVE" | "SILK_OPTS"
            | "PREFERENCE" | "CONNECT" | "FONT" => {}
            other => {
                let reason = format!("unsupported record '{other}'");
                self.b.dropped(item, &reason);
            }
        }
        Some(())
    }

    /// `["RULE", category, name, isDefault, [unit, …]]` with the categories `"1"` (clearance
    /// table by layer set), `"3"` (track width: min, default, max by layer set) and `"5"` (via:
    /// outer min, default, max, hole min, default, max). Every other rule is reported.
    fn rules(&mut self, records: &[Vec<Value>]) {
        // (category, rule name) -> nets selecting it.
        let mut selected: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for r in records.iter().filter(|r| text_of(r, 0) == "RULE_SELECTOR") {
            let target = r.get(1).and_then(Value::as_array);
            let net = target.filter(|t| text_of(t, 0) == "NET").map(|t| text_of(t, 1));
            let picks = r.get(3).and_then(Value::as_object);
            match (net, picks) {
                (Some(net), Some(picks)) => {
                    for (category, name) in picks {
                        if let Some(name) = name.as_str() {
                            selected.entry((category.clone(), name.to_owned())).or_default().push(net.to_owned());
                        }
                    }
                }
                _ => {
                    let loc = self.b.loc("rule/selector");
                    self.b.report.drop_rule("selector", loc, "only per-net rule selectors are imported");
                }
            }
        }
        // Rules of one name form one net class; the default rules set the board defaults.
        let mut classes: BTreeMap<Option<String>, (RuleValues, BTreeSet<String>)> = BTreeMap::new();
        for r in records.iter().filter(|r| text_of(r, 0) == "RULE") {
            let (category, name) = (text_of(r, 1), text_of(r, 2));
            let data = r.get(4).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            let unit = match text_of(data, 0) {
                "mil" => Some(25_400.0),
                "mm" => Some(1_000_000.0),
                _ => None,
            };
            let value = |v: Option<&Value>| {
                v.and_then(number).zip(unit).and_then(|(v, u)| scaled(v, u)).filter(|&v| v > 0)
            };
            let is_default = num_of(r, 3) == Some(1.0);
            let key = (!is_default).then(|| name.to_owned());
            let mut v = RuleValues::default();
            let known = match category {
                "1" => {
                    let mut first = data.get(1).and_then(|d| d.as_object()?.values().next());
                    while let Some(a) = first.and_then(Value::as_array) {
                        first = a.first();
                    }
                    v.clearance = value(first);
                    v.clearance.is_some()
                }
                "3" => {
                    v.track_width = value(data.get(1).and_then(|d| d.as_object()?.values().next()?.get(1)));
                    v.track_width.is_some()
                }
                "5" => {
                    v.via_diameter = value(data.get(2));
                    v.via_drill = value(data.get(5));
                    v.via_diameter.is_some() || v.via_drill.is_some()
                }
                _ => false,
            };
            if !known {
                let what = format!("{category}/{name}");
                let loc = self.b.loc(&format!("rule/{what}"));
                self.b.report.drop_rule(&what, loc, "no equivalent, or an unrecognised rule layout");
                continue;
            }
            if category == "1" {
                let what = format!("{category}/{name}");
                let loc = self.b.loc(&format!("rule/{what}"));
                self.b.report.approx_rule(&what, loc, "clearance table reduced to its first (track to track) value");
            }
            let class = classes.entry(key).or_default();
            class.0.clearance = v.clearance.or(class.0.clearance);
            class.0.track_width = v.track_width.or(class.0.track_width);
            class.0.via_diameter = v.via_diameter.or(class.0.via_diameter);
            class.0.via_drill = v.via_drill.or(class.0.via_drill);
            if let Some(nets) = selected.get(&(category.to_owned(), name.to_owned())) {
                class.1.extend(nets.iter().cloned());
            }
        }
        for (name, (values, nets)) in classes {
            let nets: Vec<String> = nets.into_iter().collect();
            self.b.rule(name.as_deref(), values, &nets);
        }
    }
}

fn pro_source_layers(records: &[Vec<Value>]) -> BTreeMap<u32, SourceLayer> {
    let mut used: BTreeSet<u32> = [1, 2, 11].into();
    for r in records {
        let i = match text_of(r, 0) {
            "LINE" | "ARC" | "PAD" | "POUR" | "FILL" | "POLY" => 4,
            "STRING" | "COMPONENT" => 3,
            "LAYER_PHYS" => 1,
            _ => continue,
        };
        if let Some(id) = num_of(r, i) {
            used.insert(id as u32);
        }
    }
    // Footprint layers are only known per footprint, so every outer layer is offered too.
    used.extend([3, 4, 5, 6, 7, 8, 9, 10, 48, 49, 50]);
    used.iter().filter_map(|&id| Some((id, pro_layer(id)?))).collect()
}

fn pro_preview(data: &[u8]) -> Result<Preview, ImportError> {
    let files = read_archive(data)?;
    let project = match files.get("project.json") {
        Some(data) => parse_json(data)?,
        None => Value::Null,
    };
    let Some((_, board)) = files.iter().find(|(n, _)| n.ends_with(".epcb")) else {
        return Err(ImportError("the project archive holds no PCB (.epcb)".to_owned()));
    };
    let (records, _) = pro_records(board);
    let attrs = pro_attributes(&records);
    let layer_of = |r: &[Value]| match text_of(r, 0) {
        "LINE" | "ARC" | "PAD" | "POUR" | "FILL" | "POLY" => num_of(r, 4).map(|id| id as u32),
        "STRING" => num_of(r, 3).map(|id| id as u32),
        _ => None,
    };
    let mut objects: BTreeMap<u32, usize> = BTreeMap::new();
    // Each footprint is read once, however often it is placed.
    let mut footprints: HashMap<String, BTreeMap<u32, usize>> = HashMap::new();
    for r in &records {
        if let Some(id) = layer_of(r) {
            *objects.entry(id).or_default() += 1;
        }
        if text_of(r, 0) != "COMPONENT" {
            continue;
        }
        let uuid = pro_component(r, &attrs, &project).remove("Footprint").unwrap_or_default();
        let counts = footprints.entry(uuid).or_insert_with_key(|uuid| {
            let mut counts = BTreeMap::new();
            let data = files.get(&format!("FOOTPRINT/{uuid}.efoo"));
            for r in data.map(|d| pro_records(d).0).unwrap_or_default() {
                if let Some(id) = layer_of(&r) {
                    *counts.entry(id).or_default() += 1;
                }
            }
            counts
        });
        for (&id, &n) in counts.iter() {
            let id = if num_of(r, 3) == Some(2.0) { flipped(id) } else { id };
            *objects.entry(id).or_default() += n;
        }
    }
    Ok((pro_source_layers(&records), objects))
}

/// The attributes of each component of the board, by component id.
fn pro_attributes(records: &[Vec<Value>]) -> HashMap<&str, BTreeMap<String, String>> {
    let mut attrs: HashMap<&str, BTreeMap<String, String>> = HashMap::new();
    for r in records {
        match text_of(r, 0) {
            "COMPONENT" => {
                let own = attrs.entry(text_of(r, 1)).or_default();
                for (k, v) in r.get(7).and_then(Value::as_object).into_iter().flatten() {
                    if let Some(v) = v.as_str() {
                        own.entry(k.clone()).or_insert_with(|| v.to_owned());
                    }
                }
            }
            "ATTR" => {
                let value = text_of(r, 8);
                if !value.is_empty() {
                    attrs.entry(text_of(r, 3)).or_default().insert(text_of(r, 7).to_owned(), value.to_owned());
                }
            }
            _ => {}
        }
    }
    attrs
}

/// The attributes of one component. Its device in project.json supplies those it does not set.
fn pro_component(
    r: &[Value],
    attrs: &HashMap<&str, BTreeMap<String, String>>,
    project: &Value,
) -> BTreeMap<String, String> {
    let mut own = attrs.get(text_of(r, 1)).cloned().unwrap_or_default();
    let device = own
        .get("Device")
        .and_then(|d| project.get("devices")?.get(d)?.get("attributes")?.as_object());
    for (k, v) in device.into_iter().flatten() {
        if let Some(v) = v.as_str() {
            own.entry(k.clone()).or_insert_with(|| v.to_owned());
        }
    }
    own
}

fn import_pro(data: &[u8], options: &ImportOptions, source: String) -> Result<(Board, ImportReport), ImportError> {
    let files = read_archive(data)?;
    let project = match files.get("project.json") {
        Some(data) => parse_json(data)?,
        None => Value::Null,
    };
    let mut boards = files.iter().filter(|(n, _)| n.ends_with(".epcb"));
    let Some((board_name, board_data)) = boards.next() else {
        return Err(ImportError("the project archive holds no PCB (.epcb)".to_owned()));
    };
    let other_boards: Vec<String> = boards.map(|(n, _)| n.clone()).collect();
    let (records, bad_lines) = pro_records(board_data);

    let layers = pro_source_layers(&records);
    let inner = layers.keys().filter(|id| (15..=44).contains(*id)).map(|id| (id - 14) as u8).max().unwrap_or(0);
    let foreign: Vec<SourceLayer> = layers.values().cloned().collect();
    let mut pro = Pro {
        b: Builder::new(&foreign, options, source),
        layers,
        inner,
        pad_nets: HashMap::new(),
    };
    for name in &other_boards {
        pro.b.dropped(name, "only the first PCB of the project is imported");
    }
    if bad_lines > 0 {
        let reason = format!("{bad_lines} lines are not records");
        pro.b.dropped(board_name, &reason);
    }

    let attrs = pro_attributes(&records);
    for r in records.iter().filter(|r| text_of(r, 0) == "PAD_NET") {
        pro.pad_nets.insert((text_of(r, 1).to_owned(), text_of(r, 2).to_owned()), text_of(r, 3).to_owned());
    }
    pro.rules(&records);

    // Parsed footprints with their size in the archive, and the total size placed so far.
    let mut footprints: HashMap<String, (Vec<Vec<Value>>, u64)> = HashMap::new();
    let mut placed = 0u64;
    for (i, r) in records.iter().enumerate() {
        pro.b.check_size()?;
        if r.iter().any(rounded_rect) {
            pro.b.approx(&format!("record#{i}"), "rectangle corner radius is not imported");
        }
        let kind = text_of(r, 0);
        let item = format!("record#{i}/{kind}");
        let ok = if kind == "COMPONENT" {
            let own = pro_component(r, &attrs, &project);
            let uuid = own.get("Footprint").cloned().unwrap_or_default();
            let title = project
                .get("footprints")
                .and_then(|f| f.get(&uuid)?.get("title")?.as_str())
                .unwrap_or(&uuid)
                .to_owned();
            let entry = format!("FOOTPRINT/{uuid}.efoo");
            if !footprints.contains_key(&uuid)
                && let Some(data) = files.get(&entry)
            {
                let (records, bad) = pro_records(data);
                if bad > 0 {
                    pro.b.dropped(&entry, "some lines are not records");
                }
                if records.iter().flatten().any(rounded_rect) {
                    pro.b.approx(&entry, "rectangle corner radius is not imported");
                }
                footprints.insert(uuid.clone(), (records, data.len() as u64));
            }
            let (body, size) = footprints.get(&uuid).map_or((&[][..], 0), |(r, n)| (r.as_slice(), *n));
            // Each placement copies the footprint, so bound the total, not only the entry.
            placed += size;
            if placed > MAX_ARCHIVE_BYTES {
                return Err(ImportError("the footprints expand to too much data".to_owned()));
            }
            if body.is_empty() {
                pro.b.dropped(&item, "the archive does not hold the component's footprint");
            }
            pro.footprint(r, &own, &title, body)
        } else {
            pro.record(r, &item)
        };
        if ok.is_none() {
            pro.b.dropped(&item, "malformed record");
        }
    }

    let thickness: f64 = records.iter().filter(|r| text_of(r, 0) == "LAYER_PHYS").filter_map(|r| num_of(r, 3)).sum();
    let thickness = scaled(thickness, PRO_UNIT_NM).filter(|&t| t > 0);
    if thickness.is_some() {
        pro.b.approx("stackup", "only the total board thickness is taken from the physical stack");
    }
    pro.b.check_size()?;
    let inner = pro.inner;
    Ok(pro.b.finish(thickness, inner))
}
