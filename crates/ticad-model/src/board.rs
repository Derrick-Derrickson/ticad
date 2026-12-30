//! Typed board model.

use crate::area::RuleArea;
use crate::store::{HasUuid, Store};
use crate::layer::{LayerId, LayerSet};
use crate::units::{Nm, Point, Rect};
use std::collections::HashMap;

pub use crate::footprint::{Attrs, Field, FieldStyle, Footprint, MountType};
pub use crate::pad::{FabProperty, Pad};

/// Index into `Board::nets`. `NetId(0)` is always the unconnected net "".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetId(pub u32);

impl NetId {
    pub const NONE: NetId = NetId(0);
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerDef {
    pub id: LayerId,
    /// "signal", "power", "mixed", "jumper", "user"
    pub kind: String,
    pub user_name: Option<String>,
    /// User-assigned function of a user or mechanical layer ("assembly drawing", ...).
    pub function: Option<String>,
}

impl LayerDef {
    /// The name shown in replies and outputs: the user name, else the canonical name.
    pub fn name(&self) -> String {
        self.user_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| self.id.name())
    }
}

impl std::fmt::Display for LayerDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Segment { a: Point, b: Point },
    /// Arc through three points.
    Arc { start: Point, mid: Point, end: Point },
    Circle { center: Point, radius: Nm },
    Rect { a: Point, b: Point },
}

#[derive(Clone, Debug, PartialEq)]
pub enum GraphicGeom {
    Simple(Shape),
    Poly(Vec<Point>),
    /// A footprint's text (its Reference and Value, legacy `fp_text` and user text) in absolute
    /// board coordinates; the keep-upright rule is applied by `TextItem::layout`. Board-level text
    /// lives in `Board::texts`.
    /// `face`: an outline font (e.g. "FreeMono"); None = KiCad's stroke font.
    Text { item: crate::annot::TextItem, face: Option<String> },
}

/// Board or footprint graphic, in *absolute* board coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Graphic {
    pub geom: GraphicGeom,
    pub layer: LayerId,
    /// Stroke width; 0 for filled polys with no outline.
    pub width: Nm,
    pub filled: bool,
    pub net: NetId,
    pub uuid: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKind {
    /// Plated through-hole.
    ThruHole,
    Smd,
    /// Edge connector.
    Connect,
    /// Non-plated hole (mechanical).
    NpThruHole,
    /// Aperture only: a paste or mask opening with no copper (and so no net or connectivity).
    Aperture,
}

impl PadKind {
    /// Every pad kind, in the order of the rule scope language.
    pub const ALL: [PadKind; 5] = [PadKind::ThruHole, PadKind::Smd, PadKind::Connect, PadKind::NpThruHole, PadKind::Aperture];

