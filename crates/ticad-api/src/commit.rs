//! Commit groups (REQ_UI_230): see "Commit groups" in the crate documentation.
//!
//! A group does not hold a scope open on the served board, which would take in the commits of the
//! user and of other clients and hold back their undo. It runs its requests on a private copy of
//! the board, on a commit thread of its own, and `commit.end` lands the copy's operations on the
//! served board as one commit. Until then the served board and its history are untouched, so
//! aborting a group is dropping the copy.

use crate::json::error;
use serde_json::{json, Map, Value as Json};
use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::{Branch, Latest};
use ticad_edit::Registry;
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, ForkSeed, RouteSettings};

/// The requests the API answers here.
pub(crate) const REQUESTS: [&str; 3] = ["commit.begin", "commit.end", "commit.abort"];

/// Commands that write the board file or the records beside it, put another board in place of the
/// group's, or keep state in the session that would end with the group. A script or macro cannot
/// get round this to save: the copy itself refuses (`Session::save`).
const NOT_IN_A_GROUP: [&str; 17] = [
    "board.close",
    "board.new",
    "board.open",
    "board.save",
    "board.switch",
    "checkpoint.restore",
    "checkpoint.save",
    "file.history_restore",
    "file.revert",
    "import.board",
    "netlist.apply",
    "netlist.import",
    "project.new",
    "project.open_file",
    "project.open_recent",
    "project.unarchive",
    "samples.open",
];

/// The open group of one connection. Dropping it aborts it.
pub(crate) struct Group {
    name: String,
    /// The group's own engine: a copy of the board.
    copy: EngineHandle,
    /// The copy's latest-snapshot pointer, which tells whether it still has that board.
    copy_board: Arc<Latest>,
    /// The served board as it was at `commit.begin`, to land the copy's operations on.
    base: Branch,
    /// The served board's latest-snapshot pointer at `commit.begin`.
    served_board: Arc<Latest>,
}

/// Answer the request `commit.<verb>` of a connection whose open group is `group`.
pub(crate) fn answer(handle: &EngineHandle, group: &mut Option<Group>, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
    let named = command == "commit.begin";
    if let Some(name) = params.keys().find(|k| !(named && *k == "name")) {
        return error(id, format!("{command}: unknown parameter '{name}'"));
    }
    let done = match command {
        "commit.begin" if group.is_some() => Err("a commit group is already open, and commit groups do not nest".to_owned()),
        "commit.begin" => match params.get("name").and_then(Json::as_str).filter(|n| !n.trim().is_empty()) {
            Some(name) => begin(handle, name).map(|g| *group = Some(g)),
            None => Err("the parameter 'name' is the title of the undo step".to_owned()),
        },
        "commit.abort" => group.take().map(drop).ok_or_else(none_open),
        _ => end(handle, group),
    };
    match done {
        Ok(()) => json!({ "id": id, "ok": true }),
        Err(m) => error(id, format!("{command}: {m}")),
    }
}

fn none_open() -> String {
    "no commit group is open".to_owned()
}

fn stopped() -> String {
    "commit thread stopped".to_owned()
}

/// What a group takes from the served board on that board's commit thread.
struct Seed {
    fork: ForkSeed,
    served_board: Arc<Latest>,
    path: Option<PathBuf>,
    route_settings: RouteSettings,
}

/// All that `commit.begin` does on the served board's commit thread, which the user and the other
/// clients wait for. So it takes shared handles and one clone of the board, as a commit does, and
/// leaves the copying and the building of the group's engine to the connection's thread.
fn seed(e: &Engine) -> Result<Seed, String> {
    let session = e.session.as_ref().ok_or("no board is open")?;
    Ok(Seed {
        fork: e.fork_seed().map_err(|err| err.0)?,
        served_board: session.latest(),
        path: session.path.clone(),
        route_settings: e.route_settings.clone(),
    })
}

/// Copy the served board as it is after every command queued before this request.
fn begin(handle: &EngineHandle, name: &str) -> Result<Group, String> {
    let Seed { fork, served_board, path, route_settings } = handle.query(seed).ok_or_else(stopped)??;
    let base = fork.branch();
    let mut engine = fork.engine().map_err(|e| e.0)?;
    engine.route_settings = route_settings;
    // Project libraries and settings are found beside the board file.
    if let Some(s) = engine.session.as_mut() {
        s.path = path;
    }
    let copy_board = engine.s().map_err(|e| e.0)?.latest();
    Ok(Group { name: name.to_owned(), copy: EngineHandle::spawn(engine), copy_board, base, served_board })
}

