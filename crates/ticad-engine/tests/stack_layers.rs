//! T2.417: Copper layer count (`stack.set_copper_count`) and layer types
//! (`stack.set_layer_type`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::board::{NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::stack::{StackKind, ViaKind, ViaSpan};
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_stack_layers_{}_{}_{}",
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

fn new_board(tag: &str, copper: usize) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, copper, &[], None).unwrap();
    (dir, path, e)
}

fn copper_count(e: &Engine) -> usize {
    let b = e.board().unwrap();
    let stack_cu = b
        .stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .count();
    let def_cu = b.layers.iter().filter(|d| d.id.is_copper()).count();
    assert_eq!(stack_cu, def_cu, "stack and board.layers copper count must match");
    stack_cu
}

fn has_dielectric_between_all_copper(e: &Engine) -> bool {
    let b = e.board().unwrap();
    let copper_indices: Vec<usize> = b
        .stack
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind == StackKind::Copper)
        .map(|(i, _)| i)
        .collect();
    for win in copper_indices.windows(2) {
        let has_diel = b.stack.layers[win[0] + 1..win[1]]
            .iter()
            .any(|l| l.kind == StackKind::Dielectric);
        if !has_diel {
            return false;
        }
    }
    true
}

// req: REQ_BRD_029
#[test]
fn req_brd_029_copper_count_1_to_32_set_and_saved() {
    let (_dir, path, mut e) = new_board("count_1_32", 2);

    // Out-of-range counts are refused with a helpful message.
    let err0 = e.stack_set_copper_count(0, None).unwrap_err();
    assert!(err0.0.contains("1") && err0.0.contains("32"), "unexpected error: {}", err0.0);
    let err33 = e.stack_set_copper_count(33, None).unwrap_err();
    assert!(err33.0.contains("1") && err33.0.contains("32"), "unexpected error: {}", err33.0);

    // Every count from 1 to 32 can be set, with dielectrics between copper layers.
    for n in 1..=32 {
        e.stack_set_copper_count(n, None).unwrap();
        assert_eq!(copper_count(&e), n);
        assert!(
            has_dielectric_between_all_copper(&e),
            "missing dielectric between copper layers at count {n}"
        );
    }

    // Save and reload at 32 layers.
    e.save(None).unwrap();
    let mut reloaded_32 = Engine::new();
    reloaded_32.open(&path).unwrap();
    assert_eq!(copper_count(&reloaded_32), 32);

    // Test via spans and layer pairs stay valid across count reductions.
    e.stack_set_copper_count(4, None).unwrap();
    assert_eq!(copper_count(&e), 4);
    {
        let b = e.board().unwrap();
        let mut s = b.stack.clone();
        let f_cu = s.layer("F.Cu").unwrap().uid;
        let in1 = s.layer("In1.Cu").unwrap().uid;
        let in2 = s.layer("In2.Cu").unwrap().uid;
        let b_cu = s.layer("B.Cu").unwrap().uid;
        s.add_span(ViaSpan { name: "through".into(), kind: ViaKind::Through, from: f_cu, to: b_cu })
            .unwrap();
        s.add_span(ViaSpan { name: "blind".into(), kind: ViaKind::Blind, from: f_cu, to: in1 })
            .unwrap();
        s.add_span(ViaSpan { name: "buried".into(), kind: ViaKind::Buried, from: in1, to: in2 })
            .unwrap();
        let mut pairs = b.layer_pairs.clone();
        pairs.0.push((LayerId::inner(1), LayerId::inner(2)));
        e.apply(vec![
            Op::SetBoardPart(BoardPart::Stack(Box::new(s))),
            Op::SetBoardPart(BoardPart::LayerPairs(pairs)),
        ])
        .unwrap();
    }

    // Reduce 4 -> 2: blind/buried spans and (In1, In2) pair are pruned; through span remains valid.
    let msg_4_to_2 = e.stack_set_copper_count(2, None).unwrap();
    assert!(
        msg_4_to_2.contains("blind") && msg_4_to_2.contains("buried"),
        "reply should name removed spans: {msg_4_to_2}"
    );
    assert!(
        msg_4_to_2.contains("In1.Cu-In2.Cu"),
        "reply should name removed layer pair: {msg_4_to_2}"
    );
    assert_eq!(copper_count(&e), 2);
    {
        let b = e.board().unwrap();
        assert!(b.stack.invalid_spans().is_empty(), "invalid spans after 4->2");
        assert_eq!(b.stack.spans.len(), 1);
        assert_eq!(b.stack.spans[0].name, "through");
        assert!(
            b.layer_pairs.0.iter().all(|&(a, c)| {
                b.layers.iter().any(|d| d.id == a) && b.layers.iter().any(|d| d.id == c)
            }),
            "layer_pairs must not reference removed layers"
        );
    }

    // Reduce 2 -> 1 and save/reload.
    let msg_2_to_1 = e.stack_set_copper_count(1, None).unwrap();
    assert!(
        msg_2_to_1.contains("through"),
        "reply should name removed span: {msg_2_to_1}"
    );
    assert!(
        msg_2_to_1.contains("F.Cu-B.Cu"),
        "reply should name removed layer pair: {msg_2_to_1}"
    );
    assert_eq!(copper_count(&e), 1);
    {
        let b = e.board().unwrap();
        assert!(b.stack.invalid_spans().is_empty(), "invalid spans after 2->1");
        assert!(b.stack.spans.is_empty());
        assert!(
            b.layer_pairs.0.iter().all(|&(a, c)| {
                b.layers.iter().any(|d| d.id == a) && b.layers.iter().any(|d| d.id == c)
            }),
            "layer_pairs must not reference B.Cu at 1 layer"
        );
    }
    e.save(None).unwrap();
    let mut reloaded_1 = Engine::new();
    reloaded_1.open(&path).unwrap();
    assert_eq!(copper_count(&reloaded_1), 1);
}

