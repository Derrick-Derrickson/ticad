//! T5.007: the shipped sample designs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_project::{copy_sample, list_samples, samples_dir};

const UUID_SEED: u64 = 0x7449_6361_4452_0007;
const NAMES: [&str; 3] = ["blinker", "diffpair", "variants"];

/// A temporary directory that is removed when the test ends.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("ticad-samples-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root() -> PathBuf {
    samples_dir().expect("samples directory").canonicalize().unwrap()
}

fn engine() -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                out.push(path.strip_prefix(dir).unwrap().to_owned());
            }
        }
    }
    out.sort();
    out
}

fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    files(dir).into_iter().map(|f| (f.clone(), std::fs::read(dir.join(f)).unwrap())).collect()
}

/// Whether a file of a sample folder is written by its script (the rest are the script's inputs).
fn generated(file: &Path) -> bool {
    file.extension().is_some_and(|x| x == "kicad_pcb" || x == "kicad_pro" || x == "kicad_dru")
}

// req: REQ_UI_270
#[test]
fn req_ui_270_each_sample_opens_with_zero_drc_errors() {
    let tmp = Temp::new("drc");
    let samples = list_samples(&root()).unwrap();
    assert_eq!(samples.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), NAMES);
    for s in samples {
        assert!(!s.description.is_empty());
        let copy = copy_sample(&root(), &s.name, &tmp.0).unwrap();
        let mut e = engine();
        let opened = e.open(&copy.board).unwrap();
        assert!(!opened.contains("duplicate uuid"), "{}: {opened}", s.name);
        let drc = e.invoke("check.drc", Params::new());
        assert!(!drc.is_error && drc.text.starts_with("DRC 0 violations"), "{}: {}", s.name, drc.text);
        assert_eq!(e.connectivity().unwrap().ratsnest.len(), 0, "{} is fully routed", s.name);
        // Each sample shows its own features.
        let b = e.board().unwrap();
        let features = (b.zones.len(), b.diff_pairs.len(), b.variants.len());
        let expected = match s.name.as_str() {
            "blinker" => (2, 0, 0),
            "diffpair" => (2, 2, 0),
            _ => (2, 0, 2),
        };
        assert_eq!(features, expected, "{}: zones, differential pairs, variants", s.name);
    }

    let board = |n: &str| std::fs::read_to_string(root().join(n).join(format!("{n}.kicad_pcb"))).unwrap();
    assert!(!board("blinker").contains("In1.Cu"));
    assert!(board("diffpair").contains("(layer \"In1.Cu\")") && board("diffpair").contains("(layer \"In2.Cu\")"), "planes");
    assert!(root().join("variants/ticad.toml").is_file());
}

/// The output job of the variants sample writes its BOM, placement, Gerber and drill files.
#[test]
fn variants_sample_output_job_runs() {
    let tmp = Temp::new("fab");
    let copy = copy_sample(&root(), "variants", &tmp.0).unwrap();
    let mut e = engine();
    e.open(&copy.board).unwrap();
    let out = tmp.0.join("out");
    let reply = e.invoke("fab.export", Params::new().text("path", &out.display().to_string()));
    assert!(!reply.is_error, "{}", reply.text);
    let names: Vec<String> = files(&out).iter().map(|f| f.display().to_string()).collect();
    for end in ["-bom.csv", "-placement.csv", "-pos.csv", "-F_Cu.gbr", "-PTH.drl"] {
        assert!(names.iter().any(|n| n.ends_with(end)), "no *{end} in {names:?}");
    }

    // The BOM follows the selected variant.
    let bom = std::fs::read_to_string(out.join("variants-bom.csv")).unwrap();
    assert!(bom.contains("3,\"R1,R2,R3\",1k,") && bom.contains("D3,RED"), "{bom}");
    for (variant, row, absent) in [("two-channel", "2,\"R1,R2\",1k,", "D3"), ("bright", "3,\"R1,R2,R3\",470R,", ",1k,")] {
        let selected = e.invoke("variant.select", Params::new().text("name", variant));
        assert!(!selected.is_error, "{}", selected.text);
        let out = tmp.0.join(variant);
        let reply = e.invoke("fab.export", Params::new().text("path", &out.display().to_string()));
        assert!(!reply.is_error, "{}", reply.text);
        let bom = std::fs::read_to_string(out.join("variants-bom.csv")).unwrap();
        assert!(bom.contains(row) && !bom.contains(absent), "{variant}: {bom}");
    }
}

