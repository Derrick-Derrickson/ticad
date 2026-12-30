//! T5.082: text review of the file, import, export and output messages.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ticad_interop::import::{ipc2581, ImportOptions, ImporterRegistry};
use ticad_interop::loss::LossKind;
use ticad_lib::{LibError, Library, TableError};

fn read(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Records of a CSV file as Python's `csv` module writes it (quoted fields may span lines).
fn csv_records(src: &str) -> Vec<Vec<String>> {
    let (mut records, mut record, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => record.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(c),
        }
    }
    records
}

/// A directory of its own for one test, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_file_messages_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn file_messages_reviewed_column_complete() {
    let records = csv_records(&read("docs/release/text/files.csv"));
    assert_eq!(records[0], ["kind", "id", "file", "line", "text", "bypasses_tr", "review"]);
    let findings: BTreeSet<String> =
        csv_records(&read("docs/release/findings.csv")).into_iter().skip(1).map(|r| r[0].clone()).collect();

    let mut crates = BTreeSet::new();
    for row in &records[1..] {
        assert_eq!(row.len(), 7, "{row:?}");
        crates.insert(row[2].split('/').nth(1).unwrap_or_default().to_owned());
        let review = row[6].as_str();
        if let Some(id) = review.strip_prefix("finding ") {
            assert!(findings.contains(id), "{}:{}: {id} is not in findings.csv", row[2], row[3]);
        } else {
            assert!(
                matches!(review, "ok" | "fixed" | "not user text"),
                "{}:{}: not reviewed: {review:?} for {:?}",
                row[2],
                row[3],
                row[4]
            );
        }
    }
    for name in ["project", "interop", "fab", "plot", "doc", "lib", "3d", "sexpr"] {
        assert!(crates.contains(&format!("ticad-{name}")), "no reviewed string of ticad-{name}");
    }
}

/// The message names the file and the line, as "line N" or ":N:".
fn names(message: impl std::fmt::Display, file: &str, line: usize) {
    let message = message.to_string();
    assert!(message.contains(file), "{file} is not named: {message}");
    assert!(
        message.contains(&format!("line {line}")) || message.contains(&format!(":{line}:")),
        "line {line} is not named: {message}"
    );
}

fn import_error(path: &Path) -> String {
    match ImporterRegistry::with_builtins().import_file(path, None, &ImportOptions::default()) {
        Ok(_) => panic!("{} imports", path.display()),
        Err(e) => e.0,
    }
}

#[test]
fn parse_errors_name_file_and_line() {
    let dir = Scratch::new("parse");

    // The s-expression reader also names the list that it was reading.
    let e = ticad_sexpr::parse("(a\n (b\n  \"open").unwrap_err().to_string();
    assert!(e.contains("line 3") && e.contains("(b"), "{e}");

    // Drawings and panels: the line and the kind of the entry that cannot be read.
    dir.file(
        "d.ticad_dwg",
        "(ticad_dwg\n (version 1)\n (sheet\n  (uuid \"s\")\n  (name \"A\")\n  (paper \"A4\")\n  (dimension (uuid \"d\"))))\n",
    );
    let project = ticad_project::Project::open_lenient(dir.file("d.kicad_pro", "{}")).unwrap();
    let e = ticad_doc::file::load(&project, "d").unwrap_err().to_string();
    names(&e, "d.ticad_dwg", 7);
    assert!(e.contains("dimension") && e.contains("`kind`"), "{e}");
    let panel = dir.file("p.ticad_panel", "(ticad_panel\n (version 1)\n (instance (id 1)))\n");
    let e = ticad_doc::panel_file::load(&panel).unwrap_err().to_string();
    names(&e, "p.ticad_panel", 3);
    assert!(e.contains("instance") && e.contains("`board`"), "{e}");

    // Board importers.
    names(import_error(&dir.file("t.tiny", "#!ticad-test-board\n\nnet\n")), "t.tiny", 3);
    names(import_error(&dir.file("p.asc", "!PADS-POWERPCB-V9.4!\n*PCB*\nUNITS 7\n*END*\n")), "p.asc", 3);
    names(import_error(&dir.file("e.brd", "<?xml version=\"1.0\"?>\n<eagle >\n</drawing>\n")), "e.brd", 3);
    let xml = dir.file("i.xml", "<IPC-2581 revision=\"B\">\n<Content>\n</Other>\n");
    names(ipc2581::read_file(&xml).map(|_| ()).unwrap_err(), "i.xml", 3);
    let e = ticad_interop::idf::read(".HEADER\nBOARD_FILE 3.0\n\"b\" FURLONG\n.END_HEADER\n", "").map(|_| ()).unwrap_err();
    names(e.0, "emn", 3);

    // Libraries.
    let lbr = dir.file("l.lbr", "<?xml version=\"1.0\"?>\n<eagle>\n</drawing>\n");
    names(ticad_interop::lib_eagle::EagleLibrary::open(lbr).list().unwrap_err(), "l.lbr", 3);
    let decals = dir.file("l.d", "*PADS-LIBRARY-PCB-DECALS-V9*\n\nR1 M 0 0 1 0 0 0 0\nCLOSED x 1\n");
    names(ticad_interop::lib_pads::PadsLibrary::open(decals).list().unwrap_err(), "l.d", 4);
    dir.file("x.pretty/R.kicad_mod", "(footprint \"R\"\n (layer \"F.Cu\")\n (pad \"1");
    let pretty = ticad_lib::PrettyLibrary::open(dir.0.join("x.pretty"));
    names(pretty.load("R").unwrap_err(), "R.kicad_mod", 3);
    dir.file("stacks/s.tpadstack", "(padstack\n (version 1)\n (name \"s\n");
    let e = ticad_lib::PadstackLib::open(dir.0.join("stacks")).load("s").map(|_| ()).unwrap_err().to_string();
    assert!(e.contains("line 3") && e.contains("s.tpadstack") && !e.contains("ParseError"), "{e}");

    // Project files.
    let materials = dir.file("materials.toml", "\n[[material]\n");
    names(ticad_project::materials::Materials::load(&materials).unwrap_err(), "materials.toml", 2);
    dir.file("fab.ticad_job", "version = 1\n[[step]\n");
    names(ticad_project::Job::load(&dir.0, "fab").map(|_| ()).unwrap_err(), "fab.ticad_job", 2);
    let toml = dir.file("ticad.toml", "[[output]]\ngenerator = \"nothing\"\n");
    let registry = ticad_fab::framework::Registry::with_defaults();
    names(ticad_fab::framework::load_outputs(&toml, &registry).unwrap_err(), "ticad.toml", 2);
}

