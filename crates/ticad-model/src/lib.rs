//! ticad board data model: integer-nm geometry, KiCad-compatible layers, nets, footprints,
//! pads, tracks, vias, zones and graphics.

pub mod board;
pub mod geom;
pub mod layer;
pub mod numeric;
pub mod read;
pub mod text;
pub mod units;

pub use board::*;
pub use layer::{LayerId, LayerSet};
pub use read::{load, ReadError};
pub use units::{fmt_mm, mm_f64, parse_mm, to_mm, Nm, Point, Rect};
