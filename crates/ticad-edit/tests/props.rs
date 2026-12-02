//! Acceptance tests for the property table descriptors over stage 1 reflection (T2.012).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_edit::commands::object;
use ticad_edit::props::{self, PropertyDesc};
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value as CmdValue};
use ticad_engine::Engine;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Footprint, Graphic, Pad, Track, Via, Zone};
use ticad_model::fab::FabNote;
use ticad_model::group::Group;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::reflect::{Reflect, Value};
use ticad_model::region::BoardRegion;
use ticad_model::stack::Stackup;
use ticad_model::variant::Variant;

fn reflect_names(kind: ItemKind) -> Vec<&'static str> {
    fn names<T: Reflect>() -> Vec<&'static str> {
        T::properties().iter().map(|p| p.name).collect()
    }
    match kind {
        ItemKind::Track => names::<Track>(),
        ItemKind::Via => names::<Via>(),
        ItemKind::Pad => names::<Pad>(),
        ItemKind::Footprint => names::<Footprint>(),
        ItemKind::Zone => names::<Zone>(),
        ItemKind::Graphic => names::<Graphic>(),
        ItemKind::Stackup => names::<Stackup>(),
        ItemKind::Padstack => names::<Padstack>(),
        ItemKind::PadShape => names::<PadShapeDef>(),
        ItemKind::Area => names::<Area>(),
        ItemKind::Variant => names::<Variant>(),
        ItemKind::Group => names::<Group>(),
        ItemKind::FabNote => names::<FabNote>(),
        ItemKind::Region => names::<BoardRegion>(),
        ItemKind::Text => names::<TextItem>(),
        ItemKind::Dimension => names::<Dimension>(),
        ItemKind::Table => names::<Table>(),
        ItemKind::Barcode => names::<Barcode>(),
        ItemKind::Leader => names::<Leader>(),
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_props_{prefix}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine) {
    let src = ticad_testkit::corpus(name);
    let tmp = TempDir::new(name);
    let dst = tmp.0.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).expect("copy corpus board");
    let pro_src = src.with_extension("kicad_pro");
    if pro_src.exists() {
        std::fs::copy(&pro_src, dst.with_extension("kicad_pro")).ok();
    }
    let mut reg = Registry::new();
    object::register(&mut reg).unwrap();
    let mut engine = Engine::new();
    engine.open(&dst).expect("open copied corpus board");
    engine.set_dispatch(Arc::new(reg));
    (tmp, engine)
}

#[test]
fn props_describe_every_reflect_property_of_every_item_kind() {
    for kind in ItemKind::ALL {
        let descs: Vec<PropertyDesc> = props::descriptors(kind);
        let desc_names: BTreeSet<&str> = descs.iter().map(|d| d.name).collect();
        // No duplicate descriptor names within one kind.
        assert_eq!(desc_names.len(), descs.len(), "duplicate descriptors for {kind:?}");

        for rname in reflect_names(kind) {
            assert!(
                desc_names.contains(rname),
                "Reflect property '{rname}' of {kind:?} is missing a PropertyDesc"
            );
            assert!(
                props::has_explicit_descriptor(kind, rname),
                "Reflect property '{rname}' of {kind:?} has no explicit presentation metadata"
            );
        }

        for d in &descs {
            assert!(!d.title.is_empty(), "{kind:?}.{} has empty title", d.name);
            assert!(!d.section.is_empty(), "{kind:?}.{} has empty section", d.name);
            if d.derived {
                assert!(d.read_only, "derived property {kind:?}.{} must be read-only", d.name);
            }
        }
    }
}

