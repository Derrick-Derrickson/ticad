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

/// A length in KiCad's JSON form: millimetres, rounded to the nanometre (1e-6 mm).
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

/// `doc` with `board.design_settings.auto_refill` (REQ_RTE_143) set when `auto_refill` is true.
/// When false, removes the key; every other key is kept.
pub fn with_auto_refill(mut doc: Value, auto_refill: bool) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    if auto_refill {
        ds.insert("auto_refill".into(), json!(true));
    } else {
        ds.remove("auto_refill");
    }
    Ok(doc)
}

/// `doc` with `board.design_settings.teardrop_auto_update` (REQ_RTE_100) set to false when `off`.
/// Updating is the default, so otherwise the key is removed; every other key is kept.
pub fn with_teardrop_update_off(mut doc: Value, off: bool) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    if off {
        ds.insert("teardrop_auto_update".into(), json!(false));
    } else {
        ds.remove("teardrop_auto_update");
    }
    Ok(doc)
}

/// `doc` with `board.design_settings.rule_severities` (REQ_RUL_014) set to `severities`.
/// An empty map removes the key; every other key is kept.
pub fn with_rule_severities(mut doc: Value, severities: &BTreeMap<String, String>) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    if severities.is_empty() {
        ds.remove("rule_severities");
    } else {
        let obj: Map<String, Value> = severities.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        ds.insert("rule_severities".into(), Value::Object(obj));
    }
    Ok(doc)
}

/// Key string of a KiCad `drc_exclusions` entry (`[key, comment]` pair or legacy `"key"` /
/// `"key|[comment]"` string).
fn exclusion_entry_key(v: &Value) -> Option<&str> {
    match v {
        Value::Array(arr) => arr.first().and_then(Value::as_str),
        Value::String(s) => Some(s.split("|[").next().unwrap_or(s.as_str())),
        _ => None,
    }
}

/// `doc` with `board.design_settings.drc_exclusions` (REQ_RUL_158..160) merged with `exclusions`
/// (`(key, comment)` pairs) in KiCad's `[key, comment]` pair form. Existing entries not in
/// `remove_keys` (such as exclusions written by KiCad outside ticad) are preserved. Only removes
/// the key when the resulting list is empty; every other key is kept.
pub fn with_drc_exclusions(
    mut doc: Value,
    exclusions: &[(String, String)],
    remove_keys: &[String],
) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    let by_key: HashMap<&str, &str> = exclusions.iter().map(|(k, c)| (k.as_str(), c.as_str())).collect();
    let mut written = std::collections::HashSet::new();
    let mut merged = Vec::new();
    if let Some(existing) = ds.get("drc_exclusions").and_then(Value::as_array) {
        for entry in existing {
            if let Some(k) = exclusion_entry_key(entry) {
                if let Some(&comment) = by_key.get(k) {
                    if written.insert(k) {
                        merged.push(json!([k, comment]));
                    }
                } else if !remove_keys.iter().any(|rk| rk == k) {
                    merged.push(entry.clone());
                }
            } else {
                merged.push(entry.clone());
            }
        }
    }
    for (k, comment) in exclusions {
        if written.insert(k.as_str()) {
            merged.push(json!([k, comment]));
        }
    }
    if merged.is_empty() {
        ds.remove("drc_exclusions");
    } else {
        ds.insert("drc_exclusions".into(), Value::Array(merged));
    }
    Ok(doc)
}

fn design_settings_mut(doc: &mut Value) -> Result<&mut Map<String, Value>, String> {
    let root = doc.as_object_mut().ok_or("not a JSON object")?;
    let board = root.entry("board").or_insert_with(|| json!({}));
    let board = board.as_object_mut().ok_or("board is not an object")?;
    let ds = board.entry("design_settings").or_insert_with(|| json!({}));
    ds.as_object_mut().ok_or_else(|| "design_settings is not an object".to_owned())
}

