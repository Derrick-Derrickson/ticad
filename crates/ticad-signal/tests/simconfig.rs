//! Simulator configuration in `ticad.toml` (T4.022, ARCH_SIG_005).

use ticad_signal::simconfig::{Part, Placeholder, SimKind, load_simulators, parse_simulators};

const CONFIG: &str = r#"
[[simulator]]
name = "fake"
kind = "dc_drop"
format = "ipc2581"
options = { units = "mm" }
command = ["fake-solver", "--in={export}", "--out", "{run_dir}/out", "{project}-{revision}", "{{literal}}"]
result = "{run_dir}/limits.csv"
"#;

#[test]
fn simulator_config_parses_placeholders() {
    let sims = parse_simulators(CONFIG).unwrap();
    assert_eq!(sims.len(), 1);
    let s = &sims[0];
    assert_eq!((s.name.as_str(), s.kind, s.format.as_str()), ("fake", SimKind::DcDrop, "ipc2581"));
    assert_eq!(s.options.get("units").and_then(|v| v.as_str()), Some("mm"));
    assert_eq!(s.command[1].parts(), [Part::Text("--in=".into()), Part::Placeholder(Placeholder::Export)]);

    let value = |p| {
        match p {
            Placeholder::Export => "/run/board export.xml",
            Placeholder::RunDir => "/run",
            Placeholder::Project => "amp",
            Placeholder::Revision => "B",
        }
        .into()
    };
    let args: Vec<_> = s.command.iter().map(|a| a.expand(value)).collect();
    // One argument stays one argument, whatever the substituted value holds.
    assert_eq!(args, ["fake-solver", "--in=/run/board export.xml", "--out", "/run/out", "amp-B", "{literal}"]);
    assert_eq!(s.result.as_ref().unwrap().expand(value), "/run/limits.csv");
}

#[test]
fn simulator_config_reports_bad_entries() {
    for (from, to, wanted) in [
        ("{export}", "{nope}", "nope"),
        ("{export}", "{export", "brace"),
        ("{{literal}}", "a}b", "brace"),
        ("dc_drop", "magic", "magic"),
        ("name = \"fake\"", "name = \"\"", "name"),
        ("format = \"ipc2581\"", "format = \" \"", "format"),
        ("\"fake-solver\", ", "\"\", ", "program"),
        ("result =", "resutl =", "resutl"),
    ] {
        let text = CONFIG.replacen(from, to, 1);
        let e = parse_simulators(&text).unwrap_err().to_string();
        assert!(e.contains(wanted), "{to}: {e}");
    }
    let twice = format!("{CONFIG}{CONFIG}");
    assert!(parse_simulators(&twice).unwrap_err().to_string().contains("twice"));
}

#[test]
fn no_simulator_is_built_in() {
    assert!(parse_simulators("").unwrap().is_empty());
    assert!(parse_simulators("[[output]]\nname = \"x\"\n").unwrap().is_empty());
    let none = std::env::temp_dir().join(format!("ticad-simconfig-none-{}", std::process::id())).join("ticad.toml");
    assert!(load_simulators(&none).unwrap().is_empty());
}
