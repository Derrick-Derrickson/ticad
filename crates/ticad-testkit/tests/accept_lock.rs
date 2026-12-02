//! Acceptance tests for `edit.lock` and `edit.unlock` (T2.401).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_core::lock;
use ticad_core::Op;
use ticad_dsl::exec_line;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_mcp::TicadServer;
use ticad_model::board::{Graphic, GraphicGeom, Shape, Zone};
use ticad_model::item::Item;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_testkit::{corpus, parity};

struct TempBoard {
    dir: PathBuf,
    file: PathBuf,
}

impl TempBoard {
    fn copy_of(name: &str) -> TempBoard {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_accept_lock_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join(format!("{name}.kicad_pcb"));
        std::fs::copy(corpus(name), &file).expect("copy corpus board");
        TempBoard { dir, file }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn open_engine(tb: &TempBoard) -> Engine {
    let mut e = Engine::new();
    e.open(&tb.file).unwrap();
    e.set_dispatch(Arc::new(registry()));
    e
}

// req: REQ_UI_169
#[test]
fn req_ui_169_locked_item_rejects_move_and_delete() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = open_engine(&tb);
    let fp = e.board().unwrap().footprints[0].clone();

    // 1. Lock via tl, then reject move and delete via tl.
    let res = exec_line(&mut e, &format!("edit.lock {}", fp.reference)).unwrap();
    assert!(!res.reply.is_error, "{}", res.reply.text);
    assert!(lock::is_locked(e.board().unwrap(), &fp.uuid));

    let mv = exec_line(&mut e, &format!("place.move {} x=10 y=10", fp.reference)).unwrap();
    assert!(mv.reply.is_error, "tl move of locked footprint must fail");
    assert!(
        mv.reply.text.contains(&fp.reference) || mv.reply.text.contains(&fp.uuid),
        "error should name item: {}",
        mv.reply.text
    );

    let del = exec_line(&mut e, &format!("object.remove {}", fp.uuid)).unwrap();
    assert!(del.reply.is_error, "tl delete of locked footprint must fail");
    assert!(
        del.reply.text.contains(&fp.reference) || del.reply.text.contains(&fp.uuid),
        "error should name item: {}",
        del.reply.text
    );

    // 2. Reject move and delete via MCP.
    let reg = Arc::new(registry());
    let handle = ticad_mcp::spawn_engine(e);
    let server = TicadServer::shared(handle.clone());

    let mv_args = serde_json::json!({ "reference": fp.reference, "x": 20.0, "y": 20.0 });
    let mv_res = ticad_mcp::generated::call(&reg, &handle, "place", mv_args.as_object()).unwrap();
    let mv_v = serde_json::to_value(&mv_res).unwrap();
    assert!(mv_v["isError"].as_bool().unwrap_or(false), "MCP move of locked footprint must fail");
    let mv_text = mv_v["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        mv_text.contains(&fp.reference) || mv_text.contains(&fp.uuid),
        "MCP move error should name item: {mv_text}"
    );

    let del_args = serde_json::json!({ "target": fp.uuid });
    let del_res = ticad_mcp::generated::call(&reg, &handle, "object_remove", del_args.as_object()).unwrap();
    let del_v = serde_json::to_value(&del_res).unwrap();
    assert!(del_v["isError"].as_bool().unwrap_or(false), "MCP delete of locked footprint must fail");
    let del_text = del_v["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        del_text.contains(&fp.reference) || del_text.contains(&fp.uuid),
        "MCP delete error should name item: {del_text}"
    );
    drop(server);
    drop(handle);

    // 3. Route shove treats locked track as fixed and rejects shoving it.
    let tb2 = TempBoard::copy_of("pic_programmer");
    let (blocker_uuid, blocker_geom, layer_name, start_s, target_x, target_y, w_new, other_name) = {
        let mut probe = open_engine(&tb2);
        let b = probe.board().unwrap().clone();
        let other_name = b
            .nets
            .iter()
            .find(|n| !n.is_empty() && n.contains("GND"))
            .or_else(|| b.nets.iter().find(|n| !n.is_empty()))
            .unwrap()
            .clone();
        let clr = ticad_model::to_mm(b.rules.clearance);
        let w_new = ticad_model::to_mm(b.rules.min_track_width.max(150_000));
        let mut found = None;
        for t in b.tracks.iter() {
            let (a, c) = t.endpoints();
            if (t.layer == LayerId::B_CU || t.layer == LayerId::F_CU)
                && a.y == c.y
                && (a.x - c.x).abs() > 8_000_000
                && b.net_name(t.net) != other_name
            {
                let x0 = ticad_model::to_mm(a.x.min(c.x)) + 2.0;
                let y = ticad_model::to_mm(a.y);
                let t_clr = clr.max(ticad_model::to_mm(b.net_clearance(t.net)));
                let off = 0.5 * (t_clr + ticad_model::to_mm(t.width) / 2.0 + w_new / 2.0);
                for dir in [-1.0, 1.0] {
                    let start = format!("{x0:.4},{:.4}", y + dir * 3.0);
                    let lname = t.layer.name();
                    if probe.route_begin(&start, Some(&lname), Some(w_new), Some(&other_name)).is_ok() {
                        let res = probe.route_to_shove(x0, y + dir * off);
                        let ok = res.as_ref().is_ok_and(|r| !r.is_error && r.text.contains("PUSHED"));
                        let _ = probe.route_abort();
                        if ok {
                            found = Some((t.uuid.clone(), t.geom.clone(), lname, start, x0, y + dir * off, w_new, other_name.clone()));
                            break;
                        }
                    }
                }
            }
            if found.is_some() {
                break;
            }
        }
        found.expect("pic_programmer must have at least one shoveable track")
    };

    let mut e2 = open_engine(&tb2);
    let r = e2.invoke("edit.lock", Params::new().text("items", &blocker_uuid));
    assert!(!r.is_error, "{}", r.text);

    // Route across the locked track using shove: must be blocked by the lock.
    let begin = e2.route_begin(&start_s, Some(&layer_name), Some(w_new), Some(&other_name)).unwrap();
    assert!(!begin.is_error, "{}", begin.text);
    let shove_err = match e2.route_to_shove(target_x, target_y) {
        Err(err) => err.0,
        Ok(rep) => {
            assert!(rep.is_error, "route shove must not move locked track: {}", rep.text);
            rep.text
        }
    };
    assert!(
        shove_err.contains("locked"),
        "route shove error must report locked blocker: {shove_err}"
    );
    let after_blocker = e2
        .board()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.uuid == blocker_uuid)
        .expect("blocker track must still exist");
    assert_eq!(after_blocker.geom, blocker_geom, "locked blocker track must remain unchanged");

