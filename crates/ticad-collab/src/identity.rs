//! The installation's long-lived key pair and the self-signed certificate derived from it.
//!
//! The key is created on first use and stored in the user's configuration directory, readable by
//! its owner only. It is never written into a project, and no type here prints it.

use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ED25519};

/// Name in the certificate. Peers verify the key's fingerprint, not this name.
pub const CERTIFICATE_NAME: &str = "ticad";

/// Larger than any key file this module writes.
const MAX_KEY_FILE: u64 = 4096;

/// Why an identity, an invitation or the accepted-keys list could not be used.
#[derive(Debug)]
pub enum Error {
    Io(PathBuf, io::Error),
    /// The file exists but does not hold what it should. It is left untouched.
    Corrupt(PathBuf),
    /// The platform reports no user configuration directory.
    NoConfigDir,
    /// Generating the key or the certificate, or reading the system random source, failed.
    Crypto,
    /// The text is not a valid invitation; the reason never quotes the text, which holds a token.
    Invitation(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(path, e) => write!(f, "{}: {e}", path.display()),
            Error::Corrupt(path) => write!(f, "{}: the file is damaged", path.display()),
            Error::NoConfigDir => f.write_str("no user configuration directory"),
            Error::Crypto => f.write_str("cannot generate key material"),
            Error::Invitation(why) => write!(f, "not a valid invitation: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// The directory holding this installation's identity and accepted keys.
pub fn default_dir() -> Result<PathBuf, Error> {
    ticad_platform::config_dir().map(|d| d.join("ticad").join("collab")).ok_or(Error::NoConfigDir)
}

/// SHA-256 of a public key (its DER `SubjectPublicKeyInfo`): how a host or a peer is pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    fn of_public_key(spki: &[u8]) -> Self {
        let mut out = [0; 32];
        out.copy_from_slice(ring::digest::digest(&ring::digest::SHA256, spki).as_ref());
        Fingerprint(out)
    }

    /// The fingerprint of the key in a DER X.509 certificate, as presented in a handshake.
    /// `None` if the certificate cannot be read. This checks neither the signature nor that the
    /// sender holds the private key: the TLS handshake does that.
    pub fn of_certificate(der: &[u8]) -> Option<Self> {
        let certificate = der_item(der, SEQUENCE)?;
        let mut rest = der_item(certificate.contents, SEQUENCE)?.contents;
        // The version is present in version 3 certificates only.
        if rest.first() == Some(&VERSION) {
            rest = der_item(rest, VERSION)?.rest;
        }
        // Skip the serial number, signature algorithm, issuer, validity and subject.
        for tag in [INTEGER, SEQUENCE, SEQUENCE, SEQUENCE, SEQUENCE] {
            rest = der_item(rest, tag)?.rest;
        }
        Some(Self::of_public_key(der_item(rest, SEQUENCE)?.whole))
    }

    pub(crate) fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub(crate) fn from_hex(text: &str) -> Option<Self> {
        if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut out = [0; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Fingerprint(out))
    }
}

const INTEGER: u8 = 0x02;
const SEQUENCE: u8 = 0x30;
const VERSION: u8 = 0xa0;

/// A DER item at the start of some input, and what follows it.
struct DerItem<'a> {
    whole: &'a [u8],
    contents: &'a [u8],
    rest: &'a [u8],
}

fn der_item(input: &[u8], tag: u8) -> Option<DerItem<'_>> {
    if *input.first()? != tag {
        return None;
    }
    let first = *input.get(1)?;
    let (header, len) = if first < 0x80 {
        (2, usize::from(first))
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 3 {
            return None;
        }
        let len = input.get(2..2 + n)?.iter().fold(0, |l, &b| l << 8 | usize::from(b));
        (2 + n, len)
    };
    let whole = input.get(..header + len)?;
    Some(DerItem { whole, contents: &whole[header..], rest: &input[header + len..] })
}

/// This installation's key pair and the certificate derived from it.
pub struct Identity {
    key_der: Vec<u8>,
    certificate_der: Vec<u8>,
    fingerprint: Fingerprint,
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity").field("fingerprint", &self.fingerprint).finish_non_exhaustive()
    }
}

impl Identity {
    /// The identity kept in `dir` ([`default_dir`] outside tests), created on first use.
    pub fn load_or_create(dir: &Path) -> Result<Self, Error> {
        let path = dir.join("identity.key");
        ticad_platform::create_private_dir(dir).map_err(|e| Error::Io(dir.to_path_buf(), e))?;
        if let Some(identity) = Self::load(&path)? {
            return Ok(identity);
        }
        let key = KeyPair::generate_for(&PKCS_ED25519).map_err(|_| Error::Crypto)?.serialize_der();
        match ticad_platform::create_private_file(&path, &key) {
            Ok(()) => Self::from_key(key),
            // Another process created it first: use that one. A link to nowhere also takes the
            // name, and is an error.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Self::load(&path)?.ok_or(Error::Io(path, e)),
            Err(e) => Err(Error::Io(path, e)),
        }
    }

