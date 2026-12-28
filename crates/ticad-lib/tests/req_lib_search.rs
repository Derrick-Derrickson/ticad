//! Tests for the library metadata index and search (T3.088, REQ_LIB_073, REQ_LIB_074).
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ticad_lib::{LibraryIndex, Pattern, SearchFilters, search};
use ticad_model::par::NoCtx;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> TmpDir {
        let d = std::env::temp_dir().join(format!("ticad-lib-search-{tag}-{}", std::process::id()));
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

/// The text of a footprint file with `pads` pads.
fn footprint(name: &str, descr: &str, tags: &str, pads: usize, attr: &str) -> String {
    let mut s = format!("(footprint \"{name}\"\n\t(version 20260206)\n\t(generator \"test\")\n\t(layer \"F.Cu\")\n\t(descr \"{descr}\")\n\t(tags \"{tags}\")\n");
    s.push_str("\t(property \"Reference\" \"REF**\" (at 0 -1 0) (layer \"F.SilkS\"))\n");
    s.push_str("\t(property \"Value\" \"X\" (at 0 1 0) (layer \"F.Fab\"))\n");
    if !attr.is_empty() {
        s.push_str(&format!("\t(attr {attr})\n"));
    }
    for i in 1..=pads {
        s.push_str(&format!("\t(pad \"{i}\" smd rect (at {i} 0) (size 1 1) (layers \"F.Cu\"))\n"));
    }
    s.push_str(")\n");
    s
}

fn write(dir: &Path, name: &str, descr: &str, tags: &str, pads: usize, attr: &str) {
    std::fs::write(dir.join(format!("{name}.kicad_mod")), footprint(name, descr, tags, pads, attr)).unwrap();
}

/// Two libraries: passives (2 and 3 pads) and ICs (8, 14 and 16 pads).
fn two_libraries(t: &TmpDir) -> (PathBuf, PathBuf) {
    let passive = t.dir("Passive.pretty");
    write(&passive, "R_0603", "Resistor SMD 0603", "resistor chip", 2, "smd");
    write(&passive, "R_0805", "Resistor SMD 0805", "resistor chip", 2, "smd");
    write(&passive, "C_0603", "Capacitor SMD 0603", "capacitor chip", 2, "smd");
    write(&passive, "SOT-23", "Small outline transistor", "transistor sot", 3, "smd");
    let ic = t.dir("IC.pretty");
    write(&ic, "SOIC-8_3.9x4.9mm_P1.27mm", "SOIC, 8 Pin, 1.27mm pitch", "SOIC SO", 8, "smd");
    write(&ic, "SOIC-14_3.9x8.7mm_P1.27mm", "SOIC, 14 Pin, 1.27mm pitch", "SOIC SO", 14, "smd");
    write(&ic, "DIP-16_W7.62mm", "16-lead through hole DIP", "THT DIP DIL PDIP", 16, "through_hole");
    write(&ic, "TSSOP-8", "Thin shrink small outline, 8 Pin", "TSSOP", 8, "smd");
    (passive, ic)
}

fn indexes(passive: &Path, ic: &Path) -> Vec<LibraryIndex> {
    vec![LibraryIndex::build("Passive", passive, &NoCtx).unwrap().0, LibraryIndex::build("IC", ic, &NoCtx).unwrap().0]
}

fn ids(hits: &[ticad_lib::SearchHit]) -> Vec<String> {
    hits.iter().map(|h| h.id()).collect()
}

fn find(ixs: &[LibraryIndex], pattern: &Pattern, f: &SearchFilters) -> Vec<String> {
    ids(&search(ixs, pattern, f))
}

// req: REQ_LIB_073
#[test]
fn req_lib_073_wildcard_and_regex_over_name_description_keywords() {
    let t = TmpDir::new("pattern");
    let (p, i) = two_libraries(&t);
    let ixs = indexes(&p, &i);
    let none = SearchFilters::default();

    // A name, by wildcard, in any case.
    assert_eq!(find(&ixs, &Pattern::wildcard("r_0*"), &none), ["Passive:R_0603", "Passive:R_0805"]);
    assert_eq!(find(&ixs, &Pattern::wildcard("SOT-2?"), &none), ["Passive:SOT-23"]);
    // A description word that is in no name, and a keyword that is in no name or description.
    assert_eq!(find(&ixs, &Pattern::wildcard("capacitor"), &none), ["Passive:C_0603"]);
    assert_eq!(find(&ixs, &Pattern::wildcard("pdip"), &none), ["IC:DIP-16_W7.62mm"]);
    // Several terms must all be found, each in any of the three fields.
    assert_eq!(find(&ixs, &Pattern::wildcard("resistor 0805"), &none), ["Passive:R_0805"]);
    assert_eq!(find(&ixs, &Pattern::wildcard("soic p1.27mm 14"), &none), ["IC:SOIC-14_3.9x8.7mm_P1.27mm"]);
    // Wildcards inside a term.
    assert_eq!(find(&ixs, &Pattern::wildcard("tssop*8"), &none), ["IC:TSSOP-8"]);
    // No terms: everything.
    assert_eq!(find(&ixs, &Pattern::wildcard(""), &none).len(), 8);

    // Regular expressions over the same three fields.
    let re = |s: &str| Pattern::regex(s).unwrap();
    assert_eq!(find(&ixs, &re("^R_0[68]0[35]$"), &none), ["Passive:R_0603", "Passive:R_0805"]);
    assert_eq!(find(&ixs, &re("^(C|R)_0603$"), &none), ["Passive:C_0603", "Passive:R_0603"]);
    assert_eq!(find(&ixs, &re("(14|16)( Pin|-lead)"), &none), ["IC:DIP-16_W7.62mm", "IC:SOIC-14_3.9x8.7mm_P1.27mm"]);
    assert_eq!(find(&ixs, &re("^TSSOP$"), &none), ["IC:TSSOP-8"]);
    assert_eq!(find(&ixs, &re("transist(or|er)"), &none), ["Passive:SOT-23"]);
}

// req: REQ_LIB_073
#[test]
fn req_lib_073_invalid_regex_gives_a_message() {
    for bad in ["(", "[a-", "a{2,1}", "*x", "(?<n>x", "\\"] {
        let e = Pattern::regex(bad).expect_err(bad);
        assert!(e.contains("invalid regular expression") && e.contains(bad), "{e}");
    }
}

// req: REQ_LIB_074
#[test]
fn req_lib_074_filter_by_library_and_pad_count() {
    let t = TmpDir::new("filters");
    let (p, i) = two_libraries(&t);
    let ixs = indexes(&p, &i);
    let any = Pattern::wildcard("");

    let only = |libs: &[&str]| SearchFilters { libraries: libs.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    assert_eq!(find(&ixs, &any, &only(&["Passive"])).len(), 4);
    assert!(find(&ixs, &any, &only(&["Passive"])).iter().all(|id| id.starts_with("Passive:")));
    assert_eq!(find(&ixs, &any, &only(&["IC"])).len(), 4);
    assert_eq!(find(&ixs, &any, &only(&["IC", "Passive"])).len(), 8);
    assert!(find(&ixs, &any, &only(&["Nowhere"])).is_empty());

    assert_eq!(find(&ixs, &any, &SearchFilters::default().with_pad_count(8)), ["IC:SOIC-8_3.9x4.9mm_P1.27mm", "IC:TSSOP-8"]);
    assert_eq!(find(&ixs, &any, &SearchFilters::default().with_pad_count(3)), ["Passive:SOT-23"]);
    let (lo, hi) = SearchFilters::parse_pads("8-14").unwrap();
    let range = SearchFilters { min_pads: lo, max_pads: hi, ..Default::default() };
    assert_eq!(find(&ixs, &any, &range), ["IC:SOIC-14_3.9x8.7mm_P1.27mm", "IC:SOIC-8_3.9x4.9mm_P1.27mm", "IC:TSSOP-8"]);
    assert_eq!(SearchFilters::parse_pads("16-").unwrap(), (Some(16), None));
    assert_eq!(SearchFilters::parse_pads("-2").unwrap(), (None, Some(2)));
    assert!(SearchFilters::parse_pads("a").is_err() && SearchFilters::parse_pads("9-3").is_err() && SearchFilters::parse_pads("-").is_err());

    // All three together with a pattern.
    let both = SearchFilters { libraries: vec!["IC".into()], min_pads: Some(8), max_pads: Some(8), ..Default::default() };
    assert_eq!(find(&ixs, &Pattern::wildcard("soic"), &both), ["IC:SOIC-8_3.9x4.9mm_P1.27mm"]);
}

// req: REQ_LIB_074
#[test]
fn req_lib_074_symbol_footprint_filters_applied() {
    let t = TmpDir::new("symfilters");
    let (p, i) = two_libraries(&t);
    let ixs = indexes(&p, &i);
    let any = Pattern::wildcard("");
    let with = |fs: &[&str]| SearchFilters { footprint_filters: fs.iter().map(|s| s.to_string()).collect(), ..Default::default() };

    assert_eq!(find(&ixs, &any, &with(&["R_*", "C_*"])), ["Passive:C_0603", "Passive:R_0603", "Passive:R_0805"]);
    assert_eq!(find(&ixs, &any, &with(&["SOIC*3.9mm*"])), Vec::<String>::new());
    assert_eq!(find(&ixs, &any, &with(&["SOIC*3.9x*"])), ["IC:SOIC-14_3.9x8.7mm_P1.27mm", "IC:SOIC-8_3.9x4.9mm_P1.27mm"]);
    // Case-insensitive, matched against the whole name, and `?` is one character.
    assert_eq!(find(&ixs, &any, &with(&["tssop-?"])), ["IC:TSSOP-8"]);
    assert!(find(&ixs, &any, &with(&["R_06"])).is_empty());
    // A pattern naming a library is matched against `library:name`.
    assert_eq!(find(&ixs, &any, &with(&["IC:DIP*"])), ["IC:DIP-16_W7.62mm"]);
    assert!(find(&ixs, &any, &with(&["Passive:DIP*"])).is_empty());
    // They narrow a pattern search and combine with the pad count.
    let f = SearchFilters { footprint_filters: vec!["SOIC*".into(), "TSSOP*".into()], min_pads: Some(10), ..Default::default() };
    assert_eq!(find(&ixs, &Pattern::wildcard("pin"), &f), ["IC:SOIC-14_3.9x8.7mm_P1.27mm"]);
}

#[test]
fn search_results_are_in_a_stable_order_and_never_read_files() {
    let t = TmpDir::new("order");
    let (p, i) = two_libraries(&t);
    // The libraries are given in the opposite order: results still sort by library, then name.
    let ixs = vec![LibraryIndex::build("Passive", &p, &NoCtx).unwrap().0, LibraryIndex::build("IC", &i, &NoCtx).unwrap().0];
    // Search does not open footprint files: with the files gone the results are the same.
    drop(t);
    let a = find(&ixs, &Pattern::wildcard(""), &SearchFilters::default());
    assert_eq!(a.len(), 8);
    assert!(a.windows(2).all(|w| w[0] < w[1]), "{a:?}");
    assert_eq!(a[0], "IC:DIP-16_W7.62mm");
    assert_eq!(a[7], "Passive:SOT-23");
    let rev: Vec<LibraryIndex> = ixs.iter().rev().cloned().collect();
    assert_eq!(find(&rev, &Pattern::wildcard(""), &SearchFilters::default()), a);
}

/// Number of files an index refresh parsed, read without parsing, and skipped.
fn counts(s: ticad_lib::RefreshStats) -> (usize, usize, usize, usize) {
    (s.parsed, s.touched, s.kept, s.removed)
}

#[test]
fn index_refresh_reparses_only_changed_files() {
    let t = TmpDir::new("refresh");
    let dir = t.dir("L.pretty");
    for n in 0..6 {
        write(&dir, &format!("F{n}"), &format!("part {n}"), "k", n + 1, "smd");
    }
    let (mut ix, st) = LibraryIndex::build("L", &dir, &NoCtx).unwrap();
    assert_eq!(counts(st), (6, 0, 0, 0));
    assert_eq!(ix.len(), 6);
    assert_eq!(ix.get("F3").unwrap().pad_count, 4);
    assert_eq!(ix.get("F3").unwrap().attributes, ["smd"]);

    // Nothing changed: nothing is read.
    assert_eq!(counts(ix.refresh(&dir, &NoCtx).unwrap()), (0, 0, 6, 0));

    // One file edited (different size, so a different time or size is seen): one parse.
    write(&dir, "F2", "part two, changed", "k new", 9, "smd");
    assert_eq!(counts(ix.refresh(&dir, &NoCtx).unwrap()), (1, 0, 5, 0));
    assert_eq!(ix.get("F2").unwrap().pad_count, 9);
    assert_eq!(ix.get("F2").unwrap().description, "part two, changed");
    assert_eq!(ix.get("F2").unwrap().keywords, "k new");

    // A file rewritten with the same bytes and a new time: read and hashed, not parsed.
    let text = std::fs::read_to_string(dir.join("F4.kicad_mod")).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(dir.join("F4.kicad_mod"), &text).unwrap();
    let old_time = ix.get("F4").unwrap().mtime_ns;
    let st = ix.refresh(&dir, &NoCtx).unwrap();
    assert_eq!(st.parsed, 0, "{st:?}");
    assert_eq!(st.kept + st.touched, 6, "{st:?}");
    assert!(ix.get("F4").unwrap().mtime_ns >= old_time);

    // One file added, one removed, a non-footprint file ignored.
    write(&dir, "G1", "new part", "k", 2, "");
    std::fs::remove_file(dir.join("F0.kicad_mod")).unwrap();
    std::fs::write(dir.join("notes.txt"), "not a footprint").unwrap();
    assert_eq!(counts(ix.refresh(&dir, &NoCtx).unwrap()), (1, 0, 5, 1));
    assert!(ix.get("F0").is_none() && ix.get("G1").is_some());
    let names: Vec<&str> = ix.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["F1", "F2", "F3", "F4", "F5", "G1"]);

    // A file that is not a footprint is kept with its reason and is not a result.
    std::fs::write(dir.join("Bad.kicad_mod"), "(footprint \"Bad\" (oops").unwrap();
    assert_eq!(counts(ix.refresh(&dir, &NoCtx).unwrap()), (1, 0, 6, 0));
    assert_eq!(ix.problems().len(), 1);
    assert_eq!(ix.problems()[0].0, "Bad");
    assert_eq!(counts(ix.refresh(&dir, &NoCtx).unwrap()), (0, 0, 7, 0));
    let ixs = [ix];
    assert!(!find(&ixs, &Pattern::wildcard(""), &SearchFilters::default()).contains(&"L:Bad".to_string()));
}

#[test]
fn index_is_cached_on_disk_and_identical_at_any_thread_count() {
    let t = TmpDir::new("cache");
    let dir = t.dir("L.pretty");
    for n in 0..40 {
        write(&dir, &format!("P{n:02}"), &format!("part \"{n}\" \t tab"), "a b", n % 7 + 1, if n % 2 == 0 { "smd" } else { "through_hole exclude_from_bom" });
    }
    let build = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| LibraryIndex::build("L", &dir, &NoCtx).unwrap().0)
    };
    let one = build(1);
    let eight = build(8);
    assert_eq!(one.to_json(), eight.to_json());
    assert_eq!(one, eight);

    // The cache file round trips and is replaced whole.
    let cache = t.0.join("cache").join("L.json");
    one.save(&cache).unwrap();
    assert_eq!(std::fs::read_dir(t.0.join("cache")).unwrap().count(), 1, "no temporary file is left");
    let mut back = LibraryIndex::load("L", &cache);
    assert_eq!(back, one);
    // A refresh from the cache reads nothing.
    assert_eq!(counts(back.refresh(&dir, &NoCtx).unwrap()), (0, 0, 40, 0));
    // A damaged or foreign cache is ignored, not trusted.
    std::fs::write(&cache, "{\"version\": 99, \"entries\": []}").unwrap();
    assert!(LibraryIndex::load("L", &cache).is_empty());
    std::fs::write(&cache, "not json").unwrap();
    assert!(LibraryIndex::load("L", &cache).is_empty());
    assert!(LibraryIndex::load("L", &t.0.join("absent.json")).is_empty());
    // A missing directory is an empty library.
    assert!(LibraryIndex::build("L", &t.0.join("gone.pretty"), &NoCtx).unwrap().0.is_empty());
}

