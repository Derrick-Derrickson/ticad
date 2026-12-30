//! Padstack libraries (REQ_LIB_032, REQ_LIB_037, REQ_LIB_038, ARCH_LIB_003): named pad and via
//! definitions, one text file each, in the `padstacks` directory beside a board (the project
//! library) or in ticad's configuration directory (the global library). A name is looked up in
//! the project first, so a project definition overrides the global one of the same name.
//!
//! A definition holds the stage 1 [`Padstack`] unchanged, plus what a pad or via keeps outside
//! it (size, drill, expansions) and, for a via, its type and start and end layers. Applying one
//! writes its name into `Padstack::library`.
//!
//! The sizing expressions (REQ_LIB_035) are part of the definition: applying one replaces the
//! pad's or via's expressions with the definition's, and recomputes their dimensions.

use crate::ops::{self, Disposal};
use crate::padstack_expr::{self, PadstackOwner};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use ticad_core::ops::{flip_footprint_in_place, FlipAxis};
use ticad_model::board::{Board, Drill, DrillInfo, NetId, PadKind, PadShape, Via};
use ticad_model::footprint::Footprint;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::Pad;
use ticad_model::padstack::{
    BackDrillCut, BackDrillStop, Dependent, Face, HoleSlot, LayerExtra, LayerShape, Padstack, PadstackMode, PostMachining, PostMachiningMode, SideProtection, SlotShape,
};
use ticad_model::stack::{LayerStack, LayerUid, StackKind, ViaKind};
use ticad_model::units::{fmt_mm, parse_mm, Nm, Point};
use ticad_sexpr::Sexpr;

/// The directory of a padstack library, beside the board or in ticad's configuration.
pub const PADSTACK_DIR: &str = "padstacks";
/// The extension of a padstack definition file.
pub const PADSTACK_EXT: &str = "tpadstack";
const FORMAT_VERSION: &str = "1";

/// Errors of padstack definitions and libraries.
#[derive(Debug)]
pub enum PadstackError {
    Io(PathBuf, std::io::Error),
    /// A definition file or text that cannot be read.
    Parse(String),
    NotFound(String),
    /// A definition of that name exists already.
    Exists(String),
    InvalidName(String),
    /// The definition, or applying it, is not permitted.
    Invalid(String),
    /// No library can be named: no board, or no configuration directory.
    NoLocation(String),
}

impl fmt::Display for PadstackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PadstackError::Io(p, e) => write!(f, "padstack library {}: {e}", p.display()),
            PadstackError::Parse(m) => write!(f, "padstack definition is not valid: {m}"),
            PadstackError::NotFound(n) => write!(f, "no padstack `{n}`: see padstack.list"),
            PadstackError::Exists(n) => write!(f, "padstack `{n}` exists already"),
            PadstackError::InvalidName(n) => write!(f, "`{n}` is not a valid padstack name"),
            PadstackError::Invalid(m) | PadstackError::NoLocation(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for PadstackError {}

type R<T> = Result<T, PadstackError>;

fn invalid<T>(m: impl Into<String>) -> R<T> {
    Err(PadstackError::Invalid(m.into()))
}

/// The type of a via padstack and the two copper layers it joins (REQ_LIB_037).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViaLayers {
    pub kind: ViaKind,
    pub start: LayerId,
    pub end: LayerId,
}

/// What a definition is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadstackKind {
    Pad(PadKind),
    Via(ViaLayers),
}

/// The drill of a definition. A via's is round and centred.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrillDef {
    /// Equal for a round hole; different for a pad's oval slot.
    pub size: (Nm, Nm),
    /// Hole centre relative to the copper centre, as `Drill::offset`.
    pub offset: Point,
    pub tolerance: Option<(Nm, Nm)>,
}

impl DrillDef {
    pub fn round(diameter: Nm) -> DrillDef {
        DrillDef { size: (diameter, diameter), offset: Point::ZERO, tolerance: None }
    }
}

/// A named pad or via padstack.
#[derive(Clone, Debug, PartialEq)]
pub struct PadstackDef {
    pub name: String,
    pub kind: PadstackKind,
    /// The copper shape on layers without their own; a via's is a circle.
    pub shape: PadShape,
    pub size: (Nm, Nm),
    pub drill: Option<DrillDef>,
    /// Per-layer shapes, anti-pads, post-machining, stub back-drills, protection and the via's
    /// slot. Its `uuid`, `library` and `test_point` belong to the pad or via and stay empty.
    pub padstack: Padstack,
    /// Back-drills that stop at a layer, by copper layer: a definition has no stack, so the
    /// layer is found in the board's stack when the definition is applied.
    pub backdrill_to: Vec<(Face, Nm, LayerId)>,
    pub mask_margin: Option<Nm>,
    pub paste_margin: Option<Nm>,
    pub paste_ratio: Option<f64>,
    pub thermal_gap: Option<Nm>,
    pub thermal_bridge_width: Option<Nm>,
}

impl PadstackOwner for PadstackDef {
    fn padstack(&self) -> &Padstack {
        &self.padstack
    }
    fn padstack_mut(&mut self) -> &mut Padstack {
        &mut self.padstack
    }
    fn base_size(&self) -> (Nm, Nm) {
        self.size
    }
    fn hole(&self) -> Option<(Nm, Nm)> {
        self.drill.as_ref().map(|d| d.size).filter(|s| s.0 > 0 && s.1 > 0)
    }
    fn single(&mut self, d: Dependent) -> Option<&mut Option<Nm>> {
        if matches!(self.kind, PadstackKind::Via(_)) {
            return None;
        }
        match d {
            Dependent::Mask => Some(&mut self.mask_margin),
            Dependent::Paste => Some(&mut self.paste_margin),
            Dependent::ThermalGap => Some(&mut self.thermal_gap),
            Dependent::AntiPad(_) | Dependent::LayerSize(_) => None,
        }
    }
}

