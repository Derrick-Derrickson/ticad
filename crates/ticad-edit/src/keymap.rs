//! Keymap core (ARCH_UI_004, REQ_UI_201, REQ_UI_206, REQ_UI_207, UIG-068..073):
//! maps `(Context, KeySequence)` to command IDs, supports single unmodified keys and
//! sequences of up to four presses, detects prefix/duplicate conflicts, and loads/saves
//! a named preset plus user overrides.

use crate::gesture::StrokePattern;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Bound;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use ticad_engine::command::Value;
use ticad_engine::Reply;

/// Maximum number of key presses in a single binding sequence (UIG-069).
pub const MAX_SEQUENCE_LEN: usize = 4;

/// Focus context for key resolution (UIG-072).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Context {
    #[default]
    Canvas,
    Panel,
    TextField,
}

impl Context {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "canvas" => Ok(Self::Canvas),
            "panel" => Ok(Self::Panel),
            "text_field" | "textfield" | "text" => Ok(Self::TextField),
            other => Err(format!("unknown keymap context '{other}' (expected canvas, panel, or text_field)")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Canvas => "canvas",
            Self::Panel => "panel",
            Self::TextField => "text_field",
        }
    }
}

impl fmt::Display for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Logical key identifier. Character keys are matched on the produced character (UIG-073).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Char(char),
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Space,
    F(u8),
}

impl Key {
    fn parse(token: &str) -> Result<Self, String> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err("empty key name".into());
        }
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "esc" | "escape" => return Ok(Self::Escape),
            "enter" | "return" => return Ok(Self::Enter),
            "tab" => return Ok(Self::Tab),
            "backspace" | "bksp" => return Ok(Self::Backspace),
            "del" | "delete" => return Ok(Self::Delete),
            "ins" | "insert" => return Ok(Self::Insert),
            "home" => return Ok(Self::Home),
            "end" => return Ok(Self::End),
            "pgup" | "pageup" | "page_up" => return Ok(Self::PageUp),
            "pgdn" | "pagedown" | "page_down" => return Ok(Self::PageDown),
            "left" => return Ok(Self::Left),
            "right" => return Ok(Self::Right),
            "up" => return Ok(Self::Up),
            "down" => return Ok(Self::Down),
            "space" => return Ok(Self::Space),
            "comma" => return Ok(Self::Char(',')),
            "plus" => return Ok(Self::Char('+')),
            _ => {}
        }
        if let Some(rest) = lower.strip_prefix('f')
            && let Ok(n) = rest.parse::<u8>()
            && (1..=24).contains(&n)
        {
            return Ok(Self::F(n));
        }
        let mut chars = trimmed.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            if ch == ' ' {
                return Ok(Self::Space);
            }
            return Ok(Self::Char(ch));
        }
        Err(format!("unknown key '{trimmed}'"))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Char(',') => f.write_str("Comma"),
            Self::Char(c) if c.is_ascii_alphabetic() => write!(f, "{}", c.to_ascii_uppercase()),
            Self::Char(c) => write!(f, "{c}"),
            Self::Escape => f.write_str("Escape"),
            Self::Enter => f.write_str("Enter"),
            Self::Tab => f.write_str("Tab"),
            Self::Backspace => f.write_str("Backspace"),
            Self::Delete => f.write_str("Delete"),
            Self::Insert => f.write_str("Insert"),
            Self::Home => f.write_str("Home"),
            Self::End => f.write_str("End"),
            Self::PageUp => f.write_str("PageUp"),
            Self::PageDown => f.write_str("PageDown"),
            Self::Left => f.write_str("Left"),
            Self::Right => f.write_str("Right"),
            Self::Up => f.write_str("Up"),
            Self::Down => f.write_str("Down"),
            Self::Space => f.write_str("Space"),
            Self::F(n) => write!(f, "F{n}"),
        }
    }
}

/// Modifier keys held during a key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl Modifiers {
    pub const NONE: Self = Self { ctrl: false, alt: false, shift: false, meta: false };
    pub const CTRL: Self = Self { ctrl: true, alt: false, shift: false, meta: false };
    pub const ALT: Self = Self { ctrl: false, alt: true, shift: false, meta: false };
    pub const SHIFT: Self = Self { ctrl: false, alt: false, shift: true, meta: false };
    pub const META: Self = Self { ctrl: false, alt: false, shift: false, meta: true };
    pub const CTRL_SHIFT: Self = Self { ctrl: true, alt: false, shift: true, meta: false };

    /// True when no Ctrl, Alt, or Meta modifier is held (bare / typing key).
    pub fn is_unmodified_for_text(self) -> bool {
        !self.ctrl && !self.alt && !self.meta
    }

    /// True when no modifier at all is held.
    pub fn is_empty(self) -> bool {
        !self.ctrl && !self.alt && !self.shift && !self.meta
    }
}

