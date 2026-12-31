//! Vector plots of board layers (ARCH_OUT_005).
//!
//! [`plot`] is the one traversal of the board: it drives any [`Plotter`], taking the layer set,
//! colours and object visibility from the same appearance value as the screen renderer. A format
//! is a [`PlotFormat`] added to [`Formats::builtin`]; the `plot` output generator and the
//! `plot.layers` command then offer it.

pub mod dxf;
pub mod filter;
mod generator;
pub mod hpgl;
pub mod options;
pub mod pdf;
pub mod pdf_extras;
pub mod plotter;
pub mod ps;
pub mod record;
pub mod style;
pub mod svg;
pub mod theme;
pub mod transform;
pub mod traverse;

pub use generator::{plot_files, register, FormatPlotter, Formats, PlotFormat, PlotGenerator};
pub use options::{BoardAppearance, PlotAppearance, PlotFiles, PlotHook, PlotOptions};
pub use plotter::{Element, Page, Placed, PlotLayer, Plotter, Primitive};
pub use record::{Call, RecordingPlotter};
pub use traverse::{plot, plot_layers};
