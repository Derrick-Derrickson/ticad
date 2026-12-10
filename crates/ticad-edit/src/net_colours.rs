//! Net and net class colour and pattern assignments (REQ_RTE_159, REQ_UI_100, REQ_UI_101).
//!
//! Each assignment targets a net or net class with a colour, a display mode (`ratsnest`, `all`,
//! or `off`), and a pattern (`solid`, `dashed`, `dotted`, `hatched`, `cross_hatched`).
//! Assignments are design settings stored deterministically in the project's `ticad.toml`
//! (`ARCH_IO_002`) and expose [`NetColours::apply_to_net_table`], [`NetColours::to_net_table`],
//! and [`NetColours::ratsnest_style`] for [`ticad_render::NetTable`] (`ARCH_REND_003`) and
//! the ratsnest overlay; wiring those helpers into `ticad-ui` (`canvas.rs` / `RatsnestProvider`)
//! belongs to the UI integration / ratsnest overlay tasks (e.g. T2.131+).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::{Board, NetId};
use ticad_project::Project;
use ticad_render::NetTable;

use crate::appearance::Color;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};

const PROJECT_TABLE: &str = "net_colours";
const NETS_KEY: &str = "nets";
const CLASSES_KEY: &str = "classes";

/// Display scope for a net or net class colour assignment (REQ_UI_100).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum NetColourMode {
    /// Apply the colour only to ratsnest lines.
    RatsnestOnly,
    /// Apply the colour to ratsnest lines and copper (tracks, pad copper, zones).
    #[default]
    RatsnestAndCopper,
    /// Assignment is disabled; layer colour and default ratsnest colour remain unchanged.
    Off,
}

impl NetColourMode {
    /// Parse `"ratsnest"`, `"all"` (or `"copper"` / `"ratsnest_and_copper"`), or `"off"`.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "ratsnest" | "ratsnest_only" => Ok(Self::RatsnestOnly),
            "all" | "copper" | "ratsnest_and_copper" | "both" => Ok(Self::RatsnestAndCopper),
            "off" | "none" | "disabled" => Ok(Self::Off),
            other => Err(format!(
                "unknown net colour mode '{other}' (expected ratsnest, all, or off)"
            )),
        }
    }

    /// Canonical lowercase name for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RatsnestOnly => "ratsnest",
            Self::RatsnestAndCopper => "all",
            Self::Off => "off",
        }
    }
}

/// Line/fill pattern associated with a net or net class colour assignment (REQ_UI_101).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum NetPattern {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Hatched,
    CrossHatched,
}

impl NetPattern {
    /// Parse a pattern name (`solid`, `dashed`, `dotted`, `hatched`, `cross_hatched`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "solid" => Ok(Self::Solid),
            "dashed" => Ok(Self::Dashed),
            "dotted" => Ok(Self::Dotted),
            "hatched" => Ok(Self::Hatched),
            "cross_hatched" | "crosshatched" => Ok(Self::CrossHatched),
            other => Err(format!(
                "unknown net pattern '{other}' (expected solid, dashed, dotted, hatched, or cross_hatched)"
            )),
        }
    }

    /// Canonical lowercase name for this pattern.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Dashed => "dashed",
            Self::Dotted => "dotted",
            Self::Hatched => "hatched",
            Self::CrossHatched => "cross_hatched",
        }
    }
}

/// Colour, mode, and pattern assigned to a single net or net class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetColourAssignment {
    pub color: Color,
    #[serde(default)]
    pub mode: NetColourMode,
    #[serde(default)]
    pub pattern: NetPattern,
}

impl NetColourAssignment {
    /// Construct an assignment with explicit colour, mode, and pattern.
    pub const fn new(color: Color, mode: NetColourMode, pattern: NetPattern) -> Self {
        Self {
            color,
            mode,
            pattern,
        }
    }

