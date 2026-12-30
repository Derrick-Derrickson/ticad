//! Lossless save: the original s-expression tree is kept; only nodes for edited items are
//! regenerated, so everything ticad does not model yet survives byte-for-byte. A change the
//! writers cannot express is reported by [`unwritable`] and refused by the session's save, never
//! dropped from the file.

use std::collections::{HashMap, HashSet};
use ticad_model::*;
use ticad_model::padstack::Padstack;
use ticad_model::stack::LayerStack;
use ticad_sexpr::Sexpr;

fn a(s: impl Into<String>) -> Sexpr {
    Sexpr::Atom(s.into())
}
fn st(s: impl Into<String>) -> Sexpr {
    Sexpr::Str(s.into())
}
fn l(v: Vec<Sexpr>) -> Sexpr {
    Sexpr::List(v)
}
fn xy(head: &str, p: Point) -> Sexpr {
    l(vec![a(head), a(fmt_mm(p.x)), a(fmt_mm(p.y))])
}
pub(crate) fn fmt_angle(x: f64) -> String {
    let r = (x * 1e6).round() / 1e6;
    let s = format!("{r}");
    if s == "-0" { "0".into() } else { s }
}

/// First file version whose graphic items carry `(fill yes|no)` (KiCad 9). Older files write
/// `(fill solid|none)`.
const FILL_YESNO_SINCE: u32 = 20241229;
/// First file version whose graphic items carry `(stroke (width ..) (type ..))`. Older files write
/// `(width ..)` directly. Used only for a graphic that has no loaded node to copy the form from.
const STROKE_SINCE: u32 = 20221018;

struct NetFmt {
    legacy: Option<HashMap<String, u32>>,
}

impl NetFmt {
    fn node(&self, name: &str) -> Sexpr {
        match &self.legacy {
            Some(m) => l(vec![a("net"), a(m.get(name).copied().unwrap_or(0).to_string())]),
            None => l(vec![a("net"), st(name)]),
        }
    }
    /// Pads carry the name as well in the numbered format: `(net 3 "GND")`.
    fn pad_node(&self, name: &str) -> Sexpr {
        match &self.legacy {
            Some(m) => l(vec![a("net"), a(m.get(name).copied().unwrap_or(0).to_string()), st(name)]),
            None => l(vec![a("net"), st(name)]),
        }
    }
}

pub fn track_node(b: &Board, t: &Track, nf: &NetFmtHandle) -> Sexpr {
    let mut v = match t.geom {
        TrackGeom::Segment { a: s, b: e } => vec![a("segment"), xy("start", s), xy("end", e)],
        TrackGeom::Arc { start, mid, end } => vec![a("arc"), xy("start", start), xy("mid", mid), xy("end", end)],
    };
    v.push(l(vec![a("width"), a(fmt_mm(t.width))]));
    if t.locked {
        v.push(l(vec![a("locked"), a("yes")]));
    }
    v.push(l(vec![a("layer"), st(t.layer.name())]));
    v.push(nf.0.node(b.net_name(t.net)));
    v.push(l(vec![a("uuid"), st(&t.uuid)]));
    l(v)
}

pub fn via_node(b: &Board, v: &Via, nf: &NetFmtHandle) -> Sexpr {
    let mut n = vec![a("via")];
    if v.layers != (LayerId::F_CU, LayerId::B_CU) {
        // blind/buried: KiCad infers type from layers
    }
    n.push(xy("at", v.pos));
    n.push(l(vec![a("size"), a(fmt_mm(v.size))]));
    n.push(l(vec![a("drill"), a(fmt_mm(v.drill))]));
    n.push(l(vec![a("layers"), st(v.layers.0.name()), st(v.layers.1.name())]));
    n.extend(v.padstack.to_via_node());
    n.extend(v.padstack.backdrill_nodes(&b.stack));
    n.extend(v.padstack.post_machining_nodes());
    n.extend(v.padstack.protection.to_nodes());
    n.extend(via_unused_nodes(b, &v.unused));
    if v.locked {
        n.push(l(vec![a("locked"), a("yes")]));
    }
    n.push(nf.0.node(b.net_name(v.net)));
    n.push(l(vec![a("uuid"), st(&v.uuid)]));
    l(n)
}

/// A via's remove-unused-layers and keep-end-layers flags and zone layer connections, written as
/// the pad writer writes them (KiCad before 9 writes the flags bare). Nothing when none is set.
fn via_unused_nodes(b: &Board, u: &ticad_model::board::UnusedLayers) -> Vec<Sexpr> {
    let flag = |head: &str, on: bool| match (on, b.version >= FILL_YESNO_SINCE) {
        (false, _) => vec![],
        (true, true) => vec![yes_node(head)],
        (true, false) => vec![l(vec![a(head)])],
    };
    let mut out = flag("remove_unused_layers", u.remove);
    out.extend(flag("keep_end_layers", u.keep_end_layers));
    if !u.zone_connections.is_empty() {
        out.push(l([vec![a("zone_layer_connections")], u.zone_connections.iter().map(|x| st(x.name())).collect()].concat()));
    }
    out
}

/// Children of a loaded graphic node that the writer generates itself. Any other child (for
/// example `(locked yes)`) is carried over from the loaded node.
const GRAPHIC_GENERATED: [&str; 12] = ["start", "end", "mid", "center", "pts", "stroke", "width", "fill", "layer", "net", "uuid", "locked"];

/// A board-level graphic (`gr_line`, `gr_rect`, `gr_circle`, `gr_arc`, `gr_poly`) as KiCad writes
/// it, in the file version's syntax. `loaded` is the node the graphic was read from, if any: its
/// stroke type and unknown children are kept, and its stroke form (`(width ..)` or `(stroke ..)`)
/// is kept. `None` for a geometry this writer does not produce (text), so the caller keeps the
/// loaded node, and [`unwritable`] refuses the change.
pub fn graphic_node(b: &Board, nf: &NetFmtHandle, g: &Graphic, loaded: Option<&Sexpr>) -> Option<Sexpr> {
    graphic_node_as("gr_", b, nf, g, loaded)
}

/// [`graphic_node`] with the node-name prefix: `gr_` on the board, `fp_` in a footprint (whose
/// graphic must already be in the footprint's own coordinates).
fn graphic_node_as(prefix: &str, b: &Board, nf: &NetFmtHandle, g: &Graphic, loaded: Option<&Sexpr>) -> Option<Sexpr> {
    // KiCad writes `fill` only for these; a line or an arc has no fill.
    let (head, geom, fillable): (&str, Vec<Sexpr>, bool) = match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a: s, b: e }) => ("gr_line", vec![xy("start", *s), xy("end", *e)], false),
        GraphicGeom::Simple(Shape::Rect { a: s, b: e }) => ("gr_rect", vec![xy("start", *s), xy("end", *e)], true),
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            ("gr_circle", vec![xy("center", *center), xy("end", Point::new(center.x + radius, center.y))], true)
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => ("gr_arc", vec![xy("start", *start), xy("mid", *mid), xy("end", *end)], false),
        GraphicGeom::Poly(pts) => {
            let mut p = vec![a("pts")];
            p.extend(pts.iter().map(|q| xy("xy", *q)));
            ("gr_poly", vec![l(p)], true)
        }
        GraphicGeom::Text { .. } => return None,
    };
    let old_form = match loaded {
        Some(n) => n.child("stroke").is_none() && n.child("width").is_some(),
        None => b.version != 0 && b.version < STROKE_SINCE,
    };
    let mut v = vec![a(head.replacen("gr_", prefix, 1))];
    v.extend(geom);
    let width = a(fmt_mm(g.width));
    if old_form {
        v.push(l(vec![a("width"), width]));
    } else {
        let stroke_type = loaded.and_then(|n| n.child("stroke")).and_then(|s| s.child_str("type")).unwrap_or("default");
        v.push(l(vec![a("stroke"), l(vec![a("width"), width]), l(vec![a("type"), a(stroke_type)])]));
    }
    if fillable {
        let fill = match (b.version >= FILL_YESNO_SINCE, g.filled) {
            (true, true) => "yes",
            (true, false) => "no",
            (false, true) => "solid",
            (false, false) => "none",
        };
        v.push(l(vec![a("fill"), a(fill)]));
    }
    v.push(l(vec![a("layer"), st(g.layer.name())]));
    if !g.net.is_none() {
        v.push(nf.0.node(b.net_name(g.net)));
    }
    if let Some(n) = loaded {
        for c in n.as_list().unwrap_or(&[]).iter().skip(1) {
            if !c.head().is_some_and(|h| GRAPHIC_GENERATED.contains(&h)) && c.as_str() != Some("locked") {
                v.push(c.clone());
            }
        }
    }
    if b.locks.contains(&g.uuid) {
        v.push(yes_node("locked"));
    }
    v.push(l(vec![a("uuid"), st(&g.uuid)]));
    Some(l(v))
}

pub struct NetFmtHandle(NetFmt);

/// KiCad's order of the top-level nodes of a board file: a new node goes after the last existing
/// node of its own class or an earlier one, so footprints precede drawings, drawings precede
/// tracks and vias, and those precede zones and groups.
fn kicad_rank(head: &str) -> Option<u8> {
    match head {
        "footprint" => Some(1),
        h if h.starts_with("gr_") => Some(2),
        "segment" | "arc" | "via" => Some(3),
        "zone" => Some(4),
        "group" | "generated" => Some(5),
        _ => None,
    }
}

/// The node without its `(uuid ...)` children: what the item is, not its (random) identity.
fn without_uuids(e: &Sexpr) -> Sexpr {
    match e.as_list() {
        Some(items) => Sexpr::List(items.iter().filter(|c| !c.is("uuid")).map(without_uuids).collect()),
        None => e.clone(),
    }
}

/// Insert the new nodes into `out` where KiCad would write them. Nodes of the same class are
/// ordered by their content, then by uuid, so the file does not depend on the order the edits
/// were made in, nor on the uuids a run happened to draw.
fn place_new(out: &mut Vec<Sexpr>, mut new: Vec<(String, Sexpr)>) {
    let rank = |n: &Sexpr| n.head().and_then(kicad_rank);
    new.sort_by_cached_key(|x| (rank(&x.1), ticad_sexpr::to_compact(&without_uuids(&x.1)), x.0.clone()));
    for (_, node) in new {
        let Some(r) = rank(&node) else {
            out.push(node);
            continue;
        };
        let idx = match out.iter().rposition(|n| rank(n).is_some_and(|k| k <= r)) {
            Some(i) => i + 1,
            None => out.iter().position(|n| rank(n).is_some_and(|k| k > r)).unwrap_or(out.len()),
        };
        out.insert(idx, node);
    }
}

