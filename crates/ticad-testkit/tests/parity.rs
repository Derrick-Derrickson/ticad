use ticad_engine::command::{Params, Value};
use ticad_testkit::{corpus, parity, parity_with_tl};

fn move_u1() -> Params {
    Params::new().text("ref", "U1").with("x", Value::Text("12.5".into())).with("y", Value::Text("30".into())).with("rotation", Value::Angle(90.0))
}

#[test]
fn parity_helper_passes_for_place_move() {
    let board = corpus("pic_programmer");
    let saved = parity(&board, "place.move", move_u1());
    assert!(!saved.is_empty());
}

#[test]
#[should_panic(expected = "tl")]
fn parity_helper_detects_a_divergent_front_end() {
    let board = corpus("pic_programmer");
    // A tl alias that moves the footprint to a different x must fail the comparison.
    parity_with_tl(&board, "place.move", move_u1(), |_, _| "mv U1 x=13 y=30 rotation=90".into());
}
