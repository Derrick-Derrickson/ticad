//! Presentation descriptors for the property table over stage 1 `Reflect` (T2.012, ARCH_EDIT_004).
//!
//! Stage 1 (`ticad_model::reflect::Reflect`) owns every item kind's property names, types, units,
//! getters and setters. This module adds only presentation metadata (translatable title, section,
//! display order) and a small set of read-only derived properties (`Length`, `Area`, `NetClass`,
//! `Resolved_Clearance`). Editing goes through `object.set` (or part B's `edit.set`).

use crate::commands::object;
use ticad_core::{mech_owner, Snapshot};
use ticad_geom::index::{graphic_prims, pad_prims, track_prims};
use ticad_geom::prim::{ArcC, Prim};
use ticad_geom::ItemRef;
use ticad_model::board::{Board, NetId, Track, TrackGeom, Zone};
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::model_pose;
use ticad_model::reflect::{Unit, Value, ValueError, ValueType};
use ticad_model::units::{Nm, Point};
use ticad_rules::{Resolver, Subject};

/// Presentation descriptor for one property of an [`ItemKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyDesc {
    /// Stable `Reflect` (or derived) property name; matches rule scope names where applicable.
    pub name: &'static str,
    /// Translatable display title for UI panels and table headers.
    pub title: &'static str,
    /// Section heading in the Properties panel.
    pub section: &'static str,
    /// Deterministic sort key within the section.
    pub order: u16,
    /// Value type from `Reflect` (or the derived property).
    pub ty: ValueType,
    /// Unit from `Reflect` (or the derived property).
    pub unit: Unit,
    /// True when the property cannot be edited (`Reflect` setter is `None`, or derived).
    pub read_only: bool,
    /// True when computed from board/geometry state rather than a `Reflect` field.
    pub derived: bool,
}

fn section_rank(section: &str) -> u8 {
    match section {
        "General" => 0,
        "Geometry" => 1,
        "Layers" => 2,
        "Electrical" => 3,
        "Manufacturing" => 4,
        "Text" => 5,
        "3D Models" => 7,
        _ => 6,
    }
}

