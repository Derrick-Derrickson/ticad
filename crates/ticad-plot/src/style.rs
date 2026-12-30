//! Colour modes, background and not-fitted display (REQ_OUT_061, 062 and 080, ARCH_OUT_005): a
//! [`PlotHook`], so that every format gets them.
//!
//! Colours are per layer. They come from the appearance (which holds the named colour theme and
//! the user's own layer colours), from the physical colours of the layer stack (the table is
//! `assets/stack_colours.toml`) or are black and white. Nothing is told apart by colour alone:
//! every page holds one layer, and a part that is not fitted differs in shape. The background is
//! that of the page; DXF and HPGL have none and leave it out.
//!
//! Parts not fitted are treated on the assembly and fabrication layers, F.Fab and B.Fab. Add
//! this hook after a [`crate::filter::PlotFilter`], so that the pads and pad numbers the filter
//! adds for a part go with it; the cross then lies on the part as it is plotted.

use crate::filter::{area, extent, points};
use crate::options::{BoardAppearance, PlotAppearance, PlotHook};
use crate::plotter::{Element, Page, PlotLayer, Primitive};
use std::collections::HashMap;
use std::sync::LazyLock;
use ticad_fab::framework::Settings;
use ticad_model::store::ItemId;
use ticad_model::variant::{resolve_footprint, Variant};
use ticad_model::{Board, LayerId, Nm, Point, Rect};
use ticad_render::ObjectClass;

/// Pen of the outlines of a sketched part: thin enough to leave a fabrication line open.
pub const SKETCH_PEN: Nm = 25_000;
/// Stroke width of the cross over a part.
pub const CROSS_WIDTH: Nm = 150_000;

/// Where the layer colours come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotColours {
    /// The appearance: its colour theme and layer colours.
    #[default]
    Theme,
    /// The finish, mask, silkscreen and paste of the layer stack. Layers that are no material
    /// keep the appearance's colour.
    Stack,
    /// Black on a light background, white on a dark one.
    BlackAndWhite,
}

/// How parts that are not fitted show on assembly and fabrication layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotFitted {
    /// Like any other part.
    #[default]
    Shown,
    /// Not at all.
    Hidden,
    /// As thin outlines of their shapes; texts stay.
    Sketched,
    /// With a cross over each.
    CrossedOut,
}

/// The colours of one plot and its not-fitted parts. The default changes nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlotStyle {
    pub colours: PlotColours,
    /// RGB of the page. None: none is drawn.
    pub background: Option<[u8; 3]>,
    pub not_fitted: NotFitted,
    /// Name of the assembly variant that says what is fitted. None: the board's active one.
    pub variant: Option<String>,
}

impl PlotStyle {
    /// The options from the settings of an output definition: `colour` (`theme`, `stack` or
    /// `black_and_white`), `background` (`#RRGGBB`), `dnp` (`shown`, `hidden`, `sketched` or
    /// `crossed_out`) and `variant`. Those left out change nothing.
    pub fn from_settings(settings: &Settings) -> Result<PlotStyle, String> {
        let colours = match settings.get_str("colour") {
            None | Some("theme") => PlotColours::Theme,
            Some("stack") => PlotColours::Stack,
            Some("black_and_white") => PlotColours::BlackAndWhite,
            Some(other) => return Err(format!("plot colour `{other}` is not theme, stack or black_and_white")),
        };
        let background = settings
            .get_str("background")
            .map(|s| hex(s).ok_or_else(|| format!("plot background `{s}` is not #RRGGBB")))
            .transpose()?;
        let not_fitted = match settings.get_str("dnp") {
            None | Some("shown") => NotFitted::Shown,
            Some("hidden") => NotFitted::Hidden,
            Some("sketched") => NotFitted::Sketched,
            Some("crossed_out") => NotFitted::CrossedOut,
            Some(other) => return Err(format!("plot dnp `{other}` is not shown, hidden, sketched or crossed_out")),
        };
        let variant = settings.get_str("variant").map(str::to_owned);
        Ok(PlotStyle { colours, background, not_fitted, variant })
    }

    /// Whether `board` has the variant named.
    pub fn check(&self, board: &Board) -> Result<(), String> {
        match &self.variant {
            Some(name) if self.chosen(board).is_none() => Err(format!("unknown variant `{name}`")),
            _ => Ok(()),
        }
    }

