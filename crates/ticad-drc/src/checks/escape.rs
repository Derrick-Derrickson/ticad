//! Escape feasibility and pad dispersal of dense packages (T3.035, REQ_RUL_095, REQ_RUL_096,
//! ARCH_DRC_009).
//!
//! A dense package is a footprint with at least [`MIN_PINS`] pads laid out on an area grid: at
//! least three rows and three columns, a pitch from [`MIN_PITCH`] to [`MAX_PITCH`], every pad
//! on a grid site and at least half the sites holding a pad. For each:
//!
//! - `escape_feasibility` estimates whether its pins can be escaped on the board's signal layers
//!   (copper layers of type `signal` or `mixed`). No routing is attempted. The grid is split into
//!   rings from the outside in, and the pins to escape are the pads with a net. Between two
//!   adjacent pads a channel of `pitch - pad size` holds `n` tracks of the resolved track width
//!   with the resolved clearance on both sides of each. On each layer the outermost ring left
//!   escapes directly and the rings inside it escape through the channels of that ring, as long
//!   as their pins fit in its capacity (`n` tracks times the channels of the ring); the next
//!   layer starts from the first pin left, reached by vias. A violation gives the layers the
//!   estimate needs, the signal layers the board has and the pins left over on the board's
//!   layers. Track width and clearance come from the resolver for the package's first pin with a
//!   net, so a rule scoped to the package or its nets is used.
//! - `pad_dispersal` checks pad-to-pad spacing and pad density against the assembly rules:
//!   `pad_spacing` (`min`, a length: the smallest edge-to-edge gap between two pads of the
//!   package) and `pad_density` (`max`, a count: pads per square centimetre of the pads' box).
//!   The rules are looked up for the package (its first pad) through the resolver.

use ticad_geom::index::pad_prims;
use ticad_geom::par::Cancelled;
use ticad_geom::prim::gap;
use ticad_geom::{ItemRef, Prim};
use ticad_model::{Board, Footprint, LayerId, NetId, Nm, Pad, Point};
use ticad_rules::resolver::Resolver;
use ticad_rules::scope::Subject;
use ticad_rules::{RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{Violation, DRC_EPSILON};

/// The fewest pads a dense package has.
pub const MIN_PINS: usize = 36;
/// The largest pitch of a dense package (1.27 mm).
pub const MAX_PITCH: Nm = 1_270_000;
/// The smallest pitch taken as a package grid (0.3 mm): closer pads are not an area array.
pub const MIN_PITCH: Nm = 300_000;
/// Grid snapping tolerance (1 um).
const SNAP: f64 = 1_000.0;

/// Estimates whether the pins of dense packages can be escaped on the signal layers.
pub struct EscapeFeasibilityCheck;
/// Checks pad spacing and density of dense packages against the assembly rules.
pub struct PadDispersalCheck;

impl Check for EscapeFeasibilityCheck {
    fn id(&self) -> &'static str {
        "escape_feasibility"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        Ok(escape_in(ctx.board, scope))
    }
}

impl Check for PadDispersalCheck {
    fn id(&self) -> &'static str {
        "pad_dispersal"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        Ok(dispersal_in(ctx.board, scope))
    }
}

/// Registers the escape and dispersal checks.
pub fn register(reg: &mut Registry) {
    reg.register(EscapeFeasibilityCheck);
    reg.register(PadDispersalCheck);
}

/// A dense package: its pads on a grid of `rows` x `cols` at `pitch`, by grid cell.
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub pitch: Nm,
    /// `(row, col, pad index)` for each pad.
    pub cells: Vec<(usize, usize, usize)>,
}

impl Grid {
    /// The ring of a cell: 0 for the outer ring.
    pub fn ring(&self, r: usize, c: usize) -> usize {
        r.min(c).min(self.rows - 1 - r).min(self.cols - 1 - c)
    }

    /// The grid sites on ring `k`, and so the channels between them.
    pub fn sites(&self, k: usize) -> usize {
        let (h, w) = (self.rows.saturating_sub(2 * k), self.cols.saturating_sub(2 * k));
        match (h, w) {
            (0, _) | (_, 0) => 0,
            (1, w) => w,
            (h, 1) => h,
            (h, w) => 2 * (h + w) - 4,
        }
    }

    pub fn rings(&self) -> usize {
        self.rows.min(self.cols).div_ceil(2)
    }
}

/// The footprint's pads in its own frame: rotated back by its angle about its position.
fn local(f: &Footprint, p: Point) -> (f64, f64) {
    let (s, c) = (-f.angle).to_radians().sin_cos();
    let (dx, dy) = ((p.x - f.pos.x) as f64, (p.y - f.pos.y) as f64);
    (dx * c - dy * s, dx * s + dy * c)
}

/// Sorted distinct values (within `SNAP`).
fn distinct(mut v: Vec<f64>) -> Vec<f64> {
    v.sort_by(f64::total_cmp);
    v.dedup_by(|a, b| (*a - *b).abs() < SNAP);
    v
}

