//! The recent-projects list (REQ_UI_239).

use std::path::{Path, PathBuf};
use ticad_project::{MAX_RECENT, RecentProjects};

/// A scratch directory holding the state directory and the projects, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad_recent_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Scratch(dir)
    }
    fn state(&self) -> PathBuf {
        self.0.join("state")
    }
    fn board(&self, name: &str) -> PathBuf {
        let p = self.0.join(format!("{name}.kicad_pcb"));
        std::fs::write(&p, "(kicad_pcb)").expect("write board");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paths(r: &RecentProjects) -> Vec<PathBuf> {
    r.list().expect("list").into_iter().map(|e| e.path).collect()
}

// req: REQ_UI_239
#[test]
fn req_ui_239_recent_lists_opened_projects_most_recent_first() {
    let t = Scratch::new("order");
    let (a, b, c) = (t.board("a"), t.board("b"), t.board("c"));
    let r = RecentProjects::in_dir(&t.state());
    assert!(paths(&r).is_empty());
    for p in [&a, &b, &c] {
        r.record(p).expect("record");
    }
    assert_eq!(paths(&r), [c.clone(), b.clone(), a.clone()]);
    r.record(&a).expect("record");
    assert_eq!(paths(&r), [a, c, b]);
    r.clear().expect("clear");
    assert!(paths(&r).is_empty());
}

// req: REQ_UI_239
#[test]
fn req_ui_239_recent_survives_restart() {
    let t = Scratch::new("restart");
    let (a, b) = (t.board("a"), t.board("b"));
    {
        let r = RecentProjects::in_dir(&t.state());
        r.record(&a).expect("record");
        r.record(&b).expect("record");
    }
    assert_eq!(paths(&RecentProjects::in_dir(&t.state())), [b, a]);
}

#[test]
fn recent_marks_missing_paths() {
    let t = Scratch::new("missing");
    let (a, b) = (t.board("a"), t.board("b"));
    let r = RecentProjects::in_dir(&t.state());
    r.record(&a).expect("record");
    r.record(&b).expect("record");
    std::fs::remove_file(&a).expect("remove board");
    let list = r.list().expect("list");
    assert_eq!(list.len(), 2, "a missing project is kept");
    assert_eq!((list[0].path.as_path(), list[0].missing), (b.as_path(), false));
    assert_eq!((list[1].path.as_path(), list[1].missing), (a.as_path(), true));
    t.board("a");
    assert!(!r.list().expect("list")[1].missing, "it is found again when the file returns");
}

#[test]
fn recent_is_capped_and_deduplicated() {
    let t = Scratch::new("cap");
    let r = RecentProjects::in_dir(&t.state());
    let boards: Vec<PathBuf> = (0..MAX_RECENT + 5).map(|i| t.board(&format!("p{i}"))).collect();
    for p in &boards {
        r.record(p).expect("record");
    }
    let listed = paths(&r);
    assert_eq!(MAX_RECENT, 20);
    assert_eq!(listed.len(), MAX_RECENT);
    assert_eq!(listed[0], boards[MAX_RECENT + 4]);
    assert_eq!(listed[MAX_RECENT - 1], boards[5]);
    // The same file named another way is one entry.
    std::fs::create_dir_all(t.0.join("sub")).expect("subdirectory");
    r.record(&t.0.join("sub").join("..").join("p10.kicad_pcb")).expect("record");
    r.record(&boards[10]).expect("record");
    let listed = paths(&r);
    assert_eq!(listed.len(), MAX_RECENT);
    assert_eq!(listed[0], boards[10]);
    assert_eq!(listed.iter().filter(|p| p.ends_with(Path::new("p10.kicad_pcb"))).count(), 1);
}

#[test]
fn recent_concurrent_writers_keep_every_entry_and_a_whole_file() {
    let t = Scratch::new("concurrent");
    let boards: Vec<PathBuf> = (0..16).map(|i| t.board(&format!("p{i}"))).collect();
    let state = t.state();
    std::thread::scope(|s| {
        for p in &boards {
            // One store per writer, as one per process.
            s.spawn(|| RecentProjects::in_dir(&state).record(p).expect("record"));
        }
    });
    assert_eq!(paths(&RecentProjects::in_dir(&state)).len(), boards.len());
    let left: Vec<String> = std::fs::read_dir(&state).expect("state").map(|e| e.expect("entry").file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp")).collect();
    assert!(left.is_empty(), "temporary files left behind: {left:?}");
}

#[test]
fn recent_damaged_file_reads_as_empty_and_is_replaced() {
    let t = Scratch::new("damaged");
    let a = t.board("a");
    std::fs::create_dir_all(t.state()).expect("state");
    std::fs::write(t.state().join("recent_projects.json"), "{not json").expect("write");
    let r = RecentProjects::in_dir(&t.state());
    assert!(paths(&r).is_empty());
    r.record(&a).expect("record");
    assert_eq!(paths(&r), [a]);
}

#[test]
fn recent_held_lock_is_given_up_on() {
    let t = Scratch::new("locked");
    let a = t.board("a");
    std::fs::create_dir_all(t.state()).expect("state");
    let held = std::fs::File::create(t.state().join("recent_projects.lock")).expect("lock file");
    held.lock().expect("lock");
    let r = RecentProjects::in_dir(&t.state());
    let err = r.record(&a).expect_err("another holder has the lock");
    assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    assert!(paths(&r).is_empty(), "reading needs no lock");
    drop(held);
    r.record(&a).expect("record");
    assert_eq!(paths(&r), [a]);
}
