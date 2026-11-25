#![cfg(feature = "python")]
//! Embedded Python (ARCH_API_005): scripts run on their own thread, reach the board only through
//! registry commands, can be cancelled, and release the interpreter lock while a command runs.
//! The engine lives on its own thread here (a stand-in for the commit thread), so `Engine` never
//! has to be `Send`.

use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_script::{Host, Scripts};

fn echo_registry() -> Registry {
    let mut spec = CommandSpec::new("test.echo", "Echo");
    spec.params = vec![
        ParamSpec::required("text", ParamType::Text),
        ParamSpec::optional("count", ParamType::Int, Value::Int(1)),
        ParamSpec::optional("width", ParamType::Length, Value::Length(250_000)).unit("mm"),
    ];
    let mut r = Registry::new();
    r.register(
        spec,
        Box::new(|_, p| Reply::text(format!("{}x{} w={}", p.str("text").unwrap(), p.int("count").unwrap(), p.length("width").unwrap()))),
    )
    .unwrap();
    r
}

/// Engine on its own thread, reached through a channel, as the commit thread is in the app.
struct EngineHost {
    tx: Mutex<mpsc::Sender<(String, Params, mpsc::Sender<Reply>)>>,
}

impl EngineHost {
    fn new() -> Arc<EngineHost> {
        let (tx, rx) = mpsc::channel::<(String, Params, mpsc::Sender<Reply>)>();
        std::thread::spawn(move || {
            let mut e = Engine::new();
            e.set_dispatch(Arc::new(echo_registry()));
            for (id, params, reply) in rx {
                let _ = reply.send(e.invoke(&id, params));
            }
        });
        Arc::new(EngineHost { tx: Mutex::new(tx) })
    }
}

impl Host for EngineHost {
    fn invoke(&self, id: &str, params: Params) -> Reply {
        let (rtx, rrx) = mpsc::channel();
        self.tx.lock().unwrap().send((id.to_string(), params, rtx)).unwrap();
        rrx.recv().unwrap()
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
}

/// Records which thread runs the command, then answers.
struct ProbeHost {
    seen: Mutex<Option<(Option<String>, std::thread::ThreadId)>>,
}

impl Host for ProbeHost {
    fn invoke(&self, _id: &str, _params: Params) -> Reply {
        let t = std::thread::current();
        *self.seen.lock().unwrap() = Some((t.name().map(str::to_string), t.id()));
        Reply::text("probed")
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
}

/// `slow` blocks until `release` runs in another script; a deadlock here means the interpreter
/// lock was held during the command.
struct GateHost {
    entered: Mutex<mpsc::Sender<()>>,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Host for GateHost {
    fn invoke(&self, id: &str, _params: Params) -> Reply {
        match id {
            "slow" => {
                self.entered.lock().unwrap().send(()).unwrap();
                let (lock, cv) = &*self.gate;
                let guard = lock.lock().unwrap();
                let (guard, timeout) = cv.wait_timeout_while(guard, Duration::from_secs(10), |open| !*open).unwrap();
                if timeout.timed_out() && !*guard {
                    return Reply::error("slow: gate never opened");
                }
                Reply::text("slow done")
            }
            _ => {
                let (lock, cv) = &*self.gate;
                *lock.lock().unwrap() = true;
                cv.notify_all();
                Reply::text("released")
            }
        }
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
}

#[test]
fn script_invoke_runs_registry_command() {
    let scripts = Scripts::new(EngineHost::new());
    let r = scripts.run("import ticad\nprint(ticad.invoke('test.echo', text='hi', count=3))\n").wait();
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains("hix3 w=250000"), "{}", r.output);
    // A command error raised in the script is a Python error with the command's message.
    let r = scripts.run("import ticad\nticad.invoke('test.nope')\n").wait();
    assert!(r.error.as_deref().unwrap_or("").contains("test.nope"), "{:?}", r.error);
}

#[test]
fn script_runs_on_its_own_thread() {
    let host = Arc::new(ProbeHost { seen: Mutex::new(None) });
    let scripts = Scripts::new(host.clone());
    let r = scripts.run("import ticad\nticad.invoke('probe')\n").wait();
    assert!(r.error.is_none(), "{:?}", r.error);
    let (name, id) = host.seen.lock().unwrap().clone().expect("the command ran");
    assert_eq!(name.as_deref(), Some("ticad-script"));
    assert_ne!(id, std::thread::current().id(), "the script must not run on the caller's thread");
}

/// Creating the `ticad` module runs no host command: the module lives as long as the interpreter,
/// so a script on a host without the object commands (or a host that answers differently) must
/// not change what the module holds.
#[test]
fn module_creation_runs_no_command() {
    let host = Arc::new(ProbeHost { seen: Mutex::new(None) });
    let scripts = Scripts::new(host.clone());
    let r = scripts.run("import ticad\nprint('module ok')\n").wait();
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.contains("module ok"), "{}", r.output);
    assert!(host.seen.lock().unwrap().is_none(), "importing ticad must not invoke a command");
}

#[test]
fn script_cancel_interrupts_loop() {
    let scripts = Scripts::new(EngineHost::new());
    let handle = scripts.run("print('started', flush=True)\nwhile True:\n    pass\n");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !handle.output().contains("started") {
        assert!(Instant::now() < deadline, "script did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.cancel();
    let r = handle.wait();
    assert!(r.cancelled, "cancel must interrupt the loop, got error {:?}", r.error);
}

#[test]
fn script_error_reports_traceback() {
    let scripts = Scripts::new(EngineHost::new());
    let r = scripts.run("def f():\n    raise ValueError('boom')\n\nf()\n").wait();
    let tb = r.error.expect("the script fails");
    assert!(tb.contains("Traceback"), "{tb}");
    assert!(tb.contains("ValueError: boom"), "{tb}");
    assert!(tb.contains("line 2"), "{tb}");
    assert!(!r.cancelled);
}

#[test]
fn lock_released_during_invoke() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let host = Arc::new(GateHost { entered: Mutex::new(entered_tx), gate: Arc::new((Mutex::new(false), Condvar::new())) });
    let scripts = Scripts::new(host);
    let a = scripts.run("import ticad\nprint(ticad.invoke('slow'))\n");
    entered_rx.recv_timeout(Duration::from_secs(10)).expect("first script reached the slow command");
    // The second script can only run while the first waits inside its command.
    let b = scripts.run("import ticad\nprint(ticad.invoke('release'))\n");
    let rb = b.wait();
    assert!(rb.error.is_none(), "{:?}", rb.error);
    let ra = a.wait();
    assert!(ra.error.is_none(), "{:?}", ra.error);
    assert!(ra.output.contains("slow done"), "{}", ra.output);
}