/// Produce the updated tree for `b`, starting from `orig` (the tree the board was loaded from).
/// Call [`unwritable`] first: a change it reports is not written here.
pub fn update_tree(orig: &Sexpr, orig_board: &Board, b: &Board) -> Sexpr {
    let items = orig.as_list().unwrap_or(&[]);
    // Legacy numbered nets?
    let mut legacy: Option<HashMap<String, u32>> = None;
    for n in orig.children("net") {
        if let (Some(Sexpr::Atom(num)), Some(name)) = (n.arg(0), n.arg(1)) {
            legacy.get_or_insert_with(HashMap::new).insert(name.as_str().unwrap_or("").to_owned(), num.parse().unwrap_or(0));
        }
    }
    let mut new_net_decls = Vec::new();
    if let Some(m) = &mut legacy {
        let mut next = m.values().copied().max().unwrap_or(0) + 1;
        for name in b.nets.iter() {
            if !m.contains_key(name) {
                m.insert(name.clone(), next);
                new_net_decls.push(l(vec![a("net"), a(next.to_string()), st(name)]));
                next += 1;
            }
        }
    }
    let nf = NetFmtHandle(NetFmt { legacy });
    let replaced = replaced_footprints(b);

    let orig_tracks: HashMap<&str, &Track> = orig_board.tracks.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let orig_vias: HashMap<&str, &Via> = orig_board.vias.iter().map(|v| (v.uuid.as_str(), v)).collect();
    let cur_tracks: HashMap<&str, &Track> = b.tracks.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let cur_vias: HashMap<&str, &Via> = b.vias.iter().map(|v| (v.uuid.as_str(), v)).collect();
    let cur_fps: HashMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let cur_zones: HashMap<&str, &Zone> = b.zones.iter().map(|z| (z.uuid.as_str(), z)).collect();
    let orig_texts: HashMap<&str, &annot::TextItem> = orig_board.texts.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let cur_texts: HashMap<&str, &annot::TextItem> = b.texts.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let orig_tables: HashMap<&str, &annot::Table> = orig_board.tables.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let cur_tables: HashMap<&str, &annot::Table> = b.tables.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let orig_zones: HashMap<&str, &Zone> = orig_board.zones.iter().map(|z| (z.uuid.as_str(), z)).collect();
    let orig_fps: HashMap<&str, &Footprint> = orig_board.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let orig_groups: HashMap<&str, &ticad_model::group::Group> = orig_board.groups.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let cur_groups: HashMap<&str, &ticad_model::group::Group> = b.groups.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let mut seen_groups: HashSet<String> = HashSet::new();
    let orig_generated: HashMap<&str, &ticad_model::group::Generated> = orig_board.generated.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let cur_generated: HashMap<&str, &ticad_model::group::Generated> = b.generated.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let mut seen_generated: HashSet<String> = HashSet::new();
    let orig_dims: HashMap<&str, &annot::Dimension> = orig_board.dimensions.iter().map(|d| (d.uuid.as_str(), d)).collect();
    // Refreshed copies: a dimension whose anchors moved is rewritten with its new end points.
    let cur_dims: HashMap<&str, annot::Dimension> = b
        .dimensions
        .iter()
        .map(|d| {
            let mut r = d.clone();
            r.refresh(b);
            (d.uuid.as_str(), r)
        })
        .collect();
    // Leaders, as the dimensions: refreshed copies, so a leader whose target moved is rewritten.
    let orig_leaders: HashMap<&str, &annot::Leader> = orig_board.leaders.iter().map(|l| (l.uuid.as_str(), l)).collect();
    let cur_leaders: HashMap<&str, annot::Leader> = b
        .leaders
        .iter()
        .map(|l| {
            let mut r = l.clone();
            r.refresh(b);
            (l.uuid.as_str(), r)
        })
        .collect();
    let orig_graphics: HashMap<&str, &Graphic> = orig_board.graphics.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let cur_graphics: HashMap<&str, &Graphic> = b.graphics.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let mut seen_graphics: HashSet<String> = HashSet::new();

    let mut out = Vec::with_capacity(items.len() + 16);
    let mut seen: HashSet<String> = HashSet::new();
    let mut last_net_decl = None;
    for it in items.iter() {
        let uuid = it.child_str("uuid").unwrap_or("");
        match it.head() {
            Some("net") => {
                out.push(it.clone());
                last_net_decl = Some(out.len());
            }
            Some("segment") | Some("arc") => {
                if let Some(t) = cur_tracks.get(uuid) {
                    seen.insert(uuid.to_owned());
                    if orig_tracks.get(uuid).is_some_and(|o| *o == *t) {
                        out.push(it.clone());
                    } else {
                        out.push(track_node(b, t, &nf));
                    }
                }
            }
            Some("via") => if let Some(v) = cur_vias.get(uuid) {
                seen.insert(uuid.to_owned());
                if orig_vias.get(uuid).is_some_and(|o| *o == *v && !drills_stale(&orig_board.stack, &b.stack, &v.padstack)) {
                    out.push(it.clone());
                } else {
                    out.push(via_node(b, v, &nf));
                }
            },
            // A group node is kept as loaded unless that group changed; a removed group is dropped.
            // Groups added since the load are placed after the loop.
            Some("group") => {
                let guuid = ticad_model::group::Group::from_node(it).uuid;
                let lock_changed = b.locks.contains(&guuid) != orig_board.locks.contains(&guuid);
                match (cur_groups.get(guuid.as_str()), orig_groups.get(guuid.as_str())) {
                    (Some(g), Some(o)) if g == o && !lock_changed => out.push(it.clone()),
                    (Some(g), _) => out.push(set_node_locked(g.to_node_for(b.version), b.locks.contains(&guuid), &[])),
                    (None, _) => {}
                }
                seen_groups.insert(guuid);
            }
            Some("generated") => {
                if let Some(parsed) = ticad_model::group::Generated::from_node(it) {
                    let guuid = parsed.uuid;
                    match (cur_generated.get(guuid.as_str()), orig_generated.get(guuid.as_str())) {
                        (Some(g), Some(o)) if g == o && g.kind == "tuning_pattern" => out.push(it.clone()),
                        (Some(g), _) if g.kind == "tuning_pattern" => out.push(g.to_node()),
                        _ => {}
                    }
                    seen_generated.insert(guuid);
                } else {
                    out.push(it.clone());
                }
            }
            // Board text: unchanged nodes copy through; a changed text is rewritten; a removed one
            // is dropped. A node this model does not read (or never read) stays as it is.
            Some("gr_text") | Some("gr_text_box") => match cur_texts.get(uuid) {
                Some(t) => {
                    seen.insert(uuid.to_owned());
                    let lock_changed = b.locks.contains(uuid) != orig_board.locks.contains(uuid);
                    if orig_texts.get(uuid).is_some_and(|o| *o == *t) && !lock_changed {
                        out.push(it.clone());
                    } else {
                        out.push(set_node_locked(t.to_node(), b.locks.contains(uuid), &["uuid", "effects", "render_cache"]));
                    }
                }
                None if orig_texts.contains_key(uuid) => {}
                None => out.push(it.clone()),
            },
            // A leader node is rewritten when the leader changed; a removed leader is dropped.
            // A dimension node (linear, radial, diameter, centre) is rewritten when its anchors
            // moved its end points or its kind changed; a node this model does not read (an
            // ordinate) stays as it is.
            Some("dimension") => match (cur_leaders.get(uuid), cur_dims.get(uuid)) {
                (Some(l), _) => {
                    seen.insert(uuid.to_owned());
                    let lock_changed = b.locks.contains(uuid) != orig_board.locks.contains(uuid);
                    if orig_leaders.get(uuid).is_some_and(|o| **o == *l) && !lock_changed {
                        out.push(it.clone());
                    } else {
                        out.push(set_node_locked(l.to_node(), b.locks.contains(uuid), &["uuid", "format", "style"]));
                    }
                }
                (None, Some(d)) => {
                    seen.insert(uuid.to_owned());
                    let lock_changed = b.locks.contains(uuid) != orig_board.locks.contains(uuid);
                    let node = if orig_dims.get(uuid).is_some_and(|o| **o == *d) {
                        annot::dimension::patch_style(it, &d.style)
                    } else {
                        patch_dimension_node(it, d)
                    };
                    out.push(if lock_changed {
                        set_node_locked(node, b.locks.contains(uuid), &["uuid", "format", "style"])
                    } else {
                        node
                    });
                }
                (None, None) if orig_leaders.contains_key(uuid) || orig_dims.contains_key(uuid) => {}
                (None, None) => out.push(it.clone()),
            },
            // Tables: as for board text. A loaded table is kept unless it changed or was removed.
            Some("table") => match cur_tables.get(uuid) {
                Some(t) => {
                    seen.insert(uuid.to_owned());
                    let lock_changed = b.locks.contains(uuid) != orig_board.locks.contains(uuid);
                    if orig_tables.get(uuid).is_some_and(|o| *o == *t) && !lock_changed {
                        out.push(it.clone());
                    } else {
                        out.push(set_node_locked(t.to_node(), b.locks.contains(uuid), &[]));
                    }
                }
                None if orig_tables.contains_key(uuid) => {}
                None => out.push(it.clone()),
            },
            Some("zone") => match (cur_zones.get(uuid), orig_zones.get(uuid)) {
                (Some(z), Some(o)) if z != o || b.locks.contains(uuid) != orig_board.locks.contains(uuid) => {
                    out.push(zone_node(b, &nf, z, Some((it, o))));
                }
                (None, Some(_)) => {} // removed
                _ => out.push(it.clone()),
            },
            Some("footprint") => match (cur_fps.get(uuid), orig_fps.get(uuid)) {
                (Some(f), Some(o)) => {
                    let mut n = if replaced.contains_key(uuid) {
                        replaced_node(b, &nf, f, &replaced[uuid])
                    } else if f == o && !f.pads.iter().any(|p| drills_stale(&orig_board.stack, &b.stack, &p.padstack)) {
                        it.clone()
                    } else {
                        patch_footprint_node(it, b, &nf, f, o, &orig_board.stack)
                    };
                    let models = b.model_paths.get(uuid);
                    if models != orig_board.model_paths.get(uuid)
                        && let Some(paths) = models
                    {
                        ticad_model::footprint::write_model_paths(&mut n, paths);
                    }
                    let poses = b.model_poses.get(uuid);
                    if poses != orig_board.model_poses.get(uuid)
                        && let Some(poses) = poses
                    {
                        ticad_model::model_pose::write_poses(&mut n, poses);
                    }
                    out.push(n);
                }
                (None, Some(_)) => {} // removed
                _ => out.push(it.clone()),
            },
            // Board graphics: a loaded graphic is kept unless it changed or was removed; a graphic
            // this writer cannot produce keeps its loaded node.
            Some(h) if h.starts_with("gr_") && orig_graphics.contains_key(uuid) => {
                if let Some(g) = cur_graphics.get(uuid) {
                    seen_graphics.insert(uuid.to_owned());
                    let lock_changed = b.locks.contains(uuid) != orig_board.locks.contains(uuid);
                    if orig_graphics.get(uuid).is_some_and(|o| *o == *g) && !lock_changed {
                        out.push(it.clone());
                    } else {
                        out.push(graphic_node(b, &nf, g, Some(it)).unwrap_or_else(|| it.clone()));
                    }
                }
            }
            _ => out.push(it.clone()),
        }
    }
    if let Some(p) = last_net_decl {
        for (k, d) in new_net_decls.into_iter().enumerate() {
            out.insert(p + k, d);
        }
    }
    // Items added since the load, each as its own node.
    let mut new: Vec<(String, Sexpr)> = Vec::new();
    for f in &b.footprints {
        if !orig_fps.contains_key(f.uuid.as_str()) {
            let node = match replaced.get(f.uuid.as_str()) {
                Some(r) => replaced_node(b, &nf, f, r),
                None => footprint_node(b, &nf, f),
            };
            new.push((f.uuid.clone(), node));
        }
    }
    for z in &b.zones {
        if !orig_zones.contains_key(z.uuid.as_str()) {
            new.push((z.uuid.clone(), zone_node(b, &nf, z, None)));
        }
    }
    for t in &b.tracks {
        if !seen.contains(&t.uuid) {
            new.push((t.uuid.clone(), track_node(b, t, &nf)));
        }
    }
    for v in &b.vias {
        if !seen.contains(&v.uuid) {
            new.push((v.uuid.clone(), via_node(b, v, &nf)));
        }
    }
    for g in &b.groups {
        if !seen_groups.contains(&g.uuid) {
            new.push((g.uuid.clone(), set_node_locked(g.to_node_for(b.version), b.locks.contains(&g.uuid), &[])));
        }
    }
    for g in &b.generated {
        if !seen_generated.contains(&g.uuid) && g.kind == "tuning_pattern" {
            new.push((g.uuid.clone(), g.to_node()));
        }
    }
    for t in &b.texts {
        if !seen.contains(&t.uuid) {
            new.push((t.uuid.clone(), set_node_locked(t.to_node(), b.locks.contains(&t.uuid), &["uuid", "effects", "render_cache"])));
        }
    }
    for d in &b.dimensions {
        if !seen.contains(&d.uuid)
            && let Some(r) = cur_dims.get(d.uuid.as_str())
        {
            new.push((d.uuid.clone(), set_node_locked(r.to_node(), b.locks.contains(&d.uuid), &["uuid", "format", "style"])));
        }
    }
    for l in b.leaders.iter() {
        if !seen.contains(&l.uuid)
            && let Some(r) = cur_leaders.get(l.uuid.as_str())
        {
            new.push((l.uuid.clone(), set_node_locked(r.to_node(), b.locks.contains(&l.uuid), &["uuid", "format", "style"])));
        }
    }
    for t in &b.tables {
        if !seen.contains(&t.uuid) && !orig_tables.contains_key(t.uuid.as_str()) {
            new.push((t.uuid.clone(), set_node_locked(t.to_node(), b.locks.contains(&t.uuid), &[])));
        }
    }
    for g in &b.graphics {
        if !seen_graphics.contains(&g.uuid) && !orig_graphics.contains_key(g.uuid.as_str())
            && let Some(n) = graphic_node(b, &nf, g, None)
        {
            new.push((g.uuid.clone(), n));
        }
    }
    place_new(&mut out, new);
    let mut root = Sexpr::List(out);
    // Anchors live in the board's extension properties (see annot::dimension).
    let write_dim_defaults = b.dim_defaults != orig_board.dim_defaults || ticad_model::ext::get_value(&root, "dimstyle.default").is_some();
    let _ = annot::dimension::write_with_defaults(b, &mut root, write_dim_defaults);
    let _ = annot::leader::write(b, &mut root);
    if ticad_model::layerdefs::changed(orig_board, b) {
        // Only fails on a non-list root, which `orig` never is.
        let _ = ticad_model::layerdefs::write(b, &mut root);
    }
    if ticad_model::grid::changed(orig_board, b) {
        let _ = ticad_model::grid::write(b, &mut root);
    }
    if ticad_model::guides::changed(orig_board, b) {
        let _ = ticad_model::guides::write(b, &mut root);
    }
    if ticad_model::bundle::changed(orig_board, b) {
        let _ = ticad_model::bundle::write(b, &mut root);
    }
    if ticad_model::via_structure::changed(orig_board, b) {
        let _ = ticad_model::via_structure::write(b, &mut root);
    }
    if ticad_model::sheet::changed(orig_board, b) {
        let _ = ticad_model::sheet::write(b, &mut root);
    }
    if ticad_model::stack::changed(orig_board, b) {
        let _ = ticad_model::stack::write(b, &mut root);
    }
    if ticad_model::variant::changed(orig_board, b) {
        let _ = ticad_model::variant::write(b, &mut root);
    }
    if ticad_model::area::changed(orig_board, b) {
        let _ = ticad_model::area::write(b, &mut root);
    }
    if ticad_model::footprint::lib_texts_changed(orig_board, b) {
        let _ = ticad_model::footprint::write_lib_texts(b, &mut root);
    }
    if ticad_model::footprint::never_moved_changed(orig_board, b) {
        let _ = ticad_model::footprint::write_never_moved(b, &mut root);
    }
    if ticad_model::mech_owner::changed(orig_board, b) {
        let _ = ticad_model::mech_owner::write(b, &mut root);
    }
    if ticad_model::defaults::zone_defaults_changed(orig_board, b) {
        let _ = ticad_model::defaults::write_zone_defaults(b, &mut root);
    }
    if ticad_model::fab::changed(orig_board, b) {
        let _ = ticad_model::fab::write(b, &mut root);
    }
    if ticad_model::annot::vars::changed(orig_board, b) {
        let _ = ticad_model::annot::vars::write(b, &mut root);
    }
    if ticad_model::region::changed(orig_board, b) {
        let _ = ticad_model::region::write(b, &mut root);
    }
    if ticad_model::diffpair::changed(orig_board, b) {
        let _ = ticad_model::diffpair::write(b, &mut root);
    }
    if ticad_model::items::changed(orig_board, b) {
        let _ = ticad_model::items::write(b, &mut root);
    }
    if ticad_model::drill_info::changed(orig_board, b) {
        let _ = ticad_model::drill_info::write(b, &mut root);
    }
    if ticad_model::pinpair::changed(orig_board, b) {
        let _ = ticad_model::pinpair::write(b, &mut root);
    }
    if ticad_model::padstack::vias_changed(orig_board, b) {
        let _ = ticad_model::padstack::write_board(b, &mut root);
    }
    if ticad_model::padstack::drills_changed(orig_board, b) {
        let _ = ticad_model::padstack::write_drills(b, &mut root);
    }
    if ticad_model::rule_sets::changed(orig_board, b) {
        let _ = ticad_model::rule_sets::write(b, &mut root);
    }
    if ticad_model::drc_config::changed(orig_board, b) {
        let _ = ticad_model::drc_config::write(b, &mut root);
    }
    if ticad_model::rule_origins::changed(orig_board, b) {
        let _ = ticad_model::rule_origins::write(b, &mut root);
    }
    if ticad_model::swap_log::changed(orig_board, b) {
        let _ = ticad_model::swap_log::write(b, &mut root);
    }
    if ticad_model::sim_setup::changed(orig_board, b) {
        let _ = ticad_model::sim_setup::write(b, &mut root);
    }
    if ticad_model::waivers::changed(orig_board, b) {
        let _ = ticad_model::waivers::write(b, &mut root);
    }
    if ticad_model::netgroup::changed(orig_board, b) {
        let _ = ticad_model::netgroup::write(b, &mut root);
    }
    if ticad_model::wire_bond::changed(orig_board, b) {
        let _ = ticad_model::wire_bond::write(b, &mut root);
    }
    patch_setup_mask_paste(orig_board, b, &mut root);
    if orig.child("layers").is_none() && root != *orig {
        // Saved from a skeleton (a minimal file, or an imported board): KiCad needs the header
        // sections the skeleton lacks, whatever the edits touched.
        complete_header(b, &mut root);
    }
    order_new_header(orig, &mut root);
    root
}

