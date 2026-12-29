//! The transmission-line calculator (REQ_RUL_211, ARCH_SIG_004): the models of
//! [`crate::impedance`] with free-standing inputs.
//!
//! The inputs are laid out as the small layer stack they describe and handed to
//! [`impedance`] and [`solve_width`], so the calculator holds no impedance formula of its own and
//! answers what the router and the rules answer for the same geometry. What it adds is the gap
//! synthesis (a bisection over [`impedance`]) and the loss estimate:
//!
//! * conductor loss by H. A. Wheeler's incremental inductance rule ("Formulas for the skin
//!   effect", Proc. IRE 30, 1942): the models evaluated in air with every copper surface receded,
//!   never less than the loss at the trace's DC resistance. Surface roughness is not counted;
//! * dielectric loss from the loss tangent and the share of the field in the dielectric (D. M.
//!   Pozar, "Microwave Engineering", 3rd ed., eq. 3.30 and 3.199).
//!
//! The impedance models are static, so the frequency changes only the loss.

use std::f64::consts::{LN_10, PI};

use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{LayerDef, LayerId, Nm};

use super::{positive, CalcError, COPPER_RESISTIVITY_20C};
use crate::delay::{Velocity, DEFAULT_ER};
use crate::impedance::{
    impedance, solve_width, Impedance, ImpedanceError, Kind, Ohms, Section, Sides, Structure, DEFAULT_MASK_ER,
};
use crate::refplane::{reference_planes, ReferencePlane, ReferencePlanes};

/// Loss tangent assumed where neither the inputs nor the stack give one (FR4).
pub const DEFAULT_TAND: f64 = 0.02;
/// Copper thickness when none is given: 1 oz.
pub const DEFAULT_THICKNESS: Nm = 35_000;

const C_M_PER_S: f64 = 299_792_458.0;
const MU0: f64 = 4.0e-7 * PI;
/// The longest input length, 1 m.
const LONGEST: Nm = 1_000_000_000;
/// The range of gaps searched by gap synthesis.
const MIN_GAP: Nm = 1_000;
const MAX_GAP: Nm = 100_000_000;

/// The five structures of the calculator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A trace over one plane, bare, under solder mask or buried.
    Microstrip,
    /// A trace between two planes.
    Stripline,
    /// Coplanar waveguide with ground: side ground `gap` away and one plane.
    Cpwg,
    /// An edge-coupled microstrip pair `gap` apart.
    CoupledMicrostrip,
    /// An edge-coupled stripline pair `gap` apart.
    CoupledStripline,
}

impl Line {
    pub const ALL: [Line; 5] =
        [Line::Microstrip, Line::Stripline, Line::Cpwg, Line::CoupledMicrostrip, Line::CoupledStripline];

    /// The name used by the command.
    pub fn name(self) -> &'static str {
        match self {
            Line::Microstrip => "microstrip",
            Line::Stripline => "stripline",
            Line::Cpwg => "cpwg",
            Line::CoupledMicrostrip => "coupled_microstrip",
            Line::CoupledStripline => "coupled_stripline",
        }
    }

    pub fn from_name(name: &str) -> Option<Line> {
        Line::ALL.into_iter().find(|l| l.name() == name)
    }

    pub fn has_gap(self) -> bool {
        !matches!(self, Line::Microstrip | Line::Stripline)
    }

    /// Whether there is a plane on both sides.
    pub fn is_stripline(self) -> bool {
        matches!(self, Line::Stripline | Line::CoupledStripline)
    }

    /// Whether the impedance is the differential one of a pair.
    pub fn is_coupled(self) -> bool {
        self.kind().is_differential()
    }

    fn kind(self) -> Kind {
        match self {
            Line::Microstrip => Kind::Microstrip,
            Line::Stripline => Kind::Stripline,
            Line::Cpwg => Kind::Coplanar,
            Line::CoupledMicrostrip => Kind::DifferentialMicrostrip,
            Line::CoupledStripline => Kind::DifferentialStripline,
        }
    }
}

/// Everything about a line but its width and gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub line: Line,
    /// Dielectric constant of the substrate; for a stripline, below the trace.
    pub er: f64,
    /// Stripline: dielectric constant above the trace.
    pub er2: f64,
    /// Dielectric from the trace to the reference plane; for a stripline, to the plane below.
    pub height: Nm,
    /// Stripline: dielectric from the trace to the plane above.
    pub height2: Nm,
    /// Copper thickness.
    pub thickness: Nm,
    /// Loss tangent of the dielectric.
    pub tand: f64,
    /// Microstrip and coplanar: laminate over the trace, and its dielectric constant.
    pub cover: Nm,
    pub cover_er: f64,
    /// Microstrip and coplanar: solder mask over the trace, and its dielectric constant.
    pub mask: Nm,
    pub mask_er: f64,
    /// Frequency in hertz, for the loss estimate.
    pub frequency: f64,
}

