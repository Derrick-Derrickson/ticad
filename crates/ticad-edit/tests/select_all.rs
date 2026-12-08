use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_geom::ItemRef;
use ticad_model::LayerId;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_all_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn setup(tag: &str) -> (TempDir, PathBuf, Arc<ticad_edit::Registry>, Engine) {
    let (dir, board) = copy_corpus_board(tag);
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, board, reg, engine)
}

fn call(engine: &mut Engine, id: &str, params: Params) -> Reply {
    engine.invoke(id, params)
}

fn item_ref_uuid(engine: &Engine, item: ItemRef) -> Option<String> {
    let b = engine.board().unwrap();
    match item {
        ItemRef::Track(i) => b.tracks.nth(i as usize).map(|t| t.uuid.clone()),
        ItemRef::Via(i) => b.vias.nth(i as usize).map(|v| v.uuid.clone()),
        ItemRef::Pad { fp, pad } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .map(|p| p.uuid.clone()),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map(|z| z.uuid.clone()),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize).map(|g| g.uuid.clone()),
        ItemRef::FpGraphic { fp, idx } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.graphics.get(idx as usize))
            .map(|g| g.uuid.clone()),
        ItemRef::Text(i) => b.texts.nth(i as usize).map(|t| t.uuid.clone()),
        ItemRef::Barcode(i) => b.barcodes.nth(i as usize).map(|bc| bc.uuid.clone()),
        ItemRef::FpBarcode { fp, idx } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.barcodes.get(idx as usize))
            .map(|bc| bc.uuid.clone()),
        ItemRef::Footprint(fp) => b.footprints.nth(fp as usize).map(|f| f.uuid.clone()),
    }
}

