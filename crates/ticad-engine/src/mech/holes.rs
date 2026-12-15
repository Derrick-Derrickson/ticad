//! Mounting holes and tooling holes (T3.029, REQ_BRD_213; groundwork for REQ_BRD_216).
//!
//! [`build`] makes a mechanical part as an ordinary KiCad footprint, written as `.kicad_mod`
//! text and read back, so it saves and loads like any footprint:
//!
//! - A **mounting hole** is plated (a through-hole pad of the given ring, on a net if one is
//!   given) or not (a non-plated hole with no copper), with an optional keep-out rule area
//!   (no tracks, vias or pours) of the given radius around it.
//! - A **tooling hole** is a non-plated hole; the drill output lists it in the non-plated (NPTH)
//!   file.
//!
//! Both are board-only (`attr board_only`, also out of the BOM and position files), so a netlist
//! update neither removes them nor re-nets them, and both carry the hidden field `ticad_mech`
//! (`mounting` or `tooling`), the attribute the stage 4 panel writer reads.

use ticad_core::Op;
use ticad_model::{Board, Footprint, Item, Point};

use crate::{Engine, EngineError, R};

/// The footprint field naming a mechanical part's kind.
pub const MECH_FIELD: &str = "ticad_mech";

/// The kind of mechanical part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MechKind {
    Mounting,
    Tooling,
}

impl MechKind {
    pub fn name(self) -> &'static str {
        match self {
            MechKind::Mounting => "mounting",
            MechKind::Tooling => "tooling",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            MechKind::Mounting => "H",
            MechKind::Tooling => "TH",
        }
    }
}

/// A mechanical part's parameters, in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct MechParams {
    /// Hole (drill) diameter.
    pub diameter: f64,
    /// Plated, with a copper ring (mounting holes only; tooling holes are never plated).
    pub plated: bool,
    /// Copper ring width around a plated hole (default: half the diameter).
    pub ring: Option<f64>,
    /// Radius of the keep-out rule area around the hole, from its centre (none by default).
    pub keepout: Option<f64>,
    /// Net of a plated hole's pad.
    pub net: Option<String>,
}

impl MechParams {
    /// A tooling hole of `diameter`.
    pub fn tooling(diameter: f64) -> MechParams {
        MechParams { diameter, plated: false, ring: None, keepout: None, net: None }
    }
}

fn check(kind: MechKind, p: &MechParams) -> Result<(), String> {
    if !(p.diameter > 0.0 && p.diameter.is_finite()) {
        return Err(format!("the hole diameter must be positive, not {}", p.diameter));
    }
    if kind == MechKind::Tooling && (p.plated || p.ring.is_some() || p.net.is_some()) {
        return Err("a tooling hole is not plated: it takes no ring or net".into());
    }
    if !p.plated && (p.ring.is_some() || p.net.as_deref().is_some_and(|n| !n.is_empty())) {
        return Err("an unplated hole has no copper: give plated=true for a ring or a net".into());
    }
    if p.ring.is_some_and(|r| r <= 0.0 || !r.is_finite()) {
        return Err("the ring width must be positive".into());
    }
    if let Some(k) = p.keepout {
        let outer = if p.plated { p.diameter / 2.0 + p.ring.unwrap_or(p.diameter / 2.0) } else { p.diameter / 2.0 };
        if !(k > outer && k.is_finite()) {
            return Err(format!("the keep-out radius must exceed the hole's outer radius {outer} mm"));
        }
    }
    Ok(())
}

/// Read footprint text against the layers and stack of board `b`, as a netlist update reads a
/// library footprint, so `*.Cu` means the board's copper layers.
fn read_for_board(b: &Board, src: &str) -> Result<Footprint, String> {
    let node = ticad_sexpr::parse(src).map_err(|e| format!("mechanical footprint: {e:?}"))?;
    let mut scratch = Board::new();
    scratch.layers = b.layers.clone();
    scratch.stack = b.stack.clone();
    match ticad_model::read::item_from_node(&mut scratch, &node, &std::collections::HashMap::new()) {
        Some(Item::Footprint(f)) => Ok(f),
        _ => Err("the mechanical footprint did not read".into()),
    }
}

