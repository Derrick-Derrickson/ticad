//! Generic object commands: `object.add`, `object.set`, `object.get`, `object.remove`,
//! `object.kinds` and `object.props`. One code path serves every item kind and the design
//! settings. The property tables are `Reflect` (ticad-model); the mapping from a kind to its
//! table is the single `reflected!` table below, and the handlers never match on kinds. Each
//! invocation that changes the board is one commit, so one undo step.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::{find_item, BoardPart, ItemRef};
use ticad_core::{new_uuid, Op};
use ticad_engine::bulk_edit::parse_literal_value;
use ticad_engine::command::Value as EValue;
use ticad_engine::setup::{plan_design_set, setting_get, unknown_setting, SETTINGS};
use ticad_engine::{Engine, Reply};
use ticad_lib::padstack_expr;
use ticad_model::annot::{Barcode, DimStyle, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Board, Footprint, Graphic, GraphicGeom, NetId, Pad, Shape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection};
use ticad_model::fab::FabNote;
use ticad_model::footprint::Attrs;
use ticad_model::group::{Generated, Group};
use ticad_model::item::{Item, ItemKind};
use ticad_model::model_pose;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::numeric::LengthUnit;
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_core::mech_owner;
use ticad_model::reflect::{Reflect, Unit, Value, ValueError, ValueType};
use ticad_model::region::BoardRegion;
use ticad_model::reflect::{back_drill_name, back_drill_resolve};
use ticad_model::stack::{LayerStack, RoughnessModel, StackKind, StackLayer, Stackup, NO_REFERENCE};
use ticad_model::units::{Nm, Point};
use ticad_model::variant::Variant;
use ticad_rules::reflect::RuleReflect;
use ticad_rules::sets::RuleSets;
use ticad_rules::RuleSet;
use ticad_signal::{reference_planes, ReferencePlane};

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

/// One property of a kind, as far as the commands need it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PropInfo {
    pub(crate) name: &'static str,
    pub(crate) ty: ValueType,
    pub(crate) unit: Unit,
    pub(crate) writable: bool,
}

fn infos<T: Reflect>() -> Vec<PropInfo> {
    T::properties()
        .iter()
        .map(|p| PropInfo {
            name: p.name,
            ty: p.ty,
            unit: p.unit,
            writable: p.set.is_some(),
        })
        .collect()
}

/// Maps each kind to its `Reflect` type. Every kind is listed, so a new kind is a compile error
/// here until its table exists. A kind whose type has no field yet has only its UUID.
macro_rules! reflected {
    ($($kind:ident => $t:ty),* $(,)?) => {
        fn reflected_infos(kind: ItemKind) -> Vec<PropInfo> {
            match kind {
                $(ItemKind::$kind => infos::<$t>(),)*
            }
        }
        fn reflected_get(item: &Item, name: &str) -> Result<Value, ValueError> {
            match item {
                $(Item::$kind(x) => <$t as Reflect>::get(x, name),)*
            }
        }
        fn reflected_set(item: &mut Item, name: &str, v: Value) -> Result<(), ValueError> {
            match item {
                $(Item::$kind(x) => <$t as Reflect>::set(x, name, v),)*
            }
        }
    };
}

reflected! {
    Track => Track,
    Via => Via,
    Pad => Pad,
    Footprint => Footprint,
    Zone => Zone,
    Graphic => Graphic,
    Text => TextItem,
    Dimension => Dimension,
    Table => Table,
    Stackup => Stackup,
    Padstack => Padstack,
    PadShape => PadShapeDef,
    Area => Area,
    Variant => Variant,
    Group => Group,
    Generated => Generated,
    FabNote => FabNote,
    Region => BoardRegion,
    Barcode => Barcode,
    Leader => Leader,
    WireBond => ticad_model::wire_bond::WireBond,
}

/// Every property of a kind, the read-only UUID first.
pub(crate) fn kind_props(kind: ItemKind) -> Vec<PropInfo> {
    let mut v = vec![PropInfo {
        name: "UUID",
        ty: ValueType::Str,
        unit: Unit::None,
        writable: false,
    }];
    v.extend(reflected_infos(kind));
    v
}

/// The properties of one stack layer, reached as `object.set stack:<layer> name=value`.
const LAYER_SETTINGS: [(&str, ValueType); 8] = [
    ("weight", ValueType::OptFloat),
    ("roughness_model", ValueType::Str),
    ("roughness", ValueType::Float),
    ("thickness", ValueType::Length),
    ("color", ValueType::Str),
    ("epsilon_r", ValueType::OptFloat),
    ("loss_tangent", ValueType::OptFloat),
    ("cavity_height", ValueType::OptLength),
];

fn layer_setting_type(name: &str) -> Option<ValueType> {
    LAYER_SETTINGS.iter().find(|(p, _)| *p == name).map(|(_, t)| *t)
}

/// The value of one stack layer property, as `object.get stack:<layer> name` shows it.
fn layer_get(l: &StackLayer, name: &str) -> Option<Value> {
    Some(match name {
        "weight" => Value::OptFloat(l.weight),
        "roughness_model" => Value::Str(l.roughness.model.as_str().to_owned()),
        "roughness" => Value::Float(l.roughness.factor),
        "thickness" => Value::Length(l.slab.thickness),
        "color" => Value::Str(l.slab.color.clone()),
        "epsilon_r" => Value::OptFloat(l.slab.epsilon_r),
        "loss_tangent" => Value::OptFloat(l.slab.loss_tangent),
        "cavity_height" => Value::OptLength(l.cavity_height),
        _ => return None,
    })
}

