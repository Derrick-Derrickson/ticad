//! Impedance profiles and impedance-driven geometry (REQ_BRD_038, REQ_BRD_039, T3.109).

use ticad_core::ops::BoardPart;
use ticad_core::ops_codec::{decode_ops, encode_ops};
use ticad_core::Op;
use ticad_model::impedance_profile::{ImpedanceProfile, ProfileKind, ProfileLayer, ProfileStructure};
use ticad_model::stack::{StackKind, NO_REFERENCE};
use ticad_model::{Board, LayerId, Nm};
use ticad_signal::impedance::{impedance, ImpedanceError, Kind, Structure};
use ticad_signal::profile::{self, LayerSettings, ProfileCache, ProfileChange, ProfileError, ProfileSolution};
use ticad_signal::reference_planes;

/// Six copper layers: planes on In1 (`power`) and In3 (`mixed`), signal layers elsewhere.
const SIX: &str = r#"(0 "F.Cu" signal) (4 "In1.Cu" power) (6 "In2.Cu" signal) (8 "In3.Cu" mixed) (10 "In4.Cu" signal) (2 "B.Cu" signal)"#;

/// Load board text as a file in its own temp dir, which is removed again.
fn load_text(tag: &str, pcb: &str) -> (Board, ticad_sexpr::Sexpr) {
    let dir = std::env::temp_dir().join(format!("ticad-sig-profile-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("profile.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let loaded = ticad_model::load(&p);
    std::fs::remove_dir_all(&dir).ok();
    loaded.unwrap()
}

/// The six-layer board and the tree of its file.
fn load_with_tree(tag: &str) -> (Board, ticad_sexpr::Sexpr) {
    let pcb = format!(
        "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers {SIX} (44 \"Edge.Cuts\" user))\n  (net 0 \"\")\n)\n"
    );
    load_text(tag, &pcb)
}

/// The six-layer board with every dielectric 200 um thick.
fn board(tag: &str) -> Board {
    let mut b = load_with_tree(tag).0;
    for l in b.stack.layers.iter_mut().filter(|l| l.kind == StackKind::Dielectric) {
        l.slab.thickness = 200_000;
    }
    b
}

/// Apply the one stack operation an edit returns.
fn apply(b: &mut Board, ops: Vec<Op>) {
    let [Op::SetBoardPart(BoardPart::Stack(s))] = ops.as_slice() else { panic!("an edit is one stack operation: {ops:?}") };
    b.stack = (**s).clone();
}

fn on(layer: &str, structure: ProfileStructure) -> ProfileLayer {
    ProfileLayer::new(layer, structure)
}

fn add(b: &mut Board, name: &str, kind: ProfileKind, target: f64, layers: Vec<ProfileLayer>) {
    let p = ImpedanceProfile { name: name.into(), kind, target, tolerance: 10.0, layers };
    let ops = profile::add(b, p).unwrap();
    apply(b, ops);
}

fn refused(b: &Board, kind: ProfileKind, layer: ProfileLayer) -> String {
    let p = ImpedanceProfile { name: "BAD".into(), kind, target: 50.0, tolerance: 10.0, layers: vec![layer] };
    profile::add(b, p).unwrap_err()
}

fn solve(b: &Board, name: &str, layer: &str) -> Result<ProfileSolution, ProfileError> {
    let p = profile::find(&b.stack, name).unwrap();
    profile::solve_profile(p, layer, &b.stack, &b.layers)
}

/// The impedance the models give the solved geometry, computed without the solver.
fn gives(b: &Board, layer: &str, kind: Kind, s: &ProfileSolution) -> f64 {
    let layer = LayerId::from_name(layer).unwrap();
    let structure = Structure { kind, layer, planes: s.planes };
    let gap = s.gap.or(s.ground_gap).unwrap_or(0);
    impedance(&structure, s.width, gap, &b.stack).unwrap().z0
}

// req: REQ_BRD_038
#[test]
fn req_brd_038_profile_kinds_and_structures_per_layer_with_references() {
    let mut b = board("kinds");
    let mut bottom = on("B.Cu", ProfileStructure::Coplanar);
    bottom.ground_gap = Some(200_000);
    add(&mut b, "SE50", ProfileKind::SingleEnded, 50.0, vec![on("F.Cu", ProfileStructure::Microstrip), on("In2.Cu", ProfileStructure::Stripline), bottom]);
    let mut pair = on("F.Cu", ProfileStructure::Microstrip);
    pair.gap = Some(150_000);
    add(&mut b, "USB90", ProfileKind::Differential, 90.0, vec![pair]);

    let names: Vec<_> = b.stack.impedance_profiles.iter().map(|p| (p.name.as_str(), p.kind, p.target, p.tolerance)).collect();
    assert_eq!(names, [("SE50", ProfileKind::SingleEnded, 50.0, 10.0), ("USB90", ProfileKind::Differential, 90.0, 10.0)]);
    let se = profile::find(&b.stack, "SE50").unwrap();
    let structures: Vec<_> = se.layers.iter().map(|l| (l.layer.as_str(), l.structure)).collect();
    assert_eq!(structures, [("F.Cu", ProfileStructure::Microstrip), ("In2.Cu", ProfileStructure::Stripline), ("B.Cu", ProfileStructure::Coplanar)]);

    // The references default to those of `reference_planes`.
    for layer in ["F.Cu", "In2.Cu"] {
        let want = reference_planes(&b.stack, &b.layers, LayerId::from_name(layer).unwrap());
        assert_eq!(solve(&b, "SE50", layer).unwrap().planes, want, "{layer}");
    }

    // A profile's own reference layer replaces the derived one, for that profile only.
    let change = ProfileChange {
        layers: vec!["In2.Cu".into()],
        settings: Some(LayerSettings { above: Some(Some("F.Cu".into())), ..Default::default() }),
        ..Default::default()
    };
    let ops = profile::edit(&b, "SE50", &change).unwrap();
    apply(&mut b, ops);
    assert_eq!(solve(&b, "SE50", "In2.Cu").unwrap().planes.above.unwrap().layer.name(), "F.Cu");
    assert_eq!(reference_planes(&b.stack, &b.layers, LayerId::from_name("In2.Cu").unwrap()).above.unwrap().layer.name(), "In1.Cu");
    assert!(b.stack.reference_override.is_empty());

    // What does not make a profile is refused.
    assert!(refused(&b, ProfileKind::SingleEnded, on("F.Mask", ProfileStructure::Microstrip)).contains("copper layer"));
    let mut l = on("F.Cu", ProfileStructure::Microstrip);
    l.above = Some("In1.Cu".into());
    assert!(refused(&b, ProfileKind::SingleEnded, l).contains("above"));
    let mut l = on("F.Cu", ProfileStructure::Microstrip);
    l.gap = Some(100_000);
    assert!(refused(&b, ProfileKind::SingleEnded, l).contains("differential"));
    assert!(refused(&b, ProfileKind::Differential, on("F.Cu", ProfileStructure::Microstrip)).contains("gap or width"));
    assert!(refused(&b, ProfileKind::SingleEnded, on("F.Cu", ProfileStructure::Coplanar)).contains("ground_gap"));
    let again = ImpedanceProfile { name: "SE50".into(), kind: ProfileKind::SingleEnded, target: 50.0, tolerance: 10.0, layers: vec![] };
    assert!(profile::add(&b, again.clone()).unwrap_err().contains("exists"));
    for (target, tolerance) in [(0.0, 10.0), (f64::NAN, 10.0), (50.0, -1.0), (50.0, 101.0)] {
        let p = ImpedanceProfile { name: "BAD".into(), target, tolerance, ..again.clone() };
        assert!(profile::add(&b, p).is_err(), "{target} {tolerance}");
    }

    // Edit: rename, change the target and drop a layer; then remove.
    let change = ProfileChange { rename: Some("CLK".into()), target: Some(55.0), layers: vec!["B.Cu".into()], ..Default::default() };
    let ops = profile::edit(&b, "SE50", &ProfileChange { remove_layers: true, ..change }).unwrap();
    apply(&mut b, ops);
    let clk = profile::find(&b.stack, "CLK").unwrap();
    assert_eq!((clk.target, clk.layers.len()), (55.0, 2));
    assert!(profile::edit(&b, "CLK", &ProfileChange::default()).unwrap_err().contains("nothing"));
    let ops = profile::remove(&b, "CLK").unwrap();
    apply(&mut b, ops);
    assert!(profile::find(&b.stack, "CLK").is_none());
    assert!(profile::remove(&b, "CLK").is_err());

    // A profile that becomes single-ended loses the pair's widths and gaps.
    let ops = profile::edit(&b, "USB90", &ProfileChange { kind: Some(ProfileKind::SingleEnded), ..Default::default() }).unwrap();
    apply(&mut b, ops);
    assert_eq!(profile::find(&b.stack, "USB90").unwrap().layers[0].gap, None);
}

// req: REQ_BRD_038
#[test]
fn req_brd_038_profiles_round_trip_in_board_file() {
    let (mut b, mut root) = load_with_tree("trip");
    let plain = b.stack.clone();
    let mut cpw = on("B.Cu", ProfileStructure::Coplanar);
    cpw.ground_gap = Some(200_001);
    cpw.above = Some("In3.Cu".into());
    cpw.below = Some(NO_REFERENCE.into());
    cpw.width = Some(150_000);
    let mut pair = on("In2.Cu", ProfileStructure::Stripline);
    pair.gap = Some(127_000);
    add(&mut b, "DIFF \"100\"", ProfileKind::Differential, 100.5, vec![cpw, pair]);
    add(&mut b, "SE50", ProfileKind::SingleEnded, 50.0, vec![on("F.Cu", ProfileStructure::Microstrip)]);

    ticad_model::stack::write(&b, &mut root).unwrap();
    let text = ticad_sexpr::to_compact(&root);
    // KiCad's own stackup node holds nothing of the profiles; they are a ticad board property.
    let stackup = ticad_sexpr::to_compact(root.child("setup").unwrap().child("stackup").unwrap());
    assert!(!stackup.contains("SE50") && !stackup.contains("impedance"), "{stackup}");
    assert!(text.contains("ticad:stack") && text.contains("impedance"));

    // Loading the written text reads the profiles back.
    let back = load_text("trip-back", &text).0;
    assert_eq!(back.stack.impedance_profiles, b.stack.impedance_profiles);
    assert_ne!(back.stack, plain);

    // The journal codec carries them too.
    let ops = vec![Op::SetBoardPart(BoardPart::Stack(Box::new(b.stack.clone())))];
    assert_eq!(decode_ops(&encode_ops(&ops).unwrap()).unwrap(), ops);
}

// req: REQ_BRD_039
#[test]
fn req_brd_039_solved_width_gives_target_impedance() {
    let mut b = board("width");
    let mut bottom = on("B.Cu", ProfileStructure::Coplanar);
    bottom.ground_gap = Some(200_000);
    let mut top = on("In4.Cu", ProfileStructure::Stripline);
    top.below = Some("B.Cu".into());
    add(
        &mut b,
        "SE50",
        ProfileKind::SingleEnded,
        50.0,
        vec![on("F.Cu", ProfileStructure::Microstrip), on("In2.Cu", ProfileStructure::Stripline), top, bottom],
    );
    let kinds = [("F.Cu", Kind::Microstrip), ("In2.Cu", Kind::Stripline), ("In4.Cu", Kind::Stripline), ("B.Cu", Kind::Coplanar)];
    for (layer, kind) in kinds {
        let s = solve(&b, "SE50", layer).unwrap();
        let z = gives(&b, layer, kind, &s);
        assert!((z - 50.0).abs() < 0.01, "{layer}: {z} ohm at {} nm", s.width);
        assert_eq!((s.impedance.z0, s.gap), (z, None));
        assert!(s.width > 10_000 && s.width < 2_000_000, "{layer}: {}", s.width);
    }
    // The stripline has two planes and is narrower than the microstrip over the same dielectric.
    assert!(solve(&b, "SE50", "In2.Cu").unwrap().width < solve(&b, "SE50", "F.Cu").unwrap().width);

    // A layer where no structure applies is reported, not given a number.
    add(
        &mut b,
        "NONE",
        ProfileKind::SingleEnded,
        50.0,
        vec![on("F.Cu", ProfileStructure::Stripline), on("In2.Cu", ProfileStructure::Microstrip), on("B.Cu", ProfileStructure::Stripline)],
    );
    assert_eq!(solve(&b, "NONE", "F.Cu"), Err(ProfileError::Impedance(ImpedanceError::NoReference)));
    assert_eq!(solve(&b, "NONE", "In2.Cu"), Err(ProfileError::Impedance(ImpedanceError::Unsupported)));
    assert_eq!(solve(&b, "NONE", "In4.Cu"), Err(ProfileError::NotConfigured));
    add(&mut b, "HIGH", ProfileKind::SingleEnded, 1_000.0, vec![on("F.Cu", ProfileStructure::Microstrip)]);
    assert_eq!(solve(&b, "HIGH", "F.Cu"), Err(ProfileError::Impedance(ImpedanceError::Unreachable)));

    // The table names every copper layer of the stack, top to bottom.
    let mut cache = ProfileCache::default();
    let rows = cache.table(&b, "SE50").unwrap();
    let layers: Vec<_> = rows.iter().map(|r| r.layer.as_str()).collect();
    assert_eq!(layers, ["F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"]);
    assert_eq!(rows[0].result, solve(&b, "SE50", "F.Cu"));
    assert_eq!(rows[1].result, Err(ProfileError::NotConfigured));
    assert_eq!(cache.table(&b, "MISSING"), Err(ProfileError::NoProfile));

    // A reference layer the stack no longer has on that side is reported, not replaced.
    let in4 = b.stack.layers.iter().position(|l| l.name == "B.Cu").unwrap();
    b.stack.layers.remove(in4);
    assert_eq!(solve(&b, "SE50", "In4.Cu"), Err(ProfileError::Reference("B.Cu".into())));
    let rows = cache.table(&b, "SE50").unwrap();
    let last = rows.last().unwrap();
    assert_eq!((last.layer.as_str(), &last.result), ("B.Cu", &Err(ProfileError::Impedance(ImpedanceError::NotInStack))));
}

// req: REQ_BRD_039
#[test]
fn req_brd_039_differential_width_and_gap() {
    let mut b = board("diff");
    let cases = [
        ("F.Cu", ProfileStructure::Microstrip, Kind::DifferentialMicrostrip, None),
        ("In2.Cu", ProfileStructure::Stripline, Kind::DifferentialStripline, None),
        ("B.Cu", ProfileStructure::Coplanar, Kind::DifferentialCoplanar { ground_gap: 200_000 }, Some(200_000 as Nm)),
    ];
    let layers = cases
        .iter()
        .map(|&(layer, structure, _, ground_gap)| ProfileLayer { gap: Some(150_000), ground_gap, ..on(layer, structure) })
        .collect();
    add(&mut b, "D90", ProfileKind::Differential, 90.0, layers);

    // At the chosen gap, the width.
    let mut widths = Vec::new();
    for (layer, _, kind, _) in cases {
        let s = solve(&b, "D90", layer).unwrap();
        assert_eq!(s.gap, Some(150_000), "{layer}");
        let z = gives(&b, layer, kind, &s);
        assert!((z - 90.0).abs() < 0.01, "{layer}: {z} ohm at width {} nm", s.width);
        widths.push(s.width);
    }
    // At that width chosen instead, the same gap comes back.
    for (&(layer, _, kind, _), &width) in cases.iter().zip(&widths) {
        let settings = LayerSettings { width: Some(width), ..Default::default() };
        let change = ProfileChange { layers: vec![layer.into()], settings: Some(settings), ..Default::default() };
        let ops = profile::edit(&b, "D90", &change).unwrap();
        apply(&mut b, ops);
        let l = profile::find(&b.stack, "D90").unwrap().layer(layer).unwrap();
        assert_eq!((l.width, l.gap), (Some(width), None), "a chosen width replaces the chosen gap");
        let s = solve(&b, "D90", layer).unwrap();
        assert_eq!(s.width, width);
        let gap = s.gap.unwrap();
        assert!((gap - 150_000).abs() <= 100, "{layer}: gap {gap}");
        assert!((gives(&b, layer, kind, &s) - 90.0).abs() < 0.01, "{layer}");
    }
    // Ordinary targets have a gap at ordinary widths.
    for (target, width) in [(100.0, 150_000), (85.0, 200_000)] {
        let l = ProfileLayer { width: Some(width), ..on("F.Cu", ProfileStructure::Microstrip) };
        add(&mut b, &format!("W{target}"), ProfileKind::Differential, target, vec![l]);
        let s = solve(&b, &format!("W{target}"), "F.Cu").unwrap();
        assert!((gives(&b, "F.Cu", Kind::DifferentialMicrostrip, &s) - target).abs() < 0.01, "{target}: {s:?}");
    }
    // No gap reaches more than twice the single line's impedance.
    let l = ProfileLayer { width: Some(1_000_000), ..on("F.Cu", ProfileStructure::Microstrip) };
    add(&mut b, "WIDE", ProfileKind::Differential, 100.0, vec![l]);
    assert_eq!(solve(&b, "WIDE", "F.Cu"), Err(ProfileError::Impedance(ImpedanceError::Unreachable)));
}

// req: REQ_BRD_039
#[test]
fn req_brd_039_recomputed_when_stack_changes() {
    let mut b = board("recompute");
    add(&mut b, "SE50", ProfileKind::SingleEnded, 50.0, vec![on("F.Cu", ProfileStructure::Microstrip)]);
    let mut cache = ProfileCache::default();
    let first = cache.solve(&b, "SE50", "F.Cu").unwrap();
    let revision = cache.revision();
    assert_eq!(cache.solve(&b, "SE50", "F.Cu").unwrap(), first);
    assert_eq!((cache.revision(), cache.solved()), (revision, 1), "an unchanged stack is not solved again");

    // Thicker dielectric, wider track.
    let d1 = b.stack.layers.iter().position(|l| l.name == "dielectric 1").unwrap();
    b.stack.layers[d1].slab.thickness = 300_000;
    let thick = cache.solve(&b, "SE50", "F.Cu").unwrap();
    assert!(thick.width > first.width, "{} {}", thick.width, first.width);
    assert!(cache.revision() > revision);

    // The layer types decide the planes, so they count as the stack.
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    b.layers.iter_mut().find(|d| d.id == in1).unwrap().kind = "signal".into();
    let deeper = cache.solve(&b, "SE50", "F.Cu").unwrap();
    assert!(deeper.width > thick.width);

    // So does the profile itself.
    let ops = profile::edit(&b, "SE50", &ProfileChange { target: Some(60.0), ..Default::default() }).unwrap();
    apply(&mut b, ops);
    assert!(cache.solve(&b, "SE50", "F.Cu").unwrap().width < deeper.width);
    assert_eq!(cache.solved(), 4);
}