/// A single key press with modifiers, normalized for layout-independent matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyStroke {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl KeyStroke {
    /// Create a normalized `KeyStroke`.
    ///
    /// Alphabetic characters are folded to lowercase (preserving `Shift` in `modifiers`).
    /// Non-alphabetic characters absorb `Shift` into the produced character so layout-dependent
    /// symbols such as `+` or `?` match regardless of whether Shift was needed to type them.
    pub fn new(key: Key, mut modifiers: Modifiers) -> Self {
        let key = match key {
            Key::Char(' ') => Key::Space,
            Key::Char(c) if c.is_alphabetic() => Key::Char(c.to_lowercase().next().unwrap_or(c)),
            Key::Char(c) => {
                modifiers.shift = false;
                Key::Char(c)
            }
            other => other,
        };
        Self { modifiers, key }
    }

    pub fn bare(key: Key) -> Self {
        Self::new(key, Modifiers::NONE)
    }

    pub fn uses_meta(self) -> bool {
        self.modifiers.meta
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("empty key stroke".into());
        }
        // Handle literal '+' key at the end (e.g. "+" or "Ctrl++").
        let (mod_part, key_part) = if s == "+" {
            ("", "+")
        } else if let Some(prefix) = s.strip_suffix("++") {
            (prefix, "+")
        } else if let Some((m, k)) = s.rsplit_once('+') {
            (m, k)
        } else {
            ("", s)
        };

        let mut modifiers = Modifiers::NONE;
        if !mod_part.is_empty() {
            for part in mod_part.split('+') {
                match part.trim().to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => modifiers.ctrl = true,
                    "alt" => modifiers.alt = true,
                    "shift" => modifiers.shift = true,
                    "meta" | "super" | "win" => modifiers.meta = true,
                    other => return Err(format!("unknown modifier '{other}' in '{s}'")),
                }
            }
        }
        let key = Key::parse(key_part)?;
        Ok(Self::new(key, modifiers))
    }
}

impl fmt::Display for KeyStroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.ctrl {
            f.write_str("Ctrl+")?;
        }
        if self.modifiers.alt {
            f.write_str("Alt+")?;
        }
        if self.modifiers.shift {
            f.write_str("Shift+")?;
        }
        if self.modifiers.meta {
            f.write_str("Meta+")?;
        }
        write!(f, "{}", self.key)
    }
}

/// Fixed-capacity sequence of up to `MAX_SEQUENCE_LEN` (4) key strokes. Zero-allocation `Copy`.
#[derive(Clone, Copy, Eq)]
pub struct KeySequence {
    len: u8,
    steps: [KeyStroke; MAX_SEQUENCE_LEN],
}

impl PartialEq for KeySequence {
    fn eq(&self, other: &Self) -> bool {
        self.strokes() == other.strokes()
    }
}

impl std::hash::Hash for KeySequence {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.strokes().hash(state);
    }
}

impl PartialOrd for KeySequence {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for KeySequence {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.strokes().cmp(other.strokes())
    }
}

const DUMMY_STROKE: KeyStroke = KeyStroke { modifiers: Modifiers::NONE, key: Key::Escape };

impl Default for KeySequence {
    fn default() -> Self {
        Self::empty()
    }
}

impl KeySequence {
    pub const fn empty() -> Self {
        Self { len: 0, steps: [DUMMY_STROKE; MAX_SEQUENCE_LEN] }
    }

    pub fn from_strokes(strokes: &[KeyStroke]) -> Result<Self, String> {
        if strokes.is_empty() {
            return Err("key sequence cannot be empty".into());
        }
        if strokes.len() > MAX_SEQUENCE_LEN {
            return Err(format!("key sequence length {} exceeds maximum of {MAX_SEQUENCE_LEN}", strokes.len()));
        }
        let mut seq = Self::empty();
        for (i, &s) in strokes.iter().enumerate() {
            seq.steps[i] = s;
        }
        seq.len = strokes.len() as u8;
        Ok(seq)
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err("key sequence cannot be empty".into());
        }
        if trimmed == "," {
            return Self::from_strokes(&[KeyStroke::bare(Key::Char(','))]);
        }
        let mut strokes = [DUMMY_STROKE; MAX_SEQUENCE_LEN];
        let mut count = 0usize;
        for part in trimmed.split(',') {
            if count >= MAX_SEQUENCE_LEN {
                return Err(format!("key sequence '{trimmed}' exceeds maximum of {MAX_SEQUENCE_LEN} presses"));
            }
            strokes[count] = KeyStroke::parse(part)?;
            count += 1;
        }
        Self::from_strokes(&strokes[..count])
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn strokes(&self) -> &[KeyStroke] {
        &self.steps[..self.len as usize]
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn pushed(&self, stroke: KeyStroke) -> Option<Self> {
        let n = self.len as usize;
        if n >= MAX_SEQUENCE_LEN {
            return None;
        }
        let mut next = *self;
        next.steps[n] = stroke;
        next.len += 1;
        Some(next)
    }

    pub fn starts_with(&self, prefix: &Self) -> bool {
        let p = prefix.len as usize;
        let n = self.len as usize;
        p <= n && self.steps[..p] == prefix.steps[..p]
    }

    pub fn is_strict_prefix_of(&self, other: &Self) -> bool {
        self.len < other.len && other.starts_with(self)
    }

    pub fn uses_meta(&self) -> bool {
        self.strokes().iter().any(|s| s.uses_meta())
    }
}

impl fmt::Debug for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeySequence(\"{self}\")")
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, stroke) in self.strokes().iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{stroke}")?;
        }
        Ok(())
    }
}

/// Input key event passed to `Keymap::resolve`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub modifiers: Modifiers,
    /// Character produced by the active keyboard layout, if printable (UIG-073).
    pub text: Option<char>,
}

impl KeyEvent {
    pub fn new(key: Key, modifiers: Modifiers) -> Self {
        Self { key, modifiers, text: None }
    }