#[test]
fn props_names_match_rule_scope_names() {
    // Rule scope board-aware property names that also appear as derived descriptors.
    let board_scope_names: BTreeSet<&str> = [
        "NetClass",
        "NetName",
        "Type",
        "Layer",
        "Via_Type",
        "Component",
        "Footprint",
        "DiffPair",
        "DiffPairClass",
        "NetGroup",
        "ComponentClass",
    ]
    .into_iter()
    .collect();

    // Derived-only presentation names that are not rule-scope identifiers.
    let derived_only: BTreeSet<&str> = ["Length", "Area", "Resolved_Clearance"].into_iter().collect();

    let scope_kinds = [
        ItemKind::Track,
        ItemKind::Via,
        ItemKind::Pad,
        ItemKind::Footprint,
        ItemKind::Zone,
        ItemKind::Graphic,
    ];

    for kind in scope_kinds {
        let rnames: BTreeSet<&str> = reflect_names(kind).into_iter().collect();
        for d in props::descriptors(kind) {
            if derived_only.contains(d.name) {
                assert!(d.derived, "{kind:?}.{} should be marked derived", d.name);
                continue;
            }
            assert!(
                rnames.contains(d.name) || board_scope_names.contains(d.name),
                "descriptor {kind:?}.{} does not match any Reflect or rule-scope name",
                d.name
            );
        }
    }

    // Spot-check key rule-scope names on their respective kinds.
    let track_names: BTreeSet<&str> = props::descriptors(ItemKind::Track).into_iter().map(|d| d.name).collect();
    for expected in ["Width", "Layer", "Net", "Locked", "NetClass"] {
        assert!(track_names.contains(expected), "Track missing {expected}");
    }
    let pad_names: BTreeSet<&str> = props::descriptors(ItemKind::Pad).into_iter().map(|d| d.name).collect();
    for expected in ["Pad_Type", "Net", "Clearance", "NetClass"] {
        assert!(pad_names.contains(expected), "Pad missing {expected}");
    }
    let fp_names: BTreeSet<&str> = props::descriptors(ItemKind::Footprint).into_iter().map(|d| d.name).collect();
    for expected in ["Reference", "Value", "Layer", "Locked"] {
        assert!(fp_names.contains(expected), "Footprint missing {expected}");
    }
}

#[test]
fn props_getters_read_corpus_board() {
    let (_tmp, mut engine) = open_corpus_copy("pic_programmer");
    let board = engine.board().expect("board").clone();
    let snapshot = Snapshot::new(0, Arc::new(board.clone()));

    let mut checked_kinds = 0usize;
    for kind in ItemKind::ALL {
        let ids: Vec<ItemId> = board.item_ids(kind);
        if ids.is_empty() {
            continue;
        }
        checked_kinds += 1;
        for &id in ids.iter().take(5) {
            let item = board.item(id).expect("item exists");
            let uuid = item.uuid().to_owned();
            for desc in props::descriptors(kind) {
                let val = props::get(&snapshot, id, desc.name)
                    .unwrap_or_else(|e| panic!("props::get({kind:?}, {}, {}) failed: {e}", id.index, desc.name));

                if !desc.derived && !uuid.is_empty() {
                    let params = Params::new()
                        .with("target", CmdValue::Text(uuid.clone()))
                        .with("prop", CmdValue::Text(desc.name.to_owned()));
                    let reply = engine.invoke("object.get", params);
                    assert!(
                        !reply.is_error,
                        "object.get({uuid}, {}) failed: {}",
                        desc.name, reply.text
                    );
                    let formatted = props::format_value(&snapshot.board, desc.name, &val);
                    assert_eq!(
                        formatted, reply.text,
                        "mismatch for {kind:?} {uuid} prop {}",
                        desc.name
                    );
                } else if desc.derived {
                    match desc.name {
                        "Length" => assert!(matches!(val, Value::Length(n) if n >= 0)),
                        "Area" => assert!(matches!(val, Value::Float(a) if a >= 0.0)),
                        "NetClass" => assert!(matches!(val, Value::Str(ref s) if !s.is_empty())),
                        "Resolved_Clearance" => {
                            assert!(matches!(val, Value::Length(c) if c >= board.rules.min_clearance))
                        }
                        other => panic!("unexpected derived property {other}"),
                    }
                }
            }
        }
    }
    assert!(checked_kinds >= 4, "expected at least 4 populated item kinds in corpus board, got {checked_kinds}");
}
