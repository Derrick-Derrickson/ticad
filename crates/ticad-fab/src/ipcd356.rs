//! IPC-D-356A bare-board test netlist (REQ_OUT_039, ARCH_OUT_004). The records are those of
//! KiCad's exporter.
//!
//! # Units and origin
//!
//! The header says `UNITS CUST 0`: lengths are 0.0001 inch and angles are degrees. Coordinates are
//! relative to the auxiliary (drill/place) origin with **Y up**; the `origin` setting selects
//! another one.
//!
//! # Records
//!
//! Each line has 80 columns. `317` is a plated hole, `327` a surface pad and `367` a non-plated
//! hole. A blind or buried via is a `307` record with its layer pair and, when a probe reaches it
//! from an outer side, a `027` record with its pad size. The access code is 0 for both sides, else
//! the number of the copper layer. The last field tells which sides the solder mask covers
//! (1 top, 2 bottom). `M` marks a mid-net point: a via, or a pad without a number.
//!
//! # Net names
//!
//! The net field holds 14 columns, in capitals. A name that does not fit, or that another name
//! would share after that change, gets an alias `Mxxxx`, listed in a `P  NNAME` line.
//!
//! The nets and the copper layers come from [`FabModel`]. The model holds no pad size, rotation or
//! mask opening, so those come from the board of the same snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

use ticad_model::pad::resolve_mask_paste;
use ticad_model::{Board, LayerId, Nm, Pad, PadKind, PadShape, Point};
use ticad_rules::resolver::Resolver;
use ticad_rules::stored::stored_rules;

use crate::fabmodel::{FabModel, FabOptions, LayerFunction};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::origin::{relative_point, resolve_drill_origin, OutputOrigin};

/// Nanometres in the unit of the file, 0.0001 inch.
const UNIT: f64 = 2540.0;
/// The largest size and coordinate that their columns hold.
const MAX_SIZE: i64 = 9999;
const MAX_COORDINATE: i64 = 999_999;
/// Columns of the net field, and of a name in the alias table.
const NET_WIDTH: usize = 14;
const ALIAS_WIDTH: usize = 66;
const NO_NET: &str = "N/C";

/// One test point, before its net name is turned into a field.
struct Record<'a> {
    /// The board name of the net; empty for none.
    net: &'a str,
    refdes: &'a str,
    pin: &'a str,
    midpoint: bool,
    /// Diameter and plating of the hole.
    hole: Option<(Nm, bool)>,
    access: usize,
    /// Board coordinates.
    at: Point,
    /// Width, height and rotation of the pad. A `307` record has none.
    pad: Option<(Nm, Nm, i64)>,
    /// Covered sides: 1 is the top, 2 the bottom.
    covered: u8,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Hole,
    Surface,
    Mechanical,
    /// A blind or buried via between two copper layers, numbered from 1.
    Span(usize, usize),
    /// The outer pad of a blind via.
    SpanPad,
}

impl Kind {
    fn code(self) -> &'static str {
        match self {
            Kind::Hole => "317",
            Kind::Surface => "327",
            Kind::Mechanical => "367",
            Kind::Span(..) => "307",
            Kind::SpanPad => "027",
        }
    }
}

/// Writes the netlist of `snapshot` to `out`. The `origin` setting is `aux` (the default),
/// `absolute`, `drill` or `user`.
pub fn export(snapshot: &Snapshot, settings: &Settings, mut out: impl Write) -> Result<(), String> {
    let origin = match settings.get_str("origin").filter(|s| !s.is_empty()) {
        Some(s) => OutputOrigin::parse(s)?,
        None => OutputOrigin::Aux,
    };
    let model = FabModel::from_snapshot(snapshot, &FabOptions::default())?;
    let text = netlist(&model, &snapshot.board, resolve_drill_origin(&snapshot.board, origin))?;
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())
}

/// Exports to `path` through a temporary file, so a failure leaves no partial file there.
pub fn export_file(snapshot: &Snapshot, settings: &Settings, path: &Path) -> Result<(), String> {
    let at = |e: String| format!("{}: {e}", path.display());
    let mut bytes = Vec::new();
    export(snapshot, settings, &mut bytes).map_err(at)?;
    let mut name = path.file_name().ok_or("the path names no file")?.to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let done = std::fs::write(&temp, bytes).and_then(|()| std::fs::rename(&temp, path));
    if done.is_err() {
        // The export has already failed, and that error is the one to report.
        let _ = std::fs::remove_file(&temp);
    }
    done.map_err(|e| at(e.to_string()))
}

/// The `ipcd356` output generator: `{name}.d356`.
pub struct Ipcd356Generator;

impl Generator for Ipcd356Generator {
    fn id(&self) -> &str {
        "ipcd356"
    }

