//! The engine handle: an `Engine` moved onto its board's commit thread (ARCH_CORE_005).
//!
//! The commit thread is the only writer of the board. Callers send `Command`s on a queue and
//! get each `Reply` on a channel of their own. Readers load the newest snapshot without entering
//! the queue, so a reader that holds a snapshot never delays a commit. No lock is shared between
//! the commit thread and any other thread.
//!
//! A board can be replaced on the commit thread (`board.open`, `board.new`). The handle follows
//! the board that is current: after every command the commit thread publishes the board's
//! latest-snapshot pointer, and change subscriptions move to the new session.

use crate::command::{Dispatch, Params};
use crate::invocation::{self, Origin};
use crate::{Engine, Finish, RecoveryStatus, Reply};
use arc_swap::{ArcSwap, ArcSwapOption};
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use ticad_core::{ChangeSet, Latest, Snapshot};

/// One command for the commit thread.
pub struct Command {
    pub id: String,
    pub params: Params,
    /// Where the reply goes; the caller holds the other end.
    reply: Sender<Reply>,
    /// The queue, so a command that answers later can post its last step back. Held only while
    /// the command is queued or running, so it does not keep the thread alive.
    resume: Sender<Msg>,
    /// Route-step images for this command: `None` keeps the engine's setting, `Some(false)` runs
    /// it with images off (tl).
    images: Option<bool>,
    /// The sender's front end, set again on the commit thread while the command runs.
    origin: Option<Origin>,
}

/// One command in an atomic batch executed inside a single commit scope.
#[derive(Clone, Debug)]
pub struct BatchCommand {
    pub id: String,
    pub params: Params,
    /// Optional context label (e.g. cell coordinates/name) prepended when this command fails.
    pub error_context: Option<String>,
}

/// A read-only question for the commit thread, answered with a boxed result.
type Query = Box<dyn FnOnce(&Engine) -> Box<dyn Any + Send> + Send>;

/// A change for the commit thread that is not a registry command, answered with a boxed result.
type Update = Box<dyn FnOnce(&mut Engine) -> Box<dyn Any + Send> + Send>;

enum Msg {
    Run(Command),
    /// Run a batch of commands inside one commit scope; abort on any error.
    RunBatch {
        title: String,
        commands: Vec<BatchCommand>,
        reply: Sender<Reply>,
        origin: Option<Origin>,
    },
    /// Read-only: the engine is borrowed, never mutated.
    Query(Query, Sender<Box<dyn Any + Send>>),
    /// Change the engine and publish what changed.
    Update(Update, Sender<Box<dyn Any + Send>>),
    /// Render an offscreen image on the commit thread without dispatching a command.
    RenderView(ticad_render::ViewRequest, Sender<Option<ticad_render::Image>>),
    /// Answered with None when no board is open.
    Subscribe(Sender<Option<Receiver<Arc<ChangeSet>>>>),
    /// The last step of a command whose work ran on a worker, with the caller's reply channel.
    Finish(Finish, Sender<Reply>),
    /// Register a callback invoked after the commit thread publishes a new state.
    SetWake(Arc<dyn Fn() + Send + Sync>),
    /// Open a board on the commit thread, optionally replaying its recovery journal.
    OpenWithRecovery {
        path: std::path::PathBuf,
        recover: bool,
        reply: Sender<Result<String, String>>,
    },
    /// Flush and cleanly close the open board's journal if nothing is unsaved.
    CloseClean(Sender<Result<(), String>>),
    /// Discard recovered journal changes and reopen the saved board.
    DiscardRecovered(Sender<Result<String, String>>),
    /// Update autosave history policy and record a version if unsaved and due.
    AutosaveHistory {
        now_ms: u64,
        enabled: bool,
        interval_ms: u64,
        reply: Sender<Result<bool, String>>,
    },
    /// Drop any pending netlist ECO without modifying the board.
    ClearPendingEco,
}

/// The caller's end of one board's commit thread. Dropping the last handle stops the thread
/// once its queue is empty and waits for it to finish tearing down the engine.
#[derive(Clone)]
pub struct EngineHandle {
    tx: Sender<Msg>,
    /// What the commit thread publishes after every command: the newest latest-snapshot pointer
    /// of the current board, and the command registry the engine dispatches to.
    published: Arc<Published>,
    /// Joins the commit thread when the last handle is dropped (after `tx` closes).
    _commit_thread: Arc<CommitThread>,
}

