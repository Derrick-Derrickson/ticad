//! Overlap chooser (`REQ_UI_108`) and under-cursor pop-ups (`REQ_UI_134`, `REQ_UI_135`, `UIG-054`).
//!
//! All three pop-ups are transient overlays (`egui::Area`, never a modal dialog) positioned away
//! from the cursor (`place_hover_card_anchor`) and fully keyboard operable (`↑`/`↓`, `←`/`→`,
//! `Enter`, `Esc`).

use crate::overlays::hover::{emit_item_outline, emit_rect_outline, place_hover_card_pos};
use crate::tokens::Tokens;
use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey, ViolationState};
use ticad_edit::overlays::markers::{collect_markers, marker_glyph_and_token, marker_selection_id};
use ticad_edit::pick::Candidate;
use ticad_edit::tool::Modifiers;
use ticad_engine::markers::Marker;
use ticad_model::board::{Board, NetId};
use ticad_model::item::{Item, ItemId, ItemKind};
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::to_mm;
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken};

/// Default pick radius in nanometres for under-cursor queries (`0.5 mm`).
pub const UNDER_CURSOR_RADIUS_NM: Nm = 500_000;

/// Interface for reading DRC violations at a board location (`ARCH_UI_017`).
///
/// Matches the violation source interface used by the Violations panel so part B's violation
/// store can plug in without changing the pop-up.
pub trait ViolationSource {
    fn violations_at(&self, snapshot: &Snapshot, point: Point, radius: Nm) -> Vec<Marker>;
}

/// Default [`ViolationSource`] reading derived markers / violations from the board [`Snapshot`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SnapshotViolationSource;

impl ViolationSource for SnapshotViolationSource {
    fn violations_at(&self, snapshot: &Snapshot, point: Point, radius: Nm) -> Vec<Marker> {
        let region = Rect::from_points(point, point).inflate(radius.max(0));
        collect_markers(snapshot)
            .iter()
            .filter(|m| m.in_region(&region))
            .cloned()
            .collect()
    }
}

/// Which pop-up mode is currently open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMenuMode {
    /// Click-disambiguation list when more than one candidate lies under a click (`REQ_UI_108`).
    OverlapChooser,
    /// All objects under the cursor with Select, Zoom and Inspect actions (`REQ_UI_134`).
    ObjectsUnderCursor,
    /// All rule violations under the cursor with Select, Zoom and Inspect actions (`REQ_UI_135`).
    ViolationsUnderCursor,
}

/// Action selected for keyboard activation in [`PickMenuMode::ObjectsUnderCursor`] or
/// [`PickMenuMode::ViolationsUnderCursor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderCursorAction {
    #[default]
    Select,
    Zoom,
    Inspect,
}

impl UnderCursorAction {
    fn next(self) -> Self {
        match self {
            Self::Select => Self::Zoom,
            Self::Zoom => Self::Inspect,
            Self::Inspect => Self::Select,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Select => Self::Inspect,
            Self::Zoom => Self::Select,
            Self::Inspect => Self::Zoom,
        }
    }
}

/// One board object listed in the overlap chooser or objects-under-cursor pop-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectEntry {
    pub uuid: String,
    pub id: ItemId,
    pub kind: ItemKind,
    pub layer_name: String,
    pub label: String,
    pub detail: String,
}

impl ObjectEntry {
    /// Build a human-readable entry for a [`Candidate`] on `board`.
    pub fn from_candidate(board: &Board, c: &Candidate) -> Self {
        let layer_name = board.layer_name(c.layer).to_owned();
        let (label, detail) = describe_item(board, c.id, c.kind, &layer_name, c.locked);
        Self {
            uuid: c.uuid.clone(),
            id: c.id,
            kind: c.kind,
            layer_name,
            label,
            detail,
        }
    }
}

