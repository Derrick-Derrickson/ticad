//! Typed views of the project files. All lengths are millimetres as stored by KiCad.

use serde_json::Value;

/// Board minimums (`board.design_settings.rules`); `None` when the key is absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Minimums {
    pub clearance: Option<f64>,
    pub track_width: Option<f64>,
    pub via_diameter: Option<f64>,
    pub through_hole: Option<f64>,
    pub hole_clearance: Option<f64>,
    pub copper_edge_clearance: Option<f64>,
    pub hole_to_hole: Option<f64>,
    pub annular_ring: Option<f64>,
    pub silk_clearance: Option<f64>,
    pub resolved_spokes: Option<u32>,
}

/// One net class with the net patterns assigned to it. A parameter is `None` when its key is
/// absent (KiCad 9 leaves unset values out; they come from the next class or Default).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetClassSetting {
    pub name: String,
    pub clearance: Option<f64>,
    pub track_width: Option<f64>,
    pub via_diameter: Option<f64>,
    pub via_drill: Option<f64>,
    pub diff_pair_gap: Option<f64>,
    pub microvia_diameter: Option<f64>,
    pub microvia_drill: Option<f64>,
    pub diff_pair_width: Option<f64>,
    pub diff_pair_via_gap: Option<f64>,
    /// KiCad's class priority: lower wins; `None` when the key is absent.
    pub priority: Option<i64>,
    pub patterns: Vec<String>,
}

impl NetClassSetting {
    /// The class as KiCad's `net_settings.classes` entry (patterns live in `netclass_patterns`).
    pub fn to_json(&self) -> Value {
        let mut o = serde_json::json!({ "name": self.name });
        for (k, v) in [
            ("clearance", self.clearance),
            ("track_width", self.track_width),
            ("via_diameter", self.via_diameter),
            ("via_drill", self.via_drill),
            ("microvia_diameter", self.microvia_diameter),
            ("microvia_drill", self.microvia_drill),
            ("diff_pair_width", self.diff_pair_width),
            ("diff_pair_gap", self.diff_pair_gap),
            ("diff_pair_via_gap", self.diff_pair_via_gap),
        ] {
            if let Some(v) = v {
                o[k] = Value::from(v);
            }
        }
        if let Some(p) = self.priority {
            o["priority"] = Value::from(p);
        }
        o
    }
}

/// Everything typed that ticad reads from `.kicad_pro`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub minimums: Minimums,
    /// Names of design checks whose severity is "ignore".
    pub ignored_checks: Vec<String>,
    pub net_classes: Vec<NetClassSetting>,
    /// (net, class name) explicit assignments; a net with several classes has several entries,
    /// in the stored order.
    pub assignments: Vec<(String, String)>,
    /// Layer presets, in KiCad's stored shape (`board.layer_presets`).
    pub layer_presets: Vec<LayerPreset>,
    /// Object-pair clearance cells (`board.design_settings.clearance_pairs`, REQ_RUL_031).
    pub clearance_pairs: Vec<ClearancePairSetting>,
}

/// One cell of the object-pair clearance table: the two object-type names and the clearance in
/// millimetres. The names are kept as written; the rules crate checks them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClearancePairSetting {
    pub a: String,
    pub b: String,
    pub clearance: f64,
}

impl ClearancePairSetting {
    pub fn to_json(&self) -> Value {
        serde_json::json!({ "a": self.a, "b": self.b, "clearance": self.clearance })
    }
}

/// One layer preset as KiCad's `PARAM_LAYER_PRESET` stores it: `name`, `layers` (integer
/// `PCB_LAYER_ID`s), `renderLayers` (visibility names), `activeLayer` (one integer) and
/// `flipBoard`. Edits go through the raw document, which keeps every key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerPreset {
    pub name: String,
    pub layers: Vec<i64>,
    pub render_layers: Vec<String>,
    pub active_layer: Option<i64>,
    pub flip_board: bool,
}

