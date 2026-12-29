//! Impedance profiles on the layer stack: editing them and solving their geometry (REQ_BRD_038,
//! REQ_BRD_039, ARCH_SIG_002).
//!
//! The profiles are data on [`LayerStack`]. The edits here read a board and return the operation
//! of one commit. [`solve_profile`] turns a profile into the track width and gap that meet its
//! target on one layer, from the models of [`crate::impedance`] and the planes of
//! [`crate::reference_planes`]; [`ProfileCache`] keeps the answers until the stack changes.

use std::collections::BTreeMap;
use std::fmt;

use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::impedance_profile::{ImpedanceProfile, ProfileKind, ProfileLayer, ProfileStructure};
use ticad_model::stack::{LayerStack, StackKind, NO_REFERENCE};
use ticad_model::{Board, LayerDef, LayerId, Nm};

use crate::impedance::{impedance, solve_width, Impedance, ImpedanceError, Kind, Structure};
use crate::refplane::{reference_planes, ReferencePlanes};

/// The smallest and largest pair gap [`solve_profile`] searches.
const MIN_GAP: Nm = 1_000;
const MAX_GAP: Nm = 100_000_000;

/// The profile named `name`.
pub fn find<'a>(stack: &'a LayerStack, name: &str) -> Option<&'a ImpedanceProfile> {
    stack.impedance_profiles.iter().find(|p| p.name == name)
}

/// Settings of one layer of a profile; a `None` leaves what is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerSettings {
    pub structure: Option<ProfileStructure>,
    /// `Some(None)` returns to the layer's own reference plane.
    pub above: Option<Option<String>>,
    pub below: Option<Option<String>>,
    /// Choosing a width drops a chosen gap, and the other way round.
    pub width: Option<Nm>,
    pub gap: Option<Nm>,
    pub ground_gap: Option<Nm>,
}

/// A change to a profile; a `None` leaves what is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileChange {
    pub rename: Option<String>,
    pub kind: Option<ProfileKind>,
    pub target: Option<f64>,
    pub tolerance: Option<f64>,
    /// The copper layers `settings` and `remove_layers` apply to.
    pub layers: Vec<String>,
    pub settings: Option<LayerSettings>,
    /// Take `layers` out of the profile.
    pub remove_layers: bool,
}

/// Give each of `layers` the `settings`, adding the entries a profile does not have yet.
pub fn set_layers(profile: &mut ImpedanceProfile, layers: &[String], settings: &LayerSettings) -> Result<(), String> {
    for name in layers {
        let at = match profile.layers.iter().position(|l| &l.layer == name) {
            Some(at) => at,
            None => {
                let structure = settings.structure.ok_or_else(|| format!("give a structure for layer {name}"))?;
                profile.layers.push(ProfileLayer::new(name, structure));
                profile.layers.len() - 1
            }
        };
        let l = &mut profile.layers[at];
        if let Some(s) = settings.structure {
            l.structure = s;
            if s != ProfileStructure::Coplanar {
                l.ground_gap = None;
            }
        }
        if let Some(a) = &settings.above {
            l.above = a.clone();
        }
        if let Some(b) = &settings.below {
            l.below = b.clone();
        }
        if settings.width.is_some() {
            (l.width, l.gap) = (settings.width, settings.gap);
        } else if settings.gap.is_some() {
            (l.width, l.gap) = (None, settings.gap);
        }
        if settings.ground_gap.is_some() {
            l.ground_gap = settings.ground_gap;
        }
    }
    Ok(())
}

/// What holds of a profile whatever the stack.
fn check(p: &ImpedanceProfile) -> Result<(), String> {
    if p.name.trim().is_empty() {
        return Err("a profile needs a name".into());
    }
    if !(p.target.is_finite() && p.target > 0.0) {
        return Err("the target impedance must be above zero ohms".into());
    }
    if !(0.0..=100.0).contains(&p.tolerance) {
        return Err("the tolerance is a percentage from 0 to 100".into());
    }
    for (i, l) in p.layers.iter().enumerate() {
        let name = &l.layer;
        if p.layers[..i].iter().any(|o| o.layer == l.layer) {
            return Err(format!("layer {name} is named twice"));
        }
        if [l.width, l.gap, l.ground_gap].into_iter().flatten().any(|v| v <= 0) {
            return Err(format!("layer {name}: widths and gaps must be above zero"));
        }
        match p.kind {
            ProfileKind::SingleEnded if l.width.is_some() || l.gap.is_some() => {
                return Err(format!("layer {name}: width and gap are chosen on a differential profile only; a single-ended width is solved"));
            }
            ProfileKind::Differential if l.width.is_some() == l.gap.is_some() => {
                return Err(format!("layer {name}: a differential profile needs a chosen gap or width, one of the two"));
            }
            _ => {}
        }
        match (l.structure, l.ground_gap) {
            (ProfileStructure::Coplanar, None) => return Err(format!("layer {name}: coplanar needs ground_gap, the gap to the side ground")),
            (ProfileStructure::Coplanar, Some(_)) | (_, None) => {}
            (_, Some(_)) => return Err(format!("layer {name}: ground_gap applies to coplanar only")),
        }
    }
    Ok(())
}

