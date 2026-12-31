//! T4.037 IPC-2581 writer: revisions B and C, units and precision (ARCH_OUT_004).
//!
//! Revision C is validated against the published XSD, which the `ipc2581` crate carries, and
//! revision B against the B1 XSD, which `scripts/fetch-ipc2581-xsd.sh` gets.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock};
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

/// Validates against the published revision B1 schema. This uses `xmllint`, because the
/// validator of the `ipc2581` crate does not check the patterns that restrict names.
fn validate_b(xml: &str, what: &str) {
    static SCHEMA: LazyLock<String> = LazyLock::new(|| {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fetch-ipc2581-xsd.sh");
        let run = Command::new("bash").arg(script).output().expect("bash");
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        String::from_utf8(run.stdout).unwrap().trim().to_string()
    });
    let mut run = Command::new("xmllint")
        .args(["--noout", "--huge", "--schema", SCHEMA.as_str(), "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("xmllint (package libxml2-utils)");
    let mut stdin = run.stdin.take().unwrap();
    let (written, run) = std::thread::scope(|scope| {
        let write = scope.spawn(move || stdin.write_all(xml.as_bytes()));
        let run = run.wait_with_output().unwrap();
        (write.join().unwrap(), run)
    });
    let errors = String::from_utf8_lossy(&run.stderr);
    let shown: Vec<&str> = errors.lines().take(20).collect();
    assert!(run.status.success(), "{what} revision B: {}", shown.join("\n"));
    written.unwrap();
}

/// Checks that names are unique where they are declared and that every pin reference leads to a
/// pin of the package of a listed component.
fn check_references(xml: &str, what: &str) {
    let all = tags(xml);
    let mut packages: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut package = "";
    let mut components = BTreeMap::new();
    let mut nets = BTreeSet::new();
    for (name, a) in &all {
        match *name {
            "Package" => {
                package = a["name"];
                assert!(packages.insert(package, BTreeSet::new()).is_none(), "{what}: {package}");
            }
            "Pin" => {
                let pins = packages.get_mut(package).unwrap();
                assert!(pins.insert(a["number"]), "{what}: {package} pin {}", a["number"]);
            }
            "Component" => {
                let previous = components.insert(a["refDes"], a["packageRef"]);
                assert!(previous.is_none(), "{what}: {}", a["refDes"]);
            }
            "LogicalNet" => assert!(nets.insert(a["name"]), "{what}: net {}", a["name"]),
            _ => {}
        }
    }
    for (name, a) in &all {
        if *name == "PinRef" && !a["pin"].is_empty() {
            let pins = &packages[components[a["componentRef"]]];
            assert!(pins.contains(a["pin"]), "{what}: {} pin {}", a["componentRef"], a["pin"]);
        }
    }
}

// req: REQ_OUT_034
#[test]
fn req_out_034_ipc2581_revision_b_or_c() {
    let (mut slots, mut bracketed) = (false, false);
    let stems = [
        "ecc83-pp", "ecc83-pp_v2", "StickHub", "complex_hierarchy", "video", "tinytapeout-demo",
        "multichannel_mixer", "multichannel_mixer-unrouted", "sonde xilinx",
    ];
    for stem in stems {
        let snap = load(&corpus_board(stem));
        let c = export(&snap, &[("revision", "C".into())]);
        let b = export(&snap, &[("revision", "B".into())]);
        assert!(c.contains("<IPC-2581 revision=\"C\""), "{stem}");
        assert!(b.contains("<IPC-2581 revision=\"B\""), "{stem}");
        assert_eq!(export(&snap, &[]), c, "{stem}: revision C is the default");
        ipc2581::validate(&c).unwrap_or_else(|e| panic!("{stem} revision C: {e}"));
        validate_b(&b, stem);
        check_references(&b, stem);
        check_references(&c, stem);
        slots |= b.contains("<SlotCavity ");
        bracketed |= snap.board.nets.iter().any(|n| n.starts_with("Net-("));
    }
    assert!(slots, "no board with slots");
    assert!(bracketed, "no board with a net such as Net-(...)");
    let mut s = Settings::new();
    s.set("revision", "A".into());
    let snap = load(&corpus_board("ecc83-pp"));
    let err = ticad_fab::ipc2581::export(&snap, &s, std::io::sink()).unwrap_err();
    assert!(err.contains("revision"), "{err}");
}

/// Loads a two-layer board of `items` from a temporary file.
fn board_of(stem: &str, items: &str) -> Snapshot {
    let text = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "") (net 1 "/A") (net 2 "_A") (net 3 "Net-(D1-A)") (net 4 "~{{rst}}")
  {items})"#
    );
    let dir = std::env::temp_dir().join(format!("ticad-ipc2581-{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{stem}.kicad_pcb"));
    std::fs::write(&file, text).unwrap();
    let snap = load(&file);
    std::fs::remove_dir_all(&dir).unwrap();
    snap
}