/// [`padstack_expr::resolve`] for the padstack named `name` or what takes it.
fn resized<T: PadstackOwner>(name: &str, owner: &T) -> R<T> {
    padstack_expr::resolve(owner).or_else(|e| invalid(format!("padstack `{name}`: {e}")))
}

fn is_outer(l: LayerId) -> bool {
    l == LayerId::F_CU || l == LayerId::B_CU
}

fn is_micro(k: ViaKind) -> bool {
    matches!(k, ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro)
}

/// The copper layers of the board's stack, top to bottom.
fn copper(board: &Board) -> Vec<(LayerId, LayerUid, &str)> {
    board.stack.layers.iter().filter(|l| l.kind == StackKind::Copper).filter_map(|l| board.layer_by_name(&l.name).map(|id| (id, l.uid, l.name.as_str()))).collect()
}

/// The via spans the board's stack allows, as text. A stack without a span list allows through
/// vias only, as the router does.
fn allowed_spans(board: &Board) -> String {
    let c = copper(board);
    let name = |uid| board.stack.layer_by_uid(uid).map_or("?", |l| l.name.as_str());
    let list: Vec<String> = if board.stack.spans.is_empty() {
        match (c.first(), c.last()) {
            (Some(a), Some(b)) if c.len() >= 2 => vec![format!("through ({}..{}, through)", a.2, b.2)],
            _ => Vec::new(),
        }
    } else {
        board
            .stack
            .spans
            .iter()
            .filter(|s| board.stack.spans_between(s.from, s.to).iter().any(|v| v.name == s.name))
            .map(|s| format!("{} ({}..{}, {})", s.name, name(s.from), name(s.to), s.kind.as_str()))
            .collect()
    };
    if list.is_empty() { "none".to_owned() } else { list.join(", ") }
}

/// Does a slotted hole leave copper around it in a round pad of diameter `pad`, both centred? The
/// farthest point of the hole from its centre is at half the length of a round-ended slot, and at
/// half the diagonal of a square-cornered one.
pub(crate) fn slot_inside(s: HoleSlot, pad: Nm) -> bool {
    let square = |x: Nm| i128::from(x) * i128::from(x);
    let reach = match s.shape {
        SlotShape::Oval => square(s.length),
        SlotShape::Rect => square(s.length) + square(s.width),
    };
    reach < square(pad)
}

impl PadstackDef {
    fn new(name: &str, kind: PadstackKind, shape: PadShape, size: (Nm, Nm), drill: Option<DrillDef>) -> PadstackDef {
        PadstackDef {
            name: name.to_owned(),
            kind,
            shape,
            size,
            drill,
            padstack: Padstack::default(),
            backdrill_to: Vec::new(),
            mask_margin: None,
            paste_margin: None,
            paste_ratio: None,
            thermal_gap: None,
            thermal_bridge_width: None,
        }
    }

    /// A pad definition with the same copper on every layer.
    pub fn pad(name: &str, kind: PadKind, shape: PadShape, size: (Nm, Nm), drill: Option<DrillDef>) -> PadstackDef {
        PadstackDef::new(name, PadstackKind::Pad(kind), shape, size, drill)
    }

    /// A round via definition.
    pub fn via(name: &str, layers: ViaLayers, diameter: Nm, drill: Nm) -> PadstackDef {
        PadstackDef::new(name, PadstackKind::Via(layers), PadShape::Circle, (diameter, diameter), Some(DrillDef::round(drill)))
    }

    /// Give a via a slotted hole (REQ_LIB_038); its drill becomes the slot's width.
    pub fn set_slot(&mut self, slot: HoleSlot) {
        let tolerance = self.drill.as_ref().and_then(|d| d.tolerance);
        self.drill = Some(DrillDef { tolerance, ..DrillDef::round(slot.width) });
        self.padstack.slot = Some(slot);
    }

    /// Recompute the definition's own dimensions from its expressions, after a change to it.
    pub fn resolve_sizing(&mut self) -> R<()> {
        *self = resized(&self.name, self)?;
        Ok(())
    }

    /// Check the definition on its own. Whether a via's span exists is a matter of the board it
    /// is applied to, see [`PadstackDef::check_span`].
    pub fn validate(&self) -> R<()> {
        check_name(&self.name)?;
        let n = &self.name;
        if self.size.0 <= 0 || self.size.1 <= 0 || self.padstack.layers.iter().any(|(_, s)| s.size.0 <= 0 || s.size.1 <= 0) {
            return invalid(format!("padstack `{n}`: sizes must be greater than zero"));
        }
        if matches!(self.shape, PadShape::Custom { .. }) || self.padstack.layers.iter().any(|(_, s)| matches!(s.shape, PadShape::Custom { .. })) {
            return invalid(format!("padstack `{n}`: a custom pad shape cannot be kept in a padstack library"));
        }
        if self.drill.as_ref().is_some_and(|d| d.size.0 <= 0 || d.size.1 <= 0) {
            return invalid(format!("padstack `{n}`: the drill must be greater than zero"));
        }
        match self.kind {
            PadstackKind::Pad(kind) => self.validate_pad(kind),
            PadstackKind::Via(v) => self.validate_via(v),
        }
    }

    fn validate_pad(&self, kind: PadKind) -> R<()> {
        let n = &self.name;
        match kind {
            PadKind::Aperture => return invalid(format!("padstack `{n}`: an aperture pad has no padstack")),
            PadKind::ThruHole | PadKind::NpThruHole if self.drill.is_none() => return invalid(format!("padstack `{n}`: a through-hole pad needs a drill")),
            PadKind::Smd | PadKind::Connect if self.drill.is_some() => return invalid(format!("padstack `{n}`: a surface pad has no drill")),
            _ => {}
        }
        if self.padstack.slot.is_some() {
            return invalid(format!("padstack `{n}`: a pad's slot is its drill width and height; `slot` is for micro vias"));
        }
        Ok(())
    }

