//! Lossless save: the original s-expression tree is kept; only nodes for edited items are
//! regenerated, so everything ticad does not model yet survives byte-for-byte.

use std::collections::{HashMap, HashSet};
use ticad_model::*;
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
    if v.locked {
        n.push(l(vec![a("locked"), a("yes")]));
    }
    n.push(nf.0.node(b.net_name(v.net)));
    n.push(l(vec![a("uuid"), st(&v.uuid)]));
    l(n)
}

pub struct NetFmtHandle(NetFmt);

/// Produce the updated tree for `b`, starting from `orig` (the tree the board was loaded from).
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

    let orig_tracks: HashMap<&str, &Track> = orig_board.tracks.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let orig_vias: HashMap<&str, &Via> = orig_board.vias.iter().map(|v| (v.uuid.as_str(), v)).collect();
    let cur_tracks: HashMap<&str, &Track> = b.tracks.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let cur_vias: HashMap<&str, &Via> = b.vias.iter().map(|v| (v.uuid.as_str(), v)).collect();
    let cur_fps: HashMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let cur_zones: HashMap<&str, &Zone> = b.zones.iter().map(|z| (z.uuid.as_str(), z)).collect();
    let orig_texts: HashMap<&str, &annot::TextItem> = orig_board.texts.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let cur_texts: HashMap<&str, &annot::TextItem> = b.texts.iter().map(|t| (t.uuid.as_str(), t)).collect();
    let orig_zones: HashMap<&str, &Zone> = orig_board.zones.iter().map(|z| (z.uuid.as_str(), z)).collect();
    let orig_fps: HashMap<&str, &Footprint> = orig_board.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let orig_groups: HashMap<&str, &ticad_model::group::Group> = orig_board.groups.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let cur_groups: HashMap<&str, &ticad_model::group::Group> = b.groups.iter().map(|g| (g.uuid.as_str(), g)).collect();
    let mut seen_groups: HashSet<String> = HashSet::new();

    let mut out = Vec::with_capacity(items.len() + 16);
    let mut seen: HashSet<String> = HashSet::new();
    let mut last_net_decl = None;
    for (i, it) in items.iter().enumerate() {
        let uuid = it.child_str("uuid").unwrap_or("");
        match it.head() {
            Some("net") => {
                out.push(it.clone());
                last_net_decl = Some(out.len());
            }
            Some("segment") | Some("arc") => match cur_tracks.get(uuid) {
                Some(t) => {
                    seen.insert(uuid.to_owned());
                    if orig_tracks.get(uuid).is_some_and(|o| *o == *t) {
                        out.push(it.clone());
                    } else {
                        out.push(track_node(b, t, &nf));
                    }
                }
                None => {} // removed
            },
            Some("via") => match cur_vias.get(uuid) {
                Some(v) => {
                    seen.insert(uuid.to_owned());
                    if orig_vias.get(uuid).is_some_and(|o| *o == *v) {
                        out.push(it.clone());
                    } else {
                        out.push(via_node(b, v, &nf));
                    }
                }
                None => {}
            },
            // A group node is kept as loaded unless that group changed; a removed group is dropped.
            // Groups added since the load are appended after the loop.
            Some("group") => {
                let guuid = ticad_model::group::Group::from_node(it).uuid;
                match (cur_groups.get(guuid.as_str()), orig_groups.get(guuid.as_str())) {
                    (Some(g), Some(o)) if g == o => out.push(it.clone()),
                    (Some(g), _) => out.push(g.to_node_for(b.version)),
                    (None, _) => {}
                }
                seen_groups.insert(guuid);
            }
            // Board text: unchanged nodes copy through; a changed text is rewritten; a removed one
            // is dropped. A node this model does not read (or never read) stays as it is.
            Some("gr_text") | Some("gr_text_box") => match cur_texts.get(uuid) {
                Some(t) => {
                    seen.insert(uuid.to_owned());
                    if orig_texts.get(uuid).is_some_and(|o| *o == *t) {
                        out.push(it.clone());
                    } else {
                        out.push(t.to_node());
                    }
                }
                None if orig_texts.contains_key(uuid) => {}
                None => out.push(it.clone()),
            },
            Some("zone") => match (cur_zones.get(uuid), orig_zones.get(uuid)) {
                (Some(z), Some(o)) if z.fills != o.fills => out.push(patch_zone_fills(it, z)),
                _ => out.push(it.clone()),
            },
            Some("footprint") => match (cur_fps.get(uuid), orig_fps.get(uuid)) {
                (Some(f), Some(o)) => {
                    let mut n = if f.pos != o.pos || f.angle != o.angle { patch_footprint(it, f, f.angle - o.angle) } else { it.clone() };
                    let (ff, of) = (f.fields_for_save(), o.fields_for_save());
                    if ff != of {
                        n = crate::save_fields::patch_fields(&n, &ff, &of);
                    }
                    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.net != c.net) {
                        n = patch_pad_nets(&n, b, f, &nf);
                    }
                    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.pin_function != c.pin_function || a.pin_type != c.pin_type) {
                        n = patch_pad_pins(&n, f);
                    }
                    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.pad_to_die != c.pad_to_die) {
                        n = patch_pad_to_die(&n, f, o);
                    }
                    if f.pads.iter().zip(&o.pads).any(|(a, c)| a.padstack.extra != c.padstack.extra) {
                        let _ = ticad_model::padstack::write_footprint(&mut n, f);
                    }
                    out.push(n)
                }
                _ => out.push(it.clone()),
            },
            _ => {
                let _ = i;
                out.push(it.clone());
            }
        }
    }
    if let Some(p) = last_net_decl {
        for (k, d) in new_net_decls.into_iter().enumerate() {
            out.insert(p + k, d);
        }
    }
    for t in &b.tracks {
        if !seen.contains(&t.uuid) {
            out.push(track_node(b, t, &nf));
        }
    }
    for v in &b.vias {
        if !seen.contains(&v.uuid) {
            out.push(via_node(b, v, &nf));
        }
    }
    for g in &b.groups {
        if !seen_groups.contains(&g.uuid) {
            out.push(g.to_node_for(b.version));
        }
    }
    for t in &b.texts {
        if !seen.contains(&t.uuid) {
            out.push(t.to_node());
        }
    }
    let mut root = Sexpr::List(out);
    if ticad_model::layerdefs::changed(orig_board, b) {
        // Only fails on a non-list root, which `orig` never is.
        let _ = ticad_model::layerdefs::write(b, &mut root);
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
    if ticad_model::fab::changed(orig_board, b) {
        let _ = ticad_model::fab::write(b, &mut root);
    }
    if ticad_model::region::changed(orig_board, b) {
        let _ = ticad_model::region::write(b, &mut root);
    }
    if ticad_model::diffpair::changed(orig_board, b) {
        let _ = ticad_model::diffpair::write(b, &mut root);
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
    if ticad_model::netgroup::changed(orig_board, b) {
        let _ = ticad_model::netgroup::write(b, &mut root);
    }
    root
}

fn patch_pad_nets(node: &Sexpr, b: &Board, f: &Footprint, nf: &NetFmtHandle) -> Sexpr {
    let mut n = node.clone();
    let mut pads = f.pads.iter();
    for c in n.as_list_mut().unwrap().iter_mut().skip(1) {
        if !c.is("pad") {
            continue;
        }
        let Some(p) = pads.next() else { break };
        let list = c.as_list_mut().unwrap();
        list.retain(|x| !x.is("net"));
        if !p.net.is_none() {
            // Insert before (pinfunction|pintype|uuid) to keep KiCad's field order.
            let pos = list.iter().position(|x| x.is("pinfunction") || x.is("pintype") || x.is("uuid")).unwrap_or(list.len());
            list.insert(pos, nf.0.pad_node(b.net_name(p.net)));
        }
    }
    n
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

fn patch_zone_fills(node: &Sexpr, z: &Zone) -> Sexpr {
    let mut v: Vec<Sexpr> = node.as_list().unwrap().iter().filter(|c| !c.is("filled_polygon")).cloned().collect();
    for (l, pts) in z.fills.iter() {
        let mut p = vec![a("pts")];
        p.extend(pts.iter().map(|q| xy("xy", *q)));
        v.push(l_(vec![a("filled_polygon"), l_(vec![a("layer"), st(l.name())]), l_(p)]));
    }
    Sexpr::List(v)
}

fn l_(v: Vec<Sexpr>) -> Sexpr {
    Sexpr::List(v)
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
