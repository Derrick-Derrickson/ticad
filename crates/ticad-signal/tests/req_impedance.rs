//! Closed-form impedance models (REQ_RUL_188, T3.047).
//!
//! The reference values are worked examples and formulas published independently of the ones the
//! models use; the source of each is named where it is used.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::PI;

use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{LayerDef, LayerId, Nm};
use ticad_signal::impedance::{impedance, solve_width, Impedance, ImpedanceError, Kind, Model, RangeFlags, Structure};
use ticad_signal::reference_planes;

/// Counts the allocations of the current thread.
struct Counting;

thread_local!(static ALLOCATIONS: Cell<u64> = const { Cell::new(0) });

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|a| a.set(a.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// A test line: its stack and the structure on its signal layer.
struct Line {
    stack: LayerStack,
    types: Vec<LayerDef>,
    layer: LayerId,
}

impl Line {
    fn structure(&self, kind: Kind) -> Structure {
        Structure { kind, layer: self.layer, planes: reference_planes(&self.stack, &self.types, self.layer) }
    }

    fn eval(&self, kind: Kind, width: f64, gap: f64) -> Impedance {
        impedance(&self.structure(kind), mm(width), mm(gap), &self.stack).unwrap()
    }

    fn z(&self, kind: Kind, width: f64, gap: f64) -> f64 {
        self.eval(kind, width, gap).z0
    }
}

fn mm(v: f64) -> Nm {
    (v * 1e6).round() as Nm
}

fn copper(name: &str, t: f64) -> StackLayer {
    StackLayer::new(name, StackKind::Copper, mm(t))
}

fn slab(name: &str, kind: StackKind, h: f64, er: f64) -> StackLayer {
    let mut l = StackLayer::new(name, kind, mm(h));
    l.slab.epsilon_r = Some(er);
    l
}

fn dielectric(name: &str, h: f64, er: f64) -> StackLayer {
    slab(name, StackKind::Dielectric, h, er)
}

fn line(layers: Vec<StackLayer>, signal: LayerId, planes: &[LayerId]) -> Line {
    let mut stack = LayerStack::default();
    stack.layers = layers;
    stack.assign_uids();
    let types = planes.iter().map(|&id| LayerDef { id, kind: "power".into(), user_name: None, function: None }).collect();
    Line { stack, types, layer: signal }
}

/// Surface microstrip: `h` of dielectric over a plane, copper thickness `t`.
fn microstrip(h: f64, er: f64, t: f64) -> Line {
    line(vec![copper("F.Cu", t), dielectric("d1", h, er), copper("B.Cu", t)], LayerId::F_CU, &[LayerId::B_CU])
}

/// Surface microstrip under a solder mask.
fn masked(h: f64, er: f64, t: f64, mask: f64) -> Line {
    line(
        vec![slab("F.Mask", StackKind::SolderMask, mask, 3.3), copper("F.Cu", t), dielectric("d1", h, er), copper("B.Cu", t)],
        LayerId::F_CU,
        &[LayerId::B_CU],
    )
}

/// Microstrip buried under `cover` of the same dielectric.
fn embedded(h: f64, cover: f64, er: f64, t: f64) -> Line {
    line(vec![dielectric("d0", cover, er), copper("F.Cu", t), dielectric("d1", h, er), copper("B.Cu", t)], LayerId::F_CU, &[LayerId::B_CU])
}

/// Stripline with `h1` above and `h2` below the signal copper.
fn stripline(h1: f64, h2: f64, er: f64, t: f64) -> Line {
    line(
        vec![copper("F.Cu", t), dielectric("d1", h1, er), copper("In1.Cu", t), dielectric("d2", h2, er), copper("B.Cu", t)],
        LayerId::inner(1),
        &[LayerId::F_CU, LayerId::B_CU],
    )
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

/// Microstrip w/h for a wanted impedance, Pozar, "Microwave Engineering", 3rd ed., eq. 3.197.
fn pozar_width_ratio(z0: f64, er: f64) -> f64 {
    let a = z0 / 60.0 * ((er + 1.0) / 2.0).sqrt() + (er - 1.0) / (er + 1.0) * (0.23 + 0.11 / er);
    let narrow = 8.0 * a.exp() / ((2.0 * a).exp() - 2.0);
    if narrow < 2.0 {
        return narrow;
    }
    let b = 377.0 * PI / (2.0 * z0 * er.sqrt());
    2.0 / PI * (b - 1.0 - (2.0 * b - 1.0).ln() + (er - 1.0) / (2.0 * er) * ((b - 1.0).ln() + 0.39 - 0.61 / er))
}

// req: REQ_RUL_188
#[test]
fn req_rul_188_microstrip_and_stripline_match_reference_values() {
    // Pozar, 3rd ed., example 3.7: 50 ohm, er 2.20, d 1.27 mm, W/d 3.081, effective er 1.87.
    let r = microstrip(1.27, 2.2, 0.0).eval(Kind::Microstrip, 3.081 * 1.27, 0.0);
    near(r.z0, 50.0, 2.0, "Pozar 3.7 impedance");
    near(r.er_eff, 1.87, 2.0, "Pozar 3.7 effective er");
    assert_eq!(r.model, Model::SurfaceMicrostrip);
    assert_eq!(r.out_of_range, RangeFlags::default());

    // Pozar, 4th ed., example 3.7: 50 ohm on 0.5 mm alumina, er 9.9, W/d 0.9654, effective er 6.665.
    let r = microstrip(0.5, 9.9, 0.0).eval(Kind::Microstrip, 0.9654 * 0.5, 0.0);
    near(r.z0, 50.0, 2.0, "Pozar alumina impedance");
    near(r.er_eff, 6.665, 2.0, "Pozar alumina effective er");

    for er in [2.2, 4.5, 9.8] {
        for z0 in [30.0, 50.0, 75.0] {
            let h = 0.5;
            let got = microstrip(h, er, 0.0).z(Kind::Microstrip, pozar_width_ratio(z0, er) * h, 0.0);
            near(got, z0, 2.0, &format!("Pozar eq. 3.197, er {er}, {z0} ohm"));
        }
    }

    // Pozar, 3rd ed., example 3.5: 50 ohm stripline, b 3.2 mm, er 2.20, W 2.66 mm.
    let r = stripline(1.6, 1.6, 2.2, 0.0).eval(Kind::Stripline, 2.66, 0.0);
    near(r.z0, 50.0, 2.0, "Pozar 3.5 impedance");
    near(r.er_eff, 2.2, 0.01, "stripline effective er");
    assert_eq!(r.model, Model::SymmetricStripline);
    assert_eq!(r.out_of_range, RangeFlags::default());

    // Cohn's exact zero-thickness solution (IRE Trans. MTT-2, 1954):
    // Z0 = 30 pi / sqrt(er) K(k') / K(k), k = tanh(pi w / 2b).
    for w in [0.1, 0.3, 1.0, 2.0] {
        let k = (PI * w / 2.0).tanh();
        let want = 30.0 * PI / 4.2_f64.sqrt() / hilberg(k);
        near(stripline(0.5, 0.5, 4.2, 0.0).z(Kind::Stripline, w, 0.0), want, 2.0, &format!("Cohn exact, w/b {w}"));
    }

    // Copper thickness, Cohn's narrow-strip formula (same paper; w/(b - t) <= 0.35, t/b <= 0.25):
    // the strip acts as a round wire of diameter d, Z0 = 60 / sqrt(er) ln(4b / (pi d)).
    for (w, t) in [(0.1, 0.017), (0.2, 0.035), (0.3, 0.035)] {
        let b: f64 = 1.0;
        let d = w / 2.0 * (1.0 + t / (PI * w) * (1.0 + (4.0 * PI * w / t).ln()) + 0.51 * PI * (t / w) * (t / w));
        let want = 60.0 / 4.2_f64.sqrt() * (4.0 * b / (PI * d)).ln();
        let h = (b - t) / 2.0;
        near(stripline(h, h, 4.2, t).z(Kind::Stripline, w, 0.0), want, 2.0, &format!("Cohn thick, w {w}, t {t}"));
    }
}

// req: REQ_RUL_188
#[test]
fn req_rul_188_coplanar_embedded_and_differential_cases() {
    // Grounded coplanar waveguide, zero thickness: the conformal mapping formula of Wadell,
    // "Transmission Line Design Handbook", 1991, with Hilberg's elliptic integral ratio.
    for (w, g, h) in [(0.3, 0.15, 0.2), (1.0, 0.2, 0.5), (0.2, 0.4, 0.8)] {
        let er = 4.2;
        let (w_w, w_b) = (w, w + 2.0 * g);
        let top = hilberg(w_w / w_b);
        let bottom = hilberg((PI * w_w / (4.0 * h)).tanh() / (PI * w_b / (4.0 * h)).tanh());
        let eps = (top + er * bottom) / (top + bottom);
        let want = 60.0 * PI / eps.sqrt() / (top + bottom);
        let r = microstrip(h, er, 0.0).eval(Kind::Coplanar, w, g);
        near(r.z0, want, 0.1, &format!("CPWG w {w} g {g} h {h}"));
        near(r.er_eff, eps, 0.1, "CPWG effective er");
        assert_eq!(r.model, Model::Coplanar);
        // Side grounds only lower the impedance of a microstrip.
        assert!(r.z0 < microstrip(h, er, 0.0).z(Kind::Microstrip, w, 0.0));
    }

    // Embedded microstrip: Brooks, "Embedded microstrip impedance formula", 2000 (also
    // IPC-2141A): er' = er (1 - exp(-1.55 H1 / H)) replaces the surface effective er.
    let (h, w, er) = (0.2, 0.3, 4.2);
    let surface = microstrip(h, er, 0.0).eval(Kind::Microstrip, w, 0.0);
    for cover in [0.1, 0.2, 0.4] {
        let r = embedded(h, cover, er, 0.0).eval(Kind::Microstrip, w, 0.0);
        assert_eq!(r.model, Model::EmbeddedMicrostrip);
        let brooks = er * (1.0 - (-1.55 * (h + cover) / h).exp());
        near(r.er_eff, brooks, 3.0, "embedded effective er");
        near(r.z0, surface.z0 * (surface.er_eff / brooks).sqrt(), 2.0, "embedded impedance");
    }

    // Solder mask and copper thickness both lower the impedance, by a few per cent.
    let bare = microstrip(h, er, 0.035).z(Kind::Microstrip, w, 0.0);
    let coated = masked(h, er, 0.035, 0.025).eval(Kind::Microstrip, w, 0.0);
    assert_eq!(coated.model, Model::SurfaceMicrostrip);
    assert!(coated.z0 < bare * 0.99 && coated.z0 > bare * 0.93, "mask: {} from {bare}", coated.z0);
    assert!(bare < surface.z0 * 0.99 && bare > surface.z0 * 0.90, "thickness: {bare} from {}", surface.z0);
    for kind in [Kind::Coplanar, Kind::DifferentialMicrostrip, Kind::DifferentialCoplanar { ground_gap: mm(0.2) }] {
        let bare = microstrip(h, er, 0.035).z(kind, w, 0.2);
        assert!(masked(h, er, 0.035, 0.025).z(kind, w, 0.2) < bare, "mask, {kind:?}");
        assert!(bare < microstrip(h, er, 0.0).z(kind, w, 0.2), "thickness, {kind:?}");
    }

    // Offset stripline: a strip moved off centre has a lower impedance; mirroring changes nothing.
    let centred = stripline(0.3, 0.3, er, 0.017).eval(Kind::Stripline, 0.15, 0.0);
    let offset = stripline(0.2, 0.4, er, 0.017).eval(Kind::Stripline, 0.15, 0.0);
    assert_eq!(offset.model, Model::OffsetStripline);
    assert!(offset.z0 < centred.z0 && offset.z0 > centred.z0 * 0.85, "{} from {}", offset.z0, centred.z0);
    near(stripline(0.4, 0.2, er, 0.017).z(Kind::Stripline, 0.15, 0.0), offset.z0, 0.001, "mirrored");

    // Edge-coupled pairs against the fits of National Semiconductor AN-905: Zdiff = 2 Z0 (1 - a exp(-b s / h)), a = 0.48,
    // b = 0.96 for microstrip (h the dielectric height); a = 0.347, b = 2.9 for stripline (h the
    // plane spacing). These are fits good to about ten per cent.
    let ms = microstrip(h, er, 0.0);
    let sl = stripline(0.25, 0.25, er, 0.0);
    for s in [0.15, 0.25, 0.4] {
        let want = 2.0 * ms.z(Kind::Microstrip, w, 0.0) * (1.0 - 0.48 * (-0.96 * s / h).exp());
        let r = ms.eval(Kind::DifferentialMicrostrip, w, s);
        near(r.z0, want, 10.0, &format!("differential microstrip, s {s}"));
        assert!(r.er_eff < ms.eval(Kind::Microstrip, w, 0.0).er_eff, "odd mode sees more air");
        let want = 2.0 * sl.z(Kind::Stripline, 0.2, 0.0) * (1.0 - 0.347 * (-2.9 * s / 0.5).exp());
        near(sl.z(Kind::DifferentialStripline, 0.2, s), want, 10.0, &format!("differential stripline, s {s}"));
    }
    // Field solutions of the same cross sections: a two-dimensional finite-volume solution of
    // Laplace's equation on a graded grid, itself good to about 1 per cent. All er 4.2.
    let cpw_pair = |g: f64| Kind::DifferentialCoplanar { ground_gap: mm(g) };
    let flat = microstrip(h, er, 0.0);
    let thick = microstrip(h, er, 0.035);
    let coat = masked(h, er, 0.035, 0.025);
    let buried = embedded(h, 0.2, er, 0.0);
    let inner = stripline(0.2, 0.2, er, 0.017);
    let off_centre = stripline(0.2, 0.4, er, 0.017);
    let solved: [(&Line, Kind, f64, f64, f64, f64); 21] = [
        // line, kind, width, gap, ohms, tolerance in per cent
        (&flat, Kind::DifferentialMicrostrip, w, 0.15, 96.7, 2.0),
        (&flat, Kind::DifferentialMicrostrip, w, 0.25, 104.2, 2.0),
        (&flat, Kind::DifferentialMicrostrip, w, 0.4, 109.6, 2.0),
        (&flat, Kind::Coplanar, w, 0.15, 54.2, 2.0),
        (&flat, cpw_pair(0.15), w, 0.15, 94.2, 2.0),
        (&flat, cpw_pair(0.15), w, 0.25, 101.3, 2.0),
        (&flat, cpw_pair(0.4), w, 0.25, 103.9, 2.0),
        (&buried, Kind::Microstrip, w, 0.0, 52.3, 2.0),
        (&buried, Kind::DifferentialMicrostrip, w, 0.2, 86.0, 2.0),
        // With copper thickness and solder mask.
        (&thick, Kind::Microstrip, w, 0.0, 55.3, 2.0),
        (&thick, Kind::DifferentialMicrostrip, w, 0.2, 92.7, 4.0),
        (&thick, Kind::Coplanar, w, 0.2, 51.6, 4.0),
        (&thick, cpw_pair(0.2), w, 0.2, 90.5, 4.0),
        (&coat, Kind::Microstrip, w, 0.0, 53.9, 2.0),
        (&coat, Kind::DifferentialMicrostrip, w, 0.2, 89.4, 4.0),
        (&coat, Kind::Coplanar, w, 0.2, 50.0, 4.0),
        (&coat, cpw_pair(0.2), w, 0.2, 87.1, 4.0),
        (&inner, Kind::Stripline, 0.15, 0.0, 52.3, 2.0),
        (&inner, Kind::DifferentialStripline, 0.15, 0.2, 94.3, 2.0),
        (&off_centre, Kind::Stripline, 0.15, 0.0, 59.5, 3.0),
        (&off_centre, Kind::DifferentialStripline, 0.15, 0.2, 100.4, 3.0),
    ];
    for (l, kind, width, gap, ohms, per_cent) in solved {
        near(l.z(kind, width, gap), ohms, per_cent, &format!("{kind:?}, w {width}, gap {gap}"));
    }

    // Far apart, a pair is two single lines.
    near(ms.z(Kind::DifferentialMicrostrip, w, 2.0), 2.0 * ms.z(Kind::Microstrip, w, 0.0), 1.0, "wide microstrip pair");
    near(sl.z(Kind::DifferentialStripline, 0.2, 3.0), 2.0 * sl.z(Kind::Stripline, 0.2, 0.0), 0.5, "wide stripline pair");
    // An offset pair, and the pair in an embedded line.
    let off = stripline(0.2, 0.4, er, 0.017).eval(Kind::DifferentialStripline, 0.15, 0.2);
    assert_eq!(off.model, Model::OffsetStripline);
    assert!(off.z0 < stripline(0.3, 0.3, er, 0.017).z(Kind::DifferentialStripline, 0.15, 0.2));
    assert!(embedded(h, 0.2, er, 0.035).z(Kind::DifferentialMicrostrip, w, 0.2) < ms.z(Kind::DifferentialMicrostrip, w, 0.2));

    // Coplanar pair: it couples more tightly as the lines approach, the side grounds lower it,
    // and with the grounds far off it is close to the coupled microstrip.
    let near_ground = Kind::DifferentialCoplanar { ground_gap: mm(0.15) };
    let far_ground = Kind::DifferentialCoplanar { ground_gap: mm(0.4) };
    let mut last = 0.0;
    for s in [0.1, 0.15, 0.25, 0.4] {
        let z = ms.z(near_ground, w, s);
        assert!(z > last, "rises with the pair gap");
        last = z;
        assert!(z < ms.z(far_ground, w, s), "side grounds lower the impedance");
        near(ms.z(far_ground, w, s), ms.z(Kind::DifferentialMicrostrip, w, s), 7.0, "coplanar pair, grounds far");
    }
    // Symmetry plane at half the pair gap: the odd mode of a very wide pair gap sees the side
    // ground on one side only, so it sits above the single line with grounds on both sides.
    let single = ms.z(Kind::Coplanar, w, 0.15);
    let wide = ms.z(near_ground, w, 3.0);
    assert!(wide > 2.0 * single && wide < 2.0 * ms.z(Kind::Microstrip, w, 0.0), "{wide} from {single}");
}

#[test]
fn solve_width_inverts_impedance() {
    let ms = masked(0.2, 4.2, 0.035, 0.025);
    let sl = stripline(0.2, 0.3, 4.2, 0.017);
    let pair = Kind::DifferentialCoplanar { ground_gap: mm(0.2) };
    let cases = [
        (&ms, Kind::Microstrip, 50.0, 0.0),
        (&sl, Kind::Stripline, 50.0, 0.0),
        (&ms, Kind::Coplanar, 50.0, 0.15),
        (&ms, Kind::DifferentialMicrostrip, 100.0, 0.2),
        (&sl, Kind::DifferentialStripline, 90.0, 0.2),
        (&ms, pair, 90.0, 0.15),
    ];
    for (l, kind, target, gap) in cases {
        let st = l.structure(kind);
        let found = solve_width(target, &st, mm(gap), &l.stack).unwrap();
        near(found.impedance.z0, target, 0.01, &format!("{kind:?}"));
        let at = |w: Nm| impedance(&st, w, mm(gap), &l.stack).unwrap();
        assert_eq!(at(found.width), found.impedance);
        // No neighbouring width on the 1 nm grid is closer.
        let miss = (found.impedance.z0 - target).abs();
        for w in [found.width - 1, found.width + 1] {
            assert!((at(w).z0 - target).abs() >= miss, "{kind:?}: {w} nm beats {} nm", found.width);
        }
        assert_eq!(solve_width(target, &st, mm(gap), &l.stack).unwrap(), found);
        for unreachable in [5000.0, 0.01] {
            assert_eq!(solve_width(unreachable, &st, mm(gap), &l.stack), Err(ImpedanceError::Unreachable), "{kind:?}");
        }

        let before = ALLOCATIONS.with(Cell::get);
        let again = solve_width(target, &st, mm(gap), &l.stack).unwrap();
        assert_eq!(ALLOCATIONS.with(Cell::get), before, "{kind:?} allocates");
        assert_eq!(again, found);
    }
    let st = ms.structure(Kind::Microstrip);
    for target in [0.0, -50.0, f64::NAN] {
        assert_eq!(solve_width(target, &st, 0, &ms.stack), Err(ImpedanceError::Unreachable), "{target}");
    }
}

#[test]
fn out_of_range_geometry_is_flagged() {
    let ms = microstrip(0.2, 4.2, 0.035);
    let flags = |l: &Line, kind, w, gap| l.eval(kind, w, gap).out_of_range;
    let ok = ms.eval(Kind::Microstrip, 0.35, 0.0);
    assert!(ok.in_range() && ok.out_of_range == RangeFlags::default());
    let wide = ms.eval(Kind::Microstrip, 25.0, 0.0);
    assert!(!wide.in_range() && wide.out_of_range.has(RangeFlags::WIDTH));
    assert!(flags(&microstrip(0.2, 200.0, 0.0), Kind::Microstrip, 0.2, 0.0).has(RangeFlags::PERMITTIVITY));

    assert_eq!(flags(&ms, Kind::DifferentialMicrostrip, 0.3, 0.2), RangeFlags::default());
    assert!(flags(&ms, Kind::DifferentialMicrostrip, 0.3, 4.0).has(RangeFlags::GAP));
    assert!(flags(&ms, Kind::DifferentialMicrostrip, 0.01, 0.2).has(RangeFlags::WIDTH));
    assert!(flags(&ms, Kind::DifferentialMicrostrip, 0.3, 0.05).has(RangeFlags::THICKNESS));
    assert!(flags(&ms, Kind::Coplanar, 0.3, 1.0).has(RangeFlags::GAP));
    assert!(flags(&ms, Kind::Coplanar, 0.3, 0.03).has(RangeFlags::THICKNESS));

    let sl = stripline(0.3, 0.3, 4.2, 0.017);
    assert!(flags(&sl, Kind::Stripline, 0.2, 0.0) == RangeFlags::default());
    assert!(flags(&sl, Kind::Stripline, 7.0, 0.0).has(RangeFlags::WIDTH));
    assert!(flags(&stripline(0.1, 0.8, 4.2, 0.017), Kind::Stripline, 0.2, 0.0).has(RangeFlags::OFFSET));
    assert!(flags(&stripline(0.05, 0.05, 4.2, 0.07), Kind::Stripline, 0.1, 0.0).has(RangeFlags::THICKNESS));
    assert!(flags(&sl, Kind::DifferentialStripline, 0.1, 0.2).has(RangeFlags::WIDTH));
    assert!(flags(&sl, Kind::DifferentialStripline, 0.3, 0.05).has(RangeFlags::GAP));

    // Geometry no model describes is an error, not a number.
    let err = |l: &Line, kind, w: f64, gap: f64| impedance(&l.structure(kind), mm(w), mm(gap), &l.stack).unwrap_err();
    assert_eq!(err(&ms, Kind::Stripline, 0.2, 0.0), ImpedanceError::NoReference);
    assert_eq!(err(&sl, Kind::Microstrip, 0.2, 0.0), ImpedanceError::Unsupported);
    assert_eq!(err(&sl, Kind::Coplanar, 0.2, 0.2), ImpedanceError::Unsupported);
    assert_eq!(err(&ms, Kind::Microstrip, 0.0, 0.0), ImpedanceError::BadGeometry);
    assert_eq!(err(&ms, Kind::Coplanar, 0.2, 0.0), ImpedanceError::BadGeometry);
    assert_eq!(err(&ms, Kind::DifferentialMicrostrip, 0.2, 0.0), ImpedanceError::BadGeometry);
    let open = line(vec![copper("F.Cu", 0.035), dielectric("d1", 0.2, 4.2), copper("B.Cu", 0.035)], LayerId::F_CU, &[]);
    assert_eq!(err(&open, Kind::Microstrip, 0.2, 0.0), ImpedanceError::NoReference);
    let mut lost = ms.structure(Kind::Microstrip);
    lost.layer = LayerId::inner(3);
    assert_eq!(impedance(&lost, mm(0.2), 0, &ms.stack).unwrap_err(), ImpedanceError::NotInStack);
}