/// What the calculator says about one geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Analysis {
    pub impedance: Impedance,
    pub delay_ps_per_mm: f64,
    /// None where the copper is too thin for the incremental inductance rule to say.
    pub conductor_db_per_m: Option<f64>,
    pub dielectric_db_per_m: f64,
}

impl Analysis {
    /// The total of the loss terms that are known.
    pub fn loss_db_per_m(&self) -> f64 {
        self.conductor_db_per_m.unwrap_or(0.0) + self.dielectric_db_per_m
    }
}

/// The dimension synthesis finds; the other is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    Width,
    Gap,
}

/// A geometry found for a target impedance. `gap` is zero for a line with none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Synthesis {
    pub width: Nm,
    pub gap: Nm,
    pub analysis: Analysis,
}

fn fail<T>(message: impl Into<String>) -> Result<T, CalcError> {
    Err(CalcError(message.into()))
}

fn length(name: &str, value: Nm, least: Nm) -> Result<(), CalcError> {
    if (least..=LONGEST).contains(&value) {
        Ok(())
    } else if least > 0 {
        fail(format!("{name} must be a length above zero, at most 1 m"))
    } else {
        fail(format!("{name} must be a length from zero to 1 m"))
    }
}

fn model_error(e: ImpedanceError) -> CalcError {
    CalcError(match e {
        ImpedanceError::BadGeometry => "the models give no finite result for this geometry".to_owned(),
        other => format!("the models cannot describe this line ({other:?})"),
    })
}

impl Inputs {
    /// FR4 and 1 oz copper at 1 GHz, bare; the heights still have to be set.
    pub fn new(line: Line) -> Inputs {
        Inputs {
            line,
            er: DEFAULT_ER,
            er2: DEFAULT_ER,
            height: 0,
            height2: 0,
            thickness: DEFAULT_THICKNESS,
            tand: DEFAULT_TAND,
            cover: 0,
            cover_er: DEFAULT_ER,
            mask: 0,
            mask_er: DEFAULT_MASK_ER,
            frequency: 1e9,
        }
    }

    fn check(&self) -> Result<(), CalcError> {
        for (name, er) in [("er", self.er), ("er2", self.er2), ("cover_er", self.cover_er), ("mask_er", self.mask_er)] {
            if !(er.is_finite() && er >= 1.0) {
                return fail(format!("{name}: a dielectric constant is a number of at least 1"));
            }
        }
        length("height", self.height, 1)?;
        if self.line.is_stripline() {
            length("height2", self.height2, 1)?;
        }
        length("thickness", self.thickness, 0)?;
        length("cover", self.cover, 0)?;
        length("mask", self.mask, 0)?;
        if !(self.tand.is_finite() && self.tand >= 0.0) {
            return fail("loss tangent must be a number of zero or more");
        }
        positive("frequency", self.frequency)?;
        Ok(())
    }

    /// The layer stack these inputs describe, and the structure on its signal layer.
    fn layout(&self) -> (LayerStack, Structure) {
        let copper = |name: &str, t| StackLayer::new(name, StackKind::Copper, t);
        let slab = |name: &str, kind, h, er| {
            let mut l = StackLayer::new(name, kind, h);
            l.slab.epsilon_r = Some(er);
            l
        };
        let plane = |layer, height| Some(ReferencePlane { layer, height });
        let mut stack = LayerStack::default();
        let (layer, planes) = if self.line.is_stripline() {
            stack.layers = vec![
                copper("F.Cu", 0),
                slab("above", StackKind::Dielectric, self.height2, self.er2),
                copper("In1.Cu", self.thickness),
                slab("below", StackKind::Dielectric, self.height, self.er),
                copper("B.Cu", 0),
            ];
            let planes =
                ReferencePlanes { above: plane(LayerId::F_CU, self.height2), below: plane(LayerId::B_CU, self.height) };
            (LayerId::inner(1), planes)
        } else {
            stack.layers = vec![
                slab("mask", StackKind::SolderMask, self.mask, self.mask_er),
                slab("cover", StackKind::Dielectric, self.cover, self.cover_er),
                copper("F.Cu", self.thickness),
                slab("substrate", StackKind::Dielectric, self.height, self.er),
                copper("B.Cu", 0),
            ];
            (LayerId::F_CU, ReferencePlanes { above: None, below: plane(LayerId::B_CU, self.height) })
        };
        (stack, Structure { kind: self.line.kind(), layer, planes })
    }