/// KiCad's order of the header sections at the top of a board file, which precede every item.
fn header_rank(head: &str) -> Option<u8> {
    Some(match head {
        "version" => 0,
        "generator" | "host" => 1,
        "generator_version" => 2,
        "general" => 3,
        "paper" | "page" => 4,
        "title_block" => 5,
        "layers" => 6,
        "setup" => 7,
        "property" => 8,
        "net" => 9,
        _ => return None,
    })
}

/// Add the header sections a skeleton tree lacks: the layer table, `(general)` with the board
/// thickness, and `(paper)`. KiCad rejects a board without its layer table.
fn complete_header(b: &Board, root: &mut Sexpr) {
    if root.child("layers").is_none() || root.child("layers").is_some_and(|ls| ls.args().is_empty()) {
        let _ = ticad_model::layerdefs::write(b, root);
    }
    if root.child("paper").is_none() {
        let _ = ticad_model::sheet::write(b, root);
    }
    if root.child("general").is_none()
        && let Some(top) = root.as_list_mut()
    {
        // A stack without a dielectric is no board stack (a skeleton's): KiCad's default then.
        let has_core = b.stack.layers.iter().any(|x| x.kind == ticad_model::stack::StackKind::Dielectric);
        let t = if has_core { b.stack.total_thickness() } else { 1_600_000 };
        top.push(l(vec![a("general"), l(vec![a("thickness"), a(fmt_mm(t))]), l(vec![a("legacy_teardrops"), a("no")])]));
    }
}

/// Move the header sections the writers added (absent from `orig`, so appended after the items
/// or wherever a writer put them) to their place in KiCad's order: KiCad reads the layer table
/// before any item that names a layer and refuses a file that has it after them. Sections that
/// were in `orig` stay where they were, so an unchanged board is written byte for byte.
fn order_new_header(orig: &Sexpr, root: &mut Sexpr) {
    let had: HashSet<&str> = orig.args().iter().filter_map(Sexpr::head).filter(|h| header_rank(h).is_some()).collect();
    let Some(top) = root.as_list_mut() else { return };
    let is_new = |n: &Sexpr| n.head().is_some_and(|h| header_rank(h).is_some() && !had.contains(h));
    if !top.iter().skip(1).any(is_new) {
        return;
    }
    let mut moved = Vec::new();
    let mut i = 1;
    while i < top.len() {
        if is_new(&top[i]) {
            moved.push(top.remove(i));
        } else {
            i += 1;
        }
    }
    let rank = |n: &Sexpr| n.head().and_then(header_rank);
    moved.sort_by_key(|n| rank(n));
    for node in moved {
        let r = rank(&node);
        let lead_end = top.iter().skip(1).position(|n| rank(n).is_none()).map_or(top.len(), |p| p + 1);
        let pos = (1..lead_end).rev().find(|&i| rank(&top[i]) <= r).map_or(1, |i| i + 1);
        top.insert(pos, node);
    }
}

fn patch_setup_mask_paste(orig: &Board, b: &Board, root: &mut Sexpr) {
    let (ro, rb) = (&orig.rules, &b.rules);
    let mask_changed = ro.pad_to_mask != rb.pad_to_mask;
    let web_changed = ro.min_mask_web != rb.min_mask_web;
    let paste_changed = ro.pad_to_paste != rb.pad_to_paste;
    let ratio_changed = ro.pad_to_paste_ratio != rb.pad_to_paste_ratio;
    let tent_changed = ro.tent_vias_front != rb.tent_vias_front || ro.tent_vias_back != rb.tent_vias_back;
    if !(mask_changed || web_changed || paste_changed || ratio_changed || tent_changed) {
        return;
    }
    let Some(top) = root.as_list_mut() else { return };
    let pos = match top.iter().position(|c| c.is("setup")) {
        Some(p) => p,
        None => {
            let p = top.iter().position(|c| c.is("layers")).map_or(top.len().min(4), |i| i + 1);
            top.insert(p, l(vec![a("setup")]));
            p
        }
    };
    let Some(items) = top[pos].as_list_mut() else { return };
    let upsert = |items: &mut Vec<Sexpr>, key: &str, node: Sexpr| {
        if let Some(i) = items.iter().position(|c| c.is(key)) {
            items[i] = node;
        } else {
            items.push(node);
        }
    };
    if mask_changed {
        upsert(items, "pad_to_mask_clearance", l(vec![a("pad_to_mask_clearance"), a(fmt_mm(rb.pad_to_mask))]));
    }
    if web_changed {
        upsert(items, "solder_mask_min_width", l(vec![a("solder_mask_min_width"), a(fmt_mm(rb.min_mask_web))]));
    }
    if paste_changed {
        upsert(items, "pad_to_paste_clearance", l(vec![a("pad_to_paste_clearance"), a(fmt_mm(rb.pad_to_paste))]));
    }
    if ratio_changed {
        upsert(items, "pad_to_paste_clearance_ratio", l(vec![a("pad_to_paste_clearance_ratio"), a(fmt_ratio(rb.pad_to_paste_ratio))]));
    }
    if tent_changed {
        let nested = items
            .iter()
            .find(|c| c.is("tenting"))
            .is_some_and(|t| t.child("front").is_some() || t.child("back").is_some());
        let node = if nested {
            let yn = |v| if v { "yes" } else { "no" };
            l(vec![
                a("tenting"),
                l(vec![a("front"), a(yn(rb.tent_vias_front))]),
                l(vec![a("back"), a(yn(rb.tent_vias_back))]),
            ])
        } else {
            let mut t = vec![a("tenting")];
            if rb.tent_vias_front {
                t.push(a("front"));
            }
            if rb.tent_vias_back {
                t.push(a("back"));
            }
            l(t)
        };
        upsert(items, "tenting", node);
    }
}

/// The changes in `b` against `orig` that the writers cannot express, one message each.
/// A save refuses to write when this is not empty, so nothing is silently dropped from the file.
///
/// Written: every item kind, added, changed or removed, and the settings. Refused: an edit of a
/// board graphic that is text, a custom pad shape's primitives, a footprint text that is not a
/// field, and a change to items that share one uuid (the node of the changed one cannot be told
/// apart).
pub fn unwritable(orig: &Board, b: &Board) -> Vec<String> {
    let mut out = Vec::new();
    let orig_graphics: HashMap<&str, &Graphic> = orig.graphics.iter().map(|g| (g.uuid.as_str(), g)).collect();
    fn group<'a, T: 'a>(items: impl Iterator<Item = &'a T>, uuid: impl Fn(&T) -> &str) -> HashMap<&'a str, Vec<&'a T>> {
        let mut m: HashMap<&str, Vec<&T>> = HashMap::new();
        for x in items {
            m.entry(uuid(x)).or_default().push(x);
        }
        m
    }
    let (ofp, bfp) = (group(orig.footprints.iter(), |f| &f.uuid), group(b.footprints.iter(), |f| &f.uuid));
    let replaced = replaced_footprints(b);
    for (uuid, now) in &bfp {
        let was = ofp.get(uuid).map_or(&[][..], Vec::as_slice);
        if now.len() > 1 || was.len() > 1 {
            if now.len() != was.len() || now.iter().zip(was).any(|(x, y)| x != y) {
                out.push(format!("footprints share the uuid \"{uuid}\" and one of them changed; it cannot be told which"));
            }
            continue;
        }
        let f = now[0];
        // A replaced footprint is written from its replacement node, so it is compared with that.
        if let Some((_, base)) = replaced.get(uuid) {
            if f != base && let Err(why) = footprint_writable(Some(base), f) {
                out.push(format!("footprint {}: {why}", f.uuid));
            }
            continue;
        }
        match was.first() {
            None => {
                if let Err(why) = footprint_writable(None, f) {
                    out.push(format!("footprint {}: {why}", f.uuid));
                }
            }
            Some(o) if *o == f => {}
            Some(o) => {
                if let Err(why) = footprint_writable(Some(o), f) {
                    out.push(format!("footprint {}: {why}", f.uuid));
                }
            }
        }
    }
    let (oz, bz) = (group(orig.zones.iter(), |z| &z.uuid), group(b.zones.iter(), |z| &z.uuid));
    for (uuid, now) in &bz {
        let was = oz.get(uuid).map_or(&[][..], Vec::as_slice);
        if (now.len() > 1 || was.len() > 1) && (now.len() != was.len() || now.iter().zip(was).any(|(x, y)| x != y)) {
            out.push(format!("zones share the uuid \"{uuid}\" and one of them changed; it cannot be told which"));
        }
    }
    for g in &b.graphics {
        if matches!(g.geom, GraphicGeom::Text { .. }) && orig_graphics.get(g.uuid.as_str()).is_none_or(|o| *o != g) {
            out.push(format!("graphic {}: a text graphic cannot be written", g.uuid));
        }
    }
    out
}

