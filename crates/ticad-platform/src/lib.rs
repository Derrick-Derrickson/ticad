//! Platform layer: the only place operating-system-specific code lives (REQ_UI_258).
//! The public interface is platform neutral; `scripts/platform_lint.py` keeps other crates
//! from using OS-specific APIs.

pub mod crash;

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

fn home() -> Option<PathBuf> {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE"))
}

/// Names of the operating system and CPU architecture this build targets, for reports.
pub const OS: &str = std::env::consts::OS;
pub const ARCH: &str = std::env::consts::ARCH;

/// Variables that move a child process's home, data and configuration directories under `home`,
/// so that it never writes into the real ones.
pub fn isolated_user_env(home: &std::path::Path) -> [(&'static str, PathBuf); 7] {
    [
        ("HOME", home.to_path_buf()),
        ("XDG_DATA_HOME", home.join("data")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_STATE_HOME", home.join("state")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("LOCALAPPDATA", home.join("data")),
        ("APPDATA", home.join("config")),
    ]
}

/// Per-user configuration directory of the platform (not specific to ticad).
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        env_dir("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))
    }
}

/// Per-user cache directory of the platform.
pub fn cache_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches"))
    } else {
        env_dir("XDG_CACHE_HOME").or_else(|| home().map(|h| h.join(".cache")))
    }
}

/// Per-user data directory of the platform.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        env_dir("XDG_DATA_HOME").or_else(|| home().map(|h| h.join(".local/share")))
    }
}

/// The user's documents folder. On Linux it is the one `xdg-user-dirs` names, else `~/Documents`.
pub fn documents_dir() -> Option<PathBuf> {
    let home = home()?;
    if cfg!(any(windows, target_os = "macos")) {
        return Some(home.join("Documents"));
    }
    let named = env_dir("XDG_DOCUMENTS_DIR").or_else(|| {
        let text = std::fs::read_to_string(config_dir()?.join("user-dirs.dirs")).ok()?;
        parse_user_dir(&text, "XDG_DOCUMENTS_DIR", &home)
    });
    Some(named.unwrap_or_else(|| home.join("Documents")))
}

/// The folder `key` names in the text of `user-dirs.dirs` (`KEY="$HOME/..."` or an absolute path).
fn parse_user_dir(text: &str, key: &str, home: &std::path::Path) -> Option<PathBuf> {
    let value = text.lines().filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=')).next_back()?;
    let value = value.trim().trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
    }
}

/// Per-user state directory of the platform: data that persists between runs but is not the
/// user's work, such as logs and crash records.
pub fn state_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        env_dir("XDG_STATE_HOME").or_else(|| home().map(|h| h.join(".local/state")))
    }
}

/// System-wide data directories of the platform, most specific first (not checked for existence).
pub fn system_data_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        env_dir("PROGRAMDATA").into_iter().collect()
    } else if cfg!(target_os = "macos") {
        vec!["/Library/Application Support".into()]
    } else {
        vec!["/usr/local/share".into(), "/usr/share".into()]
    }
}

/// Asks the desktop to open a local file with the application the user chose for its type. The
/// path must be absolute, so the opener cannot take it for an option or a URL.
pub fn open_path(path: &std::path::Path) -> std::io::Result<()> {
    let mut child = open_command(path)?.spawn()?;
    // Collect the opener when it exits, without waiting for it here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn open_command(path: &std::path::Path) -> std::io::Result<std::process::Command> {
    if !path.is_absolute() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "path is not absolute"));
    }
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(program);
    // Rebuilt from its parts for native separators: `explorer` does not accept `/`.
    command.arg(path.components().collect::<PathBuf>()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    Ok(command)
}

/// Sends one desktop notification and returns without waiting for it. An error where the
/// platform has no command for it or the command is not installed.
pub fn notify_desktop(title: &str, body: &str) -> std::io::Result<()> {
    let mut child = notify_command(title, body)?.spawn()?;
    // Collect the sender when it exits, without waiting for it here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The title and body are arguments of the command, never part of a script.
fn notify_command(title: &str, body: &str) -> std::io::Result<std::process::Command> {
    use std::process::{Command, Stdio};
    if cfg!(windows) {
        return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no notification command"));
    }
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        c.args(["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)", "-e", "end run"]);
        c
    } else {
        let mut c = Command::new("notify-send");
        c.arg("--app-name=ticad");
        c
    };
    command.arg("--").arg(title).arg(body).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(command)
}