    fn chosen<'a>(&self, board: &'a Board) -> Option<&'a Variant> {
        match &self.variant {
            Some(name) => board.variants.iter().find(|v| v.name == *name),
            None => board.active_variant(),
        }
    }

    /// The footprints that are not fitted, in board order.
    fn unfitted(&self, board: &Board) -> Vec<ItemId> {
        let variant = self.chosen(board);
        board
            .footprints
            .iter_ids()
            .filter(|(_, f)| !resolve_footprint(f, variant.and_then(|v| v.overlay.get(&f.uuid))).fitted)
            .map(|(id, _)| id)
            .collect()
    }

    fn colour(&self, board: &Board, layer: LayerId, theme: [u8; 4]) -> [u8; 4] {
        let opaque = |[r, g, b]: [u8; 3]| [r, g, b, u8::MAX];
        match self.colours {
            PlotColours::Theme => theme,
            PlotColours::Stack => stack_colour(board, layer).map_or(theme, opaque),
            PlotColours::BlackAndWhite => {
                // Whichever of the two contrasts more with the page (WCAG).
                let dark = self.background.is_some_and(|b| (luminance(b) + 0.05).powi(2) < 1.05 * 0.05);
                let [r, g, b, a] = BoardAppearance.color_of(layer);
                if dark { [!r, !g, !b, a] } else { [r, g, b, a] }
            }
        }
    }

    fn show_not_fitted(&self, board: &Board, layer: LayerId, elements: &mut Vec<Element>) {
        let parts = self.unfitted(board);
        if parts.is_empty() {
            return;
        }
        // Each part's place in `parts`.
        let index: HashMap<ItemId, usize> = parts.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let part = |e: &Element| e.footprint.and_then(|id| index.get(&id).copied());
        match self.not_fitted {
            NotFitted::Shown => {}
            NotFitted::Hidden => elements.retain(|e| part(e).is_none()),
            NotFitted::Sketched => {
                for e in elements.iter_mut().filter(|e| part(e).is_some()) {
                    // Texts and hairlines cover no area and stay.
                    if let Some(covered) = area(&e.shape) {
                        e.shape = Primitive::Polygon { rings: points(&covered), filled: false, width: SKETCH_PEN };
                    }
                }
            }
            NotFitted::CrossedOut => {
                // The extents of each part's shapes, and of its texts should it have no shape.
                let mut extents = vec![(Rect::EMPTY, Rect::EMPTY); parts.len()];
                for e in elements.iter() {
                    let Some(i) = part(e) else { continue };
                    let (shapes, texts) = &mut extents[i];
                    match &e.shape {
                        Primitive::Text(t) => {
                            let layout = t.layout(Point::ZERO, 0.0);
                            layout.strokes.iter().flatten().for_each(|&p| texts.add_point(p));
                        }
                        shape => {
                            if let Some(r) = extent(shape) {
                                shapes.add_point(r.min);
                                shapes.add_point(r.max);
                            }
                        }
                    }
                }
                let class = if layer == LayerId::B_FAB { ObjectClass::FootprintBack } else { ObjectClass::FootprintFront };
                for (id, (shapes, texts)) in parts.into_iter().zip(extents) {
                    let r = if shapes.is_empty() { texts } else { shapes };
                    if r.is_empty() {
                        continue;
                    }
                    let line = |a, b| Element { class, footprint: Some(id), shape: Primitive::Line { a, b, width: CROSS_WIDTH } };
                    elements.push(line(r.min, r.max));
                    elements.push(line(Point::new(r.min.x, r.max.y), Point::new(r.max.x, r.min.y)));
                }
            }
        }
    }
}

impl PlotHook for PlotStyle {
    fn apply(&self, board: &Board, page: &mut Page, layer: &mut PlotLayer, elements: &mut Vec<Element>) {
        page.background = self.background;
        layer.color = self.colour(board, layer.id, layer.color);
        if self.not_fitted != NotFitted::Shown && matches!(layer.id, LayerId::F_FAB | LayerId::B_FAB) {
            self.show_not_fitted(board, layer.id, elements);
        }
    }
}

/// The table of `assets/stack_colours.toml`.
static STACK_COLOURS: LazyLock<toml::Table> =
    LazyLock::new(|| include_str!("../assets/stack_colours.toml").parse().expect("stack_colours.toml is valid"));

/// The entry `key` of the table `group` (or of the whole file), in any case of letters.
fn entry(group: Option<&str>, key: &str) -> Option<&'static str> {
    let table = match group {
        Some(group) => STACK_COLOURS.get(group)?.as_table()?,
        None => &STACK_COLOURS,
    };
    table.iter().find(|(name, _)| name.eq_ignore_ascii_case(key))?.1.as_str()
}

/// The physical colour of `layer`, if it is a material whose colour is known.
fn stack_colour(board: &Board, layer: LayerId) -> Option<[u8; 3]> {
    let slab = |unspecified: &str| {
        let set = board.stack.layer(&layer.name()).map(|l| l.slab.color.as_str()).filter(|c| !c.is_empty());
        let colour = set.or_else(|| entry(Some("unspecified"), unspecified))?;
        // A custom colour may carry the see-through of the mask, which a plot does not.
        match colour.strip_prefix('#') {
            Some(_) => hex(colour.get(..7)?),
            None => hex(entry(Some("named"), colour)?),
        }
    };
    let fixed = |key: &str| entry(None, key).and_then(hex);
    match layer {
        LayerId::F_CU | LayerId::B_CU => entry(Some("finish"), &board.stack.copper_finish).and_then(hex).or_else(|| fixed("copper")),
        l if l.is_copper() => fixed("copper"),
        LayerId::F_MASK | LayerId::B_MASK => slab("mask"),
        LayerId::F_SILKS | LayerId::B_SILKS => slab("silkscreen"),
        LayerId::F_PASTE | LayerId::B_PASTE => fixed("paste"),
        _ => None,
    }
}

/// `#RRGGBB`.
fn hex(s: &str) -> Option<[u8; 3]> {
    let digits = s.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// WCAG relative luminance, 0 to 1.
fn luminance(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(|c| {
        let v = f64::from(c) / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
