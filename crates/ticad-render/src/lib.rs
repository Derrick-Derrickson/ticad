//! ticad 2D board renderer (wgpu). One pipeline serves both the AI `view` tool (offscreen)
//! and, later, the interactive UI.

pub mod aa;
pub mod classes;
pub mod composite;
pub mod cull;
pub mod gpu;
pub mod nets;
pub mod overlay;
pub mod scene;
pub mod text;
pub mod update;
pub mod view;
pub mod zone_display;

pub use aa::{Antialiasing, PREF_ANTIALIASING};
pub use classes::{ClassStyle, ClassTable, FillMode, ObjectClass};
pub use composite::{CompositeLayerParam, CompositeParams, LayerCache, PassStats};
pub use cull::DrawStats;
pub use gpu::{Gpu, GpuError, GpuScene, Target};
pub use nets::{GpuNetTable, NetStyle, NetTable};
pub use scene::{Scene, SceneLayer};
pub use view::{Image, LayerFilter, TokenModel, View, ViewRequest};
pub use zone_display::{ZoneDisplay, ZoneDisplayMode, ZoneHatchStyle};
