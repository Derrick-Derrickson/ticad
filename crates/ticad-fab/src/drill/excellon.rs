//! Excellon NC drill file generator reading from [`super::DrillTable`]
//! (REQ_OUT_018, REQ_OUT_021, ARCH_OUT_003).

use std::fmt::Write as _;

use crate::drill::spans::generate_drill_files;
use crate::drill::{BackDrillInfo, DrillHit, DrillTable, DrillTool};
use crate::drill_cbore::excellon_comment;
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::origin::{relative_point, resolve_drill_origin, OutputOrigin};
use ticad_model::padstack::Face;
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::Board;

/// Coordinate units for Excellon output (REQ_OUT_018).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExcellonUnits {
    #[default]
    Mm,
    Inch,
}

/// Zero suppression mode for Excellon coordinates (REQ_OUT_018).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ZeroSuppression {
    /// Explicit decimal point, shortest decimal with no trailing zeros (default, matches stage 1).
    /// Note: when an explicit `coordinate_format` is set in this mode, `decimal_digits` controls
    /// rounding precision, `integer_digits` does not cap values, and the header omits the mask.
    #[default]
    Decimal,
    /// Leading zeros suppressed, trailing zeros kept (`TZ` in Excellon header).
    SuppressLeading,
    /// Trailing zeros suppressed, leading zeros kept (`LZ` in Excellon header).
    SuppressTrailing,
    /// No zero suppression; all integer and decimal digits emitted.
    KeepZeros,
}

/// Output mode for oval holes and slots in Excellon drill files (REQ_OUT_023).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SlotMode {
    /// Drilled slot command `X..Y..G85X..Y..` (default, matches stage 1).
    #[default]
    DrilledG85,
    /// Routed path commands `G00`, `M15`, `G01`, `M16`.
    Routed,
}

impl SlotMode {
    /// Parse a `slot_mode` setting (`"g85"` / `"drill"` or `"route"` / `"routed"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "g85" | "drill" | "drilled" => Ok(Self::DrilledG85),
            "route" | "routed" => Ok(Self::Routed),
            _ => Err(format!(
                "unknown slot_mode `{s}` (expected g85 or route)"
            )),
        }
    }
}

/// Coordinate format (integer and decimal digit counts) for Excellon coordinates (REQ_OUT_018).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoordinateFormat {
    pub integer_digits: u8,
    pub decimal_digits: u8,
}

impl CoordinateFormat {
    /// Default coordinate format for the given unit (`3.3` for mm, `2.4` for inch).
    pub fn default_for(units: ExcellonUnits) -> Self {
        match units {
            ExcellonUnits::Mm => Self {
                integer_digits: 3,
                decimal_digits: 3,
            },
            ExcellonUnits::Inch => Self {
                integer_digits: 2,
                decimal_digits: 4,
            },
        }
    }

    /// Parse a coordinate format string such as `"3.3"`, `"2.4"`, `"4.6"`, or `"3:3"`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let sep = if s.contains('.') { '.' } else { ':' };
        let (int_s, dec_s) = s
            .split_once(sep)
            .ok_or_else(|| format!("invalid coordinate_format `{s}`: expected `<int>.<dec>`"))?;
        let integer_digits: u8 = int_s
            .parse()
            .map_err(|_| format!("invalid integer digit count in coordinate_format `{s}`"))?;
        let decimal_digits: u8 = dec_s
            .parse()
            .map_err(|_| format!("invalid decimal digit count in coordinate_format `{s}`"))?;
        if !(1..=6).contains(&integer_digits) || !(1..=6).contains(&decimal_digits) {
            return Err(format!(
                "coordinate_format `{s}` digit counts must each be between 1 and 6"
            ));
        }
        Ok(Self {
            integer_digits,
            decimal_digits,
        })
    }
}

