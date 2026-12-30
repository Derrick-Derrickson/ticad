//! Output path and name templates of jobs (T4.063).

use std::path::{Path, PathBuf};
use ticad_model::annot::vars::{GivenVars, variable_value};
use ticad_model::{Board, RevisionInfo};
use ticad_project::{Job, JobDate, JobTemplates, OutputItem, PathTemplateError, TemplateCtx, path_from};

/// The output folder; the templates only look at its name.
const ROOT: &str = "/job/out";
const DATE: JobDate = JobDate { year: 2026, month: 3, day: 9, hour: 7, minute: 5, second: 2 };

fn board() -> Board {
    let text = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (title_block (title "Motor/Driver: \"A\"") (rev "title-block-rev")))"#;
    let tree = ticad_sexpr::parse(text).unwrap();
    let mut b = ticad_model::read::board_from_tree(&tree, None).unwrap();
    b.project_revision = RevisionInfo { revision: "B".into(), history: Vec::new() };
    b.vars.user.insert("CUSTOMER".into(), "acme".into());
    b.vars.user.insert("LOT".into(), "${customer}-7".into());
    b.vars.user.insert("UP".into(), "..".into());
    b.vars.user.insert("BROKEN".into(), "${NOWHERE}".into());
    b.vars.user.insert("SUFFIX".into(), "${LAYER}".into());
    b.vars.user.insert("STAMP".into(), "${ProjectName}_${VARIANT}_${DATE:YYYYMMDD}".into());
    b
}

fn templates(text: &str) -> JobTemplates {
    JobTemplates::of(&Job::parse("release", text).unwrap()).unwrap()
}

fn resolve(job: &str, items: &[OutputItem]) -> Result<Vec<PathBuf>, PathTemplateError> {
    let board = board();
    let vars = |name: &str, given: GivenVars<'_>| variable_value(&board, name, given);
    templates(job).output_paths(items, &TemplateCtx { project: "amp-v1.2", date: DATE, root: Path::new(ROOT), vars: &vars })
}

fn item(step: usize, layer: Option<&'static str>, default_name: &'static str) -> OutputItem<'static> {
    OutputItem { step, variant: None, layer, default_name }
}

/// A one-step job with the given top level lines.
fn one_step(top: &str) -> String {
    format!("version = 1\n{top}\n[[step]]\ngenerator = \"gerber\"\n")
}

fn one(top: &str) -> Result<PathBuf, PathTemplateError> {
    resolve(&one_step(top), &[item(1, Some("F.Cu"), "amp-F_Cu.gbr")]).map(|mut p| p.remove(0))
}

// req: REQ_OUT_147
#[test]
fn req_out_147_output_paths_from_template_with_project_revision_variant_date_layer_title() {
    let job = r#"version = 1
output_path = "${PROJECTNAME}/rev-${Revision}/${VARIANT}"
file_name = "${projectname}_${TITLE}_${DATE}_${LAYER}.gbr"

[[step]]
generator = "gerber"

[[step]]
generator = "bom"
output_path = "bom/${LOT}"
file_name = "${DATE:YYYYMMDD-hhmmss}_${DATE:DD.MM.YY}.csv"

[[step]]
generator = "excellon"
"#;
    let items = [
        OutputItem { step: 1, variant: Some("Lite"), layer: Some("F.Cu"), default_name: "unused" },
        OutputItem { step: 1, variant: Some("Lite"), layer: Some("B.Cu"), default_name: "unused" },
        item(2, None, "unused"),
    ];
    let want = [
        "amp-v1.2/rev-B/Lite/amp-v1.2_Motor_Driver_ _A__2026-03-09_F.Cu.gbr",
        "amp-v1.2/rev-B/Lite/amp-v1.2_Motor_Driver_ _A__2026-03-09_B.Cu.gbr",
        // No variant is the base board; the step's folder is below the job's.
        "amp-v1.2/rev-B/base/bom/acme-7/20260309-070502_09.03.26.csv",
    ];
    let want: Vec<PathBuf> = want.iter().map(PathBuf::from).collect();
    assert_eq!(resolve(job, &items).unwrap(), want);
    // The date is the job's, so a second run gives the same names.
    assert_eq!(resolve(job, &items).unwrap(), want);

    // Without a file name template the generator's own name is kept.
    let job = one_step("output_path = \"${CUSTOMER}\"");
    assert_eq!(resolve(&job, &[item(1, None, "gerber/amp-F_Cu.gbr")]).unwrap(), [PathBuf::from("acme/gerber/amp-F_Cu.gbr")]);
    assert_eq!(one("").unwrap(), PathBuf::from("amp-F_Cu.gbr"));
}