/// Presentation metadata `(title, section, order)` for a `Reflect` property.
///
/// Returns `None` if a `Reflect` property has not been given a descriptor yet, which
/// `props_describe_every_reflect_property_of_every_item_kind` catches.
fn try_presentation(kind: ItemKind, name: &str) -> Option<(&'static str, &'static str, u16)> {
    // Kind-specific overrides where the same Reflect name has a distinct meaning or section.
    match (kind, name) {
        (ItemKind::Dimension, "Unit") => return Some(("Dimension Unit", "Text", 60)),
        (ItemKind::Dimension, "Height") => return Some(("Extension Height", "Geometry", 40)),
        (ItemKind::Pad, "Clearance") => return Some(("Clearance Override", "Electrical", 20)),
        (ItemKind::Zone, "Clearance") => return Some(("Zone Clearance", "Electrical", 20)),
        _ => {}
    }

    Some(match name {
        // General
        "Name" => ("Name", "General", 10),
        "Reference" => ("Reference", "General", 10),
        "Value" => ("Value", "General", 20),
        "Number" => ("Pad Number", "General", 10),
        "Library_Id" => ("Library ID", "General", 30),
        "Library_Revision" => ("Library Revision", "General", 31),
        "Pad_Type" => ("Pad Type", "General", 20),
        "Fab_Property" => ("Fabrication Property", "General", 30),
        "Kind" => ("Kind", "General", 10),
        "Text" => ("Text", "General", 10),
        "Content" => ("Content", "General", 10),
        "Source" => ("Source", "General", 20),
        "Padstack_Mode" => ("Padstack Mode", "General", 40),
        "Priority" => ("Priority", "General", 20),
        "Locked" => ("Locked", "General", 90),
        "UUID" => ("UUID", "General", 100),

        // Geometry
        "Position" => ("Position", "Geometry", 10),
        "Start" => ("Start", "Geometry", 10),
        "End" => ("End", "Geometry", 20),
        "Anchor_A" => ("Anchor A", "Geometry", 10),
        "Anchor_B" => ("Anchor B", "Geometry", 20),
        "Anchor_C" => ("Anchor C", "Geometry", 30),
        "Orientation" => ("Orientation", "Geometry", 25),
        "Width" => ("Width", "Geometry", 30),
        "Diameter" => ("Diameter", "Geometry", 20),
        "Drill" => ("Drill", "Geometry", 30),
        "Size" => ("Size", "Geometry", 30),
        "Box_Size" => ("Text Box Size", "Geometry", 40),
        "Reflex" => ("Reflex", "Geometry", 35),
        "Line_Width" => ("Line Width", "Geometry", 30),
        "Layer_Size" => ("Per-Layer Size", "Geometry", 40),
        "Drill_Size" => ("Drill Size", "Geometry", 50),
        "Drill_Offset" => ("Drill Offset", "Geometry", 60),
        "Anti_Pad" => ("Anti-Pad Shape", "Geometry", 70),
        "Thermal_Shape" => ("Thermal Shape", "Geometry", 80),
        "Keepout_Shape" => ("Keepout Shape", "Geometry", 90),

        // Layers
        "Layer" => ("Layer", "Layers", 10),
        "Layers" => ("Layers", "Layers", 10),
        "Start_Layer" => ("Start Layer", "Layers", 10),
        "End_Layer" => ("End Layer", "Layers", 20),

        // Electrical
        "Net" => ("Net", "Electrical", 10),
        "Min_Thickness" => ("Minimum Thickness", "Electrical", 30),
        "Thermal_Gap" => ("Thermal Gap", "Electrical", 40),
        "Thermal_Bridge_Width" => ("Thermal Bridge Width", "Electrical", 50),
        "Thermal_Bridge_Angle" => ("Thermal Bridge Angle", "Electrical", 60),
        "Pad_Connection" => ("Pad Connection", "Electrical", 70),
        "Zone_Connection" => ("Zone Connection", "Electrical", 70),
        "Island_Removal" => ("Island Removal", "Electrical", 80),
        "Min_Island_Area" => ("Minimum Island Area", "Electrical", 85),
        "Filled" => ("Filled", "Electrical", 90),
        "Net_Tie_Groups" => ("Net-Tie Pad Groups", "Electrical", 80),
        "Jumper_Groups" => ("Jumper Pad Groups", "Electrical", 90),

        // Manufacturing & Component Metadata
        "Mask_Margin" => ("Solder Mask Margin", "Manufacturing", 10),
        "Mask_Front" => ("Solder Mask Front", "Manufacturing", 12),
        "Mask_Back" => ("Solder Mask Back", "Manufacturing", 14),
        "Paste_Margin" => ("Solder Paste Margin", "Manufacturing", 20),
        "Paste_Ratio" => ("Solder Paste Ratio", "Manufacturing", 30),
        "Paste_Front" => ("Solder Paste Front", "Manufacturing", 32),
        "Paste_Back" => ("Solder Paste Back", "Manufacturing", 34),
        "Drill_Tolerance" => ("Drill Tolerance", "Manufacturing", 40),
        "Drill_Symbol" => ("Drill Symbol", "Manufacturing", 50),
        "Backdrill_Top" => ("Backdrill Top", "Manufacturing", 60),
        "Backdrill_Bottom" => ("Backdrill Bottom", "Manufacturing", 65),
        "Post_Machining_Top" => ("Post-Machining Top", "Manufacturing", 70),
        "Post_Machining_Bottom" => ("Post-Machining Bottom", "Manufacturing", 75),
        "Test_Point" => ("Test Point", "Manufacturing", 80),
        "Exclude_From_BOM" => ("Exclude from BOM", "Manufacturing", 40),
        "Exclude_From_Pos_Files" => ("Exclude from Position Files", "Manufacturing", 45),
        "Tolerance" => ("Tolerance", "Manufacturing", 50),
        "Rating" => ("Rating", "Manufacturing", 55),
        "Manufacturer" => ("Manufacturer", "Manufacturing", 60),
        "Manufacturer_Part_Number" => ("Manufacturer Part Number", "Manufacturing", 65),
        "Height_Min" => ("Minimum Height", "Manufacturing", 70),
        "Height_Max" => ("Maximum Height", "Manufacturing", 75),
        "Region_Heights" => ("Region Heights", "Manufacturing", 80),

        // Text & Dimension Formatting
        "Text_Size" => ("Text Size", "Text", 10),
        "Thickness" => ("Thickness", "Text", 20),
        "Horizontal_Justify" => ("Horizontal Justify", "Text", 30),
        "Vertical_Justify" => ("Vertical Justify", "Text", 35),
        "Bold" => ("Bold", "Text", 40),
        "Italic" => ("Italic", "Text", 45),
        "Mirrored" => ("Mirrored", "Text", 50),
        "Knockout" => ("Knockout", "Text", 55),
        "Keep_Upright" => ("Keep Upright", "Text", 60),
        "Precision" => ("Precision", "Text", 65),
        "Prefix" => ("Prefix", "Text", 70),
        "Suffix" => ("Suffix", "Text", 75),

        // Wire Bond
        "Die_Pad" => ("Die Pad", "Geometry", 10),
        "Finger_Pad" => ("Finger Pad", "Geometry", 20),
        "Material" => ("Material", "Manufacturing", 25),
        "Loop_Profile" => ("Loop Profile", "Geometry", 40),
        "Loop_Kind" => ("Loop Kind", "Geometry", 45),
        "Loop_Height" => ("Loop Height", "Geometry", 50),
        "Loop_Points" => ("Loop Points", "Geometry", 55),

        _ => return None,
    })
}

