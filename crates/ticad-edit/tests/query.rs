//! Acceptance tests for the query expression language (T2.068, REQ_UI_151, ARCH_QUERY_001).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Snapshot;
use ticad_edit::props;
use ticad_edit::query::Query;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_geom::index::{graphic_prims, pad_prims, track_prims};
use ticad_geom::{ItemRef, Prim};
use ticad_model::board::NetId;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::reflect::Value;
use ticad_rules::scope::{Ctx, Expr as RuleExpr, Subject};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_query_{prefix}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Registry) {
    let src = ticad_testkit::corpus(name);
    let tmp = TempDir::new(name);
    let dst = tmp.0.join(src.file_name().unwrap());
    std::fs::copy(&src, &dst).expect("copy corpus board");
    let pro_src = src.with_extension("kicad_pro");
    if pro_src.exists() {
        std::fs::copy(&pro_src, dst.with_extension("kicad_pro")).ok();
    }
    let reg = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    engine.open(&dst).expect("open copied corpus board");
    (tmp, engine, reg)
}

fn eval_on_threads(threads: usize, q: &Query, snap: &Snapshot) -> Vec<ItemId> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .expect("build rayon pool");
    pool.install(|| q.run(snap))
}

fn rule_matches_item(snap: &Snapshot, id: ItemId, expr: &RuleExpr) -> Option<bool> {
    let b = &snap.board;
    let i = id.index as usize;
    let (item, net, layer, prims) = match id.kind {
        ItemKind::Track => {
            let t = b.tracks.nth(i)?;
            (ItemRef::Track(id.index), t.net, Some(t.layer), track_prims(t))
        }
        ItemKind::Via => {
            let v = b.vias.nth(i)?;
            (ItemRef::Via(id.index), v.net, None, vec![Prim::cap(v.pos, v.pos, v.size / 2)])
        }
        ItemKind::Pad => {
            let fp = b.footprints.nth(i)?;
            let p = fp.pads.get(id.sub as usize)?;
            (ItemRef::Pad { fp: id.index, pad: id.sub }, p.net, Some(fp.layer), pad_prims(p))
        }
        ItemKind::Zone => {
            let z = b.zones.nth(i)?;
            let prims = z
                .outline
                .first()
                .map(|pts| vec![Prim::Poly { pts: pts.iter().map(|p| (*p).into()).collect() }])
                .unwrap_or_default();
            (ItemRef::ZoneFill { zone: id.index, fill: 0 }, z.net, z.layers.iter().next(), prims)
        }
        ItemKind::Graphic => {
            let g = b.graphics.nth(i)?;
            (ItemRef::Graphic(id.index), g.net, Some(g.layer), graphic_prims(g))
        }
        ItemKind::Text => {
            let t = b.texts.nth(i)?;
            (ItemRef::Text(id.index), NetId::NONE, Some(t.layer), Vec::new())
        }
        ItemKind::Barcode => {
            let bc = b.barcodes.nth(i)?;
            (ItemRef::Barcode(id.index), NetId::NONE, Some(bc.layer), Vec::new())
        }
        _ => return None,
    };
    let ctx = Ctx {
        b,
        a: Subject { item, net, prims: &prims },
        bb: None,
        layer,
        maybe: None,
        cache: None,
    };
    Some(ctx.matches(expr))
}

