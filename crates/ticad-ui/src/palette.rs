//! Command palette overlay and parameter stepping (T2.033, REQ_UI_198, UIG-076..079, UIG-081).

use crate::app::{RegionRects, ShellState};
use crate::menus::MetaCacheKey;
use crate::palette_goto::{draw_goto_row, GotoRow, PaletteGotoState};
use crate::tokens::Tokens;
use egui::text::{CCursor, CCursorRange};
use std::sync::mpsc::{Receiver, TryRecvError};
use ticad_edit::params::bind;
use ticad_edit::tl::usage;
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

const PALETTE_GRID_WIDTH: f32 = 36.0;
const MAX_RECENT: usize = 32;
const MAX_LIST_HEIGHT: f32 = 340.0;
/// Characters preloaded besides printable ASCII and those of the command catalog.
const PRELOAD_SYMBOLS: &str = "·…—–→←↑↓×°µΩ±";
/// egui rasterises a glyph once for each quarter of a pixel it can start at.
const SUBPIXEL_BINS: u8 = 4;

/// One rendered row in the command palette results list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteRow {
    pub id: String,
    pub title: String,
    pub menu: Option<String>,
    pub bindings: Vec<String>,
    pub tl_form: String,
    pub icon: Option<String>,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub score: u32,
}

#[derive(Clone, Debug)]
struct CachedRowMeta {
    title: String,
    menu: Option<String>,
    bindings: Vec<String>,
    tl_form: String,
    icon: Option<String>,
}

impl CachedRowMeta {
    fn of(spec: &CommandSpec) -> Self {
        Self {
            title: crate::i18n::command_title(spec),
            menu: spec.menu.clone(),
            bindings: spec.bindings.clone(),
            tl_form: usage(spec),
            icon: spec.icon.clone(),
        }
    }

    fn row(&self, m: ticad_edit::palette::Match) -> PaletteRow {
        PaletteRow {
            id: m.id,
            title: self.title.clone(),
            menu: self.menu.clone(),
            bindings: self.bindings.clone(),
            tl_form: self.tl_form.clone(),
            icon: self.icon.clone(),
            enabled: m.enabled,
            disabled_reason: m.disabled_reason,
            score: m.score,
        }
    }
}

/// UIG-077 & UIG-078: enabled first, disabled last; higher score first; recently used first on
/// ties and empty query; then alphabetical by ID.
fn sort_rows(rows: &mut [PaletteRow], recent: &[String]) {
    rows.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| {
                let ra = recent.iter().position(|r| r == &a.id);
                let rb = recent.iter().position(|r| r == &b.id);
                match (ra, rb) {
                    (Some(ia), Some(ib)) => ia.cmp(&ib),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
            })
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// The unsorted rows of the empty query, for the worker that builds them off the UI thread.
fn all_rows(engine: &Engine) -> Vec<PaletteRow> {
    let dispatcher = engine.dispatcher();
    let Some(reg) = dispatcher
        .as_ref()
        .and_then(|d| d.as_any().downcast_ref::<Registry>())
    else {
        return Vec::new();
    };
    ticad_edit::palette::search(reg, "", engine)
        .into_iter()
        .filter_map(|m| reg.get(&m.id).map(|spec| CachedRowMeta::of(spec).row(m)))
        .collect()
}

fn state_key(state: &ShellState) -> Option<MetaCacheKey> {
    let dispatcher = state.handle.dispatcher()?;
    let reg = dispatcher.as_any().downcast_ref::<Registry>()?;
    Some(MetaCacheKey::of(state, reg))
}

/// The empty-query match list built ahead of the first open, on a worker thread.
#[derive(Default)]
struct Prebuilt {
    rows: Option<(MetaCacheKey, Vec<PaletteRow>)>,
    building: Option<(MetaCacheKey, Receiver<Vec<PaletteRow>>)>,
    worker: Option<std::thread::JoinHandle<()>>,
}

/// The worker holds an engine handle: it is waited for, so that the engine is never torn down by
/// a thread the process may exit under.
impl Drop for Prebuilt {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Prebuilt {
    fn poll(&mut self) {
        let Some((_, rx)) = &self.building else {
            return;
        };
        match rx.try_recv() {
            Ok(rows) => self.rows = self.building.take().map(|(key, _)| (key, rows)),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.building = None,
        }
    }

    fn is_for(&self, key: &MetaCacheKey) -> bool {
        self.rows.as_ref().is_some_and(|(k, _)| k == key)
    }
}

/// What the preloaded glyphs were made for.
#[derive(Debug, PartialEq)]
struct GlyphKey {
    pixels_per_point: u32,
    locale: String,
    fonts: [egui::FontId; 3],
    catalog_len: usize,
}

/// Active parameter-stepping state when running a command with parameters (UIG-079).
#[derive(Clone, Debug)]
pub struct ParamStepping {
    pub cmd_id: String,
    pub cmd_title: String,
    pub params: Vec<ParamSpec>,
    pub values: Vec<String>,
    pub current: usize,
    focus_requested: bool,
    pub error: Option<String>,
}

impl ParamStepping {
    fn from_spec(spec: &CommandSpec) -> Self {
        let values = spec.params.iter().map(default_value_text).collect();
        Self {
            cmd_id: spec.id.clone(),
            cmd_title: crate::i18n::command_title(spec),
            params: spec.params.clone(),
            values,
            current: 0,
            focus_requested: true,
            error: None,
        }
    }

    fn build_params(&self) -> Params {
        let mut given = Params::new();
        for (spec, val) in self.params.iter().zip(&self.values) {
            let trimmed = val.trim();
            if trimmed.is_empty() && (spec.default.is_some() || spec.keep) {
                continue;
            }
            if !trimmed.is_empty() {
                given.0.insert(spec.name.clone(), Value::Text(val.clone()));
            }
        }
        given
    }
}

fn default_value_text(p: &ParamSpec) -> String {
    match &p.default {
        Some(Value::Text(s)) => s.clone(),
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::Num(n)) | Some(Value::Angle(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Length(nm)) => ticad_model::units::fmt_mm(*nm),
        None => String::new(),
    }
}

fn palette_can_step_back(state: &ShellState) -> bool {
    if state.editor.can_step_back() {
        return true;
    }
    state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|r| r.tool_back().has_handler())
        })
        .unwrap_or(false)
}

