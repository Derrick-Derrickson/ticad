//! T4.038 ODB++ job export: directory and archive, counts and determinism (ARCH_OUT_004).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_fab::fabmodel::{FabModel, FabOptions, LayerSide};
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::odb::{export_path, job};

type Tree = BTreeMap<String, Vec<u8>>;

fn corpus_board(dir: &str, stem: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(dir)
        .join(format!("{stem}.kicad_pcb"))
}

fn pic_programmer() -> Snapshot {
    load(&corpus_board("pic_programmer", "pic_programmer"))
}

fn load(path: &Path) -> Snapshot {
    let (b, _) = ticad_model::load(path).unwrap();
    Snapshot::new(Arc::new(b), path.file_stem().unwrap().to_string_lossy())
}

/// A temporary directory that is removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_odb_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read_tree(root: &Path) -> Tree {
    fn walk(root: &Path, dir: &Path, out: &mut Tree) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(name, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = Tree::new();
    walk(root, root, &mut out);
    out
}

/// Unpacks an archive with the system tool and returns the files below its one root.
fn unpack(archive: &Path, into: &Path) -> (String, Tree) {
    std::fs::create_dir_all(into).unwrap();
    let mut command = if archive.extension().unwrap() == "zip" {
        let mut c = Command::new("unzip");
        c.arg("-q").arg(archive).arg("-d").arg(into);
        c
    } else {
        let mut c = Command::new("tar");
        c.arg("-xzf").arg(archive).arg("-C").arg(into);
        c
    };
    let out = command.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let roots: Vec<PathBuf> = std::fs::read_dir(into).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(roots.len(), 1, "{roots:?}");
    assert!(roots[0].join("symbols").is_dir());
    (roots[0].file_name().unwrap().to_string_lossy().into_owned(), read_tree(&roots[0]))
}

fn text<'a>(tree: &'a Tree, path: &str) -> &'a str {
    std::str::from_utf8(tree.get(path).unwrap_or_else(|| panic!("no {path}"))).unwrap()
}

/// Returns the `LAYER` blocks of the matrix.
fn matrix(tree: &Tree) -> Vec<BTreeMap<String, String>> {
    text(tree, "matrix/matrix")
        .split("LAYER {")
        .skip(1)
        .map(|block| {
            block
                .lines()
                .filter_map(|l| l.trim().split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        })
        .collect()
}

/// Counts the records of a features file and checks the count that it declares.
fn records(features: &str) -> usize {
    let n = features
        .lines()
        .filter(|l| ["L ", "P ", "A ", "S "].iter().any(|p| l.starts_with(p)))
        .count();
    let declared = features.lines().find_map(|l| l.strip_prefix("F ")).unwrap();
    assert_eq!(declared.parse::<usize>().unwrap(), n);
    n
}

fn lines_starting<'a>(s: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    s.lines().filter(move |l| l.starts_with(prefix))
}

fn number(s: &str) -> f64 {
    s.parse().unwrap()
}

/// Checks that each toeprint is where its package pin lands: mirrored, turned clockwise, moved.
fn check_placement(tree: &Tree) -> usize {
    let mut packages: Vec<Vec<(f64, f64)>> = Vec::new();
    for line in text(tree, "steps/pcb/eda/data").lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "PKG" => packages.push(Vec::new()),
            "PIN" => packages.last_mut().unwrap().push((number(f[3]), number(f[4]))),
            _ => {}
        }
    }
    let mut checked = 0;
    for side in ["top", "bot"] {
        let mut component = None;
        for line in text(tree, &format!("steps/pcb/layers/comp_+_{side}/components")).lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match f[0] {
                "CMP" => component = Some((number(f[2]), number(f[3]), number(f[4]), f[5], f[1])),
                "TOP" => {
                    let (x, y, rot, mirror, package) = component.unwrap();
                    let (mut px, py) = packages[package.parse::<usize>().unwrap()]
                        [f[1].parse::<usize>().unwrap()];
                    if mirror == "M" {
                        px = -px;
                    }
                    let (sin, cos) = rot.to_radians().sin_cos();
                    let at = (x + px * cos + py * sin, y - px * sin + py * cos);
                    let got = (number(f[2]), number(f[3]));
                    assert!(
                        (at.0 - got.0).abs() < 1e-3 && (at.1 - got.1).abs() < 1e-3,
                        "{side} {line}: package gives {at:?}"
                    );
                    checked += 1;
                }
                _ => {}
            }
        }
    }
    checked
}

