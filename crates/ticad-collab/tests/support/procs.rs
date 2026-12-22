//! Several `ticad` processes driven by tl, for co-editing tests.
//!
//! Each process runs with a private home, configuration and temporary directory, so each is its own
//! installation. Only the processes started here are stopped, each through its own [`Child`] handle.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const START: Duration = Duration::from_secs(60);
const REPLY: Duration = Duration::from_secs(120);

/// The `ticad` binary under test: `TICAD_BIN` when set, otherwise the one in this test's target
/// directory, built first when it is missing or older than its sources. Cargo does not build
/// another package's binary for a test.
pub fn ticad_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Some(p) = std::env::var_os("TICAD_BIN") {
            return PathBuf::from(p);
        }
        // target/<profile>/deps/<test>, or target/<profile>/build/<package>/<hash>/out/<test>.
        let exe = std::env::current_exe().expect("test executable path");
        let dir = exe
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "deps" || n == "build"))
            .and_then(Path::parent)
            .expect("profile directory");
        let bin = dir.join(format!("ticad{}", std::env::consts::EXE_SUFFIX));
        if out_of_date(&bin) {
            let profile = match dir.file_name().and_then(OsStr::to_str) {
                Some("debug") | None => "dev",
                Some(name) => name,
            };
            let status = Command::new(env!("CARGO"))
                .args(["build", "-p", "ticad", "--profile", profile, "--target-dir"])
                .arg(dir.parent().expect("target directory"))
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .status()
                .expect("run cargo build -p ticad");
            assert!(status.success(), "cargo build -p ticad failed: {status}");
        }
        bin
    })
}

/// Whether `bin` is missing or older than a source file that Cargo's dep-info file beside it names.
fn out_of_date(bin: &Path) -> bool {
    let modified = |p: &Path| -> Option<SystemTime> { fs::metadata(p).and_then(|m| m.modified()).ok() };
    let (Some(built), Ok(deps)) = (modified(bin), fs::read_to_string(bin.with_extension("d"))) else {
        return true;
    };
    let Some((_, sources)) = deps.split_once(": ") else { return true };
    // Space-separated, with spaces inside a path escaped by a backslash.
    sources
        .trim_end()
        .replace("\\ ", "\0")
        .split(' ')
        .any(|s| modified(Path::new(&s.replace('\0', " "))).is_none_or(|t| t > built))
}

/// A temporary directory, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> io::Result<TempDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-collab-{tag}-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(TempDir(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Send one tl request to a `ticad serve` at `port` and return the reply.
pub fn request(port: u16, text: &str) -> io::Result<String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, REPLY)?;
    s.set_read_timeout(Some(REPLY))?;
    s.write_all(text.as_bytes())?;
    s.shutdown(Shutdown::Write)?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

/// One `ticad serve` process and its board. Dropping it kills the process.
pub struct Proc {
    child: Child,
    pub port: u16,
    pub board: PathBuf,
}

