//! Reference planes of each signal layer (REQ_RTE_171, T3.046).

use ticad_core::ops::BoardPart;
use ticad_core::ops_codec::{decode_ops, encode_ops};
use ticad_core::Op;
use ticad_model::stack::{ReferenceOverride, StackKind, NO_REFERENCE};
use ticad_model::{Board, LayerId, Nm};
use ticad_signal::delay::velocity;
use ticad_signal::{reference_planes, ReferencePlane, ReferencePlanes};

/// Six copper layers: planes on In1 (`power`) and In3 (`mixed`), signal layers elsewhere.
const SIX: &str = r#"(0 "F.Cu" signal) (4 "In1.Cu" power) (6 "In2.Cu" signal) (8 "In3.Cu" mixed) (10 "In4.Cu" signal) (2 "B.Cu" signal)"#;
/// Two signal layers and no plane.
const TWO: &str = r#"(0 "F.Cu" signal) (2 "B.Cu" signal)"#;

fn load_with_tree(copper: &str, tag: &str) -> (Board, ticad_sexpr::Sexpr) {
    let pcb = format!(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers {copper} (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n)\n"
    );
    let dir = std::env::temp_dir().join(format!("ticad-sig-refplane-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("refplane.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap()
}

/// The six-layer board with dielectric `n` (from the top, 1-based) `n` * 100 um thick, so every
/// height names the dielectrics it was summed from.
fn six(tag: &str) -> Board {
    let mut b = load_with_tree(SIX, tag).0;
    let mut n = 0;
    for l in b.stack.layers.iter_mut().filter(|l| l.kind == StackKind::Dielectric) {
        n += 1;
        l.slab.thickness = n * 100_000;
    }
    assert_eq!(n, 5);
    b
}

fn id(name: &str) -> LayerId {
    LayerId::from_name(name).unwrap()
}

fn planes(b: &Board, layer: &str) -> ReferencePlanes {
    reference_planes(&b.stack, &b.layers, id(layer))
}

fn plane(layer: &str, height: Nm) -> Option<ReferencePlane> {
    Some(ReferencePlane { layer: id(layer), height })
}

fn set_kind(b: &mut Board, layer: &str, kind: &str) {
    let l = id(layer);
    b.layers.iter_mut().find(|d| d.id == l).unwrap().kind = kind.to_owned();
}

// req: REQ_RTE_171
#[test]
fn req_rte_171_microstrip_has_one_reference_stripline_two() {
    let b = six("a");
    // Microstrip: only the plane below.
    assert_eq!(planes(&b, "F.Cu"), ReferencePlanes { above: None, below: plane("In1.Cu", 100_000) });
    // Stripline between a `power` plane and a `mixed` layer.
    assert_eq!(planes(&b, "In2.Cu"), ReferencePlanes { above: plane("In1.Cu", 200_000), below: plane("In3.Cu", 300_000) });
    // Signal layers between are passed over, and their dielectrics add to the height.
    assert_eq!(planes(&b, "In4.Cu"), ReferencePlanes { above: plane("In3.Cu", 400_000), below: None });
    assert_eq!(planes(&b, "B.Cu"), ReferencePlanes { above: plane("In3.Cu", 900_000), below: None });
    // A plane layer does not reference itself.
    assert_eq!(planes(&b, "In1.Cu"), ReferencePlanes { above: None, below: plane("In3.Cu", 500_000) });
    // A jumper layer is neither plane nor mixed.
    let mut b = b;
    set_kind(&mut b, "In1.Cu", "jumper");
    assert_eq!(planes(&b, "F.Cu"), ReferencePlanes { above: None, below: plane("In3.Cu", 600_000) });
}

// req: REQ_RTE_171
#[test]
fn req_rte_171_override_replaces_derived_plane() {
    let mut b = six("b");
    let derived = planes(&b, "In2.Cu");
    let over = |above: Option<&str>, below: Option<&str>| ReferenceOverride { above: above.map(str::to_owned), below: below.map(str::to_owned) };

    // One side replaced, by any copper layer on that side; the other stays derived.
    b.stack.reference_override.insert("In2.Cu".into(), over(Some("F.Cu"), None));
    assert_eq!(planes(&b, "In2.Cu"), ReferencePlanes { above: plane("F.Cu", 300_000), below: derived.below });
    // Only the named layer is affected.
    assert_eq!(planes(&b, "In4.Cu").above, plane("In3.Cu", 400_000));
    // `none` removes a side.
    b.stack.reference_override.insert("In2.Cu".into(), over(None, Some(NO_REFERENCE)));
    assert_eq!(planes(&b, "In2.Cu"), ReferencePlanes { above: derived.above, below: None });
    // A layer that is not on that side of the stack (or not in it) is ignored.
    for stale in ["B.Cu", "In2.Cu", "In30.Cu"] {
        b.stack.reference_override.insert("In2.Cu".into(), over(Some(stale), None));
        assert_eq!(planes(&b, "In2.Cu"), derived, "{stale}");
    }

    // The override is stored in the stack: saved with the board and carried by the journal codec.
    let (src, mut root) = load_with_tree(SIX, "c");
    let mut stored = src.clone();
    stored.stack.reference_override.insert("In2.Cu".into(), over(Some("F.Cu"), Some(NO_REFERENCE)));
    stored.stack.reference_override.insert("In4.Cu".into(), over(None, Some("B.Cu")));
    assert_ne!(stored.stack, src.stack);
    ticad_model::stack::write(&stored, &mut root).unwrap();
    let mut back = src;
    ticad_model::stack::read(&mut back, &root, 1_600_000);
    assert_eq!(back.stack.reference_override, stored.stack.reference_override);

    let ops = vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stored.stack.clone())))];
    assert_eq!(decode_ops(&encode_ops(&ops).unwrap()).unwrap(), ops);
}

