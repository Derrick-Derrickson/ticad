//! Design block libraries (REQ_LIB_183, REQ_LIB_187, ARCH_PLACE_003, ARCH_LIB_001): a library
//! is a `<nickname>.kicad_blocks` directory, a block in it a `<name>.kicad_block` directory
//! holding `<name>.kicad_pcb`, an ordinary board file, and `<name>.json`, its description. This is
//! KiCad's layout; the description carries ticad's keys beside KiCad's, and keys ticad does not
//! know are written back. A linked schematic `<name>.kicad_sch` and any other file of a block
//! directory is left as it is.
//!
//! Libraries are named in `design-block-lib-table` files, the project's beside the board and the
//! global one; a nickname neither has is the directory of that name beside the board.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::library::{LibError, Library};
use crate::ops::check_name;
use crate::table::{KICAD_FORMAT, LibTable, Resolver, TableEntry};

/// The file name of a design block library table.
pub const BLOCK_LIB_TABLE: &str = "design-block-lib-table";
/// The extension of a library directory.
pub const BLOCK_LIB_EXT: &str = "kicad_blocks";
/// The extension of a block directory.
pub const BLOCK_EXT: &str = "kicad_block";

/// The start of the line of a description that says which nets' copper is not all in the block.
const PARTIAL_NOTE: &str = "Partial copper in this block: net(s) ";

/// The description file of a block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockInfo {
    /// The directory's name; what the file says is ignored.
    pub name: String,
    pub description: String,
    /// Space separated.
    pub keywords: String,
    /// Raised by every save over an existing block. 0 for a block another tool made.
    pub revision: u32,
    /// The component at the block's origin; none when the block has no components.
    pub anchor: Option<String>,
    /// The hierarchical sheet the content came from.
    pub source_sheet: Option<String>,
    /// The linked schematic file.
    pub schematic: Option<String>,
    /// The internal netlist: block-local net name to its pads (`R1.2`) in the block. Empty for a
    /// block without connectivity.
    pub netlist: BTreeMap<String, Vec<String>>,
    /// Nets that also have pads outside the block.
    pub boundary_nets: Vec<String>,
    /// Nets whose copper was only partly taken from the source board.
    pub partial_nets: Vec<String>,
    /// Keys ticad does not know, such as KiCad's `fields`.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// One design block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesignBlock {
    pub info: BlockInfo,
    /// The text of the board file, normalised to the anchor; empty for a schematic-only block.
    pub board: String,
}

/// What [`BlockLibrary::publish`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub revision: u32,
    /// The block existed before.
    pub updated: bool,
}

/// A library of design blocks in one directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockLibrary {
    dir: PathBuf,
}

fn io_error(path: &Path, e: std::io::Error) -> LibError {
    let message = format!("{}: {e}", path.display());
    match e.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => LibError::ReadOnly(message),
        kind => LibError::Io(std::io::Error::new(kind, message)),
    }
}

/// The text of a file, or `None` when there is no such file.
fn read_optional(path: &Path) -> Result<Option<String>, LibError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

/// Replace a file through a temporary file beside it.
fn write_file(path: &Path, text: &str) -> Result<(), LibError> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_error(path, e)
    })
}

