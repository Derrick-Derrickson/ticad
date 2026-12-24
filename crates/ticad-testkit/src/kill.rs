//! Forced-kill (`SIGKILL`) test kit for crash-recovery testing (T2.582, REQ_UI_180, REQ_UI_181).
//!
//! Spawns a `ticad` child process (`ticad serve` headless or `ticad gui --headless` on lavapipe),
//! drives a scripted session while recording each action and its timestamp to a side-channel log,
//! sends `SIGKILL` strictly by child handle (`Child::kill`), and provides helpers to verify the
//! 1-second durability bound against the recovery journal.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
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

fn spawn_pipe_drainer<R: Read + Send + 'static>(pipe: Option<R>) -> Option<Receiver<String>> {
    let pipe = pipe?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let reader = BufReader::new(pipe);
        for line in reader.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    Some(rx)
}

fn wait_for_line(
    rx: Option<&Receiver<String>>,
    stream_name: &str,
    needle: &str,
    timeout: Duration,
) -> Result<String, String> {
    let rx = rx.ok_or_else(|| format!("child {stream_name} unavailable"))?;
    let deadline = Instant::now() + timeout;
    loop {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            return Err(format!(
                "timed out waiting for {stream_name} line '{needle}'"
            ));
        };
        match rx.recv_timeout(rem) {
            Ok(line) if line.contains(needle) => return Ok(line),
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(format!(
                    "timed out waiting for {stream_name} line '{needle}'"
                ));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(format!("child {stream_name} closed before '{needle}'"));
            }
        }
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
    stdout_rx: Option<Receiver<String>>,
    stderr_rx: Option<Receiver<String>>,
}

impl KillChild {
    /// Spawn `bin` with `args` and `envs`, logging side-channel actions to `log_path`.
    ///
    /// The child's user directories are moved into `home` beside `log_path`, so a `ticad` session
    /// never writes into the real ones; a variable in `envs` overrides this.
    ///
    /// Both `stdout` and `stderr` are drained continuously on background threads so a verbose
    /// child can never block on a full OS pipe buffer.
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
        let home = log_path.with_file_name("home");
        cmd.env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("LOCALAPPDATA", home.join("data"))
            .env("APPDATA", home.join("config"));
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        let stdout_rx = spawn_pipe_drainer(child.stdout.take());
        let stderr_rx = spawn_pipe_drainer(child.stderr.take());
        Ok(Self {
            child: Some(child),
            log_path,
            actions: Vec::new(),
            stdout_rx,
            stderr_rx,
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
        Self::spawn_serve_nowait_env(bin, port, board, extra_args, &[], log_path)
    }

    /// Spawn `ticad serve PORT BOARD` with extra environment variables, without waiting for TCP.
    pub fn spawn_serve_nowait_env(
        bin: &Path,
        port: u16,
        board: &Path,
        extra_args: &[&str],
        envs: &[(&str, &str)],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        let port_s = port.to_string();
        let board_s = board.display().to_string();
        let mut args: Vec<&str> = Vec::with_capacity(extra_args.len() + 3);
        args.extend_from_slice(extra_args);
        args.push("serve");
        args.push(&port_s);
        args.push(&board_s);
        Self::spawn(bin, &args, envs, log_path)
    }

    /// Spawn `ticad serve 0 BOARD` so the OS atomically assigns a unique free port, read the
    /// bound port from the child's own `ticad serve: ... on 127.0.0.1:PORT` stderr line, and
    /// verify the child is alive and accepting connections.
    pub fn spawn_serve_ephemeral(
        bin: &Path,
        board: &Path,
        extra_args: &[&str],
        log_path: PathBuf,
    ) -> Result<(Self, u16), String> {
        let mut child = Self::spawn_serve_nowait(bin, 0, board, extra_args, log_path)?;
        let line = child.wait_for_stderr_line("on 127.0.0.1:", Duration::from_secs(10))?;
        let after = line
            .split("on 127.0.0.1:")
            .nth(1)
            .ok_or_else(|| format!("malformed serve stderr line: {line}"))?;
        let port_str: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        let port: u16 = port_str
            .parse()
            .map_err(|e| format!("parse bound port from '{line}': {e}"))?;
        wait_for_tcp_port(port, Duration::from_secs(10))?;
        if let Some(status) = child.try_wait()? {
            return Err(format!(
                "ticad serve exited unexpectedly ({status}) after binding port {port}"
            ));
        }
        Ok((child, port))
    }

    /// Spawn `ticad serve PORT BOARD` and wait until its TCP port accepts connections.
    pub fn spawn_serve(
        bin: &Path,
        port: u16,
        board: &Path,
        extra_args: &[&str],
        log_path: PathBuf,
    ) -> Result<Self, String> {
        let mut child = Self::spawn_serve_nowait(bin, port, board, extra_args, log_path)?;
        wait_for_tcp_port(port, Duration::from_secs(10))?;
        if let Some(status) = child.try_wait()? {
            return Err(format!(
                "ticad serve exited unexpectedly ({status}) on port {port}"
            ));
        }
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
        let mut child = Self::spawn(bin, &args, &envs, log_path)?;
        wait_for_tcp_port(port, Duration::from_secs(15))?;
        if let Some(status) = child.try_wait()? {
            return Err(format!(
                "ticad gui exited unexpectedly ({status}) on port {port}"
            ));
        }
        Ok(child)
    }

    /// Read lines from the child's stdout until one contains `needle` or `timeout` elapses.
    pub fn wait_for_stdout_line(
        &mut self,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        wait_for_line(self.stdout_rx.as_ref(), "stdout", needle, timeout)
    }

    /// Read lines from the child's stderr until one contains `needle` or `timeout` elapses.
    pub fn wait_for_stderr_line(
        &mut self,
        needle: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        wait_for_line(self.stderr_rx.as_ref(), "stderr", needle, timeout)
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
