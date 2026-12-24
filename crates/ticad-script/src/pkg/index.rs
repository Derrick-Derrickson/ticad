//! The repository index: the JSON list of the packages a repository offers.

use super::manifest::{check_text, is_safe_path, parse_version};
use super::{Header, Kind, PackageError, PackageId, VersionRange, FORMAT};
use semver::Version;
use serde::Deserialize;
use std::collections::HashSet;

/// A validated repository index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub packages: Vec<Package>,
}

/// One package and the versions of it that the repository holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub id: PackageId,
    pub name: String,
    pub kind: Kind,
    /// Empty when the index gives none. It may hold line breaks and no other control character.
    pub description: String,
    pub versions: Vec<Release>,
}

/// One downloadable version of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub ticad: VersionRange,
    /// The archive address: absolute `http(s)`, or a path relative to the repository.
    pub url: String,
    /// The SHA-256 digest of the archive, as 64 lower-case hexadecimal digits.
    pub sha256: String,
}

// Unknown keys are ignored, so that a later ticad can add to format 1.
#[derive(Deserialize)]
struct RawIndex {
    packages: Vec<RawPackage>,
}

#[derive(Deserialize)]
struct RawPackage {
    id: String,
    name: String,
    kind: Kind,
    #[serde(default)]
    description: String,
    versions: Vec<RawRelease>,
}

#[derive(Deserialize)]
struct RawRelease {
    version: String,
    ticad: String,
    url: String,
    sha256: String,
}

impl Index {
    /// Parses an index. One bad entry refuses the whole index, naming the package.
    pub fn parse(json: &str) -> Result<Index, PackageError> {
        let unreadable = |e: serde_json::Error| PackageError::new(format!("index: {e}"));
        let header: Header = serde_json::from_str(json).map_err(unreadable)?;
        if header.format != FORMAT {
            return Err(PackageError::new(format!("index format {}: this ticad reads format {FORMAT}", header.format)));
        }
        let raw: RawIndex = serde_json::from_str(json).map_err(unreadable)?;
        let mut ids = HashSet::new();
        let mut packages = Vec::with_capacity(raw.packages.len());
        for p in raw.packages {
            let id = PackageId::parse(&p.id)?;
            if !ids.insert(id.clone()) {
                return Err(PackageError::new(format!("index: package {id} is listed twice")));
            }
            let package = package(id.clone(), p).map_err(|e| PackageError::new(format!("package {id}: {e}")))?;
            packages.push(package);
        }
        Ok(Index { packages })
    }

    pub fn package(&self, id: &PackageId) -> Option<&Package> {
        self.packages.iter().find(|p| p.id == *id)
    }
}

impl Package {
    /// The highest release (not a pre-release) that works with ticad `version`.
    pub fn latest_for(&self, version: &Version) -> Option<&Release> {
        self.versions
            .iter()
            .filter(|r| r.version.pre.is_empty() && r.ticad.matches(version))
            .max_by(|a, b| a.version.cmp_precedence(&b.version))
    }
}

fn package(id: PackageId, raw: RawPackage) -> Result<Package, PackageError> {
    check_text("name", &raw.name)?;
    // The description reaches terminals and the UI, so only line breaks of the control characters.
    if raw.description.chars().any(|c| c.is_control() && c != '\n') {
        return Err(PackageError::new("description: no control characters other than line breaks"));
    }
    if raw.versions.is_empty() {
        return Err(PackageError::new("no version"));
    }
    let mut versions: Vec<Release> = Vec::with_capacity(raw.versions.len());
    for r in raw.versions {
        let version = parse_version(&r.version)?;
        // Versions that differ only in build metadata have no order, so they count as the same.
        if versions.iter().any(|v| v.version.cmp_precedence(&version).is_eq()) {
            return Err(PackageError::new(format!("version {version} is listed twice")));
        }
        if !is_archive_address(&r.url) {
            return Err(PackageError::new(format!("url {:?}: use an http(s) address or a relative path", r.url)));
        }
        if r.sha256.len() != 64 || !r.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PackageError::new(format!("sha256 {:?}: expected 64 hexadecimal digits", r.sha256)));
        }
        versions.push(Release {
            version,
            ticad: VersionRange::parse(&r.ticad)?,
            url: r.url,
            sha256: r.sha256.to_ascii_lowercase(),
        });
    }
    Ok(Package { id, name: raw.name, kind: raw.kind, description: raw.description, versions })
}

/// No other scheme is accepted, so an index cannot point ticad at a file elsewhere on the machine.
fn is_archive_address(url: &str) -> bool {
    match url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) {
        Some(rest) => !rest.is_empty() && !rest.starts_with('/') && !url.contains(|c: char| c.is_whitespace() || c.is_control()),
        None => is_safe_path(url),
    }
}
