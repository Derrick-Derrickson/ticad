//! Signal integrity and net metrics (ARCH_SIG_001).

pub mod metrics;

pub use metrics::{track_length, MetricsCache, NetMetrics, PinId};
