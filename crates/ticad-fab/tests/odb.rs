//! T4.038 ODB++ job export: directory and archive, counts and determinism (ARCH_OUT_004).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_fab::drill::spans::SpanKind;
use ticad_fab::drill::HoleOrigin;
use ticad_fab::fabmodel::{FabModel, FabOptions, FeatureShape, LayerFunction, LayerSide};
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::odb::{export_path, job, Job};
use ticad_model::stack::{StackKind, StackLayer};
use ticad_model::{FabProperty, MountType, Point};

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

/// Reads a length of the file, in millimetres, as nanometres.
fn nm(s: &str) -> i64 {
    (number(s) * 1e6).round() as i64
}

/// Returns the attributes of an `attrlist` file.
fn attrlist(tree: &Tree, layer: &str) -> BTreeMap<String, String> {
    text(tree, &format!("steps/pcb/layers/{layer}/attrlist"))
        .lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.starts_with('.'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Returns the attributes that the list of an insulating stack layer must hold.
fn slab(l: &StackLayer) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut put = |k: &str, v: String| out.insert(k.to_string(), v);
    put(".layer_dielectric", (l.thickness() as f64 / 1e6).to_string());
    if let Some(er) = l.slab.epsilon_r {
        put(".dielectric_constant", er.to_string());
    }
    if let Some(tan) = l.slab.loss_tangent {
        put(".loss_tangent", tan.to_string());
    }
    if !l.slab.material.is_empty() {
        put(".material", l.slab.material.replace(' ', "_"));
    }
    out
}

/// Checks the layer stack: the order of the copper and dielectric rows, and the attributes of
/// the copper, dielectric and solder mask layers.
fn check_stack(tree: &Tree, model: &FabModel) {
    let rows = matrix(tree);
    let stack = &model.stack.layers.layers;
    let written: Vec<&BTreeMap<String, String>> =
        rows.iter().filter(|r| r["TYPE"] == "SIGNAL" || r["TYPE"] == "DIELECTRIC").collect();
    let wanted: Vec<&StackLayer> = stack
        .iter()
        .filter(|l| matches!(l.kind, StackKind::Copper | StackKind::Dielectric))
        .collect();
    assert_eq!(written.len(), wanted.len());
    assert!(wanted.iter().any(|l| l.kind == StackKind::Dielectric));
    for (row, l) in written.iter().zip(wanted) {
        let name = row["NAME"].to_lowercase();
        let attrs = attrlist(tree, &name);
        if l.kind == StackKind::Dielectric {
            assert_eq!(row["TYPE"], "DIELECTRIC", "{}", l.name);
            assert_eq!(attrs, slab(l), "{name}");
        } else {
            assert_eq!(row["TYPE"], "SIGNAL", "{}", l.name);
            assert_eq!(name, l.name.to_lowercase());
            assert_eq!(attrs.len(), 1, "{name} {attrs:?}");
            // Micrometres.
            let weight = (number(&attrs[".copper_weight"]) * 1e3).round() as i64;
            assert_eq!(weight, l.thickness(), "{name}");
        }
    }
    let masks: Vec<&StackLayer> = stack.iter().filter(|l| l.kind == StackKind::SolderMask).collect();
    assert_eq!(masks.len(), 2);
    for l in masks {
        let name = l.name.to_lowercase();
        let row = rows.iter().find(|r| r["NAME"].to_lowercase() == name).unwrap();
        assert_eq!(row["TYPE"], "SOLDER_MASK");
        assert_eq!(attrlist(tree, &name), slab(l), "{name}");
    }
}

/// The attributes of one record by name, with the value of an option attribute.
type Record = BTreeMap<String, Option<u32>>;

/// Returns the attributes of every record of a features file, in record order.
fn attributes(features: &str) -> Vec<Record> {
    let names: Vec<&str> = lines_starting(features, "@")
        .map(|l| l.split_once(' ').unwrap().1)
        .collect();
    features
        .lines()
        .filter(|l| ["L ", "P ", "A ", "S "].iter().any(|p| l.starts_with(p)))
        .map(|line| {
            let Some((_, list)) = line.split_once(';') else { return Record::new() };
            list.split(',')
                .map(|a| {
                    let (n, v) = a.split_once('=').map_or((a, None), |(n, v)| (n, Some(v)));
                    let name = names[n.parse::<usize>().unwrap()].to_string();
                    (name, v.map(|v| v.parse().unwrap()))
                })
                .collect()
        })
        .collect()
}

/// Returns the position and net of every via.
fn via_sites(model: &FabModel) -> BTreeSet<(Point, Option<u32>)> {
    model
        .drills
        .iter()
        .filter(|s| !matches!(s.kind, SpanKind::BackDrill | SpanKind::PostMachining))
        .flat_map(|s| &s.tools)
        .flat_map(|t| &t.hits)
        .filter(|h| h.origin == HoleOrigin::Via)
        .map(|h| (h.at, h.attrs.net))
        .collect()
}

/// Checks `.pad_usage` and `.test_point` on the layers and `.drill` on the holes. Returns the
/// options that occur, by attribute.
fn check_feature_attributes(tree: &Tree, model: &FabModel) -> BTreeSet<(&'static str, u32)> {
    let mut seen = BTreeSet::new();
    let vias = via_sites(model);
    for layer in &model.layers {
        let name = layer.name.to_lowercase();
        let records = attributes(text(tree, &format!("steps/pcb/layers/{name}/features")));
        assert_eq!(records.len(), layer.features.len(), "{name}");
        for (f, got) in layer.features.iter().zip(records) {
            let mut wanted = Record::new();
            let usage = match &f.shape {
                _ if f.attrs.component.is_some() => Some(match f.attrs.property {
                    FabProperty::GlobalFiducial => 2,
                    FabProperty::LocalFiducial => 3,
                    _ => 0,
                }),
                FeatureShape::Flash { at, .. } if vias.contains(&(*at, f.attrs.net)) => Some(1),
                _ => None,
            };
            if let Some(usage) = usage {
                wanted.insert(".pad_usage".into(), Some(usage));
                seen.insert((".pad_usage", usage));
            }
            if f.attrs.component.is_some() && f.attrs.property == FabProperty::TestPoint {
                wanted.insert(".test_point".into(), None);
            }
            assert_eq!(got, wanted, "{name} {f:?}");
        }
    }
    let rows = matrix(tree);
    let drills = rows.iter().filter(|r| r["TYPE"] == "DRILL");
    for (row, span) in drills.zip(&model.drills) {
        let name = row["NAME"].to_lowercase();
        let records = attributes(text(tree, &format!("steps/pcb/layers/{name}/features")));
        let hits = span.tools.iter().flat_map(|t| t.hits.iter().map(move |h| (t, h)));
        for ((tool, hit), got) in hits.zip(records) {
            // Plated, non-plated and via.
            let kind = match (tool.plated, hit.origin) {
                (false, _) => 1,
                (true, HoleOrigin::Via) => 2,
                (true, HoleOrigin::Pad) => 0,
            };
            assert_eq!(got, Record::from([(".drill".into(), Some(kind))]), "{name} {hit:?}");
            seen.insert((".drill", kind));
        }
    }
    seen
}

/// Checks the attributes and property records of every component.
fn check_components(tree: &Tree, model: &FabModel) {
    for (side, wanted) in [("top", LayerSide::Top), ("bot", LayerSide::Bottom)] {
        let file = text(tree, &format!("steps/pcb/layers/comp_+_{side}/components"));
        assert!(file.contains("\n@0 .comp_mount_type\n@1 .no_pop\n"));
        let blocks: Vec<&str> = file.split("\nCMP ").skip(1).collect();
        let on_side: Vec<_> = model.components.iter().filter(|c| c.side == wanted).collect();
        assert_eq!(blocks.len(), on_side.len(), "{side}");
        for (block, c) in blocks.into_iter().zip(on_side) {
            let (head, attrs) = block.lines().next().unwrap().split_once(" ;").unwrap();
            assert_eq!(head.split(' ').nth(5).unwrap(), c.reference, "{side}");
            let mount = match c.mount {
                MountType::Smd => 1,
                MountType::ThroughHole => 2,
                MountType::Other => 0,
            };
            let no_pop = if c.fitted { "" } else { ",1" };
            assert_eq!(attrs, format!("0={mount}{no_pop}"), "{}", c.reference);

            let clean = |v: &str| v.replace('\'', "\u{2019}").replace(char::is_control, " ");
            let mut wanted = BTreeMap::from([("Value".to_string(), clean(&c.value))]);
            wanted.extend(c.fields.iter().map(|(k, v)| (k.replace(' ', "_"), clean(v))));
            let records: BTreeMap<String, String> = lines_starting(block, "PRP ")
                .map(|l| {
                    let (name, value) = l["PRP ".len()..].split_once(' ').unwrap();
                    let value = value.strip_prefix('\'').unwrap().strip_suffix('\'').unwrap();
                    (name.to_string(), value.to_string())
                })
                .collect();
            assert_eq!(records, wanted, "{}", c.reference);
        }
    }
}

/// Returns where a feature sits.
fn anchor(shape: &FeatureShape) -> Point {
    match shape {
        FeatureShape::Flash { at, .. } => *at,
        FeatureShape::Line { a, b, .. } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        FeatureShape::Arc { mid, .. } => *mid,
        FeatureShape::Region { points } => {
            let xs = || points.iter().map(|p| p.x);
            let ys = || points.iter().map(|p| p.y);
            Point::new(
                (xs().min().unwrap() + xs().max().unwrap()) / 2,
                (ys().min().unwrap() + ys().max().unwrap()) / 2,
            )
        }
    }
}

/// Checks the netlist points: one for each pin with copper or a hole, and one for each via.
fn check_netlist_points(netlist: &str, model: &FabModel) {
    // The pins that own a copper feature or a hole; the nearest pin of a number owns it.
    let mut owners = BTreeSet::new();
    let mut own = |component: &Option<Arc<str>>, pin: &Option<Arc<str>>, at: Point| {
        let (Some(component), Some(pin)) = (component, pin) else { return };
        let nearest = model
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.reference == **component)
            .flat_map(|(i, c)| c.pins.iter().enumerate().map(move |(j, p)| (i, j, p)))
            .filter(|(_, _, p)| p.number == **pin)
            .min_by(|a, b| a.2.at.dist(at).total_cmp(&b.2.at.dist(at)));
        if let Some((i, j, _)) = nearest {
            owners.insert((i, j));
        }
    };
    for layer in &model.layers {
        if !matches!(layer.function, LayerFunction::Copper { .. }) {
            continue;
        }
        for f in &layer.features {
            own(&f.attrs.component, &f.attrs.pin, anchor(&f.shape));
        }
    }
    let primary = model
        .drills
        .iter()
        .filter(|s| !matches!(s.kind, SpanKind::BackDrill | SpanKind::PostMachining));
    for hit in primary.flat_map(|s| &s.tools).flat_map(|t| &t.hits) {
        if hit.origin == HoleOrigin::Pad {
            own(&hit.attrs.component, &hit.attrs.pin, hit.at);
        }
    }

    let net = |n: Option<u32>| n.map_or(0, |n| n as usize + 1);
    let mut wanted: Vec<(usize, i64, i64)> = owners
        .iter()
        .map(|&(i, j)| {
            let p = &model.components[i].pins[j];
            (net(p.net), p.at.x, -p.at.y)
        })
        .collect();
    let vias = via_sites(model);
    wanted.extend(vias.iter().map(|&(at, n)| (net(n), at.x, -at.y)));
    wanted.sort_unstable();

    let points = netlist.split_once("#Netlist points\n#\n").unwrap().1;
    let mut got: Vec<(usize, i64, i64)> = points
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let n: usize = f[0].parse().unwrap();
            assert!(n <= model.nets.len(), "{l}");
            (n, nm(f[2]), nm(f[3]))
        })
        .collect();
    got.sort_unstable();
    assert!(!got.is_empty());
    assert_eq!(got.len(), owners.len() + vias.len());
    assert_eq!(got, wanted);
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

