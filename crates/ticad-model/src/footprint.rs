//! Footprints.

use std::collections::BTreeMap;

use crate::board::{Graphic, GraphicGeom, Pad, Shape, Zone, ZoneConnection};
use crate::ext::{self, ExtError, Value};
use crate::geom::arc_points;
use crate::layer::LayerId;
use crate::units::{Nm, Point};
use ticad_sexpr::Sexpr;

/// Extension property (footprint node) holding the component heights.
pub const HEIGHTS_KEY: &str = "heights";
/// Extension property (footprint node) holding the embedded component orientation (`up` or `down`).
pub const EMBED_KEY: &str = "embed";
/// The hidden property that holds the revision of the library item a footprint came from. Unlike
/// other `ticad:` properties it is read as a field (see `Footprint::revision`), not an extension value.
pub const REVISION_PROP: &str = "ticad:revision";
/// Extension property (footprint node) holding the primitive 3D bodies (see `body3d`), without the
/// prefix and with it. Like `REVISION_PROP` it is read as a field, so it goes where the footprint does.
pub const BODIES_KEY: &str = "bodies";
pub const BODIES_PROP: &str = "ticad:bodies";

/// Whether a field holds ticad's own data rather than being a user property.
pub fn is_data_field(name: &str) -> bool {
    name == REVISION_PROP || name == BODIES_PROP
}
/// Extension property (board node) holding recorded library text poses per footprint UUID.
pub const LIB_TEXTS_KEY: &str = "lib_texts";
/// Extension property (board node) holding UUIDs of footprints never moved since being added.
pub const NEVER_MOVED_KEY: &str = "never_moved";
/// Sampling error for arcs in an outline, in nm (1 um).
const OUTLINE_ERR: f64 = 1_000.0;

/// A closed outline in absolute board coordinates: one or more rings, each a list of vertices
/// with the closing edge implied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Polygon {
    pub rings: Vec<Vec<Point>>,
}

/// A minimum and a maximum component height, in nm above the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Height {
    pub min: Nm,
    pub max: Nm,
}

/// The heights of a footprint and of its named outline regions. The region names are free text
/// chosen by the user; the model holds no outline geometry for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heights {
    pub footprint: Option<Height>,
    pub regions: BTreeMap<String, Height>,
}

/// Footprint-level overrides (KiCad's footprint `clearance`, `zone_connect`, `solder_mask_margin`
/// and `solder_paste_margin`). They apply to every pad of the footprint unless the pad sets its
/// own value; see `Pad::effective`. Kept here, not copied onto the pads at load.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FootprintOverrides {
    pub clearance: Option<Nm>,
    pub mask_margin: Option<Nm>,
    pub paste_margin: Option<Nm>,
    pub zone_connect: Option<ZoneConnection>,
}

/// Text style of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldStyle {
    pub thickness: Nm,
    pub bold: bool,
    pub italic: bool,
    pub mirror: bool,
    /// Justification words as written, e.g. "left bottom".
    pub justify: String,
    /// Rotation in degrees (absolute board angle).
    pub angle: f64,
    /// Outline font face name (`(font (face "..."))`); `None` for the stroke font.
    pub face: Option<String>,
}

impl Default for FieldStyle {
    fn default() -> Self {
        FieldStyle {
            thickness: 150_000,
            bold: false,
            italic: false,
            mirror: false,
            justify: String::new(),
            angle: 0.0,
            face: None,
        }
    }
}

/// A footprint field (`(property "Name" "text" ...)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub text: String,
    pub layer: LayerId,
    /// Offset from the footprint origin, in the footprint's own frame.
    pub position: Point,
    /// Text height and width.
    pub size: (Nm, Nm),
    pub style: FieldStyle,
    pub visible: bool,
}

