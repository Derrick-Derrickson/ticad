//! Placement from and to a file (T3.023, REQ_BRD_132, REQ_BRD_133, REQ_LIB_150).
//!
//! A placement table has one row per component: reference, x, y, and optionally rotation and
//! side. Rows are CSV, tab-separated or whitespace-separated text, with a header naming the
//! columns (KiCad `.pos` CSV works too), or headerless in the order the `columns` option gives
//! (default `ref,x,y,rot,side`). Positions are in the `unit` option's unit, relative to the
//! `origin` option (a board point in mm), with y downwards like the board unless the `y_up`
//! option says otherwise (MCAD files) or the file is a KiCad `.pos` file. `place.to_file` writes
//! the same format, so export then import leaves the board unchanged.
//!
//! All rows that resolve go in one commit; a row naming no footprint, a locked footprint or a bad
//! number is reported and left out, never half-applied.

use std::path::Path;

use ticad_core::ops::FlipAxis;
use ticad_core::Op;
use ticad_model::{Board, LayerId, Point};

use crate::{Engine, EngineError, R};

/// How a placement table is read and written.
#[derive(Clone, Debug, PartialEq)]
pub struct TableOptions {
    /// Column order for a headerless file (names: ref, x, y, rot, side; `-` skips a column).
    /// None: the header row, else `ref,x,y,rot,side`.
    pub columns: Option<Vec<String>>,
    /// Millimetres per file unit (1 for mm, 0.0254 for mil, 25.4 for in).
    pub unit_mm: f64,
    /// The board point (mm) of the file's origin.
    pub origin: (f64, f64),
    /// File y grows upwards (MCAD); the board's grows downwards.
    pub y_up: bool,
}

impl Default for TableOptions {
    fn default() -> Self {
        TableOptions { columns: None, unit_mm: 1.0, origin: (0.0, 0.0), y_up: false }
    }
}

/// Millimetres per unit for a unit name.
pub fn unit_mm(name: &str) -> Result<f64, String> {
    Ok(match name.trim().to_ascii_lowercase().as_str() {
        "" | "mm" => 1.0,
        "mil" | "mils" | "thou" => 0.0254,
        "in" | "inch" | "inches" => 25.4,
        "um" | "micron" => 0.001,
        "cm" => 10.0,
        other => return Err(format!("unknown unit '{other}' (mm, mil, in, um or cm)")),
    })
}

/// One row of a placement table, in board millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub reference: String,
    pub x: f64,
    pub y: f64,
    pub rot: Option<f64>,
    /// Some(true) for the bottom side.
    pub bottom: Option<bool>,
}

fn split(line: &str) -> Vec<String> {
    let cells: Vec<&str> = if line.contains('\t') {
        line.split('\t').collect()
    } else if line.contains(',') {
        line.split(',').collect()
    } else if line.contains(';') {
        line.split(';').collect()
    } else {
        line.split_whitespace().collect()
    };
    cells.into_iter().map(|c| c.trim().trim_matches('"').to_owned()).collect()
}

fn names(kind: &str) -> &'static [&'static str] {
    match kind {
        "ref" => &["ref", "reference", "designator", "refdes", "refdes."],
        "x" => &["x", "posx", "pos x", "mid x", "x_mm", "center-x", "centerx"],
        "y" => &["y", "posy", "pos y", "mid y", "y_mm", "center-y", "centery"],
        "rot" => &["rot", "rotation", "angle"],
        "side" => &["side", "layer"],
        _ => &[],
    }
}

/// Parse a placement table: the rows that read, and the problems of the rows that did not.
pub fn parse(src: &str, o: &TableOptions) -> Result<(Vec<Row>, Vec<String>), String> {
    let rows: Vec<(usize, Vec<String>)> = src
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
        .map(|(i, l)| (i, split(l)))
        .collect();
    let Some((_, first)) = rows.first() else { return Err("empty table".into()) };
    // A header row is one whose x cell is not a number (column 2, or the x of `columns`).
    let x_at = o
        .columns
        .as_ref()
        .and_then(|cols| cols.iter().position(|c| names("x").iter().any(|n| c.eq_ignore_ascii_case(n))))
        .unwrap_or(1);
    let has_header = first.get(x_at).is_some_and(|c| c.trim_end_matches("mm").parse::<f64>().is_err());
    let col = |kind: &str, dflt: Option<usize>| -> Option<usize> {
        if let Some(cols) = &o.columns {
            return cols.iter().position(|c| names(kind).iter().any(|n| c.eq_ignore_ascii_case(n)));
        }
        if has_header {
            first.iter().position(|h| names(kind).iter().any(|n| h.eq_ignore_ascii_case(n)))
        } else {
            dflt
        }
    };
    let cr = col("ref", Some(0)).ok_or("no ref column (ref/reference/designator)")?;
    let cx = col("x", Some(1)).ok_or("no x column (x/posx/mid x)")?;
    let cy = col("y", Some(2)).ok_or("no y column (y/posy/mid y)")?;
    let crot = col("rot", Some(3));
    let cside = col("side", Some(4));
    // KiCad .pos files give y upwards.
    let kicad_pos = has_header && first.iter().any(|h| h.eq_ignore_ascii_case("posy"));
    let y_up = o.y_up || kicad_pos;
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (line, r) in rows.iter().skip(has_header as usize) {
        let Some(reference) = r.get(cr).filter(|s| !s.is_empty()) else { continue };
        let num = |c: Option<usize>| c.and_then(|c| r.get(c)).and_then(|s| s.trim_end_matches("mm").trim_end_matches("mil").parse::<f64>().ok());
        let (Some(x), Some(y)) = (num(Some(cx)), num(Some(cy))) else {
            problems.push(format!("row {line}: bad x/y for {reference}"));
            continue;
        };
        let rot = match crot.and_then(|c| r.get(c)).filter(|s| !s.is_empty()) {
            None => None,
            Some(s) => match s.parse::<f64>() {
                Ok(v) => Some(v),
                Err(_) => {
                    problems.push(format!("row {line}: bad rotation '{s}' for {reference}"));
                    continue;
                }
            },
        };
        let bottom = match cside.and_then(|c| r.get(c)).map(|s| s.to_ascii_lowercase()).filter(|s| !s.is_empty()) {
            None => None,
            Some(s) => match s.as_str() {
                "bottom" | "b" | "back" | "b.cu" | "bot" => Some(true),
                "top" | "t" | "front" | "f.cu" => Some(false),
                other => {
                    problems.push(format!("row {line}: bad side '{other}' for {reference} (top or bottom)"));
                    continue;
                }
            },
        };
        let (x, y) = (x * o.unit_mm, y * o.unit_mm);
        let y = if y_up { -y } else { y };
        out.push(Row { line: *line, reference: reference.clone(), x: o.origin.0 + x, y: o.origin.1 + y, rot, bottom });
    }
    Ok((out, problems))
}

