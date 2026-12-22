//! Acceptance and unit tests for `ticad_engine::via_array` (T2.493, REQ_RTE_120).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_drc::{run_board, DrcOptions, Severity};
use ticad_engine::via_array::{place_via_array, ViaArrayOptions, ViaArrayShape};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    DrillInfo, NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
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
            "ticad_via_array_{}_{}_{}",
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

fn new_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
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
    // Add two dummy anchor footprints far from the test area to declare GND and SIG nets.
    add_pad_footprint(&mut e, "ANCHOR_GND", Point::new(mm_f64(5.0), mm_f64(5.0)), "GND");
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
        pos,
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
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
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

fn assert_drc_no_errors(e: &Engine) {
    let b = e.board().unwrap();
    let errs: Vec<_> = run_board(b, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.severity == Severity::Error && v.kind != "unconnected_items")
        .collect();
    assert!(errs.is_empty(), "unexpected DRC errors: {errs:#?}");
}

// req: REQ_RTE_120
#[test]
fn req_rte_120_rectangular_and_circular_via_arrays_placed_in_one_operation() {
    let (_dir, mut e) = new_board("rect_polar");
    let gnd = net_id(&e, "GND");

    // 1. Rectangular 2x3 array (6 vias) in one commit
    let before_rect = e.s().unwrap().to_kicad_string();
    let snap = e.snapshot().unwrap();
    let rect_res = place_via_array(
        &snap,
        &ViaArrayOptions {
            shape: ViaArrayShape::Rect {
                rows: 2,
                cols: 3,
                dx: mm_f64(2.0),
                dy: mm_f64(2.0),
            },
            origin: Point::new(mm_f64(20.0), mm_f64(20.0)),
            net: gnd,
            layers: None,
            style: None,
            strict: false,
        },
    )
    .unwrap();
    assert_eq!(rect_res.placed, 6);
    assert_eq!(rect_res.skipped, 0);
    assert_eq!(rect_res.ops.len(), 6);

    e.apply(rect_res.ops).unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 6);
    assert!(check_integrity(e.board().unwrap()).is_empty());
    assert_drc_no_errors(&e);

    // One undo step removes all 6 vias
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 0);
    assert_eq!(e.s().unwrap().to_kicad_string(), before_rect);

    // Redo restores all 6 vias
    e.redo().unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 6);

    // 2. Circular (polar) array of 8 vias at radius 5 mm, start 45 deg, in one commit
    let before_polar = e.s().unwrap().to_kicad_string();
    let snap2 = e.snapshot().unwrap();
    let polar_res = place_via_array(
        &snap2,
        &ViaArrayOptions {
            shape: ViaArrayShape::Polar {
                count: 8,
                radius: mm_f64(5.0),
                start_deg: 45.0,
            },
            origin: Point::new(mm_f64(60.0), mm_f64(60.0)),
            net: gnd,
            layers: None,
            style: Some((mm_f64(0.6), mm_f64(0.3))),
            strict: false,
        },
    )
    .unwrap();
    assert_eq!(polar_res.placed, 8);
    assert_eq!(polar_res.skipped, 0);

    e.apply(polar_res.ops).unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 14);
    assert!(check_integrity(e.board().unwrap()).is_empty());
    assert_drc_no_errors(&e);

    // Verify polar geometry: first via at 45 deg from (60, 60) with radius 5 mm
    let polar_vias: Vec<&Via> = e.board().unwrap().vias.iter().skip(6).collect();
    let expected_x =
        mm_f64(60.0) + (mm_f64(5.0) as f64 * 45.0_f64.to_radians().cos()).round() as i64;
    let expected_y =
        mm_f64(60.0) + (mm_f64(5.0) as f64 * 45.0_f64.to_radians().sin()).round() as i64;
    assert_eq!(polar_vias[0].pos, Point::new(expected_x, expected_y));
    assert_eq!(polar_vias[0].size, mm_f64(0.6));
    assert_eq!(polar_vias[0].drill, mm_f64(0.3));

    // One undo step removes all 8 polar vias
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 6);
    assert_eq!(e.s().unwrap().to_kicad_string(), before_polar);
}