// req: REQ_UI_270
#[test]
fn req_ui_270_sample_opens_as_writable_copy() {
    let tmp = Temp::new("copy");
    // An installed tree whose files are read-only.
    let installed = tmp.0.join("installed");
    for f in files(&root().join("blinker")) {
        let target = installed.join("blinker").join(&f);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(root().join("blinker").join(&f), &target).unwrap();
        let mut perms = std::fs::metadata(&target).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&target, perms).unwrap();
    }
    let before = contents(&installed);

    let user = tmp.0.join("user");
    let copy = copy_sample(&installed, "blinker", &user).unwrap();
    assert!(!copy.existed);
    assert_eq!(copy.board, user.join("blinker/blinker.kicad_pcb"));
    assert_eq!(contents(&user.join("blinker")), before.iter().map(|(f, b)| (f.strip_prefix("blinker").unwrap().to_owned(), b.clone())).collect::<Vec<_>>());
    for f in files(&user) {
        assert!(!std::fs::metadata(user.join(&f)).unwrap().permissions().readonly(), "{} is read-only", f.display());
    }
    let mut e = engine();
    e.open(&copy.board).unwrap();
    let moved = e.invoke("place.move", Params::new().text("reference", "R1").text("x", "30").text("y", "9"));
    assert!(!moved.is_error, "{}", moved.text);
    e.save(None).unwrap();
    assert_eq!(contents(&installed), before, "the installed files are untouched");

    // A second open keeps the user's changes.
    let edited = std::fs::read(&copy.board).unwrap();
    let again = copy_sample(&installed, "blinker", &user).unwrap();
    assert!(again.existed);
    assert_eq!(std::fs::read(&again.board).unwrap(), edited);

    // Another file in the way is kept, and nothing is written.
    let other = tmp.0.join("other");
    std::fs::create_dir_all(other.join("blinker")).unwrap();
    std::fs::write(other.join("blinker/fp-lib-table"), "mine").unwrap();
    assert!(copy_sample(&installed, "blinker", &other).unwrap_err().0.contains("already exists"));
    assert_eq!(files(&other), [PathBuf::from("blinker/fp-lib-table")]);

    assert!(copy_sample(&installed, "../blinker", &user).unwrap_err().0.contains("no sample"));
    assert!(copy_sample(&installed, "blinker", &installed).unwrap_err().0.contains("outside"));
    assert!(copy_sample(&installed, "blinker", &installed.join("blinker")).is_err());
    assert_eq!(contents(&installed), before);

    // The command copies and opens.
    let registry = Arc::new(ticad_edit::commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(registry.clone());
    let listed = e.invoke("samples.list", Params::new());
    for name in NAMES {
        assert!(listed.text.contains(name), "{}", listed.text);
    }
    let open = |e: &mut Engine, name: &str| {
        let cmd = e.invoke("samples.open", Params::new().text("name", name).text("dir", &user.display().to_string()));
        assert!(!cmd.is_error, "{}", cmd.text);
    };
    open(&mut e, "blinker");
    let moved = e.invoke("place.move", Params::new().text("reference", "R1").text("x", "31").text("y", "9"));
    assert!(!moved.is_error, "{}", moved.text);
    assert!(registry.last_repeatable().is_some());
    let footprint = e.board().unwrap().footprints.iter().next().expect("footprint").uuid.clone();
    registry.selection().add(footprint);

    // Opening another sample replaces the board: nothing of the previous one stays.
    open(&mut e, "variants");
    assert_eq!(e.board_path().unwrap().canonicalize().unwrap(), user.join("variants/variants.kicad_pcb").canonicalize().unwrap());
    assert!(registry.selection().is_empty(), "{:?}", registry.selection().items());
    assert!(registry.last_repeatable().is_none(), "samples.open is not repeated, and clears repeat");
}

/// Runs every `build.tl` in an empty folder holding its inputs and compares what it writes with
/// the shipped files. `TICAD_SAMPLES_OUT=DIR` also writes the rebuilt files to `DIR`, to update
/// the shipped ones. This test changes the working directory: the others use absolute paths.
#[test]
fn samples_rebuild_from_scripts_identically() {
    let tmp = Temp::new("rebuild");
    let root = root();
    let out = std::env::var_os("TICAD_SAMPLES_OUT").map(|o| std::path::absolute(o).unwrap());
    let cwd = std::env::current_dir().unwrap();
    let mut differ = Vec::new();
    for name in NAMES {
        let shipped = root.join(name);
        let work = tmp.0.join(name);
        for f in files(&shipped).into_iter().filter(|f| !generated(f)) {
            std::fs::create_dir_all(work.join(&f).parent().unwrap()).unwrap();
            std::fs::copy(shipped.join(&f), work.join(&f)).unwrap();
        }
        let script = std::fs::read_to_string(work.join("build.tl")).unwrap();
        std::env::set_current_dir(&work).unwrap();
        ticad_core::set_uuid_sequence(Some((UUID_SEED, 0)));
        let results = ticad_dsl::exec_script(&mut engine(), &script, false);
        ticad_core::set_uuid_sequence(None);
        std::env::set_current_dir(&cwd).unwrap();
        for r in &results {
            assert!(!r.reply.is_error, "{name}: tl refused '{}': {}", r.line, r.reply.text);
        }
        for f in files(&work).into_iter().filter(|f| generated(f)) {
            let built = std::fs::read(work.join(&f)).unwrap();
            if let Some(out) = &out {
                std::fs::create_dir_all(out.join(name)).unwrap();
                std::fs::write(out.join(name).join(&f), &built).unwrap();
            }
            if std::fs::read(shipped.join(&f)).ok() != Some(built) {
                differ.push(format!("{name}/{}", f.display()));
            }
        }
        for f in files(&shipped).into_iter().filter(|f| generated(f)) {
            assert!(work.join(&f).is_file(), "{name}: the script does not write {}", f.display());
        }
    }
    assert!(differ.is_empty(), "rebuilt files differ from the shipped ones: {differ:?}");
}
