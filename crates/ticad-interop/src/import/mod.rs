//! Board importers from other design tools (`ARCH_IO_003`).
//!
//! Importers read local files only, never a network, and return both a native [`Board`] and
//! an [`ImportReport`] listing every dropped or approximated object and design rule.

pub mod allegro;
pub mod altium;
pub mod eagle;
pub mod easyeda;
pub mod ipc2581;
pub mod layermap;
pub mod netlist;
pub mod pads;
pub mod report;
pub mod tiny;

use std::fmt;
use std::io::Read;
use std::path::Path;
use ticad_model::{Board, LayerId};

pub use layermap::{auto_map, ForeignLayer, LayerFunction, LayerMap};
pub use report::ImportReport;

/// Error returned by a board importer or registry lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError(pub String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

/// Options controlling board import.
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Explicit foreign-to-native layer mapping overrides.
    pub layer_map: LayerMap,
    /// When `true` (default), foreign layers not listed in `layer_map` are auto-mapped.
    pub auto_map_unlisted: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            layer_map: LayerMap::new(),
            auto_map_unlisted: true,
        }
    }
}

/// One foreign layer of a file, as shown before import so the user can choose its mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerPreview {
    pub name: String,
    /// The native layer the importer picks when the layer map does not list `name`.
    pub matched: Option<LayerId>,
    /// Number of objects in the file on this layer.
    pub objects: usize,
}

/// A board importer for one foreign design tool or format (`ARCH_IO_003`).
pub trait Importer: Send + Sync {
    /// Short format identifier used by `import.board format=...` (e.g. `"tiny"`).
    fn id(&self) -> &'static str;

    /// Human-readable format name.
    fn name(&self) -> &'static str;

    /// Return `true` when `head` (the leading bytes of a file) matches this format.
    fn probe(&self, head: &[u8]) -> bool;

    /// Read the local file at `path` and translate it into a native [`Board`] plus an [`ImportReport`].
    fn import(&self, path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), ImportError>;

    /// The foreign layers of the file at `path`, with their automatic match and object count.
    /// Empty for a format with no layers to map.
    fn layers(&self, _path: &Path) -> Result<Vec<LayerPreview>, ImportError> {
        Ok(Vec::new())
    }
}

/// Registry of board importers.
pub struct ImporterRegistry {
    importers: Vec<Box<dyn Importer>>,
}

impl Default for ImporterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ImporterRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            importers: Vec::new(),
        }
    }

    /// Create a registry pre-populated with all built-in importers.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register(Box::new(tiny::TinyImporter));
        reg.register(Box::new(altium::AltiumImporter));
        reg.register(Box::new(eagle::EagleImporter));
        reg.register(Box::new(easyeda::EasyEdaImporter));
        reg.register(Box::new(pads::PadsImporter));
        reg
    }

    /// Register an importer.
    pub fn register(&mut self, importer: Box<dyn Importer>) {
        self.importers.push(importer);
    }

    /// Look up an importer by its format identifier (case-insensitive).
    pub fn get(&self, id: &str) -> Option<&dyn Importer> {
        self.importers
            .iter()
            .find(|i| i.id().eq_ignore_ascii_case(id))
            .map(|i| &**i)
    }

    /// Select the first importer whose [`Importer::probe`] accepts `head`.
    pub fn probe(&self, head: &[u8]) -> Option<&dyn Importer> {
        self.importers.iter().find(|i| i.probe(head)).map(|i| &**i)
    }

    /// Probe a local file by reading its leading bytes.
    pub fn probe_file(&self, path: &Path) -> Result<Option<&dyn Importer>, ImportError> {
        let head = read_head(path)?;
        Ok(self.probe(&head))
    }

    /// Registered `(id, name)` pairs in registration order.
    pub fn list(&self) -> Vec<(&'static str, &'static str)> {
        self.importers.iter().map(|i| (i.id(), i.name())).collect()
    }

    /// Import `path` using `format` if given, or auto-detecting the format by probing the file.
    pub fn import_file(
        &self,
        path: &Path,
        format: Option<&str>,
        options: &ImportOptions,
    ) -> Result<(Board, ImportReport), ImportError> {
        self.select(path, format)?.import(path, options)
    }

    /// The importer named `format`, or the one whose probe accepts the file at `path`.
    pub fn select(&self, path: &Path, format: Option<&str>) -> Result<&dyn Importer, ImportError> {
        let importer = match format.filter(|s| !s.trim().is_empty()) {
            Some(fmt) => self
                .get(fmt.trim())
                .ok_or_else(|| {
                    let ids: Vec<&str> = self.importers.iter().map(|i| i.id()).collect();
                    ImportError(format!("unknown board import format '{fmt}': use one of {}", ids.join(", ")))
                })?,
            None => self
                .probe_file(path)?
                .ok_or_else(|| ImportError(format!("{}: unrecognised board format; give the format to read it as", path.display())))?,
        };
        Ok(importer)
    }
}

fn read_head(path: &Path) -> Result<Vec<u8>, ImportError> {
    let mut f = std::fs::File::open(path)
        .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
    let mut buf = vec![0u8; 4096];
    let n = f
        .read(&mut buf)
        .map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
    buf.truncate(n);
    Ok(buf)
}
