//! Comparison of a placed footprint with its library source (T3.098, `ARCH_LIB_005`,
//! `REQ_LIB_108`, `REQ_BRD_183`).
//!
//! This is the one comparison of the two: `lib.compare`, the update preview and the
//! `lib_footprint_mismatch` check all call it. Both footprints are normalised to the origin,
//! unrotated and on the front side; pads are matched by number, other items by layer and
//! geometry. The reference, the value, nets, pin names, the position, rotation and side of the
//! instance and the placement of its field texts are instance data, not differences.
//!
//! Every difference is listed. [`Difference::check`] marks those that also make the footprint a
//! library mismatch, which follows KiCad: it leaves out texts, fields, stroke widths and the
//! clearance, mask, paste and zone connection overrides an instance may set.

use std::collections::HashMap;
use std::fmt;

use ticad_core::ops::{flip_footprint_in_place, flip_local, place_footprint_in_place, FlipAxis};
use ticad_model::footprint::{Footprint, MountType};
use ticad_model::layerdefs::LayerPairs;
use ticad_model::pad::{MaskPaste, SideSetting};
use ticad_model::{
    fmt_mm, Board, Graphic, GraphicGeom, LayerId, LayerSet, Nm, Pad, PadShape, Point, Shape, Zone,
};

/// How far a placed footprint may be from its library source and still be the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// Positions and graphic geometry.
    pub position: Nm,
    /// Sizes of pads, holes, texts and strokes.
    pub size: Nm,
    /// Degrees.
    pub angle: f64,
}

/// Rotating a footprint back rounds its coordinates, and files hold whole nanometres.
const POSITION_TOL_NM: Nm = 10;

impl Default for Tolerance {
    /// KiCad's: positions within 10 nm, sizes exact.
    fn default() -> Self {
        Tolerance { position: POSITION_TOL_NM, size: 0, angle: 0.01 }
    }
}

impl Tolerance {
    /// Positions and sizes within `distance` (positions never tighter than the default).
    pub fn within(distance: Nm) -> Tolerance {
        let distance = distance.max(0);
        Tolerance { position: distance.max(POSITION_TOL_NM), size: distance, ..Tolerance::default() }
    }

    fn near(&self, a: Point, b: Point) -> bool {
        (a.x - b.x).abs() <= self.position && (a.y - b.y).abs() <= self.position
    }

    fn same_size(&self, a: Nm, b: Nm) -> bool {
        (a - b).abs() <= self.size
    }

    fn same_sizes(&self, a: (Nm, Nm), b: (Nm, Nm)) -> bool {
        self.same_size(a.0, b.0) && self.same_size(a.1, b.1)
    }

    /// Whether two angles are equal modulo `period` degrees.
    fn same_angle(&self, a: f64, b: f64, period: f64) -> bool {
        let d = (a - b).rem_euclid(period);
        d <= self.angle || period - d <= self.angle
    }
}

/// What differs, with the values of both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// On the placed footprint and not in the library.
    Added(String),
    /// In the library and not on the placed footprint.
    Removed(String),
    Changed { library: String, board: String },
}

/// One difference between a placed footprint and its library source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// `pad 1`, `line on F.SilkS`, `attributes`, ...
    pub item: String,
    /// The differing property, or `item` when the whole item is added or removed.
    pub property: String,
    pub change: Change,
    /// Whether this makes the footprint a library mismatch for the DRC check.
    pub check: bool,
}

impl Difference {
    /// The difference without its values, as the DRC violation words it.
    pub fn summary(&self) -> String {
        match &self.change {
            Change::Added(_) => format!("{} is not in the library", self.item),
            Change::Removed(_) => format!("{} is missing from the board", self.item),
            Change::Changed { .. } => format!("{} {} differs", self.item, self.property),
        }
    }

    /// The library's and the board's value; empty for the side that lacks the item.
    pub fn values(&self) -> (&str, &str) {
        match &self.change {
            Change::Added(b) => ("", b),
            Change::Removed(l) => (l, ""),
            Change::Changed { library, board } => (library, board),
        }
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.change {
            Change::Changed { library, board } => {
                write!(f, "{}: library {library}, board {board}", self.summary())
            }
            Change::Added(v) | Change::Removed(v) => write!(f, "{}: {v}", self.summary()),
        }
    }
}

/// [`compare_with_pairs`] with the layer pairs a new board has.
pub fn compare(placed: &Footprint, library: &Footprint, tolerance: &Tolerance) -> Vec<Difference> {
    compare_with_pairs(placed, library, &LayerPairs::default(), tolerance)
}

/// Every difference between `placed` and `library`, attributes first, then pads, graphics,
/// texts and zones. `pairs` are the board's front/back layer pairs.
pub fn compare_with_pairs(
    placed: &Footprint,
    library: &Footprint,
    pairs: &LayerPairs,
    tolerance: &Tolerance,
) -> Vec<Difference> {
    let board = normalised(placed, pairs);
    let lib = normalised(library, pairs);
    let mut out = Diffs(Vec::new());
    footprint_properties(&mut out, &board, &lib, tolerance);
    fields(&mut out, &board, &lib);
    pads(&mut out, &board, &lib, tolerance);
    graphics(&mut out, &board, &lib, tolerance);
    texts(&mut out, &board, &lib, tolerance);
    zones(&mut out, &board.zones, &lib.zones, tolerance);
    out.0
}

