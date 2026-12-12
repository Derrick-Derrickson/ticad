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