struct CommitThread(std::sync::Mutex<Option<thread::JoinHandle<()>>>);

impl Drop for CommitThread {
    fn drop(&mut self) {
        if let Some(h) = self.0.get_mut().unwrap_or_else(|e| e.into_inner()).take()
            && thread::current().id() != h.thread().id()
        {
            let _ = h.join();
        }
    }
}

/// The state the commit thread publishes for the handle's readers.
struct Published {
    /// The newest latest-snapshot pointer of the current board (None: no board open).
    latest: ArcSwapOption<Latest>,
    /// The command registry, as installed on the engine now (None: no registry). ArcSwap needs a
    /// sized pointer, so the registry's `Arc` is itself boxed in an `Arc`.
    dispatch: ArcSwapOption<Arc<dyn Dispatch>>,
    /// The file of the current board (None: no board, or one that has no file).
    path: ArcSwapOption<std::path::PathBuf>,
    /// The background job scheduler used by the engine.
    jobs: ArcSwap<ticad_core::jobs::Jobs>,
    /// Shared atomic size in bytes of the active recovery journal (None: no active journal).
    journal_size: ArcSwapOption<AtomicU64>,
    /// Lock-free sender for in-progress tool state to the active recovery journal writer.
    tool_state_sender: ArcSwapOption<crate::journal_writer::ToolStateSender>,
    /// Last planned netlist ECO awaiting `netlist.apply`, if any.
    pending_eco: ArcSwapOption<crate::eco::Eco>,
    /// Generation counter for `pending_eco`, bumped only when it changes.
    pending_eco_gen: AtomicU64,
    /// Whether the open board has unsaved changes (`Session::unsaved`).
    unsaved: std::sync::atomic::AtomicBool,
    /// Current interactive routing settings (`Engine.route_settings`).
    route_settings: ArcSwap<ticad_route::RouteSettings>,
    /// Fixed segments of the active route session (`(start, end, width_nm)`).
    active_route_segments: ArcSwap<Vec<(ticad_model::Point, ticad_model::Point, ticad_model::Nm)>>,
    /// Active route session (`Engine.route`), lock-free.
    active_route: ArcSwapOption<ticad_route::Route>,
    /// Revision of the published `active_route` (`0` when `None`).
    active_route_rev: AtomicU64,
    /// Active differential pair route (`Engine.pair_route`), lock-free.
    active_pair_route: ArcSwapOption<ticad_route::PairRoute>,
    /// Revision of the published `active_pair_route` (`0` when `None`).
    active_pair_route_rev: AtomicU64,
    /// The engine's auto-routing run cell (`Engine.route_run`), written through by the engine.
    route_run: crate::route_job::RunCell,
}

impl EngineHandle {
    /// Move `engine` onto a new commit thread and return a handle to it.
    pub fn spawn(engine: Engine) -> EngineHandle {
        let published = Arc::new(Published {
            latest: ArcSwapOption::new(current(&engine)),
            dispatch: ArcSwapOption::new(engine.dispatcher().map(Arc::new)),
            path: ArcSwapOption::new(engine.board_path().map(Arc::new)),
            jobs: ArcSwap::from(engine.jobs()),
            journal_size: ArcSwapOption::new(engine.journal_size_atomic()),
            tool_state_sender: ArcSwapOption::new(engine.tool_state_sender().map(Arc::new)),
            pending_eco: ArcSwapOption::new(engine.pending_eco.clone()),
            pending_eco_gen: AtomicU64::new(engine.pending_eco_gen),
            unsaved: std::sync::atomic::AtomicBool::new(engine.s().is_ok_and(|s| s.unsaved())),
            route_settings: ArcSwap::from(Arc::new(engine.route_settings.clone())),
            active_route_segments: ArcSwap::from(Arc::new(engine.active_route_segments())),
            active_route: ArcSwapOption::new(engine.route.clone().map(Arc::new)),
            active_route_rev: AtomicU64::new(engine.route.as_ref().map_or(0, |r| r.rev())),
            active_pair_route: ArcSwapOption::new(engine.pair_route.clone().map(Arc::new)),
            active_pair_route_rev: AtomicU64::new(engine.pair_route.as_ref().map_or(0, |r| r.rev())),
            route_run: engine.route_run.clone(),
        });
        let (tx, rx) = mpsc::channel();
        let shared = published.clone();
        let handle = thread::Builder::new()
            .name("ticad-commit".into())
            .spawn(move || run(engine, rx, shared))
            .expect("start commit thread");
        EngineHandle {
            tx,
            published,
            _commit_thread: Arc::new(CommitThread(std::sync::Mutex::new(Some(handle)))),
        }
    }