    /// Construct an assignment with `RatsnestAndCopper` mode and `Solid` pattern.
    pub const fn with_color(color: Color) -> Self {
        Self {
            color,
            mode: NetColourMode::RatsnestAndCopper,
            pattern: NetPattern::Solid,
        }
    }
}

/// Design-level net and net class colour assignments.
///
/// Net assignments override net class assignments. All maps are `BTreeMap`s so iteration and
/// project persistence are deterministic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetColours {
    nets: BTreeMap<String, NetColourAssignment>,
    classes: BTreeMap<String, NetColourAssignment>,
    revision: u64,
}

impl NetColours {
    /// Empty net colour table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic revision counter incremented whenever an assignment changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn bump_if(&mut self, changed: bool) -> bool {
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        changed
    }

    /// Whether no net or net class assignments are stored.
    pub fn is_empty(&self) -> bool {
        self.nets.is_empty() && self.classes.is_empty()
    }

    /// Read-only view of net assignments in deterministic key order.
    pub fn nets(&self) -> &BTreeMap<String, NetColourAssignment> {
        &self.nets
    }

    /// Read-only view of net class assignments in deterministic key order.
    pub fn classes(&self) -> &BTreeMap<String, NetColourAssignment> {
        &self.classes
    }

    /// Assignment for a named net, if present.
    pub fn net(&self, net_name: &str) -> Option<NetColourAssignment> {
        self.nets.get(net_name).copied()
    }

    /// Assignment for a named net class, if present.
    pub fn class(&self, class_name: &str) -> Option<NetColourAssignment> {
        self.classes.get(class_name).copied()
    }

    /// Set or replace the assignment for `net_name`. Returns `true` if changed.
    pub fn set_net(
        &mut self,
        net_name: impl Into<String>,
        assignment: NetColourAssignment,
    ) -> bool {
        let key = net_name.into();
        let changed = self.nets.get(&key).copied() != Some(assignment);
        if changed {
            self.nets.insert(key, assignment);
        }
        self.bump_if(changed)
    }

    /// Set or replace the assignment for `class_name`. Returns `true` if changed.
    pub fn set_class(
        &mut self,
        class_name: impl Into<String>,
        assignment: NetColourAssignment,
    ) -> bool {
        let key = class_name.into();
        let changed = self.classes.get(&key).copied() != Some(assignment);
        if changed {
            self.classes.insert(key, assignment);
        }
        self.bump_if(changed)
    }

    /// Remove the assignment for `net_name`. Returns `true` if one existed.
    pub fn remove_net(&mut self, net_name: &str) -> bool {
        let changed = self.nets.remove(net_name).is_some();
        self.bump_if(changed)
    }

    /// Remove the assignment for `class_name`. Returns `true` if one existed.
    pub fn remove_class(&mut self, class_name: &str) -> bool {
        let changed = self.classes.remove(class_name).is_some();
        self.bump_if(changed)
    }

    /// Remove all net and net class assignments.
    pub fn clear(&mut self) {
        let changed = !self.is_empty();
        self.nets.clear();
        self.classes.clear();
        self.bump_if(changed);
    }

    /// Resolve the effective assignment for `net` on `board`.
    ///
    /// An explicit net assignment takes precedence over net class assignments; otherwise the
    /// highest-priority net class of `net` with an assignment is returned.
    pub fn resolve_net(&self, board: &Board, net: NetId) -> Option<NetColourAssignment> {
        if net.is_none() {
            return None;
        }
        let net_name = board.net_name(net);
        if let Some(a) = self.nets.get(net_name) {
            return Some(*a);
        }
        let netclasses = board.rules.netclasses();
        for idx in ticad_model::netclass::classes_of_net(board, net) {
            if let Some(cls) = netclasses.get(idx)
                && let Some(a) = self.classes.get(&cls.name)
            {
                return Some(*a);
            }
        }
        None
    }

    /// Effective copper colour (tracks, pad copper, zones) for `net`, or `None` when the mode is
    /// `RatsnestOnly` or `Off` (leaving the layer colour unchanged).
    pub fn copper_color(&self, board: &Board, net: NetId) -> Option<Color> {
        match self.resolve_net(board, net) {
            Some(a) if a.mode == NetColourMode::RatsnestAndCopper => Some(a.color),
            _ => None,
        }
    }

    /// Effective ratsnest colour for `net`, or `None` when the mode is `Off`.
    pub fn ratsnest_color(&self, board: &Board, net: NetId) -> Option<Color> {
        match self.resolve_net(board, net) {
            Some(a) if matches!(a.mode, NetColourMode::RatsnestOnly | NetColourMode::RatsnestAndCopper) => {
                Some(a.color)
            }
            _ => None,
        }
    }

    /// Effective ratsnest `(colour, pattern)` for `net`, or `None` when the mode is `Off`.
    pub fn ratsnest_style(&self, board: &Board, net: NetId) -> Option<(Color, NetPattern)> {
        match self.resolve_net(board, net) {
            Some(a) if matches!(a.mode, NetColourMode::RatsnestOnly | NetColourMode::RatsnestAndCopper) => {
                Some((a.color, a.pattern))
            }
            _ => None,
        }
    }

    /// Populate `table` with per-net copper colour overrides for all nets on `board`.
    ///
    /// Nets with mode `RatsnestOnly`, `Off`, or no assignment have their colour override cleared
    /// so their layer colour remains unchanged.
    pub fn apply_to_net_table(&self, board: &Board, table: &mut NetTable) {
        for idx in 1..board.nets.len() {
            let net_id = NetId(idx as u32);
            let rgb = self.copper_color(board, net_id).map(|c| {
                let [r, g, b, _] = c.to_f32_rgba();
                [r, g, b]
            });
            table.set_color(net_id.0, rgb);
        }
    }

    /// Build a fresh [`NetTable`] populated with this configuration's copper colour overrides.
    pub fn to_net_table(&self, board: &Board) -> NetTable {
        let mut table = NetTable::new();
        self.apply_to_net_table(board, &mut table);
        table
    }

    /// Load net and net class colour assignments from the project's `ticad.toml` (`ARCH_IO_002`).
    pub fn load_from_project(board_path: &Path) -> Result<Self, String> {
        let proj = Project::open_lenient(board_path).map_err(|e| e.to_string())?;
        let mut out = Self::new();
        let Some(root) = proj.config().get(PROJECT_TABLE).and_then(|v| v.as_table()) else {
            return Ok(out);
        };
        if let Some(nets) = root.get(NETS_KEY).and_then(|v| v.as_table()) {
            for (name, val) in nets {
                if let Some(a) = parse_toml_assignment(val) {
                    out.nets.insert(name.clone(), a);
                }
            }
        }
        if let Some(classes) = root.get(CLASSES_KEY).and_then(|v| v.as_table()) {
            for (name, val) in classes {
                if let Some(a) = parse_toml_assignment(val) {
                    out.classes.insert(name.clone(), a);
                }
            }
        }
        Ok(out)
    }

    /// Save net and net class colour assignments deterministically to the project's `ticad.toml`.
    pub fn save_to_project(&self, board_path: &Path) -> Result<(), String> {
        let mut proj = Project::open_lenient(board_path).map_err(|e| e.to_string())?;
        if self.is_empty() && !proj.config().contains_key(PROJECT_TABLE) {
            return Ok(());
        }
        let cfg = proj.config_mut();
        if self.is_empty() {
            cfg.remove(PROJECT_TABLE);
        } else {
            let mut root = toml::Table::new();
            if !self.nets.is_empty() {
                let mut nets_tbl = toml::Table::new();
                for (name, a) in &self.nets {
                    nets_tbl.insert(name.clone(), toml::Value::Table(assignment_to_toml(*a)));
                }
                root.insert(NETS_KEY.to_owned(), toml::Value::Table(nets_tbl));
            }
            if !self.classes.is_empty() {
                let mut classes_tbl = toml::Table::new();
                for (name, a) in &self.classes {
                    classes_tbl.insert(name.clone(), toml::Value::Table(assignment_to_toml(*a)));
                }
                root.insert(CLASSES_KEY.to_owned(), toml::Value::Table(classes_tbl));
            }
            cfg.insert(PROJECT_TABLE.to_owned(), toml::Value::Table(root));
        }
        proj.write().map_err(|e| e.to_string())
    }
}

