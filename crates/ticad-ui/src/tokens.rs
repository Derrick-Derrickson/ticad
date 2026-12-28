//! Theme colour, spacing, size and text-style tokens (ARCH_UI_011, REQ_UI_091,
//! UIG-027 to UIG-033, UIG-128, UIG-129).
//!
//! This module is the single source of UI chrome colours and sizes; widget code
//! must not contain `Color32` literals (UIG-027).

use std::process::Command;
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2};
use ticad_edit::ThemePreference;

/// Conversion factor from typographic points (1/72 in) to egui logical pixels (1/96 in at 96 dpi).
pub const PT_TO_PX: f32 = 4.0 / 3.0;

/// The colour ramp of the analysis overlay, low to high (T3.114): samples of viridis, which stays
/// ordered by lightness for every kind of colour vision, each at least 3:1 on the canvas (UIG-043).
pub const ANALYSIS_RAMP: [[u8; 4]; 5] = [
    [49, 104, 142, 255],
    [33, 144, 140, 255],
    [53, 183, 121, 255],
    [144, 215, 67, 255],
    [253, 231, 37, 255],
];
/// Background and text of the analysis overlay's legend, the same on every canvas theme.
pub const ANALYSIS_LEGEND_BG: [u8; 4] = [24, 26, 30, 230];
pub const ANALYSIS_LEGEND_FG: [u8; 4] = [252, 252, 252, 255];

/// Resolved appearance theme (dark or light).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

/// Colour, spacing, size and typography tokens for a resolved theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub mode: ThemeMode,

    // Colour tokens (UI design guide table, Breeze-based + ticad contrast adjustments).
    pub bg_window: Color32,
    pub bg_window_alt: Color32,
    pub bg_view: Color32,
    pub bg_view_alt: Color32,
    pub bg_button: Color32,
    pub bg_tooltip: Color32,
    pub fg_text: Color32,
    pub fg_inactive: Color32,
    pub fg_link: Color32,
    pub accent: Color32,
    pub focus: Color32,
    pub sel_bg: Color32,
    pub sel_fg: Color32,
    pub fg_negative: Color32,
    pub fg_neutral: Color32,
    pub fg_positive: Color32,
    pub border_control: Color32,
    pub border_subtle: Color32,
    pub agent: Color32,
    /// Identity tint for compositing pre-rendered canvas textures.
    pub image_tint: Color32,

    // Canvas and canvas-overlay colour tokens (UIG-051, UIG-129).
    // The PCB canvas stays dark in both dark and light UI themes, so canvas overlay
    // colours contrast with `canvas_bg` in both themes rather than following chrome ink.
    pub canvas_bg: Color32,
    pub canvas_grid: Color32,
    pub canvas_cursor: Color32,
    pub canvas_selection: Color32,
    pub canvas_hover: Color32,
    pub canvas_highlight: Color32,
    pub canvas_ratsnest: Color32,
    pub canvas_error: Color32,
    pub canvas_warning: Color32,
    pub canvas_info: Color32,
    pub canvas_agent: Color32,
    pub canvas_origin: Color32,

    // Spacing and size tokens (logical pixels, Kirigami units).
    pub space_s: f32,
    pub space_m: f32,
    pub space_l: f32,
    pub radius: f32,
    pub grid: f32,
    pub row: f32,
    pub control: f32,

    // Typography tokens (UIG-033).
    pub text_body: FontId,
    pub text_small: FontId,
    pub text_mono: FontId,
    pub text_heading: FontId,
    pub text_title: FontId,
}

