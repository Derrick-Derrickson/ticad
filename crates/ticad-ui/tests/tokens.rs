use std::sync::{Arc, Mutex};
use ticad_edit::theme::ThemePreference;
use ticad_engine::handle::EngineHandle;
use ticad_ui::app::HeadlessShell;
use ticad_ui::tokens::{
    contrast_ratio, PortalColorScheme, PortalSource, ThemeMode, ThemeResolver, Tokens, PT_TO_PX,
};

struct FakePortal {
    scheme: Arc<Mutex<Option<PortalColorScheme>>>,
}

impl FakePortal {
    fn new(initial: Option<PortalColorScheme>) -> (Self, Arc<Mutex<Option<PortalColorScheme>>>) {
        let scheme = Arc::new(Mutex::new(initial));
        (
            Self {
                scheme: scheme.clone(),
            },
            scheme,
        )
    }
}

impl PortalSource for FakePortal {
    fn color_scheme(&self) -> Option<PortalColorScheme> {
        *self.scheme.lock().unwrap()
    }
}

// req: REQ_UI_091
#[test]
fn req_ui_091_follows_system_theme() {
    let (portal, slot) = FakePortal::new(Some(PortalColorScheme::PreferDark));
    let mut resolver = ThemeResolver::new(Box::new(portal));

    // In System mode, the resolved theme tracks the faked portal value.
    assert_eq!(resolver.preference(), ThemePreference::System);
    assert_eq!(resolver.resolve(), ThemeMode::Dark);

    let ctx = egui::Context::default();
    let dark_tokens = Tokens::for_theme(resolver.resolve());
    dark_tokens.apply(&ctx);
    let active = ctx.style_of(ctx.theme());
    assert!(active.visuals.dark_mode);
    assert_eq!(active.visuals.window_fill, dark_tokens.bg_window);

    // Portal switches to light -> System mode switches the token set to light.
    *slot.lock().unwrap() = Some(PortalColorScheme::PreferLight);
    resolver.refresh_portal();
    assert_eq!(resolver.resolve(), ThemeMode::Light);

    let light_tokens = Tokens::for_theme(resolver.resolve());
    light_tokens.apply(&ctx);
    let active = ctx.style_of(ctx.theme());
    assert!(!active.visuals.dark_mode);
    assert_eq!(active.visuals.window_fill, light_tokens.bg_window);
    assert_ne!(dark_tokens.bg_window, light_tokens.bg_window);

    // User override via ui.theme wins over the portal value.
    let engine = ticad_dsl::front_end_engine();
    let handle = EngineHandle::spawn(engine);
    let reply = handle
        .invoke_tl("ui.theme", ticad_engine::command::Params::default())
        .recv()
        .unwrap();
    assert!(reply.is_error, "missing required theme param must error");

    let mut params = ticad_engine::command::Params::default();
    params.0.insert(
        "theme".into(),
        ticad_engine::command::Value::Text("dark".into()),
    );
    let reply = handle.invoke_tl("ui.theme", params).recv().unwrap();
    assert!(!reply.is_error, "ui.theme dark failed: {}", reply.text);

    let theme_handle = handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<ticad_edit::Registry>()
                .map(|r| r.theme())
        })
        .expect("registry provides ThemeHandle");
    assert_eq!(theme_handle.get(), ThemePreference::Dark);

    resolver.set_preference(theme_handle.get());
    assert_eq!(resolver.resolve(), ThemeMode::Dark);

    // Even if the portal says light, the explicit dark override wins.
    *slot.lock().unwrap() = Some(PortalColorScheme::PreferLight);
    resolver.refresh_portal();
    assert_eq!(resolver.resolve(), ThemeMode::Dark);

    // Switching back to System restores following the portal.
    resolver.set_preference(ThemePreference::System);
    resolver.refresh_portal();
    assert_eq!(resolver.resolve(), ThemeMode::Light);

    // Drive ui.theme through HeadlessShell so ShellState::sync_theme and Core::run apply tokens
    // to the live egui::Context. HeadlessShell always starts deterministically in Dark mode.
    let mut headless = HeadlessShell::new(None, [640, 480]).expect("headless shell starts");
    headless.render_initial();
    assert_eq!(headless.shell.state.ui_tokens.mode, ThemeMode::Dark);
    let active = headless.egui_ctx().style_of(headless.egui_ctx().theme());
    assert!(active.visuals.dark_mode);
    assert_eq!(active.visuals.window_fill, Tokens::dark().bg_window);

    let set_theme = |shell: &mut HeadlessShell, value: &str| {
        let mut params = ticad_engine::command::Params::default();
        params.0.insert(
            "theme".into(),
            ticad_engine::command::Value::Text(value.into()),
        );
        let reply = shell
            .shell
            .state
            .handle
            .invoke_tl("ui.theme", params)
            .recv()
            .unwrap();
        assert!(!reply.is_error, "ui.theme {value} failed: {}", reply.text);
        shell.render_initial();
    };

    set_theme(&mut headless, "light");
    assert_eq!(headless.shell.state.ui_tokens.mode, ThemeMode::Light);
    let active = headless.egui_ctx().style_of(headless.egui_ctx().theme());
    assert!(!active.visuals.dark_mode);
    assert_eq!(active.visuals.window_fill, Tokens::light().bg_window);

    set_theme(&mut headless, "dark");
    assert_eq!(headless.shell.state.ui_tokens.mode, ThemeMode::Dark);
    let active = headless.egui_ctx().style_of(headless.egui_ctx().theme());
    assert!(active.visuals.dark_mode);
    assert_eq!(active.visuals.window_fill, Tokens::dark().bg_window);
}