    fn evaluate(&self, width: Nm, gap: Nm) -> Result<Impedance, ImpedanceError> {
        let (stack, structure) = self.layout();
        impedance(&structure, width, gap, &stack)
    }

    /// Conductor loss in dB/m: Wheeler's rule, or the DC resistance where that is more.
    fn conductor_loss(&self, width: Nm, gap: Nm, z0: Ohms) -> Result<Option<f64>, CalcError> {
        let smallest = if self.line.has_gap() { width.min(gap) } else { width }.min(self.thickness);
        // How far each copper surface recedes: small against every dimension it changes.
        let n = (smallest / 100).max(1);
        if smallest < 4 * n {
            return Ok(None);
        }
        // Inductance per length is the impedance in air over c.
        let air = Inputs { er: 1.0, er2: 1.0, cover: 0, mask: 0, ..*self };
        let receded =
            Inputs { height: air.height + 2 * n, height2: air.height2 + 2 * n, thickness: air.thickness - 2 * n, ..air };
        let in_air = |i: &Inputs, w, s| i.evaluate(w, s).map(|r| r.z0 * r.er_eff.sqrt()).map_err(model_error);
        let rise = in_air(&receded, width - 2 * n, gap + 2 * n)? - in_air(&air, width, gap)?;
        // A pair's figures are differential: each trace has half of them.
        let share = if self.line.is_coupled() { 0.5 } else { 1.0 };
        let surface = (PI * self.frequency * MU0 * COPPER_RESISTIVITY_20C).sqrt();
        let skin = surface * rise * share / (MU0 * C_M_PER_S * n as f64 * 1e-9);
        let dc = COPPER_RESISTIVITY_20C / (width as f64 * 1e-9 * (self.thickness as f64 * 1e-9));
        Ok(Some(decibels(skin.max(dc) / (2.0 * z0 * share))))
    }

    fn dielectric_loss(&self, er_eff: f64) -> f64 {
        // The share of the field's energy in the dielectric; all of it between two planes.
        let filled = if self.line.is_stripline() || self.er <= 1.0 {
            1.0
        } else {
            (self.er * (er_eff - 1.0) / (er_eff * (self.er - 1.0))).clamp(0.0, 1.0)
        };
        decibels(PI * self.frequency * er_eff.sqrt() * filled * self.tand / C_M_PER_S)
    }
}

/// Nepers to decibels.
fn decibels(nepers: f64) -> f64 {
    nepers * 20.0 / LN_10
}

/// Impedance, effective dielectric constant, delay and loss of a line `width` wide. `gap` is the
/// side-ground gap of a coplanar line or the spacing of a pair, and unused otherwise.
pub fn analyse(inputs: &Inputs, width: Nm, gap: Nm) -> Result<Analysis, CalcError> {
    inputs.check()?;
    length("width", width, 1)?;
    if inputs.line.has_gap() {
        length("gap", gap, 1)?;
    }
    let impedance = inputs.evaluate(width, gap).map_err(model_error)?;
    Ok(Analysis {
        impedance,
        delay_ps_per_mm: Velocity::from_er_eff(impedance.er_eff).fs_per_m as f64 * 1e-6,
        conductor_db_per_m: inputs.conductor_loss(width, gap, impedance.z0)?,
        dielectric_db_per_m: inputs.dielectric_loss(impedance.er_eff),
    })
}

/// The width, or the gap, that gives `target` ohms (differential ohms for a pair) with the other
/// dimension held at `fixed`.
pub fn synthesise(inputs: &Inputs, target: Ohms, unknown: Unknown, fixed: Nm) -> Result<Synthesis, CalcError> {
    inputs.check()?;
    positive("target impedance", target)?;
    let has_gap = inputs.line.has_gap();
    let (width, gap) = match unknown {
        Unknown::Width => {
            let gap = if has_gap { fixed } else { 0 };
            if has_gap {
                length("gap", gap, 1)?;
            }
            let (stack, structure) = inputs.layout();
            let found = solve_width(target, &structure, gap, &stack).map_err(|e| match e {
                ImpedanceError::Unreachable => CalcError(format!("no width gives {target} ohm")),
                other => model_error(other),
            })?;
            (found.width, gap)
        }
        Unknown::Gap => {
            if !has_gap {
                return fail(format!("a {} has no gap to solve for; solve for the width", inputs.line.name()));
            }
            length("width", fixed, 1)?;
            (fixed, solve_gap(inputs, target, fixed)?)
        }
    };
    Ok(Synthesis { width, gap, analysis: analyse(inputs, width, gap)? })
}