impl BlockLibrary {
    pub fn open(dir: impl Into<PathBuf>) -> BlockLibrary {
        BlockLibrary { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn block_dir(&self, name: &str) -> Result<PathBuf, LibError> {
        check_name(name)?;
        Ok(self.dir.join(format!("{name}.{BLOCK_EXT}")))
    }

    /// Whether the library has a block of this name.
    pub fn contains(&self, name: &str) -> bool {
        self.block_dir(name).is_ok_and(|d| d.is_dir())
    }

    /// Write `block` as `name`, a new block or a new revision of the one there. A description or
    /// keywords not given are kept from the block there; the note about partial copper is made
    /// from the new content.
    pub fn publish(&self, name: &str, mut block: DesignBlock, description: Option<&str>, keywords: Option<&str>) -> Result<Published, LibError> {
        let updated = self.contains(name);
        let old = if updated { self.load(name)?.info } else { BlockInfo::default() };
        let info = &mut block.info;
        info.revision = old.revision.saturating_add(1);
        info.keywords = keywords.map_or(old.keywords, str::to_owned);
        let mut lines: Vec<String> =
            description.unwrap_or(&old.description).lines().filter(|l| !l.starts_with(PARTIAL_NOTE)).map(str::to_owned).collect();
        if !info.partial_nets.is_empty() {
            lines.push(format!("{PARTIAL_NOTE}{}.", info.partial_nets.join(", ")));
        }
        info.description = lines.join("\n");
        info.extra = old.extra;
        self.save(name, &block)?;
        Ok(Published { revision: block.info.revision, updated })
    }
}

impl Library<DesignBlock> for BlockLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.dir).map_err(|e| io_error(&self.dir, e))? {
            let path = entry.map_err(|e| io_error(&self.dir, e))?.path();
            if path.extension().is_some_and(|e| e == BLOCK_EXT)
                && path.is_dir()
                && let Some(stem) = path.file_stem()
            {
                names.push(stem.to_string_lossy().into_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    fn load(&self, name: &str) -> Result<DesignBlock, LibError> {
        let dir = self.block_dir(name)?;
        if !dir.is_dir() {
            return Err(LibError::NotFound(name.to_owned()));
        }
        let json = dir.join(format!("{name}.json"));
        let mut info: BlockInfo = match read_optional(&json)? {
            Some(text) => serde_json::from_str(&text).map_err(|e| LibError::Parse(format!("{}: {e}", json.display())))?,
            None => BlockInfo::default(),
        };
        info.name = name.to_owned();
        let schematic = format!("{name}.kicad_sch");
        if info.schematic.is_none() && dir.join(&schematic).is_file() {
            info.schematic = Some(schematic);
        }
        let board = read_optional(&dir.join(format!("{name}.kicad_pcb")))?.unwrap_or_default();
        Ok(DesignBlock { info, board })
    }

    /// Write the block as it is, revision included; [`BlockLibrary::publish`] raises it.
    fn save(&self, name: &str, item: &DesignBlock) -> Result<(), LibError> {
        let dir = self.block_dir(name)?;
        let existed = dir.is_dir();
        std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
        let info = BlockInfo { name: name.to_owned(), ..item.info.clone() };
        let json = serde_json::to_string_pretty(&info).map_err(|e| LibError::Parse(e.to_string()))?;
        let written = write_file(&dir.join(format!("{name}.kicad_pcb")), &item.board)
            .and_then(|()| write_file(&dir.join(format!("{name}.json")), &format!("{json}\n")));
        if written.is_err() && !existed {
            let _ = std::fs::remove_dir_all(&dir);
        }
        written
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        let dir = self.block_dir(name)?;
        if !dir.is_dir() {
            return Err(LibError::NotFound(name.to_owned()));
        }
        std::fs::remove_dir_all(&dir).map_err(|e| io_error(&dir, e))
    }
}

/// A library found by its nickname.
#[derive(Debug)]
pub struct Located {
    pub library: BlockLibrary,
    /// No table has the nickname: it is the directory beside the board, and
    /// [`add_project_row`] lists it.
    pub unlisted: bool,
}

/// The directory of the board file, `.` for a bare file name.
fn board_dir(board: &Path) -> &Path {
    board.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// A design block library table is a footprint library table under another name.
fn read_table(path: &Path) -> Result<LibTable, LibError> {
    let Some(text) = read_optional(path)? else { return Ok(LibTable::new()) };
    let invalid = |why: String| LibError::Parse(format!("library table {} is not valid: {why}", path.display()));
    if !text.trim_start().starts_with("(design_block_lib_table") {
        return Err(invalid("it does not start with (design_block_lib_table".to_owned()));
    }
    LibTable::parse(&text.replacen("(design_block_lib_table", "(fp_lib_table", 1)).map_err(invalid)
}

/// The library a nickname names for a board: its row of the project's table, else of the global
/// one, else `<nickname>.kicad_blocks` beside the board, which need not exist yet.
pub fn locate(board: Option<&Path>, nickname: &str) -> Result<Located, LibError> {
    check_name(nickname)?;
    let global = LibTable::global_path().map(|p| p.with_file_name(BLOCK_LIB_TABLE));
    let tables = [board.map(|b| board_dir(b).join(BLOCK_LIB_TABLE)), global];
    for path in tables.into_iter().flatten() {
        let table = read_table(&path)?;
        let Some(row) = table.get(nickname) else { continue };
        if !row.enabled {
            return Err(LibError::NotFound(format!("design block library `{nickname}` is disabled in {}", path.display())));
        }
        if !row.format.eq_ignore_ascii_case(KICAD_FORMAT) {
            return Err(LibError::Parse(format!("design block library `{nickname}` has format `{}`, which ticad does not read", row.format)));
        }
        let mut dir = Resolver::for_board(board).0.expand(&row.path).map_err(|e| LibError::Parse(format!("design block library `{nickname}`: {e}")))?;
        if let Some(b) = board.filter(|_| dir.is_relative()) {
            dir = board_dir(b).join(dir);
        }
        return Ok(Located { library: BlockLibrary::open(dir), unlisted: false });
    }
    let Some(board) = board else {
        return Err(LibError::NotFound(format!("no design block library `{nickname}` in the global table, and no open board")));
    };
    let library = BlockLibrary::open(board_dir(board).join(format!("{nickname}.{BLOCK_LIB_EXT}")));
    Ok(Located { library, unlisted: true })
}

/// Add the row of `<nickname>.kicad_blocks` beside the board to the project's table.
pub fn add_project_row(board: &Path, nickname: &str) -> Result<(), LibError> {
    let path = board_dir(board).join(BLOCK_LIB_TABLE);
    let mut table = read_table(&path)?;
    table.add(TableEntry::new(nickname, format!("${{KIPRJMOD}}/{nickname}.{BLOCK_LIB_EXT}")))?;
    write_file(&path, &table.to_text().replacen("(fp_lib_table", "(design_block_lib_table", 1))
}
