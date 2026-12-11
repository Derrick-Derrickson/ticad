//! Forced-kill (`SIGKILL`) test kit for crash-recovery testing (T2.582, REQ_UI_180, REQ_UI_181).
//!
//! Spawns a `ticad` child process (`ticad serve` headless or `ticad gui --headless` on lavapipe),
//! drives a scripted session while recording each action and its timestamp to a side-channel log,
//! sends `SIGKILL` strictly by child handle (`Child::kill`), and provides helpers to verify the
//! 1-second durability bound against the recovery journal.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Current wall-clock time in milliseconds since the Unix epoch (matches journal timestamps).
pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Deterministic 64-bit PRNG (SplitMix64) for seeded kill-instant selection.
#[derive(Clone, Debug)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Return a pseudorandom integer in `0..bound` (or `0` if `bound == 0`).
    pub fn next_range(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        self.next_u64() % bound
    }
}

/// Kind of action recorded in the side-channel log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Commit,
    RouteStep,
    ToolStep,
    Save,
}

/// One scripted action logged with its wall-clock timestamp before/after completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionLogEntry {
    pub seq: usize,
    pub kind: ActionKind,
    pub label: String,
    pub started_ms: u64,
    pub completed_ms: u64,
}

/// Outcome of killing a child process via `Child::kill` (SIGKILL on Unix).
#[derive(Clone, Debug)]
pub struct KillReport {
    pub kill_time_ms: u64,
    pub status: ExitStatus,
    pub actions: Vec<ActionLogEntry>,
}

impl KillReport {
    /// All actions whose completion timestamp is strictly more than `1_000 ms` before `kill_time_ms`.
    pub fn actions_older_than_1s(&self) -> Vec<&ActionLogEntry> {
        self.actions
            .iter()
            .filter(|a| a.completed_ms.saturating_add(1_000) <= self.kill_time_ms)
            .collect()
    }
}

/// Bind an ephemeral localhost TCP port and return its port number.
pub fn pick_free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local_addr").port()
}

