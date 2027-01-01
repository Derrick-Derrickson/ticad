//! Shortcut preset discovery and switching (ARCH_UI_004, UIG-136..UIG-138):
//! implements `keys.preset NAME`, discovering `.keymap` preset files from the assets
//! directory, switching the base preset while keeping user overrides, listing collisions
//! between user overrides and the new preset, and resetting a command to the preset.

use crate::keymap::{parse_text_entries, BindError, Context, KeySequence, Keymap, TextEntry};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_engine::Reply;

/// A single preset binding `(context, sequence, command_id)`.
pub type PresetBinding = (Context, KeySequence, String);

/// Metadata for a discovered `.keymap` preset file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeymapPresetInfo {
    pub name: String,
    pub path: PathBuf,
}

/// A collision between a kept user override and a binding in the newly activated preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetCollision {
    pub context: Context,
    pub sequence: KeySequence,
    pub user_command: String,
    pub preset_sequence: KeySequence,
    pub preset_command: String,
    pub is_prefix_conflict: bool,
}

/// A user override that could not be re-applied on top of the new preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedOverride {
    pub context: Context,
    pub sequence: KeySequence,
    pub command: String,
    pub reason: String,
}

/// Summary returned after switching shortcut presets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetSwitchReport {
    pub preset_name: String,
    pub preset_bindings_count: usize,
    pub kept_overrides: usize,
    pub collisions: Vec<PresetCollision>,
    pub dropped_overrides: Vec<DroppedOverride>,
}

impl PresetSwitchReport {
    /// Human-readable summary of the preset switch and any colliding or dropped user overrides.
    pub fn format_summary(&self) -> String {
        let mut out = format!(
            "switched keymap preset to '{}' ({} preset binding(s), {} user override(s) kept",
            self.preset_name, self.preset_bindings_count, self.kept_overrides
        );
        if !self.collisions.is_empty() {
            let _ = write!(out, ", {} collision(s)", self.collisions.len());
        }
        if !self.dropped_overrides.is_empty() {
            let _ = write!(out, ", {} dropped", self.dropped_overrides.len());
        }
        out.push(')');
        for c in &self.collisions {
            if c.is_prefix_conflict {
                let _ = write!(
                    out,
                    "\n  collision [{}] '{}' ({}) prefix-conflicts with preset '{}' ({})",
                    c.context, c.sequence, c.user_command, c.preset_sequence, c.preset_command
                );
            } else {
                let _ = write!(
                    out,
                    "\n  collision [{}] '{}' ({}) collides with preset ({})",
                    c.context, c.sequence, c.user_command, c.preset_command
                );
            }
        }
        for d in &self.dropped_overrides {
            let _ = write!(
                out,
                "\n  dropped [{}] '{}' ({}): {}",
                d.context, d.sequence, d.command, d.reason
            );
        }
        out
    }
}

/// Handle for configuring the directory from which `keys.preset` discovers `.keymap` files.
///
/// When no custom directory is set, [`default_presets_dir`] is used.
#[derive(Clone, Default)]
pub struct KeymapPresetStoreHandle(Arc<Mutex<Option<PathBuf>>>);

impl KeymapPresetStoreHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the directory searched for `.keymap` preset files (used in tests and custom installs).
    pub fn set_dir(&self, dir: PathBuf) {
        *self.0.lock().unwrap() = Some(dir);
    }

    /// Return the configured directory, or [`default_presets_dir`] if none was set.
    pub fn dir(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .unwrap()
            .clone()
            .or_else(default_presets_dir)
    }
}

/// Locate the shipped keymap presets: `presets/keymaps` in ticad's data directory (see
/// [`ticad_platform::bundled_data_dir`]), else the source tree of a binary run from a checkout.
pub fn default_presets_dir() -> Option<PathBuf> {
    if let Some(data) = ticad_platform::bundled_data_dir() {
        return Some(data.join("presets").join("keymaps"));
    }
    // Both found at run time, so that no path of the build machine is in the binary: cargo sets
    // the variable for `cargo run` and `cargo test` (every package is two folders below the
    // root), and a binary started by hand is in `target/<profile>/`.
    let from_cargo = std::env::var_os("CARGO_MANIFEST_DIR").map(|d| PathBuf::from(d).join("../.."));
    let from_target = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("../..")));
    [from_cargo, from_target]
        .into_iter()
        .flatten()
        .map(|root| root.join("crates/ticad-edit/assets/keymaps"))
        .find(|dir| dir.is_dir())
}