fn assignment_to_toml(a: NetColourAssignment) -> toml::Table {
    let mut t = toml::Table::new();
    t.insert("colour".to_owned(), toml::Value::String(a.color.to_hex()));
    t.insert(
        "mode".to_owned(),
        toml::Value::String(a.mode.as_str().to_owned()),
    );
    t.insert(
        "pattern".to_owned(),
        toml::Value::String(a.pattern.as_str().to_owned()),
    );
    t
}

fn parse_toml_assignment(val: &toml::Value) -> Option<NetColourAssignment> {
    let t = val.as_table()?;
    let colour_str = t.get("colour")?.as_str()?;
    let color = Color::from_hex(colour_str).ok()?;
    let mode = t
        .get("mode")
        .and_then(|v| v.as_str())
        .and_then(|s| NetColourMode::parse(s).ok())
        .unwrap_or_default();
    let pattern = t
        .get("pattern")
        .and_then(|v| v.as_str())
        .and_then(|s| NetPattern::parse(s).ok())
        .unwrap_or_default();
    Some(NetColourAssignment::new(color, mode, pattern))
}

/// Thread-safe handle to the design's [`NetColours`].
#[derive(Clone, Debug, Default)]
pub struct NetColoursHandle(Arc<RwLock<NetColours>>);

