//! Display unit and precision as editor state (REQ_BRD_062, REQ_UI_070). Only text in and out
//! changes; stored geometry is always nanometres.

use std::sync::{Arc, Mutex};
use ticad_model::numeric::{LengthUnit, format_length, parse_length};

/// Unit and decimals used to read bare lengths and to write lengths in replies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayUnits {
    pub unit: LengthUnit,
    pub precision: u32,
}

impl Default for DisplayUnits {
    /// Millimetres, 6 decimals (exact to the nanometre), so scripts keep their meaning.
    fn default() -> Self {
        DisplayUnits { unit: LengthUnit::Mm, precision: 6 }
    }
}

impl DisplayUnits {
    pub fn new(unit: LengthUnit, precision: u32) -> DisplayUnits {
        DisplayUnits { unit, precision }
    }

    /// Text for a length, in the display unit.
    pub fn format(&self, nm: i64) -> String {
        format_length(nm, self.unit, self.precision)
    }

    /// Text for a coordinate pair, `x,y`.
    pub fn format_xy(&self, x: i64, y: i64) -> String {
        format!("{},{}", self.format(x), self.format(y))
    }

    /// Read a length; a bare number is in the display unit, a suffix overrides it.
    pub fn parse(&self, text: &str) -> Result<i64, String> {
        parse_length(text, self.unit).map_err(|e| e.to_string())
    }
}

/// Shared, switchable handle: the registry and the handlers it runs see the same value.
#[derive(Clone, Debug, Default)]
pub struct UnitsHandle(Arc<Mutex<DisplayUnits>>);

impl UnitsHandle {
    pub fn get(&self) -> DisplayUnits {
        *self.0.lock().unwrap()
    }
    pub fn set(&self, u: DisplayUnits) {
        *self.0.lock().unwrap() = u;
    }
}