    fn validate_via(&self, v: ViaLayers) -> R<()> {
        let n = &self.name;
        let kind = v.kind.as_str();
        let (a, b) = (v.start, v.end);
        if a == b {
            return invalid(format!("padstack `{n}`: a via joins two distinct layers"));
        }
        let outer = u8::from(is_outer(a)) + u8::from(is_outer(b));
        let ok = match v.kind {
            ViaKind::Through => outer == 2,
            ViaKind::Buried => outer == 0,
            ViaKind::Blind | ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro => outer == 1,
        };
        if !ok {
            return invalid(format!("padstack `{n}`: a {kind} via cannot run from {} to {}", a.name(), b.name()));
        }
        if self.shape != PadShape::Circle || self.size.0 != self.size.1 {
            return invalid(format!("padstack `{n}`: a via pad is round"));
        }
        let Some(drill) = &self.drill else { return invalid(format!("padstack `{n}`: a via needs a drill")) };
        if drill.size.0 != drill.size.1 || drill.offset != Point::ZERO {
            return invalid(format!("padstack `{n}`: a via drill is round and centred; a micro via slot is set with `slot`"));
        }
        // The smallest pad over the layers: the hole must leave copper around it.
        let pad = self.padstack.layers.iter().map(|(_, s)| s.size.0.min(s.size.1)).fold(self.size.0, Nm::min);
        let Some(s) = self.padstack.slot else {
            return if drill.size.0 < pad { Ok(()) } else { invalid(format!("padstack `{n}`: the drill must be smaller than the pad")) };
        };
        if !is_micro(v.kind) {
            return invalid(format!("padstack `{n}`: only a micro via hole may be a slot, not a {kind} via's"));
        }
        if s.width <= 0 || s.length < s.width || !s.rotation.is_finite() {
            return invalid(format!("padstack `{n}`: a slot needs a width greater than zero and a length of at least the width"));
        }
        if drill.size.0 != s.width {
            return invalid(format!("padstack `{n}`: a slotted hole is drilled with its width; leave the drill out"));
        }
        if !slot_inside(s, pad) {
            return invalid(format!("padstack `{n}`: the slot must be inside the pad"));
        }
        Ok(())
    }

    /// Check a via definition's type and layers against the via spans the board's stack allows
    /// (REQ_LIB_037). A pad definition always passes.
    pub fn check_span(&self, board: &Board) -> R<()> {
        let PadstackKind::Via(v) = self.kind else { return Ok(()) };
        let c = copper(board);
        let at = |l| c.iter().position(|x| x.0 == l);
        let allowed = match (at(v.start), at(v.end)) {
            (Some(a), Some(b)) if board.stack.spans.is_empty() => v.kind == ViaKind::Through && a.min(b) == 0 && a.max(b) + 1 == c.len(),
            (Some(a), Some(b)) => board.stack.spans_between(c[a].1, c[b].1).iter().any(|s| s.kind == v.kind),
            _ => false,
        };
        if allowed {
            return Ok(());
        }
        invalid(format!(
            "padstack `{}`: a {} via from {} to {} is not allowed by the layer stack; allowed spans: {}",
            self.name,
            v.kind.as_str(),
            v.start.name(),
            v.end.name(),
            allowed_spans(board)
        ))
    }

    /// What a pad or via records of the definition it was given (`Padstack::applied`): the file's
    /// text on one line.
    fn record(&self) -> String {
        self.to_text().replace("\n\t", " ").replace('\n', "")
    }

    /// The padstack a pad or via gets from this definition; `old` is the one it has.
    fn placed(&self, stack: &LayerStack, old: &Padstack) -> R<Padstack> {
        let mut p = self.padstack.clone();
        p.uuid = old.uuid.clone();
        p.test_point = old.test_point;
        p.library = self.name.clone();
        p.applied = self.record();
        for &(face, size, stop) in &self.backdrill_to {
            let uid = stack.layers.iter().find(|l| l.kind == StackKind::Copper && LayerId::from_name(&l.name) == Some(stop)).map(|l| l.uid);
            let Some(uid) = uid else { return invalid(format!("padstack `{}`: the stack has no layer {} to back-drill to", self.name, stop.name())) };
            let cut = Some(BackDrillCut { stop: BackDrillStop::Layer(uid), size });
            match face {
                Face::Top => p.back_drill.top = cut,
                Face::Bottom => p.back_drill.bottom = cut,
            }
        }
        Ok(p)
    }

    /// Apply a via definition: size, drill, layers and padstack. The via stays where it is, and
    /// is unchanged on an error.
    pub fn apply_to_via(&self, via: &mut Via, board: &Board) -> R<()> {
        let mut next = via.clone();
        self.place_on_via(&mut next, board)?;
        *via = resized(&self.name, &next)?;
        Ok(())
    }

    fn place_on_via(&self, via: &mut Via, board: &Board) -> R<()> {
        self.validate()?;
        let PadstackKind::Via(v) = self.kind else { return invalid(format!("padstack `{}` is for pads, not vias", self.name)) };
        self.check_span(board)?;
        self.set_on_via(v, via, board)
    }

