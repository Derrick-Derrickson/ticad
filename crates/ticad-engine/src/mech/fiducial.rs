//! Fiducials (T3.030, REQ_BRD_214): a board-only footprint holding a copper dot with a solder
//! mask opening, a courtyard and a copper keep-out rule area. The pad carries KiCad's global or
//! local fiducial property, which is what assembly outputs read.

use crate::EngineError;
use ticad_core::new_uuid;
use ticad_core::ops::Op;
use ticad_model::board::{Graphic, GraphicGeom, Keepout, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers, Zone, ZoneConnection};
use ticad_model::footprint::{Attrs, Field, Footprint, MountType};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Item, LayerId, LayerSet};

/// The hidden field of a local fiducial naming the uuid of its component. A uuid, unlike a
/// reference designator, survives re-annotation.
pub const FOR_FIELD: &str = "Fiducial For";

/// Copper dot diameter used when none is given.
pub const DEFAULT_DIAMETER: Nm = 1_000_000;
/// Solder mask opening diameter used when none is given.
pub const DEFAULT_MASK: Nm = 2_000_000;

/// Largest accepted mask opening; far above any real fiducial, and it keeps the geometry in range.
const MAX_MASK: Nm = 100_000_000;

/// Vertices of the keep-out outline.
const SIDES: usize = 64;
/// Courtyard margin outside the mask opening.
const COURTYARD_MARGIN: Nm = 250_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FiducialKind {
    /// A reference for the whole board or panel.
    Global,
    /// A reference for one component.
    Local,
}

#[derive(Clone, Debug)]
pub struct FiducialOptions {
    pub kind: FiducialKind,
    pub at: Point,
    /// The component a local fiducial serves; required for local, refused for global.
    pub for_ref: Option<String>,
    /// F.Cu or B.Cu; `None` takes the component's side, else the front.
    pub side: Option<LayerId>,
    /// Copper dot diameter.
    pub diameter: Nm,
    /// Solder mask opening diameter, which is also the keep-out diameter.
    pub mask: Nm,
}

impl FiducialOptions {
    pub fn new(kind: FiducialKind, at: Point) -> Self {
        FiducialOptions { kind, at, for_ref: None, side: None, diameter: DEFAULT_DIAMETER, mask: DEFAULT_MASK }
    }
}

#[derive(Debug)]
pub struct PlacedFiducial {
    pub ops: Vec<Op>,
    pub reference: String,
}

fn fail<T>(msg: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError(msg.into()))
}

/// The operations that place one fiducial on `board`.
pub fn place_fiducial(board: &Board, o: &FiducialOptions) -> Result<PlacedFiducial, EngineError> {
    if o.diameter <= 0 {
        return fail("fiducial diameter must be positive");
    }
    if o.mask <= o.diameter {
        return fail("fiducial mask opening must be larger than the copper dot");
    }
    if o.mask > MAX_MASK {
        return fail("fiducial mask opening must be at most 100 mm");
    }
    let component = match (o.kind, o.for_ref.as_deref()) {
        (FiducialKind::Global, None) => None,
        (FiducialKind::Global, Some(_)) => return fail("a global fiducial takes no component"),
        (FiducialKind::Local, None) => return fail("a local fiducial needs a component (for=REF)"),
        (FiducialKind::Local, Some(r)) => {
            let found = board.footprints.iter().find(|f| f.reference == r);
            Some(found.ok_or_else(|| EngineError(format!("no footprint '{r}'")))?)
        }
    };
    let side = o.side.or(component.map(|f| f.layer)).unwrap_or(LayerId::F_CU);
    let (mask_layer, courtyard, silk, fab) = match side {
        LayerId::F_CU => (LayerId::F_MASK, LayerId::F_CRTYD, LayerId::F_SILKS, LayerId::F_FAB),
        LayerId::B_CU => (LayerId::B_MASK, LayerId::B_CRTYD, LayerId::B_SILKS, LayerId::B_FAB),
        _ => return fail("a fiducial goes on F.Cu or B.Cu"),
    };

    let mut number = 1;
    while board.footprints.iter().any(|f| f.reference == format!("FID{number}")) {
        number += 1;
    }
    let reference = format!("FID{number}");
    let value = "Fiducial".to_owned();
    let margin = (o.mask - o.diameter) / 2;

    let mut copper = LayerSet::EMPTY;
    copper.insert(side);
    let mut layers = copper;
    layers.insert(mask_layer);

    let pad = Pad {
        number: String::new(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos: o.at,
        angle: 0.0,
        size: (o.diameter, o.diameter),
        drill: None,
        layers,
        net: NetId::NONE,
        clearance: Some(margin),
        mask_margin: Some(margin),
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: match o.kind {
            FiducialKind::Global => FabProperty::GlobalFiducial,
            FiducialKind::Local => FabProperty::LocalFiducial,
        },
        uuid: new_uuid(),
    };

    // Circumscribed about the mask circle, so the polygon covers the whole opening. The outline
    // is in the footprint's frame.
    let radius = (o.mask as f64 / 2.0 / (std::f64::consts::PI / SIDES as f64).cos()).ceil() + 1.0;
    let ring: Vec<Point> = (0..SIDES)
        .map(|i| {
            let t = std::f64::consts::TAU * i as f64 / SIDES as f64;
            Point::new((radius * t.cos()).round() as Nm, (radius * t.sin()).round() as Nm)
        })
        .collect();
    let keepout = Zone {
        net: NetId::NONE,
        layers: copper,
        name: String::new(),
        priority: 0,
        outline: vec![ring],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: Some(Keepout {
            tracks: true,
            vias: true,
            pads: false,
            copperpour: true,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: new_uuid(),
    };

    let outline = Graphic {
        geom: GraphicGeom::Simple(Shape::Circle { center: o.at, radius: o.mask / 2 + COURTYARD_MARGIN }),
        layer: courtyard,
        width: 50_000,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    };

    let field = |name: &str, text: &str, layer: LayerId| {
        let mut f = Field::user(name, text);
        f.layer = layer;
        f.style.mirror = side == LayerId::B_CU;
        f
    };
    let mut fields = vec![field("Reference", &reference, silk), field("Value", &value, fab)];
    if let Some(c) = component {
        fields.push(field(FOR_FIELD, &c.uuid, fab));
    }

    let footprint = Footprint {
        lib_id: "Fiducial".into(),
        reference: reference.clone(),
        value,
        pos: o.at,
        angle: 0.0,
        layer: side,
        locked: false,
        pads: vec![pad],
        graphics: vec![outline],
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: vec![keepout],
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount: MountType::Smd, board_only: true, exclude_from_bom: true, ..Attrs::default() },
        description: String::new(),
        keywords: "fiducial".into(),
        datasheet: String::new(),
        fields,
        component_class: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    };
    Ok(PlacedFiducial { ops: vec![Op::Add(Item::Footprint(footprint))], reference })
}