/// One DRC violation listed in the violations-under-cursor pop-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViolationEntry {
    pub key: ViolationKey,
    pub selection_id: String,
    pub goto_target: String,
    pub severity: Severity,
    pub state: ViolationState,
    pub rule: String,
    pub kind: String,
    pub pos: Point,
    pub boxes: Vec<Rect>,
    pub label: String,
    pub detail: String,
}

impl ViolationEntry {
    /// Build a human-readable entry from a DRC [`Marker`].
    pub fn from_marker(m: &Marker) -> Self {
        let selection_id = marker_selection_id(&m.key);
        let goto_target = m.key.to_string();
        let sev = match m.severity {
            Severity::Error => crate::tr!(
                "pick-menu-sev-error",
                context: "Severity word for DRC error in pick menu"
            ),
            Severity::Warning => crate::tr!(
                "pick-menu-sev-warning",
                context: "Severity word for DRC warning in pick menu"
            ),
            Severity::Ignore => crate::tr!(
                "pick-menu-sev-ignore",
                context: "Severity word for ignored DRC violation in pick menu"
            ),
        };
        let kind_title = crate::panels::violations::drc_check_display_title(m.kind);
        let rule_title =
            crate::panels::violations::drc_rule_display_title(&m.rule, &kind_title, m.kind);
        let label = format!("{sev}: {rule_title}");
        let detail = crate::panels::violations::format_violation_object_display(&m.items.join(" · "));
        Self {
            key: m.key.clone(),
            selection_id,
            goto_target,
            severity: m.severity,
            state: m.state,
            rule: m.rule.clone(),
            kind: m.kind.to_owned(),
            pos: m.pos,
            boxes: m.boxes.clone(),
            label,
            detail,
        }
    }
}

/// Action emitted by [`PickMenuState::show`] when the user activates an item or action button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickMenuAction {
    SelectObject { uuid: String, modifiers: Modifiers },
    ZoomObject { uuid: String },
    InspectObject { uuid: String },
    SelectViolation { selection_id: String },
    ZoomViolation { goto_target: String },
    InspectViolation { key: ViolationKey },
}

#[derive(Clone, Debug)]
struct OpenPickMenu {
    mode: PickMenuMode,
    screen_pos: egui::Pos2,
    objects: Vec<ObjectEntry>,
    violations: Vec<ViolationEntry>,
    modifiers: Modifiers,
    focused_index: usize,
    hovered_index: Option<usize>,
    focused_action: UnderCursorAction,
    popup_rect: Option<egui::Rect>,
    last_size: Option<egui::Vec2>,
    opened_this_frame: bool,
}

/// UI state for the overlap chooser (`REQ_UI_108`) and under-cursor pop-ups
/// (`REQ_UI_134`, `REQ_UI_135`).
#[derive(Clone, Debug, Default)]
pub struct PickMenuState {
    open: Option<OpenPickMenu>,
    pointer_down: Option<(Point, egui::Pos2, Modifiers)>,
}

impl PickMenuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn mode(&self) -> Option<PickMenuMode> {
        self.open.as_ref().map(|m| m.mode)
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn popup_rect(&self) -> Option<egui::Rect> {
        self.open.as_ref().and_then(|m| m.popup_rect)
    }

    pub fn focused_index(&self) -> usize {
        self.open.as_ref().map_or(0, |m| m.focused_index)
    }

    pub fn hovered_index(&self) -> Option<usize> {
        self.open.as_ref().and_then(|m| m.hovered_index)
    }

    pub fn set_hovered_index(&mut self, idx: Option<usize>) {
        if let Some(m) = self.open.as_mut() {
            m.hovered_index = idx;
            if let Some(i) = idx {
                m.focused_index = i;
            }
        }
    }

    pub fn object_entries(&self) -> &[ObjectEntry] {
        self.open
            .as_ref()
            .map_or(&[], |m| m.objects.as_slice())
    }