/// Set one stack layer property to a parsed value, checking its range and the layer's locks.
fn layer_set(l: &mut StackLayer, name: &str, v: Value) -> Result<(), String> {
    let bad = |what: &str| format!("object.set: {name}: {what}");
    match (name, v) {
        ("weight", Value::OptFloat(w)) => {
            if w.is_some_and(|x| x <= 0.0) {
                return Err(bad("the copper weight must be positive"));
            }
            l.weight = w;
        }
        ("roughness_model", Value::Str(m)) => {
            l.roughness.model = RoughnessModel::parse(&m).ok_or_else(|| bad(&format!("unknown model '{m}' (none, hammerstad, huray, groiss)")))?;
        }
        ("roughness", Value::Float(f)) => {
            if f < 0.0 {
                return Err(bad("the roughness cannot be negative"));
            }
            l.roughness.factor = f;
        }
        ("thickness", Value::Length(n)) => {
            if l.slab.thickness_locked {
                return Err(bad("the layer's thickness is locked"));
            }
            l.slab.thickness = n;
        }
        ("color", Value::Str(c)) => l.slab.color = c,
        ("epsilon_r", Value::OptFloat(x)) => l.slab.epsilon_r = x,
        ("loss_tangent", Value::OptFloat(x)) => l.slab.loss_tangent = x,
        ("cavity_height", Value::OptLength(c)) => {
            if c.is_some_and(|x| x <= 0) {
                return Err(bad("the cavity height must be positive"));
            }
            l.cavity_height = c;
        }
        _ => return Err(bad("unknown property")),
    }
    Ok(())
}

/// The reference plane properties of a copper stack layer (REQ_RTE_171): the layers in use and
/// the dielectric heights to them, which are derived and read-only, then the user's overrides.
const REFERENCE_SETTINGS: [&str; 6] = [
    "reference_above",
    "reference_above_height",
    "reference_below",
    "reference_below_height",
    "reference_above_override",
    "reference_below_override",
];

/// The override value that leaves a side derived from the stack.
const REFERENCE_AUTO: &str = "auto";

/// The value of one reference plane property; none for another name or a layer that is not copper.
fn reference_get(b: &Board, l: &StackLayer, name: &str) -> Option<Value> {
    if l.kind != StackKind::Copper {
        return None;
    }
    let planes = reference_planes(&b.stack, &b.layers, LayerId::from_name(&l.name)?);
    let over = b.stack.reference_override.get(&l.name);
    let layer = |p: Option<ReferencePlane>| Value::Str(p.map_or_else(|| NO_REFERENCE.to_owned(), |p| p.layer.name()));
    let height = |p: Option<ReferencePlane>| Value::OptLength(p.map(|p| p.height));
    let chosen = |s: Option<&String>| Value::Str(s.map_or(REFERENCE_AUTO, String::as_str).to_owned());
    Some(match name {
        "reference_above" => layer(planes.above),
        "reference_above_height" => height(planes.above),
        "reference_below" => layer(planes.below),
        "reference_below_height" => height(planes.below),
        "reference_above_override" => chosen(over.and_then(|o| o.above.as_ref())),
        "reference_below_override" => chosen(over.and_then(|o| o.below.as_ref())),
        _ => return None,
    })
}

/// Set `reference_above_override` or `reference_below_override` of a copper layer to a copper
/// layer on that side, `none` or `auto`. The derived reference properties are refused.
fn reference_set(stack: &mut LayerStack, idx: usize, name: &str, text: &str) -> Result<(), String> {
    let above = match name {
        "reference_above_override" => true,
        "reference_below_override" => false,
        _ => return Err(format!("object.set: {name} is read-only; set reference_above_override or reference_below_override")),
    };
    let layer = &stack.layers[idx];
    if layer.kind != StackKind::Copper {
        return Err(format!("object.set: {name}: {} is not a copper layer", layer.name));
    }
    let chosen = match text {
        REFERENCE_AUTO => None,
        NO_REFERENCE => Some(text.to_owned()),
        _ => {
            let side = if above { &stack.layers[..idx] } else { &stack.layers[idx + 1..] };
            if !side.iter().any(|l| l.kind == StackKind::Copper && l.name == text) {
                let which = if above { "above" } else { "below" };
                return Err(format!("object.set: {name}: '{text}' is not a copper layer {which} {}", layer.name));
            }
            Some(text.to_owned())
        }
    };
    let key = layer.name.clone();
    let mut over = stack.reference_override.remove(&key).unwrap_or_default();
    if above {
        over.above = chosen;
    } else {
        over.below = chosen;
    }
    if over.above.is_some() || over.below.is_some() {
        stack.reference_override.insert(key, over);
    }
    Ok(())
}

/// A target after resolution: the design settings, one stack layer, one item by kind and UUID, or a rule object.
pub(crate) enum Target {
    Design,
    Layer(String),
    Object(ItemRef),
    Rule(RuleRef),
}

/// A rule object by its kind (`rule`, `netclass`, `diffpair`, `netgroup`, `pinpair` or `ruleset`) and name.
/// Its properties are the `RuleReflect` tables of ticad-rules.
pub(crate) struct RuleRef {
    kind: &'static str,
    name: String,
}

