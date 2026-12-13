//! Net and item highlight state and `highlight.*` commands (REQ_UI_127, REQ_UI_128,
//! REQ_UI_129, REQ_RTE_161, ARCH_UI_009, UIG-047).
//!
//! Highlight is view state stored in `EditorState`: it never mutates the board or creates an undo
//! commit, and feeds `ticad_render::NetTable` so highlighted nets render at full intensity while
//! all other objects dim to the configured intensity (default 30 %).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use ticad_engine::{Engine, Reply};
use ticad_model::Board;
use ticad_render::NetTable;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};

/// Default dim intensity for non-highlighted objects (`0.30` = 30 %, UIG-047).
pub const DEFAULT_HIGHLIGHT_DIM_INTENSITY: f32 = ticad_render::nets::DEFAULT_DIM_INTENSITY;

/// Active highlight mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HighlightMode {
    /// No net or item highlight is active.
    #[default]
    Off,
    /// Highlight the chosen nets or items at full intensity and dim all others (UIG-047).
    DimOthers,
}

/// View-state net and item highlight (ARCH_UI_009).
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    mode: HighlightMode,
    nets: BTreeSet<String>,
    items: BTreeSet<String>,
    last_nets: BTreeSet<String>,
    last_items: BTreeSet<String>,
    dim_intensity: f32,
}

impl Default for Highlight {
    fn default() -> Self {
        Self::new()
    }
}

impl Highlight {
    /// Create an inactive highlight with the default 30 % dim intensity.
    pub fn new() -> Self {
        Self {
            mode: HighlightMode::Off,
            nets: BTreeSet::new(),
            items: BTreeSet::new(),
            last_nets: BTreeSet::new(),
            last_items: BTreeSet::new(),
            dim_intensity: DEFAULT_HIGHLIGHT_DIM_INTENSITY,
        }
    }

    /// Current highlight mode.
    pub fn mode(&self) -> HighlightMode {
        self.mode
    }

    /// Whether a net or item highlight is currently active.
    pub fn is_active(&self) -> bool {
        self.mode != HighlightMode::Off && (!self.nets.is_empty() || !self.items.is_empty())
    }

    /// Currently highlighted net names.
    pub fn nets(&self) -> &BTreeSet<String> {
        &self.nets
    }

    /// Currently highlighted item UUIDs.
    pub fn items(&self) -> &BTreeSet<String> {
        &self.items
    }

    /// Previous net names (preserved across `set_nets`, `clear`, and swapped by `toggle`).
    pub fn last_nets(&self) -> &BTreeSet<String> {
        &self.last_nets
    }

    /// Previous item UUIDs (preserved across `set_items`, `clear`, and swapped by `toggle`).
    pub fn last_items(&self) -> &BTreeSet<String> {
        &self.last_items
    }

    /// Brightness multiplier (`0.0..=1.0`) applied to non-highlighted objects (default `0.30`).
    pub fn dim_intensity(&self) -> f32 {
        self.dim_intensity
    }

    /// Set the dim intensity for non-highlighted objects (clamped to `0.0..=1.0`; `NaN` ignored).
    pub fn set_dim_intensity(&mut self, intensity: f32) {
        if !intensity.is_nan() {
            self.dim_intensity = intensity.clamp(0.0, 1.0);
        }
    }

    /// Replace the highlighted net set and activate `DimOthers` mode (or clear if empty).
    ///
    /// Moves any active highlight set into `last_nets`/`last_items` so `toggle` can switch back.
    pub fn set_nets<I, S>(&mut self, nets: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let next: BTreeSet<String> = nets
            .into_iter()
            .map(Into::into)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if next.is_empty() {
            self.clear();
            return;
        }
        if self.is_active() {
            self.last_nets = std::mem::take(&mut self.nets);
            self.last_items = std::mem::take(&mut self.items);
        } else {
            self.nets.clear();
            self.items.clear();
        }
        self.nets = next;
        self.mode = HighlightMode::DimOthers;
    }

    /// Add one net to the active highlight set without overwriting the previous target.
    pub fn add_net(&mut self, net: impl Into<String>) {
        let name = net.into().trim().to_string();
        if name.is_empty() {
            return;
        }
        if self.mode == HighlightMode::Off {
            self.nets.clear();
            self.items.clear();
        }
        self.nets.insert(name);
        self.mode = HighlightMode::DimOthers;
    }

