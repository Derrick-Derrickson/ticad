//! The install tree: `scripts/dist.sh` stages `packaging/layout.toml`, and a staged ticad finds its
//! data beside itself. Every tree and board is in a temporary directory.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ticad-dist-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Stage the tree into `dest` with the binary under test.
fn stage(dest: &Path) {
    let out = Command::new("bash")
        .arg(repository().join("scripts/dist.sh"))
        .args(["--binary", env!("CARGO_BIN_EXE_ticad")])
        .arg(dest)
        .output()
        .expect("bash");
    assert!(out.status.success(), "dist.sh: {}", String::from_utf8_lossy(&out.stderr));
}

/// Every file below `dir`, as `/`-separated paths relative to it.
fn files(dir: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap();
                found.insert(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    found
}

#[test]
fn dist_tree_matches_layout() {
    let tmp = TempDir::new("layout");
    let tree = tmp.0.join("tree");
    stage(&tree);
    let layout: toml::Table = std::fs::read_to_string(repository().join("packaging/layout.toml")).unwrap().parse().unwrap();
    let entries = layout["entry"].as_array().unwrap();

    // The layout covers the whole tree the plan names.
    for part in [
        "bin/ticad",
        "share/ticad/templates",
        "share/ticad/samples",
        "share/ticad/presets",
        "share/doc/ticad/html",
        "share/applications",
        "share/icons",
        "share/metainfo",
        "share/mime",
        "share/licenses/ticad",
    ] {
        assert!(entries.iter().any(|e| Path::new(e["dest"].as_str().unwrap()).starts_with(part)), "no entry for {part}");
    }

    // What the sources hold is what the tree holds: nothing missing and nothing else.
    let mut expected = BTreeSet::new();
    for entry in entries {
        let dest = entry["dest"].as_str().unwrap();
        let source = entry["source"].as_str().unwrap();
        let is_dir = entry["kind"].as_str() == Some("dir");
        let holder = if is_dir { tree.join(dest) } else { tree.join(dest).parent().unwrap().to_path_buf() };
        assert!(holder.is_dir(), "{} was not created", holder.display());
        if source == "@binary" {
            expected.insert(format!("{dest}{}", std::env::consts::EXE_SUFFIX));
            continue;
        }
        let source = repository().join(source);
        if !source.exists() {
            assert!(entry.get("optional").and_then(|v| v.as_bool()).unwrap_or(false), "{} is missing", source.display());
        } else if is_dir {
            let suffix = entry.get("include").map_or("", |p| p.as_str().unwrap().strip_prefix('*').unwrap());
            expected.extend(files(&source).into_iter().filter(|f| f.ends_with(suffix)).map(|f| format!("{dest}/{f}")));
        } else {
            expected.insert(dest.to_string());
        }
    }
    assert_eq!(files(&tree), expected);
    assert!(expected.contains("share/ticad/presets/keymaps/ticad.keymap"));
    assert!(expected.contains("share/licenses/ticad/LICENSE"));

    // A file name with a dot in it is not taken for an executable suffix.
    let versioned = tmp.0.join("ticad-0.1.0");
    std::fs::write(&versioned, "stand-in").unwrap();
    let other = tmp.0.join("versioned");
    let out = Command::new("bash").arg(repository().join("scripts/dist.sh")).arg("--binary").arg(&versioned).arg(&other).output().unwrap();
    assert!(out.status.success(), "dist.sh: {}", String::from_utf8_lossy(&out.stderr));
    assert!(other.join("bin/ticad").is_file(), "the executable is not installed as bin/ticad");

    // A directory that already holds something is left alone.
    let out = Command::new("bash").arg(repository().join("scripts/dist.sh")).args(["--binary", env!("CARGO_BIN_EXE_ticad")]).arg(&tree).output().unwrap();
    assert!(!out.status.success(), "dist.sh wrote over a tree");
}

/// `ticad run BOARD keys.preset name=NAME` with the staged binary.
fn switch_preset(tmp: &Path, prefix: &Path, board: &Path, name: &str, data_dir: Option<&Path>) -> Output {
    run_staged(tmp, prefix, board, &["keys.preset", &format!("name={name}")], data_dir)
}

/// `ticad run BOARD COMMAND...` with the staged binary, with nothing that points at the source tree
/// and a fresh user profile.
fn run_staged(tmp: &Path, prefix: &Path, board: &Path, command: &[&str], data_dir: Option<&Path>) -> Output {
    let mut c = Command::new(prefix.join("bin").join(format!("ticad{}", std::env::consts::EXE_SUFFIX)));
    c.arg("run").arg(board).args(command).current_dir(tmp);
    c.env_remove("CARGO_MANIFEST_DIR").env_remove("TICAD_DATA_DIR");
    for var in ["HOME", "USERPROFILE", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "APPDATA", "LOCALAPPDATA"] {
        c.env(var, tmp.join("profile"));
    }
    if let Some(dir) = data_dir {
        c.env("TICAD_DATA_DIR", dir);
    }
    c.output().expect("run the staged ticad")
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn ticad_finds_data_relative_to_binary() {
    let tmp = TempDir::new("relative");
    let staged = tmp.0.join("staged");
    stage(&staged);
    // Moved after staging, as a tarball is when it is unpacked somewhere else.
    let prefix = tmp.0.join("opt/ticad");
    std::fs::create_dir_all(prefix.parent().unwrap()).unwrap();
    std::fs::rename(&staged, &prefix).unwrap();
    let board = tmp.0.join("board.kicad_pcb");
    let new = Command::new(env!("CARGO_BIN_EXE_ticad")).arg("new").arg(&board).output().unwrap();
    assert!(new.status.success(), "{}", text(&new));

    // A preset that exists only in this tree.
    let preset = "preset dist-probe\nbind canvas \"F9\" board.save\n";
    std::fs::write(prefix.join("share/ticad/presets/keymaps/dist-probe.keymap"), preset).unwrap();
    let out = switch_preset(&tmp.0, &prefix, &board, "dist-probe", None);
    assert!(out.status.success(), "preset beside the binary: {}", text(&out));

    // The override replaces the data beside the binary.
    let other = tmp.0.join("other-data");
    std::fs::create_dir_all(other.join("presets/keymaps")).unwrap();
    std::fs::write(other.join("presets/keymaps/elsewhere.keymap"), preset.replace("dist-probe", "elsewhere")).unwrap();
    let out = switch_preset(&tmp.0, &prefix, &board, "elsewhere", Some(&other));
    assert!(out.status.success(), "preset from TICAD_DATA_DIR: {}", text(&out));
    let out = switch_preset(&tmp.0, &prefix, &board, "dist-probe", Some(&other));
    assert!(!out.status.success() && text(&out).contains("dist-probe"), "TICAD_DATA_DIR was not used instead: {}", text(&out));

    // The samples are found the same way: one that exists only in this tree is listed.
    let probe = prefix.join("share/ticad/samples/dist-probe");
    std::fs::create_dir_all(&probe).unwrap();
    std::fs::write(probe.join("sample.toml"), "description = \"only in the staged tree\"\n").unwrap();
    let out = run_staged(&tmp.0, &prefix, &board, &["samples.list"], None);
    assert!(out.status.success() && text(&out).contains("dist-probe"), "samples beside the binary: {}", text(&out));

    // No path into the source tree's data is compiled into the binary.
    let binary = std::fs::read(env!("CARGO_BIN_EXE_ticad")).unwrap();
    for part in ["crates/ticad-edit", "crates/ticad-project"] {
        let baked = repository().join(part);
        let needle = baked.to_str().unwrap().as_bytes();
        assert!(!binary.windows(needle.len()).any(|w| w == needle), "{} is in the binary", baked.display());
    }
}
