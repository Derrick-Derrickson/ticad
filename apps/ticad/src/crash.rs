//! Crash capture to a local file (T5.010, REQ_UI_274, ARCH_UI_015).
//!
//! A panic on any thread, or a fatal signal, writes a record to `ticad/crashes` in the user's
//! state directory, as JSON and as readable text. Nothing is sent or opened, and the recovery
//! journal is not touched. The record holds no panic message, source location, board content,
//! path, name or command parameter. Its format is in
//! `docs/user/reference/schemas/crash-report.md`.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use ticad_platform::crash as os;

/// Room for one record; the longest is well under this.
const RECORD_MAX: usize = 64 * 1024;
/// The longest path of a record file.
const PATH_MAX: usize = 4096;
/// The longest function name kept from a backtrace, in bytes.
const FRAME_MAX: usize = 300;
/// Panic records written by one process: a command that panics again and again (the engine
/// catches it and goes on) must not fill the disk.
const PANIC_RECORDS_MAX: usize = 20;
/// The commit of the build, set by whoever builds it in `TICAD_COMMIT`.
const COMMIT: &str = match option_env!("TICAD_COMMIT") {
    Some(c) => c,
    None => "unknown",
};

/// Everything that needs the heap, prepared before any crash.
struct Setup {
    dirs: Vec<Vec<u8>>,
    dir: Vec<u8>,
    os_release: String,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static SIGNAL_RECORD: Mutex<[u8; PATH_MAX + RECORD_MAX]> = Mutex::new([0; PATH_MAX + RECORD_MAX]);
static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
static PANICS: AtomicUsize = AtomicUsize::new(0);

/// Installs the panic hook and the fatal-signal handler. Call once, first thing in `main`.
pub fn install() {
    let Some(dir) = ticad_platform::state_dir().map(|d| d.join("ticad").join("crashes")) else { return };
    let setup = Setup { dirs: os::dir_chain(&dir), dir: dir.as_os_str().as_encoded_bytes().to_vec(), os_release: os::os_release() };
    if SETUP.set(setup).is_err() {
        return;
    }
    os::prepare_backtrace();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record_panic();
        previous(info);
    }));
    os::install_fatal_signal_handler(record_signal);
}

/// The parts of a record that differ from crash to crash.
struct Crash<'a> {
    kind: &'a str,
    signal: Option<&'a str>,
    time_ms: u64,
    thread: &'a str,
    frames: Frames<'a>,
}

enum Frames<'a> {
    /// Function names, from a panic.
    Names(&'a [&'a str]),
    /// Offsets in the executable, `None` outside it.
    Offsets(&'a [Option<usize>]),
}

/// A fixed buffer being filled; what does not fit is dropped.
struct Out<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl Out<'_> {
    fn put(&mut self, s: &str) {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
    }

    fn number(&mut self, mut n: u64, radix: u64) {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        loop {
            at -= 1;
            digits[at] = b"0123456789abcdef"[(n % radix) as usize];
            n /= radix;
            if n == 0 {
                break;
            }
        }
        self.put(std::str::from_utf8(&digits[at..]).unwrap_or(""));
    }

    /// `s` as the inside of a JSON string.
    fn escaped(&mut self, s: &str) {
        for c in s.chars() {
            match c {
                '"' => self.put("\\\""),
                '\\' => self.put("\\\\"),
                c if c < ' ' => self.put(" "),
                c => self.put(c.encode_utf8(&mut [0; 4])),
            }
        }
    }

    fn string(&mut self, s: &str) {
        self.put("\"");
        self.escaped(s);
        self.put("\"");
    }

    fn offset(&mut self, frame: Option<usize>) {
        match frame {
            Some(a) => {
                self.put("ticad+0x");
                self.number(a as u64, 16);
            }
            None => self.put("?"),
        }
    }
}

