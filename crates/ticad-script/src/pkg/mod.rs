//! The package format and repository index (ARCH_API_005), documented for users in
//! `docs/user/reference/schemas/package.md`. Parsing and validation only: nothing here reads a
//! file, fetches an address or unpacks an archive.

mod index;
mod manifest;

pub use index::{Index, Package, Release};
pub use manifest::{Kind, Manifest, PackageId, VersionRange};

use serde::Deserialize;
use std::fmt;

/// The format number of `package.toml` and of the index that this ticad reads.
pub const FORMAT: u32 = 1;

/// The format number alone. It is read first, because a later format may have keys and values that
/// would otherwise be reported as mistakes.
#[derive(Deserialize)]
struct Header {
    format: u32,
}

/// Why a manifest, an index or an archive listing was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageError(String);

impl PackageError {
    fn new(message: impl Into<String>) -> PackageError {
        PackageError(message.into())
    }
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PackageError {}