impl Field {
    /// A new hidden user field on F.Fab.
    pub fn user(name: &str, text: &str) -> Field {
        Field {
            name: name.to_owned(),
            text: text.to_owned(),
            layer: LayerId::F_FAB,
            position: Point::default(),
            size: (1_000_000, 1_000_000),
            style: FieldStyle::default(),
            visible: false,
        }
    }
    /// Reference and Value are the two fixed fields. Matched by exact name, like the reader and
    /// `field()`; `prop()` is case-insensitive. A footprint whose reference comes only from a
    /// legacy `fp_text reference` has no Reference field, so its `reference` is not written by
    /// the field save path (follow-up).
    pub fn is_fixed(&self) -> bool {
        self.name == "Reference" || self.name == "Value"
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    pub lib_id: String,
    pub reference: String,
    pub value: String,
    pub pos: Point,
    pub angle: f64,
    /// F.Cu or B.Cu.
    pub layer: LayerId,
    pub locked: bool,
    pub pads: Vec<Pad>,
    pub graphics: Vec<Graphic>,
    /// Barcodes that belong to the footprint (REQ_LIB_050). Their layout is in the footprint's
    /// frame: they follow its position and rotation and resolve its variables.
    pub barcodes: Vec<crate::annot::Barcode>,
    /// Paste ratio and mask/paste switches of every pad, unless a pad sets its own (REQ_BRD_078). The
    /// margins are in `overrides`; `mask_paste.paste_margin` is unused here.
    pub mask_paste: crate::pad::MaskPaste,
    /// Zones and rule areas (`zone` nodes), in the footprint's own frame: they move and rotate
    /// with the footprint. Board coordinates come from [`Footprint::zone_on_board`].
    pub zones: Vec<Zone>,
    /// Private layers (`private_layers`): their graphics stay in the model and the file but are
    /// not part of the board's scene, checks or outputs; see `board_graphics`.
    pub private_layers: Vec<LayerId>,
    /// Net-tie pad groups (`net_tie_pad_groups`): copper graphics may join these pads' nets.
    pub net_tie_groups: Vec<Vec<String>>,
    /// Jumper pad groups (`ticad:jumper_groups`, see `read_jumper`): the pads of a group are
    /// connected inside the part; connectivity joins the members that share a net (T1.117).
    pub jumper_groups: Vec<Vec<String>>,
    /// Footprint attributes (`(attr smd exclude_from_pos_files dnp ...)`).
    pub attrs: Attrs,
    /// Free-text description (`descr`, or the `Description` property).
    pub description: String,
    /// Keywords (`tags`), space separated as KiCad stores them.
    pub keywords: String,
    /// Datasheet link (the `Datasheet` property).
    pub datasheet: String,
    /// Every `(property ...)` node in file order: Reference, Value and user fields. The text of
    /// Reference and Value lives in `reference` and `value` (which win on save); these entries
    /// carry their layer, position, size, style and visibility.
    pub fields: Vec<Field>,
    /// Component classes the footprint belongs to (`component_class` nodes, KiCad 9 and later);
    /// design-rule scopes select them with `A.ComponentClass` (REQ_LIB_055, REQ_RUL_032).
    pub component_class: Vec<String>,
    /// Component heights (`ticad:heights` extension property), see `read_heights`.
    pub heights: Heights,
    /// Embedded component orientation (`ticad:embed` extension property), see `read_embed`.
    pub embed_orientation: Option<EmbedOrientation>,
    /// Footprint-level clearance, mask, paste and zone connection overrides (REQ_LIB_053).
    pub overrides: FootprintOverrides,
    /// Hierarchical sheet path the footprint belongs to, as KiCad 8 and later write it in the
    /// `(sheetname "/Ch1/")` token (full path, slashes included). Empty when the file has no
    /// such token; see [`Footprint::sheet_path`] for the path with the old-file fallback.
    pub sheet_path: String,
    /// Persistent unique-identifier path to this footprint's schematic symbol (KiCad's `(path ...)`).
    pub symbol_path: String,
    pub uuid: String,
}

/// Orientation of an embedded component inside an internal-layer cavity (REQ_BRD_046).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedOrientation {
    Up,
    Down,
}

impl EmbedOrientation {
    pub fn as_str(self) -> &'static str {
        match self {
            EmbedOrientation::Up => "up",
            EmbedOrientation::Down => "down",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }
}

impl Footprint {
    /// Embedded component orientation when placed inside an internal-layer cavity.
    pub fn embed_orientation(&self) -> Option<EmbedOrientation> {
        self.embed_orientation
    }

