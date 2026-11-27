//! The netclass part of a board's `.kicad_pro`: its net classes, their net patterns and their
//! explicit net assignments. Edits change the board's rules through `Op::SetNetclasses` (so they
//! are undoable); a save writes them here. Every other key of the project document is kept, and
//! entries that are still present keep their place in the file.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use ticad_model::units::to_mm;
use ticad_model::{Nm, NetClass};

/// The netclass state of a board: its classes and explicit assignments.
pub type NetclassState = (Vec<NetClass>, HashMap<String, Vec<usize>>);

/// A project document with no netclass content, for a board that has no `.kicad_pro` yet.
pub fn new_project_doc(filename: &str) -> Value {
    json!({ "meta": { "filename": filename, "version": 3 }, "net_settings": { "classes": [], "meta": { "version": 4 } } })
}

/// A length in KiCad's JSON form: millimetres, rounded to the micrometre.
fn mm_json(n: Nm) -> Value {
    json!((to_mm(n) * 1e6).round() / 1e6)
}

fn assignment_json(names: &[String]) -> Value {
    match names {
        [one] => json!(one),
        many => json!(many),
    }
}

/// The names a `netclass_assignments` value holds (a name, or a list of names).
fn assignment_names(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        other => other.as_str().map(str::to_owned).into_iter().collect(),
    }
}

/// `doc` with the object-pair clearance table (REQ_RUL_031) set to `pairs`, as
/// `board.design_settings.clearance_pairs` in millimetres. An empty table removes the key; every
/// other key is kept.
pub fn with_clearance_pairs(mut doc: Value, pairs: &[(String, String, Nm)]) -> Result<Value, String> {
    let root = doc.as_object_mut().ok_or("not a JSON object")?;
    let board = root.entry("board").or_insert_with(|| json!({}));
    let board = board.as_object_mut().ok_or("board is not an object")?;
    let ds = board.entry("design_settings").or_insert_with(|| json!({}));
    let ds = ds.as_object_mut().ok_or("design_settings is not an object")?;
    if pairs.is_empty() {
        ds.remove("clearance_pairs");
    } else {
        let cells = pairs.iter().map(|(a, b, c)| json!({ "a": a, "b": b, "clearance": mm_json(*c) })).collect();
        ds.insert("clearance_pairs".into(), Value::Array(cells));
    }
    Ok(doc)
}

/// `doc` with its netclass content set to `state`. Classes are matched by name; patterns and
/// assignments that are still in the state keep their entry, and new ones go at the end.
pub fn with_netclasses(mut doc: Value, classes: &[NetClass], net_to_class: &HashMap<String, Vec<usize>>) -> Result<Value, String> {
    let root = doc.as_object_mut().ok_or("not a JSON object")?;
    let ns = root.entry("net_settings").or_insert_with(|| json!({ "meta": { "version": 4 } }));
    let ns = ns.as_object_mut().ok_or("net_settings is not an object")?;

    let old_classes: Vec<Value> = ns.get("classes").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out_classes = Vec::with_capacity(classes.len());
    for c in classes {
        let mut o = old_classes
            .iter()
            .find(|x| x.get("name").and_then(Value::as_str) == Some(c.name.as_str()))
            .and_then(|x| x.as_object().cloned())
            .unwrap_or_default();
        o.insert("name".into(), json!(c.name));
        for (k, v) in [
            ("clearance", c.clearance),
            ("track_width", c.track_width),
            ("via_diameter", c.via_diameter),
            ("via_drill", c.via_drill),
            ("microvia_diameter", c.microvia_diameter),
            ("microvia_drill", c.microvia_drill),
            ("diff_pair_width", c.diff_pair_width),
            ("diff_pair_gap", c.diff_pair_gap),
            ("diff_pair_via_gap", c.diff_pair_via_gap),
        ] {
            match v {
                Some(n) => {
                    o.insert(k.into(), mm_json(n));
                }
                None => {
                    o.remove(k);
                }
            }
        }
        match c.priority {
            Some(p) => {
                o.insert("priority".into(), json!(p));
            }
            None => {
                o.remove("priority");
            }
        }
        out_classes.push(Value::Object(o));
    }
    ns.insert("classes".into(), Value::Array(out_classes));

    // Patterns: (class, pattern) pairs in class order.
    // An empty list is no key: a project with no patterns has none.
    let mut pats_left: Vec<(String, String)> = classes.iter().flat_map(|c| c.patterns.iter().map(move |p| (c.name.clone(), p.clone()))).collect();
    let old: Vec<Value> = ns.get("netclass_patterns").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for e in old {
        let key = (e.get("netclass").and_then(Value::as_str), e.get("pattern").and_then(Value::as_str));
        if let Some(i) = pats_left.iter().position(|(c, p)| Some(c.as_str()) == key.0 && Some(p.as_str()) == key.1) {
            pats_left.remove(i);
            out.push(e);
        }
    }
    out.extend(pats_left.into_iter().map(|(c, p)| json!({ "netclass": c, "pattern": p })));
    set_or_drop(ns, "netclass_patterns", out);

    // Assignments: net -> class name(s), sorted for the nets that are new.
    let mut now: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (net, idx) in net_to_class {
        let names: Vec<String> = idx.iter().filter_map(|i| classes.get(*i)).map(|c| c.name.clone()).collect();
        if !names.is_empty() {
            now.insert(net.clone(), names);
        }
    }
    let old: Map<String, Value> = ns.get("netclass_assignments").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for (net, v) in old {
        if let Some(names) = now.remove(&net) {
            // A value that names the same classes stays as it was written (name or list).
            let keep = if assignment_names(&v) == names { v } else { assignment_json(&names) };
            out.insert(net, keep);
        }
    }
    for (net, names) in now {
        out.insert(net, assignment_json(&names));
    }
    if out.is_empty() {
        ns.remove("netclass_assignments");
    } else {
        ns.insert("netclass_assignments".into(), Value::Object(out));
    }
    Ok(doc)
}

/// Set a list key of `ns`, or drop it when the list is empty.
fn set_or_drop(ns: &mut Map<String, Value>, key: &str, list: Vec<Value>) {
    if list.is_empty() {
        ns.remove(key);
    } else {
        ns.insert(key.into(), Value::Array(list));
    }
}