/// The footprint at the origin, unrotated, on the front.
fn normalised(fp: &Footprint, pairs: &LayerPairs) -> Footprint {
    let mut f = fp.clone();
    place_footprint_in_place(&mut f, Point::ZERO, 0.0);
    if f.layer == LayerId::B_CU {
        flip_footprint_in_place(&mut f, FlipAxis::TopBottom, pairs);
        // Zones are held in the footprint's own frame, which the flip mirrors.
        for z in &mut f.zones {
            let mut layers = LayerSet::EMPTY;
            for l in z.layers.iter() {
                layers.insert(pairs.partner(l));
            }
            z.layers = layers;
            z.outline.iter_mut().flatten().for_each(|p| *p = flip_local(*p));
        }
    }
    f
}

struct Diffs(Vec<Difference>);

impl Diffs {
    fn push(&mut self, item: &str, property: &str, change: Change, check: bool) {
        self.0.push(Difference { item: item.to_owned(), property: property.to_owned(), change, check });
    }

    /// A changed property, unless `same`.
    fn changed(&mut self, item: &str, property: &str, same: bool, check: bool, values: impl FnOnce() -> (String, String)) {
        if !same {
            let (library, board) = values();
            self.push(item, property, Change::Changed { library, board }, check);
        }
    }
}

/// Pairs the items of two lists. Each pass pairs the still unpaired items it accepts, taking for
/// each board item the cheapest library item (the first one of cost 0 found from the same index).
/// Returns the pairs as (board, library) and the unpaired board and library indices.
type Pass<'a> = &'a dyn Fn(usize, usize) -> Option<i128>;

fn pair(board: usize, lib: usize, passes: &[Pass<'_>]) -> (Vec<(usize, usize)>, Vec<usize>, Vec<usize>) {
    let mut board_used = vec![false; board];
    let mut lib_used = vec![false; lib];
    let mut pairs = Vec::new();
    for pass in passes {
        for (i, matched) in board_used.iter_mut().enumerate() {
            if *matched {
                continue;
            }
            let mut best: Option<(i128, usize)> = None;
            for k in 0..lib {
                let j = (i + k) % lib;
                if lib_used[j] {
                    continue;
                }
                if let Some(cost) = pass(i, j)
                    && best.is_none_or(|b| (cost, j) < b)
                {
                    best = Some((cost, j));
                    if cost == 0 {
                        break;
                    }
                }
            }
            if let Some((_, j)) = best {
                *matched = true;
                lib_used[j] = true;
                pairs.push((i, j));
            }
        }
    }
    pairs.sort_unstable();
    let rest = |used: Vec<bool>| used.into_iter().enumerate().filter_map(|(i, u)| (!u).then_some(i)).collect();
    (pairs, rest(board_used), rest(lib_used))
}

fn distance2(a: Point, b: Point) -> i128 {
    let (dx, dy) = (i128::from(a.x) - i128::from(b.x), i128::from(a.y) - i128::from(b.y));
    dx * dx + dy * dy
}

fn mm(v: Nm) -> String {
    fmt_mm(v)
}

/// A position as `(x, y)`, rounded to the position tolerance: differences below it are not listed,
/// and rotating a footprint back leaves a nanometre of rounding.
fn xy(p: Point) -> String {
    let round = |v: Nm| mm((v + v.signum() * POSITION_TOL_NM / 2) / POSITION_TOL_NM * POSITION_TOL_NM);
    format!("({}, {})", round(p.x), round(p.y))
}

fn point(p: Point) -> String {
    format!("{} mm", xy(p))
}

fn length(v: Nm) -> String {
    format!("{} mm", mm(v))
}

fn size(s: (Nm, Nm)) -> String {
    format!("{} x {} mm", mm(s.0), mm(s.1))
}

fn degrees(a: f64) -> String {
    format!("{a} deg")
}

fn quoted(s: &str) -> String {
    format!("\"{s}\"")
}

fn yes_no(v: bool) -> String {
    if v { "yes" } else { "no" }.to_owned()
}

fn optional<T>(v: Option<T>, show: impl Fn(T) -> String) -> String {
    v.map_or_else(|| "none".to_owned(), show)
}

fn layer_list(set: LayerSet) -> String {
    set.iter().map(LayerId::name).collect::<Vec<_>>().join(", ")
}

fn mount(m: MountType) -> &'static str {
    match m {
        MountType::Smd => "smd",
        MountType::ThroughHole => "through_hole",
        MountType::Other => "other",
    }
}

fn sides(s: SideSetting) -> String {
    let side = |v: Option<bool>| v.map_or_else(|| "default".to_owned(), yes_no);
    format!("front {}, back {}", side(s.front), side(s.back))
}

