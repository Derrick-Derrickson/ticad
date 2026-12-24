//! Maps [`Appearance`] and [`CanvasTheme`] to renderer [`CompositeParams`] and [`ClassTable`]
//! whenever `Appearance::revision()` (or the theme / board revision) changes (ARCH_REND_003,
//! UIG-050).

use std::collections::BTreeSet;
use ticad_edit::appearance::{
    Appearance, EmphasisMode, FillMode as EditFillMode, ObjectClass as EditObjectClass,
    ZoneDisplayMode,
};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_model::{Board, LayerId};
use ticad_render::{
    ClassTable, CompositeLayerParam, CompositeParams, FillMode as RenderFillMode,
    ObjectClass as RenderObjectClass, SceneLayer,
};

/// Mapped renderer tables produced from [`Appearance`] and [`CanvasTheme`].
#[derive(Clone, Debug)]
pub struct MappedAppearance {
    pub composite: CompositeParams,
    pub classes: ClassTable,
    pub layers: Vec<(SceneLayer, [f32; 4])>,
}

/// Caches the mapped [`CompositeParams`] and [`ClassTable`] keyed on `(appearance.revision(),
/// board_rev, theme)` so steady frames do no mapping work.
#[derive(Default)]
pub struct AppearanceMapper {
    last_appearance_rev: u64,
    last_board_rev: u64,
    last_theme: Option<CanvasTheme>,
    cached: Option<MappedAppearance>,
}

impl AppearanceMapper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the mapped renderer tables, recomputing only when `appearance.revision()`,
    /// `board_rev`, or `theme` has changed.
    pub fn sync(
        &mut self,
        appearance: &Appearance,
        theme: &CanvasTheme,
        board: &Board,
        board_rev: u64,
    ) -> &MappedAppearance {
        let rev = appearance.revision();
        let hit = self.cached.is_some()
            && self.last_appearance_rev == rev
            && self.last_board_rev == board_rev
            && self.last_theme.as_ref() == Some(theme);
        if !hit {
            let composite = map_composite_params(appearance, theme, board);
            let classes = map_class_table(appearance);
            let layers = composite
                .ordered_visible()
                .into_iter()
                .map(|p| (p.layer, p.color))
                .collect();
            self.cached = Some(MappedAppearance {
                composite,
                classes,
                layers,
            });
            self.last_appearance_rev = rev;
            self.last_board_rev = board_rev;
            self.last_theme = Some(theme.clone());
        }
        self.cached.as_ref().expect("cached mapped appearance")
    }
}

fn to_render_class(c: EditObjectClass) -> RenderObjectClass {
    match c {
        EditObjectClass::Track => RenderObjectClass::Track,
        EditObjectClass::Via => RenderObjectClass::Via,
        EditObjectClass::PadFront => RenderObjectClass::PadFront,
        EditObjectClass::PadBack => RenderObjectClass::PadBack,
        EditObjectClass::PadThru => RenderObjectClass::PadThru,
        EditObjectClass::Zone => RenderObjectClass::Zone,
        EditObjectClass::Graphic => RenderObjectClass::Graphic,
        EditObjectClass::Text => RenderObjectClass::Text,
        EditObjectClass::Reference => RenderObjectClass::Reference,
        EditObjectClass::Value => RenderObjectClass::Value,
        EditObjectClass::FootprintFront => RenderObjectClass::FootprintFront,
        EditObjectClass::FootprintBack => RenderObjectClass::FootprintBack,
        EditObjectClass::Ratsnest => RenderObjectClass::Ratsnest,
        EditObjectClass::DrcMarker => RenderObjectClass::DrcMarker,
        EditObjectClass::Image => RenderObjectClass::Image,
        EditObjectClass::WireBond => RenderObjectClass::WireBond,
    }
}