/// The rule object a `kind:name` target names (`rule:fine_pitch`, `netclass:Bus`, `diffpair:usb1`,
/// `netgroup:dq`, `pinpair:gnd_pair`, `ruleset:fine`). None when the target has no such prefix, so an item name
/// that contains a colon still resolves as an item; a known prefix with no object of that name
/// is an error.
fn rule_object(b: &Board, t: &str) -> Result<Option<RuleRef>, String> {
    let Some((kind, name)) = t.split_once(':') else { return Ok(None) };
    let (kind, found) = match kind {
        "rule" => ("rule", RuleSet::parse(&b.custom_rules).iter().any(|r| r.name == name)),
        "netclass" => ("netclass", b.rules.netclasses().iter().any(|c| c.name == name)),
        "diffpair" => ("diffpair", b.diff_pairs.iter().any(|p| p.name == name)),
        "netgroup" => ("netgroup", b.net_groups.group(name).is_some()),
        "pinpair" => ("pinpair", ticad_rules::pinpair::find(b, name).is_some()),
        "ruleset" => ("ruleset", RuleSets::of_board(b).get(name).is_some()),
        _ => return Ok(None),
    };
    if !found {
        return Err(format!("no {kind} named {name}"));
    }
    Ok(Some(RuleRef { kind, name: name.to_owned() }))
}

/// The text of a rule object's properties: one named property, or every one as `name=value`.
fn rule_read<T: RuleReflect>(b: &Board, obj: &T, prop: Option<&str>) -> Result<String, String> {
    let read = |name: &str| obj.get(name).map(|v| show(b, &v)).map_err(|x| format!("object.get: {x}"));
    match prop {
        Some(p) => read(p),
        None => {
            let mut lines = Vec::new();
            for p in T::properties() {
                lines.push(format!("{}={}", p.name, read(p.name)?));
            }
            Ok(lines.join("\n"))
        }
    }
}

fn read_rule_object(b: &Board, r: &RuleRef, prop: Option<&str>) -> Result<String, String> {
    let name = r.name.as_str();
    match r.kind {
        "rule" => {
            let rs = RuleSet::parse(&b.custom_rules);
            rule_read(b, rs.iter().find(|x| x.name == name).ok_or_else(|| format!("no rule named {name}"))?, prop)
        }
        "netclass" => rule_read(b, b.rules.netclasses().iter().find(|c| c.name == name).ok_or_else(|| format!("no netclass named {name}"))?, prop),
        "diffpair" => rule_read(b, b.diff_pairs.iter().find(|p| p.name == name).ok_or_else(|| format!("no diffpair named {name}"))?, prop),
        "netgroup" => rule_read(b, b.net_groups.group(name).ok_or_else(|| format!("no netgroup named {name}"))?, prop),
        "ruleset" => rule_read(b, RuleSets::of_board(b).get(name).ok_or_else(|| format!("no ruleset named {name}"))?, prop),
        _ => rule_read(b, ticad_rules::pinpair::find(b, name).ok_or_else(|| format!("no pinpair named {name}"))?, prop),
    }
}

/// Set the properties `list` of one rule object: each value is parsed for the property's type and
/// written through the table's setter (a read-only property is refused).
fn apply_props<T: RuleReflect>(e: &Engine, obj: &mut T, list: &[(&str, String)]) -> Result<(), String> {
    for (name, text) in list {
        let Some(p) = T::property(name) else {
            let valid: Vec<&str> = T::properties().iter().map(|p| p.name).collect();
            return Err(format!("object.set: unknown property '{name}' for {} (valid: {})", T::KIND, valid.join(", ")));
        };
        let v = parse_value(e, p.ty, text).map_err(|m| format!("object.set: {name}: {m}"))?;
        obj.set(name, v).map_err(|x| format!("object.set: {x}"))?;
    }
    Ok(())
}

/// The operations a `set` on a rule object makes. Each object lives in a list the board keeps as
/// a whole (the rule text, the net classes, the pair and group lists), so the change replaces that
/// list: one commit, one undo step.
fn rule_ops(e: &Engine, r: &RuleRef, list: &[(&str, String)]) -> Result<Vec<Op>, String> {
    let b = board(e)?;
    let name = r.name.as_str();
    match r.kind {
        "rule" => {
            let mut rs = RuleSet::parse(&b.custom_rules);
            let k = rs.iter().position(|x| x.name == name).ok_or_else(|| format!("no rule named {name}"))?;
            let mut o = rs.0[k].clone();
            apply_props(e, &mut o, list)?;
            rs.0[k] = o;
            Ok(vec![Op::SetSetting { path: "rules.custom_text".into(), value: Value::Str(ticad_rules::write_rules(&rs)) }])
        }
        "netclass" => {
            let mut classes = b.rules.netclasses().to_vec();
            let k = classes.iter().position(|c| c.name == name).ok_or_else(|| format!("no netclass named {name}"))?;
            apply_props(e, &mut classes[k], list)?;
            Ok(vec![Op::SetNetclasses { classes, net_to_class: b.rules.net_to_class().clone() }])
        }
        "diffpair" => {
            let mut pairs = b.diff_pairs.clone();
            let k = pairs.iter().position(|p| p.name == name).ok_or_else(|| format!("no diffpair named {name}"))?;
            apply_props(e, &mut pairs[k], list)?;
            Ok(vec![Op::SetPairs { diff_pairs: pairs, pin_pairs: b.pin_pairs.clone() }])
        }
        "ruleset" => {
            let mut sets = RuleSets::of_board(b);
            let mut o = sets.get(name).cloned().ok_or_else(|| format!("no ruleset named {name}"))?;
            apply_props(e, &mut o, list)?;
            sets.edit(name, |v| *v = o.values).map_err(|x| format!("object.set: {x:?}"))?;
            Ok(vec![Op::SetSetting { path: "rules.sets".into(), value: Value::Str(sets.to_text()) }])
        }
        "netgroup" => {
            let mut groups = b.net_groups.clone();
            let k = groups.groups.iter().position(|g| g.name == name).ok_or_else(|| format!("no netgroup named {name}"))?;
            apply_props(e, &mut groups.groups[k], list)?;
            Ok(vec![Op::SetNetGroups(groups)])
        }
        _ => {
            let mut pins = b.pin_pairs.clone();
            let k = pins.iter().position(|p| p.name == name).ok_or_else(|| format!("no pinpair named {name}"))?;
            apply_props(e, &mut pins[k], list)?;
            Ok(vec![Op::SetPairs { diff_pairs: b.diff_pairs.clone(), pin_pairs: pins }])
        }
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|x| x.0)
}

