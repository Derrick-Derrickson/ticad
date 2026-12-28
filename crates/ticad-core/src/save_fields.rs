//! Saving footprint fields (`(property ...)` nodes) from `Footprint::fields`.

use ticad_model::{fmt_mm, Field};
use crate::save::fmt_angle;
use ticad_sexpr::Sexpr;

fn a(s: impl Into<String>) -> Sexpr {
    Sexpr::atom(s)
}
fn st(s: impl Into<String>) -> Sexpr {
    Sexpr::string(s)
}
fn l(v: Vec<Sexpr>) -> Sexpr {
    Sexpr::list(v)
}


/// Replace or insert `new` (a child node) in `list`, matching on its head. Inserted before
/// `(uuid ..)`/`(effects ..)` when present so the usual KiCad order is kept.
fn set_child(list: &mut Vec<Sexpr>, new: Sexpr) {
    let head = new.head().unwrap_or("").to_owned();
    match list.iter().position(|x| x.is(&head)) {
        Some(i) => list[i] = new,
        None => {
            let at = list.iter().position(|x| x.is("uuid") || x.is("effects")).unwrap_or(list.len());
            list.insert(at, new);
        }
    }
}

fn yes(head: &str) -> Sexpr {
    l(vec![a(head), a("yes")])
}

/// Set or remove a boolean flag (`(head yes)` child or bare `head` atom) in `list`.
fn set_flag(list: &mut Vec<Sexpr>, head: &str, on: bool) {
    list.retain(|x| !x.is(head) && x.as_str() != Some(head));
    if on {
        set_child(list, yes(head));
    }
}

/// Same atom/string kind as `like`, with new text.
fn like(like: &Sexpr, s: &str) -> Sexpr {
    if matches!(like, Sexpr::Atom(_)) { a(s) } else { st(s) }
}

/// Write the differences between `o` (the field as loaded) and `f` into a `(property ...)` node.
/// Only changed attributes are touched, so children the model does not carry (face, color,
/// knockout, uuid, ...) and a bare node without at/layer/effects survive. `o` is `None` for a
/// new node, which gets everything written.
fn patch_field_node(node: &mut Sexpr, f: &Field, o: Option<&Field>) {
    let v = node.as_list_mut().unwrap();
    while v.len() < 3 {
        v.push(st(""));
    }
    let ch = |g: &dyn Fn(&Field) -> bool| o.is_none_or(g);
    if o.is_none_or(|o| o.name != f.name) {
        v[1] = like(&v[1], &f.name);
    }
    if o.is_none_or(|o| o.text != f.text) {
        v[2] = st(&f.text);
    }
    if ch(&|o| o.position != f.position || o.style.angle != f.style.angle) {
        let moved = o.is_none_or(|o| o.position != f.position);
        let turned = o.is_none_or(|o| o.style.angle != f.style.angle);
        match v.iter().position(|x| x.is("at")) {
            Some(i) => {
                let at = v[i].as_list_mut().unwrap();
                at.resize(at.len().max(3), a("0"));
                if moved {
                    at[1] = a(fmt_mm(f.position.x));
                    at[2] = a(fmt_mm(f.position.y));
                }
                if turned {
                    at.truncate(3);
                    if f.style.angle != 0.0 {
                        at.push(a(fmt_angle(f.style.angle)));
                    }
                }
            }
            None => {
                let mut at = vec![a("at"), a(fmt_mm(f.position.x)), a(fmt_mm(f.position.y))];
                if f.style.angle != 0.0 {
                    at.push(a(fmt_angle(f.style.angle)));
                }
                set_child(v, l(at));
            }
        }
    }
    if ch(&|o| o.layer != f.layer) {
        match v.iter_mut().find(|x| x.is("layer")) {
            // Keep trailing flags such as `knockout`.
            Some(n) => {
                let ln = n.as_list_mut().unwrap();
                if ln.len() > 1 {
                    ln[1] = st(f.layer.name());
                } else {
                    ln.push(st(f.layer.name()));
                }
            }
            None => set_child(v, l(vec![a("layer"), st(f.layer.name())])),
        }
    }
    if ch(&|o| o.visible != f.visible) {
        set_flag(v, "hide", !f.visible);
        if f.visible
            && let Some(e) = v.iter_mut().find(|x| x.is("effects")) {
                set_flag(e.as_list_mut().unwrap(), "hide", false);
            }
    }
    let font_changed = ch(&|o| o.size != f.size || o.style.thickness != f.style.thickness || o.style.bold != f.style.bold || o.style.italic != f.style.italic);
    let just_changed = ch(&|o| o.style.justify != f.style.justify || o.style.mirror != f.style.mirror);
    if !font_changed && !just_changed {
        return;
    }
    let ei = match v.iter().position(|x| x.is("effects")) {
        Some(i) => i,
        None => {
            v.push(l(vec![a("effects")]));
            v.len() - 1
        }
    };
    let e = v[ei].as_list_mut().unwrap();
    if font_changed {
        if !e.iter().any(|x| x.is("font")) {
            e.insert(1, l(vec![a("font")]));
        }
        let font = e.iter_mut().find(|x| x.is("font")).unwrap().as_list_mut().unwrap();
        if o.is_none_or(|o| o.size != f.size) {
            set_child(font, l(vec![a("size"), a(fmt_mm(f.size.0)), a(fmt_mm(f.size.1))]));
        }
        if o.is_none_or(|o| o.style.thickness != f.style.thickness) {
            set_child(font, l(vec![a("thickness"), a(fmt_mm(f.style.thickness))]));
        }
        if o.is_none_or(|o| o.style.bold != f.style.bold) && (f.style.bold || o.is_some()) {
            set_flag(font, "bold", f.style.bold);
        }
        if o.is_none_or(|o| o.style.italic != f.style.italic) && (f.style.italic || o.is_some()) {
            set_flag(font, "italic", f.style.italic);
        }
    }
    if just_changed {
        e.retain(|x| !x.is("justify"));
        let mut j = vec![a("justify")];
        j.extend(f.style.justify.split_whitespace().map(a));
        if f.style.mirror {
            j.push(a("mirror"));
        }
        if j.len() > 1 {
            let at = e.iter().position(|x| x.is("font")).map_or(e.len(), |p| p + 1);
            e.insert(at, l(j));
        }
    }
}

