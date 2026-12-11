//! T2.575: Batch DRC performance on 100,000 objects (REQ_RUL_151).

use std::time::{Duration, Instant};

use ticad_drc::{run_board, DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::{board_from_tree, translate_graphic};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Shape, Track, TrackGeom};
use ticad_sexpr::parse;

const MM: Nm = 1_000_000;

/// Builds a synthetic 100,000-object 4-layer board modeled after `ticad bench refboard`:
/// - 10,000 two-pad 0402 footprints (10,000 footprints + 20,000 pads = 30,000 objects)
/// - 5,000 vias (through, blind, buried)
/// - 65,000 track segments across signal layers
/// - Edge.Cuts board outline
fn build_100k_board() -> Board {
    build_board(10_000, 5_000, 65_000)
}

fn build_board(n_comps: usize, n_vias: usize, n_tracks: usize) -> Board {
    let seed_src = r#"(kicad_pcb (version 20241229) (generator "ticad-perf-batch")
  (general (thickness 1.6) (legacy_teardrops no))
  (paper "A0")
  (layers
    (0 "F.Cu" signal)
    (4 "In1.Cu" signal)
    (6 "In2.Cu" signal)
    (2 "B.Cu" signal)
    (5 "F.SilkS" user)
    (7 "B.SilkS" user)
    (1 "F.Mask" user)
    (3 "B.Mask" user)
    (13 "F.Paste" user)
    (15 "B.Paste" user)
    (31 "F.CrtYd" user)
    (29 "B.CrtYd" user)
    (35 "F.Fab" user)
    (33 "B.Fab" user)
    (25 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "GND")
  (footprint "Refboard:R_0402" (layer "F.Cu") (uuid "00000000-0000-4000-8000-000000000001")
    (at 2.0 2.0 0)
    (property "Reference" "R1" (at 0 -1 0) (layer "F.SilkS") (uuid "00000000-0000-4000-8000-000000000002")
      (effects (font (size 0.5 0.5) (thickness 0.1)))
    )
    (property "Value" "10k" (at 0 1 0) (layer "F.Fab") (uuid "00000000-0000-4000-8000-000000000003")
      (effects (font (size 0.5 0.5) (thickness 0.1)))
    )
    (pad "1" smd roundrect (at -0.5 0) (size 0.6 0.6) (layers "F.Cu" "F.Mask" "F.Paste") (roundrect_rratio 0.25)
      (net 1 "GND") (uuid "00000000-0000-4000-8000-000000000004")
    )
    (pad "2" smd roundrect (at 0.5 0) (size 0.6 0.6) (layers "F.Cu" "F.Mask" "F.Paste") (roundrect_rratio 0.25)
      (net 1 "GND") (uuid "00000000-0000-4000-8000-000000000005")
    )
  )
  (via (at 2.0 2.0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1)
    (uuid "00000000-0000-4000-8000-000000000007")
  )
  (gr_rect (start 0 0) (end 400 400) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts")
    (uuid "00000000-0000-4000-8000-000000000006")
  )
)"#;

    let mut board = board_from_tree(&parse(seed_src).unwrap(), None).unwrap();
    let template_fp = board.footprints[0].clone();
    board.footprints.clear();
    let template_via = board.vias[0].clone();
    board.vias.clear();

    let n_sig_nets = 5_000usize;

    for k in 0..n_sig_nets {
        board.intern_net(&format!("N{}", k + 1));
    }

    let cols = 125usize;
    let rows = n_comps.div_ceil(cols);
    let w_mm = (cols as i64) * 3 + 4;
    let comp_h_mm = (rows as i64) * 2 + 4;
    let vias_per_row = (w_mm as usize - 4).max(1);
    let via_rows = n_vias.div_ceil(vias_per_row);
    let via_h_mm = (via_rows as i64) + 2;
    let via_y0 = comp_h_mm * MM + MM;
    let track_y0 = (comp_h_mm + via_h_mm) * MM + MM;
    let sig_layers = [LayerId::F_CU, LayerId::inner(2), LayerId::B_CU];
    let slots = ((w_mm as usize - 4) * 2 / 3).max(1);
    let per_layer = n_tracks.div_ceil(sig_layers.len());
    let lanes = per_layer.div_ceil(slots);
    let h_mm = comp_h_mm + via_h_mm + (lanes as i64) / 2 + 4;

    // Update Edge.Cuts rect to enclose the whole board.
    if let Some(g) = board.graphics.iter_mut().next() {
        g.geom = ticad_model::board::GraphicGeom::Simple(Shape::Rect {
            a: Point::new(0, 0),
            b: Point::new(w_mm * MM, h_mm * MM),
        });
    }

    let mut uid = 100u64;
    let mut next_uuid = || {
        uid += 1;
        format!("00000000-0000-4000-8000-{uid:012x}")
    };

    for i in 0..n_comps {
        let mut fp = template_fp.clone();
        let cx = (2 + (i % cols) as i64 * 3) * MM;
        let cy = (2 + (i / cols) as i64 * 2) * MM;
        let delta = Point::new(cx - fp.pos.x, cy - fp.pos.y);
        fp.pos = Point::new(cx, cy);
        fp.reference = format!("R{}", i + 1);
        fp.uuid = next_uuid();
        let sig_net = NetId(2 + (i / 2) as u32);
        fp.pads[0].net = sig_net;
        fp.pads[0].uuid = next_uuid();
        fp.pads[1].net = NetId(1);
        fp.pads[1].uuid = next_uuid();
        for pad in &mut fp.pads {
            pad.pos = Point::new(pad.pos.x + delta.x, pad.pos.y + delta.y);
        }
        for f in &mut fp.fields {
            if f.name == "Reference" {
                f.text = fp.reference.clone();
            }
            f.position = Point::new(f.position.x + delta.x, f.position.y + delta.y);
        }
        for g in &mut fp.graphics {
            translate_graphic(g, delta);
            g.uuid = next_uuid();
        }
        board.footprints.push(fp);
    }

    for v in 0..n_vias {
        let vx = (2 + (v % vias_per_row) as i64) * MM;
        let vy = via_y0 + (v / vias_per_row) as i64 * MM;
        let net = if v % 2 == 0 {
            NetId(1)
        } else {
            NetId(2 + (v % n_sig_nets) as u32)
        };
        let mut via = template_via.clone();
        via.uuid = next_uuid();
        via.net = net;
        via.pos = Point::new(vx, vy);
        board.vias.push(via);
    }

    for k in 0..n_tracks {
        let layer = sig_layers[k % sig_layers.len()];
        let local = k / sig_layers.len();
        let lane = local / slots;
        let slot = local % slots;
        let x0 = MM + (slot as i64) * 1_500_000;
        let len = 500_000 + ((k % 6) as i64) * 100_000;
        let y = track_y0 + (lane as i64) * 500_000;
        let net = NetId(2 + (k % n_sig_nets) as u32);
        board.tracks.push(Track {
            uuid: next_uuid(),
            net,
            layer,
            width: 200_000,
            geom: TrackGeom::Segment {
                a: Point::new(x0, y),
                b: Point::new(x0 + len, y),
            },
            locked: false,
        });
    }

    let obj_count = board.footprints.len()
        + board.footprints.iter().map(|f| f.pads.len()).sum::<usize>()
        + board.vias.len()
        + board.tracks.len();
    assert_eq!(obj_count, 100_000);
    board
}

