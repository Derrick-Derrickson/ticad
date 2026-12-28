//! The bug-report command (T5.009, REQ_UI_276, ARCH_UI_015): `help.version_info` returns the
//! version block, `help.report_bug` opens a new issue pre-filled with it and offers it to the
//! clipboard. ticad sends nothing itself: the desktop browser does.
//!
//! The block holds no board content, path, host name or user name. A front end with a window
//! reports its graphics adapter and UI scale through [`BugReportHandle`]; without one the adapter is
//! probed on first use, and `help.report_bug` returns the address and opens no browser, so that
//! tl, MCP and agent callers cannot open one on the user's desktop.
//!
//! The commit and build date are those of `TICAD_BUILD_COMMIT` and `TICAD_BUILD_DATE` when the
//! crate was compiled, and `unknown` without them.

use crate::commands::script::PluginState;
use crate::registry::{CommandSpec, Registry};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};

/// The address of the project's issue form, from the package's `repository` field.
pub const ISSUE_URL: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");

/// The longest address opened: GitHub refuses one of about 8,000 characters.
pub const MAX_URL_LEN: usize = 6000;

const MAX_PLUGINS: usize = 20;

type Opener = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

#[derive(Default)]
struct BugReportState {
    opener: Option<Opener>,
    gpu: Option<String>,
    ui_scale: Option<f32>,
    has_window: bool,
    clipboard: Option<String>,
}

/// What the bug-report commands and the front end tell each other.
#[derive(Clone, Default)]
pub struct BugReportHandle(Arc<Mutex<BugReportState>>);

impl BugReportHandle {
    fn state(&self) -> std::sync::MutexGuard<'_, BugReportState> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Replace the desktop browser, for tests.
    pub fn set_opener(&self, opener: impl Fn(&str) -> io::Result<()> + Send + Sync + 'static) {
        self.state().opener = Some(Arc::new(opener));
    }

    /// The `gpu:` line of the adapter the front end renders with.
    pub fn set_gpu(&self, line: &str) {
        let mut s = self.state();
        if s.gpu.as_deref() != Some(line) {
            s.gpu = Some(line.to_string());
        }
    }

    pub fn set_ui_scale(&self, scale: f32) {
        self.state().ui_scale = Some(scale);
    }

    /// Declare a window: its front end drains [`Self::take_clipboard`] onto the system clipboard,
    /// and `help.report_bug` may open the desktop browser.
    pub fn attach_window(&self) {
        self.state().has_window = true;
    }

    /// Text a command asked to have copied.
    pub fn take_clipboard(&self) -> Option<String> {
        self.state().clipboard.take()
    }

    fn gpu_line(&self) -> String {
        if let Some(line) = &self.state().gpu {
            return line.clone();
        }
        // Probed without the lock held: it can take a while. Without a window this creates a GPU
        // device on the engine thread, so a long-running session blocks once, on the first call.
        let prefer = std::env::var("TICAD_GPU").ok();
        let line = ticad_render::Gpu::new(prefer.as_deref()).map_or_else(|_| "gpu: unavailable".into(), |g| g.startup_summary());
        self.set_gpu(&line);
        line
    }

    fn open(&self, url: &str) -> io::Result<()> {
        let opener = self.state().opener.clone();
        match opener {
            Some(open) => open(url),
            None => ticad_platform::open_url(url),
        }
    }
}

/// `text` with the words that are this machine's user or host name blanked.
fn scrub(text: &str, private: &[String]) -> String {
    let mut out = text.to_string();
    for name in private.iter().filter(|n| n.len() >= 3) {
        let name = name.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = out.to_ascii_lowercase()[from..].find(&name).map(|i| i + from) {
            let end = at + name.len();
            let alone = !out[..at].ends_with(char::is_alphanumeric) && !out[end..].starts_with(char::is_alphanumeric);
            if alone {
                out.replace_range(at..end, "*");
                from = at + 1;
            } else {
                from = end;
            }
        }
    }
    out
}

/// The top-level `__version__ = "..."` of a plugin, if it is a plain version string.
fn plugin_version(dir: &Path) -> Option<String> {
    let source = std::fs::read_to_string(dir.join("plugin.py")).ok()?;
    let value = source.lines().find_map(|l| l.strip_prefix("__version__")?.trim_start().strip_prefix('='))?.trim();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let version = value[1..].split(quote).next()?;
    let plain = !version.is_empty() && version.len() <= 32 && version.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    plain.then(|| version.to_string())
}

fn plugin_lines(plugins: &PluginState, private: &[String]) -> String {
    let loaded = plugins.loaded();
    if loaded.is_empty() {
        return "plugins: none".into();
    }
    let mut out = "plugins:".to_string();
    for (name, dir) in loaded.iter().take(MAX_PLUGINS) {
        let name: String = name.chars().map(|c| if c.is_alphanumeric() || " ._-".contains(c) { c } else { '_' }).take(40).collect();
        let version = plugin_version(dir).unwrap_or_else(|| "(no version)".into());
        out.push_str(&format!("\n  {} {}", scrub(&name, private), scrub(&version, private)));
    }
    if loaded.len() > MAX_PLUGINS {
        out.push_str(&format!("\n  and {} more", loaded.len() - MAX_PLUGINS));
    }
    out
}

