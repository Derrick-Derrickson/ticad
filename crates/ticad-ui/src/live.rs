//! Watching layout happen: the GUI can host `ticad serve`, follow a separate one, or reload its
//! board file when it changes on disk.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};
use ticad_dsl::serve::{self, ServeState};

/// How the GUI follows other sessions.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// Serve tl on 127.0.0.1:PORT from the GUI's own engine (`ticad send PORT` drives what you see).
    pub serve: Option<String>,
    /// Follow a running `ticad serve PORT` (mirror its board after every change).
    pub attach: Option<String>,
    /// Reload the board file when it changes on disk (if there are no edits in the GUI).
    pub watch: bool,
    /// Write the input-to-present latency report here on exit (`--latency-report FILE`).
    pub latency_report: Option<std::path::PathBuf>,
}

pub(crate) enum Remote {
    Serve { port: String, rx: Receiver<(String, Sender<String>)>, st: ServeState },
    Attach { port: String, rx: Receiver<Result<PathBuf, String>> },
    Watch { mtime: Option<SystemTime>, rules_mtime: Option<SystemTime>, next: Instant, warned: bool },
}

impl Remote {
    pub(crate) fn serve(port: &str) -> Remote {
        let (tx, rx) = channel::<(String, Sender<String>)>();
        let p = port.to_owned();
        std::thread::spawn(move || {
            let res = serve::listen(&p, move |text| {
                let (rtx, rrx) = channel();
                if tx.send((text, rtx)).is_err() {
                    return "the GUI has closed\n".into();
                }
                rrx.recv().unwrap_or_else(|_| "the GUI has closed\n".into())
            });
            if let Err(e) = res {
                eprintln!("ticad gui --serve: 127.0.0.1:{p}: {e}");
            }
        });
        Remote::Serve { port: port.to_owned(), rx, st: ServeState::new(port) }
    }

    pub(crate) fn attach(port: &str) -> Remote {
        let (tx, rx) = channel();
        let p = port.to_owned();
        std::thread::spawn(move || follow(&p, tx));
        Remote::Attach { port: port.to_owned(), rx }
    }

    pub(crate) fn watch() -> Remote {
        Remote::Watch { mtime: None, rules_mtime: None, next: Instant::now(), warned: false }
    }
}