    /// What applying a via definition writes, whether or not the stack allows its span.
    pub(crate) fn set_on_via(&self, v: ViaLayers, via: &mut Via, board: &Board) -> R<()> {
        let c = copper(board);
        let at = |l| c.iter().position(|x| x.0 == l);
        let drill = self.drill.as_ref().map(|d| (d.size.0, d.tolerance)).unwrap_or_default();
        via.padstack = self.placed(&board.stack, &via.padstack)?;
        via.layers = if at(v.start) <= at(v.end) { (v.start, v.end) } else { (v.end, v.start) };
        via.size = self.size.0;
        via.drill = drill.0;
        via.drill_info.tolerance = drill.1.or(via.drill_info.tolerance);
        Ok(())
    }

    /// Apply a pad definition to a pad in the footprint's front-side view. The hole, when the pad
    /// has one, stays where it is. A change of pad type also sets the pad's layers, on the side
    /// the pad is on; `stack` gives the copper layers and the back-drill stops. The pad is
    /// unchanged on an error.
    pub fn apply_to_pad(&self, pad: &mut Pad, stack: &LayerStack) -> R<()> {
        let mut next = pad.clone();
        self.place_on_pad(&mut next, stack)?;
        *pad = resized(&self.name, &next)?;
        Ok(())
    }

    fn place_on_pad(&self, pad: &mut Pad, stack: &LayerStack) -> R<()> {
        self.validate()?;
        let PadstackKind::Pad(kind) = self.kind else { return invalid(format!("padstack `{}` is for vias, not pads", self.name)) };
        let placed = self.placed(stack, &pad.padstack)?;
        let hole = pad.drill.as_ref().map_or(pad.pos, |d| pad.pos + d.offset.rotated(pad.angle));
        let offset = self.drill.as_ref().map_or(Point::ZERO, |d| d.offset);
        let old = pad.drill.as_ref().map(|d| d.info.clone()).unwrap_or_default();
        pad.pos = hole - offset.rotated(pad.angle);
        pad.drill = self.drill.as_ref().map(|d| Drill {
            size: d.size,
            offset: d.offset,
            info: DrillInfo { tolerance: d.tolerance.or(old.tolerance), symbol: old.symbol.clone() },
        });
        if pad.kind != kind {
            pad.layers = default_layers(kind, pad.layers, stack);
            pad.kind = kind;
            if kind == PadKind::NpThruHole {
                pad.net = NetId::NONE;
            }
        }
        pad.shape = self.shape.clone();
        pad.size = self.size;
        pad.padstack = placed;
        pad.mask_margin = self.mask_margin;
        pad.mask_paste.paste_margin = self.paste_margin;
        pad.mask_paste.paste_ratio = self.paste_ratio;
        pad.thermal_gap = self.thermal_gap;
        pad.thermal_bridge_width = self.thermal_bridge_width;
        Ok(())
    }

    /// `pad` of the footprint `fp` with this definition applied. On a back-side footprint the
    /// definition is mirrored with the footprint, as KiCad flips a padstack.
    pub fn apply_to_footprint_pad(&self, fp: &Footprint, pad: &Pad, board: &Board) -> R<Pad> {
        let mut next = pad.clone();
        if fp.layer != LayerId::B_CU {
            self.apply_to_pad(&mut next, &board.stack)?;
            return Ok(next);
        }
        let mut front = flipped(fp, &next, board);
        self.apply_to_pad(&mut front.pads[0], &board.stack)?;
        flip_footprint_in_place(&mut front, FlipAxis::TopBottom, &board.layer_pairs);
        let mut out = front.pads.swap_remove(0);
        out.angle = pad.angle;
        Ok(out)
    }

    /// The definition of a placed pad, to keep it in a library. Mask and paste switches, net,
    /// number and test point stay the pad's own and are not part of it.
    pub fn from_pad(name: &str, fp: &Footprint, pad: &Pad, board: &Board) -> R<PadstackDef> {
        let front;
        let pad = if fp.layer == LayerId::B_CU {
            front = flipped(fp, pad, board);
            &front.pads[0]
        } else {
            pad
        };
        let drill = pad.drill.as_ref().map(|d| DrillDef { size: d.size, offset: d.offset, tolerance: d.info.tolerance });
        let mut def = PadstackDef::pad(name, pad.kind, pad.shape.clone(), pad.size, drill);
        def.capture(&pad.padstack, &board.stack)?;
        def.mask_margin = pad.mask_margin;
        def.paste_margin = pad.mask_paste.paste_margin;
        def.paste_ratio = pad.mask_paste.paste_ratio;
        def.thermal_gap = pad.thermal_gap;
        def.thermal_bridge_width = pad.thermal_bridge_width;
        def.validate()?;
        Ok(def)
    }

    /// The definition of a placed via. Its type is that of the stack's span between its layers.
    pub fn from_via(name: &str, via: &Via, board: &Board) -> R<PadstackDef> {
        let c = copper(board);
        let at = |l| c.iter().position(|x| x.0 == l);
        let (start, end) = via.layers;
        let kind = match (at(start), at(end)) {
            (Some(a), Some(b)) => board.stack.spans_between(c[a].1, c[b].1).first().map(|s| s.kind).unwrap_or(match u8::from(is_outer(start)) + u8::from(is_outer(end)) {
                2 => ViaKind::Through,
                0 => ViaKind::Buried,
                _ if a.abs_diff(b) == 1 => ViaKind::Micro,
                _ => ViaKind::Blind,
            }),
            _ => return invalid(format!("padstack `{name}`: the via's layers are not in the layer stack")),
        };
        let mut def = PadstackDef::via(name, ViaLayers { kind, start, end }, via.size, via.drill);
        if let Some(d) = def.drill.as_mut() {
            d.tolerance = via.drill_info.tolerance;
        }
        def.capture(&via.padstack, &board.stack)?;
        def.validate()?;
        Ok(def)
    }

