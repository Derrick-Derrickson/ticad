//! Pluggable neutral-format exporters (T2.572, REQ_OUT_041, ARCH_OUT_001, ARCH_API_005).
//!
//! User-installed exporters—either Python plugins registered through `@ticad.exporter(...)` or
//! external programs declared as `[[exporter]]` entries in `ticad.toml`—register as
//! [`Generator`]s. Each receives only a read-only JSON document ([`NeutralExportData`]) of
//! components (with variant-resolved fields and placement), pins (with pad and net), and nets
//! (with members), and writes its output file(s) through [`OutputSink`].
//!
//! External program exporters always execute on a dedicated `"ticad-exporter"` service thread
//! (never on a rayon pool worker or the UI thread), and Python exporters execute on a
//! `"ticad-script"` thread with no write access to the board.

use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::natural_key;
use crate::origin::{relative_point, resolve_placement_origin, OutputOrigin};
use crate::variant::{add_variant_settings, components_for_output};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_model::par::TaskCtx;
use ticad_model::{LayerId, NetId, PadKind};

/// Format version of [`NeutralExportData`].
pub const NEUTRAL_FORMAT_VERSION: u32 = 1;

/// Origin used for coordinates in [`NeutralExportData`] (top-view millimetres, Y increasing upward).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeutralOrigin {
    pub x_mm: f64,
    pub y_mm: f64,
}

/// One pin/pad of a component in [`NeutralExportData`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeutralPin {
    pub pad: String,
    pub net: String,
    pub net_code: u32,
    pub x_mm: f64,
    pub y_mm: f64,
    pub angle_deg: f64,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_function: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_type: Option<String>,
}

/// One component in [`NeutralExportData`], with variant-resolved fields and top-view placement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeutralComponent {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub side: String,
    pub layer: String,
    pub x_mm: f64,
    pub y_mm: f64,
    pub angle_deg: f64,
    pub fitted: bool,
    pub exclude_from_bom: bool,
    pub exclude_from_pos: bool,
    pub fields: BTreeMap<String, String>,
    pub pins: Vec<NeutralPin>,
}

/// One pad member of a [`NeutralNet`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeutralNetMember {
    pub reference: String,
    pub pad: String,
}

/// One electrical net in [`NeutralExportData`] with its connected component-pad members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeutralNet {
    pub name: String,
    pub code: u32,
    pub members: Vec<NeutralNetMember>,
}

/// Documented neutral JSON payload passed to user-installed exporters.
///
/// Coordinates are top-view millimetres relative to `origin` with Y increasing upward.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeutralExportData {
    pub format_version: u32,
    pub board_name: String,
    pub origin: NeutralOrigin,
    pub components: Vec<NeutralComponent>,
    pub nets: Vec<NeutralNet>,
}

fn pad_kind_str(kind: PadKind) -> &'static str {
    match kind {
        PadKind::Smd => "smd",
        PadKind::ThruHole => "thru_hole",
        PadKind::NpThruHole => "np_thru_hole",
        PadKind::Connect => "connect",
        PadKind::Aperture => "aperture",
    }
}

fn side_str(layer: LayerId) -> String {
    if layer == LayerId::F_CU {
        "top".to_owned()
    } else if layer == LayerId::B_CU {
        "bottom".to_owned()
    } else {
        layer.name().to_owned()
    }
}

fn nm_to_mm(nm: i64) -> f64 {
    nm as f64 / 1_000_000.0
}

