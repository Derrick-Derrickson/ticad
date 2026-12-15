//! Reference documentation for the rule language (REQ_RUL_024, ARCH_RULE_002): one entry per rule
//! kind, object property and expression function, with its signature, units and one example.
//!
//! The entries are generated from the tables the reader and the evaluator use, so they cannot
//! fall behind:
//!
//! - rule kinds: [`RuleKind::ALL`] and the reader's [`ANGLE_KINDS`], [`COUNT_KINDS`] and
//!   [`WORD_KINDS`], with units from [`value_unit`];
//! - properties: the board-aware properties ([`BOARD_PROPS`], `Length`, `Area`, the query-only
//!   `Resolved_Clearance`) and every property of the item tables a condition reads, with type and
//!   unit from those tables;
//! - functions: the functions the evaluator implements.
//!
//! Only the one-line summaries and the examples are written here. The test
//! `req_rul_024_every_rule_kind_property_and_function_documented` fails when a kind, a
//! board-aware property or a function is added without an entry, and parses every example.

use ticad_model::reflect::{Reflect, Unit, ValueType};
use ticad_model::{Footprint, Graphic, Pad, Track, Via, Zone};

use crate::file::{value_unit, ValueUnit, ANGLE_KINDS, COUNT_KINDS, WORD_KINDS};
use crate::model::RuleKind;
use crate::scope::BOARD_PROPS;

/// What an entry documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Topic {
    RuleKind,
    Property,
    Function,
}

impl Topic {
    pub fn as_str(self) -> &'static str {
        match self {
            Topic::RuleKind => "rule kind",
            Topic::Property => "property",
            Topic::Function => "function",
        }
    }
}

/// One documentation entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub topic: Topic,
    pub name: String,
    /// How it is written: a constraint clause, `A.Name`, or a call with its arguments.
    pub signature: String,
    pub units: String,
    /// One sentence on what it is.
    pub summary: String,
    /// A complete rule (for a kind) or a condition expression (for a property or a function).
    pub example: String,
}

impl Entry {
    /// The entry as plain text, as `rule.help` prints it.
    pub fn text(&self) -> String {
        format!(
            "{} ({})\n{}\nSyntax: {}\nUnits: {}\nExample: {}",
            self.name,
            self.topic.as_str(),
            self.summary,
            self.signature,
            self.units,
            self.example
        )
    }
}

