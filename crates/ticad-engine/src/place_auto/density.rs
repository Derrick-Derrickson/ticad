//! Placement density and connection congestion grids (T3.025, REQ_BRD_137, ARCH_PLACE_002).

use crate::airwire_edges;
use crate::pipeline::{conn, current};
use std::fmt::Write as _;
use std::sync::Arc;
use ticad_conn::Connectivity;
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_model::units::{Point, Rect};
use ticad_model::{to_mm, Board};

/// Pipeline stage key for cached [`DensityMaps`].
pub const STAGE_KEY: StageKey = "density";

const AFTER: &[StageKey] = &[conn::KEY];

/// Display mode for the placement density / connection congestion overlay.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum DensityMode {
    #[default]
    Off,
    Placement,
    Congestion,
}

impl DensityMode {
    /// Parse a mode string (`off`, `placement`, or `congestion`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Self::Off),
            "placement" | "density" => Some(Self::Placement),
            "congestion" | "ratsnest" => Some(Self::Congestion),
            _ => None,
        }
    }

    /// Canonical lowercase mode name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Placement => "placement",
            Self::Congestion => "congestion",
        }
    }
}

/// Placement density or connection congestion over a region, normalised to `0..=1`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatGrid {
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
    pub values: Vec<f64>,
    pub raw_values: Vec<f64>,
    pub max_raw: f64,
    pub capacity: f64,
    pub mode: DensityMode,
}

impl HeatGrid {
    /// Build a placement density grid over `(x0, y0, w, h)` in millimetres.
    pub fn build(b: &Board, x0: f64, y0: f64, w: f64, h: f64) -> HeatGrid {
        Self::build_mode(b, None, x0, y0, w, h, DensityMode::Placement)
    }

    /// Build either a placement density grid or a connection congestion grid over `(x0, y0, w, h)` mm.
    pub fn build_mode(
        b: &Board,
        conn: Option<&Connectivity>,
        x0: f64,
        y0: f64,
        w: f64,
        h: f64,
        mode: DensityMode,
    ) -> HeatGrid {
        let w = w.max(1.0);
        let h = h.max(1.0);
        let cell = (w.max(h) / 24.0).max(0.5);
        let (nx, ny) = (
            (w / cell).ceil().max(1.0) as usize,
            (h / cell).ceil().max(1.0) as usize,
        );
        let mut raw_values = vec![0.0f64; nx * ny];
        let effective_mode = match mode {
            DensityMode::Off => DensityMode::Placement,
            other => other,
        };

        let mut capacity = 0.0;
        match effective_mode {
            DensityMode::Placement | DensityMode::Off => {
                let mut add = |x: f64, y: f64, val: f64| {
                    let (i, j) = (((x - x0) / cell).floor(), ((y - y0) / cell).floor());
                    if i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny {
                        raw_values[j as usize * nx + i as usize] += val;
                    }
                };
                for f in &b.footprints {
                    for p in &f.pads {
                        add(to_mm(p.pos.x), to_mm(p.pos.y), 1.0);
                    }
                }
                for (ax, ay, cx, cy) in collect_ratsnest_segments(b, conn) {
                    let len = ((cx - ax).powi(2) + (cy - ay).powi(2)).sqrt();
                    let steps = (len / (cell / 2.0)).ceil().max(1.0) as usize;
                    for k in 0..=steps {
                        let t = k as f64 / steps as f64;
                        add(
                            ax + (cx - ax) * t,
                            ay + (cy - ay) * t,
                            0.5 * len / cell / (steps as f64 + 1.0),
                        );
                    }
                }
            }
            DensityMode::Congestion => {
                let copper_layers = b.layers.iter().filter(|l| l.id.is_copper()).count().max(1) as f64;
                let track_w_mm = if b.rules.min_track_width > 0 {
                    to_mm(b.rules.min_track_width)
                } else {
                    0.2
                };
                let clear_mm = if b.rules.min_clearance > 0 {
                    to_mm(b.rules.min_clearance)
                } else {
                    0.2
                };
                let pitch_mm = (track_w_mm + clear_mm).max(0.1);
                capacity = (copper_layers * (cell / pitch_mm)).max(1.0);

                let mut visited = Vec::new();
                for (ax, ay, cx, cy) in collect_ratsnest_segments(b, conn) {
                    visited.clear();
                    let len = ((cx - ax).powi(2) + (cy - ay).powi(2)).sqrt();
                    let steps = (len / (cell * 0.25)).ceil().max(1.0) as usize;
                    for k in 0..=steps {
                        let t = k as f64 / steps as f64;
                        let x = ax + (cx - ax) * t;
                        let y = ay + (cy - ay) * t;
                        let (i, j) = (((x - x0) / cell).floor(), ((y - y0) / cell).floor());
                        if i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny {
                            visited.push(j as usize * nx + i as usize);
                        }
                    }
                    visited.sort_unstable();
                    visited.dedup();
                    for idx in &visited {
                        raw_values[*idx] += 1.0;
                    }
                }
                for v in &mut raw_values {
                    *v /= capacity;
                }
            }
        }

        let max_raw = raw_values.iter().cloned().fold(0.0, f64::max);
        let mut values = raw_values.clone();
        if max_raw > 0.0 {
            values.iter_mut().for_each(|v| *v /= max_raw);
        }
        HeatGrid {
            x0,
            y0,
            cell,
            nx,
            ny,
            values,
            raw_values,
            max_raw,
            capacity,
            mode: effective_mode,
        }
    }

