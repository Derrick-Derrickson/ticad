//! Records the commit and the build date for the version block (`help.version_info`, T5.009).
//! `SOURCE_DATE_EPOCH` sets the date for reproducible builds, and `TICAD_BUILD_COMMIT` names the
//! commit when the source is not a git checkout.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR")?;
    let out = Command::new("git").current_dir(dir).args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// `YYYY-MM-DD` (UTC) of a Unix time (Howard Hinnant's civil-from-days).
fn date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rerun-if-env-changed=TICAD_BUILD_COMMIT");

    // Only a checkout that tracks this crate: an unpacked source tree inside some other
    // repository must not report that repository's commit.
    let tracked = git(&["ls-files", "--error-unmatch", "Cargo.toml"]).is_some();
    let commit = std::env::var("TICAD_BUILD_COMMIT")
        .ok()
        .or_else(|| tracked.then(|| git(&["rev-parse", "--short=12", "HEAD"])).flatten())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=TICAD_COMMIT={commit}");

    // Rebuild when HEAD moves: `logs/HEAD` grows on every commit, also when the branch ref was
    // only in `packed-refs` at the last build. A path that does not exist would make cargo rebuild every time.
    if tracked {
        let branch = git(&["symbolic-ref", "-q", "HEAD"]);
        for name in [Some("HEAD".to_string()), Some("logs/HEAD".to_string()), Some("packed-refs".to_string()), branch].into_iter().flatten() {
            if let Some(path) = git(&["rev-parse", "--git-path", &name]) {
                let full = std::path::Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default()).join(&path);
                if full.exists() {
                    println!("cargo:rerun-if-changed={}", full.display());
                }
            }
        }
    }

    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    println!("cargo:rustc-env=TICAD_BUILD_DATE={}", date(secs));
}
