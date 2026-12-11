//! Output framework tests: generator interface, settings schema, OutputSink,
//! ticad.toml parsing with file:line errors, and thread-count independence.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_fab::fab_files;
use ticad_fab::framework::{
    default_outputs, load_outputs, run_outputs, OutputFile, Registry, Snapshot,
};

/// Every corpus board as (path, output name), sorted by path.
fn corpus_boards() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut v = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "kicad_pcb") {
                let name = p.file_stem().unwrap().to_string_lossy().into_owned();
                v.push((p, name));
            }
        }
    }
    v.sort();
    v
}

#[test]
fn framework_output_bytes_equal_previous_fab_output() {
    let reg = Registry::with_defaults();
    let defs = default_outputs();
    for (path, name) in corpus_boards() {
        let (board, _) = ticad_model::load(&path).unwrap();
        let expected: Vec<OutputFile> = fab_files(&board, &name)
            .into_iter()
            .map(|f| OutputFile {
                name: f.name,
                bytes: f.text.into_bytes(),
            })
            .collect();
        let snap = Snapshot::new(Arc::new(board), name.clone());
        let got = run_outputs(&snap, &reg, &defs, None).unwrap();
        assert_eq!(got.len(), expected.len(), "{name}: file count mismatch");
        for (g, e) in got.iter().zip(expected.iter()) {
            assert_eq!(g.name, e.name, "{name}: file name mismatch");
            assert_eq!(g.bytes, e.bytes, "{name}/{}: byte mismatch", g.name);
        }
    }
}

#[test]
fn output_bytes_identical_at_1_and_8_threads() {
    let reg = Registry::with_defaults();
    let defs = default_outputs();
    for (path, name) in corpus_boards() {
        let (board, _) = ticad_model::load(&path).unwrap();
        let snap = Snapshot::new(Arc::new(board), name.clone());
        let mut reference: Option<Vec<OutputFile>> = None;
        for threads in [1usize, 8] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let got = pool
                .install(|| run_outputs(&snap, &reg, &defs, None))
                .unwrap();
            match &reference {
                None => reference = Some(got),
                Some(want) => {
                    assert_eq!(want, &got, "{name}: output differs at {threads} threads")
                }
            }
        }
    }
}

#[test]
fn unknown_generator_or_setting_reported_with_file_and_line() {
    let reg = Registry::with_defaults();
    let dir = std::env::temp_dir().join(format!("ticad-fab-fw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // Unknown generator on line 3.
    let bad_gen_path = dir.join("bad_gen.toml");
    let bad_gen_src = "# comment\n[[output]]\ngenerator = \"no_such_gen\"\n";
    std::fs::write(&bad_gen_path, bad_gen_src).unwrap();
    let err = load_outputs(&bad_gen_path, &reg).unwrap_err();
    assert!(
        err.contains("bad_gen.toml") && err.contains(":3:") && err.contains("no_such_gen"),
        "expected file, line 3, and generator name in error: {err}"
    );

    // Unknown setting on line 4.
    let bad_set_path = dir.join("bad_set.toml");
    let bad_set_src = "[[output]]\ngenerator = \"gerber\"\n\nbogus_option = true\n";
    std::fs::write(&bad_set_path, bad_set_src).unwrap();
    let err = load_outputs(&bad_set_path, &reg).unwrap_err();
    assert!(
        err.contains("bad_set.toml") && err.contains(":4:") && err.contains("bogus_option"),
        "expected file, line 4, and setting name in error: {err}"
    );

    // Legacy [[output]] without generator still loads cleanly.
    let legacy_path = dir.join("legacy.toml");
    let legacy_src = r#"
[fields]
carry = ["*"]

[[output]]
file = "{board}-bom.csv"
kind = "bom"
columns = [["Qty", "{qty}"], ["Refs", "{refs}"]]
"#;
    std::fs::write(&legacy_path, legacy_src).unwrap();
    let defs = load_outputs(&legacy_path, &reg).unwrap();
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].generator, "bom");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fab_bytes_identical_before_and_after_on_corpus() {
    let reg = Registry::with_defaults();
    let defs = default_outputs();
    let dir = std::env::temp_dir().join(format!("ticad-fab-t2577-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, name) in corpus_boards() {
        let (board, _) = ticad_model::load(&path).unwrap();
        let expected: Vec<OutputFile> = fab_files(&board, &name)
            .into_iter()
            .map(|f| OutputFile {
                name: f.name,
                bytes: f.text.into_bytes(),
            })
            .collect();
        let snap = Snapshot::new(Arc::new(board.clone()), name.clone());
        let got = run_outputs(&snap, &reg, &defs, None).unwrap();
        assert_eq!(got, expected, "{name}: fab_files vs run_outputs mismatch");

        let board_dir = dir.join(&name);
        let written = ticad_fab::write_fab(&board, &board_dir, &name).unwrap();
        assert_eq!(written.len(), expected.len(), "{name}: written file count mismatch");
        for (path, exp) in written.iter().zip(expected.iter()) {
            assert_eq!(path.file_name().unwrap().to_string_lossy(), exp.name);
            let bytes = std::fs::read(path).unwrap();
            assert_eq!(bytes, exp.bytes, "{name}/{}: written bytes mismatch", exp.name);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
