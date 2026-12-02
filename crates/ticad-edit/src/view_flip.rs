//! Flipped view (`view.flip`, REQ_UI_010, REQ_UI_011, REQ_UI_014).
//!
//! Mirrors the view about the vertical axis and reverses the front/back layer order so the board
//! is viewed from the bottom while keeping same-side layers in a consistent order. Tool input
//! passes through [`to_board`] (`ViewState::screen_to_board`), so every tool and command works
//! unchanged.

use crate::appearance::{Appearance, AppearanceHandle};
use crate::registry::{CommandSpec, Registry};
use crate::view::{ScreenPoint, ViewState, ViewportSize};
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};
use ticad_model::units::Point;
use ticad_model::LayerId;
use ticad_render::{Gpu, GpuScene, Image, SceneLayer, View};

/// Shared, switchable handle to a [`ViewState`] (used by the registry and `view.flip`).
#[derive(Clone, Debug, Default)]
pub struct ViewHandle(Arc<Mutex<ViewState>>);

impl ViewHandle {
    /// Snapshot the current view state.
    pub fn get(&self) -> ViewState {
        self.0.lock().unwrap().clone()
    }

    /// Replace the view state.
    pub fn set(&self, view: ViewState) {
        *self.0.lock().unwrap() = view;
    }

    /// Whether the view is currently mirrored (flipped to view from the bottom).
    pub fn is_flipped(&self) -> bool {
        self.0.lock().unwrap().mirrored
    }

    /// Toggle bottom-side mirroring and return the new `mirrored` state.
    pub fn toggle_flip(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.mirrored = !guard.mirrored;
        guard.mirrored
    }
}

/// Map a screen-space pointer coordinate to board coordinates through `ViewState::screen_to_board`.
pub fn to_board(view: &ViewState, screen: ScreenPoint, viewport: ViewportSize) -> Point {
    view.screen_to_board(screen, viewport)
}

/// Toggle `view.mirrored` and flip `appearance`'s layer order consistently.
/// Returns the new `mirrored` state.
pub fn flip_view(view: &mut ViewState, appearance: &mut Appearance) -> bool {
    view.mirrored = !view.mirrored;
    let next_order = flip_layer_order(&appearance.layer_order());
    appearance.set_layer_order(next_order);
    view.mirrored
}

fn non_copper_counterpart(layer: LayerId) -> Option<LayerId> {
    match layer {
        LayerId::F_MASK => Some(LayerId::B_MASK),
        LayerId::B_MASK => Some(LayerId::F_MASK),
        LayerId::F_SILKS => Some(LayerId::B_SILKS),
        LayerId::B_SILKS => Some(LayerId::F_SILKS),
        LayerId::F_ADHES => Some(LayerId::B_ADHES),
        LayerId::B_ADHES => Some(LayerId::F_ADHES),
        LayerId::F_PASTE => Some(LayerId::B_PASTE),
        LayerId::B_PASTE => Some(LayerId::F_PASTE),
        LayerId::F_CRTYD => Some(LayerId::B_CRTYD),
        LayerId::B_CRTYD => Some(LayerId::F_CRTYD),
        LayerId::F_FAB => Some(LayerId::B_FAB),
        LayerId::B_FAB => Some(LayerId::F_FAB),
        _ => None,
    }
}

/// Reverse the layer stack for bottom-side viewing while keeping same-side layers in a consistent
/// relative order (REQ_UI_014).
///
/// - Copper layers reverse their stack order (`F.Cu, In1..InN, B.Cu` <-> `B.Cu, InN..In1, F.Cu`).
/// - Front and back non-copper counterparts swap sides when both are present, preserving the
///   relative order of all layers on the same side.
/// - Neutral / board-wide layers (such as `Edge.Cuts`) stay in place.
pub fn flip_layer_order(order: &[LayerId]) -> Vec<LayerId> {
    let mut rev_copper = order
        .iter()
        .copied()
        .filter(|l| l.is_copper())
        .rev()
        .collect::<Vec<_>>()
        .into_iter();

    order
        .iter()
        .copied()
        .map(|layer| {
            if layer.is_copper() {
                rev_copper.next().unwrap_or(layer)
            } else if let Some(other) = non_copper_counterpart(layer) {
                if order.contains(&other) {
                    other
                } else {
                    layer
                }
            } else {
                layer
            }
        })
        .collect()
}