/// The gap that gives `target` ohms. Impedance rises with the gap (the side ground or the partner
/// moves away), so the gap is bracketed by doubling from 1 um and then bisected to 1 nm; of the two
/// gaps left, the one whose impedance is nearer the target is returned.
fn solve_gap(inputs: &Inputs, target: Ohms, width: Nm) -> Result<Nm, CalcError> {
    let at = |gap: Nm| inputs.evaluate(width, gap).map(|r| (gap, r.z0)).map_err(model_error);
    let unreachable = || CalcError(format!("no gap gives {target} ohm at this width"));
    let mut narrow = at(MIN_GAP)?;
    let mut wide = loop {
        if narrow.0 >= MAX_GAP {
            return Err(unreachable());
        }
        let next = at((narrow.0 * 2).min(MAX_GAP))?;
        if narrow.1 <= target && target <= next.1 {
            break next;
        }
        narrow = next;
    };
    while wide.0 - narrow.0 > 1 {
        let mid = at(narrow.0 + (wide.0 - narrow.0) / 2)?;
        if mid.1 < target {
            narrow = mid;
        } else {
            wide = mid;
        }
    }
    Ok(if target - narrow.1 <= wide.1 - target { narrow.0 } else { wide.0 })
}

/// Thickness-weighted loss tangent of the dielectrics between the copper layers `signal` and
/// `plane`: the total thickness and the mean.
fn loss_tangent(stack: &LayerStack, signal: usize, plane: LayerId) -> (f64, f64) {
    let name = plane.name();
    let Some(at) = stack.layers.iter().position(|l| l.kind == StackKind::Copper && l.name == name) else {
        return (0.0, 0.0);
    };
    let (mut sum, mut thickness) = (0.0, 0.0);
    for l in stack.layers[signal.min(at) + 1..signal.max(at)].iter().filter(|l| l.kind == StackKind::Dielectric) {
        for part in std::iter::once(&l.slab).chain(l.sublayers.iter()) {
            let t = part.thickness.max(0) as f64;
            sum += t * part.loss_tangent.unwrap_or(DEFAULT_TAND);
            thickness += t;
        }
    }
    (thickness, sum)
}

/// The inputs for a line of `line` on the copper layer `layer` of a board's stack, read the way the
/// impedance models read it: the reference planes of [`reference_planes`], the dielectric up to
/// them, and what covers an outer or buried trace. The frequency is left at its default.
pub fn from_stack(line: Line, stack: &LayerStack, types: &[LayerDef], layer: LayerId) -> Result<Inputs, CalcError> {
    let name = layer.name();
    let not_copper = || CalcError(format!("{name} is not a copper layer of the stack"));
    let signal =
        stack.layers.iter().position(|l| l.kind == StackKind::Copper && l.name == name).ok_or_else(not_copper)?;
    let planes = reference_planes(stack, types, layer);
    let structure = Structure { kind: line.kind(), layer, planes };
    let section = Section::of(&structure, stack).map_err(|e| match e {
        ImpedanceError::NotInStack => not_copper(),
        ImpedanceError::NoReference if line.is_stripline() => {
            CalcError(format!("a {} needs a reference plane on both sides of {name}", line.name()))
        }
        ImpedanceError::NoReference => CalcError(format!(
            "{name} has no reference plane; make an adjacent copper layer a power layer or set a reference override"
        )),
        ImpedanceError::Unsupported => {
            CalcError(format!("{name} has planes on both sides; a {} has only one, so use a stripline", line.name()))
        }
        ImpedanceError::BadGeometry => CalcError(format!("{name} has no dielectric up to its reference plane")),
        other => model_error(other),
    })?;

    let mut inputs = Inputs::new(line);
    inputs.thickness = section.t as Nm;
    match section.sides {
        Sides::Open(substrate, cover) => {
            (inputs.height, inputs.height2) = (substrate.h as Nm, substrate.h as Nm);
            (inputs.er, inputs.er2) = (substrate.er, substrate.er);
            inputs.cover = cover.laminate as Nm;
            inputs.cover_er = if inputs.cover > 0 { cover.laminate_er } else { substrate.er };
            inputs.mask = cover.mask as Nm;
            if inputs.mask > 0 {
                inputs.mask_er = cover.mask_er;
            }
        }
        Sides::Closed(above, below) => {
            (inputs.height, inputs.er) = (below.h as Nm, below.er);
            (inputs.height2, inputs.er2) = (above.h as Nm, above.er);
            (inputs.cover_er, inputs.mask) = (below.er, 0);
        }
    }
    let (mut thickness, mut sum) = (0.0, 0.0);
    for plane in [planes.above, planes.below].into_iter().flatten() {
        let (t, s) = loss_tangent(stack, signal, plane.layer);
        thickness += t;
        sum += s;
    }
    if thickness > 0.0 {
        inputs.tand = sum / thickness;
    }
    Ok(inputs)
}
