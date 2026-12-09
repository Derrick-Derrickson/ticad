//! Active layer commands (`layer.set`, `layer.next`, `layer.prev`, `layer.toggle_pair`)
//! and default layer hotkeys (REQ_UI_081, REQ_UI_082, ARCH_REND_003).

use crate::appearance::AppearanceHandle;
use crate::keymap::{Context, KeySequence};
use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};
use ticad_model::layerdefs::LayerPairs;
use ticad_model::LayerId;

/// Preference path controlling whether `layer.next` and `layer.prev` skip hidden layers.
pub const PREF_LAYER_CYCLE_SKIP_HIDDEN: &str = "editor.layer_cycle_skip_hidden";

type LayerChangeCallback = Box<dyn FnMut(&Engine, LayerId) + Send + 'static>;

#[derive(Default)]
struct CallbackSlot {
    cb: Option<LayerChangeCallback>,
    generation: u64,
}

/// Callback handle notified whenever the active layer changes via `layer.*` commands.
///
/// During interactive routing or drawing, the editor attaches a handler that forwards
/// `Input::Layer(layer)` to the active tool.
#[derive(Clone, Default)]
pub struct LayerChangeHandle(Arc<Mutex<CallbackSlot>>);

impl LayerChangeHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Install a callback invoked when the active layer changes.
    pub fn set_handler<F>(&self, f: F)
    where
        F: FnMut(&Engine, LayerId) + Send + 'static,
    {
        let mut guard = self.0.lock().unwrap();
        guard.cb = Some(Box::new(f));
        guard.generation = guard.generation.wrapping_add(1);
    }

    /// Remove any installed layer-change callback.
    pub fn clear_handler(&self) {
        let mut guard = self.0.lock().unwrap();
        guard.cb = None;
        guard.generation = guard.generation.wrapping_add(1);
    }

    /// Notify the installed callback of a layer change without holding the mutex during execution.
    pub fn notify(&self, engine: &Engine, layer: LayerId) {
        let (mut cb, generation) = {
            let mut guard = self.0.lock().unwrap();
            let Some(cb) = guard.cb.take() else {
                return;
            };
            (cb, guard.generation)
        };
        cb(engine, layer);
        let mut guard = self.0.lock().unwrap();
        if guard.generation == generation && guard.cb.is_none() {
            guard.cb = Some(cb);
        }
    }
}

/// Register the `editor.layer_cycle_skip_hidden` preference into a [`PrefSchema`].
pub fn register_layer_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_LAYER_CYCLE_SKIP_HIDDEN).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_LAYER_CYCLE_SKIP_HIDDEN,
            "Editor",
            "Skip hidden layers when cycling",
            "When cycling layers with layer.next or layer.prev, skip layers that are hidden.",
            PrefValue::Bool(false),
        ));
    }
}

/// Default hotkey string for selecting `layer` (`F.Cu`, `B.Cu`, or `In1.Cu`..`In30.Cu`), if any.
pub fn default_layer_binding(layer: LayerId) -> Option<String> {
    if layer == LayerId::F_CU {
        return Some("PageUp".into());
    }
    if layer == LayerId::B_CU {
        return Some("PageDown".into());
    }
    if layer.is_copper() {
        let n = layer.0 / 2 - 1;
        if (1..=9).contains(&n) {
            return Some(format!("Alt+{n}"));
        }
        if n >= 10 {
            return Some(format!("Alt+0, {}, {}", n / 10, n % 10));
        }
    }
    None
}

fn resolve_layer_name(engine: &Engine, name: &str) -> Result<LayerId, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("layer name cannot be empty".into());
    }
    if let Ok(board) = engine.board() {
        let id = board
            .layer_by_name(trimmed)
            .ok_or_else(|| format!("unknown layer '{trimmed}'"))?;
        if !board.layers.is_empty() && !board.layers.iter().any(|d| d.id == id) {
            return Err(format!("layer '{trimmed}' is not on this board"));
        }
        return Ok(id);
    }
    LayerId::from_name(trimmed).ok_or_else(|| format!("unknown layer '{trimmed}'"))
}

fn display_layer_name(engine: &Engine, id: LayerId) -> String {
    if let Ok(board) = engine.board() {
        board.layer_name(id)
    } else {
        id.name()
    }
}

