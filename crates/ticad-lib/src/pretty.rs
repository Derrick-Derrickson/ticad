//! Native `.pretty` directory library of `.kicad_mod` footprint files.

use crate::library::{LibError, Library};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ticad_model::{Board, Footprint};
use ticad_sexpr::{FormatMode, Sexpr};

/// A native KiCad `.pretty` directory holding `<name>.kicad_mod` footprint files.
///
/// Loaded footprints retain their parsed s-expression tree so saving an unmodified or edited
/// footprint writes through the lossless s-expression writer.
pub struct PrettyLibrary {
    dir: PathBuf,
    cache: Mutex<HashMap<String, (Sexpr, Footprint)>>,
}

impl PrettyLibrary {
    /// Open a `.pretty` directory (it need not exist yet until `save` is called).
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), cache: Mutex::new(HashMap::new()) }
    }

    /// Directory path of this `.pretty` library.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn item_path(&self, name: &str) -> Result<PathBuf, LibError> {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            return Err(LibError::InvalidId(name.to_owned()));
        }
        Ok(self.dir.join(format!("{name}.kicad_mod")))
    }
}

/// Render a footprint through `ticad_core::save::update_tree` so edits preserve unmodelled
/// s-expression nodes and new footprints follow KiCad's canonical structure.
fn render_footprint_sexpr(orig: Option<(&Sexpr, &Footprint)>, item: &Footprint) -> Result<Sexpr, LibError> {
    let mut orig_board = Board::new();
    let mut new_board = Board::new();
    let wrapped_orig = match orig {
        Some((orig_tree, orig_fp)) => {
            if item == orig_fp {
                return Ok(orig_tree.clone());
            }
            orig_board.footprints.push(orig_fp.clone());
            Sexpr::List(vec![Sexpr::Atom("kicad_pcb".into()), orig_tree.clone()])
        }
        None => Sexpr::List(vec![Sexpr::Atom("kicad_pcb".into())]),
    };
    new_board.footprints.push(item.clone());
    let updated = ticad_core::save::update_tree(&wrapped_orig, &orig_board, &new_board);
    updated
        .children("footprint")
        .next()
        .cloned()
        .ok_or_else(|| LibError::Parse("failed to serialise footprint s-expression".into()))
}

impl Library<Footprint> for PrettyLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(LibError::Io(e)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.is_file()
                && path.extension().and_then(|s| s.to_str()) == Some("kicad_mod")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                names.push(stem.to_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        let path = self.item_path(name)?;
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LibError::NotFound(name.to_owned())),
            Err(e) => return Err(LibError::Io(e)),
        };
        let tree = ticad_sexpr::parse(&src).map_err(|e| LibError::Parse(e.to_string()))?;
        let (fp, _) = ticad_model::read::read_footprint_file(&src).map_err(|e| LibError::Parse(e.to_string()))?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(name.to_owned(), (tree, fp.clone()));
        Ok(fp)
    }

    fn save(&self, name: &str, item: &Footprint) -> Result<(), LibError> {
        let path = self.item_path(name)?;
        let tree = {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let orig = cache.get(name).map(|(t, f)| (t, f));
            render_footprint_sexpr(orig, item)?
        };
        let text = ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal);
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(&path, text.as_bytes())?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(name.to_owned(), (tree, item.clone()));
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        let path = self.item_path(name)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LibError::NotFound(name.to_owned())),
            Err(e) => return Err(LibError::Io(e)),
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.remove(name);
        Ok(())
    }
}
