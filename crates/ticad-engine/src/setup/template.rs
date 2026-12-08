//! Layer stack template save/load (T2.420, REQ_BRD_049).

use crate::{Engine, EngineError, R};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::board::{Board, Via};
use ticad_model::layer::LayerId;
use ticad_model::stack::{
    LayerStack, LayerUid, Roughness, RoughnessModel, Slab, StackKind, StackLayer, UnresolvedSpan,
    ViaKind, ViaSpan,
};
use ticad_model::units::Nm;

#[derive(Debug, Serialize, Deserialize)]
struct StackTemplate {
    via_plating_nm: Nm,
    copper_finish: String,
    #[serde(default)]
    dielectric_constraints: bool,
    #[serde(default)]
    symmetric: bool,
    #[serde(default)]
    layers: Vec<TemplateLayer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spans: Vec<TemplateSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unresolved_spans: Vec<TemplateSpan>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TemplateSlab {
    thickness_nm: Nm,
    #[serde(default, skip_serializing_if = "is_false")]
    thickness_locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    material: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    epsilon_r: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loss_tangent: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TemplateLayer {
    name: String,
    kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    sub_type: String,
    thickness_nm: Nm,
    #[serde(default, skip_serializing_if = "is_false")]
    thickness_locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    material: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    epsilon_r: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loss_tangent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weight_oz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    roughness_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    roughness_factor: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sublayers: Vec<TemplateSlab>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TemplateSpan {
    name: String,
    kind: String,
    from: String,
    to: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn stack_kind_str(kind: StackKind) -> &'static str {
    match kind {
        StackKind::Copper => "copper",
        StackKind::Dielectric => "dielectric",
        StackKind::SolderMask => "solder_mask",
        StackKind::Silkscreen => "silkscreen",
        StackKind::Paste => "paste",
        StackKind::SurfaceFinish => "surface_finish",
        StackKind::Coverlay => "coverlay",
        StackKind::Stiffener => "stiffener",
        StackKind::Adhesive => "adhesive",
        StackKind::BendArea => "bend_area",
        StackKind::PressureSensitiveAdhesive => "pressure_sensitive_adhesive",
    }
}

fn parse_stack_kind(s: &str) -> Result<StackKind, String> {
    match s {
        "copper" => Ok(StackKind::Copper),
        "dielectric" => Ok(StackKind::Dielectric),
        "solder_mask" => Ok(StackKind::SolderMask),
        "silkscreen" => Ok(StackKind::Silkscreen),
        "paste" => Ok(StackKind::Paste),
        "surface_finish" => Ok(StackKind::SurfaceFinish),
        "coverlay" => Ok(StackKind::Coverlay),
        "stiffener" => Ok(StackKind::Stiffener),
        "adhesive" => Ok(StackKind::Adhesive),
        "bend_area" => Ok(StackKind::BendArea),
        "pressure_sensitive_adhesive" => Ok(StackKind::PressureSensitiveAdhesive),
        _ => Err(format!("unknown layer kind '{s}'")),
    }
}

fn slab_to_template(s: &Slab) -> TemplateSlab {
    TemplateSlab {
        thickness_nm: s.thickness,
        thickness_locked: s.thickness_locked,
        material: s.material.clone(),
        color: s.color.clone(),
        epsilon_r: s.epsilon_r,
        loss_tangent: s.loss_tangent,
    }
}

fn slab_from_template(s: TemplateSlab) -> Slab {
    Slab {
        thickness: s.thickness_nm,
        thickness_locked: s.thickness_locked,
        material: s.material,
        color: s.color,
        epsilon_r: s.epsilon_r,
        loss_tangent: s.loss_tangent,
    }
}

/// Serialize a [`LayerStack`] into a deterministic TOML template string.
pub fn serialize_stack(stack: &LayerStack) -> Result<String, String> {
    let layers = stack
        .layers
        .iter()
        .map(|l| {
            let (roughness_model, roughness_factor) =
                if l.roughness.model == RoughnessModel::None && l.roughness.factor == 0.0 {
                    (None, None)
                } else {
                    (
                        Some(l.roughness.model.as_str().to_owned()),
                        Some(l.roughness.factor),
                    )
                };
            TemplateLayer {
                name: l.name.clone(),
                kind: stack_kind_str(l.kind).to_owned(),
                sub_type: l.sub_type.clone(),
                thickness_nm: l.slab.thickness,
                thickness_locked: l.slab.thickness_locked,
                material: l.slab.material.clone(),
                color: l.slab.color.clone(),
                epsilon_r: l.slab.epsilon_r,
                loss_tangent: l.slab.loss_tangent,
                weight_oz: l.weight,
                roughness_model,
                roughness_factor,
                sublayers: l.sublayers.iter().map(slab_to_template).collect(),
            }
        })
        .collect();

    let mut spans = Vec::new();
    for sp in &stack.spans {
        let Some(from) = stack.layer_by_uid(sp.from) else {
            return Err(format!("via span '{}' references missing source layer", sp.name));
        };
        let Some(to) = stack.layer_by_uid(sp.to) else {
            return Err(format!("via span '{}' references missing target layer", sp.name));
        };
        spans.push(TemplateSpan {
            name: sp.name.clone(),
            kind: sp.kind.as_str().to_owned(),
            from: from.name.clone(),
            to: to.name.clone(),
        });
    }

    let unresolved_spans = stack
        .unresolved_spans
        .iter()
        .map(|sp| TemplateSpan {
            name: sp.name.clone(),
            kind: sp.kind.clone(),
            from: sp.from.clone(),
            to: sp.to.clone(),
        })
        .collect();

    let doc = StackTemplate {
        via_plating_nm: stack.via_plating,
        copper_finish: stack.copper_finish.clone(),
        dielectric_constraints: stack.dielectric_constraints,
        symmetric: stack.symmetric,
        layers,
        spans,
        unresolved_spans,
    };

    toml::to_string_pretty(&doc).map_err(|e| format!("failed to format stack template: {e}"))
}

/// Deserialize a [`LayerStack`] from a TOML template string.
pub fn deserialize_stack(text: &str) -> Result<LayerStack, String> {
    let doc: StackTemplate =
        toml::from_str(text).map_err(|e| format!("invalid stack template TOML: {e}"))?;

    if doc.layers.is_empty() {
        return Err("stack template has no layers".into());
    }

    let mut seen_names = HashSet::new();
    let mut layers = Vec::with_capacity(doc.layers.len());
    for l in doc.layers {
        if l.name.is_empty() {
            return Err("stack template has a layer with an empty name".into());
        }
        if !seen_names.insert(l.name.clone()) {
            return Err(format!("stack template has duplicate layer '{}'", l.name));
        }
        let kind = parse_stack_kind(&l.kind)?;
        let roughness = match (l.roughness_model.as_deref(), l.roughness_factor) {
            (None, None) => Roughness::default(),
            (Some(m), factor) => {
                let model = RoughnessModel::parse(m)
                    .ok_or_else(|| format!("unknown roughness model '{m}' on layer '{}'", l.name))?;
                Roughness {
                    model,
                    factor: factor.unwrap_or(0.0),
                }
            }
            (None, Some(factor)) => Roughness {
                model: RoughnessModel::None,
                factor,
            },
        };
        layers.push(StackLayer {
            uid: LayerUid(0),
            name: l.name,
            kind,
            sub_type: l.sub_type,
            slab: Slab {
                thickness: l.thickness_nm,
                thickness_locked: l.thickness_locked,
                material: l.material,
                color: l.color,
                epsilon_r: l.epsilon_r,
                loss_tangent: l.loss_tangent,
            },
            sublayers: l.sublayers.into_iter().map(slab_from_template).collect(),
            weight: l.weight_oz,
            roughness,
            cavity_height: None,
        });
    }

    let mut stack = LayerStack::default();
    stack.layers = layers;
    stack.via_plating = doc.via_plating_nm;
    stack.copper_finish = doc.copper_finish;
    stack.dielectric_constraints = doc.dielectric_constraints;
    stack.symmetric = doc.symmetric;
    stack.spans.clear();
    stack.unresolved_spans = doc
        .unresolved_spans
        .into_iter()
        .map(|sp| UnresolvedSpan {
            name: sp.name,
            kind: sp.kind,
            from: sp.from,
            to: sp.to,
        })
        .collect();
    stack.assign_uids();

    for sp in doc.spans {
        let kind = ViaKind::parse(&sp.kind)
            .ok_or_else(|| format!("unknown via span kind '{}' on span '{}'", sp.kind, sp.name))?;
        let from = stack
            .layer(&sp.from)
            .ok_or_else(|| format!("via span '{}' references missing layer '{}'", sp.name, sp.from))?
            .uid;
        let to = stack
            .layer(&sp.to)
            .ok_or_else(|| format!("via span '{}' references missing layer '{}'", sp.name, sp.to))?
            .uid;
        stack
            .add_span(ViaSpan {
                name: sp.name.clone(),
                kind,
                from,
                to,
            })
            .map_err(|e| format!("invalid via span '{}': {e:?}", sp.name))?;
    }

    Ok(stack)
}

/// Number of tracks, vias, zones, graphics and pads on the board layer named `name`. A via
/// counts on every copper layer from its first layer to its second in stack order.
fn copper_objects_on(b: &Board, name: &str) -> usize {
    let Some(id) = b.layer_by_name(name) else {
        return 0;
    };
    let copper: Vec<LayerId> = b
        .stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .filter_map(|l| b.layer_by_name(&l.name))
        .collect();
    let pos = |l: LayerId| copper.iter().position(|c| *c == l);
    let through = |v: &Via| match (pos(v.layers.0), pos(v.layers.1), pos(id)) {
        (Some(a), Some(c), Some(i)) => a.min(c) <= i && i <= a.max(c),
        _ => v.layers.0 == id || v.layers.1 == id,
    };
    b.tracks.iter().filter(|t| t.layer == id).count()
        + b.vias.iter().filter(|v| through(v)).count()
        + b.zones.iter().filter(|z| z.layers.contains(id)).count()
        + b.graphics.iter().filter(|g| g.layer == id).count()
        + b.footprints
            .iter()
            .map(|f| {
                f.pads.iter().filter(|p| p.layers.contains(id)).count()
                    + f.graphics.iter().filter(|g| g.layer == id).count()
            })
            .sum::<usize>()
}

fn validate_load(b: &Board, next: &LayerStack) -> Result<(), String> {
    for l in next.layers.iter().filter(|l| l.kind == StackKind::Copper) {
        if b.layer_by_name(&l.name).is_none() {
            return Err(format!(
                "copper layer {} in template is not a valid board layer",
                l.name
            ));
        }
    }

    let next_copper: HashSet<&str> = next
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .map(|l| l.name.as_str())
        .collect();

    let mut blocking = Vec::new();
    for l in b.stack.layers.iter().filter(|l| l.kind == StackKind::Copper) {
        if !next_copper.contains(l.name.as_str()) {
            let count = copper_objects_on(b, &l.name);
            if count > 0 {
                blocking.push(format!("{} ({count} item(s))", l.name));
            }
        }
    }

    if !blocking.is_empty() {
        return Err(format!(
            "cannot load stack template: would remove copper layer(s) holding items: {}",
            blocking.join(", ")
        ));
    }

    Ok(())
}

impl Engine {
    /// Save the current board's layer stack as a TOML template file (`stack.save_template FILE`).
    pub fn stack_save_template(&self, file: &Path) -> R<String> {
        if file.as_os_str().is_empty() {
            return Err(EngineError("stack.save_template: file path must not be empty".into()));
        }
        let b = self.board()?;
        let text = serialize_stack(&b.stack).map_err(EngineError)?;
        if let Some(parent) = file.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| EngineError(format!("cannot create {}: {e}", parent.display())))?;
        }
        std::fs::write(file, text)
            .map_err(|e| EngineError(format!("cannot write {}: {e}", file.display())))?;
        Ok(format!(
            "saved layer stack template ({} layers) to {}",
            b.stack.layers.len(),
            file.display()
        ))
    }

    /// Replace the board's layer stack from a TOML template file in one commit
    /// (`stack.load_template FILE`). Refused if it would remove a copper layer that holds items.
    pub fn stack_load_template(&mut self, file: &Path) -> R<String> {
        if file.as_os_str().is_empty() {
            return Err(EngineError("stack.load_template: file path must not be empty".into()));
        }
        let text = std::fs::read_to_string(file)
            .map_err(|e| EngineError(format!("cannot read {}: {e}", file.display())))?;
        let next = deserialize_stack(&text).map_err(EngineError)?;
        let layer_count = next.layers.len();
        {
            let b = self.board()?;
            validate_load(b, &next).map_err(EngineError)?;
        }
        self.apply(vec![Op::SetBoardPart(BoardPart::Stack(Box::new(next)))])?;
        Ok(format!(
            "loaded layer stack template ({layer_count} layers) from {}",
            file.display()
        ))
    }
}
