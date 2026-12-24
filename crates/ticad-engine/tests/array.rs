//! Acceptance and unit tests for `ticad_engine::array` (T2.441, REQ_BRD_162, REQ_BRD_163,
//! REQ_BRD_164).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_engine::array::{
    rectangular_array, ArrayMode, NumberingOptions, NumberingScheme, RectArrayOptions,
};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    DrillInfo, NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::group::Group;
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
            "ticad_array_{}_{}_{}",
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
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 150.0, y1: 150.0, r: 0.0 }),
    )
    .unwrap();
    (dir, e)
}

fn make_resistor(reference: &str, x_mm: f64, y_mm: f64) -> Footprint {
    let pos = Point::new(mm_f64(x_mm), mm_f64(y_mm));
    let pad = |num: &str, dx_mm: f64| Pad {
        number: num.into(),
        kind: PadKind::Smd,
        pos: Point::new(pos.x + mm_f64(dx_mm), pos.y),
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(1.2)),
        shape: PadShape::Rect,
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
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
    Footprint {
        lib_id: "Resistor_SMD:R_0805".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", -1.0), pad("2", 1.0)],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount: MountType::Smd, ..Attrs::default() },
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
    }
}

fn make_via(x_mm: f64, y_mm: f64) -> Via {
    Via {
        pos: Point::new(mm_f64(x_mm), mm_f64(y_mm)),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: new_uuid(),
        drill_info: DrillInfo::default(),
    }
}

fn make_track(x0_mm: f64, y0_mm: f64, x1_mm: f64, y1_mm: f64) -> Track {
    Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm_f64(x0_mm), mm_f64(y0_mm)),
            b: Point::new(mm_f64(x1_mm), mm_f64(y1_mm)),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: new_uuid(),
    }
}

// req: REQ_BRD_162
#[test]
fn req_brd_162_rectangular_array_duplicated_with_counts_spacing_stagger_and_offsets() {
    let (_dir, mut e) = new_board("dup");
    let r1 = make_resistor("R1", 10.0, 10.0);
    let r1_uuid = r1.uuid.clone();
    let v1 = make_via(10.0, 12.0);
    let v1_uuid = v1.uuid.clone();
    let t1 = make_track(9.0, 10.0, 11.0, 10.0);
    let t1_uuid = t1.uuid.clone();
    e.apply(vec![
        Op::Add(Item::Footprint(r1)),
        Op::Add(Item::Via(v1)),
        Op::Add(Item::Track(t1)),
    ])
    .unwrap();

    // 3 rows x 2 cols, dx=10 mm, dy=8 mm, stagger=2 with offset=(2.5, 0) mm.
    let opts = RectArrayOptions {
        rows: 3,
        cols: 2,
        dx: mm_f64(10.0),
        dy: mm_f64(8.0),
        stagger: 2,
        offset: Point::new(mm_f64(2.5), 0),
        mode: ArrayMode::Duplicate,
        numbering: NumberingOptions {
            scheme: NumberingScheme::Continue,
            start: None,
            step: 1,
            skip_letters: String::new(),
            renumber_pads: false,
        },
    };
    let snap = e.snapshot().unwrap();
    let ops = rectangular_array(&snap, &[r1_uuid, v1_uuid, t1_uuid], &opts).unwrap();
    assert!(!ops.is_empty());
    // Applied as a single commit (one undo step).
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), 6);
    assert_eq!(b.vias.len(), 6);
    assert_eq!(b.tracks.len(), 6);

    let mut positions: Vec<(i64, i64)> = b.footprints.iter().map(|f| (f.pos.x, f.pos.y)).collect();
    positions.sort();
    let mut expected = vec![
        (mm_f64(10.0), mm_f64(10.0)), // (0, 0)
        (mm_f64(20.0), mm_f64(10.0)), // (0, 1)
        (mm_f64(12.5), mm_f64(18.0)), // (1, 0) staggered by +2.5 in X
        (mm_f64(22.5), mm_f64(18.0)), // (1, 1) staggered by +2.5 in X
        (mm_f64(10.0), mm_f64(26.0)), // (2, 0)
        (mm_f64(20.0), mm_f64(26.0)), // (2, 1)
    ];
    expected.sort();
    assert_eq!(positions, expected);
    assert!(check_integrity(b).is_empty());

    // Single undo restores the original 1 footprint, 1 via, 1 track.
    e.undo().unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), 1);
    assert_eq!(b.vias.len(), 1);
    assert_eq!(b.tracks.len(), 1);

    // Test non-zero base offset without stagger (stagger=0, offset=(20, 5)).
    let opts_offset = RectArrayOptions {
        rows: 2,
        cols: 2,
        dx: mm_f64(5.0),
        dy: mm_f64(5.0),
        stagger: 0,
        offset: Point::new(mm_f64(20.0), mm_f64(5.0)),
        mode: ArrayMode::Duplicate,
        numbering: NumberingOptions::default(),
    };
    let snap = e.snapshot().unwrap();
    let r1_uuid = snap.board.footprints[0].uuid.clone();
    let ops = rectangular_array(&snap, &[r1_uuid], &opts_offset).unwrap();
    e.apply(ops).unwrap();
    let b = e.board().unwrap();
    // 1 original + 4 copies at offset (20, 5)
    assert_eq!(b.footprints.len(), 5);
    assert!(b.footprints.iter().any(|f| f.pos == Point::new(mm_f64(30.0), mm_f64(15.0))));
    assert!(b.footprints.iter().any(|f| f.pos == Point::new(mm_f64(35.0), mm_f64(20.0))));
}