/// The paste ratio and the mask and paste switches, of a pad or of a footprint.
fn mask_paste(out: &mut Diffs, item: &str, board: &MaskPaste, lib: &MaskPaste, t: &Tolerance) {
    let same_margin = match (board.paste_margin, lib.paste_margin) {
        (Some(a), Some(b)) => t.same_size(a, b),
        (a, b) => a == b,
    };
    out.changed(item, "paste margin", same_margin, false, || {
        (optional(lib.paste_margin, length), optional(board.paste_margin, length))
    });
    out.changed(item, "paste margin ratio", board.paste_ratio == lib.paste_ratio, false, || {
        (optional(lib.paste_ratio, |r| r.to_string()), optional(board.paste_ratio, |r| r.to_string()))
    });
    out.changed(item, "mask openings", board.mask_on == lib.mask_on, false, || {
        (sides(lib.mask_on), sides(board.mask_on))
    });
    out.changed(item, "paste openings", board.paste_on == lib.paste_on, false, || {
        (sides(lib.paste_on), sides(board.paste_on))
    });
}

fn optional_length(out: &mut Diffs, item: &str, property: &str, board: Option<Nm>, lib: Option<Nm>, t: &Tolerance, check: bool) {
    let same = match (board, lib) {
        (Some(a), Some(b)) => t.same_size(a, b),
        (a, b) => a == b,
    };
    out.changed(item, property, same, check, || (optional(lib, length), optional(board, length)));
}

fn footprint_properties(out: &mut Diffs, board: &Footprint, lib: &Footprint, t: &Tolerance) {
    let (b, l) = (&board.attrs, &lib.attrs);
    let item = "attributes";
    out.changed(item, "mount type", b.mount == l.mount, true, || (mount(l.mount).into(), mount(b.mount).into()));
    let flags = [
        ("allow_soldermask_bridges", b.allow_soldermask_bridges, l.allow_soldermask_bridges, true),
        ("allow_missing_courtyard", b.allow_missing_courtyard, l.allow_missing_courtyard, false),
        ("exclude_from_pos_files", b.exclude_from_pos_files, l.exclude_from_pos_files, false),
        ("exclude_from_bom", b.exclude_from_bom, l.exclude_from_bom, false),
    ];
    for (name, on_board, in_lib, check) in flags {
        out.changed(item, name, on_board == in_lib, check, || (yes_no(in_lib), yes_no(on_board)));
    }
    out.changed(item, "other words", b.unknown == l.unknown, true, || (l.unknown.join(" "), b.unknown.join(" ")));

    let item = "footprint";
    let (bo, lo) = (&board.overrides, &lib.overrides);
    optional_length(out, item, "clearance", bo.clearance, lo.clearance, t, false);
    optional_length(out, item, "solder mask margin", bo.mask_margin, lo.mask_margin, t, false);
    out.changed(item, "zone connection", bo.zone_connect == lo.zone_connect, false, || {
        (optional(lo.zone_connect, |z| format!("{z:?}")), optional(bo.zone_connect, |z| format!("{z:?}")))
    });
    // The footprint's paste margin is one of its overrides, not of its mask and paste settings.
    let with_margin = |mp: &MaskPaste, margin| MaskPaste { paste_margin: margin, ..*mp };
    mask_paste(out, item, &with_margin(&board.mask_paste, bo.paste_margin), &with_margin(&lib.mask_paste, lo.paste_margin), t);

    let groups = |g: &[Vec<String>]| g.iter().map(|g| g.join(",")).collect::<Vec<_>>().join("; ");
    out.changed(item, "net-tie pad groups", board.net_tie_groups == lib.net_tie_groups, true, || {
        (groups(&lib.net_tie_groups), groups(&board.net_tie_groups))
    });
    out.changed(item, "jumper pad groups", board.jumper_groups == lib.jumper_groups, false, || {
        (groups(&lib.jumper_groups), groups(&board.jumper_groups))
    });
    let names = |v: &[LayerId]| v.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ");
    out.changed(item, "private layers", board.private_layers == lib.private_layers, false, || {
        (names(&lib.private_layers), names(&board.private_layers))
    });
    // A board without the library's text may have taken it from the schematic instead.
    for (name, on_board, in_lib) in [
        ("description", &board.description, &lib.description),
        ("keywords", &board.keywords, &lib.keywords),
    ] {
        out.changed(item, name, in_lib.is_empty() || on_board == in_lib, false, || (quoted(in_lib), quoted(on_board)));
    }
}

/// Whether a field's text comes from the schematic or from ticad, not from the library.
fn instance_field(name: &str) -> bool {
    matches!(name, "Reference" | "Value" | "Datasheet" | "Description" | "Footprint") || name.starts_with("ticad:")
}

/// The library's own fields. A field only the board has was added for this instance.
fn fields(out: &mut Diffs, board: &Footprint, lib: &Footprint) {
    for l in lib.fields.iter().filter(|f| !instance_field(&f.name)) {
        let item = format!("field {}", l.name);
        match board.field(&l.name) {
            None => out.push(&item, "item", Change::Removed(quoted(&l.text)), false),
            Some(b) => out.changed(&item, "text", l.text.is_empty() || b.text == l.text, false, || {
                (quoted(&l.text), quoted(&b.text))
            }),
        }
    }
}

fn pad_label(p: &Pad, index: usize) -> String {
    if p.number.is_empty() {
        format!("pad #{}", index + 1)
    } else {
        format!("pad {}", p.number)
    }
}

fn pad_value(p: &Pad) -> String {
    format!("{} {} at {}, {}", p.kind.label(), shape_name(&p.shape), point(p.pos), size(p.size))
}

