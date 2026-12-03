//! Component text positioning, visibility, reset to library defaults, and assembly
//! designators on fabrication layers (T2.443, REQ_BRD_114..REQ_BRD_117).

use crate::transform::MoveTarget;
use crate::EngineError;
use ticad_core::ops::norm_angle;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::board::{Graphic, GraphicGeom, NetId};
use ticad_model::footprint::{Field, FieldStyle, Footprint};
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point, Rect};

const LIB_REF_RECORD: &str = "ticad_lib:Reference";
const LIB_VAL_RECORD: &str = "ticad_lib:Value";

/// Which fixed text field of a component to edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldKind {
    Reference,
    Value,
}

impl TextFieldKind {
    /// Parse `"reference"` / `"ref"` or `"value"` / `"val"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ref" | "reference" => Ok(Self::Reference),
            "val" | "value" => Ok(Self::Value),
            other => Err(EngineError(format!(
                "text field must be 'reference' or 'value', not '{other}'"
            ))),
        }
    }

    /// The `Field::name` on [`Footprint`].
    pub fn field_name(self) -> &'static str {
        match self {
            Self::Reference => "Reference",
            Self::Value => "Value",
        }
    }

    /// Lowercase label for command replies.
    pub fn label(self) -> &'static str {
        match self {
            Self::Reference => "reference",
            Self::Value => "value",
        }
    }

    fn lib_record_name(self) -> &'static str {
        match self {
            Self::Reference => LIB_REF_RECORD,
            Self::Value => LIB_VAL_RECORD,
        }
    }

    fn var_placeholder(self) -> &'static str {
        match self {
            Self::Reference => "${REFERENCE}",
            Self::Value => "${VALUE}",
        }
    }
}

/// Target for visibility or reset commands: one field or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldTarget {
    One(TextFieldKind),
    Both,
}

impl TextFieldTarget {
    /// Parse `"reference"`, `"value"`, or `"both"` / `"all"` (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "both" | "all" => Ok(Self::Both),
            other => Ok(Self::One(TextFieldKind::parse(other)?)),
        }
    }

    fn kinds(self) -> &'static [TextFieldKind] {
        match self {
            Self::One(TextFieldKind::Reference) => &[TextFieldKind::Reference],
            Self::One(TextFieldKind::Value) => &[TextFieldKind::Value],
            Self::Both => &[TextFieldKind::Reference, TextFieldKind::Value],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::One(k) => k.label(),
            Self::Both => "reference and value",
        }
    }
}

/// New font size (and optional stroke thickness) for `text.resize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextResize {
    pub size: (Nm, Nm),
    pub thickness: Option<Nm>,
}

fn find_footprint<'a>(snap: &'a Snapshot, key: &str) -> Result<&'a Footprint, EngineError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(EngineError("component reference or UUID is required".into()));
    }
    snap.board
        .footprints
        .iter()
        .find(|f| f.reference == key || f.uuid == key)
        .ok_or_else(|| EngineError(format!("no component '{key}'")))
}

fn field_board_pos(fp: &Footprint, field: &Field) -> Point {
    fp.pos + field.position.rotated(fp.angle)
}

fn ensure_fixed_field(fp: &mut Footprint, kind: TextFieldKind) -> usize {
    if let Some(i) = fp.fields.iter().position(|f| f.name == kind.field_name()) {
        return i;
    }
    let (text, layer, dy) = match kind {
        TextFieldKind::Reference => (
            fp.reference.clone(),
            if fp.layer == LayerId::B_CU {
                LayerId::B_SILKS
            } else {
                LayerId::F_SILKS
            },
            -1_500_000,
        ),
        TextFieldKind::Value => (
            fp.value.clone(),
            if fp.layer == LayerId::B_CU {
                LayerId::B_FAB
            } else {
                LayerId::F_FAB
            },
            1_500_000,
        ),
    };
    fp.fields.push(Field {
        name: kind.field_name().into(),
        text,
        layer,
        position: Point::new(0, dy),
        size: (1_000_000, 1_000_000),
        style: FieldStyle {
            angle: fp.angle,
            ..FieldStyle::default()
        },
        visible: true,
    });
    fp.fields.len() - 1
}

