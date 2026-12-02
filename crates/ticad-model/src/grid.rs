//! Board grid model and ordered grid list (REQ_UI_043, REQ_BRD_068).
//!
//! Stored as a board design setting (`ticad:grids` extension property) in exact integer
//! nanometres, not in user preferences.

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::units::{Nm, Point};
use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

const EXT_KEY: &str = "grids";

/// Grid geometry kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridKind {
    #[default]
    Cartesian,
    Polar,
}

impl GridKind {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cartesian" => Ok(GridKind::Cartesian),
            "polar" => Ok(GridKind::Polar),
            _ => Err(format!("unknown grid kind '{s}' (expected cartesian or polar)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GridKind::Cartesian => "cartesian",
            GridKind::Polar => "polar",
        }
    }
}

/// A named board grid in integer nanometres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub name: String,
    pub spacing_x: Nm,
    pub spacing_y: Nm,
    pub origin: Point,
    pub kind: GridKind,
}

impl Grid {
    /// Nearest grid point to `point` for a Cartesian grid, using exact integer arithmetic.
    ///
    /// Exact half-spacing ties round away from `self.origin` (opposite directions on each side of
    /// the origin). Polar grids return `point` unchanged.
    pub fn nearest(&self, point: Point) -> Point {
        match self.kind {
            GridKind::Cartesian => Point {
                x: nearest_axis(point.x, self.origin.x, self.spacing_x),
                y: nearest_axis(point.y, self.origin.y, self.spacing_y),
            },
            GridKind::Polar => point,
        }
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("kind".into(), Value::Str(self.kind.as_str().into()));
        m.insert("name".into(), Value::Str(self.name.clone()));
        m.insert("origin_x".into(), Value::Length(self.origin.x));
        m.insert("origin_y".into(), Value::Length(self.origin.y));
        m.insert("spacing_x".into(), Value::Length(self.spacing_x));
        m.insert("spacing_y".into(), Value::Length(self.spacing_y));
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Str(name) = m.get("name")? else { return None };
        let Value::Length(spacing_x) = m.get("spacing_x")? else { return None };
        let Value::Length(spacing_y) = m.get("spacing_y")? else { return None };
        let Value::Length(origin_x) = m.get("origin_x")? else { return None };
        let Value::Length(origin_y) = m.get("origin_y")? else { return None };
        let Value::Str(kind_s) = m.get("kind")? else { return None };
        let kind = GridKind::parse(kind_s).ok()?;
        if name.trim().is_empty() || *spacing_x <= 0 || *spacing_y <= 0 {
            return None;
        }
        Some(Grid {
            name: name.clone(),
            spacing_x: *spacing_x,
            spacing_y: *spacing_y,
            origin: Point::new(*origin_x, *origin_y),
            kind,
        })
    }
}

/// Round `v` to the nearest `origin + k * spacing` using exact `i128` arithmetic.
///
/// Exact half-spacing ties (`|v - origin| % spacing == spacing / 2` for even spacing) round away
/// from `origin`, so ties round in opposite directions on each side of `origin`.
fn nearest_axis(v: Nm, origin: Nm, spacing: Nm) -> Nm {
    if spacing <= 0 {
        return v;
    }
    let d = v as i128 - origin as i128;
    let s = spacing as i128;
    let half = s / 2;
    let k = if d >= 0 { (d + half) / s } else { (d - half) / s };
    (origin as i128 + k * s) as Nm
}

/// Ordered list of board grids with one active grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridList {
    pub grids: Vec<Grid>,
    pub active: usize,
}

impl Default for GridList {
    fn default() -> Self {
        GridList {
            grids: vec![Grid {
                name: "1 mm".into(),
                spacing_x: 1_000_000,
                spacing_y: 1_000_000,
                origin: Point::ZERO,
                kind: GridKind::Cartesian,
            }],
            active: 0,
        }
    }
}

impl GridList {
    /// The currently active grid.
    pub fn active_grid(&self) -> Option<&Grid> {
        self.grids.get(self.active)
    }