    /// Set or clear the embedded component orientation.
    pub fn set_embed_orientation(&mut self, orientation: Option<EmbedOrientation>) {
        self.embed_orientation = orientation;
    }
    /// The courtyard outline on `side` (`F_CRTYD` or `B_CRTYD`): the courtyard graphics on that
    /// layer joined into closed rings. Rectangles, circles and polygons are rings already;
    /// segments and arcs are chained by their end points, arcs sampled to 1 um. None when there
    /// is no closed outline on that side, including when some pieces do not join (see
    /// `courtyard_open`); an open courtyard is never closed silently.
    pub fn courtyard(&self, side: LayerId) -> Option<Polygon> {
        let mut rings = Vec::new();
        let mut pieces: Vec<Vec<Point>> = Vec::new();
        for g in self.graphics.iter().filter(|g| g.layer == side) {
            match &g.geom {
                GraphicGeom::Simple(Shape::Segment { a, b }) => pieces.push(vec![*a, *b]),
                GraphicGeom::Simple(Shape::Arc { start, mid, end }) => pieces.push(arc_points(*start, *mid, *end, OUTLINE_ERR)),
                GraphicGeom::Simple(Shape::Rect { a, b }) => rings.push(vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)]),
                GraphicGeom::Simple(Shape::Circle { center, radius }) => rings.push(circle_ring(*center, *radius)),
                GraphicGeom::Poly(pts) => rings.push(pts.clone()),
                GraphicGeom::Text { .. } => {}
            }
        }
        rings.extend(join_pieces(pieces)?);
        (!rings.is_empty()).then_some(Polygon { rings })
    }

    /// Whether the courtyard on `side` has outline graphics that do not form a closed outline.
    pub fn courtyard_open(&self, side: LayerId) -> bool {
        let outline = self.graphics.iter().any(|g| g.layer == side && !matches!(g.geom, GraphicGeom::Text { .. }));
        outline && self.courtyard(side).is_none()
    }

    pub fn has_attr(&self, a: &str) -> bool {
        self.attrs.has(a)
    }
    /// A board-only footprint (mounting hole, logo, drawing format, outline template) has no
    /// place in the netlist and is kept when a netlist is imported.
    pub fn is_board_only(&self) -> bool {
        self.attrs.board_only
    }
    /// Whether the layer is one of this footprint's private layers.
    pub fn is_private(&self, l: LayerId) -> bool {
        self.private_layers.contains(&l)
    }
    /// A zone of this footprint in board coordinates. The outline and the fills are transformed
    /// by the footprint's position and rotation; uuid, layers and flags are kept.
    pub fn zone_on_board(&self, z: &Zone) -> Zone {
        let xf = |p: Point| p.rotated(self.angle) + self.pos;
        let mut out = z.clone();
        out.outline = z.outline.iter().map(|r| r.iter().map(|&p| xf(p)).collect()).collect();
        out.fills = std::sync::Arc::new(z.fills.iter().map(|(l, r)| (*l, r.iter().map(|&p| xf(p)).collect())).collect());
        out
    }
    /// The graphics that belong to the board (scene, checks, outputs), each with its index in
    /// `graphics` (the index an `ItemRef` refers to). The one place private layers are excluded.
    pub fn board_graphics(&self) -> impl Iterator<Item = (usize, &Graphic)> {
        self.graphics.iter().enumerate().filter(|(_, g)| !self.is_private(g.layer))
    }
    /// The hierarchical sheet path, `/Ch1/`. The `sheetname` token holds it whole in KiCad 8 and
    /// later and is used as is. Older files have only a `Sheetname` property with the instance
    /// name, so the path is `/` + the property + `/`. None when neither is present.
    pub fn sheet_path(&self) -> Option<String> {
        if !self.sheet_path.is_empty() {
            return Some(self.sheet_path.clone());
        }
        self.prop("Sheetname").filter(|n| !n.is_empty()).map(|n| format!("/{n}/"))
    }
    /// The revision of the library item this footprint was placed from, when the library supplied
    /// one (T3.087). Kept in the hidden `ticad:revision` property so that it survives a save.
    pub fn revision(&self) -> Option<&str> {
        self.field(REVISION_PROP).map(|f| f.text.as_str()).filter(|t| !t.is_empty())
    }
    /// Record (or, with None, remove) the library revision. Only `stamp_identity` should call this.
    pub fn set_revision(&mut self, revision: Option<&str>) {
        match (revision, self.field_mut(REVISION_PROP)) {
            (Some(r), Some(f)) => f.text = r.to_owned(),
            (Some(r), None) => self.fields.push(Field::user(REVISION_PROP, r)),
            (None, _) => self.fields.retain(|f| f.name != REVISION_PROP),
        }
    }
    /// A user property by name (case-insensitive); Reference and Value are not user properties.
    pub fn prop(&self, name: &str) -> Option<&str> {
        self.user_fields().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.text.as_str())
    }
    /// The user-defined fields, in file order. The component's own records (a parameter's type
    /// and the alternate parts, see `component`) are saved separately and are not user fields, so
    /// outputs and `prop()` never list them.
    pub fn user_fields(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| !f.is_fixed() && !is_data_field(&f.name) && !crate::component::is_record_name(&f.name))
    }
    /// Set a user property's text, adding a hidden field if it does not exist. The library
    /// revision and the primitive 3D bodies are not user properties: this is a no-op for them.
    pub fn set_prop(&mut self, name: &str, text: &str) {
        if name.eq_ignore_ascii_case(REVISION_PROP) || name.eq_ignore_ascii_case(BODIES_PROP) {
            return;
        }
        match self.fields.iter_mut().find(|f| !f.is_fixed() && f.name.eq_ignore_ascii_case(name)) {
            Some(f) => f.text = text.to_owned(),
            None => self.fields.push(Field::user(name, text)),
        }
    }
    /// Remove a user property by name (case-insensitive); returns `true` if one was removed.
    pub fn remove_prop(&mut self, name: &str) -> bool {
        let len = self.fields.len();
        self.fields.retain(|f| {
            f.is_fixed()
                || is_data_field(&f.name)
                || crate::component::is_record_name(&f.name)
                || !f.name.eq_ignore_ascii_case(name)
        });
        self.fields.len() != len
    }
    /// The persistent unique-identifier path to this footprint's schematic symbol (KiCad's `(path ...)`).
    pub fn symbol_path(&self) -> &str {
        &self.symbol_path
    }
    /// Store the persistent unique-identifier path to this footprint's schematic symbol.
    pub fn set_symbol_path(&mut self, path: &str) {
        self.symbol_path = path.to_owned();
    }
    /// The field with this exact name (Reference, Value or a user field).
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
    pub fn field_mut(&mut self, name: &str) -> Option<&mut Field> {
        self.fields.iter_mut().find(|f| f.name == name)
    }
    /// The fields as they are saved: Reference and Value text taken from `reference`, `value`.
    pub fn fields_for_save(&self) -> Vec<Field> {
        let mut v = self.fields.clone();
        for f in &mut v {
            match f.name.as_str() {
                "Reference" => f.text = self.reference.clone(),
                "Value" => f.text = self.value.clone(),
                _ => {}
            }
        }
        v
    }
}

