#![cfg(not(feature = "python"))]
//! Without the `python` feature (the default build) scripting is off: every script reports that
//! it is disabled and why, runs nothing, and is never reported as cancelled.

use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Reply;
use ticad_script::{Host, Scripts};

/// Never reached: with scripting disabled no script can invoke a command.
struct NoHost;

impl Host for NoHost {
    fn invoke(&self, id: &str, _params: Params) -> Reply {
        Reply::error(format!("{id}: no board"))
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
}

#[test]
fn disabled_script_says_why_and_runs_nothing() {
    let scripts = Scripts::new(Arc::new(NoHost));
    let r = scripts.run("print('ran')\n").wait();
    assert_eq!(r.output, "", "a disabled script must print nothing");
    assert!(!r.cancelled, "a disabled script is not cancelled");
    let why = r.error.expect("the script reports that scripting is off");
    assert!(why.contains("scripting is disabled"), "{why}");
    assert!(why.contains("`python` feature"), "{why}");
}

#[test]
fn cancel_on_disabled_script_still_reports_disabled() {
    let scripts = Scripts::new(Arc::new(NoHost));
    let handle = scripts.run("while True:\n    pass\n");
    handle.cancel();
    let r = handle.wait();
    assert!(!r.cancelled, "cancel does not turn a disabled script into a cancelled one");
    assert!(r.error.as_deref().unwrap_or("").contains("scripting is disabled"), "{:?}", r.error);
}
