use ticad_edit::prefs::{PrefValue, SettingDef};
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_testkit::{corpus, parity, parity_reply_run, parity_with_tl, standard_registry};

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

fn prefs_registry() -> Registry {
    let r = standard_registry();
    r.prefs()
        .register_schema(|schema| {
            schema
                .register(SettingDef::new(
                    "display.anti_alias",
                    "Display",
                    "Anti-aliasing",
                    "Smooth edges on the 2D board canvas.",
                    PrefValue::Bool(true),
                ))
                .expect("register test preference");
        })
        .expect("register preference schema");
    r
}

#[test]
fn prefs_commands_are_at_parity() {
    let board = corpus("pic_programmer");
    let get_reply = parity_reply_run(
        &prefs_registry,
        &board,
        &[],
        "prefs.get",
        Params::new().text("path", "display.anti_alias"),
    );
    assert_eq!(get_reply, "true");

    let set_reply = parity_reply_run(
        &prefs_registry,
        &board,
        &[],
        "prefs.set",
        Params::new().text("path", "display.anti_alias").text("value", "false"),
    );
    assert_eq!(set_reply, "display.anti_alias = false");

    let reset_reply = parity_reply_run(
        &prefs_registry,
        &board,
        &[],
        "prefs.reset",
        Params::new().text("path", "display.anti_alias"),
    );
    assert_eq!(reset_reply, "reset display.anti_alias");
}