/// How a footprint is mounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MountType {
    Smd,
    ThroughHole,
    /// Neither (mechanical, graphical).
    #[default]
    Other,
}

/// Typed footprint attributes. Words this version does not know are kept in `unknown` (in file
/// order among themselves); saving keeps the whole `(attr ...)` node, so they survive a round trip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    pub mount: MountType,
    pub exclude_from_pos_files: bool,
    pub exclude_from_bom: bool,
    /// Not in the netlist.
    pub board_only: bool,
    pub dnp: bool,
    pub allow_missing_courtyard: bool,
    pub allow_soldermask_bridges: bool,
    pub unknown: Vec<String>,
}

impl Attrs {
    pub fn from_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Attrs {
        let mut a = Attrs::default();
        for w in words {
            match w {
                "smd" => a.mount = MountType::Smd,
                "through_hole" => a.mount = MountType::ThroughHole,
                "exclude_from_pos_files" => a.exclude_from_pos_files = true,
                "exclude_from_bom" => a.exclude_from_bom = true,
                "board_only" => a.board_only = true,
                "dnp" => a.dnp = true,
                "allow_missing_courtyard" => a.allow_missing_courtyard = true,
                "allow_soldermask_bridges" => a.allow_soldermask_bridges = true,
                other => a.unknown.push(other.to_owned()),
            }
        }
        a
    }