/// The summary and the example constraint of each rule kind.
const KIND_DOCS: &[(&str, &str, &str)] = &[
    ("clearance", "The smallest copper-to-copper distance between items on different nets.", "(constraint clearance (min 0.2mm))"),
    ("hole_clearance", "The smallest distance from a drilled hole to copper on another net.", "(constraint hole_clearance (min 0.25mm))"),
    ("track_width", "The width of a track: the smallest, the preferred and the largest.", "(constraint track_width (min 0.15mm) (opt 0.2mm) (max 1mm))"),
    ("via_diameter", "The outer diameter of a via.", "(constraint via_diameter (min 0.45mm))"),
    ("hole_size", "The drill diameter of a via or a plated pad hole.", "(constraint hole_size (min 0.2mm) (max 6.3mm))"),
    ("annular_width", "The width of the copper ring around a via or pad hole.", "(constraint annular_width (min 0.1mm))"),
    ("diff_pair_width", "The track width of a differential pair.", "(constraint diff_pair_width (opt 0.2mm))"),
    ("diff_pair_gap", "The gap between the two tracks of a differential pair.", "(constraint diff_pair_gap (min 0.15mm) (opt 0.18mm))"),
    ("diff_pair_uncoupled", "The longest stretch over which the two tracks of a differential pair may run apart.", "(constraint diff_pair_uncoupled (max 5mm))"),
    ("length", "The routed length of a net.", "(constraint length (min 10mm) (max 50mm))"),
    ("delay", "The propagation delay of a net.", "(constraint delay (max 500ps))"),
    ("skew", "The largest length difference allowed between the nets of a matched group.", "(constraint skew (max 0.5mm))"),
    ("allowed_side", "The sides of the board a component may be placed on.", "(constraint allowed_side (allowed top))"),
    ("allowed_rotation", "The rotations in degrees a component may be placed at.", "(constraint allowed_rotation (allowed 0 90))"),
    ("height", "The largest height a component may have, for example inside a rule area.", "(constraint height (max 3mm))"),
    ("solder_mask_expansion", "How far the solder mask opening extends beyond a pad.", "(constraint solder_mask_expansion (opt 0.05mm))"),
    ("solder_paste_abs_margin", "The solder paste margin of a pad as a length; a negative margin shrinks the opening.", "(constraint solder_paste_abs_margin (opt -0.02mm))"),
    ("solder_paste_rel_margin", "The solder paste margin of a pad relative to its size.", "(constraint solder_paste_rel_margin (opt -5%))"),
    ("zone_connection", "How a pad connects to a zone on its net: solid, thermal or none.", "(constraint zone_connection thermal)"),
    ("thermal_relief_gap", "The gap between a pad and the zone around it in a thermal relief.", "(constraint thermal_relief_gap (min 0.5mm))"),
    ("thermal_spoke_width", "The width of the spokes of a thermal relief.", "(constraint thermal_spoke_width (min 0.3mm))"),
    ("thermal_spoke_count", "The number of spokes of a thermal relief.", "(constraint thermal_spoke_count (min 2))"),
    ("thermal_spoke_angle", "The angle of the spokes of a thermal relief.", "(constraint thermal_spoke_angle 45)"),
    ("neck_width", "The narrowest a track may neck down to near a pad.", "(constraint neck_width 0.1mm)"),
    ("neck_length", "The longest a necked-down stretch of track may be.", "(constraint neck_length 1mm)"),
    ("via_count", "The number of vias on a net.", "(constraint via_count (max 4))"),
    ("parallel_length", "The parallel run of two tracks beyond which parallel_clearance applies.", "(constraint parallel_length 10mm)"),
    ("parallel_clearance", "The spacing two tracks keep once they run in parallel for longer than parallel_length.", "(constraint parallel_clearance 0.3mm)"),
    ("track_angle", "The angle at which two track segments meet.", "(constraint track_angle (min 90deg))"),
    ("smd_entry_angle", "The angle at which a track enters an SMD pad.", "(constraint smd_entry_angle (max 45))"),
    ("bend_track_angle", "The angle of a bend in a track.", "(constraint bend_track_angle (min 40deg) (max 120))"),
    ("microvia_stack_height", "The number of microvias that may be stacked on one another.", "(constraint microvia_stack_height (max 2))"),
    ("assertion", "A condition the items must meet; DRC reports each item for which it is false.", "(constraint assertion \"A.Width >= 0.2mm\")"),
    ("disallow", "The item types that may not be placed where the rule applies, such as inside a rule area.", "(constraint disallow track via)"),
    ("via_in_pad", "Whether a via may sit in a pad, and how it is finished: filled or capped.", "(constraint via_in_pad filled)"),
    ("vias_under_smd", "Whether a via may sit under an SMD pad, and how it is finished: filled or capped.", "(constraint vias_under_smd capped)"),
    ("routing_layers", "The layers a net may be routed on.", "(constraint routing_layers F.Cu B.Cu)"),
    ("permitted_layers", "The layers the items may be on.", "(constraint permitted_layers F.Cu)"),
];

/// The words a word kind takes, for its units.
fn kind_words(name: &str) -> &'static str {
    match name {
        "allowed_side" => "top or bottom",
        "allowed_rotation" => "angles in degrees",
        "zone_connection" => "solid, thermal or none",
        "assertion" => "a condition expression in quotes",
        "disallow" => "item types: track, via, pad, zone, text, graphic, hole or footprint",
        "via_in_pad" | "vias_under_smd" => "filled or capped",
        "routing_layers" | "permitted_layers" => "layer names",
        _ => "words",
    }
}