    /// The command registry the board's engine dispatches to now. It follows the engine: a
    /// `plugin.reload` that installs a new registry is seen from the next reply on.
    pub fn dispatcher(&self) -> Option<Arc<dyn Dispatch>> {
        self.published.dispatch.load_full().map(|d| Arc::clone(&*d))
    }

    /// The engine's current interactive routing settings (`Engine.route_settings`).
    pub fn route_settings(&self) -> ticad_route::RouteSettings {
        (**self.published.route_settings.load()).clone()
    }

    /// Fixed segments of the active route session (`(start, end, width_nm)`), lock-free.
    pub fn active_route_segments(
        &self,
    ) -> Arc<Vec<(ticad_model::Point, ticad_model::Point, ticad_model::Nm)>> {
        self.published.active_route_segments.load_full()
    }

    /// Active route session (`Engine.route`), lock-free.
    pub fn active_route(&self) -> Option<Arc<ticad_route::Route>> {
        self.published.active_route.load_full()
    }

    /// Active differential pair route (`Engine.pair_route`), lock-free.
    pub fn active_pair_route(&self) -> Option<Arc<ticad_route::PairRoute>> {
        self.published.active_pair_route.load_full()
    }

    /// The auto-routing run that is going or waits for keep or discard, lock-free.
    pub fn route_run(&self) -> Option<Arc<crate::route_job::RouteRun>> {
        self.published.route_run.load_full()
    }

    /// Queue the command `id` with `params`. The reply arrives on the returned receiver, after
    /// every command sent earlier from any handle to this board. A closed receiver means the
    /// commit thread has stopped.
    pub fn invoke(&self, id: &str, params: Params) -> Receiver<Reply> {
        self.send_command(id, params, None)
    }

    /// Like `invoke`, with route-step images off for this command (the tl language's setting).
    pub fn invoke_tl(&self, id: &str, params: Params) -> Receiver<Reply> {
        self.send_command(id, params, Some(false))
    }

    /// Run `commands` sequentially inside a single commit scope titled `title`.
    /// If any command fails, the entire scope is rolled back and its error reply is returned.
    pub fn invoke_batch(&self, title: impl Into<String>, commands: Vec<BatchCommand>) -> Receiver<Reply> {
        let (reply, rx) = mpsc::channel();
        let _ = self.tx.send(Msg::RunBatch {
            title: title.into(),
            commands,
            reply,
            origin: invocation::current(),
        });
        rx
    }

    fn send_command(&self, id: &str, params: Params, images: Option<bool>) -> Receiver<Reply> {
        let (reply, rx) = mpsc::channel();
        // Only `invoke_tl` turns images off, so such a command is tl unless an outer caller said otherwise.
        let origin = invocation::current().or_else(|| (images == Some(false)).then_some(Origin::Tl));
        let cmd = Command { id: id.to_string(), params, reply, resume: self.tx.clone(), images, origin };
        // If the thread is gone the send fails and `rx` reports closed to the caller.
        let _ = self.tx.send(Msg::Run(cmd));
        rx
    }