/// Map [`Appearance`] per-class visibility, opacity, and fill mode into [`ClassTable`].
pub fn map_class_table(appearance: &Appearance) -> ClassTable {
    let mut table = ClassTable::default();
    for &edit_cls in EditObjectClass::ALL {
        let render_cls = to_render_class(edit_cls);
        let mut visible = appearance.is_class_visible(edit_cls);
        let mut fill = match appearance.class_fill_mode(edit_cls) {
            EditFillMode::Filled => RenderFillMode::Filled,
            EditFillMode::Outline => RenderFillMode::Outline,
        };
        if edit_cls == EditObjectClass::Zone {
            match appearance.zone_display() {
                ZoneDisplayMode::Filled => {}
                ZoneDisplayMode::Outline => fill = RenderFillMode::Outline,
                ZoneDisplayMode::Hidden => visible = false,
            }
        }
        table.set_visible(render_cls, visible);
        table.set_opacity(render_cls, appearance.class_opacity(edit_cls).clamp(0.0, 1.0));
        table.set_fill_mode(render_cls, fill);
    }
    table
}

fn is_back_non_copper(layer: LayerId) -> bool {
    !layer.is_copper() && layer.name().starts_with("B.")
}

fn is_front_non_copper(layer: LayerId) -> bool {
    !layer.is_copper() && layer.name().starts_with("F.")
}

fn layer_color_rgba(appearance: &Appearance, theme: &CanvasTheme, layer: LayerId) -> [f32; 4] {
    appearance
        .layer_color_override(layer)
        .unwrap_or_else(|| theme.layer_color(layer))
        .to_f32_rgba()
}

fn effective_layer_opacity(appearance: &Appearance, layer: LayerId, active: LayerId) -> f32 {
    let mut opacity = appearance.layer_opacity(layer).clamp(0.0, 1.0);
    if appearance.emphasis_mode() == EmphasisMode::Dim && layer != active {
        opacity *= appearance.emphasis_dim_factor().clamp(0.0, 1.0);
    }
    opacity
}

fn effective_layer_visible(appearance: &Appearance, layer: LayerId, active: LayerId) -> bool {
    if !appearance.is_layer_visible(layer) {
        return false;
    }
    !(appearance.emphasis_mode() == EmphasisMode::Hide && layer != active)
}

