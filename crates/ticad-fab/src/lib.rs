//! Fabrication outputs: Gerber X2 (RS-274X) per layer and Excellon drill files, plus a small
//! Gerber reader/rasteriser used to verify output against KiCad's.
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.
//!
//! Every file of the set is one task ([`fab_files`]). A large layer is split into chunks of
//! consecutive drawing items, each chunk is turned into drawing operations in parallel, and the
//! chunks are numbered and written in order, so the bytes do not depend on the thread count
//! (ARCH_OUT_001, ARCH_CORE_009).

pub mod assembly_html;
pub mod bom;
pub mod bom_formats;
pub mod compose;
pub mod drill;
pub mod drill_cbore;
pub mod excellon_read;
pub mod fabmodel;
pub mod fixture;
pub mod framework;
pub mod gerber;
pub mod gerber_read;
pub mod ipc2581;
pub mod ipcd356;
pub mod jobfile_read;
pub mod odb;
pub mod origin;
pub mod outputs;
pub mod placement;
pub mod placement_options;
pub mod plugin_export;
pub mod presets;
pub mod raster_stage;
pub mod report;
pub mod stencil;
pub mod testdata;
pub mod variant;

pub use drill::excellon::{excellon, excellon_with_allowance, excellon_with_origin};
pub use framework::{fab_files, write_fab, write_fab_with, FabFile};
pub(crate) use framework::natural_key;
pub use gerber::{gerber_layer, gerber_layers, try_gerber_layer, try_gerber_layers};
pub use placement::{position_csv, position_csv_with_origin};
