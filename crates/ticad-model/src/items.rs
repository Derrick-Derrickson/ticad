//! Items of the kinds KiCad has no node for: stackups, padstacks, pad shapes, rule areas,
//! fabrication notes, regions, dimensions, tables and barcodes.
//!
//! They are stored as the `ticad:items` extension property on the board node, a map from the
//! kind's name to its entries, so a save keeps them and a load brings them back. A kind with no
//! entries is absent; with no entries at all the property is removed.

use std::collections::BTreeMap;

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::padstack::{Padstack, PadstackMode};
use ticad_sexpr::Sexpr;

const KEY: &str = "items";

fn uuids<T>(v: &[T], uuid: impl Fn(&T) -> &str) -> Value {
    Value::List(v.iter().map(|x| Value::Str(uuid(x).to_owned())).collect())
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

fn table(b: &Board) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    let mut put = |name: &str, v: Value, empty: bool| {
        if !empty {
            m.insert(name.to_owned(), v);
        }
    };
    put("stackups", uuids(&b.stackups, |x| &x.uuid), b.stackups.is_empty());
    put("padstacks", Value::List(b.padstacks.iter().map(padstack_value).collect()), b.padstacks.is_empty());
    put("pad_shapes", uuids(&b.pad_shapes, |x| &x.uuid), b.pad_shapes.is_empty());
    put("areas", uuids(&b.areas, |x| &x.uuid), b.areas.is_empty());
    put("fab_notes", uuids(&b.fab_notes, |x| &x.uuid), b.fab_notes.is_empty());
    put("regions", uuids(&b.regions, |x| &x.uuid), b.regions.is_empty());
    put("dimensions", uuids(&b.dimensions, |x| &x.uuid), b.dimensions.is_empty());
    put("tables", uuids(&b.tables, |x| &x.uuid), b.tables.is_empty());
    put("barcodes", uuids(&b.barcodes, |x| &x.uuid), b.barcodes.is_empty());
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
    b.regions = ids("regions").into_iter().map(|uuid| crate::region::Region { uuid }).collect();
    b.dimensions = ids("dimensions").into_iter().map(|uuid| crate::annot::Dimension { uuid }).collect();
    b.tables = ids("tables").into_iter().map(|uuid| crate::annot::Table { uuid }).collect();
    b.barcodes = ids("barcodes").into_iter().map(|uuid| crate::annot::Barcode { uuid }).collect();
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
