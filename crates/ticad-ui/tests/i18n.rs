use std::sync::Mutex;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_ui::app::HeadlessShell;
use ticad_ui::i18n::{command_description, command_title, locale, set_locale};
use ticad_ui::tr;

static LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn set_language(shell: &mut HeadlessShell, lang: &str) {
    let mut params = Params::default();
    params.0.insert("language".into(), Value::Text(lang.into()));
    let reply = shell
        .shell
        .state
        .handle
        .invoke_tl("ui.language", params)
        .recv()
        .unwrap();
    assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);
    shell.render_initial();
}

// Infrastructure test, no requirement (T2.016: runtime language switch updates every visible string).
#[test]
fn switch_language_at_run_time() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    // Without a GPU (CI's lavapipe) the software-renderer notice is showing; clear it first.
    shell
        .shell
        .state
        .messages
        .dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);

    let reg = registry();
    let theme_spec = reg.get("ui.theme").expect("ui.theme registered").clone();
    let lang_spec = reg.get("ui.language").expect("ui.language registered").clone();

    shell.shell.set_menubar(Box::new(move |ui, _state| {
        ui.horizontal(|ui| {
            ui.label(tr!("pane-board", context: "Tab title for the main board canvas"));
            ui.label(command_title(&theme_spec));
            ui.label(command_title(&lang_spec));
        });
    }));
    shell.shell.set_status_bar(Box::new(|ui, _state| {
        ui.label(tr!(
            "live-attach-updated",
            context: "Status when attached client receives board update",
            port = 9000,
            count = 3usize
        ));
    }));

    shell.render_initial();
    let en_strings = shell.visible_strings().to_vec();
    assert!(!en_strings.is_empty(), "expected visible strings in English frame");
    assert_eq!(locale(), "en");

    let reg_theme_en = command_title(reg.get("ui.theme").unwrap());
    let reg_theme_desc_en = command_description(reg.get("ui.theme").unwrap());

    // Switch to pseudo-locale at run time without restart.
    set_language(&mut shell, "qps");
    assert_eq!(locale(), "qps");
    let qps_strings = shell.visible_strings().to_vec();
    assert_eq!(
        qps_strings.len(),
        en_strings.len(),
        "visible string count changed: en={en_strings:?} qps={qps_strings:?}"
    );
    // Skip empty strings: the command line's empty input has no text to translate.
    for (en, qps) in en_strings.iter().zip(qps_strings.iter()).filter(|(en, _)| !en.is_empty()) {
        assert_ne!(en, qps, "visible string did not change in pseudo-locale: {en:?}");
        assert!(
            qps.chars().count() > en.chars().count(),
            "pseudo-locale string should be lengthened: en={en:?} qps={qps:?}"
        );
    }

    let reg_theme_qps = command_title(reg.get("ui.theme").unwrap());
    let reg_theme_desc_qps = command_description(reg.get("ui.theme").unwrap());
    assert_ne!(reg_theme_en, reg_theme_qps);
    assert_ne!(reg_theme_desc_en, reg_theme_desc_qps);

    // Switch back to English and verify every visible string matches the original.
    set_language(&mut shell, "en");
    assert_eq!(locale(), "en");
    let back_strings = shell.visible_strings().to_vec();
    assert_eq!(back_strings, en_strings);
    assert_eq!(command_title(reg.get("ui.theme").unwrap()), reg_theme_en);
    assert_eq!(command_description(reg.get("ui.theme").unwrap()), reg_theme_desc_en);
}

