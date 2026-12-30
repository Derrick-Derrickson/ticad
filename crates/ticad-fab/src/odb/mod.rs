//! ODB++ generator (`REQ_OUT_033`, `ARCH_OUT_004`): a [`FabModel`] as a job tree, written as
//! a directory or as a `.tgz` or `.zip` archive of that tree.
//!
//! The tree holds `matrix`, `misc`, `fonts`, `symbols`, and the step `pcb` with its profile,
//! layers, drill tools, components, `eda` data and `cadnet` netlist. Units are metric.
//!
//! The bytes depend only on the model and the name: entries are in path order, dates, owners
//! and modes are fixed, and each layer file is one parallel task.

mod eda;
mod features;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use ticad_geom::par::{par_items, NoCtx};
use ticad_model::stack::{StackKind, StackLayer};
use ticad_model::{LayerId, Point};

use crate::drill::spans::SpanKind;
use crate::fabmodel::{FabModel, FabOptions, LayerFunction, LayerSide};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::variant::{add_variant_settings, NotFittedMode};
use features::{mm, Symbols};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The longest entity name the specification allows.
const NAME_LIMIT: usize = 64;
/// The date of the job. A clock reading would change the bytes of every export.
const DATE: &str = "19700101.000000";
/// The same date for zip entries, which cannot go before 1980: 1 January 1980.
const ZIP_DATE: u16 = 0x0021;
const STEP: &str = "steps/pcb";
/// The component layers of the top and bottom sides.
const COMPONENT_LAYERS: [&str; 2] = ["comp_+_top", "comp_+_bot"];

/// Returns the name of the dielectric layer `number`, which counts from 1 at the top.
fn dielectric_name(number: usize) -> String {
    format!("dielectric_{number}")
}

/// How the job tree is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    Directory,
    #[default]
    Tgz,
    Zip,
}

impl Format {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dir" => Ok(Self::Directory),
            "" | "tgz" => Ok(Self::Tgz),
            "zip" => Ok(Self::Zip),
            other => Err(format!("setting `format`: unknown ODB++ format `{other}` (expected dir, tgz or zip)")),
        }
    }

    /// Returns the format that the name of `path` asks for; any other name is a directory.
    fn of_path(path: &Path) -> Self {
        let name = path.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".tgz") || name.ends_with(".tar.gz") {
            Self::Tgz
        } else if name.ends_with(".zip") {
            Self::Zip
        } else {
            Self::Directory
        }
    }
}

/// Returns `s` as one word of a record.
fn token(s: &str) -> String {
    if s.is_empty() {
        return "UNNAMED".into();
    }
    s.replace(|c: char| c.is_whitespace() || c.is_control() || c == ';', "_")
}

/// Returns `s` as an entity name, which is also a file name: lower case letters, digits and
/// `-_+.`, not starting with `-+.` nor ending with `.`.
fn entity(s: &str) -> String {
    let mut name: String = s
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_alphanumeric() || "-_+.".contains(c) { c } else { '_' })
        .take(NAME_LIMIT)
        .collect();
    while name.starts_with(['-', '+', '.']) {
        name.remove(0);
    }
    while name.ends_with('.') {
        name.pop();
    }
    if name.is_empty() {
        "job".into()
    } else {
        name
    }
}

/// Writes each of `raw` with `write`, and adds a number to make the results different.
fn distinct(raw: &[&str], write: fn(&str) -> String) -> Vec<String> {
    let mut used = BTreeSet::new();
    let kept: Vec<bool> = raw
        .iter()
        .map(|s| write(s) == *s && used.insert(s.to_string()))
        .collect();
    let mut next: BTreeMap<String, usize> = BTreeMap::new();
    raw.iter()
        .zip(kept)
        .map(|(s, kept)| {
            if kept {
                return s.to_string();
            }
            let base = write(s);
            let mut name = base.clone();
            let n = next.entry(base.clone()).or_insert(1);
            while !used.insert(name.clone()) {
                *n += 1;
                name = format!("{base}_{n}");
            }
            name
        })
        .collect()
}

/// One layer of the matrix.
struct Row {
    name: String,
    kind: &'static str,
    /// The `ADD_TYPE` subtype, which only a back drill has.
    add_type: Option<&'static str>,
    /// The first and last copper layer of a drill layer.
    span: Option<(String, String)>,
}