    /// The identity in the key file at `path`, or `None` if there is no such file.
    fn load(path: &Path) -> Result<Option<Self>, Error> {
        let io = |e| Error::Io(path.to_path_buf(), e);
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(e)),
        };
        // A key that was copied or restored may have lost its permissions.
        ticad_platform::restrict_to_owner(path).map_err(io)?;
        let mut key = Vec::new();
        file.take(MAX_KEY_FILE).read_to_end(&mut key).map_err(io)?;
        Self::from_key(key).map(Some).map_err(|_| Error::Corrupt(path.to_path_buf()))
    }

    /// Derives the certificate. Ed25519 signatures and fixed validity dates make it the same
    /// every time, so only the key is stored.
    fn from_key(key_der: Vec<u8>) -> Result<Self, Error> {
        let key = KeyPair::try_from(key_der.as_slice()).map_err(|_| Error::Crypto)?;
        let mut params = CertificateParams::new(vec![CERTIFICATE_NAME.to_string()]).map_err(|_| Error::Crypto)?;
        params.distinguished_name.push(DnType::CommonName, CERTIFICATE_NAME);
        let certificate_der = params.self_signed(&key).map_err(|_| Error::Crypto)?.der().to_vec();
        let fingerprint = Fingerprint::of_certificate(&certificate_der).ok_or(Error::Crypto)?;
        Ok(Identity { key_der, certificate_der, fingerprint })
    }

    /// The private key as DER PKCS#8, for the TLS stack. Never log it.
    pub fn private_key_der(&self) -> &[u8] {
        &self.key_der
    }

    /// The self-signed certificate (DER).
    pub fn certificate_der(&self) -> &[u8] {
        &self.certificate_der
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh directory, removed on drop.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ticad-collab-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn key_file_has_owner_only_permissions() {
        let tmp = TempDir::new("key-mode");
        let dir = tmp.0.join("config/ticad/collab");
        Identity::load_or_create(&dir).unwrap();
        let key = dir.join("identity.key");
        assert!(ticad_platform::is_owner_only(&key).unwrap());
        assert!(ticad_platform::is_owner_only(&dir).unwrap());
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["identity.key"], "no temporary file is left behind");

        // A copy made with the default permissions is narrowed when it is loaded.
        let bytes = std::fs::read(&key).unwrap();
        std::fs::remove_file(&key).unwrap();
        std::fs::write(&key, bytes).unwrap();
        Identity::load_or_create(&dir).unwrap();
        assert!(ticad_platform::is_owner_only(&key).unwrap());
    }

    #[test]
    fn identity_is_created_once_and_reloaded() {
        let tmp = TempDir::new("key-reload");
        let a = Identity::load_or_create(&tmp.0).unwrap();
        let b = Identity::load_or_create(&tmp.0).unwrap();
        assert_eq!(a.private_key_der(), b.private_key_der());
        assert_eq!(a.certificate_der(), b.certificate_der());
        assert_eq!(a.fingerprint(), b.fingerprint());
        let other = TempDir::new("key-other");
        assert_ne!(Identity::load_or_create(&other.0).unwrap().fingerprint(), a.fingerprint());
    }

    #[test]
    fn fingerprint_is_of_the_certificates_public_key() {
        let tmp = TempDir::new("key-pin");
        let id = Identity::load_or_create(&tmp.0).unwrap();
        let key = KeyPair::try_from(id.private_key_der()).unwrap();
        let spki = rcgen::PublicKeyData::subject_public_key_info(&key);
        assert_eq!(id.fingerprint(), Fingerprint::of_public_key(&spki));
        assert_eq!(Fingerprint::of_certificate(id.certificate_der()), Some(id.fingerprint()));
        let cut = &id.certificate_der()[..id.certificate_der().len() - 1];
        assert_eq!(Fingerprint::of_certificate(cut), None);
        assert_eq!(Fingerprint::of_certificate(&[SEQUENCE, 0]), None);
    }

    #[test]
    fn damaged_key_file_is_reported_and_kept() {
        let tmp = TempDir::new("key-damaged");
        std::fs::write(tmp.0.join("identity.key"), b"not a key").unwrap();
        assert!(matches!(Identity::load_or_create(&tmp.0), Err(Error::Corrupt(_))));
        assert_eq!(std::fs::read(tmp.0.join("identity.key")).unwrap(), b"not a key");
    }

    #[test]
    fn key_file_link_to_nowhere_is_an_error() {
        let tmp = TempDir::new("key-link");
        let path = tmp.0.join("identity.key");
        if !ticad_platform::symlink_file(&tmp.0.join("gone"), &path).unwrap() {
            return;
        }
        assert!(matches!(Identity::load_or_create(&tmp.0), Err(Error::Io(..))));
        assert!(!tmp.0.join("gone").exists());
    }

    /// The certificate comes from the peer, so no damage to it may panic the parser.
    #[test]
    fn fingerprint_of_damaged_certificate_does_not_panic() {
        let tmp = TempDir::new("key-fuzz");
        let der = Identity::load_or_create(&tmp.0).unwrap().certificate_der().to_vec();
        for i in 0..der.len() {
            assert_eq!(Fingerprint::of_certificate(&der[..i]), None, "truncated to {i}");
            for byte in [0x00, 0x7f, 0x80, 0x83, 0xff] {
                let mut bad = der.clone();
                bad[i] = byte;
                let _ = Fingerprint::of_certificate(&bad);
            }
        }
    }

    #[test]
    fn debug_output_holds_no_key_material() {
        let tmp = TempDir::new("key-debug");
        let id = Identity::load_or_create(&tmp.0).unwrap();
        let text = format!("{id:?}");
        assert!(text.contains("fingerprint") && !text.contains("key_der"));
    }
}
