//! T4.037 IPC-2581 writer: revisions B and C, units and precision (ARCH_OUT_004).
//!
//! The schema is the published IPC-2581C XSD, which the `ipc2581` crate carries. No copy of the
//! revision B XSD is available to this repository, so the revision B test cannot validate
//! against it: it undoes the listed B differences and validates the result against revision C.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::LayerId;

/// The KiCad exporter needs more than ten minutes for a board above this size.
const KICAD_LIMIT: u64 = 20_000_000;

/// This function returns every corpus board in path order.
fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut v = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "kicad_pcb") {
                v.push(p);
            }
        }
    }
    v.sort();
    assert!(!v.is_empty(), "no corpus boards");
    v
}

fn corpus_board(stem: &str) -> PathBuf {
    corpus_boards()
        .into_iter()
        .find(|p| p.file_stem().unwrap() == stem)
        .unwrap_or_else(|| panic!("no corpus board {stem}"))
}

fn load(path: &Path) -> Snapshot {
    let (b, _) = ticad_model::load(path).unwrap();
    Snapshot::new(Arc::new(b), path.file_stem().unwrap().to_string_lossy())
}

fn export(snap: &Snapshot, settings: &[(&str, toml::Value)]) -> String {
    let mut s = Settings::new();
    for (k, v) in settings {
        s.set(*k, v.clone());
    }
    let def = OutputDef {
        generator: "ipc2581".into(),
        settings: s,
        name: None,
    };
    let mut files = run_outputs(snap, &Registry::with_defaults(), &[def], None).unwrap();
    assert_eq!(files.len(), 1);
    String::from_utf8(files.remove(0).bytes).unwrap()
}