/// Directories searched for system fonts, existing ones only.
pub fn system_font_dirs() -> Vec<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(w) = env_dir("SystemRoot") {
            c.push(w.join("Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        c.push("/System/Library/Fonts".into());
        c.push("/Library/Fonts".into());
        if let Some(h) = home() {
            c.push(h.join("Library/Fonts"));
        }
    } else {
        c.push("/usr/share/fonts".into());
        c.push("/usr/local/share/fonts".into());
        if let Some(d) = data_dir() {
            c.push(d.join("fonts"));
        }
        if let Some(h) = home() {
            c.push(h.join(".fonts"));
        }
    }
    c.retain(|p| p.is_dir());
    c
}

/// Where an installed KiCad keeps its footprint libraries by default (not checked for existence).
pub fn kicad_footprint_dir() -> PathBuf {
    // The Windows directory is named after the version: 10.0, the one this release targets.
    if cfg!(windows) {
        env_dir("ProgramFiles")
            .unwrap_or_else(|| r"C:\Program Files".into())
            .join(r"KiCad\10.0\share\kicad\footprints")
    } else if cfg!(target_os = "macos") {
        "/Applications/KiCad/KiCad.app/Contents/SharedSupport/footprints".into()
    } else {
        "/usr/share/kicad/footprints".into()
    }
}

/// Where an installed KiCad keeps its 3D models by default (not checked for existence).
pub fn kicad_3dmodel_dir() -> PathBuf {
    let footprints = kicad_footprint_dir();
    footprints.with_file_name("3dmodels")
}

/// Where the system's OpenCASCADE headers are by default (not checked for existence). Only the
/// Linux packages have a fixed place; other systems get the same path and set `OCCT_INCLUDE_DIR`.
pub fn occt_include_dir() -> PathBuf {
    "/usr/include/opencascade".into()
}

/// The manifest of the software Vulkan driver (lavapipe) where the system installs one.
pub fn software_vulkan_icd() -> Option<&'static str> {
    let path = "/usr/share/vulkan/icd.d/lvp_icd.json";
    (cfg!(target_os = "linux") && std::path::Path::new(path).exists()).then_some(path)
}

// The Linux process table. Elsewhere `/proc` does not exist, so the lists are empty and the
// reads return `None`.

fn numbered_entries(dir: &str) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect()
}

/// Ids of the running processes.
pub fn process_ids() -> Vec<u32> {
    numbered_entries("/proc")
}

/// Ids of the threads of process `pid`.
pub fn thread_ids(pid: u32) -> Vec<u32> {
    numbered_entries(&format!("/proc/{pid}/task"))
}

/// Status line of process `pid`, in the format of Linux's `/proc/<pid>/stat`.
pub fn process_stat(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()
}

/// Status line of thread `tid` of process `pid`, in the same format.
pub fn thread_stat(pid: u32, tid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/stat")).ok()
}

/// System-wide CPU counters, in the format of Linux's `/proc/stat`.
pub fn system_stat() -> Option<String> {
    std::fs::read_to_string("/proc/stat").ok()
}

/// The Vulkan version (major, minor, patch) of `adapter`; `None` when it is not a Vulkan adapter.
#[cfg(all(feature = "gpu", not(target_arch = "wasm32"), not(target_vendor = "apple")))]
pub fn vulkan_api_version(adapter: &wgpu::Adapter) -> Option<(u32, u32, u32)> {
    // SAFETY: `as_hal` only borrows the HAL adapter for the duration of the guard;
    // we only read its immutable physical device properties.
    let hal_adapter = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let v = hal_adapter.physical_device_capabilities().properties().api_version;
    Some(((v >> 22) & 0x7f, (v >> 12) & 0x3ff, v & 0xfff))
}

/// Apple systems and the web have no Vulkan back-end in this build.
#[cfg(all(feature = "gpu", any(target_arch = "wasm32", target_vendor = "apple")))]
pub fn vulkan_api_version(_adapter: &wgpu::Adapter) -> Option<(u32, u32, u32)> {
    None
}