/// Checks the whole job against the model that it was built from.
fn check_job(tree: &Tree, model: &FabModel) {
    for path in ["misc/info", "fonts/standard", "steps/pcb/stephdr", "steps/pcb/netlists/cadnet/netlist"] {
        assert!(!text(tree, path).is_empty(), "{path}");
    }
    assert!(text(tree, "misc/info").contains("UNITS=MM"));
    assert!(text(tree, "steps/pcb/profile").contains(" I\n"));

    // The matrix lists every layer and every drill span, and each has its directory.
    let rows = matrix(tree);
    let names: Vec<String> = rows.iter().map(|r| r["NAME"].to_lowercase()).collect();
    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
    for (i, r) in rows.iter().enumerate() {
        assert_eq!(r["ROW"], (i + 1).to_string());
        assert!(tree.contains_key(&format!("steps/pcb/layers/{}/features", names[i])), "{r:?}");
    }
    let dirs: BTreeSet<&str> = tree
        .keys()
        .filter_map(|p| p.strip_prefix("steps/pcb/layers/")?.split_once('/'))
        .map(|(d, _)| d)
        .collect();
    assert_eq!(dirs, names.iter().map(String::as_str).collect());
    for l in &model.layers {
        let name = l.name.to_lowercase();
        assert!(names.contains(&name), "{name}");
        let file = text(tree, &format!("steps/pcb/layers/{name}/features"));
        assert_eq!(records(file), l.features.len(), "{name}");
    }
    let drills: Vec<&BTreeMap<String, String>> = rows.iter().filter(|r| r["TYPE"] == "DRILL").collect();
    assert_eq!(drills.len(), model.drills.len());
    for (row, span) in drills.iter().zip(&model.drills) {
        assert_eq!(row["START_NAME"], span.span.start.name().to_uppercase());
        assert_eq!(row["END_NAME"], span.span.end.name().to_uppercase());
        let dir = format!("steps/pcb/layers/{}", row["NAME"].to_lowercase());
        let hits: usize = span.tools.iter().map(|t| t.hits.len()).sum();
        assert_eq!(records(text(tree, &format!("{dir}/features"))), hits);
        let tools = text(tree, &format!("{dir}/tools"));
        assert_eq!(tools.matches("TOOLS {").count(), span.tools.len());
    }

    // Components by side.
    for (side, wanted) in [("top", LayerSide::Top), ("bot", LayerSide::Bottom)] {
        let file = text(tree, &format!("steps/pcb/layers/comp_+_{side}/components"));
        let on_side: Vec<_> = model.components.iter().filter(|c| c.side == wanted).collect();
        assert_eq!(lines_starting(file, "CMP ").count(), on_side.len(), "{side}");
        let pins: usize = on_side.iter().map(|c| c.pins.len()).sum();
        assert_eq!(lines_starting(file, "TOP ").count(), pins, "{side}");
    }

    // Nets, with the one for what has no net.
    let eda = text(tree, "steps/pcb/eda/data");
    assert_eq!(lines_starting(eda, "NET ").count(), model.nets.len() + 1);
    let netlist = text(tree, "steps/pcb/netlists/cadnet/netlist");
    assert_eq!(lines_starting(netlist, "$").count(), model.nets.len() + 1);
    assert!(lines_starting(netlist, "0 ").count() + netlist.lines().count() > model.nets.len());

    // Every feature reference and subnet number names something that exists.
    let lyr: Vec<&str> = lines_starting(eda, "LYR ").next().unwrap().split(' ').skip(1).collect();
    let counts: Vec<usize> = lyr
        .iter()
        .map(|l| records(text(tree, &format!("steps/pcb/layers/{l}/features"))))
        .collect();
    let mut subnets: Vec<Vec<&str>> = Vec::new();
    for line in eda.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "NET" => subnets.push(Vec::new()),
            "SNT" => subnets.last_mut().unwrap().push(line),
            "FID" => assert!(f[3].parse::<usize>().unwrap() < counts[f[2].parse::<usize>().unwrap()]),
            _ => {}
        }
    }
    assert!(eda.contains("\nFID C ") && eda.contains("\nFID H ") && eda.contains("\nSNT VIA\n"));
    for (side, letter) in [("top", "T"), ("bot", "B")] {
        let file = text(tree, &format!("steps/pcb/layers/comp_+_{side}/components"));
        let mut component = 0usize;
        for line in file.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match f[0] {
                "#" => component = f.get(2).map_or(component, |n| n.parse().unwrap()),
                "TOP" => {
                    let net: usize = f[6].parse().unwrap();
                    let subnet: usize = f[7].parse().unwrap();
                    assert_eq!(subnets[net][subnet], format!("SNT TOP {letter} {component} {}", f[1]));
                }
                _ => {}
            }
        }
    }
    assert!(check_placement(tree) > 0);
}