fn kind_names() -> Vec<&'static str> {
    ItemKind::ALL.iter().map(|k| k.name()).collect()
}

fn kind_named(s: &str) -> Result<ItemKind, String> {
    ItemKind::ALL
        .iter()
        .copied()
        .find(|k| k.name() == s)
        .ok_or_else(|| format!("object: unknown kind '{s}' (kinds: {})", kind_names().join(", ")))
}

/// Resolve a target: `design`, `stack:<layer>`, a UUID, a footprint reference (`U3`), a pad
/// (`U3.7`) or a name.
pub(crate) fn resolve(b: &Board, t: &str) -> Result<Target, String> {
    if t == "design" {
        return Ok(Target::Design);
    }
    if let Some(r) = rule_object(b, t)? {
        return Ok(Target::Rule(r));
    }
    if let Some(layer) = t.strip_prefix("stack:") {
        return match b.stack.layer(layer) {
            Some(_) => Ok(Target::Layer(layer.to_owned())),
            None => Err(format!("no stack layer named {layer}")),
        };
    }
    for kind in ItemKind::ALL {
        if find_item(b, &ItemRef::new(kind, t)).is_some() {
            return Ok(Target::Object(ItemRef::new(kind, t)));
        }
    }
    if let Some((fp_ref, pad_no)) = t.split_once('.')
        && let Some(f) = b.footprints.iter().find(|f| f.reference == fp_ref) {
            return match f.pads.iter().find(|p| p.number == pad_no) {
                Some(p) => Ok(Target::Object(ItemRef::new(ItemKind::Pad, p.uuid.clone()))),
                None => Err(format!("no pad {pad_no} on {fp_ref}")),
            };
        }
    if let Some(f) = b.footprints.iter().find(|f| f.reference == t) {
        return Ok(Target::Object(ItemRef::new(ItemKind::Footprint, f.uuid.clone())));
    }
    for kind in ItemKind::ALL {
        if !reflected_infos(kind).iter().any(|p| p.name == "Name") {
            continue;
        }
        for id in b.item_ids(kind) {
            if let Some(item) = b.item(id)
                && matches!(reflected_get(&item, "Name"), Ok(Value::Str(ref s)) if s.as_str() == t) {
                    return Ok(Target::Object(ItemRef::new(kind, item.uuid())));
                }
        }
    }
    Err(format!("no object '{t}' (give a UUID, a reference such as U3 or U3.7, a name, 'design' or 'stack:<layer>')"))
}

fn unknown_prop(cmd: &str, name: &str, kind: ItemKind) -> String {
    let valid: Vec<String> = kind_props(kind).iter().map(|p| format!("{} [{}]", p.name, type_name(p.ty))).collect();
    format!("{cmd}: unknown property '{name}' for {} (valid: {})", kind.name(), valid.join(", "))
}

fn type_name(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Bool => "bool (true or false)",
        ValueType::Int => "integer",
        ValueType::Float => "number",
        ValueType::OptFloat => "number, or - for none",
        ValueType::Str => "text",
        ValueType::Length | ValueType::OptLength => "length (number with optional unit: mm, mil, in, um)",
        ValueType::Angle | ValueType::OptAngle => "angle in degrees",
        ValueType::Point => "point (two lengths separated by a space)",
        ValueType::Size => "size (two lengths separated by a space)",
        ValueType::Net => "net name",
        ValueType::Layer => "layer name",
        ValueType::Layers => "layer names separated by commas",
    }
}

/// Parse one value text by its declared type. Lengths take units (bare numbers are mm); the
/// layer and net names are the board's own.
fn parse_value(e: &Engine, ty: ValueType, text: &str) -> Result<Value, String> {
    parse_literal_value(board(e)?, ty, text, LengthUnit::Mm)
}

/// Text form of a value, the inverse of `parse_value`.
pub(crate) fn show(b: &Board, v: &Value) -> String {
    let mm = ticad_engine::mm;
    let opt = |o: &Option<Nm>| o.map_or("-".to_owned(), mm);
    match v {
        Value::Bool(x) => x.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Str(s) => s.clone(),
        Value::Length(n) => mm(*n),
        Value::OptLength(o) => opt(o),
        Value::Angle(a) => a.to_string(),
        Value::OptAngle(o) => o.map_or("-".to_owned(), |a| a.to_string()),
        Value::OptFloat(o) => o.map_or("-".to_owned(), |f| f.to_string()),
        Value::Point(p) => format!("{} {}", mm(p.x), mm(p.y)),
        Value::Size(x, y) => format!("{} {}", mm(*x), mm(*y)),
        Value::Net(id) => b.nets.get(id.0 as usize).cloned().unwrap_or_default(),
        Value::Layer(l) => l.name(),
        Value::Layers(s) => s.iter().map(|l| l.name()).collect::<Vec<_>>().join(","),
    }
}