/// Returns each start tag as its name and attributes. It reads ticad and KiCad output only.
fn tags(xml: &str) -> Vec<(&str, BTreeMap<&str, &str>)> {
    xml.split('<')
        .filter(|t| !t.starts_with(['/', '?', '!']) && !t.is_empty())
        .map(|t| {
            let body = t.split('>').next().unwrap().trim_end_matches('/');
            let (name, mut rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
            let mut attrs = BTreeMap::new();
            while let Some((key, tail)) = rest.split_once("=\"") {
                let (value, after) = tail.split_once('"').unwrap();
                attrs.insert(key.trim(), value);
                rest = after;
            }
            (name, attrs)
        })
        .collect()
}

// req: REQ_OUT_034
#[test]
fn req_out_034_ipc2581_revision_b_or_c() {
    for stem in ["ecc83-pp", "StickHub", "complex_hierarchy", "video"] {
        let snap = load(&corpus_board(stem));
        let c = export(&snap, &[("revision", "C".into())]);
        let b = export(&snap, &[("revision", "B".into())]);
        assert!(c.contains("<IPC-2581 revision=\"C\""), "{stem}");
        assert!(b.contains("<IPC-2581 revision=\"B\""), "{stem}");
        assert_eq!(export(&snap, &[]), c, "{stem}: revision C is the default");
        ipc2581::validate(&c).unwrap_or_else(|e| panic!("{stem} revision C: {e}"));

        // These are all the differences: the revision, the level of the function mode (B only),
        // and the type of the step (C only).
        let as_c = b
            .replace("<IPC-2581 revision=\"B\"", "<IPC-2581 revision=\"C\"")
            .replace(" mode=\"USERDEF\" level=\"1\"", " mode=\"USERDEF\"")
            .replace(&format!("<Step name=\"{stem}\">"), &format!("<Step name=\"{stem}\" type=\"BOARD\">"));
        assert!(b.contains(" level=\"1\""), "{stem}");
        assert!(!b.contains("type=\"BOARD\""), "{stem}");
        assert!(as_c == c, "{stem}: B differs from C in more than the listed places");
    }
    let mut s = Settings::new();
    s.set("revision", "A".into());
    let snap = load(&corpus_board("ecc83-pp"));
    let err = ticad_fab::ipc2581::export(&snap, &s, std::io::sink()).unwrap_err();
    assert!(err.contains("revision"), "{err}");
}

const LENGTHS: [&str; 14] = [
    "x", "y", "startX", "startY", "endX", "endY", "centerX", "centerY", "diameter", "width",
    "height", "lineWidth", "plusTol", "minusTol",
];

// req: REQ_OUT_035
#[test]
fn req_out_035_ipc2581_units_and_precision() {
    let snap = load(&corpus_board("StickHub"));
    let run = |units: &str, precision: i64| {
        export(&snap, &[("units", units.into()), ("precision", precision.into())])
    };
    let mm = run("mm", 6);
    let inch = run("inch", 4);
    let micron = run("micron", 1);
    ipc2581::validate(&inch).unwrap();
    ipc2581::validate(&micron).unwrap();
    assert!(inch.contains("<CadHeader units=\"INCH\""));
    assert!(micron.contains("<CadHeader units=\"MICRON\""));
    assert_eq!(export(&snap, &[]), mm, "millimetres with 6 places are the default");

    let mm_tags = tags(&mm);
    for (other, per_unit, places) in [(&inch, 25.4, 4), (&micron, 0.001, 1)] {
        let other_tags = tags(other);
        assert_eq!(mm_tags.len(), other_tags.len());
        // Half of the last digit of each file, in millimetres.
        let tolerance = 0.5e-6 + 0.5 * 10f64.powi(-places) * per_unit + 1e-9;
        let mut compared = 0;
        for ((name, a), (other_name, b)) in mm_tags.iter().zip(&other_tags) {
            assert_eq!(name, other_name);
            for key in LENGTHS {
                let Some(va) = a.get(key) else { continue };
                let vb = b[key];
                assert_eq!(va.split_once('.').unwrap().1.len(), 6, "{name} {key}={va}");
                assert_eq!(vb.split_once('.').unwrap().1.len(), places as usize, "{name} {key}={vb}");
                let (va, vb): (f64, f64) = (va.parse().unwrap(), vb.parse().unwrap());
                assert!((va - vb * per_unit).abs() <= tolerance, "{name} {key}: {va} {vb}");
                compared += 1;
            }
        }
        assert!(compared > 10_000, "{compared}");
    }
    for bad in [("units", toml::Value::from("furlong")), ("precision", 12.into())] {
        let mut s = Settings::new();
        s.set(bad.0, bad.1);
        assert!(ticad_fab::ipc2581::export(&snap, &s, std::io::sink()).is_err());
    }
}

/// The component, net and pad counts of one IPC-2581 file.
#[derive(Debug, PartialEq)]
struct Counts {
    components: BTreeSet<String>,
    nets: BTreeSet<String>,
    pads: BTreeSet<(String, String)>,
}

fn counts(xml: &str) -> Counts {
    let mut c = Counts {
        components: BTreeSet::new(),
        nets: BTreeSet::new(),
        pads: BTreeSet::new(),
    };
    for (name, a) in tags(xml) {
        if name == "Component" {
            c.components.insert(a["refDes"].to_string());
        }
        if let Some(net) = a.get("net") {
            // KiCad gives items without a net this name.
            if *net != "No Net" {
                c.nets.insert(net.to_string());
            }
        }
        if name == "PinRef" {
            // Pads without a number are mechanical. ticad leaves the number empty, and KiCad
            // names them PAD0, NPTH0 and so on.
            let invented = |pin: &str| {
                ["PAD", "NPTH"].iter().any(|prefix| {
                    pin.strip_prefix(prefix)
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                })
            };
            if let (Some(r), Some(pin)) = (a.get("componentRef"), a.get("pin"))
                && !pin.is_empty()
                && !invented(pin)
            {
                c.pads.insert((r.to_string(), pin.to_string()));
            }
        }
    }
    c
}

/// Exports a temporary copy of `board` with KiCad, so the corpus is not written to.
fn kicad_export(board: &Path, dir: &Path) -> String {
    let copy = dir.join(board.file_name().unwrap());
    std::fs::write(&copy, std::fs::read(board).unwrap()).unwrap();
    let project = board.with_extension("kicad_pro");
    if project.exists() {
        std::fs::write(copy.with_extension("kicad_pro"), std::fs::read(project).unwrap()).unwrap();
    }
    let out = dir.join("kicad.xml");
    let run = Command::new("kicad-cli")
        .args(["pcb", "export", "ipc2581", "-o"])
        .arg(&out)
        .arg(&copy)
        .output()
        .expect("kicad-cli");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    std::fs::read_to_string(out).unwrap()
}

#[test]
fn ipc2581_counts_match_kicad_export() {
    let dir = std::env::temp_dir().join(format!("ticad-ipc2581-{}", std::process::id()));
    for board in corpus_boards() {
        let name = board.display().to_string();
        let snap = load(&board);
        let ours = counts(&export(&snap, &[]));
        if std::fs::metadata(&board).unwrap().len() > KICAD_LIMIT {
            // The board is the oracle here.
            let footprints = &snap.board.footprints;
            assert_eq!(ours.components.len(), footprints.len(), "{name}: components");
            let pads: BTreeSet<_> = footprints
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.reference.is_empty())
                .flat_map(|(i, f)| f.pads.iter().map(move |p| (i, &p.number, p)))
                .filter(|(_, n, p)| !n.is_empty() && !p.layers.copper().is_empty())
                .map(|(i, n, _)| (i, n))
                .collect();
            assert_eq!(ours.pads.len(), pads.len(), "{name}: pads");
            continue;
        }
        std::fs::create_dir_all(&dir).unwrap();
        let theirs = counts(&kicad_export(&board, &dir));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(ours.components.len(), theirs.components.len(), "{name}: components");
        assert_eq!(ours.nets.len(), theirs.nets.len(), "{name}: nets");
        assert_eq!(ours.pads.len(), theirs.pads.len(), "{name}: pads");
    }
}

#[test]
fn ipc2581_is_deterministic() {
    let path = corpus_board("video");
    let snap = load(&path);
    let mut reference: Option<String> = None;
    for threads in [1usize, 2, 8] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let got = pool.install(|| export(&snap, &[]));
        match &reference {
            None => reference = Some(got),
            Some(want) => assert!(*want == got, "bytes differ at {threads} threads"),
        }
    }

    // The command streams the same bytes to its file.
    let dir = std::env::temp_dir().join(format!("ticad-ipc2581-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("video.xml");
    let mut engine = Engine::new();
    engine.open(&path).unwrap();
    let registry = ticad_edit::commands::registry();
    let params = Params::new().text("file", file.to_str().unwrap());
    let reply = registry.invoke(&mut engine, "export.ipc2581", params);
    assert!(!reply.is_error, "{}", reply.text);
    let written = std::fs::read_to_string(&file).unwrap();
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(left.len(), 1, "only the export file remains");
    assert!(written == reference.unwrap());
    assert!(snap.board.copper_stack().contains(&LayerId::F_CU));
}
