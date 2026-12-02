//! Presentation descriptors for the property table over stage 1 `Reflect` (T2.012, ARCH_EDIT_004).
//!
//! Stage 1 (`ticad_model::reflect::Reflect`) owns every item kind's property names, types, units,
//! getters and setters. This module adds only presentation metadata (translatable title, section,
//! display order) and a small set of read-only derived properties (`Length`, `Area`, `NetClass`,
//! `Resolved_Clearance`). Editing goes through `object.set` (or part B's `edit.set`).

use ticad_core::Snapshot;
use ticad_geom::prim::ArcC;
use ticad_model::annot::{Barcode, Dimension, Leader, Table, TextItem};
use ticad_model::area::Area;
use ticad_model::board::{Board, Footprint, Graphic, NetId, Pad, Track, TrackGeom, Via, Zone};
use ticad_model::fab::FabNote;
use ticad_model::group::Group;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::Padstack;
use ticad_model::reflect::{back_drill_name, Reflect, Unit, Value, ValueError, ValueType};
use ticad_model::region::BoardRegion;
use ticad_model::stack::Stackup;
use ticad_model::units::{Nm, Point};
use ticad_model::variant::Variant;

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
        d("Area", "Area", "Geometry", 35, ValueType::Float, Unit::None),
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

fn build_reflect_descriptors<T: Reflect>() -> Vec<PropertyDesc> {
    T::properties()
        .iter()
        .map(|p| {
            let (title, section, order) = try_presentation(T::KIND, p.name).unwrap_or((p.name, "General", 999));
            PropertyDesc {
                name: p.name,
                title,
                section,
                order,
                ty: p.ty,
                unit: p.unit,
                read_only: p.set.is_none(),
                derived: false,
            }
        })
        .collect()
}

/// True when `name` has explicit presentation metadata (or is a derived property) for `kind`.
pub fn has_explicit_descriptor(kind: ItemKind, name: &str) -> bool {
    try_presentation(kind, name).is_some() || derived_descriptors(kind).iter().any(|d| d.name == name)
}