/// The value of one property of an item (UUID included).
pub(crate) fn prop_value(b: &Board, item: &Item, name: &str) -> Result<Value, String> {
    if name == "UUID" {
        return Ok(Value::Str(item.uuid().to_owned()));
    }
    // Held by the board, not by the item (REQ_LIB_151).
    if name == mech_owner::PROPERTY && mech_owner::can_be_owned(item.kind()) {
        return Ok(Value::Bool(mech_owner::is_owned(b, item.uuid())));
    }
    // Held by the board too: one entry per 3D model of the footprint (REQ_LIB_115).
    if item.kind() == ItemKind::Footprint
        && let Some(text) = model_pose::text(name, &model_pose::of_footprint(b, item.uuid()))
    {
        return Ok(Value::Str(text));
    }
    let v = reflected_get(item, name).map_err(|_| unknown_prop("object.get", name, item.kind()))?;
    Ok(match v {
        Value::Str(s) if is_back_drill(name) => Value::Str(back_drill_name(&s, |uid| b.stack.layer_by_uid(uid).map(|l| l.name.clone()))),
        v => v,
    })
}

/// The back-drill properties, whose text can name a stop layer (REQ_LIB_013).
fn is_back_drill(name: &str) -> bool {
    matches!(name, "Backdrill_Top" | "Backdrill_Bottom")
}

/// Set one property of an item from its text, checking the name, the writability and the type.
fn set_item_prop(e: &Engine, item: &mut Item, cmd: &str, name: &str, text: &str) -> Result<(), String> {
    let kind = item.kind();
    let info = kind_props(kind).into_iter().find(|p| p.name == name).ok_or_else(|| unknown_prop(cmd, name, kind))?;
    if !info.writable {
        return Err(format!("{cmd}: {name} is read-only"));
    }
    // A back-drill stop named by its layer is turned into the layer's identity here, since only the
    // board's stack knows the names (REQ_LIB_013).
    let resolved;
    let text = if is_back_drill(name) {
        let b = board(e)?;
        resolved = back_drill_resolve(info.name, text, |n| b.stack.layers.iter().find(|l| l.name == n && l.kind == StackKind::Copper).map(|l| l.uid))
            .map_err(|er| format!("{cmd}: {er}"))?;
        resolved.as_str()
    } else {
        text
    };
    let v = parse_value(e, info.ty, text).map_err(|m| format!("{cmd}: {name}: {m}"))?;
    reflected_set(item, name, v).map_err(|er| format!("{cmd}: {er}"))
}

