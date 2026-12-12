//! Append-only recovery journal of commits and in-progress tool state (REQ_UI_180, ARCH_IO_006).
//!
//! Stored beside the board file (`<dir>/.<stem>.ticad-journal`), never in the board file itself.
//! Every record is length-prefixed and CRC-32 checksummed; a torn or corrupt final record is
//! dropped cleanly on replay.

use crate::history::{History, HistoryEntry, HistoryError, HistoryKind};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Magic + format version for the commit journal file.
pub const JOURNAL_MAGIC: &[u8; 8] = b"TCJRNL01";
const HEADER_LEN: usize = 8 + 32 + 8 + 4; // magic + sha256 + start_rev + crc32

/// Compute the canonical SHA-256 content hash of board file bytes.
pub fn board_hash(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

/// Abstract writable journal file so tests can record fsyncs and assert calling threads.
pub trait JournalFile: Send {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
    fn sync(&mut self) -> io::Result<()>;
}

/// Abstract filesystem layer for the journal, backed by [`RealJournalFs`] in production.
pub trait JournalFs: Send + Sync {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn JournalFile>>;
    fn open_append(&self, path: &Path) -> io::Result<Box<dyn JournalFile>>;
    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn exists(&self, path: &Path) -> bool;
    fn rename_and_sync(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn sync_dir(&self, dir: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    fn metadata_len(&self, path: &Path) -> io::Result<u64>;
}

struct RealJournalFile(File);

impl JournalFile for RealJournalFile {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.0.write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }

    fn sync(&mut self) -> io::Result<()> {
        ticad_platform::sync_file(&self.0)
    }
}

/// Production filesystem implementation using `std::fs` and [`ticad_platform::sync_dir`].
#[derive(Clone, Copy, Debug, Default)]
pub struct RealJournalFs;

impl JournalFs for RealJournalFs {
    fn create_new(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        let f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        Ok(Box::new(RealJournalFile(f)))
    }

    fn open_append(&self, path: &Path) -> io::Result<Box<dyn JournalFile>> {
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Box::new(RealJournalFile(f)))
    }

    fn read_all(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut f = File::open(path)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        Ok(buf)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn rename_and_sync(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)?;
        if let Some(parent) = to.parent() {
            ticad_platform::sync_dir(parent)?;
        }
        Ok(())
    }

    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        ticad_platform::sync_dir(dir)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn metadata_len(&self, path: &Path) -> io::Result<u64> {
        Ok(std::fs::metadata(path)?.len())
    }
}

/// Header at the start of every journal file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalHeader {
    pub board_hash: [u8; 32],
    pub start_rev: u64,
}

/// One record stored in the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordPayload {
    Commit {
        rev: u64,
        timestamp_ms: u64,
        author: u32,
        title: String,
        ops: Vec<u8>,
    },
    ToolState {
        timestamp_ms: u64,
        tool: String,
        steps: Vec<u8>,
    },
    WholeBoard {
        rev: u64,
        timestamp_ms: u64,
        board_kicad: String,
    },
}

#[derive(Debug)]
pub enum JournalError {
    Io(PathBuf, io::Error),
    CorruptHeader(String),
    BoardMismatch {
        path: PathBuf,
        expected: [u8; 32],
        actual: [u8; 32],
    },
    UnrecoveredRecords {
        path: PathBuf,
    },
    Replay(String),
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Io(p, e) => write!(f, "journal I/O error at {}: {e}", p.display()),
            JournalError::CorruptHeader(m) => write!(f, "corrupt journal header: {m}"),
            JournalError::BoardMismatch { path, .. } => write!(
                f,
                "journal at {} does not match the current board file and was kept without applying",
                path.display()
            ),
            JournalError::UnrecoveredRecords { path } => write!(
                f,
                "unrecovered journal at {} has leftover records and was kept without appending",
                path.display()
            ),
            JournalError::Replay(m) => write!(f, "journal replay error: {m}"),
        }
    }
}

impl std::error::Error for JournalError {}

