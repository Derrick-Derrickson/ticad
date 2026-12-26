//! Invitations to a co-editing session and the host's record of whom it admits.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::identity::{Error, Fingerprint};

/// Start of every invitation string; the digit is the format version.
const PREFIX: &str = "ticad1:";
/// Bytes of SHA-256 appended to catch a mistyped or truncated string. Not a security measure.
const CHECK_LEN: usize = 4;
/// Longest accepted invitation text or file.
const MAX_TEXT: usize = 8192;
/// Most addresses in one invitation, and the longest one (a full DNS name).
const MAX_ADDRESSES: usize = 16;
const MAX_ADDRESS: usize = 253;

/// A one-time admission secret.
#[derive(Clone)]
pub struct Token([u8; 16]);

impl Token {
    /// A new token from the system random source.
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0; 16];
        SystemRandom::new().fill(&mut bytes).map_err(|_| Error::Crypto)?;
        Ok(Token(bytes))
    }

    /// The token as sent to the host.
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Token(bytes)
    }
}

/// Constant time.
impl PartialEq for Token {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl Eq for Token {}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// What a peer needs to reach a host and be admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    /// Host names or IP addresses, in the order to try them.
    pub addresses: Vec<String>,
    pub port: u16,
    /// The host's key: a peer refuses any other.
    pub host: Fingerprint,
    pub token: Token,
}

impl Invitation {
    fn check(&self) -> Result<(), Error> {
        if self.addresses.is_empty() || self.addresses.len() > MAX_ADDRESSES {
            return Err(Error::Invitation("it needs 1 to 16 addresses"));
        }
        let ok = |a: &String| !a.is_empty() && a.len() <= MAX_ADDRESS && a.bytes().all(|b| b.is_ascii_graphic());
        if !self.addresses.iter().all(ok) {
            return Err(Error::Invitation("an address is not a host name or IP address"));
        }
        if self.port == 0 {
            return Err(Error::Invitation("the port is 0"));
        }
        Ok(())
    }

    /// The short string form: `ticad1:` and URL-safe base64 of port, fingerprint, token,
    /// addresses (each after its length) and a checksum. It contains the token.
    pub fn encode(&self) -> Result<String, Error> {
        self.check()?;
        let mut b = self.port.to_be_bytes().to_vec();
        b.extend_from_slice(&self.host.0);
        b.extend_from_slice(&self.token.0);
        for a in &self.addresses {
            b.push(a.len() as u8);
            b.extend_from_slice(a.as_bytes());
        }
        let check = checksum(&b);
        b.extend_from_slice(&check);
        Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(b)))
    }

    /// Reads the string form. White space, as added by wrapping in a message, is ignored.
    pub fn decode(text: &str) -> Result<Self, Error> {
        if text.len() > MAX_TEXT {
            return Err(Error::Invitation("it is too long"));
        }
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let body = text.strip_prefix(PREFIX).ok_or(Error::Invitation("it does not start with ticad1:"))?;
        let bytes = URL_SAFE_NO_PAD.decode(body).map_err(|_| damaged())?;
        let (b, check) = bytes.split_last_chunk::<CHECK_LEN>().ok_or_else(damaged)?;
        if checksum(b) != *check {
            return Err(damaged());
        }
        let (port, b) = b.split_first_chunk::<2>().ok_or_else(damaged)?;
        let (host, b) = b.split_first_chunk::<32>().ok_or_else(damaged)?;
        let (token, mut b) = b.split_first_chunk::<16>().ok_or_else(damaged)?;
        let mut addresses = Vec::new();
        while let Some((&len, rest)) = b.split_first() {
            let (a, rest) = rest.split_at_checked(usize::from(len)).ok_or_else(damaged)?;
            addresses.push(std::str::from_utf8(a).map_err(|_| damaged())?.to_string());
            b = rest;
        }
        let invitation = Invitation {
            addresses,
            port: u16::from_be_bytes(*port),
            host: Fingerprint(*host),
            token: Token(*token),
        };
        invitation.check()?;
        Ok(invitation)
    }

    /// Writes the file form (the string and a newline), readable by its owner only.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let text = format!("{}\n", self.encode()?);
        ticad_platform::write_private_file(path, text.as_bytes()).map_err(|e| Error::Io(path.to_path_buf(), e))
    }

    /// Reads a file written by [`Invitation::save`].
    pub fn load(path: &Path) -> Result<Self, Error> {
        let mut text = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_TEXT as u64 + 1).read_to_string(&mut text))
            .map_err(|e| Error::Io(path.to_path_buf(), e))?;
        Self::decode(&text)
    }
}

fn damaged() -> Error {
    Error::Invitation("it is incomplete or mistyped")
}

fn checksum(bytes: &[u8]) -> [u8; CHECK_LEN] {
    let mut out = [0; CHECK_LEN];
    out.copy_from_slice(&ring::digest::digest(&ring::digest::SHA256, bytes).as_ref()[..CHECK_LEN]);
    out
}