/// The mechanical part `kind` with parameters `p` for board `b`, named `reference`, centred on
/// `at`.
pub fn build(b: &Board, kind: MechKind, p: &MechParams, reference: &str, at: Point) -> Result<Footprint, String> {
    check(kind, p)?;
    let d = p.diameter;
    let (name, pad) = if p.plated {
        let size = d + 2.0 * p.ring.unwrap_or(d / 2.0);
        (
            format!("MountingHole_{d}mm_Pad"),
            format!("(pad \"1\" thru_hole circle (at 0 0) (size {size} {size}) (drill {d}) (layers \"*.Cu\" \"*.Mask\"))"),
        )
    } else {
        let stem = if kind == MechKind::Tooling { "ToolingHole" } else { "MountingHole" };
        (format!("{stem}_{d}mm"), format!("(pad \"\" np_thru_hole circle (at 0 0) (size {d} {d}) (drill {d}) (layers \"*.Cu\" \"*.Mask\"))"))
    };
    let zone = match p.keepout {
        None => String::new(),
        Some(r) => {
            let pts: String = (0..32)
                .map(|i| {
                    let a = i as f64 * std::f64::consts::TAU / 32.0;
                    format!(" (xy {:.6} {:.6})", r * a.cos(), r * a.sin())
                })
                .collect();
            format!(
                "\n  (zone (layers \"*.Cu\") (name \"{} keep-out\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour not_allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts{pts})))",
                kind.name()
            )
        }
    };
    // Reference and Value fields: the board file saves a footprint's reference and value in them.
    let outer = if p.plated { d / 2.0 + p.ring.unwrap_or(d / 2.0) } else { d / 2.0 } + 1.0;
    let fields = format!(
        "(property \"Reference\" \"{reference}\" (at 0 {:.3}) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))))\n  (property \"Value\" \"{name}\" (at 0 {:.3}) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))",
        -outer,
        outer
    );
    let src = format!(
        "(footprint \"ticad:{name}\" (layer \"F.Cu\")\n  (descr \"{} hole, {d} mm, placed by place.{}_hole\")\n  (attr board_only exclude_from_pos_files exclude_from_bom)\n  {fields}\n  {pad}{zone}\n)\n",
        if kind == MechKind::Tooling { "Tooling" } else { "Mounting" },
        kind.name()
    );
    let mut f = read_for_board(b, &src)?;
    ticad_core::ops::place_footprint_in_place(&mut f, at, 0.0);
    f.reference = reference.to_owned();
    f.value = name;
    f.set_prop(MECH_FIELD, kind.name());
    f.uuid = ticad_core::new_uuid();
    for pad in f.pads.iter_mut() {
        pad.uuid = ticad_core::new_uuid();
    }
    for z in f.zones.iter_mut() {
        z.uuid = ticad_core::new_uuid();
        z.net = ticad_model::NetId::NONE;
    }
    // The ids the board writer gives the fields of a new footprint, so the part in memory is the
    // part a reload of the saved board gives.
    // (A visible field is also read as a text graphic, which carries the field's id.)
    let ids: Vec<(String, ticad_model::LayerId, String)> =
        f.fields.iter().enumerate().map(|(k, fd)| (fd.text.clone(), fd.layer, ticad_core::derived_field_uuid(&f.uuid, k))).collect();
    for g in f.graphics.iter_mut() {
        if let ticad_model::GraphicGeom::Text { item, .. } = &mut g.geom
            && let Some((_, _, id)) = ids.iter().find(|(t, l, _)| *t == item.text && *l == item.layer)
        {
            item.uuid = id.clone();
            g.uuid = id.clone();
        }
    }
    Ok(f)
}

/// A mechanical part's kind, from its `ticad_mech` field.
pub fn mech_kind(f: &Footprint) -> Option<MechKind> {
    match f.prop(MECH_FIELD)? {
        "mounting" => Some(MechKind::Mounting),
        "tooling" => Some(MechKind::Tooling),
        _ => None,
    }
}

fn next_reference(b: &Board, prefix: &str) -> String {
    (1..).map(|n| format!("{prefix}{n}")).find(|r| b.footprint(r).is_none()).expect("a free reference")
}

impl Engine {
    /// Place the mechanical part `kind` with parameters `p` at `at` (mm), in one commit; returns
    /// its reference with the reply.
    pub fn place_mechanical(&mut self, kind: MechKind, p: &MechParams, at: Point) -> R<String> {
        let b = self.board()?;
        let reference = next_reference(b, kind.prefix());
        let f = build(b, kind, p, &reference, at).map_err(EngineError)?;
        let mut ops = vec![Op::Add(Item::Footprint(f))];
        if let Some(net) = p.net.as_deref().filter(|n| !n.is_empty()) {
            ops.push(Op::SetPadNet { reference: reference.clone(), pad: "1".into(), net: net.to_owned() });
        }
        self.apply(ops)?;
        let what = match (kind, p.plated) {
            (MechKind::Tooling, _) => "tooling hole".to_owned(),
            (_, true) => format!("plated mounting hole, ring {} mm", p.ring.unwrap_or(p.diameter / 2.0)),
            (_, false) => "unplated mounting hole".to_owned(),
        };
        let net = p.net.as_deref().filter(|n| !n.is_empty()).map(|n| format!(" on [{n}]")).unwrap_or_default();
        let keep = p.keepout.map(|k| format!(", keep-out radius {k} mm")).unwrap_or_default();
        Ok(format!("placed {reference}: {} mm {what}{net}{keep} at {:.4},{:.4} mm (board-only)", p.diameter, at.x as f64 / 1e6, at.y as f64 / 1e6))
    }
}