/// Append-only commit journal for a single board file.
pub struct Journal {
    path: PathBuf,
    fs: Arc<dyn JournalFs>,
    file: Box<dyn JournalFile>,
    bytes_written: u64,
}

impl Journal {
    /// Journal file path beside `board_path` (`<dir>/.<stem>.ticad-journal`).
    pub fn path_for_board(board_path: impl AsRef<Path>) -> PathBuf {
        let board_path = board_path.as_ref();
        let parent = board_path.parent().unwrap_or_else(|| Path::new("."));
        let file_name = board_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("board");
        let stem = file_name
            .strip_suffix(".kicad_pcb")
            .or_else(|| file_name.rsplit_once('.').map(|(s, _)| s))
            .filter(|s| !s.is_empty())
            .unwrap_or("board");
        parent.join(format!(".{stem}.ticad-journal"))
    }

    /// Create a fresh journal for `board_path` with `board_hash` and `start_rev`, syncing both
    /// the file and its parent directory.
    pub fn create(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        start_rev: u64,
    ) -> Result<Self, JournalError> {
        Self::create_with_fs(board_path, board_hash, start_rev, Arc::new(RealJournalFs))
    }

    /// Create a fresh journal using a custom [`JournalFs`].
    pub fn create_with_fs(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        start_rev: u64,
        fs: Arc<dyn JournalFs>,
    ) -> Result<Self, JournalError> {
        let path = Self::path_for_board(board_path);
        // Like `create_new`: never replace a journal that is already there.
        if fs.exists(&path) {
            return Err(JournalError::Io(
                path.clone(),
                io::Error::new(io::ErrorKind::AlreadyExists, "journal already exists"),
            ));
        }
        // The header goes to a temporary file first and is renamed into place, so a kill
        // mid-create never leaves a journal shorter than its header (REQ_UI_180).
        let hdr = encode_header(&JournalHeader {
            board_hash,
            start_rev,
        });
        write_header_atomically(fs.as_ref(), &path, &hdr)?;
        let file = fs
            .open_append(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        Ok(Self {
            path,
            fs,
            file,
            bytes_written: hdr.len() as u64,
        })
    }

    /// Open an existing matching journal for append, or create a new one if none exists.
    pub fn open_for_append(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        start_rev: u64,
    ) -> Result<Self, JournalError> {
        Self::open_for_append_with_fs(board_path, board_hash, start_rev, Arc::new(RealJournalFs))
    }

    /// Open an existing empty, matching journal for append using `fs`, or create a new one if
    /// absent. Refuses to append if the existing journal has a corrupt header, belongs to a
    /// different board version, or contains unrecovered records / a torn tail.
    pub fn open_for_append_with_fs(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        start_rev: u64,
        fs: Arc<dyn JournalFs>,
    ) -> Result<Self, JournalError> {
        let path = Self::path_for_board(&board_path);
        if !fs.exists(&path) {
            return Self::create_with_fs(board_path, board_hash, start_rev, fs);
        }
        let bytes = fs
            .read_all(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        let header = decode_header(&bytes)?;
        if header.board_hash != board_hash {
            return Err(JournalError::BoardMismatch {
                path,
                expected: board_hash,
                actual: header.board_hash,
            });
        }
        if bytes.len() > HEADER_LEN {
            return Err(JournalError::UnrecoveredRecords { path });
        }
        let file = fs
            .open_append(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        Ok(Self {
            path,
            fs,
            file,
            bytes_written: HEADER_LEN as u64,
        })
    }

    /// Check whether an existing journal beside `board_path` is safe to replace:
    /// returns `Ok(())` when absent (without creating any file), removes a header-only or
    /// torn/short header-only leftover journal (which holds no records to recover), and returns
    /// `Err` (leaving the file untouched) if it has records/trailing bytes or a corrupt header
    /// with trailing bytes.
    pub fn check_existing_with_fs(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        fs: &dyn JournalFs,
    ) -> Result<(), JournalError> {
        let path = Self::path_for_board(&board_path);
        if !fs.exists(&path) {
            return Ok(());
        }
        let bytes = fs
            .read_all(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        if bytes.len() <= HEADER_LEN {
            return Self::remove_with_fs(board_path, fs);
        }
        let header = decode_header(&bytes)?;
        if header.board_hash != board_hash {
            return Err(JournalError::BoardMismatch {
                path,
                expected: board_hash,
                actual: header.board_hash,
            });
        }
        Err(JournalError::UnrecoveredRecords { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Current size of the journal file in bytes (tracked from writes and compaction).
    pub fn size_bytes(&self) -> u64 {
        self.bytes_written
    }

    /// Query the on-disk size of the journal for `board_path`, if it exists.
    pub fn file_size(board_path: impl AsRef<Path>) -> Option<u64> {
        let p = Self::path_for_board(board_path);
        std::fs::metadata(p).ok().map(|m| m.len())
    }

    /// Append one checksummed, length-prefixed record to the journal buffer/file without syncing.
    pub fn append_record(&mut self, record: &RecordPayload) -> Result<(), JournalError> {
        let frame = encode_record(record);
        self.file
            .write_all(&frame)
            .map_err(|e| JournalError::Io(self.path.clone(), e))?;
        self.bytes_written += frame.len() as u64;
        Ok(())
    }

    /// Flush buffered writes and fsync the journal file.
    pub fn flush_and_sync(&mut self) -> Result<(), JournalError> {
        self.file
            .flush()
            .map_err(|e| JournalError::Io(self.path.clone(), e))?;
        self.file
            .sync()
            .map_err(|e| JournalError::Io(self.path.clone(), e))?;
        Ok(())
    }

    /// Compact the journal after a successful board save:
    /// 1. Write a fresh header (`new_board_hash`, `new_rev`) to a sibling temporary file, flush
    ///    and `sync` it so the new journal header is on stable storage before replacing the old
    ///    journal (a power cut before rename leaves the old journal intact for recovery).
    /// 2. `rename_and_sync` atomically renames the temporary file over the journal and calls
    ///    `sync_dir` on the parent directory so the new journal entry is durable.
    /// 3. Reopen the compacted journal for append.
    pub fn compact(&mut self, new_board_hash: [u8; 32], new_rev: u64) -> Result<(), JournalError> {
        let hdr = encode_header(&JournalHeader {
            board_hash: new_board_hash,
            start_rev: new_rev,
        });
        write_header_atomically(self.fs.as_ref(), &self.path, &hdr)?;
        self.file = self
            .fs
            .open_append(&self.path)
            .map_err(|e| JournalError::Io(self.path.clone(), e))?;
        self.bytes_written = hdr.len() as u64;
        Ok(())
    }

    /// Remove the journal for `board_path` on a clean close with nothing unsaved.
    pub fn remove(board_path: impl AsRef<Path>) -> Result<(), JournalError> {
        Self::remove_with_fs(board_path, &RealJournalFs)
    }

    /// Remove the journal for `board_path` using `fs` and sync the parent directory.
    pub fn remove_with_fs(
        board_path: impl AsRef<Path>,
        fs: &dyn JournalFs,
    ) -> Result<(), JournalError> {
        let path = Self::path_for_board(board_path);
        if !fs.exists(&path) {
            return Ok(());
        }
        fs.remove_file(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        if let Some(parent) = path.parent() {
            fs.sync_dir(parent)
                .map_err(|e| JournalError::Io(parent.to_path_buf(), e))?;
        }
        Ok(())
    }

    /// Read all valid records from the journal beside `board_path`, verifying the header against
    /// `expected_board_hash`. Returns `Ok(None)` if no journal exists, `Err(BoardMismatch)` if
    /// the header hash differs (leaving the journal file untouched), and stops cleanly at any
    /// torn or corrupt trailing record.
    pub fn read_records(
        board_path: impl AsRef<Path>,
        expected_board_hash: [u8; 32],
    ) -> Result<Option<(JournalHeader, Vec<RecordPayload>)>, JournalError> {
        Self::read_records_with_fs(board_path, expected_board_hash, &RealJournalFs)
    }

    /// Read all valid records using a custom [`JournalFs`].
    pub fn read_records_with_fs(
        board_path: impl AsRef<Path>,
        expected_board_hash: [u8; 32],
        fs: &dyn JournalFs,
    ) -> Result<Option<(JournalHeader, Vec<RecordPayload>)>, JournalError> {
        Ok(Self::read_records_with_fs_and_end(board_path, expected_board_hash, fs)?
            .map(|(h, r, _)| (h, r)))
    }

    /// Read all valid records using a custom [`JournalFs`], also returning the byte offset where
    /// the last valid record ended (so any torn trailing bytes beyond it can be truncated).
    pub fn read_records_with_fs_and_end(
        board_path: impl AsRef<Path>,
        expected_board_hash: [u8; 32],
        fs: &dyn JournalFs,
    ) -> Result<Option<(JournalHeader, Vec<RecordPayload>, usize)>, JournalError> {
        let path = Self::path_for_board(board_path);
        if !fs.exists(&path) {
            return Ok(None);
        }
        let bytes = fs
            .read_all(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        let header = decode_header(&bytes)?;
        if header.board_hash != expected_board_hash {
            return Err(JournalError::BoardMismatch {
                path,
                expected: expected_board_hash,
                actual: header.board_hash,
            });
        }
        let mut records = Vec::new();
        let mut pos = HEADER_LEN;
        while pos < bytes.len() {
            let Some((rec, next_pos)) = decode_record(&bytes, pos) else {
                // Torn or corrupt trailing record: drop it and stop cleanly.
                break;
            };
            records.push(rec);
            pos = next_pos;
        }
        Ok(Some((header, records, pos)))
    }

    /// Return `true` if a journal file exists beside `board_path` with bytes beyond the header.
    pub fn has_recoverable_records(board_path: impl AsRef<Path>) -> bool {
        let path = Self::path_for_board(board_path);
        std::fs::metadata(path).is_ok_and(|m| m.len() > HEADER_LEN as u64)
    }

    /// Open an already-replayed journal for append, truncating any torn trailing bytes beyond
    /// `valid_end_pos` so new commits append cleanly.
    pub fn open_recovered_for_append_with_fs(
        board_path: impl AsRef<Path>,
        board_hash: [u8; 32],
        start_rev: u64,
        valid_end_pos: usize,
        fs: Arc<dyn JournalFs>,
    ) -> Result<Self, JournalError> {
        let path = Self::path_for_board(&board_path);
        if !fs.exists(&path) {
            return Self::create_with_fs(board_path, board_hash, start_rev, fs);
        }
        let bytes = fs
            .read_all(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        let header = decode_header(&bytes)?;
        if header.board_hash != board_hash {
            return Err(JournalError::BoardMismatch {
                path,
                expected: board_hash,
                actual: header.board_hash,
            });
        }
        let keep_len = valid_end_pos.clamp(HEADER_LEN, bytes.len());
        if keep_len < bytes.len() {
            let tmp_path = path.with_extension("ticad-journal.tmp");
            if fs.exists(&tmp_path) {
                let _ = fs.remove_file(&tmp_path);
            }
            let mut tmp = fs
                .create_new(&tmp_path)
                .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
            tmp.write_all(&bytes[..keep_len])
                .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
            tmp.flush()
                .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
            tmp.sync()
                .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
            drop(tmp);
            fs.rename_and_sync(&tmp_path, &path)
                .map_err(|e| JournalError::Io(path.clone(), e))?;
            if let Some(parent) = path.parent() {
                fs.sync_dir(parent)
                    .map_err(|e| JournalError::Io(parent.to_path_buf(), e))?;
            }
        }
        let file = fs
            .open_append(&path)
            .map_err(|e| JournalError::Io(path.clone(), e))?;
        Ok(Self {
            path,
            fs,
            file,
            bytes_written: keep_len as u64,
        })
    }

    /// Move the active journal beside `board_path` to a dated `.discarded-<ts>` file so it is
    /// kept until the next clean save (REQ_UI_181).
    pub fn archive_discarded(
        board_path: impl AsRef<Path>,
        timestamp_ms: u64,
    ) -> Result<Option<PathBuf>, JournalError> {
        let path = Self::path_for_board(board_path);
        if !path.exists() {
            return Ok(None);
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(".board.ticad-journal");
        let stamp = format_utc_stamp(timestamp_ms);
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let mut dest = parent.join(format!("{file_name}.discarded-{stamp}"));
        if dest.exists() {
            dest = parent.join(format!("{file_name}.discarded-{stamp}-{timestamp_ms}"));
        }
        std::fs::rename(&path, &dest).map_err(|e| JournalError::Io(dest.clone(), e))?;
        ticad_platform::sync_dir(parent)
            .map_err(|e| JournalError::Io(parent.to_path_buf(), e))?;
        Ok(Some(dest))
    }

    /// Remove any dated discarded journal files beside `board_path` (called on clean save).
    pub fn remove_discarded_for_board(board_path: impl AsRef<Path>) -> Result<(), JournalError> {
        let path = Self::path_for_board(board_path);
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let prefix = format!(
            "{}.discarded-",
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(".board.ticad-journal")
        );
        let entries = match std::fs::read_dir(parent) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(JournalError::Io(parent.to_path_buf(), e)),
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let p = entry.path();
                std::fs::remove_file(&p).map_err(|e| JournalError::Io(p, e))?;
            }
        }
        Ok(())
    }

    /// Replay all valid records from the journal beside `board_path` into `state` via `apply`.
    pub fn replay_with<S, E: fmt::Display>(
        board_path: impl AsRef<Path>,
        expected_board_hash: [u8; 32],
        mut state: S,
        mut apply: impl FnMut(&mut S, &RecordPayload) -> Result<(), E>,
    ) -> Result<Option<(S, usize)>, JournalError> {
        let Some((_, records)) = Self::read_records(board_path, expected_board_hash)? else {
            return Ok(None);
        };
        let count = records.len();
        for rec in &records {
            apply(&mut state, rec).map_err(|e| JournalError::Replay(e.to_string()))?;
        }
        Ok(Some((state, count)))
    }
}

/// Preference-controlled policy for adding periodic autosave snapshots to the local version
/// history while there are unsaved changes (REQ_UI_183).
///
/// The commit journal itself has no off switch; this controls only [`HistoryKind::Autosave`]
/// entries in [`History`].
#[derive(Clone, Debug)]
pub struct AutosaveHistoryPolicy {
    pub enabled: bool,
    pub interval_ms: u64,
    last_recorded_ms: Option<u64>,
}

impl AutosaveHistoryPolicy {
    pub fn new(enabled: bool, interval_ms: u64) -> Self {
        Self {
            enabled,
            interval_ms,
            last_recorded_ms: None,
        }
    }

    /// Check whether an autosave history version is due at `now_ms`.
    ///
    /// Resets the interval baseline when disabled or clean, and arms the baseline on the first
    /// unsaved check so the first autosave version is recorded after `interval_ms` rather than
    /// immediately.
    pub fn should_record(&mut self, now_ms: u64, has_unsaved_changes: bool) -> bool {
        if !self.enabled || !has_unsaved_changes {
            self.last_recorded_ms = None;
            return false;
        }
        match self.last_recorded_ms {
            None => {
                self.last_recorded_ms = Some(now_ms);
                false
            }
            Some(prev) => now_ms.saturating_sub(prev) >= self.interval_ms,
        }
    }

    /// Record an [`HistoryKind::Autosave`] entry if enabled, `has_unsaved_changes` is true, and
    /// `interval_ms` has elapsed since the previous autosave history entry (or since the first
    /// unsaved check).
    pub fn maybe_record(
        &mut self,
        now_ms: u64,
        has_unsaved_changes: bool,
        board_text: impl FnOnce() -> String,
        history: &History,
    ) -> Result<Option<HistoryEntry>, HistoryError> {
        if !self.should_record(now_ms, has_unsaved_changes) {
            return Ok(None);
        }
        let entry = history.record(&board_text(), HistoryKind::Autosave)?;
        self.last_recorded_ms = Some(now_ms);
        Ok(Some(entry))
    }
}

/// Write `hdr` as the whole content of the journal at `path`: to a sibling temporary file,
/// flushed and synced, then atomically renamed over `path` with the directory synced. A kill
/// or power cut at any point leaves either the previous journal (or none) or the new one.
fn write_header_atomically(fs: &dyn JournalFs, path: &Path, hdr: &[u8]) -> Result<(), JournalError> {
    let tmp_name = format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("ticad-journal")
    );
    let tmp_path = path.parent().unwrap_or_else(|| Path::new(".")).join(tmp_name);
    if fs.exists(&tmp_path) {
        fs.remove_file(&tmp_path)
            .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
    }
    {
        let mut tmp_file = fs
            .create_new(&tmp_path)
            .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
        tmp_file
            .write_all(hdr)
            .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
        tmp_file
            .flush()
            .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
        tmp_file
            .sync()
            .map_err(|e| JournalError::Io(tmp_path.clone(), e))?;
    }
    fs.rename_and_sync(&tmp_path, path)
        .map_err(|e| JournalError::Io(path.to_path_buf(), e))
}

fn encode_header(h: &JournalHeader) -> Vec<u8> {
    let mut buf = Vec::with_capacity(HEADER_LEN);
    buf.extend_from_slice(JOURNAL_MAGIC);
    buf.extend_from_slice(&h.board_hash);
    buf.extend_from_slice(&h.start_rev.to_le_bytes());
    let crc = crc32(&buf);
    buf.extend_from_slice(&crc.to_le_bytes());
    buf
}

fn decode_header(bytes: &[u8]) -> Result<JournalHeader, JournalError> {
    if bytes.len() < HEADER_LEN {
        return Err(JournalError::CorruptHeader("journal shorter than header".into()));
    }
    if &bytes[..8] != JOURNAL_MAGIC {
        return Err(JournalError::CorruptHeader("invalid journal magic/version".into()));
    }
    let expected_crc = u32::from_le_bytes(bytes[HEADER_LEN - 4..HEADER_LEN].try_into().unwrap());
    let actual_crc = crc32(&bytes[..HEADER_LEN - 4]);
    if expected_crc != actual_crc {
        return Err(JournalError::CorruptHeader("header checksum mismatch".into()));
    }
    let mut board_hash = [0u8; 32];
    board_hash.copy_from_slice(&bytes[8..40]);
    let start_rev = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
    Ok(JournalHeader {
        board_hash,
        start_rev,
    })
}

fn encode_record(rec: &RecordPayload) -> Vec<u8> {
    let mut payload = Vec::new();
    match rec {
        RecordPayload::Commit {
            rev,
            timestamp_ms,
            author,
            title,
            ops,
        } => {
            payload.push(1u8);
            payload.extend_from_slice(&rev.to_le_bytes());
            payload.extend_from_slice(&timestamp_ms.to_le_bytes());
            payload.extend_from_slice(&author.to_le_bytes());
            let tb = title.as_bytes();
            payload.extend_from_slice(&(tb.len() as u32).to_le_bytes());
            payload.extend_from_slice(tb);
            payload.extend_from_slice(&(ops.len() as u32).to_le_bytes());
            payload.extend_from_slice(ops);
        }
        RecordPayload::ToolState {
            timestamp_ms,
            tool,
            steps,
        } => {
            payload.push(2u8);
            payload.extend_from_slice(&timestamp_ms.to_le_bytes());
            let tb = tool.as_bytes();
            payload.extend_from_slice(&(tb.len() as u32).to_le_bytes());
            payload.extend_from_slice(tb);
            payload.extend_from_slice(&(steps.len() as u32).to_le_bytes());
            payload.extend_from_slice(steps);
        }
        RecordPayload::WholeBoard {
            rev,
            timestamp_ms,
            board_kicad,
        } => {
            payload.push(3u8);
            payload.extend_from_slice(&rev.to_le_bytes());
            payload.extend_from_slice(&timestamp_ms.to_le_bytes());
            let kb = board_kicad.as_bytes();
            payload.extend_from_slice(&(kb.len() as u32).to_le_bytes());
            payload.extend_from_slice(kb);
        }
    }
    let len = payload.len() as u32;
    let mut frame = Vec::with_capacity(4 + payload.len() + 4);
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&payload);
    let crc = crc32(&frame);
    frame.extend_from_slice(&crc.to_le_bytes());
    frame
}

fn decode_record(bytes: &[u8], pos: usize) -> Option<(RecordPayload, usize)> {
    let len_end = pos.checked_add(4)?;
    let len_bytes: [u8; 4] = bytes.get(pos..len_end)?.try_into().ok()?;
    let len = u32::from_le_bytes(len_bytes) as usize;
    let payload_end = len_end.checked_add(len)?;
    let crc_end = payload_end.checked_add(4)?;
    if crc_end > bytes.len() {
        return None;
    }
    let expected_crc = u32::from_le_bytes(bytes[payload_end..crc_end].try_into().ok()?);
    let actual_crc = crc32(&bytes[pos..payload_end]);
    if expected_crc != actual_crc {
        return None;
    }
    let p = &bytes[len_end..payload_end];
    let mut cur = 0usize;
    let kind = *p.get(cur)?;
    cur += 1;
    let rec = match kind {
        1 => {
            let rev = read_u64(p, &mut cur)?;
            let timestamp_ms = read_u64(p, &mut cur)?;
            let author = read_u32(p, &mut cur)?;
            let title_bytes = read_len_bytes(p, &mut cur)?;
            let title = std::str::from_utf8(title_bytes).ok()?.to_owned();
            let ops = read_len_bytes(p, &mut cur)?.to_vec();
            if cur != p.len() {
                return None;
            }
            RecordPayload::Commit {
                rev,
                timestamp_ms,
                author,
                title,
                ops,
            }
        }
        2 => {
            let timestamp_ms = read_u64(p, &mut cur)?;
            let tool_bytes = read_len_bytes(p, &mut cur)?;
            let tool = std::str::from_utf8(tool_bytes).ok()?.to_owned();
            let steps = read_len_bytes(p, &mut cur)?.to_vec();
            if cur != p.len() {
                return None;
            }
            RecordPayload::ToolState {
                timestamp_ms,
                tool,
                steps,
            }
        }
        3 => {
            let rev = read_u64(p, &mut cur)?;
            let timestamp_ms = read_u64(p, &mut cur)?;
            let kicad_bytes = read_len_bytes(p, &mut cur)?;
            let board_kicad = std::str::from_utf8(kicad_bytes).ok()?.to_owned();
            if cur != p.len() {
                return None;
            }
            RecordPayload::WholeBoard {
                rev,
                timestamp_ms,
                board_kicad,
            }
        }
        _ => return None,
    };
    Some((rec, crc_end))
}

fn read_u32(buf: &[u8], cur: &mut usize) -> Option<u32> {
    let end = cur.checked_add(4)?;
    let v = u32::from_le_bytes(buf.get(*cur..end)?.try_into().ok()?);
    *cur = end;
    Some(v)
}

fn read_u64(buf: &[u8], cur: &mut usize) -> Option<u64> {
    let end = cur.checked_add(8)?;
    let v = u64::from_le_bytes(buf.get(*cur..end)?.try_into().ok()?);
    *cur = end;
    Some(v)
}

fn read_len_bytes<'a>(buf: &'a [u8], cur: &mut usize) -> Option<&'a [u8]> {
    let len = read_u32(buf, cur)? as usize;
    let end = cur.checked_add(len)?;
    let slice = buf.get(*cur..end)?;
    *cur = end;
    Some(slice)
}

/// Standard IEEE 802.3 CRC-32.
fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Format Unix epoch milliseconds as `YYYYMMDD-HHMMSS` (UTC) for dated discarded journals.
fn format_utc_stamp(timestamp_ms: u64) -> String {
    let secs = (timestamp_ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    // Howard Hinnant's civil_from_days algorithm (UTC).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{hour:02}{min:02}{sec:02}")
}