/// Checks that the matrix lists every drill span, with its subtype, holes and tools.
fn check_drill_rows(tree: &Tree, model: &FabModel) {
    let rows = matrix(tree);
    let drills: Vec<&BTreeMap<String, String>> = rows.iter().filter(|r| r["TYPE"] == "DRILL").collect();
    assert_eq!(drills.len(), model.drills.len());
    for (row, span) in drills.iter().zip(&model.drills) {
        let add_type = (span.kind == SpanKind::BackDrill).then_some("BACKDRILL");
        assert_eq!(row.get("ADD_TYPE").map(String::as_str), add_type, "{row:?}");
        assert_eq!(row["START_NAME"], span.span.start.name().to_uppercase());
        assert_eq!(row["END_NAME"], span.span.end.name().to_uppercase());
        let dir = format!("steps/pcb/layers/{}", row["NAME"].to_lowercase());
        let hits: usize = span.tools.iter().map(|t| t.hits.len()).sum();
        assert_eq!(records(text(tree, &format!("{dir}/features"))), hits);
        let tools = text(tree, &format!("{dir}/tools"));
        assert_eq!(tools.matches("TOOLS {").count(), span.tools.len());
    }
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
    check_drill_rows(tree, model);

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
    check_netlist_points(netlist, model);
    check_stack(tree, model);
    check_components(tree, model);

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
    let mut options = BTreeSet::new();
    // The second board has bottom components at many angles.
    for (dir, stem) in [("pic_programmer", "pic_programmer"), ("stickhub", "StickHub")] {
        let snap = load(&corpus_board(dir, stem));
        let model = FabModel::from_snapshot(&snap, &FabOptions::default()).unwrap();
        assert!(!model.drills.is_empty() && !model.components.is_empty());

        let root = temp.0.join(format!("{stem}-dir"));
        export_path(&snap, &Settings::new(), &root).unwrap();
        let tree = read_tree(&root);
        check_job(&tree, &model);
        options.extend(check_feature_attributes(&tree, &model));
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

    // Toeprints and vias, and plated, non-plated and via holes are all on these boards.
    for wanted in [(".pad_usage", 0), (".pad_usage", 1), (".drill", 0), (".drill", 1), (".drill", 2)] {
        assert!(options.contains(&wanted), "{wanted:?}");
    }

    // Unfitted parts, the other mount type and added fields, which these boards lack.
    let mut model = FabModel::from_snapshot(&pic_programmer(), &FabOptions::default()).unwrap();
    model.components[0].fitted = false;
    model.components[0].mount = MountType::Other;
    model.components[0].fields.insert("Maker part".into(), "5' long\nreel".into());
    check_components(Job::new(&model, "edited").files(), &model);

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

/// A four layer board with a distinct material in every slab, a back-drilled via and a via
/// with a counterbore.
const SPANS_BOARD: &str = r#"(kicad_pcb
  (version 20241229)
  (generator "pcbnew")
  (generator_version "9.0")
  (general (thickness 1.33))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (4 "In1.Cu" signal)
    (6 "In2.Cu" signal)
    (2 "B.Cu" signal)
    (25 "Edge.Cuts" user))
  (setup
    (stackup
      (layer "F.Mask" (type "Top Solder Mask") (thickness 0.012) (material "LPI top")
        (epsilon_r 3.4) (loss_tangent 0.025))
      (layer "F.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 1" (type "prepreg") (thickness 0.11) (material "PP1080")
        (epsilon_r 4.1) (loss_tangent 0.011))
      (layer "In1.Cu" (type "copper") (thickness 0.0175))
      (layer "dielectric 2" (type "core") (thickness 0.91) (material "FR4 core")
        (epsilon_r 4.6) (loss_tangent 0.018))
      (layer "In2.Cu" (type "copper") (thickness 0.018))
      (layer "dielectric 3" (type "prepreg") (thickness 0.17) (material "PP2116")
        (epsilon_r 4.3) (loss_tangent 0.013))
      (layer "B.Cu" (type "copper") (thickness 0.036))
      (layer "B.Mask" (type "Bottom Solder Mask") (thickness 0.014) (material "LPI bottom")
        (epsilon_r 3.2) (loss_tangent 0.021))))
  (net 0 "")
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (fill no)
    (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
  (via (at 10 10) (size 0.7) (drill 0.35) (layers "F.Cu" "B.Cu")
    (backdrill (size 0.5) (layers "F.Cu" "In1.Cu")) (net 0)
    (uuid "22222222-2222-2222-2222-222222222222"))
  (via (at 14 10) (size 0.9) (drill 0.35) (layers "F.Cu" "B.Cu")
    (front_post_machining counterbore (size 0.8) (depth 0.3)) (net 0)
    (uuid "33333333-3333-3333-3333-333333333333"))
)
"#;

#[test]
fn odb_stack_back_drill_and_layer_names() {
    let temp = Temp::new("spans");
    let board = temp.0.join("spans.kicad_pcb");
    std::fs::write(&board, SPANS_BOARD).unwrap();
    let mut model = FabModel::from_snapshot(&load(&board), &FabOptions::default()).unwrap();
    let tree = Job::new(&model, "spans").files().clone();
    check_stack(&tree, &model);
    check_feature_attributes(&tree, &model);
    check_drill_rows(&tree, &model);

    let kinds: Vec<SpanKind> = model.drills.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&SpanKind::BackDrill) && kinds.contains(&SpanKind::PostMachining));
    // Only the back drill has a subtype, and KiCad marks its back-drill layer in the same way.
    // The end layers differ: KiCad names the last layer cut, and a span of the model names
    // the layer that keeps its copper.
    let subtypes = |tree: &Tree| -> Vec<(String, String)> {
        matrix(tree)
            .into_iter()
            .filter_map(|r| Some((r.get("ADD_TYPE")?.clone(), r["START_NAME"].clone())))
            .collect()
    };
    let back_drill = [("BACKDRILL".to_string(), "F.CU".to_string())];
    assert_eq!(subtypes(&tree), back_drill);
    let out = temp.0.join("kicad");
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!(subtypes(&kicad_export(&board, &out)), back_drill);

    // A board layer with the name of a layer that the job adds gets a number.
    let mut rename = |function: LayerFunction, name: &str| {
        let layer = model.layers.iter_mut().find(|l| l.function == function).unwrap();
        layer.name = name.into();
        layer.features.len()
    };
    let outline = rename(LayerFunction::Profile, "dielectric_1");
    let paste = rename(LayerFunction::Paste(LayerSide::Top), "Comp_+_Top");
    let tree = Job::new(&model, "spans").files().clone();
    let rows = matrix(&tree);
    let kind_of = |name: &str| {
        let found: Vec<_> = rows.iter().filter(|r| r["NAME"] == name).collect();
        assert_eq!(found.len(), 1, "{name}");
        found[0]["TYPE"].as_str()
    };
    assert_eq!(kind_of("DIELECTRIC_1"), "DIELECTRIC");
    assert_eq!(kind_of("DIELECTRIC_1_2"), "DOCUMENT");
    assert_eq!(kind_of("COMP_+_TOP"), "COMPONENT");
    assert_eq!(kind_of("COMP_+_TOP_2"), "SOLDER_PASTE");
    assert!(outline > 0);
    for (name, count) in [("dielectric_1", 0), ("dielectric_1_2", outline), ("comp_+_top_2", paste)] {
        let file = text(&tree, &format!("steps/pcb/layers/{name}/features"));
        assert_eq!(records(file), count, "{name}");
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