// req: REQ_OUT_147
#[test]
fn template_rejects_path_escape() {
    for top in [
        "output_path = \"../elsewhere\"",
        "output_path = \"a/../../b\"",
        "output_path = \"..\\\\b\"",
        "output_path = \"/tmp/out\"",
        "output_path = \"C:/out\"",
        "output_path = \"\\\\\\\\server\\\\share\"",
    ] {
        assert!(matches!(one(top), Err(PathTemplateError::Escapes(_))), "{top}: {:?}", one(top));
    }
    // A value never adds a folder or climbs out of one.
    assert_eq!(one("output_path = \"${UP}/x\"").unwrap(), PathBuf::from("__/x/amp-F_Cu.gbr"));
    assert_eq!(one("output_path = \".${DATE:..}\"").unwrap(), PathBuf::from("___/amp-F_Cu.gbr"));
    assert_eq!(one("file_name = \"${DATE:/}x\"").unwrap(), PathBuf::from("_x"));
    // Going up is fine while it stays inside.
    assert_eq!(one("output_path = \"a/b/../c\"").unwrap(), PathBuf::from("a/c/amp-F_Cu.gbr"));

    // The job may allow it.
    let allow = "allow_outside_output_root = true\n";
    assert_eq!(one(&format!("{allow}output_path = \"../${{CUSTOMER}}\"")).unwrap(), PathBuf::from("../acme/amp-F_Cu.gbr"));
    assert_eq!(one(&format!("{allow}output_path = \"/srv/out\"")).unwrap(), PathBuf::from("/srv/out/amp-F_Cu.gbr"));

    // A generator's own name is never allowed to leave.
    for name in ["../x", "/x", "a//b", ""] {
        let got = resolve(&one_step(allow), &[item(1, None, name)]);
        assert!(matches!(got, Err(PathTemplateError::BadName(_))), "{name}: {got:?}");
    }
}

// req: REQ_OUT_147
#[test]
fn template_unknown_placeholder_is_an_error() {
    for (top, name) in [
        ("output_path = \"${NOPE}\"", "NOPE"),
        ("file_name = \"a-${Revison}.gbr\"", "Revison"),
        // A variable whose value cannot be resolved is not defined either.
        ("file_name = \"${BROKEN}\"", "BROKEN"),
    ] {
        let err = one(top).unwrap_err();
        assert!(matches!(&err, PathTemplateError::Unknown { name: n, .. } if n == name), "{top}: {err:?}");
        assert!(err.to_string().contains(name), "{err}");
    }
    for top in ["file_name = \"${TITLE\"", "file_name = \"${}\"", "file_name = \"${DATE:DD-MMM}\"", "file_name = \"a/b\"", "file_name = \"..\""] {
        assert!(matches!(one(top), Err(PathTemplateError::Syntax { .. })), "{top}: {:?}", one(top));
    }
    let got = resolve(&one_step("file_name = \"${LAYER}\""), &[item(1, None, "a.csv")]);
    assert!(matches!(got, Err(PathTemplateError::NoLayer(_))), "{got:?}");
    for top in ["file_name = 3", "output_path = true", "allow_outside_output_root = \"yes\""] {
        let got = JobTemplates::of(&Job::parse("release", &one_step(top)).unwrap());
        assert!(matches!(got, Err(PathTemplateError::Setting(_))), "{top}: {got:?}");
    }
}