fn derived_descriptors(kind: ItemKind) -> &'static [PropertyDesc] {
    const fn d(
        name: &'static str,
        title: &'static str,
        section: &'static str,
        order: u16,
        ty: ValueType,
        unit: Unit,
    ) -> PropertyDesc {
        PropertyDesc {
            name,
            title,
            section,
            order,
            ty,
            unit,
            read_only: true,
            derived: true,
        }
    }

    const TRACK: [PropertyDesc; 3] = [
        d("Length", "Length", "Geometry", 35, ValueType::Length, Unit::Length),
        d("NetClass", "Net Class", "Electrical", 15, ValueType::Str, Unit::None),
        d("Resolved_Clearance", "Resolved Clearance", "Electrical", 25, ValueType::Length, Unit::Length),
    ];
    const ZONE: [PropertyDesc; 3] = [
        // `ticad_model::reflect::Unit` has no area variant; `Area` is returned in mm².
        d("Area", "Area (mm²)", "Geometry", 35, ValueType::Float, Unit::None),
        d("NetClass", "Net Class", "Electrical", 15, ValueType::Str, Unit::None),
        d("Resolved_Clearance", "Resolved Clearance", "Electrical", 25, ValueType::Length, Unit::Length),
    ];
    const NET_AND_CLEARANCE: [PropertyDesc; 2] = [
        d("NetClass", "Net Class", "Electrical", 15, ValueType::Str, Unit::None),
        d("Resolved_Clearance", "Resolved Clearance", "Electrical", 25, ValueType::Length, Unit::Length),
    ];

    match kind {
        ItemKind::Track => &TRACK,
        ItemKind::Zone => &ZONE,
        ItemKind::Via | ItemKind::Pad | ItemKind::Graphic => &NET_AND_CLEARANCE,
        _ => &[],
    }
}

/// True when `name` has explicit presentation metadata (or is a derived property) for `kind`.
pub fn has_explicit_descriptor(kind: ItemKind, name: &str) -> bool {
    try_presentation(kind, name).is_some() || derived_descriptors(kind).iter().any(|d| d.name == name)
        || (name == mech_owner::PROPERTY && mech_owner::can_be_owned(kind))
        || (kind == ItemKind::Footprint && model_pose::PROPERTIES.contains(&name))
}

