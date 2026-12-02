use ticad_edit::appearance::{
    Appearance, Color, EmphasisMode, FillMode, ObjectClass, ZoneDisplayMode,
};
use ticad_model::LayerId;

#[test]
fn appearance_round_trips_toml() {
    let mut app = Appearance::default();
    app.set_active_layer(LayerId::B_CU);
    app.set_layer_visible(LayerId::F_CU, false);
    app.set_layer_visible(LayerId::inner(1), true);
    app.set_layer_order(vec![
        LayerId::B_CU,
        LayerId::inner(1),
        LayerId::F_CU,
        LayerId::EDGE_CUTS,
    ]);
    app.set_layer_opacity(LayerId::F_CU, 0.5);
    app.set_layer_opacity(LayerId::B_CU, 0.85);
    app.set_class_visible(ObjectClass::Ratsnest, false);
    app.set_class_opacity(ObjectClass::Zone, 0.4);
    app.set_class_fill_mode(ObjectClass::Track, FillMode::Outline);
    app.set_class_fill_mode(ObjectClass::PadFront, FillMode::Outline);
    app.set_emphasis_mode(EmphasisMode::Dim);
    app.set_emphasis_dim_factor(0.3);
    app.set_zone_display(ZoneDisplayMode::Outline);
    app.set_theme_name("standard-light");
    app.set_net_color("GND", Color::rgb(0, 200, 120));
    app.set_net_color("VCC_3V3", Color::rgba(255, 80, 40, 220));
    app.set_net_class_color("Power", Color::rgb(220, 40, 40));

    let serialized = app.to_toml_string().expect("serialize appearance to TOML");
    let deserialized = Appearance::from_toml_str(&serialized).expect("deserialize appearance");

    assert_eq!(deserialized, app);

    // Deterministic serialisation order: serialising again produces the exact same string.
    let serialized_again = deserialized
        .to_toml_string()
        .expect("re-serialize appearance to TOML");
    assert_eq!(serialized_again, serialized);
}

#[test]
fn appearance_revision_changes_only_on_change() {
    let mut app = Appearance::default();
    let rev0 = app.revision();

    // Setting the same active layer does not bump revision.
    assert!(!app.set_active_layer(app.active_layer()));
    assert_eq!(app.revision(), rev0);

    // Changing active layer bumps revision.
    assert!(app.set_active_layer(LayerId::B_CU));
    let rev1 = app.revision();
    assert!(rev1 > rev0);

    // Setting it to B_CU again does not bump revision.
    assert!(!app.set_active_layer(LayerId::B_CU));
    assert_eq!(app.revision(), rev1);

    // Layer visibility: no-op vs change.
    let f_cu_vis = app.is_layer_visible(LayerId::F_CU);
    assert!(!app.set_layer_visible(LayerId::F_CU, f_cu_vis));
    assert_eq!(app.revision(), rev1);

    assert!(app.set_layer_visible(LayerId::F_CU, !f_cu_vis));
    let rev2 = app.revision();
    assert!(rev2 > rev1);
    assert!(!app.set_layer_visible(LayerId::F_CU, !f_cu_vis));
    assert_eq!(app.revision(), rev2);

    // Object class visibility: no-op vs change.
    assert!(!app.set_class_visible(ObjectClass::Track, true));
    assert_eq!(app.revision(), rev2);
    assert!(app.set_class_visible(ObjectClass::Track, false));
    let rev3 = app.revision();
    assert!(rev3 > rev2);

    // Opacity: no-op vs change.
    assert!(!app.set_layer_opacity(LayerId::F_CU, 1.0));
    assert_eq!(app.revision(), rev3);
    assert!(app.set_layer_opacity(LayerId::F_CU, 0.6));
    let rev4 = app.revision();
    assert!(rev4 > rev3);
    assert!(!app.set_layer_opacity(LayerId::F_CU, 0.6));
    assert_eq!(app.revision(), rev4);

    assert!(!app.set_class_opacity(ObjectClass::Via, 1.0));
    assert_eq!(app.revision(), rev4);
    assert!(app.set_class_opacity(ObjectClass::Via, 0.25));
    let rev5 = app.revision();
    assert!(rev5 > rev4);

    // Fill mode: no-op vs change.
    assert!(!app.set_class_fill_mode(ObjectClass::Track, FillMode::Filled));
    assert_eq!(app.revision(), rev5);
    assert!(app.set_class_fill_mode(ObjectClass::Track, FillMode::Outline));
    let rev6 = app.revision();
    assert!(rev6 > rev5);

    // Emphasis mode & zone display: no-op vs change.
    assert!(!app.set_emphasis_mode(EmphasisMode::Normal));
    assert_eq!(app.revision(), rev6);
    assert!(app.set_emphasis_mode(EmphasisMode::Hide));
    let rev7 = app.revision();
    assert!(rev7 > rev6);

    assert!(!app.set_zone_display(ZoneDisplayMode::Filled));
    assert_eq!(app.revision(), rev7);
    assert!(app.set_zone_display(ZoneDisplayMode::Hidden));
    let rev8 = app.revision();
    assert!(rev8 > rev7);

    // Theme name: no-op vs change.
    let current_theme = app.theme_name().to_owned();
    assert!(!app.set_theme_name(&current_theme));
    assert_eq!(app.revision(), rev8);
    assert!(app.set_theme_name("high-contrast"));
    let rev9 = app.revision();
    assert!(rev9 > rev8);

    // Net colour: add, no-op, update, remove, remove missing.
    assert!(app.set_net_color("GND", Color::rgb(10, 20, 30)));
    let rev10 = app.revision();
    assert!(rev10 > rev9);
    assert!(!app.set_net_color("GND", Color::rgb(10, 20, 30)));
    assert_eq!(app.revision(), rev10);
    assert!(app.remove_net_color("GND"));
    let rev11 = app.revision();
    assert!(rev11 > rev10);
    assert!(!app.remove_net_color("GND"));
    assert_eq!(app.revision(), rev11);
}

#[test]
fn two_views_hold_independent_appearances() {
    let mut view_a = Appearance::default();
    let mut view_b = Appearance::default();

    view_a.set_active_layer(LayerId::F_CU);
    view_a.set_emphasis_mode(EmphasisMode::Dim);
    view_a.set_theme_name("standard-dark");

    view_b.set_active_layer(LayerId::B_CU);
    view_b.set_emphasis_mode(EmphasisMode::Hide);
    view_b.set_theme_name("standard-light");
    view_b.set_class_fill_mode(ObjectClass::Track, FillMode::Outline);

    assert_ne!(view_a, view_b);
    assert_eq!(view_a.active_layer(), LayerId::F_CU);
    assert_eq!(view_b.active_layer(), LayerId::B_CU);
    assert_eq!(view_a.emphasis_mode(), EmphasisMode::Dim);
    assert_eq!(view_b.emphasis_mode(), EmphasisMode::Hide);
    assert_eq!(view_a.class_fill_mode(ObjectClass::Track), FillMode::Filled);
    assert_eq!(view_b.class_fill_mode(ObjectClass::Track), FillMode::Outline);
}