    /// Run `f` on the commit thread against the engine, after the commands queued before it, and
    /// return its result. `f` only reads: it cannot change the board. None when the commit thread
    /// has stopped.
    pub fn query<T: Send + 'static>(&self, f: impl FnOnce(&Engine) -> T + Send + 'static) -> Option<T> {
        let (reply, rx) = mpsc::channel();
        let q: Query = Box::new(move |e: &Engine| Box::new(f(e)) as Box<dyn Any + Send>);
        self.tx.send(Msg::Query(q, reply)).ok()?;
        let out = rx.recv().ok()?;
        out.downcast::<T>().ok().map(|b| *b)
    }

    /// Run `f` on the commit thread, after the commands queued before it, and return its result.
    /// Unlike `query`, `f` may change the board, and what it changes is published as a command's
    /// changes are. For a change that is not a command, such as landing an API commit group. None
    /// when the commit thread has stopped or `f` panicked.
    pub fn update<T: Send + 'static>(&self, f: impl FnOnce(&mut Engine) -> T + Send + 'static) -> Option<T> {
        let (reply, rx) = mpsc::channel();
        let u: Update = Box::new(move |e: &mut Engine| Box::new(f(e)) as Box<dyn Any + Send>);
        self.tx.send(Msg::Update(u, reply)).ok()?;
        let out = rx.recv().ok()?;
        out.downcast::<T>().ok().map(|b| *b)
    }

    /// Render `req` offscreen on the commit thread without dispatching a user command or
    /// recording to `console_echo`.
    pub fn render_view(&self, req: ticad_render::ViewRequest) -> Receiver<Option<ticad_render::Image>> {
        let (reply, rx) = mpsc::channel();
        let _ = self.tx.send(Msg::RenderView(req, reply));
        rx
    }

    /// Answer `f` from the newest snapshot, on the calling thread: it never enters the commit
    /// queue, so it is not delayed by a command that is running or queued. `f` gets a read-only
    /// engine over that snapshot (see `Engine::reader`); with no board open the engine has none.
    pub fn read<T>(&self, f: impl FnOnce(&Engine) -> T) -> T {
        // The path is loaded before the snapshot: a board opened in between gives a path that is
        // older, never one for a board the snapshot is not of.
        let path = self.published.path.load_full().map(|p| (*p).clone());
        let snap = self.latest();
        f(&Engine::reader(snap.as_ref(), path, self.dispatcher()))
    }

    /// Run the read-only command `id` against the newest snapshot on the calling thread, without
    /// entering the commit queue. The caller must know the command only reads (its spec says
    /// `read_only`) and needs nothing of the live engine but the board.
    pub fn invoke_read(&self, id: &str, params: Params) -> Reply {
        let path = self.published.path.load_full().map(|p| (*p).clone());
        let snap = self.latest();
        let mut e = Engine::reader(snap.as_ref(), path, self.dispatcher());
        match catch_unwind(AssertUnwindSafe(|| e.invoke(id, params))) {
            Ok(r) => r,
            Err(p) => Reply::error(format!("command '{id}' failed: {}", panic_text(&*p))),
        }
    }

    /// Run `id` and block until its reply arrives (for headless callers).
    pub fn invoke_wait(&self, id: &str, params: Params) -> Reply {
        match self.invoke(id, params).recv() {
            Ok(r) => r,
            Err(_) => Reply::error("commit thread stopped"),
        }
    }

    /// The newest snapshot of the current board, or None when no board is open. Takes no lock
    /// and does not wait for the commit thread. After a command that opens a board, this is the
    /// new board's snapshot once that command has been answered.
    pub fn latest(&self) -> Option<Arc<Snapshot>> {
        self.published.latest.load_full().map(|l| l.load())
    }

    /// Whether the open board has unsaved changes since it was loaded or last saved.
    /// Takes no lock and does not wait for the commit thread.
    pub fn is_unsaved(&self) -> bool {
        self.published.unsaved.load(Ordering::Relaxed)
    }

    /// The file of the current board, as of the last answered command. Takes no lock and does not
    /// wait for the commit thread.
    pub fn path(&self) -> Option<std::path::PathBuf> {
        self.published.path.load_full().map(|p| (*p).clone())
    }

    /// The background job scheduler used by the engine. Takes no lock and does not wait for the
    /// commit thread.
    pub fn jobs(&self) -> Arc<ticad_core::jobs::Jobs> {
        self.published.jobs.load_full()
    }

    /// Subscribe to the change sets of every later revision, in revision order. The commit
    /// thread answers the subscription, so this waits for it. None when no board is open.
    /// The subscription follows the board: after a `board.open` through this handle, the change
    /// sets of the new board arrive on the same receiver.
    pub fn changes(&self) -> Option<Receiver<Arc<ChangeSet>>> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Msg::Subscribe(reply)).ok()?;
        rx.recv().ok()?
    }

    /// Register a callback invoked on the commit thread after every published command or deferred
    /// completion, so a UI event loop can wake from `ControlFlow::Wait`.
    pub fn set_wake(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.tx.send(Msg::SetWake(Arc::new(f)));
    }

    /// Current size in bytes of the active recovery journal, if any (lock-free, never blocks
    /// on the commit thread).
    pub fn journal_size(&self) -> Option<u64> {
        self.published
            .journal_size
            .load_full()
            .map(|a| a.load(Ordering::Relaxed))
    }

    /// Lock-free handle for sending in-progress tool state to the active recovery journal writer.
    pub fn tool_state_sender(&self) -> Option<crate::journal_writer::ToolStateSender> {
        self.published
            .tool_state_sender
            .load_full()
            .map(|s| (*s).clone())
    }

    /// Flush all pending commits to the recovery journal and fsync.
    pub fn flush_journal(&self) {
        let _ = self.query(|e| e.flush_journal());
    }

    /// Cleanly close the current board (removing the recovery journal if nothing is unsaved).
    pub fn close_clean(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Msg::CloseClean(tx))
            .map_err(|_| "commit thread stopped".to_owned())?;
        rx.recv().map_err(|_| "commit thread stopped".to_owned())?
    }

    /// Queue opening `path` on the commit thread without blocking, optionally replaying its
    /// recovery journal.
    pub fn open_with_recovery_async(
        &self,
        path: std::path::PathBuf,
        recover: bool,
    ) -> Receiver<Result<String, String>> {
        let (tx, rx) = mpsc::channel();
        if self
            .tx
            .send(Msg::OpenWithRecovery {
                path,
                recover,
                reply: tx.clone(),
            })
            .is_err()
        {
            let _ = tx.send(Err("commit thread stopped".to_owned()));
        }
        rx
    }

    /// Return the recovery status from the most recent `open` call, if any.
    pub fn recovery_status(&self) -> Option<RecoveryStatus> {
        self.query(|e| e.recovery_status().cloned()).flatten()
    }

    /// Whether a route session is currently active on the underlying engine.
    pub fn has_active_route(&self) -> bool {
        self.query(Engine::has_active_route).unwrap_or(false)
    }

    /// Discard recovered changes (keeping the journal as a dated file) and reopen the saved board.
    pub fn discard_recovered(&self) -> Result<String, String> {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(Msg::DiscardRecovered(tx))
            .map_err(|_| "commit thread stopped".to_owned())?;
        rx.recv().map_err(|_| "commit thread stopped".to_owned())?
    }

    /// Compare the current (recovered) board against the saved board on disk.
    pub fn compare_with_saved(&self) -> Result<String, String> {
        self.query(|e| e.compare_with_saved().map_err(|err| err.0))
            .unwrap_or_else(|| Err("commit thread stopped".to_owned()))
    }

    /// Queue an autosave-to-history check on the commit thread without blocking.
    pub fn trigger_autosave_history(
        &self,
        now_ms: u64,
        enabled: bool,
        interval_ms: u64,
    ) -> Receiver<Result<bool, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(Msg::AutosaveHistory {
            now_ms,
            enabled,
            interval_ms,
            reply: tx,
        });
        rx
    }

    /// Update the autosave-to-history preference and record a version if unsaved and due.
    pub fn maybe_autosave_history(
        &self,
        now_ms: u64,
        enabled: bool,
        interval_ms: u64,
    ) -> Result<bool, String> {
        self.trigger_autosave_history(now_ms, enabled, interval_ms)
            .recv()
            .map_err(|_| "commit thread stopped".to_owned())?
    }

    /// Last planned netlist ECO awaiting `netlist.apply`, if any (lock-free).
    pub fn pending_eco(&self) -> Option<Arc<crate::eco::Eco>> {
        self.published.pending_eco.load_full()
    }

    /// Monotonic generation counter for [`Self::pending_eco`], bumped only when the plan changes.
    pub fn pending_eco_gen(&self) -> u64 {
        self.published.pending_eco_gen.load(Ordering::Acquire)
    }

    /// Drop any pending netlist ECO without modifying the board.
    pub fn clear_pending_eco(&self) {
        let _ = self.tx.send(Msg::ClearPendingEco);
    }
}