    fn capture(&mut self, placed: &Padstack, stack: &LayerStack) -> R<()> {
        let mut p = Padstack { uuid: String::new(), library: String::new(), applied: String::new(), test_point: None, ..placed.clone() };
        for (face, cut) in [(Face::Top, &mut p.back_drill.top), (Face::Bottom, &mut p.back_drill.bottom)] {
            let Some(BackDrillCut { stop: BackDrillStop::Layer(uid), size }) = *cut else { continue };
            let Some(stop) = stack.layer_by_uid(uid).and_then(|l| LayerId::from_name(&l.name)) else {
                return invalid(format!("padstack `{}`: a back-drill stops at a layer the stack does not have", self.name));
            };
            self.backdrill_to.push((face, size, stop));
            *cut = None;
        }
        self.padstack = p;
        Ok(())
    }

    /// The definition as the text of its file.
    pub fn to_text(&self) -> String {
        let mut items = vec![node("version", vec![atom(FORMAT_VERSION)]), node("name", vec![text(&self.name)])];
        items.push(match self.kind {
            PadstackKind::Pad(k) => node("kind", vec![atom("pad"), atom(pad_type_name(k))]),
            PadstackKind::Via(v) => node("kind", vec![atom("via"), atom(v.kind.as_str()), text(&v.start.name()), text(&v.end.name())]),
        });
        items.push(shape_node(&self.shape));
        items.push(size_node(self.size));
        if let Some(d) = &self.drill {
            let mut v = vec![mm(d.size.0), mm(d.size.1), node("offset", vec![mm(d.offset.x), mm(d.offset.y)])];
            if let Some((plus, minus)) = d.tolerance {
                v.push(node("tolerance", vec![mm(plus), mm(minus)]));
            }
            items.push(node("drill", v));
        }
        let p = &self.padstack;
        if p.mode != PadstackMode::Normal {
            items.push(node("mode", vec![atom(p.mode.name())]));
        }
        for (l, s) in &p.layers {
            items.push(layer_shape_node("layer", *l, s));
        }
        for (l, e) in &p.extra {
            for (head, s) in [("anti_pad", &e.anti_pad), ("thermal", &e.thermal), ("keepout", &e.keepout)] {
                if let Some(s) = s {
                    items.push(layer_shape_node(head, *l, s));
                }
            }
        }
        for m in &p.post_machining {
            let mode = match m.mode {
                PostMachiningMode::Counterbore => "counterbore",
                PostMachiningMode::Countersink => "countersink",
            };
            items.push(node("post_machining", vec![atom(face_name(m.face)), atom(mode), mm(m.size), mm(m.depth), num(m.angle)]));
        }
        for (face, cut) in [(Face::Top, &p.back_drill.top), (Face::Bottom, &p.back_drill.bottom)] {
            if let Some(BackDrillCut { stop: BackDrillStop::Stub(stub), size }) = cut {
                items.push(node("backdrill", vec![atom(face_name(face)), mm(*size), node("stub", vec![mm(*stub)])]));
            }
        }
        for &(face, size, stop) in &self.backdrill_to {
            items.push(node("backdrill", vec![atom(face_name(face)), mm(size), node("to", vec![text(&stop.name())])]));
        }
        for (face, side) in [(Face::Top, p.protection.top), (Face::Bottom, p.protection.bottom)] {
            let Some(s) = side else { continue };
            let flags = [("open", s.open), ("covered", s.covered), ("plugged", s.plugged), ("filled", s.filled), ("capped", s.capped)];
            let mut v = vec![atom(face_name(face))];
            v.extend(flags.into_iter().filter(|f| f.1).map(|f| atom(f.0)));
            items.push(node("protect", v));
        }
        for (d, e) in &p.sizing {
            items.push(node("sizing", vec![text(&d.key()), text(e)]));
        }
        if let Some(s) = p.slot {
            items.push(node("slot", vec![atom(s.shape.name()), mm(s.length), mm(s.width), num(s.rotation)]));
        }
        for (head, v) in [("mask_margin", self.mask_margin), ("paste_margin", self.paste_margin), ("thermal_gap", self.thermal_gap), ("thermal_width", self.thermal_bridge_width)] {
            if let Some(v) = v {
                items.push(node(head, vec![mm(v)]));
            }
        }
        if let Some(r) = self.paste_ratio {
            items.push(node("paste_ratio", vec![num(r)]));
        }
        let mut out = String::from("(padstack\n");
        for i in &items {
            out.push('\t');
            out.push_str(&ticad_sexpr::to_compact(i));
            out.push('\n');
        }
        out.push_str(")\n");
        out
    }

