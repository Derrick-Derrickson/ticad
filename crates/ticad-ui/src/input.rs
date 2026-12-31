//! Window and canvas input routing: keymap resolution, focus-context gating,
//! status-bar pending sequences (UIG-071/072), and press-time stamped canvas events (UIG-140).

use std::sync::Arc;

use ticad_core::Snapshot;
use ticad_edit::keymap::{Context, Key as KmKey, KeyEvent, Modifiers as KmModifiers, Pending, Resolve};
use ticad_edit::snap::{SnapContext, SnapKind};
use ticad_edit::state::CursorState;
use ticad_edit::tool::{Input, Key as ToolKey, Modifiers as ToolModifiers, MouseButton};
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_edit::view_pan::{MousePanMap, WheelAction};
use ticad_edit::Registry;
use ticad_engine::command::Params;

use crate::app::ShellState;

/// Snapshot and view transform captured when an input event was aimed at the canvas (UIG-140).
#[derive(Clone)]
pub struct AimedState {
    pub snapshot: Option<Arc<Snapshot>>,
    pub view: ViewState,
    pub canvas_rect: Option<egui::Rect>,
    pub pre_stamped: bool,
}

/// Pointer or wheel event stamped with the board state and view it was aimed at.
#[derive(Clone)]
pub enum StampedCanvasEvent {
    PointerMoved {
        pos: egui::Pos2,
        aimed: AimedState,
    },
    PointerButton {
        pos: egui::Pos2,
        button: egui::PointerButton,
        pressed: bool,
        modifiers: egui::Modifiers,
        aimed: AimedState,
    },
    MouseWheel {
        unit: egui::MouseWheelUnit,
        delta: egui::Vec2,
        source: egui::MouseWheelSource,
        modifiers: egui::Modifiers,
        hover_pos: Option<egui::Pos2>,
        aimed: AimedState,
    },
    PinchZoom {
        factor: f32,
        hover_pos: Option<egui::Pos2>,
        aimed: AimedState,
    },
}

impl StampedCanvasEvent {
    /// True if this stamped event corresponds to `ev` from egui's raw input queue.
    fn matches_egui(&self, ev: &egui::Event) -> bool {
        match (self, ev) {
            (Self::PointerMoved { pos, .. }, egui::Event::PointerMoved(p)) => *pos == *p,
            (
                Self::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                    ..
                },
                egui::Event::PointerButton {
                    pos: p,
                    button: b,
                    pressed: pr,
                    modifiers: m,
                },
            ) => *pos == *p && *button == *b && *pressed == *pr && *modifiers == *m,
            (
                Self::MouseWheel {
                    unit,
                    delta,
                    source,
                    modifiers,
                    ..
                },
                egui::Event::MouseWheel {
                    unit: u,
                    delta: d,
                    source: s,
                    modifiers: m,
                    ..
                },
            ) => *unit == *u && *delta == *d && *source == *s && *modifiers == *m,
            (Self::PinchZoom { factor, .. }, egui::Event::Zoom(z)) => *factor == *z,
            _ => false,
        }
    }

    fn aimed(&self) -> &AimedState {
        match self {
            Self::PointerMoved { aimed, .. }
            | Self::PointerButton { aimed, .. }
            | Self::MouseWheel { aimed, .. }
            | Self::PinchZoom { aimed, .. } => aimed,
        }
    }
}

/// Queue of press-time stamped canvas events for the next frame.
#[derive(Default)]
pub struct InputRouter {
    stamped: Vec<StampedCanvasEvent>,
}

impl InputRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stamp a pointer or wheel event with the current snapshot and view transform.
    /// Returns `true` if the event was stamped and queued.
    pub fn stamp_event(
        &mut self,
        event: &egui::Event,
        snapshot: Option<Arc<Snapshot>>,
        view: ViewState,
        canvas_rect: Option<egui::Rect>,
        hover_pos: Option<egui::Pos2>,
    ) -> bool {
        let aimed = AimedState {
            snapshot,
            view,
            canvas_rect,
            pre_stamped: true,
        };
        match event {
            egui::Event::PointerMoved(pos) => {
                self.stamped.push(StampedCanvasEvent::PointerMoved {
                    pos: *pos,
                    aimed,
                });
                true
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                self.stamped.push(StampedCanvasEvent::PointerButton {
                    pos: *pos,
                    button: *button,
                    pressed: *pressed,
                    modifiers: *modifiers,
                    aimed,
                });
                true
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                source,
                modifiers,
                ..
            } => {
                self.stamped.push(StampedCanvasEvent::MouseWheel {
                    unit: *unit,
                    delta: *delta,
                    source: *source,
                    modifiers: *modifiers,
                    hover_pos,
                    aimed,
                });
                true
            }
            egui::Event::Zoom(factor) => {
                self.stamped.push(StampedCanvasEvent::PinchZoom {
                    factor: *factor,
                    hover_pos,
                    aimed,
                });
                true
            }
            _ => false,
        }
    }

    pub fn has_stamped_events(&self) -> bool {
        !self.stamped.is_empty()
    }

    /// Return the stamped [`AimedState`] for the most recent pre-stamped pointer event, if any.
    pub fn latest_stamped_pointer_aimed(&self) -> Option<&AimedState> {
        self.stamped.iter().rev().find_map(|ev| match ev {
            StampedCanvasEvent::PointerMoved { aimed, .. }
            | StampedCanvasEvent::PointerButton { aimed, .. } => Some(aimed),
            StampedCanvasEvent::MouseWheel { .. } | StampedCanvasEvent::PinchZoom { .. } => None,
        })
    }

    pub fn take_stamped_events(&mut self) -> Vec<StampedCanvasEvent> {
        std::mem::take(&mut self.stamped)
    }

    pub fn clear(&mut self) {
        self.stamped.clear();
    }
}

