//! Acceptance tests for T4.071: the ODB++ reader (`ARCH_IO_003`).

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use ticad_interop::import::odb::{
    read_job, read_job_with, FeatureKind, Job, Limits, Outline, SubnetKind, SymbolShape,
};
use ticad_model::Point;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-odb-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MATRIX: &str = "STEP {\n COL=1\n NAME=PCB\n}
LAYER {\n ROW=1\n CONTEXT=BOARD\n TYPE=COMPONENT\n NAME=COMP_+_TOP\n POLARITY=POSITIVE\n}
LAYER {\n ROW=2\n CONTEXT=BOARD\n TYPE=SIGNAL\n NAME=F.CU\n POLARITY=POSITIVE\n}
LAYER {\n ROW=3\n CONTEXT=BOARD\n TYPE=SIGNAL\n NAME=B.CU\n POLARITY=POSITIVE\n}
LAYER {\n ROW=4\n CONTEXT=BOARD\n TYPE=DRILL\n NAME=DRILL\n POLARITY=POSITIVE\n START_NAME=F.CU\n END_NAME=B.CU\n}
";

const PROFILE: &str = "UNITS=MM\n#\nF 1\nS P 0\nOB 0 0 I\nOS 0 20\nOS 30 20\nOS 30 0\nOS 0 0\nOE\nSE\n";

const COPPER: &str = "UNITS=MM
#
#Num Features
ID=12
F 5
$0 r250
$1 rect1200x1000xr100
$2 logo
@0 .smd
@1 .geometry
&0 R0603 pad
L 1 1 11 1 0 P 0;1=0;ID=4
P 5 5 1 P 0 8 90;0
A 11 1 13 3 11 3 0 N 0 N
T 2 2 standard P 0 1 1 0.5 'hello; world' 1
S P 0
OB 0 0 I
OS 1 0
OC 0 0 0.5 0 Y
OE
SE
";

const COMPONENTS: &str = "UNITS=MM
@0 .comp_mount_type
# CMP 0
ID=13
CMP 0 5 5 90 N R1 RES_0603;0=1
PRP Value '10 k'
TOP 0 4 5 90 N 1 0 1
TOP 1 6 5 90 N 0 0 2
#
";

const EDA: &str = "HDR test
UNITS=MM
LYR f.cu b.cu
# NET 0
NET $NONE$
SNT TOP T 0 1
NET GND
SNT TOP T 0 0
FID C 0 1
SNT TRC
FID C 0 0
# PKG 0
PKG R_0603 2 -1.5 -0.8 1.5 0.8
CT
OB -1.5 -0.8 I
OS 1.5 -0.8
OS -1.5 -0.8
OE
CE
PIN 1 S -1 0 0 U U
RC -1.6 -0.5 1.2 1
PIN 2 S 1 0 0 U U
CR 1 0 0.5
";

const TOOLS: &str = "UNITS=MM\nTHICKNESS=0\nTOOLS {\n NUM=1\n TYPE=VIA\n FINISH_SIZE=300\n DRILL_SIZE=400\n}\n";

/// A small job as (path, content) pairs.
fn job_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("matrix/matrix", MATRIX),
        ("misc/info", "UNITS=MM\nJOB_NAME=test\n"),
        ("steps/pcb/profile", PROFILE),
        ("steps/pcb/layers/f.cu/features", COPPER),
        ("steps/pcb/layers/b.cu/features", "UNITS=INCH\nF 1\n$0 r10\nL 0 0 0.1 0 0 P 0\n"),
        ("steps/pcb/layers/drill/features", "F 1\n$0 r400 M\nP 0.5 0.5 0 P 0 0\n"),
        ("steps/pcb/layers/drill/tools", TOOLS),
        ("steps/pcb/layers/comp_+_top/components", COMPONENTS),
        ("steps/pcb/eda/data", EDA),
        ("symbols/logo/features", "UNITS=MM\nF 1\n$0 r100\nL 0 0 1 1 0 P 0\n"),
    ]
}