// req: REQ_UI_151
#[test]
fn req_ui_151_query_selects_by_type_layer_net_class_property_with_boolean_logic() {
    let (_tmp, engine, reg) = open_corpus_copy("pic_programmer");
    let snap = engine.snapshot().expect("snapshot");
    let b = &snap.board;

    let total_tracks = b.tracks.len();
    let fcu_tracks = b.tracks.iter().filter(|t| t.layer.name() == "F.Cu").count();
    let bcu_tracks = b.tracks.iter().filter(|t| t.layer.name() == "B.Cu").count();
    let target_net = b
        .tracks
        .iter()
        .map(|t| b.net_name(t.net))
        .find(|n| !n.is_empty())
        .expect("at least one named track net")
        .to_owned();
    let net_tracks = b
        .tracks
        .iter()
        .filter(|t| b.net_name(t.net) == target_net)
        .count();
    let fcu_or_bcu_tracks = b
        .tracks
        .iter()
        .filter(|t| matches!(t.layer.name().as_str(), "F.Cu" | "B.Cu"))
        .count();
    let non_net_fcu_tracks = b
        .tracks
        .iter()
        .filter(|t| t.layer.name() == "F.Cu" && b.net_name(t.net) != target_net)
        .count();
    let wide_tracks = b.tracks.iter().filter(|t| t.width > 300_000).count();
    let long_tracks = b
        .item_ids(ItemKind::Track)
        .into_iter()
        .filter(|&id| matches!(props::get(&snap, id, "Length"), Ok(Value::Length(l)) if l > 2_000_000))
        .count();

    let total_vias = b.vias.len();
    let total_zones = b.zones.len();
    let total_footprints = b.footprints.len();
    let u1_footprints = b
        .footprints
        .iter()
        .filter(|fp| fp.reference == "U1")
        .count();
    let total_pads: usize = b.footprints.iter().map(|fp| fp.pads.len()).sum();
    let default_class_vias = b
        .vias
        .iter()
        .filter(|v| b.netclass_for(v.net).map_or("Default", |c| c.name.as_str()) == "Default")
        .count();

    assert!(total_tracks > 0, "total_tracks={total_tracks}");
    assert!(fcu_tracks > 0, "fcu_tracks={fcu_tracks}");
    assert!(bcu_tracks > 0, "bcu_tracks={bcu_tracks}");
    assert!(net_tracks > 0, "net_tracks={net_tracks}");
    assert!(total_vias > 0 && total_zones > 0 && total_footprints > 0 && u1_footprints == 1);

    let net_expr = format!("Type == 'Track' && NetName == '{target_net}'");
    let net_prop_expr = format!("Type == 'Track' && Net == '{target_net}'");
    let not_net_expr = format!("Type == 'Track' && Layer == 'F.Cu' && !(NetName == '{target_net}')");
    let not_kw_expr = format!("Type == 'Track' and Layer == 'F.Cu' and not (NetName == '{target_net}')");

    // Table of query expressions with known expected counts on pic_programmer.
    let cases: &[(&str, usize)] = &[
        ("Type == 'Track'", total_tracks),
        ("A.Type == 'Via'", total_vias),
        ("Type == 'Zone'", total_zones),
        ("Type == 'Footprint'", total_footprints),
        ("Type == 'Pad'", total_pads),
        ("Type == 'Track' && Layer == 'F.Cu'", fcu_tracks),
        ("Type == 'Track' and Layer == 'B.Cu'", bcu_tracks),
        (&net_expr, net_tracks),
        (&net_prop_expr, net_tracks),
        (
            "Type == 'Track' && (Layer == 'F.Cu' || Layer == 'B.Cu')",
            fcu_or_bcu_tracks,
        ),
        (
            "Type == 'Track' and (Layer == 'F.Cu' or Layer == 'B.Cu')",
            fcu_or_bcu_tracks,
        ),
        (&not_net_expr, non_net_fcu_tracks),
        (&not_kw_expr, non_net_fcu_tracks),
        ("Type == 'Track' && Width > 0.3", wide_tracks),
        ("Type == 'Track' && Width > 0.3mm", wide_tracks),
        ("Type == 'Track' && Length > 2mm", long_tracks),
        ("Type == 'Via' && NetClass == 'Default'", default_class_vias),
        (
            "Type == 'Via' && A.hasNetclass('Default')",
            default_class_vias,
        ),
        ("Type == 'Footprint' && Reference == 'U1'", u1_footprints),
    ];

    let rule_kinds = [
        ItemKind::Track,
        ItemKind::Via,
        ItemKind::Pad,
        ItemKind::Zone,
        ItemKind::Graphic,
        ItemKind::Text,
        ItemKind::Barcode,
    ];
    let rule_ids: Vec<ItemId> = rule_kinds
        .iter()
        .flat_map(|&k| snap.board.item_ids(k))
        .collect();

    for &(expr, expected_count) in cases {
        let q = Query::parse(expr).unwrap_or_else(|e| panic!("parse '{expr}': {e}"));
        let got_1 = eval_on_threads(1, &q, &snap);
        let got_8 = eval_on_threads(8, &q, &snap);
        assert_eq!(
            got_1.len(),
            expected_count,
            "query '{expr}' count mismatch: got {}, expected {expected_count}",
            got_1.len()
        );
        assert_eq!(
            got_1, got_8,
            "query '{expr}' results differ between 1 and 8 threads"
        );

        let rule_expr = RuleExpr::parse(expr).unwrap_or_else(|e| panic!("rule parse '{expr}': {e}"));
        let query_rule_items: Vec<ItemId> = got_1
            .iter()
            .copied()
            .filter(|id| rule_kinds.contains(&id.kind))
            .collect();
        let rule_items: Vec<ItemId> = rule_ids
            .iter()
            .copied()
            .filter(|&id| rule_matches_item(&snap, id, &rule_expr) == Some(true))
            .collect();
        assert_eq!(
            query_rule_items, rule_items,
            "query '{expr}' disagrees with ticad_rules::scope::Ctx::matches on rule-covered item kinds"
        );
    }

    // `select.query` updates the registry selection handle with the matching UUIDs.
    let mut engine = engine;
    let reply = reg.invoke(
        &mut engine,
        "select.query",
        Params::new().text("expr", "Type == 'Footprint' && Reference == 'U1'"),
    );
    assert!(!reply.is_error, "select.query failed: {}", reply.text);
    let u1_uuid = b
        .footprints
        .iter()
        .find(|fp| fp.reference == "U1")
        .unwrap()
        .uuid
        .clone();
    assert_eq!(reg.selection().get().items(), std::slice::from_ref(&u1_uuid));

    // `filter.query` updates the registry query filter handle.
    let reply = reg.invoke(
        &mut engine,
        "filter.query",
        Params::new().text("expr", "Type == 'Track' && Layer == 'F.Cu'"),
    );
    assert!(!reply.is_error, "filter.query failed: {}", reply.text);
    let filter = reg.query_filter().get().expect("active query filter");
    assert_eq!(filter.items.len(), fcu_tracks);
    assert!(filter.matches_uuid(&b.tracks.iter().find(|t| t.layer.name() == "F.Cu").unwrap().uuid));
    assert!(!filter.matches_uuid(&u1_uuid));
}

