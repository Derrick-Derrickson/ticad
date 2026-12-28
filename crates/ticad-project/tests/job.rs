//! Output job definitions (T4.005, REQ_OUT_144, REQ_OUT_145).

use std::path::PathBuf;
use ticad_project::{Job, JobError, JobSchemas, JobSource, JobStep, ParamKind, ParamRule, parse_job_param};

/// A stand-in for the generators' settings schemas, which live above this crate.
struct Schemas;

impl JobSchemas for Schemas {
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>> {
        let rule = |name: &str, kind, required| ParamRule { name: name.into(), kind, required };
        match generator {
            "plot" => Some(vec![
                rule("layers", ParamKind::TextList, false),
                rule("units", ParamKind::Text, false),
                rule("mirror", ParamKind::Bool, false),
                rule("digits", ParamKind::Int, false),
                rule("allowance", ParamKind::Float, false),
            ]),
            "table" => Some(vec![rule("file", ParamKind::Text, true), rule("columns", ParamKind::Any, false), rule("variant", ParamKind::Text, false)]),
            _ => None,
        }
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-job-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn params(pairs: &[(&str, toml::Value)]) -> toml::Table {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect()
}

fn step(generator: &str, p: &[(&str, toml::Value)]) -> JobStep {
    JobStep { generator: generator.into(), source: JobSource::Board, variant: None, params: params(p) }
}

fn generators(job: &Job) -> Vec<String> {
    job.steps().into_iter().map(|s| s.generator).collect()
}

// req: REQ_OUT_144
#[test]
fn req_out_144_job_is_ordered_list_with_variant_source_and_parameters() {
    let mut job = Job::new("release").unwrap();
    assert_eq!(job.name(), "release");
    assert!(job.steps().is_empty());

    let plot = JobStep {
        generator: "plot".into(),
        source: JobSource::Panel,
        variant: Some("Lite".into()),
        params: params(&[("units", "inch".into()), ("mirror", true.into())]),
    };
    let table = JobStep { source: JobSource::Drawing, ..step("table", &[("file", "a.csv".into())]) };
    job.add_step(plot.clone(), None, &Schemas).unwrap();
    job.add_step(table.clone(), None, &Schemas).unwrap();
    job.add_step(step("plot", &[]), Some(1), &Schemas).unwrap();
    assert_eq!(job.steps(), vec![step("plot", &[]), plot.clone(), table.clone()]);

    job.move_step(3, 1).unwrap();
    assert_eq!(job.steps(), vec![table.clone(), step("plot", &[]), plot.clone()]);
    job.move_step(1, 3).unwrap();
    job.remove_step(1).unwrap();
    assert_eq!(job.steps(), vec![plot, table]);

    job.set_variant(1, None).unwrap();
    job.set_variant(2, Some("Pro")).unwrap();
    job.set_source(1, JobSource::Board).unwrap();
    job.set_param(1, "digits", Some(5.into()), &Schemas).unwrap();
    let steps = job.steps();
    assert_eq!((steps[0].variant.as_deref(), steps[0].source), (None, JobSource::Board));
    assert_eq!(steps[0].params["digits"].as_integer(), Some(5));
    assert_eq!(steps[1].variant.as_deref(), Some("Pro"));

    // Positions count from 1 and stay inside the list.
    for bad in [job.remove_step(0), job.remove_step(3), job.move_step(1, 3), job.set_variant(9, None)] {
        assert!(matches!(bad, Err(JobError::NoStep(..))), "{bad:?}");
    }
    assert!(job.add_step(step("plot", &[]), Some(4), &Schemas).is_err());
}

#[test]
fn parameters_are_validated_against_the_generator_schema() {
    let mut job = Job::new("j").unwrap();
    let refused = [
        (step("nothing", &[]), "unknown generator"),
        (step("plot", &[("colour", "red".into())]), "unknown parameter `colour`"),
        (step("plot", &[("mirror", "yes".into())]), "parameter `mirror` expects"),
        (step("plot", &[("layers", toml::Value::Array(vec![1.into()]))]), "parameter `layers` expects"),
        (step("table", &[]), "missing required parameter `file`"),
        (step("table", &[("file", "a".into()), ("variant", "x".into())]), "step's variant"),
    ];
    for (s, want) in refused {
        let err = job.add_step(s, None, &Schemas).unwrap_err().to_string();
        assert!(err.contains(want), "{err} / {want}");
    }
    assert!(job.steps().is_empty(), "a refused step is not added");

    job.add_step(step("table", &[("file", "a.csv".into())]), None, &Schemas).unwrap();
    let before = job.to_text();
    assert!(job.set_param(1, "file", None, &Schemas).is_err(), "a required parameter cannot be removed");
    assert!(job.set_param(1, "file", Some(3.into()), &Schemas).is_err());
    assert!(job.set_param(1, "nope", Some(3.into()), &Schemas).is_err());
    assert_eq!(job.to_text(), before);

    assert_eq!(parse_job_param(ParamKind::Bool, "false").unwrap(), toml::Value::Boolean(false));
    assert_eq!(parse_job_param(ParamKind::Int, "-3").unwrap(), toml::Value::Integer(-3));
    assert_eq!(parse_job_param(ParamKind::Float, "0.05").unwrap(), toml::Value::Float(0.05));
    assert_eq!(parse_job_param(ParamKind::Text, "true").unwrap(), toml::Value::String("true".into()));
    let list = parse_job_param(ParamKind::TextList, "F.Cu, B.Cu").unwrap();
    assert_eq!(list, parse_job_param(ParamKind::TextList, "[\"F.Cu\", \"B.Cu\"]").unwrap());
    assert!(parse_job_param(ParamKind::Any, "[[\"Ref\", \"{refs}\"]]").unwrap().is_array());
    // A list or table that lost its double quotes is refused, not stored as a text.
    for broken in ["[[Ref,{refs}]]", "{F.Cu=yes}", "[1,"] {
        assert!(parse_job_param(ParamKind::Any, broken).is_err(), "{broken}");
    }
    for (kind, bad) in [(ParamKind::Bool, "yes"), (ParamKind::Int, "1.5"), (ParamKind::Float, "nan"), (ParamKind::TextList, "[1]")] {
        assert!(parse_job_param(kind, bad).is_err(), "{bad}");
    }
}

// req: REQ_OUT_145
#[test]
fn req_out_145_job_file_is_readable_text_and_round_trips() {
    let dir = TempDir::new("round");
    let mut job = Job::new("fab").unwrap();
    let p = [("units", "mm".into()), ("mirror", false.into()), ("digits", 6.into())];
    job.add_step(step("plot", &p), None, &Schemas).unwrap();
    job.add_step(step("table", &[("file", "a.csv".into())]), None, &Schemas).unwrap();
    job.save(&dir.0).unwrap();

    let path = dir.0.join("fab.ticad_job");
    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        written,
        "version = 1\n\n\
         [[step]]\ngenerator = \"plot\"\nsource = \"board\"\n\n\
         [step.params]\ndigits = 6\nmirror = false\nunits = \"mm\"\n\n\
         [[step]]\ngenerator = \"table\"\nsource = \"board\"\n\n\
         [step.params]\nfile = \"a.csv\"\n"
    );
    written.parse::<toml::Table>().unwrap();

    let loaded = Job::load(&dir.0, "fab").unwrap();
    assert_eq!(loaded.steps(), job.steps());
    loaded.save(&dir.0).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), written.as_bytes());

    let mut changed = Job::load(&dir.0, "fab").unwrap();
    changed.set_param(1, "digits", Some(5.into()), &Schemas).unwrap();
    changed.save(&dir.0).unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after.lines().count(), written.lines().count());
    let diff: Vec<_> = written.lines().zip(after.lines()).filter(|(a, b)| a != b).collect();
    assert_eq!(diff, vec![("digits = 6", "digits = 5")]);
}