    pub fn char(ch: char) -> Self {
        Self { key: Key::Char(ch), modifiers: Modifiers::NONE, text: Some(ch) }
    }

    pub fn with_text(key: Key, modifiers: Modifiers, text: Option<char>) -> Self {
        Self { key, modifiers, text }
    }

    fn to_stroke(self) -> KeyStroke {
        if let Some(ch) = self.text
            && !ch.is_control()
        {
            return KeyStroke::new(Key::Char(ch), self.modifiers);
        }
        KeyStroke::new(self.key, self.modifiers)
    }
}

/// Error returned when a binding cannot be added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    Duplicate {
        sequence: KeySequence,
        existing_command: String,
    },
    PrefixConflict {
        new_sequence: KeySequence,
        existing_sequence: KeySequence,
        existing_command: String,
    },
    BareKeyInTextField {
        sequence: KeySequence,
    },
    InvalidCommand(String),
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate { sequence, existing_command } => {
                write!(f, "key '{sequence}' is already bound to '{existing_command}'")
            }
            Self::PrefixConflict { new_sequence, existing_sequence, existing_command } => {
                write!(
                    f,
                    "key '{new_sequence}' conflicts with existing binding '{existing_sequence}' ({existing_command})"
                )
            }
            Self::BareKeyInTextField { sequence } => {
                write!(f, "unmodified key '{sequence}' cannot be bound in text_field context")
            }
            Self::InvalidCommand(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for BindError {}

/// A pending multi-key sequence returned by `Keymap::resolve`.
#[derive(Clone, Copy)]
pub struct Pending<'a> {
    map: &'a Keymap,
    context: Context,
    prefix: KeySequence,
}

impl<'a> Pending<'a> {
    pub fn prefix(&self) -> KeySequence {
        self.prefix
    }

    /// Possible next key strokes and the command IDs they lead to (or first matching command).
    pub fn next_keys(&self) -> impl Iterator<Item = (KeyStroke, &'a str)> {
        let p_len = self.prefix.len();
        self.map
            .effective
            .range((Bound::Included(&(self.context, self.prefix)), Bound::Unbounded))
            .take_while(move |((ctx, seq), _)| *ctx == self.context && seq.starts_with(&self.prefix))
            .filter_map(move |((_, seq), cmd)| {
                if seq.len() > p_len {
                    Some((seq.strokes()[p_len], cmd.as_str()))
                } else {
                    None
                }
            })
    }
}

impl fmt::Debug for Pending<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").field("prefix", &self.prefix).finish()
    }
}

impl PartialEq for Pending<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.context == other.context && self.prefix == other.prefix
    }
}

/// Result of resolving a key event against a `Keymap`.
#[derive(Debug, PartialEq)]
pub enum Resolve<'a> {
    Command(&'a str),
    Pending(Pending<'a>),
    Nothing,
}

/// Keymap mapping `(Context, KeySequence)` to command IDs, built from a named preset plus overrides.
#[derive(Clone, Debug)]
pub struct Keymap {
    preset_name: String,
    preset_bindings: BTreeMap<(Context, KeySequence), String>,
    overrides_bind: BTreeMap<(Context, KeySequence), String>,
    overrides_unbind: BTreeSet<(Context, KeySequence)>,
    effective: BTreeMap<(Context, KeySequence), String>,
    preset_gestures: BTreeMap<(Context, StrokePattern), String>,
    overrides_gesture_bind: BTreeMap<(Context, StrokePattern), String>,
    overrides_gesture_unbind: BTreeSet<(Context, StrokePattern)>,
    effective_gestures: BTreeMap<(Context, StrokePattern), String>,
    pending: KeySequence,
    pending_context: Option<Context>,
    last_press: Option<Instant>,
    timeout: Option<Duration>,
    generation: u64,
}

static NEXT_KEYMAP_GEN: AtomicU64 = AtomicU64::new(1);

fn next_keymap_gen() -> u64 {
    NEXT_KEYMAP_GEN.fetch_add(1, Ordering::Relaxed)
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new()
    }
}

impl Keymap {
    /// Empty keymap with preset `"custom"`.
    pub fn new() -> Self {
        Self::with_preset("custom", std::iter::empty())
    }

    /// Create a keymap from a named preset and its base bindings.
    pub fn with_preset<I>(preset_name: impl Into<String>, bindings: I) -> Self
    where
        I: IntoIterator<Item = (Context, KeySequence, String)>,
    {
        let mut preset_bindings = BTreeMap::new();
        for (ctx, seq, cmd) in bindings {
            preset_bindings.insert((ctx, seq), cmd);
        }
        let effective = preset_bindings.clone();
        Self {
            preset_name: preset_name.into(),
            preset_bindings,
            overrides_bind: BTreeMap::new(),
            overrides_unbind: BTreeSet::new(),
            effective,
            preset_gestures: BTreeMap::new(),
            overrides_gesture_bind: BTreeMap::new(),
            overrides_gesture_unbind: BTreeSet::new(),
            effective_gestures: BTreeMap::new(),
            pending: KeySequence::empty(),
            pending_context: None,
            last_press: None,
            timeout: None,
            generation: next_keymap_gen(),
        }
    }