/// Land the open group. It stays open if a route is in progress; otherwise it is closed, whether
/// or not its changes could be applied.
fn end(handle: &EngineHandle, group: &mut Option<Group>) -> Result<(), String> {
    if group.as_ref().ok_or_else(none_open)?.copy.has_active_route() {
        return Err("a route is still in progress: commit or abort it first".to_owned());
    }
    let Group { name, copy, copy_board, mut base, served_board } = group.take().ok_or_else(none_open)?;
    let base_nets = base.board().nets.len();
    let (nets, ops) = copy
        .update(move |e| {
            let s = e.session.as_mut().filter(|s| Arc::ptr_eq(&s.latest(), &copy_board) && s.log_complete());
            let s = s.ok_or("the group was not applied: its board was replaced inside it")?;
            Ok::<_, String>((s.board.nets.get(base_nets..).unwrap_or_default().to_vec(), s.take_log()))
        })
        .ok_or_else(stopped)??;
    let refused = |m: String| format!("the group was not applied: {}", m.strip_prefix("branch not accepted: ").unwrap_or(&m));
    base.apply_run(&nets, ops).map_err(|e| refused(e.0))?;
    handle
        .update(move |e| {
            let s = e.session.as_mut().filter(|s| Arc::ptr_eq(&s.latest(), &served_board));
            let s = s.ok_or_else(|| refused("the board was closed or replaced since commit.begin".to_owned()))?;
            s.accept(base, &name).map_err(|e| refused(e.0))
        })
        .ok_or_else(stopped)?
}

impl Group {
    /// Answer a request that is not about groups, on the group's copy of the board.
    pub(crate) fn run(&self, id: &Json, command: &str, params: &Map<String, Json>) -> Json {
        let dispatcher = self.copy.dispatcher();
        let registry = dispatcher.as_ref().and_then(|d| d.as_any().downcast_ref::<Registry>());
        let spec = registry.and_then(|r| r.get(command));
        if spec.is_some_and(|s| NOT_IN_A_GROUP.contains(&s.id.as_str())) {
            return error(id, format!("{command}: not available inside a commit group"));
        }
        crate::json::dispatch(&self.copy, id, command, params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use ticad_engine::command::Dispatch;

    /// A board whose file is large, as a dense board's is with its filled planes: two footprints
    /// and a zone with a long filled outline.
    fn large_board() -> String {
        let fill: String = (0..100_000).map(|i| format!("(xy {} {})", 1.0 + f64::from(i % 1000) * 0.03, 15.0 + f64::from(i / 1000) * 0.1)).collect();
        let footprint = |r: &str, x: u32| {
            format!(r#"(footprint "Lib:R" (layer "F.Cu") (uuid "fp-{r}") (at {x} 10) (property "Reference" "{r}" (at 0 0) (layer "F.SilkS")) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "pad-{r}")))"#)
        };
        format!(
            r#"(kicad_pcb (version 20240108) (generator "pcbnew") (layers (0 "F.Cu" signal) (31 "B.Cu" signal)) (net 0 "") (net 1 "N1") {} {}
            (zone (net 1) (net_name "N1") (layer "F.Cu") (uuid "zone-1") (hatch edge 0.5) (fill yes) (polygon (pts (xy 1 15) (xy 31 15) (xy 31 25) (xy 1 25))) (filled_polygon (layer "F.Cu") (pts {fill}))))"#,
            footprint("R1", 10),
            footprint("R2", 20),
        )
    }

    /// The review focus of the task: what a group takes of the served board's commit thread.
    #[test]
    fn begin_holds_the_commit_thread_no_longer_than_a_commit() {
        let dir = std::env::temp_dir().join(format!("ticad-api-begin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join("large.kicad_pcb");
        std::fs::write(&path, large_board()).expect("write board");
        let registry: Arc<dyn Dispatch> = Arc::new(ticad_edit::commands::registry());
        let mut engine = Engine::new();
        engine.set_dispatch(registry);
        let opened = engine.open(&path).map_err(|e| e.0);
        let handle = EngineHandle::spawn(engine);

        // The quickest of several of each, so that a busy machine does not decide the result.
        let (mut held, mut commit) = (Duration::MAX, Duration::MAX);
        for i in 0..8 {
            let (time, taken) = handle
                .query(|e| {
                    let start = Instant::now();
                    let taken = seed(e);
                    (start.elapsed(), taken)
                })
                .expect("commit thread");
            assert!(taken.is_ok(), "{:?}", taken.err());
            held = held.min(time);
            let to = json!({ "reference": "R1", "x": 10 + i % 2, "y": 12 });
            let start = Instant::now();
            let reply = crate::json::dispatch(&handle, &json!(i), "place.move", to.as_object().expect("params"));
            commit = commit.min(start.elapsed());
            assert_eq!(reply["ok"], true, "{reply}");
        }
        drop(handle);
        let _ = std::fs::remove_dir_all(&dir);
        opened.expect("open");
        println!("commit.begin held the commit thread {held:?}; place.move took {commit:?}");
        assert!(held <= commit, "commit.begin held the commit thread {held:?}; a commit takes {commit:?}");
    }

    #[test]
    fn the_listed_commands_exist_and_the_group_requests_hide_none() {
        let registry = ticad_edit::commands::registry();
        for id in NOT_IN_A_GROUP {
            assert_eq!(registry.get(id).map(|s| s.id.as_str()), Some(id));
        }
        for name in REQUESTS {
            assert!(registry.get(name).is_none(), "'{name}' is also a registry command or alias");
        }
    }
}
