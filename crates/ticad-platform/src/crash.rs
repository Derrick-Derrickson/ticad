//! What a crash handler needs from the operating system (T5.010, REQ_UI_274): fatal-signal
//! handling, file writes that are safe inside a signal handler, and the few facts the running
//! program leaves behind for the record (recent command IDs, the graphics adapter).
//!
//! Everything a signal handler calls here uses no heap and takes no lock.

use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering::Relaxed};

/// How many command IDs are kept.
pub const RECENT_COMMANDS: usize = 50;
/// The longest command ID or adapter summary kept, in bytes.
pub const TEXT_MAX: usize = 200;
/// The most stack frames captured.
pub const MAX_FRAMES: usize = 64;

/// A short text that can be replaced by one thread and read by a signal handler.
struct Slot {
    len: AtomicUsize,
    bytes: [AtomicU8; TEXT_MAX],
}

impl Slot {
    const fn new() -> Slot {
        Slot { len: AtomicUsize::new(0), bytes: [const { AtomicU8::new(0) }; TEXT_MAX] }
    }

    fn set(&self, text: &str) {
        let mut n = text.len().min(TEXT_MAX);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        self.len.store(0, Relaxed);
        for (slot, b) in self.bytes.iter().zip(&text.as_bytes()[..n]) {
            slot.store(*b, Relaxed);
        }
        self.len.store(n, Relaxed);
    }

    fn get<'a>(&self, buf: &'a mut [u8; TEXT_MAX]) -> &'a str {
        let n = self.len.load(Relaxed).min(TEXT_MAX);
        for (out, slot) in buf.iter_mut().zip(&self.bytes[..n]) {
            *out = slot.load(Relaxed);
        }
        // A concurrent `set` can leave a mix of two texts; keep what is still valid UTF-8.
        match std::str::from_utf8(&buf[..n]) {
            Ok(s) => s,
            Err(e) => std::str::from_utf8(&buf[..e.valid_up_to()]).unwrap_or(""),
        }
    }
}

static COMMANDS: [Slot; RECENT_COMMANDS] = [const { Slot::new() }; RECENT_COMMANDS];
static COMMAND_COUNT: AtomicU64 = AtomicU64::new(0);
static GPU: Slot = Slot::new();

/// Records that the command `id` is about to run. Pass the ID only, never its parameters.
pub fn note_command(id: &str) {
    let n = COMMAND_COUNT.fetch_add(1, Relaxed);
    COMMANDS[(n % RECENT_COMMANDS as u64) as usize].set(id);
}

/// Calls `f` with each recorded command ID, oldest first.
pub fn for_each_recent_command(mut f: impl FnMut(&str)) {
    let count = COMMAND_COUNT.load(Relaxed);
    let mut buf = [0; TEXT_MAX];
    for n in count.saturating_sub(RECENT_COMMANDS as u64)..count {
        f(COMMANDS[(n % RECENT_COMMANDS as u64) as usize].get(&mut buf));
    }
}

/// Records the graphics adapter, driver and API in use.
pub fn set_gpu(summary: &str) {
    GPU.set(summary);
}

/// The recorded graphics summary, empty when no device was opened.
pub fn gpu(buf: &mut [u8; TEXT_MAX]) -> &str {
    GPU.get(buf)
}

/// Release of the operating system kernel (not the host name); empty where unknown.
pub fn os_release() -> String {
    #[cfg(unix)]
    // SAFETY: uname fills the zeroed struct with NUL-terminated strings.
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) == 0 {
            return std::ffi::CStr::from_ptr(u.release.as_ptr()).to_string_lossy().into_owned();
        }
    }
    String::new()
}

