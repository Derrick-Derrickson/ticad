//! Usage data recorder (T5.011, REQ_UI_275, ARCH_UI_015).

use serde_json::Value as Json;
use std::path::{Path, PathBuf};
use ticad_edit::commands::registry;
use ticad_edit::prefs::{PrefValue, SettingDef};
use ticad_edit::{CommandSpec, Registry, UsageRecord};
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_engine::invocation::{with_origin, Origin};
use ticad_engine::{Engine, Reply};

const DOC: &str = include_str!("../../../docs/user/reference/schemas/usage-data.md");

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-usage-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The standard registry, recording into `file`, with `usage.send` known and off.
fn recording(file: &Path) -> Registry {
    let reg = registry();
    reg.prefs()
        .register_schema(|s| {
            if s.get("usage.send").is_none() {
                s.register(SettingDef::new(
                    "usage.send",
                    "Data Collection",
                    "Send usage data",
                    "Send anonymous usage data.",
                    PrefValue::Bool(false),
                ))
                .unwrap();
            }
        })
        .unwrap();
    reg.usage().attach(file.to_owned());
    reg
}

fn opt_in(reg: &Registry, on: bool) {
    reg.prefs().set("usage.send", PrefValue::Bool(on)).unwrap();
}

fn run(reg: &Registry, engine: &mut Engine, id: &str, params: Params) -> Reply {
    reg.invoke(engine, id, params)
}

fn get_pref(reg: &Registry, engine: &mut Engine) {
    let r = run(reg, engine, "prefs.get", Params::new().text("path", "usage.send"));
    assert!(!r.is_error, "{}", r.text);
}

fn show(reg: &Registry, engine: &mut Engine) -> Vec<UsageRecord> {
    let r = run(reg, engine, "usage.show", Params::new());
    assert!(!r.is_error, "{}", r.text);
    serde_json::from_str(&r.text).unwrap()
}

/// `(command, origin, count)` of every record.
fn counts(records: &[UsageRecord]) -> Vec<(String, String, u64)> {
    records
        .iter()
        .flat_map(|r| &r.counts)
        .map(|c| (c.command.clone(), c.origin.clone(), c.count))
        .collect()
}

fn one(command: &str, origin: &str, count: u64) -> (String, String, u64) {
    (command.to_owned(), origin.to_owned(), count)
}

// req: REQ_UI_275
#[test]
fn req_ui_275_nothing_recorded_while_opted_out() {
    let dir = TempDir::new("opted-out");
    let file = dir.0.join("usage.json");
    let mut engine = Engine::new();

    // A registry that does not know the preference counts as opted out.
    let unknown = registry();
    unknown.usage().attach(file.clone());
    assert!(!run(&unknown, &mut engine, "macro.record", Params::new()).is_error);
    assert!(unknown.usage().records().is_empty());

    let reg = recording(&file);
    get_pref(&reg, &mut engine);
    assert!(show(&reg, &mut engine).is_empty());
    assert!(reg.usage().records().is_empty());
    assert!(!run(&reg, &mut engine, "usage.reset_id", Params::new()).is_error);
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0, "a file was written while opted out");

    // Turning it on and off by command: neither of the two is counted, and what was not sent
    // is deleted.
    let set = |v: &str| Params::new().text("path", "usage.send").text("value", v);
    assert!(!run(&reg, &mut engine, "prefs.set", set("true")).is_error);
    assert!(reg.usage().records().is_empty());
    get_pref(&reg, &mut engine);
    assert_eq!(counts(&reg.usage().records()), [one("prefs.get", "gui", 1)]);
    assert!(!run(&reg, &mut engine, "prefs.set", set("false")).is_error);
    assert!(reg.usage().records().is_empty());
    get_pref(&reg, &mut engine);
    assert!(reg.usage().records().is_empty());

    // Turning it off without a command, as the Preferences dialog does, deletes them too.
    let dialog: [(&str, fn(&Registry)); 2] = [
        ("set", |reg| opt_in(reg, false)),
        ("reset_page", |reg| {
            reg.prefs().reset_page("Data Collection").unwrap();
        }),
    ];
    for (how, turn_off) in dialog {
        opt_in(&reg, true);
        get_pref(&reg, &mut engine);
        assert_eq!(counts(&show(&reg, &mut engine)), [one("prefs.get", "gui", 1)], "{how}");
        turn_off(&reg);
        let stored: Json = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(stored["records"], Json::Array(Vec::new()), "{how}");
        opt_in(&reg, true);
        assert!(show(&reg, &mut engine).is_empty(), "{how}");
        opt_in(&reg, false);
    }
}

