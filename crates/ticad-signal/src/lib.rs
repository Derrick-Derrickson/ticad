//! Signal integrity and net metrics (ARCH_SIG_001).

pub mod delay;
pub mod metrics;

pub use delay::{velocity, Fs, Velocity};
pub use metrics::{track_length, MetricsCache, NetMetrics, PinId};
