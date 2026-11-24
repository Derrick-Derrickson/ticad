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

/// Write one field into a `(property ...)` node, keeping children we do not model (uuid, unlocked).
fn patch_field_node(node: &mut Sexpr, f: &Field) {
    let v = node.as_list_mut().unwrap();
    let mut head = vec![v[0].clone(), st(&f.name), st(&f.text)];
    // A legacy `hide` atom is dropped here: visibility is written as (hide yes).
    head.extend(v.iter().skip(3).filter(|x| x.as_str() != Some("hide")).cloned());
    *v = head;
    v.retain(|x| !x.is("hide"));
    let mut at = vec![a("at"), a(fmt_mm(f.position.x)), a(fmt_mm(f.position.y))];
    if f.style.angle != 0.0 {
        at.push(a(fmt_angle(f.style.angle)));
    }
    set_child(v, l(at));
    set_child(v, l(vec![a("layer"), st(f.layer.name())]));
    if !f.visible {
        set_child(v, yes("hide"));
    }
    // effects: rebuild font and justify, keep other children.
    let mut eff = v.iter().find(|x| x.is("effects")).cloned().unwrap_or_else(|| l(vec![a("effects")]));
    {
        let e = eff.as_list_mut().unwrap();
        e.retain(|x| !x.is("font") && !x.is("justify") && !x.is("hide") && x.as_str() != Some("hide"));
        let mut font = vec![a("font"), l(vec![a("size"), a(fmt_mm(f.size.0)), a(fmt_mm(f.size.1))])];
        font.push(l(vec![a("thickness"), a(fmt_mm(f.style.thickness))]));
        if f.style.bold {
            font.push(yes("bold"));
        }
        if f.style.italic {
            font.push(yes("italic"));
        }
        e.insert(1, l(font));
        let mut j = vec![a("justify")];
        j.extend(f.style.justify.split_whitespace().map(a));
        if f.style.mirror {
            j.push(a("mirror"));
        }
        if j.len() > 1 {
            e.insert(2, l(j));
        }
    }
    match v.iter().position(|x| x.is("effects")) {
        Some(i) => v[i] = eff,
        None => v.push(eff),
    }
}

fn is_field_node(x: &Sexpr) -> bool {
    x.is("property") && x.arg(0).and_then(|n| n.as_str()).is_some_and(|n| !n.starts_with("ticad:"))
}

/// Write the footprint's fields into its `(property ...)` nodes: the i-th field goes to the i-th
/// node, surplus nodes are dropped, new fields are added after the last property.
pub fn patch_fields(node: &Sexpr, fields: &[Field]) -> Sexpr {
    let mut n = node.clone();
    let v = n.as_list_mut().unwrap();
    let (mut k, mut last, mut i) = (0, None, 1);
    while i < v.len() {
        if is_field_node(&v[i]) {
            match fields.get(k) {
                Some(f) => {
                    patch_field_node(&mut v[i], f);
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
    let mut at = last.or_else(|| v.iter().rposition(|x| x.is("at") || x.is("layer"))).map_or(v.len(), |p| p + 1);
    for f in &fields[k..] {
        let mut nd = l(vec![a("property"), st(""), st(""), l(vec![a("uuid"), st(crate::ops::new_uuid())])]);
        patch_field_node(&mut nd, f);
        v.insert(at, nd);
        at += 1;
    }
    n
}
