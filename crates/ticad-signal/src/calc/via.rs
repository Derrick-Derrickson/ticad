//! Electrical and thermal properties of a plated via barrel (REQ_RUL_210, ARCH_SIG_004).
//!
//! The drill is the finished hole diameter `d`, so the plating of thickness `t` is an annulus of
//! area `A = pi (d + t) t`. Each result is a closed-form estimate, and its source and what it
//! leaves out are in the constant named after it.

use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, LayerId, Nm};
use ticad_rules::resolver::copper_subject;
use ticad_rules::{Resolver, RuleKind};

use super::current::{current_for_width, ChartData, Conductor, Method};
use super::{
    copper_resistance, positive, Amps, Area, CalcError, Celsius, Farads, Henries, Ohms, Rise,
    ThermalResistance,
};
use crate::delay::{barrel_er, barrel_length};

/// Thermal conductivity of pure copper near room temperature, W/(m K).
pub const COPPER_THERMAL_CONDUCTIVITY: f64 = 401.0;

pub const RESISTANCE_SOURCE: &str =
    "R = rho L / A, annealed copper (IEC 60028) over the annulus A = pi (d + t) t; plated copper may be more resistive";
pub const CURRENT_SOURCE: &str =
    "IPC-2221 inner-conductor chart applied to the barrel cross-section; conservative, ignores heat leaving by the pads and planes";
pub const THERMAL_SOURCE: &str =
    "theta = L / (k A), k = 401 W/(m K) for copper; axial conduction in the barrel only, hole unfilled";
pub const CAPACITANCE_SOURCE: &str =
    "C = 1.41 er T D1 / (D2 - D1) pF, inches (Johnson and Graham, High-Speed Digital Design, 1993); pad D1 in anti-pad D2, estimate";
pub const INDUCTANCE_SOURCE: &str =
    "L = 5.08 h (ln(4 h / d) + 1) nH, inches (Johnson and Graham, High-Speed Digital Design, 1993); partial self-inductance, ignores the return path";

const NM_PER_INCH: f64 = 25_400_000.0;

/// The dimensions and material of one via.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViaGeometry {
    /// Finished hole diameter.
    pub drill: Nm,
    /// Barrel plating thickness.
    pub plating: Nm,
    /// Pad diameter.
    pub pad: Nm,
    /// Diameter of the clearance hole in the planes the via passes.
    pub anti_pad: Nm,
    /// Barrel length.
    pub length: Nm,
    /// Relative permittivity of the dielectric around the barrel.
    pub er: f64,
}

/// What a via does electrically and thermally.
#[derive(Clone, Debug, PartialEq)]
pub struct ViaProperties {
    /// Copper cross-section of the barrel.
    pub area: Area,
    pub resistance: Ohms,
    pub current: Amps,
    pub thermal_resistance: ThermalResistance,
    pub capacitance: Farads,
    pub inductance: Henries,
    /// Where an answer leaves the range of its chart.
    pub notes: Vec<String>,
}

/// The [`INDUCTANCE_SOURCE`] formula for a barrel `length` long with a hole `drill` wide, both
/// in nanometres. Not positive where the barrel is too short for the formula.
pub(crate) fn barrel_inductance(length: f64, drill: f64) -> Henries {
    let (length_in, drill_in) = (length / NM_PER_INCH, drill / NM_PER_INCH);
    Henries(5.08 * length_in * ((4.0 * length_in / drill_in).ln() + 1.0) * 1e-9)
}