    /// Monotonic counter incremented whenever effective bindings change.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn preset_name(&self) -> &str {
        &self.preset_name
    }

    /// Optional sequence timeout; `None` by default (UIG-071: wait without a time-out).
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    pub fn cancel_pending(&mut self) {
        self.pending.clear();
        self.pending_context = None;
        self.last_press = None;
    }

    #[allow(clippy::result_large_err)] // public error enum with KeySequence fields; boxing would break pattern matching
    fn validate_binding(&self, ctx: Context, seq: KeySequence, cmd: &str, allow_duplicate: bool) -> Result<(), BindError> {
        if cmd.trim().is_empty() {
            return Err(BindError::InvalidCommand("command ID cannot be empty".into()));
        }
        if ctx == Context::TextField && seq.strokes().iter().any(|s| s.modifiers.is_unmodified_for_text()) {
            return Err(BindError::BareKeyInTextField { sequence: seq });
        }
        if !allow_duplicate
            && let Some(existing_command) = self.effective.get(&(ctx, seq))
        {
            return Err(BindError::Duplicate {
                sequence: seq,
                existing_command: existing_command.clone(),
            });
        }
        // Check if any existing binding in `ctx` is a strict prefix of `seq`, or `seq` is a strict prefix of it.
        for ((c, existing_seq), existing_cmd) in &self.effective {
            if *c != ctx {
                continue;
            }
            if existing_seq.is_strict_prefix_of(&seq) || seq.is_strict_prefix_of(existing_seq) {
                return Err(BindError::PrefixConflict {
                    new_sequence: seq,
                    existing_sequence: *existing_seq,
                    existing_command: existing_cmd.clone(),
                });
            }
        }
        Ok(())
    }

    fn apply_bind(&mut self, ctx: Context, seq: KeySequence, cmd: String) {
        self.overrides_unbind.remove(&(ctx, seq));
        if self.preset_bindings.get(&(ctx, seq)) == Some(&cmd) {
            self.overrides_bind.remove(&(ctx, seq));
        } else {
            self.overrides_bind.insert((ctx, seq), cmd.clone());
        }
        self.effective.insert((ctx, seq), cmd);
        self.generation = next_keymap_gen();
    }

    /// Bind `(ctx, seq)` to `cmd` as a preset/base default binding (not a user override).
    ///
    /// Does nothing if `(ctx, seq)` is already bound or prefix-conflicts in `effective`.
    pub fn bind_default(&mut self, ctx: Context, seq: KeySequence, cmd: impl Into<String>) {
        let cmd = cmd.into();
        if self.validate_binding(ctx, seq, &cmd, false).is_err() {
            return;
        }
        self.preset_bindings.insert((ctx, seq), cmd.clone());
        if !self.overrides_unbind.contains(&(ctx, seq))
            && !self.overrides_bind.contains_key(&(ctx, seq))
        {
            self.effective.insert((ctx, seq), cmd);
            self.generation = next_keymap_gen();
        }
    }

    /// Bind `(ctx, seq)` to `cmd`. Refuses duplicates and prefix conflicts (UIG-070).
    #[allow(clippy::result_large_err)] // public error enum with KeySequence fields; boxing would break pattern matching
    pub fn bind(&mut self, ctx: Context, seq: KeySequence, cmd: impl Into<String>) -> Result<(), BindError> {
        let cmd = cmd.into();
        self.validate_binding(ctx, seq, &cmd, false)?;
        self.apply_bind(ctx, seq, cmd);
        Ok(())
    }

    /// Bind `(ctx, seq)` to `cmd`, replacing any existing binding on `(ctx, seq)` while still refusing prefix conflicts.
    #[allow(clippy::result_large_err)] // public error enum with KeySequence fields; boxing would break pattern matching
    pub fn rebind(&mut self, ctx: Context, seq: KeySequence, cmd: impl Into<String>) -> Result<(), BindError> {
        let cmd = cmd.into();
        self.validate_binding(ctx, seq, &cmd, true)?;
        self.apply_bind(ctx, seq, cmd);
        Ok(())
    }

    /// Remove the binding for `(ctx, seq)`. Returns `true` if one existed.
    pub fn unbind(&mut self, ctx: Context, seq: KeySequence) -> bool {
        let existed = self.effective.remove(&(ctx, seq)).is_some();
        if existed {
            self.overrides_bind.remove(&(ctx, seq));
            if self.preset_bindings.contains_key(&(ctx, seq)) {
                self.overrides_unbind.insert((ctx, seq));
            }
            self.generation = next_keymap_gen();
        }
        existed
    }

    /// Remove all bindings for `cmd` in `ctx`. Returns the number removed.
    pub fn unbind_command(&mut self, ctx: Context, cmd: &str) -> usize {
        let keys: Vec<KeySequence> = self
            .effective
            .iter()
            .filter(|((c, _), v)| *c == ctx && v.as_str() == cmd)
            .map(|((_, seq), _)| *seq)
            .collect();
        let count = keys.len();
        for seq in keys {
            self.unbind(ctx, seq);
        }
        count
    }

    fn rebuild_effective(&mut self) {
        self.effective = self.preset_bindings.clone();
        for key in &self.overrides_unbind {
            self.effective.remove(key);
        }
        for ((ctx, seq), cmd) in &self.overrides_bind {
            let conflicting: Vec<KeySequence> = self
                .effective
                .keys()
                .filter(|(c, existing_seq)| {
                    *c == *ctx
                        && (existing_seq.is_strict_prefix_of(seq) || seq.is_strict_prefix_of(existing_seq))
                })
                .map(|(_, s)| *s)
                .collect();
            for s in conflicting {
                self.effective.remove(&(*ctx, s));
            }
            self.effective.insert((*ctx, *seq), cmd.clone());
        }
        self.generation = next_keymap_gen();
    }

    /// Reset all user overrides for `cmd` back to the active preset's bindings (UIG-137).
    ///
    /// Clears user bindings to `cmd`, user unbinds of `cmd`'s preset keys, and any user
    /// bindings that sit on or prefix-conflict with `cmd`'s preset keys.
    /// Returns the number of user overrides (custom bindings or unbinds) cleared.
    pub fn reset_command(&mut self, cmd: &str) -> usize {
        let preset_keys: Vec<(Context, KeySequence)> = self
            .preset_bindings
            .iter()
            .filter(|(_, v)| v.as_str() == cmd)
            .map(|(k, _)| *k)
            .collect();
        let bind_keys: Vec<(Context, KeySequence)> = self
            .overrides_bind
            .iter()
            .filter(|((ctx, seq), v)| {
                v.as_str() == cmd
                    || preset_keys.iter().any(|(p_ctx, p_seq)| {
                        p_ctx == ctx
                            && (seq == p_seq
                                || seq.is_strict_prefix_of(p_seq)
                                || p_seq.is_strict_prefix_of(seq))
                    })
            })
            .map(|(k, _)| *k)
            .collect();
        let unbind_keys: Vec<(Context, KeySequence)> = self
            .overrides_unbind
            .iter()
            .filter(|k| self.preset_bindings.get(k).map(String::as_str) == Some(cmd))
            .copied()
            .collect();
        let cleared = bind_keys.len() + unbind_keys.len();
        if cleared == 0 {
            return 0;
        }
        for k in bind_keys {
            self.overrides_bind.remove(&k);
        }
        for k in unbind_keys {
            self.overrides_unbind.remove(&k);
        }
        self.rebuild_effective();
        cleared
    }

    /// Reset all user overrides (bindings and unbinds) back to the active preset (UIG-137).
    ///
    /// Returns the number of user overrides cleared.
    pub fn reset_all(&mut self) -> usize {
        let cleared = self.overrides_bind.len()
            + self.overrides_unbind.len()
            + self.overrides_gesture_bind.len()
            + self.overrides_gesture_unbind.len();
        if cleared == 0 {
            return 0;
        }
        self.overrides_bind.clear();
        self.overrides_unbind.clear();
        self.effective = self.preset_bindings.clone();
        self.overrides_gesture_bind.clear();
        self.overrides_gesture_unbind.clear();
        self.effective_gestures = self.preset_gestures.clone();
        self.generation = next_keymap_gen();
        cleared
    }

    /// Bind `(ctx, pattern)` to `cmd` as a preset/base default gesture (not a user override).
    pub fn bind_gesture_default(
        &mut self,
        ctx: Context,
        pattern: StrokePattern,
        cmd: impl Into<String>,
    ) {
        let cmd = cmd.into();
        if cmd.trim().is_empty() || self.effective_gestures.contains_key(&(ctx, pattern.clone())) {
            return;
        }
        self.preset_gestures.insert((ctx, pattern.clone()), cmd.clone());
        if !self.overrides_gesture_unbind.contains(&(ctx, pattern.clone()))
            && !self.overrides_gesture_bind.contains_key(&(ctx, pattern.clone()))
        {
            self.effective_gestures.insert((ctx, pattern), cmd);
            self.generation = next_keymap_gen();
        }
    }

    /// Bind `(ctx, pattern)` to `cmd` as a user override.
    #[allow(clippy::result_large_err)]
    pub fn bind_gesture(
        &mut self,
        ctx: Context,
        pattern: StrokePattern,
        cmd: impl Into<String>,
    ) -> Result<(), BindError> {
        let cmd = cmd.into();
        if cmd.trim().is_empty() {
            return Err(BindError::InvalidCommand("command ID cannot be empty".into()));
        }
        self.overrides_gesture_unbind.remove(&(ctx, pattern.clone()));
        if self.preset_gestures.get(&(ctx, pattern.clone())) == Some(&cmd) {
            self.overrides_gesture_bind.remove(&(ctx, pattern.clone()));
        } else {
            self.overrides_gesture_bind.insert((ctx, pattern.clone()), cmd.clone());
        }
        self.effective_gestures.insert((ctx, pattern), cmd);
        self.generation = next_keymap_gen();
        Ok(())
    }

    /// Remove any gesture binding for `(ctx, pattern)`. Returns `true` if a binding existed.
    pub fn unbind_gesture(&mut self, ctx: Context, pattern: StrokePattern) -> bool {
        let key = (ctx, pattern);
        let existed = self.effective_gestures.remove(&key).is_some();
        self.overrides_gesture_bind.remove(&key);
        if self.preset_gestures.contains_key(&key) {
            self.overrides_gesture_unbind.insert(key);
        }
        if existed {
            self.generation = next_keymap_gen();
        }
        existed
    }

    /// Resolve a recognised mouse stroke `pattern` in `context` to a bound command ID.
    pub fn resolve_gesture(&self, pattern: &StrokePattern, context: Context) -> Option<&str> {
        self.effective_gestures
            .get(&(context, pattern.clone()))
            .map(String::as_str)
    }

    /// All gesture patterns bound to `cmd` in `ctx`.
    pub fn gesture_bindings_for(&self, ctx: Context, cmd: &str) -> Vec<StrokePattern> {
        self.effective_gestures
            .iter()
            .filter(|((c, _), v)| *c == ctx && v.as_str() == cmd)
            .map(|((_, pat), _)| pat.clone())
            .collect()
    }

    /// Iterate over all effective gesture bindings `(context, pattern, command_id)`.
    pub fn effective_gesture_bindings(&self) -> impl Iterator<Item = (Context, &StrokePattern, &str)> {
        self.effective_gestures
            .iter()
            .map(|((ctx, pat), cmd)| (*ctx, pat, cmd.as_str()))
    }

    /// All sequences bound to `cmd` in `ctx`.
    pub fn bindings_for(&self, ctx: Context, cmd: &str) -> Vec<KeySequence> {
        self.effective
            .iter()
            .filter(|((c, _), v)| *c == ctx && v.as_str() == cmd)
            .map(|((_, seq), _)| *seq)
            .collect()
    }

    /// Iterate over all effective bindings `(context, sequence, command_id)` in deterministic order.
    pub fn effective_bindings(&self) -> impl Iterator<Item = (Context, KeySequence, &str)> {
        self.effective.iter().map(|((ctx, seq), cmd)| (*ctx, *seq, cmd.as_str()))
    }

    /// Iterate over all preset/base bindings `(context, sequence, command_id)` in deterministic order.
    pub fn preset_bindings(&self) -> impl Iterator<Item = (Context, KeySequence, &str)> {
        self.preset_bindings.iter().map(|((ctx, seq), cmd)| (*ctx, *seq, cmd.as_str()))
    }

    /// Iterate over all user override bindings `(context, sequence, command_id)` in deterministic order.
    pub fn override_bindings(&self) -> impl Iterator<Item = (Context, KeySequence, &str)> {
        self.overrides_bind.iter().map(|((ctx, seq), cmd)| (*ctx, *seq, cmd.as_str()))
    }

    /// Iterate over all user unbind overrides `(context, sequence)` in deterministic order.
    pub fn override_unbinds(&self) -> impl Iterator<Item = (Context, KeySequence)> + '_ {
        self.overrides_unbind.iter().copied()
    }

    /// Look up the command bound to `(ctx, seq)` in the effective map.
    pub fn get_effective(&self, ctx: Context, seq: KeySequence) -> Option<&str> {
        self.effective.get(&(ctx, seq)).map(String::as_str)
    }

    /// Context of the active pending multi-key sequence, if any.
    pub fn pending_context(&self) -> Option<Context> {
        if self.pending.is_empty() {
            None
        } else {
            self.pending_context
        }
    }

    /// Resolve a key event in `context` at the current time. Allocation-free.
    pub fn resolve(&mut self, event: KeyEvent, context: Context) -> Resolve<'_> {
        let now = if self.timeout.is_some() { Instant::now() } else { return self.resolve_inner(event, context, None) };
        self.resolve_inner(event, context, Some(now))
    }

    /// Resolve a key event in `context` at an explicit timestamp `now`. Allocation-free.
    pub fn resolve_at(&mut self, event: KeyEvent, context: Context, now: Instant) -> Resolve<'_> {
        self.resolve_inner(event, context, Some(now))
    }

    fn resolve_inner(&mut self, event: KeyEvent, context: Context, now: Option<Instant>) -> Resolve<'_> {
        if let (Some(timeout), Some(last), Some(now)) = (self.timeout, self.last_press, now)
            && now.saturating_duration_since(last) > timeout
        {
            self.cancel_pending();
        }

        // Unmodified keys (and Shift+char typing) never trigger shortcuts in a text field (UIG-072).
        if context == Context::TextField && event.modifiers.is_unmodified_for_text() {
            if !self.pending.is_empty() {
                self.cancel_pending();
            }
            return Resolve::Nothing;
        }

        let stroke = event.to_stroke();
        if stroke.key == Key::Escape && stroke.modifiers.is_empty() && !self.pending.is_empty() {
            self.cancel_pending();
            return Resolve::Nothing;
        }

        if self.pending_context != Some(context) {
            self.pending.clear();
            self.pending_context = Some(context);
        }

        let candidate = match self.pending.pushed(stroke) {
            Some(seq) => seq,
            None => {
                self.pending.clear();
                match KeySequence::empty().pushed(stroke) {
                    Some(seq) => seq,
                    None => return Resolve::Nothing,
                }
            }
        };

        if self.effective.contains_key(&(context, candidate)) {
            self.pending.clear();
            self.last_press = None;
            return Resolve::Command(self.effective[&(context, candidate)].as_str());
        }

        let has_longer = self
            .effective
            .range((Bound::Included(&(context, candidate)), Bound::Unbounded))
            .take_while(|((c, seq), _)| *c == context && seq.starts_with(&candidate))
            .any(|((_, seq), _)| seq.len() > candidate.len());

        if has_longer {
            self.pending = candidate;
            self.last_press = now;
            Resolve::Pending(Pending { map: self, context, prefix: candidate })
        } else {
            self.cancel_pending();
            Resolve::Nothing
        }
    }

    /// Serialize the keymap (preset name and user overrides) to text.
    ///
    /// Unbinds are written before binds so that replacing a preset binding with a
    /// sequence that would otherwise prefix-conflict with it reloads cleanly.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("# ticad keymap\n");
        out.push_str(&format!("preset {}\n", self.preset_name));
        for (ctx, seq) in &self.overrides_unbind {
            out.push_str(&format!("unbind {} \"{}\"\n", ctx, escape_quoted(&seq.to_string())));
        }
        for ((ctx, seq), cmd) in &self.overrides_bind {
            out.push_str(&format!("bind {} \"{}\" {}\n", ctx, escape_quoted(&seq.to_string()), cmd));
        }
        for (ctx, pat) in &self.overrides_gesture_unbind {
            out.push_str(&format!(
                "unbind_gesture {} \"{}\"\n",
                ctx,
                escape_quoted(&pat.to_string())
            ));
        }
        for ((ctx, pat), cmd) in &self.overrides_gesture_bind {
            out.push_str(&format!(
                "bind_gesture {} \"{}\" {}\n",
                ctx,
                escape_quoted(&pat.to_string()),
                cmd
            ));
        }
        out
    }

    /// Parse a keymap from text (using an empty base for the named preset; use `from_text_with_preset`
    /// when resolving against a shipped preset's base bindings).
    pub fn from_text(text: &str) -> Result<Self, String> {
        Self::from_text_with_preset(text, |_| Vec::new())
    }

    /// Parse a keymap from text, resolving `preset <name>` via `preset_loader`.
    pub fn from_text_with_preset<F>(text: &str, preset_loader: F) -> Result<Self, String>
    where
        F: FnOnce(&str) -> Vec<(Context, KeySequence, String)>,
    {
        let entries = parse_text_entries(text)?;
        let mut preset_name = String::from("custom");
        for entry in &entries {
            if let TextEntry::Preset(name) = entry {
                preset_name = name.clone();
            }
        }

        let base = preset_loader(&preset_name);
        let mut km = Self::with_preset(preset_name, base);
        // Apply all unbinds before binds so a user override that replaces a preset
        // binding with a longer/shorter sequence does not hit a transient prefix conflict.
        for entry in &entries {
            match entry {
                TextEntry::Unbind(ctx, seq) => {
                    km.unbind(*ctx, *seq);
                }
                TextEntry::UnbindGesture(ctx, pat) => {
                    km.unbind_gesture(*ctx, pat.clone());
                }
                _ => {}
            }
        }
        for entry in entries {
            match entry {
                TextEntry::Bind(ctx, seq, cmd) => {
                    km.rebind(ctx, seq, cmd).map_err(|e| e.to_string())?;
                }
                TextEntry::BindGesture(ctx, pat, cmd) => {
                    km.bind_gesture(ctx, pat, cmd).map_err(|e| e.to_string())?;
                }
                _ => {}
            }
        }
        Ok(km)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, self.to_text()).map_err(|e| format!("failed to write keymap '{}': {e}", path.display()))
    }

    /// Load a keymap from a file.
    ///
    /// Note: this uses [`Self::from_text`] with an empty preset base, so a saved keymap
    /// that names a preset loses that preset's base bindings until a preset loader is
    /// wired in via [`Self::from_text_with_preset`].
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("failed to read keymap '{}': {e}", path.display()))?;
        Self::from_text(&text)
    }
}