/// Pad layers, where a library's "all copper" takes in whatever inner layers a board has.
fn same_pad_layers(board: LayerSet, lib: LayerSet) -> bool {
    let all_copper = lib.contains(LayerId::F_CU) && lib.contains(LayerId::B_CU);
    let inner = |l: LayerId| l.is_copper() && l != LayerId::F_CU && l != LayerId::B_CU;
    board.iter().all(|l| lib.contains(l) || (all_copper && inner(l))) && lib.iter().all(|l| board.contains(l))
}

fn shape_name(s: &PadShape) -> String {
    match s {
        PadShape::Circle => "circle".into(),
        PadShape::Rect => "rect".into(),
        PadShape::Oval => "oval".into(),
        PadShape::RoundRect { rratio } => format!("roundrect (ratio {rratio})"),
        PadShape::RoundRectAbs { radius } => format!("roundrect (radius {} mm)", mm(*radius)),
        PadShape::Trapezoid { delta } => format!("trapezoid (delta {})", point(*delta)),
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            format!("chamfered rect (ratio {rratio}, chamfer {chamfer_ratio}, corners {corners})")
        }
        PadShape::Custom { anchor_circle, prims } => {
            let anchor = if *anchor_circle { "circle" } else { "rect" };
            let prims: Vec<String> = prims.iter().map(graphic_value).collect();
            format!("custom ({anchor} anchor; {})", prims.join("; "))
        }
    }
}

fn same_pad_shape(a: &PadShape, b: &PadShape, t: &Tolerance) -> bool {
    match (a, b) {
        (
            PadShape::Custom { prims: p1, anchor_circle: a1 },
            PadShape::Custom { prims: p2, anchor_circle: a2 },
        ) => {
            // A primitive's width is copper, so it counts here.
            let same = |i: usize, j: usize| {
                let (g, h) = (&p1[i], &p2[j]);
                (g.layer == h.layer && g.filled == h.filled && t.same_size(g.width, h.width) && same_geometry(&g.geom, &h.geom, t))
                    .then_some(0)
            };
            a1 == a2 && p1.len() == p2.len() && pair(p1.len(), p2.len(), &[&same]).1.is_empty()
        }
        (PadShape::RoundRect { rratio: a }, PadShape::RoundRect { rratio: b }) => (a - b).abs() < 1e-9,
        (PadShape::RoundRectAbs { radius: a }, PadShape::RoundRectAbs { radius: b }) => t.same_size(*a, *b),
        (PadShape::Trapezoid { delta: a }, PadShape::Trapezoid { delta: b }) => {
            t.same_size(a.x, b.x) && t.same_size(a.y, b.y)
        }
        _ => a == b,
    }
}

fn drill_value(p: &Pad) -> String {
    optional(p.drill.as_ref(), |d| {
        if d.size.0 == d.size.1 { length(d.size.0) } else { size(d.size) }
    })
}

fn pad(out: &mut Diffs, item: &str, b: &Pad, l: &Pad, t: &Tolerance) {
    out.changed(item, "type", b.kind == l.kind, true, || (l.kind.label().into(), b.kind.label().into()));
    out.changed(item, "position", t.near(b.pos, l.pos), true, || (point(l.pos), point(b.pos)));
    out.changed(item, "angle", t.same_angle(b.angle, l.angle, 360.0), true, || (degrees(l.angle), degrees(b.angle)));
    out.changed(item, "size", t.same_sizes(b.size, l.size), true, || (size(l.size), size(b.size)));
    out.changed(item, "shape", same_pad_shape(&b.shape, &l.shape, t), true, || {
        (shape_name(&l.shape), shape_name(&b.shape))
    });
    let (same_hole, same_offset, same_info) = match (&b.drill, &l.drill) {
        (Some(b), Some(l)) => (t.same_sizes(b.size, l.size), t.near(b.offset, l.offset), b.info == l.info),
        (b, l) => (b.is_none() && l.is_none(), true, true),
    };
    out.changed(item, "drill", same_hole, true, || (drill_value(l), drill_value(b)));
    let offset = |p: &Pad| optional(p.drill.as_ref(), |d| point(d.offset));
    out.changed(item, "drill offset", same_offset, true, || (offset(l), offset(b)));
    let info = |p: &Pad| optional(p.drill.as_ref(), |d| format!("{:?}", d.info));
    out.changed(item, "drill tolerance or symbol", same_info, true, || (info(l), info(b)));
    out.changed(item, "layers", same_pad_layers(b.layers, l.layers), true, || (layer_list(l.layers), layer_list(b.layers)));
    // The zone filler's own record of where zones touch is instance data.
    let unused = |p: &Pad| match (p.unused.remove, p.unused.keep_end_layers) {
        (false, _) => "keep all".to_owned(),
        (true, false) => "remove unused".to_owned(),
        (true, true) => "remove unused except ends".to_owned(),
    };
    out.changed(item, "unused layers", unused(b) == unused(l), true, || (unused(l), unused(b)));
    let stack = |p: &Pad| {
        let mut s = p.padstack.clone();
        s.uuid.clear();
        // A record of where the settings came from, not a setting.
        s.applied.clear();
        s
    };
    let describe = |p: &Pad| {
        let s = stack(p);
        format!("{} with {} layer shapes", s.mode.name(), s.layers.len())
    };
    out.changed(item, "padstack", stack(b) == stack(l), true, || (describe(l), describe(b)));
    optional_length(out, item, "pad-to-die length", b.pad_to_die, l.pad_to_die, t, true);
    out.changed(item, "pad-to-die delay", b.pad_to_die_delay == l.pad_to_die_delay, true, || {
        let fs = |v: Option<i64>| optional(v, |v| format!("{v} fs"));
        (fs(l.pad_to_die_delay), fs(b.pad_to_die_delay))
    });
    out.changed(item, "fabrication property", b.fab_property == l.fab_property, true, || {
        (format!("{:?}", l.fab_property), format!("{:?}", b.fab_property))
    });
    optional_length(out, item, "clearance", b.clearance, l.clearance, t, false);
    optional_length(out, item, "solder mask margin", b.mask_margin, l.mask_margin, t, false);
    mask_paste(out, item, &b.mask_paste, &l.mask_paste, t);
    out.changed(item, "zone connection", b.zone_connect == l.zone_connect, false, || {
        (optional(l.zone_connect, |z| format!("{z:?}")), optional(b.zone_connect, |z| format!("{z:?}")))
    });
    optional_length(out, item, "thermal gap", b.thermal_gap, l.thermal_gap, t, false);
    optional_length(out, item, "thermal spoke width", b.thermal_bridge_width, l.thermal_bridge_width, t, false);
    out.changed(item, "thermal spoke angle", b.thermal_bridge_angle == l.thermal_bridge_angle, false, || {
        (optional(l.thermal_bridge_angle, degrees), optional(b.thermal_bridge_angle, degrees))
    });
}