/// The area grid of a footprint, when it is a dense package.
pub fn grid(f: &Footprint) -> Option<Grid> {
    let pads: Vec<(usize, &Pad)> = f.pads.iter().enumerate().filter(|(_, p)| !p.number.is_empty()).collect();
    if pads.len() < MIN_PINS {
        return None;
    }
    let pts: Vec<(f64, f64)> = pads.iter().map(|(_, p)| local(f, p.pos)).collect();
    let xs = distinct(pts.iter().map(|p| p.0).collect());
    let ys = distinct(pts.iter().map(|p| p.1).collect());
    let step = |v: &[f64]| v.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
    let pitch = step(&xs).min(step(&ys));
    if !pitch.is_finite() || pitch > MAX_PITCH as f64 + SNAP || pitch < MIN_PITCH as f64 - SNAP {
        return None;
    }
    let (x0, y0) = (xs[0], ys[0]);
    let cols = ((xs[xs.len() - 1] - x0) / pitch).round() as usize + 1;
    let rows = ((ys[ys.len() - 1] - y0) / pitch).round() as usize + 1;
    if rows < 3 || cols < 3 || rows * cols > 2 * pads.len() {
        return None;
    }
    let mut cells = Vec::with_capacity(pads.len());
    for ((i, _), (x, y)) in pads.iter().zip(&pts) {
        let (c, r) = ((x - x0) / pitch, (y - y0) / pitch);
        if (c - c.round()).abs() * pitch > SNAP * 10.0 || (r - r.round()).abs() * pitch > SNAP * 10.0 {
            return None;
        }
        cells.push((r.round() as usize, c.round() as usize, *i));
    }
    Some(Grid { rows, cols, pitch: pitch.round() as Nm, cells })
}

/// The number of tracks of width `w` that fit in a channel of `chan` with clearance `c` to the
/// pads on both sides and between tracks.
pub fn tracks_per_channel(chan: Nm, w: Nm, c: Nm) -> usize {
    if w + c <= 0 || chan <= c {
        return 0;
    }
    ((chan - c) / (w + c)).max(0) as usize
}

/// The escape estimate: the layers needed for `pins` (pins to escape on each ring, outer first)
/// with `n` tracks per channel and `sites` channels per ring.
pub fn layers_needed(pins: &[usize], sites: &[usize], n: usize) -> (usize, Vec<usize>) {
    let mut left: Vec<usize> = pins.to_vec();
    let mut per_layer = Vec::new();
    let mut ring = 0;
    while ring < left.len() {
        if left[ring] == 0 {
            ring += 1;
            continue;
        }
        // The outer ring left escapes directly; the rings inside share its channels.
        let mut escaped = left[ring];
        left[ring] = 0;
        let mut cap = n * sites[ring];
        let mut k = ring + 1;
        while k < left.len() && cap > 0 {
            let take = left[k].min(cap);
            left[k] -= take;
            cap -= take;
            escaped += take;
            if left[k] > 0 {
                break;
            }
            k += 1;
        }
        per_layer.push(escaped);
        ring += 1;
        while ring < left.len() && left[ring] == 0 {
            ring += 1;
        }
    }
    (per_layer.len(), per_layer)
}

fn signal_layers(b: &Board) -> usize {
    let copper = b.copper_layers();
    let typed: Vec<_> = b.layers.iter().filter(|l| copper.contains(l.id)).collect();
    if typed.is_empty() {
        return copper.iter().count();
    }
    typed.iter().filter(|l| matches!(l.kind.as_str(), "signal" | "mixed" | "")).count()
}

fn subject<'a>(fi: usize, f: &Footprint, prims: &'a [Prim]) -> Subject<'a> {
    let (pi, net) = f.pads.iter().enumerate().find(|(_, p)| !p.net.is_none()).map_or((0, NetId::NONE), |(i, p)| (i, p.net));
    Subject { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, net, prims }
}

fn violation(b: &Board, kind: &'static str, f: &Footprint, text: String, severity: Severity) -> Violation {
    let mut v = Violation::new(b, kind, text, Vec::new(), f.pos, Some(f.layer), None, None).with_severity(severity);
    v.item_uuids = vec![f.uuid.clone()];
    v
}