impl NetColoursHandle {
    /// Snapshot of the current net colour assignments.
    pub fn get(&self) -> NetColours {
        self.0.read().expect("net colours lock").clone()
    }

    /// Monotonic revision counter.
    pub fn revision(&self) -> u64 {
        self.0.read().expect("net colours lock").revision()
    }

    /// Replace the stored assignments.
    pub fn replace(&self, next: NetColours) {
        let mut guard = self.0.write().expect("net colours lock");
        let rev = guard.revision();
        *guard = next;
        guard.revision = rev.saturating_add(1);
    }

    /// Mutate the stored assignments in place.
    pub fn update<R>(&self, f: impl FnOnce(&mut NetColours) -> R) -> R {
        let mut guard = self.0.write().expect("net colours lock");
        f(&mut guard)
    }

    /// Load from the project file at `board_path` into this handle.
    pub fn load_from_project(&self, board_path: &Path) -> Result<(), String> {
        let loaded = NetColours::load_from_project(board_path)?;
        self.replace(loaded);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetKind {
    Net,
    Class,
}

fn resolve_target<'a>(
    board: Option<&Board>,
    raw: &'a str,
) -> Result<(TargetKind, &'a str), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("target net or net class cannot be empty".into());
    }
    if let Some(name) = trimmed.strip_prefix("net:") {
        let name = name.trim();
        if name.is_empty() {
            return Err("net name after 'net:' cannot be empty".into());
        }
        return Ok((TargetKind::Net, name));
    }
    if let Some(name) = trimmed.strip_prefix("class:") {
        let name = name.trim();
        if name.is_empty() {
            return Err("net class name after 'class:' cannot be empty".into());
        }
        return Ok((TargetKind::Class, name));
    }
    if let Some(b) = board {
        if b.net(trimmed).is_some() {
            return Ok((TargetKind::Net, trimmed));
        }
        if b.rules.netclasses().iter().any(|c| c.name == trimmed) {
            return Ok((TargetKind::Class, trimmed));
        }
        return Err(format!("unknown net or net class '{trimmed}'"));
    }
    Ok((TargetKind::Net, trimmed))
}