// req: REQ_UI_275
#[test]
fn req_ui_275_record_holds_only_ids_and_counts() {
    let dir = TempDir::new("ids-and-counts");
    let file = dir.0.join("usage.json");
    let mut reg = recording(&file);
    reg.register(
        CommandSpec::new("acmecorp.secret_widget", "Plugin command"),
        Box::new(|_, _| Reply::text("ok")),
    )
    .unwrap();
    opt_in(&reg, true);
    let mut engine = Engine::new();

    get_pref(&reg, &mut engine);
    get_pref(&reg, &mut engine);
    let secret = dir.0.join("secretboard.tl");
    let r = run(&reg, &mut engine, "macro.play", Params::new().text("file", secret.to_str().unwrap()));
    assert!(r.is_error);
    assert!(!run(&reg, &mut engine, "acmecorp.secret_widget", Params::new()).is_error);
    assert!(run(&reg, &mut engine, "net.no_such_secretnet", Params::new()).is_error);

    let records = show(&reg, &mut engine);
    assert_eq!(counts(&records), [one("macro.play", "gui", 1), one("prefs.get", "gui", 2)]);
    // Looking does not change what would be sent.
    assert_eq!(show(&reg, &mut engine), records);

    let text = run(&reg, &mut engine, "usage.show", Params::new()).text;
    let stored = std::fs::read_to_string(&file).unwrap();
    for hidden in ["secret", "acmecorp", "usage.send", dir.0.to_str().unwrap()] {
        assert!(!text.contains(hidden), "{hidden} is in the record:\n{text}");
        assert!(!stored.contains(hidden), "{hidden} is in the file:\n{stored}");
    }
    let json: Json = serde_json::from_str(&text).unwrap();
    let keys = |v: &Json| {
        let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(&json[0]), ["counts", "day", "installation_id", "schema_version", "ticad_version"]);
    assert_eq!(keys(&json[0]["counts"][0]), ["command", "count", "origin"]);
}