/// Snapshot the original library positions/sizes/visibility of `Reference` and `Value` into
/// hidden `ticad_lib:*` record fields if not already recorded.
pub fn record_lib_defaults(fp: &mut Footprint) {
    for kind in [TextFieldKind::Reference, TextFieldKind::Value] {
        let rec_name = kind.lib_record_name();
        if fp.fields.iter().any(|f| f.name == rec_name) {
            continue;
        }
        let idx = ensure_fixed_field(fp, kind);
        let orig = fp.fields[idx].clone();
        fp.fields.push(Field {
            name: rec_name.into(),
            text: if orig.visible { "show" } else { "hide" }.into(),
            layer: orig.layer,
            position: orig.position,
            size: orig.size,
            style: orig.style,
            visible: false,
        });
    }
}

fn matches_field_graphic(fp_text: &str, field: &Field, kind: TextFieldKind, g: &Graphic) -> bool {
    if g.layer != field.layer {
        return false;
    }
    let GraphicGeom::Text { item, .. } = &g.geom else {
        return false;
    };
    item.text == fp_text || item.text == field.text || item.text == kind.var_placeholder()
}

fn graphic_from_field(fp: &Footprint, field: &Field, kind: TextFieldKind) -> Graphic {
    let text = match kind {
        TextFieldKind::Reference => fp.reference.clone(),
        TextFieldKind::Value => fp.value.clone(),
    };
    let item = TextItem {
        uuid: new_uuid(),
        text,
        at: field_board_pos(fp, field),
        angle: field.style.angle,
        layer: field.layer,
        size: field.size,
        thickness: field.style.thickness,
        h: HAlign::Center,
        v: VAlign::Center,
        style: TextStyle {
            bold: field.style.bold,
            italic: field.style.italic,
            mirrored: field.style.mirror,
            ..TextStyle::default()
        },
        ..TextItem::default()
    };
    Graphic {
        geom: GraphicGeom::Text { item, face: None },
        layer: field.layer,
        width: field.style.thickness,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    }
}

fn sync_field_graphic(fp: &mut Footprint, kind: TextFieldKind) {
    let Some(field) = fp.field(kind.field_name()).cloned() else {
        return;
    };
    let pos = field_board_pos(fp, &field);
    let fp_text = match kind {
        TextFieldKind::Reference => fp.reference.clone(),
        TextFieldKind::Value => fp.value.clone(),
    };
    if !field.visible {
        fp.graphics
            .retain(|g| !matches_field_graphic(&fp_text, &field, kind, g));
        return;
    }
    if let Some(g) = fp
        .graphics
        .iter_mut()
        .find(|g| matches_field_graphic(&fp_text, &field, kind, g))
    {
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.at = pos;
            item.angle = field.style.angle;
            item.size = field.size;
            item.thickness = field.style.thickness;
            item.layer = field.layer;
        }
        g.layer = field.layer;
    } else if !field.text.is_empty() {
        let g = graphic_from_field(fp, &field, kind);
        if kind == TextFieldKind::Reference {
            let pos = fp
                .graphics
                .iter()
                .position(|x| matches!(x.geom, GraphicGeom::Text { .. }))
                .unwrap_or(fp.graphics.len());
            fp.graphics.insert(pos, g);
        } else {
            fp.graphics.push(g);
        }
    }
}

/// Move a component's reference or value text independently of the component.
pub fn move_component_text(
    snap: &Snapshot,
    component: &str,
    kind: TextFieldKind,
    target: MoveTarget,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    record_lib_defaults(&mut fp);
    let idx = ensure_fixed_field(&mut fp, kind);
    let cur_board = field_board_pos(&fp, &fp.fields[idx]);
    let new_board = match target {
        MoveTarget::Absolute(p) => p,
        MoveTarget::Relative(d) => cur_board + d,
    };
    fp.fields[idx].position = (new_board - fp.pos).rotated(-fp.angle);
    sync_field_graphic(&mut fp, kind);
    let msg = format!(
        "{}: {} text moved to ({:.3}, {:.3}) mm",
        fp.reference,
        kind.label(),
        new_board.x as f64 / 1e6,
        new_board.y as f64 / 1e6
    );
    Ok((vec![Op::Replace(Item::Footprint(fp))], msg))
}

