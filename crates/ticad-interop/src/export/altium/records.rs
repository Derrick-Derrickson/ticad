//! Formatting helpers for Altium Designer ASCII `.PcbDoc` records.

use std::fmt::Write;
use ticad_model::{Board, LayerId, Nm, PadShape, Point};

use crate::import::altium::{ALTIUM_LAYER_PREFIX, ALTIUM_PLANE_NET_PREFIX};

/// Convert a ticad board coordinate (Y-down) into Altium `(x_nm, y_nm)` (Y-up)
/// with an optional workspace translation `(dx, dy)` in Altium Y-up space.
#[inline]
pub fn from_board_pt_offset(pt: Point, offset: (Nm, Nm)) -> (Nm, Nm) {
    (
        pt.x.saturating_add(offset.0),
        pt.y.saturating_neg().saturating_add(offset.1),
    )
}

/// Convert a ticad board coordinate (Y-down) into Altium `(x_nm, y_nm)` (Y-up).
#[inline]
pub fn from_board_pt(pt: Point) -> (Nm, Nm) {
    from_board_pt_offset(pt, (0, 0))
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

const MECHANICAL_NAMES: [&str; 32] = [
    "MECHANICAL1", "MECHANICAL2", "MECHANICAL3", "MECHANICAL4", "MECHANICAL5", "MECHANICAL6",
    "MECHANICAL7", "MECHANICAL8", "MECHANICAL9", "MECHANICAL10", "MECHANICAL11", "MECHANICAL12",
    "MECHANICAL13", "MECHANICAL14", "MECHANICAL15", "MECHANICAL16", "MECHANICAL17",
    "MECHANICAL18", "MECHANICAL19", "MECHANICAL20", "MECHANICAL21", "MECHANICAL22",
    "MECHANICAL23", "MECHANICAL24", "MECHANICAL25", "MECHANICAL26", "MECHANICAL27",
    "MECHANICAL28", "MECHANICAL29", "MECHANICAL30", "MECHANICAL31", "MECHANICAL32",
];

/// Mechanical layer numbers [`layer_to_altium_name`] gives ticad's named non-copper layers.
const FIXED_MECHANICAL: [usize; 11] = [1, 2, 3, 4, 5, 6, 7, 13, 14, 15, 16];

/// The Altium mechanical layer a user layer was imported from, if recorded.
fn imported_mechanical(board: &Board, layer: LayerId) -> Option<usize> {
    let v = board.vars.user.get(&format!("{ALTIUM_LAYER_PREFIX}{}", layer.name()))?;
    let n = v.strip_prefix("MECHANICAL")?.parse::<usize>().ok()?;
    (1..=32).contains(&n).then_some(n)
}

const MID_NAMES: [&str; 30] = [
    "MID1", "MID2", "MID3", "MID4", "MID5", "MID6", "MID7", "MID8", "MID9", "MID10", "MID11", "MID12",
    "MID13", "MID14", "MID15", "MID16", "MID17", "MID18", "MID19", "MID20", "MID21", "MID22", "MID23",
    "MID24", "MID25", "MID26", "MID27", "MID28", "MID29", "MID30",
];

const PLANE_NAMES: [&str; 16] = [
    "PLANE1", "PLANE2", "PLANE3", "PLANE4", "PLANE5", "PLANE6", "PLANE7", "PLANE8", "PLANE9",
    "PLANE10", "PLANE11", "PLANE12", "PLANE13", "PLANE14", "PLANE15", "PLANE16",
];

/// An inner copper layer as Altium has it: a Mid (signal) layer or an internal plane, numbered
/// from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltiumInner {
    Mid(u8),
    Plane(u8),
}

/// The inner copper layer is typed `power` in the board's layer list and was imported from an
/// Altium internal plane, so it is written as one.
pub fn is_power_layer(board: &Board, layer: LayerId) -> bool {
    layer.is_copper()
        && layer != LayerId::F_CU
        && layer != LayerId::B_CU
        && board.layers.iter().any(|d| d.id == layer && d.kind == "power")
        // Only planes imported from Altium: a ticad power layer is positive copper, which a
        // negative plane would fill wherever no zone is.
        && board.vars.user.contains_key(&format!("{ALTIUM_PLANE_NET_PREFIX}{}", layer.name()))
}

/// The board's inner `power` layers imported from Altium internal planes, which are written
/// as internal planes again, top to bottom; at most 16 (Altium's limit), the rest stay
/// signal layers.
pub fn altium_plane_layers(board: &Board) -> Vec<LayerId> {
    board.copper_stack().into_iter().filter(|&l| is_power_layer(board, l)).take(16).collect()
}