    /// The words of an `(attr ...)` node: known words in KiCad's order, then unknown ones.
    /// File order is not kept when known and unknown words are mixed.
    pub fn to_words(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        match self.mount {
            MountType::Smd => v.push("smd".into()),
            MountType::ThroughHole => v.push("through_hole".into()),
            MountType::Other => {}
        }
        for (on, w) in [
            (self.board_only, "board_only"),
            (self.exclude_from_pos_files, "exclude_from_pos_files"),
            (self.exclude_from_bom, "exclude_from_bom"),
            (self.allow_missing_courtyard, "allow_missing_courtyard"),
            (self.allow_soldermask_bridges, "allow_soldermask_bridges"),
            (self.dnp, "dnp"),
        ] {
            if on {
                v.push(w.into());
            }
        }
        v.extend(self.unknown.iter().cloned());
        v
    }

    /// Whether the attribute word is set (known or unknown).
    pub fn has(&self, word: &str) -> bool {
        match word {
            "smd" => self.mount == MountType::Smd,
            "through_hole" => self.mount == MountType::ThroughHole,
            "exclude_from_pos_files" => self.exclude_from_pos_files,
            "exclude_from_bom" => self.exclude_from_bom,
            "board_only" => self.board_only,
            "dnp" => self.dnp,
            "allow_missing_courtyard" => self.allow_missing_courtyard,
            "allow_soldermask_bridges" => self.allow_soldermask_bridges,
            other => self.unknown.iter().any(|x| x == other),
        }
    }
}

/// Circle of `r` around `c` as a ring of 72 vertices.
fn circle_ring(c: Point, r: Nm) -> Vec<Point> {
    (0..72)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / 72.0;
            Point::new(c.x + (r as f64 * t.cos()).round() as Nm, c.y + (r as f64 * t.sin()).round() as Nm)
        })
        .collect()
}

/// Join open pieces end to end into closed rings. None if a piece cannot be closed.
fn join_pieces(mut pieces: Vec<Vec<Point>>) -> Option<Vec<Vec<Point>>> {
    let mut rings = Vec::new();
    while let Some(mut ring) = pieces.pop() {
        loop {
            let start = ring[0];
            if ring.len() > 2 && ring.last() == Some(&start) {
                ring.pop();
                rings.push(ring);
                break;
            }
            let end = *ring.last()?;
            let i = pieces.iter().position(|p| p[0] == end || p[p.len() - 1] == end)?;
            let mut p = pieces.swap_remove(i);
            if p[0] != end {
                p.reverse();
            }
            ring.extend(p.into_iter().skip(1));
        }
    }
    Some(rings)
}

/// KiCad 9 `(jumper_pad_groups ("1" "2") ...)`: each group is a list of pad numbers whose pads are
/// connected inside the part.
pub fn read_jumper_groups(e: &Sexpr) -> Vec<Vec<String>> {
    e.child("jumper_pad_groups")
        .map(|j| j.args().iter().filter_map(|g| g.as_list().map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())).collect())
        .unwrap_or_default()
}

/// The implicit groups of `duplicate_pad_numbers_are_jumpers yes`: each pad number that more than
/// one pad carries is a group of its own (every pad with that number is a member).
pub fn duplicate_number_groups(pads: &[Pad]) -> Vec<Vec<String>> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for p in pads.iter().filter(|p| !p.number.is_empty()) {
        *count.entry(p.number.as_str()).or_default() += 1;
    }
    count.into_iter().filter(|(_, n)| *n > 1).map(|(num, _)| vec![num.to_owned()]).collect()
}