impl Tokens {
    /// Breeze-based dark theme tokens.
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_window: Color32::from_rgb(0x20, 0x23, 0x26),
            bg_window_alt: Color32::from_rgb(0x29, 0x2C, 0x30),
            bg_view: Color32::from_rgb(0x14, 0x16, 0x18),
            bg_view_alt: Color32::from_rgb(0x1D, 0x1F, 0x22),
            bg_button: Color32::from_rgb(0x29, 0x2C, 0x30),
            bg_tooltip: Color32::from_rgb(0x29, 0x2C, 0x30),
            fg_text: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            fg_inactive: Color32::from_rgb(0xA1, 0xA9, 0xB1),
            fg_link: Color32::from_rgb(0x1D, 0x99, 0xF3),
            accent: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            focus: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            sel_bg: Color32::from_rgb(0x1E, 0x57, 0x74),
            sel_fg: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            fg_negative: Color32::from_rgb(0xF0, 0x66, 0x74),
            fg_neutral: Color32::from_rgb(0xF6, 0x74, 0x00),
            fg_positive: Color32::from_rgb(0x27, 0xAE, 0x60),
            border_control: Color32::from_rgb(0x73, 0x7A, 0x81),
            border_subtle: Color32::from_rgb(0x3A, 0x3E, 0x42),
            agent: Color32::from_rgb(0x9B, 0x59, 0xB6),
            image_tint: Color32::WHITE,
            canvas_bg: Color32::from_rgb(0x00, 0x10, 0x23),
            canvas_grid: Color32::from_rgb(0x4A, 0x50, 0x55),
            canvas_cursor: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            canvas_selection: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            canvas_hover: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_highlight: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_ratsnest: Color32::from_rgb(0xA1, 0xA9, 0xB1),
            canvas_error: Color32::from_rgb(0xF0, 0x66, 0x74),
            canvas_warning: Color32::from_rgb(0xF6, 0x74, 0x00),
            canvas_info: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_agent: Color32::from_rgb(0x9B, 0x59, 0xB6),
            canvas_origin: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            ..Self::shared_metrics()
        }
    }

    /// Breeze-based light theme tokens.
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg_window: Color32::from_rgb(0xEF, 0xF0, 0xF1),
            bg_window_alt: Color32::from_rgb(0xE3, 0xE5, 0xE7),
            bg_view: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            bg_view_alt: Color32::from_rgb(0xF7, 0xF7, 0xF7),
            bg_button: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            bg_tooltip: Color32::from_rgb(0xF7, 0xF7, 0xF7),
            fg_text: Color32::from_rgb(0x23, 0x26, 0x29),
            fg_inactive: Color32::from_rgb(0x5C, 0x66, 0x70),
            fg_link: Color32::from_rgb(0x1D, 0x6A, 0xA0),
            accent: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            focus: Color32::from_rgb(0x1D, 0x6A, 0xA0),
            sel_bg: Color32::from_rgb(0xA3, 0xD4, 0xFA),
            sel_fg: Color32::from_rgb(0x23, 0x26, 0x29),
            fg_negative: Color32::from_rgb(0xB0, 0x37, 0x45),
            fg_neutral: Color32::from_rgb(0xA3, 0x4C, 0x00),
            fg_positive: Color32::from_rgb(0x17, 0x68, 0x39),
            border_control: Color32::from_rgb(0x7F, 0x86, 0x8D),
            border_subtle: Color32::from_rgb(0xD1, 0xD4, 0xD7),
            agent: Color32::from_rgb(0x7B, 0x3F, 0x99),
            image_tint: Color32::WHITE,
            canvas_bg: Color32::from_rgb(0x00, 0x10, 0x23),
            canvas_grid: Color32::from_rgb(0x4A, 0x50, 0x55),
            canvas_cursor: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            canvas_selection: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            canvas_hover: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_highlight: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_ratsnest: Color32::from_rgb(0xA1, 0xA9, 0xB1),
            canvas_error: Color32::from_rgb(0xF0, 0x66, 0x74),
            canvas_warning: Color32::from_rgb(0xF6, 0x74, 0x00),
            canvas_info: Color32::from_rgb(0x3D, 0xAE, 0xE9),
            canvas_agent: Color32::from_rgb(0x9B, 0x59, 0xB6),
            canvas_origin: Color32::from_rgb(0xFC, 0xFC, 0xFC),
            ..Self::shared_metrics()
        }
    }

    pub fn for_theme(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    fn shared_metrics() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_window: Color32::TRANSPARENT,
            bg_window_alt: Color32::TRANSPARENT,
            bg_view: Color32::TRANSPARENT,
            bg_view_alt: Color32::TRANSPARENT,
            bg_button: Color32::TRANSPARENT,
            bg_tooltip: Color32::TRANSPARENT,
            fg_text: Color32::TRANSPARENT,
            fg_inactive: Color32::TRANSPARENT,
            fg_link: Color32::TRANSPARENT,
            accent: Color32::TRANSPARENT,
            focus: Color32::TRANSPARENT,
            sel_bg: Color32::TRANSPARENT,
            sel_fg: Color32::TRANSPARENT,
            fg_negative: Color32::TRANSPARENT,
            fg_neutral: Color32::TRANSPARENT,
            fg_positive: Color32::TRANSPARENT,
            border_control: Color32::TRANSPARENT,
            border_subtle: Color32::TRANSPARENT,
            agent: Color32::TRANSPARENT,
            image_tint: Color32::WHITE,
            canvas_bg: Color32::TRANSPARENT,
            canvas_grid: Color32::TRANSPARENT,
            canvas_cursor: Color32::TRANSPARENT,
            canvas_selection: Color32::TRANSPARENT,
            canvas_hover: Color32::TRANSPARENT,
            canvas_highlight: Color32::TRANSPARENT,
            canvas_ratsnest: Color32::TRANSPARENT,
            canvas_error: Color32::TRANSPARENT,
            canvas_warning: Color32::TRANSPARENT,
            canvas_info: Color32::TRANSPARENT,
            canvas_agent: Color32::TRANSPARENT,
            canvas_origin: Color32::TRANSPARENT,
            space_s: 4.0,
            space_m: 6.0,
            space_l: 8.0,
            radius: 5.0,
            grid: 18.0,
            row: 24.0,
            control: 26.0,
            text_body: FontId::new(10.0 * PT_TO_PX, FontFamily::Proportional),
            text_small: FontId::new(8.0 * PT_TO_PX, FontFamily::Proportional),
            text_mono: FontId::new(10.0 * PT_TO_PX, FontFamily::Monospace),
            // TODO(follow-up): UIG-033 specifies 10 pt bold for text_heading; egui's default
            // FontDefinitions only bundles regular proportional fonts, so switching to a bold
            // FontFamily is deferred to a later font-loading task (Noto Sans Bold).
            text_heading: FontId::new(10.0 * PT_TO_PX, FontFamily::Proportional),
            text_title: FontId::new(13.0 * PT_TO_PX, FontFamily::Proportional),
        }
    }

    /// Build a renderer [`ticad_render::overlay::OverlayPalette`] from the canvas overlay tokens.
    pub fn overlay_palette(&self) -> ticad_render::overlay::OverlayPalette {
        let rgba = |c: Color32| [c.r(), c.g(), c.b(), c.a()];
        ticad_render::overlay::OverlayPalette {
            grid: rgba(self.canvas_grid),
            cursor: rgba(self.canvas_cursor),
            selection: rgba(self.canvas_selection),
            hover: rgba(self.canvas_hover),
            highlight: rgba(self.canvas_highlight),
            ratsnest: rgba(self.canvas_ratsnest),
            error: rgba(self.canvas_error),
            warning: rgba(self.canvas_warning),
            info: rgba(self.canvas_info),
            agent: rgba(self.canvas_agent),
            origin: rgba(self.canvas_origin),
        }
    }

    /// Clear colour `[r, g, b, a]` in `0.0..=1.0` for the render target, matching `bg_window`.
    pub fn clear_color(&self) -> [f64; 4] {
        [
            self.bg_window.r() as f64 / 255.0,
            self.bg_window.g() as f64 / 255.0,
            self.bg_window.b() as f64 / 255.0,
            1.0,
        ]
    }

    /// Status background: `fg` at 20 % opacity composited over `bg.window`.
    pub fn status_bg(&self, fg: Color32) -> Color32 {
        let blend = |f: u8, b: u8| -> u8 { ((f as f32 * 0.20) + (b as f32 * 0.80)).round() as u8 };
        Color32::from_rgb(
            blend(fg.r(), self.bg_window.r()),
            blend(fg.g(), self.bg_window.g()),
            blend(fg.b(), self.bg_window.b()),
        )
    }

    /// Return a copy of these tokens with all five typography sizes scaled by `font_scale`.
    pub fn with_font_scale(mut self, font_scale: f32) -> Self {
        let s = font_scale.clamp(
            crate::scale::MIN_SCALE_FACTOR,
            crate::scale::MAX_SCALE_FACTOR,
        );
        self.text_body.size *= s;
        self.text_small.size *= s;
        self.text_mono.size *= s;
        self.text_heading.size *= s;
        self.text_title.size *= s;
        self
    }

    /// Apply colour, spacing, size and text-style tokens to `ctx`.
    pub fn apply(&self, ctx: &egui::Context) {
        let egui_theme = match self.mode {
            ThemeMode::Dark => egui::Theme::Dark,
            ThemeMode::Light => egui::Theme::Light,
        };
        let mut style = (*ctx.style_of(egui_theme)).clone();

        let radius = CornerRadius::same(self.radius as u8);
        style.spacing.item_spacing = Vec2::splat(self.space_s);
        style.spacing.window_margin = Margin::same(self.space_l as i8);
        style.spacing.menu_margin = Margin::same(self.space_s as i8);
        style.spacing.button_padding = Vec2::new(self.space_m, self.space_s);
        let min_hit_h = (self.text_body.size + self.space_s * 2.0)
            .max(self.control)
            .max(24.0);
        style.spacing.interact_size = Vec2::new(self.row.max(24.0), min_hit_h);

        style
            .text_styles
            .insert(TextStyle::Body, self.text_body.clone());
        style
            .text_styles
            .insert(TextStyle::Button, self.text_body.clone());
        style
            .text_styles
            .insert(TextStyle::Small, self.text_small.clone());
        style
            .text_styles
            .insert(TextStyle::Monospace, self.text_mono.clone());
        style
            .text_styles
            .insert(TextStyle::Heading, self.text_heading.clone());
        style
            .text_styles
            .insert(TextStyle::Name("title".into()), self.text_title.clone());

        let mut visuals = match self.mode {
            ThemeMode::Dark => egui::Visuals::dark(),
            ThemeMode::Light => egui::Visuals::light(),
        };
        visuals.dark_mode = self.mode == ThemeMode::Dark;
        visuals.window_fill = self.bg_window;
        visuals.panel_fill = self.bg_window;
        visuals.faint_bg_color = self.bg_view_alt;
        visuals.extreme_bg_color = self.bg_view;
        visuals.code_bg_color = self.bg_view;
        visuals.override_text_color = Some(self.fg_text);
        visuals.hyperlink_color = self.fg_link;
        visuals.warn_fg_color = self.fg_neutral;
        visuals.error_fg_color = self.fg_negative;
        visuals.selection.bg_fill = self.sel_bg;
        visuals.selection.stroke = Stroke::new(1.0, self.sel_fg);
        visuals.window_stroke = Stroke::new(1.0, self.border_subtle);
        visuals.window_corner_radius = radius;
        visuals.menu_corner_radius = radius;

        visuals.widgets.noninteractive.bg_fill = self.bg_window;
        visuals.widgets.noninteractive.weak_bg_fill = self.bg_window_alt;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.fg_text);
        visuals.widgets.noninteractive.corner_radius = radius;

        visuals.widgets.inactive.bg_fill = self.bg_button;
        visuals.widgets.inactive.weak_bg_fill = self.bg_button;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.border_control);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.fg_text);
        visuals.widgets.inactive.corner_radius = radius;

        visuals.widgets.hovered.bg_fill = self.bg_button;
        visuals.widgets.hovered.weak_bg_fill = self.bg_window_alt;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.fg_text);
        visuals.widgets.hovered.corner_radius = radius;

        visuals.widgets.active.bg_fill = self.sel_bg;
        visuals.widgets.active.weak_bg_fill = self.sel_bg;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, self.focus);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, self.sel_fg);
        visuals.widgets.active.corner_radius = radius;

        visuals.widgets.open.bg_fill = self.bg_window_alt;
        visuals.widgets.open.weak_bg_fill = self.bg_window_alt;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, self.border_control);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, self.fg_text);
        visuals.widgets.open.corner_radius = radius;

        style.visuals = visuals;
        ctx.set_style_of(egui_theme, style);
        ctx.set_theme(egui_theme);
    }
}

