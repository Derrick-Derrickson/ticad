//! Acceptance and unit tests for `ticad_engine::clipboard_paste` (T2.435,
//! REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_engine::clipboard_paste::{paste, NetMode, PasteOptions, RefMode};
use ticad_engine::{clipboard, Engine, Outline};
use ticad_model::board::{
    DrillInfo, NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

fn corpus(name: &str) -> PathBuf {
    let rel = format!("corpus/boards/{name}/{name}.kicad_pcb");
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(&rel))
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("corpus board {name} not found"))
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_paste_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn copy_corpus(&self, name: &str) -> PathBuf {
        let dst = self.0.join(format!("{name}.kicad_pcb"));
        std::fs::copy(corpus(name), &dst).unwrap();
        dst
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(dir: &TempDir, name: &str) -> Engine {
    let mut e = Engine::new();
    e.new_board(
        &dir.0.join(format!("{name}.kicad_pcb")),
        2,
        &[],
        Some(Outline::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 100.0,
            y1: 80.0,
            r: 0.0,
        }),
    )
    .unwrap();
    e
}

fn make_footprint(reference: &str, x_mm: f64, y_mm: f64) -> Footprint {
    let pos = Point::new(mm_f64(x_mm), mm_f64(y_mm));
    Footprint {
        lib_id: "Device:R_0805".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![Pad {
            number: "1".to_owned(),
            kind: PadKind::Smd,
            pos,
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
        }],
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
        fields: vec![
            Field {
                name: "Reference".to_owned(),
                text: reference.to_owned(),
                layer: LayerId::F_SILKS,
                position: Point::new(mm_f64(0.0), mm_f64(-1.5)),
                size: (1_000_000, 1_000_000),
                style: FieldStyle::default(),
                visible: true,
            },
            Field {
                name: "Value".to_owned(),
                text: "10k".to_owned(),
                layer: LayerId::F_FAB,
                position: Point::new(mm_f64(0.0), mm_f64(1.5)),
                size: (1_000_000, 1_000_000),
                style: FieldStyle::default(),
                visible: false,
            },
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

fn add_track(e: &mut Engine, net: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> String {
    let uuid = new_uuid();
    e.apply(vec![Op::Add(Item::Track(Track {
        uuid: uuid.clone(),
        geom: TrackGeom::Segment {
            a: Point::new(mm_f64(x0), mm_f64(y0)),
            b: Point::new(mm_f64(x1), mm_f64(y1)),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
    }))])
    .unwrap();
    if !net.is_empty() {
        e.apply(vec![Op::SetNet {
            uuid: uuid.clone(),
            net: net.to_owned(),
        }])
        .unwrap();
    }
    uuid
}

fn add_via(e: &mut Engine, net: &str, x: f64, y: f64) -> String {
    let uuid = new_uuid();
    e.apply(vec![Op::Add(Item::Via(Via {
        pos: Point::new(mm_f64(x), mm_f64(y)),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        drill_info: DrillInfo::default(),
        uuid: uuid.clone(),
    }))])
    .unwrap();
    if !net.is_empty() {
        e.apply(vec![Op::SetNet {
            uuid: uuid.clone(),
            net: net.to_owned(),
        }])
        .unwrap();
    }
    uuid
}

// req: REQ_UI_166
#[test]
fn req_ui_166_copy_from_one_board_pastes_into_another() {
    let dir = TempDir::new("between_boards");
    let src_file = dir.copy_corpus("pic_programmer");
    let mut src_engine = Engine::new();
    src_engine.open(&src_file).unwrap();

    let src_snap = src_engine.snapshot().unwrap();
    let src_fp = src_snap
        .board
        .footprints
        .iter()
        .find(|f| !f.pads.is_empty())
        .unwrap();
    let src_tr = &src_snap.board.tracks[0];
    let src_via = &src_snap.board.vias[0];
    let clip_text = clipboard::copy(
        &src_snap,
        &[src_fp.uuid.clone(), src_tr.uuid.clone(), src_via.uuid.clone()],
    );

    let mut dst_engine = new_engine(&dir, "dst");
    let pasted = paste(
        &mut dst_engine,
        &clip_text,
        PasteOptions {
            at: None,
            refs: RefMode::Keep,
            nets: NetMode::Keep,
            original_location: true,
        },
    )
    .unwrap();
    assert_eq!(pasted, 3);

    let dst_b = dst_engine.board().unwrap();
    assert_eq!(dst_b.footprints.len(), 1);
    assert_eq!(dst_b.tracks.len(), 1);
    assert_eq!(dst_b.vias.len(), 1);
    assert_eq!(dst_b.footprints[0].reference, src_fp.reference);
    assert_ne!(dst_b.footprints[0].uuid, src_fp.uuid);
    assert_ne!(dst_b.tracks[0].uuid, src_tr.uuid);
    assert_ne!(dst_b.vias[0].uuid, src_via.uuid);
}

// req: REQ_UI_167
#[test]
fn req_ui_167_paste_keeps_or_resets_references_and_nets() {
    let dir = TempDir::new("four_combos");

    // Source board has R1 with pad 1 on net "SIG_A", plus a track on "SIG_A".
    let mut src = new_engine(&dir, "src");
    let fp = make_footprint("R1", 10.0, 10.0);
    let fp_uuid = fp.uuid.clone();
    src.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    src.apply(vec![Op::SetPadNet {
        reference: "R1".to_owned(),
        pad: "1".to_owned(),
        net: "SIG_A".to_owned(),
    }])
    .unwrap();
    let tr_uuid = add_track(&mut src, "SIG_A", 10.0, 10.0, 20.0, 10.0);
    let clip = clipboard::copy(&src.snapshot().unwrap(), &[fp_uuid, tr_uuid]);

    let combos = [
        (RefMode::Keep, NetMode::Keep, "R1", "SIG_A"),
        (RefMode::Keep, NetMode::Reset, "R1", ""),
        (RefMode::Reset, NetMode::Keep, "R2", "SIG_A"),
        (RefMode::Reset, NetMode::Reset, "R2", ""),
    ];

    for (idx, (refs, nets, exp_ref, exp_net)) in combos.into_iter().enumerate() {
        let mut dst = new_engine(&dir, &format!("dst_{idx}"));
        // Pre-populate R1 on target so Reset must renumber to R2.
        let existing = make_footprint("R1", 50.0, 50.0);
        dst.apply(vec![Op::Add(Item::Footprint(existing))]).unwrap();

        let count = paste(
            &mut dst,
            &clip,
            PasteOptions {
                at: Some(Point::new(mm_f64(30.0), mm_f64(30.0))),
                refs,
                nets,
                original_location: false,
            },
        )
        .unwrap();
        assert_eq!(count, 2);

        let b = dst.board().unwrap();
        assert_eq!(b.footprints.len(), 2);
        let pasted_fp = &b.footprints[1];
        assert_eq!(pasted_fp.reference, exp_ref, "combo {idx} ref");
        assert_eq!(
            b.net_name(pasted_fp.pads[0].net),
            exp_net,
            "combo {idx} pad net"
        );
        assert_eq!(
            b.net_name(b.tracks[0].net),
            exp_net,
            "combo {idx} track net"
        );
    }
}

// req: REQ_BRD_112
#[test]
fn req_brd_112_paste_keeping_net_names() {
    let dir = TempDir::new("keep_nets");
    let mut src = new_engine(&dir, "src");
    let fp = make_footprint("U1", 10.0, 20.0);
    let fp_uuid = fp.uuid.clone();
    src.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    src.apply(vec![Op::SetPadNet {
        reference: "U1".to_owned(),
        pad: "1".to_owned(),
        net: "VCC_3V3".to_owned(),
    }])
    .unwrap();
    let tr_uuid = add_track(&mut src, "GND", 10.0, 20.0, 20.0, 20.0);
    let via_uuid = add_via(&mut src, "NEW_NET_42", 20.0, 20.0);
    let clip = clipboard::copy(&src.snapshot().unwrap(), &[fp_uuid, tr_uuid, via_uuid]);

    // Target board initially has only "GND" and does NOT have "VCC_3V3" or "NEW_NET_42".
    let mut dst = new_engine(&dir, "dst");
    let _ = add_via(&mut dst, "GND", 5.0, 5.0);
    assert!(dst.board().unwrap().net("VCC_3V3").is_none());
    assert!(dst.board().unwrap().net("NEW_NET_42").is_none());

    paste(
        &mut dst,
        &clip,
        PasteOptions {
            at: None,
            refs: RefMode::Reset,
            nets: NetMode::Keep,
            original_location: true,
        },
    )
    .unwrap();

    let b = dst.board().unwrap();
    assert!(b.net("VCC_3V3").is_some(), "missing net VCC_3V3 must be created");
    assert!(b.net("NEW_NET_42").is_some(), "missing net NEW_NET_42 must be created");
    assert_eq!(b.net_name(b.footprints[0].pads[0].net), "VCC_3V3");
    assert_eq!(b.net_name(b.tracks[0].net), "GND");
    assert_eq!(b.net_name(b.vias[1].net), "NEW_NET_42");
}

// req: REQ_BRD_113
#[test]
fn req_brd_113_paste_at_original_location() {
    let dir = TempDir::new("orig_loc");
    let mut src = new_engine(&dir, "src");
    let fp = make_footprint("C1", 25.5, 42.25);
    let fp_uuid = fp.uuid.clone();
    src.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    let tr_uuid = add_track(&mut src, "", 25.5, 42.25, 35.5, 42.25);
    let clip = clipboard::copy(&src.snapshot().unwrap(), &[fp_uuid, tr_uuid]);

    let mut dst = new_engine(&dir, "dst");
    paste(
        &mut dst,
        &clip,
        PasteOptions {
            at: None,
            refs: RefMode::Keep,
            nets: NetMode::Reset,
            original_location: true,
        },
    )
    .unwrap();

    let b = dst.board().unwrap();
    assert_eq!(b.footprints[0].pos, Point::new(mm_f64(25.5), mm_f64(42.25)));
    assert_eq!(
        b.tracks[0].geom,
        TrackGeom::Segment {
            a: Point::new(mm_f64(25.5), mm_f64(42.25)),
            b: Point::new(mm_f64(35.5), mm_f64(42.25)),
        }
    );
}

#[test]
fn paste_at_target_point_moves_selection_center() {
    let dir = TempDir::new("at_point");
    let mut src = new_engine(&dir, "src");
    let tr_uuid = add_track(&mut src, "", 10.0, 10.0, 20.0, 10.0);
    let clip = clipboard::copy(&src.snapshot().unwrap(), &[tr_uuid]);

    let mut dst = new_engine(&dir, "dst");
    paste(
        &mut dst,
        &clip,
        PasteOptions {
            at: Some(Point::new(mm_f64(50.0), mm_f64(40.0))),
            refs: RefMode::Reset,
            nets: NetMode::Reset,
            original_location: false,
        },
    )
    .unwrap();

    let b = dst.board().unwrap();
    assert_eq!(
        b.tracks[0].geom,
        TrackGeom::Segment {
            a: Point::new(mm_f64(45.0), mm_f64(40.0)),
            b: Point::new(mm_f64(55.0), mm_f64(40.0)),
        }
    );
}

#[test]
fn paste_assigns_new_uuids_never_sharing_with_existing() {
    let dir = TempDir::new("uuids");
    let mut e = new_engine(&dir, "same");
    let fp = make_footprint("R1", 10.0, 10.0);
    let fp_uuid = fp.uuid.clone();
    let pad_uuid = fp.pads[0].uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    let tr_uuid = add_track(&mut e, "N1", 10.0, 10.0, 20.0, 10.0);
    let clip = clipboard::copy(&e.snapshot().unwrap(), &[fp_uuid.clone(), tr_uuid.clone()]);

    paste(
        &mut e,
        &clip,
        PasteOptions {
            at: Some(Point::new(mm_f64(40.0), mm_f64(40.0))),
            refs: RefMode::Reset,
            nets: NetMode::Keep,
            original_location: false,
        },
    )
    .unwrap();

    let b = e.board().unwrap();
    let mut seen = HashSet::new();
    for f in &b.footprints {
        assert!(seen.insert(f.uuid.clone()));
        for p in &f.pads {
            assert!(seen.insert(p.uuid.clone()));
        }
    }
    for t in &b.tracks {
        assert!(seen.insert(t.uuid.clone()));
    }
    assert!(seen.contains(&fp_uuid));
    assert!(seen.contains(&pad_uuid));
    assert!(seen.contains(&tr_uuid));
    assert_eq!(b.footprints.len(), 2);
    assert_eq!(b.tracks.len(), 2);
}

#[test]
fn paste_rejects_malformed_or_hostile_clipboard_text_without_panicking() {
    let dir = TempDir::new("malformed");
    let mut e = new_engine(&dir, "board");

    let bad_inputs = [
        "",
        "   \n\t  ",
        "not an sexpr at all",
        "(kicad_pcb (unclosed",
        "(not_a_board (version 20260206))",
        "(kicad_pcb (version 20260206))",
        "(kicad_pcb \"unclosed string",
        "(((",
        &"(".repeat(256),
    ];

    for bad in bad_inputs {
        let res = paste(&mut e, bad, PasteOptions::default());
        assert!(res.is_err(), "expected error for hostile/malformed input: {bad:?}");
    }
    // Board must remain completely untouched.
    let b = e.board().unwrap();
    assert!(b.footprints.is_empty());
    assert!(b.tracks.is_empty());
    assert!(b.vias.is_empty());
}

#[test]
fn paste_is_one_undo_step_and_undo_removes_new_nets() {
    let dir = TempDir::new("undo");
    let mut src = new_engine(&dir, "src");
    let fp = make_footprint("R1", 10.0, 10.0);
    let fp_uuid = fp.uuid.clone();
    src.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    src.apply(vec![Op::SetPadNet {
        reference: "R1".to_owned(),
        pad: "1".to_owned(),
        net: "BRAND_NEW_NET".to_owned(),
    }])
    .unwrap();
    let tr_uuid = add_track(&mut src, "BRAND_NEW_NET", 10.0, 10.0, 20.0, 10.0);
    let clip = clipboard::copy(&src.snapshot().unwrap(), &[fp_uuid, tr_uuid]);

    let mut dst = new_engine(&dir, "dst");
    let before_path = dir.0.join("before.kicad_pcb");
    let after_path = dir.0.join("after.kicad_pcb");
    dst.save(Some(&before_path)).unwrap();
    let before = std::fs::read_to_string(&before_path).unwrap();

    paste(
        &mut dst,
        &clip,
        PasteOptions {
            at: None,
            refs: RefMode::Keep,
            nets: NetMode::Keep,
            original_location: true,
        },
    )
    .unwrap();
    assert_eq!(dst.board().unwrap().footprints.len(), 1);
    assert_eq!(dst.board().unwrap().tracks.len(), 1);
    assert!(dst.board().unwrap().net("BRAND_NEW_NET").is_some());

    dst.undo().unwrap();
    dst.save(Some(&after_path)).unwrap();
    assert_eq!(std::fs::read_to_string(&after_path).unwrap(), before);
    assert!(dst.board().unwrap().net("BRAND_NEW_NET").is_none());
}