/// Pads are matched by number, so that nets survive an update; pads that share a number by
/// where they are.
fn pads(out: &mut Diffs, board: &Footprint, lib: &Footprint, t: &Tolerance) {
    let (b, l) = (&board.pads, &lib.pads);
    let same = |i: usize, j: usize| {
        if b[i].number != l[j].number || !t.near(b[i].pos, l[j].pos) {
            return None;
        }
        let mut d = Diffs(Vec::new());
        pad(&mut d, "", &b[i], &l[j], t);
        d.0.is_empty().then_some(0)
    };
    let nearest = |i: usize, j: usize| (b[i].number == l[j].number).then(|| distance2(b[i].pos, l[j].pos));
    let (pairs, added, removed) = pair(b.len(), l.len(), &[&same, &nearest]);
    for (i, j) in pairs {
        pad(out, &pad_label(&b[i], i), &b[i], &l[j], t);
    }
    for j in removed {
        out.push(&pad_label(&l[j], j), "item", Change::Removed(pad_value(&l[j])), true);
    }
    for i in added {
        out.push(&pad_label(&b[i], i), "item", Change::Added(pad_value(&b[i])), true);
    }
}

fn geometry_kind(g: &GraphicGeom) -> &'static str {
    match g {
        GraphicGeom::Simple(Shape::Segment { .. }) => "line",
        GraphicGeom::Simple(Shape::Rect { .. }) => "rectangle",
        GraphicGeom::Simple(Shape::Arc { .. }) => "arc",
        GraphicGeom::Simple(Shape::Circle { .. }) => "circle",
        GraphicGeom::Poly(_) => "polygon",
        GraphicGeom::Text { .. } => "text",
    }
}

/// A rectangle's corners: rotating a footprint turns its rectangles into polygons.
fn corners(g: &GraphicGeom) -> Option<Vec<Point>> {
    match g {
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            Some(vec![*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)])
        }
        GraphicGeom::Poly(p) => Some(p.clone()),
        _ => None,
    }
}

/// Whether two rings are the same, whatever vertex they start at and whichever way they run.
fn same_ring(a: &[Point], b: &[Point], t: &Tolerance) -> bool {
    let n = a.len();
    n == b.len()
        && (n == 0
            || (0..n).any(|s| {
                (0..n).all(|i| t.near(a[i], b[(s + i) % n])) || (0..n).all(|i| t.near(a[i], b[(s + n - i) % n]))
            }))
}

fn same_geometry(a: &GraphicGeom, b: &GraphicGeom, t: &Tolerance) -> bool {
    let ends = |a: Point, b: Point, c: Point, d: Point| {
        (t.near(a, c) && t.near(b, d)) || (t.near(a, d) && t.near(b, c))
    };
    match (a, b) {
        (GraphicGeom::Simple(a), GraphicGeom::Simple(b)) => match (a, b) {
            (Shape::Segment { a, b }, Shape::Segment { a: c, b: d }) => ends(*a, *b, *c, *d),
            (Shape::Arc { start, mid, end }, Shape::Arc { start: s, mid: m, end: e }) => {
                t.near(*mid, *m) && ends(*start, *end, *s, *e)
            }
            (Shape::Circle { center, radius }, Shape::Circle { center: c, radius: r }) => {
                t.near(*center, *c) && (radius - r).abs() <= t.position
            }
            (Shape::Rect { .. }, Shape::Rect { .. }) => {
                let ring = |s: &Shape| corners(&GraphicGeom::Simple(*s)).unwrap_or_default();
                same_ring(&ring(a), &ring(b), t)
            }
            _ => false,
        },
        (GraphicGeom::Text { .. }, GraphicGeom::Text { .. }) => false,
        _ => match (corners(a), corners(b)) {
            (Some(a), Some(b)) => same_ring(&a, &b, t),
            _ => false,
        },
    }
}

