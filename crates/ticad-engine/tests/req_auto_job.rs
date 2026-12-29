//! The auto-router as a job on a branch (T3.071): progress, abort, keep or discard, one undo step.
//! Every board is a copy of a corpus board in a temp dir that a guard removes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_engine::route_job::{RouteRun, RunView};
use ticad_engine::{Engine, Reply};
use ticad_model::{Board, Point};
use ticad_route::finish::{finish, finish_with, Cancel, FinishOptions};

/// Longest wait for anything a run does: debug builds route slowly on a loaded machine.
const PATIENCE: Duration = Duration::from_secs(180);

struct BoardCopy {
    dir: PathBuf,
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// pic_programmer with all its routes removed.
fn unrouted_engine(tag: &str) -> (BoardCopy, Engine) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
    let dir = std::env::temp_dir().join(format!("ticad-auto-job-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
        let f = src.join(format!("pic_programmer.{ext}"));
        if f.exists() {
            std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
        }
    }
    let copy = BoardCopy { dir };
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e.open(&copy.dir.join("pic_programmer.kicad_pcb")).unwrap();
    let r = e.invoke("route.unroute", Params::new().text("scope", "board"));
    assert!(!r.is_error, "{}", r.text);
    (copy, e)
}

/// The routed pic_programmer with a few of its two-pad nets ripped up: a short run.
fn few_missing(tag: &str) -> (BoardCopy, Engine) {
    let (copy, mut e) = unrouted_engine(tag);
    let r = e.invoke("edit.undo", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().unwrap();
    let routed: BTreeSet<_> = b.tracks.iter().map(|t| t.net).collect();
    // The four shortest: each finds its way back.
    let mut two_pads: Vec<(i64, String)> = routed
        .into_iter()
        .filter_map(|n| {
            let at: Vec<Point> = b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| p.net == n).map(|p| p.pos).collect();
            (at.len() == 2).then(|| (at[0].dist(at[1]) as i64, b.net_name(n).to_owned()))
        })
        .collect();
    two_pads.sort();
    let nets: Vec<String> = two_pads.into_iter().take(4).map(|(_, n)| n).collect();
    assert_eq!(nets.len(), 4);
    for n in nets {
        e.rip_net(&n).unwrap();
    }
    (copy, e)
}

fn invoke(h: &EngineHandle, id: &str, params: Params) -> Reply {
    h.invoke(id, params).recv_timeout(PATIENCE).expect("a reply")
}

fn route_all(h: &EngineHandle) -> Receiver<Reply> {
    h.invoke("route.auto", Params::new().text("scope", "all").text("seconds", "600"))
}

/// Wait until the run of `reply` shows something that satisfies `seen`.
fn watch(h: &EngineHandle, reply: &Receiver<Reply>, seen: impl Fn(&RunView) -> bool) -> (Arc<RouteRun>, Arc<RunView>) {
    let start = Instant::now();
    loop {
        if let Some(run) = h.route_run() {
            let view = run.view();
            if seen(&view) {
                return (run, view);
            }
        }
        match reply.try_recv() {
            Err(TryRecvError::Empty) => {}
            other => panic!("the run ended before it was seen: {:?}", other.map(|r| r.text)),
        }
        assert!(start.elapsed() < PATIENCE, "nothing to see");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Two routed connections or more, and the run not through.
fn part_way(v: &RunView) -> bool {
    v.done >= 2 && v.done < v.total && !v.board.tracks.is_empty()
}

fn history(h: &EngineHandle) -> usize {
    h.query(|e| e.s().unwrap().history().len()).unwrap()
}

fn text(h: &EngineHandle) -> String {
    h.query(|e| e.s().unwrap().to_kicad_string()).unwrap()
}

fn tracks(h: &EngineHandle) -> usize {
    h.latest().unwrap().board.tracks.len()
}

/// Every track end must meet a pad, via, track or fill of its net: no connection stops half-way.
fn assert_whole(b: &Board) {
    let near = |a: Point, b: Point, r: i64| a.dist(b) <= r as f64 + 1.0;
    for t in b.tracks.iter() {
        let (a, z) = t.endpoints();
        for p in [a, z] {
            let pad = b.footprints.iter().flat_map(|f| f.pads.iter()).any(|pd| pd.net == t.net && ticad_model::geom::pad_bbox(pd).contains(p));
            let via = b.vias.iter().any(|v| v.net == t.net && near(v.pos, p, v.size / 2));
            let track = b.tracks.iter().any(|o| {
                if o.uuid == t.uuid || o.net != t.net || o.layer != t.layer {
                    return false;
                }
                let dot = ticad_geom::Prim::Cap { a: p.into(), b: p.into(), r: 0.0 };
                ticad_geom::index::track_prims(o).iter().any(|q| ticad_geom::prim::gap(q, &dot) <= 1.0)
            });
            let fill = b.zones.iter().any(|z| z.net == t.net && z.fills.iter().any(|(l, pts)| *l == t.layer && ticad_geom::prim::pt_in_poly(p.into(), &pts.iter().map(|q| (*q).into()).collect::<Vec<ticad_geom::P>>())));
            assert!(pad || via || track || fill, "track {} of {} ends in the air at {p}", t.uuid, b.net_name(t.net));
        }
    }
}

/// The copper of a board without its uuids, in a fixed order.
fn copper(tracks: &[ticad_model::Track], vias: &[ticad_model::Via]) -> Vec<String> {
    let mut v: Vec<String> = tracks.iter().map(|t| format!("{:?} {:?} {} {}", t.geom, t.layer, t.width, t.net.0)).collect();
    v.extend(vias.iter().map(|v| format!("via {:?} {} {}", v.pos, v.size, v.net.0)));
    v.sort();
    v
}

// req: REQ_RTE_156
#[test]
fn req_rte_156_progress_reported_during_run() {
    let (_copy, e) = unrouted_engine("progress");
    let h = EngineHandle::spawn(e);
    let reply = route_all(&h);
    let (run, first) = watch(&h, &reply, part_way);
    assert!(first.total > 20, "{} connections", first.total);
    assert!(first.unrouted > 0 && first.unrouted < first.total + 1);
    // The branch grows while the board stays as it was.
    assert_eq!(tracks(&h), 0);
    let job = h.jobs().list().into_iter().find(|j| j.key == run.job_key()).expect("the run is a listed job");
    let (done, total) = job.progress.expect("determinate progress");
    assert_eq!(total, first.total);
    assert!(done >= first.done && done <= total);
    let (_, later) = watch(&h, &reply, |v| v.done > first.done);
    assert!(later.unrouted < first.unrouted + 1);
    assert!(later.board.tracks.len() > first.board.tracks.len());
    assert!(!invoke(&h, "route.auto_discard", Params::new()).is_error);
    assert!(!reply.recv_timeout(PATIENCE).unwrap().is_error);
}

/// `fin` and `route_finish` answer once, when the run is over, with its progress.
// req: REQ_RTE_156
#[test]
fn req_rte_156_fin_and_route_finish_replies_carry_progress() {
    let (_copy, mut e) = few_missing("fin");
    let r = ticad_dsl::exec_line(&mut e, "fin 600").expect("a command").reply;
    assert!(!r.is_error, "{}", r.text);
    // The report's text stays as v0.2.0 printed it; the progress lines follow it.
    assert!(r.text.starts_with("FINISH in ") && !r.text.contains("progress:"), "{}", r.text);
    let lines = r.warning.expect("progress lines");
    assert!(lines.starts_with("  progress: 0/4 connections, 4 unrouted\n"), "{lines}");
    assert!(lines.ends_with("  progress: 4/4 connections, 0 unrouted"), "{lines}");

    let (_copy, e) = few_missing("mcp");
    let server = ticad_mcp::TicadServer::shared(Arc::new(EngineHandle::spawn(e)));
    let r = server.call_generated("route_finish", None).expect("the tool");
    let shown = format!("{:?}", r.content);
    assert!(shown.contains("progress: 4/4 connections, 0 unrouted"), "{shown}");
}

/// How often the progress is read changes nothing.
#[test]
fn progress_readers_do_not_change_the_result() {
    let (_copy, e) = few_missing("readers");
    let b = e.board().unwrap();
    let o = FinishOptions::default();
    let quiet = finish(b, &o);
    let mut seen = Vec::new();
    let watched = finish_with(b, &o, &mut |p| seen.push((p.done, p.total, p.unrouted, p.board.tracks.len())));
    assert_eq!(copper(&quiet.added_tracks, &quiet.added_vias), copper(&watched.added_tracks, &watched.added_vias));
    assert_eq!(quiet.progress, watched.progress);
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
    assert_eq!(seen.last().map(|s| (s.0, s.1, s.2)), Some((4, 4, 0)));
}

// req: REQ_RTE_157
#[test]
fn req_rte_157_abort_stops_promptly_and_keep_or_discard() {
    let (_copy, e) = unrouted_engine("abort");
    let h = EngineHandle::spawn(e);
    let (before, steps) = (text(&h), history(&h));
    let stopped_within = Duration::from_secs(20);
    for (id, part) in [("route.auto_keep", "keep"), ("route.auto_discard", "discard")] {
        let r = invoke(&h, id, Params::new());
        assert!(r.is_error && r.text.contains(&format!("nothing to {part}")), "{}", r.text);
    }

    // Discard while it runs.
    let reply = route_all(&h);
    watch(&h, &reply, part_way);
    let asked = Instant::now();
    assert!(!invoke(&h, "route.auto_discard", Params::new()).is_error);
    let r = reply.recv_timeout(PATIENCE).unwrap();
    assert!(asked.elapsed() < stopped_within, "{:?}", asked.elapsed());
    assert!(!r.is_error && r.text.contains("discarded"), "{}", r.text);
    assert!(h.route_run().is_none());
    assert_eq!((text(&h), history(&h)), (before.clone(), steps));

    // Keep while it runs.
    let reply = route_all(&h);
    watch(&h, &reply, part_way);
    let asked = Instant::now();
    assert!(!invoke(&h, "route.auto_keep", Params::new()).is_error);
    let r = reply.recv_timeout(PATIENCE).unwrap();
    assert!(asked.elapsed() < stopped_within, "{:?}", asked.elapsed());
    assert!(!r.is_error && r.text.contains("Stopped on request"), "{}", r.text);
    assert!(h.route_run().is_none());
    assert_eq!(history(&h), steps + 1);
    assert!(tracks(&h) > 0);
    assert_whole(&h.latest().unwrap().board);
    assert!(!invoke(&h, "edit.undo", Params::new()).is_error);
    assert_eq!(text(&h), before);

    // The job's Cancel (the status bar): the routes wait, and the user chooses.
    for keep in [false, true] {
        let reply = route_all(&h);
        let (run, _) = watch(&h, &reply, part_way);
        let asked = Instant::now();
        assert!(h.jobs().cancel(run.job_key()));
        let r = reply.recv_timeout(PATIENCE).unwrap();
        assert!(asked.elapsed() < stopped_within, "{:?}", asked.elapsed());
        assert!(!r.is_error && r.text.contains("stopped on request") && r.text.contains("route.auto_keep"), "{}", r.text);
        let waiting = run.view();
        assert!(waiting.stopped && waiting.done < waiting.total && !waiting.board.tracks.is_empty());
        assert_whole(&waiting.board);
        assert_eq!((text(&h), history(&h)), (before.clone(), steps));
        let again = invoke(&h, "route.finish", Params::new());
        assert!(again.is_error && again.text.contains("route.auto_discard"), "{}", again.text);

        let r = invoke(&h, if keep { "route.auto_keep" } else { "route.auto_discard" }, Params::new());
        assert!(!r.is_error, "{}", r.text);
        assert!(h.route_run().is_none());
        if keep {
            assert_eq!(history(&h), steps + 1);
            let b = h.latest().unwrap().board.clone();
            let list = |b: &Board| copper(&b.tracks.iter().cloned().collect::<Vec<_>>(), &b.vias.iter().cloned().collect::<Vec<_>>());
            assert_eq!(list(&b), list(&waiting.board));
            assert_whole(&b);
        } else {
            assert_eq!((text(&h), history(&h)), (before.clone(), steps));
        }
    }
}

/// `hold=true` leaves a finished run's routes waiting, and `route.auto_keep` lands them, whether
/// the run is over or still going.
#[test]
fn hold_waits_and_keep_lands() {
    let (_copy, e) = unrouted_engine("hold");
    let h = EngineHandle::spawn(e);
    let (before, steps) = (text(&h), history(&h));
    let held = |scope: &str| h.invoke("route.auto", Params::new().text("scope", scope).text("seconds", "600").text("hold", "true"));

    let reply = held("all");
    watch(&h, &reply, part_way);
    assert!(!invoke(&h, "route.auto_keep", Params::new()).is_error);
    let r = reply.recv_timeout(PATIENCE).unwrap();
    assert!(!r.is_error && h.route_run().is_none(), "{}", r.text);
    assert_eq!(history(&h), steps + 1);
    assert!(!invoke(&h, "edit.undo", Params::new()).is_error);
    assert_eq!(text(&h), before);

    let reply = held("component:U1");
    let r = reply.recv_timeout(PATIENCE).unwrap();
    assert!(!r.is_error && r.text.contains("on a branch") && !r.text.contains("stopped"), "{}", r.text);
    assert!(h.route_run().expect("waiting").view().stopped);
    assert_eq!(text(&h), before);
    assert!(!invoke(&h, "route.auto_keep", Params::new()).is_error);
    assert!(h.route_run().is_none() && tracks(&h) > 0);

    // A run that waits on a board that has since changed can no longer land.
    let reply = held("all");
    watch(&h, &reply, part_way);
    assert!(h.jobs().cancel(h.route_run().unwrap().job_key()));
    assert!(!reply.recv_timeout(PATIENCE).unwrap().is_error);
    assert!(!invoke(&h, "edit.undo", Params::new()).is_error);
    let changed = text(&h);
    let r = invoke(&h, "route.auto_keep", Params::new());
    assert!(r.is_error && r.text.contains("the board changed"), "{}", r.text);
    assert!(h.route_run().is_none());
    assert_eq!(text(&h), changed);
}

/// Stopping at any point leaves only whole connections (rip-up: ticad-route `finish_scope`).
// req: REQ_RTE_157
#[test]
fn req_rte_157_a_stop_at_any_poll_leaves_no_half_routed_connection() {
    let (_copy, e) = few_missing("polls");
    let b = e.board().unwrap();
    let missing = ticad_conn::ratsnest(b).len();
    let mut stopped = 0;
    for polls in [0, 1, 2, 4, 7, 11, 16, 24, 40] {
        let asked = AtomicUsize::new(0);
        let cancel = Cancel::new(move || asked.fetch_add(1, Ordering::SeqCst) >= polls);
        let f = finish(b, &FinishOptions { cancel, ..Default::default() });
        let mut branch = b.clone();
        branch.tracks.retain(|t| !f.removed_tracks.contains(&t.uuid));
        branch.vias.retain(|v| !f.removed_vias.contains(&v.uuid));
        for t in &f.added_tracks {
            branch.tracks.push(t.clone());
        }
        for v in &f.added_vias {
            branch.vias.push(v.clone());
        }
        assert_eq!(ticad_conn::ratsnest(&branch).len(), missing - f.routed - f.routed_by_rip, "after {polls} polls");
        assert_eq!(f.after, ticad_conn::ratsnest(&branch).len());
        assert_whole(&branch);
        stopped += usize::from(f.cancelled);
    }
    assert!(stopped > 3, "the run was through before it was stopped");
}

// req: REQ_RTE_158
#[test]
fn req_rte_158_one_undo_removes_whole_run() {
    let (_copy, e) = few_missing("undo");
    let h = EngineHandle::spawn(e);
    let (before, steps, had) = (text(&h), history(&h), tracks(&h));
    let r = invoke(&h, "route.finish", Params::new().text("seconds", "600"));
    assert!(!r.is_error && r.text.contains("unrouted 4 -> 0"), "{}", r.text);
    assert!(h.route_run().is_none());
    assert!(tracks(&h) > had);
    assert_eq!(history(&h), steps + 1);
    assert!(!invoke(&h, "edit.undo", Params::new()).is_error);
    assert_eq!(text(&h), before);
}

/// Latency probe: while a run is going, what a canvas frame reads and what a command needs from
/// the commit thread both come at once.
#[test]
fn canvas_stays_responsive_during_autoroute() {
    let (_copy, e) = unrouted_engine("latency");
    let h = EngineHandle::spawn(e);
    let reply = route_all(&h);
    watch(&h, &reply, |v| v.total > 0);
    let (mut frame, mut commit, mut branches) = (Duration::ZERO, Duration::ZERO, BTreeSet::new());
    let start = Instant::now();
    while branches.len() < 4 {
        let t = Instant::now();
        let snapshot = h.latest().unwrap();
        let view = h.route_run().expect("running").view();
        frame = frame.max(t.elapsed());
        assert_eq!(snapshot.board.tracks.len(), 0);
        branches.insert(view.board.tracks.len());
        let t = Instant::now();
        h.query(|e| e.s().unwrap().rev()).unwrap();
        commit = commit.max(t.elapsed());
        assert!(matches!(reply.try_recv(), Err(TryRecvError::Empty)), "the run is over");
        assert!(start.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Far above what either takes (microseconds, even on a loaded runner), far below the run.
    assert!(frame < Duration::from_millis(200), "a frame's reads took {frame:?}");
    assert!(commit < Duration::from_secs(1), "the commit thread took {commit:?}");
    assert!(!invoke(&h, "route.auto_discard", Params::new()).is_error);
    assert!(!reply.recv_timeout(PATIENCE).unwrap().is_error);
}
