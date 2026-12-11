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
use std::sync::{Arc, Mutex};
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
    Wake,
    ToolState {
        tool: String,
        steps: Vec<u8>,
    },
    ToolStateDeferred(Box<dyn FnOnce() -> (String, Vec<u8>) + Send>),
    Tick(Option<Sender<()>>),
    Flush(Sender<()>),
    Compact {
        board_hash: [u8; 32],
        rev: u64,
        ack: Sender<Result<(), String>>,
    },
    CleanClose(Sender<Result<(), String>>),
    Shutdown(Sender<()>),
}

/// Lock-free, non-blocking handle for sending in-progress tool state to the journal writer
/// thread (T2.581, UIG-107). Encoding happens on the background writer thread.
#[derive(Clone)]
pub struct ToolStateSender {
    writer_id: u64,
    tx: Sender<CtrlMsg>,
}

static NEXT_WRITER_ID: AtomicU64 = AtomicU64::new(1);

impl ToolStateSender {
    /// Send a pre-encoded `(tool, steps)` record.
    pub fn send_encoded(&self, tool: String, steps: Vec<u8>) {
        let _ = self.tx.send(CtrlMsg::ToolState { tool, steps });
    }

    /// Send a closure that encodes the tool state on the background journal writer thread.
    pub fn send_deferred<F>(&self, encode: F)
    where
        F: FnOnce() -> (String, Vec<u8>) + Send + 'static,
    {
        let _ = self.tx.send(CtrlMsg::ToolStateDeferred(Box::new(encode)));
    }

    /// Write an empty tool-state record (e.g. on tool commit or cancel).
    pub fn clear(&self) {
        let _ = self.tx.send(CtrlMsg::ToolState {
            tool: String::new(),
            steps: Vec::new(),
        });
    }

    /// Returns `true` if both senders target the same journal writer instance.
    pub fn same_channel(&self, other: &Self) -> bool {
        self.writer_id == other.writer_id
    }
}

/// Handle to the background `ticad-journal` service thread.
pub struct JournalWriter {
    writer_id: u64,
    ctrl_tx: Option<Sender<CtrlMsg>>,
    size_bytes: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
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

    /// Start the journal writer service thread, subscribing to `session` with an automatic
    /// wakeup callback so the writer blocks with zero polling while idle.
    pub fn start_with_session(
        board_path: PathBuf,
        initial_hash: [u8; 32],
        start_rev: u64,
        session: &mut ticad_core::Session,
        fs: Arc<dyn JournalFs>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        batch_window_ms: u64,
    ) -> Result<Self, JournalError> {
        let (ctrl_tx, ctrl_rx) = mpsc::channel();
        let wake_tx = ctrl_tx.clone();
        let change_rx = session.subscribe_wake(Arc::new(move || {
            let _ = wake_tx.send(CtrlMsg::Wake);
        }));
        Self::start_inner(
            board_path,
            initial_hash,
            start_rev,
            None,
            change_rx,
            ctrl_tx,
            ctrl_rx,
            fs,
            clock,
            batch_window_ms,
        )
    }

