//! Anonymous usage data (`usage.show`, `usage.reset_id`) for REQ_UI_275 (ARCH_UI_015).
//!
//! While the preference `usage.send` is on, the registry counts command invocations by command ID
//! and origin per UTC day. A record holds those counts, the ticad version and a random
//! installation ID, and nothing else: no parameters, names, sizes or times. The record is
//! described in `docs/user/reference/schemas/usage-data.md`. Nothing here sends anything.
//!
//! Recording only queues a message: a background thread does the counting and the file writes, so
//! the commit path does not wait for the disk.

use crate::prefs::{PrefValue, PrefsHandle};
use crate::registry::{CommandSpec, Registry};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};
use ticad_engine::invocation::Origin;
use ticad_engine::Reply;

/// The preference that opts in. It is off until the user turns it on, and a registry that does
/// not know it counts as off.
pub const PREF_USAGE_SEND: &str = "usage.send";

/// Version of the record layout.
pub const USAGE_SCHEMA_VERSION: u32 = 1;

/// Days of unsent records kept; older ones are dropped.
pub const MAX_PENDING_DAYS: usize = 30;

/// Only the commands ticad ships are counted: the ID of a plugin command is chosen by its author
/// and could name a company, a person or a design.
static BUILT_IN: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    include_str!("../../../docs/commands/released_ids.txt")
        .lines()
        .map(|l| l.split('#').next().unwrap_or_default().trim())
        .filter(|l| !l.is_empty())
        .collect()
});

/// How often one command ran from one origin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageCount {
    pub command: String,
    /// `gui`, `tl`, `mcp` or `agent`.
    pub origin: String,
    pub count: u64,
}

/// One day of one ticad version: exactly what would be sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub schema_version: u32,
    pub installation_id: String,
    pub ticad_version: String,
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub counts: Vec<UsageCount>,
}

/// The pending data, as it is kept in the usage file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Stored {
    installation_id: String,
    records: Vec<UsageRecord>,
}

impl Stored {
    fn count(&mut self, command: &str, origin: Origin, day: &str) {
        if self.installation_id.is_empty() {
            self.installation_id = uuid::Uuid::new_v4().to_string();
        }
        let version = env!("CARGO_PKG_VERSION");
        let at = self.records.iter().position(|r| r.day == day && r.ticad_version == version);
        let at = at.unwrap_or_else(|| {
            self.records.push(UsageRecord {
                schema_version: USAGE_SCHEMA_VERSION,
                installation_id: self.installation_id.clone(),
                ticad_version: version.to_owned(),
                day: day.to_owned(),
                counts: Vec::new(),
            });
            self.records.len() - 1
        });
        let counts = &mut self.records[at].counts;
        let origin = origin_name(origin);
        match counts.binary_search_by(|c| (c.command.as_str(), c.origin.as_str()).cmp(&(command, origin))) {
            Ok(i) => counts[i].count += 1,
            Err(i) => counts.insert(
                i,
                UsageCount { command: command.to_owned(), origin: origin.to_owned(), count: 1 },
            ),
        }
        let days: BTreeSet<&str> = self.records.iter().map(|r| r.day.as_str()).collect();
        if let Some(oldest_kept) = days.iter().rev().nth(MAX_PENDING_DAYS - 1).map(|d| d.to_string()) {
            self.records.retain(|r| r.day >= oldest_kept);
        }
    }
}

fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Gui => "gui",
        Origin::Tl => "tl",
        Origin::Mcp => "mcp",
        Origin::Agent => "agent",
    }
}

/// Today in UTC as `YYYY-MM-DD` (Howard Hinnant's civil_from_days).
fn today() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Lock the usage file against the other ticad processes of this user until the guard drops.
fn lock(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Opened for writing, not appending: Windows cannot lock an append-only handle.
    let file = File::options().create(true).truncate(false).write(true).open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

/// The stored data; a missing or unreadable file holds nothing.
fn load(path: &Path) -> Stored {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(path: &Path, data: &Stored) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(data)?)?;
    std::fs::rename(&tmp, path)
}

enum Msg {
    Count(String, Origin),
    Records(Sender<Vec<UsageRecord>>),
    Clear(Sender<io::Result<()>>),
    Reset(Sender<io::Result<()>>),
}

/// The background thread's state: the file, or memory when no file is attached.
struct Store {
    path: Option<PathBuf>,
    memory: Stored,
}

impl Store {
    /// Apply `f` to the pending data. With `create` false, a missing file stays missing.
    fn update(&mut self, create: bool, f: impl FnOnce(&mut Stored)) -> io::Result<()> {
        let Some(path) = &self.path else {
            f(&mut self.memory);
            return Ok(());
        };
        if !create && !path.exists() {
            return Ok(());
        }
        let _lock = lock(path)?;
        let mut data = load(path);
        f(&mut data);
        save(path, &data)
    }

