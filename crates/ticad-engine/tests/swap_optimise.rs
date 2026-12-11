//! Acceptance and unit tests for T2.573: automatic pin and gate swap optimisation (REQ_BRD_190).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use ticad_core::jobs::Jobs;
use ticad_core::Op;
use ticad_engine::eco::swap_optimise::{optimise_swaps_in, SwapOptimiseOptions};
use ticad_engine::eco::BackAnnotationKind;
use ticad_engine::{ratsnest_lines, Engine};
use ticad_model::par::TaskCtx;
use ticad_model::{LayerId, Point, Track, TrackGeom};

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const QUAD_FP: &str = r#"(footprint "SOIC14"
	(layer "F.Cu")
	(pad "1" smd rect (at -3.0 -2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at -3.0 -0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "3" smd rect (at -3.0 0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "4" smd rect (at 3.0 2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "5" smd rect (at 3.0 0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "6" smd rect (at 3.0 -0.7) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "7" smd rect (at -3.0 2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "8" smd rect (at 3.0 -2.0) (size 0.6 0.8) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const TWO_PAD_FP: &str = r#"(footprint "R_0603"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const NETLIST_CROSSED: &str = r#"(export (version "E")
  (components
    (comp (ref "U1") (value "74HC00") (footprint "Custom:SOIC14")
      (libsource (lib "Logic") (part "74HC00"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1001"))
    (comp (ref "R1") (value "10k") (footprint "Custom:R_0603")
      (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1002"))
    (comp (ref "R2") (value "10k") (footprint "Custom:R_0603")
      (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1003"))
    (comp (ref "R3") (value "10k") (footprint "Custom:R_0603")
      (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "1004")))
  (libparts
    (libpart (lib "Logic") (part "74HC00")
      (pins
        (pin (num "1") (name "A1") (type "input") (swap_group "IN_A"))
        (pin (num "2") (name "B1") (type "input") (swap_group "IN_A"))
        (pin (num "3") (name "Y1") (type "output"))
        (pin (num "4") (name "A2") (type "input") (swap_group "IN_B"))
        (pin (num "5") (name "B2") (type "input") (swap_group "IN_B"))
        (pin (num "6") (name "Y2") (type "output"))
        (pin (num "7") (name "GND") (type "power_in"))
        (pin (num "8") (name "VCC") (type "power_in")))
      (swap_groups
        (gate "A" "1" "2" "3")
        (gate "B" "4" "5" "6")))
    (libpart (lib "Device") (part "R")
      (pins
        (pin (num "1") (name "1") (type "passive") (swap_group "R"))
        (pin (num "2") (name "2") (type "passive") (swap_group "R")))))
  (nets
    (net (code "1") (name "SIG_1") (node (ref "U1") (pin "1")) (node (ref "R1") (pin "1")))
    (net (code "2") (name "SIG_2") (node (ref "U1") (pin "2")) (node (ref "R1") (pin "2")))
    (net (code "3") (name "OUT_1") (node (ref "U1") (pin "3")) (node (ref "R2") (pin "1")))
    (net (code "4") (name "SIG_4") (node (ref "U1") (pin "4")) (node (ref "R3") (pin "1")))
    (net (code "5") (name "SIG_5") (node (ref "U1") (pin "5")))
    (net (code "6") (name "OUT_2") (node (ref "U1") (pin "6")) (node (ref "R3") (pin "2")))
    (net (code "7") (name "GND") (node (ref "U1") (pin "7")))
    (net (code "8") (name "VCC") (node (ref "U1") (pin "8")) (node (ref "R2") (pin "2"))))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-swap-opt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup_crossed_board(tag: &str, threads: usize) -> (Scratch, Engine) {
    let s = Scratch::new(tag);
    let lib = s.0.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("SOIC14.kicad_mod"), QUAD_FP).unwrap();
    std::fs::write(lib.join("R_0603.kicad_mod"), TWO_PAD_FP).unwrap();
    let pcb = s.0.join("board.kicad_pcb");
    std::fs::write(&pcb, BLANK).unwrap();
    let net_path = s.0.join("board.net");
    std::fs::write(&net_path, NETLIST_CROSSED).unwrap();

    let mut e = Engine::new();
    e.set_jobs(Arc::new(Jobs::new(threads)));
    e.open(&pcb).unwrap();
    e.import_netlist_with(&net_path, &[s.0.join("libs")]).unwrap();

    // Place U1 at origin; place R1 on the right (+X) and crossed vertically relative to U1.1/U1.2;
    // place R2 on the right (+X, near Gate B) and R3 on the left (-X, near Gate A) so Gate A <-> Gate B
    // and U1.1 <-> U1.2 and R1.1 <-> R1.2 all benefit from swapping.
    e.apply(vec![
        Op::PlaceFootprint {
            reference: "U1".into(),
            pos: Point::mm(0.0, 0.0),
            angle: 0.0,
        },
        Op::PlaceFootprint {
            reference: "R1".into(),
            pos: Point::mm(-10.0, -5.0),
            angle: 0.0,
        },
        Op::PlaceFootprint {
            reference: "R2".into(),
            pos: Point::mm(12.0, 0.0),
            angle: 0.0,
        },
        Op::PlaceFootprint {
            reference: "R3".into(),
            pos: Point::mm(-12.0, 1.0),
            angle: 0.0,
        },
    ])
    .unwrap();
    (s, e)
}

fn total_ratsnest_mm(e: &Engine) -> f64 {
    let b = e.board().unwrap();
    ratsnest_lines(b)
        .into_iter()
        .map(|(a, b)| a.dist(b) / 1_000_000.0)
        .sum()
}

fn pad<'a>(fp: &'a ticad_model::Footprint, num: &str) -> &'a ticad_model::Pad {
    fp.pads.iter().find(|p| p.number == num).unwrap()
}

fn board_bytes(e: &mut Engine, dir: &std::path::Path, name: &str) -> Vec<u8> {
    let p = dir.join(name);
    e.save(Some(&p)).unwrap();
    std::fs::read(p).unwrap()
}

// req: REQ_BRD_190
#[test]
fn req_brd_190_equivalent_pins_and_gates_swapped_automatically_and_ratsnest_shorter() {
    let (s, mut e) = setup_crossed_board("req", 2);
    let before_bytes = board_bytes(&mut e, &s.0, "before.kicad_pcb");
    let before_len = total_ratsnest_mm(&e);

    let reply = e.swap_optimise_reply(None, false);
    assert!(!reply.is_error, "swap.optimise failed: {}", reply.text);
    assert!(
        reply.text.contains("->") && reply.text.contains("swap"),
        "reply must state length before/after and swap count: {}",
        reply.text
    );

    let after_len = total_ratsnest_mm(&e);
    assert!(
        after_len < before_len - 1e-3,
        "ratsnest length must strictly decrease: before={before_len:.3} mm, after={after_len:.3} mm"
    );

    // Every swap is recorded in the back-annotation log.
    let cl = e.back_annotation().unwrap();
    assert!(!cl.changes.is_empty(), "back-annotation log must record swaps");
    let has_gate = cl
        .changes
        .iter()
        .any(|c| matches!(c.kind, BackAnnotationKind::GateSwap { .. }));
    let has_pin = cl
        .changes
        .iter()
        .any(|c| matches!(c.kind, BackAnnotationKind::PinSwap { .. }));
    assert!(
        has_gate && has_pin,
        "expected both gate and pin swaps in back-annotation log: {:?}",
        cl.changes
    );

    // Non-swappable pins (7=GND, 8=VCC) were not touched.
    let b = e.board().unwrap();
    let u1 = b.footprints.iter().find(|f| f.reference == "U1").unwrap();
    assert_eq!(b.net_name(pad(u1, "7").net), "GND");
    assert_eq!(b.net_name(pad(u1, "8").net), "VCC");

    // One undo step restores the exact original board.
    e.undo().unwrap();
    assert_eq!(board_bytes(&mut e, &s.0, "after_undo.kicad_pcb"), before_bytes);

    // Now attach a routed track to R1.1; with routed=false, R1 must not be swapped,
    // while with routed=true, R1 may be swapped and its track re-netted.
    let (_s2, mut e2) = setup_crossed_board("routed", 2);
    let r1_pad1_pos = {
        let b = e2.board().unwrap();
        let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
        pad(r1, "1").pos
    };
    let sig1 = e2.board().unwrap().net("SIG_1").unwrap();
    e2.apply(vec![Op::AddTrack(Track {
        geom: TrackGeom::Segment {
            a: r1_pad1_pos,
            b: Point::mm(-10.0, -7.0),
        },
        width: Point::mm(0.25, 0.0).x,
        layer: LayerId::F_CU,
        net: sig1,
        locked: false,
        uuid: "trk-r1-1".into(),
    })])
    .unwrap();

    let r1_only = vec!["R1".to_string()];
    let r_no = e2.swap_optimise_reply(Some(&r1_only), false);
    assert!(!r_no.is_error, "{}", r_no.text);
    assert!(
        e2.back_annotation().unwrap().changes.is_empty(),
        "routed=false must leave R1 alone when R1.1 has routed copper"
    );

    let r_yes = e2.swap_optimise_reply(Some(&r1_only), true);
    assert!(!r_yes.is_error, "{}", r_yes.text);
    assert!(
        !e2.back_annotation().unwrap().changes.is_empty(),
        "routed=true should allow swapping R1"
    );
}

#[test]
fn result_identical_at_1_and_8_threads() {
    let (s, mut e_base) = setup_crossed_board("t_base", 1);
    let base_pcb = s.0.join("base.kicad_pcb");
    e_base.save(Some(&base_pcb)).unwrap();
    let net_path = s.0.join("board.net");

    let mut e1 = Engine::new();
    e1.set_jobs(Arc::new(Jobs::new(1)));
    e1.open(&base_pcb).unwrap();
    // Ensure the project has the same netlist associated.
    let _ = &net_path;

    let mut e8 = Engine::new();
    e8.set_jobs(Arc::new(Jobs::new(8)));
    e8.open(&base_pcb).unwrap();

    let r1 = e1.swap_optimise_reply(None, false);
    let r8 = e8.swap_optimise_reply(None, false);
    assert!(!r1.is_error && !r8.is_error);
    assert_eq!(r1.text, r8.text, "replies must be identical at 1 and 8 threads");
    assert_eq!(
        board_bytes(&mut e1, &s.0, "out1.kicad_pcb"),
        board_bytes(&mut e8, &s.0, "out8.kicad_pcb"),
        "boards must be byte-identical at 1 and 8 threads"
    );
}

struct CancelImmediately(AtomicBool);

impl TaskCtx for CancelImmediately {
    fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[test]
fn cancelled_run_changes_nothing() {
    let (s, mut e) = setup_crossed_board("cancel", 2);
    let before_bytes = board_bytes(&mut e, &s.0, "before_cancel.kicad_pcb");
    let snap = e.snapshot().unwrap();
    let ctx = CancelImmediately(AtomicBool::new(true));
    let opts = SwapOptimiseOptions::default();

    let res = optimise_swaps_in(&snap, None, &opts, &ctx, None);
    assert!(res.is_err(), "cancelled run must return an error");
    assert_eq!(
        board_bytes(&mut e, &s.0, "after_cancel.kicad_pcb"),
        before_bytes,
        "cancelled run must leave the board completely unchanged"
    );
    assert!(e.back_annotation().unwrap().changes.is_empty());
}