/// Name of the calling thread as the system knows it ("main" for the first thread), written into
/// `buf`. Safe in a signal handler.
pub fn current_thread_name(buf: &mut [u8; 64]) -> &str {
    #[cfg(target_os = "linux")]
    // SAFETY: PR_GET_NAME writes at most 16 bytes, NUL included, into `buf`.
    let n = unsafe {
        if libc::syscall(libc::SYS_gettid) == libc::c_long::from(libc::getpid()) {
            buf[..4].copy_from_slice(b"main");
            4
        } else if libc::prctl(libc::PR_GET_NAME, buf.as_mut_ptr()) == 0 {
            buf.iter().position(|&b| b == 0).unwrap_or(0)
        } else {
            0
        }
    };
    #[cfg(not(target_os = "linux"))]
    let n = 0;
    std::str::from_utf8(&buf[..n]).unwrap_or("")
}

/// Creates each directory named in `dirs` (NUL-terminated paths, parents first) that does not
/// exist, readable by the owner only. Safe in a signal handler on Unix.
pub fn create_dirs(dirs: &[Vec<u8>]) {
    for d in dirs {
        if d.last() != Some(&0) {
            continue;
        }
        #[cfg(unix)]
        // SAFETY: `d` is NUL-terminated.
        unsafe {
            libc::mkdir(d.as_ptr().cast(), 0o700);
        }
        #[cfg(not(unix))]
        if let Ok(s) = std::str::from_utf8(&d[..d.len() - 1]) {
            let _ = std::fs::create_dir(s);
        }
    }
}

/// Writes `data` to the file at `path` (NUL-terminated), replacing it, readable by the owner
/// only. Safe in a signal handler on Unix.
pub fn write_file(path: &[u8], data: &[u8]) -> bool {
    if path.last() != Some(&0) {
        return false;
    }
    #[cfg(unix)]
    // SAFETY: `path` is NUL-terminated; each write reads only the rest of `data`.
    unsafe {
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC;
        let fd = libc::open(path.as_ptr().cast(), flags, 0o600 as libc::c_uint);
        if fd < 0 {
            return false;
        }
        let mut rest = data;
        while !rest.is_empty() {
            let n = libc::write(fd, rest.as_ptr().cast(), rest.len());
            if n <= 0 {
                break;
            }
            rest = &rest[n as usize..];
        }
        libc::close(fd);
        rest.is_empty()
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(&path[..path.len() - 1]).is_ok_and(|p| std::fs::write(Path::new(p), data).is_ok())
    }
}

/// The NUL-terminated form of every ancestor of `dir` and of `dir` itself, parents first: the
/// argument of [`create_dirs`], built while the heap may still be used.
pub fn dir_chain(dir: &Path) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = dir
        .ancestors()
        .filter(|p| p.parent().is_some())
        .map(|p| {
            let mut b = p.as_os_str().as_encoded_bytes().to_vec();
            b.push(0);
            b
        })
        .collect();
    out.reverse();
    out
}

/// Address range of the running executable, so that frames are recorded as offsets into it and
/// no library path is ever written. Set by [`prepare_backtrace`].
#[cfg(all(target_os = "linux", target_env = "gnu"))]
static EXE_START: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_os = "linux", target_env = "gnu"))]
static EXE_END: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_os = "linux", target_env = "gnu"))]
static EXE_BIAS: AtomicUsize = AtomicUsize::new(0);

/// Does the work of [`raw_backtrace`] that is not safe in a signal handler: finds the
/// executable's addresses and loads the unwinder.
pub fn prepare_backtrace() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: the callback reads the program headers the loader describes and stores integers.
    unsafe {
        unsafe extern "C" fn first(info: *mut libc::dl_phdr_info, _: libc::size_t, _: *mut libc::c_void) -> libc::c_int {
            // SAFETY: dl_iterate_phdr passes a valid info with `dlpi_phnum` headers.
            let (bias, headers) = unsafe { ((*info).dlpi_addr as usize, std::slice::from_raw_parts((*info).dlpi_phdr, (*info).dlpi_phnum as usize)) };
            let loads = || headers.iter().filter(|h| h.p_type == libc::PT_LOAD);
            EXE_BIAS.store(bias, Relaxed);
            EXE_START.store(bias + loads().map(|h| h.p_vaddr as usize).min().unwrap_or(0), Relaxed);
            EXE_END.store(bias + loads().map(|h| (h.p_vaddr + h.p_memsz) as usize).max().unwrap_or(0), Relaxed);
            1 // the first object is the executable
        }
        libc::dl_iterate_phdr(Some(first), std::ptr::null_mut());
    }
    raw_backtrace(&mut [None; MAX_FRAMES]);
}

