//! `ticad bench`: rip up routed connections on corpus boards and measure how well (and how
//! cheaply) a model re-routes them, per harness mode.

use crate::model::Model;
use crate::{Agent, AgentConfig, RunStats};
use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_model::{Board, NetId, PadKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Streaming tl harness.
    Native,
    /// One JSON tool call per action.
    Tools,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub board: PathBuf,
    pub nets: Vec<String>,
}

/// Shape of the routing on a set of nets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Quality {
    pub length_mm: f64,
    pub segments: usize,
    pub vias: usize,
    /// Segments not on the 45/90-degree grid.
    pub off_angle: usize,
}

impl Quality {
    pub fn of(b: &Board, nets: &[String]) -> Quality {
        use ticad_model::TrackGeom;
        let ids: Vec<NetId> = nets.iter().filter_map(|n| b.net(n)).collect();
        let mut q = Quality::default();
        for t in b.tracks.iter().filter(|t| ids.contains(&t.net)) {
            q.segments += 1;
            let (a, c) = match t.geom {
                TrackGeom::Segment { a, b } => (a, b),
                TrackGeom::Arc { start, end, .. } => (start, end),
            };
            q.length_mm += a.dist(c) / 1e6;
            let ang = ((c.y - a.y) as f64).atan2((c.x - a.x) as f64).to_degrees().rem_euclid(45.0);
            if ang.min(45.0 - ang) > 0.5 {
                q.off_angle += 1;
            }
        }
        q.vias = b.vias.iter().filter(|v| ids.contains(&v.net)).count();
        q
    }
}

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub task: String,
    pub mode: String,
    pub target: usize,
    pub routed: usize,
    pub clearance_errors: usize,
    pub stats: RunStats,
    /// Routing of the ripped nets after the run, and in the original board.
    pub quality: Quality,
    pub original: Quality,
}

impl Score {
    /// Every token the model processed or produced (uncached + cache writes + cache reads + output).
    pub fn total_tokens(&self) -> u64 {
        let u = &self.stats.usage;
        u.input + u.cache_write + u.cache_read + u.output
    }

    pub fn row(&self) -> String {
        let u = &self.stats.usage;
        format!(
            "{:<24} {:<6} routed {:>2}/{:<2} drc {:>2} | turns {:>3} lines {:>4} rej {:>3} img {:>3} | in {:>6} cache_w {:>7} cache_r {:>8} out {:>6} | total/conn {:>7.0} out/conn {:>5.0} | len {:>6.1}mm (orig {:>6.1}) seg {:>3} (orig {:>3}) via {} off45 {} | {}",
            self.task,
            self.mode,
            self.routed,
            self.target,
            self.clearance_errors,
            self.stats.turns,
            self.stats.lines,
            self.stats.rejects,
            self.stats.images,
            u.input,
            u.cache_write,
            u.cache_read,
            u.output,
            if self.routed > 0 { self.total_tokens() as f64 / self.routed as f64 } else { f64::NAN },
            if self.routed > 0 { u.output as f64 / self.routed as f64 } else { f64::NAN },
            self.quality.length_mm,
            self.original.length_mm,
            self.quality.segments,
            self.original.segments,
            self.quality.vias,
            self.quality.off_angle,
            self.stats.stop
        )
    }
}

/// Pick up to `n` short two-pad SMD/THT nets that are fully routed in the original board.
pub fn pick_nets(b: &Board, n: usize) -> Vec<String> {
    let mut cands: Vec<(i64, String)> = Vec::new();
    for (id, name) in b.nets.iter().enumerate().skip(1) {
        let id = NetId(id as u32);
        let pads: Vec<_> = b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.net == id && p.kind != PadKind::NpThruHole).collect();
        if pads.len() != 2 || b.zones.iter().any(|z| z.net == id) {
            continue;
        }
        if !b.tracks.iter().any(|t| t.net == id) {
            continue;
        }
        let d = (pads[0].pos.dist(pads[1].pos)) as i64;
        cands.push((d, name.clone()));
    }
    cands.sort();
    // Spread across lengths: take every k-th.
    let k = (cands.len() / n.max(1)).max(1);
    cands.into_iter().step_by(k).take(n).map(|c| c.1).collect()
}

