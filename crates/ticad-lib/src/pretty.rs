//! Native `.pretty` directory library of `.kicad_mod` footprint files.

use crate::library::{LibError, LibId, Library};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use ticad_model::{Board, Footprint, PadShape};
use ticad_sexpr::{FormatMode, Sexpr};

pub(crate) const KICAD_MOD_VERSION: u32 = 20241229;
const KICAD_MOD_GENERATOR: &str = "ticad";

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

    pub(crate) fn item_path(&self, name: &str) -> Result<PathBuf, LibError> {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            return Err(LibError::InvalidId(name.to_owned()));
        }
        Ok(self.dir.join(format!("{name}.kicad_mod")))
    }

    /// The tree and the model of `name` as its file has them.
    pub(crate) fn load_tree(&self, name: &str) -> Result<(Sexpr, Footprint), LibError> {
        let path = self.item_path(name)?;
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LibError::NotFound(name.to_owned())),
            Err(e) => return Err(LibError::Io(e)),
        };
        let mut tree = ticad_sexpr::parse(&src).map_err(|e| LibError::Parse(e.to_string()))?;
        let (fp, _) = ticad_model::read::read_footprint_file(&src).map_err(|e| LibError::Parse(e.to_string()))?;
        ticad_model::read::dedup_uuids(&mut tree);
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(name.to_owned(), (tree.clone(), fp.clone()));
        Ok((tree, fp))
    }

    /// Write `item` as `name`, patched from `orig` (the tree and model of the file it was read
    /// from), then passed through `finish`, which adds what the footprint model does not hold.
    pub(crate) fn save_from(
        &self,
        name: &str,
        item: &Footprint,
        orig: Option<(&Sexpr, &Footprint)>,
        finish: &dyn Fn(&mut Sexpr),
    ) -> Result<(), LibError> {
        let path = self.item_path(name)?;
        let mut tree = render_footprint_sexpr(orig, name, item)?;
        finish(&mut tree);
        let text = ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal);
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(&path, text.as_bytes())?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(name.to_owned(), (tree, item.clone()));
        Ok(())
    }
}

fn is_empty_uuid(node: &Sexpr) -> bool {
    node.is("uuid") && node.arg(0).and_then(|a| a.as_str()).unwrap_or("").is_empty()
}

fn strip_empty_uuids(node: &mut Sexpr) {
    if let Some(list) = node.as_list_mut() {
        list.retain(|c| !is_empty_uuid(c));
        for child in list.iter_mut() {
            strip_empty_uuids(child);
        }
    }
}

/// Ensure a serialised `.kicad_mod` tree carries the library header (`version`, `generator`,
/// optional `generator_version`), uses `name` as the footprint name, and omits board-only
/// footprint-level `(at ...)` and empty `(uuid "")` nodes at every depth.
fn normalize_kicad_mod_tree(
    tree: &mut Sexpr,
    name: &str,
    orig_header: (Option<Sexpr>, Option<Sexpr>, Option<Sexpr>),
) {
    let Some(list) = tree.as_list_mut() else {
        return;
    };
    if list.len() >= 2 {
        list[1] = Sexpr::Str(name.to_owned());
    }
    list.retain(|c| !c.is("at"));
    strip_empty_uuids(tree);
    let Some(list) = tree.as_list_mut() else {
        return;
    };

    let has_version = list.iter().skip(2).any(|c| c.is("version"));
    let has_generator = list.iter().skip(2).any(|c| c.is("generator"));
    let has_gen_ver = list.iter().skip(2).any(|c| c.is("generator_version"));

    let mut idx = 2.min(list.len());
    if !has_version {
        let ver = orig_header.0.unwrap_or_else(|| {
            Sexpr::List(vec![Sexpr::Atom("version".into()), Sexpr::Atom(KICAD_MOD_VERSION.to_string())])
        });
        list.insert(idx, ver);
        idx += 1;
    } else if let Some(pos) = list.iter().position(|c| c.is("version")) {
        idx = pos + 1;
    }
    if !has_generator {
        let generator = orig_header.1.unwrap_or_else(|| {
            Sexpr::List(vec![Sexpr::Atom("generator".into()), Sexpr::Str(KICAD_MOD_GENERATOR.into())])
        });
        list.insert(idx, generator);
        idx += 1;
    } else if let Some(pos) = list.iter().position(|c| c.is("generator")) {
        idx = pos + 1;
    }
    if !has_gen_ver
        && let Some(gv) = orig_header.2
    {
        list.insert(idx, gv);
    }
}