/// Seed `CommandSpec::bindings` from `reg` into `reg.keymap()` under `Context::Canvas`
/// as default (preset) bindings without creating user overrides.
pub fn seed_default_bindings(reg: &Registry) {
    let km_handle = reg.keymap();
    let mut km = km_handle.lock();
    for spec in reg.iter() {
        for binding in &spec.bindings {
            if let Ok(seq) = ticad_edit::keymap::KeySequence::parse(binding) {
                km.bind_default(Context::Canvas, seq, &spec.id);
            }
        }
    }
}

/// Determine the keymap [`Context`] from current egui focus state (UIG-072).
pub fn focus_context(ctx: &egui::Context, canvas_id: Option<egui::Id>) -> Context {
    let focused = ctx.memory(|m| m.focused());
    if focused.is_some_and(|fid| egui::TextEdit::load_state(ctx, fid).is_some()) {
        return Context::TextField;
    }
    match focused {
        Some(fid) if Some(fid) != canvas_id => Context::Panel,
        _ => Context::Canvas,
    }
}

pub(crate) fn map_km_modifiers(m: egui::Modifiers) -> KmModifiers {
    KmModifiers {
        ctrl: m.ctrl || m.mac_cmd,
        shift: m.shift,
        alt: m.alt,
        meta: false,
    }
}

pub fn map_tool_modifiers(m: egui::Modifiers) -> ToolModifiers {
    ToolModifiers {
        shift: m.shift,
        ctrl: m.ctrl || m.mac_cmd,
        alt: m.alt,
    }
}

/// Map an egui key into a tool [`ToolKey`] for canvas tool dispatch.
pub fn map_tool_key(k: egui::Key) -> Option<ToolKey> {
    match k {
        egui::Key::Escape => Some(ToolKey::Escape),
        egui::Key::Enter => Some(ToolKey::Enter),
        egui::Key::Backspace => Some(ToolKey::Backspace),
        egui::Key::Delete => Some(ToolKey::Delete),
        egui::Key::Tab => Some(ToolKey::Tab),
        egui::Key::ArrowUp => Some(ToolKey::Up),
        egui::Key::ArrowDown => Some(ToolKey::Down),
        egui::Key::ArrowLeft => Some(ToolKey::Left),
        egui::Key::ArrowRight => Some(ToolKey::Right),
        egui::Key::A => Some(ToolKey::Char('a')),
        egui::Key::B => Some(ToolKey::Char('b')),
        egui::Key::C => Some(ToolKey::Char('c')),
        egui::Key::D => Some(ToolKey::Char('d')),
        egui::Key::E => Some(ToolKey::Char('e')),
        egui::Key::F => Some(ToolKey::Char('f')),
        egui::Key::G => Some(ToolKey::Char('g')),
        egui::Key::H => Some(ToolKey::Char('h')),
        egui::Key::I => Some(ToolKey::Char('i')),
        egui::Key::J => Some(ToolKey::Char('j')),
        egui::Key::K => Some(ToolKey::Char('k')),
        egui::Key::L => Some(ToolKey::Char('l')),
        egui::Key::M => Some(ToolKey::Char('m')),
        egui::Key::N => Some(ToolKey::Char('n')),
        egui::Key::O => Some(ToolKey::Char('o')),
        egui::Key::P => Some(ToolKey::Char('p')),
        egui::Key::Q => Some(ToolKey::Char('q')),
        egui::Key::R => Some(ToolKey::Char('r')),
        egui::Key::S => Some(ToolKey::Char('s')),
        egui::Key::T => Some(ToolKey::Char('t')),
        egui::Key::U => Some(ToolKey::Char('u')),
        egui::Key::V => Some(ToolKey::Char('v')),
        egui::Key::W => Some(ToolKey::Char('w')),
        egui::Key::X => Some(ToolKey::Char('x')),
        egui::Key::Y => Some(ToolKey::Char('y')),
        egui::Key::Z => Some(ToolKey::Char('z')),
        egui::Key::Slash => Some(ToolKey::Char('/')),
        egui::Key::Period => Some(ToolKey::Char('.')),
        _ => None,
    }
}