    /// Read the text of a definition file. Anything not understood is an error, so that saving
    /// a definition never drops part of it.
    pub fn from_text(src: &str) -> R<PadstackDef> {
        let root = ticad_sexpr::parse(src).map_err(|e| PadstackError::Parse(e.to_string()))?;
        if !root.is("padstack") {
            return Err(PadstackError::Parse("it does not start with (padstack".to_owned()));
        }
        let version = root.child_str("version").unwrap_or_default();
        if version != FORMAT_VERSION {
            return Err(PadstackError::Parse(format!("unknown format version `{version}`")));
        }
        let name = root.child_str("name").ok_or_else(|| PadstackError::Parse("no name".to_owned()))?.to_owned();
        let kind = root.child("kind").ok_or_else(|| PadstackError::Parse("no kind".to_owned())).and_then(|k| {
            let a = Args(k);
            match a.word(0)? {
                "pad" => Ok(PadstackKind::Pad(parse_pad_type(a.word(1)?)?)),
                "via" => Ok(PadstackKind::Via(ViaLayers { kind: parse_via_kind(a.word(1)?)?, start: parse_copper(a.word(2)?)?, end: parse_copper(a.word(3)?)? })),
                _ => Err(a.bad()),
            }
        })?;
        let mut def = PadstackDef::new(&name, kind, PadShape::Circle, (0, 0), None);
        let mut extra: BTreeMap<u8, LayerExtra> = BTreeMap::new();
        for c in root.args() {
            let a = Args(c);
            match c.head() {
                Some("version" | "name" | "kind") => {}
                Some("shape") => def.shape = parse_shape(c)?,
                Some("size") => def.size = (a.length(0)?, a.length(1)?),
                Some("drill") => {
                    let offset = c.child("offset").map(Args).map(|o| Ok::<_, PadstackError>(Point::new(o.length(0)?, o.length(1)?))).transpose()?;
                    let tolerance = c.child("tolerance").map(Args).map(|t| Ok::<_, PadstackError>((t.length(0)?, t.length(1)?))).transpose()?;
                    def.drill = Some(DrillDef { size: (a.length(0)?, a.length(1)?), offset: offset.unwrap_or(Point::ZERO), tolerance });
                }
                Some("mode") => def.padstack.mode = PadstackMode::from_name(a.word(0)?).ok_or_else(|| a.bad())?,
                Some("layer") => def.padstack.layers.push(parse_layer_shape(c)?),
                Some(head @ ("anti_pad" | "thermal" | "keepout")) => {
                    let (l, s) = parse_layer_shape(c)?;
                    let e = extra.entry(l.0).or_default();
                    match head {
                        "anti_pad" => e.anti_pad = Some(s),
                        "thermal" => e.thermal = Some(s),
                        _ => e.keepout = Some(s),
                    }
                }
                Some("post_machining") => {
                    let mode = match a.word(1)? {
                        "counterbore" => PostMachiningMode::Counterbore,
                        "countersink" => PostMachiningMode::Countersink,
                        _ => return Err(a.bad()),
                    };
                    def.padstack.post_machining.push(PostMachining { face: parse_face(a.word(0)?)?, mode, size: a.length(2)?, depth: a.length(3)?, angle: a.number(4)? });
                }
                Some("backdrill") => {
                    let (face, size) = (parse_face(a.word(0)?)?, a.length(1)?);
                    if let Some(to) = c.child("to") {
                        def.backdrill_to.push((face, size, parse_copper(Args(to).word(0)?)?));
                    } else {
                        let stub = Args(c.child("stub").ok_or_else(|| a.bad())?).length(0)?;
                        let cut = Some(BackDrillCut { stop: BackDrillStop::Stub(stub), size });
                        match face {
                            Face::Top => def.padstack.back_drill.top = cut,
                            Face::Bottom => def.padstack.back_drill.bottom = cut,
                        }
                    }
                }
                Some("protect") => {
                    let mut s = SideProtection::default();
                    for i in 1..c.args().len() {
                        match a.word(i)? {
                            "open" => s.open = true,
                            "covered" => s.covered = true,
                            "plugged" => s.plugged = true,
                            "filled" => s.filled = true,
                            "capped" => s.capped = true,
                            _ => return Err(a.bad()),
                        }
                    }
                    match parse_face(a.word(0)?)? {
                        Face::Top => def.padstack.protection.top = Some(s),
                        Face::Bottom => def.padstack.protection.bottom = Some(s),
                    }
                }
                Some("sizing") => {
                    let d = Dependent::from_key(a.word(0)?).ok_or_else(|| a.bad())?;
                    def.padstack.sizing.insert(d, a.word(1)?.to_owned());
                }
                Some("slot") => {
                    let shape = SlotShape::from_name(a.word(0)?).ok_or_else(|| a.bad())?;
                    def.padstack.slot = Some(HoleSlot { shape, length: a.length(1)?, width: a.length(2)?, rotation: a.number(3)? });
                }
                Some("mask_margin") => def.mask_margin = Some(a.length(0)?),
                Some("paste_margin") => def.paste_margin = Some(a.length(0)?),
                Some("paste_ratio") => def.paste_ratio = Some(a.number(0)?),
                Some("thermal_gap") => def.thermal_gap = Some(a.length(0)?),
                Some("thermal_width") => def.thermal_bridge_width = Some(a.length(0)?),
                _ => return Err(a.bad()),
            }
        }
        def.padstack.extra = extra.into_iter().map(|(l, e)| (LayerId(l), e)).collect();
        def.validate()?;
        Ok(def)
    }
}

/// `fp` holding only `pad`, flipped to the other side.
fn flipped(fp: &Footprint, pad: &Pad, board: &Board) -> Footprint {
    let mut one = fp.clone();
    one.pads = vec![pad.clone()];
    one.graphics.clear();
    one.barcodes.clear();
    one.zones.clear();
    one.fields.clear();
    flip_footprint_in_place(&mut one, FlipAxis::TopBottom, &board.layer_pairs);
    one
}

/// The layers of a pad that becomes `kind`: a through hole has every copper layer and both mask
/// openings; a surface pad stays on the side it was on (the front when it was on both).
fn default_layers(kind: PadKind, old: LayerSet, stack: &LayerStack) -> LayerSet {
    let mut out = LayerSet::EMPTY;
    let back = old.contains(LayerId::B_CU) && !old.contains(LayerId::F_CU);
    let (cu, mask, paste) = if back { (LayerId::B_CU, LayerId::B_MASK, LayerId::B_PASTE) } else { (LayerId::F_CU, LayerId::F_MASK, LayerId::F_PASTE) };
    match kind {
        PadKind::ThruHole | PadKind::NpThruHole => {
            for l in stack.layers.iter().filter(|l| l.kind == StackKind::Copper).filter_map(|l| LayerId::from_name(&l.name)) {
                out.insert(l);
            }
            out.insert(LayerId::F_MASK);
            out.insert(LayerId::B_MASK);
        }
        PadKind::Smd | PadKind::Connect | PadKind::Aperture => {
            out.insert(cu);
            out.insert(mask);
            if kind == PadKind::Smd {
                out.insert(paste);
            }
        }
    }
    out
}

