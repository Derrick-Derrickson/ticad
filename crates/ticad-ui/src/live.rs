//! Watching layout happen: the GUI can host `ticad serve`, follow a separate one, or reload its
//! board file when it changes on disk.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use ticad_dsl::serve::{self, ServeState};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Reply;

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
    /// Show the input-to-present latency histogram debug overlay (`--latency-overlay`).
    pub latency_overlay: bool,
    /// Skip recovery journal replay on open (`--no-recover`).
    pub no_recover: bool,
    /// Reopen boards that had recovery journals after an abnormal exit when started with no board.
    pub reopen_recovered: bool,
    /// Optional override for the active-session state directory (used in tests).
    pub state_dir: Option<PathBuf>,
}

pub(crate) enum Remote {
    Serve { rx: Receiver<String> },
    Attach { port: String, rx: Receiver<Result<PathBuf, String>>, pending: Option<Receiver<Reply>> },
    Watch {
        mtime: Option<SystemTime>,
        rules_mtime: Option<SystemTime>,
        next: Instant,
        warned: bool,
        pending: Option<(SystemTime, PathBuf, Receiver<Reply>)>,
    },
}

impl Remote {
    pub(crate) fn serve(port: &str, handle: EngineHandle, wake: Arc<dyn Fn() + Send + Sync>) -> Remote {
        let (tx, rx) = channel::<String>();
        let p = port.to_owned();
        let st = Arc::new(ServeState::new(port));
        std::thread::spawn(move || {
            let port_tag = p.clone();
            let res = serve::listen(&p, move |text| {
                let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
                let out = serve::handle(&mut &handle, &st, &text);
                if !first.starts_with("@@") {
                    let n = text.lines().filter(|l| !l.trim().is_empty()).count();
                    let suffix = if n > 1 {
                        crate::tr!(
                            "live-extra-lines",
                            context: "Suffix showing how many additional reply lines were omitted",
                            count = n - 1
                        )
                    } else {
                        String::new()
                    };
                    let _ = tx.send(format!("[:{port_tag}] {first}{suffix}"));
                    wake();
                }
                out
            });
            if let Err(e) = res {
                eprintln!("ticad gui --serve: 127.0.0.1:{p}: {e}");
            }
        });
        Remote::Serve { rx }
    }

    pub(crate) fn attach(port: &str, wake: Arc<dyn Fn() + Send + Sync>) -> Remote {
        let (tx, rx) = channel();
        let p = port.to_owned();
        std::thread::spawn(move || follow(&p, tx, wake));
        Remote::Attach { port: port.to_owned(), rx, pending: None }
    }

    pub(crate) fn watch() -> Remote {
        Remote::Watch {
            mtime: None,
            rules_mtime: None,
            next: Instant::now(),
            warned: false,
            pending: None,
        }
    }

    pub(crate) fn next_poll(&self) -> Option<Instant> {
        match self {
            Remote::Watch { next, pending: None, .. } => Some(*next),
            _ => None,
        }
    }
}