fn geometry_value(g: &GraphicGeom) -> String {
    let points = |p: &[Point]| p.iter().map(|p| xy(*p)).collect::<Vec<_>>().join(" ");
    match g {
        GraphicGeom::Simple(Shape::Segment { a, b }) => format!("line {} to {} mm", xy(*a), xy(*b)),
        GraphicGeom::Simple(Shape::Rect { a, b }) => format!("rectangle {} to {} mm", xy(*a), xy(*b)),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            format!("arc {} through {} to {} mm", xy(*start), xy(*mid), xy(*end))
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            format!("circle at {} radius {} mm", xy(*center), mm(*radius))
        }
        GraphicGeom::Poly(p) => format!("polygon {} mm", points(p)),
        GraphicGeom::Text { item, .. } => format!("{} at {}", quoted(&item.text), point(item.at)),
    }
}

fn graphic_value(g: &Graphic) -> String {
    let fill = if g.filled { ", filled" } else { "" };
    format!("{}, width {} mm{fill}", geometry_value(&g.geom), mm(g.width))
}

/// The point a changed graphic is paired by.
fn anchor(g: &GraphicGeom) -> Point {
    match g {
        GraphicGeom::Simple(Shape::Segment { a, .. } | Shape::Rect { a, .. }) => *a,
        GraphicGeom::Simple(Shape::Arc { mid, .. }) => *mid,
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center,
        GraphicGeom::Poly(p) => p.first().copied().unwrap_or(Point::ZERO),
        GraphicGeom::Text { item, .. } => item.at,
    }
}

fn graphic_label(g: &Graphic) -> String {
    format!("{} on {}", geometry_kind(&g.geom), g.layer.name())
}

/// Everything drawn except text, matched by layer and geometry.
fn graphics(out: &mut Diffs, board: &Footprint, lib: &Footprint, t: &Tolerance) {
    let drawn = |f: &Footprint| -> Vec<Graphic> {
        f.graphics.iter().filter(|g| !matches!(g.geom, GraphicGeom::Text { .. })).cloned().collect()
    };
    let (b, l) = (drawn(board), drawn(lib));
    let shape = |i: usize, j: usize| same_geometry(&b[i].geom, &l[j].geom, t);
    let layer = |i: usize, j: usize| b[i].layer == l[j].layer;
    let exact = |i: usize, j: usize| {
        (layer(i, j) && b[i].filled == l[j].filled && t.same_size(b[i].width, l[j].width) && shape(i, j)).then_some(0)
    };
    let restyled = |i: usize, j: usize| (layer(i, j) && shape(i, j)).then_some(0);
    let relayered = |i: usize, j: usize| shape(i, j).then_some(0);
    let reshaped = |i: usize, j: usize| {
        (layer(i, j) && geometry_kind(&b[i].geom) == geometry_kind(&l[j].geom))
            .then(|| distance2(anchor(&b[i].geom), anchor(&l[j].geom)))
    };
    let (pairs, added, removed) = pair(b.len(), l.len(), &[&exact, &restyled, &relayered, &reshaped]);
    for (i, j) in pairs {
        let (on_board, in_lib) = (&b[i], &l[j]);
        let item = graphic_label(in_lib);
        out.changed(&item, "layer", on_board.layer == in_lib.layer, true, || (in_lib.layer.name(), on_board.layer.name()));
        out.changed(&item, "geometry", shape(i, j), true, || {
            (geometry_value(&in_lib.geom), geometry_value(&on_board.geom))
        });
        out.changed(&item, "fill", on_board.filled == in_lib.filled, true, || {
            (yes_no(in_lib.filled), yes_no(on_board.filled))
        });
        out.changed(&item, "stroke width", t.same_size(on_board.width, in_lib.width), false, || {
            (length(in_lib.width), length(on_board.width))
        });
    }
    for j in removed {
        out.push(&graphic_label(&l[j]), "item", Change::Removed(graphic_value(&l[j])), true);
    }
    for i in added {
        out.push(&graphic_label(&b[i]), "item", Change::Added(graphic_value(&b[i])), true);
    }
}

struct Text<'a> {
    item: &'a ticad_model::annot::TextItem,
    face: &'a Option<String>,
}

