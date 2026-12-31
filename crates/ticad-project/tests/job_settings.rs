//! The settings a job step generates with (T4.065, REQ_OUT_163): the board's, the job's overrides
//! and the step's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_edit::Registry;
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Reply};
use ticad_project::{BoardSettings, Job, JobSchemas, ParamKind, ParamRule, SettingOrigin};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-job-settings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of a corpus board and the files beside it, never the corpus itself.
fn board_copy(dir: &Path) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer");
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if entry.file_type().unwrap().is_file() && !name.to_string_lossy().starts_with('~') {
            std::fs::write(dir.join(&name), std::fs::read(entry.path()).unwrap()).unwrap();
        }
    }
    dir.join("pic_programmer.kicad_pcb")
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap_or_else(|| panic!("not a command: {line}"));
    reg.invoke(e, &id, params)
}

fn ok(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
    r
}

fn open(reg: &Registry, dir: &Path) -> Engine {
    let board = board_copy(dir);
    let mut e = Engine::new();
    ok(reg, &mut e, &format!("board.open \"{}\"", board.display()));
    e
}

/// The Gerber files in `dir` by name.
fn gerbers(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "gbr"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap()))
        .collect()
}

/// What the board's settings alone give with `decimal_digits`: the single export of another copy
/// of the board whose `ticad.toml` says so.
fn expected(reg: &Registry, tag: &str, decimal_digits: u8) -> BTreeMap<String, String> {
    let dir = TempDir::new(tag);
    std::fs::write(dir.0.join("ticad.toml"), board_toml(decimal_digits)).unwrap();
    let mut e = open(reg, &dir.0);
    let out = dir.0.join("single");
    ok(reg, &mut e, &format!("fab.export \"{}\"", out.display()));
    let files = gerbers(&out);
    assert!(files.len() > 3, "{:?}", files.keys());
    files
}

fn board_toml(decimal_digits: u8) -> String {
    format!("# our plot settings\n[[output]]\ngenerator = \"gerber\"\ndecimal_digits = {decimal_digits}\ninteger_digits = 3\n")
}

fn assert_files(made: &BTreeMap<String, String>, want: &BTreeMap<String, String>, digits: u8) {
    assert_eq!(made.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>());
    for (name, text) in made {
        assert!(text.contains(&format!("%FSLAX3{digits}Y3{digits}*%")), "{name} has not {digits} decimals");
        assert!(*text == want[name], "{name} differs");
    }
}

// req: REQ_OUT_163
#[test]
fn req_out_163_job_uses_board_settings_or_overrides_them() {
    let reg = registry();
    let (five, four) = (expected(&reg, "five", 5), expected(&reg, "four", 4));
    assert!(five != four);

    let dir = TempDir::new("run");
    let config = dir.0.join("ticad.toml");
    std::fs::write(&config, board_toml(5)).unwrap();
    let mut e = open(&reg, &dir.0);
    let board = dir.0.join("pic_programmer.kicad_pcb");
    let board_bytes = std::fs::read(&board).unwrap();
    ok(&reg, &mut e, "job.new release");
    ok(&reg, &mut e, "job.add_step release gerber");

    let make = |e: &mut Engine, out: &str| {
        let out = dir.0.join(out);
        ok(&reg, e, &format!("job.run release \"{}\"", out.display()));
        gerbers(&out)
    };
    // The board's settings, then a step override, then the board's again.
    assert_files(&make(&mut e, "board"), &five, 5);
    ok(&reg, &mut e, "job.set release 1 decimal_digits 4");
    assert_files(&make(&mut e, "step"), &four, 4);
    ok(&reg, &mut e, "job.set release 1 decimal_digits");
    assert_files(&make(&mut e, "again"), &five, 5);

    // A job-level override applies to the step, and the step's own value goes before it.
    ok(&reg, &mut e, "job.set release 0 gerber.decimal_digits 4");
    assert_files(&make(&mut e, "job"), &four, 4);
    ok(&reg, &mut e, "job.set release 1 decimal_digits 5");
    assert_files(&make(&mut e, "both"), &five, 5);

    // Nothing was written back into the board's settings.
    assert_eq!(std::fs::read_to_string(&config).unwrap(), board_toml(5));
    assert_eq!(std::fs::read(&board).unwrap(), board_bytes);

    // Removing the job-level override leaves no trace of it.
    ok(&reg, &mut e, "job.set release 0 gerber.decimal_digits");
    let job = std::fs::read_to_string(dir.0.join("release.ticad_job")).unwrap();
    assert!(!job.contains("overrides"), "{job}");
}