/// A file a person edited: comments, their own key order and keys ticad does not know.
const BY_HAND: &str = "\
# Outputs for the prototype run.
version = 1
owner = \"lab\"

# Copper first.
[[step]]
source = \"board\"
generator = \"plot\"
note = \"keep me\"

[step.params]
units = \"mm\" # metric
future = 3
digits = 6

[step.extra]
a = 1

[[step]]
generator = \"later-generator\"

[tail]
z = 1
";

#[test]
fn unknown_keys_and_comments_are_kept_on_rewrite() {
    let same = Job::parse("h", BY_HAND).unwrap();
    assert_eq!(same.to_text(), BY_HAND);
    assert_eq!(same.steps()[1].source, JobSource::Board, "the source defaults to the board");

    let mut job = Job::parse("h", BY_HAND).unwrap();
    job.set_param(1, "units", Some("inch".into()), &Schemas).unwrap();
    assert_eq!(job.to_text(), BY_HAND.replace("units = \"mm\"", "units = \"inch\""));

    job.move_step(2, 1).unwrap();
    let text = job.to_text();
    assert_eq!(generators(&job), ["later-generator", "plot"]);
    assert_eq!(generators(&Job::parse("h", &text).unwrap()), ["later-generator", "plot"], "{text}");
    for kept in ["# Outputs for the prototype run.", "owner = \"lab\"", "# Copper first.", "note = \"keep me\"", "future = 3", "[step.extra]", "[tail]", "# metric"] {
        assert!(text.contains(kept), "lost {kept}:\n{text}");
    }
    let table = text.parse::<toml::Table>().unwrap();
    assert_eq!(table["step"][1]["extra"]["a"].as_integer(), Some(1), "{text}");
    assert_eq!(table["step"][1]["params"]["future"].as_integer(), Some(3), "{text}");

    // Windows line ends stay, so a change is still one line.
    let crlf = BY_HAND.replace('\n', "\r\n");
    let mut job = Job::parse("h", &crlf).unwrap();
    assert_eq!(job.to_text(), crlf);
    job.set_param(1, "digits", Some(4.into()), &Schemas).unwrap();
    assert_eq!(job.to_text(), crlf.replace("digits = 6", "digits = 4"));
}