/// All property descriptors for `kind`, built from stage 1's `object::kind_props` table
/// plus derived read-only properties, in deterministic section and order sequence.
pub fn descriptors(kind: ItemKind) -> Vec<PropertyDesc> {
    let mut out: Vec<PropertyDesc> = Vec::new();
    for p in object::kind_props(kind) {
        // `kind_props` prepends `UUID`, and most `Reflect` tables also include `UUID`.
        if out.iter().any(|d| d.name == p.name) {
            continue;
        }
        let (title, section, order) = try_presentation(kind, p.name).unwrap_or((p.name, "General", 999));
        out.push(PropertyDesc {
            name: p.name,
            title,
            section,
            order,
            ty: p.ty,
            unit: p.unit,
            read_only: !p.writable,
            derived: false,
        });
    }
    out.extend_from_slice(derived_descriptors(kind));
    // Editable and read by `object.get` like a `Reflect` field, but held by the board (REQ_LIB_151).
    if mech_owner::can_be_owned(kind) {
        out.push(PropertyDesc {
            name: mech_owner::PROPERTY,
            title: "Mechanically Owned",
            // Its own section, sorted last, so that it moves no other row of the panel.
            section: "Mechanical",
            order: 10,
            ty: ValueType::Bool,
            unit: Unit::None,
            read_only: false,
            derived: false,
        });
    }
    // Held by the board too, one entry per 3D model of the footprint (REQ_LIB_115).
    if kind == ItemKind::Footprint {
        const TITLES: [&str; 5] = ["Model Offsets (mm)", "Model Rotations (deg)", "Model Scales", "Model Opacities", "Models Visible"];
        for ((name, title), order) in model_pose::PROPERTIES.into_iter().zip(TITLES).zip([10, 20, 30, 40, 50]) {
            out.push(PropertyDesc {
                name,
                title,
                // Sorted after every other section, so that it moves no other row of the panel.
                section: "3D Models",
                order,
                ty: ValueType::Str,
                unit: Unit::None,
                read_only: false,
                derived: false,
            });
        }
    }
    out.sort_by_key(|d| (section_rank(d.section), d.order, d.name));
    out
}

/// Look up one property descriptor of `kind` by `Reflect` (or derived) name.
pub fn descriptor(kind: ItemKind, name: &str) -> Option<PropertyDesc> {
    descriptors(kind).into_iter().find(|d| d.name == name)
}

fn missing_item(id: ItemId) -> ValueError {
    ValueError::Invalid {
        property: "item",
        got: format!("{:?}({},{})", id.kind, id.index, id.sub),
    }
}

pub(crate) fn track_length(t: &Track) -> Nm {
    match t.geom {
        TrackGeom::Segment { a, b } => ((b.x - a.x) as f64).hypot((b.y - a.y) as f64).round() as Nm,
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
            Some(arc) => (arc.r * arc.sweep.abs()).round() as Nm,
            None => ((end.x - start.x) as f64).hypot((end.y - start.y) as f64).round() as Nm,
        },
    }
}

fn ring_area_nm2(pts: &[Point]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    sum.abs() * 0.5
}

fn zone_area_mm2(z: &Zone) -> f64 {
    if let Some((outer, holes)) = z.outline.split_first() {
        let hole_sum: f64 = holes.iter().map(|h| ring_area_nm2(h)).sum();
        return ((ring_area_nm2(outer) - hole_sum).max(0.0)) / 1e12;
    }
    z.fills.iter().map(|(_, pts)| ring_area_nm2(pts)).sum::<f64>() / 1e12
}

fn net_class_name(b: &Board, net: NetId) -> String {
    b.netclass_for(net).map_or_else(|| "Default".to_owned(), |c| c.name.clone())
}

