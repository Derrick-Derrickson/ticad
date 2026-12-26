//! This module reads Excellon NC drill and route files (ARCH_OUT_010).
//!
//! Coordinates are integer nanometres in the file coordinate system, with Y up.
//! The input is untrusted, so [`parse`] never fails or panics.
//! Unreadable commands are reported by line in [`DrillFile::diagnostics`].

use crate::gerber_read::{decimal_to_nm, parse_attribute, report, Attribute, Diagnostic, MAX_NM};
use std::collections::BTreeMap;
use ticad_model::{Nm, Point};

/// This limits the hits, slots, and route segments of one file.
const MAX_OPERATIONS: usize = 4_000_000;
const MAX_TOOLS: usize = 10_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    Millimetre,
    /// This is the Excellon default for a file without a unit command.
    #[default]
    Inch,
}

/// This is the meaning of a coordinate written without a decimal point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zeros {
    /// The number is a plain decimal in the file units.
    Decimal,
    /// The writer omitted leading zeros (`TZ` in the header).
    #[default]
    LeadingOmitted,
    /// The writer omitted trailing zeros (`LZ` in the header).
    TrailingOmitted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub number: u32,
    pub diameter: Nm,
    /// The `TA.AperFunction` comment before the tool definition supplies these fields.
    pub function: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub tool: u32,
    pub at: Point,
    pub line: u32,
}

/// This is a drilled slot (`G85`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub tool: u32,
    pub from: Point,
    pub to: Point,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteSegment {
    Line { to: Point },
    /// The arc radius or center comes from the `A` word or the `I` and `J` words.
    Arc { to: Point, center: Option<Point>, radius: Option<Nm>, clockwise: bool },
}

/// This is one routed path, from tool down (`M15`) to tool up (`M16`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub tool: u32,
    pub start: Point,
    pub segments: Vec<RouteSegment>,
    pub line: u32,
}

/// This is one parsed drill or route file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrillFile {
    pub units: Units,
    pub zeros: Zeros,
    pub tools: BTreeMap<u32, Tool>,
    pub hits: Vec<Hit>,
    pub slots: Vec<Slot>,
    pub routes: Vec<Route>,
    pub file_attributes: Vec<Attribute>,
    pub diagnostics: Vec<Diagnostic>,
}

impl DrillFile {
    /// This method returns the `.FileFunction` fields.
    pub fn file_function(&self) -> Option<&[String]> {
        self.file_attributes.iter().find(|a| a.name == ".FileFunction").map(|a| a.values.as_slice())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Drill,
    Rapid,
    Linear,
    Clockwise,
    CounterClockwise,
}

struct Parser {
    file: DrillFile,
    integer: usize,
    decimal: usize,
    seen_units: bool,
    seen_zeros: bool,
    seen_format: bool,
    /// The file is ticad output or declares decimal coordinates.
    decimal_declared: bool,
    reported_zeros: bool,
    incremental: bool,
    mode: Mode,
    tool_down: bool,
    tool: Option<u32>,
    pos: Point,
    function: Vec<String>,
    operations: usize,
    done: bool,
}

impl Parser {
    fn report(&mut self, line: u32, message: impl Into<String>) {
        report(&mut self.file.diagnostics, line, message);
    }

    fn unit_nm(&self) -> i64 {
        match self.file.units {
            Units::Millimetre => 1_000_000,
            Units::Inch => 25_400_000,
        }
    }

    fn set_units(&mut self, units: Units) {
        self.file.units = units;
        self.seen_units = true;
        if !self.seen_format {
            (self.integer, self.decimal) = match units {
                Units::Millimetre => (3, 3),
                Units::Inch => (2, 4),
            };
        }
    }

    fn take_operation(&mut self, line: u32) -> bool {
        if self.operations >= MAX_OPERATIONS {
            if self.operations == MAX_OPERATIONS {
                self.report(line, "too many holes; the rest are left out");
                self.operations += 1;
            }
            return false;
        }
        self.operations += 1;
        true
    }

