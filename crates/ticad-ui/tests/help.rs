//! The reply of a help command is shown in the status bar (T5.005, REQ_UI_267). The desktop
//! opener is a recorded fake: no test starts a browser.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_edit::prefs::PrefValue;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_ui::app::HeadlessShell;

#[test]
fn help_missing_page_message_is_shown_in_the_status_bar() {
    let docs = std::env::temp_dir().join(format!("ticad_ui_help_{}", std::process::id()));
    std::fs::create_dir_all(&docs).expect("docs root");
    std::fs::write(docs.join("index.html"), "<html></html>").expect("index");

    let mut shell = HeadlessShell::new(None, [1024, 640]).expect("headless shell starts");
    shell.render_initial();
    let dispatcher = shell.shell.state.handle.dispatcher().expect("dispatcher");
    let registry = dispatcher.as_any().downcast_ref::<Registry>().expect("registry");
    registry.prefs().set("help.docs_root", PrefValue::String(docs.display().to_string())).expect("set help.docs_root");
    let opened = Arc::new(Mutex::new(Vec::new()));
    let record = opened.clone();
    registry.help().set_opener(move |page| {
        record.lock().unwrap().push(page.to_path_buf());
        Ok(())
    });

    let mut params = Params::new();
    params.0.insert("id".into(), Value::Text("route.begin".into()));
    shell.shell.state.send_command("help.open", params);
    for _ in 0..500 {
        shell.shell.state.poll_changes();
        if shell.shell.state.status.transient.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let text = shell.shell.state.status.transient.as_ref().expect("status message").text.clone();
    std::fs::remove_dir_all(&docs).expect("remove the temporary tree");
    assert!(text.contains("reference/commands/route.begin.html"), "{text}");
    assert_eq!(*opened.lock().unwrap(), [docs.join("index.html")]);
}