// req: REQ_OUT_033
#[test]
fn req_out_033_odb_job_complete_as_directory_and_archive() {
    let temp = Temp::new("complete");
    // The second board has bottom components at many angles.
    for (dir, stem) in [("pic_programmer", "pic_programmer"), ("stickhub", "StickHub")] {
        let snap = load(&corpus_board(dir, stem));
        let model = FabModel::from_snapshot(&snap, &FabOptions::default()).unwrap();
        assert!(!model.drills.is_empty() && !model.components.is_empty());

        let root = temp.0.join(format!("{stem}-dir"));
        export_path(&snap, &Settings::new(), &root).unwrap();
        let tree = read_tree(&root);
        check_job(&tree, &model);
        // An older job is replaced.
        export_path(&snap, &Settings::new(), &root).unwrap();
        assert_eq!(read_tree(&root), tree);

        for suffix in ["tgz", "zip"] {
            let archive = temp.0.join(format!("{stem}.{suffix}"));
            export_path(&snap, &Settings::new(), &archive).unwrap();
            let (name, unpacked) = unpack(&archive, &temp.0.join(format!("{stem}-{suffix}-out")));
            assert_eq!(name, stem.to_lowercase());
            assert_eq!(unpacked, tree, "{suffix}");
        }
    }

    // A directory that holds something else is not replaced.
    let other = temp.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep.txt"), "keep").unwrap();
    assert!(export_path(&pic_programmer(), &Settings::new(), &other).is_err());
    assert!(other.join("keep.txt").is_file());

    // The generator and the command give the same job.
    let snap = pic_programmer();
    let mut settings = Settings::new();
    settings.set("format", toml::Value::String("zip".into()));
    let def = OutputDef { generator: "odb".into(), settings, name: None };
    let files = run_outputs(&snap, &Registry::with_defaults(), &[def], None).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "pic_programmer-odb.zip");

    let mut engine = Engine::new();
    engine.open(&corpus_board("pic_programmer", "pic_programmer")).unwrap();
    let registry = ticad_edit::commands::registry();
    let path = temp.0.join("pic_programmer.tgz");
    let params = Params::new().text("file", path.to_str().unwrap());
    let reply = registry.invoke(&mut engine, "export.odb", params);
    assert!(!reply.is_error, "{}", reply.text);
    let (_, from_command) = unpack(&path, &temp.0.join("command-out"));
    let direct = job(&snap, &Settings::new()).unwrap();
    assert_eq!(&from_command, direct.files());
}