pub(crate) fn map_km_key(k: egui::Key) -> Option<KmKey> {
    match k {
        egui::Key::A => Some(KmKey::Char('a')),
        egui::Key::B => Some(KmKey::Char('b')),
        egui::Key::C => Some(KmKey::Char('c')),
        egui::Key::D => Some(KmKey::Char('d')),
        egui::Key::E => Some(KmKey::Char('e')),
        egui::Key::F => Some(KmKey::Char('f')),
        egui::Key::G => Some(KmKey::Char('g')),
        egui::Key::H => Some(KmKey::Char('h')),
        egui::Key::I => Some(KmKey::Char('i')),
        egui::Key::J => Some(KmKey::Char('j')),
        egui::Key::K => Some(KmKey::Char('k')),
        egui::Key::L => Some(KmKey::Char('l')),
        egui::Key::M => Some(KmKey::Char('m')),
        egui::Key::N => Some(KmKey::Char('n')),
        egui::Key::O => Some(KmKey::Char('o')),
        egui::Key::P => Some(KmKey::Char('p')),
        egui::Key::Q => Some(KmKey::Char('q')),
        egui::Key::R => Some(KmKey::Char('r')),
        egui::Key::S => Some(KmKey::Char('s')),
        egui::Key::T => Some(KmKey::Char('t')),
        egui::Key::U => Some(KmKey::Char('u')),
        egui::Key::V => Some(KmKey::Char('v')),
        egui::Key::W => Some(KmKey::Char('w')),
        egui::Key::X => Some(KmKey::Char('x')),
        egui::Key::Y => Some(KmKey::Char('y')),
        egui::Key::Z => Some(KmKey::Char('z')),
        egui::Key::Num0 => Some(KmKey::Char('0')),
        egui::Key::Num1 => Some(KmKey::Char('1')),
        egui::Key::Num2 => Some(KmKey::Char('2')),
        egui::Key::Num3 => Some(KmKey::Char('3')),
        egui::Key::Num4 => Some(KmKey::Char('4')),
        egui::Key::Num5 => Some(KmKey::Char('5')),
        egui::Key::Num6 => Some(KmKey::Char('6')),
        egui::Key::Num7 => Some(KmKey::Char('7')),
        egui::Key::Num8 => Some(KmKey::Char('8')),
        egui::Key::Num9 => Some(KmKey::Char('9')),
        egui::Key::Plus => Some(KmKey::Char('+')),
        egui::Key::Equals => Some(KmKey::Char('=')),
        egui::Key::Minus => Some(KmKey::Char('-')),
        egui::Key::OpenBracket => Some(KmKey::Char('[')),
        egui::Key::CloseBracket => Some(KmKey::Char(']')),
        egui::Key::Slash => Some(KmKey::Char('/')),
        egui::Key::Period => Some(KmKey::Char('.')),
        egui::Key::Comma => Some(KmKey::Char(',')),
        egui::Key::Semicolon => Some(KmKey::Char(';')),
        egui::Key::Backslash => Some(KmKey::Char('\\')),
        egui::Key::Quote => Some(KmKey::Char('\'')),
        egui::Key::Backtick => Some(KmKey::Char('`')),
        egui::Key::Space => Some(KmKey::Space),
        egui::Key::Escape => Some(KmKey::Escape),
        egui::Key::Enter => Some(KmKey::Enter),
        egui::Key::Tab => Some(KmKey::Tab),
        egui::Key::Backspace => Some(KmKey::Backspace),
        egui::Key::Delete => Some(KmKey::Delete),
        egui::Key::Insert => Some(KmKey::Insert),
        egui::Key::Home => Some(KmKey::Home),
        egui::Key::End => Some(KmKey::End),
        egui::Key::PageUp => Some(KmKey::PageUp),
        egui::Key::PageDown => Some(KmKey::PageDown),
        egui::Key::ArrowUp => Some(KmKey::Up),
        egui::Key::ArrowDown => Some(KmKey::Down),
        egui::Key::ArrowLeft => Some(KmKey::Left),
        egui::Key::ArrowRight => Some(KmKey::Right),
        egui::Key::F1 => Some(KmKey::F(1)),
        egui::Key::F2 => Some(KmKey::F(2)),
        egui::Key::F3 => Some(KmKey::F(3)),
        egui::Key::F4 => Some(KmKey::F(4)),
        egui::Key::F5 => Some(KmKey::F(5)),
        egui::Key::F6 => Some(KmKey::F(6)),
        egui::Key::F7 => Some(KmKey::F(7)),
        egui::Key::F8 => Some(KmKey::F(8)),
        egui::Key::F9 => Some(KmKey::F(9)),
        egui::Key::F10 => Some(KmKey::F(10)),
        egui::Key::F11 => Some(KmKey::F(11)),
        egui::Key::F12 => Some(KmKey::F(12)),
        _ => None,
    }
}