// req: REQ_RTE_171
#[test]
fn req_rte_171_recorded_per_layer_and_recomputed_on_stack_change() {
    let mut b = six("d");
    let before = planes(&b, "In2.Cu");
    assert_eq!(before.above, plane("In1.Cu", 200_000));

    // A dielectric thickness change moves the height.
    let d2 = b.stack.layers.iter().position(|l| l.name == "dielectric 2").unwrap();
    b.stack.layers[d2].slab.thickness = 250_000;
    assert_eq!(planes(&b, "In2.Cu").above, plane("In1.Cu", 250_000));

    // A layer type change moves the plane.
    set_kind(&mut b, "In1.Cu", "signal");
    assert_eq!(planes(&b, "In2.Cu").above, None);
    assert_eq!(planes(&b, "F.Cu").below, plane("In3.Cu", 100_000 + 250_000 + 300_000));

    // Removing a copper layer from the stack removes it as a reference.
    let in3 = b.stack.layers.iter().position(|l| l.name == "In3.Cu").unwrap();
    b.stack.layers.remove(in3);
    assert_eq!(planes(&b, "In2.Cu").below, None);

    // The delay model takes its dielectric heights from the reference planes: on F.Cu the
    // dielectrics down to the plane count, not only the first one.
    let mut b = six("e");
    set_kind(&mut b, "In1.Cu", "signal");
    let d2 = b.stack.layers.iter().position(|l| l.name == "dielectric 2").unwrap();
    b.stack.layers[d2].slab.epsilon_r = Some(3.0);
    let far = velocity(&b.stack, &b.layers, LayerId::F_CU);
    // Plane on In3: 100 um of 4.5, 200 um of 3.0 and 300 um of 4.5, then air.
    let er = (100.0 * 4.5 + 200.0 * 3.0 + 300.0 * 4.5) / 600.0;
    assert!((far.er_eff - (er + 1.0) / 2.0).abs() < 1e-12, "{far:?}");
    set_kind(&mut b, "In1.Cu", "power");
    assert!((velocity(&b.stack, &b.layers, LayerId::F_CU).er_eff - (4.5 + 1.0) / 2.0).abs() < 1e-12);
}

// req: REQ_RTE_171
#[test]
fn req_rte_171_layer_without_reference_reported() {
    let b = load_with_tree(TWO, "f").0;
    for layer in ["F.Cu", "B.Cu"] {
        let p = planes(&b, layer);
        assert_eq!(p, ReferencePlanes { above: None, below: None }, "{layer}");
        assert!(p.is_unreferenced(), "{layer}");
    }
    // Without a plane the delay model still uses the dielectric next to the layer.
    assert!((velocity(&b.stack, &b.layers, LayerId::F_CU).er_eff - 2.75).abs() < 1e-12);
    // A layer the stack does not hold has no reference either.
    assert!(planes(&b, "In1.Cu").is_unreferenced());
    assert!(!planes(&six("g"), "F.Cu").is_unreferenced());
}
