//! Component text positioning, visibility, reset to library defaults, and assembly
//! designators on fabrication layers (T2.443, REQ_BRD_114..REQ_BRD_117).

use crate::transform::MoveTarget;
use crate::EngineError;
use std::collections::BTreeMap;
use ticad_core::ops::{norm_angle, BoardPart};
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::board::{Graphic, GraphicGeom, NetId};
use ticad_model::footprint::{Field, Footprint, LibTextDefaults, LibTextPose};
use ticad_model::item::Item;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point, Rect};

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

fn require_fixed_field(fp: &Footprint, kind: TextFieldKind) -> Result<usize, EngineError> {
    fp.fields
        .iter()
        .position(|f| f.name == kind.field_name())
        .ok_or_else(|| {
            EngineError(format!(
                "{}: {} is a legacy fp_text without a property node; cannot edit",
                fp.reference,
                kind.label()
            ))
        })
}

/// Snapshot the original library positions/sizes/visibility of `Reference` and `Value` into
/// `lib_texts` (persisted as `ticad:lib_texts`) if not already recorded. Returns `true` if modified.
pub fn record_lib_defaults_in_map(
    lib_texts: &mut BTreeMap<String, LibTextDefaults>,
    fp: &Footprint,
) -> bool {
    if fp.uuid.is_empty() {
        return false;
    }
    let ref_field = fp.field("Reference");
    let val_field = fp.field("Value");
    if ref_field.is_none() && val_field.is_none() {
        return false;
    }
    let entry = lib_texts.entry(fp.uuid.clone()).or_default();
    let mut changed = false;
    if entry.reference.is_none()
        && let Some(f) = ref_field
    {
        entry.reference = Some(LibTextPose::from_field(f));
        changed = true;
    }
    if entry.value.is_none()
        && let Some(f) = val_field
    {
        entry.value = Some(LibTextPose::from_field(f));
        changed = true;
    }
    changed
}

fn justify_aligns(justify: &str) -> (HAlign, VAlign) {
    let mut h = HAlign::Center;
    let mut v = VAlign::Center;
    for word in justify.split_whitespace() {
        match word {
            "left" => h = HAlign::Left,
            "right" => h = HAlign::Right,
            "top" => v = VAlign::Top,
            "bottom" => v = VAlign::Bottom,
            _ => {}
        }
    }
    (h, v)
}