#[test]
fn search_10k_footprints_under_10_ms() {
    let t = TmpDir::new("perf");
    let dir = t.dir("Big.pretty");
    // Index a small real library, then grow the index to 10 000 entries: the search never
    // looks at files, so its cost does not depend on how the entries came to be.
    write(&dir, "Seed", "seed part", "seed", 2, "smd");
    let seed = LibraryIndex::build("Big", &dir, &NoCtx).unwrap().0;
    let mut json: serde_json::Value = serde_json::from_str(&seed.to_json()).unwrap();
    let entries: Vec<serde_json::Value> = (0..10_000)
        .map(|n| {
            serde_json::json!({
                "name": format!("QFN-{n:05}_{}x{}mm_P0.5mm", 3 + n % 9, 3 + n % 7),
                "description": format!("Quad flat no-lead package number {n}, thermal pad, IPC-7351 nominal"),
                "keywords": format!("QFN LFCSP {}", n % 13),
                "pads": 8 + n % 60,
                "attributes": ["smd"],
                "hash": "00",
                "mtime_ns": 1,
                "size": 1
            })
        })
        .collect();
    json["entries"] = serde_json::Value::Array(entries);
    let big = LibraryIndex::from_json("Big", &json.to_string()).unwrap();
    assert_eq!(big.len(), 10_000);
    let ixs = [big];

    let filters = SearchFilters { min_pads: Some(16), max_pads: Some(40), footprint_filters: vec!["QFN-*".into()], ..Default::default() };
    for (label, pattern) in [("wildcard", Pattern::wildcard("qfn*5mm no-lead 7")), ("miss", Pattern::wildcard("zzzz"))] {
        let mut best = Duration::MAX;
        let mut n = 0;
        for _ in 0..5 {
            let t0 = Instant::now();
            n = search(&ixs, &pattern, &filters).len();
            best = best.min(t0.elapsed());
        }
        assert!(best < Duration::from_millis(10), "{label} search took {best:?} for {n} hits");
        assert_eq!(n == 0, label == "miss", "{label}: {n}");
    }
}

// Infrastructure test, no requirement (T3.139: footprints held in memory index like files).
#[test]
fn index_from_texts_matches_index_of_files() {
    let t = TmpDir::new("texts");
    let dir = t.dir("L.pretty");
    let b = footprint("B", "Second", "two", 2, "smd");
    let a = footprint("A", "First", "one", 1, "");
    std::fs::write(dir.join("B.kicad_mod"), &b).unwrap();
    std::fs::write(dir.join("A.kicad_mod"), &a).unwrap();
    let built = LibraryIndex::build("L", &dir, &NoCtx).unwrap().0;
    let held = LibraryIndex::from_texts("L", &[("B", &b), ("A", &a)]);
    let what = |ix: &LibraryIndex| {
        ix.entries()
            .iter()
            .map(|e| (e.name.clone(), e.description.clone(), e.keywords.clone(), e.pad_count, e.attributes.clone(), e.hash.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(what(&held), what(&built));
}