/// Formats the JSON form into `buf`; returns its length.
fn json(crash: &Crash, os_release: &str, buf: &mut [u8]) -> usize {
    let mut o = Out { buf, len: 0 };
    let mut gpu = [0; os::TEXT_MAX];
    let gpu = os::gpu(&mut gpu);
    o.put("{\n  \"schema\": 1,\n  \"kind\": ");
    o.string(crash.kind);
    o.put(",\n  \"signal\": ");
    match crash.signal {
        Some(s) => o.string(s),
        None => o.put("null"),
    }
    o.put(",\n  \"time_unix_ms\": ");
    o.number(crash.time_ms, 10);
    o.put(",\n  \"ticad\": {\"version\": ");
    o.string(env!("CARGO_PKG_VERSION"));
    o.put(", \"commit\": ");
    o.string(COMMIT);
    o.put("},\n  \"platform\": {\"os\": ");
    o.string(std::env::consts::OS);
    o.put(", \"arch\": ");
    o.string(std::env::consts::ARCH);
    o.put(", \"os_release\": ");
    o.string(os_release);
    o.put(", \"gpu\": ");
    if gpu.is_empty() { o.put("null") } else { o.string(gpu) }
    o.put("},\n  \"thread\": ");
    o.string(crash.thread);
    o.put(",\n  \"backtrace\": [");
    let mut sep = "\n    ";
    match crash.frames {
        Frames::Names(names) => {
            for name in names {
                o.put(sep);
                o.string(name);
                sep = ",\n    ";
            }
        }
        Frames::Offsets(offsets) => {
            for &frame in offsets {
                o.put(sep);
                o.put("\"");
                o.offset(frame);
                o.put("\"");
                sep = ",\n    ";
            }
        }
    }
    o.put("\n  ],\n  \"commands\": [");
    let mut sep = "\n    ";
    os::for_each_recent_command(|id| {
        o.put(sep);
        o.string(public_id(id));
        sep = ",\n    ";
    });
    o.put("\n  ]\n}\n");
    o.len
}

/// Formats the readable text form into `buf`; returns its length.
fn text(crash: &Crash, os_release: &str, buf: &mut [u8]) -> usize {
    let mut o = Out { buf, len: 0 };
    let mut gpu = [0; os::TEXT_MAX];
    let gpu = os::gpu(&mut gpu);
    o.put("ticad crash report\nkind: ");
    o.put(crash.kind);
    o.put("\nsignal: ");
    o.put(crash.signal.unwrap_or("none"));
    o.put("\ntime (Unix ms): ");
    o.number(crash.time_ms, 10);
    o.put("\nversion: ");
    o.put(env!("CARGO_PKG_VERSION"));
    o.put("\ncommit: ");
    o.put(COMMIT);
    o.put("\nplatform: ");
    o.put(std::env::consts::OS);
    o.put(" ");
    o.put(std::env::consts::ARCH);
    o.put(", release ");
    o.put(os_release);
    o.put("\ngpu: ");
    o.put(if gpu.is_empty() { "unknown" } else { gpu });
    o.put("\nthread: ");
    o.put(crash.thread);
    o.put("\n\nbacktrace:\n");
    match crash.frames {
        Frames::Names(names) => {
            for name in names {
                o.put("  ");
                o.put(name);
                o.put("\n");
            }
        }
        Frames::Offsets(offsets) => {
            for &frame in offsets {
                o.put("  ");
                o.offset(frame);
                o.put("\n");
            }
        }
    }
    o.put("\nrecent commands (oldest first):\n");
    os::for_each_recent_command(|id| {
        o.put("  ");
        o.put(public_id(id));
        o.put("\n");
    });
    o.len
}

/// A plugin chooses its command names, which can name a project or a board, so they are left out.
fn public_id(id: &str) -> &str {
    if id.starts_with("plugin.") && id != "plugin.list" && id != "plugin.reload" { "plugin.*" } else { id }
}

