//! Acceptance and unit tests for bulk property edit (`edit.set`, T2.432,
//! REQ_UI_157, REQ_UI_158).

use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::bulk_edit::{bulk_set, BulkSetOutcome};
use ticad_engine::Engine;
use ticad_model::board::{NetId, Track, TrackGeom};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::pad::MaskPaste;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_bulk_edit_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3433_3200_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], None).unwrap();
        e
    });
    (dir, e)
}

fn make_track(x0: f64, y0: f64, x1: f64, y1: f64, width_mm: f64) -> Track {
    Track {
        geom: TrackGeom::Segment {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        },
        width: mm_f64(width_mm),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
        locked: false,
    }
}

fn make_footprint(reference: &str, value: &str, x: f64, y: f64) -> Footprint {
    Footprint {
        lib_id: "Device:C_0805".into(),
        reference: reference.into(),
        value: value.into(),
        pos: Point::mm(x, y),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: Vec::new(),
        fields: Vec::new(),
        graphics: Vec::new(),
        overrides: FootprintOverrides::default(),
        heights: Heights::default(),
        embed_orientation: None,
        attrs: Attrs {
            mount: MountType::Smd,
            ..Default::default()
        },
        uuid: ticad_core::new_uuid(),
        zones: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        component_class: Vec::new(),
        sheet_path: String::new(),
        symbol_path: String::new(),
    }
}

fn apply_bulk(
    e: &mut Engine,
    selection: &[String],
    name: &str,
    value: &str,
) -> Result<BulkSetOutcome, String> {
    let snap = e.snapshot().map_err(|er| er.0)?;
    let outcome = bulk_set(&snap, selection, name, value, LengthUnit::Mm).map_err(|er| er.0)?;
    if !outcome.ops.is_empty() {
        e.apply(outcome.ops.clone()).map_err(|er| er.0)?;
    }
    Ok(outcome)
}

// req: REQ_UI_157
#[test]
fn req_ui_157_relative_expression_applied_per_item() {
    let (_dir, mut e) = new_engine("rel_expr");
    let t1 = make_track(0.0, 0.0, 10.0, 0.0, 0.15);
    let t2 = make_track(0.0, 2.0, 10.0, 2.0, 0.25);
    let t3 = make_track(0.0, 4.0, 10.0, 4.0, 0.50);
    let ids = vec![t1.uuid.clone(), t2.uuid.clone(), t3.uuid.clone()];
    e.apply(vec![
        Op::Add(Item::Track(t1)),
        Op::Add(Item::Track(t2)),
        Op::Add(Item::Track(t3)),
    ])
    .unwrap();

    // Three different widths each grow by 0.1 mm using `+0.1mm`.
    let out = apply_bulk(&mut e, &ids, "Width", "+0.1mm").unwrap();
    assert_eq!(out.updated, 3);
    assert_eq!(out.skipped, 0);

    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[0]).unwrap()).unwrap().width, mm_f64(0.25));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[1]).unwrap()).unwrap().width, mm_f64(0.35));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[2]).unwrap()).unwrap().width, mm_f64(0.60));

    // `value + 0.1 mm` bound per item also works.
    let out = apply_bulk(&mut e, &ids, "Width", "value + 0.1 mm").unwrap();
    assert_eq!(out.updated, 3);
    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[0]).unwrap()).unwrap().width, mm_f64(0.35));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[1]).unwrap()).unwrap().width, mm_f64(0.45));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[2]).unwrap()).unwrap().width, mm_f64(0.70));

    // `*2` scales each item's current width.
    let out = apply_bulk(&mut e, &ids, "Width", "*2").unwrap();
    assert_eq!(out.updated, 3);
    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[0]).unwrap()).unwrap().width, mm_f64(0.70));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[1]).unwrap()).unwrap().width, mm_f64(0.90));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[2]).unwrap()).unwrap().width, mm_f64(1.40));
}

// req: REQ_UI_158
#[test]
fn req_ui_158_pattern_replaces_text_property_across_selection() {
    let (_dir, mut e) = new_engine("pattern");
    let mut ops = Vec::new();
    let mut ids = Vec::new();
    for i in 1..=9 {
        let fp = make_footprint(&format!("C{i}"), "100nF", i as f64 * 2.0, 0.0);
        ids.push(fp.uuid.clone());
        ops.push(Op::Add(Item::Footprint(fp)));
    }
    e.apply(ops).unwrap();

    let out = apply_bulk(&mut e, &ids, "Reference", "s/C([0-9]+)/CX$1/").unwrap();
    assert_eq!(out.updated, 9);
    assert_eq!(out.skipped, 0);

    let b = e.board().unwrap();
    for (idx, uuid) in ids.iter().enumerate() {
        let fp = b.footprints.get(b.footprints.by_uuid(uuid).unwrap()).unwrap();
        assert_eq!(fp.reference, format!("CX{}", idx + 1));
    }

    // Wildcard `*` capture group form `s/CX(*)/C$1/` also works.
    let out = apply_bulk(&mut e, &ids, "Reference", "s/CX(*)/C$1/").unwrap();
    assert_eq!(out.updated, 9);
    let b = e.board().unwrap();
    for (idx, uuid) in ids.iter().enumerate() {
        let fp = b.footprints.get(b.footprints.by_uuid(uuid).unwrap()).unwrap();
        assert_eq!(fp.reference, format!("C{}", idx + 1));
    }
}

