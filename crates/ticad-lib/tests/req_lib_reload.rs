//! Tests for library change detection and reload (T3.091, REQ_LIB_090).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use ticad_lib::{
    Followed, LibTable, LibraryChange, LibraryIndex, LibrarySource, LibrarySources, LibraryTiming, LibraryWatcher,
    OpenFootprint, Pattern, Resolver, SearchFilters, TableEntry, search,
};
use ticad_model::par::NoCtx;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-lib-reload-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TmpDir(d)
    }
    fn dir(&self, name: &str) -> PathBuf {
        let d = self.0.join(name);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn footprint(name: &str, descr: &str, pads: usize) -> String {
    let mut s = format!("(footprint \"{name}\"\n\t(version 20260206)\n\t(generator \"test\")\n\t(layer \"F.Cu\")\n\t(descr \"{descr}\")\n");
    for i in 1..=pads {
        s.push_str(&format!("\t(pad \"{i}\" smd rect (at {i} 0) (size 1 1) (layers \"F.Cu\"))\n"));
    }
    s.push_str(")\n");
    s
}

fn write(dir: &Path, name: &str, descr: &str, pads: usize) -> PathBuf {
    let path = dir.join(format!("{name}.kicad_mod"));
    std::fs::write(&path, footprint(name, descr, pads)).unwrap();
    path
}

const FAST: LibraryTiming = LibraryTiming {
    interval: Duration::from_millis(20),
    settle: Duration::from_millis(300),
    max_delay: Duration::from_secs(5),
};

/// A watcher on `sources` whose baseline has been taken.
fn watch(sources: LibrarySources) -> (LibraryWatcher, Receiver<LibraryChange>, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let (watcher, rx) = LibraryWatcher::start_with_timing(
        sources,
        FAST,
        Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }),
    );
    assert!(watcher.sync(Duration::from_secs(10)), "the watcher takes its baseline");
    (watcher, rx, wakes)
}

fn one_library(nickname: &str, dir: &Path) -> LibrarySources {
    LibrarySources { libraries: vec![LibrarySource::pretty(nickname, dir)], tables: Vec::new() }
}

fn next(rx: &Receiver<LibraryChange>) -> LibraryChange {
    rx.recv_timeout(Duration::from_secs(10)).expect("a library change event")
}

/// No further event arrives for long enough that a pending one would have been published.
fn quiet(rx: &Receiver<LibraryChange>) {
    if let Ok(c) = rx.recv_timeout(Duration::from_millis(700)) {
        panic!("unexpected library change {c:?}");
    }
}

fn found(index: &LibraryIndex, text: &str) -> Vec<String> {
    search(std::slice::from_ref(index), &Pattern::wildcard(text), &SearchFilters::default()).iter().map(|h| h.id()).collect()
}

// req: REQ_LIB_090
#[test]
fn req_lib_090_new_file_appears_without_restart() {
    let t = TmpDir::new("new");
    let dir = t.dir("Passive.pretty");
    write(&dir, "R_0603", "Resistor 0603", 2);
    let mut index = LibraryIndex::build("Passive", &dir, &NoCtx).unwrap().0;
    let (_watcher, rx, wakes) = watch(one_library("Passive", &dir));

    let added = write(&dir, "R_0805", "Resistor 0805", 2);
    let change = next(&rx);
    assert_eq!(change.files.len(), 1, "{change:?}");
    assert_eq!(change.files[0].path, added);
    assert_eq!(change.files[0].library, "Passive");
    assert!(!change.files[0].removed);
    assert!(change.tables.is_empty());
    assert!(change.update_index(&mut index, &dir, &NoCtx).unwrap().is_some());
    assert_eq!(found(&index, "0805"), ["Passive:R_0805"]);
    // The service thread wakes after sending, so the callback may still be on its way.
    let deadline = Instant::now() + Duration::from_secs(2);
    while wakes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(wakes.load(Ordering::SeqCst) >= 1);

    // A removed file leaves the index the same way.
    std::fs::remove_file(&added).unwrap();
    let change = next(&rx);
    assert_eq!(change.files.len(), 1, "{change:?}");
    assert!(change.files[0].removed && change.files[0].path == added);
    change.update_index(&mut index, &dir, &NoCtx).unwrap();
    assert!(found(&index, "0805").is_empty());
}

// req: REQ_LIB_090
#[test]
fn req_lib_090_changed_footprint_publishes_event() {
    let t = TmpDir::new("changed");
    let dir = t.dir("Passive.pretty");
    let r = write(&dir, "R_0603", "Resistor 0603", 2);
    write(&dir, "C_0603", "Capacitor 0603", 2);
    let other = t.dir("IC.pretty");
    write(&other, "SOIC-8", "SOIC", 8);
    let mut index = LibraryIndex::build("Passive", &dir, &NoCtx).unwrap().0;
    let mut untouched = LibraryIndex::build("IC", &other, &NoCtx).unwrap().0;
    let mut sources = one_library("Passive", &dir);
    sources.libraries.push(LibrarySource::pretty("IC", &other));
    let (_watcher, rx, _) = watch(sources);

    // Files that are not footprints are not library content.
    std::fs::write(dir.join("notes.txt"), "not a footprint").unwrap();
    quiet(&rx);

    write(&dir, "R_0603", "Resistor 0603, three pads", 3);
    let change = next(&rx);
    assert_eq!(change.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [r]);
    assert_eq!(change.libraries(), ["Passive"]);
    assert_eq!(change.update_index(&mut index, &dir, &NoCtx).unwrap().map(|s| s.parsed), Some(1));
    assert_eq!(index.get("R_0603").unwrap().pad_count, 3);
    assert_eq!(change.update_index(&mut untouched, &other, &NoCtx).unwrap(), None);
    quiet(&rx);
}

