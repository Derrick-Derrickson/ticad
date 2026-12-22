//! Signal integrity and net metrics (ARCH_SIG_001).

pub mod delay;
pub mod metrics;
pub mod package;

pub use delay::{velocity, Fs, Velocity};
pub use package::{pad_package, package_velocity, Package};
pub use metrics::{track_length, MetricsCache, NetMetrics, PinId};