/// WCAG 2.2 relative luminance of an sRGB colour.
/// A colour the user typed (for example in a colour field's swatch), not a theme colour. It is
/// built here so that colour construction stays in the token file (UIG-027).
pub fn user_colour([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// An overlay colour supplied by the render/CAD engine, not a theme colour. Built here so colour
/// construction stays in the token file (UIG-027).
pub fn overlay_colour([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn relative_luminance(c: Color32) -> f32 {
    let channel = |v: u8| -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}

/// WCAG 2.2 contrast ratio between two colours (`1.0` to `21.0`).
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Contrasting halo colour behind violation glyphs so they maintain >= 3:1 contrast
/// against any copper layer colour in both dark and light themes.
pub fn glyph_halo_colour(fg: Color32) -> Color32 {
    let [r, g, b, _] = ticad_render::overlay::glyph_halo_rgba([fg.r(), fg.g(), fg.b(), fg.a()]);
    Color32::from_rgb(r, g, b)
}

/// Value returned by `org.freedesktop.portal.Settings` for `org.freedesktop.appearance.color-scheme`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalColorScheme {
    NoPreference = 0,
    PreferDark = 1,
    PreferLight = 2,
}

impl PortalColorScheme {
    fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::NoPreference),
            1 => Some(Self::PreferDark),
            2 => Some(Self::PreferLight),
            _ => None,
        }
    }
}

