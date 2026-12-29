//! Transmission-line calculator (T3.110, REQ_RUL_211).
//!
//! The reference values are worked examples and formulas published independently of the ones the
//! models use; the source of each is named where it is used.

use std::f64::consts::PI;

use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{LayerDef, LayerId, Nm};
use ticad_signal::calc::tline::{analyse, from_stack, synthesise, Analysis, Inputs, Line, Unknown};
use ticad_signal::impedance::{impedance, Kind, Structure};
use ticad_signal::reference_planes;

fn mm(v: f64) -> Nm {
    (v * 1e6).round() as Nm
}

#[track_caller]
fn near(got: f64, want: f64, per_cent: f64, what: &str) {
    assert!((got - want).abs() <= want.abs() * per_cent / 100.0, "{what}: got {got}, want {want} within {per_cent}%");
}

/// K(k)/K(k'), Hilberg, "From approximations to exact relations for characteristic impedances",
/// IEEE Trans. MTT-17, 1969 (accurate to a few parts per million).
fn hilberg(k: f64) -> f64 {
    let f = |x: f64| (2.0 * (1.0 + x.sqrt()) / (1.0 - x.sqrt())).ln();
    if k >= std::f64::consts::FRAC_1_SQRT_2 {
        f(k) / PI
    } else {
        PI / f((1.0 - k * k).sqrt())
    }
}

fn inputs(line: Line, er: f64, height: f64, thickness: f64, frequency: f64) -> Inputs {
    let mut i = Inputs::new(line);
    i.er = er;
    i.er2 = er;
    i.cover_er = er;
    i.height = mm(height);
    i.height2 = mm(height);
    i.thickness = mm(thickness);
    i.frequency = frequency;
    i
}

fn run(i: &Inputs, width: f64, gap: f64) -> Analysis {
    analyse(i, mm(width), mm(gap)).unwrap()
}

/// What every analysis must satisfy, whatever the structure.
#[track_caller]
fn consistent(a: &Analysis, what: &str) {
    near(a.delay_ps_per_mm, a.impedance.er_eff.sqrt() / 0.299_792_458, 0.01, what);
    let conductor = a.conductor_db_per_m.unwrap_or_else(|| panic!("{what}: no conductor loss"));
    assert!(conductor > 0.0 && a.dielectric_db_per_m > 0.0, "{what}: {a:?}");
    near(a.loss_db_per_m(), conductor + a.dielectric_db_per_m, 1e-9, what);
}