/// Whether the footprint `f`, as changed from `o` (`None` for a new one), can be written. Pads,
/// drawings, fields, texts, settings and the pose are all written. The string of a text must be
/// the same (a move or a flip carries the text; its string is not written yet), and the changed
/// primitives of a custom pad shape are written only for a new footprint.
fn footprint_writable(o: Option<&Footprint>, f: &Footprint) -> Result<(), String> {
    let custom = |p: &Pad| matches!(p.shape, PadShape::Custom { .. });
    match o {
        // Every pad of a new footprint is written whole, custom primitives included.
        None => Ok(()),
        Some(o) => {
            let m = match_by_uuid(&o.pads, &f.pads, |p| &p.uuid);
            for (p, mi) in f.pads.iter().zip(&m) {
                if custom(p) && mi.is_none_or(|i| o.pads[i].shape != p.shape) {
                    return Err(format!("pad {}: a custom pad shape cannot be written", p.number));
                }
            }
            fn texts(x: &Footprint) -> Vec<&Graphic> {
                x.graphics.iter().filter(|g| is_text(g)).collect()
            }
            let text_of = |g: &Graphic| match &g.geom {
                GraphicGeom::Text { item, .. } => item.text.clone(),
                _ => String::new(),
            };
            let (ot, ft) = (texts(o), texts(f));
            // A visible field's text is written at its field position, so it may move on its own.
            let o_fields = o.fields_for_save();
            let fields = f.fields_for_save();
            // The texts to check one by one: when unchanged in count/text/uuid, pair directly;
            // otherwise pair user texts by uuid (allowing newly added user texts with a uuid)
            // and require field text changes to come from field visibility edits.
            let is_o_field = |g: &Graphic| o_fields.iter().any(|x| x.text == text_of(g) && x.layer == g.layer);
            let is_f_field = |g: &Graphic| fields.iter().any(|x| x.text == text_of(g) && x.layer == g.layer);
            let pairs: Vec<(&Graphic, &Graphic)> = if ot.len() == ft.len()
                && ot.iter().zip(&ft).all(|(a, b)| text_of(a) == text_of(b) && a.uuid == b.uuid)
            {
                ot.iter().copied().zip(ft.iter().copied()).collect()
            } else {
                let user_o: Vec<&Graphic> = ot.iter().copied().filter(|g| !is_o_field(g)).collect();
                let user_f: Vec<&Graphic> = ft.iter().copied().filter(|g| !is_f_field(g)).collect();
                let field_o_cnt = ot.iter().filter(|g| is_o_field(g)).count();
                let field_f_cnt = ft.iter().filter(|g| is_f_field(g)).count();
                if field_o_cnt != field_f_cnt && fields == o_fields {
                    return Err("a footprint text was added or removed; texts are written as fields".into());
                }
                if user_o.len() == user_f.len()
                    && user_o.iter().zip(&user_f).all(|(a, b)| a.uuid == b.uuid)
                {
                    user_o.into_iter().zip(user_f).collect()
                } else {
                    let mut pairs = Vec::new();
                    let mut matched_o = vec![false; user_o.len()];
                    for fg in &user_f {
                        if !fg.uuid.is_empty() {
                            if let Some(i) = user_o
                                .iter()
                                .enumerate()
                                .position(|(i, eg)| !matched_o[i] && eg.uuid == fg.uuid)
                            {
                                matched_o[i] = true;
                                pairs.push((user_o[i], *fg));
                            }
                        } else if let Some(i) = user_o.iter().enumerate().position(|(i, eg)| {
                            !matched_o[i] && eg.uuid.is_empty() && text_of(eg) == text_of(fg)
                        }) {
                            matched_o[i] = true;
                            pairs.push((user_o[i], *fg));
                        } else {
                            return Err("a footprint text was added without a uuid; texts are written as fields".into());
                        }
                    }
                    if pairs.len() != user_o.len() {
                        return Err("a footprint text was removed; texts are written as fields".into());
                    }
                    pairs
                }
            };
            for (eg, fg) in pairs {
                // The string is what must stay the same. The layer, mirror, justification, position
                // and angle of a text are written as KiCad writes them (`patch_footprint_texts`),
                // from the text node with the same uuid. A text without a uuid (a KiCad 7 file
                // names its texts by `tstamp`) has no node that can be found again, so a change to
                // one is refused rather than dropped. A field's text is written by the field patch.
                if text_of(eg) != text_of(fg) {
                    return Err("a footprint text changed; its text cannot be written yet".into());
                }
                // The text angle turns with the footprint (`patch_footprint` writes that), so
                // it is compared relative to the footprint's own angle.
                let (mut le, mut lf) = (localize(eg, o.pos, o.angle), localize(fg, f.pos, f.angle));
                if let (GraphicGeom::Text { item: ie, .. }, GraphicGeom::Text { item: i2, .. }) = (&mut le.geom, &mut lf.geom) {
                    let period = if i2.style.keep_upright { 180.0 } else { 360.0 };
                    let d = (i2.angle - f.angle) - (ie.angle - o.angle);
                    let same = (d + period / 2.0).rem_euclid(period) - period / 2.0;
                    ie.angle = 0.0;
                    i2.angle = if same.abs() < 1e-3 { 0.0 } else { same };
                    // The localized position is compared with the tolerance `geom_key` uses: a
                    // rotation and its inverse leave the nanometre of rounding, which is no move.
                    if ie.at.dist(i2.at) <= 2.0 {
                        i2.at = ie.at;
                    }
                }
                let moved = le != lf;
                if moved && fg.uuid.is_empty() && !is_f_field(fg) {
                    return Err(format!("text \"{}\" has no uuid (tstamp), so its layer, mirror, justification, position or angle cannot be written", text_of(fg)));
                }
            }
            Ok(())
        }
    }
}

// ---- node editing helpers ----

/// True when `h` is one of `heads`; an entry ending in `_` matches by prefix.
fn head_in(h: &str, heads: &[&str]) -> bool {
    heads.iter().any(|t| if t.ends_with('_') { h.starts_with(t) } else { h == *t })
}

/// Set the children of `node` named `heads` to `new`: the first existing one is replaced by all of
/// `new` and the others are dropped. With none present `new` goes before the first child named in
/// `tail`, or last. An empty `new` removes the children.
fn put(node: &mut Sexpr, heads: &[&str], new: Vec<Sexpr>, tail: &[&str]) {
    let Some(v) = node.as_list_mut() else { return };
    let is = |c: &Sexpr| c.head().is_some_and(|h| heads.contains(&h));
    let at = match (1..v.len()).find(|&i| is(&v[i])) {
        Some(i) => {
            let mut k = i;
            while k < v.len() {
                if is(&v[k]) {
                    v.remove(k);
                } else {
                    k += 1;
                }
            }
            i
        }
        None => (1..v.len()).find(|&i| v[i].head().is_some_and(|h| head_in(h, tail))).unwrap_or(v.len()),
    };
    v.splice(at..at, new);
}

fn yes_node(head: &str) -> Sexpr {
    l(vec![a(head), a("yes")])
}

fn node_has_locked(n: &Sexpr) -> bool {
    match n.child("locked") {
        Some(c) => c.arg(0).and_then(|a| a.as_str()).is_none_or(|s| s == "yes"),
        None => n.has_flag("locked"),
    }
}

fn set_node_locked(mut n: Sexpr, locked: bool, tail: &[&str]) -> Sexpr {
    if !locked && !node_has_locked(&n) {
        return n;
    }
    if let Some(v) = n.as_list_mut() {
        v.retain(|c| c.as_str() != Some("locked"));
    }
    put(&mut n, &["locked"], if locked { vec![yes_node("locked")] } else { vec![] }, tail);
    n
}

/// Set the position and/or the angle of an `(at x y [angle])` child, keeping the rest. A zero
/// angle is not written.
fn set_at(node: &mut Sexpr, pos: Option<Point>, angle: Option<f64>) {
    if node.child("at").is_none() {
        put(node, &["at"], vec![l(vec![a("at"), a("0"), a("0")])], &[]);
    }
    let list = node.child_mut("at").and_then(Sexpr::as_list_mut).unwrap();
    while list.len() < 3 {
        list.push(a("0"));
    }
    if let Some(p) = pos {
        list[1] = a(fmt_mm(p.x));
        list[2] = a(fmt_mm(p.y));
    }
    if let Some(r) = angle {
        list.truncate(3);
        if r != 0.0 {
            list.push(a(fmt_angle(r)));
        }
    }
}

/// A float the way KiCad writes a ratio: up to six decimals, trailing zeros trimmed.
/// Femtoseconds as the picoseconds KiCad's `die_delay` holds, with no trailing zeros.
fn fmt_ps(fs: i64) -> String {
    let (whole, frac) = (fs / 1000, (fs % 1000).abs());
    if frac == 0 {
        whole.to_string()
    } else {
        let sign = if fs < 0 && whole == 0 { "-" } else { "" };
        format!("{sign}{whole}.{frac:03}").trim_end_matches('0').to_owned()
    }
}

fn fmt_ratio(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}

fn pts_node(pts: &[Point]) -> Sexpr {
    let mut p = vec![a("pts")];
    p.extend(pts.iter().map(|q| xy("xy", *q)));
    l(p)
}

/// The names of a layer set as `(layers ...)` holds them: wildcards where the set has both sides.
fn layer_names(set: LayerSet, copper: LayerSet) -> Vec<Sexpr> {
    let mut rest = set;
    let mut out = Vec::new();
    if !copper.is_empty() && set.intersect(copper) == copper {
        out.push(st("*.Cu"));
        for c in copper.iter() {
            rest.remove(c);
        }
    }
    for (f, bk, wild) in [
        (LayerId::F_MASK, LayerId::B_MASK, "*.Mask"),
        (LayerId::F_PASTE, LayerId::B_PASTE, "*.Paste"),
        (LayerId::F_SILKS, LayerId::B_SILKS, "*.SilkS"),
        (LayerId::F_ADHES, LayerId::B_ADHES, "*.Adhes"),
        (LayerId::F_CRTYD, LayerId::B_CRTYD, "*.CrtYd"),
        (LayerId::F_FAB, LayerId::B_FAB, "*.Fab"),
    ] {
        if rest.contains(f) && rest.contains(bk) {
            out.push(st(wild));
            rest.remove(f);
            rest.remove(bk);
        }
    }
    out.extend(rest.iter().map(|x| st(x.name())));
    out
}

// ---- zones ----

const ZONE_TAIL: [&str; 2] = ["polygon", "filled_polygon"];

/// The keepout node a zone is written with: its flags, or none for a copper zone. A height area,
/// step-stencil zone or room with no flags still needs the node, or KiCad would fill it as copper. The keep-in and
/// height marks themselves are stored on the board (see `ticad_model::area`).
fn zone_flags(k: Option<&Keepout>, room: bool) -> Option<Keepout> {
    k.filter(|k| k.tracks || k.vias || k.pads || k.copperpour || k.footprints || k.height.is_some() || k.stencil.is_some() || room)
        .map(|k| Keepout { keep_in: None, height: None, stencil: None, ..k.clone() })
}

/// The zone node for `z`. With `loaded` (the node and the zone it was read as) only what changed
/// is rewritten and every other child, including ones this model does not read, stays; without it
/// the whole node is written in KiCad's order.
fn zone_node(b: &Board, nf: &NetFmtHandle, z: &Zone, loaded: Option<(&Sexpr, &Zone)>) -> Sexpr {
    let (mut n, o) = match loaded {
        Some((n, o)) => (n.clone(), Some(o)),
        None => (l(vec![a("zone")]), None),
    };
    let ch = |f: &dyn Fn(&Zone) -> bool| o.is_none_or(f);
    let name = b.net_name(z.net);
    if ch(&|o| o.net != z.net) {
        put(&mut n, &["net"], vec![nf.0.node(name)], &ZONE_TAIL);
        put(&mut n, &["net_name"], vec![l(vec![a("net_name"), st(name)])], &ZONE_TAIL);
    }
    if ch(&|o| o.layers != z.layers) {
        let mut names = layer_names(z.layers, LayerSet::EMPTY);
        let node = if names.len() == 1 { l(vec![a("layer"), names.remove(0)]) } else { l([vec![a("layers")], names].concat()) };
        put(&mut n, &["layer", "layers"], vec![node], &ZONE_TAIL);
    }
    if o.is_none() {
        put(&mut n, &["uuid"], vec![l(vec![a("uuid"), st(&z.uuid)])], &ZONE_TAIL);
    }
    if ch(&|o| o.name != z.name) {
        put(&mut n, &["name"], vec![l(vec![a("name"), st(&z.name)])], &ZONE_TAIL);
    }
    if o.is_none() {
        put(&mut n, &["hatch"], vec![l(vec![a("hatch"), a("edge"), a("0.5")])], &ZONE_TAIL);
    }
    if ch(&|o| o.priority != z.priority) {
        let v = if z.priority > 0 { vec![l(vec![a("priority"), a(z.priority.to_string())])] } else { vec![] };
        put(&mut n, &["priority"], v, &ZONE_TAIL);
    }
    if ch(&|o| o.pad_connection != z.pad_connection || o.clearance != z.clearance) {
        let mut cp = vec![a("connect_pads")];
        match z.pad_connection {
            ZoneConnection::Full => cp.push(a("yes")),
            ZoneConnection::None => cp.push(a("no")),
            ZoneConnection::ThtThermal => cp.push(a("thru_hole_only")),
            ZoneConnection::Thermal => {}
        }
        cp.push(l(vec![a("clearance"), a(fmt_mm(z.clearance))]));
        put(&mut n, &["connect_pads"], vec![l(cp)], &ZONE_TAIL);
    }
    if ch(&|o| o.min_thickness != z.min_thickness) {
        put(&mut n, &["min_thickness"], vec![l(vec![a("min_thickness"), a(fmt_mm(z.min_thickness))])], &ZONE_TAIL);
    }
    let room = b.rooms.contains_key(&z.uuid);
    if ch(&|o| zone_flags(o.keepout.as_ref(), room) != zone_flags(z.keepout.as_ref(), room)) {
        let v = match zone_flags(z.keepout.as_ref(), room) {
            Some(k) => {
                let allow = |on: bool| a(if on { "not_allowed" } else { "allowed" });
                vec![l(vec![
                    a("keepout"),
                    l(vec![a("tracks"), allow(k.tracks)]),
                    l(vec![a("vias"), allow(k.vias)]),
                    l(vec![a("pads"), allow(k.pads)]),
                    l(vec![a("copperpour"), allow(k.copperpour)]),
                    l(vec![a("footprints"), allow(k.footprints)]),
                ])]
            }
            None => vec![],
        };
        put(&mut n, &["keepout"], v, &ZONE_TAIL);
    }
    patch_zone_fill(&mut n, z, o, b.zone_fill_styles.get(&z.uuid));
    if ch(&|o| o.teardrop != z.teardrop) {
        let v = if z.teardrop {
            let td_type = b
                .generated
                .iter()
                .find(|g| g.kind == "teardrop" && g.members.iter().any(|m| m == &z.uuid))
                .and_then(|g| g.params.iter().find(|p| p.is("type")))
                .and_then(|p| p.arg(0))
                .and_then(Sexpr::as_str)
                .unwrap_or("padvia");
            vec![l(vec![a("attr"), l(vec![a("teardrop"), l(vec![a("type"), a(td_type)])])])]
        } else {
            vec![]
        };
        put(&mut n, &["attr"], v, &ZONE_TAIL);
    }
    if ch(&|o| o.outline != z.outline) {
        let rings = z.outline.iter().map(|r| l(vec![a("polygon"), pts_node(r)])).collect();
        put(&mut n, &["polygon"], rings, &["filled_polygon"]);
    }
    if ch(&|o| o.fills != z.fills) {
        let fills = z.fills.iter().map(|(ly, pts)| l(vec![a("filled_polygon"), l(vec![a("layer"), st(ly.name())]), pts_node(pts)])).collect();
        put(&mut n, &["filled_polygon"], fills, &[]);
    }
    let locked = b.locks.contains(&z.uuid);
    if locked != node_has_locked(&n) {
        if let Some(v) = n.as_list_mut() {
            v.retain(|c| c.as_str() != Some("locked"));
        }
        put(&mut n, &["locked"], if locked { vec![yes_node("locked")] } else { vec![] }, &ZONE_TAIL);
    }
    n
}

