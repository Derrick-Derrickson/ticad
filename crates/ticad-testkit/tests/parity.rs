use ticad_engine::command::{Params, Value};
use ticad_testkit::{corpus, parity, parity_with_tl};

fn move_u1() -> Params {
    Params::new().text("reference", "U1").with("x", Value::Text("12.5".into())).with("y", Value::Text("30".into())).with("rotation", Value::Angle(90.0))
}

#[test]
fn parity_helper_passes_for_place_move() {
    let board = corpus("pic_programmer");
    let saved = parity(&board, "place.move", move_u1());
    assert!(!saved.is_empty());
}

#[test]
#[should_panic(expected = "tl: saved board differs")]
fn parity_helper_detects_a_divergent_front_end() {
    let board = corpus("pic_programmer");
    // A tl line that moves the footprint to a different x is accepted by tl and must fail the
    // comparison with the saved-board message, not a refusal.
    parity_with_tl(&board, "place.move", move_u1(), |_, _| "place.move U1 13 30 90".into());
}
