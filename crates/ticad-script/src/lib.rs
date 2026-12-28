//! Embedded Python scripting (ARCH_API_005). A script runs on its own service thread, never on
//! the caller's, the UI thread, the commit thread or a pool worker. Its `ticad` module reaches the
//! board only through a [`Host`], which runs registry commands on the board's commit thread.
//!
//! Without the `python` feature the crate still builds; [`Scripts::run`] then reports that
//! scripting is disabled, and nothing else changes.

// Without the `python` feature the interpreter-side state below is never read; that is expected.
#![cfg_attr(not(feature = "python"), allow(dead_code))]

pub mod generators;
pub mod pkg;
pub mod plugin;
mod interp;
#[cfg(feature = "python")]
mod board;
#[cfg(feature = "python")]
mod commit;
#[cfg(feature = "python")]
mod module;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use ticad_engine::command::Params;
use ticad_engine::Reply;
use ticad_model::board::Board;

pub use plugin::{run_serving, Request};

/// What a script may reach: registry commands, the tl command language and a snapshot of the
/// board. Implementations block until the command has run; the interpreter lock is released for
/// the duration.
pub trait Host: Send + Sync + 'static {
    fn invoke(&self, id: &str, params: Params) -> Reply;
    fn tl(&self, line: &str) -> Reply;
    /// The committed board as a snapshot taken on the commit thread (`ticad.board` lists its
    /// objects from it). Hosts without a board refuse.
    fn board(&self) -> Result<Arc<Board>, String> {
        Err("this host has no board".to_owned())
    }
    /// Opens a commit scope on the board (`with ticad.commit(title):`, see `Session::begin_scope`):
    /// the commits made until the matching `end_commit` or `abort_commit` are one history entry.
    /// Returns the mark that `abort_commit` takes. Scopes nest.
    fn begin_commit(&self) -> Result<usize, String> {
        Err("this host has no board".to_owned())
    }
    /// Closes the innermost commit scope, keeping its changes as one history entry titled `title`.
    fn end_commit(&self, _title: &str) -> Result<(), String> {
        Err("this host has no board".to_owned())
    }
    /// Closes the innermost commit scope by undoing its changes (no history entry).
    fn abort_commit(&self, _mark: usize) -> Result<(), String> {
        Err("this host has no board".to_owned())
    }
}

/// Starts scripts against one host (one board).
pub struct Scripts {
    host: Arc<dyn Host>,
}

/// The state a script thread and its handle share.
pub(crate) struct Shared {
    output: Mutex<String>,
    state: Mutex<State>,
    cancel_requested: AtomicBool,
}

#[derive(Default)]
pub(crate) struct State {
    /// The interpreter thread id while the script runs (set and cleared under the GIL).
    pub(crate) thread: Option<i64>,
}

/// How a script ended.
pub(crate) enum Outcome {
    Done,
    Failed(String),
    Cancelled,
}

/// The final result of a script.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptResult {
    /// Everything the script printed with `print` (the only output that is captured; see
    /// `interp.rs` for what still reaches the process's stdout and stderr).
    pub output: String,
    /// The traceback of an uncaught exception, or the reason scripting did not run.
    pub error: Option<String>,
    /// True when the script was stopped by [`ScriptHandle::cancel`].
    pub cancelled: bool,
}

/// A running script.
pub struct ScriptHandle {
    shared: Arc<Shared>,
    join: Option<JoinHandle<Outcome>>,
}

impl Scripts {
    pub fn new(host: Arc<dyn Host>) -> Scripts {
        Scripts { host }
    }

    /// Runs `source` on a new script thread and returns at once.
    pub fn run(&self, source: &str) -> ScriptHandle {
        let shared = Arc::new(Shared {
            output: Mutex::new(String::new()),
            state: Mutex::new(State::default()),
            cancel_requested: AtomicBool::new(false),
        });
        let host = self.host.clone();
        let source = source.to_string();
        let thread_shared = shared.clone();
        let join = std::thread::Builder::new()
            .name("ticad-script".into())
            .spawn(move || interp::run(host, &source, thread_shared))
            .expect("spawn script thread");
        ScriptHandle { shared, join: Some(join) }
    }
}

impl ScriptHandle {
    /// The output printed so far.
    pub fn output(&self) -> String {
        self.shared.output.lock().unwrap().clone()
    }

    /// Asks the script to stop and returns at once; it never waits for the interpreter lock. The
    /// interrupt is raised by the `script-control` thread, so the caller's thread never attaches to
    /// the interpreter. The script raises `KeyboardInterrupt` at its next bytecode boundary; a
    /// command already running finishes first.
    pub fn cancel(&self) {
        self.shared.cancel_requested.store(true, Ordering::SeqCst);
        interp::interrupt(self.shared.clone());
    }

    /// True once the script thread has finished.
    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_some_and(JoinHandle::is_finished)
    }

    /// Waits for the script to end.
    pub fn wait(mut self) -> ScriptResult {
        let outcome = self.join.take().expect("joined once").join().unwrap_or_else(|_| Outcome::Failed("script thread panicked".into()));
        let output = self.shared.output.lock().unwrap().clone();
        let cancelled = matches!(outcome, Outcome::Cancelled);
        let error = match outcome {
            Outcome::Failed(tb) => Some(tb),
            _ => None,
        };
        ScriptResult { output, error, cancelled }
    }

    /// Waits for the script to end, polling `should_cancel` and `timeout`.
    ///
    /// When `should_cancel()` returns true or `timeout` elapses, [`Self::cancel`] is called and
    /// the handle waits briefly for the script thread to unwind so a hung script does not block
    /// the caller forever.
    pub fn wait_with_cancel(
        mut self,
        timeout: std::time::Duration,
        should_cancel: &dyn Fn() -> bool,
    ) -> ScriptResult {
        let start = std::time::Instant::now();
        let reason = loop {
            if self.is_finished() {
                return self.wait();
            }
            if should_cancel() {
                break (true, String::new());
            }
            if start.elapsed() >= timeout {
                break (
                    false,
                    format!("script timed out after {} ms", timeout.as_millis()),
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        self.cancel();
        let grace = std::time::Instant::now();
        while !self.is_finished() && grace.elapsed() < std::time::Duration::from_millis(500) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if self.is_finished() {
            return self.wait();
        }
        let _ = self.join.take();
        let output = self.shared.output.lock().unwrap().clone();
        let (cancelled, msg) = reason;
        ScriptResult {
            output,
            error: if cancelled { None } else { Some(msg) },
            cancelled,
        }
    }
}

impl Shared {
    pub(crate) fn cancel_requested(&self) -> bool {
        self.cancel_requested.load(Ordering::SeqCst)
    }
    pub(crate) fn append_output(&self, text: &str) {
        self.output.lock().unwrap().push_str(text);
    }
}