    fn comment(&mut self, text: &str, line: u32) {
        let text = text.trim();
        if text.contains("{ticad}") {
            self.decimal_declared = true;
        }
        if let Some(format) = text.strip_prefix("FORMAT={") {
            // KiCad writes this comment as `{3:3/ absolute / metric / decimal}`.
            if format.contains("decimal") {
                self.decimal_declared = true;
            }
            let digits = format.split('/').next().and_then(|f| f.split_once(':'));
            if let Some((Ok(i @ 1..=8), Ok(d @ 1..=8))) =
                digits.map(|(i, d)| (i.trim().parse::<usize>(), d.trim().parse::<usize>()))
            {
                (self.integer, self.decimal) = (i, d);
                self.seen_format = true;
            }
            return;
        }
        let Some(command) = text.strip_prefix("#@!") else {
            return;
        };
        let command = command.trim_start();
        let attribute = |prefix: &str| command.strip_prefix(prefix).and_then(parse_attribute);
        if let Some(a) = attribute("TF") {
            if self.file.file_attributes.len() < 256 {
                self.file.file_attributes.push(a);
            } else {
                self.report(line, "too many file attributes");
            }
        } else if let Some(a) = attribute("TA") {
            if a.name == ".AperFunction" {
                self.function = a.values;
                self.function.truncate(16);
            }
        } else if command.starts_with("TD") {
            self.function.clear();
        }
    }

    /// This method reads a header unit line such as `METRIC,TZ,000.000`.
    fn unit_line(&mut self, text: &str, line: u32) {
        let mut fields = text.split(',').map(str::trim);
        let units = match fields.next() {
            Some("INCH") => Units::Inch,
            Some("METRIC") => Units::Millimetre,
            _ => {
                self.report(line, "unknown command");
                return;
            }
        };
        self.set_units(units);
        for f in fields {
            match f {
                "TZ" => (self.file.zeros, self.seen_zeros) = (Zeros::LeadingOmitted, true),
                "LZ" => (self.file.zeros, self.seen_zeros) = (Zeros::TrailingOmitted, true),
                _ => {
                    let zero_run = |s: &str| (1..=8).contains(&s.len()) && s.bytes().all(|b| b == b'0');
                    match f.split_once('.') {
                        Some((i, d)) if zero_run(i) && zero_run(d) => {
                            (self.integer, self.decimal) = (i.len(), d.len());
                            self.seen_format = true;
                            // A digit mask in the unit line means fixed-width numbers.
                            if !self.seen_zeros {
                                self.file.zeros = Zeros::LeadingOmitted;
                            }
                        }
                        _ => self.report(line, "unknown unit option"),
                    }
                }
            }
        }
    }

    fn coordinate(&mut self, s: &str, line: u32) -> Option<Nm> {
        let unit = self.unit_nm();
        let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
        if s.contains('.') || self.file.zeros == Zeros::Decimal {
            return decimal_to_nm(s, unit);
        }
        if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let total = self.integer + self.decimal;
        if !self.seen_zeros && digits.len() < total && !self.reported_zeros {
            self.reported_zeros = true;
            self.report(line, "zero suppression is not declared; leading zeros assumed omitted");
        }
        let padded = match self.file.zeros {
            Zeros::TrailingOmitted => {
                let mut p = digits.to_string();
                p.extend(std::iter::repeat_n('0', total.saturating_sub(digits.len())));
                p
            }
            _ => format!("{digits:0>width$}", width = self.decimal),
        };
        let point = match self.file.zeros {
            Zeros::TrailingOmitted => self.integer.min(padded.len()),
            _ => padded.len() - self.decimal,
        };
        let sign = if s.starts_with('-') { "-" } else { "" };
        decimal_to_nm(&format!("{sign}{}.{}", &padded[..point], &padded[point..]), unit)
    }

    /// This method splits a line into letter and number words.
    fn words<'a>(&mut self, text: &'a str, line: u32) -> Option<Vec<(u8, &'a str)>> {
        let b = text.as_bytes();
        let mut words = Vec::new();
        let mut k = 0;
        while k < b.len() {
            let letter = b[k];
            k += 1;
            if letter == b' ' || letter == b',' {
                continue;
            }
            let start = k;
            while k < b.len() && (b[k].is_ascii_digit() || matches!(b[k], b'-' | b'+' | b'.')) {
                k += 1;
            }
            if !letter.is_ascii_uppercase() || start == k || words.len() >= 64 {
                self.report(line, "unknown command");
                return None;
            }
            // Every byte of `start..k` is ASCII, so both ends are character boundaries.
            words.push((letter, text.get(start..k)?));
        }
        Some(words)
    }

    fn target(&mut self, x: Option<Nm>, y: Option<Nm>, from: Point) -> Point {
        let base = if self.incremental { from } else { Point::ZERO };
        Point::new(
            x.map_or(from.x, |v| (base.x + v).clamp(-MAX_NM, MAX_NM)),
            y.map_or(from.y, |v| (base.y + v).clamp(-MAX_NM, MAX_NM)),
        )
    }

