//! Annotation items.

pub mod anchor;
pub mod barcode;
pub mod dim_round;
pub mod dimension;
pub mod table;
pub mod text;
pub mod vars;

pub use anchor::Anchor;
pub use barcode::Barcode;
pub use dimension::{DimKind, DimLayout, Dimension};
pub use table::{Cell, Table, TableLayout, TableSource};
pub use text::{HAlign, TextItem, TextLayout, TextStyle, VAlign};