    /// Find the index of a grid by name.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.grids.iter().position(|g| g.name == name)
    }

    /// Add a new grid to the end of the list.
    pub fn add(&mut self, grid: Grid) -> Result<(), String> {
        if grid.name.trim().is_empty() {
            return Err("grid name must not be empty".into());
        }
        if self.index_of(&grid.name).is_some() {
            return Err(format!("grid '{}' already exists", grid.name));
        }
        if grid.spacing_x <= 0 || grid.spacing_y <= 0 {
            return Err("grid spacing must be positive".into());
        }
        self.grids.push(grid);
        Ok(())
    }

    /// Edit an existing grid by name.
    #[allow(clippy::too_many_arguments)]
    pub fn edit(
        &mut self,
        name: &str,
        new_name: Option<String>,
        spacing_x: Option<Nm>,
        spacing_y: Option<Nm>,
        origin_x: Option<Nm>,
        origin_y: Option<Nm>,
        kind: Option<GridKind>,
    ) -> Result<(), String> {
        let idx = self.index_of(name).ok_or_else(|| format!("unknown grid '{name}'"))?;
        if let Some(ref nn) = new_name {
            if nn.trim().is_empty() {
                return Err("grid name must not be empty".into());
            }
            if self.grids.iter().enumerate().any(|(i, g)| i != idx && g.name == *nn) {
                return Err(format!("grid '{nn}' already exists"));
            }
        }
        if let Some(sx) = spacing_x
            && sx <= 0
        {
            return Err("grid X spacing must be positive".into());
        }
        if let Some(sy) = spacing_y
            && sy <= 0
        {
            return Err("grid Y spacing must be positive".into());
        }
        let g = &mut self.grids[idx];
        if let Some(nn) = new_name {
            g.name = nn;
        }
        if let Some(sx) = spacing_x {
            g.spacing_x = sx;
        }
        if let Some(sy) = spacing_y {
            g.spacing_y = sy;
        }
        if let Some(ox) = origin_x {
            g.origin.x = ox;
        }
        if let Some(oy) = origin_y {
            g.origin.y = oy;
        }
        if let Some(k) = kind {
            g.kind = k;
        }
        Ok(())
    }

    /// Remove a grid by name, preserving the active grid where possible.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        if self.grids.len() <= 1 {
            return Err("cannot remove the last grid".into());
        }
        let idx = self.index_of(name).ok_or_else(|| format!("unknown grid '{name}'"))?;
        self.grids.remove(idx);
        if self.active >= self.grids.len() {
            self.active = self.grids.len() - 1;
        } else if self.active > idx {
            self.active -= 1;
        }
        Ok(())
    }

    /// Move a grid to `to` (0-based index), keeping the active grid pointing to the same grid.
    pub fn move_to(&mut self, name: &str, to: usize) -> Result<(), String> {
        let from = self.index_of(name).ok_or_else(|| format!("unknown grid '{name}'"))?;
        if to >= self.grids.len() {
            return Err(format!("target index {to} is out of range (0..{})", self.grids.len()));
        }
        if from == to {
            return Ok(());
        }
        let g = self.grids.remove(from);
        self.grids.insert(to, g);
        if self.active == from {
            self.active = to;
        } else if from < self.active && self.active <= to {
            self.active -= 1;
        } else if to <= self.active && self.active < from {
            self.active += 1;
        }
        Ok(())
    }

    /// Set the active grid by name.
    pub fn set_active(&mut self, name: &str) -> Result<(), String> {
        let idx = self.index_of(name).ok_or_else(|| format!("unknown grid '{name}'"))?;
        self.active = idx;
        Ok(())
    }

    fn to_value(&self) -> Value {
        let mut m = BTreeMap::new();
        m.insert("active".into(), Value::Int(self.active as i64));
        m.insert("grids".into(), Value::List(self.grids.iter().map(Grid::to_value).collect()));
        Value::Map(m)
    }

    fn from_value(v: &Value) -> Option<Self> {
        let Value::Map(m) = v else { return None };
        let Value::Int(active) = m.get("active")? else { return None };
        let Value::List(items) = m.get("grids")? else { return None };
        let grids: Vec<Grid> = items.iter().map(Grid::from_value).collect::<Option<_>>()?;
        if grids.is_empty() || *active < 0 || (*active as usize) >= grids.len() {
            return None;
        }
        Some(GridList { grids, active: *active as usize })
    }
}

/// True if the grid lists differ, so a save must rewrite them.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.grids != b.grids
}

/// Read `ticad:grids` from `root` into `b.grids`, falling back to the default grid list.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(v) = ext::get_value(root, EXT_KEY)
        && let Some(list) = GridList::from_value(&v)
    {
        b.grids = list;
    }
}

/// Write `b.grids` to `root` as `ticad:grids` (or remove it when equal to the default).
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.grids == GridList::default() {
        ext::remove(root, EXT_KEY);
        return Ok(());
    }
    ext::set_value(root, EXT_KEY, &b.grids.to_value())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_axis_ties_and_negative_rounding() {
        // Spacing = 100, origin = 0: exact half-spacing ties (50, -50, 150, -150) round away from 0.
        assert_eq!(nearest_axis(50, 0, 100), 100);
        assert_eq!(nearest_axis(-50, 0, 100), -100);
        assert_eq!(nearest_axis(150, 0, 100), 200);
        assert_eq!(nearest_axis(-150, 0, 100), -200);

        // Non-tie negative rounding.
        assert_eq!(nearest_axis(-49, 0, 100), 0);
        assert_eq!(nearest_axis(-51, 0, 100), -100);
        assert_eq!(nearest_axis(-149, 0, 100), -100);
        assert_eq!(nearest_axis(-151, 0, 100), -200);

        // Non-zero origin: ties round away from origin = 1000.
        assert_eq!(nearest_axis(1050, 1000, 100), 1100);
        assert_eq!(nearest_axis(950, 1000, 100), 900);
        assert_eq!(nearest_axis(951, 1000, 100), 1000);
        assert_eq!(nearest_axis(949, 1000, 100), 900);

        // Polar grid returns point unchanged.
        let polar = Grid {
            name: "polar".into(),
            spacing_x: 100,
            spacing_y: 100,
            origin: Point::ZERO,
            kind: GridKind::Polar,
        };
        assert_eq!(polar.nearest(Point::new(37, -83)), Point::new(37, -83));
    }
}