// req: REQ_RUL_211
#[test]
fn req_rul_211_analysis_for_each_of_five_structures() {
    // Microstrip. Pozar, "Microwave Engineering", 3rd ed., example 3.7: 50 ohm, er 2.20,
    // d 1.27 mm, W/d 3.081, effective er 1.87. Loss by his equations 3.199 (dielectric) and 3.200
    // (conductor, Rs/(Z0 W), which ignores current crowding and so only bounds the order).
    let i = inputs(Line::Microstrip, 2.2, 1.27, 0.035, 10e9);
    let a = run(&i, 3.081 * 1.27, 0.0);
    near(a.impedance.z0, 50.0, 2.0, "microstrip z0");
    near(a.impedance.er_eff, 1.87, 2.0, "microstrip er_eff");
    consistent(&a, "microstrip");
    let eps = a.impedance.er_eff;
    let k0 = 2.0 * PI * 10e9 / 299_792_458.0;
    let dielectric = 8.685_889_6 * k0 * 2.2 * (eps - 1.0) * i.tand / (2.0 * eps.sqrt() * 1.2);
    near(a.dielectric_db_per_m, dielectric, 0.1, "microstrip dielectric loss");
    let rs = (PI * 10e9 * 4e-7 * PI * 1.724e-8).sqrt();
    let flat = 8.685_889_6 * rs / (a.impedance.z0 * 3.081 * 1.27e-3);
    near(a.conductor_db_per_m.unwrap(), flat, 45.0, "microstrip conductor loss");

    // Stripline. Pozar, 3rd ed., example 3.5: b 3.2 mm, er 2.20, t 0.01 mm, W 2.66 mm is 50 ohm;
    // at 10 GHz with tan delta 0.001, dielectric 0.155 Np/m and conductor 0.122 Np/m.
    let mut i = inputs(Line::Stripline, 2.2, (3.2 - 0.01) / 2.0, 0.01, 10e9);
    i.tand = 0.001;
    let a = run(&i, 2.66, 0.0);
    near(a.impedance.z0, 50.0, 2.0, "stripline z0");
    near(a.impedance.er_eff, 2.2, 0.01, "stripline er_eff");
    near(a.dielectric_db_per_m, 0.155 * 8.685_889_6, 2.0, "stripline dielectric loss");
    near(a.conductor_db_per_m.unwrap(), 0.122 * 8.685_889_6, 15.0, "stripline conductor loss");
    consistent(&a, "stripline");

    // Coplanar with ground: B. C. Wadell, "Transmission Line Design Handbook", 1991, with no
    // copper thickness.
    let (er, h, w, g): (f64, f64, f64, f64) = (4.5, 0.5, 0.6, 0.25);
    let i = inputs(Line::Cpwg, er, h, 0.0, 1e9);
    let a = run(&i, w, g);
    let k = w / (w + 2.0 * g);
    let k3 = (PI * w / (4.0 * h)).tanh() / (PI * (w + 2.0 * g) / (4.0 * h)).tanh();
    let r = hilberg(k3) / hilberg(k);
    let eps = (1.0 + er * r) / (1.0 + r);
    near(a.impedance.z0, 60.0 * PI / eps.sqrt() / (hilberg(k) + hilberg(k3)), 0.1, "cpwg z0");
    near(a.impedance.er_eff, eps, 0.1, "cpwg er_eff");
    // With no copper thickness the incremental inductance rule has nothing to recede.
    assert_eq!(a.conductor_db_per_m, None);
    let thick = run(&inputs(Line::Cpwg, er, h, 0.035, 1e9), w, g);
    consistent(&thick, "cpwg");

    // Coupled microstrip: IPC-2141A's approximation 2 Z0 (1 - 0.48 exp(-0.96 s/h)).
    let i = inputs(Line::CoupledMicrostrip, 4.5, 0.2, 0.035, 1e9);
    let single = run(&inputs(Line::Microstrip, 4.5, 0.2, 0.035, 1e9), 0.3, 0.0).impedance.z0;
    let a = run(&i, 0.3, 0.2);
    near(a.impedance.z0, 2.0 * single * (1.0 - 0.48 * (-0.96f64).exp()), 10.0, "coupled microstrip z0");
    consistent(&a, "coupled microstrip");

    // Coupled stripline: S. B. Cohn, 1955, exact with no copper thickness:
    // Zodd = 30 pi / sqrt(er) K(k')/K(k), k = tanh(pi w / 2b) / tanh(pi (w+s) / 2b).
    let (er, h, w, s): (f64, f64, f64, f64) = (4.0, 0.2, 0.15, 0.2);
    let a = run(&inputs(Line::CoupledStripline, er, h, 0.0, 1e9), w, s);
    let b = 2.0 * h;
    let k = (PI * w / (2.0 * b)).tanh() / (PI * (w + s) / (2.0 * b)).tanh();
    near(a.impedance.z0, 2.0 * 30.0 * PI / er.sqrt() / hilberg(k), 0.1, "coupled stripline z0");
    near(a.impedance.er_eff, er, 0.01, "coupled stripline er_eff");
    let thick = run(&inputs(Line::CoupledStripline, er, h, 0.018, 1e9), w, s);
    consistent(&thick, "coupled stripline");

    // Skin loss grows as the square root of the frequency, dielectric loss in proportion to it.
    let low = run(&inputs(Line::Microstrip, 4.5, 0.2, 0.035, 1e9), 0.3, 0.0);
    let high = run(&inputs(Line::Microstrip, 4.5, 0.2, 0.035, 4e9), 0.3, 0.0);
    near(high.conductor_db_per_m.unwrap(), 2.0 * low.conductor_db_per_m.unwrap(), 0.1, "skin loss");
    near(high.dielectric_db_per_m, 4.0 * low.dielectric_db_per_m, 0.1, "dielectric loss");
    // R. A. Pucel, D. J. Masse and C. P. Hartwig, "Losses in microstrip", IEEE Trans. MTT-16,
    // 1968, for 1/(2 pi) < w/h <= 2.
    let (w, h, t): (f64, f64, f64) = (0.3e-3, 0.2e-3, 0.035e-3);
    let we = w + t / PI * (1.0 + (2.0 * h / t).ln());
    let shape = (1.0 - (we / (4.0 * h)).powi(2)) * (1.0 + h / we + h / (PI * we) * ((2.0 * h / t).ln() - t / h));
    let rs = (PI * 1e9 * 4e-7 * PI * 1.724e-8).sqrt();
    let pucel = 8.685_889_6 * rs / (2.0 * PI * low.impedance.z0 * h) * shape;
    near(low.conductor_db_per_m.unwrap(), pucel, 20.0, "conductor loss against Pucel");
    // Near DC the loss is that of the copper's resistance, rho / (w t), over 2 Z0.
    let dc = run(&inputs(Line::Microstrip, 4.5, 0.2, 0.035, 1.0), 0.3, 0.0);
    let r = 1.724e-8 / (0.3e-3 * 0.035e-3);
    near(dc.conductor_db_per_m.unwrap(), 8.685_889_6 * r / (2.0 * dc.impedance.z0), 0.01, "dc loss");

    // Inputs that are no line are refused by name.
    let refused = |change: &dyn Fn(&mut Inputs), width: f64, gap: f64, needle: &str| {
        let mut i = inputs(Line::CoupledMicrostrip, 4.5, 0.2, 0.035, 1e9);
        change(&mut i);
        let e = analyse(&i, mm(width), mm(gap)).unwrap_err();
        assert!(e.0.contains(needle), "{needle}: {}", e.0);
    };
    refused(&|i| i.er = 0.5, 0.3, 0.2, "dielectric constant");
    refused(&|i| i.height = 0, 0.3, 0.2, "height");
    refused(&|i| i.thickness = -1, 0.3, 0.2, "thickness");
    refused(&|i| i.tand = f64::NAN, 0.3, 0.2, "loss tangent");
    refused(&|i| i.frequency = 0.0, 0.3, 0.2, "frequency");
    refused(&|_| {}, 0.0, 0.2, "width");
    refused(&|_| {}, 0.3, 0.0, "gap");
}