    fn tool_definition(&mut self, words: &[(u8, &str)], line: u32) {
        let number = words[0].1.parse::<u32>().ok();
        let diameter = words
            .iter()
            .find(|w| w.0 == b'C')
            .and_then(|w| decimal_to_nm(w.1, self.unit_nm()));
        match (number, diameter) {
            (Some(number), Some(diameter)) if diameter > 0 => {
                if !self.seen_units {
                    self.report(line, "tool defined before the units; inches assumed");
                    self.seen_units = true;
                }
                if self.file.tools.len() < MAX_TOOLS {
                    let function = self.function.clone();
                    self.file.tools.insert(number, Tool { number, diameter, function });
                } else {
                    self.report(line, "too many tools");
                }
            }
            _ => self.report(line, "cannot read a tool definition"),
        }
    }

    fn line(&mut self, text: &str, line: u32) {
        if let Some(comment) = text.strip_prefix(';') {
            self.comment(comment, line);
            return;
        }
        match text {
            // The header markers do not change how a line is read.
            "M48" | "%" | "M95" => {}
            "M71" => self.set_units(Units::Millimetre),
            "M72" => self.set_units(Units::Inch),
            "M30" | "M00" => self.done = true,
            "M15" => self.start_route(line),
            "M16" | "M17" => self.tool_down = false,
            "FMAT,2" | "DETECT,ON" | "DETECT,OFF" => {}
            "FMAT,1" => self.report(line, "format 1 is not supported; read as format 2"),
            "ICI,ON" | "ICI" => self.incremental = true,
            "ICI,OFF" => self.incremental = false,
            _ if text.starts_with("METRIC") || text.starts_with("INCH") => self.unit_line(text, line),
            _ => self.command(text, line),
        }
    }

    fn start_route(&mut self, line: u32) {
        self.tool_down = true;
        let Some(tool) = self.tool else {
            self.report(line, "route without a tool; left out");
            return;
        };
        if self.take_operation(line) {
            self.file.routes.push(Route { tool, start: self.pos, segments: Vec::new(), line });
        }
    }

    /// This method reads a line of letter and number words.
    fn command(&mut self, text: &str, line: u32) {
        // A `G85` line contains a second coordinate pair.
        let (first, second) = match text.split_once("G85") {
            Some((a, b)) => (a, Some(b)),
            None => (text, None),
        };
        let Some(words) = self.words(first, line) else {
            return;
        };
        if words.first().is_some_and(|w| w.0 == b'T') {
            if words.iter().any(|w| w.0 == b'C') {
                self.tool_definition(&words, line);
                return;
            }
            match words[0].1.parse::<u32>() {
                Ok(0) => self.tool = None,
                Ok(n) => {
                    if !self.file.tools.contains_key(&n) {
                        self.report(line, format!("tool T{n} is not defined"));
                    }
                    self.tool = Some(n);
                }
                Err(_) => self.report(line, "cannot read a tool number"),
            }
            return;
        }
        let (mut x, mut y, mut i, mut j, mut radius, mut repeat) = (None, None, None, None, None, None);
        for (letter, value) in words {
            match letter {
                b'G' => match value.parse::<u32>() {
                    Ok(0) => (self.mode, self.tool_down) = (Mode::Rapid, false),
                    Ok(1) => self.mode = Mode::Linear,
                    Ok(2) => self.mode = Mode::Clockwise,
                    Ok(3) => self.mode = Mode::CounterClockwise,
                    Ok(5) => (self.mode, self.tool_down) = (Mode::Drill, false),
                    Ok(90) => self.incremental = false,
                    Ok(91) => self.incremental = true,
                    Ok(93) => {
                        self.report(line, "the zero offset G93 is not applied");
                        return;
                    }
                    _ => {
                        self.report(line, format!("unsupported code G{value}"));
                        return;
                    }
                },
                b'X' | b'Y' | b'I' | b'J' | b'A' => {
                    let Some(v) = self.coordinate(value, line) else {
                        self.report(line, "cannot read a coordinate; command left out");
                        return;
                    };
                    match letter {
                        b'X' => x = Some(v),
                        b'Y' => y = Some(v),
                        b'I' => i = Some(v),
                        b'J' => j = Some(v),
                        _ => radius = Some(v),
                    }
                }
                b'R' => repeat = value.parse::<u64>().ok(),
                // Feed rate, spindle speed, and block numbers leave the geometry unchanged.
                b'F' | b'S' | b'B' | b'H' | b'Z' | b'N' => {}
                _ => {
                    self.report(line, "unsupported command");
                    return;
                }
            }
        }
        if x.is_none() && y.is_none() {
            return;
        }
        if let Some(count) = repeat {
            self.repeat(count, x.unwrap_or(0), y.unwrap_or(0), line);
            return;
        }
        let from = self.pos;
        let to = self.target(x, y, from);
        self.pos = to;
        if let Some(second) = second {
            self.slot(to, second, line);
            return;
        }
        match self.mode {
            Mode::Rapid => {}
            Mode::Drill => self.hit(to, line),
            mode => {
                if !self.tool_down {
                    self.report(line, "route move with the tool up; no hole or slot is read");
                    return;
                }
                let segment = if mode == Mode::Linear {
                    RouteSegment::Line { to }
                } else {
                    let center = (i.is_some() || j.is_some())
                        .then(|| Point::new(from.x + i.unwrap_or(0), from.y + j.unwrap_or(0)));
                    let clockwise = mode == Mode::Clockwise;
                    RouteSegment::Arc { to, center, radius, clockwise }
                };
                if self.take_operation(line)
                    && let Some(route) = self.file.routes.last_mut()
                {
                    route.segments.push(segment);
                }
            }
        }
    }