fn write_dir(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

/// A tar archive of `(path, type flag, content)` entries.
fn tar(entries: &[(&str, u8, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, kind, content) in entries {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[124..135].copy_from_slice(format!("{:011o}", content.len()).as_bytes());
        h[156] = *kind;
        h[148..156].fill(b' ');
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(content.as_bytes());
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// A zip archive; `deflate` chooses the compression method.
fn zip(entries: &[(&str, &str)], deflate: bool) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, content) in entries {
        let packed = if deflate {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(content.as_bytes()).unwrap();
            e.finish().unwrap()
        } else {
            content.as_bytes().to_vec()
        };
        let mut crc = flate2::Crc::new();
        crc.update(content.as_bytes());
        // Version, flags, method, time, date, CRC, sizes, name and extra lengths.
        let mut common = Vec::new();
        for v in [20u16, 0, if deflate { 8 } else { 0 }, 0, 0] {
            common.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc.sum(), packed.len() as u32, content.len() as u32] {
            common.extend_from_slice(&v.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&[0; 2]);
        directory.extend_from_slice(b"PK\x01\x02\x14\x00");
        directory.extend_from_slice(&common);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&(out.len() as u32).to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    }
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

fn read_bytes(dir: &Path, name: &str, data: &[u8]) -> Result<Job, String> {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    read_job(&path).map_err(|e| e.to_string())
}

fn mm(x: f64, y: f64) -> Point {
    Point { x: (x * 1e6).round() as i64, y: (y * 1e6).round() as i64 }
}

#[test]
fn odb_reader_reads_hand_written_job() {
    let d = Scratch::new("hand");
    write_dir(&d.0, &job_files());
    let job = read_job(&d.0).unwrap();
    assert!(job.report.is_clean(), "{}", job.report.to_text());
    assert_eq!(job.step, "PCB");
    assert_eq!(job.layers.len(), 4);
    assert_eq!(job.profile.len(), 1);
    assert_eq!(job.profile[0].segments.len(), 4);

    let top = job.layer("f.cu").unwrap();
    assert_eq!(top.features.len(), 5);
    assert_eq!(top.symbols[0].shape, SymbolShape::Round { diameter: 250_000 });
    assert!(matches!(top.symbols[1].shape, SymbolShape::RoundedRect { radius: 100_000, corners: 0b1111, .. }));
    assert_eq!(top.symbols[2].shape, SymbolShape::User);
    assert_eq!(job.user_symbols["logo"].len(), 1);
    assert_eq!(top.features[0].attributes[".geometry"], "R0603 pad");
    assert_eq!(
        top.features[1].kind,
        FeatureKind::Pad { at: mm(5.0, 5.0), symbol: 1, resize: 1.0, rotation: 90.0, mirrored: false }
    );
    assert!(top.features[1].attributes.contains_key(".smd"));
    assert!(!top.features[2].positive);
    assert!(matches!(&top.features[3].kind, FeatureKind::Text { text, .. } if text == "hello; world"));
    assert!(matches!(&top.features[4].kind, FeatureKind::Surface { contours } if contours[0].segments[1].arc.is_some()));

    // Inch coordinates and mil symbol sizes.
    let bottom = job.layer("B.CU").unwrap();
    assert!(matches!(bottom.features[0].kind, FeatureKind::Line { to, .. } if to == mm(2.54, 0.0)));
    assert_eq!(bottom.symbols[0].shape, SymbolShape::Round { diameter: 254_000 });

    let drill = job.layer("drill").unwrap();
    assert_eq!((drill.start.as_deref(), drill.end.as_deref()), (Some("F.CU"), Some("B.CU")));
    assert_eq!(drill.symbols[0].shape, SymbolShape::Round { diameter: 400_000 });
    assert_eq!((drill.tools[0].finish_size, drill.tools[0].drill_size), (300_000, 400_000));
    assert_eq!(drill.tools[0].kind, "VIA");

    let r1 = &job.components[0];
    assert_eq!((r1.name.as_str(), r1.part.as_str(), r1.bottom), ("R1", "RES_0603", false));
    assert_eq!(r1.properties["Value"], "10 k");
    assert_eq!(r1.pins.len(), 2);
    assert_eq!(job.nets[r1.pins[0].net.unwrap()].name, "GND");

    assert_eq!(job.net_count(), 1);
    assert_eq!(job.nets[1].subnets[0].kind, SubnetKind::Toeprint { bottom: false, component: 0, pin: 0 });
    assert_eq!(job.nets[1].subnets[1].features[0].layer, "f.cu");
    let package = &job.packages[r1.package];
    assert_eq!((package.pins.len(), package.outlines.len()), (2, 1));
    assert!(matches!(package.pins[1].outlines[0], Outline::Circle { radius: 500_000, .. }));
}

#[test]
fn odb_reader_reads_archive_and_directory_identically() {
    let d = Scratch::new("archive");
    let files = job_files();
    let dir = d.0.join("job");
    write_dir(&dir, &files);
    let from_dir = read_job(&dir).unwrap();

    let nested: Vec<(String, &str)> = files.iter().map(|(p, c)| (format!("job/{p}"), *c)).collect();
    let nested: Vec<(&str, &str)> = nested.iter().map(|(p, c)| (p.as_str(), *c)).collect();
    for (tag, entries) in [("flat", &files), ("nested", &nested)] {
        let tarred = tar(&entries.iter().map(|(p, c)| (*p, b'0', *c)).collect::<Vec<_>>());
        for (name, data) in [
            (format!("{tag}.tar"), tarred.clone()),
            (format!("{tag}.tgz"), gzip(&tarred)),
            (format!("{tag}-stored.zip"), zip(entries, false)),
            (format!("{tag}-deflated.zip"), zip(entries, true)),
        ] {
            assert_eq!(read_bytes(&d.0, &name, &data).unwrap(), from_dir, "{name}");
        }
    }
}

/// A `.Z` stream of nine-bit literal codes, which holds for fewer than 255 bytes.
fn compress(data: &[u8]) -> Vec<u8> {
    assert!(data.len() < 255);
    let mut out = vec![0x1f, 0x9d, 0x90];
    let (mut acc, mut have) = (0u32, 0);
    for &byte in data {
        acc |= u32::from(byte) << have;
        have += 9;
        while have >= 8 {
            out.push(acc as u8);
            acc >>= 8;
            have -= 8;
        }
    }
    out.push(acc as u8);
    out
}

#[test]
fn odb_reader_expands_compressed_files_inside_a_job() {
    let d = Scratch::new("lzw");
    let dir = d.0.join("job");
    write_dir(&dir, &job_files());
    let plain = read_job(&dir).unwrap();
    std::fs::remove_file(dir.join("steps/pcb/profile")).unwrap();
    std::fs::write(dir.join("steps/pcb/profile.Z"), compress(PROFILE.as_bytes())).unwrap();
    assert_eq!(read_job(&dir).unwrap(), plain);
    // The plain and the compressed file together are ambiguous.
    std::fs::write(dir.join("steps/pcb/profile"), PROFILE).unwrap();
    assert!(read_job(&dir).unwrap_err().to_string().contains("more than once"));
}

#[test]
fn odb_reader_rejects_archive_path_escape() {
    let d = Scratch::new("escape");
    let inner = d.0.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    for evil in ["../evil", "job/../../evil", "/tmp/evil", "..\\evil", "C:/evil"] {
        let mut files = job_files();
        files.push((evil, "boom"));
        let tarred = tar(&files.iter().map(|(p, c)| (*p, b'0', *c)).collect::<Vec<_>>());
        for (name, data) in [("e.tgz", gzip(&tarred)), ("e.zip", zip(&files, true))] {
            let error = read_bytes(&inner, name, &data).unwrap_err();
            assert!(error.contains("unsafe path"), "{evil} in {name}: {error}");
        }
    }
    // A symbolic or hard link could point anywhere.
    for kind in *b"12" {
        let data = tar(&[("matrix/matrix", b'0', MATRIX), ("steps", kind, "")]);
        let error = read_bytes(&inner, "link.tar", &data).unwrap_err();
        assert!(error.contains("links"), "{error}");
    }
    // Nothing was written beside the archives.
    let written: Vec<_> = std::fs::read_dir(&d.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(written, ["inner"]);
}

#[test]
fn odb_reader_bounds_sizes() {
    let d = Scratch::new("bounds");
    let files = job_files();
    let path = d.0.join("job.zip");
    std::fs::write(&path, zip(&files, true)).unwrap();
    let base = Limits::default();
    for limits in [
        Limits { archive_bytes: 100, ..base },
        Limits { file_bytes: 100, ..base },
        Limits { total_bytes: 600, ..base },
        Limits { entries: 3, ..base },
    ] {
        assert!(read_job_with(&path, &limits).is_err(), "{limits:?}");
    }
}

/// Inputs that are small on disk but would take unbounded memory or give unusable values.
#[test]
fn odb_reader_rejects_hostile_records() {
    let long = "x".repeat(10_000);
    let repeated = format!("@0 .string\n&0 {long}\n$0 r10\n{}", "P 0 0 0 P 0 0;0=0\n".repeat(2_000));
    let twice = format!("{MATRIX}LAYER {{\n ROW=5\n NAME=f.cu\n}}\n");
    for (file, content, expected) in [
        ("steps/pcb/layers/f.cu/features", repeated.as_str(), "expand"),
        ("steps/pcb/layers/f.cu/features", "$0 r10\nP 0 0 0 P 0 8 nan\n", "not a number"),
        ("steps/pcb/layers/f.cu/features", "$0 r10\nP 0 0 -1 0 inf P 0 0\n", "not a number"),
        ("steps/pcb/layers/comp_+_top/components", "CMP 0 0 0 NaN N R1 P\n", "not a number"),
        ("matrix/matrix", twice.as_str(), "listed twice"),
    ] {
        let d = Scratch::new("hostile");
        let mut files = job_files();
        files.retain(|f| f.0 != file);
        files.push((file, content));
        write_dir(&d.0, &files);
        let error = read_job(&d.0).unwrap_err().to_string();
        assert!(error.contains(expected), "{file}: {error}");
    }
}

#[test]
fn odb_reader_leaves_feature_groups_out_of_nets() {
    let d = Scratch::new("group");
    let mut files = job_files();
    files.retain(|f| f.0 != "steps/pcb/eda/data");
    let eda = format!("{EDA}FGR TEXT\nFID C 0 2\n");
    files.push(("steps/pcb/eda/data", &eda));
    write_dir(&d.0, &files);
    let job = read_job(&d.0).unwrap();
    let ids: usize = job.nets.iter().flat_map(|n| &n.subnets).map(|s| s.features.len()).sum();
    assert_eq!(ids, 2);
    let items: Vec<&str> = job.report.entries().iter().map(|e| e.item.as_str()).collect();
    assert_eq!(items, ["FGR record"]);
}

#[test]
fn odb_reader_reports_what_it_does_not_read() {
    let d = Scratch::new("report");
    let mut files = job_files();
    files.retain(|f| f.0 != "steps/pcb/layers/b.cu/features");
    files.push(("steps/pcb/layers/b.cu/features", "F 3\n$0 mystery\n$1 rhplate200x100x20\nP 0 0 0 P 0 0\nP 1 1 1 P 0 0\nB 0 0 code\n"));
    write_dir(&d.0, &files);
    let job = read_job(&d.0).unwrap();
    let items: BTreeSet<&str> = job.report.entries().iter().map(|e| e.item.as_str()).collect();
    assert_eq!(
        items,
        BTreeSet::from(["B record", "feature count", "symbol mystery", "symbol rhplate200x100x20"])
    );
    let entry = job.report.entries().iter().find(|e| e.item == "symbol rhplate200x100x20").unwrap();
    assert_eq!(entry.reason, "standard symbol family rhplate is not supported");
    assert_eq!(entry.location.file.as_deref(), Some("steps/pcb/layers/b.cu/features"));
}

#[test]
fn odb_reader_never_panics_on_damaged_input() {
    let d = Scratch::new("damaged");
    let files = job_files();
    for data in [zip(&files, true), gzip(&tar(&files.iter().map(|(p, c)| (*p, b'0', *c)).collect::<Vec<_>>()))] {
        for cut in (0..data.len()).step_by(37) {
            let _ = read_bytes(&d.0, "cut", &data[..cut]);
            let mut flipped = data.clone();
            flipped[cut] ^= 0x55;
            let _ = read_bytes(&d.0, "flipped", &flipped);
        }
    }
    // Every prefix of each text file of the job.
    let dir = d.0.join("job");
    write_dir(&dir, &files);
    for (path, content) in &files {
        for cut in (0..content.len()).step_by(7) {
            std::fs::write(dir.join(path), &content[..cut]).unwrap();
            let _ = read_job(&dir);
        }
        std::fs::write(dir.join(path), content).unwrap();
    }
}

fn corpus_board() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb")
}

#[test]
fn odb_reader_reads_kicad_written_job() {
    let source = corpus_board();
    let installed = std::process::Command::new("kicad-cli").arg("--version").output().is_ok();
    if !source.exists() || !installed {
        if std::env::var_os("TICAD_NO_CORPUS").is_some() {
            eprintln!("odb_reader_reads_kicad_written_job: skipped because TICAD_NO_CORPUS is set");
            return;
        }
        panic!("provide the corpus and kicad-cli, or set TICAD_NO_CORPUS=1 to skip");
    }
    let d = Scratch::new("kicad");
    let board_path = d.0.join("board.kicad_pcb");
    std::fs::copy(&source, &board_path).unwrap();
    let exported = d.0.join("job");
    let status = std::process::Command::new("kicad-cli")
        .args(["pcb", "export", "odb", "--compression", "none", "--output"])
        .arg(&exported)
        .arg(&board_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb export odb failed");
    let (board, _) = ticad_model::read::load(&board_path).unwrap();
    let job = read_job(&exported).unwrap();
    assert!(job.report.is_clean(), "{}", job.report.to_text());

    let signals: Vec<_> = job
        .layers
        .iter()
        .filter(|l| matches!(l.kind.as_str(), "SIGNAL" | "POWER_GROUND" | "MIXED"))
        .collect();
    assert_eq!(signals.len(), 2, "copper layers");
    assert!(signals.iter().all(|l| !l.features.is_empty()));
    assert!(!job.profile.is_empty());

    // Each layer holds the number of features its file declares.
    for layer in &job.layers {
        let dir = exported.join("steps").join(job.step.to_lowercase()).join("layers");
        let path = dir.join(layer.name.to_lowercase()).join("features");
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let declared: usize = text.lines().find_map(|l| l.strip_prefix("F ")?.trim().parse().ok()).unwrap_or(0);
        assert_eq!(layer.features.len(), declared, "{}", layer.name);
    }
    let holes = board.vias.iter().count()
        + board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.drill.is_some()).count();
    let drilled: usize = job.layers.iter().filter(|l| l.kind == "DRILL").map(|l| l.features.len()).sum();
    assert_eq!(drilled, holes, "drilled holes");

    assert_eq!(job.components.len(), board.footprints.iter().count(), "components");
    let nets: BTreeSet<_> = board
        .footprints
        .iter()
        .flat_map(|f| &f.pads)
        .map(|p| p.net)
        .chain(board.tracks.iter().map(|t| t.net))
        .chain(board.vias.iter().map(|v| v.net))
        .filter(|n| !board.nets[n.0 as usize].is_empty())
        .collect();
    assert_eq!(job.net_count(), nets.len(), "nets");
}
