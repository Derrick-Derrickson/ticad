//! Timestamped local version history of saved and autosaved boards (REQ_UI_182, ARCH_IO_006).
//!
//! Stored in a hidden directory beside the board file; never touches the board file itself and
//! requires no version-control system. Board texts are gzip-compressed and content-addressed by
//! SHA-256 so identical versions are stored once.

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Whether a history entry was created by an explicit save or a periodic autosave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    Save,
    Autosave,
}

impl HistoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            HistoryKind::Save => "save",
            HistoryKind::Autosave => "autosave",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "save" => Some(HistoryKind::Save),
            "autosave" => Some(HistoryKind::Autosave),
            _ => None,
        }
    }
}

/// One entry in the local version history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp_ms: u64,
    pub kind: HistoryKind,
    pub blob: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
}

impl HistoryEntry {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "timestamp_ms": self.timestamp_ms,
            "kind": self.kind.as_str(),
            "blob": self.blob,
            "compressed_bytes": self.compressed_bytes,
            "uncompressed_bytes": self.uncompressed_bytes,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let id = v.get("id")?.as_str()?.to_owned();
        if !is_safe_id(&id) {
            return None;
        }
        let timestamp_ms = v.get("timestamp_ms")?.as_u64()?;
        let kind = HistoryKind::from_str(v.get("kind")?.as_str()?)?;
        let blob = v.get("blob")?.as_str()?.to_owned();
        if !is_safe_hex(&blob) {
            return None;
        }
        let compressed_bytes = v.get("compressed_bytes")?.as_u64()?;
        let uncompressed_bytes = v.get("uncompressed_bytes")?.as_u64()?;
        Some(Self {
            id,
            timestamp_ms,
            kind,
            blob,
            compressed_bytes,
            uncompressed_bytes,
        })
    }
}

/// Retention limits that keep the local history directory bounded.
///
/// Note: `HistoryLimits::default()` sets `max_bytes` to 50 MiB; wiring these limits to a user
/// preference or project setting is deferred to a later task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    /// Maximum total compressed blob bytes retained (`None` = unlimited).
    pub max_bytes: Option<u64>,
    /// Maximum age of entries in seconds relative to the current clock (`None` = unlimited).
    pub max_age_secs: Option<u64>,
    /// Maximum number of entries retained (`None` = unlimited).
    pub max_entries: Option<usize>,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            max_bytes: Some(50 * 1024 * 1024),
            max_age_secs: None,
            max_entries: None,
        }
    }
}

#[derive(Debug)]
pub enum HistoryError {
    Io(PathBuf, std::io::Error),
    NotFound(String),
    Corrupt(String),
}

impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HistoryError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            HistoryError::NotFound(id) => write!(f, "history entry '{id}' not found"),
            HistoryError::Corrupt(msg) => write!(f, "corrupt history data: {msg}"),
        }
    }
}

impl std::error::Error for HistoryError {}

pub type ClockFn = Arc<dyn Fn() -> u64 + Send + Sync>;

fn system_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Local version history store for a single board.
pub struct History {
    dir: PathBuf,
    limits: HistoryLimits,
    clock: ClockFn,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("dir", &self.dir)
            .field("limits", &self.limits)
            .finish()
    }
}

impl History {
    /// Default history directory beside `board_path`.
    pub fn dir_for_board(board_path: &Path) -> PathBuf {
        let parent = board_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file_name = board_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("board");
        let stem = file_name
            .strip_suffix(".kicad_pcb")
            .or_else(|| file_name.rsplit_once('.').map(|(s, _)| s))
            .filter(|s| !s.is_empty())
            .unwrap_or("board");
        parent.join(format!(".{stem}.ticad-history"))
    }

    /// Open (or create) the local history store beside `board_path` using the system clock.
    pub fn open(board_path: impl AsRef<Path>) -> Result<Self, HistoryError> {
        Self::open_with_clock(board_path, system_clock_ms)
    }