    /// Replace the highlighted item UUID set and activate `DimOthers` mode (or clear if empty).
    ///
    /// Moves any active highlight set into `last_nets`/`last_items` so `toggle` can switch back.
    pub fn set_items<I, S>(&mut self, items: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let next: BTreeSet<String> = items
            .into_iter()
            .map(Into::into)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if next.is_empty() {
            self.clear();
            return;
        }
        if self.is_active() {
            self.last_nets = std::mem::take(&mut self.nets);
            self.last_items = std::mem::take(&mut self.items);
        } else {
            self.nets.clear();
            self.items.clear();
        }
        self.items = next;
        self.mode = HighlightMode::DimOthers;
    }

    /// Clear the active highlight, moving any active target into `last_nets`/`last_items` for `toggle`.
    pub fn clear(&mut self) {
        if self.is_active() {
            self.last_nets = std::mem::take(&mut self.nets);
            self.last_items = std::mem::take(&mut self.items);
        } else {
            self.nets.clear();
            self.items.clear();
        }
        self.mode = HighlightMode::Off;
    }

    /// Swap the active and previous highlight sets.
    ///
    /// Returns `true` if highlight is now active, `false` if it is now off.
    pub fn toggle(&mut self) -> bool {
        std::mem::swap(&mut self.nets, &mut self.last_nets);
        std::mem::swap(&mut self.items, &mut self.last_items);
        if self.nets.is_empty() && self.items.is_empty() {
            self.mode = HighlightMode::Off;
            false
        } else {
            self.mode = HighlightMode::DimOthers;
            true
        }
    }

    /// Write this highlight state into `table` for `board` without changing `highlight_color`
    /// so highlighted nets keep their layer or per-net hue (UIG-047).
    pub fn apply_to_net_table(&self, board: &Board, table: &mut NetTable) {
        for idx in 1..board.nets.len() {
            table.set_highlighted(idx as u32, false);
        }
        table.set_dim_intensity(self.dim_intensity);
        if self.mode == HighlightMode::DimOthers {
            for name in &self.nets {
                if let Some(id) = board.net(name)
                    && !id.is_none()
                {
                    table.set_highlighted(id.0, true);
                }
            }
        }
    }

    /// Build a fresh [`NetTable`] populated from this highlight state for `board`.
    pub fn to_net_table(&self, board: &Board) -> NetTable {
        let mut table = NetTable::new();
        self.apply_to_net_table(board, &mut table);
        table
    }
}

/// Thread-safe handle to [`Highlight`] shared between `EditorState`, `Registry`, and the renderer.
#[derive(Clone, Debug, Default)]
pub struct HighlightHandle(Arc<Mutex<Highlight>>);

impl HighlightHandle {
    /// Construct a new handle wrapping a default [`Highlight`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of the current highlight state.
    pub fn get(&self) -> Highlight {
        self.0.lock().unwrap().clone()
    }

    /// Read or mutate the underlying [`Highlight`] under the lock.
    pub fn with<R>(&self, f: impl FnOnce(&mut Highlight) -> R) -> R {
        let mut guard = self.0.lock().unwrap();
        f(&mut guard)
    }

    /// Current highlight mode.
    pub fn mode(&self) -> HighlightMode {
        self.0.lock().unwrap().mode()
    }

    /// Whether a net or item highlight is currently active.
    pub fn is_active(&self) -> bool {
        self.0.lock().unwrap().is_active()
    }

    /// Copy of the currently highlighted net names.
    pub fn nets(&self) -> BTreeSet<String> {
        self.0.lock().unwrap().nets().clone()
    }

    /// Copy of the currently highlighted item UUIDs.
    pub fn items(&self) -> BTreeSet<String> {
        self.0.lock().unwrap().items().clone()
    }

    /// Copy of the most recently highlighted net names.
    pub fn last_nets(&self) -> BTreeSet<String> {
        self.0.lock().unwrap().last_nets().clone()
    }

    /// Dim intensity (`0.0..=1.0`) for non-highlighted objects.
    pub fn dim_intensity(&self) -> f32 {
        self.0.lock().unwrap().dim_intensity()
    }