#[test]
fn ipc2581_revision_b_names_stay_valid_and_distinct() {
    let footprint = |reference: &str, x: u32| {
        format!(
            r#"(footprint "My Lib:Odd, part (2)" (layer "F.Cu") (at {x} 20)
  (property "Reference" "{reference}" (at 0 -2) (layer "F.SilkS"))
  (property "Value" "a/b c" (at 0 2) (layer "F.Fab"))
  (pad "1:2" smd rect (at -3 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 1 "/A"))
  (pad "1_2" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 2 "_A"))
  (pad "1/2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 3 "Net-(D1-A)"))
  (pad "A#" thru_hole oval (at 4 0) (size 1.5 3) (drill oval 0.8 2) (layers "*.Cu" "*.Mask") (net 4 "~{{rst}}")))"#
        )
    };
    let items = [footprint("REF**", 20), footprint("REF**", 40), footprint("REF__", 60)].concat();
    let snap = board_of("odd names (v2)", &items);
    for revision in ["B", "C"] {
        let xml = export(&snap, &[("revision", revision.into())]);
        match revision {
            "B" => validate_b(&xml, "odd names"),
            _ => ipc2581::validate(&xml).unwrap(),
        }
        check_references(&xml, revision);
        let found = counts(&xml);
        assert_eq!(found.components.len(), 3, "{revision}");
        assert_eq!(found.nets.len(), 4, "{revision}: {:?}", found.nets);
        assert_eq!(found.pads.len(), 12, "{revision}: {:?}", found.pads);
    }
    let b = export(&snap, &[("revision", "B".into())]);
    // A name that is valid as it is does not change.
    assert!(b.contains("<LogicalNet name=\"_A\">"), "{b}");
    assert!(b.contains("<Component refDes=\"REF__\""), "{b}");
    // The slot is a stroke in board coordinates: 1.2 mm long, along Y.
    let from = &b[b.find("<SlotCavity ").unwrap()..];
    let slot = tags(&from[..from.find("</SlotCavity>").unwrap()]);
    let line = &slot.iter().find(|(n, _)| *n == "Line").unwrap().1;
    assert_eq!((line["startX"], line["endX"]), ("24.000000", "24.000000"));
    let ends: [f64; 2] = [line["startY"], line["endY"]].map(|v| v.parse().unwrap());
    assert!((ends[0] - ends[1]).abs() > 1.19 && (ends[0] + ends[1] + 40.0).abs() < 1e-6, "{ends:?}");
    assert!(slot.iter().any(|(n, a)| *n == "LineDesc" && a["lineWidth"] == "0.800000"));
}

/// Returns the points of the outline element `tag` in the Profile, in millimetres.
fn profile_points<'a>(xml: &'a str, tag: &str) -> Vec<BTreeMap<&'a str, &'a str>> {
    let (_, profile) = xml.split_once("<Profile>").unwrap();
    let profile = &profile[..profile.find("</Profile>").unwrap()];
    let (_, ring) = profile.split_once(&format!("<{tag}>")).unwrap();
    let ring = &ring[..ring.find(&format!("</{tag}>")).unwrap()];
    tags(ring).into_iter().map(|(_, a)| a).filter(|a| !a.is_empty()).collect()
}

#[test]
fn ipc2581_outer_profile_of_round_board() {
    let snap = board_of(
        "round",
        r#"(gr_circle (center 50 50) (end 80 50) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))
  (gr_rect (start 45 45) (end 55 55) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))"#,
    );
    let xml = export(&snap, &[]);
    ipc2581::validate(&xml).unwrap();
    let outer = profile_points(&xml, "Polygon");
    assert_eq!(outer.len(), 3, "a start and two half circles: {outer:?}");
    assert!(outer[1..].iter().all(|p| p["centerX"] == "50.000000" && p["centerY"] == "-50.000000"));
    assert_eq!(profile_points(&xml, "Cutout").len(), 5);
}

/// Returns the text of each `<tag>` element, without its end tag.
fn blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let named = format!("<{tag} ");
    xml.match_indices(&format!("<{tag}"))
        .map(|(i, _)| &xml[i..])
        .filter(|t| t.starts_with(&open) || t.starts_with(&named))
        .map(|t| &t[..t.find(&close).unwrap()])
        .collect()
}

/// Returns the least and greatest X of each `tag` contour in `xml`, in millimetres.
fn x_ranges(xml: &str, tag: &str) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = blocks(xml, tag)
        .iter()
        .map(|ring| {
            let x = tags(ring).into_iter().filter_map(|(_, a)| a.get("x").map(|x| x.parse::<f64>().unwrap()));
            x.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

// req: REQ_BRD_017
#[test]
fn req_brd_017_ipc2581_writes_each_disjoint_outline_as_a_body_of_its_own() {
    // A board with a round cut-out that has an island in it, and a round board beside it.
    let snap = board_of(
        "bodies",
        r#"(gr_rect (start 0 0) (end 30 30) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))
  (gr_circle (center 15 15) (end 25 15) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))
  (gr_rect (start 13 13) (end 17 17) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))
  (gr_circle (center 50 15) (end 60 15) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))"#,
    );
    for revision in ["B", "C"] {
        let xml = export(&snap, &[("revision", revision.into())]);
        match revision {
            "B" => validate_b(&xml, "three bodies"),
            _ => ipc2581::validate(&xml).unwrap(),
        }
        let steps = blocks(&xml, "Step");
        assert_eq!(steps.len(), 4, "{revision}: the board and three bodies");
        // The board's step places the bodies and has no profile of its own.
        assert!(!steps[0].contains("<Profile>"), "{revision}");
        let placed: Vec<&str> =
            tags(steps[0]).into_iter().filter(|(n, _)| *n == "StepRepeat").map(|(_, a)| a["stepRef"]).collect();
        let named: Vec<&str> = steps[1..].iter().map(|s| tags(s)[0].1["name"]).collect();
        assert_eq!(placed, named, "{revision}");

        let found: Vec<_> = steps[1..].iter().map(|s| (x_ranges(s, "Polygon"), x_ranges(s, "Cutout"))).collect();
        assert_eq!(
            found,
            [
                (vec![(0.0, 30.0)], vec![(5.0, 25.0)]),
                (vec![(40.0, 60.0)], vec![]),
                (vec![(13.0, 17.0)], vec![]),
            ],
            "{revision}"
        );
    }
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
