//! Acceptance and unit tests for `ticad_engine::free_via` (T2.489, REQ_RTE_114).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_drc::{run_board, DrcOptions, Severity};
use ticad_engine::free_via::{place_free_via, FreeViaOptions};
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::integrity::check_integrity;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_free_via_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_board(tag: &str, layers: usize) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        layers,
        &[],
        Some(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
            r: 0.0,
        }),
    )
    .unwrap();
    // Anchor footprints far from the test area to declare GND, PWR, and SIG nets.
    add_pad_footprint(&mut e, "ANCHOR_GND", Point::new(mm_f64(5.0), mm_f64(5.0)), "GND");
    add_pad_footprint(&mut e, "ANCHOR_PWR", Point::new(mm_f64(5.0), mm_f64(15.0)), "PWR");
    add_pad_footprint(&mut e, "ANCHOR_SIG", Point::new(mm_f64(5.0), mm_f64(95.0)), "SIG");
    (dir, e)
}

fn net_id(e: &Engine, name: &str) -> NetId {
    e.board().unwrap().net(name).unwrap()
}

fn add_pad_footprint(e: &mut Engine, reference: &str, pos: Point, net_name: &str) {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        pos,
        angle: 0.0,
        size: (mm_f64(2.0), mm_f64(2.0)),
        shape: PadShape::Rect,
        drill: None,
        layers: {
            let mut s = LayerSet::single(LayerId::F_CU);
            s.insert(LayerId::F_MASK);
            s.insert(LayerId::F_PASTE);
            s
        },
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: new_uuid(),
    };
    let fp = Footprint {
        lib_id: "Test:Pad".into(),
        reference: reference.into(),
        value: "PAD".into(),
        pos: Point::ZERO,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: new_uuid(),
    };
    e.apply(vec![
        Op::Add(Item::Footprint(fp)),
        Op::SetPadNet {
            reference: reference.into(),
            pad: "1".into(),
            net: net_name.into(),
        },
    ])
    .unwrap();
}

// req: REQ_RTE_114
#[test]
fn req_rte_114_free_via_takes_net_of_zone_it_is_placed_in() {
    let (_dir, mut e) = new_board("takes_zone_net", 2);
    let gnd = net_id(&e, "GND");
    let pwr = net_id(&e, "PWR");

    // Low-priority GND zone covering [20,20]..[80,80] on F.Cu
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect {
            x0: 20.0,
            y0: 20.0,
            x1: 80.0,
            y1: 80.0,
            r: 0.0,
        }),
        &ZoneSettings {
            priority: Some(1),
            ..Default::default()
        },
    )
    .unwrap();

    // Higher-priority PWR zone covering [40,40]..[60,60] on B.Cu
    e.add_zone(
        Some("PWR"),
        &["B.Cu".into()],
        Some(Outline::Rect {
            x0: 40.0,
            y0: 40.0,
            x1: 60.0,
            y1: 60.0,
            r: 0.0,
        }),
        &ZoneSettings {
            priority: Some(5),
            ..Default::default()
        },
    )
    .unwrap();

    let snap = e.snapshot().unwrap();

    // Place a through-via inside only the GND zone (30, 30) with no net given -> takes GND.
    let res_gnd = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(30.0), mm_f64(30.0)),
            layers: None,
            net: None,
        },
    )
    .unwrap();
    assert_eq!(res_gnd.net, gnd);
    assert_eq!(res_gnd.via.net, gnd);

    // Place a through-via inside both GND (pri 1) and PWR (pri 5) at (50, 50) -> takes PWR.
    let res_pwr = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
            layers: None,
            net: None,
        },
    )
    .unwrap();
    assert_eq!(res_pwr.net, pwr);
    assert_eq!(res_pwr.via.net, pwr);

    e.apply(res_gnd.ops).unwrap();
    e.apply(res_pwr.ops).unwrap();

    let b = e.board().unwrap();
    assert!(check_integrity(b).is_empty());
    let errors: Vec<_> = run_board(b, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.severity == Severity::Error && v.kind != "unconnected_items")
        .collect();
    assert!(errors.is_empty(), "unexpected DRC errors: {errors:?}");
}