// req: REQ_BRD_163
#[test]
fn req_brd_163_selection_arranged_into_rectangular_array() {
    let (_dir, mut e) = new_board("arrange");
    let r1 = make_resistor("R1", 10.0, 10.0);
    let r2 = make_resistor("R2", 42.0, 7.0);
    let r3 = make_resistor("R3", 19.0, 55.0);
    let r4 = make_resistor("R4", 81.0, 33.0);
    let uuids = vec![
        r1.uuid.clone(),
        r2.uuid.clone(),
        r3.uuid.clone(),
        r4.uuid.clone(),
    ];
    e.apply(vec![
        Op::Add(Item::Footprint(r1)),
        Op::Add(Item::Footprint(r2)),
        Op::Add(Item::Footprint(r3)),
        Op::Add(Item::Footprint(r4)),
    ])
    .unwrap();

    let opts = RectArrayOptions {
        rows: 2,
        cols: 2,
        dx: mm_f64(10.0),
        dy: mm_f64(12.0),
        stagger: 2,
        offset: Point::new(mm_f64(3.0), 0),
        mode: ArrayMode::Arrange,
        numbering: NumberingOptions {
            scheme: NumberingScheme::None,
            start: None,
            step: 1,
            skip_letters: String::new(),
            renumber_pads: false,
        },
    };
    let snap = e.snapshot().unwrap();
    let ops = rectangular_array(&snap, &uuids, &opts).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.footprints.len(), 4);
    let pos_of = |r: &str| b.footprints.iter().find(|f| f.reference == r).unwrap().pos;
    assert_eq!(pos_of("R1"), Point::new(mm_f64(10.0), mm_f64(10.0)));
    assert_eq!(pos_of("R2"), Point::new(mm_f64(20.0), mm_f64(10.0)));
    assert_eq!(pos_of("R3"), Point::new(mm_f64(13.0), mm_f64(22.0)));
    assert_eq!(pos_of("R4"), Point::new(mm_f64(23.0), mm_f64(22.0)));
    assert!(check_integrity(b).is_empty());

    // Single undo restores original scattered positions.
    e.undo().unwrap();
    let b = e.board().unwrap();
    let pos_of = |r: &str| b.footprints.iter().find(|f| f.reference == r).unwrap().pos;
    assert_eq!(pos_of("R2"), Point::new(mm_f64(42.0), mm_f64(7.0)));
    assert_eq!(pos_of("R4"), Point::new(mm_f64(81.0), mm_f64(33.0)));

    // Selected groups are arranged as single items, keeping each group's internal layout.
    let (_dir_g, mut eg) = new_board("arrange_groups");
    let g1_fp = make_resistor("R10", 10.0, 10.0);
    let g1_tr = make_track(9.0, 10.0, 11.0, 10.0);
    let g1 = Group {
        name: "ch1".into(),
        uuid: new_uuid(),
        members: vec![g1_fp.uuid.clone(), g1_tr.uuid.clone()],
    };
    let g1_uuid = g1.uuid.clone();

    let g2_fp = make_resistor("R20", 40.0, 25.0);
    let g2_tr = make_track(39.0, 25.0, 41.0, 25.0);
    let g2 = Group {
        name: "ch2".into(),
        uuid: new_uuid(),
        members: vec![g2_fp.uuid.clone(), g2_tr.uuid.clone()],
    };
    let g2_uuid = g2.uuid.clone();
    let g2_tr_uuid = g2_tr.uuid.clone();

    eg.apply(vec![
        Op::Add(Item::Footprint(g1_fp)),
        Op::Add(Item::Track(g1_tr)),
        Op::Add(Item::Group(g1)),
        Op::Add(Item::Footprint(g2_fp)),
        Op::Add(Item::Track(g2_tr)),
        Op::Add(Item::Group(g2)),
    ])
    .unwrap();

    let g_opts = RectArrayOptions {
        rows: 1,
        cols: 2,
        dx: mm_f64(10.0),
        dy: 0,
        stagger: 0,
        offset: Point::ZERO,
        mode: ArrayMode::Arrange,
        numbering: NumberingOptions {
            scheme: NumberingScheme::None,
            start: None,
            step: 1,
            skip_letters: String::new(),
            renumber_pads: false,
        },
    };
    let snap = eg.snapshot().unwrap();
    let ops = rectangular_array(&snap, &[g1_uuid, g2_uuid], &g_opts).unwrap();
    eg.apply(ops).unwrap();

    let b = eg.board().unwrap();
    let r10 = b.footprints.iter().find(|f| f.reference == "R10").unwrap();
    let r20 = b.footprints.iter().find(|f| f.reference == "R20").unwrap();
    assert_eq!(r10.pos, Point::new(mm_f64(10.0), mm_f64(10.0)));
    assert_eq!(r20.pos, Point::new(mm_f64(20.0), mm_f64(10.0)));
    let tr2 = b.tracks.iter().find(|t| t.uuid == g2_tr_uuid).unwrap();
    assert_eq!(
        tr2.geom,
        TrackGeom::Segment {
            a: Point::new(mm_f64(19.0), mm_f64(10.0)),
            b: Point::new(mm_f64(21.0), mm_f64(10.0)),
        }
    );
    assert!(check_integrity(b).is_empty());

    eg.undo().unwrap();
    let b = eg.board().unwrap();
    let r20 = b.footprints.iter().find(|f| f.reference == "R20").unwrap();
    assert_eq!(r20.pos, Point::new(mm_f64(40.0), mm_f64(25.0)));
}