// req: REQ_LIB_090
#[test]
fn req_lib_090_open_edited_footprint_not_overwritten() {
    let t = TmpDir::new("open");
    let dir = t.dir("Passive.pretty");
    let path = write(&dir, "R_0603", "Resistor 0603", 2);
    let (_watcher, rx, _) = watch(one_library("Passive", &dir));
    let mut open = OpenFootprint::open("Passive", &dir, "R_0603").unwrap();

    // Without unsaved edits the new content is simply loaded.
    write(&dir, "R_0603", "changed outside", 3);
    let change = next(&rx);
    assert!(matches!(open.follow(&change), Followed::Reloaded));
    assert_eq!(open.footprint().description, "changed outside");
    assert!(!open.has_unsaved_edits());

    // With unsaved edits it is not replaced: reload or keep is offered.
    open.footprint_mut().description = "my edit".into();
    write(&dir, "R_0603", "changed outside again", 4);
    let change = next(&rx);
    let Followed::Offer(offer) = open.follow(&change) else { panic!("expected an offer") };
    assert_eq!(offer.path, path);
    let text = offer.to_string();
    for part in [path.to_str().unwrap(), "Passive:R_0603", "unsaved", "reload", "keep"] {
        assert!(text.contains(part), "the message lacks {part:?}: {text}");
    }
    assert_eq!(open.footprint().description, "my edit");
    assert_eq!(open.footprint().pads.len(), 3);

    // Keep: the edits stay and the same content on disk is not asked about again.
    open.keep();
    assert!(matches!(open.follow(&change), Followed::Unaffected));
    assert_eq!(open.footprint().description, "my edit");
    assert!(open.has_unsaved_edits());

    // A further change asks again; reload takes the file and drops the edits.
    write(&dir, "R_0603", "third version", 5);
    let change = next(&rx);
    assert!(matches!(open.follow(&change), Followed::Offer(_)));
    assert_eq!(open.footprint().description, "my edit");
    open.reload().unwrap();
    assert_eq!(open.footprint().description, "third version");
    assert_eq!(open.footprint().pads.len(), 5);
    assert!(!open.has_unsaved_edits());

    // The editor's own save is not an external change.
    open.footprint_mut().description = "saved by me".into();
    open.save().unwrap();
    let change = next(&rx);
    assert!(matches!(open.follow(&change), Followed::Unaffected));
    assert_eq!(open.footprint().description, "saved by me");

    // A file that cannot be read leaves the open footprint as it is.
    std::fs::write(&path, "(footprint \"R_0603\"").unwrap();
    let change = next(&rx);
    let Followed::Failed(failure) = open.follow(&change) else { panic!("expected a failure") };
    assert!(failure.to_string().contains(path.to_str().unwrap()), "{failure}");
    assert_eq!(open.footprint().description, "saved by me");

    // A deleted file leaves the footprint in the editor, as unsaved work.
    std::fs::remove_file(&path).unwrap();
    let change = next(&rx);
    assert!(matches!(open.follow(&change), Followed::Removed(_)));
    assert_eq!(open.footprint().description, "saved by me");
    assert!(open.has_unsaved_edits());
}

#[test]
fn a_burst_of_changes_is_one_event() {
    let t = TmpDir::new("burst");
    let dir = t.dir("Many.pretty");
    let (_watcher, rx, _) = watch(one_library("Many", &dir));
    let paths: Vec<PathBuf> = (0..40).map(|i| write(&dir, &format!("F{i:02}"), "burst", 1)).collect();
    let change = next(&rx);
    assert_eq!(change.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), paths);
    quiet(&rx);
}

#[test]
fn enabled_libraries_and_tables_of_the_resolver_are_watched() {
    let t = TmpDir::new("sources");
    let on = t.dir("On.pretty");
    let off = t.dir("Off.pretty");
    // Not made yet: its footprints are seen once it is.
    let later = t.0.join("Later.pretty");
    let mut table = LibTable::new();
    table.add(TableEntry::new("On", on.to_str().unwrap())).unwrap();
    let mut disabled = TableEntry::new("Off", off.to_str().unwrap());
    disabled.enabled = false;
    table.add(disabled).unwrap();
    table.add(TableEntry::new("Later", later.to_str().unwrap())).unwrap();
    let table_path = t.0.join("fp-lib-table");
    table.write(&table_path).unwrap();

    let vars = ticad_project::PathVars::new(t.0.clone(), Default::default(), Default::default());
    let resolver = Resolver::new(LibTable::new(), table.clone(), vars);
    let mut sources = LibrarySources::from_resolver(&resolver);
    assert_eq!(sources.libraries.iter().map(|l| l.library.as_str()).collect::<Vec<_>>(), ["On", "Later"]);
    sources.tables.push(table_path.clone());
    let (watcher, rx, _) = watch(sources.clone());

    write(&off, "X", "disabled library", 1);
    quiet(&rx);
    std::fs::create_dir_all(&later).unwrap();
    let new = write(&later, "Y", "directory made later", 1);
    assert_eq!(next(&rx).files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [new]);

    table.add(TableEntry::new("More", off.to_str().unwrap())).unwrap();
    table.write(&table_path).unwrap();
    let change = next(&rx);
    assert_eq!(change.tables, [table_path]);
    assert!(change.files.is_empty());

    // The reader of the table hands the new set back; files already there are not news.
    sources.libraries.push(LibrarySource::pretty("More", &off));
    watcher.set_sources(sources);
    assert!(watcher.sync(Duration::from_secs(10)));
    quiet(&rx);
    let z = write(&off, "Z", "now watched", 1);
    let change = next(&rx);
    assert_eq!(change.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [z]);
    assert_eq!(change.libraries(), ["More"]);
}
