//! Registry and TL-parsing tests for `via.place` (T2.489, REQ_RTE_114).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::{new_uuid, Op};
use ticad_edit::{commands, tl, Registry};
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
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
            "ticad_cmd_via_{}_{}_{}",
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

fn add_anchor_pad(e: &mut Engine, reference: &str, pos: Point, net_name: &str) {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        pos,
        angle: 0.0,
        size: (mm_f64(2.0), mm_f64(2.0)),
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

fn setup_board(tag: &str, layers: usize) -> (TempDir, Engine, Registry) {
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
    add_anchor_pad(&mut e, "ANCHOR_GND", Point::new(mm_f64(5.0), mm_f64(5.0)), "GND");
    add_anchor_pad(&mut e, "ANCHOR_PWR", Point::new(mm_f64(5.0), mm_f64(15.0)), "PWR");
    e.add_zone(
        Some("PWR"),
        &["F.Cu".into()],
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
    let reg = commands::registry();
    (dir, e, reg)
}

fn run_line(reg: &Registry, e: &mut Engine, line: &str) -> ticad_engine::Reply {
    let (id, params) = tl::parse_line(reg, line)
        .unwrap_or_else(|err| panic!("failed to parse '{line}': {err}"))
        .unwrap_or_else(|| panic!("empty parse for '{line}'"));
    reg.invoke(e, &id, params)
}

#[test]
fn via_place_parses_and_runs_all_documented_forms() {
    let (_dir, mut e, reg) = setup_board("forms", 4);
    let gnd = e.board().unwrap().net("GND").unwrap();
    let pwr = e.board().unwrap().net("PWR").unwrap();

    // 1. `via.place X,Y` (inherits PWR from enclosing zone, default outermost layers F.Cu,B.Cu)
    let r1 = run_line(&reg, &mut e, "via.place 30,30");
    assert!(!r1.is_error, "via.place 30,30 failed: {}", r1.text);
    assert!(r1.text.contains("net PWR"), "unexpected reply: {}", r1.text);

    // 2. `via.place X,Y net NET` (explicit GND without layers)
    let r2 = run_line(&reg, &mut e, "via.place 40,40 net GND");
    assert!(!r2.is_error, "via.place 40,40 net GND failed: {}", r2.text);
    assert!(r2.text.contains("net GND"), "unexpected reply: {}", r2.text);

    // 3. `via.place X,Y LAYERS net NET` (explicit layers + `net NET`)
    let r3 = run_line(&reg, &mut e, "via.place 50,50 F.Cu,B.Cu net GND");
    assert!(
        !r3.is_error,
        "via.place 50,50 F.Cu,B.Cu net GND failed: {}",
        r3.text
    );
    assert!(
        r3.text.contains("F.Cu,B.Cu") && r3.text.contains("net GND"),
        "unexpected reply: {}",
        r3.text
    );

    // Verify all three vias exist on the board with the expected nets and layers.
    let vias = &e.board().unwrap().vias;
    assert_eq!(vias.len(), 3);
    assert_eq!(vias[0].net, pwr);
    assert_eq!(vias[0].layers, (LayerId::F_CU, LayerId::B_CU));
    assert_eq!(vias[1].net, gnd);
    assert_eq!(vias[1].layers, (LayerId::F_CU, LayerId::B_CU));
    assert_eq!(vias[2].net, gnd);
    assert_eq!(vias[2].layers, (LayerId::F_CU, LayerId::B_CU));

    // Trailing `net` with no net name is rejected cleanly.
    let r_err = run_line(&reg, &mut e, "via.place 60,60 net");
    assert!(r_err.is_error, "expected error for trailing 'net' without name");
}