    pub fn violation_entries(&self) -> &[ViolationEntry] {
        self.open
            .as_ref()
            .map_or(&[], |m| m.violations.as_slice())
    }

    pub fn note_pointer_down(&mut self, point: Point, screen_pos: egui::Pos2, modifiers: Modifiers) {
        self.pointer_down = Some((point, screen_pos, modifiers));
    }

    pub fn take_pointer_down(&mut self) -> Option<(Point, egui::Pos2, Modifiers)> {
        self.pointer_down.take()
    }

    /// Open the click-disambiguation overlap chooser (`REQ_UI_108`).
    pub fn open_overlap(
        &mut self,
        screen_pos: egui::Pos2,
        candidates: &[Candidate],
        board: &Board,
        modifiers: Modifiers,
    ) {
        let objects: Vec<ObjectEntry> = candidates
            .iter()
            .map(|c| ObjectEntry::from_candidate(board, c))
            .collect();
        if objects.len() < 2 {
            return;
        }
        self.open = Some(OpenPickMenu {
            mode: PickMenuMode::OverlapChooser,
            screen_pos,
            objects,
            violations: Vec::new(),
            modifiers,
            focused_index: 0,
            hovered_index: None,
            focused_action: UnderCursorAction::Select,
            popup_rect: None,
            last_size: None,
            opened_this_frame: true,
        });
    }

    /// Open the objects-under-cursor pop-up (`REQ_UI_134`).
    pub fn open_objects_under_cursor(
        &mut self,
        screen_pos: egui::Pos2,
        candidates: &[Candidate],
        board: &Board,
    ) {
        let objects: Vec<ObjectEntry> = candidates
            .iter()
            .map(|c| ObjectEntry::from_candidate(board, c))
            .collect();
        self.open = Some(OpenPickMenu {
            mode: PickMenuMode::ObjectsUnderCursor,
            screen_pos,
            objects,
            violations: Vec::new(),
            modifiers: Modifiers::NONE,
            focused_index: 0,
            hovered_index: None,
            focused_action: UnderCursorAction::Select,
            popup_rect: None,
            last_size: None,
            opened_this_frame: true,
        });
    }

    /// Open the violations-under-cursor pop-up (`REQ_UI_135`).
    pub fn open_violations_under_cursor(
        &mut self,
        screen_pos: egui::Pos2,
        markers: &[Marker],
    ) {
        let violations: Vec<ViolationEntry> =
            markers.iter().map(ViolationEntry::from_marker).collect();
        self.open = Some(OpenPickMenu {
            mode: PickMenuMode::ViolationsUnderCursor,
            screen_pos,
            objects: Vec::new(),
            violations,
            modifiers: Modifiers::NONE,
            focused_index: 0,
            hovered_index: None,
            focused_action: UnderCursorAction::Select,
            popup_rect: None,
            last_size: None,
            opened_this_frame: true,
        });
    }

    /// Emit the canvas hover preview for the currently hovered or keyboard-focused entry.
    pub fn preview_overlay(&self, board: &Board, out: &mut OverlayList) {
        let Some(menu) = self.open.as_ref() else {
            return;
        };
        let active_idx = menu.hovered_index.unwrap_or(menu.focused_index);
        let color: OverlayColor = OverlayToken::Hover.into();
        match menu.mode {
            PickMenuMode::OverlapChooser | PickMenuMode::ObjectsUnderCursor => {
                if let Some(entry) = menu.objects.get(active_idx) {
                    emit_item_outline(board, entry.id, color, out);
                }
            }
            PickMenuMode::ViolationsUnderCursor => {
                if let Some(entry) = menu.violations.get(active_idx) {
                    let (glyph, token) = marker_glyph_and_token(entry.severity, entry.state);
                    out.glyph_marker(
                        (to_mm(entry.pos.x), to_mm(entry.pos.y)),
                        glyph,
                        token.into(),
                        16.0,
                        None,
                    );
                    for bb in &entry.boxes {
                        emit_rect_outline(*bb, color, out);
                    }
                    for uuid in &entry.key.item_uuids {
                        if let Some(item_id) = find_item_by_uuid(board, uuid) {
                            emit_item_outline(board, item_id, color, out);
                        }
                    }
                }
            }
        }
    }