/// Ordered list of layers for `layer.next` and `layer.prev`.
///
/// Intentionally includes all board layers (copper, technical, and user/mechanical layers) in
/// stack order rather than copper-only, so boards with up to 50+ layers can be traversed.
fn ordered_layers(engine: &Engine, appearance: &AppearanceHandle) -> Vec<LayerId> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    if let Ok(board) = engine.board()
        && !board.layers.is_empty()
    {
        for def in &board.layers {
            if seen.insert(def.id) {
                out.push(def.id);
            }
        }
        return out;
    }
    for id in appearance.get().layer_order() {
        if seen.insert(id) {
            out.push(id);
        }
    }
    out
}

fn skip_hidden_enabled(prefs: &PrefsHandle) -> bool {
    prefs
        .get(PREF_LAYER_CYCLE_SKIP_HIDDEN)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn step_layer(
    engine: &Engine,
    appearance: &AppearanceHandle,
    prefs: &PrefsHandle,
    forward: bool,
) -> Option<LayerId> {
    let layers = ordered_layers(engine, appearance);
    let len = layers.len();
    if len == 0 {
        return None;
    }
    let current = appearance.active_layer();
    let skip_hidden = skip_hidden_enabled(prefs);
    let app = appearance.get();
    let start = layers.iter().position(|&id| id == current);

    for offset in 1..=len {
        let idx = match (start, forward) {
            (Some(i), true) => (i + offset) % len,
            (Some(i), false) => (i + len - (offset % len)) % len,
            (None, true) => (offset - 1) % len,
            (None, false) => len - 1 - ((offset - 1) % len),
        };
        let candidate = layers[idx];
        if !skip_hidden || app.is_layer_visible(candidate) {
            return Some(candidate);
        }
    }
    None
}

fn set_and_notify(
    engine: &Engine,
    appearance: &AppearanceHandle,
    layer_change: &LayerChangeHandle,
    target: LayerId,
) -> Reply {
    if appearance.set_active_layer(target) {
        layer_change.notify(engine, target);
    }
    Reply::text(display_layer_name(engine, target))
}

fn bind_default_hotkeys(r: &Registry) {
    let km_handle = r.keymap();
    let mut km = km_handle.lock();

    let mut bind_if_free = |seq_str: &str, cmd: &str| {
        if let Ok(seq) = KeySequence::parse(seq_str) {
            km.bind_default(Context::Canvas, seq, cmd);
        }
    };

    if let Some(b) = default_layer_binding(LayerId::F_CU) {
        bind_if_free(&b, "layer.set F.Cu");
    }
    if let Some(b) = default_layer_binding(LayerId::B_CU) {
        bind_if_free(&b, "layer.set B.Cu");
    }
    for n in 1..=30 {
        let id = LayerId::inner(n);
        if let Some(b) = default_layer_binding(id) {
            bind_if_free(&b, &format!("layer.set {}", id.name()));
        }
    }
    bind_if_free("]", "layer.next");
    bind_if_free("[", "layer.prev");
    bind_if_free("V", "layer.toggle_pair");
}

/// Register `layer.set`, `layer.next`, `layer.prev`, and `layer.toggle_pair` plus default hotkeys.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_layer_prefs);
    let appearance = r.appearance();
    let prefs = r.prefs();
    let layer_change = r.layer_change();

    let mut set_cmd = CommandSpec::new("layer.set", "Set active layer");
    set_cmd.description = "Make the named layer the active layer for drawing and routing.".into();
    set_cmd.keywords = vec![
        "layer".into(),
        "active".into(),
        "set".into(),
        "switch".into(),
        "copper".into(),
    ];
    set_cmd.menu = Some("View/Layers".into());
    set_cmd.example = Some("layer.set F.Cu".into());
    set_cmd.read_only = true;
    set_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Layer name (for example F.Cu, In1.Cu, or B.Cu)."),
    ];

    let app_set = appearance.clone();
    let lc_set = layer_change.clone();
    r.register(
        set_cmd,
        Box::new(move |e: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default();
            let id = match resolve_layer_name(e, name) {
                Ok(id) => id,
                Err(err) => return Reply::error(format!("layer.set: {err}")),
            };
            set_and_notify(e, &app_set, &lc_set, id)
        }),
    )?;

    let mut next_cmd = CommandSpec::new("layer.next", "Next layer");
    next_cmd.description = "Make the next layer in the board stack the active layer.".into();
    next_cmd.keywords = vec![
        "layer".into(),
        "next".into(),
        "cycle".into(),
        "active".into(),
    ];
    next_cmd.menu = Some("View/Layers".into());
    next_cmd.bindings = vec!["]".into()];
    next_cmd.example = Some("layer.next".into());
    next_cmd.read_only = true;

    let app_next = appearance.clone();
    let prefs_next = prefs.clone();
    let lc_next = layer_change.clone();
    r.register(
        next_cmd,
        Box::new(move |e: &mut Engine, _| {
            let Some(next) = step_layer(e, &app_next, &prefs_next, true) else {
                return Reply::text(display_layer_name(e, app_next.active_layer()));
            };
            set_and_notify(e, &app_next, &lc_next, next)
        }),
    )?;

    let mut prev_cmd = CommandSpec::new("layer.prev", "Previous layer");
    prev_cmd.description = "Make the previous layer in the board stack the active layer.".into();
    prev_cmd.keywords = vec![
        "layer".into(),
        "previous".into(),
        "prev".into(),
        "cycle".into(),
        "active".into(),
    ];
    prev_cmd.menu = Some("View/Layers".into());
    prev_cmd.bindings = vec!["[".into()];
    prev_cmd.example = Some("layer.prev".into());
    prev_cmd.read_only = true;

    let app_prev = appearance.clone();
    let prefs_prev = prefs;
    let lc_prev = layer_change.clone();
    r.register(
        prev_cmd,
        Box::new(move |e: &mut Engine, _| {
            let Some(prev) = step_layer(e, &app_prev, &prefs_prev, false) else {
                return Reply::text(display_layer_name(e, app_prev.active_layer()));
            };
            set_and_notify(e, &app_prev, &lc_prev, prev)
        }),
    )?;

    let mut pair_cmd = CommandSpec::new("layer.toggle_pair", "Toggle layer pair");
    pair_cmd.description =
        "Switch the active layer to the other layer of its current layer pair.".into();
    pair_cmd.keywords = vec![
        "layer".into(),
        "pair".into(),
        "toggle".into(),
        "flip".into(),
        "active".into(),
    ];
    pair_cmd.menu = Some("View/Layers".into());
    pair_cmd.bindings = vec!["V".into()];
    pair_cmd.example = Some("layer.toggle_pair".into());
    pair_cmd.read_only = true;

    let app_pair = appearance.clone();
    r.register(
        pair_cmd,
        Box::new(move |e: &mut Engine, _| {
            let current = app_pair.active_layer();
            let partner = if let Ok(board) = e.board() {
                board.layer_pairs.partner(current)
            } else {
                LayerPairs::default().partner(current)
            };
            set_and_notify(e, &app_pair, &layer_change, partner)
        }),
    )?;

    let mut show_cmd = CommandSpec::new("layer.show", "Show or hide layer");
    show_cmd.description = "Show or hide the named board layer.".into();
    show_cmd.keywords = vec![
        "layer".into(),
        "show".into(),
        "hide".into(),
        "visibility".into(),
        "visible".into(),
    ];
    show_cmd.menu = Some("View/Layers".into());
    show_cmd.example = Some("layer.show F.Cu off".into());
    show_cmd.read_only = true;
    show_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Layer name (for example F.Cu, In1.Cu, or B.Cu)."),
        ParamSpec::required("visible", ParamType::Bool)
            .doc("Whether the layer is visible (on/off, true/false)."),
    ];

    r.register(
        show_cmd,
        Box::new(move |e: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default();
            let id = match resolve_layer_name(e, name) {
                Ok(id) => id,
                Err(err) => return Reply::error(format!("layer.show: {err}")),
            };
            let visible = p.bool("visible").unwrap_or(true);
            appearance.set_layer_visible(id, visible);
            let state = if visible { "on" } else { "off" };
            Reply::text(format!("{} {state}", display_layer_name(e, id)))
        }),
    )?;

    bind_default_hotkeys(r);
    Ok(())
}