#[test]
fn steps_keep_their_place_among_other_tables() {
    let headers = |job: &Job| job.to_text().lines().filter(|l| l.starts_with('[')).map(str::to_owned).collect::<Vec<_>>();
    let text = "[a]\n\n[b]\n\n[c]\n\n[[step]]\ngenerator = \"plot\"\n\n[[step]]\ngenerator = \"table\"\n\n[d]\n";
    let mut job = Job::parse("o", text).unwrap();
    job.move_step(2, 1).unwrap();
    assert_eq!(headers(&job), ["[a]", "[b]", "[c]", "[[step]]", "[[step]]", "[d]"]);
    assert_eq!(generators(&job), ["table", "plot"]);

    let mut job = Job::parse("o", "[a]\n").unwrap();
    job.add_step(step("plot", &[]), None, &Schemas).unwrap();
    assert_eq!(headers(&job), ["[a]", "[[step]]"]);
}

#[test]
fn a_value_change_leaves_the_layout_alone() {
    // Tables of other tools between the steps, and a table without its parent's header.
    let text = "[meta.info]\na = 1\n\n[[step]]\ngenerator = \"plot\"\n\n[tail]\nz = 1\n\n[[step]]\ngenerator = \"plot\"\n\n[step.params]\ndigits = 6\n";
    let mut job = Job::parse("l", text).unwrap();
    job.set_param(2, "digits", Some(5.into()), &Schemas).unwrap();
    assert_eq!(job.to_text(), text.replace("digits = 6", "digits = 5"));

    let mut job = Job::parse("l", text).unwrap();
    job.set_param(1, "digits", Some(4.into()), &Schemas).unwrap();
    assert_eq!(job.to_text(), text.replacen("\"plot\"\n", "\"plot\"\n\n[step.params]\ndigits = 4\n", 1));

    let mut job = Job::parse("l", text).unwrap();
    job.add_step(step("plot", &[]), None, &Schemas).unwrap();
    let after = job.to_text();
    assert!(after.starts_with("[meta.info]\na = 1\n\n[[step]]"), "{after}");
}

#[test]
fn bad_job_names_and_files_are_refused() {
    for name in ["", " ", "a/b", "a\\b", "..", ".hidden", "a:b", "x\n"] {
        assert!(matches!(Job::new(name), Err(JobError::BadName(_))), "{name:?}");
    }
    for text in ["step = 3", "[[step]]\nsource = \"board\"", "[[step]]\ngenerator = \"plot\"\nsource = \"moon\"", "[[step]]\ngenerator = \"plot\"\nparams = 1", "[[step]]\ngenerator = \"plot\"\nvariant = 1", "not toml =", "version = 2", "version = \"1\""] {
        assert!(matches!(Job::parse("j", text), Err(JobError::Format(..))), "{text:?}");
    }
    let dir = TempDir::new("new");
    Job::new("once").unwrap().create(&dir.0).unwrap();
    assert!(matches!(Job::new("once").unwrap().create(&dir.0), Err(JobError::Exists(_))));
    assert!(matches!(Job::load(&dir.0, "absent"), Err(JobError::Missing(_))));
}
