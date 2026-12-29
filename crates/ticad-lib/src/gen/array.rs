//! The array family generators (T3.152, ARCH_LIB_004, REQ_LIB_063): BGA and PGA, full, perimeter
//! or depopulated from a list of balls or a mask.
//!
//! A place in the grid is named by row letters from the top and a column number from the left.
//! The letters I, O, Q, S, X and Z are skipped, and after Y come AA, AB and so on.

use std::sync::Arc;

use ticad_model::pad::FabProperty;
use ticad_model::units::fmt_mm;
use ticad_model::{Footprint, Nm, Pad, PadShape, Point, Rect};

use super::tht::{
    Lands, centred_box, count, drawn, int, lead_params, length, non_negative, omittable, positive, positive_or,
};
use super::{Generator, GeneratorRegistry, PadStyle, ParamKind, Params, Schema};

/// The row letters.
const LETTERS: &[u8] = b"ABCDEFGHJKLMNPRTUVWY";
/// The most rows or columns.
const MAX_SIDE: i64 = 100;
/// Pad and hole sizes of a ball are rounded down to a multiple of this.
const BALL_STEP: Nm = 10_000;

/// Add the array generators to `registry`.
pub(super) fn register(registry: &mut GeneratorRegistry) -> Result<(), String> {
    [Family::Bga, Family::Pga].into_iter().try_for_each(|f| registry.register(Arc::new(Array(f))))
}

/// The letters of row `row`, counted from 0 at the top.
pub fn row_letters(mut row: usize) -> String {
    let base = LETTERS.len();
    let mut letters = Vec::new();
    loop {
        letters.push(char::from(LETTERS[row % base]));
        if row < base {
            break;
        }
        row = row / base - 1;
    }
    letters.iter().rev().collect()
}

/// The row and column, from 0, of a name such as `AB12`.
fn parse_place(name: &str) -> Option<(usize, usize)> {
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let (letters, number) = name.split_at(digits);
    if letters.is_empty() || letters.len() > 3 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row = letters.bytes().try_fold(0, |row, c| {
        let n = LETTERS.iter().position(|&l| l == c.to_ascii_uppercase())?;
        Some(row * LETTERS.len() + n + 1)
    })?;
    Some((row - 1, number.parse::<usize>().ok()?.checked_sub(1)?))
}

/// Which places of a grid are filled, row by row.
struct Grid {
    rows: usize,
    columns: usize,
    filled: Vec<bool>,
}

impl Grid {
    /// The grid of the `rows`, `columns`, `perimeter`, `mask` and `depopulate` parameters; each of
    /// the last three takes places away.
    fn read(p: &Params) -> Result<Grid, String> {
        let rows = count(p, "rows", 1, MAX_SIDE)?;
        let columns = if p.int("columns").is_some() { count(p, "columns", 1, MAX_SIDE)? } else { rows };
        let mut grid = Grid { rows, columns, filled: vec![true; rows * columns] };

        let perimeter = count(p, "perimeter", 0, MAX_SIDE)?;
        if perimeter > 0 {
            for (i, filled) in grid.filled.iter_mut().enumerate() {
                let (r, c) = (i / columns, i % columns);
                *filled = r.min(c).min(rows - 1 - r).min(columns - 1 - c) < perimeter;
            }
        }
        if let Some(mask) = p.text("mask") {
            grid.apply_mask(mask)?;
        }
        if let Some(list) = p.text("depopulate") {
            for item in list.split([',', ' ']).filter(|s| !s.is_empty()) {
                grid.depopulate(item)?;
            }
        }
        if !grid.filled.contains(&true) {
            return Err("the grid has no balls or pins left".into());
        }
        Ok(grid)
    }

    /// Keep the places the mask marks: a line for each row, separated by `/`.
    fn apply_mask(&mut self, mask: &str) -> Result<(), String> {
        let lines: Vec<&str> = mask.split(['/', ';', ',', ' ']).filter(|s| !s.is_empty()).collect();
        let shape = || format!("the mask is {} lines of {} places, separated by '/'", self.rows, self.columns);
        if lines.len() != self.rows {
            return Err(shape());
        }
        for (r, line) in lines.iter().enumerate() {
            if line.chars().count() != self.columns {
                return Err(shape());
            }
            for (c, mark) in line.chars().enumerate() {
                match mark {
                    'X' | 'x' | '1' => {}
                    '.' | '-' | '0' => self.filled[r * self.columns + c] = false,
                    _ => return Err(format!("mask: '{mark}' is not X or 1 (filled), or . - or 0 (empty)")),
                }
            }
        }
        Ok(())
    }

    /// Empty the place `item`, or the rectangle of places `A1:B2`.
    fn depopulate(&mut self, item: &str) -> Result<(), String> {
        let place = |name: &str| {
            let (r, c) = parse_place(name).ok_or_else(|| {
                format!("'{name}' is not a ball name: row letters without I, O, Q, S, X and Z, then the column")
            })?;
            if r >= self.rows || c >= self.columns {
                return Err(format!("'{name}' is outside the {} row by {} column grid", self.rows, self.columns));
            }
            Ok((r, c))
        };
        let (from, to) = item.split_once(':').unwrap_or((item, item));
        let ((r1, c1), (r2, c2)) = (place(from)?, place(to)?);
        for r in r1.min(r2)..=r1.max(r2) {
            for c in c1.min(c2)..=c1.max(c2) {
                self.filled[r * self.columns + c] = false;
            }
        }
        Ok(())
    }

