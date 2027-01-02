//! `ticad export` and `ticad job` (T4.143, REQ_OUT_154, REQ_OUT_155): every output generator and
//! whole output jobs run from a shell without a window. Every board is a temporary copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ticad-export-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of a small corpus board in the directory `project` of `dir`.
fn board_copy(dir: &TempDir) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let dst = project.join("amp.kicad_pcb");
    // Not `fs::copy`: the corpus is read-only and its mode must not come along.
    std::fs::write(&dst, std::fs::read(&src).unwrap_or_else(|e| panic!("read {}: {e}", src.display()))).unwrap();
    dst
}

/// The `ticad` binary with no display and none of the user's plugins or settings.
fn ticad(dir: &TempDir) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ticad"));
    for v in ["DISPLAY", "WAYLAND_DISPLAY", "TICAD_THREADS", "TICAD_PLUGIN_PATH"] {
        c.env_remove(v);
    }
    c.env("XDG_CONFIG_HOME", dir.path().join("config")).env("XDG_DATA_HOME", dir.path().join("data"));
    c.current_dir(dir.path());
    c
}

fn run(dir: &TempDir, args: &[&str]) -> Output {
    ticad(dir).args(args).output().expect("run ticad")
}

#[track_caller]
fn ok(dir: &TempDir, args: &[&str]) -> String {
    let o = run(dir, args);
    assert!(o.status.success(), "ticad {args:?} failed: {}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// Every file under `dir` but the job record, by relative path.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.file_name().is_some_and(|n| n != "outputs.lock") {
                let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[track_caller]
fn same_files(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>, what: &str) {
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>(), "{what}: file names");
    for (name, bytes) in a {
        assert!(*bytes == b[name], "{what}: {name} differs");
    }
}

/// Every generator of the registry, so one added later is tested without an edit here.
fn generator_ids() -> Vec<String> {
    let registry = ticad_engine::Engine::new().output_registry(&[]).expect("generator registry");
    registry.ids().map(str::to_owned).collect()
}

/// Write the job `name` beside `board`: each step is a generator, then TOML lines of the step and
/// of its parameters.
fn write_job(board: &Path, name: &str, steps: &[(&str, &str, &str)]) -> PathBuf {
    let mut toml = String::from("version = 1\n");
    for (generator, step, params) in steps {
        toml.push_str(&format!("\n[[step]]\ngenerator = \"{generator}\"\nsource = \"board\"\n{step}\n[step.params]\n{params}\n"));
    }
    let path = board.with_file_name(format!("{name}.ticad_job"));
    std::fs::write(&path, toml).unwrap();
    path
}

/// The TOML parameters of a BOM step.
const BOM: &str = "file = \"{board}-bom.csv\"\ncolumns = [[\"Refs\", \"{refs}\"], [\"Qty\", \"{qty}\"]]\ngroup_by = [\"{value}\"]";

/// The settings to run `id` with, as `key=value` words and as the same TOML parameters. A
/// generator not named here runs on its defaults; one with a required setting must be named.
fn settings_of(id: &str) -> Vec<(Vec<&'static str>, &'static str)> {
    let none = (Vec::new(), "");
    match id {
        "bom" => vec![(vec!["file={board}-bom.csv", r#"columns=[["Refs", "{refs}"], ["Qty", "{qty}"]]"#, "group_by={value}"], BOM)],
        "placement" => vec![(
            vec!["file={board}-place.csv", r#"columns=[["Ref", "{ref}"], ["X", "{x}"], ["Y", "{y}"]]"#],
            "file = \"{board}-place.csv\"\ncolumns = [[\"Ref\", \"{ref}\"], [\"X\", \"{x}\"], [\"Y\", \"{y}\"]]",
        )],
        "fixture_drill" => vec![(vec!["probes=0.1:1.0"], "probes = [\"0.1:1.0\"]")],
        // A format must be named.
        "plot" => vec![
            (vec!["format=svg"], "format = \"svg\""),
            (vec!["format=pdf", "layers=F.Cu,Edge.Cuts", "multi_page=true"], "format = \"pdf\"\nlayers = [\"F.Cu\", \"Edge.Cuts\"]\nmulti_page = true"),
        ],
        "ipc2581" => vec![none, (vec!["units=inch", "precision=5"], "units = \"inch\"\nprecision = 5")],
        _ => vec![none],
    }
}

// req: REQ_OUT_154
#[test]
fn req_out_154_each_export_runs_from_command_line() {
    let dir = TempDir::new("each");
    let board = board_copy(&dir);
    let original = std::fs::read(&board).unwrap();
    let ids = generator_ids();
    for id in ["gerber", "excellon", "position", "bom", "plot", "altium", "idf", "ipc2581", "odb"] {
        assert!(ids.iter().any(|g| g == id), "{id} is not registered: {ids:?}");
    }

    let registry = ticad_engine::Engine::new().output_registry(&[]).expect("generator registry");
    for id in &ids {
        let settings = settings_of(id);
        if let Some(field) = registry.get(id).unwrap().settings().fields.into_iter().find(|f| f.required) {
            // It cannot run on its defaults: the command line says why.
            let o = run(&dir, &["export", id, s(&board), "-o", "unset"]);
            assert_eq!(o.status.code(), Some(2), "{id}");
            assert!(text(&o.stderr).contains(&format!("missing required setting `{}`", field.name)), "{id}: {}", text(&o.stderr));
            // No values can be guessed for it, and its bytes must not go unchecked.
            assert!(settings.iter().all(|(words, _)| !words.is_empty()), "{id} requires `{}`: give it values in settings_of", field.name);
        }
        for (n, (words, params)) in settings.into_iter().enumerate() {
            let what = format!("{id} {words:?}");
            let job = format!("only_{id}_{n}");
            write_job(&board, &job, &[(id, "", params)]);
            let by_job = dir.path().join(format!("job-{id}-{n}"));
            ok(&dir, &["run", s(&board), "job.run", &format!("job={job}"), &format!("dir={}", s(&by_job))]);

            let by_export = dir.path().join(format!("export-{id}-{n}"));
            let mut args = vec!["export", id.as_str(), s(&board), "-o", s(&by_export)];
            args.extend(words);
            let out = ok(&dir, &args);
            assert!(out.contains(&format!("{id}: done")), "{what}: no status: {out}");

            let expected = files(&by_job);
            assert!(!expected.is_empty(), "{what}: the registry command wrote nothing");
            same_files(&files(&by_export), &expected, &what);
            for name in expected.keys() {
                assert!(out.contains(name.as_str()), "{what}: {name} is not listed: {out}");
            }
        }
    }

    // Without -o the files land in the working directory.
    let out = ok(&dir, &["export", "position", s(&board)]);
    assert!(out.contains("position: done"), "{out}");
    for (name, bytes) in files(&dir.path().join("export-position-0")) {
        assert_eq!(std::fs::read(dir.path().join(&name)).unwrap(), bytes, "{name}");
    }

    // The help lists the generators, and each one's settings from its schema.
    let help = ok(&dir, &["export", "--help"]);
    for id in &ids {
        assert!(help.lines().any(|l| l.trim() == id), "{id} missing from the help: {help}");
    }
    let help = ok(&dir, &["export", "ipc2581", "--help"]);
    for name in ["revision", "units", "precision"] {
        assert!(help.contains(name), "{name} missing: {help}");
    }
    assert!(ok(&dir, &["export", "plot", "--help"]).contains("format=TEXT (required)"));

    // Failures exit non-zero: 2 for a bad command line, 1 for an export that fails.
    let out_dir = dir.path().join("failed");
    let failing: [(&[&str], i32, &str); 6] = [
        (&["export", "nonesuch", s(&board)], 2, "unknown generator `nonesuch`"),
        (&["export", "ipc2581", s(&board), "colour=red"], 2, "unknown setting `colour`"),
        (&["export", "ipc2581", s(&board), "precision=many"], 2, "precision"),
        (&["export", "plot", s(&board)], 2, "missing required setting `format`"),
        (&["export", "plot", s(&board), "format=nonesuch"], 1, "plot: failed: "),
        (&["export", "gerber", "missing.kicad_pcb"], 1, "missing.kicad_pcb"),
    ];
    for (args, code, message) in failing {
        let mut args = args.to_vec();
        args.extend(["-o", s(&out_dir)]);
        let o = run(&dir, &args);
        assert_eq!(o.status.code(), Some(code), "{args:?}: {}", text(&o.stderr));
        assert!(text(&o.stderr).contains(message), "{args:?}: {}", text(&o.stderr));
    }
    assert!(!out_dir.exists() || files(&out_dir).is_empty(), "a failed export wrote files");

    assert_eq!(std::fs::read(&board).unwrap(), original, "an export changed the board");
}

// req: REQ_OUT_154
#[test]
fn req_out_154_export_applies_the_settings_stored_with_the_board() {
    let dir = TempDir::new("stored");
    let board = board_copy(&dir);
    let config = board.with_file_name("ticad.toml");
    let bom = format!("\n[[output]]\ngenerator = \"bom\"\n{BOM}\n");
    std::fs::write(&config, format!("[[output]]\ngenerator = \"gerber\"\ndecimal_digits = 5\n{bom}")).unwrap();

    // Export `id` with `words`, and compare with a job step of the same parameters.
    let compare = |tag: &str, id: &str, words: &[&str], params: &str| {
        write_job(&board, tag, &[(id, "", params)]);
        let by_job = dir.path().join(format!("job-{tag}"));
        ok(&dir, &["run", s(&board), "job.run", &format!("job={tag}"), &format!("dir={}", s(&by_job))]);
        let by_export = dir.path().join(format!("export-{tag}"));
        let mut args = vec!["export", id, s(&board), "-o", s(&by_export)];
        args.extend(words);
        ok(&dir, &args);
        let made = files(&by_export);
        assert!(!made.is_empty(), "{tag}: nothing written");
        same_files(&made, &files(&by_job), tag);
        made
    };
    #[track_caller]
    fn formats(made: &BTreeMap<String, Vec<u8>>, format: &str) {
        let gerbers: Vec<_> = made.values().map(|b| text(b)).filter(|t| t.contains("%FSLAX")).collect();
        assert!(!gerbers.is_empty() && gerbers.iter().all(|t| t.contains(format)), "not all {format}");
    }

    formats(&compare("stored", "gerber", &[], ""), "%FSLAX45Y45");
    formats(&compare("over", "gerber", &["decimal_digits=6"], "decimal_digits = 6"), "%FSLAX46Y46");

    // The BOM's required settings are stored, so the command line need not give them.
    let stored = compare("bom", "bom", &[], "");
    assert!(stored.contains_key("amp-bom.csv"), "{:?}", stored.keys());
    let renamed = compare("renamed", "bom", &["file={board}-parts.csv"], "file = \"{board}-parts.csv\"");
    assert_eq!(renamed.get("amp-parts.csv"), stored.get("amp-bom.csv"));

    // Several entries for one generator: name= chooses.
    let entry = |name: &str, digits: u8| format!("[[output]]\ngenerator = \"gerber\"\nname = \"{name}\"\ndecimal_digits = {digits}\n");
    std::fs::write(&config, entry("coarse", 5) + &entry("fine", 6)).unwrap();
    formats(&compare("coarse", "gerber", &["name=coarse"], "name = \"coarse\""), "%FSLAX45Y45");
    formats(&compare("fine", "gerber", &["name=fine"], "name = \"fine\""), "%FSLAX46Y46");
    let o = run(&dir, &["export", "gerber", s(&board), "-o", "ambiguous"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("2 [[output]] entries for `gerber`"), "{}", text(&o.stderr));
    assert!(!dir.path().join("ambiguous").exists());

    // A ticad.toml that cannot be read fails the export, as it fails a job.
    std::fs::write(&config, "[[output]]\ngenerator = \"gerber\"\ncolour = \"red\"\n").unwrap();
    let o = run(&dir, &["export", "gerber", s(&board), "-o", "broken"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("colour"), "{}", text(&o.stderr));
    assert!(!dir.path().join("broken").exists());
}

// req: REQ_OUT_155
#[test]
fn req_out_155_whole_output_job_runs_from_command_line() {
    let dir = TempDir::new("job");
    let board = board_copy(&dir);
    let project = board.parent().unwrap().to_owned();
    let original = std::fs::read(&board).unwrap();
    let steps = [("gerber", "", ""), ("excellon", "", ""), ("position", "", ""), ("bom", "", BOM)];
    let job = write_job(&board, "release", &steps);
    let beside: Vec<_> = std::fs::read_dir(&project).unwrap().map(|e| e.unwrap().file_name()).collect();

    // Without -o the outputs go where `job.run` puts them.
    let out = ok(&dir, &["job", s(&job)]);
    assert!(out.contains("4 of 4 steps succeeded"), "{out}");
    for (i, (generator, _, _)) in steps.iter().enumerate() {
        assert!(out.contains(&format!("step {} {generator}: done: ", i + 1)), "{out}");
    }
    let reference = dir.path().join("by-command");
    ok(&dir, &["run", s(&board), "job.run", "job=release", &format!("dir={}", s(&reference))]);
    let expected = files(&reference);
    assert!(expected.len() > 4, "{:?}", expected.keys());
    same_files(&files(&project.join("outputs/release")), &expected, "default folder");

    // A relative job file and output folder are relative to the working directory.
    ok(&dir, &["job", "project/release.ticad_job", "-o", "chosen"]);
    same_files(&files(&dir.path().join("chosen")), &expected, "-o");
    assert_eq!(std::fs::read(&board).unwrap(), original, "a job changed the board");
    let mut after: Vec<_> = std::fs::read_dir(&project).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n != "outputs").collect();
    let mut before = beside;
    before.sort();
    after.sort();
    assert_eq!(after, before, "a job left files beside the board");

    // A step that fails its validation fails the run; the other steps still say how they went.
    let broken = write_job(&board, "broken", &[("position", "", ""), ("plot", "", "format = \"nonesuch\"")]);
    let o = run(&dir, &["job", s(&broken), "-o", "broken-out"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o.stderr));
    let err = text(&o.stderr);
    assert!(err.contains("1 of 2 steps succeeded"), "{err}");
    assert!(err.contains("step 1 position: done: "), "{err}");
    assert!(err.contains("step 2 plot: failed: ") && err.contains("nonesuch"), "{err}");
    assert!(!files(&dir.path().join("broken-out")).is_empty());

    for (args, code) in [
        (vec!["job"], 2),
        (vec!["job", s(&board)], 2),
        (vec!["job", "project/nonesuch.ticad_job"], 1),
        (vec!["job", s(&job), "--nonesuch"], 2),
        (vec!["job", s(&job), "--variant", "Nonesuch", "-o", "no-variant"], 1),
    ] {
        let o = run(&dir, &args);
        assert_eq!(o.status.code(), Some(code), "{args:?}: {}", text(&o.stderr));
    }
    assert!(!dir.path().join("no-variant").exists());

    // A second board in the folder: the one named like the job, else --board.
    std::fs::write(project.join("other.kicad_pcb"), &original).unwrap();
    let o = run(&dir, &["job", s(&job)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("--board"), "{}", text(&o.stderr));
    ok(&dir, &["job", s(&job), "--board", s(&board), "-o", "named"]);
    same_files(&files(&dir.path().join("named")), &expected, "--board");
    std::fs::write(project.join("release.kicad_pcb"), &original).unwrap();
    let out = ok(&dir, &["job", s(&job), "-o", "by-stem"]);
    assert!(out.contains("4 of 4 steps succeeded"), "{out}");
    assert!(files(&dir.path().join("by-stem")).keys().all(|n| n.starts_with("release")));
}

// req: REQ_OUT_155
#[test]
fn req_out_155_job_variant_option_selects_the_variant_of_the_run() {
    let dir = TempDir::new("variant");
    let board = board_copy(&dir);
    ok(&dir, &["run", s(&board), "variant.add", "name=Lite", "--save"]);
    ok(&dir, &["run", s(&board), "variant.set", "component=R1", "setting=fitted=no", "variant=Lite", "--save"]);
    let saved = std::fs::read(&board).unwrap();
    let job = write_job(&board, "bom", &[("bom", "", BOM)]);
    let named = write_job(&board, "named", &[("bom", "variant = \"Lite\"", BOM)]);
    let base = write_job(&board, "base", &[("bom", "variant = \"base\"", BOM)]);
    let bom = |job: &Path, out: &str, variant: &[&str]| {
        let mut args = vec!["job", s(job), "-o", out];
        args.extend(variant);
        ok(&dir, &args);
        files(&dir.path().join(out))
    };

    let plain = bom(&job, "plain", &[]);
    let lite = bom(&job, "lite", &["--variant", "Lite"]);
    assert_ne!(plain, lite, "the variant must change the BOM");
    same_files(&lite, &bom(&named, "step-variant", &[]), "a step naming the variant");
    // A step that names its own variant keeps it.
    same_files(&plain, &bom(&base, "kept", &["--variant", "Lite"]), "a step naming base");

    // The run records the revision of the design as saved, and saves nothing.
    let lock = |out: &str| std::fs::read_to_string(dir.path().join(out).join("outputs.lock")).unwrap();
    assert_eq!(lock("plain").lines().find(|l| l.starts_with("revision")), lock("lite").lines().find(|l| l.starts_with("revision")));
    assert_eq!(std::fs::read(&board).unwrap(), saved);
}

// req: REQ_OUT_154
#[test]
fn existing_ticad_fab_output_unchanged() {
    let dir = TempDir::new("fab");
    let board = board_copy(&dir);
    ok(&dir, &["fab", s(&board), "fab"]);
    let fab = files(&dir.path().join("fab"));

    // Its set stays Gerbers, drills and the position file.
    let mut loaded = ticad_engine::Engine::new();
    loaded.open_with_recovery(&board, false).unwrap();
    let set: BTreeMap<String, Vec<u8>> = ticad_fab::framework::fab_files(loaded.board().unwrap(), "amp")
        .into_iter()
        .map(|f| (f.name, f.text.into_bytes()))
        .collect();
    same_files(&fab, &set, "ticad fab");

    // And the single exports give the same files.
    for id in ["gerber", "excellon", "position"] {
        ok(&dir, &["export", id, s(&board), "-o", "single"]);
    }
    same_files(&fab, &files(&dir.path().join("single")), "ticad export");

    // The outputs of ticad.toml are still added.
    let config = dir.path().join("outputs.toml");
    std::fs::write(&config, "[[output]]\nfile = \"{board}-parts.csv\"\ncolumns = [[\"Ref\", \"{refs}\"]]\n").unwrap();
    ok(&dir, &["fab", s(&board), "configured", "--config", s(&config)]);
    let configured = files(&dir.path().join("configured"));
    assert_eq!(configured.len(), fab.len() + 1);
    assert!(configured.contains_key("amp-parts.csv"));
    for (name, bytes) in &fab {
        assert_eq!(&configured[name], bytes, "{name}");
    }
}