    /// Render the transient pop-up overlay inside `canvas_rect` without covering the cursor
    /// (`UIG-054`), process keyboard & pointer interactions, and return any triggered actions.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        canvas_rect: egui::Rect,
        tokens: &Tokens,
    ) -> Vec<PickMenuAction> {
        let mut actions = Vec::new();
        let Some(mut menu) = self.open.take() else {
            return actions;
        };

        let item_count = match menu.mode {
            PickMenuMode::OverlapChooser | PickMenuMode::ObjectsUnderCursor => menu.objects.len(),
            PickMenuMode::ViolationsUnderCursor => menu.violations.len(),
        };
        if item_count > 0 && menu.focused_index >= item_count {
            menu.focused_index = item_count - 1;
        }

        // Keyboard navigation (`↑`/`↓` item, `←`/`→` action, `Enter` activate, `Esc` close).
        let mut close_requested = false;
        let mut activate_keyboard = false;
        ctx.input(|i| {
            for ev in &i.events {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    ..
                } = ev
                else {
                    continue;
                };
                match key {
                    egui::Key::Escape => close_requested = true,
                    egui::Key::ArrowDown if item_count > 0 => {
                        menu.focused_index = (menu.focused_index + 1) % item_count;
                        menu.hovered_index = Some(menu.focused_index);
                    }
                    egui::Key::ArrowUp if item_count > 0 => {
                        menu.focused_index = if menu.focused_index == 0 {
                            item_count - 1
                        } else {
                            menu.focused_index - 1
                        };
                        menu.hovered_index = Some(menu.focused_index);
                    }
                    egui::Key::ArrowRight
                        if menu.mode != PickMenuMode::OverlapChooser =>
                    {
                        menu.focused_action = menu.focused_action.next();
                    }
                    egui::Key::ArrowLeft
                        if menu.mode != PickMenuMode::OverlapChooser =>
                    {
                        menu.focused_action = menu.focused_action.prev();
                    }
                    egui::Key::Enter | egui::Key::Space if item_count > 0 => {
                        activate_keyboard = true;
                    }
                    _ => {}
                }
            }
        });

        if close_requested {
            return actions;
        }

        if activate_keyboard {
            match menu.mode {
                PickMenuMode::OverlapChooser => {
                    if let Some(entry) = menu.objects.get(menu.focused_index) {
                        actions.push(PickMenuAction::SelectObject {
                            uuid: entry.uuid.clone(),
                            modifiers: menu.modifiers,
                        });
                    }
                    return actions;
                }
                PickMenuMode::ObjectsUnderCursor => {
                    if let Some(entry) = menu.objects.get(menu.focused_index) {
                        actions.push(match menu.focused_action {
                            UnderCursorAction::Select => PickMenuAction::SelectObject {
                                uuid: entry.uuid.clone(),
                                modifiers: Modifiers::NONE,
                            },
                            UnderCursorAction::Zoom => PickMenuAction::ZoomObject {
                                uuid: entry.uuid.clone(),
                            },
                            UnderCursorAction::Inspect => PickMenuAction::InspectObject {
                                uuid: entry.uuid.clone(),
                            },
                        });
                    }
                    return actions;
                }
                PickMenuMode::ViolationsUnderCursor => {
                    if let Some(entry) = menu.violations.get(menu.focused_index) {
                        actions.push(match menu.focused_action {
                            UnderCursorAction::Select => PickMenuAction::SelectViolation {
                                selection_id: entry.selection_id.clone(),
                            },
                            UnderCursorAction::Zoom => PickMenuAction::ZoomViolation {
                                goto_target: entry.goto_target.clone(),
                            },
                            UnderCursorAction::Inspect => PickMenuAction::InspectViolation {
                                key: entry.key.clone(),
                            },
                        });
                    }
                    return actions;
                }
            }
        }

        // Click outside the pop-up closes it (skip on the opening frame so the opening click
        // doesn't immediately dismiss it).
        if !menu.opened_this_frame
            && let Some(prev_rect) = menu.popup_rect
        {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !prev_rect.contains(p))
            });
            if clicked_outside {
                return actions;
            }
        }
        menu.opened_this_frame = false;

        let estimated_height = (56.0 + (item_count.max(1) as f32) * 32.0).min(360.0);
        let size_hint = menu
            .last_size
            .unwrap_or_else(|| egui::vec2(320.0, estimated_height));
        let fixed_pos = place_hover_card_pos(menu.screen_pos, size_hint, canvas_rect);

        let area_resp = egui::Area::new(egui::Id::unique("canvas_pick_menu_overlay"))
            .order(egui::Order::Foreground)
            .constrain(false)
            .fixed_pos(fixed_pos)
            .interactable(true)
            .show(ctx, |ui| {
                let frame = egui::Frame::popup(ui.style())
                    .fill(tokens.bg_tooltip)
                    .stroke(egui::Stroke::new(1.0, tokens.border_control))
                    .corner_radius(egui::CornerRadius::same(tokens.radius.round() as u8))
                    .inner_margin(egui::Margin::same(tokens.space_s.round() as i8));

                frame.show(ui, |ui| {
                    ui.set_min_width(240.0);
                    ui.set_max_width(380.0);

                    let title = match menu.mode {
                        PickMenuMode::OverlapChooser => crate::tr!(
                            "pick-menu-overlap-title",
                            context: "Title for the click-disambiguation overlap chooser pop-up"
                        ),
                        PickMenuMode::ObjectsUnderCursor => crate::tr!(
                            "pick-menu-objects-title",
                            context: "Title for the objects-under-cursor pop-up"
                        ),
                        PickMenuMode::ViolationsUnderCursor => crate::tr!(
                            "pick-menu-violations-title",
                            context: "Title for the violations-under-cursor pop-up"
                        ),
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(tokens.text_heading.clone())
                            .color(tokens.fg_text),
                    );
                    ui.separator();

                    match menu.mode {
                        PickMenuMode::OverlapChooser => {
                            let mut close_after = false;
                            for (idx, entry) in menu.objects.iter().enumerate() {
                                let is_focused = idx == menu.focused_index;
                                let resp = draw_row_header(
                                    ui,
                                    tokens,
                                    &entry.label,
                                    &entry.detail,
                                    is_focused,
                                    tokens.fg_text,
                                );
                                if resp.hovered() {
                                    menu.hovered_index = Some(idx);
                                    menu.focused_index = idx;
                                }
                                if resp.clicked() {
                                    actions.push(PickMenuAction::SelectObject {
                                        uuid: entry.uuid.clone(),
                                        modifiers: menu.modifiers,
                                    });
                                    close_after = true;
                                }
                            }
                            if close_after {
                                return;
                            }
                            ui.separator();
                            let hint = crate::tr!(
                                "pick-menu-hint-overlap",
                                context: "Keyboard hint at bottom of overlap chooser pop-up"
                            );
                            ui.label(
                                egui::RichText::new(hint)
                                    .font(tokens.text_small.clone())
                                    .color(tokens.fg_inactive),
                            );
                        }
                        PickMenuMode::ObjectsUnderCursor => {
                            if menu.objects.is_empty() {
                                let empty = crate::tr!(
                                    "pick-menu-no-objects",
                                    context: "Empty state in objects-under-cursor pop-up"
                                );
                                ui.label(
                                    egui::RichText::new(empty)
                                        .font(tokens.text_body.clone())
                                        .color(tokens.fg_inactive),
                                );
                            } else {
                                let mut close_after = false;
                                let select_lbl = crate::tr!(
                                    "pick-menu-action-select",
                                    context: "Select action button in under-cursor pop-up"
                                );
                                let zoom_lbl = crate::tr!(
                                    "pick-menu-action-zoom",
                                    context: "Zoom action button in under-cursor pop-up"
                                );
                                let inspect_lbl = crate::tr!(
                                    "pick-menu-action-inspect",
                                    context: "Inspect action button in under-cursor pop-up"
                                );

                                for (idx, entry) in menu.objects.iter().enumerate() {
                                    let is_focused = idx == menu.focused_index;
                                    ui.horizontal(|ui| {
                                        let row_resp = draw_row_header(
                                            ui,
                                            tokens,
                                            &entry.label,
                                            &entry.detail,
                                            is_focused,
                                            tokens.fg_text,
                                        );
                                        if row_resp.hovered() {
                                            menu.hovered_index = Some(idx);
                                            menu.focused_index = idx;
                                        }
                                        if row_resp.clicked() {
                                            actions.push(PickMenuAction::SelectObject {
                                                uuid: entry.uuid.clone(),
                                                modifiers: Modifiers::NONE,
                                            });
                                            close_after = true;
                                        }

                                        if action_button(
                                            ui,
                                            tokens,
                                            &select_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Select,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::SelectObject {
                                                uuid: entry.uuid.clone(),
                                                modifiers: Modifiers::NONE,
                                            });
                                            close_after = true;
                                        }
                                        if action_button(
                                            ui,
                                            tokens,
                                            &zoom_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Zoom,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::ZoomObject {
                                                uuid: entry.uuid.clone(),
                                            });
                                            close_after = true;
                                        }
                                        if action_button(
                                            ui,
                                            tokens,
                                            &inspect_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Inspect,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::InspectObject {
                                                uuid: entry.uuid.clone(),
                                            });
                                            close_after = true;
                                        }
                                    });
                                }
                                if close_after {
                                    return;
                                }
                                ui.separator();
                                let hint = crate::tr!(
                                    "pick-menu-hint-under-cursor",
                                    context: "Keyboard hint at bottom of under-cursor pop-up"
                                );
                                ui.label(
                                    egui::RichText::new(hint)
                                        .font(tokens.text_small.clone())
                                        .color(tokens.fg_inactive),
                                );
                            }
                        }
                        PickMenuMode::ViolationsUnderCursor => {
                            if menu.violations.is_empty() {
                                let empty = crate::tr!(
                                    "pick-menu-no-violations",
                                    context: "Empty state in violations-under-cursor pop-up"
                                );
                                ui.label(
                                    egui::RichText::new(empty)
                                        .font(tokens.text_body.clone())
                                        .color(tokens.fg_inactive),
                                );
                            } else {
                                let mut close_after = false;
                                let select_lbl = crate::tr!(
                                    "pick-menu-action-select",
                                    context: "Select action button in under-cursor pop-up"
                                );
                                let zoom_lbl = crate::tr!(
                                    "pick-menu-action-zoom",
                                    context: "Zoom action button in under-cursor pop-up"
                                );
                                let inspect_lbl = crate::tr!(
                                    "pick-menu-action-inspect",
                                    context: "Inspect action button in under-cursor pop-up"
                                );

                                for (idx, entry) in menu.violations.iter().enumerate() {
                                    let is_focused = idx == menu.focused_index;
                                    let label_color = match entry.severity {
                                        Severity::Error => tokens.fg_negative,
                                        Severity::Warning => tokens.fg_neutral,
                                        Severity::Ignore => tokens.fg_inactive,
                                    };
                                    ui.horizontal(|ui| {
                                        let row_resp = draw_row_header(
                                            ui,
                                            tokens,
                                            &entry.label,
                                            &entry.detail,
                                            is_focused,
                                            label_color,
                                        );
                                        if row_resp.hovered() {
                                            menu.hovered_index = Some(idx);
                                            menu.focused_index = idx;
                                        }
                                        if row_resp.clicked() {
                                            actions.push(PickMenuAction::SelectViolation {
                                                selection_id: entry.selection_id.clone(),
                                            });
                                            close_after = true;
                                        }

                                        if action_button(
                                            ui,
                                            tokens,
                                            &select_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Select,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::SelectViolation {
                                                selection_id: entry.selection_id.clone(),
                                            });
                                            close_after = true;
                                        }
                                        if action_button(
                                            ui,
                                            tokens,
                                            &zoom_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Zoom,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::ZoomViolation {
                                                goto_target: entry.goto_target.clone(),
                                            });
                                            close_after = true;
                                        }
                                        if action_button(
                                            ui,
                                            tokens,
                                            &inspect_lbl,
                                            is_focused
                                                && menu.focused_action == UnderCursorAction::Inspect,
                                        )
                                        .clicked()
                                        {
                                            actions.push(PickMenuAction::InspectViolation {
                                                key: entry.key.clone(),
                                            });
                                            close_after = true;
                                        }
                                    });
                                }
                                if close_after {
                                    return;
                                }
                                ui.separator();
                                let hint = crate::tr!(
                                    "pick-menu-hint-under-cursor",
                                    context: "Keyboard hint at bottom of under-cursor pop-up"
                                );
                                ui.label(
                                    egui::RichText::new(hint)
                                        .font(tokens.text_small.clone())
                                        .color(tokens.fg_inactive),
                                );
                            }
                        }
                    }
                });
            });

        if !actions.is_empty() {
            // An action was clicked; close the pop-up.
            return actions;
        }

        menu.popup_rect = Some(area_resp.response.rect);
        menu.last_size = Some(area_resp.response.rect.size());
        self.open = Some(menu);
        actions
    }
}