// UIG-033: no UI text smaller than 8 pt at 100 % (converted to logical px at 96 dpi).
#[test]
#[allow(clippy::redundant_comparisons)] // explicit dual check against PT_TO_PX formula and 10.66 px literal
fn tokens_text_sizes_respect_minimum() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        assert!(
            tokens.text_small.size >= 8.0 * PT_TO_PX && tokens.text_small.size >= 10.66,
            "text_small ({}) must be at least 8 pt in px",
            tokens.text_small.size
        );
        assert!((tokens.text_body.size - 10.0 * PT_TO_PX).abs() < 1e-4);
        assert!((tokens.text_mono.size - 10.0 * PT_TO_PX).abs() < 1e-4);
        assert!((tokens.text_heading.size - 10.0 * PT_TO_PX).abs() < 1e-4);
        assert!((tokens.text_title.size - 13.0 * PT_TO_PX).abs() < 1e-4);
    }
}

// UIG-128 & UIG-129: every text token pair is at least 4.5:1, control borders and focus at least 3:1.
#[test]
fn tokens_meet_contrast() {
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let text_pairs = [
            ("fg.text / bg.window", tokens.fg_text, tokens.bg_window),
            (
                "fg.text / bg.window.alt",
                tokens.fg_text,
                tokens.bg_window_alt,
            ),
            ("fg.text / bg.view", tokens.fg_text, tokens.bg_view),
            ("fg.text / bg.view.alt", tokens.fg_text, tokens.bg_view_alt),
            ("fg.text / bg.button", tokens.fg_text, tokens.bg_button),
            ("fg.text / bg.tooltip", tokens.fg_text, tokens.bg_tooltip),
            ("fg.inactive / bg.window", tokens.fg_inactive, tokens.bg_window),
            ("fg.inactive / bg.view", tokens.fg_inactive, tokens.bg_view),
            ("fg.inactive / bg.button", tokens.fg_inactive, tokens.bg_button),
            ("fg.link / bg.window", tokens.fg_link, tokens.bg_window),
            ("fg.link / bg.view", tokens.fg_link, tokens.bg_view),
            ("sel.fg / sel.bg", tokens.sel_fg, tokens.sel_bg),
            ("fg.negative / bg.window", tokens.fg_negative, tokens.bg_window),
            ("fg.negative / bg.view", tokens.fg_negative, tokens.bg_view),
            ("fg.neutral / bg.window", tokens.fg_neutral, tokens.bg_window),
            ("fg.neutral / bg.view", tokens.fg_neutral, tokens.bg_view),
            ("fg.positive / bg.window", tokens.fg_positive, tokens.bg_window),
            ("fg.positive / bg.view", tokens.fg_positive, tokens.bg_view),
            (
                "fg.text / status_bg(negative)",
                tokens.fg_text,
                tokens.status_bg(tokens.fg_negative),
            ),
            (
                "fg.text / status_bg(neutral)",
                tokens.fg_text,
                tokens.status_bg(tokens.fg_neutral),
            ),
            (
                "fg.text / status_bg(positive)",
                tokens.fg_text,
                tokens.status_bg(tokens.fg_positive),
            ),
            (
                "fg.text / status_bg(agent)",
                tokens.fg_text,
                tokens.status_bg(tokens.agent),
            ),
        ];

        for (pair, fg, bg) in text_pairs {
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 4.5,
                "{name} theme {pair} contrast {ratio:.2}:1 is below 4.5:1 (UIG-128)"
            );
        }

        let non_text_pairs = [
            (
                "border.control / bg.window",
                tokens.border_control,
                tokens.bg_window,
            ),
            (
                "border.control / bg.view",
                tokens.border_control,
                tokens.bg_view,
            ),
            (
                "border.control / bg.view.alt",
                tokens.border_control,
                tokens.bg_view_alt,
            ),
            (
                "border.control / bg.button",
                tokens.border_control,
                tokens.bg_button,
            ),
            ("focus / bg.window", tokens.focus, tokens.bg_window),
            ("focus / bg.view", tokens.focus, tokens.bg_view),
            ("focus / bg.button", tokens.focus, tokens.bg_button),
            ("agent / bg.window", tokens.agent, tokens.bg_window),
            ("agent / bg.view", tokens.agent, tokens.bg_view),
        ];

        for (pair, fg, bg) in non_text_pairs {
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 3.0,
                "{name} theme {pair} contrast {ratio:.2}:1 is below 3.0:1 (UIG-129)"
            );
        }
    }
}

