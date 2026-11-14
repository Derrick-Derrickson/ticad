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
    std::fs::remove_dir_all(&dir).ok();
    assert!(!bad.status.success(), "fixture with cfg(target_os) must fail the lint");
}

#[test]
fn platform_allowed_cores_respects_affinity() {
    assert_eq!(ticad_platform::parse_cpu_max("max 100000"), None);
    assert_eq!(ticad_platform::parse_cpu_max("150000 100000"), Some(2));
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
    assert!(ticad_platform::lower_thread_priority() || cfg!(not(target_os = "linux")));
    for d in ticad_platform::system_font_dirs() {
        assert!(d.is_dir());
    }
}