    fn settings(&self) -> Schema {
        Schema::new().field(
            "origin",
            SettingKind::Text,
            "aux (the default), absolute, drill or user",
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let mut bytes = Vec::new();
        export(snapshot, settings, &mut bytes)?;
        sink.push_bytes(format!("{}.d356", snapshot.name), bytes);
        Ok(())
    }
}

fn netlist(model: &FabModel, board: &Board, origin: Point) -> Result<String, String> {
    let copper: Vec<LayerId> = model
        .layers
        .iter()
        .filter(|l| matches!(l.function, LayerFunction::Copper { .. }))
        .map(|l| l.layer)
        .collect();
    let mut records = vias(board, &copper);
    pads(board, &copper, &mut records);

    let used: BTreeSet<&str> = records.iter().map(|r| r.net).collect();
    let names = model.nets.iter().map(|n| n.name.as_str()).filter(|n| used.contains(n));
    let (fields, table) = net_fields(names);

    let mut out = String::new();
    let job = printable(&model.name, ' ');
    for line in [
        format!("P  JOB   {job:.71}"),
        "P  CODE  00".into(),
        "P  UNITS CUST 0".into(),
        "P  arrayDim   N".into(),
        "P  VER   IPC-D-356A".into(),
        "P  IMAGE PRIMARY".into(),
    ] {
        push_line(&mut out, &line);
    }
    for (code, name) in &table {
        push_line(&mut out, &format!("P  NNAME{code} {name}"));
    }
    for r in &records {
        let field = fields.get(r.net).map_or(NO_NET, String::as_str);
        push_line(&mut out, &record_line(r, field, relative_point(r.at, origin))?);
    }
    push_line(&mut out, "999");
    Ok(out)
}

fn push_line(out: &mut String, line: &str) {
    // Writing to a `String` cannot fail.
    let _ = writeln!(out, "{line:<80}");
}

/// A length in the unit of the file, rounded half away from zero.
fn units(v: Nm) -> i64 {
    (v as f64 / UNIT).round() as i64
}

/// Formats one record. `at` is relative to the origin, with Y down.
fn record_line(r: &Record, net: &str, at: Point) -> Result<String, String> {
    let (x, y) = (units(at.x), units(-at.y));
    if x.abs() > MAX_COORDINATE || y.abs() > MAX_COORDINATE {
        return Err(format!(
            "IPC-D-356A cannot hold the position of {} {}: it is too far from the origin",
            r.refdes, r.pin
        ));
    }
    let size = |v: Nm| units(v).clamp(0, MAX_SIZE);
    let refdes = printable(r.refdes, ' ');
    let pin = printable(r.pin, ' ');
    let dash = if r.pin.is_empty() { ' ' } else { '-' };
    let mid = if r.midpoint { 'M' } else { ' ' };
    let hole = match r.hole {
        Some((d, plated)) => format!("D{:04}{}", size(d), if plated { 'P' } else { 'U' }),
        None => " ".repeat(6),
    };
    let pad = match r.pad {
        Some((w, h, rotation)) => format!("X{:04}Y{:04}R{rotation:03}", size(w), size(h)),
        None => " ".repeat(14),
    };
    let mut line = format!(
        "{}{net:<14}   {refdes:<6.6}{dash}{pin:<4.4}{mid}{hole}A{:02}X{x:+07}Y{y:+07}{pad} S{}",
        r.kind.code(),
        r.access,
        r.covered,
    );
    if let Kind::Span(from, to) = r.kind {
        let _ = write!(line, "L{from:02}L{to:02}");
    }
    Ok(line)
}

/// Returns `name` in printable ASCII. A space becomes `space`, any other character `?`.
fn printable(name: &str, space: char) -> String {
    name.chars()
        .map(|c| match c {
            ' ' => space,
            c if c.is_ascii_graphic() => c,
            _ => '?',
        })
        .collect()
}

/// Returns the net field of each name, and the alias table as `(code, name)`. `names` are unique
/// and sorted, and the aliases follow their order.
fn net_fields<'a>(
    names: impl Iterator<Item = &'a str>,
) -> (BTreeMap<&'a str, String>, Vec<(String, String)>) {
    let short: Vec<(&str, String)> = names
        .map(|n| (n, printable(n, '?').to_ascii_uppercase()))
        .collect();
    let mut shared: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, s) in &short {
        *shared.entry(s).or_insert(0) += 1;
    }
    let fits = |s: &str| s.len() <= NET_WIDTH && s != NO_NET && shared[s] == 1;
    // An alias must not look like a name that is written as it is.
    let taken: BTreeSet<&str> = short.iter().map(|(_, s)| s.as_str()).filter(|s| fits(s)).collect();

    let mut fields = BTreeMap::new();
    let mut table = Vec::new();
    let mut listed = BTreeSet::new();
    let mut next = 0u32;
    for (name, s) in &short {
        if fits(s) {
            fields.insert(*name, s.clone());
            continue;
        }
        let code = loop {
            let code = alias_code(next);
            next += 1;
            if !taken.contains(code.as_str()) {
                break code;
            }
        };
        let long = table_name(name, &listed);
        listed.insert(long.clone());
        table.push((code.clone(), long));
        fields.insert(*name, code);
    }
    (fields, table)
}

