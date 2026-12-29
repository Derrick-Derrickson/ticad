//! Signal integrity and net metrics (ARCH_SIG_001) and calculators (ARCH_SIG_004).

pub mod analyses;
pub mod analysis;
pub mod calc;
pub mod delay;
pub mod extnet;
pub mod impedance;
pub mod metrics;
pub mod package;
pub mod pair;
pub mod profile;
pub mod refplane;
pub mod simconfig;
pub mod simsetup;

pub use delay::{velocity, Fs, Velocity};
pub use extnet::{Ambiguity, ExtNetConfig, ExtNetMetrics, ExtPath, ExtPathError, SeriesPart};
pub use impedance::{impedance, solve_width, Impedance, ImpedanceError, Ohms};
pub use package::{pad_package, package_velocity, Package};
pub use pair::{pair_profile, pair_profile_with, PairProfile, PairRun};
pub use profile::{solve_profile, ProfileCache, ProfileError, ProfileRow, ProfileSolution};
pub use refplane::{plane_net_at, reference_planes, ReferencePlane, ReferencePlanes};
pub use metrics::{track_length, MetricsCache, NetMetrics, PinId};
