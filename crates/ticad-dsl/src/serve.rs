//! `ticad serve`: run tl sent over a loopback TCP socket against one engine.
//!
//! One connection = one request: the client writes the script, shuts down its write side and
//! reads the reply. Lines run until one needs attention (rejection, query, view), as in the
//! streaming harness. Two control requests let a viewer follow the session:
//!
//! - `@@rev` → `GEN PATH`: a number that changes whenever the board changes;
//! - `@@board` → `GEN` on the first line, then the board as `.kicad_pcb` text.

use crate::LineResult;
use std::io::{Read, Write};
use ticad_engine::Engine;

/// Per-server bookkeeping.
#[derive(Default)]
pub struct ServeState {
    pub tag: String,
    images: usize,
    generation: u64,
    last: Option<(u64, String)>,
}

impl ServeState {
    pub fn new(tag: &str) -> ServeState {
        ServeState { tag: tag.to_owned(), ..Default::default() }
    }

    /// Bump the generation if the board changed since the last look.
    pub fn observe(&mut self, e: &Engine) -> u64 {
        let sig = e.session.as_ref().map(|s| (s.rev(), s.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()));
        if sig != self.last {
            self.generation += 1;
            self.last = sig;
        }
        self.generation
    }
}

/// Handle one request and return the reply text.
pub fn handle(e: &mut Engine, st: &mut ServeState, text: &str) -> String {
    match text.trim() {
        "@@rev" => {
            let g = st.observe(e);
            let path = e.session.as_ref().and_then(|s| s.path.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
            return format!("{g} {path}\n");
        }
        "@@board" => {
            let g = st.observe(e);
            return match e.session.as_ref() {
                Some(s) => format!("{g}\n{}", s.to_kicad_string()),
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
            st.images += 1;
            let p = std::env::temp_dir().join(format!("ticad-view-{}-{}.png", st.tag, st.images));
            std::fs::write(&p, png).ok();
            out.push_str(&format!("[image saved: {}]\n", p.display()));
        }
    }
    let executed = results.len();
    let total = text.lines().filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#')).count();
    if executed < total {
        out.push_str(&format!("[stopped after {executed} of {total} lines; the rest were not run]\n"));
    }
    st.observe(e);
    out
}

/// Accept requests on 127.0.0.1:`port` forever, answering each with `answer(text)`.
pub fn listen(port: &str, mut answer: impl FnMut(String) -> String) -> std::io::Result<()> {
    let listener = std::net::TcpListener::bind(format!("127.0.0.1:{port}"))?;
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let mut text = String::new();
        if s.read_to_string(&mut text).is_err() {
            continue;
        }
        let out = answer(text);
        let _ = s.write_all(out.as_bytes());
    }
    Ok(())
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
