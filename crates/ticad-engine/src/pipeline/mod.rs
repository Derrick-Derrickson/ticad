//! Derived-data stages the engine registers with the session's pipeline (ARCH_CORE_003).

pub mod zones;

use std::sync::Arc;
use ticad_core::jobs::Jobs;
use ticad_core::pipeline::{Pipeline, Stage};
use ticad_core::Session;

/// Attach the engine's stages to `s`: they run on `jobs` after every commit from now on.
pub fn install(s: &mut Session, jobs: Arc<Jobs>) {
    let stages: Vec<Arc<dyn Stage>> = vec![Arc::new(zones::ZoneStage)];
    let p = Pipeline::new(jobs, s.latest(), stages).expect("engine stages form a valid pipeline");
    s.set_pipeline(Arc::new(p));
}