fn is_field_node(x: &Sexpr) -> bool {
    x.is("property") && x.arg(0).and_then(|n| n.as_str()).is_some_and(|n| !n.starts_with("ticad:") || n == ticad_model::footprint::REVISION_PROP)
}

/// Write the footprint's fields into its `(property ...)` nodes: the i-th field goes to the i-th
/// node, surplus nodes are dropped, new fields are added after the last property. `origs` are the
/// fields as loaded; nodes whose field is unchanged are left byte-identical.
pub fn patch_fields(node: &Sexpr, fields: &[Field], origs: &[Field]) -> Sexpr {
    let mut n = node.clone();
    let v = n.as_list_mut().unwrap();
    let (mut k, mut last, mut i) = (0, None, 1);
    while i < v.len() {
        if is_field_node(&v[i]) {
            match fields.get(k) {
                Some(f) => {
                    if origs.get(k) != Some(f) {
                        patch_field_node(&mut v[i], f, origs.get(k));
                    }
                    last = Some(i);
                    k += 1;
                }
                None => {
                    v.remove(i);
                    continue;
                }
            }
        }
        i += 1;
    }
    let at = last.or_else(|| v.iter().rposition(|x| x.is("at") || x.is("layer"))).map_or(v.len(), |p| p + 1);
    let owner = node.child_str("uuid").unwrap_or("").to_owned();
    for (j, f) in fields[k..].iter().enumerate() {
        let mut nd = l(vec![a("property"), st(""), st(""), l(vec![a("uuid"), st(derived_uuid(&owner, k + j))])]);
        patch_field_node(&mut nd, f, None);
        v.insert(at + j, nd);
    }
    n
}

/// The uuid of a new field node: derived from its footprint and the field's index, not drawn at
/// random, so that saving the same board twice gives the same bytes (FNV-1a, 128 bit).
pub fn derived_uuid(owner: &str, index: usize) -> String {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in format!("{owner}\u{0}field {index}").bytes() {
        h ^= u128::from(byte);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    uuid::Uuid::from_u128(h).to_string()
}
