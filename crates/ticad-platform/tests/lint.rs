use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn lint(arg: &Path) -> std::process::Output {
    Command::new("python3").arg(root().join("scripts/platform_lint.py")).arg(arg).output().expect("python3")
}

// req: REQ_UI_258
#[test]
fn req_ui_258_os_code_only_in_platform_layer() {
    let ok = lint(&root());
    assert!(ok.status.success(), "workspace uses OS code outside the platform layer:\n{}", String::from_utf8_lossy(&ok.stdout));
    let dir = std::env::temp_dir().join(format!("ticad_lint_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("crates/other/src")).unwrap();
    std::fs::write(dir.join("crates/other/src/lib.rs"), "#[cfg(target_os = \"linux\")]\nfn f() {}\n").unwrap();
    let bad = lint(&dir);
    assert!(!bad.status.success(), "fixture with cfg(target_os) must fail the lint");
    let forms = [
        "#[cfg(windows)]\nfn f() {}\n",
        "#[cfg_attr(target_os = \"linux\", derive(Debug))]\nstruct S;\n",
        "use std::{os::unix::fs::MetadataExt};\n",
        "use libc::c_int;\n",
        "extern crate libc;\n",
        "use os::fd::AsRawFd;\n",
    ];
    for src in forms {
        std::fs::write(dir.join("crates/other/src/lib.rs"), src).unwrap();
        assert!(!lint(&dir).status.success(), "fixture {src:?} must fail the lint");
    }
    // Directories named like exempt ones inside another crate's src are still scanned.
    std::fs::create_dir_all(dir.join("crates/other/src/target")).unwrap();
    std::fs::remove_file(dir.join("crates/other/src/lib.rs")).unwrap();
    std::fs::write(dir.join("crates/other/src/target/m.rs"), "use libc::c_int;\n").unwrap();
    assert!(!lint(&dir).status.success(), "nested dir named target must be scanned");
    // Cargo manifests are checked too.
    std::fs::remove_dir_all(dir.join("crates/other/src")).unwrap();
    std::fs::write(dir.join("crates/other/Cargo.toml"), "[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n").unwrap();
    assert!(!lint(&dir).status.success(), "target-specific dependency must fail the lint");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn platform_lint_passes() {
    let out = lint(&root());
    assert!(out.status.success(), "platform lint:\n{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn platform_lint_finds_fixture_violation() {
    let dir = std::env::temp_dir().join(format!("ticad_lint_paths_{}", std::process::id()));
    let src = dir.join("crates/other/src");
    std::fs::create_dir_all(&src).unwrap();
    let lint_of = |code: &str| {
        std::fs::write(src.join("lib.rs"), code).unwrap();
        lint(&dir)
    };
    for code in [
        "const D: &str = \"/usr/share/kicad\";\n",
        "fn f() { std::fs::read_dir(\"/proc\").ok(); }\n",
        "fn f(p: u32) -> String { format!(\"/proc/{p}/stat\") }\n",
        "const D: &str = \"C:\\\\Program Files\";\n",
        "fn f(h: &std::path::Path) { h.join(\".config\"); }\n",
        "fn f() { std::env::var_os(\"XDG_CACHE_HOME\"); }\n",
        "fn f() { std::env::var(\"HOME\").ok(); }\n",
        "fn f(d: &std::path::Path) -> String { format!(\"{}/x\", d.display()) }\n",
        "fn f(d: &std::path::Path) { d.to_string_lossy().split('/').count(); }\n",
        "#[cfg(test)]\nmod tests {\n}\nconst D: &str = \"/tmp/x\";\n",
        // Code after a test-only item that does not end in a brace is still scanned.
        "#[cfg(test)]\nconst A: &[u8] = &[\n    1,\n];\nconst D: &str = \"/tmp/x\";\n",
        "#[cfg(test)]\nstatic A: u8 =\n    1;\nconst D: &str = \"/tmp/x\";\n",
        "struct S {\n    #[cfg(test)]\n    a: u8,\n}\nconst D: &str = \"/tmp/x\";\n",
        "const D: &str = r\"C:\\Tools\";\n",
        "const D: &str = \"C:/Tools\";\n",
        "fn f() -> bool { std::env::consts::OS == \"linux\" }\n",
    ] {
        let out = lint_of(code);
        assert_eq!(out.status.code(), Some(1), "fixture {code:?} must fail the lint");
        assert!(String::from_utf8_lossy(&out.stdout).contains("lib.rs:"), "finding names file and line");
    }
    for code in [
        // Test code may use made-up paths as data.
        "#[cfg(test)]\nmod tests {\n    const D: &str = \"/tmp/x\";\n}\n",
        // Separators that are not file system paths, and paths that handle both separators.
        "fn f(v: &str) { v.split_once('/'); }\n",
        "fn f(d: &std::path::Path) -> bool { d.to_string_lossy().contains(['/', '\\\\']) }\n",
        "const URL: &str = \"https://example.org/usr/share\";\n",
    ] {
        let out = lint_of(code);
        assert!(out.status.success(), "fixture {code:?} must pass: {}", String::from_utf8_lossy(&out.stdout));
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The targets the headless crates must keep compiling for.
const OTHER_TARGETS: [&str; 2] = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"];

/// Whether the compiler cargo will use has the standard library of `target`. Asked before cargo
/// runs, because cargo fetches and builds for a target before it finds the library missing.
fn std_installed(target: &str) -> bool {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out = Command::new(rustc).args(["--print", "target-libdir", "--target", target]).output().expect("rustc");
    let libdir = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    out.status.success()
        && std::fs::read_dir(libdir).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.starts_with("libcore-") && name.ends_with(".rlib")
            })
        })
}

/// Removes its directory when dropped, so a failed assertion leaves nothing behind.
struct RemoveDir(PathBuf);

impl Drop for RemoveDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

// `cargo check` of everything but the windowed crates. A check never links, so the C and C++
// code that some dependencies compile in their build scripts is replaced by a stand-in compiler
// that only creates the files it was asked for. CI's `portability` job runs the same check on
// Windows and macOS runners with their real compilers.
#[test]
fn headless_crates_check_for_other_targets() {
    let ci = std::fs::read_to_string(root().join(".github/workflows/ci.yml")).unwrap();
    assert!(ci.contains("cargo check --workspace --exclude ticad --exclude ticad-ui --target ${{ matrix.target }}"));
    for target in OTHER_TARGETS {
        assert!(ci.contains(&format!("target: {target}")), "CI does not check {target}");
    }
    let installed: Vec<&str> = OTHER_TARGETS
        .into_iter()
        .filter(|target| {
            let found = std_installed(target);
            if !found {
                eprintln!("skipped {target}: not installed (rustup target add {target})");
            }
            found
        })
        .collect();
    if installed.is_empty() {
        return;
    }
    if Command::new("sh").args(["-c", ":"]).status().map_or(true, |s| !s.success()) {
        eprintln!("skipped: the stand-in C compiler needs sh");
        return;
    }
    let dir = std::env::temp_dir().join(format!("ticad_cross_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _remove = RemoveDir(dir.clone());
    let stub = dir.join("cc.sh");
    std::fs::write(
        &stub,
        "next=\nfor a in \"$@\"; do\n  if [ \"$next\" ]; then : > \"$a\"; next=; continue; fi\n  case \"$a\" in\n    \
         -o|cq) next=1 ;;\n    -Fo*) : > \"${a#-Fo}\" ;;\n    -out:*) : > \"${a#-out:}\" ;;\n  esac\ndone\n",
    )
    .unwrap();
    let tool = format!("sh {}", stub.display());
    for target in installed {
        let mut cargo = Command::new("cargo");
        cargo
            .current_dir(root())
            // Offline: a test never downloads crates.
            .args(["check", "--offline", "--workspace", "--exclude", "ticad", "--exclude", "ticad-ui", "--target", target])
            // Its own target directory, so the stand-in's empty libraries are never linked.
            .env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("other-targets"));
        for var in ["CC", "CXX", "AR"] {
            cargo.env(format!("{var}_{}", target.replace('-', "_")), &tool);
        }
        let out = cargo.output().expect("cargo");
        let err = String::from_utf8_lossy(&out.stderr);
        // A dependency of this target only that was never fetched: cargo names `--offline`.
        if !out.status.success() && err.contains("--offline") {
            eprintln!("skipped {target}: a dependency is not downloaded (cargo fetch --target {target}):\n{err}");
            continue;
        }
        assert!(out.status.success(), "cargo check for {target} failed:\n{err}");
    }
}

#[test]
fn platform_allowed_cores_respects_affinity() {
    assert!(ticad_platform::allowed_cores() >= 1);
    #[cfg(target_os = "linux")]
    {
        // Affinity is per thread on Linux: pin a fresh thread to one core and observe it.
        let n = std::thread::spawn(|| unsafe {
            let mut cur: libc::cpu_set_t = std::mem::zeroed();
            libc::sched_getaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &mut cur);
            let first = (0..libc::CPU_SETSIZE as usize).find(|&i| libc::CPU_ISSET(i, &cur)).unwrap();
            let mut one: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_SET(first, &mut one);
            assert_eq!(libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &one), 0);
            ticad_platform::allowed_cores()
        })
        .join()
        .unwrap();
        assert_eq!(n, 1);
    }
}

#[test]
fn platform_dirs_and_priority() {
    #[cfg(target_os = "linux")]
    {
        // Run on a fresh thread so the nice change does not leak into other tests.
        std::thread::spawn(|| unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            let before = libc::getpriority(libc::PRIO_PROCESS, tid);
            ticad_platform::lower_thread_priority();
            let after = libc::getpriority(libc::PRIO_PROCESS, tid);
            assert!(after >= 10 && after >= before, "nice {before} -> {after}");
        })
        .join()
        .unwrap();
    }
    #[cfg(not(target_os = "linux"))]
    assert!(!ticad_platform::lower_thread_priority());
    for d in ticad_platform::system_font_dirs() {
        assert!(d.is_dir());
    }
}
