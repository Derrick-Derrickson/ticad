//! Auto-routing as a foreground job on a branch (T3.071, ARCH_ROUTE_003, ARCH_CORE_004,
//! ARCH_CORE_002).
//!
//! The router works on its own copy of the board, the branch, on a worker. It reports there how
//! far it is (to the job list, which the status bar shows) and publishes the branch as it grows,
//! so the canvas can draw it. The board itself changes only when the branch lands, as one commit
//! and so one undo step: at the end of the run, or by `route.auto_keep`. A run stopped by the
//! job's Cancel (or started with `hold=true`) keeps its branch until `route.auto_keep` or
//! `route.auto_discard` (UIG-023). Both also stop a run that is still going.

use crate::{route_job_uuids, shared_jobs, Engine, Reply, R};
use arc_swap::{ArcSwap, ArcSwapOption};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, JobCtx};
use ticad_geom::par::TaskCtx;
use ticad_model::Board;
use ticad_route::finish::{Cancel, FinishOptions, Finished};

/// The title of a run's job, as the job list shows it.
pub const JOB_TITLE: &str = "Auto-routing";

const UNDECIDED: u8 = 0;
const KEEP: u8 = 1;
const DISCARD: u8 = 2;

/// What a run shows of itself while it runs or waits.
pub struct RunView {
    /// The branch: the board with the connections routed so far, whole ones only.
    pub board: Arc<Board>,
    /// Connections dealt with, of `total` (0 until the run has counted them).
    pub done: usize,
    pub total: usize,
    /// Unrouted connections of the whole branch.
    pub unrouted: usize,
    /// The run is over and the branch waits for keep or discard.
    pub stopped: bool,
}

/// One auto-routing run, shared by its worker, the commit thread and whoever watches it. No
/// reader can change what the router does, other than by asking it to stop.
pub struct RouteRun {
    command: &'static str,
    job_key: String,
    base_rev: u64,
    stop: AtomicBool,
    choice: AtomicU8,
    view: ArcSwap<RunView>,
}

impl RouteRun {
    /// The command that started the run.
    pub fn command(&self) -> &'static str {
        self.command
    }

    /// The key of the run's job in [`ticad_core::jobs::Jobs::list`].
    pub fn job_key(&self) -> &str {
        &self.job_key
    }

    /// The revision of the board the branch started from.
    pub fn base_rev(&self) -> u64 {
        self.base_rev
    }

    pub fn view(&self) -> Arc<RunView> {
        self.view.load_full()
    }

    /// Stop the run and say what becomes of its branch.
    fn request(&self, choice: u8) {
        self.choice.store(choice, Ordering::Release);
        self.stop.store(true, Ordering::Release);
    }
}

/// Where the engine publishes its current run, for readers on other threads.
pub(crate) type RunCell = Arc<ArcSwapOption<RouteRun>>;

/// Route `board` as `run`'s branch. Runs on a worker.
fn route_on_branch(run: &Arc<RouteRun>, board: &Board, o: FinishOptions, caller: Option<(u64, u64)>, ctx: Option<&JobCtx>) -> (Finished, Duration) {
    let t = Instant::now();
    let asked = run.clone();
    let tasks = ctx.map(JobCtx::tasks);
    let cancel = Cancel::new(move || asked.stop.load(Ordering::Acquire) || tasks.as_ref().is_some_and(|t| t.cancelled()));
    let o = FinishOptions { cancel, ..o };
    let mut shown = run.view().board.clone();
    let f = route_job_uuids(caller, run.base_rev, || {
        ticad_route::finish::finish_with(board, &o, &mut |p| {
            if let Some(ctx) = ctx {
                // Between connections, waiting work of a higher class gets this worker.
                if ctx.should_yield() {
                    ctx.scope(|_| {});
                }
                ctx.progress(p.done, p.total);
            }
            if p.changed {
                shown = Arc::new(p.board.clone());
            }
            run.view.store(Arc::new(RunView { board: shown.clone(), done: p.done, total: p.total, unrouted: p.unrouted, stopped: false }));
        })
    });
    (f, t.elapsed())
}

impl Engine {
    /// The auto-routing run that is going or waits for keep or discard, if any.
    pub fn route_run(&self) -> Option<Arc<RouteRun>> {
        self.route_run.load_full()
    }