    /// Start the journal writer service thread after a journal recovery, opening the existing
    /// journal for append (truncating any torn tail beyond `valid_end_offset`).
    #[allow(clippy::too_many_arguments)]
    pub fn start_recovered_with_session(
        board_path: PathBuf,
        initial_hash: [u8; 32],
        start_rev: u64,
        valid_end_offset: usize,
        session: &mut ticad_core::Session,
        fs: Arc<dyn JournalFs>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        batch_window_ms: u64,
    ) -> Result<Self, JournalError> {
        let (ctrl_tx, ctrl_rx) = mpsc::channel();
        let wake_tx = ctrl_tx.clone();
        let change_rx = session.subscribe_wake(Arc::new(move || {
            let _ = wake_tx.send(CtrlMsg::Wake);
        }));
        Self::start_inner(
            board_path,
            initial_hash,
            start_rev,
            Some(valid_end_offset),
            change_rx,
            ctrl_tx,
            ctrl_rx,
            fs,
            clock,
            batch_window_ms,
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
        Self::start_inner(
            board_path,
            initial_hash,
            start_rev,
            None,
            change_rx,
            ctrl_tx,
            ctrl_rx,
            fs,
            clock,
            batch_window_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn start_inner(
        board_path: PathBuf,
        initial_hash: [u8; 32],
        start_rev: u64,
        recovered_valid_end: Option<usize>,
        change_rx: Receiver<Arc<ChangeSet>>,
        ctrl_tx: Sender<CtrlMsg>,
        ctrl_rx: Receiver<CtrlMsg>,
        fs: Arc<dyn JournalFs>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        batch_window_ms: u64,
    ) -> Result<Self, JournalError> {
        let (init_tx, init_rx) = mpsc::channel::<Result<(), JournalError>>();
        let size_bytes = Arc::new(AtomicU64::new(0));
        let size_shared = size_bytes.clone();
        let error = Arc::new(Mutex::new(None));
        let error_shared = error.clone();

        let thread = thread::Builder::new()
            .name("ticad-journal".into())
            .spawn(move || {
                let initial_journal = if let Some(valid_end) = recovered_valid_end {
                    match Journal::open_recovered_for_append_with_fs(
                        &board_path,
                        initial_hash,
                        start_rev,
                        valid_end,
                        fs.clone(),
                    ) {
                        Ok(j) => {
                            size_shared.store(j.size_bytes(), Ordering::Relaxed);
                            Some(j)
                        }
                        Err(e) => {
                            let _ = init_tx.send(Err(e));
                            return;
                        }
                    }
                } else {
                    if let Err(e) =
                        Journal::check_existing_with_fs(&board_path, initial_hash, fs.as_ref())
                    {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                    None
                };
                let _ = init_tx.send(Ok(()));

                run_writer_loop(
                    &board_path,
                    initial_hash,
                    start_rev,
                    initial_journal,
                    &fs,
                    &change_rx,
                    &ctrl_rx,
                    clock.as_ref(),
                    batch_window_ms,
                    &size_shared,
                    &error_shared,
                );
            })
            .expect("start ticad-journal thread");

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                writer_id: NEXT_WRITER_ID.fetch_add(1, Ordering::Relaxed),
                ctrl_tx: Some(ctrl_tx),
                size_bytes,
                error,
                thread: Some(thread),
            }),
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
        if let Some(tx) = &self.ctrl_tx {
            let _ = tx.send(CtrlMsg::ToolState { tool, steps });
        }
    }

    /// Record an in-progress tool state using a closure that encodes on the writer thread (T2.581, UIG-107).
    pub fn send_tool_state_deferred<F>(&self, encode: F)
    where
        F: FnOnce() -> (String, Vec<u8>) + Send + 'static,
    {
        if let Some(tx) = &self.ctrl_tx {
            let _ = tx.send(CtrlMsg::ToolStateDeferred(Box::new(encode)));
        }
    }

    /// Write an empty tool-state record to clear any prior in-progress tool state (T2.581).
    pub fn clear_tool_state(&self) {
        self.send_tool_state(String::new(), Vec::new());
    }

    /// Obtain a cloneable non-blocking sender for in-progress tool state (T2.581).
    pub fn tool_state_sender(&self) -> Option<ToolStateSender> {
        self.ctrl_tx.as_ref().map(|tx| ToolStateSender {
            writer_id: self.writer_id,
            tx: tx.clone(),
        })
    }

    /// Advance the writer's group-commit check against the current clock and wait until
    /// queued commits up to this point have been processed.
    pub fn tick(&self) {
        if let Some(ctrl) = &self.ctrl_tx {
            let (tx, rx) = mpsc::channel();
            if ctrl.send(CtrlMsg::Tick(Some(tx))).is_ok() {
                let _ = rx.recv();
            }
        }
    }

    /// Drain all queued commits and fsync them to disk.
    pub fn flush(&self) {
        if let Some(ctrl) = &self.ctrl_tx {
            let (tx, rx) = mpsc::channel();
            if ctrl.send(CtrlMsg::Flush(tx)).is_ok() {
                let _ = rx.recv();
            }
        }
    }

    /// Compact the journal to a fresh header matching `new_board_hash` and `new_rev`.
    pub fn compact(&self, new_board_hash: [u8; 32], new_rev: u64) -> Result<(), String> {
        let ctrl = self
            .ctrl_tx
            .as_ref()
            .ok_or_else(|| "journal writer stopped".to_owned())?;
        let (tx, rx) = mpsc::channel();
        ctrl.send(CtrlMsg::Compact {
            board_hash: new_board_hash,
            rev: new_rev,
            ack: tx,
        })
        .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }

    /// Remove the journal file on a clean close with nothing unsaved, and stop the thread.
    pub fn clean_close(mut self) -> Result<(), String> {
        let res = if let Some(ctrl) = self.ctrl_tx.take() {
            let (tx, rx) = mpsc::channel();
            if ctrl.send(CtrlMsg::CleanClose(tx)).is_ok() {
                rx.recv().map_err(|e| e.to_string())?
            } else {
                Ok(())
            }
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

    /// Shared atomic journal size in bytes so lock-free readers can observe updates without
    /// querying the commit thread.
    pub fn size_bytes_atomic(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.size_bytes)
    }

    /// Take any pending journal create/write error recorded by the background writer thread.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok()?.take()
    }

    /// Inspect any pending journal create/write error recorded by the background writer thread.
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }
}

impl Drop for JournalWriter {
    fn drop(&mut self) {
        if let Some(ctrl) = self.ctrl_tx.take() {
            let (tx, rx) = mpsc::channel();
            if ctrl.send(CtrlMsg::Shutdown(tx)).is_ok() {
                let _ = rx.recv();
            }
            drop(ctrl);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct WriterState<'a> {
    board_path: &'a Path,
    fs: &'a Arc<dyn JournalFs>,
    journal: Option<Journal>,
    failed: bool,
    pending_since: Option<u64>,
    last_tool_state: Option<(String, Vec<u8>)>,
    size_shared: &'a AtomicU64,
    error_shared: &'a Mutex<Option<String>>,
}

impl<'a> WriterState<'a> {
    fn record_failure(&mut self, err: &JournalError) {
        self.failed = true;
        self.journal = None;
        self.pending_since = None;
        self.size_shared.store(0, Ordering::Relaxed);
        if let Ok(mut slot) = self.error_shared.lock()
            && slot.is_none()
        {
            *slot = Some(err.to_string());
        }
    }

    fn ensure_journal(&mut self, board_hash: [u8; 32], start_rev: u64, seed_now: Option<u64>) -> bool {
        if self.failed {
            return false;
        }
        if self.journal.is_some() {
            return true;
        }
        let created = match Journal::create_with_fs(
            self.board_path,
            board_hash,
            start_rev,
            self.fs.clone(),
        ) {
            Ok(j) => {
                self.journal = Some(j);
                true
            }
            Err(JournalError::Io(_, ref io_err))
                if io_err.kind() == std::io::ErrorKind::AlreadyExists =>
            {
                match Journal::check_existing_with_fs(
                    self.board_path,
                    board_hash,
                    self.fs.as_ref(),
                ) {
                    Ok(()) => match Journal::create_with_fs(
                        self.board_path,
                        board_hash,
                        start_rev,
                        self.fs.clone(),
                    ) {
                        Ok(j) => {
                            self.journal = Some(j);
                            true
                        }
                        Err(e) => {
                            self.record_failure(&e);
                            false
                        }
                    },
                    Err(e) => {
                        self.record_failure(&e);
                        false
                    }
                }
            }
            Err(e) => {
                self.record_failure(&e);
                false
            }
        };
        if created
            && let Some(now) = seed_now
            && let (Some((tool, steps)), Some(j)) = (&self.last_tool_state, self.journal.as_mut())
        {
            let rec = RecordPayload::ToolState {
                timestamp_ms: now,
                tool: tool.clone(),
                steps: steps.clone(),
            };
            match j.append_record(&rec) {
                Ok(()) => {
                    self.size_shared.store(j.size_bytes(), Ordering::Relaxed);
                    if self.pending_since.is_none() {
                        self.pending_since = Some(now);
                    }
                }
                Err(e) => {
                    self.record_failure(&e);
                    return false;
                }
            }
        }
        created
    }

    fn append_record(
        &mut self,
        board_hash: [u8; 32],
        start_rev: u64,
        rec: &RecordPayload,
        now: u64,
    ) {
        let seed_now = if matches!(rec, RecordPayload::ToolState { .. }) {
            None
        } else {
            Some(now)
        };
        if !self.ensure_journal(board_hash, start_rev, seed_now) {
            return;
        }
        if let Some(j) = self.journal.as_mut() {
            match j.append_record(rec) {
                Ok(()) => {
                    self.size_shared.store(j.size_bytes(), Ordering::Relaxed);
                    if self.pending_since.is_none() {
                        self.pending_since = Some(now);
                    }
                }
                Err(e) => self.record_failure(&e),
            }
        }
    }

    fn flush_if_due(&mut self, now: u64, batch_window_ms: u64) {
        if let Some(t0) = self.pending_since
            && now.saturating_sub(t0) >= batch_window_ms
        {
            if let Some(j) = self.journal.as_mut() {
                let _ = j.flush_and_sync();
            }
            self.pending_since = None;
        }
    }

    fn flush_pending(&mut self) {
        if self.pending_since.is_some() {
            if let Some(j) = self.journal.as_mut() {
                let _ = j.flush_and_sync();
            }
            self.pending_since = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_writer_loop(
    board_path: &Path,
    mut current_hash: [u8; 32],
    mut current_rev: u64,
    initial_journal: Option<Journal>,
    fs: &Arc<dyn JournalFs>,
    change_rx: &Receiver<Arc<ChangeSet>>,
    ctrl_rx: &Receiver<CtrlMsg>,
    clock: &dyn Fn() -> u64,
    batch_window_ms: u64,
    size_shared: &AtomicU64,
    error_shared: &Mutex<Option<String>>,
) {
    let mut state = WriterState {
        board_path,
        fs,
        journal: initial_journal,
        failed: false,
        pending_since: None,
        last_tool_state: None,
        size_shared,
        error_shared,
    };

    let drain_changes = |state: &mut WriterState<'_>,
                         hash: [u8; 32],
                         rev: u64,
                         disconnected: &mut bool| {
        loop {
            match change_rx.try_recv() {
                Ok(cs) => append_changeset(state, hash, rev, &cs, clock()),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    *disconnected = true;
                    break;
                }
            }
        }
    };

    let handle_ctrl = |msg: CtrlMsg,
                       state: &mut WriterState<'_>,
                       current_hash: &mut [u8; 32],
                       current_rev: &mut u64,
                       disconnected: &mut bool|
     -> bool {
        match msg {
            CtrlMsg::Wake => {}
            CtrlMsg::ToolState { tool, steps } => {
                if tool.is_empty() && steps.is_empty() {
                    state.last_tool_state = None;
                } else {
                    state.last_tool_state = Some((tool.clone(), steps.clone()));
                }
                let now = clock();
                let rec = RecordPayload::ToolState {
                    timestamp_ms: now,
                    tool,
                    steps,
                };
                state.append_record(*current_hash, *current_rev, &rec, now);
            }
            CtrlMsg::ToolStateDeferred(encode) => {
                let (tool, steps) = encode();
                if tool.is_empty() && steps.is_empty() {
                    state.last_tool_state = None;
                } else {
                    state.last_tool_state = Some((tool.clone(), steps.clone()));
                }
                let now = clock();
                let rec = RecordPayload::ToolState {
                    timestamp_ms: now,
                    tool,
                    steps,
                };
                state.append_record(*current_hash, *current_rev, &rec, now);
            }
            CtrlMsg::Tick(ack) => {
                drain_changes(state, *current_hash, *current_rev, disconnected);
                state.flush_if_due(clock(), batch_window_ms);
                if let Some(tx) = ack {
                    let _ = tx.send(());
                }
            }
            CtrlMsg::Flush(ack) => {
                drain_changes(state, *current_hash, *current_rev, disconnected);
                state.flush_pending();
                let _ = ack.send(());
            }
            CtrlMsg::Compact {
                board_hash,
                rev,
                ack,
            } => {
                while change_rx.try_recv().is_ok() {}
                state.pending_since = None;
                *current_hash = board_hash;
                *current_rev = rev;
                state.journal = None;
                let res = if state.failed {
                    Ok(())
                } else {
                    Journal::remove_with_fs(state.board_path, state.fs.as_ref())
                        .map_err(|e| e.to_string())
                };
                state.size_shared.store(0, Ordering::Relaxed);
                if res.is_ok()
                    && let Some((tool, steps)) = state.last_tool_state.clone()
                {
                    let now = clock();
                    let rec = RecordPayload::ToolState {
                        timestamp_ms: now,
                        tool,
                        steps,
                    };
                    state.append_record(*current_hash, *current_rev, &rec, now);
                }
                let _ = ack.send(res);
            }
            CtrlMsg::CleanClose(ack) => {
                state.journal = None;
                let res = if state.failed {
                    Ok(())
                } else {
                    Journal::remove_with_fs(state.board_path, state.fs.as_ref())
                        .map_err(|e| e.to_string())
                };
                state.size_shared.store(0, Ordering::Relaxed);
                if res.is_ok()
                    && let Some((tool, steps)) = state.last_tool_state.clone()
                {
                    let now = clock();
                    let rec = RecordPayload::ToolState {
                        timestamp_ms: now,
                        tool,
                        steps,
                    };
                    state.append_record(*current_hash, *current_rev, &rec, now);
                }
                let _ = ack.send(res);
                return true;
            }
            CtrlMsg::Shutdown(ack) => {
                drain_changes(state, *current_hash, *current_rev, disconnected);
                state.flush_pending();
                let _ = ack.send(());
                return true;
            }
        }
        false
    };

    loop {
        let mut disconnected = false;
        drain_changes(&mut state, current_hash, current_rev, &mut disconnected);

        while let Ok(msg) = ctrl_rx.try_recv() {
            if handle_ctrl(
                msg,
                &mut state,
                &mut current_hash,
                &mut current_rev,
                &mut disconnected,
            ) {
                return;
            }
        }

        state.flush_if_due(clock(), batch_window_ms);

        if disconnected {
            state.flush_pending();
            return;
        }

        match state.pending_since {
            None => match ctrl_rx.recv() {
                Ok(msg) => {
                    if handle_ctrl(
                        msg,
                        &mut state,
                        &mut current_hash,
                        &mut current_rev,
                        &mut disconnected,
                    ) {
                        return;
                    }
                }
                Err(_) => {
                    drain_changes(&mut state, current_hash, current_rev, &mut disconnected);
                    state.flush_pending();
                    return;
                }
            },
            Some(t0) => {
                let remaining = batch_window_ms.saturating_sub(clock().saturating_sub(t0));
                match ctrl_rx.recv_timeout(Duration::from_millis(remaining)) {
                    Ok(msg) => {
                        if handle_ctrl(
                            msg,
                            &mut state,
                            &mut current_hash,
                            &mut current_rev,
                            &mut disconnected,
                        ) {
                            return;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        drain_changes(&mut state, current_hash, current_rev, &mut disconnected);
                        state.flush_pending();
                        return;
                    }
                }
            }
        }
    }
}

fn append_changeset(
    state: &mut WriterState<'_>,
    board_hash: [u8; 32],
    start_rev: u64,
    cs: &ChangeSet,
    now: u64,
) {
    let rec = if let Some(ref board_kicad) = cs.whole_board_kicad {
        RecordPayload::WholeBoard {
            rev: cs.rev,
            timestamp_ms: now,
            board_kicad: board_kicad.clone(),
        }
    } else if !cs.ops.is_empty() || !cs.added_nets.is_empty() || cs.removed_nets > 0 {
        let Ok(encoded) = ops_codec::encode_commit(&cs.ops, &cs.added_nets, cs.removed_nets)
        else {
            return;
        };
        RecordPayload::Commit {
            rev: cs.rev,
            timestamp_ms: now,
            author: cs.author,
            title: cs.title.clone(),
            ops: encoded,
        }
    } else {
        return;
    };
    state.append_record(board_hash, start_rev, &rec, now);
}

/// Result of replaying a recovery journal onto a saved board.
#[derive(Clone, Debug)]
pub struct ReplayResult {
    pub board: Board,
    pub commits_replayed: usize,
    pub last_tool_state: Option<(String, Vec<u8>)>,
}

/// Result of replaying a recovery journal onto an open [`ticad_core::Session`], preserving
/// undo history (REQ_UI_181).
#[derive(Clone, Debug)]
pub struct SessionReplayResult {
    pub commits_replayed: usize,
    pub last_timestamp_ms: Option<u64>,
    pub last_tool_state: Option<(String, Vec<u8>)>,
    pub valid_end_offset: usize,
}

#[derive(Debug)]
pub enum JournalReplayError {
    Journal(JournalError),
    Codec(ops_codec::CodecError),
    Op(ops::OpError),
    Session(ticad_core::SessionError),
}

impl fmt::Display for JournalReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalReplayError::Journal(e) => e.fmt(f),
            JournalReplayError::Codec(e) => e.fmt(f),
            JournalReplayError::Op(e) => e.fmt(f),
            JournalReplayError::Session(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for JournalReplayError {}

/// Replay all valid commits from the journal beside `board_path` onto `session`, preserving
/// undo history and reporting progress `(done, total)`.
pub fn replay_journal_on_session(
    board_path: &Path,
    saved_board_bytes: &[u8],
    session: &mut ticad_core::Session,
    fs: &dyn JournalFs,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<Option<SessionReplayResult>, JournalReplayError> {
    let expected_hash = board_hash(saved_board_bytes);
    let Some((header, records, valid_end_offset)) =
        Journal::read_records_with_fs_and_end(board_path, expected_hash, fs)
            .map_err(JournalReplayError::Journal)?
    else {
        return Ok(None);
    };

    let mut expected_rev = header.start_rev.checked_add(1).ok_or_else(|| {
        JournalReplayError::Journal(JournalError::Replay("journal start_rev overflow".into()))
    })?;
    for rec in &records {
        let rev = match rec {
            RecordPayload::Commit { rev, .. } | RecordPayload::WholeBoard { rev, .. } => *rev,
            RecordPayload::ToolState { .. } => continue,
        };
        if rev != expected_rev {
            return Err(JournalReplayError::Journal(JournalError::Replay(format!(
                "non-consecutive journal revision: expected {expected_rev}, got {rev}"
            ))));
        }
        expected_rev = expected_rev.checked_add(1).ok_or_else(|| {
            JournalReplayError::Journal(JournalError::Replay(
                "journal revision overflow".into(),
            ))
        })?;
    }

    let total = records.len();
    on_progress(0, total);
    let mut commits_replayed = 0usize;
    let mut last_timestamp_ms = None;
    let mut last_tool_state = None;

    for (idx, rec) in records.into_iter().enumerate() {
        match rec {
            RecordPayload::Commit {
                timestamp_ms,
                author,
                title,
                ops,
                ..
            } => {
                let decoded = ops_codec::decode_commit(&ops).map_err(JournalReplayError::Codec)?;
                session
                    .replay_journal_commit(
                        &title,
                        author,
                        &decoded.added_nets,
                        decoded.ops,
                        decoded.removed_nets,
                    )
                    .map_err(JournalReplayError::Session)?;
                commits_replayed += 1;
                last_timestamp_ms = Some(timestamp_ms);
            }
            RecordPayload::WholeBoard {
                timestamp_ms,
                board_kicad,
                ..
            } => {
                let tree = ticad_sexpr::parse(&board_kicad).map_err(|e| {
                    JournalReplayError::Journal(JournalError::Replay(e.to_string()))
                })?;
                let board = ticad_model::read::board_from_tree(&tree, Some(board_path)).map_err(
                    |e| JournalReplayError::Journal(JournalError::Replay(e.to_string())),
                )?;
                session.replace_board_undoable("Recovered board", board);
                commits_replayed += 1;
                last_timestamp_ms = Some(timestamp_ms);
            }
            RecordPayload::ToolState {
                timestamp_ms,
                tool,
                steps,
            } => {
                if tool.is_empty() && steps.is_empty() {
                    last_tool_state = None;
                } else {
                    last_tool_state = Some((tool, steps));
                }
                last_timestamp_ms = Some(timestamp_ms);
            }
        }
        on_progress(idx + 1, total);
    }

    Ok(Some(SessionReplayResult {
        commits_replayed,
        last_timestamp_ms,
        last_tool_state,
        valid_end_offset,
    }))
}

/// Replay all valid commits from the journal beside `board_path` onto `saved_board`, stopping
/// cleanly at any torn or corrupt trailing record.
pub fn replay_journal_on_board(
    board_path: &Path,
    saved_board_bytes: &[u8],
    mut saved_board: Board,
) -> Result<Option<ReplayResult>, JournalReplayError> {
    let expected_hash = board_hash(saved_board_bytes);
    let Some((header, records)) =
        Journal::read_records(board_path, expected_hash).map_err(JournalReplayError::Journal)?
    else {
        return Ok(None);
    };

    let mut expected_rev = header.start_rev.checked_add(1).ok_or_else(|| {
        JournalReplayError::Journal(JournalError::Replay("journal start_rev overflow".into()))
    })?;
    for rec in &records {
        let rev = match rec {
            RecordPayload::Commit { rev, .. } | RecordPayload::WholeBoard { rev, .. } => *rev,
            RecordPayload::ToolState { .. } => continue,
        };
        if rev != expected_rev {
            return Err(JournalReplayError::Journal(JournalError::Replay(format!(
                "non-consecutive journal revision: expected {expected_rev}, got {rev}"
            ))));
        }
        expected_rev = expected_rev.checked_add(1).ok_or_else(|| {
            JournalReplayError::Journal(JournalError::Replay(
                "journal revision overflow".into(),
            ))
        })?;
    }

    let mut commits_replayed = 0usize;
    let mut last_tool_state = None;
    for rec in records {
        match rec {
            RecordPayload::Commit { ops, .. } => {
                let decoded = ops_codec::decode_commit(&ops).map_err(JournalReplayError::Codec)?;
                for name in &decoded.added_nets {
                    saved_board.intern_net(name);
                }
                for op in decoded.ops {
                    ops::apply(&mut saved_board, op).map_err(JournalReplayError::Op)?;
                }
                if decoded.removed_nets > 0 {
                    saved_board
                        .truncate_nets(saved_board.nets.len().saturating_sub(decoded.removed_nets));
                }
                ticad_model::annot::dimension::refresh_all(&mut saved_board);
                ticad_model::annot::leader::refresh_all(&mut saved_board);
                ticad_model::annot::table_gen::refresh_all(&mut saved_board);
                commits_replayed += 1;
            }
            RecordPayload::WholeBoard { board_kicad, .. } => {
                let tree = ticad_sexpr::parse(&board_kicad)
                    .map_err(|e| JournalReplayError::Journal(JournalError::Replay(e.to_string())))?;
                saved_board = ticad_model::read::board_from_tree(&tree, Some(board_path))
                    .map_err(|e| JournalReplayError::Journal(JournalError::Replay(e.to_string())))?;
                commits_replayed += 1;
            }
            RecordPayload::ToolState { tool, steps, .. } => {
                if tool.is_empty() && steps.is_empty() {
                    last_tool_state = None;
                } else {
                    last_tool_state = Some((tool, steps));
                }
            }
        }
    }

    Ok(Some(ReplayResult {
        board: saved_board,
        commits_replayed,
        last_tool_state,
    }))
}

/// System wall-clock time in milliseconds since the Unix epoch.
pub fn system_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