/// A loaded dimension node with its `type`, `pts`, `height`, `orientation` and `prefix` replaced by
/// the current ones, so that a changed kind is written, and its style fields brought into line (see
/// [`annot::dimension::patch_style`]). A loaded prefix (KiCad's `4x ∅`, say) is kept while the kind
/// is the same. Every other child (`gr_text`, `format`, `locked`, ...) stays as loaded.
fn patch_dimension_node(orig: &Sexpr, d: &annot::Dimension) -> Sexpr {
    let fresh = d.to_node();
    let mut n = orig.clone();
    for name in ["type", "pts", "height"] {
        if let Some(v) = fresh.child(name) {
            set_child(&mut n, name, v.clone());
        }
    }
    match fresh.child("orientation") {
        Some(v) => set_child(&mut n, "orientation", v.clone()),
        None => remove_child(&mut n, "orientation"),
    }
    if annot::Dimension::from_node(orig).map(|o| o.kind) != Some(d.kind) {
        // KiCad keeps the prefix inside `(format ...)`; there is no top-level prefix.
        remove_child(&mut n, "prefix");
        let prefix = fresh.child("format").and_then(|f| f.child("prefix")).cloned();
        if n.child("format").is_none() {
            if let Some(p) = &prefix {
                set_child(&mut n, "format", Sexpr::list(vec![Sexpr::atom("format"), p.clone()]));
            }
        } else {
            match &prefix {
                Some(p) => {
                    if let Some(f) = n.child_mut("format") {
                        set_child(f, "prefix", p.clone());
                    }
                }
                None => {
                    if let Some(f) = n.child_mut("format") {
                        remove_child(f, "prefix");
                    }
                }
            }
        }
    }
    annot::dimension::patch_style(&n, &d.style)
}

/// Replaces the first child named `name` of the list `n`, or appends `v` when there is none.
fn set_child(n: &mut Sexpr, name: &str, v: Sexpr) {
    match n.child_mut(name) {
        Some(c) => *c = v,
        None => {
            if let Some(items) = n.as_list_mut() {
                items.push(v);
            }
        }
    }
}

/// Removes every child named `name` of the list `n`.
fn remove_child(n: &mut Sexpr, name: &str) {
    if let Some(items) = n.as_list_mut() {
        items.retain(|x| x.head() != Some(name));
    }
}

/// The `(fill ...)` node: its flag, thermal values, smoothing and island settings, each written
/// only when changed. For new zones with a hatched `ZoneFillStyle`, also writes KiCad's
/// `(mode hatch)`, `(hatch_thickness ..)`, `(hatch_gap ..)`, and `(hatch_orientation ..)`.
/// Other children of a loaded node (`mode`, `hatch_*`) stay.
fn patch_zone_fill(n: &mut Sexpr, z: &Zone, o: Option<&Zone>, style: Option<&ticad_model::defaults::ZoneFillStyle>) {
    let ch = |f: &dyn Fn(&Zone) -> bool| o.is_none_or(f);
    let write_hatch = o.is_none() && style.is_some_and(|s| s.fill_mode == ticad_model::defaults::ZoneFillMode::Hatch);
    if !write_hatch
        && !ch(&|o| {
            o.filled != z.filled
                || o.thermal_gap != z.thermal_gap
                || o.thermal_bridge_width != z.thermal_bridge_width
                || o.smoothing != z.smoothing
                || o.island_removal != z.island_removal
                || o.min_island_area != z.min_island_area
        })
    {
        return;
    }
    if n.child("fill").is_none() {
        put(n, &["fill"], vec![l(vec![a("fill")])], &ZONE_TAIL);
    }
    let f = n.child_mut("fill").unwrap();
    if ch(&|o| o.filled != z.filled) {
        let items = f.as_list_mut().unwrap();
        items.retain(|x| !matches!(x.as_str(), Some("yes" | "no")));
        if z.filled {
            items.insert(1, a("yes"));
        }
    }
    let num = |head: &str, v: Nm| vec![l(vec![a(head), a(fmt_mm(v))])];
    if ch(&|o| o.thermal_gap != z.thermal_gap) {
        put(f, &["thermal_gap"], num("thermal_gap", z.thermal_gap), &[]);
    }
    if ch(&|o| o.thermal_bridge_width != z.thermal_bridge_width) {
        put(f, &["thermal_bridge_width"], num("thermal_bridge_width", z.thermal_bridge_width), &[]);
    }
    if ch(&|o| o.smoothing != z.smoothing) {
        let (sm, rad) = match &z.smoothing {
            Some((k, r)) => (vec![l(vec![a("smoothing"), a(k)])], num("radius", *r)),
            None => (vec![], vec![]),
        };
        put(f, &["smoothing"], sm, &[]);
        put(f, &["radius"], rad, &[]);
    }
    if ch(&|o| o.island_removal != z.island_removal) {
        let v = if z.island_removal != 0 { vec![l(vec![a("island_removal_mode"), a(z.island_removal.to_string())])] } else { vec![] };
        put(f, &["island_removal_mode"], v, &[]);
    }
    if ch(&|o| o.island_removal != z.island_removal || o.min_island_area != z.min_island_area) {
        let v = if z.island_removal == 2 || z.min_island_area != 10.0 { vec![l(vec![a("island_area_min"), a(fmt_angle(z.min_island_area))])] } else { vec![] };
        put(f, &["island_area_min"], v, &[]);
    }
    if write_hatch && let Some(s) = style {
        put(f, &["mode"], vec![l(vec![a("mode"), a("hatch")])], &[]);
        put(f, &["hatch_thickness"], num("hatch_thickness", s.hatch_width), &[]);
        put(f, &["hatch_gap"], num("hatch_gap", s.hatch_gap), &[]);
        let deg = s.hatch_orientation as f64 / ticad_model::numeric::UDEG_PER_DEG as f64;
        put(f, &["hatch_orientation"], vec![l(vec![a("hatch_orientation"), a(fmt_angle(deg))])], &[]);
    }
}

/// Writes `(pinfunction ..)` and `(pintype ..)` of each pad, in KiCad's field order (before uuid).
fn patch_pad_pins(node: &Sexpr, f: &Footprint) -> Sexpr {
    let mut n = node.clone();
    let mut pads = f.pads.iter();
    for c in n.as_list_mut().unwrap().iter_mut().skip(1) {
        if !c.is("pad") {
            continue;
        }
        let Some(p) = pads.next() else { break };
        let list = c.as_list_mut().unwrap();
        list.retain(|x| !x.is("pinfunction") && !x.is("pintype"));
        let mut fields = Vec::new();
        if let Some(func) = &p.pin_function {
            fields.push(l(vec![a("pinfunction"), st(func)]));
        }
        if let Some(ty) = &p.pin_type {
            fields.push(l(vec![a("pintype"), st(ty)]));
        }
        let pos = list.iter().position(|x| x.is("uuid")).unwrap_or(list.len());
        for (i, field) in fields.into_iter().enumerate() {
            list.insert(pos + i, field);
        }
    }
    n
}

/// The per-side mask and paste switches have no KiCad node: the footprint's own and each pad's (keyed
/// by the pad's uuid) are footprint extension properties. With `o` only what changed is written;
/// without it every switch that is set is.
fn patch_mask_paste_ext(node: &Sexpr, f: &Footprint, o: Option<&Footprint>) -> Sexpr {
    use ticad_model::pad::{pad_sides_key, sides_value, FOOTPRINT_SIDES_KEY};
    fn write(n: &mut Sexpr, key: &str, v: Option<ticad_model::ext::Value>) {
        match v {
            Some(v) => {
                let _ = ticad_model::ext::set_value(n, key, &v);
            }
            None => {
                ticad_model::ext::remove(n, key);
            }
        }
    }
    let mut n = node.clone();
    let fp_new = sides_value(&f.mask_paste);
    if o.is_none_or(|o| sides_value(&o.mask_paste) != fp_new) {
        write(&mut n, FOOTPRINT_SIDES_KEY, fp_new);
    }
    for (i, p) in f.pads.iter().enumerate().filter(|(_, p)| !p.uuid.is_empty()) {
        let new = sides_value(&p.mask_paste);
        if o.is_none_or(|o| o.pads.get(i).is_none_or(|op| sides_value(&op.mask_paste) != new)) {
            write(&mut n, &pad_sides_key(&p.uuid), new);
        }
    }
    n
}

/// Pad-to-die lengths have no KiCad node: they are footprint extension properties keyed by the
/// pad's uuid. Only pads whose length changed are written.
fn patch_pad_to_die(node: &Sexpr, f: &Footprint, o: &Footprint) -> Sexpr {
    let mut n = node.clone();
    for (p, old) in f.pads.iter().zip(&o.pads) {
        if p.pad_to_die == old.pad_to_die || p.uuid.is_empty() {
            continue;
        }
        let key = ticad_model::pad::pad_to_die_key(&p.uuid);
        match p.pad_to_die {
            Some(v) => {
                let _ = ticad_model::ext::set_value(&mut n, &key, &ticad_model::ext::Value::Length(v));
            }
            None => {
                ticad_model::ext::remove(&mut n, &key);
            }
        }
    }
    n
}

// ---- pads ----

const PAD_TAIL: [&str; 20] = [
    "net",
    "pinfunction",
    "pintype",
    "clearance",
    "solder_mask_margin",
    "solder_paste_margin",
    "thermal_bridge_width",
    "thermal_width",
    "thermal_gap",
    "thermal_bridge_angle",
    "zone_connect",
    "padstack",
    "backdrill",
    "front_post_machining",
    "back_post_machining",
    "remove_unused_layers",
    "keep_end_layers",
    "zone_layer_connections",
    "primitives",
    "uuid",
];

/// The KiCad children that carry a pad's protection (`tenting`, `covering`, ...).
const PROTECTION_HEADS: [&str; 5] = ["tenting", "covering", "plugging", "capping", "filling"];

/// Replace the protection children of pad node `node` with the nodes that express `p`.
fn set_protection_nodes(node: &mut Sexpr, p: &ticad_model::padstack::Protection) {
    if let Some(v) = node.as_list_mut() {
        v.retain(|c| !c.head().is_some_and(|h| PROTECTION_HEADS.contains(&h)));
    }
    for n in p.to_nodes() {
        let head = n.head().unwrap_or_default().to_owned();
        put(node, &[head.as_str()], vec![n], &PAD_TAIL[12..]);
    }
}