/// What the stack must hold when the entry for a layer is written: the layer, and the reference
/// layers it names on the side it names them.
fn check_against(l: &ProfileLayer, stack: &LayerStack) -> Result<(), String> {
    let copper = |name: &str| stack.layers.iter().position(|s| s.kind == StackKind::Copper && s.name == name);
    let at = copper(&l.layer).ok_or_else(|| format!("{} is not a copper layer of the stack", l.layer))?;
    for (side, reference) in [("above", &l.above), ("below", &l.below)] {
        let Some(r) = reference.as_deref().filter(|r| *r != NO_REFERENCE) else { continue };
        if !copper(r).is_some_and(|p| if side == "above" { p < at } else { p > at }) {
            return Err(format!("layer {}: {r} is not a copper layer {side} it", l.layer));
        }
    }
    Ok(())
}

fn commit(stack: LayerStack) -> Vec<Op> {
    vec![Op::SetBoardPart(BoardPart::Stack(Box::new(stack)))]
}

fn index(board: &Board, name: &str) -> Result<usize, String> {
    board.stack.impedance_profiles.iter().position(|p| p.name == name).ok_or_else(|| format!("no impedance profile named {name}"))
}

/// The commit that adds `profile`.
pub fn add(board: &Board, profile: ImpedanceProfile) -> Result<Vec<Op>, String> {
    check(&profile)?;
    if find(&board.stack, &profile.name).is_some() {
        return Err(format!("an impedance profile named {} exists", profile.name));
    }
    for l in &profile.layers {
        check_against(l, &board.stack)?;
    }
    let mut stack = board.stack.clone();
    stack.impedance_profiles.push(profile);
    Ok(commit(stack))
}

/// The commit that applies `change` to the profile `name`. A layer the stack has since lost does
/// not stop an edit of the others.
pub fn edit(board: &Board, name: &str, change: &ProfileChange) -> Result<Vec<Op>, String> {
    let at = index(board, name)?;
    let old = &board.stack.impedance_profiles[at];
    let mut p = old.clone();
    if let Some(n) = &change.rename {
        if n != name && find(&board.stack, n).is_some() {
            return Err(format!("an impedance profile named {n} exists"));
        }
        p.name = n.clone();
    }
    if let Some(kind) = change.kind {
        p.kind = kind;
        if kind == ProfileKind::SingleEnded {
            p.layers.iter_mut().for_each(|l| (l.width, l.gap) = (None, None));
        }
    }
    p.target = change.target.unwrap_or(p.target);
    p.tolerance = change.tolerance.unwrap_or(p.tolerance);
    if change.remove_layers {
        if let Some(missing) = change.layers.iter().find(|n| p.layer(n).is_none()) {
            return Err(format!("profile {name} has no layer {missing}"));
        }
        p.layers.retain(|l| !change.layers.contains(&l.layer));
    } else if let Some(settings) = &change.settings {
        set_layers(&mut p, &change.layers, settings)?;
    }
    check(&p)?;
    if !change.remove_layers && change.settings.is_some() {
        for l in p.layers.iter().filter(|l| change.layers.contains(&l.layer)) {
            check_against(l, &board.stack)?;
        }
    }
    if p == *old {
        return Err(format!("nothing to change in profile {name}"));
    }
    let mut stack = board.stack.clone();
    stack.impedance_profiles[at] = p;
    Ok(commit(stack))
}

/// The commit that removes the profile `name`.
pub fn remove(board: &Board, name: &str) -> Result<Vec<Op>, String> {
    let at = index(board, name)?;
    let mut stack = board.stack.clone();
    stack.impedance_profiles.remove(at);
    Ok(commit(stack))
}

