//! T5.009: `help.report_bug` and `help.version_info` (REQ_UI_276, ARCH_UI_015).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use ticad_edit::bug_report::{issue_url, ISSUE_URL, MAX_URL_LEN};
use ticad_edit::commands::{self, script::PluginState};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

/// A scratch directory, removed when the guard drops (also on panic).
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad-bug-report-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn plugin(&self, name: &str, source: &str) {
        let dir = self.0.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.py"), source).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An engine over `reg` whose browser opener only records the addresses it is given.
fn engine(reg: Registry) -> (Engine, Arc<Registry>, Arc<Mutex<Vec<String>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&opened);
    reg.bug_report().set_opener(move |url| {
        seen.lock().unwrap().push(url.to_string());
        Ok(())
    });
    let reg = Arc::new(reg);
    let mut e = Engine::new();
    e.set_dispatch(reg.clone());
    (e, reg, opened)
}

fn run(e: &mut Engine, id: &str) -> Reply {
    let r = e.invoke(id, Params::new());
    assert!(!r.is_error, "{id}: {}", r.text);
    r
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            assert!(b[i].is_ascii_alphanumeric() || b"-._~".contains(&b[i]), "unencoded {:?} in {s}", b[i] as char);
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

// req: REQ_UI_276
#[test]
fn req_ui_276_report_bug_opens_form_prefilled_with_version_info() {
    let (mut e, reg, opened) = engine(commands::registry());
    reg.bug_report().set_gpu("gpu: Test Adapter (Discrete) | driver: test 1.0 | api: Vulkan 1.4");
    reg.bug_report().set_ui_scale(1.5);
    reg.bug_report().attach_window();

    let block = run(&mut e, "help.version_info").text;
    assert!(opened.lock().unwrap().is_empty(), "help.version_info opens nothing");
    assert_eq!(reg.bug_report().take_clipboard(), None, "help.version_info leaves the clipboard alone");

    let reply = run(&mut e, "help.report_bug");
    let urls = opened.lock().unwrap().clone();
    assert_eq!(urls.len(), 1, "{urls:?}");
    let url = &urls[0];
    assert!(url.starts_with(&format!("{ISSUE_URL}?body=")), "{url}");
    assert!(ISSUE_URL.starts_with("https://") && ISSUE_URL.ends_with("/issues/new"), "{ISSUE_URL}");
    assert!(url.len() <= MAX_URL_LEN);
    let body = decode(url.split_once("?body=").unwrap().1);
    assert!(body.contains(&block), "{body}");
    for want in [
        format!("ticad {}", env!("CARGO_PKG_VERSION")),
        format!("commit: {}", option_env!("TICAD_BUILD_COMMIT").unwrap_or("unknown")),
        format!("built: {}", option_env!("TICAD_BUILD_DATE").unwrap_or("unknown")),
        format!("os: {}", ticad_platform::os_info().name),
        "kernel: ".into(),
        "gpu: Test Adapter (Discrete) | driver: test 1.0 | api: Vulkan 1.4".into(),
        "cpus: ".into(),
        "ui scale: 1.50".into(),
        "plugins: none".into(),
    ] {
        assert!(body.contains(&want), "missing {want:?} in {body}");
    }
    assert_eq!(reg.bug_report().take_clipboard(), Some(block.clone()), "the same text goes to the clipboard");
    assert!(reply.text.contains(&block), "{}", reply.text);
}

#[test]
fn version_info_probes_the_adapter_when_no_front_end_reported_one() {
    let (mut e, reg, opened) = engine(commands::registry());
    let block = run(&mut e, "help.version_info").text;
    let gpu = block.lines().find(|l| l.starts_with("gpu: ")).expect("a gpu line");
    assert!(gpu.contains("driver: ") || gpu == "gpu: unavailable", "{gpu}");
    assert!(block.contains("ui scale: not available (no window)"), "{block}");
    // Without a window (tl, MCP, agents) no browser starts: the reply carries the address and, as
    // there is no clipboard, does not claim to have copied anything.
    let reply = run(&mut e, "help.report_bug").text;
    assert!(opened.lock().unwrap().is_empty(), "no browser without a window");
    assert!(reply.contains(&issue_url(&block)) && reply.contains(&block), "{reply}");
    assert!(!reply.contains("clipboard"), "{reply}");
    assert_eq!(reg.bug_report().take_clipboard(), None);
}

#[test]
fn version_info_contains_no_paths_or_user_names() {
    let user = ticad_platform::private_names().into_iter().find(|n| n.len() >= 3);
    let scratch = Scratch::new("private");
    let secret = user.clone().unwrap_or_else(|| "somebody".into());
    scratch.plugin("alpha", "__version__ = \"1.2.3\"\n");
    scratch.plugin(&format!("{secret}-tools"), "__version__ = \"/home/x/y\"\n");
    scratch.plugin("broken", "raise RuntimeError('boom')\n");
    let (mut e, _, _) = engine(commands::registry_with(PluginState::new(vec![scratch.0.clone()])));
    let board = scratch.0.join("secret_board_name.kicad_pcb");
    std::fs::write(&board, "(kicad_pcb (version 20240108) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal)) (net 0 \"\") (net 1 \"SECRET_NET\"))").unwrap();
    e.open(&board).unwrap();

    let block = run(&mut e, "help.version_info").text;
    assert!(block.contains("\n  alpha 1.2.3"), "{block}");
    assert!(!block.contains("broken"), "a plugin that failed to load is not listed: {block}");
    assert!(!block.contains("secret_board_name") && !block.contains("SECRET_NET"), "{block}");
    let here = std::env::current_dir().unwrap().display().to_string();
    for path in [scratch.0.display().to_string(), here, "/home/".into(), "/tmp/".into(), "\\Users\\".into()] {
        assert!(!block.contains(&path), "{path} in {block}");
    }
    if let Some(user) = user {
        // The operating system and adapter lines name products, not this user's data.
        let free: String = block.lines().filter(|l| !l.starts_with("os: ") && !l.starts_with("gpu: ")).collect::<Vec<_>>().join("\n");
        let words: Vec<String> = free.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect();
        assert!(!words.contains(&user.to_lowercase()), "{user} in {block}");
    }
}

#[test]
fn issue_url_is_encoded_and_bounded() {
    let block = "ticad 1\nos: A & B #1 ?x=y+z 100%\n";
    let url = issue_url(block);
    assert!(decode(url.split_once("?body=").unwrap().1).contains(block));

    let long = format!("ticad 1\n{}", "  \u{1F600}\u{1F600}\u{1F600}\u{1F600} 1.0\n".repeat(400));
    let url = issue_url(&long);
    assert!(url.len() <= MAX_URL_LEN, "{}", url.len());
    let body = decode(url.split_once("?body=").unwrap().1);
    assert!(body.contains("ticad 1") && body.contains("(truncated)"), "{body}");
}

#[test]
fn report_bug_gives_the_address_when_no_browser_can_be_started() {
    let (mut e, reg, _) = engine(commands::registry());
    reg.bug_report().set_gpu("gpu: unavailable");
    reg.bug_report().attach_window();
    reg.bug_report().set_opener(|_| Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
    let r = e.invoke("help.report_bug", Params::new());
    assert!(r.is_error);
    assert!(r.text.contains(ISSUE_URL), "{}", r.text);
    assert!(r.text.contains("copied to the clipboard"), "{}", r.text);
    assert!(reg.bug_report().take_clipboard().is_some());
}

#[test]
fn the_window_stays_attached_after_a_plugin_reload() {
    let (mut e, reg, opened) = engine(commands::registry_with(PluginState::new(Vec::new())));
    reg.bug_report().set_gpu("gpu: unavailable");
    reg.bug_report().attach_window();
    run(&mut e, "plugin.reload");
    run(&mut e, "help.report_bug");
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert!(reg.bug_report().take_clipboard().is_some());
}
