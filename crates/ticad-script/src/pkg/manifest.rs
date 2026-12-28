//! `package.toml`: the description of one package, and the rules that keep its files inside the
//! install directory.

use super::{Header, PackageError, FORMAT};
use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt;

/// The name of the manifest at the root of a package archive.
const MANIFEST_NAME: &str = "package.toml";

/// A package identifier: the stable name of a package, and safe as a directory name. It holds
/// lower-case letters only, so two identifiers can never differ by case alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageId(String);

impl PackageId {
    pub fn parse(text: &str) -> Result<PackageId, PackageError> {
        let alphanumeric = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        let ok = text.len() <= 64
            && text.starts_with(alphanumeric)
            && text.ends_with(alphanumeric)
            && text.chars().all(|c| alphanumeric(c) || matches!(c, '.' | '-' | '_'))
            && !text.contains("..")
            && !is_device_name(text);
        if !ok {
            return Err(PackageError::new(format!(
                "id {text:?}: use at most 64 of a-z, 0-9, '.', '-' and '_', starting and ending with a letter \
                 or digit, without \"..\" and not a reserved device name"
            )));
        }
        Ok(PackageId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a package holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Plugin,
    Library,
    Template,
    ColourTheme,
    ShortcutPreset,
}

/// The ticad versions a package works with, as comma-separated comparisons (`>=0.3, <0.5`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRange(VersionReq);

impl VersionRange {
    pub fn parse(text: &str) -> Result<VersionRange, PackageError> {
        VersionReq::parse(text).map(VersionRange).map_err(|e| PackageError::new(format!("ticad {text:?}: {e}")))
    }

    /// Whether ticad `version` is in the range. A pre-release or build suffix of `version` is
    /// ignored, so that a release candidate takes the packages of its release.
    pub fn matches(&self, version: &Version) -> bool {
        self.0.matches(&Version::new(version.major, version.minor, version.patch))
    }
}

impl fmt::Display for VersionRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A validated `package.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub id: PackageId,
    pub name: String,
    pub version: Version,
    pub kind: Kind,
    pub ticad: VersionRange,
    pub licence: String,
    /// The files of the package, relative to the install directory, `/`-separated. Every one has
    /// passed the path rules, so joining it to a directory stays inside that directory.
    pub files: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    // Checked through `Header`; named here because unknown keys are refused.
    #[serde(rename = "format")]
    _format: u32,
    id: String,
    name: String,
    version: String,
    kind: Kind,
    ticad: String,
    licence: String,
    files: Vec<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, PackageError> {
        let unreadable = |e: toml::de::Error| PackageError::new(format!("{MANIFEST_NAME}: {e}"));
        let header: Header = toml::from_str(text).map_err(unreadable)?;
        if header.format != FORMAT {
            return Err(PackageError::new(format!("format {}: this ticad reads format {FORMAT}", header.format)));
        }
        let raw: RawManifest = toml::from_str(text).map_err(unreadable)?;
        check_text("name", &raw.name)?;
        check_text("licence", &raw.licence)?;
        check_files(&raw.files)?;
        Ok(Manifest {
            id: PackageId::parse(&raw.id)?,
            name: raw.name,
            version: parse_version(&raw.version)?,
            kind: raw.kind,
            ticad: VersionRange::parse(&raw.ticad)?,
            licence: raw.licence,
            files: raw.files,
        })
    }

    /// Checks the entry names of an archive against this manifest before anything is written: the
    /// manifest and every listed file exactly once, and otherwise only their directories (names
    /// ending in `/`). The installer must also refuse entries that are links or special files,
    /// which a name does not show.
    pub fn check_entries<'a>(&self, entries: impl IntoIterator<Item = &'a str>) -> Result<(), PackageError> {
        let mut missing: HashSet<&str> = self.files.iter().map(String::as_str).chain([MANIFEST_NAME]).collect();
        let directories: HashSet<&str> = self.files.iter().flat_map(|f| directories(f)).collect();
        for entry in entries {
            let expected = match entry.strip_suffix('/') {
                Some(directory) => directories.contains(directory),
                None => missing.remove(entry),
            };
            if !expected {
                return Err(PackageError::new(format!("archive entry {entry:?} is not listed, or appears twice")));
            }
        }
        match missing.iter().min() {
            Some(file) => Err(PackageError::new(format!("{file:?} is not in the archive"))),
            None => Ok(()),
        }
    }
}

pub(super) fn parse_version(text: &str) -> Result<Version, PackageError> {
    Version::parse(text).map_err(|e| PackageError::new(format!("version {text:?}: {e}")))
}

/// A one-line, non-blank text field.
pub(super) fn check_text(field: &str, text: &str) -> Result<(), PackageError> {
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(PackageError::new(format!("{field} {text:?}: must be one line of text")));
    }
    Ok(())
}

/// Whether `path` is a relative path that means the same file, below its starting directory, on
/// every system: printable ASCII, `/`-separated, with no empty, `.` or `..` part, no drive or
/// stream colon, no backslash and no name that Windows rewrites or reserves.
pub(super) fn is_safe_path(path: &str) -> bool {
    path.len() <= 240
        && path.split('/').all(|part| {
            !part.is_empty()
                && part.chars().all(|c| (c == ' ' || c.is_ascii_graphic()) && !r#"\:*?"<>|"#.contains(c))
                // Windows drops trailing dots and spaces; this also refuses `.` and `..`.
                && !part.ends_with(['.', ' '])
                && !is_device_name(part)
        })
}

/// Windows device names, which are reserved with any extension.
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    match stem.as_str() {
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$" => true,
        s => s.len() == 4 && (s.starts_with("com") || s.starts_with("lpt")) && s.ends_with(|c: char| c.is_ascii_digit()),
    }
}

/// The directories above a relative path, outermost first.
fn directories(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(i, _)| &path[..i])
}

fn check_files(files: &[String]) -> Result<(), PackageError> {
    if files.is_empty() {
        return Err(PackageError::new("files: the package lists no file"));
    }
    // Lower-cased name to (spelling, is a directory): one spelling and one use for each name, as a
    // case-insensitive file system has.
    // The manifest's own name is taken from the start, so that no folder can have it.
    let mut seen: HashMap<String, (&str, bool)> = HashMap::from([(MANIFEST_NAME.to_owned(), (MANIFEST_NAME, false))]);
    for file in files {
        if !is_safe_path(file) {
            return Err(PackageError::new(format!("files: {file:?} is not a plain relative path")));
        }
        if file.eq_ignore_ascii_case(MANIFEST_NAME) {
            return Err(PackageError::new(format!("files: {file:?} is the manifest and is not listed")));
        }
        for (name, is_directory) in directories(file).map(|d| (d, true)).chain([(file.as_str(), false)]) {
            if let Some(earlier) = seen.insert(name.to_ascii_lowercase(), (name, is_directory))
                && (!is_directory || earlier != (name, true))
            {
                return Err(PackageError::new(format!("files: {name:?} clashes with {:?}", earlier.0)));
            }
        }
    }
    Ok(())
}
