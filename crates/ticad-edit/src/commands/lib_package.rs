//! `lib.import_package` (T3.160, REQ_LIB_106): file the footprint, 3D model and metadata of a
//! downloaded library package (a local ZIP archive) into a library of the tables, as one
//! background job. The import is `ticad_lib::package`; the foreign readers are those of
//! `ticad_interop`. It does not change the board, so it makes no history entry.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use ticad_core::jobs::JobClass;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_interop::lib_allegro::AllegroLibrary;
use ticad_interop::lib_altium::AltiumLibrary;
use ticad_interop::lib_eagle::EagleLibrary;
use ticad_interop::lib_pads::PadsLibrary;
use ticad_interop::loss::LossLog;
use ticad_lib::package::{ForeignFootprint, ImportRequest, LayoutTable, MAX_OUTPUT_BYTES, import_package};
use ticad_lib::{LibError, Library, PrettyLibrary, Resolver, TableScope};
use ticad_model::Footprint;

const ID: &str = "lib.import_package";

/// Every footprint of a foreign library, with its loss log.
fn every(
    library: &dyn Library<Footprint>,
    load: impl Fn(&str) -> Result<(Footprint, LossLog), LibError>,
) -> Result<Vec<ForeignFootprint>, LibError> {
    library
        .list()?
        .into_iter()
        .map(|name| {
            let (footprint, log) = load(&name)?;
            Ok(ForeignFootprint { footprint, notes: log.to_text().lines().map(str::to_owned).collect(), name })
        })
        .collect()
}

fn read_foreign(format: &str, path: &Path) -> Result<Vec<ForeignFootprint>, LibError> {
    match format.to_ascii_lowercase().as_str() {
        "eagle" => {
            let l = EagleLibrary::open(path);
            every(&l, |n| l.load_with_loss(n))
        }
        "altium" => {
            let l = AltiumLibrary::open(path);
            every(&l, |n| l.load_with_loss(n))
        }
        "pads" => {
            let l = PadsLibrary::open(path);
            every(&l, |n| l.load_with_loss(n))
        }
        "allegro" => {
            let l = AllegroLibrary::open(path);
            every(&l, |n| l.load_with_loss(n))
        }
        other => Err(LibError::Parse(format!("ticad has no reader for the format `{other}`"))),
    }
}

fn run(e: &mut Engine, p: &Params) -> Result<String, String> {
    let board = e.board_path();
    let (resolver, problems) = Resolver::for_board(board.as_deref());
    let nickname = p.str("to").unwrap_or_default().trim().to_owned();
    let Some((scope, entry)) = resolver.entry(&nickname) else {
        let mut message = format!("unknown library `{nickname}`: see lib.table_list, or make one with lib.create");
        for problem in problems {
            message.push_str(&format!("; {problem}"));
        }
        return Err(message);
    };
    let dir = resolver.library_dir(&nickname).map_err(|e| e.to_string())?;
    // Model references keep the row's path variables, so that the library stays movable.
    let written = entry.path.trim_end_matches(['/', '\\']);
    let model_dir = if written.starts_with("${") || Path::new(written).is_absolute() {
        written.replace('\\', "/")
    } else if scope == TableScope::Project {
        format!("${{KIPRJMOD}}/{}", written.replace('\\', "/"))
    } else {
        dir.display().to_string().replace('\\', "/")
    };

    let file = p.str("file").unwrap_or_default().trim();
    let mut archive: PathBuf = resolver.expand(file).map_err(|e| e.to_string())?;
    if archive.is_relative()
        && let Some(beside) = board.as_deref().and_then(Path::parent)
    {
        archive = beside.join(archive);
    }
    let overwrite = p.bool("overwrite").unwrap_or(false);
    let layouts = LayoutTable::with_user(LayoutTable::user_path().as_deref()).map_err(|e| e.to_string())?;

    let handle = e.jobs().spawn(JobClass::Background, ID, move |_| {
        let library = PrettyLibrary::open(dir);
        import_package(&ImportRequest {
            archive: &archive,
            library: &library,
            model_dir: &model_dir,
            overwrite,
            max_bytes: MAX_OUTPUT_BYTES,
            layouts: &layouts,
            foreign: &read_foreign,
        })
    });
    let Some(Ok(result)) = handle.recv() else { return Err("the import job did not finish".to_owned()) };
    let report = result.map_err(|e| match e {
        LibError::Io(io) if io.kind() == std::io::ErrorKind::AlreadyExists => format!("{io}; pass overwrite=true to replace"),
        e => e.to_string(),
    })?;
    Ok(report.to_text(&nickname))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new(ID, "Import Library Package");
    s.description = "Import a downloaded library package (a local ZIP archive) into a library of the tables in one action: its footprints (native, or Eagle, Altium or PADS), the 3D model beside each with the model reference set, and the description, keywords, part number and datasheet into their fields, by the layouts of package_layouts.toml.".into();
    s.menu = Some("File/Libraries".into());
    s.keywords = ["library", "footprint", "import", "package", "zip", "download", "model", "3d", "vendor"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("The archive; a relative path is relative to the board's directory, and `${VAR}` expands."),
        ParamSpec::required("to", ParamType::Text).doc("Nickname of the library to import into (see lib.table_list)."),
        ParamSpec::optional("overwrite", ParamType::Bool, Value::Bool(false))
            .doc("Replace footprints and models of the same name, which cannot be undone (default false)."),
    ];
    s.example = Some("lib.import_package part.zip to=Mine".into());
    s.long = true;
    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| match run(e, p) {
            Ok(text) => Reply::text(text),
            Err(message) => Reply::error(format!("{ID}: {message}")),
        }),
    )
}
