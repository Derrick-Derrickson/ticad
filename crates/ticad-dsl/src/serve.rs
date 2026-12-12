//! `ticad serve`: run tl sent over a loopback TCP socket against one engine.
//!
//! One connection = one request: the client writes the script, shuts down its write side and
//! reads the reply. Lines run until one needs attention (rejection, query, view), as in the
//! streaming harness. Two control requests let a viewer follow the session:
//!
//! - `@@rev` → `GEN PATH`: a number that changes whenever the board changes;
//! - `@@board` → `GEN` on the first line, then the board as `.kicad_pcb` text.
//!
//! Each connection is answered on its own service thread, so a request that waits for the commit
//! thread (a DRC, a fill) does not hold up the other clients.

use crate::{LineResult, Tl};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use ticad_core::ChangeSet;

/// Per-client bookkeeping: the generation a client last saw, and the change subscription that
/// tells it when the board moved. Shared by the connections of one server, behind a small lock
/// that is never held while the engine answers.
#[derive(Default)]
pub struct ServeState {
    pub tag: String,
    images: AtomicUsize,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    generation: u64,
    last: Option<(u64, String)>,
    /// The change subscription, taken on the first look.
    feed: Option<Receiver<Arc<ChangeSet>>>,
}

impl ServeState {
    pub fn new(tag: &str) -> ServeState {
        ServeState { tag: tag.to_owned(), ..Default::default() }
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Bump the generation when the board (its revision and path) changed since the last look, or
    /// when a change set arrived on this client's subscription. `subscribe` is called on the first
    /// look that finds no subscription (it may wait for the engine, so it runs without the lock).
    pub fn observe(&self, sig: Option<(u64, String)>, subscribe: impl FnOnce() -> Option<Receiver<Arc<ChangeSet>>>) -> u64 {
        let wanted = self.seen().feed.is_none();
        let fresh = if wanted { subscribe() } else { None };
        let mut seen = self.seen();
        if seen.feed.is_none() {
            seen.feed = fresh;
        }
        let moved = seen.feed.as_ref().is_some_and(|f| f.try_iter().count() > 0);
        if sig != seen.last || moved {
            seen.generation += 1;
            seen.last = sig;
        }
        seen.generation
    }
}

/// Handle one request and return the reply text.
pub fn handle<X: Tl + ?Sized>(e: &mut X, st: &ServeState, text: &str) -> String {
    match text.trim() {
        "@@rev" => {
            let sig = e.tl_rev_path();
            let path = sig.as_ref().map(|s| s.1.clone()).unwrap_or_default();
            let g = st.observe(sig, || e.tl_changes());
            return format!("{g} {path}\n");
        }
        "@@board" => {
            // One read for the revision, path and text, so the generation matches the board text.
            let board = e.tl_board();
            let g = st.observe(board.as_ref().map(|b| (b.0, b.1.clone())), || e.tl_changes());
            return match board {
                Some((_, _, text)) => format!("{g}\n{text}"),
                None => format!("{g}\n"),
            };
        }
        _ => {}
    }
    let mut results: Vec<LineResult> = Vec::new();
    for line in text.lines() {
        if let Some(r) = crate::exec_line(e, line) {
            let stop = r.needs_attention;
            results.push(r);
            if stop {
                break;
            }
        }
    }
    let mut out = crate::summarize(&results);
    for r in &results {
        if let Some(png) = &r.reply.png {
            let n = st.images.fetch_add(1, Ordering::Relaxed) + 1;
            let p = std::env::temp_dir().join(format!("ticad-view-{}-{}.png", st.tag, n));
            std::fs::write(&p, png).ok();
            out.push_str(&format!("[image saved: {}]\n", p.display()));
        }
    }
    let executed = results.len();
    let total = text.lines().filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#')).count();
    if executed < total {
        out.push_str(&format!("[stopped after {executed} of {total} lines; the rest were not run]\n"));
    }
    st.observe(e.tl_rev_path(), || e.tl_changes());
    out
}

/// Accept requests on an already-bound `TcpListener` forever. Each connection is read and
/// answered with `answer(text)` on a thread of its own.
pub fn listen_bound(
    listener: std::net::TcpListener,
    answer: impl Fn(String) -> String + Send + Sync + 'static,
) -> std::io::Result<()> {
    let answer = Arc::new(answer);
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let answer = answer.clone();
        std::thread::spawn(move || {
            let mut text = String::new();
            if s.read_to_string(&mut text).is_err() {
                return;
            }
            let out = answer(text);
            let _ = s.write_all(out.as_bytes());
        });
    }
    Ok(())
}

/// Accept requests on 127.0.0.1:`port` forever. Each connection is read and answered with
/// `answer(text)` on a thread of its own.
pub fn listen(port: &str, answer: impl Fn(String) -> String + Send + Sync + 'static) -> std::io::Result<()> {
    let listener = std::net::TcpListener::bind(format!("127.0.0.1:{port}"))?;
    listen_bound(listener, answer)
}

/// Send one request to a running server and return its reply.
pub fn request(port: &str, text: &str) -> std::io::Result<String> {
    let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(600)))?;
    s.write_all(text.as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}