    /// The value of the `Pad_Type` property (rule scope language). This is the one string table
    /// of pad kinds: the query and rule property access reads and parses it.
    pub fn label(self) -> &'static str {
        match self {
            PadKind::ThruHole => "Through-hole",
            PadKind::Smd => "SMD",
            PadKind::Connect => "Edge connector",
            PadKind::NpThruHole => "NPTH, mechanical",
            PadKind::Aperture => "Aperture only",
        }
    }

    /// Whether the pad has no copper at all (it only opens paste or mask).
    pub fn is_aperture_only(self) -> bool {
        self == PadKind::Aperture
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PadShape {
    Circle,
    Rect,
    Oval,
    RoundRect { rratio: f64 },
    /// Rounded rectangle with the corner radius as an absolute length (saved to KiCad as a ratio).
    RoundRectAbs { radius: Nm },
    Trapezoid { delta: Point },
    ChamferedRect { rratio: f64, chamfer_ratio: f64, corners: u8 },
    /// Custom: anchor shape + primitives (absolute board coords).
    Custom { anchor_circle: bool, prims: Vec<Graphic> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    /// (x, y) diameter; equal for round holes.
    pub size: (Nm, Nm),
    /// Hole centre relative to the pad's copper centre (pad-local, unrotated). Note KiCad files
    /// store the opposite (shape offset from the hole); the reader converts.
    pub offset: Point,
    /// Drill tolerance and drill-chart symbol. Plating is not stored here: it is the pad's kind
    /// (see `Pad::is_plated`).
    pub info: DrillInfo,
}

/// What a drilled hole carries beyond its size, offset and plating. KiCad has no node for these,
/// so they are kept in the `ticad:drill_info` extension property (see `drill_info.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrillInfo {
    /// Drill tolerance as (plus, minus) in nanometres, both non-negative.
    pub tolerance: Option<(Nm, Nm)>,
    /// Drill-chart symbol (figure or characters); empty when none is set.
    pub symbol: String,
}

/// KiCad's per-via/pad "remove unused layers" settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnusedLayers {
    pub remove: bool,
    pub keep_end_layers: bool,
    /// Layers where a zone connects (precomputed by KiCad's zone filler).
    pub zone_connections: LayerSet,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrackGeom {
    Segment { a: Point, b: Point },
    Arc { start: Point, mid: Point, end: Point },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub geom: TrackGeom,
    pub width: Nm,
    pub layer: LayerId,
    pub net: NetId,
    pub locked: bool,
    pub uuid: String,
}

impl Track {
    pub fn endpoints(&self) -> (Point, Point) {
        match self.geom {
            TrackGeom::Segment { a, b } => (a, b),
            TrackGeom::Arc { start, end, .. } => (start, end),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Via {
    pub pos: Point,
    pub size: Nm,
    pub drill: Nm,
    /// Copper span (top, bottom); through vias are (F.Cu, B.Cu).
    pub layers: (LayerId, LayerId),
    pub net: NetId,
    pub locked: bool,
    pub unused: UnusedLayers,
    /// Per-layer pad size (normal mode: `size` on every layer).
    pub padstack: crate::padstack::Padstack,
    pub uuid: String,
    /// Drill tolerance and drill-chart symbol of the via's hole. Vias are always plated.
    pub drill_info: DrillInfo,
}

impl Via {
    /// Size on the common case.
    pub fn size(&self) -> Nm {
        self.size
    }

    /// Pad diameter on `layer` (the larger side of the layer's size).
    pub fn size_on(&self, layer: LayerId) -> Nm {
        match self.padstack.layer_shape(layer).map(|s| s.size.0.max(s.size.1)) {
            Some(d) if d > 0 => d,
            _ => self.size,
        }
    }

    /// Pad shape on `layer`.
    pub fn shape_on(&self, layer: LayerId) -> PadShape {
        self.padstack.layer_shape(layer).map_or(PadShape::Circle, |s| s.shape.clone())
    }
}

impl HasUuid for Track {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for Via {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for Footprint {
    fn uuid(&self) -> &str {
        &self.uuid
    }

    /// The reference designator, indexed so `Board::footprint` needs no scan.
    fn key(&self) -> &str {
        &self.reference
    }
}

impl HasUuid for Zone {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for Graphic {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for crate::annot::TextItem {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for crate::annot::Dimension {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for crate::annot::Leader {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for crate::annot::Table {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

impl HasUuid for crate::annot::Barcode {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

/// Model kinds that carry a `uuid` field of their own.
macro_rules! uuid_kinds {
    ($($t:ty),*) => {$(
        impl HasUuid for $t {
            fn uuid(&self) -> &str {
                &self.uuid
            }
        }
    )*};
}
uuid_kinds!(
    crate::stack::Stackup,
    crate::padstack::Padstack,
    crate::padshape::PadShapeDef,
    crate::area::Area,
    crate::variant::Variant,
    crate::group::Group,
    crate::group::Generated,
    crate::fab::FabNote,
    crate::region::BoardRegion
);

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub net: NetId,
    pub layers: LayerSet,
    pub name: String,
    pub priority: u32,
    /// Outline (main polygon, first outline only; holes as additional rings).
    pub outline: Vec<Vec<Point>>,
    /// Filled polygons per layer, as stored in the file.
    pub fills: std::sync::Arc<Vec<(LayerId, Vec<Point>)>>,
    pub clearance: Nm,
    pub min_thickness: Nm,
    pub thermal_gap: Nm,
    pub thermal_bridge_width: Nm,
    pub keepout: Option<Keepout>,
    /// How pads of the zone's net connect.
    pub pad_connection: ZoneConnection,
    /// 0 = remove all islands, 1 = keep, 2 = remove below `min_island_area`.
    pub island_removal: u8,
    pub min_island_area: f64,
    /// `(fill yes ...)`: the zone is meant to be filled.
    pub filled: bool,
    /// KiCad teardrop (`(attr (teardrop ...))`).
    pub teardrop: bool,
    /// Outline corner smoothing: (kind "fillet"|"chamfer", radius/distance).
    pub smoothing: Option<(String, Nm)>,
    pub uuid: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoneConnection {
    #[default]
    Thermal,
    Full,
    None,
    /// Thermal for through-hole pads, solid for SMD.
    ThtThermal,
}

impl ZoneConnection {
    /// KiCad pad `(zone_connect N)` values.
    pub fn from_pad_code(n: i64) -> ZoneConnection {
        match n {
            0 => ZoneConnection::None,
            2 => ZoneConnection::Full,
            3 => ZoneConnection::ThtThermal,
            _ => ZoneConnection::Thermal,
        }
    }
}

impl Zone {
    /// The keep-out flags, if this zone is a keep-out (rule area) rather than copper.
    pub fn keepout(&self) -> Option<&Keepout> {
        self.keepout.as_ref()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Keepout {
    pub tracks: bool,
    pub vias: bool,
    pub pads: bool,
    pub copperpour: bool,
    pub footprints: bool,
    /// Keep-in: the zone is a keep-in area (placement or routing) rather than only forbidding
    /// object types. Stored on the board's `ticad:keep_in` property, see [`crate::area`].
    pub keep_in: Option<crate::area::KeepIn>,
    /// Height limits per board side: the zone is a height area (REQ_BRD_148). Stored on the
    /// board's `ticad:height_limit` property, see [`crate::area`].
    pub height: Option<crate::area::HeightLimit>,
    /// Stencil thickness of a step-stencil zone (REQ_OUT_090). Stored on the board's
    /// `ticad:stencil_step` property, see [`crate::area`].
    pub stencil: Option<Nm>,
}

/// Board-level design rule defaults (from setup + project file netclass "Default").
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub clearance: Nm,
    pub track_width: Nm,
    pub via_size: Nm,
    pub via_drill: Nm,
    pub min_track_width: Nm,
    pub min_clearance: Nm,
    pub min_via_diameter: Nm,
    pub min_through_hole: Nm,
    pub min_hole_clearance: Nm,
    pub min_copper_edge_clearance: Nm,
    pub min_hole_to_hole: Nm,
    pub min_annular_ring: Nm,
    /// Board solder mask expansion (`setup pad_to_mask_clearance`).
    pub pad_to_mask: Nm,
    /// Minimum solder mask web width (`setup solder_mask_min_width`).
    pub min_mask_web: Nm,
    /// Board solder mask-to-copper clearance (`board.design_settings.rules.solder_mask_to_copper_clearance`).
    pub mask_to_copper_clearance: Nm,
    /// Board paste expansion as an absolute margin, and as a ratio of the pad's smaller side.
    pub pad_to_paste: Nm,
    pub pad_to_paste_ratio: f64,
    /// Board-level via tenting defaults for front and back (`setup tenting`).
    pub tent_vias_front: bool,
    pub tent_vias_back: bool,
    /// Minimum silkscreen clearance (`min_silk_clearance` in the project rules).
    pub min_silk_clearance: Nm,
    /// Minimum copper connection width (`min_connection` in the project rules, REQ_RUL_058).
    pub min_connection: Nm,
    /// Minimum copper sliver / acute-angle feature width (fabrication setting, REQ_RUL_059).
    pub min_sliver: Nm,
    /// Violation kinds the project sets to "ignore" (`rule_severities`): never reported.
    pub ignored: Vec<String>,
    /// Explicit rule severities from `.kicad_pro` (`board.design_settings.rule_severities`).
    pub rule_severities: std::collections::BTreeMap<String, String>,
    /// Thermal spokes a zone-connected pad needs ("min_resolved_spokes", KiCad default 2).
    pub min_resolved_spokes: u32,
    /// Object-pair clearance cells as `(type, type, clearance)` with the type names of the rules
    /// crate (REQ_RUL_031). Unset pairs use the board default.
    pub clearance_pairs: Vec<(String, String, Nm)>,
    /// Read through [`Rules::netclasses`]; changed only through [`Rules::netclasses_mut`], so
    /// the per-net class table (see `netclass`) knows when to rebuild.
    netclasses: Vec<NetClass>,
    /// net name -> indices of the classes it is explicitly assigned to (in stored order).
    /// Read through [`Rules::net_to_class`], changed through [`Rules::net_to_class_mut`].
    net_to_class: HashMap<String, Vec<usize>>,
    /// Identity of the current netclass contents: renewed by every mutable access to them.
    pub(crate) generation: Generation,
}

/// A process-wide unique stamp for one state of a board's netclass rules. Equality of
/// `Rules` ignores it (two rule sets with the same contents are equal).
#[derive(Clone, Copy)]
pub(crate) struct Generation(pub(crate) u64);

impl Generation {
    pub(crate) fn fresh() -> Generation {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Generation(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

/// Prints nothing identifying: a generation is not part of the rules' contents.
impl std::fmt::Debug for Generation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Generation")
    }
}

impl PartialEq for Generation {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Rules {
    /// The net classes, in declaration order (indices are what `net_to_class` stores).
    pub fn netclasses(&self) -> &[NetClass] {
        &self.netclasses
    }
    /// Change the net classes (values, patterns, the list itself). Invalidates the per-net
    /// class table, which is rebuilt on the next lookup.
    pub fn netclasses_mut(&mut self) -> &mut Vec<NetClass> {
        self.generation = Generation::fresh();
        &mut self.netclasses
    }
    /// Explicit net -> class assignments (indices into [`Rules::netclasses`]).
    pub fn net_to_class(&self) -> &HashMap<String, Vec<usize>> {
        &self.net_to_class
    }
    /// Change the explicit assignments; invalidates the per-net class table.
    pub fn net_to_class_mut(&mut self) -> &mut HashMap<String, Vec<usize>> {
        self.generation = Generation::fresh();
        &mut self.net_to_class
    }
}

impl Default for Rules {
    fn default() -> Self {
        // KiCad defaults.
        Rules {
            clearance: 200_000,
            track_width: 250_000,
            via_size: 600_000,
            via_drill: 300_000,
            min_track_width: 0,
            min_clearance: 0,
            min_via_diameter: 500_000,
            min_through_hole: 300_000,
            min_hole_clearance: 250_000,
            min_copper_edge_clearance: 500_000,
            min_hole_to_hole: 250_000,
            min_annular_ring: 100_000,
            pad_to_mask: 0,
            min_mask_web: 0,
            mask_to_copper_clearance: 0,
            pad_to_paste: 0,
            pad_to_paste_ratio: 0.0,
            tent_vias_front: true,
            tent_vias_back: true,
            min_silk_clearance: 0,
            min_connection: 0,
            min_sliver: 0,
            ignored: Vec::new(),
            rule_severities: std::collections::BTreeMap::new(),
            min_resolved_spokes: 2,
            clearance_pairs: Vec::new(),
            netclasses: Vec::new(),
            net_to_class: HashMap::new(),
            generation: Generation::fresh(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetClass {
    pub name: String,
    // Parameters: `None` when the class does not set it (the key is absent in the project
    // file), so a net in several classes takes it from the next class that does.
    pub clearance: Option<Nm>,
    pub track_width: Option<Nm>,
    pub via_diameter: Option<Nm>,
    pub via_drill: Option<Nm>,
    pub diff_pair_gap: Option<Nm>,
    pub microvia_diameter: Option<Nm>,
    pub microvia_drill: Option<Nm>,
    pub diff_pair_width: Option<Nm>,
    pub diff_pair_via_gap: Option<Nm>,
    /// KiCad class priority: lower wins. Classes without one rank after those with one, in
    /// declaration order. The Default class always ranks last.
    pub priority: Option<i64>,
    /// Net name patterns, each tried as a wildcard (`*`, `?`) and as a regular expression,
    /// anchored to the whole name (KiCad's `netclass_patterns`).
    pub patterns: Vec<String>,
}

/// KiCad's diff-pair suffix match (BOARD::MatchDpSuffix): the complementary net name for
/// names with a positive or negative suffix (see `diffpair::SUFFIXES`).
pub fn dp_complement(name: &str) -> Option<String> {
    crate::diffpair::complement(name)
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub version: u32,
    pub layers: Vec<LayerDef>,
    /// Front/back layer pairs (a layer swaps with its partner when a footprint flips).
    pub layer_pairs: crate::layerdefs::LayerPairs,
    /// Named routing layer pairs and the active pair for via toggling (REQ_RTE_021).
    pub route_layer_pairs: crate::layerdefs::RouteLayerPairs,
    pub origins: crate::layerdefs::Origins,
    /// Ordered board grids and active grid index (REQ_UI_043, REQ_BRD_068).
    pub grids: crate::grid::GridList,
    /// Named guide lines and snap/reference points (REQ_UI_060, REQ_UI_061, REQ_BRD_231).
    pub guides: crate::guides::GuideSet,
    /// Routing bundles (REQ_RTE_055): planned channels for groups of nets, never fabricated.
    pub bundles: Vec<crate::bundle::Bundle>,
    /// Named reusable via structures (T2.543, groundwork for REQ_RTE_115).
    pub via_structures: crate::via_structure::ViaStructureSet,
    /// Drawing sheet size (KiCad `(paper ...)`).
    pub sheet: crate::sheet::Sheet,
    /// Board working extents (min/max bounds in nanometres), when set.
    pub extents: Option<Rect>,
    /// Net names; index = NetId. `nets[0] == ""`.
    pub nets: std::sync::Arc<Vec<String>>,
    pub net_index: std::sync::Arc<HashMap<String, NetId>>,
    pub footprints: Store<Footprint>,
    pub tracks: Store<Track>,
    pub vias: Store<Via>,
    pub zones: Store<Zone>,
    pub graphics: Store<Graphic>,
    // Kinds added by the data-model tasks; each is filled by its own module.
    pub stackups: Store<crate::stack::Stackup>,
    pub padstacks: Store<crate::padstack::Padstack>,
    pub pad_shapes: Store<crate::padshape::PadShapeDef>,
    pub areas: Store<crate::area::Area>,
    /// Room bindings (REQ_BRD_140), keyed by the uuid of the keep-out zone that is the room; see
    /// [`crate::area`]. A room is a rule area with a binding, so the binding is stored with the zone.
    pub rooms: std::collections::BTreeMap<String, crate::area::RoomBinding>,
    /// Per-layer cut-out polygons for copper zones (REQ_RTE_124), keyed by zone uuid.
    /// Stored in `ticad:zone_cutouts` on save.
    pub zone_cutouts: std::collections::BTreeMap<String, Vec<(LayerId, Vec<Point>)>>,
    /// Recorded library text poses (`ticad:lib_texts`), keyed by footprint uuid.
    pub lib_texts: std::collections::BTreeMap<String, crate::footprint::LibTextDefaults>,
    /// UUIDs of footprints that have never been moved since they were added (`ticad:never_moved`).
    pub never_moved: std::collections::BTreeSet<String>,
    /// Footprint nodes that take the place of those loaded from the file, keyed by footprint
    /// uuid, as KiCad text: a footprint replaced from a library keeps what the model does not hold
    /// (3D models, custom shapes) this way. A save writes them; they are not stored themselves.
    pub footprint_nodes: std::collections::BTreeMap<String, String>,
    /// UUIDs of mechanically owned objects (`ticad:mechanical_owner`), see [`crate::mech_owner`].
    pub mechanical_owner: std::collections::BTreeSet<String>,
    /// The 3D model paths of the footprints read from a file, keyed by footprint uuid, one per
    /// `(model ...)` node in order (REQ_BRD_192).
    pub model_paths: std::collections::BTreeMap<String, Vec<String>>,
    /// Offset, rotation, scale, opacity and visibility of those models (REQ_LIB_115), in the
    /// same order; see [`crate::model_pose`].
    pub model_poses: std::collections::BTreeMap<String, Vec<crate::model_pose::ModelPose>>,
    pub variants: Store<crate::variant::Variant>,
    pub groups: Store<crate::group::Group>,
    pub generated: Store<crate::group::Generated>,
    pub fab_notes: Store<crate::fab::FabNote>,
    /// Board fabrication parameters (see [`crate::fab::FabParams`]).
    pub fab: crate::fab::FabParams,
    /// Board regions (REQ_BRD_023), each with its own stack.
    pub regions: Store<crate::region::BoardRegion>,
    /// Bend lines in flex regions (REQ_BRD_024); see [`crate::region`].
    pub bend_lines: Vec<crate::region::BendLine>,
    pub texts: Store<crate::annot::TextItem>,
    pub dimensions: Store<crate::annot::Dimension>,
    /// Default text and arrow styles for new dimensions (T1.118); a design setting.
    pub dim_defaults: crate::annot::DimStyle,
    /// Predefined track widths, via sizes and differential-pair dimensions (REQ_BRD_072).
    pub sizes: crate::defaults::PredefinedSizes,
    /// Per-layer-class defaults for new text and graphics (REQ_BRD_073).
    pub text_graphic_defaults: crate::defaults::TextGraphicDefaults,
    /// Default properties applied to every new copper zone (REQ_BRD_079).
    pub zone_defaults: crate::defaults::ZoneDefaults,
    /// Automatic refill of affected zones after edits (REQ_RTE_143); off by default.
    pub auto_refill: bool,
    /// Teardrops are not updated when routing changes (REQ_RTE_100); updating is the default.
    pub teardrop_update_off: bool,
    /// Per-zone fill mode and hatch parameters (REQ_BRD_079), keyed by zone uuid.
    pub zone_fill_styles: std::collections::BTreeMap<String, crate::defaults::ZoneFillStyle>,
    /// Per-zone degassing parameters (REQ_RTE_149), keyed by zone uuid.
    pub zone_degassing: std::collections::BTreeMap<String, crate::defaults::ZoneDegassing>,
    /// Leaders: an arrow to a board object with callout text (REQ_BRD_226, REQ_OUT_111).
    pub leaders: Store<crate::annot::Leader>,
    /// Wire bonds: chip-on-board connections from die pads to bond fingers (REQ_RUL_220).
    pub wire_bonds: Store<crate::wire_bond::WireBond>,
    pub tables: Store<crate::annot::Table>,
    pub barcodes: Store<crate::annot::Barcode>,
    /// Title, revision, date and user project variables for text (REQ_BRD_080).
    pub vars: crate::annot::vars::BoardVars,
    /// Project revision identifier and history, from `.kicad_pro` (REQ_OUT_175).
    pub project_revision: ticad_project::RevisionInfo,
    /// Layer stack; the board thickness is derived from it ([`Board::thickness`]).
    pub stack: crate::stack::LayerStack,
    pub rules: std::sync::Arc<Rules>,
    /// Contents of the sibling `.kicad_dru` (custom design rules), if any.
    pub custom_rules: String,
    /// Differential pairs the user defined (REQ_RUL_035), stored with the design; inferred
    /// pairs are not stored (see `diffpair::all_pairs`).
    pub diff_pairs: Vec<crate::diffpair::DiffPair>,
    /// Pin pairs the user defined (REQ_RUL_039, REQ_RTE_075), stored with the design.
    pub pin_pairs: Vec<crate::pinpair::PinPair>,
    /// Named rule sets and their assignments (REQ_RUL_010) as JSON text; see `rule_sets`.
    pub rule_sets: String,
    /// Per-check and per-rule online/batch DRC enables (REQ_RUL_013) as JSON text; see `drc_config`.
    pub drc_config: String,
    /// Simulation setup records (ARCH_SIG_005) as JSON text; see `sim_setup`.
    pub sim_setup: String,
    /// Schematic-originated rule names (REQ_RUL_025, REQ_RUL_026) as JSON text; see `rule_origins`.
    pub schematic_rule_origins: String,
    /// Net groups, matched groups and group rules the user defined (REQ_RUL_038, REQ_RTE_069).
    pub net_groups: crate::netgroup::NetGroups,
    /// Netlist/object locks by item UUID (for item kinds without a dedicated `locked` field,
    /// kept in sync with `Track::locked`, `Via::locked`, and `Footprint::locked`).
    pub locks: std::collections::BTreeSet<String>,
    /// Logged pin and gate swaps for schematic back-annotation (REQ_LIB_160).
    pub swap_log: Vec<crate::swap_log::SwapLogEntry>,
    /// DRC waivers (REQ_RUL_158, REQ_RUL_159, REQ_RUL_160) as JSON text; see `waivers`.
    pub waivers: String,
    /// Per-net class membership and effective values, built once per state of the rules and
    /// net list (see `netclass::NetTable`).
    pub(crate) netclass_table: crate::netclass::TableCache,
}

impl Board {
    /// Every rule area: the zones flagged with `keepout`, keep-ins included, board zones first
    /// and then those of the footprints in board coordinates.
    pub fn areas(&self) -> Vec<RuleArea> {
        let mut v: Vec<RuleArea> = self.zones.iter().filter_map(RuleArea::from_zone).collect();
        for a in v.iter_mut() {
            a.room = self.rooms.get(&a.uuid).cloned();
        }
        v.extend(self.footprint_zones().iter().filter_map(RuleArea::from_zone));
        v
    }

    /// Every rule area; see [`Board::areas`].
    pub fn rule_areas(&self) -> Vec<RuleArea> {
        self.areas()
    }

    /// The zones of all footprints in board coordinates. They are stored in each footprint's
    /// own frame, so they are derived here and never stored twice.
    pub fn footprint_zones(&self) -> Vec<Zone> {
        self.footprints.iter().flat_map(|f| f.zones.iter().map(|z| f.zone_on_board(z))).collect()
    }

    /// The board as the zone filler and the keep-out index see it: the footprint keep-outs are
    /// appended to the board zones (as zones with their board-frame outlines). Borrowed when
    /// no footprint has a keep-out, so the common case copies nothing.
    /// Follow-up: only the filler and the resolver see footprint keep-outs through this view. The
    /// router's keep-out check (ticad-route `lib.rs`) and the scene renderer (ticad-render
    /// `scene.rs`) still read `Board::zones` alone and should move to `Board::areas()` or this view.
    pub fn with_footprint_keepouts(&self) -> std::borrow::Cow<'_, Board> {
        let extra: Vec<Zone> = self.footprint_zones().into_iter().filter(|z| z.keepout.is_some()).collect();
        if extra.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut b = self.clone();
        for z in extra {
            b.zones.push(z);
        }
        std::borrow::Cow::Owned(b)
    }

    pub fn new() -> Board {
        let mut b = Board::default();
        std::sync::Arc::make_mut(&mut b.nets).push(String::new());
        std::sync::Arc::make_mut(&mut b.net_index).insert(String::new(), NetId::NONE);
        b
    }

    /// Drop the net names from index `len` on, undoing the interning of those names (the net
    /// table is as it was when it had `len` entries).
    pub fn truncate_nets(&mut self, len: usize) {
        if len >= self.nets.len() {
            return;
        }
        let nets = std::sync::Arc::make_mut(&mut self.nets);
        let net_index = std::sync::Arc::make_mut(&mut self.net_index);
        for name in nets.drain(len..) {
            net_index.remove(&name);
        }
    }

    pub fn intern_net(&mut self, name: &str) -> NetId {
        if let Some(&id) = self.net_index.get(name) {
            return id;
        }
        let id = NetId(self.nets.len() as u32);
        std::sync::Arc::make_mut(&mut self.nets).push(name.to_owned());
        std::sync::Arc::make_mut(&mut self.net_index).insert(name.to_owned(), id);
        id
    }

    pub fn net_name(&self, n: NetId) -> &str {
        self.nets.get(n.0 as usize).map_or("", |s| s.as_str())
    }

    pub fn net(&self, name: &str) -> Option<NetId> {
        self.net_index.get(name).copied()
    }

    pub fn copper_layers(&self) -> LayerSet {
        let mut s = LayerSet::EMPTY;
        for l in &self.layers {
            if l.id.is_copper() {
                s.insert(l.id);
            }
        }
        s
    }

    /// Copper layers in physical stack order (F.Cu, In1.., B.Cu).
    pub fn copper_stack(&self) -> Vec<LayerId> {
        let mut v: Vec<LayerId> = self.copper_layers().iter().filter(|l| *l != LayerId::B_CU).collect();
        v.sort_by_key(|l| if *l == LayerId::F_CU { 0 } else { l.0 });
        if self.copper_layers().contains(LayerId::B_CU) {
            v.push(LayerId::B_CU);
        }
        v
    }

    /// Copper layers the auto-router uses by default: every layer except those typed `power`
    /// in the stackup (planes). If that leaves none, all of them.
    pub fn routing_layers(&self) -> Vec<LayerId> {
        let stack = self.copper_stack();
        let v: Vec<LayerId> = stack.iter().copied().filter(|l| !self.layers.iter().any(|d| d.id == *l && d.kind == "power")).collect();
        if v.is_empty() {
            stack
        } else {
            v
        }
    }

    /// The footprint with this reference designator (O(1) through the reference index).
    pub fn footprint(&self, reference: &str) -> Option<&Footprint> {
        self.footprints.by_key(reference).and_then(|id| self.footprints.get(id))
    }

    /// Look up "U3.7" -> (footprint index, pad index).
    /// A pad by "REF.NUMBER", or "REF.NUMBER/K" for the K-th (1-based) of several pads that
    /// share a number. Without /K, the first.
    pub fn find_pad(&self, spec: &str) -> Option<(usize, usize)> {
        let (base, k) = match spec.rsplit_once('/') {
            Some((b, k)) if k.parse::<usize>().is_ok_and(|k| k >= 1) => (b, k.parse::<usize>().unwrap()),
            _ => (spec, 1),
        };
        self.find_pads(base).into_iter().nth(k - 1)
    }

    /// Every pad numbered as in "REF.NUMBER" (several when a footprint repeats a number).
    pub fn find_pads(&self, spec: &str) -> Vec<(usize, usize)> {
        let Some((r, n)) = spec.rsplit_once('.') else { return Vec::new() };
        let Some(id) = self.footprints.by_key(r) else { return Vec::new() };
        let Some(fi) = self.footprints.position_of(id) else { return Vec::new() };
        let Some(f) = self.footprints.get(id) else { return Vec::new() };
        f.pads.iter().enumerate().filter(|(_, p)| p.number == n).map(|(pi, _)| (fi, pi)).collect()
    }

    /// Total pad-to-die length of the pads on `net` (zero when none has one). Net length used in
    /// matching adds this to the routed length.
    pub fn net_pad_to_die(&self, net: NetId) -> Nm {
        self.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.net == net).filter_map(|p| p.pad_to_die).sum()
    }

    /// Board outline bounding box (Edge.Cuts), or the bbox of everything if there is no outline.
    pub fn bbox(&self) -> Rect {
        let mut r = Rect::EMPTY;
        for g in self.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            r = r.union(&crate::geom::graphic_bbox(g));
        }
        if r.is_empty() {
            r = self.items_bbox();
        }
        r
    }

    pub fn items_bbox(&self) -> Rect {
        let mut r = Rect::EMPTY;
        for t in &self.tracks {
            r = r.union(&crate::geom::track_bbox(t));
        }
        for v in &self.vias {
            r = r.union(&Rect::from_points(v.pos, v.pos).inflate(v.size / 2));
        }
        for f in &self.footprints {
            for p in &f.pads {
                r = r.union(&crate::geom::pad_bbox(p));
            }
        }
        for g in &self.graphics {
            r = r.union(&crate::geom::graphic_bbox(g));
        }
        for t in &self.texts {
            for p in crate::annot::vars::resolved_text(self, None, t).layout(Point::ZERO, 0.0).bbox {
                r.add_point(p);
            }
        }
        r
    }

    /// Netclass applying to a net: the highest-priority class it belongs to (falls back to
    /// the Default class / board rules). See `netclass::classes_of` for all memberships.
    pub fn netclass_for(&self, net: NetId) -> Option<&NetClass> {
        crate::netclass::best_class(self, net).map(|i| &self.rules.netclasses()[i])
    }

    /// The net's effective class parameters (per-parameter fall-through across its classes).
    /// Every consumer of class values goes through this, never through `netclass_for`.
    pub fn net_params(&self, net: NetId) -> Option<crate::netclass::Effective<'_>> {
        crate::netclass::effective(self, net)
    }

    pub fn net_clearance(&self, net: NetId) -> Nm {
        self.net_params(net).map_or(self.rules.clearance, |c| c.clearance)
    }
    /// Are two nets the members of one differential pair?
    /// Explicit pairs (user definitions) decide first; otherwise the suffix inference decides.
    pub fn is_coupled_pair(&self, a: NetId, b: NetId) -> bool {
        if a.is_none() || b.is_none() {
            return false;
        }
        let (na, nb) = (self.net_name(a), self.net_name(b));
        match (crate::diffpair::explicit_pair(self, na), crate::diffpair::explicit_pair(self, nb)) {
            (Some(p), _) => p.other(na) == Some(nb),
            (None, Some(_)) => false,
            (None, None) => dp_complement(na).as_deref() == Some(nb),
        }
    }

    pub fn net_track_width(&self, net: NetId) -> Nm {
        self.net_params(net).map_or(self.rules.track_width, |c| c.track_width)
    }
}

/// Minimal glob: `*` and `?`.
pub fn glob_match(pat: &str, s: &str) -> bool {
    fn rec(p: &[u8], s: &[u8]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => rec(&p[1..], s) || (!s.is_empty() && rec(p, &s[1..])),
            (Some(b'?'), Some(_)) => rec(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a == b => rec(&p[1..], &s[1..]),
            _ => false,
        }
    }
    rec(pat.as_bytes(), s.as_bytes())
}

#[cfg(test)]
mod dp_tests {
    use super::dp_complement;
    #[test]
    fn dp_suffix() {
        assert_eq!(dp_complement("/USB_C.D_P").as_deref(), Some("/USB_C.D_N"));
        assert_eq!(dp_complement("/HDMI_P0.D2_N").as_deref(), Some("/HDMI_P0.D2_P"));
        assert_eq!(dp_complement("PCIE_TX_P_1").as_deref(), Some("PCIE_TX_N_1"));
        assert_eq!(dp_complement("D+").as_deref(), Some("D-"));
        assert_eq!(dp_complement("GND"), None);
    }
}