/// Poll `127.0.0.1:{port}` until a TCP connection succeeds or `timeout` elapses.
pub fn wait_for_tcp_port(port: u16, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting for 127.0.0.1:{port}"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Managed `ticad` child process with side-channel action logging and safe `SIGKILL` by handle.
///
/// Dropping a `KillChild` kills and reaps the child if it has not already been waited on, so no
/// orphan processes can outlive a test.
pub struct KillChild {
    child: Option<Child>,
    log_path: PathBuf,
    actions: Vec<ActionLogEntry>,
}

impl KillChild {
    /// Spawn `bin` with `args` and `envs`, logging side-channel actions to `log_path`.
    pub fn spawn(
        bin: &Path,
        args: &[&str],
        envs: &[(&str, &str)],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create log dir: {e}"))?;
        }
        File::create(&log_path).map_err(|e| format!("create side-channel log: {e}"))?;
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        Ok(Self {
            child: Some(child),
            log_path,
            actions: Vec::new(),
        })
    }

    /// Spawn `ticad serve PORT BOARD` without waiting for the TCP port to accept connections.
    ///
    /// Useful for killing the child *during* startup / journal replay.
    pub fn spawn_serve_nowait(
        bin: &Path,
        port: u16,
        board: &Path,
        extra_args: &[&str],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        let port_s = port.to_string();
        let board_s = board.display().to_string();
        let mut args: Vec<&str> = Vec::with_capacity(extra_args.len() + 3);
        args.extend_from_slice(extra_args);
        args.push("serve");
        args.push(&port_s);
        args.push(&board_s);
        Self::spawn(bin, &args, &[], log_path)
    }

    /// Spawn `ticad serve PORT BOARD` and wait until its TCP port accepts connections.
    pub fn spawn_serve(
        bin: &Path,
        port: u16,
        board: &Path,
        extra_args: &[&str],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        let child = Self::spawn_serve_nowait(bin, port, board, extra_args, log_path)?;
        wait_for_tcp_port(port, Duration::from_secs(10))?;
        Ok(child)
    }

    /// Spawn `ticad gui BOARD --serve PORT --headless` on lavapipe and wait until its TCP port
    /// accepts connections.
    pub fn spawn_gui(
        bin: &Path,
        port: u16,
        board: &Path,
        extra_args: &[&str],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        let port_s = port.to_string();
        let board_s = board.display().to_string();
        let mut args: Vec<&str> = Vec::with_capacity(extra_args.len() + 5);
        args.push("gui");
        args.push(&board_s);
        args.push("--serve");
        args.push(&port_s);
        args.push("--headless");
        args.extend_from_slice(extra_args);
        let lvp = "/usr/share/vulkan/icd.d/lvp_icd.json";
        let mut envs: Vec<(&str, &str)> = Vec::new();
        if std::env::var_os("VK_ICD_FILENAMES").is_none() && Path::new(lvp).exists() {
            envs.push(("VK_ICD_FILENAMES", lvp));
        }
        let child = Self::spawn(bin, &args, &envs, log_path)?;
        wait_for_tcp_port(port, Duration::from_secs(15))?;
        Ok(child)
    }

    /// Read lines from the child's stdout until one contains `needle` or `timeout` elapses.
    pub fn wait_for_stdout_line(
        &mut self,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let stdout = self
            .child
            .as_mut()
            .and_then(|c| c.stdout.take())
            .ok_or_else(|| "child stdout unavailable".to_owned())?;
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + timeout;
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return Err(format!("timed out waiting for stdout line '{needle}'"));
            };
            match rx.recv_timeout(rem) {
                Ok(line) if line.contains(needle) => return Ok(line),
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    return Err(format!("timed out waiting for stdout line '{needle}'"));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(format!("child stdout closed before '{needle}'"));
                }
            }
        }
    }

    /// Record an action in both the in-memory list and the side-channel log file.
    pub fn record_action(
        &mut self,
        kind: ActionKind,
        label: impl Into<String>,
        started_ms: u64,
        completed_ms: u64,
    ) {
        let seq = self.actions.len();
        let label = label.into();
        if let Ok(mut f) = OpenOptions::new().append(true).open(&self.log_path) {
            let _ = writeln!(f, "{seq}\t{kind:?}\t{started_ms}\t{completed_ms}\t{label}");
            let _ = f.flush();
        }
        self.actions.push(ActionLogEntry {
            seq,
            kind,
            label,
            started_ms,
            completed_ms,
        });
    }

    /// Send a `tl` line to `127.0.0.1:{port}` and record its completion timestamp.
    pub fn send_tl_action(
        &mut self,
        port: u16,
        kind: ActionKind,
        label: impl Into<String>,
        tl_line: &str,
    ) -> Result<String, String> {
        let started_ms = now_epoch_ms();
        let reply = ticad_dsl::serve::request(&port.to_string(), tl_line)
            .map_err(|e| format!("tl request '{tl_line}': {e}"))?;
        let completed_ms = now_epoch_ms();
        self.record_action(kind, label, started_ms, completed_ms);
        Ok(reply)
    }

    /// Check whether the child has already exited unexpectedly.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, String> {
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        child.try_wait().map_err(|e| format!("try_wait: {e}"))
    }

    /// Send `SIGKILL` strictly to this child handle and wait for it to terminate.
    pub fn kill_now(mut self) -> Result<KillReport, String> {
        let mut child = self
            .child
            .take()
            .ok_or_else(|| "child already consumed".to_owned())?;
        let kill_time_ms = now_epoch_ms();
        // `Child::kill` sends SIGKILL on Unix to this exact child PID only.
        let _ = child.kill();
        let status = child.wait().map_err(|e| format!("wait after kill: {e}"))?;
        Ok(KillReport {
            kill_time_ms,
            status,
            actions: std::mem::take(&mut self.actions),
        })
    }

    /// Read back all logged actions from the side-channel file.
    pub fn read_side_channel_log(log_path: &Path) -> Result<Vec<SideChannelEntry>, String> {
        let file = File::open(log_path).map_err(|e| format!("open log: {e}"))?;
        let reader = BufReader::new(file);
        let mut out = Vec::new();
        for line in reader.lines() {
            let line = line.map_err(|e| format!("read log line: {e}"))?;
            let parts: Vec<&str> = line.splitn(5, '\t').collect();
            if parts.len() == 5
                && let (Ok(seq), Ok(started_ms), Ok(completed_ms)) = (
                    parts[0].parse::<usize>(),
                    parts[2].parse::<u64>(),
                    parts[3].parse::<u64>(),
                )
            {
                out.push(SideChannelEntry {
                    seq,
                    kind: parts[1].to_owned(),
                    started_ms,
                    completed_ms,
                    label: parts[4].to_owned(),
                });
            }
        }
        Ok(out)
    }
}

/// One parsed entry from the side-channel action log file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideChannelEntry {
    pub seq: usize,
    pub kind: String,
    pub started_ms: u64,
    pub completed_ms: u64,
    pub label: String,
}

impl Drop for KillChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
