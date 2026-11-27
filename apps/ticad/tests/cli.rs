//! Command-line acceptance tests: scripted edits and registry commands run without a window, and
//! the global thread option. Every board is a temporary copy; corpus boards are never written.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A temporary directory removed on drop (`/tmp` is a small RAM disk).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ticad-cli-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The corpus directory: `corpus/` of this checkout, else of the main checkout (a git worktree
/// has no corpus of its own).
fn corpus_boards() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let local = manifest.join("../../corpus/boards");
    if local.exists() {
        return local;
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(manifest)
        .output()
        .expect("git");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    common.parent().expect("main checkout").join("corpus/boards")
}

/// A fresh copy of the multichannel corpus board inside `dir`, returned with its path.
fn board_copy(dir: &TempDir, name: &str) -> PathBuf {
    let src = corpus_boards().join("multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let dst = dir.path().join(name);
    std::fs::copy(&src, &dst).unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
    dst
}

/// The `ticad` binary with no display: a headless run must not need one.
fn ticad() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ticad"));
    c.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    c
}

fn run_ticad(args: &[&str]) -> Output {
    ticad().args(args).output().expect("run ticad")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

// req: REQ_UI_235
#[test]
fn req_ui_235_scripted_edits_from_command_line_without_window() {
    let dir = TempDir::new("scripted");
    let original = std::fs::read(corpus_boards().join("multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();

    // `ticad exec BOARD SCRIPT BOARD` runs a tl script and saves the board in place.
    let board = board_copy(&dir, "exec.kicad_pcb");
    let script = dir.path().join("move.tl");
    std::fs::write(&script, "place.move C10 x=120 y=80\n").unwrap();
    let out = run_ticad(&["exec", board.to_str().unwrap(), script.to_str().unwrap(), board.to_str().unwrap()]);
    assert!(out.status.success(), "exec failed: {}", String::from_utf8_lossy(&out.stderr));
    let after_exec = std::fs::read(&board).unwrap();
    assert_ne!(after_exec, original, "exec must change and save the board");

    // `ticad run BOARD place.move ... --save` invokes the registry command and saves.
    let board = board_copy(&dir, "run.kicad_pcb");
    let out = run_ticad(&["run", board.to_str().unwrap(), "place.move", "reference=C10", "x=120", "y=80", "--save"]);
    assert!(out.status.success(), "run failed: {}", String::from_utf8_lossy(&out.stderr));
    let after_run = std::fs::read(&board).unwrap();
    assert_ne!(after_run, original, "run --save must change and save the board");

    // A failing command gives a non-zero status, from both front ends.
    let board = board_copy(&dir, "fail.kicad_pcb");
    let out = run_ticad(&["run", board.to_str().unwrap(), "place.move", "reference=NO_SUCH_REF", "x=1", "y=1", "--save"]);
    assert!(!out.status.success(), "run of a failing command must exit non-zero");
    assert_eq!(std::fs::read(&board).unwrap(), original, "a failing command must not save");
    let bad = dir.path().join("bad.tl");
    std::fs::write(&bad, "place.move NO_SUCH_REF x=1 y=1\n").unwrap();
    let out = run_ticad(&["exec", board.to_str().unwrap(), bad.to_str().unwrap()]);
    assert!(!out.status.success(), "exec of a failing command must exit non-zero");

    // A script whose later command fails saves nothing to OUT, even after a successful edit.
    let board = board_copy(&dir, "partial.kicad_pcb");
    let out_path = dir.path().join("partial-out.kicad_pcb");
    let partial = dir.path().join("partial.tl");
    std::fs::write(&partial, "place.move C10 x=120 y=80\nplace.move NO_SUCH_REF x=1 y=1\n").unwrap();
    let out = run_ticad(&["exec", board.to_str().unwrap(), partial.to_str().unwrap(), out_path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "exec of a script with a failing command must exit 1");
    assert!(!out_path.exists(), "a failed exec must not write OUT");
    assert_eq!(std::fs::read(&board).unwrap(), original, "a failed exec must not touch the input board");
}

#[test]
fn cli_threads_option_sets_limit() {
    let dir = TempDir::new("threads");
    let board = board_copy(&dir, "threads.kicad_pcb");
    let b = board.to_str().unwrap();

    // The option takes a positive thread count; anything else is a usage error.
    for bad in [["--threads", "0"], ["--threads", "x"]] {
        let out = run_ticad(&[bad[0], bad[1], "info", b]);
        assert_eq!(out.status.code(), Some(2), "--threads {} must be rejected", bad[1]);
    }
    let out = run_ticad(&["--threads"]);
    assert_eq!(out.status.code(), Some(2), "--threads without a value must be rejected");

    // The limit is applied to the global pool: the debug report shows the pool size.
    for n in ["1", "3"] {
        let out = run_ticad(&["--threads", n, "debug", "threads"]);
        assert!(out.status.success());
        assert_eq!(stdout(&out).trim(), n, "--threads {n} must set the worker-thread count");
    }

    // A valid limit leaves the command's output unchanged.
    let plain = run_ticad(&["info", b]);
    assert!(plain.status.success());
    let limited = run_ticad(&["--threads", "2", "info", b]);
    assert!(limited.status.success());
    assert_eq!(stdout(&plain), stdout(&limited));
}

/// Utime + stime of a process in seconds, and its state letter, from /proc. The stat of a zombie
/// keeps its final CPU times until it is reaped, so a finished child can be read this way.
fn proc_cpu_seconds(pid: u32) -> Option<(char, f64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name is in parentheses and may hold spaces: fields resume after the last ')'.
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // f[0] is field 3 (state); utime and stime are fields 14 and 15. Ticks are 1/100 s (USER_HZ).
    let state = f.first()?.chars().next()?;
    let ticks: f64 = f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?;
    Some((state, ticks / 100.0))
}

/// The threads of a process whose name satisfies `pick`, as thread ids. The name of a new thread
/// is its creator's until the thread sets its own, so one poll can see a transient copy: callers
/// count only ids seen in many polls (see [`persistent`]).
fn thread_ids(pid: u32, pick: impl Fn(&str) -> bool) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
    tasks
        .flatten()
        .filter(|t| std::fs::read_to_string(t.path().join("comm")).is_ok_and(|c| pick(c.trim_end())))
        .filter_map(|t| t.file_name().to_str()?.parse().ok())
        .collect()
}

/// Worker of the engine's pool: named `ticad-job-<n>` (the short-lived `ticad-job-limit`
/// settings thread is not one).
fn is_job_worker(name: &str) -> bool {
    name.strip_prefix("ticad-job-").is_some_and(|rest| rest.starts_with(|ch: char| ch.is_ascii_digit()))
}

/// Thread names the process starts on purpose, each of which may exist once: the main thread
/// (the process name `ticad`), the commit thread and the GPU opener. A rayon pool built without a
/// `thread_name` takes its workers' names from the thread that created it, so a second pool made
/// from one of these threads shows up as two or more threads with the same name.
const KNOWN_ONCE: [&str; 2] = ["ticad", "ticad-commit"];

/// Threads the GPU driver stack starts (Vulkan/Mesa helpers, the software rasteriser). The
/// driver's threads inherit or choose their own names, among them the name of the GPU opener
/// thread that loaded it, so `ticad-gpu-open` is not bounded; the job pool bound still is.
fn is_driver_thread(name: &str) -> bool {
    name == "ticad-gpu-open" || name == "gpu-compute" || name.starts_with("[vk") || name.starts_with("llvmpipe") || name.starts_with("ticad:") || name.starts_with("lp-rast")
}

/// Every thread of the process with its name (job workers excluded).
fn other_threads(pid: u32) -> Vec<(u32, String)> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
    tasks
        .flatten()
        .filter_map(|t| {
            let name = std::fs::read_to_string(t.path().join("comm")).ok()?.trim_end().to_string();
            let tid = t.file_name().to_str()?.parse().ok()?;
            (!is_job_worker(&name) && !is_driver_thread(&name)).then_some((tid, name))
        })
        .collect()
}

/// Threads beyond the known ones: persistent threads (seen in `min_polls` polls) with a name not
/// on the list of known names, and the second and later threads of a known name.
fn stray_threads(seen: &std::collections::HashMap<(u32, String), usize>, min_polls: usize) -> Vec<String> {
    let mut per_name: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for ((_, name), &n) in seen {
        if n >= min_polls {
            *per_name.entry(name.as_str()).or_insert(0) += 1;
        }
    }
    let mut stray = Vec::new();
    for (name, count) in per_name {
        let allowed = if KNOWN_ONCE.contains(&name) { 1 } else { 0 };
        if count > allowed {
            stray.push(format!("{name} x{count}"));
        }
    }
    stray
}

/// How many thread ids were seen in at least `min_polls` polls.
fn persistent(seen: &std::collections::HashMap<u32, usize>, min_polls: usize) -> usize {
    seen.values().filter(|&&n| n >= min_polls).count()
}

// req: REQ_UI_294
#[test]
fn req_ui_294_cli_thread_limit_bounds_cpu() {
    let dir = TempDir::new("limit");
    // A board of the size of the reference board's bench: a short run is mostly single-threaded
    // parsing, which would hide what the limit does to the parallel stages.
    let board = dir.path().join("refboard.kicad_pcb");
    let made = ticad()
        .args(["bench", "refboard", board.to_str().unwrap(), "--components", "2000", "--tracks", "20000"])
        .output()
        .expect("run ticad bench refboard");
    assert!(made.status.success(), "bench refboard failed: {}", String::from_utf8_lossy(&made.stderr));
    let threads = 1;
    let start = Instant::now();
    let child = ticad()
        .args(["--threads", &threads.to_string(), "drc", board.to_str().unwrap()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run ticad");
    let pid = child.id();

    // Poll until the child is a zombie: its CPU time is final and it has not been reaped yet.
    // Worker threads are counted at each poll. The process has one pool, named `ticad-job-*`. A
    // second pool would show as persistent threads of another name (rayon's global pool has none
    // of its own: its workers carry the name of the thread that built it).
    let mut cpu = 0.0_f64;
    let (mut jobs, mut others) = (std::collections::HashMap::new(), std::collections::HashMap::<(u32, String), usize>::new());
    loop {
        let Some((state, seconds)) = proc_cpu_seconds(pid) else { break };
        cpu = seconds;
        for t in thread_ids(pid, is_job_worker) {
            *jobs.entry(t).or_insert(0usize) += 1;
        }
        for t in other_threads(pid) {
            *others.entry(t).or_insert(0usize) += 1;
        }
        if state == 'Z' {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let wall = start.elapsed().as_secs_f64();
    let out = child.wait_with_output().expect("wait for ticad");
    assert!(out.status.success(), "drc failed: {}", String::from_utf8_lossy(&out.stderr));

    // The limit bounds the process's CPU: with one thread, CPU time is at most 1.15 x wall time
    // (a margin for other load on the machine, which only lowers the ratio).
    assert!(wall > 0.0 && cpu / wall <= 1.15, "--threads {threads}: cpu {cpu:.2} s over wall {wall:.2} s");
    // At most N workers in all: the job pool's, and no other pool's. A thread counts when it was
    // seen in 20 polls (the run lasts seconds; a thread that carries another thread's name only
    // until it names itself does not).
    let jobs = persistent(&jobs, 20);
    let stray = stray_threads(&others, 20);
    assert!(jobs <= threads, "{jobs} job workers exceed --threads {threads}");
    assert!(stray.is_empty(), "threads beyond the job pool and the known ones: {stray:?}: a second pool exists");
}

#[test]
fn cli_threads_option_before_command_only() {
    // `bench scale` has its own `--threads LIST`; the global option never takes it. This reaches
    // the bench parser (identity-only: no quiet-machine wait) and must not be a usage error.
    let dir = TempDir::new("bench-threads");
    let board = board_copy(&dir, "bench.kicad_pcb");
    let b = board.to_str().unwrap();
    // A list, one count, and the plan's inclusive range `1..P` (T1.153).
    for list in ["1,2", "4", "1..3"] {
        let out = run_ticad(&["bench", "scale", b, "--threads", list, "--identity-only"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("--threads needs"), "bench scale --threads {list} was taken as the global option: {err}");
        assert!(out.status.success(), "bench scale --threads {list} failed: {err}");
        assert!(!stdout(&out).is_empty(), "bench scale --threads {list} printed no report");
    }
    // The global option still applies when given before the command.
    let out = run_ticad(&["--threads", "2", "bench", "scale", b, "--threads", "1,2", "--identity-only"]);
    assert!(out.status.success(), "global --threads with bench scale: {}", String::from_utf8_lossy(&out.stderr));
}

// req: REQ_UI_293
#[test]
fn req_ui_293_max_serial_is_refused_for_an_identity_only_run() {
    // An identity-only run has no times, so --max-serial has nothing to check: refused before the
    // board is read, with the usage exit code (T1.153).
    let o = run_ticad(&["bench", "scale", "/nonexistent/board.kicad_pcb", "--identity-only", "--max-serial", "0.10"]);
    assert_eq!(o.status.code(), Some(2), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--max-serial needs a timed run"));
}

// req: REQ_UI_293
#[test]
fn req_ui_293_bench_scale_threads_range_is_inclusive_and_checked() {
    let dir = TempDir::new("bench-range");
    let board = board_copy(&dir, "bench.kicad_pcb");
    let b = board.to_str().unwrap();
    let out = run_ticad(&["bench", "scale", b, "--threads", "1..3", "--identity-only"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    for n in 1..=3 {
        assert!(text.lines().any(|l| l.starts_with("drc") && l.split_whitespace().nth(1) == Some(&n.to_string())), "no {n}-thread drc row in:\n{text}");
    }
    for bad in ["0..3", "3..1", "1..", "a..b"] {
        let o = run_ticad(&["bench", "scale", b, "--threads", bad, "--identity-only"]);
        assert_eq!(o.status.code(), Some(2), "--threads {bad} must be a usage error");
    }
}

// req: REQ_UI_236
#[test]
fn req_ui_236_cli_new_outline_netlist_keep_their_output_and_exit_codes() {
    let dir = TempDir::new("cli-registry");

    // `ticad new` creates a board through board.new; a second create refuses to overwrite it.
    let fresh = dir.path().join("fresh.kicad_pcb");
    let out = run_ticad(&["new", fresh.to_str().unwrap(), "--layers", "4", "--planes", "In1.Cu", "--outline", "0,0,60,45,r2"]);
    assert!(out.status.success(), "new failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(fresh.exists(), "new must write the board");
    assert!(!stdout(&out).trim().is_empty(), "new prints the saved path");
    let again = run_ticad(&["new", fresh.to_str().unwrap()]);
    assert_eq!(again.status.code(), Some(1), "new over an existing file must exit 1");
    assert!(String::from_utf8_lossy(&again.stderr).starts_with("ticad new:"), "{}", String::from_utf8_lossy(&again.stderr));
    let bad = run_ticad(&["new", dir.path().join("bad.kicad_pcb").to_str().unwrap(), "--outline", "0,0"]);
    assert_eq!(bad.status.code(), Some(2), "a malformed --outline is a usage error (exit 2)");

    // `ticad outline BOARD X0,Y0 X1,Y1 rR --out OUT` and the polygon form set the outline and save.
    let original = std::fs::read(corpus_boards().join("multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();
    let board = board_copy(&dir, "outline.kicad_pcb");
    let out_rect = dir.path().join("rect-out.kicad_pcb");
    let out = run_ticad(&["outline", board.to_str().unwrap(), "0,0", "50,40", "r2", "--out", out_rect.to_str().unwrap()]);
    assert!(out.status.success(), "outline failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(out_rect.exists() && std::fs::read(&out_rect).unwrap() != original, "outline must change and save OUT");
    let out_poly = dir.path().join("poly-out.kicad_pcb");
    let out = run_ticad(&["outline", board.to_str().unwrap(), "poly", "0,0", "30,0", "30,20", "--out", out_poly.to_str().unwrap()]);
    assert!(out.status.success(), "polygon outline failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(out_poly.exists(), "polygon outline must save OUT");
    assert_eq!(std::fs::read(&board).unwrap(), original, "outline with --out must not touch the input board");
    let out = run_ticad(&["outline", board.to_str().unwrap(), "0,0", "--out", out_poly.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "a malformed outline is an error (exit 1)");
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("ticad outline:"), "{}", String::from_utf8_lossy(&out.stderr));

    // `ticad netlist BOARD NET OUT` without a readable netlist fails with exit 1 and saves nothing.
    let board = board_copy(&dir, "netlist.kicad_pcb");
    let netout = dir.path().join("netlist-out.kicad_pcb");
    let out = run_ticad(&["netlist", board.to_str().unwrap(), dir.path().join("missing.net").to_str().unwrap(), netout.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "netlist of a missing file must exit 1");
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("ticad netlist:"), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!netout.exists(), "a failed netlist import must not write OUT");
}