fn draw_row_header(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    detail: &str,
    selected: bool,
    fg: egui::Color32,
) -> egui::Response {
    let text = if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label} — {detail}")
    };
    let rt = egui::RichText::new(text)
        .font(tokens.text_body.clone())
        .color(if selected { tokens.sel_fg } else { fg });
    ui.selectable_label(selected, rt)
}

fn action_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    highlighted: bool,
) -> egui::Response {
    let mut btn = egui::Button::new(
        egui::RichText::new(label)
            .font(tokens.text_small.clone())
            .color(if highlighted {
                tokens.sel_fg
            } else {
                tokens.fg_text
            }),
    );
    if highlighted {
        btn = btn.fill(tokens.sel_bg);
    }
    ui.add(btn)
}

/// Outlines the footprints `uuids` as a hovered entry is (the mapping dialog's pair).
pub(crate) fn outline_footprints(board: &Board, uuids: &[String], out: &mut OverlayList) {
    for uuid in uuids {
        if let Some(id) = board.footprints.by_uuid(uuid) {
            emit_item_outline(board, ItemId::new(ItemKind::Footprint, id.0), OverlayToken::Hover.into(), out);
        }
    }
}

/// Outline the highlighted objects among `uuids` on the canvas.
pub(crate) fn outline_items<'a>(board: &Board, uuids: impl IntoIterator<Item = &'a String>, out: &mut OverlayList) {
    for item in uuids.into_iter().filter_map(|u| find_item_by_uuid(board, u)) {
        emit_item_outline(board, item, OverlayToken::Hover.into(), out);
    }
}

