//! Closed-form impedance models (REQ_RUL_188, ARCH_SIG_002).
//!
//! [`impedance`] relates a width and gap to the characteristic impedance and effective dielectric
//! constant of a line on the layer stack; [`solve_width`] is its inverse. Evaluation is a few
//! microseconds of floating point and allocates nothing. The reference planes come from
//! [`crate::reference_planes`]; this module derives none.
//!
//! | line | model |
//! |---|---|
//! | microstrip | Hammerstad and Jensen 1980, with their copper thickness correction |
//! | covered or buried microstrip | the above with Brooks' exponential cover term |
//! | microstrip pair | Kirschning and Jansen 1984, with Jansen's thickness correction 1978 |
//! | stripline | Wheeler 1978; off centre, the two half capacitances added |
//! | stripline pair | Cohn 1955 |
//! | grounded coplanar, single and pair | Ghione and Naldi 1987 conformal mapping, with parallel-plate side walls for thickness |
//!
//! All lengths enter the formulas as ratios, so they are evaluated in nanometres. The models are
//! static (no dispersion) and lossless. Each has a validity range; a result outside it is still
//! returned, with [`Impedance::out_of_range`] saying which limit was passed.
//!
//! The differential forms report the differential impedance (twice the odd-mode impedance) and the
//! odd-mode effective dielectric constant.

use std::f64::consts::{E, FRAC_PI_2, PI};

use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{LayerId, Nm};

use crate::delay::dielectric_er;
use crate::refplane::{ReferencePlane, ReferencePlanes};

/// Impedance in ohms.
pub type Ohms = f64;

/// Impedance of free space, ohms.
const ETA0: f64 = 376.730_313_668;

/// Permittivity assumed for a solder mask or coverlay that gives none (KiCad's default mask).
pub(crate) const DEFAULT_MASK_ER: f64 = 3.3;

/// Decay of the field above a microstrip, per substrate height, from D. Brooks, "Embedded
/// microstrip impedance formula", Printed Circuit Design, 2000 (also used by IPC-2141A).
const COVER_DECAY: f64 = 1.55;

/// Narrowest width [`solve_width`] returns.
const MIN_WIDTH: Nm = 1_000;
/// Widest width [`solve_width`] searches, further limited to [`MAX_WIDTH_HEIGHTS`] plane heights.
const MAX_WIDTH: Nm = 100_000_000;
const MAX_WIDTH_HEIGHTS: f64 = 100.0;

/// The kind of line. `width` is that of one trace; `gap` in [`impedance`] is the distance to the
/// side ground of a single coplanar line, the distance between the traces of a pair, and unused for
/// a single microstrip or stripline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One reference plane: on an outer layer or buried, which the stack decides.
    Microstrip,
    /// A reference plane on both sides, centred or off centre, which the stack decides.
    Stripline,
    /// Coplanar waveguide with ground: side ground on the signal layer and one reference plane.
    Coplanar,
    DifferentialMicrostrip,
    DifferentialStripline,
    /// A coplanar pair; `ground_gap` is from each trace to the side ground.
    DifferentialCoplanar { ground_gap: Nm },
}

impl Kind {
    pub fn is_differential(self) -> bool {
        matches!(self, Kind::DifferentialMicrostrip | Kind::DifferentialStripline | Kind::DifferentialCoplanar { .. })
    }
}

/// A kind of line on one signal layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Structure {
    pub kind: Kind,
    /// The signal layer.
    pub layer: LayerId,
    /// The planes it references, from [`crate::reference_planes`].
    pub planes: ReferencePlanes,
}

/// The geometry a result was computed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// Microstrip on the face of the board, bare or under solder mask.
    SurfaceMicrostrip,
    /// Microstrip with dielectric laminate above it.
    EmbeddedMicrostrip,
    SymmetricStripline,
    OffsetStripline,
    Coplanar,
}

/// The limits of a model's validity range that a geometry passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RangeFlags(pub u8);