/// Exports a copy of the board with KiCad and returns the job.
fn kicad_export(board: &Path, temp: &Path) -> Tree {
    let stem = board.file_stem().unwrap().to_string_lossy();
    let copy = temp.join(board.file_name().unwrap());
    std::fs::write(&copy, std::fs::read(board).unwrap()).unwrap();
    let project = board.with_extension("kicad_pro");
    if project.is_file() {
        std::fs::write(copy.with_extension("kicad_pro"), std::fs::read(project).unwrap()).unwrap();
    }
    let out = temp.join(format!("{stem}-kicad"));
    let run = Command::new("kicad-cli")
        .args(["pcb", "export", "odb", "--compression", "none", "-o"])
        .arg(&out)
        .arg(&copy)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    read_tree(&out)
}

/// The counts that two exporters of one board must agree on. The copper and mask layers are
/// found by their place in the matrix, because KiCad names the copper layers after the board.
fn counts(tree: &Tree) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let rows = matrix(tree);
    let of_type = |kind: &str| -> Vec<String> {
        rows.iter().filter(|r| r["TYPE"] == kind).map(|r| r["NAME"].to_lowercase()).collect()
    };
    let features = |layer: &str| records(text(tree, &format!("steps/pcb/layers/{layer}/features")));
    for (kind, label) in [("SIGNAL", "copper"), ("SOLDER_MASK", "mask")] {
        let layers = of_type(kind);
        assert_eq!(layers.len(), 2, "{kind} {layers:?}");
        for (side, layer) in ["top", "bottom"].into_iter().zip(&layers) {
            out.insert(format!("{side} {label}"), features(layer));
        }
    }
    out.insert("holes".into(), of_type("DRILL").iter().map(|l| features(l)).sum());
    // KiCad leaves out the component file of a side with nothing on it.
    for side in ["top", "bot"] {
        let path = format!("steps/pcb/layers/comp_+_{side}/components");
        let file = tree.get(&path).map_or("", |b| std::str::from_utf8(b).unwrap());
        out.insert(format!("{side} components"), lines_starting(file, "CMP ").count());
        out.insert(format!("{side} toeprints"), lines_starting(file, "TOP ").count());
    }
    let eda = text(tree, "steps/pcb/eda/data");
    out.insert("nets".into(), lines_starting(eda, "NET ").count());
    out
}

#[test]
fn odb_feature_counts_match_kicad_export() {
    let temp = Temp::new("kicad");
    for (dir, stem) in [("pic_programmer", "pic_programmer"), ("ecc83", "ecc83-pp")] {
        let path = corpus_board(dir, stem);
        let reference = kicad_export(&path, &temp.0);
        let ours = job(&load(&path), &Settings::new()).unwrap();
        assert_eq!(counts(ours.files()), counts(&reference), "{stem}");
    }
}

#[test]
fn odb_is_deterministic() {
    let temp = Temp::new("same");
    let snap = pic_programmer();
    for suffix in ["tgz", "zip"] {
        let export = |threads: usize, n: usize| {
            let path = temp.0.join(format!("{n}.{suffix}"));
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            pool.install(|| export_path(&snap, &Settings::new(), &path)).unwrap();
            let mut bytes = Vec::new();
            std::fs::File::open(path).unwrap().read_to_end(&mut bytes).unwrap();
            bytes
        };
        let first = export(1, 1);
        assert_eq!(first, export(8, 2), "{suffix}");
        assert_eq!(first, export(3, 3), "{suffix}");
        if suffix == "tgz" {
            // No time in the gzip header.
            assert_eq!(&first[4..8], &[0; 4]);
        }
    }
    // No owner, mode or time of the host in the tar entries.
    let out = Command::new("tar").args(["--numeric-owner", "--utc", "-tvzf"]).arg(temp.0.join("1.tgz")).output().unwrap();
    let listing = String::from_utf8(out.stdout).unwrap();
    assert!(!listing.is_empty());
    for line in listing.lines() {
        assert!(line.contains(" 0/0 ") && line.contains("1970-01-01 00:00"), "{line}");
        assert!(line.starts_with("-rw-r--r--") || line.starts_with("drwxr-xr-x"), "{line}");
    }
}