/// The summary and the example condition of each board-aware property.
const PROPERTY_DOCS: &[(&str, &str, &str)] = &[
    ("NetClass", "The net class of the item's net, or Default.", "A.NetClass == 'Power'"),
    ("NetName", "The name of the item's net.", "A.NetName == '/SDA'"),
    ("Type", "The item type: Track, Via, Pad, Zone, Graphic or Footprint.", "A.Type == 'Via'"),
    ("Layer", "The item's own layer; a via has none.", "A.Layer == 'F.Cu'"),
    ("Via_Type", "The type of a via: Through, Blind or Buried.", "A.Via_Type == 'Blind'"),
    ("Component", "The reference designator of the item's footprint.", "A.Component == 'U1'"),
    ("Footprint", "The library identifier of the item's footprint.", "A.Footprint == 'Resistor_SMD:R_0603_1608Metric'"),
    ("DiffPair", "The differential pair of the item's net; null when the net is in no pair.", "A.DiffPair == 'USB'"),
    ("DiffPairClass", "The net class of the differential pair of the item's net.", "A.DiffPairClass == 'USB_90'"),
    ("NetGroup", "The first net group that holds the item's net.", "A.NetGroup == 'DDR_DQ'"),
    ("ComponentClass", "The component classes of the item's footprint, joined with commas.", "A.ComponentClass == 'Connector'"),
    ("Length", "The length of a track.", "A.Length > 20mm"),
    ("Area", "The area of a zone.", "A.Area > 100mm²"),
    ("Resolved_Clearance", "The clearance the design rules require for the item; in object queries only, not in rule conditions.", "A.Resolved_Clearance > 0.2mm"),
];

/// The board-aware properties: the names [`PROPERTY_DOCS`] must cover.
pub fn board_properties() -> Vec<&'static str> {
    let mut v: Vec<&str> = BOARD_PROPS.to_vec();
    v.extend(["Length", "Area", "Resolved_Clearance"]);
    v
}

/// The signature, summary and example of each expression function.
const FUNCTION_DOCS: &[(&str, &str, &str, &str)] = &[
    ("intersectsArea", "A.intersectsArea('name')", "True when any part of the item is inside the rule area or zone named.", "A.intersectsArea('BGA_escape')"),
    ("enclosedByArea", "A.enclosedByArea('name')", "True when the whole item is inside the rule area or zone named.", "A.enclosedByArea('BGA_escape')"),
    ("insideArea", "A.insideArea('name')", "The older spelling of intersectsArea.", "A.insideArea('BGA_escape')"),
    ("hasComponentClass", "A.hasComponentClass('pattern')", "True when a component class of the item's footprint matches the pattern.", "A.hasComponentClass('Power*')"),
    ("inDiffPair", "A.inDiffPair('pattern')", "True when the item's net is in a differential pair whose name matches the pattern.", "A.inDiffPair('USB*')"),
    ("isCoupledDiffPair", "AB.isCoupledDiffPair()", "True when the two items are on the two nets of one differential pair.", "AB.isCoupledDiffPair()"),
    ("inNetGroup", "A.inNetGroup('pattern')", "True when a net group whose name matches the pattern holds the item's net.", "A.inNetGroup('DDR_*')"),
    ("inPinPair", "A.inPinPair('name')", "Applies the rule to the pin pair named; the pin pair rules read it.", "A.inPinPair('clk_pads')"),
    ("hasNetclass", "A.hasNetclass('pattern')", "True when the net class of the item's net matches the pattern.", "A.hasNetclass('HV*')"),
    ("hasExactNetclass", "A.hasExactNetclass('name')", "True when the net class of the item's net is exactly the name.", "A.hasExactNetclass('Power')"),
    ("isPlated", "A.isPlated()", "True for a via or a plated through-hole pad.", "A.isPlated()"),
    ("memberOf", "A.memberOf('name')", "True when the item is in the footprint or the group named.", "A.memberOf('U1')"),
    ("memberOfGroup", "A.memberOfGroup('name')", "True when the item is in the footprint or the group named.", "A.memberOfGroup('PSU')"),
    ("memberOfFootprint", "A.memberOfFootprint('reference')", "True when the item belongs to the footprint with that reference designator.", "A.memberOfFootprint('J*')"),
    ("getField", "A.getField('name')", "The value of a field of the item's footprint.", "A.getField('Value') == '10k'"),
    ("isBlindVia", "A.isBlindVia()", "True for a blind via.", "A.isBlindVia()"),
    ("isBuriedVia", "A.isBuriedVia()", "True for a buried via.", "A.isBuriedVia()"),
    ("isBlindBuriedVia", "A.isBlindBuriedVia()", "True for a blind or buried via.", "A.isBlindBuriedVia()"),
    ("existsOnLayer", "A.existsOnLayer('pattern')", "True when the layer being checked matches the pattern.", "A.existsOnLayer('*.Cu')"),
];