/// Read the `ticad:heights` property of footprint node `e` into `f`.
pub fn read_heights(e: &Sexpr, f: &mut Footprint) {
    let Some(Value::Map(m)) = ext::get_value(e, HEIGHTS_KEY) else {
        f.heights = Heights::default();
        return;
    };
    f.heights = Heights {
        footprint: m.get("footprint").and_then(height_from),
        regions: match m.get("regions") {
            Some(Value::Map(r)) => r.iter().filter_map(|(k, v)| Some((k.clone(), height_from(v)?))).collect(),
            _ => BTreeMap::new(),
        },
    };
}

/// Write the heights of `f` into its footprint node `e`; the property is removed when there are none.
pub fn write_heights(e: &mut Sexpr, f: &Footprint) -> Result<(), ExtError> {
    if f.heights == Heights::default() {
        ext::remove(e, HEIGHTS_KEY);
        return Ok(());
    }
    let mut m = BTreeMap::new();
    if let Some(h) = &f.heights.footprint {
        m.insert("footprint".to_owned(), height_value(h));
    }
    if !f.heights.regions.is_empty() {
        m.insert("regions".to_owned(), Value::Map(f.heights.regions.iter().map(|(k, h)| (k.clone(), height_value(h))).collect()));
    }
    ext::set_value(e, HEIGHTS_KEY, &Value::Map(m))
}

/// Read the `ticad:embed` property of footprint node `e` into `f`.
pub fn read_embed(e: &Sexpr, f: &mut Footprint) {
    f.embed_orientation = ext::get(e, EMBED_KEY).as_deref().and_then(EmbedOrientation::parse);
}

/// Write the embedded orientation of `f` into its footprint node `e`; the property is removed when unset.
pub fn write_embed(e: &mut Sexpr, f: &Footprint) -> Result<(), ExtError> {
    match f.embed_orientation {
        Some(o) => ext::set(e, EMBED_KEY, o.as_str()),
        None => {
            ext::remove(e, EMBED_KEY);
            Ok(())
        }
    }
}

/// The footprint-level override nodes, in KiCad's spelling.
const OVERRIDE_HEADS: [&str; 4] = ["clearance", "zone_connect", "solder_mask_margin", "solder_paste_margin"];

/// Read the footprint-level overrides from a footprint node.
pub fn read_overrides(e: &Sexpr) -> FootprintOverrides {
    let mm = |head: &str| e.child(head).and_then(|c| c.arg(0)).and_then(|a| a.as_f64()).map(|x| (x * 1_000_000.0).round() as Nm);
    FootprintOverrides {
        clearance: mm("clearance"),
        mask_margin: mm("solder_mask_margin"),
        paste_margin: mm("solder_paste_margin"),
        zone_connect: e.child("zone_connect").and_then(|z| z.arg(0)).and_then(|a| a.as_str()).and_then(|t| t.parse().ok()).map(ZoneConnection::from_pad_code),
    }
}

/// Write the footprint-level overrides into a footprint node, replacing the loaded ones. The new
/// nodes go before the first pad, as KiCad writes them; an unset override writes nothing.
pub fn write_overrides(e: &mut Sexpr, f: &Footprint) {
    let Some(v) = e.as_list_mut() else { return };
    v.retain(|c| !c.head().is_some_and(|h| OVERRIDE_HEADS.contains(&h)));
    let o = &f.overrides;
    let length = |head: &str, x: Option<Nm>| x.map(|x| Sexpr::list(vec![Sexpr::atom(head), Sexpr::atom(crate::units::fmt_mm(x))]));
    let mut new: Vec<Sexpr> = Vec::new();
    new.extend(length("clearance", o.clearance));
    new.extend(o.zone_connect.map(|z| Sexpr::list(vec![Sexpr::atom("zone_connect"), Sexpr::atom(zone_connect_code(z).to_string())])));
    new.extend(length("solder_mask_margin", o.mask_margin));
    new.extend(length("solder_paste_margin", o.paste_margin));
    let at = (1..v.len()).find(|&i| v[i].is("pad")).unwrap_or(v.len());
    v.splice(at..at, new);
}

/// KiCad's pad `(zone_connect N)` code of a connection (the inverse of `ZoneConnection::from_pad_code`).
fn zone_connect_code(z: ZoneConnection) -> u8 {
    match z {
        ZoneConnection::None => 0,
        ZoneConnection::Thermal => 1,
        ZoneConnection::Full => 2,
        ZoneConnection::ThtThermal => 3,
    }
}

