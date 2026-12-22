//! The release list of the ticad GitHub repository (REQ_UI_272, ARCH_UI_015): parsing the reply
//! of its releases interface and comparing versions. Nothing here fetches anything. The fields
//! read are listed in `docs/user/reference/schemas/release-list.md`.

use std::fmt;

pub use semver::Version;
use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// The largest reply read. A full page of 100 releases with long notes stays well below it.
pub const MAX_RELEASE_LIST_BYTES: usize = 16 * 1024 * 1024;

/// Why a reply could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseListError {
    /// Longer than [`MAX_RELEASE_LIST_BYTES`].
    TooLarge,
    /// Not a JSON array of releases; the text says where.
    Malformed(String),
}

impl fmt::Display for ReleaseListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the release list is larger than {MAX_RELEASE_LIST_BYTES} bytes"),
            Self::Malformed(why) => write!(f, "the release list is malformed: {why}"),
        }
    }
}

impl std::error::Error for ReleaseListError {}

/// One published or draft release whose tag is a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The tag as the repository has it, for example `v1.2.0`.
    pub tag: String,
    /// The version the tag names.
    pub version: Version,
    pub draft: bool,
    /// Marked as a pre-release, or tagged with a pre-release version.
    pub prerelease: bool,
    /// Publication date as sent (RFC 3339); a draft has none.
    pub published_at: Option<String>,
    /// The release's web page, always an `https` address.
    pub page: String,
}

/// One array element as sent. Every other field is skipped unread.
#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    html_url: String,
}

/// An element that has to be a JSON object: a derived struct alone would also take an array of
/// its fields in order.
struct Object(Entry);

impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = Object;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a release object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Object, A::Error> {
                Entry::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(ObjectVisitor)
    }
}

/// The releases of one reply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseList {
    releases: Vec<Release>,
}

impl ReleaseList {
    /// Reads a reply of the releases interface. An entry whose tag is not a semantic version, or
    /// whose page is not a plain `https` address, is left out; a reply of any other shape is an
    /// error.
    pub fn parse(reply: &[u8]) -> Result<Self, ReleaseListError> {
        if reply.len() > MAX_RELEASE_LIST_BYTES {
            return Err(ReleaseListError::TooLarge);
        }
        let entries: Vec<Object> =
            serde_json::from_slice(reply).map_err(|e| ReleaseListError::Malformed(e.to_string()))?;
        let releases = entries
            .into_iter()
            .map(|Object(entry)| entry)
            .filter(|e| is_web_page(&e.html_url))
            .filter_map(|e| {
                let version = parse_tag(&e.tag_name)?;
                Some(Release {
                    prerelease: e.prerelease || !version.pre.is_empty(),
                    tag: e.tag_name,
                    version,
                    draft: e.draft,
                    published_at: e.published_at,
                    page: e.html_url,
                })
            })
            .collect();
        Ok(Self { releases })
    }

    /// The full releases above `current`, highest version first. Drafts and pre-releases are
    /// left out.
    pub fn newer_than(&self, current: &Version) -> Vec<&Release> {
        self.select(current, false)
    }

    /// As [`Self::newer_than`], with pre-releases, for a user who asks for them.
    pub fn newer_than_with_prereleases(&self, current: &Version) -> Vec<&Release> {
        self.select(current, true)
    }

    fn select(&self, current: &Version, prereleases: bool) -> Vec<&Release> {
        let mut newer: Vec<&Release> = self
            .releases
            .iter()
            .filter(|r| !r.draft && (prereleases || !r.prerelease))
            .filter(|r| r.version.cmp_precedence(current).is_gt())
            .collect();
        newer.sort_by(|a, b| b.version.cmp_precedence(&a.version));
        newer
    }
}

/// The version a tag names, with or without a leading `v`.
pub fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(tag)).ok()
}

/// Whether an address from the reply is safe to hand to a browser.
fn is_web_page(address: &str) -> bool {
    address.starts_with("https://") && !address.chars().any(|c| c.is_whitespace() || c.is_control())
}
