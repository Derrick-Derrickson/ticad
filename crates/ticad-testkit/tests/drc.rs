use std::panic::{catch_unwind, AssertUnwindSafe};

use ticad_drc::DRC_EPSILON;
use ticad_model::units::Nm;
use ticad_model::Board;
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::drc::{expect_none, expect_one, kicad_agrees};

const CLEARANCE_NM: Nm = 200_000;
const TRACK_W_MM: f64 = 0.25;
const TRACK_W_NM: Nm = 250_000;

/// Build a 2-layer board with two pads on different nets and two parallel tracks
/// whose edge-to-edge gap is `gap_nm`.
fn board_with_track_gap(gap_nm: Nm) -> Board {
    let center_sep_mm = (TRACK_W_NM + gap_nm) as f64 / 1_000_000.0;
    let y_a = 10.0;
    let y_b = y_a + center_sep_mm;
    let engine = BoardBuilder::new()
        .outline(0.0, 0.0, 40.0, 30.0)
        .smd2("R1", 10.0, 20.0)
        .smd2("R2", 30.0, 20.0)
        .net("NET_A", &[("R1", "1")])
        .net("NET_B", &[("R2", "1")])
        // Connect R1.1 (x=9.0, y=20.0) to track A, and R2.1 (x=29.0, y=20.0) to track B,
        // so there are no unconnected_items violations either.
        .track("NET_A", "F.Cu", 9.0, 20.0, 9.0, y_a, TRACK_W_MM)
        .track("NET_A", "F.Cu", 9.0, y_a, 25.0, y_a, TRACK_W_MM)
        .track("NET_B", "F.Cu", 29.0, 20.0, 29.0, y_b, TRACK_W_MM)
        .track("NET_B", "F.Cu", 10.0, y_b, 29.0, y_b, TRACK_W_MM)
        .build();
    engine.board().expect("open board").clone()
}

/// Build a board with two separate clearance violations.
fn board_with_two_violations() -> Board {
    let engine = BoardBuilder::new()
        .outline(0.0, 0.0, 40.0, 30.0)
        .smd2("R1", 10.0, 20.0)
        .smd2("R2", 30.0, 20.0)
        .net("NET_A", &[("R1", "1")])
        .net("NET_B", &[("R2", "1")])
        // Violation 1 at y ~ 10 mm
        .track("NET_A", "F.Cu", 10.0, 10.0, 15.0, 10.0, TRACK_W_MM)
        .track("NET_B", "F.Cu", 10.0, 10.3, 15.0, 10.3, TRACK_W_MM)
        // Violation 2 at y ~ 25 mm (far from violation 1)
        .track("NET_A", "F.Cu", 10.0, 25.0, 15.0, 25.0, TRACK_W_MM)
        .track("NET_B", "F.Cu", 10.0, 25.3, 15.0, 25.3, TRACK_W_MM)
        .build();
    engine.board().expect("open board").clone()
}

#[test]
fn expect_helpers_fail_on_wrong_count() {
    let eps = DRC_EPSILON as Nm;
    // Just legal: within DRC_EPSILON of the 0.20 mm clearance rule.
    let legal = board_with_track_gap(CLEARANCE_NM - eps + 100);
    // One violation: clearly below clearance - DRC_EPSILON.
    let one = board_with_track_gap(CLEARANCE_NM - eps - 1_000);
    // Two violations.
    let two = board_with_two_violations();

    // Valid expectations succeed.
    expect_none("clearance", &legal);
    expect_one("clearance", &one);

    // Wrong count: expect_one on 0 violations fails.
    assert!(
        catch_unwind(AssertUnwindSafe(|| expect_one("clearance", &legal))).is_err(),
        "expect_one should panic when 0 violations are present"
    );

    // Wrong count: expect_none on 1 violation fails.
    assert!(
        catch_unwind(AssertUnwindSafe(|| expect_none("clearance", &one))).is_err(),
        "expect_none should panic when 1 violation is present"
    );

    // Wrong count: expect_one on 2 violations fails.
    assert!(
        catch_unwind(AssertUnwindSafe(|| expect_one("clearance", &two))).is_err(),
        "expect_one should panic when 2 violations are present"
    );

    // Wrong count: expect_none on 2 violations fails.
    assert!(
        catch_unwind(AssertUnwindSafe(|| expect_none("clearance", &two))).is_err(),
        "expect_none should panic when 2 violations are present"
    );
}

#[test]
fn kicad_agrees_skips_cleanly_without_kicad() {
    let eps = DRC_EPSILON as Nm;
    let legal = board_with_track_gap(CLEARANCE_NM - eps + 100);
    let one = board_with_track_gap(CLEARANCE_NM - eps - 1_000);

    kicad_agrees(&legal, "clearance");
    kicad_agrees(&one, "clearance");
}