/// Returns `M` and `n` in four base-36 digits, as KiCad numbers its aliases.
fn alias_code(mut n: u32) -> String {
    let mut digits = ['0'; 4];
    for d in digits.iter_mut().rev() {
        *d = char::from_digit(n % 36, 36).unwrap_or('0').to_ascii_uppercase();
        n /= 36;
    }
    std::iter::once('M').chain(digits).collect()
}

/// Returns the name for the alias table: the end of a long name, which tells nets apart best. A
/// number goes in front when that text is already listed.
fn table_name(name: &str, listed: &BTreeSet<String>) -> String {
    let full = printable(name, '?');
    let tail = |width: usize| &full[full.len().saturating_sub(width)..];
    let mut out = tail(ALIAS_WIDTH).to_string();
    let mut n = 1;
    while listed.contains(&out) {
        n += 1;
        let prefix = format!("~{n}~");
        out = format!("{prefix}{}", tail(ALIAS_WIDTH - prefix.len()));
    }
    out
}

fn net_name(board: &Board, net: ticad_model::NetId) -> &str {
    board.nets.get(net.0 as usize).map_or("", String::as_str)
}

fn vias<'a>(board: &'a Board, copper: &[LayerId]) -> Vec<Record<'a>> {
    let stored = stored_rules(board);
    let number = |l: LayerId| copper.iter().position(|c| *c == l).map_or(1, |i| i + 1);
    let mut out = Vec::new();
    for (i, v) in board.vias.iter().enumerate() {
        let open = |mask| Resolver::via_mask_open(board, &stored, i as u32, mask);
        let covered = u8::from(!open(LayerId::F_MASK)) | u8::from(!open(LayerId::B_MASK)) << 1;
        let (a, b) = (number(v.layers.0), number(v.layers.1));
        let (from, to) = (a.min(b), a.max(b));
        let through = from == 1 && to == copper.len();
        let access = if through {
            0
        } else if to == copper.len() {
            to
        } else {
            from
        };
        let record = Record {
            net: net_name(board, v.net),
            refdes: "VIA",
            pin: "",
            midpoint: true,
            hole: (v.drill > 0).then_some((v.drill, true)),
            access,
            at: v.pos,
            pad: Some((v.size, 0, 0)),
            covered,
            kind: Kind::Hole,
        };
        if through {
            out.push(record);
            continue;
        }
        let outer = from == 1 || to == copper.len();
        out.push(Record {
            pad: None,
            kind: Kind::Span(from, to),
            ..record
        });
        if outer {
            out.push(Record {
                midpoint: false,
                hole: None,
                pad: Some((v.size, 0, 0)),
                kind: Kind::SpanPad,
                ..record
            });
        }
    }
    out
}

/// The access code of a pad, or `None` when a probe has no copper to touch.
fn pad_access(p: &Pad, copper: &[LayerId]) -> Option<usize> {
    if p.kind == PadKind::ThruHole {
        return Some(0);
    }
    let on = |l: &LayerId| p.layers.contains(*l);
    match (on(&LayerId::F_CU), on(&LayerId::B_CU)) {
        (true, true) => Some(0),
        (true, false) => Some(1),
        (false, true) => Some(copper.len()),
        (false, false) => copper.iter().position(on).map(|i| i + 1),
    }
}

/// The pad angle as KiCad writes it: clockwise, in whole degrees. The fraction of the
/// counter-clockwise angle is cut off first.
fn rotation(angle: f64) -> i64 {
    // The rounding removes binary noise, so that 89.999999999 cuts to 90.
    let micro = (angle.rem_euclid(360.0) * 1e6).round() as i64;
    (360 - micro / 1_000_000 % 360) % 360
}

fn pads<'a>(board: &'a Board, copper: &[LayerId], out: &mut Vec<Record<'a>>) {
    for f in board.footprints.iter() {
        for p in &f.pads {
            let Some(access) = pad_access(p, copper) else {
                continue;
            };
            let drill = p.drill.as_ref().filter(|d| d.size.0 > 0 && d.size.1 > 0);
            // A test point is at the hole, which an offset moves from the centre of the copper.
            let at = drill.map_or(p.pos, |d| p.pos + d.offset.rotated(p.angle));
            let mask = resolve_mask_paste(board, f, p).mask_on;
            let open = |side: usize, layer| p.layers.contains(layer) && mask[side];
            let height = if p.shape == PadShape::Circle { 0 } else { p.size.1 };
            out.push(Record {
                net: net_name(board, p.net),
                refdes: &f.reference,
                pin: &p.number,
                midpoint: p.number.is_empty(),
                hole: drill.map(|d| (d.size.0.min(d.size.1), p.is_plated())),
                access,
                at,
                pad: Some((p.size.0, height, rotation(p.angle))),
                covered: u8::from(!open(0, LayerId::F_MASK))
                    | u8::from(!open(1, LayerId::B_MASK)) << 1,
                kind: match p.kind {
                    PadKind::ThruHole => Kind::Hole,
                    PadKind::NpThruHole => Kind::Mechanical,
                    _ => Kind::Surface,
                },
            });
        }
    }
}