// req: REQ_BRD_164
#[test]
fn req_brd_164_copies_renumbered_by_each_scheme() {
    // 1. Continue scheme with start=10, step=2, renumber_pads=true.
    {
        let (_dir, mut e) = new_board("scheme_continue");
        let r1 = make_resistor("R1", 10.0, 10.0);
        let uuid = r1.uuid.clone();
        e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();
        let opts = RectArrayOptions {
            rows: 2,
            cols: 2,
            dx: mm_f64(5.0),
            dy: mm_f64(5.0),
            stagger: 0,
            offset: Point::ZERO,
            mode: ArrayMode::Duplicate,
            numbering: NumberingOptions {
                scheme: NumberingScheme::Continue,
                start: Some(10),
                step: 2,
                skip_letters: String::new(),
                renumber_pads: true,
            },
        };
        let snap = e.snapshot().unwrap();
        let ops = rectangular_array(&snap, &[uuid], &opts).unwrap();
        e.apply(ops).unwrap();
        let b = e.board().unwrap();
        let refs: Vec<&str> = b.footprints.iter().map(|f| f.reference.as_str()).collect();
        assert_eq!(refs, vec!["R1", "R10", "R12", "R14"]);
        assert_eq!(
            b.footprints[1].pads.iter().map(|p| p.number.as_str()).collect::<Vec<_>>(),
            vec!["10", "12"]
        );
    }

    // 2. ByRow and ByColumn schemes on a 2x2 grid.
    {
        let (_dir, mut e) = new_board("scheme_row_col");
        let r1 = make_resistor("R1", 10.0, 10.0);
        let uuid = r1.uuid.clone();
        e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();
        let opts = RectArrayOptions {
            rows: 2,
            cols: 2,
            dx: mm_f64(5.0),
            dy: mm_f64(5.0),
            stagger: 0,
            offset: Point::ZERO,
            mode: ArrayMode::Duplicate,
            numbering: NumberingOptions {
                scheme: NumberingScheme::ByColumn,
                start: Some(1),
                step: 1,
                skip_letters: String::new(),
                renumber_pads: false,
            },
        };
        let snap = e.snapshot().unwrap();
        let ops = rectangular_array(&snap, &[uuid], &opts).unwrap();
        e.apply(ops).unwrap();
        let b = e.board().unwrap();
        // Column-major on 2x2: (0,0)->R1 (orig), (1,0)->R2, (0,1)->R3, (1,1)->R4.
        let at = |x: f64, y: f64| -> &str {
            b.footprints
                .iter()
                .find(|f| f.pos == Point::new(mm_f64(x), mm_f64(y)))
                .unwrap()
                .reference
                .as_str()
        };
        assert_eq!(at(10.0, 10.0), "R1");
        assert_eq!(at(10.0, 15.0), "R2");
        assert_eq!(at(15.0, 10.0), "R3");
        assert_eq!(at(15.0, 15.0), "R4");
    }

    // 3. Alphanumeric scheme with custom skip_letters ("B").
    {
        let (_dir, mut e) = new_board("scheme_alpha");
        let u1 = make_resistor("U1", 10.0, 10.0);
        let uuid = u1.uuid.clone();
        e.apply(vec![Op::Add(Item::Footprint(u1))]).unwrap();
        let opts = RectArrayOptions {
            rows: 2,
            cols: 2,
            dx: mm_f64(5.0),
            dy: mm_f64(5.0),
            stagger: 0,
            offset: Point::ZERO,
            mode: ArrayMode::Duplicate,
            numbering: NumberingOptions {
                scheme: NumberingScheme::Alphanumeric,
                start: Some(1),
                step: 1,
                skip_letters: "B".into(),
                renumber_pads: true,
            },
        };
        let snap = e.snapshot().unwrap();
        let ops = rectangular_array(&snap, &[uuid], &opts).unwrap();
        e.apply(ops).unwrap();
        let b = e.board().unwrap();
        // Row 0 -> 'A', Row 1 -> 'C' (since 'B' is skipped).
        let at = |x: f64, y: f64| -> &Footprint {
            b.footprints
                .iter()
                .find(|f| f.pos == Point::new(mm_f64(x), mm_f64(y)))
                .unwrap()
        };
        assert_eq!(at(10.0, 10.0).reference, "U1");
        assert_eq!(at(15.0, 10.0).reference, "UA2");
        assert_eq!(at(10.0, 15.0).reference, "UC1");
        assert_eq!(at(15.0, 15.0).reference, "UC2");
        assert_eq!(at(10.0, 15.0).pads[0].number, "C1");
    }

    // 4. Multiple footprints sharing a prefix (R1, R2) get distinct slots per cell in ByRow.
    {
        let (_dir, mut e) = new_board("scheme_multi_prefix");
        let r1 = make_resistor("R1", 10.0, 10.0);
        let r2 = make_resistor("R2", 10.0, 12.0);
        let uuids = vec![r1.uuid.clone(), r2.uuid.clone()];
        e.apply(vec![
            Op::Add(Item::Footprint(r1)),
            Op::Add(Item::Footprint(r2)),
        ])
        .unwrap();
        let opts = RectArrayOptions {
            rows: 2,
            cols: 2,
            dx: mm_f64(10.0),
            dy: mm_f64(10.0),
            stagger: 0,
            offset: Point::ZERO,
            mode: ArrayMode::Duplicate,
            numbering: NumberingOptions {
                scheme: NumberingScheme::ByRow,
                start: Some(1),
                step: 1,
                skip_letters: String::new(),
                renumber_pads: false,
            },
        };
        let snap = e.snapshot().unwrap();
        let ops = rectangular_array(&snap, &uuids, &opts).unwrap();
        e.apply(ops).unwrap();
        let b = e.board().unwrap();
        let at = |x: f64, y: f64| -> &str {
            b.footprints
                .iter()
                .find(|f| f.pos == Point::new(mm_f64(x), mm_f64(y)))
                .unwrap()
                .reference
                .as_str()
        };
        assert_eq!(at(10.0, 10.0), "R1");
        assert_eq!(at(10.0, 12.0), "R2");
        assert_eq!(at(20.0, 10.0), "R3");
        assert_eq!(at(20.0, 12.0), "R4");
        assert_eq!(at(10.0, 20.0), "R5");
        assert_eq!(at(10.0, 22.0), "R6");
        assert_eq!(at(20.0, 20.0), "R7");
        assert_eq!(at(20.0, 22.0), "R8");
    }
}

#[test]
fn array_rejects_excessive_grid_size() {
    let (_dir, mut e) = new_board("cap");
    let r1 = make_resistor("R1", 10.0, 10.0);
    let uuid = r1.uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(r1))]).unwrap();
    let opts = RectArrayOptions {
        rows: 100_000,
        cols: 100_000,
        dx: mm_f64(1.0),
        dy: mm_f64(1.0),
        stagger: 0,
        offset: Point::ZERO,
        mode: ArrayMode::Duplicate,
        numbering: NumberingOptions::default(),
    };
    let snap = e.snapshot().unwrap();
    let err = rectangular_array(&snap, &[uuid], &opts).unwrap_err();
    assert!(err.0.contains("exceeds maximum"));
}