// req: REQ_BRD_029
#[test]
fn req_brd_029_reduction_refused_while_layer_has_items() {
    let (_dir, _path, mut e) = new_board("reduce_items", 4);

    // Add two tracks on In2.Cu.
    let mk_track = |y: i64| {
        Item::Track(Track {
            geom: TrackGeom::Segment {
                a: Point::new(0, y),
                b: Point::new(10_000_000, y),
            },
            width: 250_000,
            layer: LayerId::inner(2),
            net: NetId::NONE,
            uuid: ticad_core::new_uuid(),
            locked: false,
        })
    };
    e.apply(vec![Op::Add(mk_track(0)), Op::Add(mk_track(2_000_000))])
        .unwrap();

    // Lowering to 2 without move_to is refused, stating the item count and what to do.
    let err = e.stack_set_copper_count(2, None).unwrap_err();
    assert!(err.0.contains("2"), "error should state item count: {}", err.0);
    assert!(
        err.0.contains("In2.Cu") && err.0.contains("move_to"),
        "error should name layer and move_to option: {}",
        err.0
    );
    assert_eq!(copper_count(&e), 4);
    assert_eq!(e.board().unwrap().tracks.len(), 2);

    // Lowering to 2 with move_to="F.Cu" succeeds and moves the items in one undo step.
    e.stack_set_copper_count(2, Some("F.Cu")).unwrap();
    assert_eq!(copper_count(&e), 2);
    assert_eq!(e.board().unwrap().tracks.len(), 2);
    assert!(e
        .board()
        .unwrap()
        .tracks
        .iter()
        .all(|t| t.layer == LayerId::F_CU));

    // Undo restores 4 layers and tracks back on In2.Cu.
    e.undo().unwrap();
    assert_eq!(copper_count(&e), 4);
    assert!(e
        .board()
        .unwrap()
        .tracks
        .iter()
        .all(|t| t.layer == LayerId::inner(2)));
}