/// Writes both forms of the record. Uses no heap, so the signal handler can call it.
/// `scratch` holds the path and the content, so that neither is on the small signal stack.
fn write(setup: &Setup, crash: &Crash, sequence: usize, scratch: &mut [u8]) {
    let (path, buf) = scratch.split_at_mut(PATH_MAX);
    os::create_dirs(&setup.dirs);
    for (extension, format) in [(".json\0", json as fn(&Crash, &str, &mut [u8]) -> usize), (".txt\0", text)] {
        let mut p = Out { buf: &mut *path, len: 0 };
        if setup.dir.len() + 80 > PATH_MAX {
            return;
        }
        p.buf[..setup.dir.len()].copy_from_slice(&setup.dir);
        p.len = setup.dir.len();
        p.put("/crash-");
        p.number(crash.time_ms, 10);
        p.put("-");
        p.number(u64::from(std::process::id()), 10);
        p.put("-");
        p.number(sequence as u64, 10);
        p.put(extension);
        let n = p.len;
        let len = format(crash, &setup.os_release, buf);
        os::write_file(&path[..n], &buf[..len]);
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The function names of a printed backtrace, without the source locations, which hold paths.
fn function_names(backtrace: &str) -> Vec<&str> {
    backtrace
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("at "))
        .map(|l| match l.split_once(": ") {
            Some((n, name)) if n.bytes().all(|b| b.is_ascii_digit()) => name,
            _ => l,
        })
        .map(|name| {
            if name.contains(['/', '\\']) {
                return "<redacted>";
            }
            let mut end = name.len().min(FRAME_MAX);
            while !name.is_char_boundary(end) {
                end -= 1;
            }
            &name[..end]
        })
        .take(os::MAX_FRAMES)
        .collect()
}

/// The panic hook's work. Failures are ignored: a panic here would abort the process.
fn record_panic() {
    let Some(setup) = SETUP.get() else { return };
    if PANICS.fetch_add(1, Relaxed) >= PANIC_RECORDS_MAX {
        return;
    }
    let printed = std::backtrace::Backtrace::force_capture().to_string();
    let mut names = function_names(&printed);
    // The frames of the capture and of the hook itself come before the panic machinery.
    if let Some(at) = names.iter().position(|n| n.contains("rust_begin_unwind") || n.contains("begin_panic_handler")) {
        names.drain(..at);
    }
    let mut offsets = [None; os::MAX_FRAMES];
    // A stripped program has no Rust names; offsets can still be looked up in an unstripped build.
    let frames = if !names.iter().any(|n| n.contains("::")) {
        let n = os::raw_backtrace(&mut offsets);
        Frames::Offsets(&offsets[..n])
    } else {
        Frames::Names(&names)
    };
    let thread = std::thread::current();
    let crash = Crash { kind: "panic", signal: None, time_ms: now_ms(), thread: thread.name().unwrap_or("unnamed"), frames };
    write(setup, &crash, SEQUENCE.fetch_add(1, Relaxed), &mut vec![0; PATH_MAX + RECORD_MAX]);
}

/// The fatal-signal handler's work: no heap, no lock that could be waited for.
fn record_signal(signal: &'static str) {
    let Some(setup) = SETUP.get() else { return };
    let Ok(mut buf) = SIGNAL_RECORD.try_lock() else { return };
    let mut name = [0; 64];
    let thread = os::current_thread_name(&mut name);
    let sequence = SEQUENCE.fetch_add(1, Relaxed);
    let mut crash = Crash { kind: "signal", signal: Some(signal), time_ms: now_ms(), thread, frames: Frames::Offsets(&[]) };
    // Written once without the backtrace: unwinding is not safe in every state of a crashed
    // process, and the record must exist whatever happens next.
    write(setup, &crash, sequence, &mut *buf);
    os::die_after(5);
    let mut offsets = [None; os::MAX_FRAMES];
    let n = os::raw_backtrace(&mut offsets);
    crash.frames = Frames::Offsets(&offsets[..n]);
    write(setup, &crash, sequence, &mut *buf);
    os::die_after(0);
}

/// `ticad debug crash KIND [BOARD COMMAND_ID [name=value ...]]`: crashes on purpose, after
/// running a command, for the tests of this module. Not in the usage text.
pub fn test_hook(args: &[String]) {
    let mut engine = args.get(1).map(|board| {
        let mut e = crate::open(board, true);
        if let Some(id) = args.get(2) {
            let mut params = ticad_engine::command::Params::new();
            for (name, value) in args[3..].iter().filter_map(|a| a.split_once('=')) {
                params = params.text(name, value);
            }
            let reply = e.invoke(id, params);
            let _ = writeln!(std::io::stdout(), "{}", reply.text);
            e.flush_journal();
        }
        e
    });
    match args.first().map(String::as_str) {
        Some("panic") => panic!("test panic with a path /home/someone/secret.kicad_pcb"),
        Some("worker") => {
            let worker = std::thread::Builder::new().name("crash-test-worker".into()).spawn(|| panic!("test panic on a worker"));
            let _ = worker.map(|w| w.join());
        }
        Some("segv") => os::fault_for_test(),
        Some("abort") => std::process::abort(),
        Some("overflow") => {
            let _ = writeln!(std::io::stdout(), "{}", overflow(0));
        }
        _ => {}
    }
    if let Some(e) = engine.as_mut() {
        e.flush_journal();
    }
}

#[allow(unconditional_recursion)]
fn overflow(depth: u64) -> u64 {
    let frame = std::hint::black_box([depth; 64]);
    overflow(depth + 1) + frame[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backtrace_keeps_names_and_drops_locations() {
        let printed = "   0: a::b\n             at /home/x/src/a.rs:1:2\n   1: <T as c::D>::e\n      f::{{closure}}\n   2: /lib/x\n";
        assert_eq!(function_names(printed), ["a::b", "<T as c::D>::e", "f::{{closure}}", "<redacted>"]);
    }

    #[test]
    fn plugin_command_names_are_left_out() {
        assert_eq!(public_id("plugin.acme_board.fix"), "plugin.*");
        assert_eq!(public_id("plugin.reload"), "plugin.reload");
        assert_eq!(public_id("place.move"), "place.move");
    }
}
