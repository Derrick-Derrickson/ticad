//! Delay model: layer velocity and via barrels (REQ_RTE_071, T3.042).

use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_model::{Board, LayerId, Nm};
use ticad_signal::delay::{barrel_length, velocity};
use ticad_signal::NetMetrics;

/// A four-layer board with the default stack: 35 um copper, 480 um dielectrics (er 4.5), so the
/// copper centres are 515 um apart on adjacent layers.
const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
"#;

fn load_text(body: &str, tag: &str) -> Board {
    load_with_tree(body, tag).0
}

fn load_with_tree(body: &str, tag: &str) -> (Board, ticad_sexpr::Sexpr) {
    let pcb = format!("{HEAD}{body})\n");
    let dir = std::env::temp_dir().join(format!("ticad-sig-delay-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("delay.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap()
}

fn metrics(board: Board) -> NetMetrics {
    let net = board.net("SIG").unwrap();
    NetMetrics::of(&Snapshot::new(1, Arc::new(board)), net)
}

fn seg(x0: f64, y0: f64, x1: f64, y1: f64, layer: &str, id: usize) -> String {
    format!(
        "  (segment (start {x0} {y0}) (end {x1} {y1}) (width 0.2) (layer \"{layer}\") (net 1) (uuid \"s-{id}\"))\n"
    )
}

/// A through via at (10, 0) joined by tracks on the two given layers.
fn via_board(tag: &str, enter: &str, leave: &str) -> Board {
    let body = format!(
        "  (via (at 10 0) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"v-1\"))\n{}{}",
        seg(0.0, 0.0, 10.0, 0.0, enter, 1),
        seg(10.0, 0.0, 10.0, 8.0, leave, 2)
    );
    load_text(&body, tag)
}

// req: REQ_RTE_071
#[test]
fn req_rte_071_via_barrel_uses_layers_entered_and_left() {
    // Enters on F.Cu, leaves on In1.Cu: one dielectric and half of each copper, not the full
    // through-via span down to B.Cu.
    let board = via_board("a", "F.Cu", "In1.Cu");
    assert_eq!(barrel_length(&board.stack, LayerId::F_CU, LayerId::B_CU), 35_000 + 3 * 480_000 + 2 * 35_000);
    let m = metrics(board);
    assert_eq!(m.via_count, 1);
    assert_eq!(m.via_length, 515_000);
    assert!(m.via_delay_fs > 0);

    // Enters on F.Cu, leaves on In2.Cu: two dielectrics, one copper and half of each end.
    let m = metrics(via_board("b", "F.Cu", "In2.Cu"));
    assert_eq!(m.via_length, 35_000 + 2 * 480_000 + 35_000);

    // Both tracks on one layer: the signal never uses the barrel.
    let m = metrics(via_board("c", "F.Cu", "F.Cu"));
    assert_eq!(m.via_length, 0);
    assert_eq!(m.via_delay_fs, 0);
}

// req: REQ_RTE_071
#[test]
fn req_rte_071_stacked_microvias_count_each_other_as_uses() {
    // F.Cu-In1 and In1-In2 microvias stacked at one spot; tracks only on F.Cu and In2. Each via
    // alone sees one track layer, but together they carry the signal from F.Cu down to In2.
    let body = format!(
        "  (via micro (at 10 0) (size 0.3) (drill 0.1) (layers \"F.Cu\" \"In1.Cu\") (net 1) (uuid \"v-1\"))\n  (via micro (at 10 0) (size 0.3) (drill 0.1) (layers \"In1.Cu\" \"In2.Cu\") (net 1) (uuid \"v-2\"))\n{}{}",
        seg(0.0, 0.0, 10.0, 0.0, "F.Cu", 1),
        seg(10.0, 0.0, 10.0, 8.0, "In2.Cu", 2)
    );
    let m = metrics(load_text(&body, "stk"));
    assert_eq!(m.via_count, 2);
    // F.Cu-In1: 35/2 + 480 + 35/2; In1-In2: the same, so 515 um each.
    assert_eq!(m.via_length, 2 * 515_000);
    assert!(m.via_delay_fs > 0);

    // A lone microvia with a track on one side only is still unused on the far layer.
    let body = format!(
        "  (via micro (at 10 0) (size 0.3) (drill 0.1) (layers \"F.Cu\" \"In1.Cu\") (net 1) (uuid \"v-1\"))\n{}",
        seg(0.0, 0.0, 10.0, 0.0, "F.Cu", 1),
    );
    assert_eq!(metrics(load_text(&body, "stk2")).via_length, 0);
}

// req: REQ_RTE_071
#[test]
fn req_rte_071_total_with_and_without_barrels() {
    let m = metrics(via_board("d", "F.Cu", "B.Cu"));
    assert!(m.via_length > 0);
    assert_eq!(m.total_length, 18_000_000);
    assert!(m.include_via_length, "the setting defaults to on");
    assert_eq!(m.total(), m.total_length + m.via_length);
    assert_eq!(m.total_delay_fs(), m.routed_delay_fs + m.via_delay_fs);

    // Switched off: the via term is still reported but left out of the totals.
    let mut board = via_board("e", "F.Cu", "B.Cu");
    board.stack.via_length_in_totals = false;
    let off = metrics(board);
    assert_eq!(off.via_length, m.via_length);
    assert!(!off.include_via_length);
    assert_eq!(off.total(), off.total_length);
    assert_eq!(off.total_delay_fs(), off.routed_delay_fs);

    // The setting is stored with the board: written and read back it is still off.
    let (src, mut root) = load_with_tree("", "f");
    let mut stored = src.clone();
    stored.stack.via_length_in_totals = false;
    ticad_model::stack::write(&stored, &mut root).unwrap();
    let mut back = src;
    assert!(back.stack.via_length_in_totals);
    ticad_model::stack::read(&mut back, &root, 1_600_000);
    assert!(!back.stack.via_length_in_totals);
}

// req: REQ_RTE_071
#[test]
fn delay_on_inner_layer_slower_than_outer() {
    let board = load_text("", "h");
    let outer = velocity(&board.stack, &board.layers, LayerId::F_CU);
    let inner = velocity(&board.stack, &board.layers, LayerId(4));
    assert!(inner.er_eff > outer.er_eff);
    assert!(inner.fs_per_m > outer.fs_per_m, "inner {inner:?} outer {outer:?}");
    assert_eq!(velocity(&board.stack, &board.layers, LayerId::B_CU), outer);

    // The same 20 mm of track takes longer on the inner layer.
    let on = |layer: &str, tag: &str| metrics(load_text(&seg(0.0, 0.0, 20.0, 0.0, layer, 1), tag));
    let (top, mid) = (on("F.Cu", "i"), on("In1.Cu", "j"));
    assert_eq!(top.total_length, mid.total_length);
    assert!(mid.routed_delay_fs > top.routed_delay_fs);

    // A per-layer override of the effective dielectric constant replaces the derived value.
    let mut board = board;
    board.stack.er_eff_override.insert("In1.Cu".into(), 1.0);
    let fast = velocity(&board.stack, &board.layers, LayerId(4));
    assert_eq!(fast.er_eff, 1.0);
    assert!(fast.fs_per_m < outer.fs_per_m);
    // Vacuum speed: 3.33564 ns per metre.
    assert!((fast.fs_per_m as i64 - 3_335_641).abs() <= 1);
}

// req: REQ_RTE_071
#[test]
fn delay_sum_is_order_independent() {
    // Many short, odd-length segments on two layers, so each rounds to whole femtoseconds.
    let mut segs: Vec<(f64, f64, f64, f64, &str)> = Vec::new();
    for i in 0..40 {
        let f = i as f64;
        let layer = if i % 3 == 0 { "In1.Cu" } else { "F.Cu" };
        segs.push((f * 0.37, f * 0.11, f * 0.37 + 0.013 * (f + 1.0), f * 0.11 + 0.007, layer));
    }
    let body = |order: &[usize]| -> String {
        order.iter().map(|&i| {
            let (a, b, c, d, l) = segs[i];
            seg(a, b, c, d, l, i)
        }).collect()
    };
    let forward: Vec<usize> = (0..segs.len()).collect();
    let backward: Vec<usize> = forward.iter().rev().copied().collect();
    let shuffled: Vec<usize> = (0..segs.len()).map(|i| (i * 7) % segs.len()).collect();

    let a = metrics(load_text(&body(&forward), "k"));
    let b = metrics(load_text(&body(&backward), "l"));
    let c = metrics(load_text(&body(&shuffled), "m"));
    assert!(a.routed_delay_fs > 0);
    assert_eq!(a.routed_delay_fs, b.routed_delay_fs);
    assert_eq!(a.routed_delay_fs, c.routed_delay_fs);
    assert_eq!(a.total_length, b.total_length);

    // The total is the sum of per-segment integers, not one conversion of the total length.
    let board = load_text(&body(&forward), "n");
    let expected: i64 = board
        .tracks
        .iter()
        .map(|t| velocity(&board.stack, &board.layers, t.layer).delay_fs(ticad_signal::track_length(t) as Nm))
        .sum();
    assert_eq!(a.routed_delay_fs, expected);
}

// req: REQ_RTE_071
#[test]
fn req_rte_071_non_finite_er_eff_is_dropped_on_read() {
    let (src, mut root) = load_with_tree("", "g");
    let mut stored = src.clone();
    stored.stack.er_eff_override.insert("F.Cu".to_string(), f64::NAN);
    stored.stack.er_eff_override.insert("In1.Cu".to_string(), 3.2);
    ticad_model::stack::write(&stored, &mut root).unwrap();
    let mut back = src;
    ticad_model::stack::read(&mut back, &root, 1_600_000);
    assert_eq!(back.stack.er_eff_override.len(), 1);
    assert_eq!(back.stack.er_eff_override.get("In1.Cu"), Some(&3.2));
    assert_eq!(back.stack, back.stack.clone(), "a stack equals itself");
}
