//! Formatting helpers for Altium Designer ASCII `.PcbDoc` records.

use std::fmt::Write;
use ticad_model::{LayerId, Nm, PadShape, Point};

/// Convert a ticad board coordinate (Y-down) into Altium `(x_nm, y_nm)` (Y-up).
#[inline]
pub fn from_board_pt(pt: Point) -> (Nm, Nm) {
    (pt.x, pt.y.saturating_neg())
}

/// Format an integer nanometre length as an Altium `mil` string (`1 mil = 25,400 nm`).
pub fn nm_to_altium_mil(nm: Nm) -> String {
    // Round to 0.0001 mil (1 Altium internal unit = 2.54 nm).
    let num = (nm as i128).saturating_mul(50);
    let units = if num >= 0 {
        num.saturating_add(63) / 127
    } else {
        num.saturating_sub(63) / 127
    };
    if units == 0 {
        return "0mil".to_owned();
    }
    let sign = if units < 0 { "-" } else { "" };
    let mag = units.unsigned_abs();
    let whole = mag / 10_000;
    let frac = mag % 10_000;
    if frac == 0 {
        format!("{sign}{whole}mil")
    } else {
        let mut frac_str = format!("{frac:04}");
        while frac_str.ends_with('0') {
            frac_str.pop();
        }
        format!("{sign}{whole}.{frac_str}mil")
    }
}

/// Format a boolean in Altium ASCII style (`TRUE` / `FALSE`).
#[inline]
pub fn format_altium_bool(v: bool) -> &'static str {
    if v {
        "TRUE"
    } else {
        "FALSE"
    }
}

/// Format an angle in degrees in Altium's Delphi scientific notation
/// (e.g. ` 0.00000000000000E+0000`, ` 9.00000000000000E+0001`).
pub fn format_altium_angle(deg: f64) -> String {
    let v = if !deg.is_finite() { 0.0 } else { deg };
    let v = if v.abs() < 1e-12 { 0.0 } else { v };
    if v == 0.0 {
        return " 0.00000000000000E+0000".to_owned();
    }
    let sign = if v < 0.0 { '-' } else { ' ' };
    let mag = v.abs();
    let exp = mag.log10().floor() as i32;
    let mant = mag / 10f64.powi(exp);
    let exp_sign = if exp < 0 { '-' } else { '+' };
    format!("{sign}{mant:.14}E{exp_sign}{:04}", exp.unsigned_abs())
}

/// Sanitize a string value so it cannot break `|`-delimited single-line records.
pub fn sanitize_altium_value(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '|' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect()
}

fn inner_copper_index(layer: LayerId) -> Option<u8> {
    if layer.0 >= 4 && layer.0 <= 62 && layer.0.is_multiple_of(2) {
        Some(layer.0 / 2 - 1)
    } else {
        None
    }
}

/// Map a ticad [`LayerId`] to its canonical Altium ASCII layer name.
pub fn layer_to_altium_name(layer: LayerId) -> Option<&'static str> {
    if layer == LayerId::F_CU {
        return Some("TOP");
    }
    if layer == LayerId::B_CU {
        return Some("BOTTOM");
    }
    if let Some(idx) = inner_copper_index(layer) {
        return Some(match idx {
            1 => "MID1",
            2 => "MID2",
            3 => "MID3",
            4 => "MID4",
            5 => "MID5",
            6 => "MID6",
            7 => "MID7",
            8 => "MID8",
            9 => "MID9",
            10 => "MID10",
            11 => "MID11",
            12 => "MID12",
            13 => "MID13",
            14 => "MID14",
            15 => "MID15",
            16 => "MID16",
            17 => "MID17",
            18 => "MID18",
            19 => "MID19",
            20 => "MID20",
            21 => "MID21",
            22 => "MID22",
            23 => "MID23",
            24 => "MID24",
            25 => "MID25",
            26 => "MID26",
            27 => "MID27",
            28 => "MID28",
            29 => "MID29",
            30 => "MID30",
            _ => return None,
        });
    }
    if layer == LayerId::F_SILKS {
        Some("TOPOVERLAY")
    } else if layer == LayerId::B_SILKS {
        Some("BOTTOMOVERLAY")
    } else if layer == LayerId::F_MASK {
        Some("TOPSOLDER")
    } else if layer == LayerId::B_MASK {
        Some("BOTTOMSOLDER")
    } else if layer == LayerId::F_PASTE {
        Some("TOPPASTE")
    } else if layer == LayerId::B_PASTE {
        Some("BOTTOMPASTE")
    } else if layer == LayerId::EDGE_CUTS {
        Some("MECHANICAL1")
    } else if layer == LayerId::DWGS_USER {
        Some("MECHANICAL2")
    } else if layer == LayerId::CMTS_USER {
        Some("MECHANICAL3")
    } else if layer == LayerId::ECO1_USER {
        Some("MECHANICAL4")
    } else if layer == LayerId::ECO2_USER {
        Some("MECHANICAL5")
    } else if layer == LayerId::F_ADHES {
        Some("MECHANICAL6")
    } else if layer == LayerId::B_ADHES {
        Some("MECHANICAL7")
    } else if layer == LayerId::F_FAB {
        Some("MECHANICAL13")
    } else if layer == LayerId::B_FAB {
        Some("MECHANICAL14")
    } else if layer == LayerId::F_CRTYD {
        Some("MECHANICAL15")
    } else if layer == LayerId::B_CRTYD {
        Some("MECHANICAL16")
    } else if layer == LayerId::MARGIN {
        Some("KEEPOUT")
    } else if layer.0 >= 37 {
        Some("MECHANICAL8")
    } else {
        None
    }
}