/// Source of the desktop light/dark preference.
pub trait PortalSource {
    fn color_scheme(&self) -> Option<PortalColorScheme>;
}

/// Reads `org.freedesktop.appearance` `color-scheme` from the XDG desktop settings portal.
#[derive(Clone, Copy, Debug, Default)]
pub struct XdgPortal;

impl XdgPortal {
    fn parse_gdbus_output(stdout: &str) -> Option<PortalColorScheme> {
        // gdbus prints `(<<uint32 1>>,)` for ReadOne or `(<<uint32 1>>,)` / `(<uint32 1>,)`.
        let needle = "uint32 ";
        let idx = stdout.find(needle)?;
        let rest = &stdout[idx + needle.len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let val: u32 = digits.parse().ok()?;
        PortalColorScheme::from_u32(val)
    }

    fn query_method(method: &str) -> Option<PortalColorScheme> {
        let out = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--timeout",
                "1",
                "--dest",
                "org.freedesktop.portal.Desktop",
                "--object-path",
                "/org/freedesktop/portal/desktop",
                "--method",
                method,
                "org.freedesktop.appearance",
                "color-scheme",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        Self::parse_gdbus_output(&stdout)
    }
}

impl PortalSource for XdgPortal {
    fn color_scheme(&self) -> Option<PortalColorScheme> {
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
        Self::query_method("org.freedesktop.portal.Settings.ReadOne")
            .or_else(|| Self::query_method("org.freedesktop.portal.Settings.Read"))
    }
}

/// Resolves the active [`ThemeMode`] from a user [`ThemePreference`] and a [`PortalSource`].
#[derive(Clone)]
pub struct ThemeResolver {
    preference: ThemePreference,
    portal: Arc<dyn PortalSource + Send + Sync>,
    cached_portal: Option<PortalColorScheme>,
}

impl ThemeResolver {
    pub fn new(portal: Box<dyn PortalSource + Send + Sync>) -> Self {
        let cached_portal = portal.color_scheme();
        Self {
            preference: ThemePreference::System,
            portal: Arc::from(portal),
            cached_portal,
        }
    }