// Infrastructure test, no requirement (T2.016: plural forms resolve for singular and plural counts).
#[test]
fn plural_forms_resolve() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");
    assert_eq!(
        tr!(
            "live-extra-lines",
            context: "Suffix showing how many additional reply lines were omitted",
            count = 1usize
        ),
        "  (+1 line)"
    );
    assert_eq!(
        tr!(
            "live-extra-lines",
            context: "Suffix showing how many additional reply lines were omitted",
            count = 2usize
        ),
        "  (+2 lines)"
    );
    assert_eq!(
        tr!(
            "live-extra-lines",
            context: "Suffix showing how many additional reply lines were omitted",
            count = 0usize
        ),
        "  (+0 lines)"
    );

    assert_eq!(
        tr!(
            "live-attach-updated",
            context: "Status when attached client receives board update",
            port = 7000,
            count = 1usize
        ),
        "[attached :7000] board updated (1 unrouted net)"
    );
    assert_eq!(
        tr!(
            "live-attach-updated",
            context: "Status when attached client receives board update",
            port = 7000,
            count = 4usize
        ),
        "[attached :7000] board updated (4 unrouted nets)"
    );

    set_locale("qps");
    let qps_one = tr!(
        "live-extra-lines",
        context: "Suffix showing how many additional reply lines were omitted",
        count = 1usize
    );
    let qps_many = tr!(
        "live-extra-lines",
        context: "Suffix showing how many additional reply lines were omitted",
        count = 3usize
    );
    assert_ne!(qps_one, qps_many);
    assert!(qps_one.contains('1'));
    assert!(qps_many.contains('3'));
    set_locale("en");
}

// Infrastructure test, no requirement (T2.016 / UIG-125: numbers keep '.' and no grouping in every locale).
#[test]
fn numbers_keep_dot_and_no_grouping_in_every_locale() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for loc in ["en", "qps"] {
        set_locale(loc);
        let msg = tr!(
            "live-attach-updated",
            context: "Status when attached client receives board update",
            port = 12345,
            count = 10000usize
        );
        assert!(msg.contains("12345"), "locale {loc} grouped port: {msg}");
        assert!(msg.contains("10000"), "locale {loc} grouped count: {msg}");
        assert!(!msg.contains("12,345") && !msg.contains("10,000"));
    }
    assert_eq!(ticad_ui::i18n::format_number(-1234.5_f64), "-1234.5");
    assert_eq!(ticad_ui::i18n::format_int(-10000_i64), "-10000");
    set_locale("en");
}

// Infrastructure test, no requirement (T2.596: every character in qps.ftl is present in the bundled UI fonts).
#[test]
fn every_qps_glyph_is_in_the_font() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    shell.render_initial();

    let qps_ftl = include_str!("../locales/qps.ftl");
    let mut non_ascii: std::collections::BTreeSet<char> = std::collections::BTreeSet::new();
    for line in qps_ftl.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Only inspect message values (after `=` or inside variant `[...]`).
        let val = if let Some((_, rhs)) = trimmed.split_once('=') {
            rhs
        } else if trimmed.starts_with('[') || trimmed.starts_with("*[") {
            trimmed
        } else {
            continue;
        };
        for ch in val.chars() {
            if !ch.is_ascii() && !ch.is_control() && !ch.is_whitespace() {
                non_ascii.insert(ch);
            }
        }
    }
    assert!(!non_ascii.is_empty(), "expected non-ASCII characters in qps.ftl");

    let tokens = &shell.shell.state.ui_tokens;
    let fonts_to_check = [
        ("body", tokens.text_body.clone()),
        ("small", tokens.text_small.clone()),
        ("mono", tokens.text_mono.clone()),
    ];

    let mut missing: Vec<(String, char, u32)> = Vec::new();
    shell.egui_ctx().fonts_mut(|f| {
        for (font_name, font_id) in &fonts_to_check {
            let replacement_uv = f
                .layout_no_wrap(
                    "\u{FFFD}".to_owned(),
                    font_id.clone(),
                    egui::Color32::WHITE,
                )
                .rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map(|g| g.uv_rect);
            for &ch in &non_ascii {
                let galley = f.layout_no_wrap(
                    ch.to_string(),
                    font_id.clone(),
                    egui::Color32::WHITE,
                );
                let has_glyph = galley
                    .rows
                    .first()
                    .and_then(|r| r.glyphs.first())
                    .is_some_and(|g| {
                        g.chr == ch && Some(g.uv_rect) != replacement_uv && g.size().x > 0.0
                    });
                if !has_glyph {
                    missing.push(((*font_name).to_owned(), ch, ch as u32));
                }
            }
        }
    });

    assert!(
        missing.is_empty(),
        "qps.ftl contains {} character(s) missing from bundled UI fonts: {:?}",
        missing.len(),
        missing
            .iter()
            .take(20)
            .map(|(fnm, ch, cp)| format!("{fnm}: '{ch}' (U+{cp:04X})"))
            .collect::<Vec<_>>()
    );
}