/// Parse a `.keymap` preset file, returning `(preset_name, base_bindings)`.
pub fn load_preset_file(path: &Path) -> Result<(String, Vec<PresetBinding>), String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read preset '{}': {e}", path.display()))?;
    let entries = parse_text_entries(&text)
        .map_err(|e| format!("failed to parse preset '{}': {e}", path.display()))?;

    let mut preset_name: Option<String> = None;
    let mut bindings = Vec::new();
    for entry in entries {
        match entry {
            TextEntry::Preset(name) => preset_name = Some(name),
            TextEntry::Bind(ctx, seq, cmd) => bindings.push((ctx, seq, cmd)),
            TextEntry::Unbind(_, _)
            | TextEntry::BindGesture(_, _, _)
            | TextEntry::UnbindGesture(_, _) => {}
        }
    }
    let name = preset_name.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom")
            .to_string()
    });
    Ok((name, bindings))
}

/// Discover all `*.keymap` preset files in `dir`, sorted deterministically by name.
pub fn discover_presets(dir: &Path) -> Result<Vec<KeymapPresetInfo>, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("failed to read presets directory '{}': {e}", dir.display()))?;

    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("failed to read preset directory entry: {e}"))?
            .path();
        if path.extension().and_then(|e| e.to_str()) == Some("keymap") && path.is_file() {
            paths.push(path);
        }
    }
    paths.sort();

    let mut presets = Vec::with_capacity(paths.len());
    for path in paths {
        let (name, _) = load_preset_file(&path)?;
        presets.push(KeymapPresetInfo { name, path });
    }
    presets.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    Ok(presets)
}

/// Find a preset file in `dir` matching `name` (by preset header or file stem, exact then case-insensitive).
pub fn find_preset_in_dir(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let needle = name.trim();
    if needle.is_empty() {
        return Err("preset name must not be empty".into());
    }
    let presets = discover_presets(dir)?;
    if let Some(p) = presets.iter().find(|p| p.name == needle) {
        return Ok(p.path.clone());
    }
    if let Some(p) = presets
        .iter()
        .find(|p| p.path.file_stem().and_then(|s| s.to_str()) == Some(needle))
    {
        return Ok(p.path.clone());
    }
    let needle_lower = needle.to_ascii_lowercase();
    if let Some(p) = presets
        .iter()
        .find(|p| p.name.to_ascii_lowercase() == needle_lower)
    {
        return Ok(p.path.clone());
    }
    if let Some(p) = presets.iter().find(|p| {
        p.path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase() == needle_lower)
    }) {
        return Ok(p.path.clone());
    }

    let available: Vec<&str> = presets.iter().map(|p| p.name.as_str()).collect();
    if available.is_empty() {
        Err(format!("unknown preset '{needle}' (no presets found in '{}')", dir.display()))
    } else {
        Err(format!(
            "unknown preset '{needle}' (available: {})",
            available.join(", ")
        ))
    }
}

