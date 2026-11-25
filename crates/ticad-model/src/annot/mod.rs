//! Annotation items.

pub mod barcode;
pub mod dimension;
pub mod table;
pub mod text;
pub mod vars;

pub use barcode::Barcode;
pub use dimension::Dimension;
pub use table::{Cell, Table, TableLayout, TableSource};
pub use text::{HAlign, TextItem, TextLayout, TextStyle, VAlign};
