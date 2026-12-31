//! Help pages and the help commands (T5.005, REQ_UI_267, ARCH_UI_015, ARCH_UI_003).
//!
//! Every registry command, panel and dialog has a help page: a path relative to the installed
//! documentation root, derived from its ID unless a command spec sets
//! [`help_page`](crate::CommandSpec::help_page). `help.open [id]` asks the desktop to open the
//! page and `help.contents` opens the guide's index. The documentation is local, so help needs no
//! network.
//!
//! A front end attaches the desktop opener with [`HelpHandle::set_opener`]. A registry without
//! one (tests and headless engines) replies with the page's path and reads nothing from the
//! machine.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};
use crate::registry::{CommandCatalogHandle, CommandSpec, Registry};
use crate::workspace::WorkspaceHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Params;
use ticad_engine::Reply;

/// Preference naming the documentation root; empty means the installed one.
pub const PREF_DOCS_ROOT: &str = "help.docs_root";

/// The guide's index, relative to the documentation root.
pub const INDEX_PAGE: &str = "index.html";

/// The IDs of the built-in panels, sorted.
pub const PANEL_IDS: &[&str] = &[
    "analysis",
    "console",
    "constraints",
    "design_status",
    "history",
    "layers",
    "libraries",
    "library_browser",
    "model_paths",
    "netlist_changes",
    "nets",
    "object_list",
    "output_jobs",
    "overview",
    "padstack_editor",
    "project",
    "properties",
    "query_builder",
    "route_settings",
    "search",
    "select_filter",
    "unplaced",
    "versions",
    "violations",
];

/// The IDs of the dialogs.
pub const DIALOG_IDS: &[&str] = &["preferences", "shortcuts", "toolbars", "board_setup", "import_board", "drc_prefill", "close_confirmation"];

/// What a help page describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpKind {
    Command,
    Panel,
    Dialog,
}

/// One thing with a help page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpEntry {
    pub kind: HelpKind,
    pub id: String,
    /// Relative to the documentation root, with `/` separators.
    pub help_page: String,
}

/// The page derived from an ID, for example `reference/commands/route.begin.html`.
pub fn default_help_page(kind: HelpKind, id: &str) -> String {
    let folder = match kind {
        HelpKind::Command => "commands",
        HelpKind::Panel => "panels",
        HelpKind::Dialog => "dialogs",
    };
    format!("reference/{folder}/{id}.html")
}

fn command_entry(spec: &CommandSpec) -> HelpEntry {
    let help_page = spec.help_page.clone().unwrap_or_else(|| default_help_page(HelpKind::Command, &spec.id));
    HelpEntry { kind: HelpKind::Command, id: spec.id.clone(), help_page }
}

fn entry(kind: HelpKind, id: &str) -> HelpEntry {
    HelpEntry { kind, id: id.into(), help_page: default_help_page(kind, id) }
}

/// Every command of `catalog`, every built-in panel and every dialog with its help page.
pub fn entries(catalog: &CommandCatalogHandle) -> Vec<HelpEntry> {
    let mut all: Vec<HelpEntry> = catalog.specs().iter().map(command_entry).collect();
    all.extend(PANEL_IDS.iter().map(|id| entry(HelpKind::Panel, id)));
    all.extend(DIALOG_IDS.iter().map(|id| entry(HelpKind::Dialog, id)));
    all
}

type Opener = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// The desktop opener of a registry, shared with its help commands.
#[derive(Clone, Default)]
pub struct HelpHandle(Arc<Mutex<Option<Opener>>>);

impl HelpHandle {
    /// Set how a documentation page is handed to the desktop.
    pub fn set_opener(&self, open: impl Fn(&Path) -> Result<(), String> + Send + Sync + 'static) {
        *self.0.lock().unwrap() = Some(Arc::new(open));
    }

    /// Take over the opener of `other`, for a registry that replaces another.
    pub(crate) fn adopt(&self, other: &HelpHandle) {
        let opener = other.opener();
        *self.0.lock().unwrap() = opener;
    }