/// `doc` with `board.design_settings.{track_widths,via_dimensions,diff_pair_dimensions}` set.
pub fn with_predefined_sizes(mut doc: Value, sizes: &ticad_model::defaults::PredefinedSizes) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    ds.insert("track_widths".into(), Value::Array(sizes.track_widths.iter().map(|w| mm_json(*w)).collect()));
    ds.insert(
        "via_dimensions".into(),
        Value::Array(
            sizes
                .via_sizes
                .iter()
                .map(|v| json!({ "diameter": mm_json(v.diameter), "drill": mm_json(v.drill) }))
                .collect(),
        ),
    );
    ds.insert(
        "diff_pair_dimensions".into(),
        Value::Array(
            sizes
                .diff_pair_dimensions
                .iter()
                .map(|d| json!({ "width": mm_json(d.width), "gap": mm_json(d.gap), "via_gap": mm_json(d.via_gap) }))
                .collect(),
        ),
    );
    Ok(doc)
}

/// `doc` with `board.design_settings.defaults` per-layer-class fields set.
pub fn with_text_graphic_defaults(
    mut doc: Value,
    d: &ticad_model::defaults::TextGraphicDefaults,
) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    let defaults = ds.entry("defaults").or_insert_with(|| json!({}));
    let def = defaults.as_object_mut().ok_or("defaults is not an object")?;
    let write_cls = |def: &mut Map<String, Value>, prefix: &str, c: &ticad_model::defaults::LayerClassDefaults| {
        def.insert(format!("{prefix}_line_width"), mm_json(c.line_width));
        def.insert(format!("{prefix}_text_size_h"), mm_json(c.text_size.1));
        def.insert(format!("{prefix}_text_size_v"), mm_json(c.text_size.0));
        def.insert(format!("{prefix}_text_thickness"), mm_json(c.text_thickness));
        def.insert(format!("{prefix}_text_italic"), json!(c.italic));
        def.insert(format!("{prefix}_text_upright"), json!(c.keep_upright));
    };
    write_cls(def, "copper", &d.copper);
    write_cls(def, "silk", &d.silk);
    write_cls(def, "fab", &d.fab);
    write_cls(def, "other", &d.other);
    def.insert("courtyard_line_width".into(), mm_json(d.courtyard_line_width));
    def.insert("board_outline_line_width".into(), mm_json(d.board_outline_line_width));
    Ok(doc)
}

/// `doc` with `board.design_settings.defaults` dimension fields set.
pub fn with_dim_defaults(mut doc: Value, d: &ticad_model::annot::DimStyle) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    let defaults = ds.entry("defaults").or_insert_with(|| json!({}));
    let def = defaults.as_object_mut().ok_or("defaults is not an object")?;
    match d.unit {
        ticad_model::numeric::LengthUnit::In => {
            def.insert("dimension_units".into(), json!(0));
        }
        ticad_model::numeric::LengthUnit::Mil => {
            def.insert("dimension_units".into(), json!(1));
        }
        ticad_model::numeric::LengthUnit::Mm => {
            def.insert("dimension_units".into(), json!(2));
        }
        // KiCad's dimension_units=3 is AUTOMATIC; micrometres has no KiCad code.
        ticad_model::numeric::LengthUnit::Um => {
            def.remove("dimension_units");
        }
    }
    match d.precision {
        // KiCad values 6..=9 are variable-precision modes; plain decimal counts max at 5.
        Some(p) if p <= 5 => {
            def.insert("dimension_precision".into(), json!(p));
        }
        None | Some(_) => {
            def.remove("dimension_precision");
        }
    }
    let dims = def.entry("dimensions").or_insert_with(|| json!({}));
    let dims = dims.as_object_mut().ok_or("dimensions is not an object")?;
    dims.insert("arrow_length".into(), json!(d.arrow_size));
    dims.insert("extension_offset".into(), json!(d.ext_offset));
    dims.insert(
        "keep_text_aligned".into(),
        json!(d.text_orientation == ticad_model::annot::TextOrientation::Aligned),
    );
    Ok(doc)
}