/// Register the `net.colour` command on `r`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let handle = r.net_colours();

    let mut cmd = CommandSpec::new("net.colour", "Assign net or net class colour");
    cmd.description =
        "Assign a display colour, mode (ratsnest, all, or off), and optional pattern to a net or net class."
            .into();
    cmd.keywords = vec![
        "net".into(),
        "class".into(),
        "colour".into(),
        "color".into(),
        "ratsnest".into(),
        "copper".into(),
    ];
    cmd.menu = Some("View/Appearance".into());
    // UIG-027: command example string, not a UI colour literal.
    cmd.example = Some(r##"net.colour GND "#00CC66" all"##.into());
    // Deliberately read-only: like `query.save`/`query.delete`, this mutates project-file
    // settings in `ticad.toml` rather than the `.kicad_pcb` `Board` model tracked by undo.
    cmd.read_only = true;
    cmd.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("Net name (or 'net:NAME') or net class name (or 'class:NAME')."),
        ParamSpec::required("colour", ParamType::Text)
            .doc("Hex colour (#RRGGBB or #RRGGBBAA), or 'clear' to remove."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("all".into()))
            .doc("Display mode: ratsnest (ratsnest only), all (ratsnest and copper), or off."),
        ParamSpec::optional("pattern", ParamType::Text, Value::Text("solid".into()))
            .doc("Pattern: solid, dashed, dotted, hatched, or cross_hatched."),
    ];

    r.register(
        cmd,
        Box::new(move |e: &mut Engine, p| {
            let raw_target = p.str("target").unwrap_or_default();
            let raw_colour = p.str("colour").unwrap_or_default().trim();
            let raw_mode = p.str("mode").unwrap_or("all");
            let raw_pattern = p.str("pattern").unwrap_or("solid");

            let (kind, name) = match resolve_target(e.board().ok(), raw_target) {
                Ok(t) => t,
                Err(err) => return Reply::error(format!("net.colour: {err}")),
            };

            let board_path = e.board_path();
            let colour_lower = raw_colour.to_ascii_lowercase();
            let reply_text = if matches!(colour_lower.as_str(), "clear" | "none" | "reset") {
                if let Some(ref bp) = board_path
                    && let Err(err) = handle.load_from_project(bp)
                {
                    return Reply::error(format!("net.colour: failed to load project file: {err}"));
                }
                handle.update(|nc| match kind {
                    TargetKind::Net => {
                        nc.remove_net(name);
                    }
                    TargetKind::Class => {
                        nc.remove_class(name);
                    }
                });
                format!("cleared {name}")
            } else {
                let color = match Color::from_hex(raw_colour) {
                    Ok(c) => c,
                    Err(err) => return Reply::error(format!("net.colour: {err}")),
                };
                let mode = match NetColourMode::parse(raw_mode) {
                    Ok(m) => m,
                    Err(err) => return Reply::error(format!("net.colour: {err}")),
                };
                let pattern = match NetPattern::parse(raw_pattern) {
                    Ok(pt) => pt,
                    Err(err) => return Reply::error(format!("net.colour: {err}")),
                };
                let assignment = NetColourAssignment::new(color, mode, pattern);
                if let Some(ref bp) = board_path
                    && let Err(err) = handle.load_from_project(bp)
                {
                    return Reply::error(format!("net.colour: failed to load project file: {err}"));
                }
                handle.update(|nc| match kind {
                    TargetKind::Net => {
                        nc.set_net(name, assignment);
                    }
                    TargetKind::Class => {
                        nc.set_class(name, assignment);
                    }
                });
                format!(
                    "{name} {} {} {}",
                    color.to_hex(),
                    mode.as_str(),
                    pattern.as_str()
                )
            };

            if let Some(ref bp) = board_path
                && let Err(err) = handle.get().save_to_project(bp)
            {
                return Reply::error(format!("net.colour: failed to save project file: {err}"));
            }

            Reply::text(reply_text)
        }),
    )
}
