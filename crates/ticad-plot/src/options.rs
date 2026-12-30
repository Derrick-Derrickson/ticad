//! What to plot: the appearance, the plot options and the hooks later options plug into.

use crate::plotter::{Element, Page, PlotLayer};
use std::sync::Arc;
use ticad_model::{Board, LayerId, Point};
use ticad_render::ClassTable;

/// What a plot reads from a view's appearance. `ticad_edit::appearance::Appearance`, the value
/// the screen renderer draws with, implements it (in `ticad-edit`, which depends on this crate).
pub trait PlotAppearance {
    /// Layers in display order, the first one topmost. Layers left out follow in stack order.
    fn draw_order(&self) -> Vec<LayerId>;
    fn shows_layer(&self, layer: LayerId) -> bool;
    /// RGBA colour of `layer`.
    fn color_of(&self, layer: LayerId) -> [u8; 4];
    /// Object class visibility and the zone display mode, as the renderer takes them.
    fn classes(&self) -> ClassTable;
}

/// A plain appearance: every layer and object, filled, in black. An output definition plots with
/// a [`crate::theme::ThemeAppearance`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BoardAppearance;

impl PlotAppearance for BoardAppearance {
    fn draw_order(&self) -> Vec<LayerId> {
        Vec::new()
    }
    fn shows_layer(&self, _: LayerId) -> bool {
        true
    }
    fn color_of(&self, _: LayerId) -> [u8; 4] {
        [0, 0, 0, u8::MAX]
    }
    fn classes(&self) -> ClassTable {
        ClassTable::default()
    }
}

/// How pages are grouped into documents. Every page holds one layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotFiles {
    /// One document per layer.
    #[default]
    PerLayer,
    /// One document with a page per layer.
    MultiPage,
}

/// A change to the plot between the traversal and the plotter (scale, mirror, filters, styles),
/// so that every format gets it.
pub trait PlotHook: Send + Sync {
    /// Move `points` of the board to where this hook puts them on `page`, which is as `apply`
    /// takes it. A hook that moves nothing leaves them.
    fn place(&self, _page: &Page, _points: &mut [Point]) {}

    /// Change one page before it is drawn. Called once per page, in page order.
    fn apply(&self, board: &Board, page: &mut Page, layer: &mut PlotLayer, elements: &mut Vec<Element>);
}

/// The options of one plot.
#[derive(Clone, Default)]
pub struct PlotOptions {
    /// The layers to plot, one page each in this order. None: the layers the appearance shows.
    pub layers: Option<Vec<LayerId>>,
    pub files: PlotFiles,
    /// Applied to each page in this order.
    pub hooks: Vec<Arc<dyn PlotHook>>,
}