impl RangeFlags {
    /// Trace width against the plane height or spacing.
    pub const WIDTH: RangeFlags = RangeFlags(1);
    /// Pair gap or side-ground gap.
    pub const GAP: RangeFlags = RangeFlags(2);
    /// Copper thickness against the height, spacing or gap.
    pub const THICKNESS: RangeFlags = RangeFlags(4);
    /// Dielectric constant.
    pub const PERMITTIVITY: RangeFlags = RangeFlags(8);
    /// Stripline too far off centre.
    pub const OFFSET: RangeFlags = RangeFlags(16);

    pub fn has(self, flag: RangeFlags) -> bool {
        self.0 & flag.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn set_if(&mut self, outside: bool, flag: RangeFlags) {
        if outside {
            self.0 |= flag.0;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impedance {
    /// Characteristic impedance; differential impedance for a pair.
    pub z0: Ohms,
    /// Effective dielectric constant; of the odd mode for a pair.
    pub er_eff: f64,
    pub model: Model,
    pub out_of_range: RangeFlags,
}

impl Impedance {
    pub fn in_range(&self) -> bool {
        self.out_of_range.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImpedanceError {
    /// The signal layer or a reference plane is not a copper layer of the stack.
    NotInStack,
    /// The structure needs a reference plane that the layer does not have.
    NoReference,
    /// No model describes this kind of line between these planes (a microstrip or coplanar line
    /// with planes on both sides).
    Unsupported,
    /// A width, gap or height that is zero or negative, or a geometry with no finite result.
    BadGeometry,
    /// No width gives the target impedance.
    Unreachable,
}

/// The impedance and effective dielectric constant of `structure` with traces `width` wide.
pub fn impedance(structure: &Structure, width: Nm, gap: Nm, stack: &LayerStack) -> Result<Impedance, ImpedanceError> {
    Section::of(structure, stack)?.evaluate(width, gap)
}

/// A width found by [`solve_width`] and the line it gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solution {
    pub width: Nm,
    pub impedance: Impedance,
}

/// The trace width that gives `target` ohms (differential ohms for a pair) with the gap held.
///
/// Impedance falls as the width grows, so the width is bracketed by doubling from 1 um and then
/// bisected on whole nanometres until the bracket is 1 nm wide, a number of steps fixed by the
/// bracket alone. Of the two widths left, the one whose impedance is nearer the target is returned;
/// on a tie, the narrower.
pub fn solve_width(target: Ohms, structure: &Structure, gap: Nm, stack: &LayerStack) -> Result<Solution, ImpedanceError> {
    let section = Section::of(structure, stack)?;
    let widest = ((section.height() * MAX_WIDTH_HEIGHTS) as Nm).clamp(MIN_WIDTH, MAX_WIDTH);
    let at = |width: Nm| section.evaluate(width, gap).map(|impedance| Solution { width, impedance });
    let mut narrow = at(MIN_WIDTH)?;
    if !target.is_finite() || narrow.impedance.z0 < target {
        return Err(ImpedanceError::Unreachable);
    }
    let mut wide = loop {
        let next = at((narrow.width * 2).min(widest))?;
        if next.impedance.z0 <= target {
            break next;
        }
        if next.width == widest {
            return Err(ImpedanceError::Unreachable);
        }
        narrow = next;
    };
    while wide.width - narrow.width > 1 {
        let mid = at(narrow.width + (wide.width - narrow.width) / 2)?;
        if mid.impedance.z0 > target {
            narrow = mid;
        } else {
            wide = mid;
        }
    }
    let miss = |s: &Solution| (s.impedance.z0 - target).abs();
    Ok(if miss(&narrow) <= miss(&wide) { narrow } else { wide })
}

/// Dielectric and mask on the open side of a microstrip or coplanar line, nanometres.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cover {
    pub(crate) laminate: f64,
    pub(crate) laminate_er: f64,
    pub(crate) mask: f64,
    pub(crate) mask_er: f64,
}

impl Cover {
    /// The effective permittivity of a line that has `eps` with air above, once covered. `er` is
    /// the substrate's and `length` the distance over which the field above decays.
    ///
    /// The share of the field in air, `(er - eps) / (er - 1)`, is filled by the cover in the
    /// proportion `1 - exp(-1.55 c / length)` for a cover `c` thick, the exponential of Brooks'
    /// embedded microstrip formula, referred to the board surface so that no cover gives the
    /// surface line exactly.
    fn apply(&self, eps: f64, er: f64, length: f64) -> f64 {
        let filled = |c: f64| 1.0 - (-COVER_DECAY * c / length).exp();
        let air = if er > 1.0 { ((er - eps) / (er - 1.0)).clamp(0.0, 1.0) } else { 0.5 };
        let under = filled(self.laminate);
        eps + air * ((self.laminate_er - 1.0) * under + (self.mask_er - 1.0) * (filled(self.laminate + self.mask) - under))
    }
}

/// One side of a signal layer up to its reference plane: height in nanometres and permittivity.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side {
    pub(crate) h: f64,
    pub(crate) er: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Sides {
    /// One plane.
    Open(Side, Cover),
    /// A plane on both sides: above, below.
    Closed(Side, Side),
}

/// Everything about a line that does not depend on its width and gap.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Section {
    kind: Kind,
    /// Copper thickness, nanometres.
    pub(crate) t: f64,
    pub(crate) sides: Sides,
}

fn copper_at(stack: &LayerStack, layer: LayerId) -> Option<usize> {
    stack.layers.iter().position(|l| l.kind == StackKind::Copper && LayerId::from_name(&l.name) == Some(layer))
}

/// Total thickness of `layers` and their thickness-weighted permittivity.
fn mean_er<'a>(layers: impl Iterator<Item = &'a StackLayer>, er: impl Fn(&StackLayer) -> f64) -> (f64, f64) {
    let (mut sum, mut thickness) = (0.0, 0.0);
    for l in layers {
        let t = l.thickness().max(0) as f64;
        sum += t * er(l);
        thickness += t;
    }
    (thickness, if thickness > 0.0 { sum / thickness } else { 1.0 })
}

fn mask_er(l: &StackLayer) -> f64 {
    l.slab.epsilon_r.unwrap_or(DEFAULT_MASK_ER)
}

impl Section {
    pub(crate) fn of(structure: &Structure, stack: &LayerStack) -> Result<Section, ImpedanceError> {
        use ImpedanceError::*;
        let at = copper_at(stack, structure.layer).ok_or(NotInStack)?;
        let side = |plane: ReferencePlane| -> Result<Side, ImpedanceError> {
            let p = copper_at(stack, plane.layer).ok_or(NotInStack)?;
            let between = stack.layers[at.min(p) + 1..at.max(p)].iter().filter(|l| l.kind == StackKind::Dielectric);
            let (h, er) = mean_er(between, dielectric_er);
            if h > 0.0 {
                Ok(Side { h, er })
            } else {
                Err(BadGeometry)
            }
        };
        let stripline = matches!(structure.kind, Kind::Stripline | Kind::DifferentialStripline);
        let sides = match (structure.planes.above, structure.planes.below) {
            (Some(a), Some(b)) if stripline => Sides::Closed(side(a)?, side(b)?),
            (Some(_), Some(_)) => return Err(Unsupported),
            _ if stripline => return Err(NoReference),
            (above, below) => {
                let plane = above.or(below).ok_or(NoReference)?;
                // The open side is the one away from the plane.
                let open = if above.is_some() { &stack.layers[at + 1..] } else { &stack.layers[..at] };
                let of = |kinds: &'static [StackKind]| open.iter().filter(move |l| kinds.contains(&l.kind));
                let (laminate, laminate_er) = mean_er(of(&[StackKind::Dielectric]), dielectric_er);
                let (mask, mask_er) = mean_er(of(&[StackKind::SolderMask, StackKind::Coverlay]), mask_er);
                Sides::Open(side(plane)?, Cover { laminate, laminate_er, mask, mask_er })
            }
        };
        Ok(Section { kind: structure.kind, t: stack.layers[at].thickness().max(0) as f64, sides })
    }

    /// The nearer plane height.
    fn height(&self) -> f64 {
        match self.sides {
            Sides::Open(s, _) => s.h,
            Sides::Closed(a, b) => a.h.min(b.h),
        }
    }

    fn evaluate(&self, width: Nm, gap: Nm) -> Result<Impedance, ImpedanceError> {
        let uses_gap = !matches!(self.kind, Kind::Microstrip | Kind::Stripline);
        let ground_gap = match self.kind {
            Kind::DifferentialCoplanar { ground_gap } => ground_gap,
            _ => 1,
        };
        if width <= 0 || (uses_gap && gap <= 0) || ground_gap <= 0 {
            return Err(ImpedanceError::BadGeometry);
        }
        let (w, s, t) = (width as f64, gap as f64, self.t);
        let mut flags = RangeFlags::default();
        let (z0, er_eff, model) = match self.sides {
            Sides::Closed(a, b) => {
                let pair = self.kind.is_differential().then_some(s);
                let (z, eps) = stripline(w, pair, t, a, b, &mut flags)?;
                let model = if a.h == b.h { Model::SymmetricStripline } else { Model::OffsetStripline };
                (z, eps, model)
            }
            Sides::Open(sub, cover) => {
                flags.set_if(!(1.0..=if self.kind == Kind::Microstrip { 128.0 } else { 18.0 }).contains(&sub.er), RangeFlags::PERMITTIVITY);
                let buried = if cover.laminate > 0.0 { Model::EmbeddedMicrostrip } else { Model::SurfaceMicrostrip };
                // (impedance and permittivity with air above, decay length of the field there)
                let (z, eps, length, model) = match self.kind {
                    Kind::Microstrip => {
                        let (z, eps) = microstrip(w, sub.h, t, sub.er, &mut flags);
                        (z, eps, sub.h, buried)
                    }
                    Kind::DifferentialMicrostrip => {
                        let (z, eps) = microstrip_odd(w, s, sub.h, t, sub.er, &mut flags);
                        // The odd mode's field is as tight as the closer of plane and partner.
                        (z, eps, sub.h.min(s), buried)
                    }
                    Kind::Coplanar => {
                        let (z, eps) = coplanar(w, s, None, sub, t, &mut flags);
                        (z, eps, sub.h.min(s), Model::Coplanar)
                    }
                    Kind::DifferentialCoplanar { ground_gap } => {
                        let g = ground_gap as f64;
                        let (z, eps) = coplanar(w, g, Some(s), sub, t, &mut flags);
                        (z, eps, sub.h.min(g).min(s), Model::Coplanar)
                    }
                    Kind::Stripline | Kind::DifferentialStripline => return Err(ImpedanceError::NoReference),
                };
                let covered = cover.apply(eps, sub.er, length);
                (z * (eps / covered).sqrt(), covered, model)
            }
        };
        let z0 = if self.kind.is_differential() { 2.0 * z0 } else { z0 };
        if !(z0.is_finite() && z0 > 0.0 && er_eff.is_finite()) {
            return Err(ImpedanceError::BadGeometry);
        }
        Ok(Impedance { z0, er_eff, model, out_of_range: flags })
    }
}

// Microstrip: E. Hammerstad and O. Jensen, "Accurate models for microstrip computer-aided design",
// IEEE MTT-S Digest, 1980. Stated accuracy 0.2 % for er <= 128 and 0.01 <= w/h <= 100.

/// Impedance of a microstrip in air, `u` = w/h.
pub(crate) fn air_microstrip(u: f64) -> f64 {
    let f = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    ETA0 / (2.0 * PI) * (f / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// Effective permittivity of a zero-thickness microstrip.
fn microstrip_er(u: f64, er: f64) -> f64 {
    let a = 1.0 + ((u.powi(4) + (u / 52.0).powi(2)) / (u.powi(4) + 0.432)).ln() / 49.0 + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((er - 0.9) / (er + 3.0)).max(0.0).powf(0.053);
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b)
}

/// The widening, in substrate heights, that copper `th` heights thick gives a strip in air and on
/// the substrate.
fn thickness_widening(u: f64, th: f64, er: f64) -> (f64, f64) {
    if th <= 0.0 {
        return (0.0, 0.0);
    }
    let tanh = (6.517 * u).sqrt().tanh();
    let air = th / PI * (1.0 + 4.0 * E * tanh * tanh / th).ln();
    let on_substrate = air / 2.0 * (1.0 + 1.0 / (er - 1.0).max(0.0).sqrt().cosh());
    (air, on_substrate)
}

/// Impedance and effective permittivity of a bare surface microstrip.
fn microstrip(w: f64, h: f64, t: f64, er: f64, flags: &mut RangeFlags) -> (f64, f64) {
    let (u, th) = (w / h, t / h);
    flags.set_if(!(0.01..=100.0).contains(&u), RangeFlags::WIDTH);
    flags.set_if(th > 1.0, RangeFlags::THICKNESS);
    let (air, on_substrate) = thickness_widening(u, th, er);
    let eps = microstrip_er(u + on_substrate, er);
    let z = air_microstrip(u + on_substrate) / eps.sqrt();
    let ratio = air_microstrip(u + air) / air_microstrip(u + on_substrate);
    (z, eps * ratio * ratio)
}

/// Odd-mode impedance and effective permittivity of a bare surface microstrip pair: M. Kirschning
/// and R. H. Jansen, "Accurate wide-range design equations for the frequency-dependent
/// characteristic of parallel coupled microstrip lines", IEEE Trans. MTT-32, 1984 (static part;
/// within 1 % for 0.1 <= w/h <= 10, 0.1 <= s/h <= 10, 1 <= er <= 18). Thickness widens the strips
/// as in R. H. Jansen, "High-speed computation of single and coupled microstrip parameters",
/// IEEE Trans. MTT-26, 1978, valid for s >= 2t.
fn microstrip_odd(w: f64, s: f64, h: f64, t: f64, er: f64, flags: &mut RangeFlags) -> (f64, f64) {
    let (mut u, g, th) = (w / h, s / h, t / h);
    flags.set_if(!(0.1..=10.0).contains(&u), RangeFlags::WIDTH);
    flags.set_if(!(0.1..=10.0).contains(&g), RangeFlags::GAP);
    flags.set_if(s < 2.0 * t, RangeFlags::THICKNESS);
    if th > 0.0 {
        let widening = thickness_widening(u, th, er).1;
        let across_gap = th / (er * g);
        u += widening * (1.0 - 0.5 * (-0.69 * widening / across_gap).exp()) + across_gap;
    }
    // The single line of the same width.
    let single = microstrip_er(u, er);
    let z_single = air_microstrip(u) / single.sqrt();

    let mean = 0.5 * (er + 1.0);
    let a = 0.7287 * (single - mean) * (1.0 - (-0.179 * u).exp());
    let b = 0.747 * er / (0.15 + er);
    let c = b - (b - 0.207) * (-0.414 * u).exp();
    let d = 0.593 + 0.694 * (-0.562 * u).exp();
    let eps = (mean + a - single) * (-c * g.powf(d)).exp() + single;

    let q1 = 0.8695 * u.powf(0.194);
    let q2 = 1.0 + 0.7519 * g + 0.189 * g.powf(2.31);
    let q3 = 0.1975 + (16.6 + (8.4 / g).powi(6)).powf(-0.387) + (g.powi(10) / (1.0 + (g / 3.4).powi(10))).ln() / 241.0;
    let q4 = 2.0 * q1 / q2 / ((-g).exp() * u.powf(q3) + (2.0 - (-g).exp()) * u.powf(-q3));
    let q5 = 1.794 + 1.14 * (1.0 + 0.638 / (g + 0.517 * g.powf(2.43))).ln();
    let q6 = 0.2305 + (g.powi(10) / (1.0 + (g / 5.8).powi(10))).ln() / 281.3 + (1.0 + 0.598 * g.powf(1.154)).ln() / 5.1;
    let q7 = (10.0 + 190.0 * g * g) / (1.0 + 82.3 * g.powi(3));
    let q8 = (-6.5 - 0.95 * g.ln() - (g / 0.15).powi(5)).exp();
    let q9 = q7.ln() * (q8 + 1.0 / 16.5);
    let q10 = (q2 * q4 - q5 * (u.ln() * q6 * u.powf(-q9)).exp()) / q2;
    let z = z_single * (single / eps).sqrt() / (1.0 - q10 * single.sqrt() * z_single / ETA0);
    (z, eps)
}

/// Arithmetic-geometric mean of 1 and `k`, by a fixed number of steps (converged to double
/// precision well before the last for any `k` above 1e-30).
fn agm(k: f64) -> f64 {
    let (mut a, mut b) = (1.0, k);
    for _ in 0..12 {
        (a, b) = ((a + b) / 2.0, (a * b).sqrt());
    }
    a
}

/// K(k) / K(k'), complete elliptic integrals of the first kind, from the modulus and its
/// complement `kc` (passed separately so that neither loses precision near 1).
fn k_ratio(k: f64, kc: f64) -> f64 {
    agm(k) / agm(kc)
}

/// Grounded coplanar waveguide, single (`pair` none) or the odd mode of a pair `pair` apart, with
/// side ground `g` from each trace.
///
/// G. Ghione and C. U. Naldi, "Coplanar waveguides for MMIC applications: effect of upper
/// shielding, conductor backing, finite-extent ground planes, and line-to-line coupling", IEEE
/// Trans. MTT-35, 1987: the air and substrate half-spaces are mapped separately, the slots taken
/// as magnetic walls and, for the odd mode, the symmetry plane as an electric wall. The single line
/// is the grounded coplanar formula of B. C. Wadell, "Transmission Line Design Handbook", 1991. Copper
/// thickness adds the parallel-plate capacitance of the side walls facing across each slot. (The
/// effective-width correction of Gupta et al., made for thin MMIC metal, lowers the impedance by
/// about twice what a field solution does at PCB copper weights, so it is not used.)
///
/// The range taken as valid is 0.05 <= w/(w + 2g) <= 0.95, g <= 2h (beyond it the line is a
/// microstrip to which the mapping is a poor fit), t below every gap and 1 <= er <= 18.
fn coplanar(w: f64, g: f64, pair: Option<f64>, sub: Side, t: f64, flags: &mut RangeFlags) -> (f64, f64) {
    let smallest = pair.map_or(g, |s| s.min(g));
    flags.set_if(!(0.05..=0.95).contains(&(w / (w + 2.0 * g))), RangeFlags::WIDTH);
    flags.set_if(g > 2.0 * sub.h, RangeFlags::GAP);
    flags.set_if(t >= smallest, RangeFlags::THICKNESS);
    // The two half-space capacitances, over the permittivity.
    let (air, substrate) = match pair {
        None => {
            let b = w + 2.0 * g;
            let in_air = k_ratio(w / b, 2.0 * (g * (w + g)).sqrt() / b);
            let (x, y) = (PI * w / (4.0 * sub.h), PI * b / (4.0 * sub.h));
            let k = x.tanh() / y.tanh();
            let kc = ((y - x).sinh() * (y + x).sinh()).sqrt() / (x.cosh() * y.sinh());
            (2.0 * in_air, 2.0 * k_ratio(k, kc))
        }
        Some(s) => {
            // Inner edge, outer edge and ground edge, from the symmetry plane.
            let x1 = s / 2.0;
            let x2 = x1 + w;
            let x3 = x2 + g;
            // Air: u = x^2 maps the quarter plane to a half plane.
            let even = w * (x2 + x1) / ((x3 - x1) * (x3 + x1));
            let even_c = g * (x3 + x2) / ((x3 - x1) * (x3 + x1));
            let in_air = k_ratio(even.sqrt() * x3 / x2, even_c.sqrt() * x1 / x2);
            // Substrate: u = tanh^2(pi x / 2h).
            let (a1, a2, a3) = (PI * x1 / (2.0 * sub.h), PI * x2 / (2.0 * sub.h), PI * x3 / (2.0 * sub.h));
            let diff = |i: f64, j: f64| (i - j).sinh() * (i + j).sinh();
            let even = diff(a2, a1) / diff(a3, a1) * (a3.cosh() / a2.cosh()).powi(2);
            let even_c = diff(a3, a2) / diff(a3, a1) * (a1.cosh() / a2.cosh()).powi(2);
            let k = even.sqrt() * a3.tanh() / a2.tanh();
            let kc = even_c.sqrt() * a1.tanh() / a2.tanh();
            (in_air, k_ratio(k, kc))
        }
    };
    // The facing side walls of thick copper, as parallel plates with air between: t / g across
    // each ground gap and, in the odd mode, t / (s / 2) to the symmetry plane.
    let walls = pair.map_or(2.0 * t / g, |s| t / g + 2.0 * t / s);
    let (flat, filled) = (air + substrate + walls, air + sub.er * substrate + walls);
    let eps = filled / flat;
    (ETA0 / (eps.sqrt() * flat), eps)
}

/// Impedance in air of one stripline centred between planes `b` apart: H. A. Wheeler,
/// "Transmission-line properties of a strip line between parallel planes", IEEE Trans. MTT-26,
/// 1978. Stated accuracy 0.5 % for w'/(b - t) < 10; taken as valid for t/b <= 0.25.
fn centred_air(w: f64, b: f64, t: f64, flags: &mut RangeFlags) -> f64 {
    let x = t / b;
    flags.set_if(x > 0.25, RangeFlags::THICKNESS);
    let widening = if x > 0.0 {
        let m = 6.0 * (1.0 - x) / (3.0 - x);
        x / (PI * (1.0 - x)) * (1.0 - 0.5 * ((x / (2.0 - x)).powi(2) + (0.0796 * x / (w / b + 1.1 * x)).powf(m)).ln())
    } else {
        0.0
    };
    let wide = w / (b - t) + widening;
    flags.set_if(wide >= 10.0, RangeFlags::WIDTH);
    let a = 1.0 / wide;
    let q = 8.0 / PI * a;
    30.0 * (4.0 / PI * a * (q + (q * q + 6.27).sqrt())).ln_1p()
}

/// Odd-mode impedance in air of an edge-coupled pair centred between planes `b` apart: S. B. Cohn,
/// "Shielded coupled-strip transmission line", IRE Trans. MTT-3, 1955. Exact for no thickness; the
/// thickness correction through the fringing capacitance is valid for w/(b - t) >= 0.35, s >= 5t
/// and t/b <= 0.1.
fn centred_odd_air(w: f64, s: f64, b: f64, t: f64, flags: &mut RangeFlags) -> f64 {
    let (a, c) = (FRAC_PI_2 * w / b, FRAC_PI_2 * (w + s) / b);
    // k = tanh(a) / tanh(c).
    let k = a.tanh() / c.tanh();
    let kc = ((c - a).sinh() * (c + a).sinh()).sqrt() / (a.cosh() * c.sinh());
    let odd = ETA0 / 4.0 / k_ratio(k, kc);
    if t <= 0.0 {
        return odd;
    }
    let x = t / b;
    flags.set_if(w / (b - t) < 0.35, RangeFlags::WIDTH);
    flags.set_if(s < 5.0 * t, RangeFlags::GAP);
    flags.set_if(x > 0.1, RangeFlags::THICKNESS);
    // Fringing capacitance with thickness, over that without.
    let thin = 1.0 / (1.0 - x);
    let fringe = (2.0 * thin * thin.ln_1p() - (thin - 1.0) * (thin * thin - 1.0).ln()) / (2.0 * 2.0_f64.ln());
    let single_flat = ETA0 / 4.0 / k_ratio(a.tanh(), 1.0 / a.cosh());
    let single = centred_air(w, b, t, flags);
    1.0 / (1.0 / single + fringe * (1.0 / odd - 1.0 / single_flat))
}

/// Stripline, single or the odd mode of a pair, with planes `above` and `below`.
///
/// Off centre, the line's capacitance is half that of the line centred at the upper distance plus
/// half that centred at the lower (IPC-2141A; B. C. Wadell, 1991), each with its own side's
/// permittivity. At equal distances this is the centred line. Taken as valid to a 4:1 offset.
fn stripline(w: f64, pair: Option<f64>, t: f64, above: Side, below: Side, flags: &mut RangeFlags) -> Result<(f64, f64), ImpedanceError> {
    flags.set_if(above.h.max(below.h) > 4.0 * above.h.min(below.h), RangeFlags::OFFSET);
    let (mut air, mut filled) = (0.0, 0.0);
    for side in [above, below] {
        flags.set_if(!(1.0..=128.0).contains(&side.er), RangeFlags::PERMITTIVITY);
        let b = 2.0 * side.h + t;
        let z = match pair {
            Some(s) => centred_odd_air(w, s, b, t, flags),
            None => centred_air(w, b, t, flags),
        };
        if !(z.is_finite() && z > 0.0) {
            return Err(ImpedanceError::BadGeometry);
        }
        air += 0.5 / z;
        filled += 0.5 * side.er / z;
    }
    let eps = filled / air;
    Ok((1.0 / (air * eps.sqrt()), eps))
}