// req: REQ_OUT_147
#[test]
fn template_two_outputs_with_one_name_are_an_error() {
    let job = "version = 1\nfile_name = \"${PROJECTNAME}.gbr\"\n[[step]]\ngenerator = \"gerber\"\n[[step]]\ngenerator = \"x\"\n";
    let got = resolve(job, &[item(1, Some("F.Cu"), "a"), item(1, Some("B.Cu"), "b")]);
    assert!(matches!(&got, Err(PathTemplateError::SameName { steps: (1, 1), .. })), "{got:?}");
    // Names that differ only in case are one file on some systems.
    let job = "version = 1\n[[step]]\ngenerator = \"gerber\"\n[[step]]\ngenerator = \"x\"\n";
    let got = resolve(job, &[item(1, None, "A.gbr"), item(2, None, "a.gbr")]);
    assert!(matches!(&got, Err(PathTemplateError::SameName { steps: (1, 2), .. })), "{got:?}");
    // The record of the outputs is not overwritten.
    let got = resolve(job, &[item(1, None, "outputs.lock")]);
    assert!(matches!(got, Err(PathTemplateError::BadName(_))), "{got:?}");
}

// req: REQ_OUT_147
#[test]
fn template_names_are_portable() {
    assert_eq!(one("file_name = \"a:b*c?d|e<f>g\"").unwrap(), PathBuf::from("a_b_c_d_e_f_g"));
    assert_eq!(one("file_name = \"${DATE:hh:mm}\"").unwrap(), PathBuf::from("07_05"));
    assert_eq!(one("output_path = \"con/x. \"\nfile_name = \"LPT1.gbr\"").unwrap(), PathBuf::from("_con/x__/_LPT1.gbr"));
}

// req: REQ_OUT_147
#[test]
fn template_job_placeholders_apply_inside_project_variables() {
    let job = one_step("file_name = \"${STAMP}-${SUFFIX}.gbr\"");
    let items = [item(1, Some("F.Cu"), "a"), item(1, Some("B.Cu"), "b")];
    let want = ["amp-v1.2_base_20260309-F.Cu.gbr", "amp-v1.2_base_20260309-B.Cu.gbr"].map(PathBuf::from);
    assert_eq!(resolve(&job, &items).unwrap(), want);
    let got = resolve(&one_step("file_name = \"${SUFFIX}\""), &[item(1, None, "a.csv")]);
    assert!(matches!(got, Err(PathTemplateError::NoLayer(_))), "{got:?}");
}

// req: REQ_OUT_147
#[test]
fn template_compares_files_and_not_path_text() {
    let allow = "allow_outside_output_root = true\n";
    let step = "[[step]]\ngenerator = \"x\"\n";
    // Out of the output folder and back in is the same file.
    let job = format!("version = 1\n{allow}{step}{step}output_path = \"../out\"\n");
    let got = resolve(&job, &[item(1, None, "x"), item(2, None, "x")]);
    assert!(matches!(&got, Err(PathTemplateError::SameName { steps: (1, 2), .. })), "{got:?}");
    assert_eq!(resolve(&job, &[item(2, None, "x")]).unwrap(), [PathBuf::from("x")]);
    for top in ["output_path = \"../out\"", "output_path = \"/job/OUT\""] {
        let got = resolve(&one_step(&format!("{allow}{top}")), &[item(1, None, "outputs.lock")]);
        assert!(matches!(got, Err(PathTemplateError::BadName(_))), "{top}: {got:?}");
    }
    // As a file in another folder sees them.
    let root = Path::new(ROOT);
    assert_eq!(path_from(root, Path::new(""), "a/x.gbr"), "a/x.gbr");
    assert_eq!(path_from(root, Path::new("a"), "a/x.gbr"), "x.gbr");
    assert_eq!(path_from(root, Path::new("a"), "b/x.gbr"), "../b/x.gbr");
    assert_eq!(path_from(root, Path::new("../acme"), "x.gbr"), "../out/x.gbr");
}

#[test]
fn job_date_from_unix_time_is_utc() {
    assert_eq!(JobDate::from_unix(1_773_039_902), DATE);
    let leap = JobDate { year: 2028, month: 2, day: 29, hour: 23, minute: 59, second: 59 };
    assert_eq!(JobDate::from_unix(1_835_481_599), leap);
}
