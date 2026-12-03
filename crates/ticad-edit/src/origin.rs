//! Grid origin, relative origin, Y-axis direction, and coordinate display (REQ_UI_053,
//! REQ_UI_054, REQ_UI_055, REQ_UI_056, ARCH_UI_007).
//!
//! Model coordinates are always stored in nanometres with page origin `(0, 0)` and Y increasing
//! downward. Display readouts and typed coordinate input convert through [`display_coords`],
//! [`model_coords`], and [`model_delta`] using the configured [`ReadoutOrigin`] and
//! [`YAxisDirection`].

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use std::sync::{Arc, Mutex};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::layerdefs::Origins;
use ticad_model::units::{Nm, Point};

/// Preference key for the displayed Y-axis direction (`"down"` or `"up"`).
pub const PREF_Y_AXIS_DIRECTION: &str = "editor.y_axis_direction";

/// Preference key for the coordinate readout origin (`"page"`, `"aux"`, or `"grid"`).
pub const PREF_READOUT_ORIGIN: &str = "editor.readout_origin";

/// Direction in which the displayed Y coordinate increases (REQ_UI_055).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum YAxisDirection {
    /// Y increases downward (matches KiCad/model coordinates).
    #[default]
    Down,
    /// Y increases upward (negates displayed Y relative to the origin).
    Up,
}

impl YAxisDirection {
    /// Parse a Y-axis direction (`"down"`, `"downward"`, `"up"`, or `"upward"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "down" | "downward" | "y_down" => Ok(Self::Down),
            "up" | "upward" | "y_up" => Ok(Self::Up),
            other => Err(format!(
                "unknown Y-axis direction '{other}' (expected down or up)"
            )),
        }
    }

    /// Canonical string identifier for this direction.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Up => "up",
        }
    }
}

/// Which board origin coordinate readouts and absolute typed input are relative to (REQ_UI_056).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReadoutOrigin {
    /// Page / absolute origin `(0, 0)`.
    #[default]
    Page,
    /// Auxiliary (drill/place) origin `board.origins.aux`.
    Aux,
    /// Grid origin `board.origins.grid`.
    Grid,
}

impl ReadoutOrigin {
    /// Parse a readout origin name (`"page"`, `"aux"`/`"auxiliary"`, or `"grid"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "page" | "absolute" => Ok(Self::Page),
            "aux" | "auxiliary" => Ok(Self::Aux),
            "grid" => Ok(Self::Grid),
            other => Err(format!(
                "unknown readout origin '{other}' (expected page, aux, or grid)"
            )),
        }
    }

    /// Canonical string identifier for this origin choice.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Aux => "aux",
            Self::Grid => "grid",
        }
    }
}

/// Shared handle holding the editor's relative (local) coordinate origin (REQ_UI_054).
#[derive(Clone, Debug, Default)]
pub struct RelativeOriginHandle(Arc<Mutex<Point>>);

impl RelativeOriginHandle {
    /// Create a handle initialized to `point`.
    pub fn new(point: Point) -> Self {
        Self(Arc::new(Mutex::new(point)))
    }

    /// Return the current relative origin in model coordinates.
    pub fn get(&self) -> Point {
        *self.0.lock().unwrap()
    }

    /// Set the relative origin in model coordinates.
    pub fn set(&self, point: Point) {
        *self.0.lock().unwrap() = point;
    }

    /// Reset the relative origin to `(0, 0)`.
    pub fn reset(&self) {
        self.set(Point::default());
    }
}

/// Coordinates converted for display in status readouts and typed input (ARCH_UI_007).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayCoords {
    /// X coordinate relative to the selected readout origin (`Nm`).
    pub x: Nm,
    /// Y coordinate relative to the selected readout origin with Y-axis direction applied (`Nm`).
    pub y: Nm,
    /// X offset relative to the relative origin (`Nm`).
    pub dx: Nm,
    /// Y offset relative to the relative origin with Y-axis direction applied (`Nm`).
    pub dy: Nm,
}

impl DisplayCoords {
    /// Primary displayed point `(x, y)`.
    pub fn point(&self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Relative offset `(dx, dy)`.
    pub fn relative_point(&self) -> Point {
        Point::new(self.dx, self.dy)
    }

    /// Euclidean distance in nanometres from the relative origin.
    pub fn distance_nm(&self) -> f64 {
        (self.dx as f64).hypot(self.dy as f64)
    }
}

/// Bundled coordinate display convention for readouts and typed coordinate input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoordDisplay {
    pub origins: Origins,
    pub relative_origin: Point,
    pub readout_origin: ReadoutOrigin,
    pub y_axis: YAxisDirection,
}

impl CoordDisplay {
    /// Build a [`CoordDisplay`] from board origins, relative origin handle, and preferences.
    pub fn from_parts(
        origins: Origins,
        relative: &RelativeOriginHandle,
        prefs: &PrefsHandle,
    ) -> Self {
        Self {
            origins,
            relative_origin: relative.get(),
            readout_origin: readout_origin(prefs),
            y_axis: y_axis_direction(prefs),
        }
    }