/// Parse the typed settings out of a `.kicad_pro` JSON value.
pub fn settings_from_json(v: &Value) -> Settings {
    let mut s = Settings::default();
    if let Some(sev) = v.pointer("/board/design_settings/rule_severities").and_then(Value::as_object) {
        s.ignored_checks = sev.iter().filter(|(_, v)| v.as_str() == Some("ignore")).map(|(k, _)| k.clone()).collect();
    }
    if let Some(r) = v.pointer("/board/design_settings/rules") {
        let g = |k: &str| r.get(k).and_then(Value::as_f64);
        s.minimums = Minimums {
            clearance: g("min_clearance"),
            track_width: g("min_track_width"),
            via_diameter: g("min_via_diameter"),
            through_hole: g("min_through_hole_diameter"),
            hole_clearance: g("min_hole_clearance"),
            copper_edge_clearance: g("min_copper_edge_clearance"),
            hole_to_hole: g("min_hole_to_hole"),
            annular_ring: g("min_via_annular_width"),
            silk_clearance: g("min_silk_clearance"),
            resolved_spokes: r.get("min_resolved_spokes").and_then(Value::as_u64).map(|n| n as u32),
        };
    }
    if let Some(ns) = v.get("net_settings") {
        for c in ns.get("classes").and_then(Value::as_array).into_iter().flatten() {
            let g = |k: &str| c.get(k).and_then(Value::as_f64);
            s.net_classes.push(NetClassSetting {
                name: c.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
                clearance: g("clearance"),
                track_width: g("track_width"),
                via_diameter: g("via_diameter"),
                via_drill: g("via_drill"),
                diff_pair_gap: g("diff_pair_gap"),
                microvia_diameter: g("microvia_diameter"),
                microvia_drill: g("microvia_drill"),
                diff_pair_width: g("diff_pair_width"),
                diff_pair_via_gap: g("diff_pair_via_gap"),
                priority: c.get("priority").and_then(Value::as_i64),
                patterns: Vec::new(),
            });
        }
        for p in ns.get("netclass_patterns").and_then(Value::as_array).into_iter().flatten() {
            let (Some(cls), Some(pat)) = (p.get("netclass").and_then(Value::as_str), p.get("pattern").and_then(Value::as_str)) else {
                continue;
            };
            if let Some(c) = s.net_classes.iter_mut().find(|c| c.name == cls) {
                c.patterns.push(pat.to_owned());
            }
        }
        for (net, cls) in ns.get("netclass_assignments").and_then(Value::as_object).into_iter().flatten() {
            let names: Vec<&str> = match cls {
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                other => other.as_str().into_iter().collect(),
            };
            for cls in names.into_iter().filter(|c| s.net_classes.iter().any(|n| n.name == *c)) {
                s.assignments.push((net.clone(), cls.to_owned()));
            }
        }
    }
    for c in v.pointer("/board/design_settings/clearance_pairs").and_then(Value::as_array).into_iter().flatten() {
        let (Some(a), Some(b), Some(clearance)) = (c.get("a").and_then(Value::as_str), c.get("b").and_then(Value::as_str), c.get("clearance").and_then(Value::as_f64)) else {
            continue;
        };
        s.clearance_pairs.push(ClearancePairSetting { a: a.to_owned(), b: b.to_owned(), clearance });
    }
    for p in v.pointer("/board/layer_presets").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = p.get("name").and_then(Value::as_str) else { continue };
        let ints = |k: &str| -> Vec<i64> { p.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default() };
        s.layer_presets.push(LayerPreset {
            name: name.to_owned(),
            layers: ints("layers"),
            render_layers: p
                .get("renderLayers")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
            active_layer: p.get("activeLayer").and_then(Value::as_i64),
            flip_board: p.get("flipBoard").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    s
}

/// Grid choices (millimetres) from the `[grid] sizes = [..]` list of `ticad.toml`.
pub fn grid_choices(t: &toml::Table) -> Vec<f64> {
    t.get("grid")
        .and_then(|g| g.get("sizes"))
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64))).collect())
        .unwrap_or_default()
}