/// The name of a pad type in a definition file and in the `pad_type` parameter.
pub fn pad_type_name(k: PadKind) -> &'static str {
    match k {
        PadKind::ThruHole => "thru_hole",
        PadKind::Smd => "smd",
        PadKind::Connect => "connect",
        PadKind::NpThruHole => "np_thru_hole",
        PadKind::Aperture => "aperture",
    }
}

pub fn parse_pad_type(s: &str) -> R<PadKind> {
    [PadKind::ThruHole, PadKind::Smd, PadKind::Connect, PadKind::NpThruHole]
        .into_iter()
        .find(|k| pad_type_name(*k) == s)
        .ok_or_else(|| PadstackError::Parse(format!("unknown pad type `{s}`: use smd, thru_hole, np_thru_hole or connect")))
}

pub fn parse_via_kind(s: &str) -> R<ViaKind> {
    ViaKind::parse(s).ok_or_else(|| PadstackError::Parse(format!("unknown via type `{s}`: use through, blind, buried, micro, stacked_micro or staggered_micro")))
}

/// A copper layer by its canonical name.
pub fn parse_copper(s: &str) -> R<LayerId> {
    LayerId::from_name(s).filter(|l| LayerSet::all_copper().contains(*l)).ok_or_else(|| PadstackError::Parse(format!("`{s}` is not a copper layer (F.Cu, In1.Cu, ..., B.Cu)")))
}

fn face_name(f: Face) -> &'static str {
    match f {
        Face::Top => "top",
        Face::Bottom => "bottom",
    }
}

fn parse_face(s: &str) -> R<Face> {
    match s {
        "top" => Ok(Face::Top),
        "bottom" => Ok(Face::Bottom),
        _ => Err(PadstackError::Parse(format!("unknown face `{s}`"))),
    }
}

fn atom(s: &str) -> Sexpr {
    Sexpr::atom(s)
}

fn text(s: &str) -> Sexpr {
    Sexpr::string(s)
}

fn mm(v: Nm) -> Sexpr {
    Sexpr::atom(fmt_mm(v))
}

fn num(v: f64) -> Sexpr {
    Sexpr::atom(v.to_string())
}

fn node(head: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![atom(head)];
    v.extend(args);
    Sexpr::list(v)
}

fn size_node(s: (Nm, Nm)) -> Sexpr {
    node("size", vec![mm(s.0), mm(s.1)])
}

fn shape_node(s: &PadShape) -> Sexpr {
    let v = match s {
        PadShape::Circle => vec![atom("circle")],
        PadShape::Rect => vec![atom("rect")],
        PadShape::Oval => vec![atom("oval")],
        PadShape::RoundRect { rratio } => vec![atom("roundrect"), num(*rratio)],
        PadShape::RoundRectAbs { radius } => vec![atom("roundrect_abs"), mm(*radius)],
        PadShape::Trapezoid { delta } => vec![atom("trapezoid"), mm(delta.x), mm(delta.y)],
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => vec![atom("chamfered_rect"), num(*rratio), num(*chamfer_ratio), atom(&corners.to_string())],
        // Refused by `validate`; written so that reading it back fails too.
        PadShape::Custom { .. } => vec![atom("custom")],
    };
    node("shape", v)
}

fn layer_shape_node(head: &str, layer: LayerId, s: &LayerShape) -> Sexpr {
    node(head, vec![text(&layer.name()), shape_node(&s.shape), size_node(s.size)])
}

/// The arguments of a node, read with the node named in errors.
#[derive(Clone, Copy)]
struct Args<'a>(&'a Sexpr);

impl<'a> Args<'a> {
    fn bad(self) -> PadstackError {
        PadstackError::Parse(format!("cannot read {}", ticad_sexpr::to_compact(self.0)))
    }

    fn word(self, i: usize) -> R<&'a str> {
        self.0.arg(i).and_then(|a| a.as_str()).ok_or_else(|| self.bad())
    }

    fn length(self, i: usize) -> R<Nm> {
        parse_mm(self.word(i)?).ok_or_else(|| self.bad())
    }

    fn number(self, i: usize) -> R<f64> {
        self.word(i)?.parse().ok().filter(|v: &f64| v.is_finite()).ok_or_else(|| self.bad())
    }
}

fn parse_shape(c: &Sexpr) -> R<PadShape> {
    let a = Args(c);
    Ok(match a.word(0)? {
        "circle" => PadShape::Circle,
        "rect" => PadShape::Rect,
        "oval" => PadShape::Oval,
        "roundrect" => PadShape::RoundRect { rratio: a.number(1)? },
        "roundrect_abs" => PadShape::RoundRectAbs { radius: a.length(1)? },
        "trapezoid" => PadShape::Trapezoid { delta: Point::new(a.length(1)?, a.length(2)?) },
        "chamfered_rect" => PadShape::ChamferedRect { rratio: a.number(1)?, chamfer_ratio: a.number(2)?, corners: a.word(3)?.parse().map_err(|_| a.bad())? },
        _ => return Err(a.bad()),
    })
}

fn parse_layer_shape(c: &Sexpr) -> R<(LayerId, LayerShape)> {
    let a = Args(c);
    let layer = parse_copper(a.word(0)?)?;
    let shape = parse_shape(c.child("shape").ok_or_else(|| a.bad())?)?;
    let size = Args(c.child("size").ok_or_else(|| a.bad())?);
    Ok((layer, LayerShape { shape, size: (size.length(0)?, size.length(1)?) }))
}

/// A definition's name is its file's: one path component, usable on every platform.
fn check_name(name: &str) -> R<()> {
    let bad = ops::check_name(name).is_err() || name.starts_with('.') || name.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*'));
    if bad { Err(PadstackError::InvalidName(name.to_owned())) } else { Ok(()) }
}