/// The board's placement table: a header `ref,x,y,rot,side` and one row per footprint, in file
/// units relative to the origin.
pub fn write(b: &Board, o: &TableOptions) -> String {
    let mut s = String::from("ref,x,y,rot,side\n");
    let mut fps: Vec<_> = b.footprints.iter().filter(|f| !f.reference.is_empty()).collect();
    fps.sort_by(|a, c| a.reference.cmp(&c.reference));
    for f in fps {
        let x = (f.pos.x as f64 / 1e6 - o.origin.0) / o.unit_mm;
        let mut y = (f.pos.y as f64 / 1e6 - o.origin.1) / o.unit_mm;
        if o.y_up {
            y = -y;
        }
        let side = if f.layer == LayerId::B_CU { "bottom" } else { "top" };
        s.push_str(&format!("{},{},{},{},{}\n", f.reference, fmt(x), fmt(y), fmt(f.angle), side));
    }
    s
}

/// A number with enough digits to come back exactly (nm in mm), without trailing zeros.
fn fmt(v: f64) -> String {
    let t = format!("{v:.9}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.to_owned() }
}

/// The operations that place the parsed rows on `b`, with the problems of rows that cannot be
/// placed, and how many rows the board already matched.
pub fn ops(b: &Board, rows: &[Row]) -> (Vec<Op>, Vec<String>, usize, usize) {
    let mut ops = Vec::new();
    let mut problems = Vec::new();
    let (mut placed, mut same) = (0, 0);
    for r in rows {
        let Some(f) = b.footprint(&r.reference) else {
            problems.push(format!("row {}: no footprint {}", r.line, r.reference));
            continue;
        };
        let pos = Point::mm(r.x, r.y);
        let angle = r.rot.unwrap_or(f.angle);
        let flip = r.bottom.is_some_and(|bottom| bottom != (f.layer == LayerId::B_CU));
        let turn = (angle - f.angle).rem_euclid(360.0);
        if !flip && pos == f.pos && turn.min(360.0 - turn) < 1e-9 {
            placed += 1;
            same += 1;
            continue;
        }
        if f.locked {
            problems.push(format!("row {}: {} is locked", r.line, r.reference));
            continue;
        }
        if flip {
            ops.push(Op::FlipFootprint { reference: r.reference.clone(), axis: FlipAxis::LeftRight });
        }
        ops.push(Op::PlaceFootprint { reference: r.reference.clone(), pos, angle });
        placed += 1;
    }
    (ops, problems, placed, same)
}

impl Engine {
    /// Place footprints from a table: CSV/TSV with a header naming ref, x, y and optionally
    /// rotation and side (KiCad `.pos` CSV works too), or headerless `ref,x,y[,rot[,side]]`.
    pub fn place_table(&mut self, path: &Path) -> R<String> {
        self.place_from_file(path, &TableOptions::default())
    }

    /// Place footprints from a placement table read with `o` (REQ_BRD_132, REQ_LIB_150), in one
    /// commit; rows that cannot be placed are reported and left out.
    pub fn place_from_file(&mut self, path: &Path, o: &TableOptions) -> R<String> {
        let src = std::fs::read_to_string(path).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        let (rows, mut problems) = parse(&src, o).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        let (ops, more, n, _) = ops(self.board()?, &rows);
        problems.extend(more);
        problems.sort_by_key(|p| p.split(':').next().and_then(|r| r.trim_start_matches("row ").parse::<usize>().ok()).unwrap_or(0));
        self.apply(ops)?;
        let mut out = format!("placed {n} footprint(s) from {} (one undo step)", path.display());
        if !problems.is_empty() {
            out.push_str(&format!("\n{} row(s) not placed:", problems.len()));
        }
        for p in problems.iter().take(20) {
            out.push_str(&format!("\n  {p}"));
        }
        if problems.len() > 20 {
            out.push_str(&format!("\n  ... and {} more", problems.len() - 20));
        }
        if let Ok(s) = self.placement_score(0) {
            out.push_str(&format!("\n{}", s.lines().next().unwrap_or("")));
        }
        Ok(out)
    }

    /// Write the board's placement table (REQ_BRD_133), in the format `place_from_file` reads.
    pub fn place_to_file(&self, path: &Path, o: &TableOptions) -> R<String> {
        let b = self.board()?;
        let text = write(b, o);
        std::fs::write(path, &text).map_err(|e| EngineError(format!("{}: {e}", path.display())))?;
        Ok(format!("wrote {} footprint position(s) to {}", text.lines().count() - 1, path.display()))
    }
}
