//! Configure ticad preferences dialog generated from the preferences schema
//! (T2.125, REQ_UI_214, REQ_UI_215, REQ_UI_216, ARCH_UI_012, UIG-090..094, UIG-104, UIG-105).

use std::collections::BTreeSet;

use egui::{Align, Layout, RichText, ScrollArea, Vec2};
use ticad_edit::prefs::{PrefsHandle, Schema, SettingDef};
use ticad_model::numeric::LengthUnit;

use crate::app::ShellState;
use crate::tokens::Tokens;
use crate::widgets::{FormSection, PropertyForm, PropertyFormOptions};

/// Canonical pages required in the preferences sidebar (REQ_UI_214).
pub const CANONICAL_PAGES: [&str; 7] = [
    "Display",
    "Editing",
    "Mouse",
    "Grids",
    "Colours",
    "Shortcuts",
    "Plugins",
];

/// Schema-driven preferences dialog ("Configure ticad").
#[derive(Debug)]
pub struct PreferencesDialog {
    open: bool,
    selected_page: String,
    search_query: String,
    form: PropertyForm,
    colours: super::prefs_colours::ColoursPage,
    performance: super::prefs_performance::PerformancePage,
    last_error: Option<String>,
}

impl Default for PreferencesDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl PreferencesDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            selected_page: CANONICAL_PAGES[0].to_owned(),
            search_query: String::new(),
            form: PropertyForm::new("preferences_dialog"),
            colours: super::prefs_colours::ColoursPage::new(),
            performance: super::prefs_performance::PerformancePage::new(),
            last_error: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.performance.refresh();
        self.last_error = None;
    }

    /// `true` while the open Performance page is still waiting for its adapter list.
    pub fn is_page_loading(&self) -> bool {
        self.open && self.selected_page == "Performance" && self.performance.is_loading()
    }

    pub fn open_page(&mut self, page: &str) {
        self.open = true;
        self.selected_page = page.to_owned();
        self.performance.refresh();
        self.last_error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn selected_page(&self) -> &str {
        &self.selected_page
    }

    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Draw the preferences dialog using `state`'s preferences handle, tokens, and display unit.
    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        let unit = state.editor.display_unit();
        let tokens = state.ui_tokens.clone();
        let Some(prefs) = state.prefs_handle.clone() else {
            self.draw_unavailable(ctx, &tokens, state.dialog_bounds);
            return;
        };
        self.draw_inner(ctx, &prefs, &tokens, unit, Some(state));
    }

    fn draw_unavailable(
        &mut self,
        ctx: &egui::Context,
        tokens: &Tokens,
        dialog_bounds: Option<egui::Rect>,
    ) {
        let mut open = self.open;
        let title = crate::tr!(
            "dialog-preferences-title",
            context: "Title of the Configure ticad preferences dialog"
        );
        let bounds = dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        egui::Window::new(title)
            .id(egui::Id::unique("dialog_preferences"))
            .collapsible(false)
            .resizable(false)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(crate::tr!(
                        "prefs-unavailable",
                        context: "Message when the preferences store is unavailable"
                    ))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
                );
                ui.add_space(tokens.space_m);
                if ui
                    .button(crate::tr!(
                        "btn-prefs-close",
                        context: "Close button in Configure ticad dialog"
                    ))
                    .clicked()
                {
                    self.open = false;
                }
            });
        if !open {
            self.open = false;
        }
    }

    /// Draw the preferences dialog directly against a `PrefsHandle` (used by [`Self::draw`] and tests).
    pub fn draw_with_prefs(
        &mut self,
        ctx: &egui::Context,
        prefs: &PrefsHandle,
        tokens: &Tokens,
        unit: LengthUnit,
    ) {
        self.draw_inner(ctx, prefs, tokens, unit, None);
    }

    fn draw_inner(
        &mut self,
        ctx: &egui::Context,
        prefs: &PrefsHandle,
        tokens: &Tokens,
        unit: LengthUnit,
        mut state: Option<&mut ShellState>,
    ) {
        if !self.open {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.open = false;
            return;
        }

        let (schema, values) = prefs.snapshot();
        let all_pages = collect_pages(&schema);
        let query = self.search_query.trim().to_owned();
        let query_lower = query.to_ascii_lowercase();

        let (visible_pages, matched_defs): (Vec<String>, Vec<&SettingDef>) = if query.is_empty() {
            (all_pages.clone(), Vec::new())
        } else {
            let matches = schema.search(&query);
            let mut pages_with_matches: BTreeSet<&str> =
                matches.iter().map(|d| d.page.as_str()).collect();
            for page in &all_pages {
                if page.to_ascii_lowercase().contains(&query_lower) {
                    pages_with_matches.insert(page.as_str());
                }
            }
            let filtered = all_pages
                .iter()
                .filter(|p| pages_with_matches.contains(p.as_str()))
                .cloned()
                .collect();
            (filtered, matches)
        };

        if !visible_pages.is_empty() && !visible_pages.contains(&self.selected_page) {
            self.selected_page = visible_pages[0].clone();
            self.last_error = None;
        } else if visible_pages.is_empty() && !all_pages.is_empty() && self.selected_page.is_empty()
        {
            self.selected_page = all_pages[0].clone();
        }

        let title = crate::tr!(
            "dialog-preferences-title",
            context: "Title of the Configure ticad preferences dialog"
        );
        let mut window_open = self.open;
        let mut close_clicked = false;
        let mut reset_clicked = false;

        let bounds = state
            .as_ref()
            .and_then(|s| s.dialog_bounds)
            .unwrap_or_else(|| ctx.content_rect());
        let margin = Vec2::splat(16.0).min(bounds.size() * 0.1);
        let avail = (bounds.size() - margin).max(Vec2::splat(80.0));
        let max_inner = (avail - Vec2::new(0.0, 30.0)).max(Vec2::splat(80.0));
        let default_sz = Vec2::new(780.0_f32.min(max_inner.x), 520.0_f32.min(max_inner.y));
        egui::Window::new(title)
            .id(egui::Id::unique("dialog_preferences"))
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_sz)
            .min_width(560.0_f32.min(max_inner.x))
            .min_height(380.0_f32.min(max_inner.y))
            .max_size(max_inner)
            .open(&mut window_open)
            .show(ctx, |ui| {
                let footer_h = tokens.control + tokens.space_s * 2.0 + 6.0;
                let content_size = ui.available_size();
                let content_height = (content_size.y - footer_h).max(40.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(content_size.x, content_height),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                    // Left: searchable sidebar of pages (UIG-094).
                    ui.allocate_ui_with_layout(
                        Vec2::new(190.0, content_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let hint = crate::tr!(
                                "prefs-search-hint",
                                context: "Placeholder text in the preferences search box"
                            );
                            let search_resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(hint),
                            );
                            crate::a11y::label_response(
                                &search_resp,
                                egui::accesskit::Role::Search,
                                crate::tr!(
                                    "prefs-search-label",
                                    context: "Accessible name for the preferences search input"
                                ),
                            );
                            ui.add_space(tokens.space_s);

                            ScrollArea::vertical()
                                .id_salt("prefs_sidebar_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if visible_pages.is_empty() {
                                        ui.label(
                                            RichText::new(crate::tr!(
                                                "prefs-search-no-matches",
                                                context: "Shown when preferences search matches nothing"
                                            ))
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_inactive),
                                        );
                                    } else {
                                         for page in &visible_pages {
                                            let selected = *page == self.selected_page;
                                            let label = crate::i18n::setting_page(page);
                                            let resp = ui.selectable_label(selected, label);
                                            if resp.clicked() {
                                                self.selected_page = page.clone();
                                                self.last_error = None;
                                            }
                                        }
                                    }
                                });
                        },
                    );

                    ui.separator();

                    // Right: selected page's schema-generated settings form.
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), content_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let page_defs: Vec<&SettingDef> = if query.is_empty() {
                                schema.page_settings(&self.selected_page)
                            } else {
                                let matching: Vec<&SettingDef> = matched_defs
                                    .iter()
                                    .copied()
                                    .filter(|d| d.page == self.selected_page)
                                    .collect();
                                if !matching.is_empty() {
                                    matching
                                } else if self
                                    .selected_page
                                    .to_ascii_lowercase()
                                    .contains(&query_lower)
                                {
                                    schema.page_settings(&self.selected_page)
                                } else {
                                    Vec::new()
                                }
                            };

                            let show_colours_editor =
                                self.selected_page == "Colours" && state.is_some();
                            // Avoid repeating the page name when PropertyForm renders a single
                            // section with the same title (e.g. "Display").
                            if page_defs.is_empty() || show_colours_editor {
                                ui.label(
                                    RichText::new(crate::i18n::setting_page(&self.selected_page))
                                        .font(tokens.text_heading.clone())
                                        .color(tokens.fg_text),
                                );
                                ui.add_space(tokens.space_s);
                            }

                            ScrollArea::both()
                                .id_salt(("prefs_page_scroll", &self.selected_page))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if visible_pages.is_empty() && !query.is_empty() {
                                        ui.label(
                                            RichText::new(crate::tr!(
                                                "prefs-search-no-matches",
                                                context: "Shown when preferences search matches nothing"
                                            ))
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_inactive),
                                        );
                                    } else if page_defs.is_empty() && !show_colours_editor {
                                        ui.label(
                                            RichText::new(crate::tr!(
                                                "prefs-page-empty",
                                                context: "Shown when a preferences page has no registered settings"
                                            ))
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_inactive),
                                        );
                                    } else {
                                        if !page_defs.is_empty() {
                                            let sections =
                                                FormSection::from_settings(&page_defs, &values);
                                            let opts = PropertyFormOptions::dialog(unit);
                                            let edits =
                                                self.form.show(ui, &sections, tokens, &opts);
                                            for edit in edits {
                                                match prefs.set_from_str(&edit.name, &edit.value) {
                                                    Ok(_) => self.last_error = None,
                                                    Err(e) => self.last_error = Some(e.to_string()),
                                                }
                                            }
                                            if show_colours_editor {
                                                ui.add_space(tokens.space_m);
                                            }
                                        }
                                        if self.selected_page == "Colours"
                                            && let Some(shell_state) = state.as_deref_mut()
                                        {
                                            self.colours.draw(ui, shell_state, tokens);
                                        }
                                        if self.selected_page == "Performance" {
                                            let render_pref = prefs
                                                .get(ticad_edit::prefs::PREF_GPU_RENDER_ADAPTER)
                                                .and_then(|v| v.as_str().map(str::to_owned))
                                                .unwrap_or_default();
                                            let compute_prefs = prefs
                                                .get(ticad_edit::prefs::PREF_GPU_COMPUTE_ADAPTERS)
                                                .and_then(|v| v.as_string_list().map(<[String]>::to_vec))
                                                .unwrap_or_default();
                                            let display_key = state
                                                .as_deref()
                                                .and_then(|s| s.gpu.as_ref())
                                                .and_then(|g| g.adapter_info.as_ref())
                                                .map(ticad_gpu::device::physical_key);
                                            self.performance.draw(
                                                ui,
                                                display_key.as_deref(),
                                                &render_pref,
                                                &compute_prefs,
                                                tokens,
                                            );
                                        }
                                    }

                                    if let Some(err) = &self.last_error {
                                        ui.add_space(tokens.space_s);
                                        ui.label(
                                            RichText::new(err)
                                                .font(tokens.text_body.clone())
                                                .color(tokens.fg_negative),
                                        );
                                    }
                                });
                        },
                    );
                },
                    );
                ui.separator();
                ui.horizontal(|ui| {
                    let has_page_settings =
                        !schema.page_settings(&self.selected_page).is_empty();
                    let can_reset = has_page_settings
                        || (self.selected_page == "Colours" && state.is_some());
                    let reset_label = crate::tr!(
                        "btn-prefs-reset-page",
                        context: "Button to reset the active preferences page to its defaults"
                    );
                    if ui
                        .add_enabled(can_reset, egui::Button::new(reset_label))
                        .clicked()
                    {
                        reset_clicked = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close_label = crate::tr!(
                            "btn-prefs-close",
                            context: "Close button in Configure ticad dialog"
                        );
                        if ui.button(close_label).clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        if reset_clicked {
            if self.selected_page == "Colours"
                && let Some(shell_state) = state
            {
                self.colours.reset_to_default(shell_state);
                self.last_error = None;
            }
            if !schema.page_settings(&self.selected_page).is_empty() {
                match prefs.reset_page(&self.selected_page) {
                    Ok(_) => {
                        self.form = PropertyForm::new("preferences_dialog");
                        self.last_error = None;
                    }
                    Err(e) => {
                        self.last_error = Some(e.to_string());
                    }
                }
            }
        }
        if close_clicked || !window_open {
            self.open = false;
        }
    }
}

fn collect_pages(schema: &Schema) -> Vec<String> {
    let mut pages: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for &p in &CANONICAL_PAGES {
        if seen.insert(p.to_owned()) {
            pages.push(p.to_owned());
        }
    }
    for p in schema.pages() {
        if seen.insert(p.to_owned()) {
            pages.push(p.to_owned());
        }
    }
    pages
}