fn mm(n: Nm) -> String {
    let t = format!("{:.3}", n as f64 / 1e6);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn in_scope(f: &Footprint, scope: Region) -> bool {
    scope.is_none_or(|r| f.pads.iter().any(|p| r.contains(p.pos)) || r.contains(f.pos))
}

fn escape_in(b: &Board, scope: Region) -> Vec<Violation> {
    let candidates: Vec<(usize, &Footprint, Grid)> =
        b.footprints.iter().enumerate().filter(|(_, f)| in_scope(f, scope)).filter_map(|(i, f)| Some((i, f, grid(f)?))).collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let res = Resolver::new(b);
    let have = signal_layers(b);
    let mut out = Vec::new();
    for (fi, f, g) in candidates {
        let cu = if f.layer == LayerId::B_CU { LayerId::B_CU } else { LayerId::F_CU };
        let prims: Vec<Prim> = f.pads.iter().flat_map(pad_prims).collect();
        let s = subject(fi, f, &prims);
        let w = res.value(b, &RuleKind::TrackWidth, s, Some(cu));
        let w = w.opt.or(w.min).unwrap_or(0).max(1);
        let c = res.value(b, &RuleKind::Clearance, s, Some(cu));
        let c = c.min.or(c.opt).unwrap_or(0);
        let pad = g.cells.iter().map(|&(_, _, i)| f.pads[i].size.0.max(f.pads[i].size.1)).max().unwrap_or(0);
        let n = tracks_per_channel(g.pitch - pad, w, c);
        let mut pins = vec![0usize; g.rings()];
        for &(r, col, i) in &g.cells {
            if !f.pads[i].net.is_none() {
                pins[g.ring(r, col)] += 1;
            }
        }
        let sites: Vec<usize> = (0..pins.len()).map(|k| g.sites(k)).collect();
        let (need, per_layer) = layers_needed(&pins, &sites, n);
        if need > have {
            let total: usize = pins.iter().sum();
            let done: usize = per_layer.iter().take(have).sum();
            let text = format!(
                "{} ({} pins to escape, {} mm pitch): estimated {need} signal layers needed, the board has {have}; {} pins left after {have} layers ({n} tracks per channel at {} mm width and {} mm clearance; an estimate, no routing attempted)",
                f.reference,
                total,
                mm(g.pitch),
                total - done,
                mm(w),
                mm(c)
            );
            let mut v = violation(b, "escape_feasibility", f, text, Severity::Warning);
            v.required = Some(need as Nm);
            v.actual = Some(have as Nm);
            out.push(v);
        }
    }
    out
}

fn dispersal_in(b: &Board, scope: Region) -> Vec<Violation> {
    let spacing = RuleKind::Other("pad_spacing".into());
    let density = RuleKind::Other("pad_density".into());
    if !b.custom_rules.contains("pad_spacing") && !b.custom_rules.contains("pad_density") {
        return Vec::new();
    }
    let res = Resolver::new(b);
    let mut out = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        if !in_scope(f, scope) {
            continue;
        }
        let Some(g) = grid(f) else { continue };
        let cu = if f.layer == LayerId::B_CU { LayerId::B_CU } else { LayerId::F_CU };
        let prims: Vec<Prim> = f.pads.iter().flat_map(pad_prims).collect();
        let s = subject(fi, f, &prims);
        // Spacing: the smallest edge-to-edge gap between neighbouring pads.
        if let (Some(min), _, Some(rule), sev) = res.item_limits_rule(b, &spacing, s, Some(cu))
            && sev != Severity::Ignore
        {
            let shapes: Vec<Vec<Prim>> = g.cells.iter().map(|&(_, _, i)| pad_prims(&f.pads[i])).collect();
            let mut best = (f64::INFINITY, 0, 0);
            for a in 0..g.cells.len() {
                for z in a + 1..g.cells.len() {
                    let (ra, ca, _) = g.cells[a];
                    let (rz, cz, _) = g.cells[z];
                    if ra.abs_diff(rz) > 1 || ca.abs_diff(cz) > 1 {
                        continue;
                    }
                    let d = shapes[a].iter().flat_map(|p| shapes[z].iter().map(move |q| gap(p, q))).fold(f64::INFINITY, f64::min);
                    if d < best.0 {
                        best = (d, a, z);
                    }
                }
            }
            if best.0.is_finite() && best.0 + DRC_EPSILON < min as f64 {
                let (pa, pz) = (&f.pads[g.cells[best.1].2], &f.pads[g.cells[best.2].2]);
                let got = best.0.round() as Nm;
                let text = format!("{}: pads {} and {} are {} mm apart; rule '{rule}' requires at least {} mm", f.reference, pa.number, pz.number, mm(got), mm(min));
                let mut v = violation(b, "pad_dispersal", f, text, sev);
                v.items = vec![ItemRef::Pad { fp: fi as u32, pad: g.cells[best.1].2 as u32 }, ItemRef::Pad { fp: fi as u32, pad: g.cells[best.2].2 as u32 }];
                v.required = Some(min);
                v.actual = Some(got);
                out.push(v);
            }
        }
        // Density: pads per square centimetre of the pads' box.
        if let (_, Some(max), Some(rule), sev) = res.item_limits_rule(b, &density, s, Some(cu))
            && sev != Severity::Ignore
        {
            let bx = prims.iter().map(Prim::bbox).reduce(|a, b| a.union(&b));
            if let Some(bx) = bx {
                let cm2 = (bx.width() as f64 / 1e7) * (bx.height() as f64 / 1e7);
                let per = if cm2 > 0.0 { g.cells.len() as f64 / cm2 } else { f64::INFINITY };
                if per > max as f64 {
                    let text = format!("{}: {:.0} pads per square cm; rule '{rule}' allows at most {max}", f.reference, per);
                    let mut v = violation(b, "pad_dispersal", f, text, sev);
                    v.required = Some(max);
                    v.actual = Some(per.round() as Nm);
                    out.push(v);
                }
            }
        }
    }
    out
}