impl Proc {
    /// Start `ticad serve 0 BOARD`, with `dir` as its private home, on a copy of `board` in `dir`.
    pub fn serve(dir: &Path, board: &Path) -> Result<Proc, String> {
        fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let copy = dir.join("board.kicad_pcb");
        fs::copy(board, &copy).map_err(|e| format!("copy {}: {e}", board.display()))?;
        let log = dir.join("stderr.log");
        let stderr = fs::File::create(&log).map_err(|e| format!("create {}: {e}", log.display()))?;
        let mut command = Command::new(ticad_bin());
        command.arg("serve").arg("0").arg(&copy);
        for var in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "TMPDIR", "TEMP", "TMP"] {
            command.env(var, dir);
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map_err(|e| format!("start {}: {e}", ticad_bin().display()))?;
        // From here on, an early return drops `proc` and so kills the child.
        let mut proc = Proc { child, port: 0, board: copy };
        let deadline = Instant::now() + START;
        loop {
            let text = fs::read_to_string(&log).unwrap_or_default();
            // The server says which port the system gave it; take the line once it is complete.
            let port = text.split_inclusive('\n').filter(|l| l.ends_with('\n')).find_map(|l| {
                let after = l.split("on 127.0.0.1:").nth(1)?;
                after.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
            });
            if let Some(port) = port {
                proc.port = port;
                // The server numbers boards from its first look at one. Look now, so that an edit
                // sent before the first `Harness::state` still moves the number.
                request(port, "@@rev").map_err(|e| format!("first request to ticad serve: {e}"))?;
                return Ok(proc);
            }
            if let Some(status) = proc.exited() {
                return Err(format!("ticad serve exited ({status}): {text}"));
            }
            if Instant::now() >= deadline {
                return Err(format!("ticad serve did not start in {START:?}: {text}"));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The exit status, if the process has ended.
    pub fn exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Kill this process, through its handle, and reap it.
    pub fn stop(&mut self) -> io::Result<ExitStatus> {
        if let Some(status) = self.child.try_wait()? {
            return Ok(status);
        }
        self.child.kill()?;
        self.child.wait()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// What one process holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardState {
    /// The content hash of the board as it would be saved ([`ticad_project::board_hash`]).
    pub hash: [u8; 32],
    /// The server's board generation: 1 at the start, then up once for each request that changes
    /// the board.
    pub seq: u64,
}

/// The processes of one test, their scripted input and the latencies measured.
pub struct Harness {
    // Declared before `dir`, so the processes end before their directories are removed.
    pub procs: Vec<Proc>,
    samples: BTreeMap<String, Vec<Duration>>,
    dir: TempDir,
}

impl Harness {
    /// Start `n` processes, each on its own copy of `board`.
    pub fn start(n: usize, board: &Path) -> Result<Harness, String> {
        let dir = TempDir::new("procs").map_err(|e| format!("temporary directory: {e}"))?;
        let mut h = Harness { procs: Vec::with_capacity(n), samples: BTreeMap::new(), dir };
        for i in 0..n {
            let proc = Proc::serve(&h.dir.path().join(i.to_string()), board)?;
            h.procs.push(proc);
        }
        Ok(h)
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// Send tl text to process `i` and return the reply.
    pub fn send(&self, i: usize, tl: &str) -> Result<String, String> {
        request(self.procs[i].port, tl).map_err(|e| format!("process {i}, tl '{tl}': {e}"))
    }

    /// Send each line as its own request, in order, and return the replies.
    pub fn script(&self, i: usize, lines: &[&str]) -> Result<Vec<String>, String> {
        lines.iter().map(|l| self.send(i, l)).collect()
    }

    /// The content hash and sequence number of process `i`, read together.
    pub fn state(&self, i: usize) -> Result<BoardState, String> {
        let reply = self.send(i, "@@board")?;
        let (seq, text) = reply.split_once('\n').ok_or("empty @@board reply")?;
        let seq = seq.parse().map_err(|e| format!("@@board generation '{seq}': {e}"))?;
        if text.is_empty() {
            return Err(format!("process {i} has no board open"));
        }
        Ok(BoardState { hash: ticad_project::board_hash(text.as_bytes()), seq })
    }

    /// Poll until `done` is true, and return how long that took. `what` names it in the error.
    pub fn wait_for(&self, what: &str, timeout: Duration, mut done: impl FnMut(&Harness) -> Result<bool, String>) -> Result<Duration, String> {
        let start = Instant::now();
        loop {
            if done(self)? {
                return Ok(start.elapsed());
            }
            if start.elapsed() >= timeout {
                return Err(format!("timed out after {timeout:?} waiting for {what}"));
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn record(&mut self, label: &str, latency: Duration) {
        self.samples.entry(label.to_owned()).or_default().push(latency);
    }

    /// The samples recorded under `label`, in the order recorded.
    pub fn samples(&self, label: &str) -> &[Duration] {
        self.samples.get(label).map_or(&[], Vec::as_slice)
    }

    /// The nearest-rank `p`th percentile (0 to 100) of the samples under `label`.
    pub fn percentile(&self, label: &str, p: f64) -> Option<Duration> {
        let mut sorted = self.samples(label).to_vec();
        sorted.sort_unstable();
        let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
        sorted.get(rank.clamp(1, sorted.len().max(1)) - 1).copied()
    }

    /// Kill every process this harness started and reap it.
    pub fn stop(&mut self) -> Result<(), String> {
        for p in &mut self.procs {
            p.stop().map_err(|e| format!("stop process {}: {e}", p.id()))?;
        }
        Ok(())
    }
}
