//! Background journal writer service thread and board replay (REQ_UI_180, ARCH_IO_006).
//!
//! Receives [`ChangeSet`]s from the commit thread over an `mpsc` channel, encodes their
//! operations with [`ticad_core::ops_codec`], appends to [`Journal`], and fsyncs on a
//! group-commit window (target 250 ms, <= 1 s). Neither the UI thread nor the commit thread ever
//! writes to or waits on the journal file.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ticad_core::{ops, ops_codec, ChangeSet};
use ticad_model::Board;
use ticad_project::{
    board_hash, Journal, JournalError, JournalFs, RealJournalFs, RecordPayload,
};

/// Default group-commit batch window in milliseconds (target 250 ms, well under 1 s).
pub const DEFAULT_BATCH_WINDOW_MS: u64 = 250;

enum CtrlMsg {
    ToolState {
        tool: String,
        steps: Vec<u8>,
    },
    Tick(Option<Sender<()>>),
    Flush(Sender<()>),
    Compact {
        board_hash: [u8; 32],
        rev: u64,
        ack: Sender<Result<(), String>>,
    },
    CleanClose(Sender<Result<(), String>>),
}

/// Handle to the background `ticad-journal` service thread.
pub struct JournalWriter {
    ctrl_tx: Sender<CtrlMsg>,
    size_bytes: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl JournalWriter {
    /// Start the journal writer service thread for `board_path` using the real filesystem and
    /// system clock, with the default 250 ms group-commit window.
    pub fn start(
        board_path: PathBuf,
        initial_hash: [u8; 32],
        start_rev: u64,
        change_rx: Receiver<Arc<ChangeSet>>,
    ) -> Result<Self, JournalError> {
        Self::start_with(
            board_path,
            initial_hash,
            start_rev,
            change_rx,
            Arc::new(RealJournalFs),
            Arc::new(system_clock_ms),
            DEFAULT_BATCH_WINDOW_MS,
        )
    }

    /// Start the journal writer service thread with an injected [`JournalFs`], clock, and batch
    /// window (for deterministic testing without sleeping).
    pub fn start_with(
        board_path: PathBuf,
        initial_hash: [u8; 32],
        start_rev: u64,
        change_rx: Receiver<Arc<ChangeSet>>,
        fs: Arc<dyn JournalFs>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        batch_window_ms: u64,
    ) -> Result<Self, JournalError> {
        let (ctrl_tx, ctrl_rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::channel::<Result<u64, JournalError>>();
        let size_bytes = Arc::new(AtomicU64::new(0));
        let size_shared = size_bytes.clone();

        let thread = thread::Builder::new()
            .name("ticad-journal".into())
            .spawn(move || {
                let mut journal =
                    match Journal::open_for_append_with_fs(&board_path, initial_hash, start_rev, fs.clone())
                    {
                        Ok(j) => {
                            let sz = j.size_bytes();
                            size_shared.store(sz, Ordering::Relaxed);
                            let _ = init_tx.send(Ok(sz));
                            j
                        }
                        Err(e) => {
                            let _ = init_tx.send(Err(e));
                            return;
                        }
                    };

                run_writer_loop(
                    &mut journal,
                    &board_path,
                    fs.as_ref(),
                    &change_rx,
                    &ctrl_rx,
                    clock.as_ref(),
                    batch_window_ms,
                    &size_shared,
                );
            })
            .expect("start ticad-journal thread");

        match init_rx.recv() {
            Ok(Ok(sz)) => {
                size_bytes.store(sz, Ordering::Relaxed);
                Ok(Self {
                    ctrl_tx,
                    size_bytes,
                    thread: Some(thread),
                })
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(JournalError::CorruptHeader(
                    "journal writer thread exited during startup".into(),
                ))
            }
        }
    }

    /// Record an in-progress tool state (T2.581). Non-blocking.
    pub fn send_tool_state(&self, tool: String, steps: Vec<u8>) {
        let _ = self.ctrl_tx.send(CtrlMsg::ToolState { tool, steps });
    }

    /// Advance the writer's group-commit check against the current clock and wait until
    /// queued commits up to this point have been processed.
    pub fn tick(&self) {
        let (tx, rx) = mpsc::channel();
        if self.ctrl_tx.send(CtrlMsg::Tick(Some(tx))).is_ok() {
            let _ = rx.recv();
        }
    }

    /// Drain all queued commits and fsync them to disk.
    pub fn flush(&self) {
        let (tx, rx) = mpsc::channel();
        if self.ctrl_tx.send(CtrlMsg::Flush(tx)).is_ok() {
            let _ = rx.recv();
        }
    }

    /// Compact the journal to a fresh header matching `new_board_hash` and `new_rev`.
    pub fn compact(&self, new_board_hash: [u8; 32], new_rev: u64) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.ctrl_tx
            .send(CtrlMsg::Compact {
                board_hash: new_board_hash,
                rev: new_rev,
                ack: tx,
            })
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Remove the journal file on a clean close with nothing unsaved, and stop the thread.
    pub fn clean_close(mut self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let res = if self.ctrl_tx.send(CtrlMsg::CleanClose(tx)).is_ok() {
            rx.recv().map_err(|e| e.to_string())?
        } else {
            Ok(())
        };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        res
    }

    /// Current journal file size in bytes (for status bar details).
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes.load(Ordering::Relaxed)
    }
}

impl Drop for JournalWriter {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            let (tx, rx) = mpsc::channel();
            if self.ctrl_tx.send(CtrlMsg::Flush(tx)).is_ok() {
                let _ = rx.recv();
            }
            drop(self.ctrl_tx.clone());
            // Wait only if the channel actually disconnects; drop ctrl_tx by replacing?
            // Wait: self.ctrl_tx is still held until after Drop! So send CleanClose? No, flush
            // already synced; detach or let thread exit when ctrl_tx drops if we don't join,
            // or use Option<Sender> if we want clean join.
            let _ = t;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_writer_loop(
    journal: &mut Journal,
    board_path: &Path,
    fs: &dyn JournalFs,
    change_rx: &Receiver<Arc<ChangeSet>>,
    ctrl_rx: &Receiver<CtrlMsg>,
    clock: &dyn Fn() -> u64,
    batch_window_ms: u64,
    size_shared: &AtomicU64,
) {
    let mut pending_since: Option<u64> = None;
    let poll_slice = Duration::from_millis(2);

    loop {
        // 1. Drain any pending ChangeSets first.
        let mut disconnected = false;
        loop {
            match change_rx.try_recv() {
                Ok(cs) => {
                    append_changeset(journal, &cs, clock(), &mut pending_since, size_shared);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }

        // 2. Process control messages.
        while let Ok(msg) = ctrl_rx.try_recv() {
            match msg {
                CtrlMsg::ToolState { tool, steps } => {
                    let now = clock();
                    let rec = RecordPayload::ToolState {
                        timestamp_ms: now,
                        tool,
                        steps,
                    };
                    if journal.append_record(&rec).is_ok() {
                        size_shared.store(journal.size_bytes(), Ordering::Relaxed);
                        if pending_since.is_none() {
                            pending_since = Some(now);
                        }
                    }
                }
                CtrlMsg::Tick(ack) => {
                    while let Ok(cs) = change_rx.try_recv() {
                        append_changeset(journal, &cs, clock(), &mut pending_since, size_shared);
                    }
                    if let Some(t0) = pending_since {
                        let now = clock();
                        if now.saturating_sub(t0) >= batch_window_ms {
                            let _ = journal.flush_and_sync();
                            pending_since = None;
                        }
                    }
                    if let Some(tx) = ack {
                        let _ = tx.send(());
                    }
                }
                CtrlMsg::Flush(ack) => {
                    while let Ok(cs) = change_rx.try_recv() {
                        append_changeset(journal, &cs, clock(), &mut pending_since, size_shared);
                    }
                    if pending_since.is_some() {
                        let _ = journal.flush_and_sync();
                        pending_since = None;
                    }
                    let _ = ack.send(());
                }
                CtrlMsg::Compact {
                    board_hash,
                    rev,
                    ack,
                } => {
                    while let Ok(cs) = change_rx.try_recv() {
                        let _ = cs; // Already saved in the board file.
                    }
                    pending_since = None;
                    let res = journal
                        .compact(board_hash, rev)
                        .map_err(|e| e.to_string());
                    size_shared.store(journal.size_bytes(), Ordering::Relaxed);
                    let _ = ack.send(res);
                }
                CtrlMsg::CleanClose(ack) => {
                    let res = Journal::remove_with_fs(board_path, fs).map_err(|e| e.to_string());
                    size_shared.store(0, Ordering::Relaxed);
                    let _ = ack.send(res);
                    return;
                }
            }
        }

        // 3. Group-commit fsync when the batch window has elapsed.
        if let Some(t0) = pending_since {
            let now = clock();
            if now.saturating_sub(t0) >= batch_window_ms {
                let _ = journal.flush_and_sync();
                pending_since = None;
            }
        }

        if disconnected {
            if pending_since.is_some() {
                let _ = journal.flush_and_sync();
            }
            return;
        }

        // 4. Wait briefly for the next ChangeSet.
        match change_rx.recv_timeout(poll_slice) {
            Ok(cs) => {
                append_changeset(journal, &cs, clock(), &mut pending_since, size_shared);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if pending_since.is_some() {
                    let _ = journal.flush_and_sync();
                }
                return;
            }
        }
    }
}

fn append_changeset(
    journal: &mut Journal,
    cs: &ChangeSet,
    now: u64,
    pending_since: &mut Option<u64>,
    size_shared: &AtomicU64,
) {
    if cs.ops.is_empty() {
        return;
    }
    let Ok(encoded) = ops_codec::encode_ops(&cs.ops) else {
        return;
    };
    let rec = RecordPayload::Commit {
        rev: cs.rev,
        timestamp_ms: now,
        author: cs.author,
        title: cs.title.clone(),
        ops: encoded,
    };
    if journal.append_record(&rec).is_ok() {
        size_shared.store(journal.size_bytes(), Ordering::Relaxed);
        if pending_since.is_none() {
            *pending_since = Some(now);
        }
    }
}

/// Result of replaying a recovery journal onto a saved board.
#[derive(Clone, Debug)]
pub struct ReplayResult {
    pub board: Board,
    pub commits_replayed: usize,
    pub last_tool_state: Option<(String, Vec<u8>)>,
}

#[derive(Debug)]
pub enum JournalReplayError {
    Journal(JournalError),
    Codec(ops_codec::CodecError),
    Op(ops::OpError),
}

impl fmt::Display for JournalReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalReplayError::Journal(e) => e.fmt(f),
            JournalReplayError::Codec(e) => e.fmt(f),
            JournalReplayError::Op(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for JournalReplayError {}

/// Replay all valid commits from the journal beside `board_path` onto `saved_board`, stopping
/// cleanly at any torn or corrupt trailing record.
pub fn replay_journal_on_board(
    board_path: &Path,
    saved_board_bytes: &[u8],
    mut saved_board: Board,
) -> Result<Option<ReplayResult>, JournalReplayError> {
    let expected_hash = board_hash(saved_board_bytes);
    let Some((_, records)) =
        Journal::read_records(board_path, expected_hash).map_err(JournalReplayError::Journal)?
    else {
        return Ok(None);
    };

    let mut commits_replayed = 0usize;
    let mut last_tool_state = None;
    for rec in records {
        match rec {
            RecordPayload::Commit { ops, .. } => {
                let decoded = ops_codec::decode_ops(&ops).map_err(JournalReplayError::Codec)?;
                for op in decoded {
                    ops::apply(&mut saved_board, op).map_err(JournalReplayError::Op)?;
                }
                ticad_model::annot::dimension::refresh_all(&mut saved_board);
                ticad_model::annot::leader::refresh_all(&mut saved_board);
                ticad_model::annot::table_gen::refresh_all(&mut saved_board);
                commits_replayed += 1;
            }
            RecordPayload::ToolState { tool, steps, .. } => {
                last_tool_state = Some((tool, steps));
            }
        }
    }

    Ok(Some(ReplayResult {
        board: saved_board,
        commits_replayed,
        last_tool_state,
    }))
}

fn system_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