/// Command palette overlay state (ARCH_UI_003, UIG-076..079).
pub struct CommandPalette {
    open: bool,
    query: String,
    selected: usize,
    matches: Vec<PaletteRow>,
    last_query: Option<String>,
    last_snap_rev: Option<u64>,
    last_can_step_back: Option<bool>,
    just_opened: bool,
    stepping: Option<ParamStepping>,
    goto: PaletteGotoState,
    recent: Vec<String>,
    last_rect: Option<egui::Rect>,
    catalog: std::collections::HashMap<String, CachedRowMeta>,
    catalog_locale: String,
    catalog_reg_ptr: usize,
    prebuilt: Prebuilt,
    opened_once: bool,
    ui_list_builds: u64,
    /// The preloaded glyphs and the font atlas fill ratio that followed.
    glyphs: Option<(GlyphKey, f32)>,
}

impl Default for CommandPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandPalette {
    pub fn new() -> Self {
        Self {
            open: false,
            query: String::new(),
            selected: 0,
            matches: Vec::new(),
            last_query: None,
            last_snap_rev: None,
            last_can_step_back: None,
            just_opened: false,
            stepping: None,
            goto: PaletteGotoState::new(),
            recent: Vec::new(),
            last_rect: None,
            catalog: std::collections::HashMap::new(),
            catalog_locale: String::new(),
            catalog_reg_ptr: 0,
            prebuilt: Prebuilt::default(),
            opened_once: false,
            ui_list_builds: 0,
            glyphs: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.last_query = None;
        self.just_opened = true;
        self.stepping = None;
        self.goto.clear();
    }

    /// Open the command palette pre-filled with an initial query string.
    pub fn open_with(&mut self, query: &str) {
        self.open();
        self.query = query.to_owned();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.just_opened = false;
        self.stepping = None;
        self.goto.clear();
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, q: &str) {
        self.query = q.to_string();
        self.selected = 0;
        self.last_query = None;
    }

    pub fn matches(&self) -> &[PaletteRow] {
        &self.matches
    }

    pub fn is_goto_mode(&self) -> bool {
        PaletteGotoState::is_goto_query(&self.query)
    }

    pub fn goto_matches(&self) -> &[GotoRow] {
        self.goto.matches()
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn stepping(&self) -> Option<&ParamStepping> {
        self.stepping.as_ref()
    }

    pub fn rect(&self) -> Option<egui::Rect> {
        self.last_rect
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    pub fn record_recent(&mut self, id: &str) {
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.to_string());
        self.recent.truncate(MAX_RECENT);
    }

    /// Pre-build the command catalog off the frame hot path.
    pub fn warm(&mut self, state: &ShellState) {
        self.refresh_matches_with_ctx(state, None);
    }

    /// Until the palette is first opened, keep the match list of the empty query built for the
    /// current state on a worker thread, so that the first open does not build it on the UI
    /// thread.
    pub fn prepare(&mut self, state: &ShellState) {
        if self.opened_once {
            self.prebuilt.rows = None;
            return;
        }
        self.prebuilt.poll();
        if self.prebuilt.building.is_some() {
            return;
        }
        let Some(key) = state_key(state) else {
            return;
        };
        if self.prebuilt.is_for(&key) {
            return;
        }
        let handle = state.handle.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("ticad-palette".into())
            .spawn(move || {
                let _ = tx.send(handle.read(all_rows));
            });
        if let Ok(worker) = spawned {
            self.prebuilt.building = Some((key, rx));
            // The one before has sent its list, so it has at most its handle left to drop.
            self.prebuilt.worker = Some(worker);
        }
    }

    /// `true` when the list built by [`Self::prepare`] is ready for the current state.
    pub fn is_list_ready(&mut self, state: &ShellState) -> bool {
        self.prebuilt.poll();
        state_key(state).is_some_and(|key| self.prebuilt.is_for(&key))
    }

    /// Match lists built on the UI thread since the palette was made.
    pub fn ui_list_builds(&self) -> u64 {
        self.ui_list_builds
    }

    /// Take the prebuilt list as the matches, if it is of the current state and the palette has
    /// just opened with no query.
    fn adopt_prebuilt(&mut self, state: &ShellState) -> bool {
        if self.last_query.is_some() || !self.query.is_empty() || !self.is_list_ready(state) {
            return false;
        }
        let Some((_, mut rows)) = self.prebuilt.rows.take() else {
            return false;
        };
        sort_rows(&mut rows, &self.recent);
        self.goto.clear();
        self.matches = rows;
        self.last_query = Some(String::new());
        self.last_snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        self.last_can_step_back = Some(palette_can_step_back(state));
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
        true
    }

    /// Rasterise, ahead of the first open, every glyph the palette's rows can draw, so that
    /// opening it uploads nothing new to the font texture. Call inside an egui pass.
    pub fn preload_glyphs(&mut self, ctx: &egui::Context, tokens: &Tokens) {
        if self.opened_once {
            return;
        }
        let pixels_per_point = ctx.pixels_per_point();
        let key = GlyphKey {
            pixels_per_point: pixels_per_point.to_bits(),
            locale: crate::i18n::locale(),
            fonts: [
                tokens.text_body.clone(),
                tokens.text_small.clone(),
                tokens.text_mono.clone(),
            ],
            catalog_len: self.catalog.len(),
        };
        // A fill ratio below the one left behind means egui has emptied its atlas since.
        let fill = ctx.fonts(|f| f.font_atlas_fill_ratio());
        if self
            .glyphs
            .as_ref()
            .is_some_and(|(k, filled)| *k == key && fill >= *filled)
        {
            return;
        }

        let mut chars: std::collections::BTreeSet<char> =
            (' '..='~').chain(PRELOAD_SYMBOLS.chars()).collect();
        for meta in self.catalog.values() {
            chars.extend(meta.title.chars());
            chars.extend(meta.menu.iter().flat_map(|m| m.chars()));
            chars.extend(meta.bindings.iter().flat_map(|b| b.chars()));
            chars.extend(meta.tl_form.chars());
        }
        for message in [
            crate::tr!(
                "palette-search-hint",
                context: "Hint text in command palette search box"
            ),
            crate::tr!(
                "palette-no-matches",
                context: "Empty state in command palette when no commands match"
            ),
            crate::tr!(
                "palette-disabled-reason",
                context: "Disabled command reason label in command palette",
                reason = ""
            ),
        ] {
            chars.extend(message.chars());
        }
        let sample: String = chars.into_iter().filter(|c| !c.is_control()).collect();
        for font in &key.fonts {
            for bin in 0..SUBPIXEL_BINS {
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &sample,
                    f32::from(bin) / f32::from(SUBPIXEL_BINS) / pixels_per_point,
                    egui::TextFormat {
                        font_id: font.clone(),
                        ..Default::default()
                    },
                );
                ctx.fonts_mut(|f| f.layout_job(job));
            }
        }
        let filled = ctx.fonts(|f| f.font_atlas_fill_ratio());
        self.glyphs = Some((key, filled));
    }

    /// Recompute `matches` from the registry and latest snapshot on the calling thread.
    pub fn refresh_matches(&mut self, state: &ShellState) {
        self.refresh_matches_with_ctx(state, None);
    }

    fn refresh_matches_with_ctx(&mut self, state: &ShellState, ctx: Option<&egui::Context>) {
        if PaletteGotoState::is_goto_query(&self.query) {
            self.goto.refresh(state, &self.query, ctx);
            self.matches.clear();
            self.last_query = Some(self.query.clone());
            self.last_snap_rev = state.snapshot.as_ref().map(|s| s.rev);
            self.last_can_step_back = Some(palette_can_step_back(state));
            let len = self.goto.matches().len();
            if len == 0 {
                self.selected = 0;
            } else if self.selected >= len {
                self.selected = len - 1;
            }
            return;
        }
        self.goto.clear();
        self.ui_list_builds += 1;
        let query = &self.query;
        let active_locale = crate::i18n::locale();
        let dispatcher = state.handle.dispatcher();
        let reg_arc = dispatcher.as_ref().and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|_| d.clone())
        });
        let Some(reg_disp) = reg_arc else {
            self.matches.clear();
            return;
        };
        let Some(reg) = reg_disp.as_any().downcast_ref::<Registry>() else {
            self.matches.clear();
            return;
        };
        let reg_ptr = std::sync::Arc::as_ptr(&reg_disp) as *const () as usize;

        if self.catalog.is_empty()
            || self.catalog_locale != active_locale
            || self.catalog_reg_ptr != reg_ptr
        {
            self.catalog.clear();
            for (spec, _) in ticad_edit::palette::search_specs(reg, "") {
                self.catalog.insert(spec.id.clone(), CachedRowMeta::of(spec));
            }
            self.catalog_locale = active_locale;
            self.catalog_reg_ptr = reg_ptr;
        }

        let raw = state
            .handle
            .read(|engine| ticad_edit::palette::search(reg, query, engine));

        let mut rows: Vec<PaletteRow> = raw
            .into_iter()
            .filter_map(|m| {
                let meta = match self.catalog.get(&m.id) {
                    Some(existing) => existing,
                    None => {
                        let spec = reg.get(&m.id)?;
                        self.catalog
                            .entry(m.id.clone())
                            .or_insert_with(|| CachedRowMeta::of(spec))
                    }
                };
                Some(meta.row(m))
            })
            .collect();
        sort_rows(&mut rows, &self.recent);

        self.matches = rows;
        self.last_query = Some(self.query.clone());
        self.last_snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        self.last_can_step_back = Some(palette_can_step_back(state));
        if self.matches.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.matches.len() {
            self.selected = self.matches.len() - 1;
        }
    }

    /// Draw the palette overlay if open, handling keyboard and pointer interaction.
    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState, regions: &RegionRects) {
        if !self.open {
            self.last_rect = None;
            return;
        }

        // Close on Escape (UIG-076).
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close();
            return;
        }

        state.sync_tool_back_handler();
        if self.goto.poll() {
            let len = self.goto.matches().len();
            if len == 0 {
                self.selected = 0;
            } else if self.selected >= len {
                self.selected = len - 1;
            }
        }
        let snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        let can_step_back = palette_can_step_back(state);
        if self.stepping.is_none()
            && (self.last_query.as_deref() != Some(self.query.as_str())
                || self.last_snap_rev != snap_rev
                || self.last_can_step_back != Some(can_step_back))
            && !self.adopt_prebuilt(state)
        {
            self.refresh_matches_with_ctx(state, Some(ctx));
        }
        self.opened_once = true;

        let tokens = &state.ui_tokens;
        let anchor_rect = regions
            .canvas
            .or(regions.dock_area)
            .unwrap_or_else(|| ctx.content_rect());
        let width = (PALETTE_GRID_WIDTH * tokens.grid)
            .min((anchor_rect.width() - 2.0 * tokens.space_l).max(200.0));
        let top_left = egui::pos2(
            anchor_rect.center().x - width * 0.5,
            anchor_rect.top() + tokens.space_l,
        );

        let mut invoke_cmd: Option<(String, Params)> = None;
        let mut enter_step_for: Option<String> = None;
        let mut clicked_outside = false;

        let area_resp = egui::Area::new(egui::Id::unique("command_palette_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(top_left)
            .show(ctx, |ui| {
                ui.set_width(width);
                let frame_resp = egui::Frame::new()
                    .fill(tokens.bg_tooltip)
                    .stroke(egui::Stroke::new(1.0, tokens.border_control))
                    .corner_radius(tokens.radius)
                    .inner_margin(tokens.space_m)
                    .show(ui, |ui| {
                        ui.set_width(width - 2.0 * tokens.space_m);
                        if self.stepping.is_some() {
                            self.draw_stepping(ui, state, &mut invoke_cmd);
                        } else {
                            self.draw_search(ui, state, &mut invoke_cmd, &mut enter_step_for);
                        }
                    });
                frame_resp.response.rect
            });

        let frame_rect = area_resp.inner;
        self.last_rect = Some(frame_rect);

        // Close on click outside (UIG-076), ignoring the frame on which it opened.
        if !self.just_opened
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
            && !frame_rect.contains(pos)
        {
            clicked_outside = true;
        }
        self.just_opened = false;

        if clicked_outside {
            self.close();
            return;
        }

        if let Some(cmd_id) = enter_step_for {
            let spec = state.handle.dispatcher().and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .and_then(|r| r.get(&cmd_id).cloned())
            });
            if let Some(spec) = spec {
                self.stepping = Some(ParamStepping::from_spec(&spec));
            }
        }

        if let Some((cmd_id, params)) = invoke_cmd {
            state.send_command(&cmd_id, params);
            self.record_recent(&cmd_id);
            self.close();
        }
    }

    fn draw_search(
        &mut self,
        ui: &mut egui::Ui,
        state: &ShellState,
        invoke_cmd: &mut Option<(String, Params)>,
        enter_step_for: &mut Option<String>,
    ) {
        let tokens = &state.ui_tokens;

        // Handle Up/Down/Enter before TextEdit consumes or ignores them.
        let (up, down, enter) = ui.input_mut(|i| {
            let u = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            let d = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            let e = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            (u, d, e)
        });

        let edit_resp = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .id(egui::Id::unique("command_palette_query"))
                .desired_width(f32::INFINITY)
                .hint_text(crate::tr!(
                    "palette-search-hint",
                    context: "Hint text in command palette search box"
                ))
                .font(tokens.text_body.clone()),
        );
        if self.just_opened {
            edit_resp.request_focus();
        }
        if edit_resp.changed() {
            self.selected = 0;
            self.refresh_matches_with_ctx(state, Some(ui.ctx()));
        }

        if self.is_goto_mode() {
            self.draw_goto_results(ui, state, up, down, enter, invoke_cmd);
            return;
        }

        if !self.matches.is_empty() {
            if down {
                self.selected = (self.selected + 1) % self.matches.len();
            }
            if up {
                self.selected = if self.selected == 0 {
                    self.matches.len() - 1
                } else {
                    self.selected - 1
                };
            }
        }

        if enter
            && let Some(row) = self.matches.get(self.selected).cloned()
            && row.enabled
        {
            self.activate_row(state, &row.id, invoke_cmd, enter_step_for);
            return;
        }

        ui.add_space(tokens.space_s);
        ui.separator();
        ui.add_space(tokens.space_s);

        if self.matches.is_empty() {
            ui.label(
                egui::RichText::new(crate::tr!(
                    "palette-no-matches",
                    context: "Empty state in command palette when no commands match"
                ))
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
            );
            return;
        }

        let row_h = tokens.row * 1.65;
        let query_lower = self.query.to_lowercase();
        let query_words: Vec<&str> = query_lower.split_whitespace().collect();
        let mut clicked_id: Option<String> = None;

        egui::ScrollArea::vertical()
            .max_height(MAX_LIST_HEIGHT)
            .auto_shrink([false, true])
            .show_rows(ui, row_h, self.matches.len(), |ui, range| {
                for idx in range {
                    let row = &self.matches[idx];
                    let is_selected = idx == self.selected;
                    let clicked =
                        draw_palette_row(ui, tokens, row, is_selected, &query_words, row_h);
                    if clicked {
                        self.selected = idx;
                        if row.enabled {
                            clicked_id = Some(row.id.clone());
                        }
                    }
                }
            });

        if let Some(cmd_id) = clicked_id {
            self.activate_row(state, &cmd_id, invoke_cmd, enter_step_for);
        }
    }

    fn draw_goto_results(
        &mut self,
        ui: &mut egui::Ui,
        state: &ShellState,
        up: bool,
        down: bool,
        enter: bool,
        invoke_cmd: &mut Option<(String, Params)>,
    ) {
        let tokens = &state.ui_tokens;
        let len = self.goto.matches().len();
        let mut selection_moved = false;
        if len > 0 {
            if down {
                self.selected = (self.selected + 1) % len;
                selection_moved = true;
            }
            if up {
                self.selected = if self.selected == 0 {
                    len - 1
                } else {
                    self.selected - 1
                };
                selection_moved = true;
            }
        }

        if enter && let Some(row) = self.goto.matches().get(self.selected) {
            *invoke_cmd = Some((
                "view.goto".to_string(),
                Params::new().text("target", &row.target),
            ));
            return;
        }

        ui.add_space(tokens.space_s);
        ui.separator();
        ui.add_space(tokens.space_s);

        if len == 0 {
            let msg = if self.goto.is_searching() {
                crate::tr!(
                    "palette-goto-searching",
                    context: "Loading indicator in palette go-to mode for large boards"
                )
            } else {
                crate::tr!(
                    "palette-goto-no-matches",
                    context: "Empty state in palette go-to mode when no targets match"
                )
            };
            ui.label(
                egui::RichText::new(msg)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
            );
            return;
        }

        let row_h = tokens.row * 1.4;
        let mut clicked_target: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("palette_goto_results")
            .max_height(MAX_LIST_HEIGHT)
            .auto_shrink([false, true])
            .show_rows(ui, row_h, len, |ui, range| {
                if selection_moved {
                    let row_step = row_h + ui.spacing().item_spacing.y;
                    let row_y =
                        ui.cursor().top() + (self.selected as f32 - range.start as f32) * row_step;
                    let target_rect = egui::Rect::from_min_size(
                        egui::pos2(ui.cursor().left(), row_y),
                        egui::vec2(ui.available_width().max(1.0), row_h),
                    );
                    ui.scroll_to_rect(target_rect, None);
                }
                for idx in range {
                    let row = &self.goto.matches()[idx];
                    let is_selected = idx == self.selected;
                    if draw_goto_row(ui, tokens, row, is_selected, row_h) {
                        self.selected = idx;
                        clicked_target = Some(row.target.clone());
                    }
                }
            });

        if let Some(target) = clicked_target {
            *invoke_cmd = Some((
                "view.goto".to_string(),
                Params::new().text("target", &target),
            ));
        }
    }

    fn activate_row(
        &self,
        state: &ShellState,
        cmd_id: &str,
        invoke_cmd: &mut Option<(String, Params)>,
        enter_step_for: &mut Option<String>,
    ) {
        let has_params = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .and_then(|r| r.get(cmd_id).map(|s| !s.params.is_empty()))
            })
            .unwrap_or(false);

        if has_params {
            *enter_step_for = Some(cmd_id.to_string());
        } else {
            *invoke_cmd = Some((cmd_id.to_string(), Params::new()));
        }
    }

    fn draw_stepping(
        &mut self,
        ui: &mut egui::Ui,
        state: &ShellState,
        invoke_cmd: &mut Option<(String, Params)>,
    ) {
        let tokens = &state.ui_tokens;
        let Some(step) = &mut self.stepping else {
            return;
        };

        let (tab, shift_tab, enter) = ui.input_mut(|i| {
            let st = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
            let t = i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
            let e = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            (t, st, e)
        });

        let total = step.params.len();
        if shift_tab && total > 0 {
            step.current = if step.current == 0 {
                total - 1
            } else {
                step.current - 1
            };
            step.focus_requested = true;
            step.error = None;
        } else if tab && total > 0 {
            step.current = (step.current + 1) % total;
            step.focus_requested = true;
            step.error = None;
        }

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&step.cmd_title)
                    .font(tokens.text_heading.clone())
                    .color(tokens.fg_text),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(crate::tr!(
                        "palette-step-progress",
                        context: "Parameter step indicator in command palette",
                        current = step.current + 1,
                        total = total
                    ))
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
                );
            });
        });
        ui.add_space(tokens.space_s);

        // Breadcrumb strip of all parameters so the user sees what is filled / remaining.
        ui.horizontal_wrapped(|ui| {
            for (idx, p) in step.params.iter().enumerate() {
                let val_preview = if step.values[idx].is_empty() {
                    "…"
                } else {
                    step.values[idx].as_str()
                };
                let label = format!("{}: {val_preview}", p.name);
                let color = if idx == step.current {
                    tokens.accent
                } else {
                    tokens.fg_inactive
                };
                ui.label(
                    egui::RichText::new(label)
                        .font(tokens.text_small.clone())
                        .color(color),
                );
            }
        });
        ui.add_space(tokens.space_s);

        let param = &step.params[step.current];
        let req_tag = if param.is_required() {
            crate::tr!(
                "palette-param-required",
                context: "Parameter requirement tag in command palette"
            )
        } else {
            crate::tr!(
                "palette-param-optional",
                context: "Parameter requirement tag in command palette"
            )
        };
        let header = match param.unit.as_deref() {
            Some(unit) => crate::tr!(
                "palette-param-header-unit",
                context: "Parameter header in command palette with unit",
                name = param.name.as_str(),
                ty = param.ty.name(),
                unit = unit,
                req = req_tag.as_str(),
            ),
            None => crate::tr!(
                "palette-param-header",
                context: "Parameter header in command palette without unit",
                name = param.name.as_str(),
                ty = param.ty.name(),
                req = req_tag.as_str(),
            ),
        };
        ui.label(
            egui::RichText::new(header)
                .font(tokens.text_body.clone())
                .color(tokens.fg_text),
        );
        if !param.doc.is_empty() {
            ui.label(
                egui::RichText::new(&param.doc)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
            );
        }

        let param_id = egui::Id::unique(("command_palette_param", step.current));
        let mut output = egui::TextEdit::singleline(&mut step.values[step.current])
            .id(param_id)
            .desired_width(f32::INFINITY)
            .font(tokens.text_body.clone())
            .show(ui);
        if step.focus_requested {
            output.response.request_focus();
            let len = step.values[step.current].chars().count();
            output
                .state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
            output.state.store(ui.ctx(), param_id);
            step.focus_requested = false;
        }
        if output.response.changed() {
            step.error = None;
        }

        if let Some(err) = &step.error {
            ui.add_space(tokens.space_s);
            ui.label(
                egui::RichText::new(err)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_negative),
            );
        }

        ui.add_space(tokens.space_s);
        ui.label(
            egui::RichText::new(crate::tr!(
                "palette-step-help",
                context: "Keyboard shortcuts hint during parameter stepping"
            ))
            .font(tokens.text_small.clone())
            .color(tokens.fg_inactive),
        );

        if enter {
            let given = step.build_params();
            let bound = state.handle.dispatcher().and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| bind(&step.cmd_id, &step.params, &given, &r.units().get()))
            });
            match bound {
                Some(Ok(params)) => {
                    *invoke_cmd = Some((step.cmd_id.clone(), params));
                }
                Some(Err(err)) => {
                    // If a later required parameter is still empty, step to it instead of failing.
                    if let Some(next_missing) = ((step.current + 1)..total)
                        .find(|&i| step.params[i].is_required() && step.values[i].trim().is_empty())
                        && (!step.params[step.current].is_required()
                            || !step.values[step.current].trim().is_empty()
                            || step.params[step.current].ty == ParamType::Text)
                    {
                        step.current = next_missing;
                        step.focus_requested = true;
                        step.error = None;
                    } else {
                        step.error = Some(err);
                        step.focus_requested = true;
                    }
                }
                None => {
                    *invoke_cmd = Some((step.cmd_id.clone(), given));
                }
            }
        }
    }
}