/// Build [`NeutralExportData`] from an immutable [`Snapshot`] and [`Settings`].
///
/// Uses [`components_for_output`] so variant fitted states and field overrides are applied
/// consistently, and sorts components, pins, and nets deterministically.
pub fn build_neutral_data(
    snapshot: &Snapshot,
    settings: &Settings,
) -> Result<NeutralExportData, String> {
    let board = &snapshot.board;
    let origin_kind = OutputOrigin::from_settings(settings)?;
    let origin_pt = resolve_placement_origin(board, origin_kind);

    let mut resolved = components_for_output(snapshot, settings)?;
    resolved.sort_by(|a, b| {
        natural_key(&a.footprint.reference)
            .cmp(&natural_key(&b.footprint.reference))
            .then_with(|| a.footprint.uuid.cmp(&b.footprint.uuid))
    });

    type NaturalKey = Vec<(String, u64)>;
    type NetMemberKey = (NaturalKey, String, NaturalKey, String);
    let mut net_members: BTreeMap<u32, (String, BTreeSet<NetMemberKey>)> = BTreeMap::new();
    for (idx, name) in board.nets.iter().enumerate() {
        let code = idx as u32;
        if NetId(code) != NetId::NONE {
            net_members
                .entry(code)
                .or_insert_with(|| (name.clone(), BTreeSet::new()));
        }
    }

    let mut components = Vec::with_capacity(resolved.len());
    for comp in resolved {
        let fp = &comp.footprint;
        let rel = relative_point(fp.pos, origin_pt);

        let mut pads: Vec<_> = fp.pads.iter().collect();
        pads.sort_by(|a, b| {
            natural_key(&a.number)
                .cmp(&natural_key(&b.number))
                .then_with(|| a.uuid.cmp(&b.uuid))
        });

        let mut pins = Vec::with_capacity(pads.len());
        for pad in pads {
            let prel = relative_point(pad.pos, origin_pt);
            let net_name = if pad.net == NetId::NONE {
                String::new()
            } else {
                board.net_name(pad.net).to_owned()
            };
            if pad.net != NetId::NONE {
                net_members
                    .entry(pad.net.0)
                    .or_insert_with(|| (net_name.clone(), BTreeSet::new()))
                    .1
                    .insert((
                        natural_key(&fp.reference),
                        fp.reference.clone(),
                        natural_key(&pad.number),
                        pad.number.clone(),
                    ));
            }
            pins.push(NeutralPin {
                pad: pad.number.clone(),
                net: net_name,
                net_code: pad.net.0,
                x_mm: nm_to_mm(prel.x),
                y_mm: nm_to_mm(-prel.y),
                angle_deg: pad.angle,
                kind: pad_kind_str(pad.kind).to_owned(),
                pin_function: pad.pin_function.clone(),
                pin_type: pad.pin_type.clone(),
            });
        }

        components.push(NeutralComponent {
            reference: fp.reference.clone(),
            value: fp.value.clone(),
            footprint: fp.lib_id.clone(),
            side: side_str(fp.layer),
            layer: fp.layer.name().to_owned(),
            x_mm: nm_to_mm(rel.x),
            y_mm: nm_to_mm(-rel.y),
            angle_deg: fp.angle,
            fitted: comp.fitted,
            exclude_from_bom: comp.exclude_from_bom,
            exclude_from_pos: comp.exclude_from_pos_files,
            fields: comp.fields,
            pins,
        });
    }

    let nets = net_members
        .into_iter()
        .map(|(code, (name, members))| NeutralNet {
            name,
            code,
            members: members
                .into_iter()
                .map(|(_, reference, _, pad)| NeutralNetMember { reference, pad })
                .collect(),
        })
        .collect();

    Ok(NeutralExportData {
        format_version: NEUTRAL_FORMAT_VERSION,
        board_name: snapshot.name.clone(),
        origin: NeutralOrigin {
            x_mm: nm_to_mm(origin_pt.x),
            y_mm: nm_to_mm(-origin_pt.y),
        },
        components,
        nets,
    })
}

/// Kind of a user-installed exporter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExporterKind {
    External,
    Python,
}

impl ExporterKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::External => "external",
            Self::Python => "python",
        }
    }
}

/// Summary metadata for a user-installed exporter (returned by `fab.exporters`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExporterInfo {
    pub id: String,
    pub kind: ExporterKind,
    pub title: String,
    pub description: String,
    pub extension: String,
}

/// Declaration of an external program exporter in `ticad.toml` (`[[exporter]]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalExporterSpec {
    pub id: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub extension: String,
    pub title: String,
    pub description: String,
}

#[derive(Deserialize)]
struct ExporterDoc {
    #[serde(default)]
    exporter: Vec<RawExporterSpec>,
}

#[derive(Deserialize)]
struct RawExporterSpec {
    id: Option<String>,
    program: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    extension: Option<String>,
    title: Option<String>,
    description: Option<String>,
}

/// Parse `[[exporter]]` declarations from `ticad.toml` source.
pub fn parse_exporters(
    path: Option<&Path>,
    src: &str,
) -> Result<Vec<ExternalExporterSpec>, String> {
    let doc: ExporterDoc = toml::from_str(src).map_err(|e| match path {
        Some(p) => format!("{}: {e}", p.display()),
        None => e.to_string(),
    })?;
    let base_dir = path.and_then(Path::parent);
    let mut specs = Vec::with_capacity(doc.exporter.len());
    for (idx, raw) in doc.exporter.into_iter().enumerate() {
        let id = raw
            .id
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("[[exporter]] #{} is missing `id`", idx + 1))?;
        let prog_str = raw
            .program
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("exporter `{id}` is missing `program`"))?;
        let prog_path = PathBuf::from(&prog_str);
        let program = if prog_path.is_relative()
            && (prog_str.contains('/') || prog_str.contains('\\'))
        {
            match base_dir {
                Some(dir) => dir.join(prog_path),
                None => prog_path,
            }
        } else {
            prog_path
        };
        let extension = raw
            .extension
            .map(|s| s.trim().trim_start_matches('.').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "txt".to_owned());
        let title = raw
            .title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.clone());
        let description = raw.description.unwrap_or_default();
        specs.push(ExternalExporterSpec {
            id,
            program,
            args: raw.args,
            extension,
            title,
            description,
        });
    }
    Ok(specs)
}