fn matches_field_graphic(
    fp_text: &str,
    field: &Field,
    kind: TextFieldKind,
    old_layer: LayerId,
    g: &Graphic,
) -> bool {
    if g.layer != field.layer && g.layer != old_layer {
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
    let (h, v) = justify_aligns(&field.style.justify);
    let item = TextItem {
        uuid: new_uuid(),
        text,
        at: field_board_pos(fp, field),
        angle: field.style.angle,
        layer: field.layer,
        size: field.size,
        thickness: field.style.thickness,
        h,
        v,
        style: TextStyle {
            bold: field.style.bold,
            italic: field.style.italic,
            mirrored: field.style.mirror,
            // Footprint text is kept upright unless the file says `(unlocked yes)`, which a
            // field does not record: draw it as the file reader does, so that the board is the
            // same before and after a save.
            keep_upright: true,
            ..TextStyle::default()
        },
        font: field.style.face.clone(),
        ..TextItem::default()
    };
    Graphic {
        geom: GraphicGeom::Text { item, face: field.style.face.clone() },
        layer: field.layer,
        width: 0,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    }
}

pub(crate) fn sync_field_graphic(fp: &mut Footprint, kind: TextFieldKind, old_layer: LayerId) {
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
            .retain(|g| !matches_field_graphic(&fp_text, &field, kind, old_layer, g));
        return;
    }
    if let Some(g) = fp
        .graphics
        .iter_mut()
        .find(|g| matches_field_graphic(&fp_text, &field, kind, old_layer, g))
    {
        let (h, v) = justify_aligns(&field.style.justify);
        if let GraphicGeom::Text { item, face } = &mut g.geom {
            item.at = pos;
            item.angle = field.style.angle;
            item.size = field.size;
            item.thickness = field.style.thickness;
            item.layer = field.layer;
            item.h = h;
            item.v = v;
            item.style.bold = field.style.bold;
            item.style.italic = field.style.italic;
            item.style.mirrored = field.style.mirror;
            item.font = field.style.face.clone();
            *face = field.style.face.clone();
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
    let idx = require_fixed_field(&fp, kind)?;
    let mut lib_texts = snap.board.lib_texts.clone();
    let lib_changed = record_lib_defaults_in_map(&mut lib_texts, &fp);
    let cur_board = field_board_pos(&fp, &fp.fields[idx]);
    let new_board = match target {
        MoveTarget::Absolute(p) => p,
        MoveTarget::Relative(d) => cur_board + d,
    };
    let old_layer = fp.fields[idx].layer;
    fp.fields[idx].position = (new_board - fp.pos).rotated(-fp.angle);
    sync_field_graphic(&mut fp, kind, old_layer);
    let msg = format!(
        "{}: {} text moved to ({:.3}, {:.3}) mm",
        fp.reference,
        kind.label(),
        new_board.x as f64 / 1e6,
        new_board.y as f64 / 1e6
    );
    let mut ops = vec![Op::Replace(Item::Footprint(fp))];
    if lib_changed {
        ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    Ok((ops, msg))
}

/// Rotate a component's reference or value text independently of the component.
pub fn rotate_component_text(
    snap: &Snapshot,
    component: &str,
    kind: TextFieldKind,
    angle_deg: f64,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    let idx = require_fixed_field(&fp, kind)?;
    let mut lib_texts = snap.board.lib_texts.clone();
    let lib_changed = record_lib_defaults_in_map(&mut lib_texts, &fp);
    let angle = norm_angle(angle_deg);
    let old_layer = fp.fields[idx].layer;
    fp.fields[idx].style.angle = angle;
    sync_field_graphic(&mut fp, kind, old_layer);
    let msg = format!("{}: {} text rotated to {angle}°", fp.reference, kind.label());
    let mut ops = vec![Op::Replace(Item::Footprint(fp))];
    if lib_changed {
        ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    Ok((ops, msg))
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
    let idx = require_fixed_field(&fp, kind)?;
    let mut lib_texts = snap.board.lib_texts.clone();
    let lib_changed = record_lib_defaults_in_map(&mut lib_texts, &fp);
    let old_layer = fp.fields[idx].layer;
    fp.fields[idx].size = resize.size;
    if let Some(t) = resize.thickness {
        fp.fields[idx].style.thickness = t;
    }
    sync_field_graphic(&mut fp, kind, old_layer);
    let msg = format!(
        "{}: {} text resized to {:.3}x{:.3} mm",
        fp.reference,
        kind.label(),
        resize.size.0 as f64 / 1e6,
        resize.size.1 as f64 / 1e6
    );
    let mut ops = vec![Op::Replace(Item::Footprint(fp))];
    if lib_changed {
        ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    Ok((ops, msg))
}

/// Show or hide a component's reference and/or value text independently of the component.
pub fn set_component_text_visibility(
    snap: &Snapshot,
    component: &str,
    target: TextFieldTarget,
    visible: bool,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    let indices: Vec<usize> = target
        .kinds()
        .iter()
        .map(|&kind| require_fixed_field(&fp, kind))
        .collect::<Result<_, _>>()?;
    let mut lib_texts = snap.board.lib_texts.clone();
    let lib_changed = record_lib_defaults_in_map(&mut lib_texts, &fp);
    for (&kind, idx) in target.kinds().iter().zip(indices) {
        let old_layer = fp.fields[idx].layer;
        fp.fields[idx].visible = visible;
        sync_field_graphic(&mut fp, kind, old_layer);
    }
    let verb = if visible { "shown" } else { "hidden" };
    let msg = format!("{}: {} {verb}", fp.reference, target.label());
    let mut ops = vec![Op::Replace(Item::Footprint(fp))];
    if lib_changed {
        ops.push(Op::SetBoardPart(BoardPart::LibTexts(lib_texts)));
    }
    Ok((ops, msg))
}

/// Reset a component's reference and/or value text to its stored library position, rotation,
/// size, and visibility without needing any library file.
pub fn reset_component_text(
    snap: &Snapshot,
    component: &str,
    target: TextFieldTarget,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut fp = find_footprint(snap, component)?.clone();
    let indices: Vec<usize> = target
        .kinds()
        .iter()
        .map(|&kind| require_fixed_field(&fp, kind))
        .collect::<Result<_, _>>()?;
    let defaults = snap.board.lib_texts.get(&fp.uuid);
    let mut changed = false;
    let mut any_recorded = false;
    let mut missing_labels: Vec<&str> = Vec::new();
    for (&kind, idx) in target.kinds().iter().zip(indices) {
        let rec = defaults.and_then(|d| match kind {
            TextFieldKind::Reference => d.reference.as_ref(),
            TextFieldKind::Value => d.value.as_ref(),
        });
        let Some(rec) = rec else {
            missing_labels.push(kind.label());
            continue;
        };
        any_recorded = true;
        let f = &mut fp.fields[idx];
        if f.layer != rec.layer
            || f.position != rec.position
            || f.size != rec.size
            || f.style != rec.style
            || f.visible != rec.visible
        {
            let old_layer = f.layer;
            f.layer = rec.layer;
            f.position = rec.position;
            f.size = rec.size;
            f.style = rec.style.clone();
            f.visible = rec.visible;
            sync_field_graphic(&mut fp, kind, old_layer);
            changed = true;
        }
    }
    let msg = if !any_recorded {
        format!("{}: no library position recorded for {}", fp.reference, target.label())
    } else if changed {
        if missing_labels.is_empty() {
            format!("{}: {} reset to library position", fp.reference, target.label())
        } else {
            format!(
                "{}: {} reset to library position (no library position recorded for {})",
                fp.reference,
                target.label(),
                missing_labels.join(", ")
            )
        }
    } else if missing_labels.is_empty() {
        format!("{}: {} already at library position", fp.reference, target.label())
    } else {
        format!(
            "{}: {} already at library position (no library position recorded for {})",
            fp.reference,
            target.label(),
            missing_labels.join(", ")
        )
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
/// Leaves an existing legacy (`tstamp`, empty `uuid`) assembly designator untouched because the
/// save path cannot rewrite a footprint text without a `uuid`.
pub fn ensure_assembly_designator(fp: &mut Footprint) -> bool {
    let layer = fab_layer_for(fp);
    let (h, w, thickness) = assembly_designator_size(fp);
    if let Some((idx, _)) = find_assembly_designator(fp) {
        let g = &mut fp.graphics[idx];
        if g.uuid.is_empty() {
            return false;
        }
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

fn has_legacy_assembly_designator(fp: &Footprint) -> bool {
    find_assembly_designator(fp).is_some_and(|(_, g)| g.uuid.is_empty())
}

/// Ensure assembly designators exist and are centred/sized on one component or all components.
pub fn ensure_assembly_designators(
    snap: &Snapshot,
    component: Option<&str>,
) -> Result<(Vec<Op>, String), EngineError> {
    let mut ops = Vec::new();
    let mut skipped = 0usize;
    match component {
        Some(key) => {
            let mut fp = find_footprint(snap, key)?.clone();
            if has_legacy_assembly_designator(&fp) {
                return Err(EngineError(format!(
                    "{}: assembly designator is a legacy tstamp text without a uuid; cannot update",
                    fp.reference
                )));
            }
            if ensure_assembly_designator(&mut fp) {
                ops.push(Op::Replace(Item::Footprint(fp)));
            }
        }
        None => {
            for fp in &snap.board.footprints {
                if has_legacy_assembly_designator(fp) {
                    skipped += 1;
                    continue;
                }
                let mut fp = fp.clone();
                if ensure_assembly_designator(&mut fp) {
                    ops.push(Op::Replace(Item::Footprint(fp)));
                }
            }
        }
    }
    let count = ops.len();
    let msg = if skipped == 0 {
        format!("assembly designators updated on {count} component(s)")
    } else {
        format!(
            "assembly designators updated on {count} component(s); skipped {skipped} component(s) with legacy tstamp text (no uuid)"
        )
    };
    Ok((ops, msg))
}