/// Map [`Appearance`] and [`CanvasTheme`] to [`CompositeParams`] with the active layer on top
/// and remaining layers ordered bottom-to-top by side and stack order.
pub fn map_composite_params(
    appearance: &Appearance,
    theme: &CanvasTheme,
    board: &Board,
) -> CompositeParams {
    let active = appearance.active_layer();
    let bg_rgba = theme.background.to_f32_rgba();
    let background = [bg_rgba[0], bg_rgba[1], bg_rgba[2]];

    // Build top-to-bottom candidate list from appearance.layer_order(), then append any board
    // layers not yet listed (so inner copper layers on multi-layer boards are always included).
    let mut seen = BTreeSet::new();
    let mut ordered_layers = Vec::new();
    for layer in appearance.layer_order() {
        if seen.insert(layer) {
            ordered_layers.push(layer);
        }
    }
    for layer in board.copper_stack() {
        if seen.insert(layer) {
            ordered_layers.push(layer);
        }
    }
    for desc in &board.layers {
        if seen.insert(desc.id) {
            ordered_layers.push(desc.id);
        }
    }
    if seen.insert(active) {
        ordered_layers.push(active);
    }

    // Partition non-active layers into bottom-to-top compositing groups:
    // 1. Back non-copper
    // 2. Zone fills (copper stack bottom-to-top, active layer's zone fill last among zone fills)
    // 3. Copper layers (bottom-to-top, excluding active)
    // 4. Holes
    // 5. Neutral / user non-copper layers (Edge.Cuts, Dwgs.User, etc., excluding active)
    // 6. Front non-copper (excluding active)
    // 7. Active layer (always on top of all others)
    let mut back_nc = Vec::new();
    let mut copper_bottom_up = Vec::new();
    let mut neutral_nc = Vec::new();
    let mut front_nc = Vec::new();

    for layer in ordered_layers.iter().copied().rev() {
        if layer.is_copper() {
            copper_bottom_up.push(layer);
        } else if layer == active {
            continue;
        } else if is_back_non_copper(layer) {
            back_nc.push(layer);
        } else if is_front_non_copper(layer) {
            front_nc.push(layer);
        } else {
            neutral_nc.push(layer);
        }
    }

    let mut params = Vec::new();
    let push_board_layer =
        |params: &mut Vec<CompositeLayerParam>, layer: LayerId| {
            let order = params.len();
            params.push(CompositeLayerParam {
                layer: SceneLayer::Board(layer),
                color: layer_color_rgba(appearance, theme, layer),
                opacity: effective_layer_opacity(appearance, layer, active),
                visible: effective_layer_visible(appearance, layer, active),
                order,
            });
        };

    for &layer in &back_nc {
        push_board_layer(&mut params, layer);
    }

    // Zone fills go beneath copper, with active layer's zone fill last among zone fills.
    let zones_visible = appearance.zone_display() != ZoneDisplayMode::Hidden
        && appearance.is_class_visible(EditObjectClass::Zone);
    if zones_visible {
        let mut zone_layers: Vec<LayerId> = copper_bottom_up
            .iter()
            .copied()
            .filter(|&l| l != active)
            .collect();
        if active.is_copper() {
            zone_layers.push(active);
        }
        for layer in zone_layers {
            let order = params.len();
            params.push(CompositeLayerParam {
                layer: SceneLayer::ZoneFill(layer),
                color: layer_color_rgba(appearance, theme, layer),
                opacity: effective_layer_opacity(appearance, layer, active),
                visible: effective_layer_visible(appearance, layer, active),
                order,
            });
        }
    }

    for &layer in &copper_bottom_up {
        if layer != active {
            push_board_layer(&mut params, layer);
        }
    }

    if !board.copper_layers().is_empty() {
        let order = params.len();
        params.push(CompositeLayerParam {
            layer: SceneLayer::Holes,
            color: theme.system.plated_holes.to_f32_rgba(),
            opacity: 1.0,
            visible: true,
            order,
        });
    }

    for &layer in &neutral_nc {
        push_board_layer(&mut params, layer);
    }
    for &layer in &front_nc {
        push_board_layer(&mut params, layer);
    }

    // Active layer is drawn last of the board layers (on top of all other layers).
    push_board_layer(&mut params, active);

    // Wire bonds run above the board; the Wire Bonds object class hides them.
    if !board.wire_bonds.is_empty() {
        let order = params.len();
        params.push(CompositeLayerParam {
            layer: SceneLayer::WireBonds,
            color: theme.system.wire_bonds.to_f32_rgba(),
            opacity: 1.0,
            visible: true,
            order,
        });
    }

    CompositeParams {
        layers: params,
        background,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_layer_has_highest_composite_order() {
        let board = Board::new();
        let theme = CanvasTheme::standard_dark();
        let mut app = Appearance::default();

        app.set_active_layer(LayerId::F_CU);
        let p_front = map_composite_params(&app, &theme, &board);
        let top_front = p_front.ordered_visible().last().unwrap().layer;
        assert_eq!(top_front, SceneLayer::Board(LayerId::F_CU));

        app.set_active_layer(LayerId::B_CU);
        let p_back = map_composite_params(&app, &theme, &board);
        let top_back = p_back.ordered_visible().last().unwrap().layer;
        assert_eq!(top_back, SceneLayer::Board(LayerId::B_CU));
    }

    #[test]
    fn mapper_tracks_revision_and_maps_class_opacity() {
        let board = Board::new();
        let theme = CanvasTheme::standard_dark();
        let mut app = Appearance::default();
        let mut mapper = AppearanceMapper::new();

        let m1 = mapper.sync(&app, &theme, &board, 1);
        assert!((m1.classes.opacity(RenderObjectClass::Track) - 1.0).abs() < 1e-6);

        app.set_class_opacity(EditObjectClass::Track, 0.35);
        app.set_layer_opacity(LayerId::B_CU, 0.5);
        let m2 = mapper.sync(&app, &theme, &board, 1);
        assert!((m2.classes.opacity(RenderObjectClass::Track) - 0.35).abs() < 1e-6);
        assert!((m2.classes.opacity(RenderObjectClass::Via) - 1.0).abs() < 1e-6);
        let b_cu = m2
            .composite
            .layers
            .iter()
            .find(|l| l.layer == SceneLayer::Board(LayerId::B_CU))
            .unwrap();
        assert!((b_cu.opacity - 0.5).abs() < 1e-6);
    }
}