// req: REQ_RUL_211
#[test]
fn req_rul_211_synthesis_inverts_analysis() {
    for (line, width, gap) in [
        (Line::Microstrip, 0.35, 0.0),
        (Line::Stripline, 0.15, 0.0),
        (Line::Cpwg, 0.3, 0.15),
        (Line::CoupledMicrostrip, 0.2, 0.18),
        (Line::CoupledStripline, 0.12, 0.2),
    ] {
        let i = inputs(line, 4.3, 0.2, 0.018, 1e9);
        let a = run(&i, width, gap);
        let z = a.impedance.z0;

        let found = synthesise(&i, z, Unknown::Width, mm(gap)).unwrap();
        assert!((found.width - mm(width)).abs() <= 2, "{line:?} width: {} for {width}", found.width);
        assert_eq!(found.gap, mm(gap), "{line:?}");
        near(found.analysis.impedance.z0, z, 0.01, "width synthesis");

        if line.has_gap() {
            let found = synthesise(&i, z, Unknown::Gap, mm(width)).unwrap();
            assert!((found.gap - mm(gap)).abs() <= 2, "{line:?} gap: {} for {gap}", found.gap);
            assert_eq!(found.width, mm(width), "{line:?}");
            near(found.analysis.impedance.z0, z, 0.01, "gap synthesis");
        } else {
            let e = synthesise(&i, z, Unknown::Gap, mm(width)).unwrap_err();
            assert!(e.0.contains("no gap"), "{}", e.0);
        }
        let e = synthesise(&i, 2000.0, Unknown::Width, mm(gap)).unwrap_err();
        assert!(e.0.contains("2000"), "{}", e.0);
        assert!(synthesise(&i, f64::NAN, Unknown::Width, mm(gap)).is_err());
        assert!(synthesise(&i, -50.0, Unknown::Width, mm(gap)).is_err());
    }
    // A target no gap reaches: a pair is never more than twice its single line.
    let i = inputs(Line::CoupledMicrostrip, 4.3, 0.2, 0.035, 1e9);
    let e = synthesise(&i, 300.0, Unknown::Gap, mm(0.2)).unwrap_err();
    assert!(e.0.contains("gap"), "{}", e.0);
}

fn copper(name: &str, t: f64) -> StackLayer {
    StackLayer::new(name, StackKind::Copper, mm(t))
}

