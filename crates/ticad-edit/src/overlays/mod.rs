//! Headless overlay builders for Stage 2B (ARCH_REND_004).
//!
//! Each module builds [`ticad_render::overlay::OverlayList`] primitives from a
//! [`ticad_core::Snapshot`], [`crate::state::EditorState`], and [`ticad_render::View`].

pub mod markers;
pub mod move_overlay;
pub mod route;
