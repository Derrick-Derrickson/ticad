//! Items of the kinds KiCad has no node for: stackups, padstacks, pad shapes, rule areas,
//! fabrication notes, regions, dimensions, tables and barcodes.
//!
//! They are stored as the `ticad:items` extension property on the board node, a map from the
//! kind's name to its entries, so a save keeps them and a load brings them back. A kind with no
//! entries is absent; with no entries at all the property is removed.

use std::collections::BTreeMap;

use crate::annot::{Barcode, BarcodeKind, QrEcc, TableSource};
use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::layer::LayerId;
use crate::padstack::{Padstack, PadstackMode};
use crate::units::{Nm, Point};
use ticad_sexpr::Sexpr;

const KEY: &str = "items";

fn uuids<'a, T: 'a>(v: impl Iterator<Item = &'a T>, uuid: impl Fn(&T) -> &str) -> Value {
    Value::List(v.map(|x| Value::Str(uuid(x).to_owned())).collect())
}

fn padstack_value(p: &Padstack) -> Value {
    let mut m = BTreeMap::new();
    m.insert("uuid".to_owned(), Value::Str(p.uuid.clone()));
    m.insert("mode".to_owned(), Value::Str(p.mode.name().to_owned()));
    if let Some(n) = p.to_node() {
        m.insert("node".to_owned(), Value::Str(ticad_sexpr::to_compact(&n)));
    }
    Value::Map(m)
}

fn padstack_from(v: &Value) -> Option<Padstack> {
    let Value::Map(m) = v else { return None };
    let Some(Value::Str(uuid)) = m.get("uuid") else { return None };
    let mut p = match m.get("node") {
        Some(Value::Str(t)) => ticad_sexpr::parse(t).ok().map(|n| Padstack::from_node(&n, &crate::board::PadShape::Rect)).unwrap_or_default(),
        _ => Padstack::default(),
    };
    p.uuid = uuid.clone();
    if let Some(Value::Str(mode)) = m.get("mode") {
        p.mode = PadstackMode::from_name(mode).unwrap_or_default();
    }
    Some(p)
}

/// A barcode with every field (REQ_LIB_050, REQ_OUT_126). The angle is kept as its shortest
/// round-trip text, since the value model has no floating-point entry.
fn barcode_value(x: &Barcode) -> Value {
    let mut m = BTreeMap::new();
    m.insert("uuid".to_owned(), Value::Str(x.uuid.clone()));
    m.insert("kind".to_owned(), Value::Str(x.kind.name().to_owned()));
    m.insert("content".to_owned(), Value::Str(x.content.clone()));
    m.insert("at_x".to_owned(), Value::Length(x.at.x));
    m.insert("at_y".to_owned(), Value::Length(x.at.y));
    m.insert("angle".to_owned(), Value::Str(x.angle.to_string()));
    m.insert("layer".to_owned(), Value::Str(x.layer.name()));
    m.insert("module".to_owned(), Value::Length(x.module));
    m.insert("height".to_owned(), Value::Length(x.height));
    m.insert("quiet".to_owned(), Value::Length(x.quiet));
    m.insert("ecc".to_owned(), Value::Str(x.ecc.name().to_owned()));
    m.insert("inverted".to_owned(), Value::Bool(x.inverted));
    Value::Map(m)
}

/// The barcode written by [`barcode_value`]. A field that is missing or unreadable takes its
/// default; an entry without a uuid is dropped.
fn barcode_from(v: &Value) -> Option<Barcode> {
    let Value::Map(m) = v else { return None };
    let Some(Value::Str(uuid)) = m.get("uuid") else { return None };
    let d = Barcode::default();
    let text = |k: &str| match m.get(k) {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    };
    let length = |k: &str, def: Nm| match m.get(k) {
        Some(Value::Length(n)) => *n,
        _ => def,
    };
    Some(Barcode {
        uuid: uuid.clone(),
        kind: text("kind").and_then(BarcodeKind::from_name).unwrap_or(d.kind),
        content: text("content").unwrap_or_default().to_owned(),
        at: Point::new(length("at_x", d.at.x), length("at_y", d.at.y)),
        angle: text("angle").and_then(|s| s.parse().ok()).unwrap_or(d.angle),
        layer: text("layer").and_then(LayerId::from_name).unwrap_or(d.layer),
        module: length("module", d.module),
        height: length("height", d.height),
        quiet: length("quiet", d.quiet),
        ecc: text("ecc").and_then(QrEcc::from_name).unwrap_or(d.ecc),
        inverted: matches!(m.get("inverted"), Some(Value::Bool(true))),
    })
}