/// How a connecting peer was admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Its key is on the accepted list.
    Key,
    /// It presented an unused token, which is now spent. The host's user still decides whether to
    /// accept it, once or permanently.
    Token,
    Refused,
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    version: u32,
    /// Fingerprint in hex to the name the host's user knows the peer by.
    keys: BTreeMap<String, String>,
}

/// The host's side of admission: the tokens it has issued and not yet seen used, kept in memory
/// only, and the keys its user has accepted permanently, kept on disk.
pub struct HostAccess {
    path: PathBuf,
    accepted: BTreeMap<Fingerprint, String>,
    unused: Vec<Token>,
}

impl HostAccess {
    /// Opens the accepted-keys list kept in `dir` ([`crate::identity::default_dir`] outside
    /// tests). A missing list is empty; a damaged one is an error.
    pub fn open(dir: &Path) -> Result<Self, Error> {
        let path = dir.join("accepted_keys.json");
        let accepted = read_keys(&path)?;
        Ok(HostAccess { path, accepted, unused: Vec::new() })
    }

    /// A new invitation to this host with its own token, valid until the token is used or this
    /// value is dropped.
    pub fn invite(&mut self, addresses: Vec<String>, port: u16, host: Fingerprint) -> Result<Invitation, Error> {
        let invitation = Invitation { addresses, port, host, token: Token::generate()? };
        invitation.check()?;
        self.unused.push(invitation.token.clone());
        Ok(invitation)
    }

    /// Decides on a peer whose key is `peer` (proved by the handshake). An accepted key does not
    /// spend the token it may also present.
    pub fn admit(&mut self, peer: Fingerprint, token: Option<&Token>) -> Admission {
        if self.accepted.contains_key(&peer) {
            Admission::Key
        } else if token.is_some_and(|t| self.redeem(t)) {
            Admission::Token
        } else {
            Admission::Refused
        }
    }

    /// Spends `token` if it is unused. Every unused token is compared, each in constant time.
    fn redeem(&mut self, token: &Token) -> bool {
        let mut found = None;
        for (i, t) in self.unused.iter().enumerate() {
            if t == token {
                found = Some(i);
            }
        }
        found.map(|i| self.unused.swap_remove(i)).is_some()
    }

    /// The permanently accepted keys and their names.
    pub fn accepted(&self) -> impl Iterator<Item = (Fingerprint, &str)> {
        self.accepted.iter().map(|(k, n)| (*k, n.as_str()))
    }

    /// Accepts `peer` from now on.
    pub fn accept_permanently(&mut self, peer: Fingerprint, name: &str) -> Result<(), Error> {
        self.change(|keys| {
            keys.insert(peer, name.to_string());
        })
    }

    /// Takes `peer` off the accepted list. A token it has spent stays spent.
    pub fn remove(&mut self, peer: Fingerprint) -> Result<(), Error> {
        self.change(|keys| {
            keys.remove(&peer);
        })
    }

    /// Applies `edit` to the list as it is on disk now, and keeps it only if it was saved.
    fn change(&mut self, edit: impl FnOnce(&mut BTreeMap<Fingerprint, String>)) -> Result<(), Error> {
        let mut keys = read_keys(&self.path)?;
        edit(&mut keys);
        let file = KeyFile { version: 1, keys: keys.iter().map(|(k, n)| (k.to_hex(), n.clone())).collect() };
        let text = serde_json::to_vec_pretty(&file).map_err(|_| Error::Corrupt(self.path.clone()))?;
        let io = |e| Error::Io(self.path.clone(), e);
        if let Some(dir) = self.path.parent() {
            ticad_platform::create_private_dir(dir).map_err(io)?;
        }
        ticad_platform::write_private_file(&self.path, &text).map_err(io)?;
        self.accepted = keys;
        Ok(())
    }
}