/// One library: a directory of definition files.
#[derive(Clone, Debug)]
pub struct PadstackLib {
    dir: PathBuf,
}

impl PadstackLib {
    /// Open a library directory; it need not exist until a definition is saved.
    pub fn open(dir: impl Into<PathBuf>) -> PadstackLib {
        PadstackLib { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, name: &str) -> R<PathBuf> {
        check_name(name)?;
        Ok(self.dir.join(format!("{name}.{PADSTACK_EXT}")))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.file(name).is_ok_and(|f| f.is_file())
    }

    /// The names of the definitions, sorted.
    pub fn list(&self) -> R<Vec<String>> {
        let io = |e| PadstackError::Io(self.dir.clone(), e);
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(e)),
        };
        let mut out = Vec::new();
        for entry in entries {
            let path = entry.map_err(io)?.path();
            if path.extension().is_some_and(|x| x == PADSTACK_EXT)
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && check_name(stem).is_ok()
            {
                out.push(stem.to_owned());
            }
        }
        out.sort();
        Ok(out)
    }

    /// Read a definition. The file's name names it, whatever the text says.
    pub fn load(&self, name: &str) -> R<PadstackDef> {
        let file = self.file(name)?;
        let src = std::fs::read_to_string(&file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => PadstackError::NotFound(name.to_owned()),
            _ => PadstackError::Io(file.clone(), e),
        })?;
        let mut def = PadstackDef::from_text(&src).map_err(|e| match e {
            PadstackError::Parse(m) => PadstackError::Parse(format!("{}: {m}", file.display())),
            other => other,
        })?;
        def.name = name.to_owned();
        Ok(def)
    }

    /// Write a definition, replacing one of the same name. Returns the file.
    pub fn save(&self, def: &PadstackDef) -> R<PathBuf> {
        def.validate()?;
        let file = self.file(&def.name)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| PadstackError::Io(self.dir.clone(), e))?;
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, def.to_text()).map_err(|e| PadstackError::Io(tmp.clone(), e))?;
        std::fs::rename(&tmp, &file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            PadstackError::Io(file.clone(), e)
        })?;
        Ok(file)
    }

    /// Write a new definition; a name already in this library is refused.
    pub fn create(&self, def: &PadstackDef) -> R<PathBuf> {
        if self.contains(&def.name) {
            return Err(PadstackError::Exists(def.name.clone()));
        }
        self.save(def)
    }

    pub fn delete(&self, name: &str, disposal: Disposal<'_>) -> R<()> {
        let file = self.file(name)?;
        if !file.is_file() {
            return Err(PadstackError::NotFound(name.to_owned()));
        }
        let io = |e| PadstackError::Io(file.clone(), e);
        match disposal {
            Disposal::Trash(f) => f(&file).map_err(io),
            Disposal::Permanent => std::fs::remove_file(&file).map_err(io),
        }
    }
}

/// Which library a definition is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadstackScope {
    Project,
    Global,
}

impl PadstackScope {
    pub fn as_str(self) -> &'static str {
        match self {
            PadstackScope::Project => "project",
            PadstackScope::Global => "global",
        }
    }
}

/// The project and global libraries a board sees.
#[derive(Clone, Debug)]
pub struct PadstackLibs {
    project: Option<PadstackLib>,
    global: Option<PadstackLib>,
}

impl PadstackLibs {
    pub fn new(project: Option<PathBuf>, global: Option<PathBuf>) -> PadstackLibs {
        PadstackLibs { project: project.map(PadstackLib::open), global: global.map(PadstackLib::open) }
    }

    /// The libraries of a board: `padstacks` beside it, and the user's.
    pub fn for_board(board: Option<&Path>) -> PadstackLibs {
        let project = board.map(|b| b.parent().unwrap_or(Path::new("")).join(PADSTACK_DIR));
        PadstackLibs::new(project, ticad_platform::config_dir().map(|d| d.join("ticad").join(PADSTACK_DIR)))
    }

    /// The library of a scope.
    pub fn library(&self, scope: PadstackScope) -> R<&PadstackLib> {
        match scope {
            PadstackScope::Project => self.project.as_ref().ok_or_else(|| PadstackError::NoLocation("no open board: the project padstack library is the one beside a board".to_owned())),
            PadstackScope::Global => self.global.as_ref().ok_or_else(|| PadstackError::NoLocation("no user configuration directory for the global padstack library".to_owned())),
        }
    }

    fn scopes(&self) -> impl Iterator<Item = (PadstackScope, &PadstackLib)> {
        let p = self.project.as_ref().map(|l| (PadstackScope::Project, l));
        let g = self.global.as_ref().map(|l| (PadstackScope::Global, l));
        p.into_iter().chain(g)
    }

    /// The definition a name stands for: the project's, else the global one.
    pub fn resolve(&self, name: &str) -> R<(PadstackScope, PadstackDef)> {
        check_name(name)?;
        match self.scopes().find(|(_, l)| l.contains(name)) {
            Some((scope, lib)) => lib.load(name).map(|d| (scope, d)),
            None => Err(PadstackError::NotFound(name.to_owned())),
        }
    }

    /// Every definition by library, the project's first. The flag is true for a global one that
    /// the project overrides.
    pub fn list(&self) -> R<Vec<(PadstackScope, String, bool)>> {
        let mut out: Vec<(PadstackScope, String, bool)> = Vec::new();
        for (scope, lib) in self.scopes() {
            for name in lib.list()? {
                let shadowed = out.iter().any(|(_, n, _)| *n == name);
                out.push((scope, name, shadowed));
            }
        }
        Ok(out)
    }
}