fn find_item_by_uuid(board: &Board, uuid: &str) -> Option<ItemId> {
    board
        .tracks
        .by_uuid(uuid)
        .map(|id| ItemId::new(ItemKind::Track, id.0))
        .or_else(|| {
            board
                .vias
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Via, id.0))
        })
        .or_else(|| {
            board
                .footprints
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Footprint, id.0))
        })
        .or_else(|| {
            board
                .zones
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Zone, id.0))
        })
        .or_else(|| {
            board
                .texts
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Text, id.0))
        })
        .or_else(|| {
            board
                .graphics
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Graphic, id.0))
        })
        .or_else(|| {
            board
                .areas
                .by_uuid(uuid)
                .map(|id| ItemId::new(ItemKind::Area, id.0))
        })
}

fn net_name(board: &Board, net: NetId) -> String {
    if net.0 == 0 {
        String::new()
    } else {
        board.net_name(net).to_owned()
    }
}

fn describe_item(
    board: &Board,
    id: ItemId,
    kind: ItemKind,
    layer_name: &str,
    locked: bool,
) -> (String, String) {
    let mut details = vec![layer_name.to_owned()];
    if locked {
        details.push(crate::tr!(
            "pick-menu-item-locked",
            context: "Detail tag for a locked item in the pick menu"
        ));
    }
    let kind_label = crate::overlays::hover::item_kind_label(kind);
    let label = match board.item(id) {
        Some(Item::Track(t)) => {
            let n = net_name(board, t.net);
            if n.is_empty() {
                kind_label
            } else {
                format!("{kind_label} {n}")
            }
        }
        Some(Item::Via(v)) => {
            let n = net_name(board, v.net);
            if n.is_empty() {
                kind_label
            } else {
                format!("{kind_label} {n}")
            }
        }
        Some(Item::Pad(p)) => {
            let fp_ref = board
                .footprints
                .nth(id.index as usize)
                .map(|fp| fp.reference.as_str())
                .unwrap_or("");
            let n = net_name(board, p.net);
            if !n.is_empty() {
                details.push(n);
            }
            if fp_ref.is_empty() {
                format!("{kind_label} {}", p.number)
            } else {
                format!("{kind_label} {fp_ref}.{}", p.number)
            }
        }
        Some(Item::Footprint(fp)) => {
            if !fp.value.is_empty() {
                details.push(fp.value.clone());
            }
            format!("{kind_label} {}", fp.reference)
        }
        Some(Item::Zone(z)) => {
            let n = net_name(board, z.net);
            if n.is_empty() {
                kind_label
            } else {
                format!("{kind_label} {n}")
            }
        }
        Some(Item::Text(t)) => format!("{kind_label} \"{}\"", t.text),
        _ => kind_label,
    };
    (label, details.join(" · "))
}