/// Moves a file or directory to the desktop's trash (the freedesktop trash, the Windows recycle
/// bin, the macOS Trash), from which the user can restore it. An error, with `path` left in place,
/// where there is no usable trash.
pub fn move_to_trash(path: &std::path::Path) -> std::io::Result<()> {
    #[allow(unused_mut)]
    let mut ctx = trash::TrashContext::default();
    // The default asks Finder through a script, which needs a permission prompt.
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx.delete(path).map_err(std::io::Error::other)
}

/// Whether `XDG_DATA_HOME` says where the trash is (the freedesktop trash), so that a test can
/// redirect it away from the user's.
pub fn trash_follows_data_dir() -> bool {
    cfg!(all(unix, not(target_os = "macos")))
}

/// Cores this process may use: the affinity mask, limited by a cgroup CPU quota; at least 1.
pub fn allowed_cores() -> usize {
    let mut n = affinity_cores().unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    if let Some(q) = cgroup_quota_cores() {
        n = n.min(q);
    }
    n.max(1)
}

#[cfg(target_os = "linux")]
fn affinity_cores() -> Option<usize> {
    // SAFETY: sched_getaffinity writes at most size_of::<cpu_set_t> bytes into `set`.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut set) != 0 {
            return None;
        }
        let n = (0..libc::CPU_SETSIZE as usize).filter(|&i| libc::CPU_ISSET(i, &set)).count();
        (n > 0).then_some(n)
    }
}

#[cfg(not(target_os = "linux"))]
fn affinity_cores() -> Option<usize> {
    None
}

/// Parse cgroup v2 `cpu.max` ("max 100000" or "200000 100000") into whole cores, rounded up.
fn parse_cpu_max(text: &str) -> Option<usize> {
    let mut it = text.split_whitespace();
    let quota: u64 = it.next()?.parse().ok()?;
    let period: u64 = it.next()?.parse().ok()?;
    (period > 0 && quota > 0).then(|| quota.div_ceil(period) as usize)
}

// Limitation: only the root cgroup files are read. That is right inside a container with a
// cgroup namespace, but a quota on a nested cgroup (for example a systemd slice on the host)
// is not seen.
fn cgroup_quota_cores() -> Option<usize> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    if let Ok(t) = std::fs::read_to_string("/sys/fs/cgroup/cpu.max") {
        return parse_cpu_max(&t);
    }
    let q: i64 = std::fs::read_to_string("/sys/fs/cgroup/cpu/cpu.cfs_quota_us").ok()?.trim().parse().ok()?;
    let p: i64 = std::fs::read_to_string("/sys/fs/cgroup/cpu/cpu.cfs_period_us").ok()?.trim().parse().ok()?;
    (q > 0 && p > 0).then(|| ((q + p - 1) / p) as usize)
}

/// Lower the scheduling priority of the calling thread (background work) to nice 10, never
/// raising it if the thread is already nicer. Returns whether the thread is now at nice 10 or
/// above; unsupported platforms return false.
pub fn lower_thread_priority() -> bool {
    #[cfg(target_os = "linux")]
    // SAFETY: get/setpriority on the calling thread's kernel id; errno is cleared before
    // getpriority because -1 is a valid return value.
    unsafe {
        const TARGET: libc::c_int = 10;
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        *libc::__errno_location() = 0;
        let cur = libc::getpriority(libc::PRIO_PROCESS, tid);
        if cur == -1 && *libc::__errno_location() != 0 {
            return false;
        }
        cur >= TARGET || libc::setpriority(libc::PRIO_PROCESS, tid, TARGET) == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Denies the calling thread, and every thread or process it starts, the creation of sockets,
/// so that any use of the network (name lookups included) fails. The change cannot be undone:
/// call it on a thread made for the purpose. Tests use it to show that code stays offline.
/// Returns whether the denial is in force; unsupported platforms return false.
pub fn deny_networking_on_this_thread() -> bool {
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    // SAFETY: the two prctl calls change only the calling thread. The kernel copies `program`
    // and `filter` during the second call, while both are still live.
    unsafe {
        let op = |code: u32, jt, jf, k| libc::sock_filter { code: code as u16, jt, jf, k };
        let mut filter = [
            // The system call number is the first field of the data the filter sees.
            op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0, 0),
            op(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, 0, 1, libc::SYS_socket as u32),
            op(libc::BPF_RET | libc::BPF_K, 0, 0, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32),
            op(libc::BPF_RET | libc::BPF_K, 0, 0, libc::SECCOMP_RET_ALLOW),
        ];
        let program = libc::sock_fprog { len: filter.len() as u16, filter: filter.as_mut_ptr() };
        let zero: libc::c_ulong = 0;
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1 as libc::c_ulong, zero, zero, zero) == 0
            && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER as libc::c_ulong, &raw const program) == 0
    }
    #[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
    {
        false
    }
}