/// Load `[[exporter]]` declarations from a `ticad.toml` file.
pub fn load_exporters(path: &Path) -> Result<Vec<ExternalExporterSpec>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_exporters(Some(path), &src)
}

fn exporter_schema() -> Schema {
    add_variant_settings(
        Schema::new()
            .field("name", SettingKind::Text, "Output file name")
            .field(
                "origin",
                SettingKind::Text,
                "Coordinate origin (absolute, user, aux, placement, or drill)",
            ),
    )
}

fn default_output_filename(snapshot: &Snapshot, settings: &Settings, extension: &str) -> String {
    settings
        .get_str("name")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}.{extension}", snapshot.name))
}

/// Default maximum wall-clock time allowed for an external exporter process.
const DEFAULT_EXPORTER_TIMEOUT: Duration = Duration::from_secs(60);

/// [`Generator`] backed by an external program declared in `ticad.toml`.
///
/// Runs the child process on a dedicated `"ticad-exporter"` service thread, never on a pool
/// worker or the UI thread.
pub struct ExternalExporterGenerator {
    spec: ExternalExporterSpec,
    timeout: Duration,
}

impl ExternalExporterGenerator {
    pub fn new(spec: ExternalExporterSpec) -> Self {
        Self {
            spec,
            timeout: DEFAULT_EXPORTER_TIMEOUT,
        }
    }

    /// Override the maximum wall-clock time before a hung exporter is killed.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn info(&self) -> ExporterInfo {
        ExporterInfo {
            id: self.spec.id.clone(),
            kind: ExporterKind::External,
            title: self.spec.title.clone(),
            description: self.spec.description.clone(),
            extension: self.spec.extension.clone(),
        }
    }
}

impl Generator for ExternalExporterGenerator {
    fn id(&self) -> &str {
        &self.spec.id
    }

    fn settings(&self) -> Schema {
        exporter_schema()
    }

    fn runs_off_pool(&self) -> bool {
        true
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        self.generate_ctx(snapshot, settings, sink, &ticad_model::par::NoCtx)
    }

    fn generate_ctx(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
        ctx: &dyn TaskCtx,
    ) -> Result<(), String> {
        if ctx.cancelled() {
            return Err(format!("exporter `{}` was cancelled", self.spec.id));
        }
        let data = build_neutral_data(snapshot, settings)?;
        let json_bytes = serde_json::to_vec(&data)
            .map_err(|e| format!("cannot write the board data for the exporter: {e}"))?;
        let filename = default_output_filename(snapshot, settings, &self.spec.extension);

        let id = self.spec.id.clone();
        let program = self.spec.program.clone();
        let args = self.spec.args.clone();
        let timeout = self.timeout;
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::sync_channel(1);

        // Execute on a dedicated service thread so external processes never block a pool worker
        // or the UI thread.
        let handle = std::thread::Builder::new()
            .name("ticad-exporter".into())
            .spawn(move || {
                let res = run_external_program(
                    &id,
                    &program,
                    &args,
                    json_bytes,
                    timeout,
                    &thread_cancel,
                );
                let _ = tx.send(res);
            })
            .map_err(|e| format!("cannot start the exporter: {e}"))?;

        let start = Instant::now();
        let backstop = timeout.saturating_add(Duration::from_secs(2));
        let stdout = loop {
            if ctx.cancelled() {
                cancel.store(true, Ordering::SeqCst);
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(res) => {
                    let _ = handle.join();
                    break res?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if start.elapsed() >= backstop {
                        cancel.store(true, Ordering::SeqCst);
                        return Err(format!("exporter `{}` timed out", self.spec.id));
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = handle.join();
                    return Err(format!("exporter `{}` stopped with an internal fault", self.spec.id));
                }
            }
        };
        sink.push_bytes(filename, stdout);
        Ok(())
    }
}

fn run_external_program(
    id: &str,
    program: &Path,
    args: &[String],
    stdin_bytes: Vec<u8>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to start exporter `{id}` ({}): {e}", program.display()))?;

    // Write stdin and drain stdout/stderr on helper threads so a child that ignores stdin or
    // writes large output never deadlocks on full OS pipes while we poll try_wait.
    let stdin_handle = child.stdin.take().map(|mut stdin| {
        std::thread::Builder::new()
            .name("ticad-exporter-stdin".into())
            .spawn(move || {
                let _ = stdin.write_all(&stdin_bytes);
            })
            .ok()
    });
    let stdout_handle = child.stdout.take().and_then(|mut stdout| {
        std::thread::Builder::new()
            .name("ticad-exporter-stdout".into())
            .spawn(move || {
                let mut buf = Vec::new();
                let _ = stdout.read_to_end(&mut buf);
                buf
            })
            .ok()
    });
    let stderr_handle = child.stderr.take().and_then(|mut stderr| {
        std::thread::Builder::new()
            .name("ticad-exporter-stderr".into())
            .spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                buf
            })
            .ok()
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("exporter `{id}` was cancelled"));
                }
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "exporter `{id}` timed out after {} ms",
                        timeout.as_millis()
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("failed waiting for exporter `{id}`: {e}"));
            }
        }
    };

    if let Some(Some(h)) = stdin_handle {
        let _ = h.join();
    }
    let stdout = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !status.success() {
        let stderr_str = String::from_utf8_lossy(&stderr);
        let detail = stderr_str.trim();
        return Err(if detail.is_empty() {
            format!("exporter `{id}` exited with {status}")
        } else {
            format!("exporter `{id}` exited with {status}: {detail}")
        });
    }
    Ok(stdout)
}

