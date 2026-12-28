//! T5.009: the window reports its adapter and UI scale to `help.report_bug` and puts the version
//! block on the clipboard.

use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_ui::testkit::UiTestKit;

#[test]
fn report_bug_in_the_window_copies_the_version_block() {
    let mut kit = UiTestKit::new(None, [1024, 700]).expect("headless shell");
    kit.step_frames(2);
    let handle = kit.shell().state.handle.clone();
    let dispatcher = handle.dispatcher().expect("registry dispatcher");
    let bug_report = dispatcher.as_any().downcast_ref::<Registry>().expect("registry").bug_report();
    // No browser is started from a test.
    bug_report.set_opener(|_| Ok(()));

    let reply = handle.invoke_wait("help.report_bug", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("copied to the clipboard"), "{}", reply.text);
    kit.step_frames(1);
    let copied = kit.copied_text().expect("text on the clipboard").to_string();
    assert!(copied.starts_with("ticad "), "{copied}");
    assert!(copied.contains("\ngpu: ") && copied.contains("driver: "), "{copied}");
    assert!(copied.contains("\nui scale: 1.00"), "{copied}");
}