/// The properties of a via, with the current that heats it by `rise` and the resistance at
/// `temperature`.
pub fn properties(
    data: &ChartData,
    via: &ViaGeometry,
    rise: Rise,
    temperature: Celsius,
) -> Result<ViaProperties, CalcError> {
    let d = positive("the drill diameter", via.drill as f64)?;
    let t = positive("the plating thickness", via.plating as f64)?;
    let h = positive("the barrel length", via.length as f64)?;
    positive("the temperature rise", rise.0)?;
    if via.pad <= via.drill {
        return Err(CalcError("the pad diameter must be larger than the drill".into()));
    }
    if via.anti_pad <= via.pad {
        return Err(CalcError("the anti-pad diameter must be larger than the pad".into()));
    }
    if !(via.er.is_finite() && via.er >= 1.0) {
        return Err(CalcError("the dielectric constant must be a number of at least 1".into()));
    }

    // The barrel unrolled is a track as wide as the mean circumference and as thick as the plating.
    let circumference = std::f64::consts::PI * (d + t);
    let area = Area(circumference * 1e-6 * (t * 1e-6));
    let resistance = copper_resistance(via.length, area, temperature);
    positive("the resistance", resistance.0)?;
    let rating = current_for_width(
        data,
        Method::Ipc2221,
        Conductor::Internal,
        circumference.round() as Nm,
        rise,
        via.plating,
    )?;
    let thermal_resistance =
        ThermalResistance(h * 1e-9 / (COPPER_THERMAL_CONDUCTIVITY * area.0 * 1e-6));
    let length_in = h / NM_PER_INCH;
    let capacitance = Farads(
        1.41 * via.er * length_in * via.pad as f64 / (via.anti_pad - via.pad) as f64 * 1e-12,
    );
    let inductance = barrel_inductance(h, d);
    if inductance.0 <= 0.0 {
        return Err(CalcError("the barrel is too short for its diameter for the inductance formula".into()));
    }
    Ok(ViaProperties {
        area,
        resistance,
        current: rating.current,
        thermal_resistance,
        capacitance,
        inductance,
        notes: rating.notes,
    })
}

/// Where the anti-pad of a [`ViaPreset`] came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AntiPadSource {
    /// The smallest anti-pad shape set on the via.
    Padstack,
    /// The pad grown on each side by this clearance.
    Clearance(Nm),
}

/// The calculator inputs that a via on the board gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViaPreset {
    pub geometry: ViaGeometry,
    pub anti_pad_from: AntiPadSource,
}

/// The inputs for the via `uuid` of `board`, from its own sizes, the layer stack at its position
/// and the clearance rules; `None` when there is no such via.
///
/// Without an anti-pad shape on the via, the clearance is the larger of the via's clearance rule
/// and the clearance of any zone of another net around it on a layer it crosses.
pub fn from_via(board: &Board, uuid: &str) -> Option<ViaPreset> {
    let id = board.vias.by_uuid(uuid)?;
    let via = board.vias.get(id)?;
    let stack = board.stack_at(via.pos);
    let (from, to) = via.layers;

    let copper: Vec<LayerId> = stack.layers.iter().filter_map(|l| LayerId::from_name(&l.name)).filter(|l| l.is_copper()).collect();
    let end = |l: LayerId| copper.iter().position(|&c| c == l);
    let crossed: Vec<LayerId> = match (end(from), end(to)) {
        (Some(a), Some(b)) => copper[a.min(b)..=a.max(b)].to_vec(),
        _ => vec![from, to],
    };
    let pad = crossed.iter().map(|&l| via.size_on(l)).max().unwrap_or(via.size);
    let set = crossed
        .iter()
        .filter_map(|&l| via.padstack.anti_pad_on(l))
        .map(|s| s.size.0.max(s.size.1))
        .filter(|&s| s > 0)
        .min();
    let (anti_pad, anti_pad_from) = match set {
        Some(a) => (a, AntiPadSource::Padstack),
        None => {
            let zones = board
                .zones
                .iter()
                .filter(|z| z.keepout.is_none() && !z.teardrop && z.net != via.net)
                .filter(|z| crossed.iter().any(|&l| z.layers.contains(l)))
                .filter(|z| ticad_model::area::outline_contains(&z.outline, via.pos))
                .map(|z| z.clearance)
                .max()
                .unwrap_or(0);
            let c = rule_clearance(board, board.vias.position_of(id)?).max(zones);
            (pad + 2 * c, AntiPadSource::Clearance(c))
        }
    };
    Some(ViaPreset {
        geometry: ViaGeometry {
            drill: via.drill,
            plating: stack.via_plating,
            pad,
            anti_pad,
            length: barrel_length(stack, from, to),
            er: barrel_er(stack, from, to),
        },
        anti_pad_from,
    })
}

/// The clearance the design rules give the `n`th via on its own.
fn rule_clearance(board: &Board, n: usize) -> Nm {
    let index = CopperIndex::build(board);
    index
        .items
        .iter()
        .find(|c| c.item == ItemRef::Via(n as u32))
        .and_then(|c| {
            Resolver::new(board)
                .explain_item(board, copper_subject(c), None)
                .into_iter()
                .find(|r| r.kind == RuleKind::Clearance)
                .and_then(|r| r.value.min)
        })
        .unwrap_or(board.rules.clearance)
}