    fn opener(&self) -> Option<Opener> {
        self.0.lock().unwrap().clone()
    }
}

/// The entry an ID names: a command, then a dialog, then a panel, then a command alias (so an
/// alias never hides a panel or dialog of the same name).
fn find(catalog: &CommandCatalogHandle, workspace: &WorkspaceHandle, id: &str) -> Option<HelpEntry> {
    let command = catalog.get(id);
    if let Some(spec) = command.as_ref().filter(|s| s.id == id) {
        return Some(command_entry(spec));
    }
    if DIALOG_IDS.contains(&id) {
        return Some(entry(HelpKind::Dialog, id));
    }
    // A UI may have panels of its own; their IDs become file names, so they are checked too.
    let attached = || plain_id(id) && workspace.panels().iter().any(|p| p.id == id);
    if PANEL_IDS.contains(&id) || attached() {
        return Some(entry(HelpKind::Panel, id));
    }
    command.as_ref().map(command_entry)
}

fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The file of `page` under `root`, or `None` when `page` is not a plain relative path: a URL,
/// an absolute path or a `..` step could name something outside the documentation.
fn page_file(root: &Path, page: &str) -> Option<PathBuf> {
    let plain = !page.is_empty()
        && !page.contains([':', '\\'])
        && Path::new(page).components().all(|c| matches!(c, Component::Normal(_)));
    plain.then(|| root.join(page))
}

/// The installed documentation: `share/doc/ticad/html` beside the binary's directory, else under
/// a system data directory.
fn installed_root(exe_dir: Option<&Path>, data_dirs: &[PathBuf]) -> Option<PathBuf> {
    let beside = exe_dir.and_then(Path::parent).map(|prefix| prefix.join("share"));
    beside
        .iter()
        .chain(data_dirs)
        .map(|share| share.join("doc").join("ticad").join("html"))
        .find(|dir| dir.is_dir())
}

/// Whether a path with this Windows prefix is on a local drive. A share, a device and every
/// other form can reach the network.
fn local_prefix(prefix: Prefix<'_>) -> bool {
    matches!(prefix, Prefix::Disk(_) | Prefix::VerbatimDisk(_))
}

fn docs_root(prefs: &PrefsHandle) -> Result<PathBuf, String> {
    let set = prefs.get(PREF_DOCS_ROOT).and_then(|v| v.as_str().map(|s| s.trim().to_string())).unwrap_or_default();
    if !set.is_empty() {
        let root = PathBuf::from(&set);
        let local = match root.components().next() {
            Some(Component::Prefix(p)) => local_prefix(p.kind()),
            _ => true,
        };
        return if root.is_absolute() && local {
            Ok(root)
        } else {
            Err(format!("{PREF_DOCS_ROOT} must be the absolute path of a folder on a local drive, not `{set}`"))
        };
    }
    let exe = std::env::current_exe().ok();
    installed_root(exe.as_deref().and_then(Path::parent), &ticad_platform::system_data_dirs())
        .ok_or_else(|| format!("the documentation is not installed: set {PREF_DOCS_ROOT} to the folder that holds it"))
}

/// Open `page`, or the index with a message when `page` does not exist.
fn show(help: &HelpHandle, prefs: &PrefsHandle, page: &str) -> Reply {
    let Some(open) = help.opener() else {
        return Reply::text(format!("help page: {page} (no desktop to open it)"));
    };
    let root = match docs_root(prefs) {
        Ok(root) => root,
        Err(m) => return Reply::error(format!("{m} (help page {page})")),
    };
    let Some(file) = page_file(&root, page) else {
        return Reply::error(format!("help page `{page}` is not a path inside the documentation"));
    };
    let (file, message) = if file.is_file() {
        let message = format!("opened {}", file.display());
        (file, message)
    } else {
        let index = root.join(INDEX_PAGE);
        if !index.is_file() {
            return Reply::error(format!("no help page {page} and no index in {}", root.display()));
        }
        (index, format!("no help page {page} in {}; opened the index instead", root.display()))
    };
    match open(&file) {
        Ok(()) => Reply::text(message),
        Err(m) => Reply::error(format!("cannot open {}: {m}", file.display())),
    }
}