// req: REQ_BRD_030
#[test]
fn req_brd_030_each_layer_type_set_and_reloaded() {
    let (_dir, path, mut e) = new_board("layer_types", 4);

    // Invalid layer type and non-copper layer are refused.
    assert!(e.stack_set_layer_type("F.Cu", "bogus").is_err());
    assert!(e.stack_set_layer_type("F.Mask", "signal").is_err());

    // Set all four copper layer types.
    e.stack_set_layer_type("F.Cu", "signal").unwrap();
    e.stack_set_layer_type("In1.Cu", "plane").unwrap();
    e.stack_set_layer_type("In2.Cu", "mixed").unwrap();
    e.stack_set_layer_type("B.Cu", "jumper").unwrap();

    e.save(None).unwrap();

    let mut reloaded = Engine::new();
    reloaded.open(&path).unwrap();
    let b = reloaded.board().unwrap();
    let kind_of = |id: LayerId| -> &str {
        b.layers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.kind.as_str())
            .unwrap()
    };
    assert_eq!(kind_of(LayerId::F_CU), "signal");
    assert_eq!(kind_of(LayerId::inner(1)), "power");
    assert_eq!(kind_of(LayerId::inner(2)), "mixed");
    assert_eq!(kind_of(LayerId::B_CU), "jumper");
}

#[test]
fn smd_pads_on_1_layer_board_stay_on_f_cu_when_count_raised() {
    let (_dir, path, mut e) = new_board("smd_1_to_4", 1);

    let mut smd_layers = LayerSet::EMPTY;
    smd_layers.insert(LayerId::F_CU);
    smd_layers.insert(LayerId::F_MASK);
    smd_layers.insert(LayerId::F_PASTE);

    let mut tht_layers = LayerSet::EMPTY;
    tht_layers.insert(LayerId::F_CU);
    tht_layers.insert(LayerId::F_MASK);

    let mk_pad = |num: &str, kind: PadKind, layers: LayerSet, x_mm: f64| Pad {
        number: num.into(),
        kind,
        shape: PadShape::Rect,
        pos: Point::new(mm_f64(x_mm), 0),
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(0.6)),
        drill: None,
        layers,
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
        uuid: ticad_core::new_uuid(),
    };

    let fp = Footprint {
        lib_id: "Test:R_0805".into(),
        reference: "R1".into(),
        value: "10k".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            mk_pad("1", PadKind::Smd, smd_layers, -1.0),
            mk_pad("2", PadKind::Smd, smd_layers, 1.0),
            mk_pad("3", PadKind::ThruHole, tht_layers, 3.0),
        ],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount: MountType::Smd, ..Default::default() },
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
        uuid: ticad_core::new_uuid(),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();

    // Raise 1 -> 2 and 2 -> 4; SMD pads must remain on F.Cu only, while ThruHole expands.
    e.stack_set_copper_count(2, None).unwrap();
    e.stack_set_copper_count(4, None).unwrap();

    e.save(None).unwrap();
    let mut reloaded = Engine::new();
    reloaded.open(&path).unwrap();
    let b = reloaded.board().unwrap();
    let r1 = &b.footprints[0];

    let mut only_f_cu = LayerSet::EMPTY;
    only_f_cu.insert(LayerId::F_CU);
    for p in r1.pads.iter().filter(|p| p.kind == PadKind::Smd) {
        assert_eq!(
            p.layers.copper(),
            only_f_cu,
            "SMD pad {} must stay on F.Cu only, got {:?}",
            p.number,
            p.layers
        );
    }

    let tht = r1.pads.iter().find(|p| p.kind == PadKind::ThruHole).unwrap();
    assert_eq!(
        tht.layers.copper(),
        b.copper_layers(),
        "ThruHole pad should span all copper layers after 1->4"
    );
}