/// Callback that executes a Python exporter on a script thread with read-only JSON data.
///
/// Arguments: `(exporter_id, neutral_json, default_filename)`.
/// Returns `Vec<(filename, bytes)>`.
pub type PythonExporterRunner =
    Arc<dyn Fn(&str, &str, &str) -> Result<Vec<(String, Vec<u8>)>, String> + Send + Sync>;

/// Cancellation-aware callback for executing a Python exporter on a script thread.
///
/// Arguments: `(exporter_id, neutral_json, default_filename, should_cancel)`.
pub type PythonExporterCancelRunner = Arc<
    dyn Fn(&str, &str, &str, &dyn Fn() -> bool) -> Result<Vec<(String, Vec<u8>)>, String>
        + Send
        + Sync,
>;

/// [`Generator`] backed by a Python plugin exporter (`@ticad.exporter(...)`).
pub struct PythonExporterGenerator {
    id: String,
    title: String,
    description: String,
    extension: String,
    runner: PythonExporterCancelRunner,
}

impl PythonExporterGenerator {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        extension: impl Into<String>,
        runner: PythonExporterRunner,
    ) -> Self {
        Self::new_with_cancel(
            id,
            title,
            description,
            extension,
            Arc::new(move |id, json_data, default_filename, _cancel| {
                runner(id, json_data, default_filename)
            }),
        )
    }

    pub fn new_with_cancel(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        extension: impl Into<String>,
        runner: PythonExporterCancelRunner,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            extension: extension.into(),
            runner,
        }
    }

    pub fn info(&self) -> ExporterInfo {
        ExporterInfo {
            id: self.id.clone(),
            kind: ExporterKind::Python,
            title: self.title.clone(),
            description: self.description.clone(),
            extension: self.extension.clone(),
        }
    }
}

impl Generator for PythonExporterGenerator {
    fn id(&self) -> &str {
        &self.id
    }

    fn settings(&self) -> Schema {
        exporter_schema()
    }

    fn runs_off_pool(&self) -> bool {
        true
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        self.generate_ctx(snapshot, settings, sink, &ticad_model::par::NoCtx)
    }

    fn generate_ctx(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
        ctx: &dyn TaskCtx,
    ) -> Result<(), String> {
        if ctx.cancelled() {
            return Err(format!("exporter `{}` was cancelled", self.id));
        }
        let data = build_neutral_data(snapshot, settings)?;
        let json_str = serde_json::to_string(&data)
            .map_err(|e| format!("cannot write the board data for the exporter: {e}"))?;
        let default_name = default_output_filename(snapshot, settings, &self.extension);
        let files = (self.runner)(&self.id, &json_str, &default_name, &|| ctx.cancelled())?;
        for (name, bytes) in files {
            sink.push_bytes(name, bytes);
        }
        Ok(())
    }
}

/// Load `[[exporter]]` declarations from `path` and register each in `registry`.
pub fn register_toml_exporters(
    path: &Path,
    registry: &mut crate::framework::Registry,
) -> Result<Vec<ExporterInfo>, String> {
    let specs = load_exporters(path)?;
    let mut infos = Vec::with_capacity(specs.len());
    for spec in specs {
        let generator = ExternalExporterGenerator::new(spec);
        let info = generator.info();
        registry.register(generator)?;
        infos.push(info);
    }
    Ok(infos)
}