// UIG-051 & UIG-129: canvas stays dark in both themes, so every non-grid canvas overlay token
// must contrast at least 3:1 against canvas_bg in both dark and light UI themes.
// `canvas.grid` (#4A5055) is intentionally subtle and excluded from the 3:1 check.
#[test]
fn canvas_overlays_contrast_with_canvas_in_both_themes() {
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let overlay_tokens = [
            ("canvas.cursor", tokens.canvas_cursor),
            ("canvas.selection", tokens.canvas_selection),
            ("canvas.hover", tokens.canvas_hover),
            ("canvas.highlight", tokens.canvas_highlight),
            ("canvas.ratsnest", tokens.canvas_ratsnest),
            ("canvas.error", tokens.canvas_error),
            ("canvas.warning", tokens.canvas_warning),
            ("canvas.info", tokens.canvas_info),
            ("canvas.agent", tokens.canvas_agent),
            ("canvas.origin", tokens.canvas_origin),
        ];

        for (token_name, fg) in overlay_tokens {
            let ratio = contrast_ratio(fg, tokens.canvas_bg);
            assert!(
                ratio >= 3.0,
                "{name} theme {token_name} contrast {ratio:.2}:1 against canvas_bg is below 3.0:1 (UIG-051, UIG-129)"
            );
        }

        let palette = tokens.overlay_palette();
        let to_rgba = |c: egui::Color32| [c.r(), c.g(), c.b(), c.a()];
        assert_eq!(palette.grid, to_rgba(tokens.canvas_grid));
        assert_eq!(palette.cursor, to_rgba(tokens.canvas_cursor));
        assert_eq!(palette.selection, to_rgba(tokens.canvas_selection));
        assert_eq!(palette.error, to_rgba(tokens.canvas_error));
        assert_eq!(palette.warning, to_rgba(tokens.canvas_warning));
        assert_eq!(palette.info, to_rgba(tokens.canvas_info));
    }
}

#[test]
fn canvas_overlay_palette_contrasts_with_builtin_theme_backgrounds() {
    use ticad_edit::appearance::Color;
    use ticad_edit::canvas_theme::CanvasTheme;
    use ticad_ui::canvas::canvas_overlay_palette;
    use ticad_ui::tokens::overlay_colour;

    for name in CanvasTheme::builtin_names() {
        let theme = CanvasTheme::builtin(name).expect("builtin theme exists");
        let bg = overlay_colour([
            theme.background.r,
            theme.background.g,
            theme.background.b,
            theme.background.a,
        ]);
        let palette = canvas_overlay_palette(&theme);
        let non_grid = [
            ("cursor", palette.cursor),
            ("selection", palette.selection),
            ("hover", palette.hover),
            ("highlight", palette.highlight),
            ("ratsnest", palette.ratsnest),
            ("error", palette.error),
            ("warning", palette.warning),
            ("info", palette.info),
            ("agent", palette.agent),
            ("origin", palette.origin),
        ];

        for (role, rgba) in non_grid {
            let ratio = contrast_ratio(overlay_colour(rgba), bg);
            assert!(
                ratio >= 3.0,
                "builtin canvas theme {name} {role} contrast {ratio:.2}:1 against theme background is below 3.0:1 (UIG-051, UIG-129)"
            );
        }
    }

    // Dark canvas themes must honour their own [overlay] colours rather than falling back to Tokens.
    let mut custom_dark = CanvasTheme::standard_dark();
    custom_dark.overlay.hover = Color::rgb(0xFF, 0xCC, 0x00);
    custom_dark.overlay.highlight = Color::rgb(0x00, 0xFF, 0xAA);
    let custom_palette = canvas_overlay_palette(&custom_dark);
    assert_eq!(custom_palette.hover, [0xFF, 0xCC, 0x00, 0xFF]);
    assert_eq!(custom_palette.highlight, [0x00, 0xFF, 0xAA, 0xFF]);
}