/// Captures the calling thread's stack into `out`: for each frame the offset in the executable,
/// or `None` for code outside it. Returns the number of frames; 0 where unsupported.
pub fn raw_backtrace(out: &mut [Option<usize>; MAX_FRAMES]) -> usize {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let mut frames = [std::ptr::null_mut::<libc::c_void>(); MAX_FRAMES];
        // Not formally async-signal-safe: `prepare_backtrace` loads the unwinder beforehand, and
        // the signal handler writes its record before calling this, under an alarm.
        // SAFETY: backtrace writes at most MAX_FRAMES pointers into `frames`.
        let n = unsafe { libc::backtrace(frames.as_mut_ptr(), MAX_FRAMES as libc::c_int) }.max(0) as usize;
        let (start, end, bias) = (EXE_START.load(Relaxed), EXE_END.load(Relaxed), EXE_BIAS.load(Relaxed));
        for (o, f) in out.iter_mut().zip(&frames[..n]) {
            let a = *f as usize;
            *o = (start..end).contains(&a).then(|| a - bias);
        }
        n
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        let _ = out;
        0
    }
}

/// Whether this platform has the fatal signals [`install_fatal_signal_handler`] records.
pub const FATAL_SIGNALS: bool = cfg!(unix);

/// Whether [`raw_backtrace`] captures frames here.
pub const RAW_BACKTRACE: bool = cfg!(all(target_os = "linux", target_env = "gnu"));

/// Whether [`current_thread_name`] knows the name here.
pub const THREAD_NAMES: bool = cfg!(target_os = "linux");

/// The number of the signal that ended a process, for tests of the handler.
pub fn ending_signal(status: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(&status)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// The handler given to [`install_fatal_signal_handler`], as an address.
static HANDLER: AtomicUsize = AtomicUsize::new(0);

#[cfg(unix)]
mod signals {
    use super::*;
    use std::cell::UnsafeCell;
    use std::mem::MaybeUninit;
    use std::sync::atomic::{AtomicBool, Ordering};

    const FATAL: [(libc::c_int, &str); 5] = [
        (libc::SIGSEGV, "SIGSEGV"),
        (libc::SIGBUS, "SIGBUS"),
        (libc::SIGILL, "SIGILL"),
        (libc::SIGFPE, "SIGFPE"),
        (libc::SIGABRT, "SIGABRT"),
    ];

    struct Previous(UnsafeCell<[MaybeUninit<libc::sigaction>; FATAL.len()]>);
    // SAFETY: written once, before the handler that reads it is installed.
    unsafe impl Sync for Previous {}
    static PREVIOUS: Previous = Previous(UnsafeCell::new([MaybeUninit::zeroed(); FATAL.len()]));
    static BUSY: AtomicBool = AtomicBool::new(false);

    extern "C" fn on_signal(sig: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
        let Some(i) = FATAL.iter().position(|f| f.0 == sig) else { return };
        // std aborts from its stack-overflow report, on the small signal stack: the SIGSEGV is
        // already recorded, and what is left of that stack would not hold a second record.
        let already_recorded = sig == libc::SIGABRT && on_alternate_stack();
        if already_recorded {
            // Nothing to write.
        } else if BUSY.swap(true, Ordering::SeqCst) {
            // Another thread is writing its record: give it time before the process dies.
            // SAFETY: sleep is async-signal-safe.
            unsafe { libc::sleep(2) };
        } else {
            let f = HANDLER.load(Ordering::SeqCst);
            if f != 0 {
                // SAFETY: HANDLER holds only values stored from a `fn(&'static str)`.
                let f: fn(&'static str) = unsafe { std::mem::transmute::<usize, fn(&'static str)>(f) };
                f(FATAL[i].1);
            }
            BUSY.store(false, Ordering::SeqCst);
        }
        // SAFETY: restores the action saved for this signal (std's stack-overflow report, or the
        // default), then lets it act: a fault happens again on return; a signal that was sent
        // (kill, abort) is raised again. All of these calls are async-signal-safe.
        unsafe {
            libc::sigaction(sig, (*PREVIOUS.0.get())[i].as_ptr(), std::ptr::null_mut());
            if sig == libc::SIGABRT || info.is_null() || (*info).si_code <= 0 {
                libc::raise(sig);
            }
        }
    }

    fn on_alternate_stack() -> bool {
        // SAFETY: with no new stack, sigaltstack only fills `now`.
        unsafe {
            let mut now: libc::stack_t = std::mem::zeroed();
            libc::sigaltstack(std::ptr::null(), &mut now) == 0 && now.ss_flags & libc::SS_ONSTACK != 0
        }
    }

    pub(super) fn install() {
        // SAFETY: each sigaction struct is zeroed and then filled; the old action is stored before
        // the new one can run.
        unsafe {
            for (i, (sig, _)) in FATAL.iter().enumerate() {
                libc::sigaction(*sig, std::ptr::null(), (*PREVIOUS.0.get())[i].as_mut_ptr());
                let mut act: libc::sigaction = std::mem::zeroed();
                act.sa_sigaction = on_signal as *const () as usize;
                // A fault runs on the alternate stack std gives each thread, so a stack overflow
                // is recorded. abort() runs on the thread's own stack, which has more room.
                act.sa_flags = libc::SA_SIGINFO;
                if *sig != libc::SIGABRT {
                    act.sa_flags |= libc::SA_ONSTACK;
                }
                libc::sigemptyset(&mut act.sa_mask);
                libc::sigaction(*sig, &act, std::ptr::null_mut());
            }
        }
    }
}