fn slab(name: &str, kind: StackKind, h: f64, er: f64, tand: f64) -> StackLayer {
    let mut l = StackLayer::new(name, kind, mm(h));
    l.slab.epsilon_r = Some(er);
    l.slab.loss_tangent = Some(tand);
    l
}

/// Mask, F.Cu, prepreg, In1 (plane), core, In2 (signal), prepreg, B.Cu (plane).
fn board_stack() -> (LayerStack, Vec<LayerDef>) {
    let mut stack = LayerStack::default();
    stack.layers = vec![
        slab("F.Mask", StackKind::SolderMask, 0.015, 3.8, 0.03),
        copper("F.Cu", 0.035),
        slab("d1", StackKind::Dielectric, 0.11, 4.1, 0.012),
        copper("In1.Cu", 0.018),
        slab("d2", StackKind::Dielectric, 1.1, 4.6, 0.02),
        copper("In2.Cu", 0.018),
        slab("d3", StackKind::Dielectric, 0.21, 3.9, 0.008),
        copper("B.Cu", 0.035),
    ];
    stack.assign_uids();
    let types = [LayerId::inner(1), LayerId::B_CU]
        .map(|id| LayerDef { id, kind: "power".into(), user_name: None, function: None })
        .to_vec();
    (stack, types)
}

// req: REQ_RUL_211
#[test]
fn req_rul_211_inputs_prefilled_from_stack_layer() {
    let (stack, types) = board_stack();

    let top = from_stack(Line::Microstrip, &stack, &types, LayerId::F_CU).unwrap();
    assert_eq!((top.height, top.thickness), (mm(0.11), mm(0.035)));
    near(top.er, 4.1, 1e-9, "er");
    near(top.tand, 0.012, 1e-9, "tan delta");
    assert_eq!((top.mask, top.cover), (mm(0.015), 0));
    near(top.mask_er, 3.8, 1e-9, "mask er");

    // In2 sits between the In1 plane above and the B.Cu plane below, off centre.
    let inner = from_stack(Line::CoupledStripline, &stack, &types, LayerId::inner(2)).unwrap();
    assert_eq!((inner.height, inner.height2, inner.thickness), (mm(0.21), mm(1.1), mm(0.018)));
    near(inner.er, 3.9, 1e-9, "er below");
    near(inner.er2, 4.6, 1e-9, "er above");
    near(inner.tand, (0.21 * 0.008 + 1.1 * 0.02) / 1.31, 1e-6, "tan delta of both sides");

    // The prefilled inputs give what the board's own impedance model gives on that layer.
    for (line, kind, layer, gap) in [
        (Line::Microstrip, Kind::Microstrip, LayerId::F_CU, 0.0),
        (Line::Cpwg, Kind::Coplanar, LayerId::F_CU, 0.2),
        (Line::CoupledMicrostrip, Kind::DifferentialMicrostrip, LayerId::F_CU, 0.2),
        (Line::Stripline, Kind::Stripline, LayerId::inner(2), 0.0),
        (Line::CoupledStripline, Kind::DifferentialStripline, LayerId::inner(2), 0.2),
    ] {
        let prefilled = from_stack(line, &stack, &types, layer).unwrap();
        let got = run(&prefilled, 0.2, gap).impedance;
        let structure = Structure { kind, layer, planes: reference_planes(&stack, &types, layer) };
        let want = impedance(&structure, mm(0.2), mm(gap), &stack).unwrap();
        near(got.z0, want.z0, 1e-6, "z0 from the stack");
        near(got.er_eff, want.er_eff, 1e-6, "er_eff from the stack");
        assert_eq!(got.model, want.model, "{line:?}");
    }

    // A layer that cannot carry the structure is refused, saying why.
    let refused = |line: Line, layer: LayerId, types: &[LayerDef], needle: &str| {
        let e = from_stack(line, &stack, types, layer).unwrap_err();
        assert!(e.0.contains(needle), "{needle}: {}", e.0);
    };
    refused(Line::Stripline, LayerId::F_CU, &types, "both sides");
    refused(Line::Microstrip, LayerId::inner(2), &types, "planes on both sides");
    refused(Line::Microstrip, LayerId::F_CU, &[], "no reference plane");
    refused(Line::Microstrip, LayerId::inner(5), &types, "not a copper layer");
}