#[test]
fn rejected_positions_reported() {
    let (_dir, mut e) = new_board("rejected");
    let gnd = net_id(&e, "GND");
    let sig = net_id(&e, "SIG");

    // Place a SIG pad right at (22, 20) and a SIG track along y=22 so some positions in a 2x3
    // array starting at (20, 20) with dx=2, dy=2 collide with SIG copper.
    add_pad_footprint(&mut e, "U1", Point::new(mm_f64(22.0), mm_f64(20.0)), "SIG");
    e.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm_f64(19.0), mm_f64(22.0)),
            b: Point::new(mm_f64(25.0), mm_f64(22.0)),
        },
        width: mm_f64(0.5),
        layer: LayerId::F_CU,
        net: sig,
        locked: false,
        uuid: new_uuid(),
    })])
    .unwrap();

    // Non-strict: colliding positions are skipped and reported; valid positions are placed.
    let snap = e.snapshot().unwrap();
    let opts = ViaArrayOptions {
        shape: ViaArrayShape::Rect {
            rows: 2,
            cols: 3,
            dx: mm_f64(2.0),
            dy: mm_f64(2.0),
        },
        origin: Point::new(mm_f64(20.0), mm_f64(20.0)),
        net: gnd,
        layers: None,
        style: Some((mm_f64(0.6), mm_f64(0.3))),
        strict: false,
    };
    let res = place_via_array(&snap, &opts).unwrap();
    // Row 0: (20,20) ok, (22,20) hits U1.1 pad, (24,20) ok
    // Row 1: (20,22), (22,22), (24,22) all hit the SIG track at y=22
    assert_eq!(res.placed, 2);
    assert_eq!(res.skipped, 4);
    assert_eq!(res.rejected.len(), 4);
    for rej in &res.rejected {
        assert!(!rej.reason.is_empty(), "rejected position must include reason");
    }

    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 2);
    assert_drc_no_errors(&e);

    // Strict mode: any rejected position refuses the whole array.
    let snap2 = e.snapshot().unwrap();
    let strict_opts = ViaArrayOptions {
        strict: true,
        ..opts
    };
    let err = place_via_array(&snap2, &strict_opts).unwrap_err();
    assert!(
        err.0.contains("strict") || err.0.contains("rejected"),
        "unexpected strict error: {}",
        err.0
    );
}

#[test]
fn self_collision_within_dense_array_is_rejected() {
    let (_dir, mut e) = new_board("dense");
    let gnd = net_id(&e, "GND");
    // Place an existing via at (50, 50)
    e.apply(vec![Op::AddVia(Via {
        pos: Point::new(mm_f64(50.0), mm_f64(50.0)),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: gnd,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: new_uuid(),
        drill_info: DrillInfo::default(),
    })])
    .unwrap();

    // A 1x3 array with dx=0.1mm at (50,50) — first collides with existing via, and any two
    // adjacent positions 0.1mm apart would violate hole-to-hole clearance with each other.
    let snap = e.snapshot().unwrap();
    let res = place_via_array(
        &snap,
        &ViaArrayOptions {
            shape: ViaArrayShape::Rect {
                rows: 1,
                cols: 3,
                dx: mm_f64(0.1),
                dy: mm_f64(0.0),
            },
            origin: Point::new(mm_f64(50.0), mm_f64(50.0)),
            net: gnd,
            layers: None,
            style: Some((mm_f64(0.8), mm_f64(0.4))),
            strict: false,
        },
    )
    .unwrap();
    assert_eq!(res.placed, 0);
    assert_eq!(res.skipped, 3);
    assert_eq!(res.rejected.len(), 3);
    e.apply(res.ops).unwrap();
    assert_drc_no_errors(&e);

    // Dense 1x3 array in open space: first via is placed, next two are rejected for
    // hole-to-hole clearance against the first via in the same array.
    let snap2 = e.snapshot().unwrap();
    let res2 = place_via_array(
        &snap2,
        &ViaArrayOptions {
            shape: ViaArrayShape::Rect {
                rows: 1,
                cols: 3,
                dx: mm_f64(0.1),
                dy: mm_f64(0.0),
            },
            origin: Point::new(mm_f64(70.0), mm_f64(70.0)),
            net: gnd,
            layers: None,
            style: Some((mm_f64(0.8), mm_f64(0.4))),
            strict: false,
        },
    )
    .unwrap();
    assert_eq!(res2.placed, 1);
    assert_eq!(res2.skipped, 2);
    assert_eq!(res2.rejected.len(), 2);
    e.apply(res2.ops).unwrap();
    assert_drc_no_errors(&e);
}

#[test]
fn no_net_via_array_checks_copper_clearance_between_accepted_vias() {
    let (_dir, mut e) = new_board("no_net_clearance");
    let snap = e.snapshot().unwrap();
    let opts = ViaArrayOptions {
        shape: ViaArrayShape::Rect {
            rows: 2,
            cols: 2,
            dx: mm_f64(0.7),
            dy: mm_f64(0.7),
        },
        origin: Point::new(mm_f64(50.0), mm_f64(50.0)),
        net: NetId::NONE,
        layers: None,
        style: Some((mm_f64(0.6), mm_f64(0.3))),
        strict: false,
    };

    // 0.7 mm pitch with 0.6 mm pad gives 0.4 mm hole-to-hole gap (passes hole check)
    // but only 0.1 mm copper gap (< 0.2 mm default min_clearance).
    // (50.0, 50.0) accepted; (50.7, 50.0) & (50.0, 50.7) rejected; (50.7, 50.7) accepted (~0.39 mm gap).
    let res = place_via_array(&snap, &opts).unwrap();
    assert_eq!(res.placed, 2);
    assert_eq!(res.skipped, 2);
    assert_eq!(res.rejected.len(), 2);
    for rej in &res.rejected {
        assert!(
            rej.reason.contains("clearance"),
            "expected clearance reason, got: {}",
            rej.reason
        );
    }

    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().vias.len(), 2);
    assert_drc_no_errors(&e);

    // Strict mode refuses the no-net array when any position violates copper clearance.
    let err = place_via_array(
        &snap,
        &ViaArrayOptions {
            strict: true,
            ..opts
        },
    )
    .unwrap_err();
    assert!(
        err.0.contains("clearance"),
        "unexpected strict error: {}",
        err.0
    );
}
