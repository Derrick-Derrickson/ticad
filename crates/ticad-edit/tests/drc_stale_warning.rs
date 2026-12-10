//! The check.drc reply warns, apart from its frozen report text, when zone fills are stale.
use ticad_core::ops::Op;
use ticad_edit::commands;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::{LayerId, Rect, Track, TrackGeom};

#[test]
fn drc_reply_warns_when_fills_are_stale() {
    let rel = "corpus/boards/stickhub";
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(src) = [root.join("../..").join(rel), root.join("../../../../..").join(rel)].into_iter().find(|p| p.join("StickHub.kicad_pcb").exists()) else {
        eprintln!("corpus board not available, skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("ticad-drcwarn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["StickHub.kicad_pcb", "StickHub.kicad_pro"] {
        std::fs::copy(src.join(f), dir.join(f)).unwrap();
    }
    let result = std::panic::catch_unwind(|| run(&dir));
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(p) = result {
        std::panic::resume_unwind(p);
    }
}

/// The report without its first line (timing and incremental-cache figures vary run to run).
fn body(s: &str) -> String {
    s.lines().skip(1).collect::<Vec<_>>().join("\n")
}

fn run(dir: &std::path::Path) {
    let mut e = Engine::new();
    e.open(&dir.join("StickHub.kicad_pcb")).unwrap();
    let reg = commands::registry();
    let drc = |e: &mut Engine| reg.invoke(e, "check.drc", Params::new());

    let fresh = drc(&mut e);
    assert!(!fresh.is_error, "{}", fresh.text);
    assert!(!fresh.warning.as_deref().unwrap_or("").contains("zone.fill_stale"), "no stale-fill warning on a fresh board: {:?}", fresh.warning);
    assert_eq!(body(&fresh.text), body(&e.drc(None, 30).unwrap()), "the reply text is the engine report, unchanged");

    // A track across the middle of a zone marks that zone's fill stale.
    let z = e.board().unwrap().zones.iter().find(|z| z.keepout.is_none()).unwrap().clone();
    let mut r = Rect::EMPTY;
    for p in z.outline.iter().flatten() {
        r.add_point(*p);
    }
    let c = r.center();
    let (a, b) = (ticad_model::Point { x: c.x - 1_000_000, y: c.y }, ticad_model::Point { x: c.x + 1_000_000, y: c.y });
    let track = Track { geom: TrackGeom::Segment { a, b }, width: 250_000, layer: LayerId::F_CU, net: ticad_model::NetId(0), locked: false, uuid: String::new() };
    e.s_mut().unwrap().apply(vec![Op::AddTrack(track)]).unwrap();

    let reply = drc(&mut e);
    assert!(!reply.is_error, "{}", reply.text);
    let warned = reply.warning.clone().expect("a warning once a zone is stale");
    assert!(warned.starts_with("warning: ") && warned.contains("zone.fill_stale"), "{warned}");
    assert!(!reply.text.starts_with("warning:"), "the report text stays frozen: {}", reply.text);
    assert_eq!(body(&reply.text), body(&e.drc(None, 30).unwrap()), "the reply text is the engine report, unchanged");
    e.fill_stale_zones().unwrap();
    let after = drc(&mut e);
    assert!(!after.warning.as_deref().unwrap_or("").contains("zone.fill_stale"), "no stale-fill warning once the fills are refilled: {:?}", after.warning);

    // Make the zone stale again and pass refill=true on check.drc: zones are refilled first and no warning is emitted.
    let track2 = Track {
        geom: TrackGeom::Segment {
            a: ticad_model::Point { x: c.x - 1_000_000, y: c.y + 500_000 },
            b: ticad_model::Point { x: c.x + 1_000_000, y: c.y + 500_000 },
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: ticad_model::NetId(0),
        locked: false,
        uuid: String::new(),
    };
    e.s_mut().unwrap().apply(vec![Op::AddTrack(track2)]).unwrap();
    let refilled = reg.invoke(
        &mut e,
        "check.drc",
        Params::new().with("refill", ticad_engine::command::Value::Bool(true)),
    );
    assert!(!refilled.is_error, "{}", refilled.text);
    assert!(
        !refilled.warning.as_deref().unwrap_or("").contains("zone.fill_stale"),
        "check.drc refill=true must refill stale zones before DRC: {:?}",
        refilled.warning
    );
}