/// The newest latest-snapshot pointer of the board, if one is open.
fn current(engine: &Engine) -> Option<Arc<Latest>> {
    engine.s().ok().map(|s| s.latest())
}

/// One change subscription. `feed` is the current session's subscription, `on` the session's
/// latest-snapshot pointer it was taken from.
struct Sub {
    out: Sender<Arc<ChangeSet>>,
    feed: Receiver<Arc<ChangeSet>>,
    on: Arc<Latest>,
}

/// Publish the current board's latest-snapshot pointer, and move every change set queued so far
/// to its caller. A subscription whose board was replaced takes a new feed from the new session
/// after its old feed is drained. A subscription whose caller has gone is dropped.
fn pump(engine: &mut Engine, published: &Published, subs: &mut Vec<Sub>) {
    let now = current(engine);
    published.latest.store(now.clone());
    published.dispatch.store(engine.dispatcher().map(Arc::new));
    published.path.store(engine.board_path().map(Arc::new));
    published.jobs.store(engine.jobs());
    published.journal_size.store(engine.journal_size_atomic());
    let current_tss = engine.tool_state_sender();
    let tss_changed = {
        let prev_tss = published.tool_state_sender.load();
        match (prev_tss.as_deref(), current_tss.as_ref()) {
            (None, None) => false,
            (Some(a), Some(b)) => !a.same_channel(b),
            _ => true,
        }
    };
    if tss_changed {
        published
            .tool_state_sender
            .store(current_tss.map(Arc::new));
    }
    published
        .unsaved
        .store(engine.s().is_ok_and(|s| s.unsaved()), Ordering::Relaxed);
    if published.pending_eco_gen.load(Ordering::Relaxed) != engine.pending_eco_gen {
        published.pending_eco.store(engine.pending_eco.clone());
        published
            .pending_eco_gen
            .store(engine.pending_eco_gen, Ordering::Release);
    }
    if **published.route_settings.load() != engine.route_settings {
        published
            .route_settings
            .store(Arc::new(engine.route_settings.clone()));
    }
    let next_route_segs = engine.active_route_segments();
    if **published.active_route_segments.load() != next_route_segs {
        published
            .active_route_segments
            .store(Arc::new(next_route_segs));
    }
    match &engine.route {
        None => {
            if published.active_route_rev.load(Ordering::Relaxed) != 0 {
                published.active_route.store(None);
                published.active_route_rev.store(0, Ordering::Release);
            }
        }
        Some(r) => {
            let rev = r.rev();
            if published.active_route_rev.load(Ordering::Relaxed) != rev {
                published.active_route.store(Some(Arc::new(r.clone())));
                published.active_route_rev.store(rev, Ordering::Release);
            }
        }
    }
    match &engine.pair_route {
        None => {
            if published.active_pair_route_rev.load(Ordering::Relaxed) != 0 {
                published.active_pair_route.store(None);
                published.active_pair_route_rev.store(0, Ordering::Release);
            }
        }
        Some(p) => {
            let rev = p.rev();
            if published.active_pair_route_rev.load(Ordering::Relaxed) != rev {
                published.active_pair_route.store(Some(Arc::new(p.clone())));
                published.active_pair_route_rev.store(rev, Ordering::Release);
            }
        }
    }
    subs.retain_mut(|sub| {
        while let Ok(cs) = sub.feed.try_recv() {
            if sub.out.send(cs).is_err() {
                return false;
            }
        }
        if let (Some(now), Ok(s)) = (&now, engine.s_mut())
            && !Arc::ptr_eq(now, &sub.on) {
                sub.feed = s.subscribe();
                sub.on = now.clone();
            }
        true
    });
}

