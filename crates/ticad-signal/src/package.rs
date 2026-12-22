//! Pad package (pad-to-die) length and delay (REQ_RTE_072, ARCH_SIG_001, ARCH_MODEL_003).
//!
//! A pad may carry the length of the bond path inside its package (KiCad `die_length`), a
//! delay for it (KiCad `die_delay`), or both. The package term of a net or of a path between two
//! pins is the sum over the pads concerned. A pad's own delay is used as given; where only a
//! length is given the delay comes from the board's package velocity (`LayerStack::package_er_eff`,
//! FR4 by default). A pad with neither property contributes nothing.
//!
//! Each pad is converted to integer femtoseconds on its own and the integers are summed, so the
//! total does not depend on the order of the pads.

use std::ops::Add;

use ticad_model::stack::LayerStack;
use ticad_model::{Nm, Pad};

use crate::delay::{Fs, Velocity, DEFAULT_ER};

/// Package length and delay of one pad, or the sum of several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub length: Nm,
    pub delay_fs: Fs,
}

impl Add for Package {
    type Output = Package;

    fn add(self, o: Package) -> Package {
        Package { length: self.length + o.length, delay_fs: self.delay_fs + o.delay_fs }
    }
}

/// Propagation velocity of the package path: the board setting, else the FR4 default.
pub fn package_velocity(stack: &LayerStack) -> Velocity {
    Velocity::from_er_eff(stack.package_er_eff.unwrap_or(DEFAULT_ER))
}

/// The package term of one pad; zero when the pad has no package properties.
pub fn pad_package(stack: &LayerStack, pad: &Pad) -> Package {
    let length = pad.pad_to_die.unwrap_or(0);
    let delay_fs = match (pad.pad_to_die_delay, pad.pad_to_die) {
        (Some(d), _) => d,
        (None, Some(len)) => package_velocity(stack).delay_fs(len),
        (None, None) => 0,
    };
    Package { length, delay_fs }
}