/// A value the build was given, or `unknown`.
fn built_with(value: Option<&'static str>) -> &'static str {
    value.filter(|v| !v.is_empty()).unwrap_or("unknown")
}

fn version_block(handle: &BugReportHandle, plugins: &PluginState) -> String {
    let private = ticad_platform::private_names();
    let os = ticad_platform::os_info();
    let gpu = handle.gpu_line();
    let scale = handle.state().ui_scale.map_or_else(|| "not available (no window)".into(), |s| format!("{s:.2}"));
    let cpus = std::thread::available_parallelism().map_or_else(|_| "unknown".into(), |n| n.to_string());
    format!(
        "ticad {}\ncommit: {}\nbuilt: {}\nos: {} ({} {})\nkernel: {}\n{gpu}\ncpus: {cpus}\nui scale: {scale}\n{}",
        env!("CARGO_PKG_VERSION"),
        built_with(option_env!("TICAD_BUILD_COMMIT")),
        built_with(option_env!("TICAD_BUILD_DATE")),
        os.name,
        ticad_platform::OS,
        ticad_platform::ARCH,
        scrub(&os.kernel, &private),
        plugin_lines(plugins, &private),
    )
}

/// Percent-encodes everything but the unreserved characters of RFC 3986.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The issue-form address with `block` in the body. Lines are dropped from the end of a block too
/// long for an address.
pub fn issue_url(block: &str) -> String {
    let url = |block: &str| {
        let body = format!("Describe what you did, what you expected and what happened:\n\n\n\n```\n{block}\n```\n");
        format!("{ISSUE_URL}?body={}", encode(&body))
    };
    let mut full = url(block);
    let mut lines: Vec<&str> = block.lines().collect();
    while full.len() > MAX_URL_LEN && lines.pop().is_some() {
        full = url(&format!("{}\n(truncated)", lines.join("\n")));
    }
    full
}

fn spec(id: &str, title: &str, description: &str, keywords: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = keywords.iter().map(|k| (*k).to_string()).collect();
    s.menu = Some("Help".into());
    s.example = Some(id.into());
    s.read_only = true;
    s
}

/// Register `help.report_bug` and `help.version_info`.
pub fn register(r: &mut Registry, plugins: Arc<PluginState>) -> Result<(), String> {
    let handle = r.bug_report();
    let state = Arc::clone(&plugins);
    r.register(
        spec(
            "help.version_info",
            "Version Information",
            "Show the ticad version, build, system, graphics and plugin details as text.",
            &["help", "version", "about", "system", "gpu"],
        ),
        Box::new(move |_: &mut Engine, _| Reply::text(version_block(&handle, &state))),
    )?;

    let handle = r.bug_report();
    r.register(
        spec(
            "help.report_bug",
            "Report Bug",
            "Open a new issue in the desktop browser, pre-filled with the version information, or give its address when there is no window.",
            &["help", "bug", "report", "issue", "problem"],
        ),
        Box::new(move |_: &mut Engine, _| {
            let block = version_block(&handle, &plugins);
            let url = issue_url(&block);
            let has_window = {
                let mut s = handle.state();
                if s.has_window {
                    s.clipboard = Some(block.clone());
                }
                s.has_window
            };
            if !has_window {
                return Reply::text(format!("Open this address to report the issue:\n{url}\n\nIt is filled in with the text below.\n\n{block}"));
            }
            match handle.open(&url) {
                Ok(()) => Reply::text(format!("Opening a new issue in the browser, filled in with the text below and copied to the clipboard.\n\n{block}")),
                Err(err) => Reply::error(format!(
                    "help.report_bug: cannot start a browser ({}). The version information is copied to the clipboard. Open this address:\n{url}",
                    err.kind()
                )),
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_blanks_whole_words_only() {
        let private = vec!["Sam".to_string(), "ab".to_string()];
        assert_eq!(scrub("6.8.0-sam sample SAM_x ab", &private), "6.8.0-* sample *_x ab");
    }

    #[test]
    fn plugin_version_rejects_anything_but_a_version() {
        let dir = std::env::temp_dir().join(format!("ticad-plugin-version-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (source, want) in [("__version__ = '2.0-rc1'  # c\n", Some("2.0-rc1")), ("__version__ = \"C:\\\\x\"\n", None), ("__version__ = 3\n", None), ("", None)] {
            std::fs::write(dir.join("plugin.py"), source).unwrap();
            assert_eq!(plugin_version(&dir).as_deref(), want, "{source:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