fn height_value(h: &Height) -> Value {
    Value::List(vec![Value::Length(h.min), Value::Length(h.max)])
}

fn height_from(v: &Value) -> Option<Height> {
    match v {
        Value::List(x) => match x.as_slice() {
            [Value::Length(min), Value::Length(max)] => Some(Height { min: *min, max: *max }),
            _ => None,
        },
        _ => None,
    }
}

/// Recorded library pose of a footprint's `Reference` or `Value` field (`ticad:lib_texts`).
#[derive(Clone, Debug, PartialEq)]
pub struct LibTextPose {
    pub layer: LayerId,
    pub position: Point,
    pub size: (Nm, Nm),
    pub style: FieldStyle,
    pub visible: bool,
}

impl LibTextPose {
    /// Snapshot a fixed [`Field`] into a [`LibTextPose`].
    pub fn from_field(f: &Field) -> Self {
        Self {
            layer: f.layer,
            position: f.position,
            size: f.size,
            style: f.style.clone(),
            visible: f.visible,
        }
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("layer".to_owned(), Value::Str(self.layer.name().to_owned()));
        m.insert(
            "pos".to_owned(),
            Value::List(vec![Value::Length(self.position.x), Value::Length(self.position.y)]),
        );
        m.insert(
            "size".to_owned(),
            Value::List(vec![Value::Length(self.size.0), Value::Length(self.size.1)]),
        );
        m.insert("thickness".to_owned(), Value::Length(self.style.thickness));
        m.insert("bold".to_owned(), Value::Bool(self.style.bold));
        m.insert("italic".to_owned(), Value::Bool(self.style.italic));
        m.insert("mirror".to_owned(), Value::Bool(self.style.mirror));
        m.insert("justify".to_owned(), Value::Str(self.style.justify.clone()));
        m.insert("angle".to_owned(), Value::Str(format!("{}", self.style.angle)));
        if let Some(face) = &self.style.face {
            m.insert("face".to_owned(), Value::Str(face.clone()));
        }
        m.insert("visible".to_owned(), Value::Bool(self.visible));
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let layer = match m.get("layer") {
            Some(Value::Str(s)) => LayerId::from_name(s)?,
            _ => return None,
        };
        let position = match m.get("pos") {
            Some(Value::List(p)) => match p.as_slice() {
                [Value::Length(x), Value::Length(y)] => Point::new(*x, *y),
                _ => return None,
            },
            _ => return None,
        };
        let size = match m.get("size") {
            Some(Value::List(s)) => match s.as_slice() {
                [Value::Length(h), Value::Length(w)] => (*h, *w),
                _ => return None,
            },
            _ => return None,
        };
        let thickness = match m.get("thickness") {
            Some(Value::Length(t)) => *t,
            _ => return None,
        };
        let bool_at = |k: &str| matches!(m.get(k), Some(Value::Bool(true)));
        let justify = match m.get("justify") {
            Some(Value::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let angle = match m.get("angle") {
            Some(Value::Str(s)) => s.parse::<f64>().ok()?,
            _ => 0.0,
        };
        let face = match m.get("face") {
            Some(Value::Str(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        let visible = match m.get("visible") {
            Some(Value::Bool(b)) => *b,
            _ => true,
        };
        Some(Self {
            layer,
            position,
            size,
            style: FieldStyle {
                thickness,
                bold: bool_at("bold"),
                italic: bool_at("italic"),
                mirror: bool_at("mirror"),
                justify,
                angle,
                face,
            },
            visible,
        })
    }
}

/// Recorded library poses for a footprint's fixed fields (`Reference` and `Value`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibTextDefaults {
    pub reference: Option<LibTextPose>,
    pub value: Option<LibTextPose>,
}

impl LibTextDefaults {
    pub fn is_empty(&self) -> bool {
        self.reference.is_none() && self.value.is_none()
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        if let Some(r) = &self.reference {
            m.insert("reference".to_owned(), r.to_value());
        }
        if let Some(v) = &self.value {
            m.insert("value".to_owned(), v.to_value());
        }
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let out = Self {
            reference: m.get("reference").and_then(LibTextPose::from_value),
            value: m.get("value").and_then(LibTextPose::from_value),
        };
        (!out.is_empty()).then_some(out)
    }
}

/// Read `ticad:lib_texts` from `root` into `b.lib_texts`.
pub fn read_lib_texts(b: &mut crate::board::Board, root: &Sexpr) {
    b.lib_texts.clear();
    let Some(Value::Map(m)) = ext::get_value(root, LIB_TEXTS_KEY) else {
        return;
    };
    for (uuid, val) in m {
        if let Some(d) = LibTextDefaults::from_value(&val) {
            b.lib_texts.insert(uuid, d);
        }
    }
}

/// Write `b.lib_texts` to `root` as `ticad:lib_texts` (or remove it when empty).
pub fn write_lib_texts(b: &crate::board::Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut m = BTreeMap::new();
    for (uuid, d) in &b.lib_texts {
        if !d.is_empty() && b.footprints.iter().any(|f| f.uuid == *uuid) {
            m.insert(uuid.clone(), d.to_value());
        }
    }
    if m.is_empty() {
        ext::remove(root, LIB_TEXTS_KEY);
        return Ok(());
    }
    ext::set_value(root, LIB_TEXTS_KEY, &Value::Map(m))
}

/// True if `b.lib_texts` differs from `a.lib_texts`.
pub fn lib_texts_changed(a: &crate::board::Board, b: &crate::board::Board) -> bool {
    a.lib_texts != b.lib_texts
}

/// The path of every `(model ...)` node of a footprint node, in order (empty when a node has none).
pub fn model_paths_of(footprint: &Sexpr) -> Vec<String> {
    footprint.children("model").map(|m| m.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned()).collect()
}

/// Set the paths of the footprint node's `(model ...)` nodes, in order. Everything else in them,
/// and a node whose path is the same, is left as it was.
pub fn write_model_paths(footprint: &mut Sexpr, paths: &[String]) {
    let Some(list) = footprint.as_list_mut() else { return };
    for (node, path) in list.iter_mut().filter(|c| c.is("model")).zip(paths) {
        if node.arg(0).and_then(|a| a.as_str()) != Some(path.as_str())
            && let Some(parts) = node.as_list_mut()
            && parts.len() > 1
        {
            parts[1] = Sexpr::Str(path.clone());
        }
    }
}

/// Read the model paths and poses of the board's footprints into `b.model_paths` and `b.model_poses`.
pub fn read_model_paths(b: &mut crate::board::Board, root: &Sexpr) {
    b.model_paths.clear();
    b.model_poses.clear();
    for node in root.children("footprint") {
        let paths = model_paths_of(node);
        if let Some(uuid) = node.child_str("uuid").filter(|u| !u.is_empty() && !paths.is_empty()) {
            b.model_paths.insert(uuid.to_owned(), paths);
            b.model_poses.insert(uuid.to_owned(), crate::model_pose::poses_of(node));
        }
    }
}

/// Read `ticad:never_moved` from `root` into `b.never_moved`.
pub fn read_never_moved(b: &mut crate::board::Board, root: &Sexpr) {
    b.never_moved.clear();
    let Some(Value::List(items)) = ext::get_value(root, NEVER_MOVED_KEY) else {
        return;
    };
    for v in items {
        if let Value::Str(uuid) = v {
            b.never_moved.insert(uuid);
        }
    }
}

/// Write `b.never_moved` to `root` as `ticad:never_moved` (or remove it when empty).
pub fn write_never_moved(b: &crate::board::Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let list: Vec<Value> = b
        .never_moved
        .iter()
        .filter(|uuid| b.footprints.iter().any(|f| f.uuid == **uuid))
        .cloned()
        .map(Value::Str)
        .collect();
    if list.is_empty() {
        ext::remove(root, NEVER_MOVED_KEY);
        return Ok(());
    }
    ext::set_value(root, NEVER_MOVED_KEY, &Value::List(list))
}

/// True if `b.never_moved` differs from `a.never_moved`.
pub fn never_moved_changed(a: &crate::board::Board, b: &crate::board::Board) -> bool {
    a.never_moved != b.never_moved
}