/// One logical CPU per physical core, in CPU number order: the first sibling of each
/// (package, core) pair from the CPU topology. Empty where the topology is not readable.
pub fn physical_cpus() -> Vec<usize> {
    #[cfg(target_os = "linux")]
    {
        let Ok(dir) = std::fs::read_dir("/sys/devices/system/cpu") else { return Vec::new() };
        let mut cpus: Vec<usize> = dir
            .filter_map(|e| e.ok()?.file_name().to_str()?.strip_prefix("cpu")?.parse().ok())
            .collect();
        cpus.sort_unstable();
        let mut seen = std::collections::HashSet::new();
        cpus.into_iter()
            .filter(|&c| {
                let topo = format!("/sys/devices/system/cpu/cpu{c}/topology");
                let read = |name: &str| std::fs::read_to_string(format!("{topo}/{name}")).ok();
                match (read("physical_package_id"), read("core_id")) {
                    (Some(p), Some(k)) => seen.insert((p.trim().to_string(), k.trim().to_string())),
                    _ => false,
                }
            })
            .collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// Pins the calling thread to logical CPU `cpu` (Linux). Returns whether the pin was applied.
pub fn pin_current_thread(cpu: usize) -> bool {
    #[cfg(target_os = "linux")]
    // SAFETY: the cpu_set_t is zeroed before CPU_SET writes one bit inside it, and
    // sched_setaffinity reads exactly size_of::<cpu_set_t>() bytes from it.
    unsafe {
        if cpu >= libc::CPU_SETSIZE as usize {
            return false;
        }
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cpu;
        false
    }
}

/// Applies the locale named by the process environment (`LC_ALL`, `LANG`) to the C runtime.
/// Returns the locale's decimal point, or `None` when the locale is not installed or the
/// platform has no such notion. Used by tests that check locale independence.
pub fn apply_environment_locale() -> Option<String> {
    #[cfg(unix)]
    // SAFETY: setlocale gets a valid NUL-terminated string; localeconv returns a pointer to a
    // static struct whose decimal_point is a valid C string, read before any other locale call.
    unsafe {
        if libc::setlocale(libc::LC_ALL, c"".as_ptr()).is_null() {
            return None;
        }
        let lc = libc::localeconv();
        Some(std::ffi::CStr::from_ptr((*lc).decimal_point).to_string_lossy().into_owned())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Flushes all modified data and metadata of `file` to the underlying storage device.
pub fn sync_file(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all()
}

/// Flushes a directory's entries to disk, so a file just renamed into it survives a crash.
/// Where directories cannot be opened for syncing (Windows), this does nothing.
pub fn sync_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        // The parent of a bare file name is the empty path, which means the working directory
        // but cannot be opened.
        let dir = if dir.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            dir
        };
        std::fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Creates `dir` and its missing parents, and lets only the owner into `dir` itself. On Windows
/// the directory keeps the permissions it inherits, which in the user's profile are the user's.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    restrict_to_owner(dir)
}

/// Removes every access to `path` by anyone but its owner (Unix; nothing to do on Windows, see
/// [`create_private_dir`]).
pub fn restrict_to_owner(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path)?;
        let mode = if meta.is_dir() { 0o700 } else { 0o600 };
        if meta.permissions().mode() & 0o777 != mode {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Whether nobody but the owner has access to `path`. Always true on Windows, where this layer
/// does not read access control lists.
pub fn is_owner_only(path: &Path) -> io::Result<bool> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Ok(meta.permissions().mode() & 0o077 == 0)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(true)
    }
}

/// Atomically writes `path`, replacing any file there, with access for the owner only from the
/// moment the file exists.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = private_temp_file(path, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    sync_parent(path)
}

/// Like [`write_private_file`] but never replaces: fails with `AlreadyExists` if `path` is taken.
pub fn create_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = private_temp_file(path, bytes)?;
    // A hard link, unlike a rename, refuses to overwrite.
    let done = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    done?;
    sync_parent(path)
}

