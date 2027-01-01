//! Peer-to-peer co-editing: the messages the host and its peers exchange (ARCH_NET_001), the
//! installation's identity and how a host invites and admits peers (ARCH_NET_003).
//! The test kit of the co-editing tasks is in `tests/support/`.

pub mod identity;
pub mod invite;
pub mod proto;

pub use identity::{Error, Fingerprint, Identity};
pub use invite::{Admission, HostAccess, Invitation, Token};
