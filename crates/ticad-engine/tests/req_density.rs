//! Acceptance tests for placement density and connection congestion map (T3.025, REQ_BRD_137).

use std::path::PathBuf;
use ticad_core::{new_uuid, Op};
use ticad_engine::place_auto::density::{DensityMaps, HeatGrid};
use ticad_engine::{Engine, Outline};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::Item;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("ticad-req-density-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

fn make_fp(refdes: &str, x_mm: f64, y_mm: f64, pads: &[(f64, f64)]) -> Footprint {
    let pos = Point::mm(x_mm, y_mm);
    let pads = pads
        .iter()
        .enumerate()
        .map(|(idx, &(dx, dy))| Pad {
            number: format!("{}", idx + 1),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point::mm(x_mm + dx, y_mm + dy),
            angle: 0.0,
            size: (600_000, 600_000),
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
        })
        .collect();
    Footprint {
        lib_id: "Device:R_0805".to_owned(),
        reference: refdes.to_owned(),
        value: "10k".to_owned(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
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
        uuid: format!("fp-{refdes}"),
    }
}

fn cell_at(grid: &HeatGrid, x_mm: f64, y_mm: f64) -> f64 {
    let i = ((x_mm - grid.x0) / grid.cell).floor() as isize;
    let j = ((y_mm - grid.y0) / grid.cell).floor() as isize;
    assert!(
        i >= 0 && j >= 0 && (i as usize) < grid.nx && (j as usize) < grid.ny,
        "({x_mm}, {y_mm}) out of grid ({}, {}) {}x{} cell={}",
        grid.x0,
        grid.y0,
        grid.nx,
        grid.ny,
        grid.cell
    );
    grid.values[j as usize * grid.nx + i as usize]
}

// req: REQ_BRD_137
#[test]
fn req_brd_137_density_grid_peaks_under_dense_cluster() {
    let dir = temp_dir("cluster");
    let mut eng = Engine::new();
    eng.new_board(
        &dir.0.join("cluster.kicad_pcb"),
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

    let mut ops = Vec::new();
    // Dense cluster of 6 footprints around (20, 20) mm.
    for k in 0..6 {
        let ox = (k % 3) as f64 * 0.5;
        let oy = (k / 3) as f64 * 0.5;
        ops.push(Op::Add(Item::Footprint(make_fp(
            &format!("R{k}"),
            20.0 + ox,
            20.0 + oy,
            &[(0.0, 0.0), (0.5, 0.0)],
        ))));
        ops.push(Op::SetPadNet {
            reference: format!("R{k}"),
            pad: "1".to_string(),
            net: "N1".to_string(),
        });
    }
    // Single isolated footprint at (80, 80) mm.
    ops.push(Op::Add(Item::Footprint(make_fp(
        "U99",
        80.0,
        80.0,
        &[(0.0, 0.0)],
    ))));
    eng.apply(ops).unwrap();

    let b = eng.board().unwrap();
    let grid = HeatGrid::build(b, 0.0, 0.0, 100.0, 100.0);
    let cluster_val = cell_at(&grid, 20.2, 20.2);
    let sparse_val = cell_at(&grid, 80.0, 80.0);
    let empty_val = cell_at(&grid, 5.0, 5.0);

    assert!(
        cluster_val > sparse_val * 2.0,
        "expected dense cluster ({cluster_val}) to peak well above isolated footprint ({sparse_val})"
    );
    assert_eq!(empty_val, 0.0, "empty cell should have zero density");
    assert!(
        (cluster_val - 1.0).abs() < 1e-9,
        "peak cell should normalize to 1.0, got {cluster_val}"
    );
}

// req: REQ_BRD_137
#[test]
fn req_brd_137_congestion_mode_peaks_at_crossing_bundle() {
    let dir = temp_dir("congestion");
    let mut eng = Engine::new();
    eng.new_board(
        &dir.0.join("congestion.kicad_pcb"),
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

    // One airwire alone uses a small part of a cell's capacity, though it is the board's peak.
    let mut ops = Vec::new();
    for (refdes, x) in [("IL", 10.0), ("IR", 90.0)] {
        ops.push(Op::Add(Item::Footprint(make_fp(
            refdes,
            x,
            10.0,
            &[(0.0, 0.0)],
        ))));
        ops.push(Op::SetPadNet {
            reference: refdes.to_string(),
            pad: "1".to_string(),
            net: "ISO".to_string(),
        });
    }
    eng.apply(ops).unwrap();

    let single: std::sync::Arc<DensityMaps> = eng.density_map().expect("pipeline density_map");
    let grid = &single.congestion;
    let single_val = cell_at(grid, 50.0, 10.0);
    assert!(
        single_val > 0.0 && single_val < 0.40,
        "one airwire must read as low congestion, got {single_val}"
    );
    assert!(grid.values.iter().all(|&v| v < 0.40));
    assert!((grid.max_raw - 1.0 / grid.capacity).abs() < 1e-9);
    let cells = grid.format_text();
    assert!(!cells.split_once('\n').unwrap().1.contains('#'), "{cells}");

    // A bundle of more airwires than the cell can route, all crossing at (50, 50).
    const BUNDLE: u32 = 40;
    let mut ops = Vec::new();
    for i in 1..=BUNDLE {
        let net = format!("SIG{i}");
        let y_left = 48.0 + (i as f64) * 0.2;
        let y_right = 52.0 - (i as f64) * 0.2;
        ops.push(Op::Add(Item::Footprint(make_fp(
            &format!("L{i}"),
            10.0,
            y_left,
            &[(0.0, 0.0)],
        ))));
        ops.push(Op::SetPadNet {
            reference: format!("L{i}"),
            pad: "1".to_string(),
            net: net.clone(),
        });
        ops.push(Op::Add(Item::Footprint(make_fp(
            &format!("R{i}"),
            90.0,
            y_right,
            &[(0.0, 0.0)],
        ))));
        ops.push(Op::SetPadNet {
            reference: format!("R{i}"),
            pad: "1".to_string(),
            net,
        });
    }
    eng.apply(ops).unwrap();

    let maps: std::sync::Arc<DensityMaps> = eng.density_map().expect("pipeline density_map");
    let grid = &maps.congestion;
    let crossing_val = cell_at(grid, 50.0, 50.0);
    let iso_val = cell_at(grid, 50.0, 10.0);
    let empty_val = cell_at(grid, 50.0, 80.0);

    assert!(
        grid.capacity < f64::from(BUNDLE),
        "the bundle must exceed the capacity of {} tracks",
        grid.capacity
    );
    assert!(
        crossing_val >= 0.75,
        "a bundle over capacity must read as high congestion, got {crossing_val}"
    );
    assert!(grid.max_raw > 1.0, "raw value is the uncapped ratio, got {}", grid.max_raw);
    assert!(grid.values.iter().all(|&v| v <= 1.0));
    assert_eq!(iso_val, single_val, "the bundle must not rescale an unrelated cell");
    assert_eq!(empty_val, 0.0, "empty cell should have zero congestion");
    assert!(grid.format_text().split_once('\n').unwrap().1.contains('#'));
    assert!(maps.placement.values.iter().any(|&v| v > 0.0));
}

#[test]
fn density_stage_reuses_maps_until_its_inputs_change() {
    let dir = temp_dir("reuse");
    let mut eng = Engine::new();
    eng.new_board(&dir.0.join("reuse.kicad_pcb"), 2, &[], None)
        .unwrap();
    eng.apply(vec![Op::Add(Item::Footprint(make_fp(
        "R1",
        10.0,
        10.0,
        &[(0.0, 0.0), (5.0, 0.0)],
    )))])
    .unwrap();
    let first = eng.density_map().expect("pipeline density_map");

    eng.apply(vec![Op::SetPadPin {
        reference: "R1".to_string(),
        pad: "1".to_string(),
        function: Some("A".to_string()),
        pin_type: None,
    }])
    .unwrap();
    let renamed = eng.density_map().expect("pipeline density_map");
    assert!(std::sync::Arc::ptr_eq(&first, &renamed));

    eng.apply(vec![Op::PlaceFootprint {
        reference: "R1".to_string(),
        pos: Point::mm(30.0, 20.0),
        angle: 0.0,
    }])
    .unwrap();
    let moved = eng.density_map().expect("pipeline density_map");
    assert!(!std::sync::Arc::ptr_eq(&first, &moved));
}