    /// Open (or create) the local history store beside `board_path` with an injected clock
    /// returning Unix epoch milliseconds.
    pub fn open_with_clock(
        board_path: impl AsRef<Path>,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self, HistoryError> {
        Self::in_dir_with_clock(Self::dir_for_board(board_path.as_ref()), clock)
    }

    /// Open (or create) the local history store directly at `dir` with an injected clock.
    pub fn in_dir_with_clock(
        dir: impl AsRef<Path>,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Result<Self, HistoryError> {
        let dir = dir.as_ref().to_path_buf();
        ensure_dir(&dir)?;
        ensure_dir(&dir.join("blobs"))?;
        ensure_dir(&dir.join("entries"))?;
        Ok(Self {
            dir,
            limits: HistoryLimits::default(),
            clock: Arc::new(clock),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn limits(&self) -> HistoryLimits {
        self.limits
    }

    pub fn set_limits(&mut self, limits: HistoryLimits) {
        self.limits = limits;
    }

    /// Record `board_text` with the current clock timestamp and `kind`.
    /// Identical board texts share a single compressed blob on disk.
    pub fn record(&self, board_text: &str, kind: HistoryKind) -> Result<HistoryEntry, HistoryError> {
        ensure_dir(&self.dir)?;
        ensure_dir(&self.blobs_dir())?;
        ensure_dir(&self.entries_dir())?;

        let raw = board_text.as_bytes();
        let blob = sha256_hex(raw);
        let blob_path = self.blob_path(&blob);
        let compressed_bytes = if blob_path.exists() {
            std::fs::metadata(&blob_path)
                .map_err(|e| HistoryError::Io(blob_path.clone(), e))?
                .len()
        } else {
            let gz = compress_gzip(raw)?;
            let len = gz.len() as u64;
            write_atomic_bytes(&blob_path, &gz)?;
            len
        };

        let mut entries = self.load_or_rebuild_entries()?;
        let timestamp_ms = (self.clock)();
        let id = next_entry_id(timestamp_ms, &entries);

        let entry = HistoryEntry {
            id: id.clone(),
            timestamp_ms,
            kind,
            blob,
            compressed_bytes,
            uncompressed_bytes: raw.len() as u64,
        };

        let entry_bytes = serde_json::to_vec_pretty(&entry.to_json())
            .map_err(|e| HistoryError::Corrupt(e.to_string()))?;
        write_atomic_bytes(&self.entry_path(&id), &entry_bytes)?;

        entries.push(entry.clone());
        sort_newest_first(&mut entries);
        self.prune_and_save(&mut entries, timestamp_ms)?;

        Ok(entry)
    }

    /// List all retained history entries, newest first.
    /// Rebuilds the index automatically from entry files if `index.json` is missing or damaged.
    pub fn list(&self) -> Result<Vec<HistoryEntry>, HistoryError> {
        let mut entries = self.load_or_rebuild_entries()?;
        sort_newest_first(&mut entries);
        Ok(entries)
    }

    /// Read and decompress the board text for `id`.
    pub fn read(&self, id: &str) -> Result<String, HistoryError> {
        if !is_safe_id(id) {
            return Err(HistoryError::NotFound(id.to_owned()));
        }
        let entries = self.load_or_rebuild_entries()?;
        let entry = entries
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| HistoryError::NotFound(id.to_owned()))?;

        let blob_path = self.blob_path(&entry.blob);
        let gz = std::fs::read(&blob_path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                HistoryError::NotFound(id.to_owned())
            } else {
                HistoryError::Io(blob_path.clone(), e)
            }
        })?;
        decompress_gzip(&gz)
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn blobs_dir(&self) -> PathBuf {
        self.dir.join("blobs")
    }

    fn entries_dir(&self) -> PathBuf {
        self.dir.join("entries")
    }

    fn blob_path(&self, blob: &str) -> PathBuf {
        self.blobs_dir().join(format!("{blob}.gz"))
    }

    fn entry_path(&self, id: &str) -> PathBuf {
        self.entries_dir().join(format!("{id}.json"))
    }

    fn load_or_rebuild_entries(&self) -> Result<Vec<HistoryEntry>, HistoryError> {
        let index_path = self.index_path();
        if let Ok(bytes) = std::fs::read(&index_path)
            && let Some(entries) = parse_index(&bytes)
        {
            return Ok(entries);
        }

        // Index missing or damaged: rebuild from individual entry files.
        let mut entries = self.rebuild_from_entries()?;
        sort_newest_first(&mut entries);
        self.write_index(&entries)?;
        Ok(entries)
    }

    fn rebuild_from_entries(&self) -> Result<Vec<HistoryEntry>, HistoryError> {
        let dir = self.entries_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for item in std::fs::read_dir(&dir).map_err(|e| HistoryError::Io(dir.clone(), e))? {
            let item = item.map_err(|e| HistoryError::Io(dir.clone(), e))?;
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if let Some(entry) = HistoryEntry::from_json(&val)
                && self.blob_path(&entry.blob).exists()
            {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    fn write_index(&self, entries: &[HistoryEntry]) -> Result<(), HistoryError> {
        let doc = json!({
            "version": 1,
            "entries": entries.iter().map(HistoryEntry::to_json).collect::<Vec<_>>(),
        });
        let mut bytes =
            serde_json::to_vec_pretty(&doc).map_err(|e| HistoryError::Corrupt(e.to_string()))?;
        bytes.push(b'\n');
        write_atomic_bytes(&self.index_path(), &bytes)
    }

    fn prune_and_save(
        &self,
        entries: &mut Vec<HistoryEntry>,
        now_ms: u64,
    ) -> Result<(), HistoryError> {
        let mut removed_ids = Vec::new();

        // 1. Age limit.
        if let Some(max_age_secs) = self.limits.max_age_secs {
            let max_age_ms = max_age_secs.saturating_mul(1000);
            let cutoff = now_ms.saturating_sub(max_age_ms);
            entries.retain(|e| {
                if e.timestamp_ms < cutoff {
                    removed_ids.push(e.id.clone());
                    false
                } else {
                    true
                }
            });
        }

        // 2. Entry count limit (entries are sorted newest-first).
        if let Some(max_entries) = self.limits.max_entries
            && entries.len() > max_entries
        {
            for dropped in entries.drain(max_entries..) {
                removed_ids.push(dropped.id);
            }
        }

        // 3. Total compressed blob size limit (drop oldest entries first).
        if let Some(max_bytes) = self.limits.max_bytes {
            while total_unique_blob_bytes(entries) > max_bytes && entries.len() > 1 {
                if let Some(oldest) = entries.pop() {
                    removed_ids.push(oldest.id);
                }
            }
        }

        for id in &removed_ids {
            let _ = std::fs::remove_file(self.entry_path(id));
        }

        if !removed_ids.is_empty() {
            self.gc_unreferenced_blobs(entries)?;
        }

        self.write_index(entries)
    }

    fn gc_unreferenced_blobs(&self, entries: &[HistoryEntry]) -> Result<(), HistoryError> {
        let keep: HashSet<&str> = entries.iter().map(|e| e.blob.as_str()).collect();
        let dir = self.blobs_dir();
        for item in std::fs::read_dir(&dir).map_err(|e| HistoryError::Io(dir.clone(), e))? {
            let item = item.map_err(|e| HistoryError::Io(dir.clone(), e))?;
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("gz") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !keep.contains(stem) {
                let _ = std::fs::remove_file(&path);
            }
        }
        Ok(())
    }
}

fn total_unique_blob_bytes(entries: &[HistoryEntry]) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for e in entries {
        if seen.insert(e.blob.as_str()) {
            total = total.saturating_add(e.compressed_bytes);
        }
    }
    total
}

fn sort_newest_first(entries: &mut [HistoryEntry]) {
    entries.sort_by(|a, b| {
        b.timestamp_ms
            .cmp(&a.timestamp_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
}

fn parse_index(bytes: &[u8]) -> Option<Vec<HistoryEntry>> {
    let doc: Value = serde_json::from_slice(bytes).ok()?;
    if doc.get("version")?.as_u64()? != 1 {
        return None;
    }
    let arr = doc.get("entries")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(HistoryEntry::from_json(item)?);
    }
    Some(out)
}

fn next_entry_id(timestamp_ms: u64, existing: &[HistoryEntry]) -> String {
    let prefix = format!("{timestamp_ms:016}-");
    let max_seq = existing
        .iter()
        .filter_map(|e| e.id.strip_prefix(&prefix))
        .filter_map(|s| s.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{:04}", max_seq + 1)
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_safe_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn compress_gzip(data: &[u8]) -> Result<Vec<u8>, HistoryError> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)
        .map_err(|e| HistoryError::Corrupt(format!("gzip compress: {e}")))?;
    enc.finish()
        .map_err(|e| HistoryError::Corrupt(format!("gzip finish: {e}")))
}

fn decompress_gzip(data: &[u8]) -> Result<String, HistoryError> {
    let mut dec = GzDecoder::new(data);
    let mut out = String::new();
    dec.read_to_string(&mut out)
        .map_err(|e| HistoryError::Corrupt(format!("gzip decompress: {e}")))?;
    Ok(out)
}

fn ensure_dir(path: &Path) -> Result<(), HistoryError> {
    std::fs::create_dir_all(path).map_err(|e| HistoryError::Io(path.to_path_buf(), e))
}

/// Write `bytes` to `path` via a sibling temporary file and atomic rename.
fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), HistoryError> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".tmp{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = PathBuf::from(tmp);
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        #[cfg(unix)]
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
            && let Ok(dir) = std::fs::File::open(parent)
        {
            dir.sync_all()?;
        }
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| HistoryError::Io(path.to_path_buf(), e))
}