/// Calls `handler` with the signal's name when the process receives a fatal signal; the previous
/// action of that signal then runs, so the process still dies of it. `handler` runs inside the
/// signal handler and must be async-signal-safe. Call once. Does nothing on platforms without
/// signals.
pub fn install_fatal_signal_handler(handler: fn(&'static str)) {
    let first = HANDLER.swap(handler as usize, Relaxed) == 0;
    #[cfg(unix)]
    if first {
        signals::install();
    }
    #[cfg(not(unix))]
    let _ = first;
}

/// Ends the process with `SIGALRM` after `seconds` unless it has ended before: a bound on work
/// in a signal handler that could block. Zero seconds removes the bound, which the handler must
/// do before it returns: a process that survives the signal must not be killed later. Safe in a
/// signal handler.
pub fn die_after(seconds: u32) {
    #[cfg(unix)]
    // SAFETY: signal and alarm are async-signal-safe.
    unsafe {
        libc::signal(libc::SIGALRM, libc::SIG_DFL);
        libc::alarm(seconds);
    }
    #[cfg(not(unix))]
    let _ = seconds;
}

/// Reads an unmapped address, for tests of the fatal-signal handler.
pub fn fault_for_test() {
    #[cfg(unix)]
    // SAFETY: deliberately not safe: the read faults and the process ends.
    unsafe {
        std::ptr::read_volatile(std::hint::black_box(8 as *const u8));
    }
    std::process::abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    // Relies on the global ring: no other test in this crate may call `note_command`, since tests
    // run in parallel.
    #[test]
    fn keeps_the_last_commands_in_order() {
        for i in 0..RECENT_COMMANDS + 3 {
            note_command(&format!("test.c{i}"));
        }
        let mut seen = Vec::new();
        for_each_recent_command(|c| seen.push(c.to_owned()));
        assert_eq!(seen.len(), RECENT_COMMANDS);
        assert_eq!(seen[0], "test.c3");
        assert_eq!(seen[RECENT_COMMANDS - 1], format!("test.c{}", RECENT_COMMANDS + 2));
    }

    #[test]
    fn long_text_is_cut_at_a_character_boundary() {
        let slot = Slot::new();
        slot.set(&format!("{}é", "a".repeat(TEXT_MAX - 1)));
        assert_eq!(slot.get(&mut [0; TEXT_MAX]), "a".repeat(TEXT_MAX - 1));
    }
}