#[test]
fn usage_repeat_counts_itself_and_the_repeated_command() {
    let dir = TempDir::new("repeat");
    let reg = recording(&dir.0.join("usage.json"));
    opt_in(&reg, true);
    let mut engine = Engine::new();
    engine.open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb")).unwrap();
    let to = Params::new().text("reference", "R1").text("x", "140").text("y", "60");
    let r = run(&reg, &mut engine, "place.move", to);
    assert!(!r.is_error, "{}", r.text);
    let r = run(&reg, &mut engine, "edit.repeat", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(counts(&reg.usage().records()), [one("edit.repeat", "gui", 1), one("place.move", "gui", 2)]);
}

#[test]
fn usage_record_counts_each_origin() {
    let dir = TempDir::new("origins");
    let reg = std::sync::Arc::new(recording(&dir.0.join("usage.json")));
    opt_in(&reg, true);
    let mut engine = Engine::new();
    engine.set_dispatch(reg.clone());
    let handle = EngineHandle::spawn(engine);
    let params = || Params::new().text("path", "usage.send");

    handle.invoke_wait("prefs.get", params());
    handle.invoke_tl("prefs.get", params()).recv().unwrap();
    with_origin(Origin::Mcp, || handle.invoke_wait("prefs.get", params()));
    with_origin(Origin::Mcp, || handle.invoke_read("prefs.get", params()));
    // The agent's tl lines and tool calls are the agent's.
    with_origin(Origin::Agent, || {
        with_origin(Origin::Mcp, || handle.invoke_wait("prefs.get", params()));
        handle.invoke_tl("prefs.get", params()).recv().unwrap();
    });
    // The origin does not stay on the commit thread.
    handle.invoke_wait("prefs.get", params());

    assert_eq!(
        counts(&reg.usage().records()),
        [
            one("prefs.get", "agent", 2),
            one("prefs.get", "gui", 2),
            one("prefs.get", "mcp", 2),
            one("prefs.get", "tl", 1),
        ]
    );
}

/// Check `value` against the subset of JSON Schema that the documented schema uses.
fn check(value: &Json, schema: &Json, at: &str) {
    match schema["type"].as_str().unwrap() {
        "object" => {
            let object = value.as_object().unwrap_or_else(|| panic!("{at} is not an object"));
            let properties = schema["properties"].as_object().unwrap();
            assert_eq!(schema["additionalProperties"], Json::Bool(false));
            for name in schema["required"].as_array().unwrap() {
                assert!(object.contains_key(name.as_str().unwrap()), "{at} lacks {name}");
            }
            for (name, v) in object {
                let s = properties.get(name).unwrap_or_else(|| panic!("{at}.{name} is not documented"));
                check(v, s, &format!("{at}.{name}"));
            }
        }
        "array" => {
            for v in value.as_array().unwrap_or_else(|| panic!("{at} is not an array")) {
                check(v, &schema["items"], at);
            }
        }
        "integer" => {
            let n = value.as_u64().unwrap_or_else(|| panic!("{at} is not a count"));
            assert!(n >= schema["minimum"].as_u64().unwrap_or(0), "{at} is too small");
        }
        "string" => {
            let s = value.as_str().unwrap_or_else(|| panic!("{at} is not a string"));
            let shape = |pattern: &str| {
                s.len() == pattern.len()
                    && s.chars().zip(pattern.chars()).all(|(c, p)| match p {
                        'x' => c.is_ascii_hexdigit(),
                        _ => c == p,
                    })
            };
            match schema["format"].as_str() {
                Some("uuid") => assert!(shape("xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"), "{at}: {s}"),
                Some("date") => assert!(shape("xxxx-xx-xx"), "{at}: {s}"),
                _ => {}
            }
        }
        other => panic!("unexpected type {other}"),
    }
    if let Some(expected) = schema.get("const") {
        assert_eq!(value, expected, "{at}");
    }
    if let Some(choices) = schema.get("enum") {
        assert!(choices.as_array().unwrap().contains(value), "{at}: {value}");
    }
}

/// The fenced JSON blocks of the documentation page: the schema, then the example.
fn documented() -> Vec<Json> {
    DOC.split("```json\n")
        .skip(1)
        .map(|block| serde_json::from_str(block.split("```").next().unwrap()).unwrap())
        .collect()
}

#[test]
fn usage_record_matches_documented_schema() {
    let blocks = documented();
    let [schema, example] = blocks.as_slice() else { panic!("expected a schema and an example") };
    for record in example.as_array().unwrap() {
        check(record, schema, "example");
    }

    let dir = TempDir::new("schema");
    let reg = recording(&dir.0.join("usage.json"));
    opt_in(&reg, true);
    let mut engine = Engine::new();
    get_pref(&reg, &mut engine);
    with_origin(Origin::Agent, || get_pref(&reg, &mut engine));

    let sent: Json = serde_json::from_str(&run(&reg, &mut engine, "usage.show", Params::new()).text).unwrap();
    let records = sent.as_array().unwrap();
    assert_eq!(records.len(), 1);
    check(&records[0], schema, "record");
    assert_eq!(records[0]["ticad_version"], env!("CARGO_PKG_VERSION"));
    // Every field of the schema is also in the table of the page.
    for name in schema["properties"].as_object().unwrap().keys() {
        assert!(DOC.contains(&format!("| `{name}` |")), "{name} is not in the table");
    }
}

#[test]
fn usage_installation_id_resets() {
    let dir = TempDir::new("reset");
    let file = dir.0.join("usage.json");
    let reg = recording(&file);
    opt_in(&reg, true);
    let mut engine = Engine::new();
    get_pref(&reg, &mut engine);
    let first = show(&reg, &mut engine)[0].installation_id.clone();

    // The ID and the counts outlive the registry: another run adds to them.
    drop(reg);
    let reg = recording(&file);
    opt_in(&reg, true);
    get_pref(&reg, &mut engine);
    let records = show(&reg, &mut engine);
    assert_eq!(records[0].installation_id, first);
    assert_eq!(counts(&records), [one("prefs.get", "gui", 2)]);

    // Deleting the unsent records keeps the ID.
    reg.usage().clear().unwrap();
    assert!(show(&reg, &mut engine).is_empty());
    get_pref(&reg, &mut engine);
    assert_eq!(show(&reg, &mut engine)[0].installation_id, first);

    // A reset leaves nothing that links the old ID to the new one.
    assert!(!run(&reg, &mut engine, "usage.reset_id", Params::new()).is_error);
    assert!(show(&reg, &mut engine).is_empty());
    get_pref(&reg, &mut engine);
    let records = show(&reg, &mut engine);
    assert_ne!(records[0].installation_id, first);
    assert_eq!(counts(&records), [one("prefs.get", "gui", 1)]);
}