    /// Set dim intensity (`0.0..=1.0`).
    pub fn set_dim_intensity(&self, intensity: f32) {
        self.0.lock().unwrap().set_dim_intensity(intensity);
    }

    /// Replace the highlighted net set.
    pub fn set_nets<I, S>(&self, nets: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.0.lock().unwrap().set_nets(nets);
    }

    /// Replace the highlighted item set.
    pub fn set_items<I, S>(&self, items: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.0.lock().unwrap().set_items(items);
    }

    /// Clear the active highlight while preserving the last target for `toggle`.
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// Toggle the most recent highlight off and on.
    pub fn toggle(&self) -> bool {
        self.0.lock().unwrap().toggle()
    }

    /// Apply this highlight state to `table` for `board`.
    pub fn apply_to_net_table(&self, board: &Board, table: &mut NetTable) {
        self.0.lock().unwrap().apply_to_net_table(board, table);
    }

    /// Build a fresh [`NetTable`] populated from this highlight state for `board`.
    pub fn to_net_table(&self, board: &Board) -> NetTable {
        self.0.lock().unwrap().to_net_table(board)
    }
}

fn parse_net_names(raw: &str) -> Vec<String> {
    raw.split(|c: char| c.is_whitespace() || c == ',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn highlight_spec(id: &str, title: &str, description: &str, keywords: &[&str]) -> CommandSpec {
    let mut spec = CommandSpec::new(id, title);
    spec.description = description.into();
    spec.keywords = keywords.iter().map(|s| (*s).into()).collect();
    spec.menu = Some("View/Highlight".into());
    spec.read_only = true;
    spec
}

/// Register `highlight.net`, `highlight.toggle`, `highlight.clear`, and `highlight.dim`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let hl_net = r.highlight();
    let mut net_cmd = highlight_spec(
        "highlight.net",
        "Highlight Nets",
        "Highlight one or more nets and dim all other objects.",
        &["highlight", "net", "dim", "contrast", "signal"],
    );
    net_cmd.example = Some("highlight.net GND".into());
    net_cmd.params = vec![ParamSpec::required("names", ParamType::Text)
        .rest()
        .doc("Net name(s) to highlight, separated by spaces or commas.")];
    r.register(
        net_cmd,
        Box::new(move |e: &mut Engine, p| {
            let raw = p.str("names").unwrap_or_default();
            let names = parse_net_names(raw);
            if names.is_empty() {
                return Reply::error("highlight.net: expected at least one net name");
            }
            let snap = match e.snapshot() {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("highlight.net: {}", err.0)),
            };
            for name in &names {
                match snap.board.net(name) {
                    Some(id) if !id.is_none() => {}
                    _ => return Reply::error(format!("highlight.net: unknown net '{name}'")),
                }
            }
            hl_net.set_nets(names);
            let active: Vec<String> = hl_net.nets().into_iter().collect();
            Reply::text(format!("highlighted {}", active.join(", ")))
        }),
    )?;

    let hl_toggle = r.highlight();
    let mut toggle_cmd = highlight_spec(
        "highlight.toggle",
        "Toggle Last Net Highlight",
        "Toggle the most recent net highlight off and on.",
        &["highlight", "toggle", "net", "last", "previous"],
    );
    toggle_cmd.example = Some("highlight.toggle".into());
    r.register(
        toggle_cmd,
        Box::new(move |_: &mut Engine, _| {
            let now_on = hl_toggle.toggle();
            if now_on {
                let active: Vec<String> = hl_toggle.nets().into_iter().collect();
                if active.is_empty() {
                    let count = hl_toggle.items().len();
                    Reply::text(format!("highlighted {count} item(s)"))
                } else {
                    Reply::text(format!("highlighted {}", active.join(", ")))
                }
            } else if hl_toggle.with(|h| h.last_nets().is_empty() && h.last_items().is_empty()) {
                Reply::text("no previous highlight")
            } else {
                Reply::text("highlight off")
            }
        }),
    )?;

    let hl_clear = r.highlight();
    let mut clear_cmd = highlight_spec(
        "highlight.clear",
        "Clear Net Highlight",
        "Clear the active net highlight.",
        &["highlight", "clear", "net", "reset"],
    );
    clear_cmd.example = Some("highlight.clear".into());
    r.register(
        clear_cmd,
        Box::new(move |_: &mut Engine, _| {
            hl_clear.clear();
            Reply::text("highlight cleared")
        }),
    )?;

    let hl_dim = r.highlight();
    let mut dim_cmd = highlight_spec(
        "highlight.dim",
        "Set Highlight Dim Intensity",
        "Set the brightness intensity for non-highlighted objects.",
        &["highlight", "dim", "intensity", "contrast", "opacity"],
    );
    dim_cmd.example = Some("highlight.dim 0.3".into());
    dim_cmd.params = vec![ParamSpec::required("intensity", ParamType::Num)
        .doc("Dim intensity for non-highlighted objects (0.0 to 1.0, default 0.30).")];
    r.register(
        dim_cmd,
        Box::new(move |_: &mut Engine, p| {
            let v = p.num("intensity").unwrap_or(DEFAULT_HIGHLIGHT_DIM_INTENSITY as f64);
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                return Reply::error("highlight.dim: intensity must be between 0.0 and 1.0");
            }
            hl_dim.set_dim_intensity(v as f32);
            Reply::text(format!("highlight dim intensity {:.2}", hl_dim.dim_intensity()))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_net_names_handles_spaces_and_commas() {
        assert_eq!(parse_net_names("GND, +3V3  VCC"), vec!["GND", "+3V3", "VCC"]);
        assert!(parse_net_names("  , ").is_empty());
    }

    #[test]
    fn dim_intensity_clamps_and_ignores_nan() {
        let mut h = Highlight::new();
        assert!((h.dim_intensity() - 0.30).abs() < 1e-6);
        h.set_dim_intensity(1.5);
        assert!((h.dim_intensity() - 1.0).abs() < 1e-6);
        h.set_dim_intensity(-0.2);
        assert!((h.dim_intensity() - 0.0).abs() < 1e-6);
        h.set_dim_intensity(0.45);
        h.set_dim_intensity(f32::NAN);
        assert!((h.dim_intensity() - 0.45).abs() < 1e-6);
    }

    #[test]
    fn items_highlight_toggles_and_clears() {
        let mut h = Highlight::new();
        h.set_items(["u1", "u2"]);
        assert!(h.is_active());
        assert_eq!(h.items().len(), 2);
        assert!(!h.toggle());
        assert!(!h.is_active());
        assert!(h.toggle());
        assert!(h.is_active());
        assert_eq!(h.items().len(), 2);
        h.clear();
        // A second clear when already off must not erase the previous set.
        h.clear();
        assert!(!h.is_active());
        assert!(h.toggle());
        assert_eq!(h.items().len(), 2);

        // Replacing items moves the old set to previous so toggle swaps between them.
        h.set_items(["u3"]);
        assert_eq!(h.items().iter().cloned().collect::<Vec<_>>(), vec!["u3"]);
        assert!(h.toggle());
        assert_eq!(h.items().iter().cloned().collect::<Vec<_>>(), vec!["u1", "u2"]);
        assert!(h.toggle());
        assert_eq!(h.items().iter().cloned().collect::<Vec<_>>(), vec!["u3"]);
    }

    #[test]
    fn nets_highlight_toggle_swaps_current_and_previous() {
        let mut h = Highlight::new();
        assert!(!h.toggle());

        h.set_nets(["A"]);
        h.set_nets(["B"]);
        assert_eq!(h.nets().iter().cloned().collect::<Vec<_>>(), vec!["B"]);
        assert_eq!(h.last_nets().iter().cloned().collect::<Vec<_>>(), vec!["A"]);

        assert!(h.toggle());
        assert_eq!(h.nets().iter().cloned().collect::<Vec<_>>(), vec!["A"]);
        assert_eq!(h.last_nets().iter().cloned().collect::<Vec<_>>(), vec!["B"]);

        assert!(h.toggle());
        assert_eq!(h.nets().iter().cloned().collect::<Vec<_>>(), vec!["B"]);
        assert_eq!(h.last_nets().iter().cloned().collect::<Vec<_>>(), vec!["A"]);
    }
}