/// The Altium Mid layer or internal plane an inner copper layer is written as. Inner layers
/// typed `power` are internal planes, the others Mid layers, each numbered top to bottom. A
/// layer missing from the board's copper stack is a Mid layer numbered after the stack's own.
pub fn altium_inner_layer(board: &Board, layer: LayerId) -> Option<AltiumInner> {
    let own = inner_copper_index(layer).filter(|n| (1..=30).contains(n))?;
    let (mut mid, mut plane) = (0u8, 0u8);
    for l in board.copper_stack() {
        if l == LayerId::F_CU || l == LayerId::B_CU {
            continue;
        }
        if is_power_layer(board, l) && plane < 16 {
            plane += 1;
            if l == layer {
                return Some(AltiumInner::Plane(plane));
            }
        } else {
            mid += 1;
            if l == layer {
                return (mid <= 30).then_some(AltiumInner::Mid(mid));
            }
        }
    }
    // Numbered after the stack's Mid layers so it cannot take one of their numbers.
    let n = mid.saturating_add(own);
    (n <= 30).then_some(AltiumInner::Mid(n))
}

/// [`layer_to_v7_id`] on `board`, where an inner layer can be an internal plane.
pub fn board_layer_to_v7_id(board: &Board, layer: LayerId) -> Option<u32> {
    match altium_inner_layer(board, layer) {
        Some(AltiumInner::Mid(n)) => Some(0x0100_0001 + u32::from(n)),
        Some(AltiumInner::Plane(n)) => Some(0x0101_0000 + u32::from(n)),
        None => layer_to_v7_id(layer),
    }
}

/// [`layer_to_legacy_number`] on `board`: internal planes are 39 to 54.
pub fn board_layer_to_legacy_number(board: &Board, layer: LayerId) -> Option<u8> {
    match altium_inner_layer(board, layer) {
        Some(AltiumInner::Mid(n)) => Some(n + 1),
        Some(AltiumInner::Plane(n)) => Some(38 + n),
        None => layer_to_legacy_number(layer),
    }
}

/// Altium's default display name of a layer on `board` (`Mid-Layer 2`, `Internal Plane 1`).
pub fn board_layer_display_name(board: &Board, layer: LayerId) -> String {
    match altium_inner_layer(board, layer) {
        Some(AltiumInner::Mid(n)) => format!("Mid-Layer {n}"),
        Some(AltiumInner::Plane(n)) => format!("Internal Plane {n}"),
        None => altium_stack_display_name(&layer.name()),
    }
}

/// Map a ticad [`LayerId`] to its Altium ASCII layer name on `board`. Layers imported from
/// Altium mechanical or drill layers go back there; other user layers get distinct free
/// mechanical layers in layer order (MECHANICAL8 first).
pub fn board_layer_to_altium_name(board: &Board, layer: LayerId) -> Option<&'static str> {
    if let Some(n) = imported_mechanical(board, layer) {
        return Some(MECHANICAL_NAMES[n - 1]);
    }
    if !layer.is_copper() {
        match board.vars.user.get(&format!("{ALTIUM_LAYER_PREFIX}{}", layer.name())).map(String::as_str) {
            Some("DRILLDRAWING") => return Some("DRILLDRAWING"),
            Some("DRILLGUIDE") => return Some("DRILLGUIDE"),
            _ => {}
        }
    }
    match altium_inner_layer(board, layer) {
        Some(AltiumInner::Mid(n)) => return Some(MID_NAMES[usize::from(n) - 1]),
        Some(AltiumInner::Plane(n)) => return Some(PLANE_NAMES[usize::from(n) - 1]),
        None => {}
    }
    if layer.is_copper() || layer.0 < LayerId::RESCUE.0 {
        return layer_to_altium_name(layer);
    }
    let mut user: Vec<LayerId> = board
        .layers
        .iter()
        .map(|l| l.id)
        .filter(|id| id.0 >= LayerId::RESCUE.0 && !id.is_copper())
        .collect();
    user.sort_unstable();
    user.dedup();
    let claimed: Vec<usize> = user.iter().filter_map(|&id| imported_mechanical(board, id)).collect();
    let unnamed: Vec<LayerId> = user
        .into_iter()
        .filter(|&id| imported_mechanical(board, id).is_none())
        .collect();
    let pos = unnamed
        .iter()
        .position(|&id| id == layer)
        .unwrap_or_else(|| unnamed.len() + usize::from((layer.0 - LayerId::RESCUE.0) / 2));
    (8..=32)
        .chain(1..8)
        .filter(|n| !FIXED_MECHANICAL.contains(n) && !claimed.contains(n))
        .nth(pos)
        .map(|n| MECHANICAL_NAMES[n - 1])
        .or(Some("MECHANICAL8"))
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

