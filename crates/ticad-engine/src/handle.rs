//! The engine handle: an `Engine` moved onto its board's commit thread (ARCH_CORE_005).
//!
//! The commit thread is the only writer of the board. Callers send `Command`s on a queue and
//! get each `Reply` on a channel of their own. Readers load the newest snapshot without entering
//! the queue, so a reader that holds a snapshot never delays a commit. No lock is shared between
//! the commit thread and any other thread.

use crate::command::Params;
use crate::{Engine, Reply};
use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};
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
}

enum Msg {
    Run(Command),
    Subscribe(Sender<Receiver<Arc<ChangeSet>>>),
}

/// The caller's end of one board's commit thread. Dropping the last handle stops the thread
/// once its queue is empty.
pub struct EngineHandle {
    tx: Sender<Msg>,
    /// The board's latest-snapshot pointer, taken when the handle was made (None: no board).
    latest: Option<Arc<Latest>>,
}

impl EngineHandle {
    /// Move `engine` onto a new commit thread and return a handle to it.
    pub fn spawn(engine: Engine) -> EngineHandle {
        let latest = engine.s().ok().map(|s| s.latest());
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("ticad-commit".into())
            .spawn(move || run(engine, rx))
            .expect("start commit thread");
        EngineHandle { tx, latest }
    }

    /// Queue the command `id` with `params`. The reply arrives on the returned receiver, after
    /// every command sent earlier from any handle to this board. A closed receiver means the
    /// commit thread has stopped.
    pub fn invoke(&self, id: &str, params: Params) -> Receiver<Reply> {
        let (reply, rx) = mpsc::channel();
        let cmd = Command { id: id.to_string(), params, reply };
        // If the thread is gone the send fails and `rx` reports closed to the caller.
        let _ = self.tx.send(Msg::Run(cmd));
        rx
    }

    /// Run `id` and block until its reply arrives (for headless callers).
    pub fn invoke_wait(&self, id: &str, params: Params) -> Reply {
        match self.invoke(id, params).recv() {
            Ok(r) => r,
            Err(_) => Reply::error("commit thread stopped"),
        }
    }

    /// The newest snapshot of the board, or None when no board is open. Takes no lock and does
    /// not wait for the commit thread.
    pub fn latest(&self) -> Option<Arc<Snapshot>> {
        self.latest.as_ref().map(|l| l.load())
    }

    /// Subscribe to the change sets of every later revision, in revision order. The commit
    /// thread answers the subscription, so this waits for it. None when no board is open.
    pub fn changes(&self) -> Option<Receiver<Arc<ChangeSet>>> {
        let (reply, rx) = mpsc::channel();
        self.tx.send(Msg::Subscribe(reply)).ok()?;
        rx.recv().ok()
    }
}

/// The commit loop: take each message in order and answer it. A panic in a command becomes an
/// error reply; the loop keeps running.
fn run(mut engine: Engine, rx: Receiver<Msg>) {
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Run(cmd) => {
                let Command { id, params, reply } = cmd;
                let out = match catch_unwind(AssertUnwindSafe(|| engine.invoke(&id, params))) {
                    Ok(r) => r,
                    Err(p) => Reply::error(format!("command '{id}' failed: {}", panic_text(&*p))),
                };
                // The caller may have gone away; its reply is then dropped.
                let _ = reply.send(out);
            }
            Msg::Subscribe(reply) => {
                let sub = match engine.s_mut() {
                    Ok(s) => s.subscribe(),
                    Err(_) => mpsc::channel().1,
                };
                let _ = reply.send(sub);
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
