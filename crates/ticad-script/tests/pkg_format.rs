//! The package manifest and repository index formats (ARCH_API_005).

use semver::Version;
use ticad_script::pkg::{Index, Kind, Manifest, PackageId, VersionRange};

const MANIFEST: &str = r#"
format = 1
id = "example.via-tools"
name = "Via tools"
version = "1.2.0"
kind = "plugin"
ticad = ">=0.3, <0.5"
licence = "GPL-3.0-or-later"
files = ["plugin.py", "icons/via.svg"]
"#;

const DIGEST: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

fn release(version: &str, ticad: &str) -> String {
    format!(r#"{{"version":"{version}","ticad":"{ticad}","url":"archives/{version}.zip","sha256":"{DIGEST}"}}"#)
}

fn package(id: &str, releases: &[String]) -> String {
    format!(r#"{{"id":"{id}","name":"N","kind":"library","versions":[{}]}}"#, releases.join(","))
}

fn index(packages: &[String]) -> String {
    format!(r#"{{"format":1,"packages":[{}]}}"#, packages.join(","))
}

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// `MANIFEST` with the line of `key` replaced by `line` (removed when empty).
fn with(key: &str, line: &str) -> String {
    let prefix = format!("{key} =");
    MANIFEST.lines().map(|l| if l.starts_with(&prefix) { line } else { l }).collect::<Vec<_>>().join("\n")
}

// req: REQ_UI_233
#[test]
fn req_ui_233_manifest_and_index_parse_and_validate() {
    let m = Manifest::parse(MANIFEST).unwrap();
    assert_eq!(m.id.as_str(), "example.via-tools");
    assert_eq!((m.name.as_str(), &m.version, m.kind), ("Via tools", &v("1.2.0"), Kind::Plugin));
    assert_eq!(m.licence, "GPL-3.0-or-later");
    assert_eq!(m.files, ["plugin.py", "icons/via.svg"]);
    assert!(m.ticad.matches(&v("0.3.0")));

    for (name, kind) in [
        ("plugin", Kind::Plugin),
        ("library", Kind::Library),
        ("template", Kind::Template),
        ("colour-theme", Kind::ColourTheme),
        ("shortcut-preset", Kind::ShortcutPreset),
    ] {
        assert_eq!(Manifest::parse(&with("kind", &format!("kind = \"{name}\""))).unwrap().kind, kind);
    }

    for key in ["format", "id", "name", "version", "kind", "ticad", "licence", "files"] {
        let e = Manifest::parse(&with(key, "")).expect_err(key).to_string();
        assert!(e.contains(key), "{key}: {e}");
    }
    for (key, line) in [
        ("format", "format = 2"),
        ("id", "id = \"Example.Via\""),
        ("id", "id = \"..\""),
        ("id", "id = \"a/b\""),
        ("id", "id = \"nul\""),
        ("name", "name = \" \""),
        ("version", "version = \"1.2\""),
        ("kind", "kind = \"widget\""),
        ("ticad", "ticad = \"new\""),
        ("licence", "licence = \"\""),
        ("files", "files = []"),
        ("files", "files = [\"a\"]\nextra = 1"),
    ] {
        assert!(Manifest::parse(&with(key, line)).is_err(), "accepted {line}");
    }
    // A later format is reported as such, even where it has keys or kinds unknown here.
    let later = with("kind", "kind = \"widget\"\nextra = 1").replace("format = 1", "format = 2");
    let e = Manifest::parse(&later).unwrap_err().to_string();
    assert!(e.contains("format 2"), "{e}");
    let later = r#"{"format":2,"packages":[{"id":"a","kind":"widget"}]}"#;
    let e = Index::parse(later).unwrap_err().to_string();
    assert!(e.contains("format 2"), "{e}");

    let text = index(&[package("example.parts", &[release("1.0.0", ">=0.3"), release("1.1.0", ">=0.4")])]);
    let i = Index::parse(&text).unwrap();
    let p = i.package(&PackageId::parse("example.parts").unwrap()).unwrap();
    assert_eq!(p.kind, Kind::Library);
    assert_eq!(p.versions.len(), 2);
    assert_eq!(p.versions[1].url, "archives/1.1.0.zip");
    assert_eq!(p.versions[1].sha256, DIGEST);
    // Keys a later ticad adds are ignored; an upper-case digest is the same digest.
    let extended = text.replace("\"format\":1", "\"format\":1,\"later\":true").replace(DIGEST, &DIGEST.to_uppercase());
    assert_eq!(Index::parse(&extended).unwrap(), i);
    // Absolute web addresses are allowed; an empty index is a repository with nothing in it.
    assert!(Index::parse(&text.replace("archives/1.0.0.zip", "https://packages.example.org/a.zip?v=1")).is_ok());
    assert!(Index::parse(&index(&[])).unwrap().packages.is_empty());

    let described = |d: &str| text.replace("\"name\":", &format!("\"description\":\"{d}\",\"name\":"));
    assert_eq!(Index::parse(&described(r"one\ntwo")).unwrap().packages[0].description, "one\ntwo");
    assert!(Index::parse(&described(r"\u001b[2J")).is_err());

    let one = release("1.0.0", "*");
    for bad in [
        "[]".to_owned(),
        index(&[]).replace("\"format\":1", "\"format\":2"),
        text.replace(DIGEST, "abc"),
        text.replace(DIGEST, &"g".repeat(64)),
        text.replace("archives/1.0.0.zip", "../1.0.0.zip"),
        text.replace("archives/1.0.0.zip", "/etc/passwd"),
        text.replace("archives/1.0.0.zip", "file:///etc/passwd"),
        text.replace("archives/1.0.0.zip", "https://"),
        index(&[package("a", &[])]),
        index(&[package("a", &[one.clone(), one.clone()])]),
        index(&[package("a", &[one.clone(), release("1.0.0+2", "*")])]),
        index(&[package("a", std::slice::from_ref(&one)), package("a", std::slice::from_ref(&one))]),
        // Identifiers that differ only in case cannot both exist.
        index(&[package("a", std::slice::from_ref(&one)), package("A", std::slice::from_ref(&one))]),
    ] {
        assert!(Index::parse(&bad).is_err(), "accepted {bad}");
    }
}

// req: REQ_UI_233
#[test]
fn pkg_rejects_path_traversal_in_file_list() {
    // TOML literal strings, so that backslashes reach the path check unchanged.
    let manifest = |files: &[&str]| {
        let list: Vec<String> = files.iter().map(|f| format!("'''{f}'''")).collect();
        Manifest::parse(&with("files", &format!("files = [{}]", list.join(","))))
    };
    for bad in [
        "", "..", "../x", "a/../../x", "a/..", "./x", "a/./b", "/etc/passwd", "a//b", "a/", r"..\x", r"a\b",
        r"\\host\share", "C:/x", "c:x", "file:stream", "a./b", ".. /x", "x ", "CON", "lib/nul.txt", "com1",
        "a\tb", "a?b", "caf\u{e9}", "package.toml", "Package.TOML", "package.toml/x", "Package.Toml/a/b",
    ] {
        assert!(manifest(&[bad]).is_err(), "accepted {bad:?}");
    }
    // Two names for one file on a case-insensitive file system, and a file that is also a directory.
    for bad in [["a", "a"], ["Lib/a", "lib/A"], ["a", "a/b"], ["a/b", "A"], ["Lib/a", "lib/b"]] {
        assert!(manifest(&bad).is_err(), "accepted {bad:?}");
    }
    let m = manifest(&["a..b", ".hidden", "Device.pretty/R 0402.kicad_mod", "Device.pretty/C.kicad_mod"]).unwrap();

    // The archive holds the manifest, the listed files and their directories, nothing else.
    let good = ["package.toml", "a..b", ".hidden", "Device.pretty/", "Device.pretty/R 0402.kicad_mod", "Device.pretty/C.kicad_mod"];
    m.check_entries(good).unwrap();
    for extra in ["../evil", "/evil", "other", "A..B", "a..b", "Other.pretty/", "../", "a..b/"] {
        let mut entries = good.to_vec();
        entries.push(extra);
        assert!(m.check_entries(entries).is_err(), "accepted {extra:?}");
    }
    assert!(m.check_entries(good.into_iter().filter(|e| *e != ".hidden")).is_err(), "a listed file is missing");
    assert!(m.check_entries(good.into_iter().filter(|e| *e != "package.toml")).is_err(), "no manifest");
}

// req: REQ_UI_233
#[test]
fn pkg_version_range_matching() {
    for (range, version, expected) in [
        (">=0.3, <0.5", "0.3.0", true),
        (">=0.3, <0.5", "0.4.9", true),
        (">=0.3, <0.5", "0.5.0", false),
        (">=0.3, <0.5", "0.2.9", false),
        (">=1.0", "0.9.0", false),
        ("*", "7.0.0", true),
        ("=0.3.0", "0.3.1", false),
        // A bare version means "compatible with".
        ("0.3", "0.3.7", true),
        ("0.3", "0.4.0", false),
        ("1.2", "1.9.0", true),
        ("1.2", "2.0.0", false),
        // A pre-release build of ticad counts as the release it leads to.
        (">=0.4", "0.4.0-rc.1", true),
        ("<0.4", "0.4.0-rc.1", false),
    ] {
        assert_eq!(VersionRange::parse(range).unwrap().matches(&v(version)), expected, "{range} {version}");
    }
    for bad in ["", "  ", "latest", ">=", "0.3 - 0.5"] {
        assert!(VersionRange::parse(bad).is_err(), "accepted {bad:?}");
    }

    let text = index(&[package(
        "a",
        &[release("1.10.0", ">=0.4"), release("1.2.0", ">=0.3"), release("2.0.0-beta.1", "*"), release("1.9.0", ">=0.3, <0.4")],
    )]);
    let i = Index::parse(&text).unwrap();
    let latest = |ticad: &str| i.packages[0].latest_for(&v(ticad)).map(|r| r.version.to_string());
    assert_eq!(latest("0.3.0").as_deref(), Some("1.9.0"));
    assert_eq!(latest("0.4.0").as_deref(), Some("1.10.0"), "versions compare as numbers");
    assert_eq!(latest("0.2.0"), None, "a pre-release package version is never offered as the latest");
}

/// The examples on the reference page are accepted by the parsers.
#[test]
fn documented_examples_parse() {
    let page = include_str!("../../../docs/user/reference/schemas/package.md");
    let block = |lang: &str| {
        let start = page.find(&format!("```{lang}\n")).expect(lang) + lang.len() + 4;
        &page[start..start + page[start..].find("```").expect("closed block")]
    };
    Manifest::parse(block("toml")).unwrap();
    Index::parse(block("json")).unwrap();
}