/// The footprint's own texts: not those that show a field, which are placed per instance.
fn own_texts<'a>(f: &'a Footprint, t: &Tolerance) -> Vec<Text<'a>> {
    let mut texts: Vec<Text<'a>> = f
        .graphics
        .iter()
        .filter_map(|g| match &g.geom {
            GraphicGeom::Text { item, face } => Some(Text { item, face }),
            _ => None,
        })
        .collect();
    // Each visible field accounts for one text: the one with its words where it is, failing that
    // (for the reference and value, whose words are the instance's) one with either.
    for field in f.fields.iter().filter(|field| field.visible) {
        let (words, fixed) = match field.name.as_str() {
            "Reference" => (&f.reference, true),
            "Value" => (&f.value, true),
            _ => (&field.text, false),
        };
        let on_layer = |x: &Text<'_>| x.item.layer == field.layer;
        let says = |x: &Text<'_>| x.item.text == *words;
        let here = |x: &Text<'_>| t.near(x.item.at, field.position);
        let shown = texts
            .iter()
            .position(|x| on_layer(x) && says(x) && here(x))
            .or_else(|| texts.iter().position(|x| fixed && on_layer(x) && says(x)))
            .or_else(|| texts.iter().position(|x| fixed && on_layer(x) && here(x)));
        if let Some(i) = shown {
            texts.remove(i);
        }
    }
    // An old file names the reference and value in texts, without fields.
    for (name, words) in [("Reference", &f.reference), ("Value", &f.value)] {
        if f.field(name).is_none()
            && let Some(i) = texts.iter().position(|x| x.item.text == *words)
        {
            texts.remove(i);
        }
    }
    texts
}

fn texts(out: &mut Diffs, board: &Footprint, lib: &Footprint, t: &Tolerance) {
    let (b, l) = (own_texts(board, t), own_texts(lib, t));
    let layer = |i: usize, j: usize| b[i].item.layer == l[j].item.layer;
    let content = |i: usize, j: usize| b[i].item.text == l[j].item.text;
    let place = |i: usize, j: usize| t.near(b[i].item.at, l[j].item.at);
    let exact = |i: usize, j: usize| (layer(i, j) && content(i, j) && place(i, j)).then_some(0);
    let moved = |i: usize, j: usize| (layer(i, j) && content(i, j)).then(|| distance2(b[i].item.at, l[j].item.at));
    let reworded = |i: usize, j: usize| (layer(i, j) && place(i, j)).then_some(0);
    let relayered = |i: usize, j: usize| (content(i, j) && place(i, j)).then_some(0);
    let (pairs, added, removed) = pair(b.len(), l.len(), &[&exact, &moved, &reworded, &relayered]);
    let label = |x: &Text<'_>| format!("text on {}", x.item.layer.name());
    let value = |x: &Text<'_>| format!("{} at {}", quoted(&x.item.text), point(x.item.at));
    for (i, j) in pairs {
        let (on_board, in_lib) = (b[i].item, l[j].item);
        let item = label(&l[j]);
        out.changed(&item, "content", on_board.text == in_lib.text, false, || {
            (quoted(&in_lib.text), quoted(&on_board.text))
        });
        out.changed(&item, "layer", on_board.layer == in_lib.layer, false, || (in_lib.layer.name(), on_board.layer.name()));
        out.changed(&item, "position", place(i, j), false, || (point(in_lib.at), point(on_board.at)));
        // An upright text reads the same turned half way round.
        let period = if on_board.style.keep_upright || in_lib.style.keep_upright { 180.0 } else { 360.0 };
        out.changed(&item, "angle", t.same_angle(on_board.angle, in_lib.angle, period), false, || {
            (degrees(in_lib.angle), degrees(on_board.angle))
        });
        out.changed(&item, "size", t.same_sizes(on_board.size, in_lib.size), false, || {
            (size(in_lib.size), size(on_board.size))
        });
        out.changed(&item, "thickness", t.same_size(on_board.thickness, in_lib.thickness), false, || {
            (length(in_lib.thickness), length(on_board.thickness))
        });
        out.changed(&item, "justification", (on_board.h, on_board.v) == (in_lib.h, in_lib.v), false, || {
            (format!("{:?} {:?}", in_lib.h, in_lib.v), format!("{:?} {:?}", on_board.h, on_board.v))
        });
        out.changed(&item, "font", b[i].face == l[j].face, false, || {
            let face = |f: &Option<String>| f.clone().unwrap_or_else(|| "stroke".into());
            (face(l[j].face), face(b[i].face))
        });
    }
    for j in removed {
        out.push(&label(&l[j]), "item", Change::Removed(value(&l[j])), false);
    }
    for i in added {
        out.push(&label(&b[i]), "item", Change::Added(value(&b[i])), false);
    }
}

fn zone_label(z: &Zone) -> String {
    let kind = if z.keepout.is_some() { "rule area" } else { "zone" };
    format!("{kind} on {}", layer_list(z.layers))
}

fn outline_value(z: &Zone) -> String {
    let rings: Vec<String> = z.outline.iter().map(|r| r.iter().map(|p| xy(*p)).collect::<Vec<_>>().join(" ")).collect();
    format!("outline {} mm", rings.join("; "))
}

fn keepout_value(z: &Zone) -> String {
    optional(z.keepout.as_ref(), |k| {
        let kinds = [("tracks", k.tracks), ("vias", k.vias), ("pads", k.pads), ("copper pour", k.copperpour), ("footprints", k.footprints)];
        let out: Vec<&str> = kinds.iter().filter_map(|(n, forbidden)| forbidden.then_some(*n)).collect();
        format!("no {}", out.join(", "))
    })
}