    /// Colour ramp blue (sparse) -> yellow -> red (crowded).
    pub fn colour(v: f64) -> [u8; 3] {
        if v < 0.5 {
            let t = v * 2.0;
            [
                (40.0 + 215.0 * t) as u8,
                (90.0 + 165.0 * t) as u8,
                (255.0 * (1.0 - t)) as u8,
            ]
        } else {
            [255, (255.0 * (1.0 - (v - 0.5) * 2.0)) as u8, 0]
        }
    }

    /// Cells worth drawing: `(x0, y0, x1, y1 in mm, value)`.
    pub fn cells(&self) -> impl Iterator<Item = (f64, f64, f64, f64, f64)> + '_ {
        (0..self.ny)
            .flat_map(move |j| (0..self.nx).map(move |i| (i, j)))
            .filter_map(move |(i, j)| {
                let v = self.values[j * self.nx + i];
                let (x, y) = (
                    self.x0 + i as f64 * self.cell,
                    self.y0 + j as f64 * self.cell,
                );
                (v > 0.02).then_some((x, y, x + self.cell, y + self.cell, v))
            })
    }

    /// Bounding rectangle of the grid in nanometre coordinates.
    pub fn bounds(&self) -> Rect {
        Rect::from_points(
            Point::mm(self.x0, self.y0),
            Point::mm(
                self.x0 + self.nx as f64 * self.cell,
                self.y0 + self.ny as f64 * self.cell,
            ),
        )
    }

    /// Format the grid as structured text for agents (`place.density_map`).
    pub fn format_text(&self) -> String {
        let mut peak_idx = 0usize;
        let mut peak_val = -1.0f64;
        for (idx, &v) in self.values.iter().enumerate() {
            if v > peak_val {
                peak_val = v;
                peak_idx = idx;
            }
        }
        let pi = peak_idx % self.nx.max(1);
        let pj = peak_idx / self.nx.max(1);
        let peak_x = self.x0 + (pi as f64 + 0.5) * self.cell;
        let peak_y = self.y0 + (pj as f64 + 0.5) * self.cell;

        let mut out = format!(
            "density_map mode={} grid={}x{} cell={:.2}mm origin=({:.2},{:.2})mm max_raw={:.3}",
            self.mode.as_str(),
            self.nx,
            self.ny,
            self.cell,
            self.x0,
            self.y0,
            self.max_raw
        );
        if self.mode == DensityMode::Congestion {
            let _ = write!(out, " capacity={:.1}_tracks", self.capacity);
        }
        let _ = writeln!(out, " peak=({peak_x:.2},{peak_y:.2})mm");
        for j in 0..self.ny {
            for i in 0..self.nx {
                let v = self.values[j * self.nx + i];
                let ch = if v <= 0.02 {
                    '.'
                } else if v >= 0.999 {
                    '#'
                } else {
                    let digit = ((v * 9.0).ceil() as u8).clamp(1, 9);
                    (b'0' + digit) as char
                };
                out.push(ch);
            }
            if j + 1 < self.ny {
                out.push('\n');
            }
        }
        out
    }
}

fn collect_ratsnest_segments(
    b: &Board,
    conn: Option<&Connectivity>,
) -> Vec<(f64, f64, f64, f64)> {
    if let Some(c) = conn {
        c.ratsnest
            .iter()
            .map(|e| (to_mm(e.a.x), to_mm(e.a.y), to_mm(e.b.x), to_mm(e.b.y)))
            .collect()
    } else {
        airwire_edges(b)
            .0
            .into_iter()
            .map(|(a, c, _, _)| (to_mm(a.x), to_mm(a.y), to_mm(c.x), to_mm(c.y)))
            .collect()
    }
}

/// Cached placement density and connection congestion maps for a board revision.
#[derive(Clone, Debug)]
pub struct DensityMaps {
    pub board_bounds: Rect,
    pub placement: HeatGrid,
    pub congestion: HeatGrid,
}

impl DensityMaps {
    /// Compute both placement density and connection congestion grids for `b`.
    pub fn compute(b: &Board, conn: Option<&Connectivity>) -> Self {
        let bbox = b.bbox();
        let (x0, y0, w, h) = if bbox.is_empty() {
            (0.0, 0.0, 100.0, 100.0)
        } else {
            (
                to_mm(bbox.min.x),
                to_mm(bbox.min.y),
                to_mm(bbox.width()).max(1.0),
                to_mm(bbox.height()).max(1.0),
            )
        };
        Self {
            board_bounds: bbox,
            placement: HeatGrid::build_mode(b, conn, x0, y0, w, h, DensityMode::Placement),
            congestion: HeatGrid::build_mode(b, conn, x0, y0, w, h, DensityMode::Congestion),
        }
    }

    /// Return the grid for the given active [`DensityMode`].
    pub fn for_mode(&self, mode: DensityMode) -> Option<&HeatGrid> {
        match mode {
            DensityMode::Off => None,
            DensityMode::Placement => Some(&self.placement),
            DensityMode::Congestion => Some(&self.congestion),
        }
    }
}

/// Pipeline stage that computes [`DensityMaps`] off the UI thread after connectivity.
#[derive(Default)]
pub struct DensityStage;

impl Stage for DensityStage {
    fn key(&self) -> StageKey {
        STAGE_KEY
    }

    fn after(&self) -> &[StageKey] {
        AFTER
    }

    fn run(
        &self,
        _ctx: &JobCtx,
        snap: &Snapshot,
        _dirty: &ChangeSet,
        _previous: Option<&Part>,
    ) -> Part {
        let conn = current::<Connectivity>(snap, conn::KEY);
        let maps = DensityMaps::compute(&snap.board, conn.as_deref());
        Part::Stage(STAGE_KEY, Arc::new(maps))
    }
}
