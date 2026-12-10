//! Watching layout happen: the GUI can host `ticad serve`, follow a separate one, or reload its
//! board file when it changes on disk.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_dsl::serve::{self, ServeState};
use ticad_engine::handle::EngineHandle;
use ticad_project::{board_watch_targets, FileChanged, FileWatcher, WatchedKind};

pub(crate) const EXTERNAL_FILE_CHANGE_KEY: &str = "external-file-change";
pub(crate) const ACTION_FILE_CHANGE_RELOAD: &str = "file_change_reload";
pub(crate) const ACTION_FILE_CHANGE_KEEP: &str = "file_change_keep";
pub(crate) const SAVE_OVERWRITE_WARNING_KEY: &str = "save-overwrite-warning";
pub(crate) const ACTION_SAVE_OVERWRITE_CONFIRM: &str = "save_overwrite_confirm";
pub(crate) const ACTION_SAVE_OVERWRITE_CANCEL: &str = "save_overwrite_cancel";

pub(crate) fn watch_indicator_text(path: &Path) -> String {
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| path.display().to_string());
    crate::tr!(
        "status-live-watching",
        context: "Permanent status bar indicator when watching the open board file for external changes",
        file = file
    )
}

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
    Attach { port: String, rx: Receiver<Result<PathBuf, String>>, pending: Option<Receiver<Result<String, String>>> },
    Watch {
        watcher: FileWatcher,
        rx: Receiver<FileChanged>,
        watched_board: Option<PathBuf>,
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

    pub(crate) fn watch(board_path: Option<PathBuf>, wake: Arc<dyn Fn() + Send + Sync>) -> Remote {
        let targets = board_watch_targets(board_path.as_deref());
        let (watcher, rx) = FileWatcher::start(targets, wake);
        Remote::Watch {
            watcher,
            rx,
            watched_board: board_path,
        }
    }

    pub(crate) fn next_poll(&self) -> Option<Instant> {
        None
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
                        Ok(res) => {
                            if let Err(error) = res {
                                live_note(
                                    state,
                                    crate::tr!(
                                        "live-attach-load-failed",
                                        context: "Error when attached client fails to load board update",
                                        port = port,
                                        error = error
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
                    // Reload directly on the attach engine (skipping the UI document queue) so
                    // updates to the same temp path reload in place and `live-attach-updated`
                    // reads the new board's unrouted count only after the open finishes.
                    // Dropping any earlier pending receiver is intentional: the newer board supersedes it.
                    *pending = Some(state.handle.open_with_recovery_async(p, false));
                    changed = true;
                }
            }
            Remote::Watch { watcher, rx, watched_board } => {
                if state.board_path != *watched_board {
                    watcher.set_board_path(state.board_path.as_deref());
                    *watched_board = state.board_path.clone();
                    state.status.live_indicator = watched_board.as_deref().map(watch_indicator_text);
                    changed = true;
                }
                let mut latest_board: Option<FileChanged> = None;
                let mut rules_changed = false;
                while let Ok(ev) = rx.try_recv() {
                    match ev.kind {
                        WatchedKind::Board => latest_board = Some(ev),
                        WatchedKind::Rules => rules_changed = true,
                        WatchedKind::Library => {}
                    }
                }
                if rules_changed {
                    state.send_command("rules.reload", ticad_engine::command::Params::default());
                    changed = true;
                }
                if let Some(ev) = latest_board
                    && let Some(disk_hash) = std::fs::read(&ev.path)
                        .ok()
                        .map(|b| ticad_project::board_hash(&b))
                        .or(ev.hash)
                    && let Some((edited, is_own_save)) = state.handle.query(move |e| {
                        let edited = e.session.as_ref().is_some_and(|s| s.unsaved());
                        let is_own_save = e.last_saved_hash() == Some(disk_hash)
                            || e.session.as_ref().is_some_and(|s| {
                                ticad_project::board_hash(s.to_kicad_string().as_bytes()) == disk_hash
                            });
                        (edited, is_own_save)
                    })
                    && !is_own_save
                {
                    let file_name = ev
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| ev.path.display().to_string());
                    let msg = if edited {
                        crate::status::Message::warning(crate::tr!(
                            "live-file-changed-unsaved",
                            context: "Message bar warning when the open board file changes on disk with unsaved local edits",
                            file = file_name
                        ))
                    } else {
                        crate::status::Message::info(crate::tr!(
                            "live-file-changed",
                            context: "Message bar prompt when the open board file changes on disk",
                            file = file_name
                        ))
                    }
                    .with_key(EXTERNAL_FILE_CHANGE_KEY)
                    .with_action(
                        ACTION_FILE_CHANGE_RELOAD,
                        crate::tr!(
                            "live-action-reload",
                            context: "Action button on external file change message bar to reload from disk"
                        ),
                    )
                    .with_action(
                        ACTION_FILE_CHANGE_KEEP,
                        crate::tr!(
                            "live-action-keep",
                            context: "Action button on external file change message bar to keep local in-memory edits"
                        ),
                    );
                    state.disk_diverged = true;
                    state.external_change_msg_id = Some(state.notify(msg));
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

    fn wait_pump_until(state: &mut ShellState, mut pred: impl FnMut(&ShellState) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            state.poll_changes();
            if pred(state) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        false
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
    fn watch_offers_reload_guards_unsaved_edits_and_ignores_own_save() {
        let dir = temp_board_dir("watch");
        let pcb = dir.join("board.kicad_pcb");
        let pro = dir.join("board.kicad_pro");
        std::fs::write(&pro, "{}").unwrap();

        let mut engine = ticad_dsl::front_end_engine();
        engine.new_board(&pcb, 2, &[], None).unwrap();
        engine.save(None).unwrap();
        let handle = EngineHandle::spawn(engine);

        let mut state = ShellState::new(handle, Live { watch: true, ..Default::default() });
        assert!(
            state.status.live_indicator.as_deref().is_some_and(|s| s.contains("board.kicad_pcb")),
            "watch indicator missing: {:?}",
            state.status.live_indicator
        );

        // 1. Rules file change sends "rules.reload".
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&pro, "{\"net_settings\": {}}").unwrap();
        assert!(
            wait_pump_until(&mut state, |s| !s.log.is_empty()),
            "expected rules.reload reply in log"
        );
        assert!(
            !state.log.iter().any(|l| l.contains("unknown command")),
            "rules reload must use registered id: {:?}",
            state.log
        );

        // 2. Unsaved in-memory edit + external change offers reload with discard warning.
        let r = ticad_dsl::exec_line(&mut &state.handle, "outline 0,0 10,10").unwrap();
        assert!(!r.reply.is_error, "outline failed: {}", r.reply.text);
        std::thread::sleep(Duration::from_millis(30));
        let disk_text = std::fs::read_to_string(&pcb).unwrap();
        std::fs::write(&pcb, format!("{disk_text}\n")).unwrap();
        assert!(
            wait_pump_until(&mut state, |s| !s.messages.is_empty()),
            "expected reload offer message bar"
        );
        assert_eq!(state.messages.len(), 1);
        assert!(state.messages.messages()[0].text.to_lowercase().contains("unsaved"));
        state.messages.clear();

        // 3. Own save does not trigger offer.
        let r = state.handle.invoke_wait("board.save", ticad_engine::command::Params::default());
        assert!(!r.is_error, "save failed: {}", r.text);
        std::thread::sleep(Duration::from_millis(400));
        state.poll_changes();
        assert!(state.messages.is_empty(), "own save must not trigger offer: {:?}", state.messages.messages());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_next_poll_is_none_because_service_thread_wakes_ui() {
        let r_idle = Remote::watch(None, Arc::new(|| {}));
        assert!(r_idle.next_poll().is_none(), "service-thread watcher must not poll on UI thread");
    }
}