/// Why a profile gives no geometry on a layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// There is no profile of that name.
    NoProfile,
    /// The profile says nothing about this layer.
    NotConfigured,
    /// The reference layer the profile names is not a copper layer on that side.
    Reference(String),
    /// The structure does not apply on this layer, or no geometry meets the target.
    Impedance(ImpedanceError),
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileError::NoProfile => f.write_str("no impedance profile of that name"),
            ProfileError::NotConfigured => f.write_str("no structure set for this layer"),
            ProfileError::Reference(r) => write!(f, "reference layer {r} is not on that side of this layer"),
            ProfileError::Impedance(e) => f.write_str(match e {
                ImpedanceError::NotInStack => "not a copper layer of the stack",
                ImpedanceError::NoReference => "no structure applies: the layer lacks a reference plane it needs",
                ImpedanceError::Unsupported => "no structure applies: this one has no model between two reference planes",
                ImpedanceError::BadGeometry => "no structure applies: the stack or gap gives no usable geometry",
                ImpedanceError::Unreachable => "no width or gap reaches the target",
            }),
        }
    }
}

/// The geometry that meets a profile on one layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileSolution {
    /// Width of one trace.
    pub width: Nm,
    /// Gap between the traces of a pair.
    pub gap: Option<Nm>,
    /// Gap from a coplanar trace to the side ground.
    pub ground_gap: Option<Nm>,
    /// The planes the result was computed against.
    pub planes: ReferencePlanes,
    /// What the models give this geometry, with their validity flags.
    pub impedance: Impedance,
}

/// The planes of `entry`: those of [`reference_planes`], with the sides the profile names put in
/// as that function's override.
fn planes(entry: &ProfileLayer, layer: LayerId, stack: &LayerStack, types: &[LayerDef]) -> Result<ReferencePlanes, ProfileError> {
    if entry.above.is_none() && entry.below.is_none() {
        return Ok(reference_planes(stack, types, layer));
    }
    let mut with = stack.clone();
    let over = with.reference_override.entry(layer.name()).or_default();
    over.above = entry.above.clone().or(over.above.take());
    over.below = entry.below.clone().or(over.below.take());
    let planes = reference_planes(&with, types, layer);
    for (chosen, got) in [(&entry.above, planes.above), (&entry.below, planes.below)] {
        if let Some(c) = chosen.as_deref().filter(|c| *c != NO_REFERENCE)
            && got.is_none_or(|p| p.layer.name() != c)
        {
            return Err(ProfileError::Reference(c.to_owned()));
        }
    }
    Ok(planes)
}

/// The pair gap that gives `target` differential ohms at `width`.
///
/// The impedance of a pair rises with the gap towards twice that of one trace. The gap is doubled
/// from [`MIN_GAP`] to the first step that crosses the target, then bisected to 1 nm; of the two
/// gaps left, the one nearer the target is returned, on a tie the narrower.
fn solve_gap(target: f64, structure: &Structure, width: Nm, stack: &LayerStack) -> Result<(Nm, Impedance), ImpedanceError> {
    use ImpedanceError::{BadGeometry, Unreachable};
    let at = |gap: Nm| impedance(structure, width, gap, stack).map(|z| (gap, z));
    // The models give nothing sensible for some very narrow gaps: those cannot start a bracket.
    let mut under: Option<(Nm, Impedance)> = None;
    let mut gap = MIN_GAP;
    let (mut close, mut over) = loop {
        match at(gap) {
            Ok(next) if next.1.z0 < target => under = Some(next),
            Ok(next) => {
                if let Some(under) = under {
                    break (under, next);
                }
            }
            Err(BadGeometry) => under = None,
            Err(e) => return Err(e),
        }
        if gap == MAX_GAP {
            return Err(Unreachable);
        }
        gap = (gap * 2).min(MAX_GAP);
    };
    while over.0 - close.0 > 1 {
        let mid = at(close.0 + (over.0 - close.0) / 2)?;
        if mid.1.z0 < target {
            close = mid;
        } else {
            over = mid;
        }
    }
    let miss = |s: &(Nm, Impedance)| (s.1.z0 - target).abs();
    Ok(if miss(&close) <= miss(&over) { close } else { over })
}