/// Writes `bytes` to a new owner-only file beside `path` and returns its name.
fn private_temp_file(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
        match options.open(&tmp) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
                return Ok(tmp);
            }
            // Left behind by an earlier process with the same id.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

fn sync_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => sync_dir(dir),
        _ => sync_dir(Path::new(".")),
    }
}

/// Creates `link` as a symbolic link to the file `target`, for tests. Returns `Ok(false)` where
/// that needs privileges (Windows), so the caller can skip the check.
pub fn symlink_file(target: &Path, link: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)?;
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Ok(false)
    }
}

/// Whether this process may create files in `dir`, asked of the system without writing anything:
/// an error for a directory of another user or on a read-only filesystem. Windows has no such
/// question, so there every directory passes.
pub fn check_dir_writable(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
        // SAFETY: `path` is a NUL-terminated string that lives through the call.
        if unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Takes the owner's write permission on a directory away (`true`) or gives it back (`false`)
/// while group and others keep theirs: not writable to us, though its mode bits do not say
/// read-only, as with another user's directory. For tests. Returns `Ok(false)` where that cannot
/// be had (Windows, or a process that may write anyway, as root may).
pub fn set_dir_owner_write_protected(dir: &std::path::Path, protected: bool) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if protected { 0o575 } else { 0o755 };
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))?;
        Ok(!protected || check_dir_writable(dir).is_err())
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, protected);
        Ok(false)
    }
}

/// Makes a directory refuse (`true`) or accept (`false`) new files, for tests that need a write
/// to fail. Returns `Ok(false)` where the platform has no such permission (Windows), so the
/// caller can skip the check.
pub fn set_dir_write_protected(dir: &std::path::Path, protected: bool) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if protected { 0o555 } else { 0o755 };
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))?;
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, protected);
        Ok(false)
    }
}

/// Opens `url` in the user's desktop browser and returns without waiting for it.
pub fn open_url(url: &str) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let mut child = cmd.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // Reaped off the calling thread, so no zombie is left behind.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The operating system's product name and kernel release, `unknown` where not readable.
pub struct OsInfo {
    pub name: String,
    pub kernel: String,
}

fn output_line(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// The operating system ticad runs on.
pub fn os_info() -> OsInfo {
    let (name, kernel) = if cfg!(windows) {
        (Some("Windows".to_string()), output_line("cmd", &["/C", "ver"]))
    } else if cfg!(target_os = "macos") {
        (output_line("sw_vers", &["-productVersion"]).map(|v| format!("macOS {v}")), output_line("uname", &["-r"]))
    } else {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let name = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_string());
        (name, std::fs::read_to_string("/proc/sys/kernel/osrelease").ok().map(|k| k.trim().to_string()))
    };
    let unknown = || "unknown".to_string();
    OsInfo { name: name.unwrap_or_else(unknown), kernel: kernel.unwrap_or_else(unknown) }
}

/// The names of this user and this host, so that text leaving the machine can be cleared of them.
pub fn private_names() -> Vec<String> {
    let mut names: Vec<String> = ["USER", "LOGNAME", "USERNAME", "HOSTNAME", "COMPUTERNAME"].iter().filter_map(|v| std::env::var(v).ok()).collect();
    names.extend(home().and_then(|h| h.file_name().map(|n| n.to_string_lossy().into_owned())));
    // macOS has no `/proc` and does not export `HOSTNAME`, so ask `hostname` there.
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|h| h.trim().to_string()).or_else(|| output_line("hostname", &[]));
    if let Some(host) = host {
        // Also the short form of `name.domain`.
        names.extend(host.split_once('.').map(|(short, _)| short.to_string()));
        names.push(host);
    }
    names.retain(|n| !n.is_empty());
    names.sort();
    names.dedup();
    names
}

/// Makes `link` a symbolic link to the directory `target`, for tests of what follows links.
/// Returns `Ok(false)` where that needs a privilege (Windows), so the caller can skip the check.
pub fn symlink_dir(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)?;
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Ok(false)
    }
}