/// Render a footprint through `ticad_core::save::update_tree` so edits preserve unmodelled
/// s-expression nodes and new footprints follow KiCad's canonical `.kicad_mod` structure.
fn render_footprint_sexpr(orig: Option<(&Sexpr, &Footprint)>, name: &str, item: &Footprint) -> Result<Sexpr, LibError> {
    if let Some((orig_tree, orig_fp)) = orig
        && item == orig_fp
        && orig_tree.arg(0).and_then(|a| a.as_str()) == Some(name)
    {
        return Ok(orig_tree.clone());
    }

    let mut orig_board = Board::new();
    let mut new_board = Board::new();
    let mut item_for_save = item.clone();
    item_for_save.lib_id = name.to_owned();

    let (wrapped_orig, orig_header) = match orig {
        Some((orig_tree, orig_fp)) => {
            item_for_save.uuid = orig_fp.uuid.clone();
            let version = orig_tree.child_str("version").and_then(|v| v.parse().ok()).unwrap_or(KICAD_MOD_VERSION);
            orig_board.version = version;
            new_board.version = version;
            let header = (
                orig_tree.child("version").cloned(),
                orig_tree.child("generator").cloned(),
                orig_tree.child("generator_version").cloned(),
            );
            orig_board.footprints.push(orig_fp.clone());
            (Sexpr::List(vec![Sexpr::Atom("kicad_pcb".into()), orig_tree.clone()]), header)
        }
        None => {
            new_board.version = KICAD_MOD_VERSION;
            (Sexpr::List(vec![Sexpr::Atom("kicad_pcb".into())]), (None, None, None))
        }
    };

    new_board.footprints.push(item_for_save);
    let updated = ticad_core::save::update_tree(&wrapped_orig, &orig_board, &new_board);
    let mut fp_tree = updated
        .children("footprint")
        .next()
        .cloned()
        .ok_or_else(|| LibError::Parse("failed to serialise footprint s-expression".into()))?;
    if orig.is_none() {
        add_custom_shapes(&mut fp_tree, item);
    }
    normalize_kicad_mod_tree(&mut fp_tree, name, orig_header);
    Ok(fp_tree)
}

/// The board writer only keeps the custom pad shapes of a tree it patches, so the pads of a
/// footprint written from scratch get their options and primitives here.
fn add_custom_shapes(tree: &mut Sexpr, item: &Footprint) {
    let Some(list) = tree.as_list_mut() else {
        return;
    };
    for (node, pad) in list.iter_mut().filter(|c| c.is("pad")).zip(&item.pads) {
        if matches!(pad.shape, PadShape::Custom { .. })
            && let Some(children) = node.as_list_mut()
        {
            let at = children.iter().position(|c| c.is("uuid")).unwrap_or(children.len());
            children.splice(at..at, ticad_model::padshape::shape_nodes(pad));
        }
    }
}

/// The file text of a footprint that has no earlier file: what `save` writes for a new one.
pub(crate) fn new_footprint_text(name: &str, item: &Footprint) -> Result<String, LibError> {
    let tree = render_footprint_sexpr(None, name, item)?;
    Ok(ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal))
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
        self.load_tree(name).map(|(_, fp)| fp)
    }

    fn save(&self, name: &str, item: &Footprint) -> Result<(), LibError> {
        let orig = {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache
                .get(name)
                .or_else(|| {
                    if item.lib_id.is_empty() {
                        return None;
                    }
                    cache.get(&item.lib_id).or_else(|| {
                        let (_, bare) = LibId::split(&item.lib_id);
                        cache.get(bare)
                    })
                })
                .cloned()
        };
        self.save_from(name, item, orig.as_ref().map(|(t, f)| (t, f)), &|_| {})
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
