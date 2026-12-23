//! The local request log the user can read: one line per request, tab separated: UTC time,
//! feature, host, body bytes.

use crate::Feature;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    pub feature: Feature,
    /// `host` or `host:port`; never a path, query or credential.
    pub host: String,
    /// Request body bytes plus reply body bytes received.
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct RequestLog {
    path: PathBuf,
}

impl RequestLog {
    pub fn new(path: impl Into<PathBuf>) -> RequestLog {
        RequestLog { path: path.into() }
    }

    /// `ticad/request-log.tsv` in the user's data directory, if the platform has one.
    pub fn default_path() -> Option<PathBuf> {
        ticad_platform::data_dir().map(|d| d.join("ticad").join("request-log.tsv"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn open(&self) -> io::Result<File> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        OpenOptions::new().create(true).append(true).open(&self.path)
    }

    pub(crate) fn append(&self, feature: Feature, host: &str, bytes: u64) -> io::Result<()> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // One write of a whole line, so concurrent requests do not interleave.
        let line = format!("{}\t{}\t{host}\t{bytes}\n", utc(now), feature.id());
        self.open()?.write_all(line.as_bytes())
    }

    /// All entries, oldest first. A missing log is empty; unreadable lines are skipped.
    pub fn entries(&self) -> io::Result<Vec<Entry>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(text.lines().filter_map(parse).collect())
    }
}

fn parse(line: &str) -> Option<Entry> {
    let mut f = line.split('\t');
    let time = f.next()?.to_owned();
    let feature = Feature::from_id(f.next()?)?;
    let host = f.next()?.to_owned();
    let bytes = f.next()?.parse().ok()?;
    Some(Entry { time, feature, host, bytes })
}

/// Seconds since the Unix epoch as UTC text (days-to-civil conversion of the Gregorian calendar).
fn utc(secs: u64) -> String {
    let (days, s) = (secs / 86_400, secs % 86_400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_formats_known_times() {
        assert_eq!(super::utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(super::utc(1_798_761_599), "2026-12-31T23:59:59Z");
    }
}