/// Convert an egui key press into a [`KeyEvent`] for [`ticad_edit::keymap::Keymap::resolve`].
pub fn map_egui_key_event(
    key: egui::Key,
    modifiers: egui::Modifiers,
    text: Option<char>,
) -> Option<KeyEvent> {
    let km_key = map_km_key(key)?;
    let km_mods = map_km_modifiers(modifiers);
    Some(KeyEvent::with_text(km_key, km_mods, text))
}

fn format_pending(pending: &Pending<'_>) -> String {
    let prefix = pending.prefix().to_string();
    let mut choices: Vec<String> = pending
        .next_keys()
        .take(4)
        .map(|(stroke, cmd)| format!("{stroke} -> {cmd}"))
        .collect();
    if pending.next_keys().nth(4).is_some() {
        choices.push("...".to_owned());
    }
    if choices.is_empty() {
        prefix
    } else {
        format!("{prefix}: {}", choices.join(", "))
    }
}

fn invoke_bound_command(state: &mut ShellState, bound_cmd: &str) {
    let trimmed = bound_cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    if !trimmed.contains(char::is_whitespace) {
        state.send_command_from_hotkey(trimmed, Params::new());
        return;
    }
    let parsed = state
        .handle
        .dispatcher()
        .and_then(|d| d.as_any().downcast_ref::<Registry>().and_then(|r| {
            ticad_edit::tl::parse_line(r, trimmed).ok().flatten()
        }));
    if let Some((id, params)) = parsed {
        state.send_command_from_hotkey(&id, params);
    } else {
        let id = trimmed.split_whitespace().next().unwrap_or(trimmed);
        state.send_command_from_hotkey(id, Params::new());
    }
}

fn selection_is_wire_bonds(state: &ShellState) -> bool {
    let items = state.editor.selection.items();
    state.snapshot.as_ref().is_some_and(|snap| {
        !items.is_empty() && items.iter().all(|u| snap.board.wire_bonds.by_uuid(u).is_some())
    })
}