/// Set the fabrication property of pad node `node` (`(property pad_prop_*)`); none removes it.
fn set_fab_property(node: &mut Sexpr, f: ticad_model::pad::FabProperty) {
    if let Some(v) = node.as_list_mut() {
        v.retain(|c| !(c.is("property") && c.arg(0).and_then(Sexpr::as_str).is_some_and(|s| s.starts_with("pad_prop_"))));
    }
    if let Some(tok) = f.kicad_token() {
        put(node, &["property"], vec![l(vec![a("property"), a(tok)])], &PAD_TAIL[..]);
    }
}

fn pad_kind_name(k: PadKind) -> &'static str {
    match k {
        PadKind::ThruHole => "thru_hole",
        PadKind::Smd => "smd",
        PadKind::Connect => "connect",
        PadKind::NpThruHole => "np_thru_hole",
        // An aperture has no copper layer; the reader takes an SMD pad without copper as one.
        PadKind::Aperture => "smd",
    }
}

/// The shape word of a pad and the children that carry its parameters. A chamfered rectangle with
/// corners is written the way KiCad does, as a `roundrect` with `chamfer` corners.
fn pad_shape_nodes(s: &PadShape, size: (Nm, Nm)) -> (&'static str, Vec<Sexpr>) {
    let ratio = |r: f64| l(vec![a("roundrect_rratio"), a(fmt_ratio(r))]);
    match s {
        PadShape::Circle => ("circle", vec![]),
        PadShape::Rect => ("rect", vec![]),
        PadShape::Oval => ("oval", vec![]),
        PadShape::RoundRect { rratio } => ("roundrect", vec![ratio(*rratio)]),
        PadShape::RoundRectAbs { radius } => {
            let short = size.0.min(size.1).max(1) as f64;
            ("roundrect", vec![ratio(*radius as f64 / short)])
        }
        PadShape::Trapezoid { delta } => ("trapezoid", vec![xy("rect_delta", *delta)]),
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            let mut v = vec![ratio(*rratio), l(vec![a("chamfer_ratio"), a(fmt_ratio(*chamfer_ratio))])];
            if *corners == 0 {
                return ("chamfered_rect", v);
            }
            let mut c = vec![a("chamfer")];
            for (bit, name) in [(1u8, "top_left"), (2, "top_right"), (4, "bottom_left"), (8, "bottom_right")] {
                if corners & bit != 0 {
                    c.push(a(name));
                }
            }
            v.push(l(c));
            ("roundrect", v)
        }
        PadShape::Custom { .. } => ("custom", vec![]),
    }
}

/// The pad's position in its footprint's own frame, as the file holds it: the copper centre moved
/// back by the drill offset (see the reader), then out of the footprint's pose.
fn pad_local(fp: &Footprint, p: &Pad) -> Point {
    let shift = p.drill.as_ref().filter(|d| d.offset != Point::ZERO).map_or(Point::ZERO, |d| (-d.offset).rotated(p.angle));
    (p.pos - shift - fp.pos).rotated(-fp.angle)
}

fn angle_differs(x: f64, y: f64) -> bool {
    let d = (x - y).rem_euclid(360.0);
    d > 1e-6 && d < 360.0 - 1e-6
}

/// Write pad `p` into `node`. With `o` (the footprint and pad as loaded) only what changed is
/// written; without it every attribute is. A footprint turn has already rotated the pad's angle
/// (`patch_footprint`), so the angle is compared against that.
fn patch_pad(node: &mut Sexpr, b: &Board, nf: &NetFmtHandle, fp: &Footprint, o: Option<(&Footprint, &Pad, &LayerStack)>, p: &Pad) {
    let ch = |f: &dyn Fn(&Pad) -> bool| o.is_none_or(|(_, op, _)| f(op));
    {
        let v = node.as_list_mut().unwrap();
        while v.len() < 4 {
            v.push(a(""));
        }
        if ch(&|o| o.number != p.number) {
            v[1] = st(&p.number);
        }
        if ch(&|o| o.kind != p.kind) {
            v[2] = a(pad_kind_name(p.kind));
        }
        if ch(&|o| o.shape != p.shape || o.size != p.size) {
            v[3] = a(pad_shape_nodes(&p.shape, p.size).0);
        }
    }
    let local = pad_local(fp, p);
    match o {
        None => {
            set_at(node, Some(local), Some(p.angle));
        }
        Some((ofp, op, _)) => {
            let moved = local.dist(pad_local(ofp, op)) > 2.0;
            let turned = angle_differs(p.angle, op.angle + (fp.angle - ofp.angle));
            if moved || turned {
                set_at(node, moved.then_some(local), turned.then_some(p.angle));
            }
        }
    }
    if ch(&|o| o.size != p.size) {
        put(node, &["size"], vec![l(vec![a("size"), a(fmt_mm(p.size.0)), a(fmt_mm(p.size.1))])], &PAD_TAIL);
    }
    if ch(&|o| o.drill != p.drill) {
        let v = match &p.drill {
            Some(d) => {
                let mut dn = vec![a("drill")];
                if d.size.0 != d.size.1 {
                    dn.push(a("oval"));
                    dn.push(a(fmt_mm(d.size.0)));
                    dn.push(a(fmt_mm(d.size.1)));
                } else {
                    dn.push(a(fmt_mm(d.size.0)));
                }
                if d.offset != Point::ZERO {
                    dn.push(xy("offset", -d.offset));
                }
                vec![l(dn)]
            }
            None => vec![],
        };
        put(node, &["drill"], v, &PAD_TAIL);
    }
    if ch(&|o| o.layers != p.layers) {
        put(node, &["layers"], vec![l([vec![a("layers")], layer_names(p.layers, b.copper_layers())].concat())], &PAD_TAIL);
    }
    if ch(&|o| o.shape != p.shape || o.size != p.size) {
        put(node, &["roundrect_rratio", "chamfer_ratio", "chamfer", "rect_delta"], pad_shape_nodes(&p.shape, p.size).1, &PAD_TAIL);
    }
    if ch(&|o| o.net != p.net) {
        let v = if p.net.is_none() { vec![] } else { vec![nf.0.pad_node(b.net_name(p.net))] };
        put(node, &["net"], v, &PAD_TAIL[1..]);
    }
    let length = |head: &str, v: Option<Nm>| v.map(|x| l(vec![a(head), a(fmt_mm(x))])).into_iter().collect::<Vec<_>>();
    if ch(&|o| o.clearance != p.clearance) {
        put(node, &["clearance"], length("clearance", p.clearance), &PAD_TAIL[4..]);
    }
    if ch(&|o| o.mask_margin != p.mask_margin) {
        put(node, &["solder_mask_margin"], length("solder_mask_margin", p.mask_margin), &PAD_TAIL[5..]);
    }
    // A length is also kept as an extension property (see `patch_pad_to_die`), which the reader
    // prefers; the KiCad node is kept in step only where the file already had one.
    if o.is_some_and(|(_, op, _)| op.pad_to_die != p.pad_to_die) && node.child("die_length").is_some() {
        put(node, &["die_length"], length("die_length", p.pad_to_die), &PAD_TAIL[3..]);
    }
    if ch(&|o| o.pad_to_die_delay != p.pad_to_die_delay) {
        let v = p.pad_to_die_delay.map(|fs| l(vec![a("die_delay"), a(fmt_ps(fs))])).into_iter().collect();
        put(node, &["die_delay"], v, &PAD_TAIL[3..]);
    }
    if ch(&|o| o.mask_paste.paste_margin != p.mask_paste.paste_margin) {
        put(node, &["solder_paste_margin"], length("solder_paste_margin", p.mask_paste.paste_margin), &PAD_TAIL[6..]);
    }
    if ch(&|o| o.mask_paste.paste_ratio != p.mask_paste.paste_ratio) {
        let v = p.mask_paste.paste_ratio.map(|r| l(vec![a("solder_paste_margin_ratio"), a(fmt_ratio(r))])).into_iter().collect();
        put(node, &["solder_paste_margin_ratio"], v, &PAD_TAIL[6..]);
    }
    if ch(&|o| o.thermal_bridge_width != p.thermal_bridge_width) {
        put(node, &["thermal_bridge_width", "thermal_width"], length("thermal_bridge_width", p.thermal_bridge_width), &PAD_TAIL[7..]);
    }
    if ch(&|o| o.thermal_gap != p.thermal_gap) {
        put(node, &["thermal_gap"], length("thermal_gap", p.thermal_gap), &PAD_TAIL[9..]);
    }
    if ch(&|o| o.thermal_bridge_angle != p.thermal_bridge_angle) {
        let v = p.thermal_bridge_angle.map(|x| l(vec![a("thermal_bridge_angle"), a(fmt_angle(x))])).into_iter().collect();
        put(node, &["thermal_bridge_angle"], v, &PAD_TAIL[10..]);
    }
    if ch(&|o| o.zone_connect != p.zone_connect) {
        let code = |z: ZoneConnection| match z {
            ZoneConnection::None => "0",
            ZoneConnection::Thermal => "1",
            ZoneConnection::Full => "2",
            ZoneConnection::ThtThermal => "3",
        };
        let v = p.zone_connect.map(|z| l(vec![a("zone_connect"), a(code(z))])).into_iter().collect();
        put(node, &["zone_connect"], v, &PAD_TAIL[11..]);
    }
    if ch(&|o| o.padstack != p.padstack) {
        put(node, &["padstack"], p.padstack.to_node().into_iter().collect(), &PAD_TAIL[12..]);
    }
    if o.is_none_or(|(_, op, os)| op.padstack.back_drill != p.padstack.back_drill || drills_stale(os, &b.stack, &p.padstack)) {
        put(node, &["backdrill"], p.padstack.backdrill_nodes(&b.stack), &PAD_TAIL[13..]);
    }
    if ch(&|o| o.padstack.post_machining != p.padstack.post_machining) {
        put(node, &["front_post_machining", "back_post_machining"], p.padstack.post_machining_nodes(), &PAD_TAIL[15..]);
    }
    if ch(&|o| o.padstack.protection != p.padstack.protection) {
        set_protection_nodes(node, &p.padstack.protection);
    }
    if ch(&|o| o.fab_property != p.fab_property) {
        set_fab_property(node, p.fab_property);
    }
    if ch(&|o| o.unused != p.unused) {
        // KiCad before 9 writes these flags bare.
        let flag = |head: &str, on: bool| match (on, b.version >= FILL_YESNO_SINCE) {
            (false, _) => vec![],
            (true, true) => vec![yes_node(head)],
            (true, false) => vec![l(vec![a(head)])],
        };
        put(node, &["remove_unused_layers"], flag("remove_unused_layers", p.unused.remove), &PAD_TAIL[15..]);
        put(node, &["keep_end_layers"], flag("keep_end_layers", p.unused.keep_end_layers), &PAD_TAIL[16..]);
        let zc = if p.unused.zone_connections.is_empty() {
            vec![]
        } else {
            vec![l([vec![a("zone_layer_connections")], p.unused.zone_connections.iter().map(|x| st(x.name())).collect()].concat())]
        };
        put(node, &["zone_layer_connections"], zc, &PAD_TAIL[17..]);
    }
    if let (None, PadShape::Custom { anchor_circle, prims }) = (o, &p.shape) {
        let anchor = a(if *anchor_circle { "circle" } else { "rect" });
        let options = l(vec![a("options"), l(vec![a("clearance"), a("outline")]), l(vec![a("anchor"), anchor])]);
        put(node, &["options"], vec![options], &PAD_TAIL[18..]);
        let mut primitives = vec![a("primitives")];
        primitives.extend(prims.iter().filter_map(|g| primitive_node(b, nf, &localize(g, p.pos, p.angle))));
        put(node, &["primitives"], vec![l(primitives)], &PAD_TAIL[19..]);
    }
    if o.is_none() && !p.uuid.is_empty() {
        put(node, &["uuid"], vec![l(vec![a("uuid"), st(&p.uuid)])], &[]);
    }
}

/// A custom pad primitive, given in the pad's own frame: a drawing with a plain width and no
/// layer, net or uuid.
fn primitive_node(b: &Board, nf: &NetFmtHandle, g: &Graphic) -> Option<Sexpr> {
    let mut n = graphic_node(b, nf, g, None)?;
    let v = n.as_list_mut()?;
    v.retain(|c| !["stroke", "width", "layer", "net", "locked", "uuid"].iter().any(|h| c.is(h)));
    let at = v.iter().position(|c| c.is("fill")).unwrap_or(v.len());
    v.insert(at, l(vec![a("width"), a(fmt_mm(g.width))]));
    Some(n)
}

fn pad_node(b: &Board, nf: &NetFmtHandle, fp: &Footprint, p: &Pad) -> Sexpr {
    let mut n = l(vec![a("pad"), st(&p.number), a(pad_kind_name(p.kind)), a("rect")]);
    patch_pad(&mut n, b, nf, fp, None, p);
    n
}

// ---- footprints ----