    /// Run the finishing router as a job on a branch and `report` its result on the commit
    /// thread, which applies it. With `hold` the branch waits for keep or discard instead. Under
    /// the commit thread the reply comes when the run ends and other commands go on meanwhile.
    pub(crate) fn finish_job(
        &mut self,
        command: &'static str,
        o: FinishOptions,
        hold: bool,
        report: impl FnOnce(&mut Engine, Finished, Duration) -> R<Reply> + Send + 'static,
    ) -> Reply {
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let (board, rev) = match self.s() {
            Ok(s) => (s.board.clone(), s.rev()),
            Err(e) => return Reply::error(e.0),
        };
        if let Some(run) = self.route_run() {
            if run.base_rev == rev {
                return Reply::error(format!(
                    "{command}: an auto-routing run is going or its routes wait: run route.auto_keep or route.auto_discard first"
                ));
            }
            // Its board is gone: it could never land.
            self.abandon_route_run();
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let run = Arc::new(RouteRun {
            command,
            job_key: format!("{command}:{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            base_rev: rev,
            stop: AtomicBool::new(false),
            choice: AtomicU8::new(UNDECIDED),
            view: ArcSwap::from_pointee(RunView { board: Arc::new(board.clone()), done: 0, total: 0, unrouted: 0, stopped: false }),
        });
        self.route_run.store(Some(run.clone()));
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();
        let caller = ticad_core::uuid_sequence();
        let worker = run.clone();
        let work = move || {
            // A caller on a pool worker routes here itself: waiting there for a job can deadlock.
            if rayon::current_thread_index().is_some() {
                return Some(route_on_branch(&worker, &board, o, caller, None));
            }
            let key = worker.job_key.clone();
            let handle = jobs.spawn_titled(JobClass::Foreground, key, JOB_TITLE, move |ctx| route_on_branch(&worker, &board, o, caller, Some(ctx)));
            handle.recv().and_then(Result::ok)
        };
        self.run_or_defer_uninstalled(work, move |e, out| e.route_run_over(run, hold, out, report))
    }

    /// The router of `run` has returned: land the branch, hold it or drop it.
    fn route_run_over(
        &mut self,
        run: Arc<RouteRun>,
        hold: bool,
        out: Option<(Finished, Duration)>,
        report: impl FnOnce(&mut Engine, Finished, Duration) -> R<Reply>,
    ) -> Reply {
        let command = run.command;
        let current = self.route_run().is_some_and(|r| Arc::ptr_eq(&r, &run));
        let same_board = current && self.s().is_ok_and(|s| s.rev() == run.base_rev) && !self.has_active_route();
        let choice = run.choice.load(Ordering::Acquire);
        // `route.auto_keep` lands the branch whatever the run was told at its start.
        let landing = same_board && out.as_ref().is_some_and(|(f, _)| choice == KEEP || (choice == UNDECIDED && !hold && !f.cancelled));
        let holding = !landing && choice != DISCARD && same_board && out.as_ref().is_some_and(|(f, _)| f.routed + f.routed_by_rip > 0);
        if current && !holding {
            self.clear_route_run();
        }
        let Some((f, took)) = out else {
            return Reply::error(format!("{command}: the auto-routing job failed; the board is unchanged"));
        };
        if choice == DISCARD {
            return Reply::text(format!("{command}: stopped and discarded; the board is unchanged"));
        }
        if !same_board {
            return Reply::error(format!("the board changed while {command} ran, so nothing was changed: run {command} again"));
        }
        if landing {
            return report(self, f, took).unwrap_or_else(|e| Reply::error(e.0));
        }
        if !holding {
            return Reply::text(format!("{command}: nothing was routed; the board is unchanged"));
        }
        let view = run.view();
        run.view.store(Arc::new(RunView { board: view.board.clone(), stopped: true, ..*view }));
        let text = format!(
            "{command} in {took:.1?}: {}routed {} connection(s) on a branch (unrouted {} -> {}); the board is unchanged. route.auto_keep lands them as one change, route.auto_discard drops them.",
            if f.cancelled { "stopped on request; " } else { "" },
            f.routed + f.routed_by_rip,
            f.before,
            f.after
        );
        self.route_held = Some(Box::new(f));
        Reply::text(text)
    }

    /// `route.auto_keep`: land what the run has routed as one change. A run that is going stops
    /// first, and its own reply reports what landed.
    pub fn route_run_keep(&mut self) -> Reply {
        let Some(run) = self.route_run() else {
            return Reply::error("no auto-routing run is going or waiting: there is nothing to keep");
        };
        if self.route_held.is_none() {
            run.request(KEEP);
            return Reply::text("stopping the auto-routing run: what it has routed so far lands as one change");
        }
        if self.has_active_route() {
            return Reply::error("a route is active: commit (.) or abort (x) it first");
        }
        let held = self.route_held.take();
        self.clear_route_run();
        let Some(f) = held.filter(|_| self.s().is_ok_and(|s| s.rev() == run.base_rev)) else {
            return Reply::error("the board changed since the auto-routing run, so its routes were dropped: run it again");
        };
        if let Err(e) = self.apply_finished(&f) {
            return Reply::error(e.0);
        }
        Reply::text(format!(
            "kept {} routed connection(s) as one change: unrouted {} -> {}; {} tracks and {} vias removed, {} and {} added. Run drc to check.",
            f.routed + f.routed_by_rip,
            f.before,
            f.after,
            f.removed_tracks.len(),
            f.removed_vias.len(),
            f.added_tracks.len(),
            f.added_vias.len()
        ))
    }

    /// `route.auto_discard`: drop the branch of the run, stopping it first if it is going.
    pub fn route_run_discard(&mut self) -> Reply {
        let Some(run) = self.route_run() else {
            return Reply::error("no auto-routing run is going or waiting: there is nothing to discard");
        };
        if self.route_held.is_none() {
            run.request(DISCARD);
            return Reply::text("stopping the auto-routing run: the board stays as it is");
        }
        self.clear_route_run();
        Reply::text("discarded the auto-routed branch; the board is unchanged")
    }

    fn clear_route_run(&mut self) {
        self.route_run.store(None);
        self.route_held = None;
    }

    /// Stop and forget the run: its board is being replaced.
    pub(crate) fn abandon_route_run(&mut self) {
        if let Some(run) = self.route_run() {
            run.stop.store(true, Ordering::Release);
        }
        self.clear_route_run();
    }
}