/// Whether a word starts a new `name=value` (a plain name before the first `=`).
fn pair_start(w: &str) -> Option<(&str, &str)> {
    let (k, v) = w.split_once('=')?;
    (!k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.')).then_some((k, v))
}

/// `name=value` groups. The words after a `=` up to the next `name=` belong to the value, so
/// `Size=0.5mm 0.6mm` and `Value=my part` are one value each.
fn pairs(props: &str) -> Result<Vec<(&str, String)>, String> {
    let mut out: Vec<(&str, String)> = Vec::new();
    for w in props.split_whitespace() {
        if let Some((k, v)) = pair_start(w) {
            out.push((k, v.to_owned()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(' ');
            last.1.push_str(w);
        } else {
            return Err(format!("expected name=value, got '{w}'"));
        }
    }
    Ok(out)
}

/// A new item of a kind with default values. Pads belong to a footprint and have no default
/// of their own. A new dimension takes the board's dimension defaults (T1.118).
fn new_item(kind: ItemKind, uuid: String, dim_defaults: &DimStyle) -> Option<Item> {
    let z = Point::ZERO;
    Some(match kind {
        ItemKind::Track => Item::Track(Track {
            geom: TrackGeom::Segment { a: z, b: z },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid,
        }),
        ItemKind::Via => Item::Via(Via {
            pos: z,
            size: 600_000,
            drill: 300_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId::NONE,
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            uuid,
            drill_info: Default::default(),
        }),
        ItemKind::Pad => return None,
        ItemKind::Footprint => Item::Footprint(Footprint {
            barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
            zones: Vec::new(),
            heights: Default::default(),
            embed_orientation: None,
            sheet_path: String::new(),
            symbol_path: String::new(),
            lib_id: String::new(),
            reference: String::new(),
            value: String::new(),
            pos: z,
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: Vec::new(),
            graphics: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs::default(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            uuid,
            component_class: Vec::new(),
        }),
        ItemKind::Zone => Item::Zone(Zone {
            net: NetId::NONE,
            layers: LayerSet::single(LayerId::F_CU),
            name: String::new(),
            priority: 0,
            outline: Vec::new(),
            fills: Default::default(),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: None,
            pad_connection: ZoneConnection::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid,
        }),
        ItemKind::Graphic => Item::Graphic(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: z, b: z }),
            layer: LayerId::F_SILKS,
            width: 150_000,
            filled: false,
            net: NetId::NONE,
            uuid,
        }),
        ItemKind::Stackup => Item::Stackup(Stackup { uuid }),
        ItemKind::Padstack => Item::Padstack(Padstack { uuid, ..Default::default() }),
        ItemKind::PadShape => Item::PadShape(PadShapeDef { uuid }),
        ItemKind::Area => Item::Area(Area { uuid }),
        ItemKind::Variant => Item::Variant(Variant { uuid, ..Default::default() }),
        ItemKind::Group => Item::Group(Group { uuid, ..Default::default() }),
        ItemKind::Generated => Item::Generated(Generated { uuid, ..Default::default() }),
        ItemKind::FabNote => Item::FabNote(FabNote { uuid }),
        ItemKind::Region => Item::Region(BoardRegion { uuid, ..Default::default() }),
        ItemKind::Text => Item::Text(TextItem { uuid, ..Default::default() }),
        ItemKind::Dimension => Item::Dimension(Dimension { uuid, style: dim_defaults.clone(), ..Default::default() }),
        ItemKind::Table => Item::Table(Table { uuid, ..Default::default() }),
        ItemKind::Barcode => Item::Barcode(Barcode { uuid, ..Default::default() }),
        ItemKind::Leader => Item::Leader(Leader { uuid, target: None, callout: TextItem::default(), last: Point::ZERO }),
        ItemKind::WireBond => Item::WireBond(ticad_model::wire_bond::WireBond { uuid, ..Default::default() }),
    })
}

fn add(e: &mut Engine, kind: &str, props: &str) -> Result<String, String> {
    let kind = kind_named(kind)?;
    let uuid = new_uuid();
    let prop_list = pairs(props)?;
    let dim_defaults = board(e)?.dim_defaults.clone();
    let mut item = new_item(kind, uuid.clone(), &dim_defaults).ok_or_else(|| format!("object.add: a {} belongs to a footprint and is not added alone", kind.name()))?;
    // Apply board zone defaults for new zones before any explicit property overrides.
    if let Item::Zone(z) = &mut item {
        let b = board(e)?;
        ticad_engine::setup::zone_defaults::apply_defaults_to_new_zone(&b.zone_defaults, z);
    }
    // Apply layer-class defaults for new graphics and text before any explicit property overrides.
    if matches!(kind, ItemKind::Graphic | ItemKind::Text) {
        if let Some((_, layer_text)) = prop_list.iter().find(|(k, _)| *k == "Layer") {
            set_item_prop(e, &mut item, "object.add", "Layer", layer_text)?;
        }
        item = match item {
            Item::Graphic(g) => Item::Graphic(e.new_graphic_with_defaults(&uuid, g.layer).map_err(|x| x.0)?),
            Item::Text(t) => Item::Text(e.new_text_with_defaults(&uuid, "", Point::ZERO, t.layer).map_err(|x| x.0)?),
            other => other,
        };
    }
    for (name, text) in prop_list {
        set_item_prop(e, &mut item, "object.add", name, &text)?;
    }
    let (style_op, extra) = if let Item::Zone(z) = &item {
        let b = board(e)?;
        let style_op = if z.keepout.is_none() {
            let style = ticad_model::defaults::ZoneFillStyle::from_defaults(&b.zone_defaults);
            ticad_engine::setup::zone_defaults::fill_style_op_for_new_zone(b, &uuid, style)
        } else {
            None
        };
        let extra = ticad_engine::setup::zone_defaults::duplicate_name_note(b, &z.name, &[])
            .map(|note| format!(" ({note})"))
            .unwrap_or_default();
        (style_op, extra)
    } else {
        (None, String::new())
    };
    let mut ops = vec![Op::Add(item)];
    if let Some(op) = style_op {
        ops.push(op);
    }
    e.apply(ops).map_err(|x| x.0)?;
    Ok(format!("added {} {uuid}{extra}", kind.name()))
}

/// The operations a `set` makes: one replacement per item, one setting change per setting, or
/// one whole stack part for a stack layer.
fn plan_set(e: &Engine, target: &str, list: &[(&str, String)]) -> Result<Vec<Op>, String> {
    let b = board(e)?;
    match resolve(b, target)? {
        Target::Design => plan_design_set(b, "object.set", list),
        Target::Layer(name) => {
            // One new stack per command: every property of the layer is one whole-stack edit.
            let mut stack = b.stack.clone();
            let idx = stack
                .layers
                .iter()
                .position(|l| l.name == name)
                .ok_or_else(|| format!("no stack layer named {name}"))?;
            for (prop, text) in list {
                if REFERENCE_SETTINGS.contains(prop) {
                    reference_set(&mut stack, idx, prop, text)?;
                    continue;
                }
                let ty = layer_setting_type(prop).ok_or_else(|| unknown_layer_setting(&name, prop))?;
                let value = parse_value(e, ty, text).map_err(|m| format!("object.set: {prop}: {m}"))?;
                ticad_engine::setup::symmetry::edit_layer_and_mirror(&mut stack, idx, |l| {
                    layer_set(l, prop, value.clone())
                })?;
            }
            Ok(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))])
        }
        Target::Object(r) => {
            let mut item = find_item(b, &r).ok_or_else(|| format!("no {} {}", r.kind.name(), r.uuid))?;
            let mut owned = None;
            let mut replace = false;
            let mut poses = None;
            for (name, text) in list {
                if *name == mech_owner::PROPERTY {
                    match parse_value(e, ValueType::Bool, text).map_err(|m| format!("object.set: {name}: {m}"))? {
                        Value::Bool(v) => owned = Some(v),
                        _ => return Err(format!("object.set: {name}: expected true or false")),
                    }
                } else if r.kind == ItemKind::Footprint && model_pose::PROPERTIES.contains(name) {
                    // Each property builds on the ones set before it.
                    let next = poses.get_or_insert_with(|| b.model_poses.clone());
                    model_pose::set_of_footprint(b, next, &r.uuid, name, text).map_err(|m| format!("object.set: {m}"))?;
                } else {
                    // A dependent padstack dimension may be given as an expression (REQ_LIB_035).
                    let change = padstack_expr::change_for(&item, name, text);
                    set_item_prop(e, &mut item, "object.set", name, change.as_ref().map_or(text.as_str(), |c| c.plain()))?;
                    if let Some(c) = &change {
                        padstack_expr::record_item(&mut item, c);
                    }
                    replace = true;
                }
            }
            let mut ops = Vec::new();
            if replace {
                // After all of them, so the order of a new size and a new expression does not matter.
                padstack_expr::resolve_item(&mut item).map_err(|er| format!("object.set: {er}"))?;
                ops.push(Op::Replace(item));
            }
            if let Some(next) = poses
                && next != b.model_poses
            {
                ops.push(Op::SetBoardPart(BoardPart::ModelPoses(next)));
            }
            if let Some(owned) = owned
                && let Some(op) = mech_owner::set_owned_op(b, std::slice::from_ref(&r), owned).map_err(|x| format!("object.set: {}", x.0))?
            {
                // Releasing comes before the other changes, flagging after them.
                ops.insert(if owned { ops.len() } else { 0 }, op);
            }
            Ok(ops)
        }
        Target::Rule(r) => rule_ops(e, &r, list),
    }
}

