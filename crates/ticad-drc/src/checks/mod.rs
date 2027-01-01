//! Built-in DRC checks registered in [`Registry`](crate::check::Registry).

pub mod assembly_spacing;
pub mod assertion;
pub mod clearance;
pub mod connectivity;
pub mod copper_shape;
pub mod creepage;
pub mod dangling;
pub mod disallow;
pub mod drill;
pub mod edge;
pub mod flex;
pub mod footprint;
pub mod footprint_def;
pub mod holes;
pub mod interlayer;
pub mod library;
pub mod mask;
pub mod mask_sliver;
pub mod outline;
pub mod parity;
pub mod paste;
pub mod place_bounds;
pub mod place_room;
pub mod pour;
pub mod routing_layers;
pub mod silk;
pub mod smd_entry;
pub mod spacing;
pub mod text;
pub mod text_vars;
pub mod track_geometry;
pub mod validity;
pub mod via;
pub mod width;
pub mod zone_overlap;

use crate::check::Registry;

/// Registers all built-in DRC checks.
pub fn register(reg: &mut Registry) {
    assembly_spacing::register(reg);
    assertion::register(reg);
    clearance::register(reg);
    connectivity::register(reg);
    copper_shape::register(reg);
    creepage::register(reg);
    dangling::register(reg);
    disallow::register(reg);
    drill::register(reg);
    edge::register(reg);
    flex::register(reg);
    footprint::register(reg);
    footprint_def::register(reg);
    holes::register(reg);
    interlayer::register(reg);
    library::register(reg);
    mask::register(reg);
    mask_sliver::register(reg);
    outline::register(reg);
    parity::register(reg);
    paste::register(reg);
    place_bounds::register(reg);
    place_room::register(reg);
    pour::register(reg);
    routing_layers::register(reg);
    silk::register(reg);
    smd_entry::register(reg);
    spacing::register(reg);
    text::register(reg);
    text_vars::register(reg);
    track_geometry::register(reg);
    validity::register(reg);
    via::register(reg);
    width::register(reg);
    zone_overlap::register(reg);
}