// Infrastructure test, no requirement (T2.596: panel and tab titles update immediately on locale change).
#[test]
fn tab_titles_follow_locale_change() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("en");
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    shell.shell.register_default_panels();
    shell.shell.workspace.show_panel("history");
    shell.shell.workspace.show_panel("properties");
    shell.render_initial();

    let en_toggles: Vec<(String, String)> = shell
        .shell
        .workspace
        .panel_toggles()
        .into_iter()
        .map(|t| (t.id, t.title))
        .collect();
    let en_history = en_toggles
        .iter()
        .find(|(id, _)| id == "history")
        .expect("history panel registered")
        .1
        .clone();
    assert_eq!(en_history, "History");

    set_language(&mut shell, "qps");
    let qps_toggles: Vec<(String, String)> = shell
        .shell
        .workspace
        .panel_toggles()
        .into_iter()
        .map(|t| (t.id, t.title))
        .collect();
    for ((id, en_title), (_, qps_title)) in en_toggles.iter().zip(qps_toggles.iter()) {
        assert_ne!(
            en_title, qps_title,
            "panel '{id}' title stayed '{en_title}' after switching to qps"
        );
    }

    // Switching back to English must restore English titles everywhere (no cached qps text).
    set_language(&mut shell, "en");
    let back_toggles: Vec<(String, String)> = shell
        .shell
        .workspace
        .panel_toggles()
        .into_iter()
        .map(|t| (t.id, t.title))
        .collect();
    assert_eq!(back_toggles, en_toggles);
}

// Infrastructure test, no requirement (T2.596: tool preview marker/text labels are translated in qps).
#[test]
fn tool_preview_overlay_labels_are_pseudolocalised() {
    use std::sync::Arc;
    use ticad_core::Snapshot;
    use ticad_edit::state::EditorState;
    use ticad_edit::tool::{
        Input, Overlay, OverlayColor as ToolColor, OverlayPrimitive as ToolPrimitive, Tool,
        ToolStep,
    };
    use ticad_model::board::Board;
    use ticad_model::units::Point;
    use ticad_render::View;
    use ticad_render::overlay::{OverlayList, OverlayPrimitive};
    use ticad_ui::overlays::{OverlayProvider, ToolPreviewProvider};

    struct ErrorOverlayTool;
    impl Tool for ErrorOverlayTool {
        fn id(&self) -> &str {
            "test.error_overlay"
        }
        fn on_input(&mut self, _input: &Input, _snap: &Snapshot) -> ToolStep {
            ToolStep::cont()
        }
        fn preview(&self) -> Overlay {
            let mut ov = Overlay::new();
            ov.push(ToolPrimitive::Marker {
                at: Point::mm(10.0, 10.0),
                label: Some(
                    "Drag would break a required connection or layer transition on [SIG_A]. Try a smaller offset, or reroute the affected segment."
                        .to_owned(),
                ),
                color: ToolColor::rgb(255, 0, 0),
            });
            ov.push(ToolPrimitive::Text {
                at: Point::mm(20.0, 20.0),
                text: "Blocked by clearance".to_owned(),
                color: ToolColor::rgb(255, 0, 0),
                cursor_anchored: false,
            });
            ov
        }
    }

    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_locale("qps");

    let snap = Snapshot::new(1, Arc::new(Board::new()));
    let editor = EditorState::with_default_tool(Box::new(ErrorOverlayTool));
    let view = View {
        center_mm: (0.0, 0.0),
        size_mm: (100.0, 100.0),
        px: (1000, 1000),
        layers: Vec::new(),
        background: [0.0; 3],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    };

    let provider = ToolPreviewProvider::default();
    let mut out = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out);

    let marker_label = out
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::GlyphMarker { label: Some(l), .. } => Some(l.as_str()),
            _ => None,
        })
        .expect("marker label emitted");
    assert!(
        marker_label.starts_with('[') && marker_label.ends_with(']') && marker_label.contains('·'),
        "marker label must be pseudo-localised in qps, got: {marker_label}"
    );

    let text_label = out
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::TextLabel { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .expect("text label emitted");
    assert!(
        text_label.starts_with('[') && text_label.ends_with(']') && text_label.contains('·'),
        "text label must be pseudo-localised in qps, got: {text_label}"
    );

    set_locale("en");
}