fn table(b: &Board) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    let mut put = |name: &str, v: Value, empty: bool| {
        if !empty {
            m.insert(name.to_owned(), v);
        }
    };
    put("stackups", uuids(b.stackups.iter(), |x| &x.uuid), b.stackups.is_empty());
    put("padstacks", Value::List(b.padstacks.iter().map(padstack_value).collect()), b.padstacks.is_empty());
    put("pad_shapes", uuids(b.pad_shapes.iter(), |x| &x.uuid), b.pad_shapes.is_empty());
    put("areas", uuids(b.areas.iter(), |x| &x.uuid), b.areas.is_empty());
    put("fab_notes", uuids(b.fab_notes.iter(), |x| &x.uuid), b.fab_notes.is_empty());
    // KiCad-native generated objects (tuning_pattern) live in top-level `(generated ...)`;
    // ticad-only generated kinds (such as split_plane) are stored here so kicad-cli accepts the board.
    let gen_list: Vec<Value> = b
        .generated
        .iter()
        .filter(|g| g.kind != "tuning_pattern")
        .map(|g| Value::Str(ticad_sexpr::to_compact(&g.to_node())))
        .collect();
    put("generated", Value::List(gen_list.clone()), gen_list.is_empty());
    // A table's node is KiCad's `table` (read and written with the other board nodes); only its
    // generated-table source, which KiCad has no node for, is kept here, by table uuid.
    let sourced: Vec<Value> = b
        .tables
        .iter()
        .filter(|t| t.source != TableSource::None)
        .map(|t| Value::Map(BTreeMap::from([("uuid".to_owned(), Value::Str(t.uuid.clone())), ("source".to_owned(), Value::Str(t.source.name().to_owned()))])))
        .collect();
    put("tables", Value::List(sourced.clone()), sourced.is_empty());
    put("barcodes", Value::List(b.barcodes.iter().map(barcode_value).collect()), b.barcodes.is_empty());
    // A footprint's barcodes, keyed by the footprint's uuid.
    let in_fps: Vec<Value> = b
        .footprints
        .iter()
        .filter(|f| !f.barcodes.is_empty() && !f.uuid.is_empty())
        .map(|f| {
            let list = Value::List(f.barcodes.iter().map(barcode_value).collect());
            Value::Map(BTreeMap::from([("fp".to_owned(), Value::Str(f.uuid.clone())), ("barcodes".to_owned(), list)]))
        })
        .collect();
    put("footprint_barcodes", Value::List(in_fps.clone()), in_fps.is_empty());
    m
}

/// Read the items from the `kicad_pcb` node into `b`. Absent data leaves the lists empty.
pub fn read(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, KEY) else { return };
    let ids = |name: &str| -> Vec<String> {
        match m.get(name) {
            Some(Value::List(v)) => v.iter().filter_map(|x| if let Value::Str(s) = x { Some(s.clone()) } else { None }).collect(),
            _ => Vec::new(),
        }
    };
    b.stackups = ids("stackups").into_iter().map(|uuid| crate::stack::Stackup { uuid }).collect();
    if let Some(Value::List(v)) = m.get("padstacks") {
        b.padstacks = v.iter().filter_map(padstack_from).collect();
    }
    b.pad_shapes = ids("pad_shapes").into_iter().map(|uuid| crate::padshape::PadShapeDef { uuid }).collect();
    b.areas = ids("areas").into_iter().map(|uuid| crate::area::Area { uuid }).collect();
    b.fab_notes = ids("fab_notes").into_iter().map(|uuid| crate::fab::FabNote { uuid }).collect();
    if let Some(Value::List(v)) = m.get("generated") {
        for entry in v {
            if let Value::Str(t) = entry
                && let Ok(node) = ticad_sexpr::parse(t)
                && let Some(g) = crate::group::Generated::from_node(&node)
                && b.generated.by_uuid(&g.uuid).is_none()
            {
                b.generated.push(g);
            }
        }
    }
    // The table nodes are read with the board; this only restores each table's source.
    if let Some(Value::List(v)) = m.get("tables") {
        for entry in v {
            let Value::Map(e) = entry else { continue };
            let (Some(Value::Str(uuid)), Some(Value::Str(src))) = (e.get("uuid"), e.get("source")) else { continue };
            let (Some(id), Some(src)) = (b.tables.by_uuid(uuid), TableSource::from_name(src)) else { continue };
            if let Some(t) = b.tables.get_mut(id) {
                t.source = src;
            }
        }
    }
    if let Some(Value::List(v)) = m.get("barcodes") {
        b.barcodes = v.iter().filter_map(barcode_from).collect();
    }
    // Footprint barcodes: the footprints are read before this; an entry naming no footprint is dropped.
    if let Some(Value::List(v)) = m.get("footprint_barcodes") {
        for entry in v {
            let Value::Map(e) = entry else { continue };
            let (Some(Value::Str(fp)), Some(Value::List(list))) = (e.get("fp"), e.get("barcodes")) else { continue };
            let Some(id) = b.footprints.by_uuid(fp) else { continue };
            if let Some(f) = b.footprints.get_mut(id) {
                f.barcodes = list.iter().filter_map(barcode_from).collect();
            }
        }
    }
}

/// Write the items into `root` (the `kicad_pcb` node). No items removes the property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let m = table(b);
    if m.is_empty() {
        ext::remove(root, KEY);
        return Ok(());
    }
    ext::set_value(root, KEY, &Value::Map(m))
}

/// True if the items differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    table(a) != table(b)
}