    fn hit(&mut self, at: Point, line: u32) {
        let Some(tool) = self.tool else {
            self.report(line, "hole without a tool; left out");
            return;
        };
        if self.take_operation(line) {
            self.file.hits.push(Hit { tool, at, line });
        }
    }

    fn slot(&mut self, from: Point, second: &str, line: u32) {
        let Some(words) = self.words(second, line) else {
            return;
        };
        let (mut x, mut y) = (None, None);
        for (letter, value) in words {
            match (letter, self.coordinate(value, line)) {
                (b'X', Some(v)) => x = Some(v),
                (b'Y', Some(v)) => y = Some(v),
                _ => {
                    self.report(line, "cannot read a slot; left out");
                    return;
                }
            }
        }
        let to = self.target(x, y, from);
        self.pos = to;
        let Some(tool) = self.tool else {
            self.report(line, "slot without a tool; left out");
            return;
        };
        if self.take_operation(line) {
            self.file.slots.push(Slot { tool, from, to, line });
        }
    }

    /// The `R` command repeats the last hole `count` times at steps of `(dx, dy)`.
    fn repeat(&mut self, count: u64, dx: Nm, dy: Nm, line: u32) {
        for _ in 0..count {
            if self.operations > MAX_OPERATIONS || self.tool.is_none() {
                break;
            }
            self.pos = Point::new(
                (self.pos.x + dx).clamp(-MAX_NM, MAX_NM),
                (self.pos.y + dy).clamp(-MAX_NM, MAX_NM),
            );
            self.hit(self.pos, line);
        }
    }
}

/// This function reports whether a comment declares decimal coordinates.
fn declares_decimal(src: &str) -> bool {
    src.lines().map(str::trim).filter_map(|l| l.strip_prefix(';')).any(|c| {
        c.contains("{ticad}") || (c.trim_start().starts_with("FORMAT={") && c.contains("decimal"))
    })
}

/// This function reports whether any coordinate word contains a decimal point.
fn has_decimal_point(src: &str) -> bool {
    src.lines().map(str::trim).filter(|l| l.starts_with(['X', 'Y', 'G'])).any(|l| l.contains('.'))
}

/// This function parses a drill or route file and lists problems in [`DrillFile::diagnostics`].
pub fn parse(src: &str) -> DrillFile {
    let mut p = Parser {
        file: DrillFile::default(),
        integer: 2,
        decimal: 4,
        seen_units: false,
        seen_zeros: false,
        seen_format: false,
        decimal_declared: declares_decimal(src),
        reported_zeros: false,
        incremental: false,
        mode: Mode::Drill,
        tool_down: false,
        tool: None,
        pos: Point::ZERO,
        function: Vec::new(),
        operations: 0,
        done: false,
    };
    let decimal_points = has_decimal_point(src);
    let mut last = 0;
    for (n, text) in src.lines().enumerate() {
        let line = u32::try_from(n + 1).unwrap_or(u32::MAX);
        last = line;
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        p.line(text, line);
        // The reader assumes plain decimals if the file shows them and declares no zero mode.
        if !p.seen_zeros && !p.seen_format && (p.decimal_declared || decimal_points) {
            p.file.zeros = Zeros::Decimal;
        }
        if p.done {
            break;
        }
    }
    if !p.done {
        p.report(last, "the file does not end with M30");
    }
    p.file
}