/// Initializes `LC_TIME` from the process environment so [`format_local_timestamp`]
/// formats dates and times in the user's locale.
///
/// Must be called once on the main thread during startup before worker threads
/// are spawned, because `setlocale` is not thread-safe under POSIX.
pub fn init_locale_time() {
    #[cfg(unix)]
    {
        // SAFETY: c"" is a valid static NUL-terminated string; only LC_TIME is touched.
        unsafe {
            libc::setlocale(libc::LC_TIME, c"".as_ptr());
        }
    }
}

/// Formats a Unix-epoch timestamp (milliseconds) in the user's locale and local timezone.
///
/// Falls back to UTC `YYYY-MM-DD HH:MM:SS` if platform formatting fails.
pub fn format_local_timestamp(timestamp_ms: u64) -> String {
    let secs = timestamp_ms / 1000;
    #[cfg(unix)]
    {
        if let Ok(t) = libc::time_t::try_from(secs) {
            // SAFETY: `tm` is zeroed before `localtime_r`; `buf` is NUL-terminated by `strftime`
            // when it returns a non-zero length within `buf.len()`.
            unsafe {
                let mut tm: libc::tm = std::mem::zeroed();
                if !libc::localtime_r(&t, &mut tm).is_null() {
                    let mut buf = [0_u8; 128];
                    let written = libc::strftime(
                        buf.as_mut_ptr().cast::<libc::c_char>(),
                        buf.len(),
                        c"%x %X".as_ptr(),
                        &tm,
                    );
                    if written > 0 && written < buf.len() {
                        return String::from_utf8_lossy(&buf[..written]).into_owned();
                    }
                }
            }
        }
    }
    format_utc_fallback(secs)
}

fn format_utc_fallback(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_command_takes_only_absolute_paths() {
        let file = std::env::temp_dir().join("page one.html");
        let command = open_command(&file).expect("absolute path");
        assert_eq!(command.get_args().collect::<Vec<_>>(), [file.as_os_str()]);
        assert!(open_command(std::path::Path::new("https://example.org/")).is_err());
        assert!(open_command(std::path::Path::new("-h")).is_err());
    }

    #[test]
    fn user_dirs_file_names_the_documents_folder() {
        let home = std::path::Path::new("/h");
        let text = "# comment\nXDG_MUSIC_DIR=\"$HOME/Music\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n";
        assert_eq!(parse_user_dir(text, "XDG_DOCUMENTS_DIR", home), Some(home.join("Dokumente")));
        assert_eq!(parse_user_dir("XDG_DOCUMENTS_DIR=\"rel\"", "XDG_DOCUMENTS_DIR", home), None);
        assert_eq!(parse_user_dir("", "XDG_DOCUMENTS_DIR", home), None);
    }

    #[test]
    fn cpu_max_parsing() {
        assert_eq!(parse_cpu_max("max 100000"), None);
        assert_eq!(parse_cpu_max("150000 100000"), Some(2));
        assert_eq!(parse_cpu_max("200000 100000"), Some(2));
        assert_eq!(parse_cpu_max("50000 100000"), Some(1));
        assert_eq!(parse_cpu_max("100000 0"), None);
        assert_eq!(parse_cpu_max(""), None);
    }

    #[test]
    fn sync_dir_accepts_the_parent_of_a_bare_file_name() {
        let parent = std::path::Path::new("board.kicad_pcb").parent().expect("parent");
        sync_dir(parent).expect("sync the working directory");
    }

    #[test]
    fn local_timestamp_is_non_empty_and_utc_fallback_formats_epoch() {
        assert_eq!(format_utc_fallback(0), "1970-01-01 00:00:00");
        assert_eq!(format_utc_fallback(1_768_046_400), "2026-01-10 12:00:00");
        let s = format_local_timestamp(1_768_046_400_000);
        assert!(!s.is_empty());
    }

    #[test]
    fn private_files_are_owner_only_and_create_never_replaces() {
        let dir = std::env::temp_dir().join(format!("ticad-platform-private-{}", std::process::id()));
        create_private_dir(&dir).unwrap();
        let path = dir.join("secret");
        create_private_file(&path, b"one").unwrap();
        assert!(is_owner_only(&path).unwrap() && is_owner_only(&dir).unwrap());
        assert_eq!(create_private_file(&path, b"two").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!is_owner_only(&path).unwrap());
            restrict_to_owner(&path).unwrap();
            assert!(is_owner_only(&path).unwrap());
        }
        write_private_file(&path, b"two").unwrap();
        assert!(is_owner_only(&path).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