#[test]
fn skipped_items_reported() {
    let (_dir, mut e) = new_engine("skipped");
    let t1 = make_track(0.0, 0.0, 5.0, 0.0, 0.2);
    let t2 = make_track(0.0, 2.0, 5.0, 2.0, 0.3);
    let fp = make_footprint("R1", "10k", 10.0, 10.0);
    let ids = vec![t1.uuid.clone(), fp.uuid.clone(), t2.uuid.clone()];
    e.apply(vec![
        Op::Add(Item::Track(t1)),
        Op::Add(Item::Footprint(fp)),
        Op::Add(Item::Track(t2)),
    ])
    .unwrap();

    let out = apply_bulk(&mut e, &ids, "Width", "+0.1mm").unwrap();
    assert_eq!(out.updated, 2);
    assert_eq!(out.skipped, 1);
    assert!(out.summary().contains("2"));
    assert!(out.summary().contains("1"));
}

#[test]
fn one_undo_step() {
    let (_dir, mut e) = new_engine("undo");
    let t1 = make_track(0.0, 0.0, 5.0, 0.0, 0.2);
    let t2 = make_track(0.0, 2.0, 5.0, 2.0, 0.3);
    let ids = vec![t1.uuid.clone(), t2.uuid.clone()];
    e.apply(vec![Op::Add(Item::Track(t1)), Op::Add(Item::Track(t2))]).unwrap();

    let out = apply_bulk(&mut e, &ids, "Width", "+0.25mm").unwrap();
    assert_eq!(out.updated, 2);

    assert_eq!(e.undo().unwrap(), "undone");
    let b = e.board().unwrap();
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[0]).unwrap()).unwrap().width, mm_f64(0.2));
    assert_eq!(b.tracks.get(b.tracks.by_uuid(&ids[1]).unwrap()).unwrap().width, mm_f64(0.3));
}

#[test]
fn failing_expression_on_one_item_changes_nothing() {
    let (_dir, mut e) = new_engine("atomic_fail");
    let mut fp1 = make_footprint("U1", "MCU", 0.0, 0.0);
    fp1.heights.footprint = Some(ticad_model::footprint::Height {
        min: 0,
        max: mm_f64(1.0),
    });
    let mut fp2 = make_footprint("U2", "MCU", 10.0, 0.0);
    fp2.heights.footprint = Some(ticad_model::footprint::Height {
        min: 0,
        max: mm_f64(0.2),
    });
    let ids = vec![fp1.uuid.clone(), fp2.uuid.clone()];
    e.apply(vec![Op::Add(Item::Footprint(fp1)), Op::Add(Item::Footprint(fp2))])
        .unwrap();

    // `value - 0.5mm` succeeds on U1 (1.0mm -> 0.5mm) and fails on U2 (0.2mm -> -0.3mm).
    let err = apply_bulk(&mut e, &ids, "Height_Max", "value - 0.5mm").unwrap_err();
    assert!(!err.is_empty());

    let b = e.board().unwrap();
    let h1 = b.footprints.get(b.footprints.by_uuid(&ids[0]).unwrap()).unwrap().heights.footprint.unwrap();
    let h2 = b.footprints.get(b.footprints.by_uuid(&ids[1]).unwrap()).unwrap().heights.footprint.unwrap();
    assert_eq!(h1.max, mm_f64(1.0));
    assert_eq!(h2.max, mm_f64(0.2));
}

#[test]
fn pathological_pattern_is_bounded_and_fast() {
    let (_dir, mut e) = new_engine("pathological_regex");
    let long_a = "a".repeat(2000);
    let fp = make_footprint("U1", &long_a, 0.0, 0.0);
    let ids = vec![fp.uuid.clone()];
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();

    let t0 = std::time::Instant::now();
    let out = apply_bulk(&mut e, &ids, "Value", "s/(a*)*$/x/").unwrap();
    assert!(t0.elapsed().as_secs() < 2);
    assert_eq!(out.updated, 1);
    let b = e.board().unwrap();
    assert_eq!(b.footprints.get(b.footprints.by_uuid(&ids[0]).unwrap()).unwrap().value, "x");

    let deep = format!("s/{}a{}/x/", "(".repeat(200), ")".repeat(200));
    let err = apply_bulk(&mut e, &ids, "Value", &deep).unwrap_err();
    assert!(!err.is_empty());
}