pub fn run_task<M: Model>(model: M, mode: Mode, task: &Task, cfg: &AgentConfig, out: Option<&Path>, log: &mut dyn FnMut(&str)) -> Score {
    // Work on a private copy: the model may write `save`, which must never touch the corpus.
    let work = WorkDir(std::env::temp_dir().join(format!("ticad-bench-{}-{}", std::process::id(), rand_suffix())));
    std::fs::create_dir_all(&work.0).expect("temp dir");
    let board = work.0.join(task.board.file_name().unwrap());
    std::fs::copy(&task.board, &board).expect("copy board");
    for ext in ["kicad_pro", "kicad_dru"] {
        let _ = std::fs::copy(task.board.with_extension(ext), board.with_extension(ext));
    }
    let mut e = Engine::new();
    e.open(&board).expect("open");
    let original = Quality::of(e.board().unwrap(), &task.nets);
    for n in task.nets.iter() {
        let _ = e.rip_net(n);
    }
    let before = ticad_engine::unrouted_count(e.board().unwrap());
    let target = task.nets.iter().map(|n| net_unrouted(e.board().unwrap(), n)).sum::<usize>();
    let goal = format!(
        "Route these nets so they have no unrouted connections, without design-rule violations: {}. Leave everything else as it is.",
        task.nets.join(", ")
    );
    let mut model = model;
    let stats = match mode {
        Mode::Native => {
            let mut a = Agent::new(model, cfg.clone(), &e, &goal);
            a.run(&mut e, log)
        }
        Mode::Tools => crate::toolagent::run(&mut model, cfg, &mut e, &goal, log),
    };
    let b = e.board().unwrap();
    let after: usize = task.nets.iter().map(|n| net_unrouted(b, n)).sum();
    let _ = before;
    let idx = ticad_geom_index(b);
    let errs = ticad_drc_count(b, &idx, &task.nets);
    let quality = Quality::of(b, &task.nets);
    let name = format!("{}:{}", task.board.file_stem().unwrap().to_string_lossy(), task.nets.len());
    if let Some(dir) = out {
        // The routed board, plus the session as replayable tl (see the replay example).
        let stem = format!("{}-{mode:?}", name.replace(':', "-"));
        let _ = std::fs::create_dir_all(dir);
        let _ = e.save(Some(&dir.join(format!("{stem}.kicad_pcb"))));
        let replay_mode = match mode {
            Mode::Tools => "all",
            Mode::Native if cfg.stop_on_query => "stop",
            Mode::Native => "batch",
        };
        let mut tl = format!("#@@MODE {replay_mode}\n#@@BOARD {}\n#@@NETS {}\n", task.board.display(), task.nets.join(" "));
        for c in &stats.transcript {
            tl.push_str("#@@CALL\n");
            tl.push_str(c.trim_end_matches('\n'));
            tl.push('\n');
        }
        let _ = std::fs::write(dir.join(format!("{stem}.tl")), tl);
    }
    Score { task: name, mode: format!("{mode:?}"), target, routed: target.saturating_sub(after), clearance_errors: errs, stats, quality, original }
}

/// The private copy of one task's board and its project files, removed when the task ends.
struct WorkDir(std::path::PathBuf);

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn net_unrouted(b: &Board, n: &str) -> usize {
    let Some(id) = b.net(n) else { return 0 };
    ticad_conn_ratsnest(b).into_iter().filter(|e| e == &id).count()
}

// Small indirections keep the dependency list in one place.
fn ticad_conn_ratsnest(b: &Board) -> Vec<NetId> {
    ticad_engine_ratsnest_nets(b)
}
fn ticad_engine_ratsnest_nets(b: &Board) -> Vec<NetId> {
    ticad_engine::ratsnest_nets(b)
}
fn ticad_geom_index(b: &Board) -> std::sync::Arc<ticad_engine::CopperIndexHandle> {
    std::sync::Arc::new(ticad_engine::CopperIndexHandle::build(b))
}
fn ticad_drc_count(b: &Board, idx: &ticad_engine::CopperIndexHandle, nets: &[String]) -> usize {
    idx.clearance_errors_on(b, nets)
}