/// The nodes that take the place of loaded footprint nodes (`Board::footprint_nodes`) by
/// footprint uuid, each with the footprint it reads as.
fn replaced_footprints(b: &Board) -> HashMap<&str, (Sexpr, Footprint)> {
    if b.footprint_nodes.is_empty() {
        return HashMap::new();
    }
    // Reading a node interns its net names; the board's own come out with the board's ids.
    let mut scratch = b.clone();
    let legacy = HashMap::new();
    b.footprint_nodes
        .iter()
        .filter_map(|(uuid, text)| {
            let node = ticad_sexpr::parse(text).ok()?;
            match ticad_model::read::item_from_node(&mut scratch, &node, &legacy)? {
                Item::Footprint(f) => Some((uuid.as_str(), (node, f))),
                _ => None,
            }
        })
        .collect()
}

/// `f` written from its replacement node: the node as it is, patched for what has changed since,
/// with the pads' nets in the file's own format.
fn replaced_node(b: &Board, nf: &NetFmtHandle, f: &Footprint, (node, base): &(Sexpr, Footprint)) -> Sexpr {
    let mut n = if f == base { node.clone() } else { patch_footprint_node(node, b, nf, f, base, &b.stack) };
    // The board's model paths are newer than the node's when they were remapped after it was made,
    // and its poses when they were set.
    if let Some(paths) = b.model_paths.get(&f.uuid) {
        ticad_model::footprint::write_model_paths(&mut n, paths);
    }
    if let Some(poses) = b.model_poses.get(&f.uuid) {
        ticad_model::model_pose::write_poses(&mut n, poses);
    }
    let Some(children) = n.as_list_mut() else { return n };
    for (pad, p) in children.iter_mut().filter(|c| c.is("pad")).zip(&f.pads) {
        let net = if p.net.is_none() { vec![] } else { vec![nf.0.pad_node(b.net_name(p.net))] };
        put(pad, &["net"], net, &PAD_TAIL[1..]);
    }
    n
}

const FP_TAIL: [&str; 10] = ["tags", "property", "path", "attr", "net_tie_pad_groups", "fp_", "pad", "model", "zone", "group"];
const FP_GRAPHICS: [&str; 5] = ["fp_line", "fp_rect", "fp_circle", "fp_arc", "fp_poly"];

/// `g` in the frame of a footprint at `pos` turned by `angle`: the inverse of the reader.
fn localize(g: &Graphic, pos: Point, angle: f64) -> Graphic {
    let t = |p: Point| (p - pos).rotated(-angle);
    let geom = match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => GraphicGeom::Simple(Shape::Segment { a: t(*a), b: t(*b) }),
        GraphicGeom::Simple(Shape::Rect { a, b }) => GraphicGeom::Simple(Shape::Rect { a: t(*a), b: t(*b) }),
        GraphicGeom::Simple(Shape::Circle { center, radius }) => GraphicGeom::Simple(Shape::Circle { center: t(*center), radius: *radius }),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => GraphicGeom::Simple(Shape::Arc { start: t(*start), mid: t(*mid), end: t(*end) }),
        GraphicGeom::Poly(pts) => GraphicGeom::Poly(pts.iter().map(|p| t(*p)).collect()),
        GraphicGeom::Text { item, face } => {
            let mut item = item.clone();
            item.at = t(item.at);
            GraphicGeom::Text { item, face: face.clone() }
        }
    };
    Graphic { geom, ..g.clone() }
}

/// The points that define a graphic's geometry, and its kind, for a comparison that tolerates the
/// nanometre of rounding a move and its inverse leave.
fn geom_key(g: &GraphicGeom) -> Option<(u8, Vec<Point>, Nm)> {
    Some(match g {
        GraphicGeom::Simple(Shape::Segment { a, b }) => (0, vec![*a, *b], 0),
        GraphicGeom::Simple(Shape::Rect { a, b }) => (1, vec![*a, *b], 0),
        GraphicGeom::Simple(Shape::Circle { center, radius }) => (2, vec![*center], *radius),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => (3, vec![*start, *mid, *end], 0),
        GraphicGeom::Poly(p) => (4, p.clone(), 0),
        GraphicGeom::Text { .. } => return None,
    })
}

/// Whether two graphics in a footprint's own frame are the same drawing.
fn same_local(x: &Graphic, y: &Graphic) -> bool {
    let (Some(kx), Some(ky)) = (geom_key(&x.geom), geom_key(&y.geom)) else { return false };
    x.layer == y.layer
        && x.width == y.width
        && x.filled == y.filled
        && x.net == y.net
        && kx.0 == ky.0
        && (kx.2 - ky.2).abs() <= 2
        && kx.1.len() == ky.1.len()
        && kx.1.iter().zip(&ky.1).all(|(p, q)| p.dist(*q) <= 2.0)
}

fn is_text(g: &Graphic) -> bool {
    matches!(g.geom, GraphicGeom::Text { .. })
}

/// For each item of `new`, the index of the item of `old` it replaces: matched by uuid, or in
/// order among the items with no uuid. Items that share a uuid (stacked pads) pair in order too.
fn match_by_uuid<'a, T>(old: &'a [T], new: &'a [T], uuid: impl Fn(&T) -> &str) -> Vec<Option<usize>> {
    let mut bare = (0..old.len()).filter(|&i| uuid(&old[i]).is_empty());
    let mut used = vec![false; old.len()];
    new.iter()
        .map(|n| {
            if uuid(n).is_empty() {
                bare.next()
            } else {
                let i = (0..old.len()).find(|&i| !used[i] && uuid(&old[i]) == uuid(n))?;
                used[i] = true;
                Some(i)
            }
        })
        .collect()
}

/// KiCad 9's `(component_classes (class "X") ...)` of a footprint; none when it has no class.
fn component_classes_node(f: &Footprint) -> Vec<Sexpr> {
    if f.component_class.is_empty() {
        return vec![];
    }
    let mut cc = vec![a("component_classes")];
    cc.extend(f.component_class.iter().map(|c| l(vec![a("class"), st(c)])));
    vec![l(cc)]
}

/// A footprint written from scratch, in KiCad's order.
fn footprint_node(b: &Board, nf: &NetFmtHandle, f: &Footprint) -> Sexpr {
    let mut n = l(vec![a("footprint"), st(&f.lib_id)]);
    put(&mut n, &["layer"], vec![l(vec![a("layer"), st(f.layer.name())])], &[]);
    if f.locked {
        put(&mut n, &["locked"], vec![yes_node("locked")], &[]);
    }
    put(&mut n, &["uuid"], vec![l(vec![a("uuid"), st(&f.uuid)])], &[]);
    set_at(&mut n, Some(f.pos), Some(f.angle));
    if !f.description.is_empty() {
        put(&mut n, &["descr"], vec![l(vec![a("descr"), st(&f.description)])], &[]);
    }
    if !f.keywords.is_empty() {
        put(&mut n, &["tags"], vec![l(vec![a("tags"), st(&f.keywords)])], &[]);
    }
    let mut fields = f.fields_for_save();
    if !f.datasheet.is_empty() && f.field("Datasheet").is_none() {
        fields.push(Field::user("Datasheet", &f.datasheet));
    }
    n = crate::save_fields::patch_fields(&n, &fields, &[]);
    if !f.symbol_path().is_empty() {
        put(&mut n, &["path"], vec![l(vec![a("path"), st(f.symbol_path())])], &["attr", "net_tie_pad_groups", "fp_", "pad", "model", "zone", "group"]);
    }
    if !f.component_class.is_empty() {
        put(&mut n, &["component_classes"], component_classes_node(f), &["attr", "net_tie_pad_groups", "fp_", "pad", "model", "zone", "group"]);
    }
    patch_footprint_attrs(&mut n, f, None);
    for g in &f.graphics {
        let local = localize(g, f.pos, f.angle);
        match &g.geom {
            // A visible field is written as its property; any other text is a user text.
            GraphicGeom::Text { item, .. } => {
                if !fields.iter().any(|x| x.visible && x.text == item.text && x.layer == g.layer)
                    && let GraphicGeom::Text { item, .. } = &local.geom
                {
                    n.as_list_mut().unwrap().push(item.to_fp_node());
                }
            }
            _ => {
                if let Some(gn) = graphic_node_as("fp_", b, nf, &local, None) {
                    n.as_list_mut().unwrap().push(gn);
                }
            }
        }
    }
    for p in &f.pads {
        n.as_list_mut().unwrap().push(pad_node(b, nf, f, p));
    }
    ticad_model::footprint::write_overrides(&mut n, f);
    // Zones are written in board coordinates, as KiCad reads them.
    for z in &f.zones {
        n.as_list_mut().unwrap().push(zone_node(b, nf, &f.zone_on_board(z), None));
    }
    n = patch_mask_paste_ext(&n, f, None);
    let _ = ticad_model::padstack::write_footprint(&mut n, f);
    let _ = ticad_model::footprint::write_embed(&mut n, f);
    n
}

/// Re-emit the footprint's zone nodes whose board-frame outline or fills changed (the footprint
/// moved or rotated, or the zone changed). The file holds zone points in board coordinates.
fn patch_footprint_zones(n: &mut Sexpr, b: &Board, nf: &NetFmtHandle, f: &Footprint, o: &Footprint) {
    if f.zones == o.zones && f.pos == o.pos && f.angle == o.angle {
        return;
    }
    let Some(v) = n.as_list_mut() else { return };
    // Zones removed from the footprint go; new ones follow the last child that precedes them.
    v.retain(|c| {
        !c.is("zone")
            || !c.child_str("uuid").is_some_and(|u| o.zones.iter().any(|z| z.uuid == u) && !f.zones.iter().any(|z| z.uuid == u))
    });
    let added: Vec<Sexpr> = f
        .zones
        .iter()
        .filter(|z| !o.zones.iter().any(|x| x.uuid == z.uuid))
        .map(|z| zone_node(b, nf, &f.zone_on_board(z), None))
        .collect();
    let at = (1..v.len()).find(|&i| v[i].head().is_some_and(|h| head_in(h, &["model", "group"]))).unwrap_or(v.len());
    v.splice(at..at, added);
    for c in v.iter_mut().skip(1) {
        if !c.is("zone") {
            continue;
        }
        let Some(uuid) = c.child_str("uuid") else { continue };
        let (Some(z), Some(oz)) = (f.zones.iter().find(|z| z.uuid == uuid), o.zones.iter().find(|z| z.uuid == uuid)) else { continue };
        let (cur, orig) = (f.zone_on_board(z), o.zone_on_board(oz));
        if cur != orig {
            *c = zone_node(b, nf, &cur, Some((&*c, &orig)));
        }
    }
}

/// The footprint-level settings: layer, lock, library id, attributes, net ties and texts.
fn patch_footprint_attrs(n: &mut Sexpr, f: &Footprint, o: Option<&Footprint>) {
    let ch = |g: &dyn Fn(&Footprint) -> bool| o.is_none_or(g);
    if o.is_some() && ch(&|o| o.lib_id != f.lib_id) {
        n.as_list_mut().unwrap()[1] = st(&f.lib_id);
    }
    if o.is_some() && ch(&|o| o.layer != f.layer) {
        put(n, &["layer"], vec![l(vec![a("layer"), st(f.layer.name())])], &FP_TAIL);
    }
    if o.is_some() && ch(&|o| o.locked != f.locked) {
        put(n, &["locked"], if f.locked { vec![yes_node("locked")] } else { vec![] }, &FP_TAIL);
    }
    if o.is_some() {
        if ch(&|o| o.description != f.description) {
            let v = if f.description.is_empty() { vec![] } else { vec![l(vec![a("descr"), st(&f.description)])] };
            put(n, &["descr"], v, &FP_TAIL);
        }
        if ch(&|o| o.keywords != f.keywords) {
            let v = if f.keywords.is_empty() { vec![] } else { vec![l(vec![a("tags"), st(&f.keywords)])] };
            put(n, &["tags"], v, &FP_TAIL[1..]);
        }
    }
    // The footprint's own paste ratio (its margins are `overrides`; before `attr`, as KiCad writes them).
    if ch(&|o| o.mask_paste.paste_ratio != f.mask_paste.paste_ratio) {
        let v = f.mask_paste.paste_ratio.map(|r| l(vec![a("solder_paste_margin_ratio"), a(fmt_ratio(r))])).into_iter().collect();
        put(n, &["solder_paste_margin_ratio"], v, &FP_TAIL[3..]);
    }
    if ch(&|o| o.attrs != f.attrs) {
        let words = f.attrs.to_words();
        let v = if words.is_empty() { vec![] } else { vec![l([vec![a("attr")], words.into_iter().map(a).collect()].concat())] };
        put(n, &["attr"], v, &FP_TAIL[4..]);
    }
    if ch(&|o| o.private_layers != f.private_layers) {
        let v = if f.private_layers.is_empty() {
            vec![]
        } else {
            vec![l([vec![a("private_layers")], f.private_layers.iter().map(|x| st(x.name())).collect()].concat())]
        };
        put(n, &["private_layers"], v, &FP_TAIL[4..]);
    }
    if ch(&|o| o.net_tie_groups != f.net_tie_groups) {
        let v = if f.net_tie_groups.is_empty() {
            vec![]
        } else {
            vec![l([vec![a("net_tie_pad_groups")], f.net_tie_groups.iter().map(|g| st(g.join(", "))).collect()].concat())]
        };
        put(n, &["net_tie_pad_groups"], v, &FP_TAIL[5..]);
    }
    if ch(&|o| o.jumper_groups != f.jumper_groups) {
        let v = if f.jumper_groups.is_empty() {
            vec![]
        } else {
            vec![l([vec![a("jumper_pad_groups")], f.jumper_groups.iter().map(|g| l(g.iter().map(st).collect())).collect()].concat())]
        };
        put(n, &["jumper_pad_groups"], v, &FP_TAIL[5..]);
    }
}

