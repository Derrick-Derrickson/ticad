//! Acceptance and unit tests for T2.573: automatic pin and gate swap optimisation (REQ_BRD_190).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_core::jobs::{JobTasks, Jobs};
use ticad_core::Op;
use ticad_engine::eco::swap_optimise::{
    format_optimise_reply, optimise_swaps_in, SwapOptimiseOptions,
};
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

    // Every swap is recorded in the back-annotation log and matches the reply count.
    let cl = e.back_annotation().unwrap();
    assert!(!cl.changes.is_empty(), "back-annotation log must record swaps");
    let reply_swaps: usize = reply
        .text
        .strip_prefix("optimised swaps: ")
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .expect("reply must start with 'optimised swaps: <N>'");
    assert_eq!(
        e.board().unwrap().swap_log.len(),
        reply_swaps,
        "logged swap count ({}) must equal reply count ({reply_swaps}): {}",
        e.board().unwrap().swap_log.len(),
        reply.text
    );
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

    // Non-swappable pins (7=GND, 8=VCC) were not touched, and crossed connections are uncrossed.
    let b = e.board().unwrap();
    let u1 = b.footprints.iter().find(|f| f.reference == "U1").unwrap();
    let r1 = b.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!(b.net_name(pad(u1, "7").net), "GND");
    assert_eq!(b.net_name(pad(u1, "8").net), "VCC");
    // R1 (at x=-10) has pad 1 on the left (-X) and pad 2 on the right (+X);
    // U1 pads 1..3 are on the left (-X) and pads 4..6 are on the right (+X).
    // Verify U1's OUT_1 (connected to R2 at +X) is on Gate B (pins 4..6) and
    // R3's nets (SIG_4, OUT_2 at -X) are on Gate A (pins 1..3), and R1's pads
    // are oriented to minimise distance to U1's pins.
    assert!(
        ["4", "5", "6"].iter().any(|p| b.net_name(pad(u1, p).net) == "OUT_1"),
        "OUT_1 (to R2 at +X) should be on Gate B (right side of U1)"
    );
    assert!(
        ["1", "2", "3"].iter().any(|p| b.net_name(pad(u1, p).net) == "OUT_2"),
        "OUT_2 (to R3 at -X) should be on Gate A (left side of U1)"
    );
    assert_ne!(
        b.net_name(pad(r1, "1").net),
        b.net_name(pad(r1, "2").net),
        "R1 pads must remain on distinct nets"
    );
    let r1_p1_net = b.net_name(pad(r1, "1").net);
    let r1_p2_net = b.net_name(pad(r1, "2").net);
    let u1_p1_pos = u1.pads.iter().find(|p| b.net_name(p.net) == r1_p1_net).unwrap().pos;
    let u1_p2_pos = u1.pads.iter().find(|p| b.net_name(p.net) == r1_p2_net).unwrap().pos;
    let current_r1_dist = pad(r1, "1").pos.dist(u1_p1_pos) + pad(r1, "2").pos.dist(u1_p2_pos);
    let swapped_r1_dist = pad(r1, "2").pos.dist(u1_p1_pos) + pad(r1, "1").pos.dist(u1_p2_pos);
    assert!(
        current_r1_dist <= swapped_r1_dist + 1.0,
        "R1 connections must not be crossed (current={current_r1_dist}, swapped={swapped_r1_dist})"
    );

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
    let before_bytes = std::fs::read(&base_pcb).unwrap();
    let net_path = s.0.join("board.net");

    let mut e1 = Engine::new();
    e1.set_jobs(Arc::new(Jobs::new(1)));
    e1.open(&base_pcb).unwrap();
    e1.import_netlist_with(&net_path, &[s.0.join("libs")]).unwrap();

    let mut e8 = Engine::new();
    e8.set_jobs(Arc::new(Jobs::new(8)));
    e8.open(&base_pcb).unwrap();
    e8.import_netlist_with(&net_path, &[s.0.join("libs")]).unwrap();

    let r1 = e1.swap_optimise_reply(None, false);
    let r8 = e8.swap_optimise_reply(None, false);
    assert!(!r1.is_error && !r8.is_error, "r1={} r8={}", r1.text, r8.text);
    assert!(
        !r1.text.contains("0 swap(s)"),
        "expected at least one swap, got: {}",
        r1.text
    );
    assert_eq!(r1.text, r8.text, "replies must be identical at 1 and 8 threads");
    let out1_bytes = board_bytes(&mut e1, &s.0, "out1.kicad_pcb");
    let out8_bytes = board_bytes(&mut e8, &s.0, "out8.kicad_pcb");
    assert_ne!(out1_bytes, before_bytes, "swap.optimise must actually change the board");
    assert_eq!(
        out1_bytes, out8_bytes,
        "boards must be byte-identical at 1 and 8 threads"
    );
}

struct CancelAfterN {
    inner: JobTasks,
    polls: AtomicUsize,
    limit: usize,
}

impl TaskCtx for CancelAfterN {
    fn cancelled(&self) -> bool {
        if self.inner.cancelled() {
            return true;
        }
        self.polls.fetch_add(1, Ordering::Relaxed) >= self.limit
    }
}

#[test]
fn cancelled_run_changes_nothing() {
    let (s, mut e) = setup_crossed_board("cancel", 2);
    let before_bytes = board_bytes(&mut e, &s.0, "before_cancel.kicad_pcb");
    let before_rev = e.s().unwrap().rev();
    let before_undo_depth = e.s().unwrap().history().len();
    let before_cl = e.back_annotation().unwrap().changes.clone();

    let reply = e.swap_optimise_reply_with_wrap(
        None,
        false,
        Some(Arc::new(|inner| {
            Box::new(CancelAfterN {
                inner,
                polls: AtomicUsize::new(0),
                limit: 5,
            })
        })),
    );
    assert!(reply.is_error, "cancelled run must return an error reply: {}", reply.text);
    assert!(
        reply.text.contains("cancelled"),
        "reply must say the run was cancelled: {}",
        reply.text
    );
    assert_eq!(
        board_bytes(&mut e, &s.0, "after_cancel.kicad_pcb"),
        before_bytes,
        "cancelled run must leave the board bytes completely unchanged"
    );
    assert_eq!(e.s().unwrap().rev(), before_rev, "rev must be unchanged");
    assert_eq!(
        e.s().unwrap().history().len(),
        before_undo_depth,
        "undo depth must be unchanged"
    );
    assert_eq!(
        e.back_annotation().unwrap().changes,
        before_cl,
        "back-annotation log must be unchanged"
    );
}

#[test]
fn single_pass_applies_multiple_swaps_and_reports_pass_limit() {
    let (_s, e) = setup_crossed_board("pass_limit", 1);
    let snap = e.snapshot().unwrap();
    let nl = ticad_engine::structure::parse_netlist(NETLIST_CROSSED).unwrap();
    let opts = SwapOptimiseOptions {
        references: None,
        routed: false,
        max_passes: 1,
    };
    let res = optimise_swaps_in(&snap, Some(&nl), &opts, &ticad_model::par::NoCtx, None).unwrap();
    assert!(
        res.swaps >= 2,
        "expected multiple swaps in a single greedy pass, got {}",
        res.swaps
    );
    assert!(res.limit_reached, "max_passes=1 with changes should report limit_reached");
    let reply = format_optimise_reply(&res);
    assert!(
        reply.contains("pass limit reached"),
        "reply must report when pass limit cut the run short: {reply}"
    );
}