/// Map a ticad [`LayerId`] to Altium's V7/V9 32-bit layer ID for stackup records.
pub fn layer_to_v7_id(layer: LayerId) -> Option<u32> {
    if layer == LayerId::F_CU {
        return Some(0x0100_0001);
    }
    if layer == LayerId::B_CU {
        return Some(0x0100_FFFF);
    }
    if let Some(idx) = inner_copper_index(layer)
        && (1..=30).contains(&idx)
    {
        return Some(0x0100_0000 + (idx as u32) + 1);
    }
    if layer == LayerId::F_SILKS {
        Some(0x0103_0006)
    } else if layer == LayerId::B_SILKS {
        Some(0x0103_0007)
    } else if layer == LayerId::F_PASTE {
        Some(0x0103_0008)
    } else if layer == LayerId::B_PASTE {
        Some(0x0103_0009)
    } else if layer == LayerId::F_MASK {
        Some(0x0103_000A)
    } else if layer == LayerId::B_MASK {
        Some(0x0103_000B)
    } else {
        None
    }
}

/// Map a ticad [`PadShape`] to an Altium ASCII pad shape string.
/// Returns `(shape_name, is_approximated)`.
pub fn pad_shape_to_altium(shape: &PadShape) -> (&'static str, bool) {
    match shape {
        PadShape::Circle | PadShape::Oval => ("ROUND", false),
        PadShape::Rect => ("RECTANGLE", false),
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => ("ROUNDEDRECTANGLE", false),
        PadShape::ChamferedRect { .. } | PadShape::Trapezoid { .. } | PadShape::Custom { .. } => {
            ("RECTANGLE", true)
        }
    }
}

/// Builder for a single `|KEY=VALUE|...` Altium ASCII record line.
pub struct RecordBuilder {
    buf: String,
}

impl RecordBuilder {
    /// Start a new record with `RECORD=<kind>`.
    pub fn new(kind: &str) -> Self {
        let mut buf = String::with_capacity(256);
        let _ = write!(buf, "|RECORD={kind}");
        Self { buf }
    }

    /// Append a raw key/value pair.
    pub fn kv(&mut self, key: &str, val: &str) {
        let clean = sanitize_altium_value(val);
        let _ = write!(self.buf, "|{key}={clean}");
    }

    /// Append a `mil` coordinate key/value pair.
    pub fn mil(&mut self, key: &str, nm: Nm) {
        let _ = write!(self.buf, "|{key}={}", nm_to_altium_mil(nm));
    }

    /// Append a boolean key/value pair (`TRUE`/`FALSE`).
    pub fn bool(&mut self, key: &str, v: bool) {
        let _ = write!(self.buf, "|{key}={}", format_altium_bool(v));
    }

    /// Append an integer key/value pair.
    pub fn int(&mut self, key: &str, v: impl std::fmt::Display) {
        let _ = write!(self.buf, "|{key}={v}");
    }

    /// Append an angle key/value pair in Altium scientific notation.
    pub fn angle(&mut self, key: &str, deg: f64) {
        let _ = write!(self.buf, "|{key}={}", format_altium_angle(deg));
    }

    /// Finish the record line with `\r\n` and append it to `out`.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.buf.push_str("\r\n");
        out.extend_from_slice(self.buf.as_bytes());
    }
}
