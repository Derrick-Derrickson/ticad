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
use ticad_geom::ItemRef;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Footprint, Graphic, Pad, Track, Via, Zone};
use ticad_model::fab::FabNote;
use ticad_model::group::{Generated, Group};
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::reflect::{Reflect, Value};
use ticad_model::region::BoardRegion;
use ticad_model::stack::Stackup;
use ticad_model::units::Point;
use ticad_model::variant::Variant;
use ticad_rules::{Ctx, Expr, Subject};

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
        ItemKind::Generated => names::<Generated>(),
        ItemKind::FabNote => names::<FabNote>(),
        ItemKind::Region => names::<BoardRegion>(),
        ItemKind::Text => names::<TextItem>(),
        ItemKind::Dimension => names::<Dimension>(),
        ItemKind::Table => names::<Table>(),
        ItemKind::Barcode => names::<Barcode>(),
        ItemKind::Leader => names::<Leader>(),
        ItemKind::WireBond => names::<ticad_model::wire_bond::WireBond>(),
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
        // `object.props` / `object.get` expose `UUID` for every kind (including Dimension).
        assert!(desc_names.contains("UUID"), "{kind:?} is missing UUID descriptor");
        assert!(props::has_explicit_descriptor(kind, "UUID"), "{kind:?}.UUID lacks presentation metadata");

        for d in &descs {
            assert!(!d.title.is_empty(), "{kind:?}.{} has empty title", d.name);
            assert!(!d.section.is_empty(), "{kind:?}.{} has empty section", d.name);
            if d.derived {
                assert!(d.read_only, "derived property {kind:?}.{} must be read-only", d.name);
            }
        }
    }
}

fn assign_net_class(board: &mut ticad_model::Board, net_name: String, class_name: &str, clearance: i64) {
    let rules = Arc::make_mut(&mut board.rules);
    let mut nc = rules.netclasses()[0].clone();
    nc.name = class_name.to_owned();
    nc.clearance = Some(clearance);
    nc.patterns.clear();
    rules.netclasses_mut().push(nc);
    let idx = rules.netclasses().len() - 1;
    rules.net_to_class_mut().insert(net_name, vec![idx]);
}

#[test]
fn props_names_match_rule_scope_names() {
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
        for d in props::descriptors(kind) {
            if derived_only.contains(d.name) {
                assert!(d.derived, "{kind:?}.{} should be marked derived", d.name);
                continue;
            }
            assert!(
                ticad_rules::scope::is_property(d.name),
                "descriptor {kind:?}.{} is not recognized by ticad_rules::scope::is_property",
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

    // Compare `props::get(..., "NetClass")` against what the rule scope evaluates for `A.NetClass`.
    let (_tmp, engine) = open_corpus_copy("pic_programmer");
    let mut board = engine.board().expect("board").clone();
    let track_id = board.item_ids(ItemKind::Track).into_iter().next().expect("corpus board has a track");
    let track = board.tracks.nth(track_id.index as usize).expect("track").clone();
    if !track.net.is_none() {
        let net_name = board.net_name(track.net).to_owned();
        assign_net_class(&mut board, net_name, "HV_TEST", 400_000);
    }
    let snapshot = Snapshot::new(0, Arc::new(board));
    let nc = match props::get(&snapshot, track_id, "NetClass").expect("NetClass") {
        Value::Str(s) => s,
        other => panic!("expected Str for NetClass, got {other:?}"),
    };
    let expr = Expr::parse(&format!("A.NetClass == '{nc}'")).expect("parse A.NetClass expr");
    let ctx = Ctx {
        b: &snapshot.board,
        a: Subject { item: ItemRef::Track(track_id.index), net: track.net, prims: &[] },
        bb: None,
        layer: None,
        cache: None,
        maybe: None,
    };
    assert!(ctx.matches(&expr), "props NetClass '{nc}' disagrees with rule scope A.NetClass");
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
                    let formatted = props::format_value(&snapshot.board, &val);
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

#[test]
fn props_resolved_clearance_uses_rules_resolver() {
    let (_tmp, engine) = open_corpus_copy("pic_programmer");
    let mut board = engine.board().expect("board").clone();
    Arc::make_mut(&mut board.rules).min_clearance = 200_000;

    // 1. Pad override below board.rules.min_clearance must clamp up to at least min_clearance.
    let pad_id = board.item_ids(ItemKind::Pad).into_iter().next().expect("corpus board has a pad");
    let fp = board.footprints.iter_mut().nth(pad_id.index as usize).expect("footprint");
    fp.pads[pad_id.sub as usize].clearance = Some(50_000);

    // 2. Custom clearance rule on a NetClass must be reflected on items of that NetClass.
    let track_id = board.item_ids(ItemKind::Track).into_iter().next().expect("corpus board has a track");
    let track_net = board.tracks.nth(track_id.index as usize).expect("track").net;
    if !track_net.is_none() {
        let net_name = board.net_name(track_net).to_owned();
        assign_net_class(&mut board, net_name, "HV_CLR", 300_000);
    }

    // 3. Area rule matching a Via's position must be reflected on that Via.
    let via_id = board.item_ids(ItemKind::Via).into_iter().next().expect("corpus board has a via");
    let via_pos = board.vias.nth(via_id.index as usize).expect("via").pos;
    let mut zone = board.zones.iter().next().expect("corpus board has a zone").clone();
    zone.name = "hv_area".into();
    zone.outline = vec![vec![
        Point::new(via_pos.x - 1_000_000, via_pos.y - 1_000_000),
        Point::new(via_pos.x + 1_000_000, via_pos.y - 1_000_000),
        Point::new(via_pos.x + 1_000_000, via_pos.y + 1_000_000),
        Point::new(via_pos.x - 1_000_000, via_pos.y + 1_000_000),
    ]];
    board.zones.push(zone);

    board.custom_rules = "\
        (version 1)\n\
        (rule \"hv_rule\" (constraint clearance (min 0.75mm)) (condition \"A.NetClass == 'HV_CLR'\"))\n\
        (rule \"area_rule\" (constraint clearance (min 0.65mm)) (condition \"A.insideArea('hv_area')\"))\n"
        .into();

    let snapshot = Snapshot::new(0, Arc::new(board));

    let pad_clr = props::get(&snapshot, pad_id, "Resolved_Clearance").expect("pad Resolved_Clearance");
    assert!(
        matches!(pad_clr, Value::Length(c) if c >= snapshot.board.rules.min_clearance),
        "pad override below min_clearance was not clamped: {pad_clr:?}"
    );

    if !track_net.is_none() {
        let track_clr = props::get(&snapshot, track_id, "Resolved_Clearance").expect("track Resolved_Clearance");
        assert_eq!(track_clr, Value::Length(750_000), "custom clearance rule should apply to track");
    }

    let via_clr = props::get(&snapshot, via_id, "Resolved_Clearance").expect("via Resolved_Clearance");
    assert!(
        matches!(via_clr, Value::Length(c) if c >= 650_000),
        "area clearance rule should apply to via inside hv_area, got {via_clr:?}"
    );
}