/// The files of one layer directory.
type LayerFiles = Vec<(&'static str, String)>;

/// A job tree in memory.
pub struct Job {
    /// The name of the job, which is the root directory of an archive.
    pub name: String,
    /// The files by path below the root, with `/` between the parts.
    files: BTreeMap<String, Vec<u8>>,
}

impl Job {
    /// Builds the job tree of `model` under the job name `name`.
    pub fn new(model: &FabModel, name: &str) -> Job {
        let name = entity(name);
        let design = eda::Design::new(model);
        let symbols = Symbols::collect(model);
        let vias = design.via_sites();

        // The layers with features: those of the model, then one for each drill span. The
        // feature references of `eda/data` count them in this order.
        let mut raw: Vec<String> = model.layers.iter().map(|l| l.name.clone()).collect();
        raw.extend(model.drills.iter().map(|s| {
            let kind = match s.kind {
                SpanKind::BackDrill => "backdrill",
                SpanKind::PostMachining => "machining",
                _ => "drill",
            };
            format!("{kind}_{}-{}", s.span.start.name(), s.span.end.name())
        }));
        // The job adds component and dielectric layers, whose names a board layer must not
        // take: they come first, so that the board layer is the one that gets a number.
        let mut reserved: Vec<String> = COMPONENT_LAYERS.map(String::from).into();
        let dielectrics = model.stack.layers.layers.iter();
        let dielectrics = dielectrics.filter(|l| l.kind == StackKind::Dielectric).count();
        reserved.extend((1..=dielectrics).map(dielectric_name));
        let raw: Vec<&str> = reserved.iter().chain(&raw).map(String::as_str).collect();
        let layers = distinct(&raw, entity).split_off(reserved.len());

        let indices: Vec<usize> = (0..layers.len()).collect();
        let built: Vec<LayerFiles> = par_items(&indices, &NoCtx, |_, &i, _| {
            match i.checked_sub(model.layers.len()) {
                None => vec![("features", features::layer(model, i, &symbols, &vias))],
                Some(span) => vec![
                    ("features", features::drill_layer(&model.drills[span])),
                    ("tools", features::tools(&model.drills[span])),
                ],
            }
        })
        .expect("no cancellation");

        let mut job = Job { name, files: BTreeMap::new() };
        for (layer, files) in layers.iter().zip(built) {
            for (file, text) in files {
                job.add(format!("{STEP}/layers/{layer}/{file}"), text);
            }
        }

        let copper: BTreeMap<LayerId, &str> = model
            .layers
            .iter()
            .zip(&layers)
            .filter(|(l, _)| l.layer.is_copper())
            .map(|(l, n)| (l.layer, n.as_str()))
            .collect();
        let (rows, dielectrics) = matrix_rows(model, &layers, &copper);
        for (layer, attrs) in dielectrics {
            job.add(
                format!("{STEP}/layers/{layer}/features"),
                features::FeatureFile::default().finish(),
            );
            job.add(format!("{STEP}/layers/{layer}/attrlist"), attrs);
        }
        for (l, layer) in model.layers.iter().zip(&layers) {
            job.add(format!("{STEP}/layers/{layer}/attrlist"), layer_attributes(model, &l.name));
        }
        for layer in &layers[model.layers.len()..] {
            job.add(format!("{STEP}/layers/{layer}/attrlist"), String::new());
        }

        let (data, components) = eda::files(&design, &layers);
        for (layer, text) in COMPONENT_LAYERS.into_iter().zip(components) {
            job.add(format!("{STEP}/layers/{layer}/components"), text);
            job.add(
                format!("{STEP}/layers/{layer}/features"),
                features::FeatureFile::default().finish(),
            );
            job.add(format!("{STEP}/layers/{layer}/attrlist"), String::new());
        }
        job.add(format!("{STEP}/eda/data"), data);
        job.add(format!("{STEP}/netlists/cadnet/netlist"), eda::netlist(&design));
        job.add(format!("{STEP}/profile"), features::profile(model));
        job.add(format!("{STEP}/stephdr"), STEP_HEADER.to_string());
        for (symbol, text) in symbols.files() {
            job.add(format!("symbols/{symbol}/features"), text);
        }
        job.add("fonts/standard".into(), font());
        job.add("matrix/matrix".into(), matrix(&rows));
        let info = format!(
            "JOB_NAME={}\nUNITS=MM\nODB_VERSION_MAJOR=8\nODB_VERSION_MINOR=1\nODB_SOURCE=ticad\n\
             CREATION_DATE={DATE}\nSAVE_DATE={DATE}\nSAVE_APP=ticad {VERSION}\nSAVE_USER=\n",
            job.name
        );
        job.add("misc/info".into(), info);
        job
    }

    fn add(&mut self, path: String, text: String) {
        self.files.insert(path, text.into_bytes());
    }

    /// Returns the files by path below the root of the job.
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// Returns the directories of the tree in path order. A job without a user symbol still
    /// has an empty `symbols`.
    fn directories(&self) -> BTreeSet<&str> {
        let mut out: BTreeSet<&str> = self
            .files
            .keys()
            .flat_map(|p| p.match_indices('/').map(move |(i, _)| &p[..i]))
            .collect();
        out.insert("symbols");
        out
    }

    /// Returns the job as a gzipped tar archive.
    pub fn tgz(&self) -> io::Result<Vec<u8>> {
        let level = flate2::Compression::default();
        let mut out = flate2::GzBuilder::new().mtime(0).write(Vec::new(), level);
        let mut entries: BTreeMap<String, Option<&[u8]>> = BTreeMap::new();
        entries.insert(format!("{}/", self.name), None);
        for d in self.directories() {
            entries.insert(format!("{}/{d}/", self.name), None);
        }
        for (path, bytes) in &self.files {
            entries.insert(format!("{}/{path}", self.name), Some(bytes));
        }
        for (path, bytes) in entries {
            let data = bytes.unwrap_or_default();
            out.write_all(&tar_header(&path, data.len(), bytes.is_none())?)?;
            out.write_all(data)?;
            out.write_all(&[0; 512][..data.len().next_multiple_of(512) - data.len()])?;
        }
        out.write_all(&[0; 1024])?;
        out.finish()
    }

    /// Returns the job as a zip archive.
    pub fn zip(&self) -> io::Result<Vec<u8>> {
        let mut entries: BTreeMap<String, &[u8]> = BTreeMap::new();
        entries.insert(format!("{}/symbols/", self.name), &[]);
        for (path, bytes) in &self.files {
            entries.insert(format!("{}/{path}", self.name), bytes);
        }
        let entries: Vec<(String, &[u8])> = entries.into_iter().collect();
        let packed = par_items(&entries, &NoCtx, |_, (_, data), _| {
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let level = flate2::Compression::default();
            let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), level);
            deflate.write_all(data)?;
            Ok::<_, io::Error>((crc.sum(), deflate.finish()?))
        })
        .expect("no cancellation");

        let too_large = |_| io::Error::other("the job is too large for a zip archive; set `format` to tgz or dir");
        let count = u16::try_from(entries.len()).map_err(too_large)?;
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for ((path, data), packed) in entries.iter().zip(packed) {
            let (crc, packed) = packed?;
            let offset = u32::try_from(out.len()).map_err(too_large)?;
            // An empty entry is stored; the others are deflated.
            let (method, packed) = if data.is_empty() { (0u16, Vec::new()) } else { (8, packed) };
            let mut common = Vec::new();
            // Version needed, flags (UTF-8 names), method, time and date.
            for v in [20, 0x0800, method, 0, ZIP_DATE] {
                common.extend(v.to_le_bytes());
            }
            let size = u32::try_from(data.len()).map_err(too_large)?;
            let packed_size = u32::try_from(packed.len()).map_err(too_large)?;
            for v in [crc, packed_size, size] {
                common.extend(v.to_le_bytes());
            }
            common.extend(u16::try_from(path.len()).map_err(too_large)?.to_le_bytes());
            // No extra field.
            common.extend(0u16.to_le_bytes());

            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend(&common);
            out.extend(path.as_bytes());
            out.extend(&packed);

            central.extend(0x0201_4b50u32.to_le_bytes());
            central.extend(20u16.to_le_bytes());
            central.extend(&common);
            // Comment length, disk number, internal and external attributes.
            central.extend([0; 10]);
            central.extend(offset.to_le_bytes());
            central.extend(path.as_bytes());
        }
        let start = u32::try_from(out.len()).map_err(too_large)?;
        let length = u32::try_from(central.len()).map_err(too_large)?;
        out.extend(central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        for v in [0, 0, count, count] {
            out.extend(v.to_le_bytes());
        }
        out.extend(length.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        Ok(out)
    }

    /// Writes the tree as the directory `root`, through a temporary directory beside it. It
    /// replaces an older job there, and refuses any other directory that holds something.
    pub fn write_dir(&self, root: &Path) -> Result<(), String> {
        let at = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
        let old = match std::fs::read_dir(root) {
            Ok(mut entries) => {
                if entries.next().is_some() && !root.join("matrix/matrix").is_file() {
                    return Err(format!(
                        "{}: the directory is not empty and holds no ODB++ job; choose a new or empty directory",
                        root.display()
                    ));
                }
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(at(root, e)),
        };
        let temp = temporary(root)?;
        let done = self.fill(&temp).and_then(|()| {
            if old {
                std::fs::remove_dir_all(root).map_err(|e| at(root, e))?;
            }
            std::fs::rename(&temp, root).map_err(|e| at(root, e))
        });
        if done.is_err() {
            // The export has already failed, and that error is the one to report.
            let _ = std::fs::remove_dir_all(&temp);
        }
        done
    }

    fn fill(&self, root: &Path) -> Result<(), String> {
        let at = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(root).map_err(|e| at(root, e))?;
        // Path order puts a parent before its children.
        for d in self.directories() {
            let p = root.join(d);
            std::fs::create_dir_all(&p).map_err(|e| at(&p, e))?;
        }
        for (path, bytes) in &self.files {
            let p = root.join(path);
            std::fs::write(&p, bytes).map_err(|e| at(&p, e))?;
        }
        Ok(())
    }
}

/// Returns a name beside `path` for writing it.
fn temporary(path: &Path) -> Result<PathBuf, String> {
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("{}: the path names no file; give a file name", path.display()))?
        .to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    Ok(path.with_file_name(name))
}

/// Returns the ustar header of one entry, with fixed owner, mode and time.
fn tar_header(path: &str, size: usize, directory: bool) -> io::Result<[u8; 512]> {
    let mut h = [0u8; 512];
    let bytes = path.as_bytes();
    // A long path splits at a `/` into the prefix and name fields.
    let (prefix, name) = if bytes.len() <= 100 {
        (&bytes[..0], bytes)
    } else {
        let split = (0..bytes.len() - 1)
            .find(|&i| bytes[i] == b'/' && bytes.len() - i - 1 <= 100 && i <= 155)
            .ok_or_else(|| io::Error::other(format!("{path}: too long for a tar archive; set `format` to zip or dir")))?;
        (&bytes[..split], &bytes[split + 1..])
    };
    h[..name.len()].copy_from_slice(name);
    h[345..345 + prefix.len()].copy_from_slice(prefix);
    let mut octal = |at: usize, width: usize, v: usize| {
        let text = format!("{v:0w$o}\0", w = width - 1);
        h[at..at + width].copy_from_slice(text.as_bytes());
    };
    octal(100, 8, if directory { 0o755 } else { 0o644 });
    octal(108, 8, 0);
    octal(116, 8, 0);
    octal(124, 12, size);
    octal(136, 12, 0);
    h[156] = if directory { b'5' } else { b'0' };
    h[257..265].copy_from_slice(b"ustar\x0000");
    // The checksum counts its own field as spaces.
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    Ok(h)
}

const STEP_HEADER: &str = "UNITS=MM\nX_DATUM=0\nY_DATUM=0\nX_ORIGIN=0\nY_ORIGIN=0\nTOP_ACTIVE=0\n\
BOTTOM_ACTIVE=0\nRIGHT_ACTIVE=0\nLEFT_ACTIVE=0\nAFFECTING_BOM=\nAFFECTING_BOM_CHANGED=0\n";

/// Returns the matrix rows from the top of the stack down, then the drill and document layers,
/// and the name and attribute list of every dielectric layer.
fn matrix_rows(
    model: &FabModel,
    layers: &[String],
    copper: &BTreeMap<LayerId, &str>,
) -> (Vec<Row>, Vec<(String, String)>) {
    let row = |name: &str, kind| Row {
        name: name.to_string(),
        kind,
        add_type: None,
        span: None,
    };
    let named = || model.layers.iter().zip(layers);
    let technical = |wanted: LayerFunction, kind| {
        named().filter(move |(l, _)| l.function == wanted).map(move |(_, n)| row(n, kind))
    };
    use LayerFunction::{Legend, Paste, SolderMask};
    use LayerSide::{Bottom, Top};

    let mut rows = vec![row(COMPONENT_LAYERS[0], "COMPONENT")];
    rows.extend(technical(Legend(Top), "SILK_SCREEN"));
    rows.extend(technical(Paste(Top), "SOLDER_PASTE"));
    rows.extend(technical(SolderMask(Top), "SOLDER_MASK"));

    // The dielectrics go between the copper layers, in the order of the stack.
    let mut dielectrics = Vec::new();
    let mut signals = named().filter(|(l, _)| l.layer.is_copper()).map(|(_, n)| row(n, "SIGNAL"));
    for l in &model.stack.layers.layers {
        match l.kind {
            StackKind::Copper => rows.extend(signals.next()),
            StackKind::Dielectric => {
                let name = dielectric_name(dielectrics.len() + 1);
                rows.push(row(&name, "DIELECTRIC"));
                dielectrics.push((name, slab_attributes(l)));
            }
            _ => {}
        }
    }
    rows.extend(signals);

    rows.extend(technical(SolderMask(Bottom), "SOLDER_MASK"));
    rows.extend(technical(Paste(Bottom), "SOLDER_PASTE"));
    rows.extend(technical(Legend(Bottom), "SILK_SCREEN"));
    rows.push(row(COMPONENT_LAYERS[1], "COMPONENT"));
    for (span, name) in model.drills.iter().zip(&layers[model.layers.len()..]) {
        let end = |l: LayerId| copper.get(&l).map_or_else(|| entity(&l.name()), |n| n.to_string());
        rows.push(Row {
            name: name.clone(),
            kind: "DRILL",
            add_type: (span.kind == SpanKind::BackDrill).then_some("BACKDRILL"),
            span: Some((end(span.span.start), end(span.span.end))),
        });
    }
    rows.extend(
        named()
            .filter(|(l, _)| {
                matches!(
                    l.function,
                    LayerFunction::Profile
                        | LayerFunction::Assembly(_)
                        | LayerFunction::Courtyard(_)
                        | LayerFunction::Drawing
                )
            })
            .map(|(_, n)| row(n, "DOCUMENT")),
    );
    (rows, dielectrics)
}

fn matrix(rows: &[Row]) -> String {
    let mut out = String::from("STEP {\n    COL=1\n    NAME=PCB\n}\n");
    for (i, r) in rows.iter().enumerate() {
        let (start, end) = r.span.clone().unwrap_or_default();
        let add_type = r.add_type.map_or_else(String::new, |t| format!("    ADD_TYPE={t}\n"));
        let _ = write!(
            out,
            "\nLAYER {{\n    ROW={}\n    CONTEXT=BOARD\n    TYPE={}\n{add_type}    NAME={}\n    \
             POLARITY=POSITIVE\n    START_NAME={}\n    END_NAME={}\n    OLD_NAME=\n}}\n",
            i + 1,
            r.kind,
            r.name.to_ascii_uppercase(),
            start.to_ascii_uppercase(),
            end.to_ascii_uppercase(),
        );
    }
    out
}

/// Returns the attribute list of the layer `name`: the copper thickness in micrometres, or
/// the thickness and material of a solder mask.
fn layer_attributes(model: &FabModel, name: &str) -> String {
    let layer = model.stack.layers.layers.iter().find(|l| l.name == name);
    layer.map_or_else(String::new, |l| match l.kind {
        StackKind::Copper => format!("UNITS=MM\n.copper_weight={}\n", features::um(l.thickness())),
        StackKind::SolderMask => slab_attributes(l),
        _ => String::new(),
    })
}

/// Returns the attribute list of an insulating layer of the stack: its thickness in
/// millimetres and, where set, its dielectric constant, loss tangent and material.
fn slab_attributes(l: &StackLayer) -> String {
    let mut attrs = format!("UNITS=MM\n.layer_dielectric={}\n", mm(l.thickness()));
    if let Some(er) = l.slab.epsilon_r {
        let _ = writeln!(attrs, ".dielectric_constant={er}");
    }
    if let Some(tan) = l.slab.loss_tangent {
        let _ = writeln!(attrs, ".loss_tangent={tan}");
    }
    if !l.slab.material.is_empty() {
        let _ = writeln!(attrs, ".material={}", token(&l.slab.material));
    }
    attrs
}

/// Returns the standard font, drawn with the stroke font of the board texts. Its sizes are in
/// inches.
fn font() -> String {
    const SIZE: i64 = 200_000;
    let inch = |v: i64| format!("{:.6}", v as f64 / 1e6);
    let mut out = String::from("XSIZE 0.200000\nYSIZE 0.200000\nOFFSET 0.000000\n");
    for c in '!'..='~' {
        let (lines, _) =
            ticad_model::text::stroke(Point::ZERO, &c.to_string(), (SIZE, SIZE), 0, 0.0, false, "");
        let _ = writeln!(out, "CHAR {c}");
        for line in lines {
            for s in line.windows(2) {
                let _ = writeln!(
                    out,
                    "LINE {} {} {} {} P R 0.012000",
                    inch(s[0].x),
                    inch(-s[0].y),
                    inch(s[1].x),
                    inch(-s[1].y)
                );
            }
        }
        out.push_str("ECHAR\n");
    }
    out
}

/// Builds the job of `snapshot` under its name.
pub fn job(snapshot: &Snapshot, settings: &Settings) -> Result<Job, String> {
    let fab = FabOptions {
        variant: settings.get_str("variant").map(str::to_string),
        not_fitted: NotFittedMode::from_settings(settings)?.unwrap_or_default(),
        plating_allowance: 0,
    };
    let model = FabModel::from_snapshot(snapshot, &fab)?;
    Ok(Job::new(&model, &snapshot.name))
}

/// Exports to `path`: the setting `format` selects a directory, `.tgz` or `.zip`, and without
/// it the name of `path` does. A failure leaves no partial output there.
pub fn export_path(snapshot: &Snapshot, settings: &Settings, path: &Path) -> Result<(), String> {
    let format = match settings.get_str("format") {
        Some(f) if !f.is_empty() => Format::parse(f)?,
        _ => Format::of_path(path),
    };
    let job = job(snapshot, settings)?;
    let at = |e: io::Error| format!("{}: {e}", path.display());
    let bytes = match format {
        Format::Directory => return job.write_dir(path),
        Format::Tgz => job.tgz().map_err(at)?,
        Format::Zip => job.zip().map_err(at)?,
    };
    let temp = temporary(path)?;
    let done = std::fs::write(&temp, bytes).and_then(|()| std::fs::rename(&temp, path));
    if done.is_err() {
        // The export has already failed, and that error is the one to report.
        let _ = std::fs::remove_file(&temp);
    }
    done.map_err(at)
}

/// The `odb` output generator: `{name}-odb.tgz`, `{name}-odb.zip` or the directory
/// `{name}-odb`.
pub struct OdbGenerator;

impl Generator for OdbGenerator {
    fn id(&self) -> &str {
        "odb"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(Schema::new().field(
            "format",
            SettingKind::Text,
            "tgz (the default), zip or dir",
        ))
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let format = Format::parse(settings.get_str("format").unwrap_or(""))?;
        let job = job(snapshot, settings)?;
        let name = format!("{}-odb", snapshot.name);
        match format {
            Format::Directory => {
                for (path, bytes) in job.files {
                    sink.push_bytes(format!("{name}/{path}"), bytes);
                }
            }
            Format::Tgz => {
                sink.push_bytes(format!("{name}.tgz"), job.tgz().map_err(|e| e.to_string())?);
            }
            Format::Zip => {
                sink.push_bytes(format!("{name}.zip"), job.zip().map_err(|e| e.to_string())?);
            }
        }
        Ok(())
    }
}