    pub fn system() -> Self {
        Self::new(Box::new(XdgPortal))
    }

    /// Resolver backed by a fixed portal scheme (used by headless/snapshot mode for determinism).
    pub fn fixed(scheme: PortalColorScheme) -> Self {
        struct StaticPortal(PortalColorScheme);
        impl PortalSource for StaticPortal {
            fn color_scheme(&self) -> Option<PortalColorScheme> {
                Some(self.0)
            }
        }
        Self::new(Box::new(StaticPortal(scheme)))
    }

    pub fn preference(&self) -> ThemePreference {
        self.preference
    }

    pub fn set_preference(&mut self, pref: ThemePreference) {
        self.preference = pref;
    }

    /// Re-query the portal (do not call on every frame; only at startup or on explicit refresh).
    pub fn refresh_portal(&mut self) {
        self.cached_portal = self.portal.color_scheme();
    }

    pub fn resolve(&self) -> ThemeMode {
        match self.preference {
            ThemePreference::Dark => ThemeMode::Dark,
            ThemePreference::Light => ThemeMode::Light,
            ThemePreference::System => match self.cached_portal {
                Some(PortalColorScheme::PreferLight) => ThemeMode::Light,
                Some(PortalColorScheme::PreferDark)
                | Some(PortalColorScheme::NoPreference)
                | None => ThemeMode::Dark,
            },
        }
    }
}