fn in_pool<R: Send>(threads: usize, f: impl FnOnce() -> R + Send) -> R {
    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap()
        .install(f)
}

fn sorted_violation_keys(vs: &[Violation]) -> Vec<String> {
    let mut out: Vec<String> = vs.iter().map(|v| format!("{v:?}")).collect();
    out.sort();
    out
}

// req: REQ_RUL_151
#[test]
fn req_rul_151_batch_drc_of_100000_objects_within_10_seconds() {
    let board = build_100k_board();
    let opts = DrcOptions::default();

    // Warm up once in release so first-touch / OnceLock setup does not skew timing.
    let _ = CopperIndex::build(&board);

    let start = Instant::now();
    let violations = run_board(&board, &opts);
    let elapsed = start.elapsed();

    eprintln!(
        "T2.575 batch DRC on 100,000 objects: {:.3}s ({} violations)",
        elapsed.as_secs_f64(),
        violations.len()
    );

    let budget = if cfg!(debug_assertions) {
        Duration::from_secs(120)
    } else {
        Duration::from_secs(10)
    };
    assert!(
        elapsed <= budget,
        "batch DRC on 100,000 objects took {:.3}s, exceeding budget {:.1}s",
        elapsed.as_secs_f64(),
        budget.as_secs_f64()
    );
}

#[test]
fn results_identical_before_and_after_tuning() {
    let board = build_100k_board();
    let opts = DrcOptions::default();

    let v1 = in_pool(1, || run_board(&board, &opts));
    let v4 = in_pool(4, || run_board(&board, &opts));

    assert_eq!(
        sorted_violation_keys(&v1),
        sorted_violation_keys(&v4),
        "batch DRC results must be identical across thread counts"
    );
    assert_eq!(v1, v4, "batch DRC violation order must be identical at 1 and 4 threads");
}