/// Poll a server's generation; on every change fetch its board into a temporary file.
fn follow(port: &str, tx: Sender<Result<PathBuf, String>>, wake: Arc<dyn Fn() + Send + Sync>) {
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
                if last != Some(generation)
                    && let Ok(b) = serve::request(port, "@@board")
                        && let Some((g, text)) = b.split_once('\n') {
                            if !text.is_empty() {
                                // Keep the source's file stem (and its project file: netclasses).
                                let stem = src.as_ref().and_then(|s| s.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "board".into());
                                let path = dir.join(format!("{stem}.kicad_pcb"));
                                if let Some(pro) = src.as_ref().map(|s| s.with_extension("kicad_pro")).filter(|p| p.exists()) {
                                    let _ = std::fs::copy(pro, path.with_extension("kicad_pro"));
                                }
                                if std::fs::write(&path, text).is_ok() {
                                    if tx.send(Ok(path)).is_err() {
                                        return;
                                    }
                                    wake();
                                }
                            }
                            last = g.trim().parse().ok().or(Some(generation));
                        }
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => {
                if !down {
                    if tx
                        .send(Err(crate::tr!(
                            "live-serve-unanswered",
                            context: "Warning when remote ticad serve does not respond",
                            port = port,
                            error = e.to_string()
                        )))
                        .is_err()
                    {
                        return;
                    }
                    wake();
                }
                down = true;
                last = None;
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn live_note(state: &mut crate::app::ShellState, s: String) {
    if std::env::var("TICAD_UI_TRACE").is_ok() {
        eprintln!("LIVE {s}");
    }
    state.log.push(s);
}

/// Called once per frame / idle poll: run requests, take updates, reload a changed file.
/// Returns `true` if any state changed.
pub(crate) fn pump_remote(state: &mut crate::app::ShellState) -> bool {
    let mut changed = false;
    let mut remotes = std::mem::take(&mut state.remote);
    for r in &mut remotes {
        match r {
            Remote::Serve { rx } => {
                while let Ok(note) = rx.try_recv() {
                    live_note(state, note);
                    changed = true;
                }
            }
            Remote::Attach { port, rx, pending } => {
                if let Some(reply_rx) = pending {
                    match reply_rx.try_recv() {
                        Ok(reply) => {
                            if reply.is_error {
                                live_note(
                                    state,
                                    crate::tr!(
                                        "live-attach-load-failed",
                                        context: "Error when attached client fails to load board update",
                                        port = port,
                                        error = reply.text
                                    ),
                                );
                            } else {
                                let u = state.handle.read(|e| e.board().map(ticad_engine::unrouted_count).unwrap_or(0));
                                live_note(
                                    state,
                                    crate::tr!(
                                        "live-attach-updated",
                                        context: "Status when attached client receives board update",
                                        port = port,
                                        count = u
                                    ),
                                );
                            }
                            changed = true;
                            *pending = None;
                        }
                        Err(TryRecvError::Empty) => {}
                        Err(TryRecvError::Disconnected) => *pending = None,
                    }
                }
                let mut latest = None;
                while let Ok(m) = rx.try_recv() {
                    match m {
                        Ok(p) => latest = Some(p),
                        Err(e) => {
                            live_note(state, e);
                            changed = true;
                        }
                    }
                }
                if let Some(p) = latest {
                    let params = ticad_engine::command::Params::new().text("path", &p.to_string_lossy());
                    // Dropping any earlier pending receiver is intentional: the newer board supersedes it.
                    *pending = Some(state.handle.invoke("board.open", params));
                    changed = true;
                }
            }
            Remote::Watch { mtime, rules_mtime, next, warned, pending } => {
                if let Some((m, path, reply_rx)) = pending {
                    match reply_rx.try_recv() {
                        Ok(reply) => {
                            if reply.is_error {
                                // Probably caught mid-write: keep old mtime so the next poll retries.
                                live_note(
                                    state,
                                    crate::tr!(
                                        "live-reload-failed",
                                        context: "Warning when reloading modified board file fails",
                                        path = path.display().to_string(),
                                        error = reply.text
                                    ),
                                );
                            } else {
                                *mtime = Some(*m);
                                live_note(
                                    state,
                                    crate::tr!(
                                        "live-reloading",
                                        context: "Status when reloading board file changed on disk",
                                        path = path.display().to_string()
                                    ),
                                );
                            }
                            changed = true;
                            *pending = None;
                            *next = Instant::now() + Duration::from_millis(500);
                        }
                        Err(TryRecvError::Empty) => continue,
                        Err(TryRecvError::Disconnected) => {
                            *pending = None;
                            *next = Instant::now() + Duration::from_millis(500);
                        }
                    }
                }
                if Instant::now() < *next {
                    continue;
                }
                *next = Instant::now() + Duration::from_millis(500);
                let Some(path) = state.board_path.clone() else { continue };
                // Project rules (netclasses) are re-read whenever they change, edits or not.
                let rm = std::fs::metadata(path.with_extension("kicad_pro")).and_then(|m| m.modified()).ok();
                let dm = std::fs::metadata(path.with_extension("kicad_dru")).and_then(|m| m.modified()).ok();
                let rmax = rm.max(dm);
                if rules_mtime.is_none() {
                    *rules_mtime = rmax;
                } else if rmax != *rules_mtime {
                    *rules_mtime = rmax;
                    state.send_command("rules.reload", ticad_engine::command::Params::default());
                    changed = true;
                }
                let Ok(m) = std::fs::metadata(&path).and_then(|m| m.modified()) else { continue };
                if mtime.is_none() {
                    *mtime = Some(m);
                    continue;
                }
                if *mtime == Some(m) {
                    continue;
                }
                let disk = std::fs::read_to_string(&path).ok();
                let Some((edited, ours)) = state.handle.query(move |e| {
                    let edited = e.session.as_ref().is_some_and(|s| s.unsaved());
                    let ours = disk.as_deref().is_some_and(|d| {
                        e.session.as_ref().is_some_and(|s| d == s.to_kicad_string())
                    });
                    (edited, ours)
                }) else {
                    continue;
                };
                if ours {
                    *mtime = Some(m);
                } else if edited {
                    if !*warned {
                        live_note(
                            state,
                            crate::tr!(
                                "live-unsaved-skip",
                                context: "Warning when external file change is skipped due to unsaved local edits",
                                path = path.display().to_string()
                            ),
                        );
                        *warned = true;
                        changed = true;
                    }
                } else {
                    *warned = false;
                    let params = ticad_engine::command::Params::new().text("path", &path.to_string_lossy());
                    let rx = state.handle.invoke("board.open", params);
                    *pending = Some((m, path, rx));
                    changed = true;
                }
            }
        }
    }
    state.remote = remotes;
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ShellState;
    use ticad_engine::handle::EngineHandle;

    fn temp_board_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ticad-live-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn force_watch_poll(state: &mut ShellState) {
        for r in &mut state.remote {
            if let Remote::Watch { next, .. } = r {
                *next = Instant::now() - Duration::from_secs(1);
            }
        }
    }

    fn watch_mtime(state: &ShellState) -> Option<SystemTime> {
        state.remote.iter().find_map(|r| match r {
            Remote::Watch { mtime, .. } => *mtime,
            _ => None,
        })
    }

    #[test]
    fn serve_handle_supports_protocol_and_tl() {
        let dir = temp_board_dir("serve");
        let pcb = dir.join("board.kicad_pcb");
        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&pcb, 2, &[], None).unwrap();
        let handle = EngineHandle::spawn(engine);
        let st = ServeState::new("test");

        let rev = serve::handle(&mut &handle, &st, "@@rev");
        assert!(rev.trim().starts_with("1 "), "expected generation 1, got {rev:?}");

        let board = serve::handle(&mut &handle, &st, "@@board");
        assert!(board.contains("(kicad_pcb"), "expected kicad_pcb text, got {board:?}");

        let out = serve::handle(&mut &handle, &st, "outline 0,0 10,10");
        assert!(!out.contains("unknown command"), "tl command failed: {out:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_guards_unsaved_edits_own_save_and_retries_mid_write() {
        let dir = temp_board_dir("watch");
        let pcb = dir.join("board.kicad_pcb");
        let pro = dir.join("board.kicad_pro");
        std::fs::write(&pro, "{}").unwrap();

        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&pcb, 2, &[], None).unwrap();
        engine.save(None).unwrap();
        let handle = EngineHandle::spawn(engine);

        let mut state = ShellState::new(handle, Live { watch: true, ..Default::default() });
        // Initial poll records mtime.
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        let initial_mtime = watch_mtime(&state).expect("initial mtime recorded");

        // 1. Rules file change sends "rules.reload" (not "board.reload_rules").
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&pro, "{\"net_settings\": {}}").unwrap();
        force_watch_poll(&mut state);
        assert!(pump_remote(&mut state));
        std::thread::sleep(Duration::from_millis(50));
        state.poll_changes();
        assert!(
            !state.log.iter().any(|l| l.contains("unknown command")),
            "rules reload must use registered id: {:?}",
            state.log
        );

        // 2. Unsaved in-memory edit blocks external reload and warns once.
        let r = ticad_dsl::exec_line(&mut &state.handle, "outline 0,0 10,10").unwrap();
        assert!(!r.reply.is_error, "outline failed: {}", r.reply.text);
        std::thread::sleep(Duration::from_millis(20));
        let disk_text = std::fs::read_to_string(&pcb).unwrap();
        std::fs::write(&pcb, format!("{disk_text}\n")).unwrap();
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        assert_eq!(watch_mtime(&state), Some(initial_mtime), "mtime must not advance when skipped");
        assert!(state.log.iter().any(|l| l.contains("unsaved edits")));
        let warn_count = state.log.iter().filter(|l| l.contains("unsaved edits")).count();
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        assert_eq!(
            state.log.iter().filter(|l| l.contains("unsaved edits")).count(),
            warn_count,
            "unsaved edits warning must only appear once"
        );

        // 3. Own save (file matches to_kicad_string) updates mtime without reloading.
        let r = state.handle.invoke_wait("board.save", ticad_engine::command::Params::default());
        assert!(!r.is_error, "save failed: {}", r.text);
        std::thread::sleep(Duration::from_millis(20));
        // Touch the file with identical content to bump mtime after save.
        let saved_text = std::fs::read_to_string(&pcb).unwrap();
        std::fs::write(&pcb, &saved_text).unwrap();
        let saved_mtime = std::fs::metadata(&pcb).unwrap().modified().unwrap();
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        assert_eq!(watch_mtime(&state), Some(saved_mtime));
        assert!(!state.log.iter().any(|l| l.contains("reloading ")));

        // 4. Mid-write / invalid file fails board.open and does NOT advance mtime, so next valid write reloads.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&pcb, "(kicad_pcb").unwrap();
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            pump_remote(&mut state);
            if state.log.iter().any(|l| l.contains("failed (retrying)")) {
                break;
            }
        }
        assert!(state.log.iter().any(|l| l.contains("failed (retrying)")), "log: {:?}", state.log);
        assert_eq!(watch_mtime(&state), Some(saved_mtime), "failed open must not advance mtime");

        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&pcb, format!("{saved_text}\n")).unwrap();
        let final_mtime = std::fs::metadata(&pcb).unwrap().modified().unwrap();
        force_watch_poll(&mut state);
        pump_remote(&mut state);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            pump_remote(&mut state);
            if watch_mtime(&state) == Some(final_mtime) {
                break;
            }
        }
        assert_eq!(watch_mtime(&state), Some(final_mtime));
        assert!(state.log.iter().any(|l| l.contains("reloading ")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_next_poll_is_none_while_open_pending() {
        let (_tx, rx) = channel::<Reply>();
        let r = Remote::Watch {
            mtime: None,
            rules_mtime: None,
            next: Instant::now() - Duration::from_secs(1),
            warned: false,
            pending: Some((SystemTime::now(), PathBuf::from("board.kicad_pcb"), rx)),
        };
        assert!(r.next_poll().is_none(), "pending reload must not schedule a past-due poll");

        let r_idle = Remote::watch();
        assert!(r_idle.next_poll().is_some(), "idle watcher must schedule next poll");
    }
}