    /// Convert a model `point` into [`DisplayCoords`].
    pub fn display_coords(&self, point: Point) -> DisplayCoords {
        display_coords(
            point,
            &self.origins,
            self.relative_origin,
            self.readout_origin,
            self.y_axis,
        )
    }

    /// Convert a displayed absolute point `(x, y)` back into model coordinates.
    pub fn model_coords(&self, x: Nm, y: Nm) -> Point {
        model_coords(x, y, &self.origins, self.readout_origin, self.y_axis)
    }

    /// Convert a displayed relative delta `(dx, dy)` back into a model delta.
    pub fn model_delta(&self, dx: Nm, dy: Nm) -> (Nm, Nm) {
        model_delta(dx, dy, self.y_axis)
    }
}

/// Register the Y-axis direction and readout origin preferences into `schema`.
pub fn register_origin_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_Y_AXIS_DIRECTION).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_Y_AXIS_DIRECTION,
            "Editor",
            "Y-axis direction",
            "Direction in which displayed Y coordinates increase (down or up).",
            PrefValue::String(YAxisDirection::default().as_str().into()),
        ));
    }
    if schema.get(PREF_READOUT_ORIGIN).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_READOUT_ORIGIN,
            "Editor",
            "Coordinate readout origin",
            "Origin used for coordinate readouts and typed absolute coordinates (page, aux, or grid).",
            PrefValue::String(ReadoutOrigin::default().as_str().into()),
        ));
    }
}

/// Return the configured [`YAxisDirection`], defaulting to [`YAxisDirection::Down`].
pub fn y_axis_direction(prefs: &PrefsHandle) -> YAxisDirection {
    prefs
        .get(PREF_Y_AXIS_DIRECTION)
        .and_then(|v| v.as_str().and_then(|s| YAxisDirection::parse(s).ok()))
        .unwrap_or_default()
}