/// The names of the documented functions.
pub fn function_names() -> Vec<&'static str> {
    FUNCTION_DOCS.iter().map(|f| f.0).collect()
}

/// The names of every rule kind: [`RuleKind::ALL`] and the reader's named kinds.
pub fn kind_names() -> Vec<String> {
    let mut v: Vec<String> = RuleKind::ALL.iter().map(|k| k.as_str().to_owned()).collect();
    for k in ANGLE_KINDS.iter().chain(COUNT_KINDS.iter()).chain(WORD_KINDS.iter()) {
        v.push((*k).to_owned());
    }
    v
}

fn kind_entry(name: &str) -> Option<Entry> {
    let (_, summary, constraint) = KIND_DOCS.iter().find(|d| d.0 == name)?;
    let kind: RuleKind = name.parse().unwrap_or(RuleKind::Other(name.to_owned()));
    let (signature, units) = match value_unit(&kind) {
        ValueUnit::Words if matches!(kind, RuleKind::AllowedSide | RuleKind::AllowedRotation) => (format!("(constraint {name} (allowed WORD ...))"), kind_words(name).to_owned()),
        ValueUnit::Words => (format!("(constraint {name} WORD ...)"), kind_words(name).to_owned()),
        u => (
            format!("(constraint {name} (min VALUE) (opt VALUE) (max VALUE))"),
            match u {
                ValueUnit::Length => "length: mm, or a number with mm, mil, in or um",
                ValueUnit::Picoseconds => "picoseconds (ps)",
                ValueUnit::Ratio => "a ratio (0.05) or a percentage (5%)",
                ValueUnit::Count => "a whole number",
                ValueUnit::Angle => "degrees (deg)",
                ValueUnit::Words => unreachable!(),
            }
            .to_owned(),
        ),
    };
    Some(Entry {
        topic: Topic::RuleKind,
        name: name.to_owned(),
        signature,
        units,
        summary: (*summary).to_owned(),
        example: format!("(rule \"example\"\n  {constraint}\n  (condition \"A.NetClass == 'Power'\"))"),
    })
}

/// The item tables a condition reads properties from, with the item names for the summary.
fn reflected_properties() -> Vec<(&'static str, ValueType, Unit, Vec<&'static str>)> {
    let mut out: Vec<(&'static str, ValueType, Unit, Vec<&'static str>)> = Vec::new();
    let mut add = |item: &'static str, props: Vec<(&'static str, ValueType, Unit)>| {
        for (name, ty, unit) in props {
            match out.iter_mut().find(|p| p.0 == name) {
                Some(p) => p.3.push(item),
                None => out.push((name, ty, unit, vec![item])),
            }
        }
    };
    fn table<T: Reflect>() -> Vec<(&'static str, ValueType, Unit)> {
        T::properties().iter().map(|p| (p.name, p.ty, p.unit)).collect()
    }
    add("tracks", table::<Track>());
    add("vias", table::<Via>());
    add("pads", table::<Pad>());
    add("footprints", table::<Footprint>());
    add("zones", table::<Zone>());
    add("graphics", table::<Graphic>());
    out
}

fn type_units(ty: ValueType, unit: Unit) -> &'static str {
    match (ty, unit) {
        (_, Unit::Length) | (ValueType::Length | ValueType::OptLength, _) => "length: mm, or a number with mm, mil, in or um",
        (_, Unit::Degrees) | (ValueType::Angle | ValueType::OptAngle, _) => "degrees",
        (ValueType::Bool, _) => "true or false",
        (ValueType::Int, _) => "a whole number",
        (ValueType::Float | ValueType::OptFloat, _) => "a number",
        _ => "text",
    }
}

fn type_example(name: &str, ty: ValueType, unit: Unit) -> String {
    match (ty, unit) {
        (_, Unit::Length) | (ValueType::Length | ValueType::OptLength, _) => format!("A.{name} > 0.2mm"),
        (_, Unit::Degrees) | (ValueType::Angle | ValueType::OptAngle, _) => format!("A.{name} == 90"),
        (ValueType::Bool, _) => format!("A.{name} == true"),
        (ValueType::Int | ValueType::Float | ValueType::OptFloat, _) => format!("A.{name} > 1"),
        _ => format!("A.{name} == 'value'"),
    }
}