// req: REQ_UI_120
#[test]
fn req_ui_120_select_all_layer_and_inside_outline() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_120");
    let sel = reg.selection();

    let expected_all: BTreeSet<String> = {
        let b = engine.board().unwrap();
        b.footprints
            .iter()
            .map(|f| f.uuid.clone())
            .chain(b.tracks.iter().map(|t| t.uuid.clone()))
            .chain(b.vias.iter().map(|v| v.uuid.clone()))
            .chain(b.zones.iter().map(|z| z.uuid.clone()))
            .chain(b.graphics.iter().map(|g| g.uuid.clone()))
            .chain(b.texts.iter().map(|t| t.uuid.clone()))
            .chain(b.dimensions.iter().map(|d| d.uuid.clone()))
            .chain(b.leaders.iter().map(|l| l.uuid.clone()))
            .chain(b.tables.iter().map(|t| t.uuid.clone()))
            .chain(b.barcodes.iter().map(|bc| bc.uuid.clone()))
            .collect()
    };

    // select.all selects every top-level object on the board.
    let r = call(&mut engine, "select.all", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let got_all: BTreeSet<String> = sel.items().into_iter().collect();
    assert_eq!(got_all, expected_all);
    assert!(!got_all.is_empty());

    // select.all_on_layer defaults to the active layer (F.Cu).
    let mut app = reg.appearance().get();
    app.set_active_layer(LayerId::F_CU);
    reg.appearance().set(app);
    let r = call(&mut engine, "select.all_on_layer", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let fcu_selected: BTreeSet<String> = sel.items().into_iter().collect();
    assert!(!fcu_selected.is_empty());
    assert!(fcu_selected.len() < expected_all.len());

    let (bcu_track_uuid, fcu_track_uuid) = {
        let b = engine.board().unwrap();
        let bcu = b
            .tracks
            .iter()
            .find(|t| t.layer == LayerId::B_CU)
            .expect("pic_programmer has a B.Cu track")
            .uuid
            .clone();
        let fcu = b
            .tracks
            .iter()
            .find(|t| t.layer == LayerId::F_CU)
            .expect("pic_programmer has an F.Cu track")
            .uuid
            .clone();
        (bcu, fcu)
    };
    assert!(!fcu_selected.contains(&bcu_track_uuid));
    assert!(fcu_selected.contains(&fcu_track_uuid));

    // Switching active layer to B.Cu selects B.Cu objects instead.
    let mut app = reg.appearance().get();
    app.set_active_layer(LayerId::B_CU);
    reg.appearance().set(app);
    let r = call(&mut engine, "select.all_on_layer", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let bcu_selected: BTreeSet<String> = sel.items().into_iter().collect();
    assert!(bcu_selected.contains(&bcu_track_uuid));
    assert!(!bcu_selected.contains(&fcu_track_uuid));

    // Explicit layer parameter overrides active layer; invalid layer errors.
    let r = call(
        &mut engine,
        "select.all_on_layer",
        Params::new().with("layer", Value::Text("F.Cu".into())),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items().into_iter().collect::<BTreeSet<_>>(), fcu_selected);

    let r = call(
        &mut engine,
        "select.all_on_layer",
        Params::new().with("layer", Value::Text("NoSuch.Layer".into())),
    );
    assert!(r.is_error);

    // Move one footprint outside the board outline and verify select.inside_outline excludes it
    // while keeping footprints inside the outline.
    let (inside_fp_ref, outside_fp_ref, outside_fp_uuid, edge_uuid) = {
        let b = engine.board().unwrap();
        let fps: Vec<_> = b.footprints.iter().take(2).collect();
        let edge = b
            .graphics
            .iter()
            .find(|g| g.layer == LayerId::EDGE_CUTS)
            .map(|g| g.uuid.clone())
            .expect("pic_programmer has Edge.Cuts");
        (
            fps[0].reference.clone(),
            fps[1].reference.clone(),
            fps[1].uuid.clone(),
            edge,
        )
    };
    let inside_fp_uuid = {
        let b = engine.board().unwrap();
        b.footprints
            .iter()
            .find(|f| f.reference == inside_fp_ref)
            .unwrap()
            .uuid
            .clone()
    };

    // Place outside_fp_ref far outside the board outline (x=500mm, y=500mm).
    let r = call(
        &mut engine,
        "place.move",
        Params::new()
            .with("reference", Value::Text(outside_fp_ref))
            .with("x", Value::Text("500".into()))
            .with("y", Value::Text("500".into())),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = call(&mut engine, "select.inside_outline", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let inside_selected: BTreeSet<String> = sel.items().into_iter().collect();
    assert!(inside_selected.contains(&inside_fp_uuid));
    assert!(!inside_selected.contains(&outside_fp_uuid));
    assert!(!inside_selected.contains(&edge_uuid));
}

// req: REQ_UI_106
#[test]
fn req_ui_106_select_unconnected_items() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_106");
    let sel = reg.selection();

    // (c) On the unmodified board, select.unconnected is strictly smaller than select.all.
    let r = call(&mut engine, "select.all", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let all_count = sel.items().len();
    assert!(all_count > 0);

    let r = call(&mut engine, "select.unconnected", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let unmodified_unconnected: BTreeSet<String> = sel.items().into_iter().collect();
    assert!(
        unmodified_unconnected.len() < all_count,
        "unconnected count ({}) should be strictly smaller than select.all ({all_count})",
        unmodified_unconnected.len()
    );

    // Choose a footprint with netted pads shared by other items, a netted track to delete,
    // and an unrelated already-connected track that must stay unselected.
    let (del_x, del_y, del_layer, fp_ref, moved_netted_pad_uuids, unrelated_track_uuid) = {
        let b = engine.board().unwrap();
        let mut net_pad_counts = std::collections::HashMap::<u32, usize>::new();
        for f in &b.footprints {
            for p in &f.pads {
                if p.net.0 != 0 {
                    *net_pad_counts.entry(p.net.0).or_default() += 1;
                }
            }
        }
        let fp = b
            .footprints
            .iter()
            .find(|f| {
                f.pads
                    .iter()
                    .any(|p| p.net.0 != 0 && net_pad_counts.get(&p.net.0).copied().unwrap_or(0) >= 2)
            })
            .expect("board has footprint with multi-pad net");
        let fp_nets: BTreeSet<u32> = fp
            .pads
            .iter()
            .filter(|p| p.net.0 != 0)
            .map(|p| p.net.0)
            .collect();
        let moved_pads: Vec<String> = fp
            .pads
            .iter()
            .filter(|p| p.net.0 != 0 && net_pad_counts.get(&p.net.0).copied().unwrap_or(0) >= 2)
            .map(|p| p.uuid.clone())
            .collect();
        assert!(!moved_pads.is_empty());

        let tr = b
            .tracks
            .iter()
            .find(|t| t.net.0 != 0)
            .expect("board has netted track");
        let (a, c) = match tr.geom {
            ticad_model::board::TrackGeom::Segment { a, b } => (a, b),
            ticad_model::board::TrackGeom::Arc { start, end, .. } => (start, end),
        };
        let mx = (a.x + c.x) as f64 / 2e6;
        let my = (a.y + c.y) as f64 / 2e6;

        let unrelated = b
            .tracks
            .iter()
            .find(|t| {
                t.net.0 != 0
                    && t.uuid != tr.uuid
                    && t.net != tr.net
                    && !fp_nets.contains(&t.net.0)
                    && !unmodified_unconnected.contains(&t.uuid)
            })
            .expect("board has an unrelated already-connected track")
            .uuid
            .clone();

        (
            format!("{mx:.4}"),
            format!("{my:.4}"),
            tr.layer.name(),
            fp.reference.clone(),
            moved_pads,
            unrelated,
        )
    };
    let r = call(
        &mut engine,
        "edit.delete_at",
        Params::new()
            .with("x", Value::Text(del_x))
            .with("y", Value::Text(del_y))
            .with("layer", Value::Text(del_layer)),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = call(
        &mut engine,
        "place.move",
        Params::new()
            .with("reference", Value::Text(fp_ref))
            .with("x", Value::Text("500".into()))
            .with("y", Value::Text("500".into())),
    );
    assert!(!r.is_error, "{}", r.text);

    // Compute the expected unconnected UUIDs directly from connectivity data.
    let conn = engine.connectivity().unwrap();
    let idx = engine.item_index().unwrap();
    let copper = idx.copper();

    let mut expected = BTreeSet::new();
    for edge in &conn.ratsnest {
        if let Some(u) = item_ref_uuid(&engine, edge.a_item) {
            expected.insert(u);
        }
        if let Some(u) = item_ref_uuid(&engine, edge.b_item) {
            expected.insert(u);
        }
    }
    for &id in &conn.dangling {
        if let Some(ci) = copper.items.get(id as usize)
            && let Some(u) = item_ref_uuid(&engine, ci.item)
        {
            expected.insert(u);
        }
    }
    assert!(!expected.is_empty(), "expected unrouted/dangling items");

    let r = call(&mut engine, "select.unconnected", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let got: BTreeSet<String> = sel.items().into_iter().collect();

    // (a) After the footprint moves to (500, 500), its netted pads are in the selection.
    for pad_uuid in &moved_netted_pad_uuids {
        assert!(
            got.contains(pad_uuid),
            "moved footprint's netted pad {pad_uuid} should be selected"
        );
    }
    // (b) An already-connected track unrelated to the deleted track and moved footprint is not selected.
    assert!(
        !got.contains(&unrelated_track_uuid),
        "already-connected unrelated track {unrelated_track_uuid} should not be selected"
    );
    assert_eq!(got, expected);
}