#[test]
fn via_outside_any_zone_has_no_net() {
    let (_dir, mut e) = new_board("outside_zone", 2);

    // Zone covering [20,20]..[40,40]
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect {
            x0: 20.0,
            y0: 20.0,
            x1: 40.0,
            y1: 40.0,
            r: 0.0,
        }),
        &ZoneSettings::default(),
    )
    .unwrap();

    let snap = e.snapshot().unwrap();
    let res = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(70.0), mm_f64(70.0)),
            layers: None,
            net: None,
        },
    )
    .unwrap();
    assert_eq!(res.net, NetId::NONE);
    assert_eq!(res.via.net, NetId::NONE);
    e.apply(res.ops).unwrap();
    assert!(check_integrity(e.board().unwrap()).is_empty());
}

#[test]
fn free_via_ignores_zone_on_other_layers_and_respects_explicit_net() {
    let (_dir, mut e) = new_board("layers_and_explicit", 4);
    let gnd = net_id(&e, "GND");
    let sig = net_id(&e, "SIG");

    // Zone on B.Cu only
    e.add_zone(
        Some("GND"),
        &["B.Cu".into()],
        Some(Outline::Rect {
            x0: 20.0,
            y0: 20.0,
            x1: 80.0,
            y1: 80.0,
            r: 0.0,
        }),
        &ZoneSettings::default(),
    )
    .unwrap();

    let snap = e.snapshot().unwrap();
    let f_cu = snap.board.layer_by_name("F.Cu").unwrap();
    let in1_cu = snap.board.layer_by_name("In1.Cu").unwrap();

    // Blind/buried via on F.Cu..In1.Cu does not touch B.Cu, so it gets no net.
    let res_blind = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
            layers: Some((f_cu, in1_cu)),
            net: None,
        },
    )
    .unwrap();
    assert_eq!(res_blind.net, NetId::NONE);

    // Explicit net overrides the zone net even when inside the B.Cu zone on a through-via.
    let res_explicit = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
            layers: None,
            net: Some(sig),
        },
    )
    .unwrap();
    assert_eq!(res_explicit.net, sig);
    assert_ne!(res_explicit.net, gnd);
}

#[test]
fn free_via_touching_foreign_copper_is_refused_by_step_check() {
    let (_dir, mut e) = new_board("foreign_copper", 2);
    let gnd = net_id(&e, "GND");
    let sig = net_id(&e, "SIG");

    // GND zone covering [30, 30]..[70, 70] on B.Cu
    e.add_zone(
        Some("GND"),
        &["B.Cu".into()],
        Some(Outline::Rect {
            x0: 30.0,
            y0: 30.0,
            x1: 70.0,
            y1: 70.0,
            r: 0.0,
        }),
        &ZoneSettings::default(),
    )
    .unwrap();

    // Confirm that the same position with no foreign copper resolves to GND.
    let clean_snap = e.snapshot().unwrap();
    let clean_res = place_free_via(
        &clean_snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
            layers: None,
            net: None,
        },
    )
    .unwrap();
    assert_eq!(clean_res.net, gnd);
    assert_eq!(clean_res.via.net, gnd);

    // SIG track across (40, 50) -> (60, 50) on F.Cu
    let track = Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm_f64(40.0), mm_f64(50.0)),
            b: Point::new(mm_f64(60.0), mm_f64(50.0)),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: sig,
        locked: false,
        uuid: new_uuid(),
    };
    e.apply(vec![Op::AddTrack(track)]).unwrap();

    let snap = e.snapshot().unwrap();
    // Placing a free via at (50, 50) resolves net=GND from the zone, then collides with the SIG track.
    let err = place_free_via(
        &snap,
        &FreeViaOptions {
            pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
            layers: None,
            net: None,
        },
    )
    .unwrap_err();
    assert!(
        err.0.contains("blocked"),
        "expected step-check 'blocked' error, got: {}",
        err.0
    );
    assert!(
        err.0.contains("track") && err.0.contains("SIG"),
        "expected blocking item to name the SIG track, got: {}",
        err.0
    );
}