/// Reorder a `ticad_render::View`'s draw-order layers (bottom-first) for flipped viewing,
/// keeping same-side non-copper layers in their original relative order and reversing copper.
pub fn flip_render_layers(layers: &[(SceneLayer, [f32; 4])]) -> Vec<(SceneLayer, [f32; 4])> {
    let mut back_nc = Vec::new();
    let mut front_nc = Vec::new();
    let mut zones = Vec::new();
    let mut copper = Vec::new();
    let mut holes = Vec::new();
    let mut other = Vec::new();

    let mut first_back_idx = None;
    let mut first_front_idx = None;

    for (idx, item) in layers.iter().copied().enumerate() {
        match item.0 {
            SceneLayer::Board(l) if l.is_back() && !l.is_copper() => {
                first_back_idx.get_or_insert(idx);
                back_nc.push(item);
            }
            SceneLayer::Board(l) if l.is_front() && !l.is_copper() => {
                first_front_idx.get_or_insert(idx);
                front_nc.push(item);
            }
            SceneLayer::ZoneFill(_) => zones.push(item),
            SceneLayer::Board(l) if l.is_copper() => copper.push(item),
            SceneLayer::Holes => holes.push(item),
            _ => other.push(item),
        }
    }

    let back_first = match (first_back_idx, first_front_idx) {
        (Some(b), Some(f)) => b < f,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => true,
    };

    zones.reverse();
    copper.reverse();

    let mut out = Vec::with_capacity(layers.len());
    if back_first {
        out.extend(front_nc);
        out.extend(zones);
        out.extend(copper);
        out.extend(holes);
        out.extend(back_nc);
    } else {
        out.extend(back_nc);
        out.extend(zones);
        out.extend(copper);
        out.extend(holes);
        out.extend(front_nc);
    }
    out.extend(other);
    out
}

/// Return a copy of `view` with its layer draw order flipped for bottom-side viewing.
pub fn flip_render_view(view: &View) -> View {
    let mut flipped = view.clone();
    flipped.layers = flip_render_layers(&view.layers);
    flipped
}

/// Mirror a rendered RGBA8 image horizontally about the vertical axis (`x -> width - 1 - x`).
pub fn mirror_image_horizontally(img: &Image) -> Image {
    let w = img.width as usize;
    let h = img.height as usize;
    let mut rgba = vec![0u8; img.rgba.len()];
    for y in 0..h {
        let row_off = y * w * 4;
        for x in 0..w {
            let src = row_off + x * 4;
            let dst = row_off + (w - 1 - x) * 4;
            rgba[dst..dst + 4].copy_from_slice(&img.rgba[src..src + 4]);
        }
    }
    Image {
        width: img.width,
        height: img.height,
        rgba,
    }
}

/// Render `scene` from the bottom side: flipped layer order and horizontally mirrored image.
pub fn render_flipped(gpu: &Gpu, scene: &GpuScene, view: &View) -> Image {
    let flipped_view = flip_render_view(view);
    let raw = gpu.render(scene, &flipped_view);
    mirror_image_horizontally(&raw)
}

fn toggle_flip_handles(view: &ViewHandle, appearance: &AppearanceHandle) -> bool {
    let mirrored = view.toggle_flip();
    let mut app = appearance.get();
    let next_order = flip_layer_order(&app.layer_order());
    app.set_layer_order(next_order);
    appearance.set(app);
    mirrored
}

/// Register `view.flip` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let view = r.view();
    let appearance = r.appearance();

    let mut spec = CommandSpec::new("view.flip", "Flip board view");
    spec.description =
        "Mirror the view horizontally and reverse layer order to view the board from the bottom."
            .into();
    spec.keywords = vec![
        "flip".into(),
        "mirror".into(),
        "bottom".into(),
        "view".into(),
        "reverse".into(),
    ];
    spec.menu = Some("View/Flip".into());
    spec.example = Some("view.flip".into());
    spec.read_only = true;

    r.register(
        spec,
        Box::new(move |_: &mut Engine, _| {
            let mirrored = toggle_flip_handles(&view, &appearance);
            if mirrored {
                Reply::text("view flipped (bottom)")
            } else {
                Reply::text("view unflipped (top)")
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_view_is_involution() {
        let mut view = ViewState::default();
        let mut app = Appearance::default();
        let orig_order = app.layer_order();

        assert!(flip_view(&mut view, &mut app));
        assert!(view.mirrored);
        assert_ne!(app.layer_order(), orig_order);

        assert!(!flip_view(&mut view, &mut app));
        assert!(!view.mirrored);
        assert_eq!(app.layer_order(), orig_order);
    }

    #[test]
    fn to_board_round_trips_while_mirrored() {
        let vp = ViewportSize::new(800.0, 600.0);
        let view = ViewState {
            center: Point::mm(25.0, 15.0),
            nm_per_px: 20_000.0,
            rotation_deg: 0.0,
            mirrored: true,
        };
        let pt = Point::mm(30.0, 12.0);
        let scr = view.board_to_screen(pt, vp);
        assert_eq!(to_board(&view, scr, vp), pt);
    }
}