/// Rotate a component's reference or value text independently of the component.
pub fn rotate_component_text(
    snap: &Snapshot,
    component: &str,
    kind: TextFieldKind,
    angle_deg: f64,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    record_lib_defaults(&mut fp);
    let idx = ensure_fixed_field(&mut fp, kind);
    let angle = norm_angle(angle_deg);
    fp.fields[idx].style.angle = angle;
    sync_field_graphic(&mut fp, kind);
    let msg = format!("{}: {} text rotated to {angle}°", fp.reference, kind.label());
    Ok((vec![Op::Replace(Item::Footprint(fp))], msg))
}

/// Resize a component's reference or value text independently of the component.
pub fn resize_component_text(
    snap: &Snapshot,
    component: &str,
    kind: TextFieldKind,
    resize: TextResize,
) -> Result<(Vec<Op>, String), EngineError> {
    if resize.size.0 <= 0 || resize.size.1 <= 0 {
        return Err(EngineError("text size must be positive".into()));
    }
    if let Some(t) = resize.thickness
        && t <= 0
    {
        return Err(EngineError("text thickness must be positive".into()));
    }
    let mut fp = find_footprint(snap, component)?.clone();
    record_lib_defaults(&mut fp);
    let idx = ensure_fixed_field(&mut fp, kind);
    fp.fields[idx].size = resize.size;
    if let Some(t) = resize.thickness {
        fp.fields[idx].style.thickness = t;
    }
    sync_field_graphic(&mut fp, kind);
    let msg = format!(
        "{}: {} text resized to {:.3}x{:.3} mm",
        fp.reference,
        kind.label(),
        resize.size.0 as f64 / 1e6,
        resize.size.1 as f64 / 1e6
    );
    Ok((vec![Op::Replace(Item::Footprint(fp))], msg))
}

/// Show or hide a component's reference and/or value text independently of the component.
pub fn set_component_text_visibility(
    snap: &Snapshot,
    component: &str,
    target: TextFieldTarget,
    visible: bool,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    record_lib_defaults(&mut fp);
    for &kind in target.kinds() {
        let idx = ensure_fixed_field(&mut fp, kind);
        fp.fields[idx].visible = visible;
        sync_field_graphic(&mut fp, kind);
    }
    let verb = if visible { "shown" } else { "hidden" };
    let msg = format!("{}: {} {verb}", fp.reference, target.label());
    Ok((vec![Op::Replace(Item::Footprint(fp))], msg))
}

/// Reset a component's reference and/or value text to its stored library position, rotation,
/// size, and visibility without needing any library file.
pub fn reset_component_text(
    snap: &Snapshot,
    component: &str,
    target: TextFieldTarget,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    let mut changed = false;
    for &kind in target.kinds() {
        let Some(rec) = fp.fields.iter().find(|f| f.name == kind.lib_record_name()).cloned() else {
            continue;
        };
        let idx = ensure_fixed_field(&mut fp, kind);
        fp.fields[idx].layer = rec.layer;
        fp.fields[idx].position = rec.position;
        fp.fields[idx].size = rec.size;
        fp.fields[idx].style = rec.style;
        fp.fields[idx].visible = rec.text != "hide";
        sync_field_graphic(&mut fp, kind);
        changed = true;
    }
    let msg = if changed {
        format!("{}: {} reset to library position", fp.reference, target.label())
    } else {
        format!("{}: {} already at library position", fp.reference, target.label())
    };
    let ops = if changed {
        vec![Op::Replace(Item::Footprint(fp))]
    } else {
        Vec::new()
    };
    Ok((ops, msg))
}

/// Fabrication layer for a footprint's assembly designator (`F.Fab` or `B.Fab`).
pub fn fab_layer_for(fp: &Footprint) -> LayerId {
    if fp.layer == LayerId::B_CU {
        LayerId::B_FAB
    } else {
        LayerId::F_FAB
    }
}