/// The message names `path`, once.
fn names_once(message: impl std::fmt::Display, path: &Path) {
    let message = message.to_string();
    assert_eq!(message.matches(&path.display().to_string()).count(), 1, "{} is not named once: {message}", path.display());
}

#[test]
fn library_read_errors_name_the_file() {
    let dir = Scratch::new("unread");
    let lbr = dir.0.join("missing.lbr");
    let e = ticad_interop::lib_eagle::EagleLibrary::open(&lbr).list().unwrap_err();
    assert!(matches!(&e, LibError::Io(io) if io.kind() == ErrorKind::NotFound), "{e:?}");
    names_once(e, &lbr);
    let decals = dir.0.join("missing.d");
    names_once(ticad_interop::lib_pads::PadsLibrary::open(&decals).list().unwrap_err(), &decals);
    let altium = dir.0.join("missing.PcbLib");
    names_once(ticad_interop::lib_altium::AltiumLibrary::open(&altium).list().unwrap_err(), &altium);
    let allegro = dir.0.join("missing.txt");
    names_once(ticad_interop::lib_allegro::AllegroLibrary::open(&allegro).list().unwrap_err(), &allegro);

    // A file where the directory should be, and a directory where the footprint file should be.
    let file = dir.file("file.pretty", "");
    names_once(ticad_lib::PrettyLibrary::open(&file).list().unwrap_err(), &file);
    let item = dir.0.join("y.pretty/D.kicad_mod");
    std::fs::create_dir_all(&item).unwrap();
    let e = ticad_lib::PrettyLibrary::open(dir.0.join("y.pretty")).load("D").unwrap_err();
    assert!(matches!(e, LibError::Io(_)), "{e:?}");
    names_once(e, &item);

    let table = dir.0.join("fp-lib-table");
    let gone = std::io::Error::new(ErrorKind::PermissionDenied, "denied");
    let e = LibError::from(TableError::Io(table.clone(), gone));
    assert!(matches!(&e, LibError::Io(io) if io.kind() == ErrorKind::PermissionDenied), "{e:?}");
    names_once(e, &table);

    // The footprint editor names the file of a failed reload once.
    let error = LibError::Parse("line 1: bad".into()).in_file(&item);
    names_once(ticad_lib::ReloadFailure { path: item.clone(), error }, &item);
}

#[test]
fn import_report_lists_unsupported_items() {
    let dir = Scratch::new("report");
    let file = dir.file("t.tiny", "#!ticad-test-board\nfrobnicator U1\napprox_object J1 pad drawn as a rectangle\n");
    let (_, report) = ImporterRegistry::with_builtins().import_file(&file, None, &ImportOptions::default()).unwrap();

    let found: Vec<_> = report.entries().iter().map(|e| (e.kind, e.item.as_str(), e.location.line)).collect();
    assert_eq!(
        found,
        [(LossKind::DroppedObject, "frobnicator", Some(2)), (LossKind::ApproximatedObject, "J1", Some(3))]
    );
    let text = report.to_text();
    assert!(text.contains("t.tiny") && text.contains("2 untranslated/approximated"), "{text}");
    for entry in report.entries() {
        assert!(!entry.reason.is_empty());
        let line = format!("{} @ {}: {}", entry.item, entry.location, entry.reason);
        assert!(text.contains(&line), "{line} is not listed: {text}");
    }
}
