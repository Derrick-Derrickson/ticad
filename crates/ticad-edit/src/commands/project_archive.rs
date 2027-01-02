//! `project.archive` and `project.unarchive` (T4.066, REQ_OUT_177). The archive itself is
//! [`ticad_project::archive_project`]; here are this machine's libraries for it and the commands.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_3d::Models;
use ticad_core::session::Session;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::harvest::{self, ClashPolicy};
use ticad_lib::library::LibId;
use ticad_lib::pretty::PrettyLibrary;
use ticad_lib::table::Resolver;
use ticad_model::annot::vars::variable_value;
use ticad_project::{ArchiveLibraries, archive_file_name, archive_project, unarchive_project};

use super::board::open_board;
use crate::documents::DocumentsHandle;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};

/// This machine's library tables, search folders and path variables, read once for each board.
#[derive(Default)]
struct Libraries {
    boards: RefCell<BTreeMap<PathBuf, Rc<(Resolver, Models)>>>,
}

impl Libraries {
    fn of(&self, board: &Path) -> Rc<(Resolver, Models)> {
        let mut boards = self.boards.borrow_mut();
        boards.entry(board.to_owned()).or_insert_with(|| Rc::new((Resolver::for_board(Some(board)).0, Models::for_board(Some(board))))).clone()
    }
}

/// A new empty directory under the temp dir, removed on drop.
struct Staging(PathBuf);

impl Staging {
    fn new() -> Result<Staging, String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("ticad-archive-lib-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Staging(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl ArchiveLibraries for Libraries {
    fn library_dir(&self, board: &Path, nickname: &str) -> Option<PathBuf> {
        self.of(board).0.library_dir(nickname).ok()
    }

    fn footprint(&self, board: &Path, lib_id: &str) -> Option<PathBuf> {
        let (nickname, name) = LibId::split(lib_id);
        self.of(board).0.find(&LibId::new(nickname, name)).ok()
    }

    fn board_copies(&self, board: &Path, lib_ids: &[String]) -> Result<Vec<(String, String)>, String> {
        let session = Session::open(board).map_err(|e| e.0)?;
        let mut wanted: BTreeSet<&str> = lib_ids.iter().map(String::as_str).collect();
        let only: BTreeSet<String> = session.board.footprints.iter().filter(|f| wanted.remove(f.lib_id.as_str())).map(|f| f.uuid.clone()).collect();
        let staging = Staging::new()?;
        // The names of one nickname are distinct, so each footprint gets the file of its name.
        harvest::harvest(&session, Some(&only), &PrettyLibrary::open(staging.0.clone()), ClashPolicy::Skip).map_err(|e| e.to_string())?;
        Ok(lib_ids
            .iter()
            .filter_map(|id| Some((id.clone(), std::fs::read_to_string(staging.0.join(format!("{}.kicad_mod", LibId::split(id).1))).ok()?)))
            .collect())
    }

    fn model(&self, board: &Path, lib_id: &str, path: &str) -> Result<PathBuf, String> {
        self.of(board).1.locate(lib_id, path)
    }
}

/// `file` as a command names it: from the open board's directory, if there is one.
fn beside_board(e: &Engine, file: &str) -> PathBuf {
    match e.board_path().as_deref().and_then(Path::parent) {
        Some(dir) => dir.join(file),
        None => PathBuf::from(file),
    }
}

fn archive(e: &Engine, p: &Params) -> Result<String, String> {
    let board_file = e.board_path().ok_or("no board open with a file (use board_open)")?;
    if e.s().is_ok_and(|s| s.unsaved()) {
        return Err("the board has unsaved changes and the archive holds the saved files; run board.save first".into());
    }
    let board = e.board().map_err(|x| x.0)?;
    let name = board_file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let given = |n: &str| n.eq_ignore_ascii_case("PROJECTNAME").then(|| Some(name.clone()));
    let file = archive_file_name(p.str("file").unwrap_or_default().trim(), &|n| variable_value(board, n, &given)).map_err(|x| x.to_string())?;
    let file = beside_board(e, &file);
    if file.extension().is_none_or(|x| !x.eq_ignore_ascii_case("zip")) {
        return Err(format!("`{}` is not a .zip file", file.display()));
    }
    archive_project(&board_file, &file, &Libraries::default()).map(|r| r.to_string()).map_err(|x| x.to_string())
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Project archive".into());
    s.keywords = id.split(['.', '_']).chain(["zip", "package", "backup", "share"]).map(str::to_owned).collect();
    s.params = params;
    s.example = Some(example.into());
    s.long = true;
    s
}

/// Register `project.archive` and `project.unarchive`.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "project.archive",
            "Archive Project",
            "Write the open board's project, with the footprints, 3D models and drawing sheets its boards use, into one zip file.",
            vec![ParamSpec::required("file", ParamType::Text)
                .doc("The zip file; a relative path starts beside the board, and ${REVISION} and other project variables are filled in.")],
            "project.archive release-${REVISION}.zip",
        ),
        Box::new(|e: &mut Engine, p: &Params| match archive(e, p) {
            Ok(text) => Reply::text(text),
            Err(e) => Reply::error(e),
        }),
    )?;

    let docs: DocumentsHandle = reg.documents();
    let net_colours = reg.net_colours();
    reg.register(
        spec(
            "project.unarchive",
            "Unarchive Project",
            "Unpack a project archive into a directory, without replacing any file that differs, and open its board.",
            vec![
                ParamSpec::required("file", ParamType::Text).doc("The zip file that project.archive wrote; a relative path starts beside the board."),
                ParamSpec::optional_keep("dir", ParamType::Text).doc("Directory to unpack into; omit for a directory named like the file, beside it."),
            ],
            "project.unarchive release.zip ../release",
        ),
        Box::new(move |e: &mut Engine, p: &Params| {
            let file = beside_board(e, p.str("file").unwrap_or_default().trim());
            let dir = match p.str("dir").map(str::trim).filter(|d| !d.is_empty()) {
                Some(d) => beside_board(e, d),
                None => file.with_extension(""),
            };
            let unpacked = match unarchive_project(&file, &dir) {
                Ok(u) => u,
                Err(e) => return Reply::error(e.to_string()),
            };
            let note = format!("unarchived {} files into {}", unpacked.files, dir.display());
            let mut reply = open_board(e, &docs, &net_colours, &unpacked.board, &unpacked.board.display().to_string());
            reply.text = format!("{note}\n{}", reply.text);
            reply
        }),
    )
}