/// All property descriptors for `kind`, in deterministic section and order sequence.
pub fn descriptors(kind: ItemKind) -> Vec<PropertyDesc> {
    let mut out = match kind {
        ItemKind::Track => build_reflect_descriptors::<Track>(),
        ItemKind::Via => build_reflect_descriptors::<Via>(),
        ItemKind::Pad => build_reflect_descriptors::<Pad>(),
        ItemKind::Footprint => build_reflect_descriptors::<Footprint>(),
        ItemKind::Zone => build_reflect_descriptors::<Zone>(),
        ItemKind::Graphic => build_reflect_descriptors::<Graphic>(),
        ItemKind::Stackup => build_reflect_descriptors::<Stackup>(),
        ItemKind::Padstack => build_reflect_descriptors::<Padstack>(),
        ItemKind::PadShape => build_reflect_descriptors::<PadShapeDef>(),
        ItemKind::Area => build_reflect_descriptors::<Area>(),
        ItemKind::Variant => build_reflect_descriptors::<Variant>(),
        ItemKind::Group => build_reflect_descriptors::<Group>(),
        ItemKind::FabNote => build_reflect_descriptors::<FabNote>(),
        ItemKind::Region => build_reflect_descriptors::<BoardRegion>(),
        ItemKind::Text => build_reflect_descriptors::<TextItem>(),
        ItemKind::Dimension => build_reflect_descriptors::<Dimension>(),
        ItemKind::Table => build_reflect_descriptors::<Table>(),
        ItemKind::Barcode => build_reflect_descriptors::<Barcode>(),
        ItemKind::Leader => build_reflect_descriptors::<Leader>(),
    };
    out.extend_from_slice(derived_descriptors(kind));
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

fn track_length(t: &Track) -> Nm {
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

fn base_net_clearance(b: &Board, net: NetId) -> Nm {
    b.net_clearance(net).max(b.rules.min_clearance)
}

/// Read one property of an item from `snapshot`, delegating `Reflect` properties to stage 1
/// and computing derived read-only properties in bounded time.
pub fn get(snapshot: &Snapshot, id: ItemId, name: &str) -> Result<Value, ValueError> {
    let b = &snapshot.board;
    let i = id.index as usize;
    match id.kind {
        ItemKind::Track => {
            let item = b.tracks.nth(i).ok_or_else(|| missing_item(id))?;
            match name {
                "Length" => Ok(Value::Length(track_length(item))),
                "NetClass" => Ok(Value::Str(net_class_name(b, item.net))),
                "Resolved_Clearance" => Ok(Value::Length(base_net_clearance(b, item.net))),
                _ => item.get(name),
            }
        }
        ItemKind::Via => {
            let item = b.vias.nth(i).ok_or_else(|| missing_item(id))?;
            match name {
                "NetClass" => Ok(Value::Str(net_class_name(b, item.net))),
                "Resolved_Clearance" => Ok(Value::Length(base_net_clearance(b, item.net))),
                _ => item.get(name),
            }
        }
        ItemKind::Pad => {
            let fp = b.footprints.nth(i).ok_or_else(|| missing_item(id))?;
            let item = fp.pads.get(id.sub as usize).ok_or_else(|| missing_item(id))?;
            match name {
                "NetClass" => Ok(Value::Str(net_class_name(b, item.net))),
                "Resolved_Clearance" => {
                    let clr = item.effective(fp).clearance.unwrap_or_else(|| base_net_clearance(b, item.net));
                    Ok(Value::Length(clr))
                }
                _ => item.get(name),
            }
        }
        ItemKind::Footprint => b.footprints.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Zone => {
            let item = b.zones.nth(i).ok_or_else(|| missing_item(id))?;
            match name {
                "Area" => Ok(Value::Float(zone_area_mm2(item))),
                "NetClass" => Ok(Value::Str(net_class_name(b, item.net))),
                "Resolved_Clearance" => Ok(Value::Length(item.clearance.max(base_net_clearance(b, item.net)))),
                _ => item.get(name),
            }
        }
        ItemKind::Graphic => {
            let item = b.graphics.nth(i).ok_or_else(|| missing_item(id))?;
            match name {
                "NetClass" => Ok(Value::Str(net_class_name(b, item.net))),
                "Resolved_Clearance" => Ok(Value::Length(base_net_clearance(b, item.net))),
                _ => item.get(name),
            }
        }
        ItemKind::Stackup => b.stackups.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Padstack => b.padstacks.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::PadShape => b.pad_shapes.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Area => b.areas.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Variant => b.variants.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Group => b.groups.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::FabNote => b.fab_notes.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Region => b.regions.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Text => b.texts.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Dimension => {
            let item = b.dimensions.nth(i).ok_or_else(|| missing_item(id))?;
            if name == "UUID" {
                Ok(Value::Str(item.uuid.clone()))
            } else {
                item.get(name)
            }
        }
        ItemKind::Table => b.tables.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Barcode => b.barcodes.nth(i).ok_or_else(|| missing_item(id))?.get(name),
        ItemKind::Leader => b.leaders.nth(i).ok_or_else(|| missing_item(id))?.get(name),
    }
}

/// Format a [`Value`] for display, matching `object.get` output.
pub fn format_value(board: &Board, name: &str, value: &Value) -> String {
    let mm = ticad_engine::mm;
    match value {
        Value::Bool(x) => x.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(f) => f.to_string(),
        Value::Str(s) if matches!(name, "Backdrill_Top" | "Backdrill_Bottom") => {
            back_drill_name(s, |uid| board.stack.layer_by_uid(uid).map(|l| l.name.clone()))
        }
        Value::Str(s) => s.clone(),
        Value::Length(n) => mm(*n),
        Value::OptLength(o) => o.map_or_else(|| "-".to_owned(), mm),
        Value::Angle(a) => a.to_string(),
        Value::OptAngle(o) => o.map_or_else(|| "-".to_owned(), |a| a.to_string()),
        Value::OptFloat(o) => o.map_or_else(|| "-".to_owned(), |f| f.to_string()),
        Value::Point(p) => format!("{} {}", mm(p.x), mm(p.y)),
        Value::Size(x, y) => format!("{} {}", mm(*x), mm(*y)),
        Value::Net(id) => board.nets.get(id.0 as usize).cloned().unwrap_or_default(),
        Value::Layer(l) => l.name(),
        Value::Layers(s) => s.iter().map(|l| l.name()).collect::<Vec<_>>().join(","),
    }
}