// req: REQ_OUT_163
#[test]
fn req_out_163_explain_prints_every_setting_with_its_origin() {
    let reg = registry();
    let dir = TempDir::new("explain");
    std::fs::write(dir.0.join("ticad.toml"), "[[output]]\ngenerator = \"gerber\"\ndecimal_digits = 5\nunits = \"mm\"\nx2 = false\n").unwrap();
    let mut e = open(&reg, &dir.0);
    for line in [
        "variant.add Lite",
        "job.new release",
        "job.add_step release gerber integer_digits=3 layers=F.Cu,B.Cu",
        "job.set release 0 gerber.decimal_digits 4",
        "job.set release 0 gerber.integer_digits 2",
    ] {
        ok(&reg, &mut e, line);
    }
    let text = ok(&reg, &mut e, "job.explain release 1").text;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "step 1 of output job `release`: gerber, source board");
    for line in [
        "variant = base (board)",
        "decimal_digits = 4 (job)",
        "integer_digits = 3 (step)",
        "layers = [\"F.Cu\", \"B.Cu\"] (step)",
        "units = \"mm\" (board)",
        "x2 = false (board)",
        "documentation: default",
    ] {
        assert!(lines.contains(&line), "no line {line:?} in:\n{text}");
    }
    // Every setting of the generator is listed, once.
    let gerber = reg_settings(&e);
    for name in &gerber {
        let count = lines.iter().filter(|l| l.starts_with(&format!("{name} = ")) || l.starts_with(&format!("{name}: "))).count();
        assert_eq!(count, 1, "setting {name} in:\n{text}");
    }

    ok(&reg, &mut e, "job.set release 1 variant Lite");
    ok(&reg, &mut e, "job.set release 1 enabled false");
    let text = ok(&reg, &mut e, "job.explain release 1").text;
    assert!(text.lines().any(|l| l == "variant = Lite (step)"), "{text}");
    assert!(text.lines().next().unwrap().ends_with(", disabled"), "{text}");

    assert!(run(&reg, &mut e, "job.explain release 2").is_error);
    assert!(run(&reg, &mut e, "job.explain absent 1").is_error);
    for line in [
        "job.set release 0 decimal_digits 4",
        "job.set release 0 plotter.decimal_digits 4",
        "job.set release 0 gerber.colour red",
        "job.set release 0 gerber.decimal_digits many",
        "job.set release 0 gerber.variant Lite",
        "job.set release 0 gerber.units",
    ] {
        let before = std::fs::read(dir.0.join("release.ticad_job")).unwrap();
        let r = run(&reg, &mut e, line);
        assert!(r.is_error, "{line}: {}", r.text);
        assert_eq!(std::fs::read(dir.0.join("release.ticad_job")).unwrap(), before, "{line}");
    }
}

/// The names of the settings of the Gerber generator.
fn reg_settings(e: &Engine) -> Vec<String> {
    let generators = e.output_registry(&[]).unwrap_or_else(|x| panic!("{}", x.0));
    generators.get("gerber").unwrap().settings().fields.iter().map(|f| f.name.to_owned()).collect()
}

struct Schemas;

impl JobSchemas for Schemas {
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>> {
        let rule = |name: &str, kind| ParamRule { name: name.into(), kind, required: false };
        (generator == "gerber").then(|| {
            vec![rule("name", ParamKind::Text), rule("units", ParamKind::Text), rule("digits", ParamKind::Int), rule("variant", ParamKind::Text)]
        })
    }
}

fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

fn board(entries: &[&str]) -> BoardSettings {
    BoardSettings::from([("gerber".to_owned(), entries.iter().map(|e| table(e)).collect())])
}

#[test]
fn job_settings_layers_replace_the_keys_they_name() {
    let text = "version = 1\n\n# all gerber steps\n[overrides.gerber]\nunits = \"inch\" # imperial\n\n[[step]]\ngenerator = \"gerber\"\nvariant = \"Lite\"\n\n[step.params]\ndigits = 4\n";
    let job = Job::parse("release", text).unwrap();
    let settings = job.effective_settings(1, &board(&["units = \"mm\"\ndigits = 6\nvariant = \"Full\"\nname = \"a\""])).unwrap();
    let got: Vec<(&str, String, SettingOrigin)> = settings.iter().map(|(k, s)| (k.as_str(), s.value.to_string(), s.origin)).collect();
    // The step's variant takes the place of the board's.
    assert_eq!(
        got,
        [
            ("digits", "4".to_owned(), SettingOrigin::Step),
            ("name", "\"a\"".to_owned(), SettingOrigin::Board),
            ("units", "\"inch\"".to_owned(), SettingOrigin::Job),
        ]
    );
    assert_eq!(job.to_text(), text);
}

#[test]
fn job_settings_picks_the_board_entry_by_name() {
    let step = |extra: &str| Job::parse("release", &format!("[[step]]\ngenerator = \"gerber\"\n{extra}")).unwrap();
    let units = |job: &Job, board: &BoardSettings| job.effective_settings(1, board).map(|s| s["units"].value.as_str().map(str::to_owned));
    let named = board(&["name = \"a\"\nunits = \"mm\"", "name = \"b\"\nunits = \"inch\""]);
    assert_eq!(units(&step("params = { name = \"b\" }\n"), &named).unwrap().as_deref(), Some("inch"));
    let refused = units(&step(""), &named).unwrap_err().to_string();
    assert!(refused.contains("2 [[output]] entries for `gerber`"), "{refused}");
    // Without a name the unnamed entry is the generator's own.
    let one_unnamed = board(&["name = \"a\"\nunits = \"mm\"", "units = \"inch\""]);
    assert_eq!(units(&step(""), &one_unnamed).unwrap().as_deref(), Some("inch"));
    assert_eq!(units(&step("params = { name = \"a\" }\n"), &one_unnamed).unwrap().as_deref(), Some("mm"));
}