/// Compute `(height, width, thickness)` in nm for an assembly designator sized to fit within
/// the footprint's courtyard or pad bounding box.
pub fn assembly_designator_size(fp: &Footprint) -> (Nm, Nm, Nm) {
    let mut bounds = crate::courtyard(fp);
    if bounds.is_empty() {
        bounds = fp
            .pads
            .iter()
            .fold(Rect::EMPTY, |r, p| r.union(&ticad_model::geom::pad_bbox(p)));
    }
    let (box_w, box_h) = if bounds.is_empty() {
        (2_000_000, 1_000_000)
    } else {
        (bounds.width().max(500_000), bounds.height().max(500_000))
    };

    let text = if fp.reference.is_empty() {
        "REF"
    } else {
        fp.reference.as_str()
    };
    let unit = TextItem {
        text: text.to_owned(),
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        ..Default::default()
    };
    let pts: Vec<Point> = unit
        .layout(Point::ZERO, 0.0)
        .strokes
        .into_iter()
        .flatten()
        .collect();
    let (unit_w, unit_h) = if pts.is_empty() {
        (1_000_000, 1_000_000)
    } else {
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        ((x1 - x0).max(1), (y1 - y0).max(1))
    };

    let scale_w = (box_w as f64 * 0.8) / unit_w as f64;
    let scale_h = (box_h as f64 * 0.8) / unit_h as f64;
    let size = (1_000_000.0 * scale_w.min(scale_h)).round() as Nm;
    let size = size.clamp(250_000, 1_500_000);
    let thickness = (size * 15 / 100).max(50_000);
    (size, size, thickness)
}

/// Find the assembly designator graphic on `F.Fab` or `B.Fab`, if present.
pub fn find_assembly_designator(fp: &Footprint) -> Option<(usize, &Graphic)> {
    fp.graphics.iter().enumerate().find(|(_, g)| {
        matches!(g.layer, LayerId::F_FAB | LayerId::B_FAB)
            && matches!(
                &g.geom,
                GraphicGeom::Text { item, .. }
                    if item.text == "${REFERENCE}" || (!fp.reference.is_empty() && item.text == fp.reference)
            )
    })
}

/// Ensure `fp` has a separate assembly designator on its fabrication layer (`F.Fab`/`B.Fab`),
/// placed at the component centre (`fp.pos`) and sized to fit. Returns `true` if modified.
pub fn ensure_assembly_designator(fp: &mut Footprint) -> bool {
    let layer = fab_layer_for(fp);
    let (h, w, thickness) = assembly_designator_size(fp);
    if let Some((idx, _)) = find_assembly_designator(fp) {
        let g = &mut fp.graphics[idx];
        let mut changed = g.layer != layer;
        g.layer = layer;
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && (item.at != fp.pos
                || item.size != (h, w)
                || item.thickness != thickness
                || item.layer != layer
                || item.h != HAlign::Center
                || item.v != VAlign::Center)
        {
            item.at = fp.pos;
            item.size = (h, w);
            item.thickness = thickness;
            item.layer = layer;
            item.h = HAlign::Center;
            item.v = VAlign::Center;
            changed = true;
        }
        return changed;
    }

    let item = TextItem {
        uuid: new_uuid(),
        text: "${REFERENCE}".into(),
        at: fp.pos,
        angle: fp.angle,
        layer,
        size: (h, w),
        thickness,
        h: HAlign::Center,
        v: VAlign::Center,
        ..TextItem::default()
    };
    fp.graphics.push(Graphic {
        geom: GraphicGeom::Text { item, face: None },
        layer,
        width: thickness,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    });
    true
}

/// Ensure assembly designators exist and are centred/sized on one component or all components.
pub fn ensure_assembly_designators(
    snap: &Snapshot,
    component: Option<&str>,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut ops = Vec::new();
    match component {
        Some(key) => {
            let mut fp = find_footprint(snap, key)?.clone();
            if ensure_assembly_designator(&mut fp) {
                ops.push(Op::Replace(Item::Footprint(fp)));
            }
        }
        None => {
            for fp in &snap.board.footprints {
                let mut fp = fp.clone();
                if ensure_assembly_designator(&mut fp) {
                    ops.push(Op::Replace(Item::Footprint(fp)));
                }
            }
        }
    }
    let count = ops.len();
    Ok((ops, format!("assembly designators updated on {count} component(s)")))
}
