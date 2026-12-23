//! Command-line import acceptance tests (T4.085, REQ_LIB_182).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ticad_engine::command::Params;
use ticad_interop::import::{ImportOptions, ImporterRegistry};

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-import-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ticad_import(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticad"))
        .arg("import")
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("TICAD_THREADS")
        .output()
        .expect("run ticad")
}

fn text(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Every layer and kind of loss the tiny test format can express.
const TINY: &str = "#!ticad-test-board
layer Top TopCopper
layer Bottom BottomCopper
layer Silk TopSilkscreen
net GND
track Top 0 0 5 0 0.25 GND
track Silk 0 1 5 1 0.15
outline -1 -1 10 10
rule clearance 0.3
rule impedance not supported
widget 1 2
";

/// The files below `dir`, in path order; empty when the directory does not exist.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    let mut paths: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            out.extend(files_below(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// What `import.board` gives for `params`: the translation report, and the saved files.
fn via_command(params: Params, out: &Path) -> Result<String, String> {
    let mut e = ticad_dsl::front_end_engine();
    e.set_online_drc(false);
    let reply = e.invoke("import.board", params);
    if reply.is_error {
        return Err(reply.text);
    }
    let info = e.info().unwrap();
    let report = reply.text.strip_suffix(&info).expect("the reply ends with the board summary").to_owned();
    e.save(Some(out)).unwrap();
    Ok(report)
}

/// The board and the project files written next to it, by extension.
fn board_files(board: &Path) -> Vec<(&'static str, Option<Vec<u8>>)> {
    ["kicad_pcb", "kicad_pro", "kicad_dru"].into_iter().map(|x| (x, std::fs::read(board.with_extension(x)).ok())).collect()
}

/// A file the importer reads: the tiny board above, else one of the interop fixtures or the import
/// corpus. A new importer is covered by adding its sample to either directory.
fn sample(id: &str, tmp: &TempDir) -> PathBuf {
    let tiny = tmp.join("sample.tiny");
    std::fs::write(&tiny, TINY).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut candidates = vec![tiny];
    candidates.extend(files_below(&root.join("crates/ticad-interop/tests/fixtures")));
    candidates.extend(files_below(&root.join("corpus/import")));
    let registry = ImporterRegistry::with_builtins();
    let importer = registry.get(id).unwrap();
    candidates
        .into_iter()
        .find(|p| {
            registry.probe_file(p).unwrap().is_some_and(|i| i.id() == id)
                && importer.import(p, &ImportOptions::default()).is_ok()
        })
        .unwrap_or_else(|| panic!("no sample for importer `{id}`: add one to crates/ticad-interop/tests/fixtures"))
}

// req: REQ_LIB_182
#[test]
fn req_lib_182_every_importer_runs_from_command_line_with_dialog_options() {
    // A field added to `ImportOptions` stops this compiling until it has a case below, unless the
    // dialog does not offer it: `auto_map_unlisted` is always on there.
    let ImportOptions { layer_map: _, auto_map_unlisted: _ } = ImportOptions::default();

    let tmp = TempDir::new("every");
    let map_file = tmp.join("layers.map");
    std::fs::write(&map_file, "# foreign = native\nTop = B.Cu\n\nBottom=F.Cu\n").unwrap();
    // (command-line options, the `map` parameter that means the same)
    let cases: [(Vec<&str>, Option<&str>); 5] = [
        (vec![], None),
        (vec!["--map", "Top=B.Cu,Bottom=F.Cu"], Some("Top=B.Cu,Bottom=F.Cu")),
        (vec!["--map", text(&map_file)], Some("Top=B.Cu,Bottom=F.Cu")),
        (vec!["--drop", "Silk", "--drop", "Bottom"], Some("Silk=-,Bottom=-")),
        (vec!["--map", "Top=B.Cu,Silk=F.Fab", "--drop", "Silk"], Some("Top=B.Cu,Silk=F.Fab,Silk=-")),
    ];

    for (id, _) in ImporterRegistry::with_builtins().list() {
        let input = sample(id, &tmp);
        let mut boards = Vec::new();
        for (case, (options, map)) in cases.iter().enumerate() {
            for (auto, format) in [(false, Some(id)), (true, None)] {
                let dir = tmp.join(&format!("{id}-{case}-{auto}"));
                let (cli_dir, api_dir) = (dir.join("cli"), dir.join("api"));
                std::fs::create_dir_all(&cli_dir).unwrap();
                std::fs::create_dir_all(&api_dir).unwrap();
                let (cli, api) = (cli_dir.join("out.kicad_pcb"), api_dir.join("out.kicad_pcb"));
                let report = dir.join("report.txt");

                let mut args = vec![text(&input), "-o", text(&cli), "--report", text(&report)];
                args.extend(options);
                if let Some(f) = format {
                    args.extend(["--format", f]);
                }
                let o = ticad_import(&args);
                assert!(o.status.success(), "{id} {args:?}: {}", stderr(&o));

                let mut params = Params::new().text("file", text(&input));
                if let Some(f) = format {
                    params = params.text("format", f);
                }
                if let Some(m) = map {
                    params = params.text("map", m);
                }
                let expected = via_command(params, &api).unwrap();
                assert_eq!(std::fs::read_to_string(&report).unwrap(), expected, "{id} {args:?}: report");
                for ((ext, got), (_, want)) in board_files(&cli).into_iter().zip(board_files(&api)) {
                    assert!(got == want, "{id} {args:?}: the .{ext} file differs from import.board's");
                }
                boards.push(std::fs::read(&cli).unwrap());
            }
        }
        // The options must reach the importer: with the tiny board, each mapping changes the board.
        if id == "tiny" {
            assert_ne!(boards[0], boards[2], "--map has no effect");
            assert_ne!(boards[0], boards[6], "--drop has no effect");
        }
    }
}

#[test]
fn without_report_the_translation_report_is_printed() {
    let tmp = TempDir::new("stdout");
    let (input, out) = (tmp.join("sample.tiny"), tmp.join("out.kicad_pcb"));
    std::fs::write(&input, TINY).unwrap();
    let o = ticad_import(&[text(&input), "-o", text(&out)]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("Import report (tiny, source: "));
    assert!(out.exists());
}

#[test]
fn failures_exit_non_zero_and_write_no_board() {
    let tmp = TempDir::new("fail");
    let (input, out) = (tmp.join("sample.tiny"), tmp.join("out.kicad_pcb"));
    std::fs::write(&input, TINY).unwrap();
    let unknown = tmp.join("unknown.bin");
    std::fs::write(&unknown, "not a board").unwrap();
    let missing = tmp.join("missing.tiny");
    let (input, out_s) = (text(&input), text(&out));
    for (code, args) in [
        (1, vec![text(&missing), "-o", out_s]),
        (1, vec![text(&unknown), "-o", out_s]),
        (1, vec![input, "-o", out_s, "--format", "nope"]),
        (1, vec![input, "-o", out_s, "--map", "Top=Nowhere"]),
        (2, vec![input, "-o", out_s, "--map", "no-such-map-file"]),
        (2, vec![input, "-o", out_s, "--drop", "Top=F.Cu"]),
        (2, vec![input, "-o", out_s, "--bogus", "x"]),
        (2, vec![input, "-o", out_s, "--format"]),
        (2, vec![input, "extra", "-o", out_s]),
        (2, vec![input]),
        (2, vec!["-o", out_s]),
    ] {
        let o = ticad_import(&args);
        assert_eq!(o.status.code(), Some(code), "{args:?}: {}", stderr(&o));
        assert!(stderr(&o).starts_with("ticad import: "), "{args:?}: {}", stderr(&o));
        assert!(!out.exists(), "{args:?} wrote a board");
    }
    // The source file and the translated board are never written over.
    let respelled = tmp.join(".").join("sample.tiny");
    let other = tmp.join(".").join("out.kicad_pcb");
    for args in [
        vec![input, "-o", input],
        vec![input, "-o", text(&respelled)],
        vec![input, "-o", out_s, "--report", text(&respelled)],
        vec![input, "-o", out_s, "--report", text(&other)],
    ] {
        let o = ticad_import(&args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert_eq!(std::fs::read_to_string(input).unwrap(), TINY, "{args:?} changed the input");
        assert!(!out.exists(), "{args:?} wrote a board");
    }
    // A report that cannot be written is a failure too.
    let o = ticad_import(&[input, "-o", out_s, "--report", text(&tmp.join("no/such/dir.txt"))]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
}

#[test]
fn help_lists_every_parameter_of_import_board() {
    let o = ticad_import(&["--help"]);
    assert!(o.status.success());
    let help = String::from_utf8_lossy(&o.stdout).into_owned();
    let spec = ticad_edit::commands::registry_from_environment().get("import.board").unwrap().clone();
    for p in spec.params.iter().filter(|p| p.name != "file") {
        assert!(help.contains(&format!("--{}", p.name)), "--{} is not in the help", p.name);
    }
}