    /// The centre of place (`row`, `column`) of the grid about the origin.
    fn position(&self, row: usize, column: usize, (pitch_x, pitch_y): (Nm, Nm)) -> Point {
        Point::new(super::centred(column, self.columns, pitch_x), super::centred(row, self.rows, pitch_y))
    }

    /// The pads of the filled places, each made by `make` from its name and centre.
    fn pads(&self, pitch: (Nm, Nm), make: impl Fn(&str, Point) -> Pad) -> Vec<Pad> {
        (0..self.filled.len())
            .filter(|&i| self.filled[i])
            .map(|i| {
                let (r, c) = (i / self.columns, i % self.columns);
                make(&format!("{}{}", row_letters(r), c + 1), self.position(r, c, pitch))
            })
            .collect()
    }

    /// The body: as given, else one pitch wider and higher than the grid's centres span.
    fn body(&self, p: &Params, (pitch_x, pitch_y): (Nm, Nm)) -> Result<Rect, String> {
        let x = positive_or(p, "body_x", (self.columns as Nm + 1) * pitch_x)?;
        let y = positive_or(p, "body_y", (self.rows as Nm + 1) * pitch_y)?;
        Ok(centred_box(x, y))
    }
}

fn pitches(p: &Params) -> Result<(Nm, Nm), String> {
    let x = positive(p, "pitch")?;
    Ok((x, positive_or(p, "pitch_y", x)?))
}

fn pitch_text((x, y): (Nm, Nm)) -> String {
    if x == y { format!("P{}mm", fmt_mm(x)) } else { format!("P{}x{}mm", fmt_mm(x), fmt_mm(y)) }
}

fn bga(p: &Params) -> Result<Footprint, String> {
    let grid = Grid::read(p)?;
    let pitch = pitches(p)?;
    let ball = positive_or(p, "ball_diameter", pitch.0.min(pitch.1) / 2)?;
    let land = positive_or(p, "pad_diameter", (ball * 4 / 5 / BALL_STEP).max(1) * BALL_STEP)?;
    if land >= pitch.0.min(pitch.1) {
        return Err("the pads touch: pad_diameter is smaller than the pitch".into());
    }
    let style = PadStyle::smd(PadShape::Circle, (land, land));
    let pads = grid.pads(pitch, |name, pos| {
        let mut pad = style.at(name, pos);
        pad.fab_property = FabProperty::Bga;
        pad
    });
    let body = grid.body(p, pitch)?;
    let name = format!(
        "BGA-{}_{}x{}mm_{}x{}_{}",
        pads.len(),
        fmt_mm(body.width()),
        fmt_mm(body.height()),
        grid.columns,
        grid.rows,
        pitch_text(pitch)
    );
    // Ball A1 marks the corner whether or not it is there.
    let a1 = style.at("A1", grid.position(0, 0, pitch));
    drawn(&name, pads, body, &a1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

fn pga(p: &Params) -> Result<Footprint, String> {
    let grid = Grid::read(p)?;
    let pitch = pitches(p)?;
    let lands = Lands::read(p, positive(p, "lead_diameter")?, Some(pitch.0), Some(pitch.1))?;
    let pads = grid.pads(pitch, |name, pos| lands.pad(name, pos, name == "A1"));
    let name = format!("PGA-{}_{}x{}_{}", pads.len(), grid.columns, grid.rows, pitch_text(pitch));
    let a1 = lands.pad("A1", grid.position(0, 0, pitch), true);
    let body = grid.body(p, pitch)?;
    drawn(&name, pads, body, &a1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Bga,
    Pga,
}

/// The generator of one family.
struct Array(Family);

impl Generator for Array {
    fn id(&self) -> &str {
        match self.0 {
            Family::Bga => "bga",
            Family::Pga => "pga",
        }
    }

    fn description(&self) -> &str {
        match self.0 {
            Family::Bga => "BGA ball grid array: full, perimeter or depopulated",
            Family::Pga => "PGA pin grid array: full, perimeter or depopulated",
        }
    }

    fn params(&self) -> Schema {
        let bga = self.0 == Family::Bga;
        let schema = Schema::new()
            .with(int("rows", if bga { 8 } else { 10 }, "Number of rows."))
            .with(omittable("columns", ParamKind::Int, "Number of columns (default: as rows)."))
            .with(length("pitch", if bga { 1.0 } else { 2.54 }, "Pitch from column to column."))
            .with(omittable("pitch_y", ParamKind::Length, "Pitch from row to row (default: as pitch)."))
            .with(int("perimeter", 0, "Rows of places in from each edge that are filled; 0 for all."))
            .with(omittable(
                "depopulate",
                ParamKind::TextList,
                "Places left empty: names and rectangles, e.g. A1,C3:D4.",
            ))
            .with(omittable("mask", ParamKind::Text, "A line of X and . for each row, separated by '/'."))
            .with(omittable("body_x", ParamKind::Length, "Body width (default: from the grid)."))
            .with(omittable("body_y", ParamKind::Length, "Body height (default: from the grid)."));
        if bga {
            schema
                .with(omittable("ball_diameter", ParamKind::Length, "Ball diameter (default: half the pitch)."))
                .with(omittable("pad_diameter", ParamKind::Length, "Land diameter (default: 80 % of the ball)."))
                .with(length("courtyard_excess", 1.0, "Courtyard distance round the part."))
        } else {
            let lead = length("lead_diameter", 0.46, "Largest pin diameter.");
            lead_params(schema, lead).with(length("courtyard_excess", 0.25, "Courtyard distance round the part."))
        }
    }

    fn generate(&self, params: &Params) -> Result<Footprint, String> {
        match self.0 {
            Family::Bga => bga(params),
            Family::Pga => pga(params),
        }
    }
}