// Infrastructure test, no requirement (T2.609: every character in en.ftl and qps.ftl is in the installed UI fonts).
#[test]
fn every_ftl_glyph_is_in_the_bundled_fonts() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    shell.render_initial();

    let tokens = &shell.shell.state.ui_tokens;
    let fonts_to_check = [
        ("body", tokens.text_body.clone()),
        ("small", tokens.text_small.clone()),
        ("mono", tokens.text_mono.clone()),
        ("heading", tokens.text_heading.clone()),
        ("title", tokens.text_title.clone()),
    ];

    let mut missing: Vec<(String, String, usize, char)> = Vec::new();
    let files = [
        ("en.ftl", include_str!("../locales/en.ftl")),
        ("qps.ftl", include_str!("../locales/qps.ftl")),
    ];

    shell.egui_ctx().fonts_mut(|f| {
        for (file_name, src) in files {
            for (idx, raw_line) in src.lines().enumerate() {
                let line_no = idx + 1;
                let trimmed = raw_line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let value = if let Some((_, rhs)) = trimmed.split_once('=') {
                    rhs.trim()
                } else {
                    trimmed
                };
                let text = value.strip_prefix('*').unwrap_or(value);
                let mut in_brace = 0usize;
                for ch in text.chars() {
                    match ch {
                        '{' => {
                            in_brace += 1;
                            continue;
                        }
                        '}' => {
                            in_brace = in_brace.saturating_sub(1);
                            continue;
                        }
                        _ if in_brace > 0 => continue,
                        _ if ch.is_whitespace() || ch.is_control() => continue,
                        _ => {}
                    }
                    for (font_name, font_id) in &fonts_to_check {
                        let replacement_uv = f
                            .layout_no_wrap(
                                "\u{FFFD}".to_owned(),
                                font_id.clone(),
                                egui::Color32::WHITE,
                            )
                            .rows
                            .first()
                            .and_then(|r| r.glyphs.first())
                            .map(|g| g.uv_rect);
                        let has_glyph = f.has_glyph(font_id, ch)
                            && f.layout_no_wrap(
                                ch.to_string(),
                                font_id.clone(),
                                egui::Color32::WHITE,
                            )
                            .rows
                            .first()
                            .and_then(|r| r.glyphs.first())
                            .is_some_and(|g| {
                                g.chr == ch
                                    && Some(g.uv_rect) != replacement_uv
                                    && g.size().x > 0.0
                            });
                        if !has_glyph {
                            missing.push((
                                (*file_name).to_owned(),
                                (*font_name).to_owned(),
                                line_no,
                                ch,
                            ));
                        }
                    }
                }
            }
        }
    });

    assert!(
        missing.is_empty(),
        "FTL files contain {} character(s) missing from installed UI fonts:\n{}",
        missing.len(),
        missing
            .iter()
            .take(20)
            .map(|(file, fnm, line, ch)| format!(
                "  {file}:{line} ({fnm}): U+{:04X} {ch:?}",
                *ch as u32
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