/// Switch `km` to `preset_name` with `base` bindings while keeping user overrides and listing collisions.
///
/// Note: switching replaces the entire base `preset_bindings` map, so any defaults installed
/// via `Keymap::bind_default` (such as layer hotkeys) are replaced unless defined by the preset.
pub fn switch_preset_bindings(
    km: &mut Keymap,
    preset_name: impl Into<String>,
    base: Vec<PresetBinding>,
) -> PresetSwitchReport {
    let user_binds: Vec<(Context, KeySequence, String)> = km
        .override_bindings()
        .map(|(ctx, seq, cmd)| (ctx, seq, cmd.to_string()))
        .collect();
    let user_unbinds: Vec<(Context, KeySequence)> = km.override_unbinds().collect();

    let mut next = Keymap::with_preset(preset_name, base);
    let preset_bindings_count = next.preset_bindings().count();
    let preset_map: BTreeMap<(Context, KeySequence), String> = next
        .preset_bindings()
        .map(|(c, s, cmd)| ((c, s), cmd.to_string()))
        .collect();

    for (ctx, seq) in user_unbinds {
        if preset_map.contains_key(&(ctx, seq)) {
            next.unbind(ctx, seq);
        }
    }

    let mut collisions = Vec::new();
    let mut dropped_overrides = Vec::new();

    for (ctx, seq, user_cmd) in user_binds {
        let rebind_ok = match next.rebind(ctx, seq, &user_cmd) {
            Ok(()) => true,
            Err(BindError::PrefixConflict { .. }) => {
                let prefix_conflicts: Vec<(KeySequence, String)> = next
                    .effective_bindings()
                    .filter(|(c, existing_seq, _)| {
                        *c == ctx
                            && (existing_seq.is_strict_prefix_of(&seq)
                                || seq.is_strict_prefix_of(existing_seq))
                    })
                    .map(|(_, s, cmd)| (s, cmd.to_string()))
                    .collect();

                for (existing_seq, existing_cmd) in prefix_conflicts {
                    if preset_map.get(&(ctx, existing_seq)).map(String::as_str)
                        == Some(existing_cmd.as_str())
                    {
                        collisions.push(PresetCollision {
                            context: ctx,
                            sequence: seq,
                            user_command: user_cmd.clone(),
                            preset_sequence: existing_seq,
                            preset_command: existing_cmd,
                            is_prefix_conflict: true,
                        });
                    }
                    next.unbind(ctx, existing_seq);
                }

                match next.rebind(ctx, seq, &user_cmd) {
                    Ok(()) => true,
                    Err(e) => {
                        dropped_overrides.push(DroppedOverride {
                            context: ctx,
                            sequence: seq,
                            command: user_cmd.clone(),
                            reason: e.to_string(),
                        });
                        false
                    }
                }
            }
            Err(e) => {
                dropped_overrides.push(DroppedOverride {
                    context: ctx,
                    sequence: seq,
                    command: user_cmd.clone(),
                    reason: e.to_string(),
                });
                false
            }
        };

        if rebind_ok
            && let Some(preset_cmd) = preset_map.get(&(ctx, seq))
            && preset_cmd != &user_cmd
        {
            collisions.push(PresetCollision {
                context: ctx,
                sequence: seq,
                user_command: user_cmd,
                preset_sequence: seq,
                preset_command: preset_cmd.clone(),
                is_prefix_conflict: false,
            });
        }
    }

    let kept_overrides = next.override_bindings().count();
    let preset_name = next.preset_name().to_string();
    *km = next;
    PresetSwitchReport {
        preset_name,
        preset_bindings_count,
        kept_overrides,
        collisions,
        dropped_overrides,
    }
}

/// Discover preset `name` in `dir`, load it, and switch `km` to it while keeping user overrides.
pub fn switch_preset(km: &mut Keymap, name: &str, dir: &Path) -> Result<PresetSwitchReport, String> {
    let path = find_preset_in_dir(dir, name)?;
    let (preset_name, base) = load_preset_file(&path)?;
    Ok(switch_preset_bindings(km, preset_name, base))
}

/// Register `keys.preset` in the command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let keymap = r.keymap();
    let store = r.keymap_presets();

    let mut cmd = CommandSpec::new("keys.preset", "Switch Shortcut Preset");
    cmd.description = "Switch the active keyboard shortcut preset while keeping user overrides.".into();
    cmd.keywords = vec![
        "key".into(),
        "hotkey".into(),
        "shortcut".into(),
        "preset".into(),
        "keymap".into(),
    ];
    cmd.menu = Some("Edit/Keyboard shortcuts/Preset".into());
    cmd.example = Some("keys.preset ticad".into());
    cmd.read_only = true;
    let mut name_param = ParamSpec::required("name", ParamType::Text);
    name_param.doc = "Name of the shortcut preset to activate.".into();
    cmd.params = vec![name_param];

    r.register(
        cmd,
        Box::new(move |_, p| {
            let name = p.str("name").unwrap_or_default().trim();
            if name.is_empty() {
                return Reply::error("keys.preset: preset name must not be empty");
            }
            let Some(dir) = store.dir() else {
                return Reply::error("keys.preset: presets directory not found");
            };
            let path = match find_preset_in_dir(&dir, name) {
                Ok(p) => p,
                Err(e) => return Reply::error(format!("keys.preset: {e}")),
            };
            let (preset_name, base) = match load_preset_file(&path) {
                Ok(loaded) => loaded,
                Err(e) => return Reply::error(format!("keys.preset: {e}")),
            };
            let report = {
                let mut km = keymap.lock();
                switch_preset_bindings(&mut km, preset_name, base)
            };
            Reply::text(report.format_summary())
        }),
    )?;

    Ok(())
}