/// `doc` with `board.design_settings.rules` mask web and mask-to-copper clearance set.
pub fn with_mask_settings(mut doc: Value, min_mask_web: Nm, mask_to_copper_clearance: Nm) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    let rules = ds.entry("rules").or_insert_with(|| json!({}));
    let r = rules.as_object_mut().ok_or("rules is not an object")?;
    r.insert("solder_mask_min_width".into(), mm_json(min_mask_web));
    r.insert("solder_mask_to_copper_clearance".into(), mm_json(mask_to_copper_clearance));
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
    // A project's Default class stays when the board has none in memory: it carries KiCad
    // settings ticad does not model (wire and bus widths, colours) besides the board rules.
    if !classes.iter().any(|c| c.name == "Default")
        && let Some(d) = old_classes.iter().find(|x| x.get("name").and_then(Value::as_str) == Some("Default"))
    {
        out_classes.insert(0, d.clone());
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

/// The board rules a project file holds outside the named net classes: the Default class's
/// clearance, track width and via size, and the design-rule minimums.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardRuleState {
    /// `(clearance, track_width, via_size, via_drill)`, KiCad's Default class.
    pub defaults: (Nm, Nm, Nm, Nm),
    /// `board.design_settings.rules` minimums, in the order of [`MINIMUM_KEYS`].
    pub minimums: [Nm; 10],
    pub resolved_spokes: u32,
}

/// The `board.design_settings.rules` keys of [`BoardRuleState::minimums`].
pub const MINIMUM_KEYS: [&str; 10] = [
    "min_clearance",
    "min_track_width",
    "min_via_diameter",
    "min_through_hole_diameter",
    "min_hole_clearance",
    "min_copper_edge_clearance",
    "min_hole_to_hole",
    "min_via_annular_width",
    "min_silk_clearance",
    "min_connection",
];

impl BoardRuleState {
    pub fn of(r: &ticad_model::board::Rules) -> BoardRuleState {
        BoardRuleState {
            defaults: (r.clearance, r.track_width, r.via_size, r.via_drill),
            minimums: [
                r.min_clearance,
                r.min_track_width,
                r.min_via_diameter,
                r.min_through_hole,
                r.min_hole_clearance,
                r.min_copper_edge_clearance,
                r.min_hole_to_hole,
                r.min_annular_ring,
                r.min_silk_clearance,
                r.min_connection,
            ],
            resolved_spokes: r.min_resolved_spokes,
        }
    }
}

/// `doc` with the Default net class carrying `defaults` (`(clearance, track_width, via_size,
/// via_drill)`): the entry is added at the front when missing, its other keys are kept.
pub fn with_default_class(mut doc: Value, defaults: (Nm, Nm, Nm, Nm)) -> Result<Value, String> {
    let root = doc.as_object_mut().ok_or("not a JSON object")?;
    let ns = root.entry("net_settings").or_insert_with(|| json!({ "meta": { "version": 4 } }));
    let ns = ns.as_object_mut().ok_or("net_settings is not an object")?;
    let classes = ns.entry("classes").or_insert_with(|| json!([]));
    let classes = classes.as_array_mut().ok_or("classes is not an array")?;
    let i = match classes.iter().position(|c| c.get("name").and_then(Value::as_str) == Some("Default")) {
        Some(i) => i,
        None => {
            classes.insert(0, json!({ "name": "Default", "priority": i32::MAX }));
            0
        }
    };
    let c = classes[i].as_object_mut().ok_or("a class is not an object")?;
    let (clearance, track, via, drill) = defaults;
    for (k, v) in [("clearance", clearance), ("track_width", track), ("via_diameter", via), ("via_drill", drill)] {
        c.insert(k.into(), mm_json(v));
    }
    Ok(doc)
}

/// `doc` with the design-rule minimums of `state` in `board.design_settings.rules`.
pub fn with_rule_minimums(mut doc: Value, state: &BoardRuleState) -> Result<Value, String> {
    let ds = design_settings_mut(&mut doc)?;
    let rules = ds.entry("rules").or_insert_with(|| json!({}));
    let r = rules.as_object_mut().ok_or("rules is not an object")?;
    for (k, v) in MINIMUM_KEYS.iter().zip(state.minimums) {
        r.insert((*k).into(), mm_json(v));
    }
    r.insert("min_resolved_spokes".into(), json!(state.resolved_spokes));
    Ok(doc)
}