/// The commit loop: take each message in order and answer it. A panic in a command becomes an
/// error reply; the loop keeps running. The current board is published, and change subscriptions
/// are moved, before each reply is sent, so a caller that has its reply also has the change sets
/// of that command.
fn run(mut engine: Engine, rx: Receiver<Msg>, published: Arc<Published>) {
    let mut subs: Vec<Sub> = Vec::new();
    let mut wake: Option<Arc<dyn Fn() + Send + Sync>> = None;
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Run(cmd) => {
                let Command { id, params, reply, resume, images, origin } = cmd;
                let saved_images = engine.route_image.enabled;
                if let Some(on) = images {
                    engine.route_image.enabled = on;
                }
                engine.set_defer_ok(true);
                let run = || invocation::with_carried(origin, || engine.invoke(&id, params));
                let out = match catch_unwind(AssertUnwindSafe(run)) {
                    Ok(r) => r,
                    Err(p) => Reply::error(format!("command '{id}' failed: {}", panic_text(&*p))),
                };
                engine.set_defer_ok(false);
                engine.route_image.enabled = saved_images;
                // A command that answers later waits for its work off this thread; the commit
                // thread goes on with the queue and runs the last step in its turn.
                if let Some(d) = engine.take_deferred() {
                    let wait = d.wait;
                    thread::spawn(move || {
                        let fin = wait();
                        let _ = resume.send(Msg::Finish(fin, reply));
                    });
                    continue;
                }
                pump(&mut engine, &published, &mut subs);
                // The caller may have gone away; its reply is then dropped.
                let _ = reply.send(out);
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::Finish(fin, reply) => {
                let out = match catch_unwind(AssertUnwindSafe(|| fin(&mut engine))) {
                    Ok(r) => r,
                    Err(p) => Reply::error(format!("command failed: {}", panic_text(&*p))),
                };
                pump(&mut engine, &published, &mut subs);
                let _ = reply.send(out);
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::RunBatch {
                title,
                commands,
                reply,
                origin,
            } => {
                let mark = engine.s_mut().ok().map(|s| s.begin_scope());
                let batch_finish = engine.dispatcher().map(|d| d.batch_guard());
                let mut out = Reply::text(String::new());
                let mut failed = false;
                for cmd in commands {
                    let r = match catch_unwind(AssertUnwindSafe(|| {
                        invocation::with_carried(origin, || engine.invoke(&cmd.id, cmd.params))
                    })) {
                        Ok(r) => r,
                        Err(p) => Reply::error(format!(
                            "command '{}' failed: {}",
                            cmd.id,
                            panic_text(&*p)
                        )),
                    };
                    if r.is_error {
                        let msg = match cmd.error_context {
                            Some(ctx) if !ctx.is_empty() => format!("{ctx}: {}", r.text),
                            _ => r.text,
                        };
                        out = Reply::error(msg);
                        failed = true;
                        break;
                    }
                    out = r;
                }
                if let (Some(mark), Ok(s)) = (mark, engine.s_mut()) {
                    if failed {
                        s.abort_scope(mark);
                    } else {
                        s.end_scope(&title);
                    }
                }
                if let Some(finish) = batch_finish {
                    finish(!failed);
                }
                pump(&mut engine, &published, &mut subs);
                let _ = reply.send(out);
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::Query(q, reply) => {
                // A panic in a query is not a command: the reply channel is dropped and the
                // caller sees None.
                if let Ok(out) = catch_unwind(AssertUnwindSafe(|| q(&engine))) {
                    let _ = reply.send(out);
                }
            }
            Msg::Update(u, reply) => {
                let out = catch_unwind(AssertUnwindSafe(|| u(&mut engine)));
                pump(&mut engine, &published, &mut subs);
                if let Ok(out) = out {
                    let _ = reply.send(out);
                }
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::RenderView(req, reply) => {
                let img = catch_unwind(AssertUnwindSafe(|| engine.render_image(&req).ok()))
                    .ok()
                    .flatten();
                let _ = reply.send(img);
            }
            Msg::Subscribe(reply) => {
                let answer = match (current(&engine), engine.s_mut()) {
                    (Some(on), Ok(s)) => {
                        let (out, out_rx) = mpsc::channel();
                        subs.push(Sub { out, feed: s.subscribe(), on });
                        Some(out_rx)
                    }
                    _ => None,
                };
                let _ = reply.send(answer);
            }
            Msg::SetWake(w) => {
                wake = Some(w);
            }
            Msg::OpenWithRecovery {
                path,
                recover,
                reply,
            } => {
                let res = engine.open_with_recovery(&path, recover).map_err(|e| e.0);
                pump(&mut engine, &published, &mut subs);
                let _ = reply.send(res);
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::CloseClean(reply) => {
                let res = engine.close_clean().map_err(|e| e.0);
                pump(&mut engine, &published, &mut subs);
                let _ = reply.send(res);
            }
            Msg::DiscardRecovered(reply) => {
                let res = engine.discard_recovered_changes().map_err(|e| e.0);
                pump(&mut engine, &published, &mut subs);
                let _ = reply.send(res);
                if let Some(w) = &wake {
                    w();
                }
            }
            Msg::AutosaveHistory {
                now_ms,
                enabled,
                interval_ms,
                reply,
            } => {
                engine.set_autosave_history(enabled, interval_ms);
                let res = engine
                    .maybe_record_autosave_history(now_ms)
                    .map(|e| e.is_some())
                    .map_err(|e| e.0);
                let _ = reply.send(res);
            }
            Msg::ClearPendingEco => {
                engine.clear_pending_eco();
                pump(&mut engine, &published, &mut subs);
                if let Some(w) = &wake {
                    w();
                }
            }
        }
    }
}

fn panic_text(p: &(dyn Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}
