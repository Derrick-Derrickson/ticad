//! `scripts/net_lint.py` (T5.001): run on fixture trees and on the workspace.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A temporary tree removed on drop.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let root = std::env::temp_dir().join(format!("ticad-netlint-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Tree(root)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lint(root: &Path) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/net_lint.py");
    let out = Command::new("python3").arg(script).arg(root).output().expect("run python3");
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn net_lint_finds_stray_client() {
    let stray = Tree::new(
        "stray",
        &[
            ("crates/stray/Cargo.toml", "[package]\nname = \"stray\"\n[dependencies]\nureq = \"3\"\n"),
            ("crates/stray/src/lib.rs", "pub fn f() {\n    let _ = ureq::get(\"https://x\").call();\n}\n"),
            ("crates/renamed/Cargo.toml", "[dev-dependencies]\nweb = { package = \"reqwest\", version = \"1\" }\n"),
            ("crates/raw/src/lib.rs", "fn f() { std::net::TcpStream::connect(\"example.com:80\").ok(); }\n"),
            ("apps/shell/src/main.rs", "fn main() { std::process::Command::new(\"curl\"); }\n"),
        ],
    );
    let (ok, out) = lint(&stray.0);
    assert!(!ok, "{out}");
    for found in [
        "crates/stray/Cargo.toml",
        "crates/stray/src/lib.rs:2",
        "crates/renamed/Cargo.toml",
        "crates/raw/src/lib.rs:1",
        "apps/shell/src/main.rs:1",
    ] {
        assert!(out.contains(found), "{found} not reported:\n{out}");
    }

    // The gate, the listed exceptions and loopback connections pass; an exception covers only
    // what it names.
    let allowed = Tree::new(
        "allowed",
        &[
            ("crates/ticad-fetch/Cargo.toml", "[dependencies]\nureq = \"3\"\n"),
            ("crates/ticad-agent/Cargo.toml", "[dependencies]\nureq = \"3\"\n"),
            ("crates/ticad-agent/src/model.rs", "fn f() { ureq::get(\"u\"); }\n"),
            ("crates/ticad-collab/Cargo.toml", "[dependencies]\nquinn = \"0.11\"\n"),
            ("crates/ticad-dsl/src/serve.rs", "fn f() { TcpStream::connect(format!(\"127.0.0.1:{p}\")); }\n"),
            ("crates/a/src/lib.rs", "// ureq::get is not allowed here.\n"),
        ],
    );
    let (ok, out) = lint(&allowed.0);
    assert!(ok, "{out}");

    let elsewhere = Tree::new(
        "elsewhere",
        &[
            ("crates/ticad-agent/src/tools.rs", "fn f() { ureq::get(\"u\"); }\n"),
            ("crates/ticad-collab/Cargo.toml", "[dependencies]\nreqwest = \"1\"\n"),
        ],
    );
    let (ok, out) = lint(&elsewhere.0);
    assert!(!ok && out.contains("tools.rs") && out.contains("ticad-collab"), "{out}");

    let (ok, out) = lint(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    assert!(ok, "the workspace has a stray client:\n{out}");
}