    // Control: unlocking the blocker allows the exact same shove to succeed.
    e2.route_abort().unwrap();
    let r = e2.invoke("edit.unlock", Params::new().text("items", &blocker_uuid));
    assert!(!r.is_error, "{}", r.text);
    let begin = e2.route_begin(&start_s, Some(&layer_name), Some(w_new), Some(&other_name)).unwrap();
    assert!(!begin.is_error, "{}", begin.text);
    let shove_ok = e2.route_to_shove(target_x, target_y).expect("shove should succeed once unlocked");
    assert!(!shove_ok.is_error, "shove should succeed once unlocked: {}", shove_ok.text);
}

// req: REQ_UI_169
#[test]
fn req_ui_169_unlock_restores_editing() {
    let tb = TempBoard::copy_of("pic_programmer");
    let fp_ref = {
        let e = open_engine(&tb);
        e.board().unwrap().footprints[0].reference.clone()
    };

    // Parity check for edit.lock and edit.unlock across registry, tl, and MCP.
    parity(&tb.file, "edit.lock", Params::new().text("items", &fp_ref));
    parity(&tb.file, "edit.unlock", Params::new().text("items", &fp_ref));
    let mut e = open_engine(&tb);
    let r = e.invoke("edit.lock", Params::new().text("items", &fp_ref));
    assert!(!r.is_error, "{}", r.text);
    assert!(e.invoke("place.move", Params::new().text("reference", &fp_ref).with("x", Value::Length(12_000_000))).is_error);

    let r = e.invoke("edit.unlock", Params::new().text("items", &fp_ref));
    assert!(!r.is_error, "{}", r.text);
    let mv = e.invoke("place.move", Params::new().text("reference", &fp_ref).with("x", Value::Length(12_000_000)));
    assert!(!mv.is_error, "unlock should restore editing: {}", mv.text);
}

// req: REQ_BRD_110
#[test]
fn req_brd_110_bulk_lock_is_one_undo_step() {
    let tb = TempBoard::copy_of("pic_programmer");
    let mut e = open_engine(&tb);

    let mut items: Vec<String> = Vec::new();
    {
        let b = e.board().unwrap();
        items.extend(b.footprints.iter().take(10).map(|f| f.uuid.clone()));
        items.extend(b.tracks.iter().take(15).map(|t| t.uuid.clone()));
        items.extend(b.vias.iter().take(10).map(|v| v.uuid.clone()));
    }
    let net = e.board().unwrap().tracks[0].net;
    let mut add_ops = Vec::new();
    let mut i = 0usize;
    while items.len() < 50 {
        i += 1;
        let uuid = format!("accept-bulk-extra-{i}");
        if i.is_multiple_of(2) {
            add_ops.push(Op::Add(Item::Zone(Zone {
                net,
                layers: LayerSet::single(LayerId::F_CU),
                name: format!("Z{i}"),
                priority: 0,
                outline: vec![vec![Point::mm(0.0, 0.0), Point::mm(2.0, 0.0), Point::mm(2.0, 2.0)]],
                fills: Default::default(),
                clearance: 200_000,
                min_thickness: 200_000,
                thermal_gap: 200_000,
                thermal_bridge_width: 200_000,
                keepout: None,
                pad_connection: Default::default(),
                island_removal: 0,
                min_island_area: 0.0,
                filled: false,
                teardrop: false,
                smoothing: None,
                uuid: uuid.clone(),
            })));
        } else {
            add_ops.push(Op::Add(Item::Graphic(Graphic {
                geom: GraphicGeom::Simple(Shape::Segment {
                    a: Point::mm(0.0, 0.0),
                    b: Point::mm(1.0, 1.0),
                }),
                layer: LayerId::F_SILKS,
                width: 150_000,
                filled: false,
                net: Default::default(),
                uuid: uuid.clone(),
            })));
        }
        items.push(uuid);
    }
    if !add_ops.is_empty() {
        e.apply(add_ops).unwrap();
    }
    assert_eq!(items.len(), 50);

    let hist_before = e.s().unwrap().history().len();
    let joined = items.join(" ");
    let r = e.invoke("edit.lock", Params::new().text("items", &joined));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().history().len(), hist_before + 1);

    for u in &items {
        assert!(lock::is_locked(e.board().unwrap(), u), "{u} should be locked");
    }

    e.undo().unwrap();
    for u in &items {
        assert!(!lock::is_locked(e.board().unwrap(), u), "{u} should be unlocked after undo");
    }
}