fn read_keys(path: &Path) -> Result<BTreeMap<Fingerprint, String>, Error> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(Error::Io(path.to_path_buf(), e)),
    };
    let corrupt = || Error::Corrupt(path.to_path_buf());
    let file: KeyFile = serde_json::from_slice(&text).map_err(|_| corrupt())?;
    if file.version != 1 {
        return Err(corrupt());
    }
    file.keys.into_iter().map(|(k, n)| Ok((Fingerprint::from_hex(&k).ok_or_else(corrupt)?, n))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::tests::TempDir;

    fn invitation() -> Invitation {
        Invitation {
            addresses: vec!["192.168.1.20".into(), "2001:db8::7".into(), "cad.example.org".into()],
            port: 47_000,
            host: Fingerprint([0xab; 32]),
            token: Token::generate().unwrap(),
        }
    }

    #[test]
    fn invitation_string_round_trip() {
        let inv = invitation();
        let text = inv.encode().unwrap();
        assert!(text.starts_with(PREFIX) && text.len() < 160, "{} characters", text.len());
        assert_eq!(Invitation::decode(&text).unwrap(), inv);
        let (a, b) = text.split_at(30);
        assert_eq!(Invitation::decode(&format!("  {a}\r\n {b}\n")).unwrap(), inv);

        let tmp = TempDir::new("invite-file");
        let path = tmp.0.join("board.ticad-invite");
        inv.save(&path).unwrap();
        assert!(ticad_platform::is_owner_only(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{text}\n"));
        assert_eq!(Invitation::load(&path).unwrap(), inv);
    }

    #[test]
    fn damaged_invitations_are_refused() {
        let text = invitation().encode().unwrap();
        for cut in 0..text.len() {
            assert!(Invitation::decode(&text[..cut]).is_err(), "truncated to {cut}");
        }
        let mut wrong = text.clone().into_bytes();
        wrong[20] = if wrong[20] == b'A' { b'B' } else { b'A' };
        assert!(Invitation::decode(std::str::from_utf8(&wrong).unwrap()).is_err());
        assert!(Invitation::decode(&text.replacen("ticad1", "ticad2", 1)).is_err());
        assert!(Invitation::decode(&"A".repeat(MAX_TEXT + 1)).is_err());

        let bad = [
            Invitation { addresses: vec![], ..invitation() },
            Invitation { addresses: vec!["a b".into()], ..invitation() },
            Invitation { addresses: vec!["a".repeat(MAX_ADDRESS + 1)], ..invitation() },
            Invitation { addresses: vec!["a".into(); MAX_ADDRESSES + 1], ..invitation() },
            Invitation { port: 0, ..invitation() },
        ];
        for inv in bad {
            assert!(inv.encode().is_err(), "{inv:?}");
        }
    }

    #[test]
    fn token_is_single_use() {
        let tmp = TempDir::new("token");
        let mut host = HostAccess::open(&tmp.0).unwrap();
        let host_key = Fingerprint([1; 32]);
        let first = host.invite(vec!["10.0.0.1".into()], 9000, host_key).unwrap();
        let second = host.invite(vec!["10.0.0.1".into()], 9000, host_key).unwrap();
        assert_ne!(first.token, second.token);
        let peer = Fingerprint([2; 32]);
        assert_eq!(host.admit(peer, None), Admission::Refused);
        assert_eq!(host.admit(peer, Some(&Token::generate().unwrap())), Admission::Refused);
        assert_eq!(host.admit(peer, Some(&first.token)), Admission::Token);
        assert_eq!(host.admit(peer, Some(&first.token)), Admission::Refused);
        assert_eq!(host.admit(Fingerprint([3; 32]), Some(&first.token)), Admission::Refused);
        assert_eq!(host.admit(peer, Some(&second.token)), Admission::Token);
    }

    #[test]
    fn accepted_keys_persist() {
        let tmp = TempDir::new("accepted");
        let (alice, bob) = (Fingerprint([4; 32]), Fingerprint([5; 32]));
        let mut host = HostAccess::open(&tmp.0).unwrap();
        assert_eq!(host.accepted().count(), 0);
        host.accept_permanently(alice, "Alice").unwrap();
        host.accept_permanently(bob, "Bob").unwrap();
        assert!(ticad_platform::is_owner_only(&tmp.0.join("accepted_keys.json")).unwrap());

        let mut again = HostAccess::open(&tmp.0).unwrap();
        assert_eq!(again.accepted().collect::<Vec<_>>(), [(alice, "Alice"), (bob, "Bob")]);
        let token = again.invite(vec!["10.0.0.1".into()], 9000, Fingerprint([1; 32])).unwrap().token;
        assert_eq!(again.admit(alice, Some(&token)), Admission::Key);
        assert_eq!(again.admit(Fingerprint([6; 32]), Some(&token)), Admission::Token, "Alice did not spend it");
        again.remove(alice).unwrap();
        assert_eq!(again.admit(alice, None), Admission::Refused);
        // A list opened before the removal does not bring the key back when it next saves.
        host.accept_permanently(Fingerprint([7; 32]), "Carol").unwrap();
        let last = HostAccess::open(&tmp.0).unwrap();
        assert_eq!(last.accepted().map(|(_, n)| n).collect::<Vec<_>>(), ["Bob", "Carol"]);
    }

    #[test]
    fn damaged_key_list_is_an_error() {
        let tmp = TempDir::new("accepted-damaged");
        let path = tmp.0.join("accepted_keys.json");
        for text in ["{", r#"{"version":2,"keys":{}}"#, r#"{"version":1,"keys":{"zz":"x"}}"#] {
            std::fs::write(&path, text).unwrap();
            assert!(matches!(HostAccess::open(&tmp.0), Err(Error::Corrupt(_))), "{text}");
        }
    }

    #[test]
    fn debug_output_holds_no_token() {
        let inv = invitation();
        assert_eq!(format!("{:?}", inv.token), "Token(..)");
        assert!(format!("{inv:?}").contains("token: Token(..)"));
    }
}