fn draw_palette_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    row: &PaletteRow,
    selected: bool,
    query_words: &[&str],
    row_height: f32,
) -> bool {
    let avail_w = ui.available_width();
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(avail_w, row_height), egui::Sense::click());
    resp.widget_info(|| {
        let mut label = row.title.clone();
        if !row.bindings.is_empty() {
            label.push_str(&format!(" ({})", row.bindings.join(", ")));
        }
        if let Some(reason) = &row.disabled_reason {
            let msg = crate::tr!(
                "palette-disabled-reason",
                context: "Disabled command reason label in command palette",
                reason = reason.as_str()
            );
            label.push_str(&format!(" [{msg}]"));
        }
        egui::WidgetInfo::labeled(egui::Role::Button, row.enabled, label)
    });

    let bg = if selected {
        tokens.sel_bg
    } else if resp.hovered() {
        tokens.bg_view_alt
    } else {
        tokens.bg_tooltip
    };
    ui.painter().rect_filled(rect, tokens.radius, bg);

    let fg_primary = if !row.enabled {
        tokens.fg_inactive
    } else if selected {
        tokens.sel_fg
    } else {
        tokens.fg_text
    };
    let fg_secondary = if selected && row.enabled {
        tokens.sel_fg
    } else {
        tokens.fg_inactive
    };

    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(tokens.space_m, tokens.space_s * 0.5)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );

    // Top line: 16px icon badge + highlighted title + menu path + key bindings.
    child_ui.horizontal(|ui| {
        // 16x16 icon slot (UIG-035, UIG-078).
        let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        let glyph = icon_glyph(row.icon.as_deref(), &row.id);
        ui.painter().rect_stroke(
            icon_rect,
            2.0,
            egui::Stroke::new(1.0, fg_secondary),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            tokens.text_small.clone(),
            fg_primary,
        );

        let title_job = highlighted_title(
            &row.title,
            query_words,
            &tokens.text_body,
            fg_primary,
            tokens.accent,
        );
        ui.label(title_job);

        if let Some(menu) = &row.menu {
            ui.label(
                egui::RichText::new(menu)
                    .font(tokens.text_small.clone())
                    .color(fg_secondary),
            );
        }

        if !row.bindings.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(row.bindings.join(", "))
                        .font(tokens.text_mono.clone())
                        .color(fg_primary),
                );
            });
        }
    });

    // Bottom line: tl form + optional disabled reason.
    child_ui.horizontal(|ui| {
        ui.add_space(16.0 + tokens.space_s);
        ui.label(
            egui::RichText::new(&row.tl_form)
                .font(tokens.text_mono.clone())
                .color(fg_secondary),
        );
        if let Some(reason) = &row.disabled_reason {
            let msg = crate::tr!(
                "palette-disabled-reason",
                context: "Disabled command reason label in command palette",
                reason = reason.as_str()
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(msg)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_inactive),
                );
            });
        }
    });

    resp.clicked()
}