/// Rewrite a loaded footprint node for the changes from `o` to `f`: pose, fields, settings, pads
/// and drawings. Everything else in the node stays as loaded. A node whose pad or drawing count
/// differs from the loaded model (the reader skips a malformed one) cannot be matched child by
/// child, so the footprint is written whole.
/// True if the `backdrill` nodes of `ps` differ between the stack as loaded and the current one
/// (a renamed or moved stop layer), so the nodes loaded with the owner are out of date.
fn drills_stale(orig: &LayerStack, now: &LayerStack, ps: &Padstack) -> bool {
    orig != now && ps.backdrill_nodes(orig) != ps.backdrill_nodes(now)
}

fn patch_footprint_node(it: &Sexpr, b: &Board, nf: &NetFmtHandle, f: &Footprint, o: &Footprint, os: &LayerStack) -> Sexpr {
    let children = it.as_list().unwrap_or(&[]);
    let node_pads = children.iter().filter(|c| c.is("pad")).count();
    let node_drawings = children.iter().filter(|c| c.head().is_some_and(|h| FP_GRAPHICS.contains(&h))).count();
    let loaded_drawings = o.graphics.iter().filter(|g| !is_text(g)).count();
    if node_pads != o.pads.len() || node_drawings != loaded_drawings {
        return footprint_node(b, nf, f);
    }
    let mut n = if f.pos != o.pos || f.angle != o.angle { patch_footprint(it, f, f.angle - o.angle) } else { it.clone() };
    let (mut ff, mut of) = (f.fields_for_save(), o.fields_for_save());
    if f.datasheet != o.datasheet {
        match ff.iter_mut().find(|x| x.name == "Datasheet") {
            Some(x) => x.text = f.datasheet.clone(),
            None => ff.push(Field::user("Datasheet", &f.datasheet)),
        }
    }
    if ff != of {
        if f.angle != o.angle {
            let delta = f.angle - o.angle;
            for x in &mut of {
                x.style.angle = crate::ops::norm_angle(x.style.angle + delta);
            }
        }
        n = crate::save_fields::patch_fields(&n, &ff, &of);
    }
    if f.symbol_path() != o.symbol_path() {
        let repl = if f.symbol_path().is_empty() { vec![] } else { vec![l(vec![a("path"), st(f.symbol_path())])] };
        put(&mut n, &["path"], repl, &["attr", "net_tie_pad_groups", "fp_", "pad", "model", "zone", "group"]);
    }
    if f.component_class != o.component_class {
        put(&mut n, &["component_classes"], component_classes_node(f), &["attr", "net_tie_pad_groups", "fp_", "pad", "model", "zone", "group"]);
    }
    patch_footprint_attrs(&mut n, f, Some(o));
    patch_footprint_pads(&mut n, b, nf, f, o, os);
    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.pin_function != c.pin_function || a.pin_type != c.pin_type) {
        n = patch_pad_pins(&n, f);
    }
    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.pad_to_die != c.pad_to_die) {
        n = patch_pad_to_die(&n, f, o);
    }
    if f.mask_paste != o.mask_paste || f.pads.iter().zip(&o.pads).any(|(a, c)| a.mask_paste != c.mask_paste) {
        n = patch_mask_paste_ext(&n, f, Some(o));
    }
    patch_footprint_graphics(&mut n, b, nf, f, o);
    patch_footprint_texts(&mut n, f, o);
    patch_footprint_zones(&mut n, b, nf, f, o);
    if f.pads.iter().zip(&o.pads).any(|(a, c)| {
        a.padstack.extra != c.padstack.extra
            || a.padstack.protection != c.padstack.protection
            || a.padstack.test_point != c.padstack.test_point
            || a.padstack.library != c.padstack.library
            || a.padstack.slot != c.padstack.slot
            || a.padstack.sizing != c.padstack.sizing
            || a.fab_property != c.fab_property
    }) {
        let _ = ticad_model::padstack::write_footprint(&mut n, f);
    }
    if f.overrides != o.overrides {
        ticad_model::footprint::write_overrides(&mut n, f);
    }
    if f.heights != o.heights {
        let _ = ticad_model::footprint::write_heights(&mut n, f);
    }
    if f.embed_orientation != o.embed_orientation {
        let _ = ticad_model::footprint::write_embed(&mut n, f);
    }
    n
}

fn patch_footprint_pads(n: &mut Sexpr, b: &Board, nf: &NetFmtHandle, f: &Footprint, o: &Footprint, os: &LayerStack) {
    if f.pads == o.pads && f.pos == o.pos && f.angle == o.angle && !f.pads.iter().any(|p| drills_stale(os, &b.stack, &p.padstack)) {
        return;
    }
    let m = match_by_uuid(&o.pads, &f.pads, |p| &p.uuid);
    let v = n.as_list_mut().unwrap();
    let nodes: Vec<usize> = (1..v.len()).filter(|&i| v[i].is("pad")).collect();
    if nodes.len() != o.pads.len() {
        return; // `patch_footprint_node` has checked that the counts agree
    }
    let mut drop = vec![true; o.pads.len()];
    let mut added = Vec::new();
    for (p, mi) in f.pads.iter().zip(&m) {
        match mi {
            Some(i) => {
                drop[*i] = false;
                if o.pads[*i] != *p || f.pos != o.pos || f.angle != o.angle || drills_stale(os, &b.stack, &p.padstack) {
                    patch_pad(&mut v[nodes[*i]], b, nf, f, Some((o, &o.pads[*i], os)), p);
                }
            }
            None => added.push(pad_node(b, nf, f, p)),
        }
    }
    let after = nodes.last().map(|i| i + 1);
    for (k, i) in nodes.iter().enumerate().rev() {
        if drop[k] {
            v.remove(*i);
        }
    }
    let at = match after {
        Some(i) => i - drop.iter().filter(|d| **d).count(),
        None => (1..v.len()).find(|&i| v[i].head().is_some_and(|h| head_in(h, &["model", "zone", "group"]))).unwrap_or(v.len()),
    };
    v.splice(at..at, added);
}

fn patch_footprint_graphics(n: &mut Sexpr, b: &Board, nf: &NetFmtHandle, f: &Footprint, o: &Footprint) {
    let (og, fg): (Vec<&Graphic>, Vec<&Graphic>) = (o.graphics.iter().filter(|g| !is_text(g)).collect(), f.graphics.iter().filter(|g| !is_text(g)).collect());
    let same = og.len() == fg.len() && og.iter().zip(&fg).all(|(x, y)| same_local(&localize(x, o.pos, o.angle), &localize(y, f.pos, f.angle)));
    if same {
        return;
    }
    let m = {
        let old: Vec<Graphic> = og.iter().map(|g| (*g).clone()).collect();
        let new: Vec<Graphic> = fg.iter().map(|g| (*g).clone()).collect();
        match_by_uuid(&old, &new, |g| &g.uuid)
    };
    let v = n.as_list_mut().unwrap();
    let nodes: Vec<usize> = (1..v.len()).filter(|&i| v[i].head().is_some_and(|h| FP_GRAPHICS.contains(&h))).collect();
    if nodes.len() != og.len() {
        return; // `patch_footprint_node` has checked that the counts agree
    }
    let mut drop = vec![true; og.len()];
    let mut added = Vec::new();
    for (g, mi) in fg.iter().zip(&m) {
        let local = localize(g, f.pos, f.angle);
        match mi {
            Some(i) => {
                drop[*i] = false;
                if !same_local(&localize(og[*i], o.pos, o.angle), &local) {
                    let old = v[nodes[*i]].clone();
                    if let Some(gn) = graphic_node_as("fp_", b, nf, &local, Some(&old)) {
                        v[nodes[*i]] = gn;
                    }
                }
            }
            None => added.extend(graphic_node_as("fp_", b, nf, &local, None)),
        }
    }
    let after = nodes.last().map(|i| i + 1);
    for (k, i) in nodes.iter().enumerate().rev() {
        if drop[k] {
            v.remove(*i);
        }
    }
    let at = match after {
        Some(i) => i - drop.iter().filter(|d| **d).count(),
        None => (1..v.len()).find(|&i| v[i].is("pad") || v[i].head().is_some_and(|h| head_in(h, &["model", "zone", "group"]))).unwrap_or(v.len()),
    };
    v.splice(at..at, added);
}

/// Children of a loaded footprint text node that the writer generates itself; any other child is
/// carried over from the loaded node. `pts` and `render_cache` are geometry that KiCad derives
/// from the text: a rotated text box's `pts` would sit beside the generated `start`/`end`, and a
/// stale `render_cache` is dropped, so both are left out and KiCad recomputes them.
const FP_TEXT_GENERATED: [&str; 10] = ["at", "start", "end", "angle", "layer", "unlocked", "effects", "uuid", "pts", "render_cache"];

/// Rewrites the footprint texts (`fp_text user`, `fp_text_box user`) whose layer, mirror,
/// justification, anchor or angle changed, as KiCad writes them: the text node is generated from
/// the text in the footprint's own frame (the anchor is local, the angle is absolute, as the reader
/// takes them). Texts that did not change keep their loaded node. Field texts (`property` nodes) are
/// written by the field patch, not here.
fn patch_footprint_texts(n: &mut Sexpr, f: &Footprint, o: &Footprint) {
    let fields = f.fields_for_save();
    let mut added = Vec::new();
    let v = n.as_list_mut().unwrap();
    // A user text that is gone takes its node with it.
    let gone: HashSet<&str> = o
        .graphics
        .iter()
        .filter(|x| is_text(x) && !x.uuid.is_empty() && !f.graphics.iter().any(|g| g.uuid == x.uuid))
        .map(|x| x.uuid.as_str())
        .collect();
    v.retain(|c| {
        !c.head().is_some_and(|h| h == "fp_text" || h == "fp_text_box") || !c.child_str("uuid").is_some_and(|u| gone.contains(u))
    });
    for g in f.graphics.iter().filter(|g| is_text(g)) {
        if g.uuid.is_empty() {
            continue;
        }
        if let Some(og) = o.graphics.iter().find(|x| is_text(x) && x.uuid == g.uuid) {
            let (now, was) = (localize(g, f.pos, f.angle), localize(og, o.pos, o.angle));
            if now == was {
                continue;
            }
            let GraphicGeom::Text { item, .. } = &now.geom else { continue };
            let Some(i) = (1..v.len()).find(|&i| v[i].head().is_some_and(|h| h == "fp_text" || h == "fp_text_box") && v[i].child_str("uuid") == Some(g.uuid.as_str())) else {
                continue;
            };
            let mut fresh = item.to_fp_node();
            if let Some(items) = fresh.as_list_mut() {
                // Only the named children: the head and the text are atoms the writer already gives.
                for c in v[i].as_list().unwrap_or(&[]).iter() {
                    if c.head().is_some_and(|h| !FP_TEXT_GENERATED.contains(&h)) {
                        items.push(c.clone());
                    }
                }
            }
            v[i] = fresh;
        } else {
            let local = localize(g, f.pos, f.angle);
            let GraphicGeom::Text { item, .. } = &local.geom else { continue };
            if fields.iter().any(|x| x.visible && x.text == item.text && x.layer == g.layer) {
                continue;
            }
            added.push(item.to_fp_node());
        }
    }
    if !added.is_empty() {
        let at = (1..v.len())
            .find(|&i| v[i].is("pad") || v[i].head().is_some_and(|h| head_in(h, &["model", "zone", "group"])))
            .unwrap_or(v.len());
        v.splice(at..at, added);
    }
}

fn patch_footprint(node: &Sexpr, f: &Footprint, delta: f64) -> Sexpr {
    let mut n = node.clone();
    let v = n.as_list_mut().unwrap();
    for c in v.iter_mut().skip(1) {
        match c.head() {
            Some("at") => {
                let mut at = vec![a("at"), a(fmt_mm(f.pos.x)), a(fmt_mm(f.pos.y))];
                if f.angle != 0.0 {
                    at.push(a(fmt_angle(f.angle)));
                }
                *c = l(at);
            }
            Some("pad") | Some("property") | Some("fp_text") if delta != 0.0 => {
                let is_pad = c.head() == Some("pad");
                if let Some(at) = c.child_mut("at") {
                    let list = at.as_list_mut().unwrap();
                    let old = list.get(3).and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let new = crate::ops::norm_angle(old + delta);
                    list.truncate(3);
                    if new != 0.0 || !is_pad {
                        list.push(a(fmt_angle(new)));
                    }
                }
            }
            _ => {}
        }
    }
    n
}