#[test]
fn query_error_names_position() {
    let bad_cases: &[(&str, usize, &str)] = &[
        ("", 0, "empty"),
        ("   ", 3, "empty"),
        ("UnknownProp == 1", 0, "unknown property"),
        ("Type == 'Track' && Foo == 2", 19, "unknown property"),
        ("(Type == 'Track'", 16, ")"),
        ("Type == 'Track", 8, "unterminated"),
        ("Type == 'Track' @", 16, "@"),
        ("Type == 'Track' 'extra'", 16, "trailing"),
        ("Type == )", 8, "')'"),
    ];

    for &(expr, expected_pos, expected_what) in bad_cases {
        let err = Query::parse(expr).expect_err(&format!("expected error for '{expr}'"));
        let msg = err.to_string();
        assert!(
            !msg.contains("RParen") && !msg.contains("LParen"),
            "error for '{expr}' should use user-facing token text, got: {msg}"
        );
        assert!(
            msg.to_lowercase().contains(expected_what),
            "error for '{expr}' should explain '{expected_what}', got: {msg}"
        );
        assert!(
            msg.contains(&format!("position {expected_pos}")) && err.position == expected_pos,
            "error for '{expr}' should name position {expected_pos}, got: {msg} (pos={})",
            err.position
        );
    }
}