fn unknown_layer_setting(layer: &str, name: &str) -> String {
    let mut valid: Vec<String> = LAYER_SETTINGS.iter().map(|(p, ty)| format!("{p} [{}]", type_name(*ty))).collect();
    valid.extend(REFERENCE_SETTINGS.iter().map(|p| (*p).to_owned()));
    format!("object.set: unknown property '{name}' for stack:{layer} (valid: {})", valid.join(", "))
}

fn set(e: &mut Engine, target: &str, props: &str) -> Result<String, String> {
    let list = pairs(props)?;
    if list.is_empty() {
        return Err("object.set: give at least one name=value".into());
    }
    let ops = plan_set(e, target, &list)?;
    let dup_note = if list.iter().any(|(k, _)| *k == "Name")
        && let Some(Op::Replace(Item::Zone(z))) = ops.first()
    {
        ticad_engine::setup::zone_defaults::duplicate_name_note(board(e)?, &z.name, std::slice::from_ref(&z.uuid))
    } else {
        None
    };
    e.apply(ops).map_err(|x| x.0)?;
    let n = list.len();
    let extra = dup_note.map(|note| format!(" ({note})")).unwrap_or_default();
    let msg = format!("set {n} propert{} on {target}{extra}", if n == 1 { "y" } else { "ies" });
    if target == "design" && list.iter().any(|(k, _)| *k == "stack.symmetric")
        && let Some(note) = ticad_engine::setup::symmetry::symmetry_note(&board(e)?.stack)
    {
        return Ok(format!("{msg} ({note})"));
    }
    Ok(msg)
}

fn get(e: &Engine, target: &str, prop: Option<&str>) -> Result<String, String> {
    let b = board(e)?;
    match resolve(b, target)? {
        Target::Design => match prop {
            Some(p) => {
                let v = setting_get(b, p).ok_or_else(|| unknown_setting("object.get", p))?;
                Ok(show(b, &v))
            }
            None => Ok(SETTINGS
                .iter()
                .filter_map(|(p, _)| setting_get(b, p).map(|v| format!("{p}={}", show(b, &v))))
                .collect::<Vec<_>>()
                .join("\n")),
        },
        Target::Rule(r) => read_rule_object(b, &r, prop),
        Target::Layer(name) => {
            let l = b.stack.layer(&name).ok_or_else(|| format!("no stack layer named {name}"))?;
            match prop {
                Some(p) => {
                    let v = layer_get(l, p).or_else(|| reference_get(b, l, p)).ok_or_else(|| unknown_layer_setting(&name, p))?;
                    Ok(show(b, &v))
                }
                None => {
                    let own = LAYER_SETTINGS.iter().filter_map(|(p, _)| layer_get(l, p).map(|v| (*p, v)));
                    let planes = REFERENCE_SETTINGS.iter().filter_map(|p| reference_get(b, l, p).map(|v| (*p, v)));
                    Ok(own.chain(planes).map(|(p, v)| format!("{p}={}", show(b, &v))).collect::<Vec<_>>().join("\n"))
                }
            }
        }
        Target::Object(r) => {
            let item = find_item(b, &r).ok_or_else(|| format!("no {} {}", r.kind.name(), r.uuid))?;
            match prop {
                Some(p) => Ok(show(b, &prop_value(b, &item, p)?)),
                None => {
                    let mut lines = Vec::new();
                    for p in kind_props(item.kind()) {
                        lines.push(format!("{}={}", p.name, show(b, &prop_value(b, &item, p.name)?)));
                    }
                    Ok(lines.join("\n"))
                }
            }
        }
    }
}

/// The items `target` names when it is several item UUIDs separated by spaces.
fn several(b: &Board, target: &str) -> Option<Vec<ItemRef>> {
    let words: Vec<&str> = target.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    words
        .into_iter()
        .map(|w| match resolve(b, w) {
            Ok(Target::Object(r)) if r.uuid == w => Some(r),
            _ => None,
        })
        .collect()
}