fn register_help_prefs(schema: &mut Schema) {
    let _ = schema.register(SettingDef::new(
        PREF_DOCS_ROOT,
        "Help",
        "Documentation folder",
        "Folder of the HTML documentation; empty uses the installed documentation.",
        PrefValue::String(String::new()),
    ));
}

fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Help".into());
    s.keywords = ["help", "documentation", "manual", "guide"].map(String::from).to_vec();
    s.read_only = true;
    s
}

/// Registers `help.contents` and `help.open`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_help_prefs);

    let mut contents = spec("help.contents", "Open the Handbook", "Open the contents of the installed documentation.");
    contents.example = Some("help.contents".into());
    let (help, prefs) = (r.help(), r.prefs());
    r.register(contents, Box::new(move |_, _| show(&help, &prefs, INDEX_PAGE)))?;

    let mut open = spec("help.open", "Open Help Page", "Open the help page of a command, panel or dialog.");
    open.example = Some("help.open route.begin".into());
    open.params = vec![ParamSpec::optional_keep("id", ParamType::Text)
        .doc("The command, panel or dialog; without it the contents open.")];
    let (help, prefs, catalog, workspace) = (r.help(), r.prefs(), r.catalog(), r.workspace());
    r.register(
        open,
        Box::new(move |_, p: &Params| match p.str("id").map(str::trim).filter(|id| !id.is_empty()) {
            None => show(&help, &prefs, INDEX_PAGE),
            Some(id) => match find(&catalog, &workspace, id) {
                Some(entry) => show(&help, &prefs, &entry.help_page),
                None => Reply::error(format!("help.open: no command, panel or dialog `{id}`")),
            },
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn installed_root_prefers_the_tree_beside_the_binary() {
        let top = std::env::temp_dir().join(format!("ticad_help_root_{}", std::process::id()));
        let beside = top.join("opt/share/doc/ticad/html");
        let system = top.join("usr/share/doc/ticad/html");
        std::fs::create_dir_all(&system).expect("system docs");
        let exe_dir = top.join("opt/bin");
        let data = [top.join("usr/share")];
        assert_eq!(installed_root(Some(&exe_dir), &data), Some(system));
        std::fs::create_dir_all(&beside).expect("docs beside the binary");
        assert_eq!(installed_root(Some(&exe_dir), &data), Some(beside));
        assert_eq!(installed_root(None, &[]), None);
        std::fs::remove_dir_all(&top).expect("remove the temporary tree");
    }

    #[test]
    fn only_drive_prefixes_are_local() {
        let (server, share) = (OsStr::new("attacker"), OsStr::new("share"));
        for remote in [
            Prefix::UNC(server, share),
            Prefix::VerbatimUNC(server, share),
            Prefix::DeviceNS(OsStr::new("UNC")),
            Prefix::Verbatim(OsStr::new("GLOBALROOT")),
        ] {
            assert!(!local_prefix(remote), "{remote:?}");
        }
        for local in [Prefix::Disk(b'C'), Prefix::VerbatimDisk(b'C')] {
            assert!(local_prefix(local), "{local:?}");
        }
    }

    #[test]
    fn docs_root_refuses_a_network_share() {
        let reg = crate::commands::registry();
        let prefs = reg.prefs();
        for root in [r"\\attacker\share", r"\\?\UNC\attacker\share", r"\\.\UNC\attacker\share"] {
            prefs.set(PREF_DOCS_ROOT, PrefValue::String(root.into())).expect("set help.docs_root");
            let refused = docs_root(&prefs).expect_err(root);
            assert!(refused.contains(PREF_DOCS_ROOT), "{refused}");
        }
    }
}