/// Zones and rule areas, by outline, layers and what they keep out.
fn zones(out: &mut Diffs, board: &[Zone], lib: &[Zone], t: &Tolerance) {
    let outline = |i: usize, j: usize| {
        let (a, b) = (&board[i].outline, &lib[j].outline);
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_ring(a, b, t))
    };
    let layers = |i: usize, j: usize| board[i].layers == lib[j].layers;
    let exact = |i: usize, j: usize| {
        (outline(i, j) && layers(i, j) && keepout_value(&board[i]) == keepout_value(&lib[j])).then_some(0)
    };
    let same_outline = |i: usize, j: usize| outline(i, j).then_some(0);
    let same_layers = |i: usize, j: usize| layers(i, j).then_some(0);
    let (pairs, added, removed) = pair(board.len(), lib.len(), &[&exact, &same_outline, &same_layers]);
    for (i, j) in pairs {
        let (b, l) = (&board[i], &lib[j]);
        let item = zone_label(l);
        out.changed(&item, "layers", layers(i, j), true, || (layer_list(l.layers), layer_list(b.layers)));
        out.changed(&item, "outline", outline(i, j), true, || (outline_value(l), outline_value(b)));
        out.changed(&item, "keep-out", keepout_value(b) == keepout_value(l), true, || (keepout_value(l), keepout_value(b)));
    }
    for j in removed {
        out.push(&zone_label(&lib[j]), "item", Change::Removed(outline_value(&lib[j])), true);
    }
    for i in added {
        out.push(&zone_label(&board[i]), "item", Change::Added(outline_value(&board[i])), true);
    }
}

/// What looking up a footprint's library item gave.
#[derive(Clone, Debug)]
pub enum LibraryItem {
    Found(Box<Footprint>),
    Missing,
    /// The file is there but cannot be read or parsed: why.
    Unreadable(String),
}

/// How one placed footprint stands against its library source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FootprintStatus {
    /// The footprint names no library item.
    Unlinked,
    Same,
    Differs(Vec<Difference>),
    Missing,
    Unreadable(String),
}

/// Compares the footprints of `board` that `include` accepts (by index), asking `load` for each
/// library item once. Returns (index, status) in board order.
pub fn compare_board(
    board: &Board,
    tolerance: &Tolerance,
    include: impl Fn(usize) -> bool,
    mut load: impl FnMut(&str) -> LibraryItem,
) -> Vec<(usize, FootprintStatus)> {
    let mut cache: HashMap<&str, LibraryItem> = HashMap::new();
    let mut out = Vec::new();
    for (index, fp) in board.footprints.iter().enumerate().filter(|(i, _)| include(*i)) {
        if fp.lib_id.is_empty() {
            out.push((index, FootprintStatus::Unlinked));
            continue;
        }
        let item = cache.entry(fp.lib_id.as_str()).or_insert_with(|| load(&fp.lib_id));
        let status = match item {
            LibraryItem::Missing => FootprintStatus::Missing,
            LibraryItem::Unreadable(why) => FootprintStatus::Unreadable(why.clone()),
            LibraryItem::Found(lib) => {
                let d = compare_with_pairs(fp, lib, &board.layer_pairs, tolerance);
                if d.is_empty() { FootprintStatus::Same } else { FootprintStatus::Differs(d) }
            }
        };
        out.push((index, status));
    }
    out
}

/// The differences as a table: a summary line, a header, and a row for each difference and for
/// each footprint whose library item cannot be used. At most `limit` rows are listed.
pub fn report(board: &Board, statuses: &[(usize, FootprintStatus)], limit: usize) -> String {
    // One cell, whatever its text holds.
    let cell = |s: &str| s.replace(char::is_control, " ");
    let footprints: Vec<&Footprint> = board.footprints.iter().collect();
    let mut rows = Vec::new();
    let mut total = 0usize;
    let (mut compared, mut differing, mut unusable, mut unlinked) = (0, 0, 0, 0);
    for (index, status) in statuses {
        let Some(fp) = footprints.get(*index) else { continue };
        let mut row = |item: &str, property: &str, library: &str, on_board: &str| {
            total += 1;
            if rows.len() < limit {
                rows.push(
                    [&fp.reference, &fp.lib_id, item, property, library, on_board].map(cell).join("\t"),
                );
            }
        };
        match status {
            FootprintStatus::Unlinked => unlinked += 1,
            FootprintStatus::Same => compared += 1,
            FootprintStatus::Differs(d) => {
                compared += 1;
                differing += 1;
                for d in d {
                    let (library, on_board) = d.values();
                    row(&d.item, &d.property, library, on_board);
                }
            }
            FootprintStatus::Missing => {
                unusable += 1;
                row("library item", "not found", "", "");
            }
            FootprintStatus::Unreadable(why) => {
                unusable += 1;
                row("library item", "unreadable", why, "");
            }
        }
    }
    let mut out = format!("{differing} of {compared} compared footprints differ from their library source");
    if unusable > 0 {
        out.push_str(&format!("; {unusable} library items not found or unreadable"));
    }
    if unlinked > 0 {
        out.push_str(&format!("; {unlinked} footprints name no library item"));
    }
    if total > 0 {
        out.push_str("\nreference\tlibrary item\titem\tproperty\tlibrary\tboard\n");
        out.push_str(&rows.join("\n"));
    }
    if total > rows.len() {
        out.push_str(&format!("\n{} more differences; raise `limit` to list them", total - rows.len()));
    }
    out
}