pub(crate) enum TextEntry {
    Preset(String),
    Bind(Context, KeySequence, String),
    Unbind(Context, KeySequence),
    BindGesture(Context, StrokePattern, String),
    UnbindGesture(Context, StrokePattern),
}

pub(crate) fn parse_text_entries(text: &str) -> Result<Vec<TextEntry>, String> {
    let mut entries = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let tokens = tokenize_line(line).map_err(|e| format!("line {}: {e}", line_no + 1))?;
        if tokens.is_empty() {
            continue;
        }
        match tokens[0].as_str() {
            "preset" => {
                if tokens.len() != 2 {
                    return Err(format!("line {}: expected 'preset <name>'", line_no + 1));
                }
                entries.push(TextEntry::Preset(tokens[1].clone()));
            }
            "bind" => {
                if tokens.len() < 4 {
                    return Err(format!("line {}: expected 'bind <context> <sequence> <command>'", line_no + 1));
                }
                let ctx = Context::parse(&tokens[1]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let seq = KeySequence::parse(&tokens[2]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let cmd = if tokens.len() == 4 { tokens[3].clone() } else { tokens[3..].join(" ") };
                entries.push(TextEntry::Bind(ctx, seq, cmd));
            }
            "unbind" => {
                if tokens.len() != 3 {
                    return Err(format!("line {}: expected 'unbind <context> <sequence>'", line_no + 1));
                }
                let ctx = Context::parse(&tokens[1]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let seq = KeySequence::parse(&tokens[2]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                entries.push(TextEntry::Unbind(ctx, seq));
            }
            "bind_gesture" => {
                if tokens.len() < 4 {
                    return Err(format!(
                        "line {}: expected 'bind_gesture <context> <pattern> <command>'",
                        line_no + 1
                    ));
                }
                let ctx = Context::parse(&tokens[1]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let pat = StrokePattern::parse(&tokens[2]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let cmd = if tokens.len() == 4 { tokens[3].clone() } else { tokens[3..].join(" ") };
                entries.push(TextEntry::BindGesture(ctx, pat, cmd));
            }
            "unbind_gesture" => {
                if tokens.len() != 3 {
                    return Err(format!(
                        "line {}: expected 'unbind_gesture <context> <pattern>'",
                        line_no + 1
                    ));
                }
                let ctx = Context::parse(&tokens[1]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                let pat = StrokePattern::parse(&tokens[2]).map_err(|e| format!("line {}: {e}", line_no + 1))?;
                entries.push(TextEntry::UnbindGesture(ctx, pat));
            }
            other => return Err(format!("line {}: unknown directive '{other}'", line_no + 1)),
        }
    }
    Ok(entries)
}

pub(crate) fn escape_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out
}

fn tokenize_line(line: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '#' {
            break;
        }
        if ch == '"' {
            chars.next();
            let mut tok = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '"' {
                    closed = true;
                    break;
                }
                if c == '\\' {
                    let esc = chars.next().ok_or_else(|| "unterminated escape".to_string())?;
                    tok.push(esc);
                } else {
                    tok.push(c);
                }
            }
            if !closed {
                return Err("unterminated quoted string".into());
            }
            tokens.push(tok);
        } else {
            let mut tok = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                tok.push(c);
                chars.next();
            }
            tokens.push(tok);
        }
    }
    Ok(tokens)
}

/// Shared, thread-safe handle to the registry's `Keymap`.
#[derive(Clone, Debug, Default)]
pub struct KeymapHandle(Arc<Mutex<Keymap>>);

impl KeymapHandle {
    pub fn lock(&self) -> MutexGuard<'_, Keymap> {
        self.0.lock().unwrap()
    }
}

/// Register `keys.bind` and `keys.unbind` in the command registry.
///
/// Note: `keys.bind` validates that the command ID is non-empty, not that it is already
/// registered in `Registry` (command handlers do not hold a `Registry` reference, and
/// plugin commands may be registered later).
pub fn register(r: &mut Registry) -> Result<(), String> {
    let keymap = r.keymap();

    let mut bind_cmd = CommandSpec::new("keys.bind", "Bind key");
    bind_cmd.description = "Bind a key or multi-key sequence in a context to a command.".into();
    bind_cmd.keywords = vec!["key".into(), "hotkey".into(), "shortcut".into(), "bind".into(), "keymap".into()];
    bind_cmd.menu = Some("Edit/Keyboard shortcuts/Bind".into());
    bind_cmd.example = Some("keys.bind command=view.toggle_units key=Q".into());
    bind_cmd.read_only = true;
    bind_cmd.params = vec![
        ParamSpec::required("command", ParamType::Text),
        ParamSpec::required("key", ParamType::Text),
        ParamSpec::optional("context", ParamType::Text, Value::Text("canvas".into())),
    ];
    let km_bind = keymap.clone();
    r.register(
        bind_cmd,
        Box::new(move |_, p| {
            let cmd = p.str("command").unwrap_or_default();
            let key_str = p.str("key").unwrap_or_default();
            let ctx_str = p.str("context").unwrap_or("canvas");
            let ctx = match Context::parse(ctx_str) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("keys.bind: {e}")),
            };
            let seq = match KeySequence::parse(key_str) {
                Ok(s) => s,
                Err(e) => return Reply::error(format!("keys.bind: {e}")),
            };
            match km_bind.lock().bind(ctx, seq, cmd) {
                Ok(()) => Reply::text(format!("bound {seq} ({ctx}) -> {cmd}")),
                Err(e) => Reply::error(format!("keys.bind: {e}")),
            }
        }),
    )?;

    let mut unbind_cmd = CommandSpec::new("keys.unbind", "Unbind key");
    unbind_cmd.description = "Remove a key binding or all bindings for a command in a context.".into();
    unbind_cmd.keywords = vec!["key".into(), "hotkey".into(), "shortcut".into(), "unbind".into(), "keymap".into()];
    unbind_cmd.menu = Some("Edit/Keyboard shortcuts/Unbind".into());
    unbind_cmd.example = Some("keys.unbind key=Q".into());
    unbind_cmd.read_only = true;
    unbind_cmd.params = vec![
        ParamSpec::optional_keep("key", ParamType::Text),
        ParamSpec::optional_keep("command", ParamType::Text),
        ParamSpec::optional("context", ParamType::Text, Value::Text("canvas".into())),
    ];
    r.register(
        unbind_cmd,
        Box::new(move |_, p| {
            let ctx_str = p.str("context").unwrap_or("canvas");
            let ctx = match Context::parse(ctx_str) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("keys.unbind: {e}")),
            };
            if let Some(key_str) = p.str("key") {
                let seq = match KeySequence::parse(key_str) {
                    Ok(s) => s,
                    Err(e) => return Reply::error(format!("keys.unbind: {e}")),
                };
                if keymap.lock().unbind(ctx, seq) {
                    Reply::text(format!("unbound {seq} ({ctx})"))
                } else {
                    Reply::error(format!("keys.unbind: '{seq}' is not bound in {ctx}"))
                }
            } else if let Some(cmd) = p.str("command") {
                let n = keymap.lock().unbind_command(ctx, cmd);
                if n > 0 {
                    Reply::text(format!("unbound {n} binding(s) for {cmd} ({ctx})"))
                } else {
                    Reply::error(format!("keys.unbind: '{cmd}' has no bindings in {ctx}"))
                }
            } else {
                Reply::error("keys.unbind: specify key or command")
            }
        }),
    )?;

    Ok(())
}
