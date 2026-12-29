//! Reference planes of each signal layer (REQ_RTE_171, ARCH_SIG_002, ARCH_MODEL_002).
//!
//! The one place that decides which copper layers a layer references: impedance, delay and
//! return-path code asks [`reference_planes`] and derives nothing itself. The answer is derived
//! from the stack and the layer types on every call and never stored, so it follows every change
//! to either; only the user's override is stored, in [`LayerStack::reference_override`].

use ticad_model::stack::{LayerStack, StackKind, StackLayer, NO_REFERENCE};
use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::{Board, LayerDef, LayerId, NetId, Nm, Point};

/// One reference layer of a copper layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReferencePlane {
    pub layer: LayerId,
    /// Total thickness of the dielectric layers between the two copper layers.
    pub height: Nm,
}

/// The reference layers of a copper layer, one per side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReferencePlanes {
    pub above: Option<ReferencePlane>,
    pub below: Option<ReferencePlane>,
}

impl ReferencePlanes {
    /// True if neither side has a reference.
    pub fn is_unreferenced(&self) -> bool {
        self.above.is_none() && self.below.is_none()
    }
}

/// Whether a copper layer of this name is typed as a plane (`power`) or mixed.
fn is_reference_type(types: &[LayerDef], name: &str) -> bool {
    types.iter().any(|d| matches!(d.kind.as_str(), "power" | "mixed") && d.id.name() == name)
}

/// The reference layers of the copper layer `layer`: on each side the nearest copper layer of
/// plane or mixed type, or the layer the user's override names. An override may name any copper
/// layer on that side, or [`NO_REFERENCE`]; one naming anything else (a layer since removed or
/// moved to the other side) is ignored. `types` are the board's layer definitions, which hold the
/// copper layer types. A layer the stack does not hold has no reference.
pub fn reference_planes(stack: &LayerStack, types: &[LayerDef], layer: LayerId) -> ReferencePlanes {
    let name = layer.name();
    let Some(at) = stack.layers.iter().position(|l| l.kind == StackKind::Copper && l.name == name) else {
        return ReferencePlanes::default();
    };
    let over = stack.reference_override.get(&name);
    // `beyond` lists the stack layers on one side, nearest first.
    let side = |beyond: &mut dyn Iterator<Item = &StackLayer>, chosen: Option<&str>| {
        if chosen == Some(NO_REFERENCE) {
            return None;
        }
        let mut height = 0;
        let mut derived = None;
        for l in beyond {
            match l.kind {
                StackKind::Dielectric => height += l.thickness(),
                StackKind::Copper => {
                    let Some(id) = LayerId::from_name(&l.name) else { continue };
                    if chosen == Some(l.name.as_str()) {
                        return Some(ReferencePlane { layer: id, height });
                    }
                    if derived.is_none() && is_reference_type(types, &l.name) {
                        derived = Some(ReferencePlane { layer: id, height });
                    }
                }
                _ => {}
            }
        }
        derived
    };
    ReferencePlanes {
        above: side(&mut stack.layers[..at].iter().rev(), over.and_then(|o| o.above.as_deref())),
        below: side(&mut stack.layers[at + 1..].iter(), over.and_then(|o| o.below.as_deref())),
    }
}

/// The net of the plane copper on `layer` under `at`: that of the highest-priority copper zone
/// (not a rule area or a teardrop) with a net whose outline, less its cut-outs, holds the point.
pub fn plane_net_at(b: &Board, layer: LayerId, at: Point) -> Option<NetId> {
    let p = P::from(at);
    let holds = |ring: &[Point]| pt_in_poly(p, &ring.iter().map(|&q| P::from(q)).collect::<Vec<_>>());
    b.zones
        .iter()
        .filter(|z| z.keepout.is_none() && !z.teardrop && !z.net.is_none() && z.layers.contains(layer))
        .filter(|z| z.outline.split_first().is_some_and(|(outer, cutouts)| holds(outer) && !cutouts.iter().any(|c| holds(c))))
        .max_by_key(|z| z.priority)
        .map(|z| z.net)
}