/// Route keyboard events through `Keymap::resolve` with the active focus context,
/// update the status bar pending-sequence readout in the same frame, invoke resolved
/// registry commands, and forward unresolved tool keys to the active canvas tool.
pub fn dispatch_key_events(
    ctx: &egui::Context,
    state: &mut ShellState,
    canvas_id: Option<egui::Id>,
    suppress_keys: bool,
) {
    if suppress_keys {
        return;
    }
    let ctx_kind = focus_context(ctx, canvas_id);
    let events = ctx.input(|i| i.events.clone());

    let mut text_chars: std::collections::VecDeque<char> = events
        .iter()
        .filter_map(|ev| match ev {
            egui::Event::Text(s) => s.chars().next(),
            _ => None,
        })
        .collect();

    let mut tool_commands = Vec::new();

    for ev in &events {
        let egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = ev
        else {
            continue;
        };

        let paired_text = if !modifiers.ctrl && !modifiers.mac_cmd && !modifiers.alt {
            match map_km_key(*key) {
                Some(KmKey::Char(_)) => text_chars.pop_front(),
                _ => None,
            }
        } else {
            None
        };

        if ctx_kind == Context::Canvas && crate::view3d::handle_key(state, *key, *modifiers) {
            continue;
        }

        let Some(key_event) = map_egui_key_event(*key, *modifiers, paired_text) else {
            continue;
        };

        enum Action {
            Command(String),
            ForwardToolKey,
            Consumed,
        }

        let action = if let Some(km_handle) = state.keymap_handle.clone() {
            let was_pending = state.status.pending_keys.is_some();
            let mut km = km_handle.lock();
            enum Resolved {
                Cmd(String),
                Pending(String),
                Nothing,
            }
            let resolve_one = |km: &mut ticad_edit::keymap::Keymap, c: Context| match km.resolve(key_event, c) {
                Resolve::Command(cmd) => Resolved::Cmd(cmd.to_owned()),
                Resolve::Pending(p) => Resolved::Pending(format_pending(&p)),
                Resolve::Nothing => Resolved::Nothing,
            };
            let resolve_ctx = if ctx_kind == Context::Panel
                && km.pending_context() == Some(Context::Canvas)
            {
                Context::Canvas
            } else {
                ctx_kind
            };
            let mut resolved = resolve_one(&mut km, resolve_ctx);
            if matches!(resolved, Resolved::Nothing)
                && resolve_ctx == Context::Panel
                && !(was_pending && *key == egui::Key::Escape && modifiers.is_none())
            {
                resolved = resolve_one(&mut km, Context::Canvas);
            }
            match resolved {
                Resolved::Cmd(cmd) => {
                    state.status.pending_keys = None;
                    Action::Command(cmd)
                }
                Resolved::Pending(pending) => {
                    state.status.pending_keys = Some(pending);
                    Action::Consumed
                }
                Resolved::Nothing => {
                    state.status.pending_keys = None;
                    if was_pending && *key == egui::Key::Escape && modifiers.is_none() {
                        Action::Consumed
                    } else {
                        Action::ForwardToolKey
                    }
                }
            }
        } else {
            Action::ForwardToolKey
        };

        let action = if let Action::Command(ref cmd) = action
            && ctx_kind == Context::Canvas
            && cmd == "layer.toggle_pair"
            && (state.handle.active_route().is_some() || state.handle.active_pair_route().is_some())
        {
            // While an interactive route is active on the canvas, let the route tool handle 'V'
            // (`route.via`) instead of `layer.toggle_pair` which only flips the view layer.
            Action::ForwardToolKey
        } else {
            action
        };
        // A preset's Delete command acts at a point; selected wire bonds are deleted by the
        // select tool instead.
        let action = if let Action::Command(ref cmd) = action
            && ctx_kind == Context::Canvas
            && *key == egui::Key::Delete
            && cmd == "edit.delete_at"
            && selection_is_wire_bonds(state)
        {
            Action::ForwardToolKey
        } else {
            action
        };

        match action {
            Action::Command(cmd) => {
                invoke_bound_command(state, &cmd);
            }
            Action::ForwardToolKey => {
                if ctx_kind == Context::Canvas
                    && let Some(tool_key) = map_tool_key(*key)
                    && let Some(snap) = &state.snapshot
                {
                    let step = state.editor.on_input(
                        &Input::Key {
                            key: tool_key,
                            modifiers: map_tool_modifiers(*modifiers),
                        },
                        snap,
                    );
                    state.sync_tool_back_handler();
                    tool_commands.extend(step.commands);
                }
            }
            Action::Consumed => {}
        }
    }

    for cmd in tool_commands {
        state.send_command(&cmd.id, cmd.params);
    }
}