/// Resolve `Resolved_Clearance` for one item through [`ticad_rules::Resolver::clearance_bound`].
///
/// Policy: for a single item without a second-item counterpart, `clearance_bound` gives the
/// upper-bound clearance required by board minimums, net class, pad/zone overrides, the
/// object-pair table, and matching custom/area rules.
fn resolved_clearance(b: &Board, id: ItemId) -> Option<Nm> {
    let i = id.index as usize;
    let (item, net, prims): (ItemRef, NetId, Vec<Prim>) = match id.kind {
        ItemKind::Track => {
            let t = b.tracks.nth(i)?;
            (ItemRef::Track(id.index), t.net, track_prims(t))
        }
        ItemKind::Via => {
            let v = b.vias.nth(i)?;
            (ItemRef::Via(id.index), v.net, vec![Prim::cap(v.pos, v.pos, v.size / 2)])
        }
        ItemKind::Pad => {
            let fp = b.footprints.nth(i)?;
            let p = fp.pads.get(id.sub as usize)?;
            (ItemRef::Pad { fp: id.index, pad: id.sub }, p.net, pad_prims(p))
        }
        ItemKind::Zone => {
            let z = b.zones.nth(i)?;
            let prims = z
                .outline
                .first()
                .map(|pts| vec![Prim::Poly { pts: pts.iter().map(|p| (*p).into()).collect() }])
                .unwrap_or_default();
            (ItemRef::ZoneFill { zone: id.index, fill: 0 }, z.net, prims)
        }
        ItemKind::Graphic => {
            let g = b.graphics.nth(i)?;
            (ItemRef::Graphic(id.index), g.net, graphic_prims(g))
        }
        _ => return None,
    };
    let subject = Subject { item, net, prims: &prims };
    Some(Resolver::new(b).clearance_bound(b, subject))
}

/// Read one property of an item from `snapshot`, delegating stage 1 properties to
/// `object::prop_value` and computing derived read-only properties in bounded time.
pub fn get(snapshot: &Snapshot, id: ItemId, name: &str) -> Result<Value, ValueError> {
    let b = &snapshot.board;
    let i = id.index as usize;
    match (id.kind, name) {
        (ItemKind::Track, "Length") => {
            let item = b.tracks.nth(i).ok_or_else(|| missing_item(id))?;
            return Ok(Value::Length(track_length(item)));
        }
        (ItemKind::Zone, "Area") => {
            let item = b.zones.nth(i).ok_or_else(|| missing_item(id))?;
            return Ok(Value::Float(zone_area_mm2(item)));
        }
        (ItemKind::Track | ItemKind::Via | ItemKind::Pad | ItemKind::Zone | ItemKind::Graphic, "NetClass") => {
            let net = match id.kind {
                ItemKind::Track => b.tracks.nth(i).ok_or_else(|| missing_item(id))?.net,
                ItemKind::Via => b.vias.nth(i).ok_or_else(|| missing_item(id))?.net,
                ItemKind::Pad => b.footprints.nth(i).and_then(|fp| fp.pads.get(id.sub as usize)).ok_or_else(|| missing_item(id))?.net,
                ItemKind::Zone => b.zones.nth(i).ok_or_else(|| missing_item(id))?.net,
                ItemKind::Graphic => b.graphics.nth(i).ok_or_else(|| missing_item(id))?.net,
                _ => unreachable!(),
            };
            return Ok(Value::Str(net_class_name(b, net)));
        }
        (ItemKind::Track | ItemKind::Via | ItemKind::Pad | ItemKind::Zone | ItemKind::Graphic, "Resolved_Clearance") => {
            let clr = resolved_clearance(b, id).ok_or_else(|| missing_item(id))?;
            return Ok(Value::Length(clr));
        }
        _ => {}
    }
    let item = b.item(id).ok_or_else(|| missing_item(id))?;
    object::prop_value(b, &item, name).map_err(|_| ValueError::UnknownProperty(name.to_owned()))
}

/// Format a [`Value`] for display, delegating to `object::show`.
pub fn format_value(board: &Board, value: &Value) -> String {
    object::show(board, value)
}