fn icon_glyph(icon: Option<&str>, id: &str) -> String {
    let source = icon.unwrap_or(id);
    source
        .chars()
        .find(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "·".to_string())
}

fn highlighted_title(
    title: &str,
    query_words: &[&str],
    font: &egui::FontId,
    normal_color: egui::Color32,
    highlight_color: egui::Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    if query_words.is_empty() {
        job.append(
            title,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: normal_color,
                ..Default::default()
            },
        );
        return job;
    }

    let chars: Vec<char> = title.chars().collect();
    let lower_chars: Vec<char> = title.to_lowercase().chars().collect();
    let mut matched = vec![false; chars.len()];

    for qw in query_words {
        let q_chars: Vec<char> = qw.chars().collect();
        if q_chars.is_empty() {
            continue;
        }
        // Prefer contiguous substring match; fall back to subsequence match.
        let mut found_substr = false;
        if q_chars.len() <= lower_chars.len() {
            for start in 0..=lower_chars.len() - q_chars.len() {
                if lower_chars[start..start + q_chars.len()] == q_chars[..] {
                    for m in &mut matched[start..start + q_chars.len()] {
                        *m = true;
                    }
                    found_substr = true;
                    break;
                }
            }
        }
        if !found_substr {
            let mut qi = 0;
            for (ci, &lc) in lower_chars.iter().enumerate() {
                if qi < q_chars.len() && lc == q_chars[qi] {
                    matched[ci] = true;
                    qi += 1;
                }
            }
        }
    }

    let mut i = 0;
    while i < chars.len() {
        let is_hl = matched[i];
        let start = i;
        while i < chars.len() && matched[i] == is_hl {
            i += 1;
        }
        let seg: String = chars[start..i].iter().collect();
        job.append(
            &seg,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: if is_hl { highlight_color } else { normal_color },
                ..Default::default()
            },
        );
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_value_text_formats_all_types() {
        assert_eq!(
            default_value_text(&ParamSpec::optional(
                "a",
                ParamType::Text,
                Value::Text("top".into())
            )),
            "top"
        );
        assert_eq!(
            default_value_text(&ParamSpec::optional("b", ParamType::Int, Value::Int(42))),
            "42"
        );
        assert_eq!(
            default_value_text(&ParamSpec::optional(
                "c",
                ParamType::Bool,
                Value::Bool(true)
            )),
            "true"
        );
        assert_eq!(
            default_value_text(&ParamSpec::optional(
                "d",
                ParamType::Length,
                Value::Length(1_500_000)
            )),
            "1.5"
        );
        assert_eq!(
            default_value_text(&ParamSpec::required("e", ParamType::Text)),
            ""
        );
    }

    #[test]
    fn highlighted_title_marks_matched_segments() {
        let font = egui::FontId::proportional(13.0);
        let normal = egui::Color32::WHITE;
        let hl = egui::Color32::LIGHT_BLUE;
        let job = highlighted_title("Move Footprint", &["fp"], &font, normal, hl);
        let hl_text: String = job
            .sections
            .iter()
            .filter(|s| s.format.color == hl)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(hl_text, "Fp");
    }

    #[test]
    fn record_recent_moves_latest_to_front() {
        let mut p = CommandPalette::new();
        p.record_recent("a.one");
        p.record_recent("b.two");
        p.record_recent("a.one");
        assert_eq!(p.recent(), ["a.one", "b.two"]);
    }

    #[test]
    fn enabled_state_updates_when_non_rev_state_changes() {
        let state = ShellState::new(
            ticad_engine::handle::EngineHandle::spawn(ticad_dsl::front_end_engine()),
            crate::Live::default(),
        );
        let disp = state.handle.dispatcher().expect("dispatcher");
        let reg = disp.as_any().downcast_ref::<Registry>().expect("registry");

        let mut p = CommandPalette::new();
        p.warm(&state);
        p.open_with("cursor.click");
        p.refresh_matches(&state);
        let row_before = p
            .matches()
            .iter()
            .find(|r| r.id == "cursor.click")
            .expect("cursor.click row");
        assert!(!row_before.enabled, "cursor.click disabled without handler");

        // Install cursor_click handler without changing snapshot rev.
        reg.cursor_click().set_handler(|_| true);
        p.refresh_matches(&state);
        let row_after = p
            .matches()
            .iter()
            .find(|r| r.id == "cursor.click")
            .expect("cursor.click row");
        assert!(row_after.enabled, "cursor.click must reflect live enabled state");
    }

    #[test]
    fn catalog_refreshes_when_dispatcher_changes() {
        let mut reg1 = Registry::new();
        let mut spec1 = ticad_edit::registry::CommandSpec::new("test.first", "First Command");
        spec1.read_only = true;
        let _ = reg1.register(spec1, Box::new(|_, _| ticad_engine::Reply::text("ok")));
        let mut eng1 = ticad_engine::Engine::new();
        eng1.set_dispatch(std::sync::Arc::new(reg1));
        let mut state = ShellState::new(
            ticad_engine::handle::EngineHandle::spawn(eng1),
            crate::Live::default(),
        );

        let mut p = CommandPalette::new();
        p.warm(&state);

        // Replace dispatcher with a registry containing a new command.
        let mut reg2 = Registry::new();
        let mut spec1 = ticad_edit::registry::CommandSpec::new("test.first", "First Command");
        spec1.read_only = true;
        let _ = reg2.register(spec1, Box::new(|_, _| ticad_engine::Reply::text("ok")));
        let mut spec2 = ticad_edit::registry::CommandSpec::new("test.second", "Second Command");
        spec2.read_only = true;
        let _ = reg2.register(spec2, Box::new(|_, _| ticad_engine::Reply::text("ok")));
        let mut eng2 = ticad_engine::Engine::new();
        eng2.set_dispatch(std::sync::Arc::new(reg2));
        state.handle = ticad_engine::handle::EngineHandle::spawn(eng2);

        p.open_with("test.second");
        p.refresh_matches(&state);
        assert!(
            p.matches().iter().any(|r| r.id == "test.second"),
            "newly registered command must not be dropped by stale catalog"
        );
    }
}
