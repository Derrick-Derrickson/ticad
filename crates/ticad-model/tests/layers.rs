//! T1.018: layer names, user layers, pairing and the absolute origin.

use ticad_model::layer::{self, Origins};
use ticad_model::*;
use ticad_sexpr::{parse, Sexpr};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "Top Silk") (7 "B.SilkS" user)))"#;

fn load_text(root: &Sexpr) -> Board {
    read::from_sexpr(root).unwrap()
}

fn reload(b: &Board, mut root: Sexpr) -> Board {
    layer::write_ext(b, &mut root).unwrap();
    let text = ticad_sexpr::to_compact(&root);
    load_text(&parse(&text).unwrap())
}

// req: REQ_BRD_031
#[test]
fn req_brd_031_user_layer_names_in_replies_and_outputs() {
    let root = parse(BOARD).unwrap();
    let mut b = load_text(&root);
    assert_eq!(b.layer_name(LayerId::F_SILKS), "Top Silk");
    b.set_layer_name(LayerId::F_CU, "Signal Top").unwrap();
    let d = b.layers.iter().find(|d| d.id == LayerId::F_CU).unwrap();
    assert_eq!(d.to_string(), "Signal Top");
    assert_eq!(b.layer_name(LayerId::B_CU), "B.Cu");
    // canonical names still parse, as do user names
    assert_eq!(b.layer_by_name("F.Cu"), Some(LayerId::F_CU));
    assert_eq!(b.layer_by_name("Signal Top"), Some(LayerId::F_CU));
    assert_eq!(b.set_layer_name(LayerId::B_CU, "Signal Top"), Err(layer::LayerError::NameInUse("Signal Top".into())));
    let b2 = reload(&b, root);
    assert_eq!(b2.layer_name(LayerId::F_CU), "Signal Top");
}

// req: REQ_BRD_055
#[test]
fn req_brd_055_user_layers_with_function() {
    let root = parse(BOARD).unwrap();
    let mut b = load_text(&root);
    let m1 = b.add_user_layer("Assembly", "assembly drawing").unwrap();
    let m2 = b.add_user_layer("Keepout Note", "mechanical note").unwrap();
    assert_ne!(m1, m2);
    let b2 = reload(&b, root);
    for (id, name, f) in [(m1, "Assembly", "assembly drawing"), (m2, "Keepout Note", "mechanical note")] {
        let d = b2.layers.iter().find(|d| d.id == id).unwrap();
        assert_eq!((d.name().as_str(), d.function.as_deref()), (name, Some(f)));
    }
    assert_eq!(b2.layer_by_name("Assembly"), Some(m1));
}

// req: REQ_BRD_056
#[test]
fn req_brd_056_layer_pairs_swap_on_flip() {
    let root = parse(BOARD).unwrap();
    let mut b = load_text(&root);
    assert_eq!(b.flipped(LayerId::F_SILKS), LayerId::B_SILKS);
    let a = b.add_user_layer("Top Note", "front note").unwrap();
    let c = b.add_user_layer("Bottom Note", "back note").unwrap();
    assert_eq!(b.flipped(a), a);
    b.set_layer_pair(a, c);
    assert_eq!((b.flipped(a), b.flipped(c)), (c, a));
    let b2 = reload(&b, root);
    assert_eq!(b2.flipped(a), c);
    assert_eq!(b2.flipped(LayerId::F_CU), LayerId::B_CU);
}

// req: REQ_BRD_063
#[test]
fn req_brd_063_absolute_origin_cannot_move() {
    let root = parse(BOARD).unwrap();
    let mut b = load_text(&root);
    let before = b.clone();
    b.origins = Origins { grid: Point { x: 1_000_000, y: 2_000_000 }, aux: Point { x: -5, y: 7 }, drill: Point { x: 3, y: 3 } };
    assert_eq!(b.tracks, before.tracks);
    assert_eq!(b.footprints.len(), before.footprints.len());
    let b2 = reload(&b, root);
    assert_eq!(b2.origins, b.origins);
    assert_eq!(Origins::ABSOLUTE, Point::default());
}