fn remove(e: &mut Engine, target: &str) -> Result<String, String> {
    if let Some(items) = several(board(e)?, target) {
        let count = items.len();
        e.apply(items.into_iter().map(Op::Remove).collect()).map_err(|x| x.0)?;
        return Ok(format!("removed {count} objects"));
    }
    let r = match resolve(board(e)?, target)? {
        Target::Design => return Err("object.remove: the design settings cannot be removed".into()),
        Target::Rule(r) => return Err(format!("object.remove: {} {} is not removed by object.remove (use rule.remove for a rule)", r.kind, r.name)),
        Target::Layer(_) => return Err("object.remove: a stack layer is removed with stack.remove_layer".into()),
        Target::Object(r) => r,
    };
    e.apply(vec![Op::Remove(r.clone())]).map_err(|x| x.0)?;
    Ok(format!("removed {} {}", r.kind.name(), r.uuid))
}

fn unit_suffix(u: Unit) -> &'static str {
    match u {
        Unit::None => "",
        Unit::Length => " mm",
        Unit::Degrees => " deg",
    }
}

fn describe(props: &[PropInfo]) -> String {
    props
        .iter()
        .map(|p| format!("{} {}{}{}", p.name, type_name(p.ty), unit_suffix(p.unit), if p.writable { "" } else { " (read-only)" }))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let props = || ParamSpec::optional("props", ParamType::Text, EValue::Text(String::new())).rest();

    let mut s = CommandSpec::new("object.add", "Add an Object");
    s.description = "Add one object of any kind (see object.kinds) with its properties as name=value words.".into();
    s.menu = Some("Edit/Objects/Add".into());
    s.keywords = vec!["add".into(), "object".into(), "create".into(), "new".into()];
    s.example = Some("object.add track Width=0.3mm Layer=B.Cu".into());
    s.params = vec![ParamSpec::required("kind", ParamType::Text), props()];
    r.register(s, Box::new(|e, p| done(add(e, p.str("kind").unwrap_or(""), p.str("props").unwrap_or("")))))?;

    let mut s = CommandSpec::new("object.set", "Set Properties of an Object");
    s.description = "Set one or more properties of an object, of the design settings with the target design, or of a stack layer with the target stack:<layer> (weight, roughness_model, roughness, thickness, color, epsilon_r, loss_tangent, cavity_height), where on a pad or via Mask_Margin, Paste_Margin, Thermal_Gap and the sizes in Anti_Pad and Layer_Size may be expressions over size, width, height and drill that are recomputed when the size changes.".into();
    s.menu = Some("Edit/Objects/Set properties".into());
    s.keywords = vec!["set".into(), "object".into(), "property".into(), "change".into()];
    s.example = Some("object.set U3.7 Number=A1 Size=0.5mm 0.6mm".into());
    s.params = vec![ParamSpec::required("target", ParamType::Text), props()];
    r.register(s, Box::new(|e, p| done(set(e, p.str("target").unwrap_or(""), p.str("props").unwrap_or("")))))?;

    let mut s = CommandSpec::new("object.get", "Read Properties of an Object");
    s.description = "Read one property of an object, or all of them when no property is given.".into();
    s.menu = Some("Edit/Objects/Get properties".into());
    s.keywords = vec!["get".into(), "object".into(), "property".into(), "read".into()];
    s.example = Some("object.get U3 Reference".into());
    s.read_only = true;
    s.params = vec![ParamSpec::required("target", ParamType::Text), ParamSpec::optional_keep("prop", ParamType::Text)];
    r.register(
        s,
        Box::new(|e, p| {
            let prop = p.str("prop").filter(|s| !s.is_empty());
            done(get(e, p.str("target").unwrap_or(""), prop))
        }),
    )?;

    let mut s = CommandSpec::new("object.remove", "Remove an Object");
    s.description = "Remove one object by its UUID, reference, pad or name, or several by their UUIDs separated by spaces.".into();
    s.menu = Some("Edit/Objects/Remove".into());
    s.keywords = vec!["remove".into(), "delete".into(), "object".into()];
    s.example = Some("object.remove 3f1c2e0a-0b7e-4c1a-9d55-6e0a2a1b7c10".into());
    s.params = vec![ParamSpec::required("target", ParamType::Text)];
    r.register(s, Box::new(|e, p| done(remove(e, p.str("target").unwrap_or("")))))?;

    let mut s = CommandSpec::new("object.kinds", "List Object Kinds");
    s.description = "List every kind of object that object.add accepts.".into();
    s.menu = Some("Edit/Objects/List kinds".into());
    s.keywords = vec!["kinds".into(), "object".into(), "list".into()];
    s.example = Some("object.kinds".into());
    s.read_only = true;
    r.register(s, Box::new(|_, _| ticad_engine::Reply::text(kind_names().join("\n"))))?;

    let mut s = CommandSpec::new("object.props", "List the Properties of a Kind or of the Design");
    s.description = "List the properties of an object kind, or of the design settings with `design`.".into();
    s.menu = Some("Edit/Objects/List properties".into());
    s.keywords = vec!["props".into(), "properties".into(), "fields".into(), "object".into()];
    s.example = Some("object.props track".into());
    s.read_only = true;
    s.params = vec![ParamSpec::required("kind", ParamType::Text)];
    r.register(
        s,
        Box::new(|_, p| {
            let name = p.str("kind").unwrap_or("");
            let text = if name == "design" {
                Ok(SETTINGS.iter().map(|(path, ty)| format!("{path} {}", type_name(*ty))).collect::<Vec<_>>().join("\n"))
            } else {
                kind_named(name).map(|k| describe(&kind_props(k)))
            };
            done(text)
        }),
    )
}