/// The track width of `profile` on the copper layer `layer`, and for a pair the gap: the one
/// chosen for the layer, or the one that meets the target at the chosen width.
pub fn solve_profile(profile: &ImpedanceProfile, layer: &str, stack: &LayerStack, types: &[LayerDef]) -> Result<ProfileSolution, ProfileError> {
    let entry = profile.layer(layer).ok_or(ProfileError::NotConfigured)?;
    let bad = ProfileError::Impedance;
    let id = LayerId::from_name(layer).ok_or(bad(ImpedanceError::NotInStack))?;
    if !stack.layers.iter().any(|l| l.kind == StackKind::Copper && l.name == layer) {
        return Err(bad(ImpedanceError::NotInStack));
    }
    let planes = planes(entry, id, stack, types)?;
    let ground_gap = entry.ground_gap.filter(|_| entry.structure == ProfileStructure::Coplanar);
    let side = ground_gap.unwrap_or(0);
    let pair = profile.kind == ProfileKind::Differential;
    let kind = match (entry.structure, pair) {
        (ProfileStructure::Microstrip, false) => Kind::Microstrip,
        (ProfileStructure::Microstrip, true) => Kind::DifferentialMicrostrip,
        (ProfileStructure::Stripline, false) => Kind::Stripline,
        (ProfileStructure::Stripline, true) => Kind::DifferentialStripline,
        (ProfileStructure::Coplanar, false) => Kind::Coplanar,
        (ProfileStructure::Coplanar, true) => Kind::DifferentialCoplanar { ground_gap: side },
    };
    let structure = Structure { kind, layer: id, planes };
    let (width, gap, z) = match (pair, entry.width, entry.gap) {
        (true, Some(width), _) => {
            let (gap, z) = solve_gap(profile.target, &structure, width, stack).map_err(bad)?;
            (width, Some(gap), z)
        }
        // `gap` of the models is the side-ground gap of a single coplanar line, else unused.
        (false, ..) => {
            let s = solve_width(profile.target, &structure, side, stack).map_err(bad)?;
            (s.width, None, s.impedance)
        }
        (true, None, Some(gap)) => {
            let s = solve_width(profile.target, &structure, gap, stack).map_err(bad)?;
            (s.width, Some(gap), s.impedance)
        }
        (true, None, None) => return Err(bad(ImpedanceError::BadGeometry)),
    };
    Ok(ProfileSolution { width, gap, ground_gap, planes, impedance: z })
}

/// One layer of a profile's table.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileRow {
    pub layer: String,
    pub result: Result<ProfileSolution, ProfileError>,
}

/// Solved geometry per (profile, layer), valid for one revision of the stack.
///
/// The revision advances whenever the stack (which holds the profiles) or the layer types (which
/// choose the reference planes) differ from those last solved against, and is part of the key.
#[derive(Debug, Default)]
pub struct ProfileCache {
    revision: u64,
    seen: Option<(LayerStack, Vec<LayerDef>)>,
    results: BTreeMap<(u64, String, String), Result<ProfileSolution, ProfileError>>,
    solved: u64,
}

impl ProfileCache {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// How many results have been computed, as opposed to taken from the cache.
    pub fn solved(&self) -> u64 {
        self.solved
    }

    fn sync(&mut self, board: &Board) {
        if self.seen.as_ref().is_some_and(|(s, t)| *s == board.stack && *t == board.layers) {
            return;
        }
        self.revision += 1;
        self.results.clear();
        self.seen = Some((board.stack.clone(), board.layers.clone()));
    }

    /// [`solve_profile`] of the profile `name` on the board's stack.
    pub fn solve(&mut self, board: &Board, name: &str, layer: &str) -> Result<ProfileSolution, ProfileError> {
        self.sync(board);
        let key = (self.revision, name.to_owned(), layer.to_owned());
        if let Some(r) = self.results.get(&key) {
            return r.clone();
        }
        let profile = find(&board.stack, name).ok_or(ProfileError::NoProfile)?;
        let result = solve_profile(profile, layer, &board.stack, &board.layers);
        self.solved += 1;
        self.results.insert(key, result.clone());
        result
    }

    /// Every copper layer of the stack, top to bottom, followed by the layers the profile names
    /// that the stack no longer has.
    pub fn table(&mut self, board: &Board, name: &str) -> Result<Vec<ProfileRow>, ProfileError> {
        let profile = find(&board.stack, name).ok_or(ProfileError::NoProfile)?;
        let mut layers: Vec<&str> = board.stack.layers.iter().filter(|l| l.kind == StackKind::Copper).map(|l| l.name.as_str()).collect();
        let lost: Vec<&str> = profile.layers.iter().map(|l| l.layer.as_str()).filter(|n| !layers.contains(n)).collect();
        layers.extend(lost);
        Ok(layers.into_iter().map(|layer| ProfileRow { layer: layer.to_owned(), result: self.solve(board, name, layer) }).collect())
    }
}