/// Settings for [`ExcellonGenerator`].
#[derive(Clone, Debug, PartialEq)]
pub struct ExcellonSettings {
    /// Emit only PTH (`Some(true)`), only NPTH (`Some(false)`), or both (`None`).
    pub plated: Option<bool>,
    /// Merge plated and non-plated holes into one file (`{name}.drl`).
    pub merge_pth_npth: bool,
    /// Plating allowance in nm added to finished size for plated holes.
    pub plating_allowance_nm: Nm,
    /// Coordinate origin mode.
    pub origin: OutputOrigin,
    /// Coordinate units: millimetre or inch.
    pub units: ExcellonUnits,
    /// Zero suppression mode.
    pub zero_suppression: ZeroSuppression,
    /// Coordinate format; `None` uses the unit default (`3.3` mm, `2.4` inch).
    pub coordinate_format: Option<CoordinateFormat>,
    /// Slot output mode (G85 drilled slot or routed path).
    pub slot_mode: SlotMode,
    /// Optional output label.
    pub name: Option<String>,
}

impl Default for ExcellonSettings {
    fn default() -> Self {
        Self {
            plated: None,
            merge_pth_npth: false,
            plating_allowance_nm: 0,
            origin: OutputOrigin::Absolute,
            units: ExcellonUnits::Mm,
            zero_suppression: ZeroSuppression::Decimal,
            coordinate_format: None,
            slot_mode: SlotMode::DrilledG85,
            name: None,
        }
    }
}

impl ExcellonSettings {
    /// Parse [`ExcellonSettings`] from validated framework [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let mut out = Self {
            plated: settings.get_bool("plated"),
            merge_pth_npth: settings.get_bool("merge_pth_npth").unwrap_or(false),
            plating_allowance_nm: settings
                .get_float("plating_allowance")
                .map(|mm| (mm * 1_000_000.0).round() as Nm)
                .unwrap_or(0),
            origin: OutputOrigin::from_settings(settings)?,
            name: settings.get_str("name").map(str::to_string),
            ..Self::default()
        };

        if let Some(u) = settings.get_str("units") {
            out.units = match u.to_ascii_lowercase().as_str() {
                "mm" | "millimetre" | "millimeter" | "metric" => ExcellonUnits::Mm,
                "inch" | "in" | "imperial" => ExcellonUnits::Inch,
                _ => return Err(format!("setting `units`: unknown Excellon units `{u}` (expected mm or inch)")),
            };
        }

        if let Some(z) = settings.get_str("zero_suppression") {
            out.zero_suppression = match z.to_ascii_lowercase().as_str() {
                "decimal" => ZeroSuppression::Decimal,
                "leading" | "suppress_leading" | "tz" => ZeroSuppression::SuppressLeading,
                "trailing" | "suppress_trailing" | "lz" => ZeroSuppression::SuppressTrailing,
                "none" | "keep" | "keep_zeros" => ZeroSuppression::KeepZeros,
                _ => {
                    return Err(format!(
                        "unknown zero_suppression `{z}` (expected decimal, leading, trailing, or none)"
                    ))
                }
            };
        }

        if let Some(cf) = settings.get_str("coordinate_format") {
            out.coordinate_format = Some(CoordinateFormat::parse(cf)?);
        }

        if let Some(sm) = settings.get_str("slot_mode") {
            out.slot_mode = SlotMode::parse(sm)?;
        }

        Ok(out)
    }
}

/// Excellon drill file generator (PTH and NPTH, separate or merged).
pub struct ExcellonGenerator;