/// Poll a server's generation; on every change fetch its board into a temporary file.
fn follow(port: &str, tx: Sender<Result<PathBuf, String>>) {
    let mut last: Option<u64> = None;
    let mut down = false;
    let dir = std::env::temp_dir().join(format!("ticad-attach-{port}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    loop {
        match serve::request(port, "@@rev") {
            Ok(r) => {
                down = false;
                let mut it = r.trim().splitn(2, ' ');
                let generation: u64 = it.next().and_then(|g| g.parse().ok()).unwrap_or(0);
                let src = it.next().map(PathBuf::from);
                if last != Some(generation) {
                    if let Ok(b) = serve::request(port, "@@board") {
                        if let Some((g, text)) = b.split_once('\n') {
                            if !text.is_empty() {
                                // Keep the source's file stem (and its project file: netclasses).
                                let stem = src.as_ref().and_then(|s| s.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "board".into());
                                let path = dir.join(format!("{stem}.kicad_pcb"));
                                if let Some(pro) = src.as_ref().map(|s| s.with_extension("kicad_pro")).filter(|p| p.exists()) {
                                    let _ = std::fs::copy(pro, path.with_extension("kicad_pro"));
                                }
                                if std::fs::write(&path, text).is_ok() && tx.send(Ok(path)).is_err() {
                                    return;
                                }
                            }
                            last = g.trim().parse().ok().or(Some(generation));
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => {
                if !down && tx.send(Err(format!("ticad serve on port {port} is not answering ({e}); retrying"))).is_err() {
                    return;
                }
                down = true;
                last = None;
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

impl crate::Ui {
    /// A line in the log pane (and on stderr with TICAD_UI_TRACE, for scripted tests).
    fn live_note(&mut self, s: String) {
        if std::env::var("TICAD_UI_TRACE").is_ok() {
            eprintln!("LIVE {s}");
        }
        self.log.push(s);
    }

    /// Called once per frame: run requests, take updates, reload a changed file.
    pub(crate) fn pump_remote(&mut self) {
        let mut remotes = std::mem::take(&mut self.remote);
        for r in &mut remotes {
            match r {
                Remote::Serve { port, rx, st } => {
                    while let Ok((text, reply)) = rx.try_recv() {
                        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
                        let out = serve::handle(&mut self.engine, st, &text);
                        if !first.starts_with("@@") {
                            let n = text.lines().filter(|l| !l.trim().is_empty()).count();
                            self.live_note(format!("[:{port}] {first}{}", if n > 1 { format!("  (+{} lines)", n - 1) } else { String::new() }));
                        }
                        let _ = reply.send(out);
                    }
                }
                Remote::Attach { port, rx } => {
                    // Only the newest board matters.
                    let mut latest = None;
                    while let Ok(m) = rx.try_recv() {
                        match m {
                            Ok(p) => latest = Some(p),
                            Err(e) => self.live_note(e),
                        }
                    }
                    if let Some(p) = latest {
                        match self.engine.open(&p) {
                            Ok(_) => {
                                let u = self.engine.board().map(ticad_engine::unrouted_count).unwrap_or(0);
                                self.live_note(format!("[attached :{port}] board updated ({u} unrouted)"));
                            }
                            Err(e) => self.live_note(format!("[attached :{port}] could not load the update: {e}")),
                        }
                    }
                }
                Remote::Watch { mtime, rules_mtime, next, warned } => {
                    if Instant::now() < *next {
                        continue;
                    }
                    *next = Instant::now() + Duration::from_millis(500);
                    let Some(path) = self.engine.session.as_ref().and_then(|s| s.path.clone()) else { continue };
                    // Project rules (netclasses) are re-read whenever they change, edits or not.
                    let rm = std::fs::metadata(path.with_extension("kicad_pro")).and_then(|m| m.modified()).ok();
                    let dm = std::fs::metadata(path.with_extension("kicad_dru")).and_then(|m| m.modified()).ok();
                    let rmax = rm.max(dm);
                    if rules_mtime.is_none() {
                        *rules_mtime = rmax;
                    } else if rmax != *rules_mtime {
                        *rules_mtime = rmax;
                        let r = self.engine.reload_rules();
                        self.live_note(match r {
                            Ok(m) => m,
                            Err(e) => format!("could not re-read the project rules: {e}"),
                        });
                    }
                    let Ok(m) = std::fs::metadata(&path).and_then(|m| m.modified()) else { continue };
                    if mtime.is_none() {
                        *mtime = Some(m);
                        continue;
                    }
                    if *mtime == Some(m) {
                        continue;
                    }
                    let edited = self.engine.session.as_ref().is_some_and(|s| s.unsaved());
                    // Our own save: the file holds exactly what we have.
                    let ours = self.engine.session.as_ref().is_some_and(|s| std::fs::read_to_string(&path).is_ok_and(|t| t == s.to_kicad_string()));
                    if ours {
                        *mtime = Some(m);
                    } else if edited {
                        if !*warned {
                            self.live_note(format!("{} changed on disk; not reloaded because you have unsaved edits here (save them, or reopen the board, to follow the file again)", path.display()));
                            *warned = true;
                        }
                    } else {
                        *warned = false;
                        match self.engine.open(&path) {
                            Ok(_) => {
                                *mtime = Some(m);
                                self.live_note(format!("reloaded {} (changed on disk)", path.display()));
                            }
                            // Probably caught mid-write: try again at the next poll.
                            Err(e) => self.live_note(format!("reload of {} failed (retrying): {e}", path.display())),
                        }
                    }
                }
            }
        }
        self.remote = remotes;
    }
}
