use ticad_core::Op;
use ticad_model::integrity::check_integrity;
use ticad_model::units::Point;
use ticad_testkit::boards::{assert_drc_clean, assert_undo_restores, BoardBuilder, FootprintShape};
use ticad_testkit::saved_bytes;

fn sample_board() -> BoardBuilder {
    BoardBuilder::new()
        .layers(4)
        .planes(&["In1.Cu", "In2.Cu"])
        .outline(0.0, 0.0, 80.0, 60.0)
        .smd2("R1", 15.0, 20.0)
        .soic("U1", 8, 35.0, 25.0)
        .header("J1", 4, 60.0, 25.0)
        .bga("U2", 4, 4, 35.0, 45.0)
        .net("SIG", &[("R1", "1"), ("U1", "1")])
        .net("GND", &[("R1", "2"), ("J1", "1")])
        .track("SIG", "F.Cu", 14.0, 20.0, 14.0, 23.095, 0.25)
        .track("SIG", "F.Cu", 14.0, 23.095, 32.3, 23.095, 0.25)
        .track("GND", "F.Cu", 16.0, 20.0, 16.0, 14.0, 0.25)
        .via("GND", 16.0, 14.0, 0.6, 0.3)
        .track("GND", "B.Cu", 16.0, 14.0, 60.0, 21.19, 0.25)
        .zone("GND", &["In1.Cu"], Some((5.0, 5.0, 75.0, 55.0)))
        .rule_area(&["F.Cu"], Some((65.0, 5.0, 75.0, 15.0)), &["tracks=no", "vias=no"])
}

#[test]
fn fixture_board_passes_integrity_check() {
    let mut engine = sample_board().build();
    let findings = check_integrity(engine.board().expect("open board"));
    assert!(findings.is_empty(), "expected no integrity findings, got: {findings:?}");
    assert_drc_clean(&mut engine);

    let before = saved_bytes(&mut engine);
    engine
        .apply(vec![Op::PlaceFootprint {
            reference: "R1".into(),
            pos: Point::mm(18.0, 20.0),
            angle: 0.0,
        }])
        .expect("move footprint");
    assert_undo_restores(&mut engine, &before);
}

#[test]
fn fixture_board_is_byte_deterministic() {
    let mut a = sample_board().build();
    let mut b = sample_board().build();
    assert_eq!(saved_bytes(&mut a), saved_bytes(&mut b));
}

#[test]
#[should_panic(expected = "expected clean DRC")]
fn assert_drc_clean_fails_on_a_known_violation() {
    let mut engine = BoardBuilder::new()
        .outline(0.0, 0.0, 40.0, 30.0)
        .footprint("R1", FootprintShape::Smd2, 10.0, 15.0)
        .footprint("R2", FootprintShape::Smd2, 30.0, 15.0)
        .net("NET_A", &[("R1", "1")])
        .net("NET_B", &[("R2", "1")])
        // Two parallel tracks 0.1 mm center-to-center (width 0.25 mm -> overlapping!),
        // violating the default 0.2 mm clearance.
        .track("NET_A", "F.Cu", 10.0, 10.0, 25.0, 10.0, 0.25)
        .track("NET_B", "F.Cu", 10.0, 10.1, 25.0, 10.1, 0.25)
        .build();
    assert_drc_clean(&mut engine);
}

#[test]
fn concurrent_board_builds_keep_distinct_uuids() {
    let handles: Vec<_> = (0..12)
        .map(|_| {
            std::thread::spawn(|| {
                let engine = sample_board().build();
                let findings = check_integrity(engine.board().expect("open board"));
                assert!(findings.is_empty(), "expected no integrity findings, got: {findings:?}");
            })
        })
        .collect();
    for h in handles {
        h.join().expect("board builder thread panicked");
    }
}