impl Generator for ExcellonGenerator {
    fn id(&self) -> &str {
        "excellon"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field("plated", SettingKind::Bool, "Emit only PTH (true) or NPTH (false); omit for both")
            .field(
                "merge_pth_npth",
                SettingKind::Bool,
                "Merge plated and non-plated holes into one drill file",
            )
            .field(
                "plating_allowance",
                SettingKind::Float,
                "Plating allowance in mm added to finished size for plated holes",
            )
            .field("origin", SettingKind::Text, "Coordinate origin: absolute (default), user, drill, or aux")
            .field("units", SettingKind::Text, "Coordinate units: mm (default) or inch")
            .field(
                "zero_suppression",
                SettingKind::Text,
                "Zero suppression: decimal (default), leading, trailing, or none",
            )
            .field(
                "coordinate_format",
                SettingKind::Text,
                "Coordinate digit format (e.g. 3.3 for mm, 2.4 for inch)",
            )
            .field(
                "slot_mode",
                SettingKind::Text,
                "Slot output mode: g85 (default) or route",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let b = &snapshot.board;
        let name = &snapshot.name;
        let parsed = ExcellonSettings::from_settings(settings)?;
        let origin = resolve_drill_origin(b, parsed.origin);

        for (file, text) in generate_drill_files(b, name, origin, &parsed)? {
            sink.push_text(file, text);
        }
        Ok(())
    }
}

/// Excellon drill file (plated or non-plated holes), reading from [`DrillTable`].
pub fn excellon(b: &Board, plated: bool) -> String {
    excellon_with_allowance(b, plated, 0)
}

/// Excellon drill file (plated or non-plated holes) with a plating allowance (in nm) added to
/// finished sizes for plated tools, using the absolute origin `(0, 0)`.
pub fn excellon_with_allowance(b: &Board, plated: bool, plating_allowance: Nm) -> String {
    excellon_with_origin(b, plated, plating_allowance, Point::ZERO)
}

/// Excellon drill file (plated or non-plated holes) with a plating allowance (in nm) and
/// coordinate `origin` (in model coordinates, top-view, Y down).
///
/// Coordinates are written in top-view millimetres with **Y increasing upward** (`-(p.y - origin.y)`).
///
/// Tool numbers (`T1`, `T2`, ...) match [`DrillTool::number`](super::DrillTool::number) from
/// [`DrillTable`] in every file (PTH, NPTH, and merged), per `ARCH_OUT_003`.
pub fn excellon_with_origin(b: &Board, plated: bool, plating_allowance: Nm, origin: Point) -> String {
    let settings = ExcellonSettings {
        plating_allowance_nm: plating_allowance,
        ..ExcellonSettings::default()
    };
    render_excellon(b, Some(plated), origin, &settings)
        .expect("default decimal format cannot overflow")
}

/// Render an Excellon drill file from [`DrillTable`] for `filter` (`Some(true)` = PTH,
/// `Some(false)` = NPTH, `None` = merged PTH + NPTH).
///
/// Emits [`DrillTool::number`] for every tool so tool numbers are consistent across all drill
/// outputs (`ARCH_OUT_003`). Returns an error if a coordinate overflows `integer_digits` in a
/// fixed-width zero-suppression mode.
pub fn render_excellon(
    b: &Board,
    filter: Option<bool>,
    origin: Point,
    settings: &ExcellonSettings,
) -> Result<String, String> {
    let table = DrillTable::from_board(b, settings.plating_allowance_nm);
    let tools: Vec<&DrillTool> = table
        .tools()
        .iter()
        .filter(|tool| tool.back_drill.is_none() && tool.post_machining.is_none())
        .filter(|tool| filter.is_none_or(|plated| tool.plated == plated))
        .collect();

    let n_copper = b.copper_stack().len();
    let file_function = match filter {
        Some(true) => format!("Plated,1,{n_copper},PTH"),
        Some(false) => format!("NonPlated,1,{n_copper},PTH"),
        None => format!("MixedPlating,1,{n_copper}"),
    };
    render_excellon_tools(&tools, &file_function, filter.is_none(), None, origin, settings)
}

/// Render an Excellon drill file for an explicit slice of [`DrillTool`]s.
pub(crate) fn render_excellon_tools(
    tools: &[&DrillTool],
    file_function: &str,
    emit_aper_plating: bool,
    span_comment: Option<&str>,
    origin: Point,
    settings: &ExcellonSettings,
) -> Result<String, String> {
    let fmt = settings
        .coordinate_format
        .unwrap_or_else(|| CoordinateFormat::default_for(settings.units));
    let use_default_mm = settings.coordinate_format.is_none();

    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{file_function}");
    if let Some(span) = span_comment {
        let _ = writeln!(s, "; Span: {span}");
    }
    s.push_str("FMAT,2\n");
    let _ = writeln!(
        s,
        "{}",
        header_format_line(settings.units, settings.zero_suppression, fmt)
    );
    for tool in tools {
        if emit_aper_plating {
            let aper = if tool.plated { "Plated" } else { "NonPlated" };
            let _ = writeln!(s, "; #@! TA.AperFunction,{aper}");
        }
        if let Some(bd) = &tool.back_drill {
            let _ = writeln!(s, "{}", format_backdrill_comment(tool.number, bd, settings.units));
        }
        if let Some(post) = &tool.post_machining {
            let _ = writeln!(s, "{}", excellon_comment(tool.number, tool.finished_size, post, settings.units));
        }
        let diam = fmt_tool_diameter(tool.tool_size, settings.units);
        let controlled_depth = tool.back_drill.as_ref().and_then(|bd| bd.depth);
        match controlled_depth.or(tool.post_machining.map(|p| p.depth)) {
            Some(depth) => {
                let z = fmt_tool_diameter(depth, settings.units);
                let _ = writeln!(s, "T{}C{diam}Z{z}", tool.number);
            }
            None => {
                let _ = writeln!(s, "T{}C{diam}", tool.number);
            }
        }
    }
    s.push_str("%\nG90\nG05\n");

    let f = |n: Nm| fmt_coord(n, settings.units, settings.zero_suppression, fmt, use_default_mm);
    let mut in_route_mode = false;
    for tool in tools {
        let mut hits: Vec<&DrillHit> = tool.hits.iter().collect();
        hits.sort_by_key(|h| h.order);
        let _ = writeln!(s, "T{}", tool.number);
        for hit in hits {
            match hit.slot {
                None => {
                    if in_route_mode {
                        s.push_str("G05\n");
                        in_route_mode = false;
                    }
                    let rel = relative_point(hit.pos, origin);
                    let _ = writeln!(s, "X{}Y{}", f(rel.x)?, f(-rel.y)?);
                }
                Some((a, e)) => {
                    let ra = relative_point(a, origin);
                    let re = relative_point(e, origin);
                    match settings.slot_mode {
                        SlotMode::DrilledG85 => {
                            let _ = writeln!(
                                s,
                                "X{}Y{}G85X{}Y{}",
                                f(ra.x)?,
                                f(-ra.y)?,
                                f(re.x)?,
                                f(-re.y)?
                            );
                        }
                        SlotMode::Routed => {
                            let _ = writeln!(s, "G00X{}Y{}", f(ra.x)?, f(-ra.y)?);
                            s.push_str("M15\n");
                            let _ = writeln!(s, "G01X{}Y{}", f(re.x)?, f(-re.y)?);
                            s.push_str("M16\n");
                            in_route_mode = true;
                        }
                    }
                }
            }
        }
    }
    s.push_str("M30\n");
    Ok(s)
}

fn format_backdrill_comment(tool_number: usize, bd: &BackDrillInfo, units: ExcellonUnits) -> String {
    let face = match bd.face {
        Face::Top => "Top",
        Face::Bottom => "Bottom",
    };
    let unit_label = match units {
        ExcellonUnits::Mm => "mm",
        ExcellonUnits::Inch => "in",
    };
    let mut parts = vec![format!("face={face}")];
    if let Some(layer) = &bd.stop_layer {
        parts.push(format!("must-not-cut layer={layer}"));
    }
    if let Some(depth) = bd.depth {
        parts.push(format!("depth={} {unit_label}", fmt_tool_diameter(depth, units)));
    }
    if let Some(stub) = bd.stub {
        parts.push(format!("stub={} {unit_label}", fmt_tool_diameter(stub, units)));
    }
    format!("; Back-drill T{tool_number}: {}", parts.join(", "))
}

pub(crate) fn header_format_line(
    units: ExcellonUnits,
    zero: ZeroSuppression,
    fmt: CoordinateFormat,
) -> String {
    let unit_str = match units {
        ExcellonUnits::Mm => "METRIC",
        ExcellonUnits::Inch => "INCH",
    };
    let mask = format!(
        "{}.{}",
        "0".repeat(fmt.integer_digits as usize),
        "0".repeat(fmt.decimal_digits as usize)
    );
    match zero {
        ZeroSuppression::Decimal => unit_str.to_string(),
        ZeroSuppression::SuppressLeading => format!("{unit_str},TZ,{mask}"),
        ZeroSuppression::SuppressTrailing => format!("{unit_str},LZ,{mask}"),
        ZeroSuppression::KeepZeros => format!("{unit_str},{mask}"),
    }
}

fn scale_nm(val_nm: Nm, units: ExcellonUnits, dec_digits: u8) -> i128 {
    let denom: i128 = match units {
        ExcellonUnits::Mm => 1_000_000,
        ExcellonUnits::Inch => 25_400_000,
    };
    let scale = 10i128.pow(dec_digits as u32);
    let abs_scaled = (val_nm.unsigned_abs() as i128 * scale + denom / 2) / denom;
    if val_nm < 0 {
        -abs_scaled
    } else {
        abs_scaled
    }
}

fn fmt_decimal_scaled(scaled: i128, dec_digits: u8) -> String {
    if scaled == 0 {
        return "0".to_string();
    }
    let neg = scaled < 0;
    let abs = scaled.unsigned_abs();
    let scale = 10u128.pow(dec_digits as u32);
    let int_part = abs / scale;
    let frac_part = abs % scale;
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&int_part.to_string());
    if frac_part != 0 {
        let f = format!("{frac_part:0width$}", width = dec_digits as usize);
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s
}

pub(crate) fn fmt_tool_diameter(tool_size: Nm, units: ExcellonUnits) -> String {
    match units {
        ExcellonUnits::Mm => fmt_mm(tool_size),
        ExcellonUnits::Inch => fmt_decimal_scaled(scale_nm(tool_size, ExcellonUnits::Inch, 6), 6),
    }
}

pub(crate) fn fmt_coord(
    val_nm: Nm,
    units: ExcellonUnits,
    zero: ZeroSuppression,
    fmt: CoordinateFormat,
    use_default_mm: bool,
) -> Result<String, String> {
    if zero == ZeroSuppression::Decimal && units == ExcellonUnits::Mm && use_default_mm {
        return Ok(fmt_mm(val_nm));
    }
    let scaled = scale_nm(val_nm, units, fmt.decimal_digits);
    if zero != ZeroSuppression::Decimal {
        let total_digits = fmt.integer_digits as u32 + fmt.decimal_digits as u32;
        let limit = 10u128.pow(total_digits);
        if scaled.unsigned_abs() >= limit {
            let unit_label = match units {
                ExcellonUnits::Mm => "mm",
                ExcellonUnits::Inch => "inch",
            };
            return Err(format!(
                "coordinate {val_nm} nm overflows {}.{} {unit_label} format (max < 10^{} {unit_label}); set `coordinate_format` with more integer digits",
                fmt.integer_digits, fmt.decimal_digits, fmt.integer_digits
            ));
        }
    }
    Ok(match zero {
        ZeroSuppression::Decimal => fmt_decimal_scaled(scaled, fmt.decimal_digits),
        ZeroSuppression::SuppressLeading => scaled.to_string(),
        ZeroSuppression::KeepZeros => {
            let total = fmt.integer_digits as usize + fmt.decimal_digits as usize;
            if scaled < 0 {
                format!("-{:0total$}", scaled.unsigned_abs())
            } else {
                format!("{:0total$}", scaled.unsigned_abs())
            }
        }
        ZeroSuppression::SuppressTrailing => {
            let dec = fmt.decimal_digits as usize;
            let total = fmt.integer_digits as usize + dec;
            let digits = format!("{:0total$}", scaled.unsigned_abs());
            let int_len = digits.len() - dec;
            let int_part = &digits[..int_len];
            let frac_part = digits[int_len..].trim_end_matches('0');
            if scaled < 0 {
                format!("-{int_part}{frac_part}")
            } else {
                format!("{int_part}{frac_part}")
            }
        }
    })
}