/// Filter `pick()` results to only genuinely ambiguous candidates in the same top ranking tier.
///
/// Compares `locked`, container group (`Foreground` vs `Footprint` vs `Region`), `on_active_layer`,
/// and `foreground_rank` (`Pad`/`Via` vs other foreground items), matching [`ticad_edit::pick::pick`]
/// so a pad or via beats tracks ending on it, active-layer items beat other-layer items, and
/// foreground items beat footprints/zones/rule areas.
pub fn disambiguation_candidates(candidates: &[Candidate]) -> Vec<Candidate> {
    let Some(top) = candidates.first() else {
        return Vec::new();
    };
    let top_key = top_tier_key(top);
    candidates
        .iter()
        .filter(|c| top_tier_key(c) == top_key)
        .cloned()
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AmbiguityGroup {
    Foreground,
    Footprint,
    Region,
}

fn ambiguity_group(kind: ItemKind) -> AmbiguityGroup {
    match kind {
        ItemKind::Footprint => AmbiguityGroup::Footprint,
        ItemKind::Zone | ItemKind::Area => AmbiguityGroup::Region,
        _ => AmbiguityGroup::Foreground,
    }
}

fn foreground_rank(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Pad | ItemKind::Via => 0,
        _ => 1,
    }
}

fn top_tier_key(c: &Candidate) -> (bool, AmbiguityGroup, bool, u8) {
    (
        c.locked,
        ambiguity_group(c.kind),
        !c.on_active_layer,
        foreground_rank(c.kind),
    )
}