pub fn default_tasks(root: &Path, nets_per_board: usize) -> Vec<Task> {
    ["pic_programmer/pic_programmer", "ecc83/ecc83-pp", "interf_u/interf_u", "multichannel/multichannel_mixer"]
        .iter()
        .filter_map(|n| {
            let p = root.join(format!("{n}.kicad_pcb"));
            let (b, _) = ticad_model::load(&p).ok()?;
            Some(Task { nets: pick_nets(&b, nets_per_board), board: p })
        })
        .collect()
}

/// Oracle "model" for offline benchmarking: replays the original routing of the ripped nets as
/// tl. Any REJECT here is a false positive in route mode (the original board is DRC-clean).
pub fn oracle_script(original: &Board, nets: &[String]) -> String {
    use ticad_model::TrackGeom;
    let mut s = String::new();
    for n in nets {
        let Some(id) = original.net(n) else { continue };
        for t in original.tracks.iter().filter(|t| t.net == id) {
            let (a, b) = match t.geom {
                TrackGeom::Segment { a, b } => (a, b),
                TrackGeom::Arc { start, end, .. } => (start, end),
            };
            s.push_str(&format!("@{a} {} net {n} w{}\n> {b}\n.\n", t.layer, ticad_model::fmt_mm(t.width)));
        }
        for v in original.vias.iter().filter(|v| v.net == id) {
            s.push_str(&format!("@{} {} net {n}\nv {}\n.\n", v.pos, v.layers.0, v.layers.1));
        }
    }
    s.push_str("done\n");
    s
}

/// Per-mode totals and the native/tools ratios.
pub fn summary(rows: &[Score]) -> String {
    let agg = |m: &str| {
        let r: Vec<&Score> = rows.iter().filter(|s| s.mode == m).collect();
        let routed: usize = r.iter().map(|s| s.routed).sum();
        let target: usize = r.iter().map(|s| s.target).sum();
        let drc: usize = r.iter().map(|s| s.clearance_errors).sum();
        let total: u64 = r.iter().map(|s| s.total_tokens()).sum();
        let out: u64 = r.iter().map(|s| s.stats.usage.output).sum();
        let turns: usize = r.iter().map(|s| s.stats.turns).sum();
        let len: f64 = r.iter().map(|s| s.quality.length_mm).sum();
        let olen: f64 = r.iter().map(|s| s.original.length_mm).sum();
        let segs: usize = r.iter().map(|s| s.quality.segments).sum();
        let vias: usize = r.iter().map(|s| s.quality.vias).sum();
        let off: usize = r.iter().map(|s| s.quality.off_angle).sum();
        (routed, target, drc, total, out, turns, len, olen, segs, vias, off)
    };
    let mut s = String::new();
    let (n, t) = (agg("Native"), agg("Tools"));
    for (name, a) in [("Native", n), ("Tools", t)] {
        if a.1 == 0 {
            continue;
        }
        let per = |x: u64| if a.0 > 0 { x as f64 / a.0 as f64 } else { f64::NAN };
        s.push_str(&format!(
            "{name:<6} routed {}/{} drc {} | turns {} | total {} ({:.0}/routed conn) | out {} ({:.0}/routed conn) | length {:.1}mm vs original {:.1}mm ({:+.1}%) | segments {} vias {} off-45 {}\n",
            a.0, a.1, a.2, a.5, a.3, per(a.3), a.4, per(a.4), a.6, a.7, 100.0 * (a.6 / a.7 - 1.0), a.8, a.9, a.10
        ));
    }
    if n.0 > 0 && t.0 > 0 {
        let pn = |x: u64, r: usize| x as f64 / r as f64;
        s.push_str(&format!(
            "tools/native per routed connection: total tokens {:.2}x, output tokens {:.2}x, turns {:.2}x\n",
            pn(t.3, t.0) / pn(n.3, n.0),
            pn(t.4, t.0) / pn(n.4, n.0),
            (t.5 as f64 / t.0 as f64) / (n.5 as f64 / n.0 as f64)
        ));
    }
    s
}