    fn run(mut self, rx: Receiver<Msg>) {
        while let Ok(first) = rx.recv() {
            // Counts that arrived together are written together.
            let mut counts = Vec::new();
            let mut next = Some(first);
            while let Some(Msg::Count(command, origin)) = next {
                counts.push((command, origin));
                next = rx.try_recv().ok();
            }
            if !counts.is_empty() {
                let day = today();
                // Usage data is not worth interrupting the user for: a failed write loses it.
                let _ = self.update(true, |data| {
                    for (command, origin) in &counts {
                        data.count(command, *origin, &day);
                    }
                });
            }
            match next {
                Some(Msg::Records(reply)) => {
                    let records = match &self.path {
                        Some(path) => load(path).records,
                        None => self.memory.records.clone(),
                    };
                    let _ = reply.send(records);
                }
                Some(Msg::Clear(reply)) => {
                    let _ = reply.send(self.update(false, |data| data.records.clear()));
                }
                Some(Msg::Reset(reply)) => {
                    // The counts made under the old ID go with it, or they would link the two.
                    let _ = reply.send(self.update(false, |data| *data = Stored::default()));
                }
                Some(Msg::Count(..)) | None => {}
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    path: Option<PathBuf>,
    worker: Option<(Sender<Msg>, JoinHandle<()>)>,
}

impl Inner {
    fn send(&mut self, msg: Msg) {
        let path = &self.path;
        let (tx, _) = self.worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel();
            let store = Store { path: path.clone(), memory: Stored::default() };
            (tx, std::thread::spawn(move || store.run(rx)))
        });
        let _ = tx.send(msg);
    }

    /// Stop the thread once it has written what was queued.
    fn stop(&mut self) {
        if let Some((tx, thread)) = self.worker.take() {
            drop(tx);
            let _ = thread.join();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Shared handle to the usage recorder.
#[derive(Clone, Default)]
pub struct UsageHandle(Arc<Mutex<Inner>>);

impl UsageHandle {
    /// The usage file of this user, if the platform has a data directory.
    pub fn default_path() -> Option<PathBuf> {
        ticad_platform::data_dir().map(|d| d.join("ticad").join("usage.json"))
    }

    /// Keep the pending records in `path`. Nothing is read or written until something is
    /// recorded or asked for.
    pub fn attach(&self, path: PathBuf) {
        let mut inner = self.0.lock().unwrap();
        inner.stop();
        inner.path = Some(path);
    }

    /// Count one invocation if the user has opted in.
    pub(crate) fn count(&self, command: &str, origin: Origin, prefs: &PrefsHandle) {
        // Looking at or resetting the usage data does not change it.
        if command.starts_with("usage.") || !BUILT_IN.contains(command) {
            return;
        }
        let mut inner = self.0.lock().unwrap();
        // Asked under the lock: an opt-out on another thread then clears after this count.
        if opted_in(prefs) {
            inner.send(Msg::Count(command.to_owned(), origin));
        }
    }

    fn ask<T>(&self, msg: impl FnOnce(Sender<T>) -> Msg) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        self.0.lock().unwrap().send(msg(tx));
        rx.recv().ok()
    }

    /// The records waiting to be sent, oldest first. Includes every invocation counted so far.
    pub fn records(&self) -> Vec<UsageRecord> {
        self.ask(Msg::Records).unwrap_or_default()
    }

    /// Delete the unsent records and keep the installation ID.
    pub fn clear(&self) -> io::Result<()> {
        self.ask(Msg::Clear).unwrap_or_else(|| Err(io::Error::other("usage recorder stopped")))
    }

    /// Forget the installation ID and the unsent records. The next count makes a new ID.
    pub fn reset_id(&self) -> io::Result<()> {
        self.ask(Msg::Reset).unwrap_or_else(|| Err(io::Error::other("usage recorder stopped")))
    }
}

/// Whether the user has opted in.
pub(crate) fn opted_in(prefs: &PrefsHandle) -> bool {
    prefs.get(PREF_USAGE_SEND) == Some(PrefValue::Bool(true))
}

/// Register `usage.show` and `usage.reset_id`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    // Every change of the preference passes here, by command or not: the Preferences dialog, a
    // page reset, a profile or an import. Opting out deletes what has not been sent.
    let usage = r.usage();
    r.prefs().subscribe(Arc::new(move |change| {
        if change.path == PREF_USAGE_SEND && change.new != PrefValue::Bool(true) {
            // A file that cannot be written has nowhere to report it from here.
            let _ = usage.clear();
        }
    }));

    let mut show = CommandSpec::new("usage.show", "Show Usage Data");
    show.description = "Show exactly the anonymous usage data that would be sent.".into();
    show.keywords = vec!["usage".into(), "data".into(), "privacy".into(), "telemetry".into()];
    show.menu = Some("Help/Usage Data/Show Usage Data".into());
    show.example = Some("usage.show".into());
    show.read_only = true;
    let usage = r.usage();
    let prefs = r.prefs();
    r.register(
        show,
        Box::new(move |_, _| {
            // Without the opt-in nothing would be sent.
            let records = if opted_in(&prefs) { usage.records() } else { Vec::new() };
            match serde_json::to_string_pretty(&records) {
                Ok(text) => Reply::text(text),
                Err(e) => Reply::error(format!("usage.show: {e}")),
            }
        }),
    )?;

    let mut reset = CommandSpec::new("usage.reset_id", "Reset Installation ID");
    reset.description = "Replace the random installation ID and delete the unsent usage data.".into();
    reset.keywords = vec!["usage".into(), "installation".into(), "privacy".into(), "reset".into()];
    reset.menu = Some("Help/Usage Data/Reset Installation ID".into());
    reset.example = Some("usage.reset_id".into());
    reset.read_only = true;
    let usage = r.usage();
    r.register(
        reset,
        Box::new(move |_, _| match usage.reset_id() {
            Ok(()) => Reply::text("installation ID reset; unsent usage data deleted"),
            Err(e) => Reply::error(format!("usage.reset_id: {e}")),
        }),
    )
}
