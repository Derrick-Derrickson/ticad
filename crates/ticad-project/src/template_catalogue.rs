//! The catalogue of project templates (REQ_UI_269, ARCH_UI_015): the templates shipped with
//! ticad and the user's own. A template is a folder holding a board, as
//! [`new_from_template`](crate::new_from_template) takes it; its folder name is its name. It may
//! hold [`MANIFEST_FILE`] (a `description` string) and [`PREVIEW_FILE`], which describe the
//! template and are not copied into new projects. A user template replaces the bundled template
//! of the same name as a whole. Nothing here writes to a template folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::template::{TemplateError, find_board};

/// The file of a template folder that describes it.
pub const MANIFEST_FILE: &str = "template.toml";
/// The preview image of a template folder.
pub const PREVIEW_FILE: &str = "preview.png";

/// Where a template comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateSource {
    Bundled,
    User,
}

/// One entry of the catalogue.
#[derive(Debug, Clone)]
pub struct Template {
    pub name: String,
    /// Empty when the template has no description.
    pub description: String,
    /// Copper layers of the template board; `None` when the board cannot be read.
    pub layers: Option<usize>,
    pub preview: Option<PathBuf>,
    pub dir: PathBuf,
    pub source: TemplateSource,
    /// True for a user template that hides a bundled one of the same name.
    pub replaces_bundled: bool,
    /// Why the board or the manifest could not be read.
    pub problem: Option<String>,
}

/// The directory of the templates shipped with ticad: `share/templates` of the source tree when
/// running from a build of it, else `share/ticad/templates` of the installation.
pub fn bundled_templates_dir() -> Option<PathBuf> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/templates");
    let beside_exe = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("../share/ticad/templates")));
    let system = ticad_platform::system_data_dirs().into_iter().map(|d| d.join("ticad").join("templates"));
    [source].into_iter().chain(beside_exe).chain(system).find(|d| d.is_dir()).map(|d| d.canonicalize().unwrap_or(d))
}

/// The user's template directory, `<platform data dir>/ticad/templates`. It need not exist.
pub fn user_templates_dir() -> Option<PathBuf> {
    ticad_platform::data_dir().map(|d| d.join("ticad").join("templates"))
}

/// The bundled and user template directories.
#[derive(Debug, Clone)]
pub struct TemplateCatalogue {
    bundled: Option<PathBuf>,
    user: Option<PathBuf>,
}

impl TemplateCatalogue {
    pub fn new(bundled: Option<PathBuf>, user: Option<PathBuf>) -> TemplateCatalogue {
        TemplateCatalogue { bundled, user }
    }

    /// The catalogue of this installation and user.
    pub fn installed() -> TemplateCatalogue {
        TemplateCatalogue::new(bundled_templates_dir(), user_templates_dir())
    }

    /// Every template, sorted by name, one per name. A directory that does not exist is empty.
    pub fn list(&self) -> Result<Vec<Template>, TemplateError> {
        let mut by_name: BTreeMap<String, Template> = BTreeMap::new();
        for (root, source) in [(&self.bundled, TemplateSource::Bundled), (&self.user, TemplateSource::User)] {
            let Some(root) = root else { continue };
            let entries = match std::fs::read_dir(root) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(TemplateError(format!("{}: {e}", root.display()))),
            };
            for entry in entries {
                let dir = entry?.path();
                let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
                if name.starts_with('.') || !has_board(&dir) {
                    continue;
                }
                let mut t = read_template(name.clone(), dir, source);
                t.replaces_bundled = source == TemplateSource::User && by_name.contains_key(&name);
                by_name.insert(name, t);
            }
        }
        Ok(by_name.into_values().collect())
    }

    /// The template called `name`; the error names the templates there are.
    pub fn find(&self, name: &str) -> Result<Template, TemplateError> {
        let mut list = self.list()?;
        match list.iter().position(|t| t.name == name) {
            Some(i) => Ok(list.swap_remove(i)),
            None => {
                let names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
                Err(TemplateError(format!("no project template '{name}' (there are: {})", names.join(", "))))
            }
        }
    }

    /// The board of a new project in the folder `dir`, `<dir>/<folder name>.kicad_pcb`. A folder
    /// inside the bundled template directory is refused.
    pub fn project_board(&self, dir: &Path) -> Result<PathBuf, TemplateError> {
        let bad = |why: &str| TemplateError(format!("project folder '{}': {why}", dir.display()));
        let full = std::path::absolute(dir).map_err(|e| bad(&e.to_string()))?;
        let name = full.file_name().and_then(|n| n.to_str()).ok_or_else(|| bad("give a folder with a name"))?;
        if let Some(bundled) = self.bundled.as_ref().and_then(|b| b.canonicalize().ok())
            && resolve(&full).ok_or_else(|| bad("cannot be resolved"))?.starts_with(&bundled)
        {
            return Err(bad("is inside the bundled template directory, which is never written to"));
        }
        Ok(full.join(format!("{name}.kicad_pcb")))
    }
}

/// `path` with its existing part canonicalised (links and `..` followed).
fn resolve(path: &Path) -> Option<PathBuf> {
    if let Ok(p) = path.canonicalize() {
        return Some(p);
    }
    Some(resolve(path.parent()?)?.join(path.file_name()?))
}

/// Whether `dir` is a folder with at least one board, and so a template.
fn has_board(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|e| {
            let p = e.path();
            p.is_file() && p.extension().is_some_and(|x| x == "kicad_pcb")
        })
    })
}

fn read_template(name: String, dir: PathBuf, source: TemplateSource) -> Template {
    let mut problem = None;
    let layers = match find_board(&dir).and_then(|b| copper_layers(&b)) {
        Ok(n) => Some(n),
        Err(e) => {
            problem = Some(e.0);
            None
        }
    };
    let description = match read_description(&dir.join(MANIFEST_FILE)) {
        Ok(d) => d,
        Err(e) => {
            // Keep a board problem found above: both are reported.
            problem = Some(match problem {
                Some(board) => format!("{board}; {}", e.0),
                None => e.0,
            });
            String::new()
        }
    };
    let preview = Some(dir.join(PREVIEW_FILE)).filter(|p| p.is_file());
    Template { name, description, layers, preview, dir, source, replaces_bundled: false, problem }
}

/// The `description` of the manifest at `path`, empty when there is no manifest or no key.
fn read_description(path: &Path) -> Result<String, TemplateError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(TemplateError(format!("{}: {e}", path.display()))),
    };
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| TemplateError(format!("{}: {}", path.display(), e.message())))?;
    match table.get("description") {
        None => Ok(String::new()),
        Some(toml::Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(TemplateError(format!("{}: description is not a string", path.display()))),
    }
}

/// The copper layers in the `(layers ...)` section of the board file `board`.
fn copper_layers(board: &Path) -> Result<usize, TemplateError> {
    let bad = |why: String| TemplateError(format!("{}: {why}", board.display()));
    let text = std::fs::read_to_string(board).map_err(|e| bad(e.to_string()))?;
    let tree = ticad_sexpr::parse(&text).map_err(|e| bad(e.to_string()))?;
    let layers = tree.child("layers").and_then(|l| l.as_list()).ok_or_else(|| bad("no layers section".into()))?;
    Ok(layers
        .iter()
        .filter_map(|l| l.as_list())
        .filter(|l| l.get(1).and_then(ticad_sexpr::Sexpr::as_str).is_some_and(|n| n.ends_with(".Cu")))
        .count())
}
