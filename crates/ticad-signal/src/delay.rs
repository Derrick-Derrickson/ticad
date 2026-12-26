//! Delay model: layer propagation velocity and via barrels (REQ_RTE_071, ARCH_SIG_001,
//! ARCH_MODEL_002).
//!
//! A segment's delay is converted to integer femtoseconds on its own and the integers are summed,
//! so no floating-point value is accumulated across segments and the total does not depend on the
//! order the segments are visited in.
//!
//! The via barrel is the z-axis copper between the two layers the signal enters and leaves at a
//! via, measured centre of copper to centre of copper from the layer stack thicknesses. The part
//! of the barrel beyond those two layers (a stub) is not counted here.

use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{LayerDef, LayerId, Nm};

use crate::refplane::{reference_planes, ReferencePlane};

/// Time in femtoseconds.
pub type Fs = i64;

/// Relative permittivity assumed where the stack gives none (FR4).
pub const DEFAULT_ER: f64 = 4.5;

/// Speed of light in vacuum, metres per second.
const C_M_PER_S: f64 = 299_792_458.0;

/// Propagation velocity of a layer, held as the delay per metre in whole femtoseconds so that
/// converting a length is integer arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity {
    /// Effective relative permittivity of the layer's surroundings.
    pub er_eff: f64,
    /// Delay of one metre of track in femtoseconds.
    pub fs_per_m: u64,
}

impl Velocity {
    /// Velocity of a signal in a medium of effective permittivity `er_eff` (at least 1).
    pub fn from_er_eff(er_eff: f64) -> Self {
        let er = if er_eff.is_finite() && er_eff >= 1.0 { er_eff } else { 1.0 };
        let fs_per_m = (er.sqrt() * 1e15 / C_M_PER_S).round() as u64;
        Velocity { er_eff: er, fs_per_m }
    }

    /// Delay of `len` nanometres, rounded once to whole femtoseconds.
    pub fn delay_fs(&self, len: Nm) -> Fs {
        let n = len.max(0) as i128 * self.fs_per_m as i128;
        ((n + 500_000_000) / 1_000_000_000) as Fs
    }

    /// Velocity in millimetres per nanosecond, for display.
    pub fn mm_per_ns(&self) -> f64 {
        1e12 / self.fs_per_m as f64
    }
}

/// Permittivity of one dielectric stack layer: the thickness-weighted mean over its parts.
pub(crate) fn dielectric_er(l: &StackLayer) -> f64 {
    let parts = std::iter::once(&l.slab).chain(l.sublayers.iter());
    let (mut num, mut den) = (0.0, 0.0);
    for s in parts {
        let t = s.thickness.max(0) as f64;
        num += t * s.epsilon_r.unwrap_or(DEFAULT_ER);
        den += t;
    }
    if den > 0.0 {
        num / den
    } else {
        l.slab.epsilon_r.unwrap_or(DEFAULT_ER)
    }
}

/// The dielectric next to the layer at `i`, looking up (`step` -1) or down (+1) the stack; none
/// if another copper layer or the stack edge comes first.
fn adjacent_dielectric(stack: &LayerStack, i: usize, step: isize) -> Option<&StackLayer> {
    let mut j = i as isize + step;
    while j >= 0 && (j as usize) < stack.layers.len() {
        let l = &stack.layers[j as usize];
        match l.kind {
            StackKind::Dielectric => return Some(l),
            StackKind::Copper => return None,
            _ => {}
        }
        j += step;
    }
    None
}

/// Thickness-weighted permittivity of the dielectrics between the stack positions `a` and `b`.
fn er_between(stack: &LayerStack, a: usize, b: usize) -> Option<f64> {
    let (mut num, mut den) = (0.0, 0.0);
    for l in stack.layers[a.min(b) + 1..a.max(b)].iter().filter(|l| l.kind == StackKind::Dielectric) {
        let t = l.thickness().max(0) as f64;
        num += t * dielectric_er(l);
        den += t;
    }
    (den > 0.0).then_some(num / den)
}

/// Propagation velocity on a copper layer, from the layer stack.
///
/// On each side the dielectric constant is that of the height up to the reference plane
/// ([`reference_planes`], which needs the layer types in `types`), or of the adjacent dielectric
/// where that side has none. The effective value of an inner layer is the mean of the two sides;
/// of an outer layer, the mean of its one side and air, `(er + 1) / 2`. A per-layer override in
/// [`LayerStack::er_eff_override`] replaces the derived value. A layer the stack does not hold
/// gets the default FR4 value.
pub fn velocity(stack: &LayerStack, types: &[LayerDef], layer: LayerId) -> Velocity {
    let name = layer.name();
    if let Some(&e) = stack.er_eff_override.get(&name) {
        return Velocity::from_er_eff(e);
    }
    let Some(i) = copper_index(stack, layer) else {
        return Velocity::from_er_eff(DEFAULT_ER);
    };
    let planes = reference_planes(stack, types, layer);
    let side = |plane: Option<ReferencePlane>, step: isize| {
        plane
            .and_then(|p| er_between(stack, i, copper_index(stack, p.layer)?))
            .or_else(|| adjacent_dielectric(stack, i, step).map(dielectric_er))
    };
    let above = side(planes.above, -1);
    let below = side(planes.below, 1);
    let er_eff = match (above, below) {
        (Some(a), Some(b)) => (a + b) / 2.0,
        (Some(e), None) | (None, Some(e)) => (e + 1.0) / 2.0,
        (None, None) => DEFAULT_ER,
    };
    Velocity::from_er_eff(er_eff)
}

/// Stack position of a copper layer, by name.
fn copper_index(stack: &LayerStack, layer: LayerId) -> Option<usize> {
    let name = layer.name();
    stack.layers.iter().position(|l| l.kind == StackKind::Copper && l.name == name)
}

/// Barrel length between two copper layers: half of each layer's copper plus everything between
/// them, from the stack thicknesses. Zero if either layer is not in the stack or they are the
/// same layer.
pub fn barrel_length(stack: &LayerStack, a: LayerId, b: LayerId) -> Nm {
    let (Some(ia), Some(ib)) = (copper_index(stack, a), copper_index(stack, b)) else { return 0 };
    if ia == ib {
        return 0;
    }
    let (lo, hi) = (ia.min(ib), ia.max(ib));
    let between: Nm = stack.layers[lo + 1..hi].iter().map(StackLayer::thickness).sum();
    (stack.layers[lo].thickness() + stack.layers[hi].thickness()) / 2 + between
}

/// Delay of the barrel between two copper layers, at the velocity of the dielectrics it crosses
/// (thickness-weighted). Rounded once to whole femtoseconds.
pub fn barrel_delay_fs(stack: &LayerStack, a: LayerId, b: LayerId) -> Fs {
    let len = barrel_length(stack, a, b);
    if len == 0 {
        return 0;
    }
    Velocity::from_er_eff(barrel_er(stack, a, b)).delay_fs(len)
}

/// Thickness-weighted permittivity of the dielectrics a barrel between two copper layers
/// crosses; the default FR4 value when the stack gives none.
pub(crate) fn barrel_er(stack: &LayerStack, a: LayerId, b: LayerId) -> f64 {
    let (Some(ia), Some(ib)) = (copper_index(stack, a), copper_index(stack, b)) else { return DEFAULT_ER };
    er_between(stack, ia, ib).unwrap_or(DEFAULT_ER)
}
