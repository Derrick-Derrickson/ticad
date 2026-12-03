//! ticad board data model: integer-nm geometry, KiCad-compatible layers, nets, footprints,
//! pads, tracks, vias, zones and graphics.

pub mod annot;
pub mod area;
pub mod board;
pub mod component;
pub mod defaults;
pub mod expr;
pub mod font;
pub mod diffpair;
pub mod drill_info;
pub mod netgroup;
pub mod ext;
pub mod fab;
pub mod integrity;
pub mod footprint;
pub mod geom;
pub mod grid;
pub mod group;
pub mod item;
pub mod items;
pub mod layer;
pub mod layerdefs;
pub mod pad;
pub mod padshape;
pub mod padstack;
pub mod pinpair;
pub mod rule_sets;
pub mod par;
pub mod netclass;
pub mod numeric;
pub mod read;
pub mod store;
pub mod reflect;
pub mod region;
pub mod sheet;
pub mod stack;
pub mod text;
pub mod units;
pub mod uuids;
pub mod variant;

pub use board::*;
pub use item::{Item, ItemId, ItemKind};
pub use reflect::{Property, Reflect, Unit, Value, ValueError, ValueType};
pub use layer::{LayerId, LayerSet};
pub use read::{load, ReadError};
pub use units::{fmt_mm, mm_f64, parse_mm, to_mm, Nm, Point, Rect};