fn to_screen_point(pos: egui::Pos2, rect: egui::Rect) -> ScreenPoint {
    ScreenPoint::new((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64)
}

fn map_button(b: egui::PointerButton) -> Option<MouseButton> {
    match b {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => None,
        _ => None,
    }
}

fn map_raw_button(b: egui::PointerButton) -> Option<MouseButton> {
    match b {
        egui::PointerButton::Primary => Some(MouseButton::Left),
        egui::PointerButton::Secondary => Some(MouseButton::Right),
        egui::PointerButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

fn finish_gesture_and_dispatch(state: &mut ShellState) {
    let Some(km_handle) = state.keymap_handle.clone() else {
        state.gesture_recorder.cancel();
        return;
    };
    let outcome = {
        let km = km_handle.lock();
        ticad_edit::gesture::finish_and_resolve(&mut state.gesture_recorder, &km, Context::Canvas)
    };
    match outcome {
        ticad_edit::gesture::GestureOutcome::Matched { pattern, command } => {
            let cmd_name = state
                .handle
                .dispatcher()
                .and_then(|d| {
                    d.as_any()
                        .downcast_ref::<Registry>()
                        .and_then(|r| r.get(&command).map(|s| s.title.clone()))
                })
                .unwrap_or_else(|| command.clone());
            let pat_str = pattern.to_string();
            state.status.set_transient(crate::tr!(
                "gesture-matched",
                context: "Status bar message when a mouse stroke gesture matches a command",
                pattern = pat_str.as_str(),
                command = cmd_name.as_str()
            ));
            invoke_bound_command(state, &command);
        }
        ticad_edit::gesture::GestureOutcome::Unknown { pattern } => {
            let pat_str = pattern.to_string();
            state.status.set_transient(crate::tr!(
                "gesture-unknown",
                context: "Status bar message when a mouse stroke gesture has no bound command",
                pattern = pat_str.as_str()
            ));
        }
        ticad_edit::gesture::GestureOutcome::TooShort => {}
    }
}

fn cancel_gesture_with_status(state: &mut ShellState) {
    state.gesture_recorder.cancel();
    state.status.set_transient(crate::tr!(
        "gesture-cancelled",
        context: "Status bar message when an active mouse stroke gesture is cancelled"
    ));
}

/// Dispatch pointer and wheel events over the canvas, using press-time stamped state
/// (`InputRouter`) when available or stamping current frame events (UIG-140).
#[allow(clippy::too_many_arguments)]
pub fn dispatch_canvas_pointer_and_wheel(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: egui::Rect,
    viewport: ViewportSize,
    events: &[egui::Event],
    hover_pos: Option<egui::Pos2>,
    state: &mut ShellState,
    pan_map: &MousePanMap,
    pan_drag_active: bool,
) -> bool {
    let pointer_on_canvas = ui.rect_contains_pointer(rect);
    let pos_on_canvas = |pos: egui::Pos2, target_rect: egui::Rect| -> bool {
        ui.is_enabled()
            && target_rect.contains(pos)
            && ui.ctx().layer_id_at(pos) == Some(ui.layer_id())
    };
    let modifiers = map_tool_modifiers(ui.input(|i| i.modifiers));
    let mut view_changed = false;
    let mut commands = Vec::new();

    let pre_stamped = state.input.take_stamped_events();
    let mut pre_idx = 0usize;
    let mut stamped = Vec::with_capacity(events.len());
    let frame_aimed = AimedState {
        snapshot: state.snapshot.clone(),
        view: state.editor.view.clone(),
        canvas_rect: Some(rect),
        pre_stamped: false,
    };
    for ev in events {
        if let Some(rel) = pre_stamped[pre_idx..]
            .iter()
            .position(|pre| pre.matches_egui(ev))
        {
            pre_idx += rel;
            stamped.push(pre_stamped[pre_idx].clone());
            pre_idx += 1;
            continue;
        }
        match ev {
            egui::Event::PointerMoved(pos) => {
                stamped.push(StampedCanvasEvent::PointerMoved {
                    pos: *pos,
                    aimed: frame_aimed.clone(),
                });
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                stamped.push(StampedCanvasEvent::PointerButton {
                    pos: *pos,
                    button: *button,
                    pressed: *pressed,
                    modifiers: *modifiers,
                    aimed: frame_aimed.clone(),
                });
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                source,
                modifiers,
                ..
            } => {
                stamped.push(StampedCanvasEvent::MouseWheel {
                    unit: *unit,
                    delta: *delta,
                    source: *source,
                    modifiers: *modifiers,
                    hover_pos,
                    aimed: frame_aimed.clone(),
                });
            }
            egui::Event::Zoom(factor) => {
                stamped.push(StampedCanvasEvent::PinchZoom {
                    factor: *factor,
                    hover_pos,
                    aimed: frame_aimed.clone(),
                });
            }
            _ => {}
        }
    }

    let touchpad_settings = crate::touchpad::touchpad_settings(state);
    let gesture_settings = state.gesture_settings();
    let mut zoom_scroll_y = 0.0f32;
    let mut zoom_anchor: Option<(egui::Pos2, egui::Rect)> = None;
    let mut pan_wheel_events: Vec<(f64, ToolModifiers)> = Vec::new();
    let mut touchpad_pan_events: Vec<ScreenPoint> = Vec::new();
    let mut pinch_zoom_events: Vec<(f32, egui::Pos2, egui::Rect)> = Vec::new();
    let mut saw_on_target_pointer = false;

    for ev in &stamped {
        let is_pre_stamped = ev.aimed().pre_stamped;
        match ev {
            StampedCanvasEvent::MouseWheel {
                unit,
                delta,
                source,
                modifiers: ev_mods,
                hover_pos: ev_hover,
                aimed,
            } => {
                let target_rect = aimed.canvas_rect.unwrap_or(rect);
                let on_target = if is_pre_stamped {
                    match ev_hover {
                        Some(p) => pos_on_canvas(*p, target_rect),
                        None => pointer_on_canvas,
                    }
                } else {
                    pointer_on_canvas
                };
                if on_target {
                    let scale = match unit {
                        egui::MouseWheelUnit::Point => 1.0,
                        egui::MouseWheelUnit::Line => 24.0,
                        egui::MouseWheelUnit::Page => target_rect.height(),
                    };
                    let mods = map_tool_modifiers(*ev_mods);
                    if crate::touchpad::is_touchpad_source(*source, *unit) && !mods.any() {
                        if let Some(pan_px) =
                            crate::touchpad::touchpad_pan_delta(*delta, scale, touchpad_settings)
                        {
                            touchpad_pan_events.push(pan_px);
                        }
                    } else if crate::touchpad::is_touchpad_source(*source, *unit)
                        && mods.ctrl
                        && !mods.shift
                        && !mods.alt
                    {
                        zoom_scroll_y += delta.y * scale;
                        zoom_anchor = Some((
                            ev_hover.unwrap_or_else(|| target_rect.center()),
                            target_rect,
                        ));
                    } else {
                        match pan_map.resolve_wheel_action(mods) {
                            Some(WheelAction::Zoom) => {
                                zoom_scroll_y += delta.y * scale;
                                zoom_anchor = Some((
                                    ev_hover.unwrap_or_else(|| target_rect.center()),
                                    target_rect,
                                ));
                            }
                            Some(WheelAction::Pan(_)) => {
                                let d = if delta.y != 0.0 { delta.y } else { delta.x };
                                if d != 0.0 {
                                    pan_wheel_events.push(((d * scale) as f64, mods));
                                }
                            }
                            None => {}
                        }
                    }
                }
            }
            StampedCanvasEvent::PinchZoom {
                factor,
                hover_pos: ev_hover,
                aimed,
            } => {
                let target_rect = aimed.canvas_rect.unwrap_or(rect);
                let on_target = if is_pre_stamped {
                    match ev_hover {
                        Some(p) => pos_on_canvas(*p, target_rect),
                        None => pointer_on_canvas,
                    }
                } else {
                    pointer_on_canvas
                };
                if on_target {
                    let anchor_pos = ev_hover.unwrap_or_else(|| target_rect.center());
                    pinch_zoom_events.push((*factor, anchor_pos, target_rect));
                }
            }
            StampedCanvasEvent::PointerMoved { pos, aimed } => {
                let target_rect = aimed.canvas_rect.unwrap_or(rect);
                let target_vp = ViewportSize::new(
                    target_rect.width() as f64,
                    target_rect.height() as f64,
                );
                let on_target = if is_pre_stamped {
                    pos_on_canvas(*pos, target_rect)
                } else {
                    target_rect.contains(*pos) && pointer_on_canvas
                };
                if on_target {
                    saw_on_target_pointer = true;
                    state.kbd_cursor_active = false;
                    if let Some(vh) = &state.view_handle {
                        vh.set_kbd_cursor(None);
                    }
                    let point = aimed
                        .view
                        .screen_to_board(to_screen_point(*pos, target_rect), target_vp);
                    let snapped_point = if let Some(snap) = &aimed.snapshot {
                        state
                            .editor
                            .update_cursor(point, &SnapContext::cursor(modifiers), snap)
                            .snapped
                    } else {
                        state.editor.set_cursor(CursorState {
                            raw: point,
                            snapped: point,
                            snap_kind: SnapKind::None,
                            snap_target: None,
                        });
                        point
                    };
                    crate::status_fields::sync_cursor_fields(state, snapped_point);
                }
                if state.gesture_recorder.is_active() {
                    state
                        .gesture_recorder
                        .push(to_screen_point(*pos, target_rect));
                }
                if !pan_drag_active && (on_target || response.dragged()) {
                    let point = aimed
                        .view
                        .screen_to_board(to_screen_point(*pos, target_rect), target_vp);
                    if let Some(snap) = &aimed.snapshot {
                        let step = state
                            .editor
                            .on_input(&Input::PointerMove { point, modifiers }, snap);
                        commands.extend(step.commands);
                    }
                }
            }
            StampedCanvasEvent::PointerButton {
                pos,
                button,
                pressed,
                modifiers: ev_mods,
                aimed,
            } => {
                let target_rect = aimed.canvas_rect.unwrap_or(rect);
                let target_vp = ViewportSize::new(
                    target_rect.width() as f64,
                    target_rect.height() as f64,
                );
                let on_target = if is_pre_stamped {
                    pos_on_canvas(*pos, target_rect)
                } else {
                    target_rect.contains(*pos) && pointer_on_canvas
                };
                if !*pressed
                    && state.gesture_recorder.is_active()
                    && let Some(raw_mb) = map_raw_button(*button)
                    && state.gesture_recorder.button() == Some(raw_mb)
                {
                    state
                        .gesture_recorder
                        .push(to_screen_point(*pos, target_rect));
                    finish_gesture_and_dispatch(state);
                }
                if on_target {
                    saw_on_target_pointer = true;
                    state.kbd_cursor_active = false;
                    if let Some(vh) = &state.view_handle {
                        vh.set_kbd_cursor(None);
                    }
                    if *pressed {
                        response.request_focus();
                    }
                    let mods = map_tool_modifiers(*ev_mods);
                    if *pressed
                        && let Some(raw_mb) = map_raw_button(*button)
                        && gesture_settings.enabled
                        && gesture_settings.button.matches(raw_mb)
                        && !pan_map.is_pan_drag_button(raw_mb)
                    {
                        state
                            .gesture_recorder
                            .begin(raw_mb, to_screen_point(*pos, target_rect));
                    }
                    if let Some(mb) = map_button(*button)
                        && !pan_map.is_pan_drag_button(mb)
                    {
                        let point = aimed
                            .view
                            .screen_to_board(to_screen_point(*pos, target_rect), target_vp);
                        let snapped_point = if let Some(snap) = &aimed.snapshot {
                            state
                                .editor
                                .update_cursor(point, &SnapContext::cursor(mods), snap)
                                .snapped
                        } else {
                            state.editor.set_cursor(CursorState {
                                raw: point,
                                snapped: point,
                                snap_kind: SnapKind::None,
                                snap_target: None,
                            });
                            point
                        };
                        crate::status_fields::sync_cursor_fields(state, snapped_point);
                        let input = if *pressed {
                            if mb == MouseButton::Left
                                && state.editor.active_tool_id() == Some("select")
                            {
                                state.pick_menu.note_pointer_down(point, *pos, mods);
                            }
                            Input::PointerDown {
                                point,
                                button: mb,
                                modifiers: mods,
                            }
                        } else {
                            Input::PointerUp {
                                point,
                                button: mb,
                                modifiers: mods,
                            }
                        };
                        if let Some(snap) = &aimed.snapshot {
                            let step = state.editor.on_input(&input, snap);
                            state.sync_tool_back_handler();
                            commands.extend(step.commands);
                            if !*pressed
                                && mb == MouseButton::Left
                                && let Some((down_pt, _, down_mods)) =
                                    state.pick_menu.take_pointer_down()
                                && state.editor.active_tool_id() == Some("select")
                            {
                                let dx = (point.x - down_pt.x) as i128;
                                let dy = (point.y - down_pt.y) as i128;
                                let drag_t = 100_000i128;
                                if dx * dx + dy * dy < drag_t * drag_t {
                                    let pick_radius = (aimed.view.nm_per_px * 6.0)
                                        .round()
                                        .clamp(50_000.0, 500_000.0)
                                        as ticad_model::Nm;
                                    let (appearance, _) = state.appearance_and_theme();
                                    let candidates = ticad_edit::pick::pick(
                                        point,
                                        pick_radius,
                                        &state.editor.select_filter().get(),
                                        &appearance,
                                        snap,
                                    );
                                    let ambiguous =
                                        crate::canvas::pick_menu::disambiguation_candidates(
                                            &candidates,
                                        );
                                    if ambiguous.len() > 1 {
                                        state.pick_menu.open_overlap(
                                            *pos,
                                            &ambiguous,
                                            &snap.board,
                                            down_mods,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let pointer_gone_or_unfocused = !state.window_focused
        || events.iter().any(|ev| {
            matches!(
                ev,
                egui::Event::PointerGone | egui::Event::WindowFocused(false)
            )
        });
    if pointer_gone_or_unfocused && state.gesture_recorder.is_active() {
        cancel_gesture_with_status(state);
    }

    if zoom_scroll_y != 0.0
        && let Some((anchor_pos, target_rect)) = zoom_anchor
    {
        let target_vp = ViewportSize::new(
            target_rect.width() as f64,
            target_rect.height() as f64,
        );
        let anchor = to_screen_point(anchor_pos, target_rect);
        let zoom_settings = state.zoom_settings();
        state.editor.view = ticad_edit::view_zoom::wheel_zoom(
            &state.editor.view,
            zoom_scroll_y as f64,
            anchor,
            target_vp,
            zoom_settings,
        );
        view_changed = true;
    }

    for (delta_px, mods) in pan_wheel_events {
        if let Some(next) = pan_map.wheel_pan(&state.editor.view, delta_px, mods) {
            state.editor.view = next;
            view_changed = true;
        }
    }

    for pan_px in touchpad_pan_events {
        state.editor.view = state.editor.view.pan_screen(pan_px);
        view_changed = true;
    }

    for (factor, anchor_pos, target_rect) in pinch_zoom_events {
        let target_vp = ViewportSize::new(
            target_rect.width() as f64,
            target_rect.height() as f64,
        );
        let anchor = to_screen_point(anchor_pos, target_rect);
        if let Some(next) = crate::touchpad::apply_pinch_zoom(
            &state.editor.view,
            factor,
            anchor,
            target_vp,
            touchpad_settings,
        ) {
            state.editor.view = next;
            view_changed = true;
        }
    }

    if !pointer_on_canvas && !saw_on_target_pointer && !state.kbd_cursor_active {
        state.editor.clear_cursor();
    }

    if let Some(vh) = &state.view_handle {
        let cursor = if pointer_on_canvas {
            hover_pos.map(|p| to_screen_point(p, rect))
        } else {
            None
        };
        vh.set_context(viewport, cursor);
    }

    for cmd in commands {
        state.send_command(&cmd.id, cmd.params);
    }

    view_changed
}
