use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::prefs_network::*;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

const BOOL_KEYS: [&str; 4] = [
    PREF_UPDATES_NOTIFY,
    PREF_UPDATES_NOTIFY_PLUGINS,
    PREF_UPDATES_INCLUDE_PRERELEASES,
    PREF_USAGE_SEND,
];
const STRING_KEYS: [&str; 2] = [PREF_USAGE_ENDPOINT, PREF_HELP_DOCS_ROOT];
const LIST_KEYS: [&str; 2] = [PREF_PACKAGES_REPOSITORIES, PREF_PARTS_PROVIDERS];

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir()
            .join(format!("ticad_prefs_network_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn schema() -> Schema {
    let mut s = Schema::new();
    register(&mut s);
    s
}

/// Run `prefs.set` through the command registry, as tl and MCP do.
fn set(engine: &mut Engine, path: &str, value: &str) -> bool {
    let reply = engine.invoke(
        "prefs.set",
        Params::new().text("path", path).text("value", value),
    );
    !reply.is_error
}

fn engine_saving_to(path: PathBuf) -> (Engine, PrefsHandle) {
    let mut reg = Registry::new();
    reg.set_prefs(PrefsHandle::with_path(Prefs::new(schema()), path));
    ticad_edit::prefs::register(&mut reg).unwrap();
    let prefs = reg.prefs();
    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(reg));
    (engine, prefs)
}

#[test]
fn network_prefs_defaults() {
    let mut s = Schema::new();
    register_with_packager_option(&mut s, None);
    let p = Prefs::new(s);
    let flag = |k| p.get(k).and_then(PrefValue::as_bool);
    assert_eq!(flag(PREF_UPDATES_NOTIFY), Some(true));
    assert_eq!(flag(PREF_UPDATES_NOTIFY_PLUGINS), Some(true));
    assert_eq!(flag(PREF_UPDATES_INCLUDE_PRERELEASES), Some(false));
    assert_eq!(flag(PREF_USAGE_SEND), Some(false));
    for k in STRING_KEYS {
        assert_eq!(p.get(k), Some(&PrefValue::String(String::new())), "{k}");
    }
    for k in LIST_KEYS {
        assert_eq!(p.get(k), Some(&PrefValue::StringList(Vec::new())), "{k}");
    }

    // The application's own registry has every key, so tl, MCP and the dialog see them.
    let prefs = ticad_edit::commands::registry().prefs();
    for k in BOOL_KEYS.iter().chain(&STRING_KEYS).chain(&LIST_KEYS) {
        assert!(prefs.get(k).is_some(), "{k} is not registered");
    }
}

#[test]
fn packager_option_turns_update_default_off() {
    let notify = |option| {
        let mut s = Schema::new();
        register_with_packager_option(&mut s, option);
        Prefs::new(s).get(PREF_UPDATES_NOTIFY).and_then(PrefValue::as_bool)
    };
    for off in ["off", "false", "0", "no", "OFF", "typo"] {
        assert_eq!(notify(Some(off)), Some(false), "{off}");
    }
    for on in ["", "on", "true", "1", "yes"] {
        assert_eq!(notify(Some(on)), Some(true), "{on}");
    }
    // `register` applies the option this build was compiled with.
    assert_eq!(
        Prefs::new(schema()).get(PREF_UPDATES_NOTIFY).and_then(PrefValue::as_bool),
        notify(option_env!("TICAD_UPDATE_NOTIFY_DEFAULT"))
    );
}

#[test]
fn secrets_never_serialised_to_prefs_file() {
    let dir = TempDir::new("secrets");
    let path = dir.0.join("prefs.toml");
    let (mut engine, prefs) = engine_saving_to(path.clone());

    // No key exists that could take a token or password.
    for def in schema().iter() {
        for word in ["token", "password", "secret", "credential", "api_key"] {
            assert!(!def.path.contains(word), "{} can hold a secret", def.path);
        }
    }
    for key in ["parts.token", "packages.password", "usage.token"] {
        assert!(!set(&mut engine, key, "s3cr3t-value"), "{key} was accepted");
    }
    // A provider names the environment variable that holds its token.
    assert!(set(&mut engine, PREF_PARTS_PROVIDERS, "example token_env=EXAMPLE_TOKEN"));
    prefs.flush().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("EXAMPLE_TOKEN"), "{text}");
    assert!(!text.contains("s3cr3t-value"), "{text}");
}

#[test]
fn network_prefs_round_trip() {
    let dir = TempDir::new("round_trip");
    let path = dir.0.join("prefs.toml");
    let (mut engine, prefs) = engine_saving_to(path.clone());

    let changes = [
        (PREF_UPDATES_NOTIFY, "false"),
        (PREF_UPDATES_NOTIFY_PLUGINS, "false"),
        (PREF_UPDATES_INCLUDE_PRERELEASES, "true"),
        (PREF_USAGE_SEND, "true"),
        (PREF_USAGE_ENDPOINT, "http://127.0.0.1:9/usage"),
        (PREF_HELP_DOCS_ROOT, "/opt/docs"),
        (PREF_PACKAGES_REPOSITORIES, "http://127.0.0.1:9/a,http://127.0.0.1:9/b"),
        (PREF_PARTS_PROVIDERS, "one,two"),
    ];
    for (key, value) in changes {
        assert!(set(&mut engine, key, value), "{key}");
    }
    prefs.flush().unwrap();

    let loaded = Prefs::load(schema(), &path).unwrap();
    for (key, value) in changes {
        let got = engine.invoke("prefs.get", Params::new().text("path", key));
        assert_eq!(got.text, value, "{key}");
        assert_eq!(loaded.get(key).map(PrefValue::format_display).as_deref(), Some(value));
    }
}