/// Map a ticad stack layer name (e.g. `"F.Cu"`) to Altium's display name (e.g. `"Top Layer"`).
pub fn altium_stack_display_name(name: &str) -> String {
    match name {
        "F.Cu" | "TOP" => "Top Layer".to_owned(),
        "B.Cu" | "BOTTOM" => "Bottom Layer".to_owned(),
        "F.SilkS" | "F.Silkscreen" | "TOPOVERLAY" => "Top Overlay".to_owned(),
        "B.SilkS" | "B.Silkscreen" | "BOTTOMOVERLAY" => "Bottom Overlay".to_owned(),
        "F.Mask" | "TOPSOLDER" => "Top Solder".to_owned(),
        "B.Mask" | "BOTTOMSOLDER" => "Bottom Solder".to_owned(),
        "F.Paste" | "TOPPASTE" => "Top Paste".to_owned(),
        "B.Paste" | "BOTTOMPASTE" => "Bottom Paste".to_owned(),
        other => {
            if let Some(rest) = other.strip_prefix("In").and_then(|s| s.strip_suffix(".Cu"))
                && let Ok(n) = rest.parse::<u8>()
            {
                return format!("Mid-Layer {n}");
            }
            if let Some(rest) = other.strip_prefix("MID")
                && let Ok(n) = rest.parse::<u8>()
            {
                return format!("Mid-Layer {n}");
            }
            other.to_owned()
        }
    }
}

/// Map a ticad [`LayerId`] to Altium's legacy 1-based layer number for `LAYERnNAME` Board records.
pub fn layer_to_legacy_number(layer: LayerId) -> Option<u8> {
    if layer == LayerId::F_CU {
        Some(1)
    } else if layer == LayerId::B_CU {
        Some(32)
    } else if let Some(idx) = inner_copper_index(layer)
        && (1..=30).contains(&idx)
    {
        Some(idx + 1)
    } else if layer == LayerId::F_SILKS {
        Some(33)
    } else if layer == LayerId::B_SILKS {
        Some(34)
    } else if layer == LayerId::F_PASTE {
        Some(35)
    } else if layer == LayerId::B_PASTE {
        Some(36)
    } else if layer == LayerId::F_MASK {
        Some(37)
    } else if layer == LayerId::B_MASK {
        Some(38)
    } else {
        None
    }
}

/// Generate a deterministic `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` GUID from `seed`.
pub fn deterministic_guid(seed: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in seed.as_bytes() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x1000_0000_01b3);
        h2 = h2.wrapping_mul(0x1000_0000_01b3) ^ (b as u64);
    }
    let a = (h1 >> 32) as u32;
    let b = ((h1 >> 16) & 0xffff) as u16;
    let c = ((h1 & 0x0fff) as u16) | 0x4000;
    let d = (((h2 >> 48) & 0x3fff) as u16) | 0x8000;
    let e = h2 & 0xffff_ffff_ffff;
    format!("{{{a:08X}-{b:04X}-{c:04X}-{d:04X}-{e:012X}}}")
}

/// Generate a deterministic 8-letter Altium `UNIQUEID` (`A`..`Z`) from `seed`.
pub fn deterministic_altium_unique_id(seed: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in seed.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    let mut out = String::with_capacity(8);
    for _ in 0..8 {
        let ch = (b'A' + (h % 26) as u8) as char;
        out.push(ch);
        h = h.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (h >> 17);
    }
    out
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
    ///
    /// `LAYER` on mechanical layer 17 or above is written as Altium does: `LAYER=MECHANICAL16`
    /// with the real layer in `LAYER_V7`.
    pub fn kv(&mut self, key: &str, val: &str) {
        if key == "LAYER"
            && let Some(n) = val.strip_prefix("MECHANICAL").and_then(|n| n.parse::<u32>().ok())
            && n > 16
        {
            let _ = write!(self.buf, "|LAYER=MECHANICAL16|LAYER_V7={val}");
            return;
        }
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

    /// Finish the record with `\r\n` and append it to `out`.
    ///
    /// Altium Designer separates ASCII records with CRLF. A bare CR inside a record only
    /// continues it (see [`RecordBuilder::finish_continued`]); a file whose records end in a
    /// bare CR is read by Altium as one long Board record and loses every primitive.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.buf.push_str("\r\n");
        out.extend_from_slice(self.buf.as_bytes());
    }

    /// Finish one part of a record that continues on the next line, ending it with a bare CR.
    ///
    /// Altium splits the long Board record into parts, each starting `|RECORD=Board|` and ending
    /// in a bare CR; only the last part ends in CRLF.
    pub fn finish_continued(mut self, out: &mut Vec<u8>) {
        self.buf.push('\r');
        out.extend_from_slice(self.buf.as_bytes());
    }
}
