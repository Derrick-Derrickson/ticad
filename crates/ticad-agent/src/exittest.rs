//! Live exit tests from the plan.
//!
//! * Phase 2 (`views`): the model locates named pads using only rendered views (no coordinate
//!   queries) and reports their positions; the error must be under 0.1 mm.
//! * Phase 3 (`route`): every routed net of a 2-layer board is ripped up and the model
//!   re-routes it with route mode and views; the result must have no unrouted connections
//!   and no design-rule violations beyond those already on the original board.

use crate::model::Model;
use crate::{Agent, AgentConfig, RunStats};
use std::fmt::Write as _;
use std::path::Path;
use ticad_engine::Engine;
use ticad_model::{to_mm, PadKind};

/// Commands refused in the vision test: everything except `?v` and `done`.
fn vision_only() -> Vec<String> {
    [
        "@*", ">*", "v", "u", ".", "c", "x", "mv", "rot", "del", "rip", "fill", "ck", "rs", "diff", "undo", "redo", "save", "?fp", "?n", "?p", "?u", "?f",
        "?i", "?s", "drc", "?alt", "pick",
        // fit:pad / fit:ref / fit:net centre the view on the item, and the reply states the centre.
        "~fit:pad", "~fit:ref", "~fit:net",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub struct ViewsResult {
    pub report: String,
    pub max_err_mm: f64,
    pub found: usize,
    pub asked: usize,
    pub stats: RunStats,
}

/// Phase 2: locate `n` pads spread over the board from views alone.
pub fn views<M: Model>(model: M, board: &Path, n: usize, cfg: &AgentConfig, transcript: Option<&Path>, log: &mut dyn FnMut(&str)) -> ViewsResult {
    let mut e = Engine::new();
    e.open(board).expect("open");
    let b = e.board().unwrap().clone();
    let mut pads: Vec<(String, f64, f64)> = b
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().filter(|p| p.kind != PadKind::NpThruHole && !p.number.is_empty()).map(move |p| (format!("{}.{}", f.reference, p.number), to_mm(p.pos.x), to_mm(p.pos.y))))
        .collect();
    pads.sort_by(|a, c| a.0.cmp(&c.0));
    let step = (pads.len() / n.max(1)).max(1);
    let targets: Vec<(String, f64, f64)> = pads.into_iter().step_by(step).take(n).collect();
    let names: Vec<&str> = targets.iter().map(|t| t.0.as_str()).collect();
    let goal = format!(
        "Vision test. Find the centre of each of these pads using only views (?v): {}. Coordinate queries are disabled; read positions off the image grid and \
         the transform in the view reply, zooming in as far as you need for 0.05 mm accuracy. For each pad write one line exactly like \
         `found U3.7 at 123.456,78.910` (mm). Then write done.",
        names.join(", ")
    );
    let mut cfg = cfg.clone();
    cfg.deny = vision_only();
    let mut agent = Agent::new(model, cfg, &e, &goal);
    let stats = agent.run(&mut e, log);
    let said = stats.transcript.join("\n");
    if let Some(p) = transcript {
        let mut tl = format!("#@@MODE batch\n#@@BOARD {}\n", board.display());
        for c in &stats.transcript {
            tl.push_str("#@@CALL\n");
            tl.push_str(c.trim_end_matches('\n'));
            tl.push('\n');
        }
        let _ = std::fs::write(p, tl);
    }
    let mut report = String::new();
    let (mut max_err, mut found) = (0.0f64, 0);
    for (name, x, y) in &targets {
        let ans = said.lines().rev().find_map(|l| {
            let rest = l.trim().strip_prefix("found ")?;
            let (pad, at) = rest.split_once(" at ")?;
            if pad.trim() != name {
                return None;
            }
            let (ax, ay) = at.trim().split_once(',')?;
            Some((ax.trim().parse::<f64>().ok()?, ay.trim().parse::<f64>().ok()?))
        });
        match ans {
            Some((ax, ay)) => {
                let err = ((ax - x).powi(2) + (ay - y).powi(2)).sqrt();
                max_err = max_err.max(err);
                found += 1;
                let _ = writeln!(report, "{name:<10} true {x:.3},{y:.3}  said {ax:.3},{ay:.3}  error {err:.3} mm");
            }
            None => {
                max_err = f64::INFINITY;
                let _ = writeln!(report, "{name:<10} true {x:.3},{y:.3}  not reported");
            }
        }
    }
    ViewsResult { report, max_err_mm: max_err, found, asked: targets.len(), stats }
}

pub struct RouteResult {
    pub report: String,
    pub unrouted: usize,
    pub new_violations: usize,
    pub stats: RunStats,
}

/// Phase 3: rip up every routed net and let the model route the board again. The routed
/// board is saved to `out` (and refilled) for an independent check with kicad-cli.
pub fn route<M: Model>(model: M, board: &Path, out: &Path, cfg: &AgentConfig, log: &mut dyn FnMut(&str)) -> RouteResult {
    // Work on a private copy so `save` cannot touch the source board.
    let work = std::env::temp_dir().join(format!("ticad-exittest-{}", std::process::id()));
    std::fs::create_dir_all(&work).expect("temp dir");
    let copy = work.join(board.file_name().unwrap());
    std::fs::copy(board, &copy).expect("copy board");
    for ext in ["kicad_pro", "kicad_dru"] {
        let _ = std::fs::copy(board.with_extension(ext), copy.with_extension(ext));
    }
    let mut e = Engine::new();
    e.open(&copy).expect("open");
    let b = e.board().unwrap().clone();
    let mut nets: Vec<String> = b.tracks.iter().map(|t| b.nets[t.net.0 as usize].clone()).collect();
    nets.sort();
    nets.dedup();
    for n in &nets {
        let _ = e.rip_net(n);
    }
    let start = ticad_engine::unrouted_count(e.board().unwrap());
    // Long jobs run in episodes: each starts a fresh conversation on the same board (the board
    // carries the progress), so context never outgrows the model. Stops when routed, when the
    // model says done with nothing left, after two episodes without progress, or at max_turns.
    let episode_turns = cfg.max_turns.min(30);
    let mut stats = RunStats::default();
    let mut model = model;
    let mut stalled = 0;
    let mut episode = 0;
    while stats.turns < cfg.max_turns {
        episode += 1;
        let left = ticad_engine::unrouted_count(e.board().unwrap());
        let goal = if episode == 1 {
            format!(
                "All tracks on this board have been removed ({start} unrouted connections over {} nets). Route the whole board so it has no unrouted \
                 connections and no new design-rule violations. Use ?u to see what is left. Refill zones (fill) and check with drc before you finish; \
                 violations marked [pre-existing] were there before and are not your concern. Write done when finished.",
                nets.len()
            )
        } else {
            format!(
                "You are continuing a board that is being re-routed from scratch (episode {episode}). Earlier work is already on the board: \
                 {left} of the original {start} connections are still unrouted. Route the rest without new design-rule violations (use ?u to see \
                 them; tracks already there may be moved or ripped if they block). Refill zones (fill) and check with drc before you finish; \
                 violations marked [pre-existing] were there before the job started. Write done when finished."
            )
        };
        let mut ecfg = cfg.clone();
        ecfg.max_turns = episode_turns.min(cfg.max_turns - stats.turns);
        let mut agent = Agent::new(model, ecfg, &e, &goal);
        let st = agent.run(&mut e, log);
        model = agent.model;
        stats.turns += st.turns;
        stats.lines += st.lines;
        stats.rejects += st.rejects;
        stats.images += st.images;
        stats.usage.add(st.usage);
        stats.transcript.extend(st.transcript.iter().cloned());
        stats.stop = format!("episode {episode}: {}", st.stop);
        let now = ticad_engine::unrouted_count(e.board().unwrap());
        log(&format!("[episode {episode}: {left} -> {now} unrouted, {} turns so far]", stats.turns));
        if now == 0 && st.finished {
            stats.finished = true;
            break;
        }
        stalled = if now < left { 0 } else { stalled + 1 };
        if stalled >= 2 || st.stop.starts_with("model error") || st.stop == "refusal" {
            break;
        }
    }
    let _ = e.fill_zones();
    let unrouted = ticad_engine::unrouted_count(e.board().unwrap());
    let drc = e.drc(None, 50).unwrap_or_default();
    let new_violations = drc.split(" new since the board was opened").next().and_then(|s| s.rsplit(' ').next()).and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    std::fs::create_dir_all(out).expect("out dir");
    let saved = out.join(board.file_name().unwrap());
    let _ = e.save(Some(&saved));
    for ext in ["kicad_pro", "kicad_dru"] {
        let _ = std::fs::copy(board.with_extension(ext), saved.with_extension(ext));
    }
    let mut tl = String::new();
    for c in &stats.transcript {
        tl.push_str("#@@CALL\n");
        tl.push_str(c.trim_end_matches('\n'));
        tl.push('\n');
    }
    let _ = std::fs::write(saved.with_extension("tl"), format!("#@@MODE batch\n#@@BOARD {}\n{tl}", copy.display()));
    let report = format!(
        "board {} | ripped {} nets, {start} connections | after: {unrouted} unrouted, {new_violations} new violations\n{}",
        board.display(),
        nets.len(),
        drc.lines().take(12).collect::<Vec<_>>().join("\n")
    );
    RouteResult { report, unrouted, new_violations, stats }
}
