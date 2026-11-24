//! Generic object commands: add, set, get, remove, kinds and props over every item kind and the
//! design settings, through the registry.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::object;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::ItemKind;

fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board not found")
}

fn engine() -> Engine {
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(&corpus_board()).unwrap();
    e.set_dispatch(Arc::new(r));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

/// The board as saved KiCad text, to compare states byte for byte.
fn saved(e: &mut Engine, name: &str) -> String {
    let path = std::env::temp_dir().join(format!("ticad_object_{}_{name}.kicad_pcb", std::process::id()));
    e.save(Some(path.as_path())).unwrap();
    let s = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    s
}

/// The UUID the add reply reports (its last word).
fn added_uuid(r: &Reply) -> String {
    assert!(!r.is_error, "{}", r.text);
    r.text.rsplit(' ').next().unwrap().to_string()
}

#[test]
fn object_add_set_get_remove_for_every_kind() {
    let mut e = engine();
    for kind in ItemKind::ALL {
        if kind == ItemKind::Pad {
            // A pad belongs to a footprint; a lone pad cannot be added.
            let r = call(&mut e, "object.add", &[("kind", "pad")]);
            assert!(r.is_error);
            assert!(r.text.contains("footprint"), "{}", r.text);
            continue;
        }
        let name = kind.name();
        let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", name)]));
        let r = call(&mut e, "object.get", &[("target", &uuid), ("prop", "UUID")]);
        assert!(!r.is_error, "{}: {}", name, r.text);
        assert_eq!(r.text, uuid);
        let r = call(&mut e, "object.remove", &[("target", &uuid)]);
        assert!(!r.is_error, "{}: {}", name, r.text);
        let r = call(&mut e, "object.get", &[("target", &uuid)]);
        assert!(r.is_error, "{name} still present after remove");
    }
    // Reflected kinds take property values with units and round-trip them.
    let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", "track"), ("props", "Width=0.3mm Layer=B.Cu")]));
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Width=0.4")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "object.get", &[("target", &uuid), ("prop", "Width")]);
    assert_eq!(r.text, ticad_engine::mm(400_000));
    let r = call(&mut e, "object.get", &[("target", &uuid), ("prop", "Layer")]);
    assert_eq!(r.text, "B.Cu");
    // A design setting is reached through the `design` target.
    let r = call(&mut e, "object.set", &[("target", "design"), ("props", "rules.clearance=0.2mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "object.get", &[("target", "design"), ("prop", "rules.clearance")]);
    assert_eq!(r.text, ticad_engine::mm(200_000));
}

#[test]
fn object_set_rejects_unknown_property_with_list() {
    let mut e = engine();
    let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", "track")]));
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Bogus=1")]);
    assert!(r.is_error);
    assert!(r.text.contains("Bogus"), "{}", r.text);
    for valid in ["Start", "End", "Width", "Layer", "Net", "Locked"] {
        assert!(r.text.contains(valid), "missing {valid} in: {}", r.text);
    }
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Width=wide")]);
    assert!(r.is_error, "a non-length width must be refused");
    assert!(r.text.contains("Width"), "{}", r.text);
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "UUID=x")]);
    assert!(r.is_error && r.text.contains("read-only"), "{}", r.text);
}

#[test]
fn object_commands_are_single_undo_steps() {
    let mut e = engine();
    let before = saved(&mut e, "a");

    let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", "track"), ("props", "Width=0.3mm")]));
    let after_add = saved(&mut e, "b");
    assert_ne!(before, after_add);
    // One add (with its property values) is one undo step.
    assert!(e.undo().is_ok());
    assert_eq!(saved(&mut e, "c"), before);
    assert!(e.redo().is_ok());
    assert_eq!(saved(&mut e, "d"), after_add);

    // Several properties in one set are one undo step.
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Width=0.4 Layer=B.Cu Locked=true")]);
    assert!(!r.is_error, "{}", r.text);
    let after_set = saved(&mut e, "e");
    assert_ne!(after_add, after_set);
    e.undo().unwrap();
    assert_eq!(saved(&mut e, "f"), after_add);

    let r = call(&mut e, "object.remove", &[("target", &uuid)]);
    assert!(!r.is_error, "{}", r.text);
    e.undo().unwrap();
    assert_eq!(saved(&mut e, "g"), after_add);
    e.undo().unwrap();
    assert_eq!(saved(&mut e, "h"), before);
}

#[test]
fn object_set_takes_points_and_sizes_and_reads_them_back() {
    let mut e = engine();
    let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", "track"), ("props", "Start=1mm 2mm End=3mm 4mm Width=0.3mm")]));
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Start=5mm 6mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "object.get", &[("target", &uuid), ("prop", "Start")]);
    assert!(!r.is_error, "{}", r.text);
    let shown = r.text.trim().rsplit('=').next().unwrap().trim().to_string();
    let again = call(&mut e, "object.set", &[("target", &uuid), ("props", &format!("Start={shown}"))]);
    assert!(!again.is_error, "a shown point must be settable: {}", again.text);
    assert_eq!(call(&mut e, "object.get", &[("target", &uuid), ("prop", "Start")]).text, r.text);

    let r = call(&mut e, "object.set", &[("target", "U3.1"), ("props", "Number=A1 Size=0.5mm 0.6mm")]);
    assert!(!r.is_error, "{}", r.text);
    let r = call(&mut e, "object.get", &[("target", "U3.A1"), ("prop", "Size")]);
    assert!(r.text.contains("0.5") && r.text.contains("0.6"), "{}", r.text);
    let r = call(&mut e, "object.get", &[("target", "U3.A1"), ("prop", "Number")]);
    assert!(r.text.contains("A1"), "{}", r.text);
}

#[test]
fn unknown_property_errors_list_types() {
    let mut e = engine();
    let uuid = added_uuid(&call(&mut e, "object.add", &[("kind", "track")]));
    let r = call(&mut e, "object.set", &[("target", &uuid), ("props", "Bogus=1")]);
    assert!(r.text.contains("Start [point"), "{}", r.text);
    let r = call(&mut e, "object.set", &[("target", "design"), ("props", "Bogus=1")]);
    assert!(r.is_error && r.text.contains("[length") , "{}", r.text);
}