fn join_items(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Every entry: the rule kinds, then the properties, then the functions, each in table order.
pub fn entries() -> Vec<Entry> {
    let mut out: Vec<Entry> = kind_names().iter().filter_map(|k| kind_entry(k)).collect();
    for name in board_properties() {
        if let Some((_, summary, example)) = PROPERTY_DOCS.iter().find(|d| d.0 == name) {
            let units = match name {
                "Length" | "Resolved_Clearance" => "length: mm, or a number with mm, mil, in or um",
                "Area" => "area: mm²",
                _ => "text",
            };
            out.push(Entry {
                topic: Topic::Property,
                name: name.to_owned(),
                signature: format!("A.{name}"),
                units: units.to_owned(),
                summary: (*summary).to_owned(),
                example: (*example).to_owned(),
            });
        }
    }
    let board = board_properties();
    for (name, ty, unit, items) in reflected_properties() {
        if board.contains(&name) {
            continue;
        }
        out.push(Entry {
            topic: Topic::Property,
            name: name.to_owned(),
            signature: format!("A.{name}"),
            units: type_units(ty, unit).to_owned(),
            summary: format!("The {} property of {}.", name.replace('_', " "), join_items(&items)),
            example: type_example(name, ty, unit),
        });
    }
    for (name, signature, summary, example) in FUNCTION_DOCS {
        out.push(Entry {
            topic: Topic::Function,
            name: (*name).to_owned(),
            signature: (*signature).to_owned(),
            units: "none: it gives true or false, or a value".to_owned(),
            summary: (*summary).to_owned(),
            example: (*example).to_owned(),
        });
    }
    out
}

/// The entries named `topic`: case is ignored, and `A.`, `B.` or `AB.` and a trailing `()` are
/// dropped, so `A.NetClass`, `netclass` and `isPlated()` all find their entry. A name that is both
/// a rule kind and a property (`length`) gives both.
pub fn lookup(topic: &str) -> Vec<Entry> {
    let t = topic.trim();
    let t = t.strip_suffix("()").unwrap_or(t);
    let t = ["AB.", "A.", "B."].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t);
    entries().into_iter().filter(|e| e.name.eq_ignore_ascii_case(t)).collect()
}

/// The word under the text cursor at character `cursor` of `text` (a run of letters, digits and
/// underscores), with whether a `.` comes right before it (a property or a function).
pub fn token_at(text: &str, cursor: usize) -> Option<(String, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let cursor = cursor.min(chars.len());
    let mut start = cursor;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = cursor;
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let dotted = start > 0 && chars[start - 1] == '.';
    Some((chars[start..end].iter().collect(), dotted))
}

/// The entry for the word under the text cursor: after a `.`, a property or a function;
/// otherwise a rule kind first, then a property or a function.
pub fn help_at(text: &str, cursor: usize) -> Option<Entry> {
    let (word, dotted) = token_at(text, cursor)?;
    let mut found = lookup(&word);
    if dotted {
        found.retain(|e| e.topic != Topic::RuleKind);
    }
    found.sort_by_key(|e| e.topic);
    found.into_iter().next()
}

/// The text `rule.help` prints: the entries for `topic`, or with no topic the list of topics.
pub fn help_text(topic: &str) -> Result<String, String> {
    let topic = topic.trim();
    if topic.is_empty() {
        let all = entries();
        let mut out = String::from("Rule language reference. Give a topic, such as rule.help track_width.");
        for t in [Topic::RuleKind, Topic::Property, Topic::Function] {
            let names: Vec<&str> = all.iter().filter(|e| e.topic == t).map(|e| e.name.as_str()).collect();
            out.push_str(&format!("\n{} ({}): {}", heading(t), names.len(), names.join(", ")));
        }
        return Ok(out);
    }
    let found = lookup(topic);
    if found.is_empty() {
        return Err(format!("rule.help: no rule kind, property or function named {topic}"));
    }
    Ok(found.iter().map(Entry::text).collect::<Vec<_>>().join("\n\n"))
}

fn heading(t: Topic) -> &'static str {
    match t {
        Topic::RuleKind => "Rule kinds",
        Topic::Property => "Properties",
        Topic::Function => "Functions",
    }
}