/// Set the [`YAxisDirection`] in user preferences.
pub fn set_y_axis_direction(prefs: &PrefsHandle, dir: YAxisDirection) -> Result<(), String> {
    prefs
        .set(PREF_Y_AXIS_DIRECTION, PrefValue::String(dir.as_str().into()))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Return the configured [`ReadoutOrigin`], defaulting to [`ReadoutOrigin::Page`].
pub fn readout_origin(prefs: &PrefsHandle) -> ReadoutOrigin {
    prefs
        .get(PREF_READOUT_ORIGIN)
        .and_then(|v| v.as_str().and_then(|s| ReadoutOrigin::parse(s).ok()))
        .unwrap_or_default()
}

/// Set the [`ReadoutOrigin`] in user preferences.
pub fn set_readout_origin(prefs: &PrefsHandle, origin: ReadoutOrigin) -> Result<(), String> {
    prefs
        .set(PREF_READOUT_ORIGIN, PrefValue::String(origin.as_str().into()))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Return the model-coordinate point of the chosen [`ReadoutOrigin`].
pub fn readout_origin_point(origins: &Origins, choice: ReadoutOrigin) -> Point {
    match choice {
        ReadoutOrigin::Page => Origins::ABSOLUTE,
        ReadoutOrigin::Aux => origins.aux,
        ReadoutOrigin::Grid => origins.grid,
    }
}

fn apply_y_dir(dy: Nm, y_axis: YAxisDirection) -> Nm {
    match y_axis {
        YAxisDirection::Down => dy,
        YAxisDirection::Up => dy.saturating_neg(),
    }
}

/// Convert a model `point` into displayed coordinates using the active readout origin, relative
/// origin, and Y-axis direction.
pub fn display_coords(
    point: Point,
    origins: &Origins,
    relative_origin: Point,
    readout: ReadoutOrigin,
    y_axis: YAxisDirection,
) -> DisplayCoords {
    let base = readout_origin_point(origins, readout);
    DisplayCoords {
        x: point.x.saturating_sub(base.x),
        y: apply_y_dir(point.y.saturating_sub(base.y), y_axis),
        dx: point.x.saturating_sub(relative_origin.x),
        dy: apply_y_dir(point.y.saturating_sub(relative_origin.y), y_axis),
    }
}

/// Convert displayed absolute coordinates `(x, y)` back to model coordinates using the same
/// readout origin and Y-axis direction as [`display_coords`].
pub fn model_coords(
    x: Nm,
    y: Nm,
    origins: &Origins,
    readout: ReadoutOrigin,
    y_axis: YAxisDirection,
) -> Point {
    let base = readout_origin_point(origins, readout);
    Point::new(
        base.x.saturating_add(x),
        base.y.saturating_add(apply_y_dir(y, y_axis)),
    )
}

/// Convert a displayed relative delta `(dx, dy)` back to a model delta using `y_axis`.
pub fn model_delta(dx: Nm, dy: Nm, y_axis: YAxisDirection) -> (Nm, Nm) {
    (dx, apply_y_dir(dy, y_axis))
}

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn set_grid_origin(e: &mut Engine, point: Point) -> Result<String, String> {
    let current = e.board().map_err(|x| x.0)?.origins;
    let mut next = current;
    next.grid = point;
    if next != current {
        e.apply(vec![Op::SetBoardPart(BoardPart::Origins(next))])
            .map_err(|x| x.0)?;
    }
    Ok("grid origin set".into())
}

fn reset_grid_origin(e: &mut Engine) -> Result<String, String> {
    let current = e.board().map_err(|x| x.0)?.origins;
    let mut next = current;
    next.grid = Point::default();
    if next != current {
        e.apply(vec![Op::SetBoardPart(BoardPart::Origins(next))])
            .map_err(|x| x.0)?;
    }
    Ok("grid origin reset".into())
}

fn spec(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<ParamSpec>,
    example: &str,
    menu: &str,
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some(menu.into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .map(|k| k.to_lowercase())
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

/// Register `grid.origin_set`, `grid.origin_reset`, `origin.relative_set`, and the coordinate
/// display preferences.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_origin_prefs);

    r.register(
        spec(
            "grid.origin_set",
            "Set grid origin",
            "Set the board's grid origin to the point (x, y) without moving any board items.",
            vec![
                ParamSpec::required("x", ParamType::Length)
                    .unit("mm")
                    .doc("Grid origin X coordinate in mm."),
                ParamSpec::required("y", ParamType::Length)
                    .unit("mm")
                    .doc("Grid origin Y coordinate in mm."),
            ],
            "grid.origin_set 10 20",
            "Setup/Grids",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let Some(x) = p.length("x") else {
                return Reply::error("grid.origin_set: missing required parameter 'x'");
            };
            let Some(y) = p.length("y") else {
                return Reply::error("grid.origin_set: missing required parameter 'y'");
            };
            done(set_grid_origin(e, Point::new(x, y)))
        }),
    )?;

    r.register(
        spec(
            "grid.origin_reset",
            "Reset grid origin",
            "Reset the board's grid origin to the default page origin (0, 0) without moving any board items.",
            vec![],
            "grid.origin_reset",
            "Setup/Grids",
        ),
        Box::new(|e: &mut Engine, _: &Params| done(reset_grid_origin(e))),
    )?;

    let rel_handle = r.relative_origin();
    let mut rel_cmd = spec(
        "origin.relative_set",
        "Set relative origin",
        "Set the editor's relative coordinate origin to the point (x, y) for delta coordinate readouts.",
        vec![
            ParamSpec::required("x", ParamType::Length)
                .unit("mm")
                .doc("Relative origin X coordinate in mm."),
            ParamSpec::required("y", ParamType::Length)
                .unit("mm")
                .doc("Relative origin Y coordinate in mm."),
        ],
        "origin.relative_set 10 20",
        "Setup/Origins",
    );
    rel_cmd.read_only = true;
    r.register(
        rel_cmd,
        Box::new(move |_, p: &Params| {
            let Some(x) = p.length("x") else {
                return Reply::error("origin.relative_set: missing required parameter 'x'");
            };
            let Some(y) = p.length("y") else {
                return Reply::error("origin.relative_set: missing required parameter 'y'");
            };
            rel_handle.set(Point::new(x, y));
            Reply::text("relative origin set")
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn y_axis_and_readout_origin_parse_round_trip() {
        assert_eq!(YAxisDirection::parse("down").unwrap(), YAxisDirection::Down);
        assert_eq!(YAxisDirection::parse("UPWARD").unwrap(), YAxisDirection::Up);
        assert!(YAxisDirection::parse("left").is_err());

        assert_eq!(ReadoutOrigin::parse("page").unwrap(), ReadoutOrigin::Page);
        assert_eq!(ReadoutOrigin::parse("auxiliary").unwrap(), ReadoutOrigin::Aux);
        assert_eq!(ReadoutOrigin::parse("GRID").unwrap(), ReadoutOrigin::Grid);
        assert!(ReadoutOrigin::parse("drill").is_err());
    }

    #[test]
    fn display_and_model_round_trip_for_all_origins_and_y_dirs() {
        let origins = Origins {
            grid: Point::mm(3.0, -7.0),
            aux: Point::mm(-2.5, 4.5),
            drill: Point::mm(1.0, 1.0),
        };
        let rel = Point::mm(10.0, 20.0);
        let p = Point::mm(14.0, -5.0);
        for ro in [ReadoutOrigin::Page, ReadoutOrigin::Aux, ReadoutOrigin::Grid] {
            for yd in [YAxisDirection::Down, YAxisDirection::Up] {
                let dc = display_coords(p, &origins, rel, ro, yd);
                assert_eq!(model_coords(dc.x, dc.y, &origins, ro, yd), p);
                let (mdx, mdy) = model_delta(dc.dx, dc.dy, yd);
                assert_eq!(Point::new(rel.x + mdx, rel.y + mdy), p);
            }
        }
    }
}