#[test]
fn job_settings_overrides_are_edited_in_place() {
    let text = "version = 1\n\n[[step]]\ngenerator = \"gerber\"\n";
    let mut job = Job::parse("release", text).unwrap();
    job.set_override("gerber", "units", Some("inch".into()), &Schemas).unwrap();
    job.set_override("gerber", "digits", Some(5.into()), &Schemas).unwrap();
    assert_eq!(job.to_text(), format!("{text}\n[overrides.gerber]\ndigits = 5\nunits = \"inch\"\n"));
    assert_eq!(Job::parse("release", &job.to_text()).unwrap().overrides("gerber").len(), 2);
    job.set_override("gerber", "units", None, &Schemas).unwrap();
    job.set_override("gerber", "digits", None, &Schemas).unwrap();
    assert_eq!(job.to_text(), text);
    assert!(job.set_override("gerber", "digits", None, &Schemas).is_err());

    let mut inline = Job::parse("release", "overrides = { gerber = { digits = 2 } }\n").unwrap();
    inline.set_override("gerber", "units", Some("mm".into()), &Schemas).unwrap();
    assert_eq!(Job::parse("release", &inline.to_text()).unwrap().overrides("gerber").len(), 2);

    for bad in ["overrides = 1\n", "[overrides]\ngerber = 2\n"] {
        let refused = Job::parse("release", bad).unwrap_err().to_string();
        assert!(refused.contains("[overrides.<generator>]"), "{refused}");
    }
}

#[test]
fn job_settings_add_step_warns_when_the_board_entry_is_ambiguous() {
    let reg = registry();
    let dir = TempDir::new("ambiguous");
    std::fs::write(dir.0.join("ticad.toml"), "[[output]]\ngenerator = \"gerber\"\nname = \"a\"\n\n[[output]]\ngenerator = \"gerber\"\nname = \"b\"\n").unwrap();
    let mut e = open(&reg, &dir.0);
    ok(&reg, &mut e, "job.new release");
    let added = ok(&reg, &mut e, "job.add_step release gerber").text;
    assert!(added.contains("as step 1") && added.contains("warning:") && added.contains("2 [[output]] entries for `gerber`"), "{added}");
    let added = ok(&reg, &mut e, "job.add_step release gerber name=b").text;
    assert!(added.contains("as step 2") && !added.contains("warning:"), "{added}");
}

const BOM_PRESET: &str = "[[output]]\ngenerator = \"bom\"\nfile = \"{board}-parts.csv\"\ncolumns = [[\"Refs\", \"{refs}\"], [\"Value\", \"{value}\"]]\ngroup_by = [\"{value}\"]\n";

// req: REQ_OUT_163
#[test]
fn req_out_163_required_settings_may_come_from_the_board_or_the_job() {
    let reg = registry();
    let dir = TempDir::new("required");
    std::fs::write(dir.0.join("ticad.toml"), BOM_PRESET).unwrap();
    let mut e = open(&reg, &dir.0);
    ok(&reg, &mut e, "job.new release");
    // `file` and `columns` are required of a BOM, and the board has them.
    ok(&reg, &mut e, "job.add_step release bom");
    ok(&reg, &mut e, "job.set release 1 enabled false");
    ok(&reg, &mut e, "job.set release 1 enabled true");
    let out = dir.0.join("out");
    ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    let bom = std::fs::read_to_string(out.join("pic_programmer-parts.csv")).unwrap();
    assert!(bom.starts_with("Refs,Value"), "{bom}");

    // Without the board's preset the job's own settings serve, also where the job is imported.
    std::fs::remove_file(dir.0.join("ticad.toml")).unwrap();
    assert!(ok(&reg, &mut e, "job.explain release 1").text.contains("\nfile: not set (required)"));
    for line in [
        "job.set release 0 bom.file own.csv",
        "job.set release 0 bom.columns [['Ref','{refs}']]",
        "job.add_step release bom",
        "job.set release 2 file two.csv",
        "job.set release 2 file",
        "job.remove_step release 1",
    ] {
        ok(&reg, &mut e, line);
    }
    let other = dir.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::rename(dir.0.join("release.ticad_job"), other.join("shared.ticad_job")).unwrap();
    let imported = ok(&reg, &mut e, "job.import other/shared.ticad_job").text;
    assert!(!imported.contains("disabled"), "{imported}");
    ok(&reg, &mut e, &format!("job.run shared \"{}\"", out.display()));
    assert!(out.join("own.csv").is_file());

    // A job-level layer the board does not have is found on import, like a step's.
    std::fs::write(other.join("bad.ticad_job"), "[overrides.gerber]\nlayers = [\"In7.Cu\"]\n\n[[step]]\ngenerator = \"gerber\"\n").unwrap();
    let imported = ok(&reg, &mut e, "job.import other/bad.ticad_job").text;
    assert!(imported.contains("step 1 gerber disabled") && imported.contains("In7.Cu"), "{imported}");
}
