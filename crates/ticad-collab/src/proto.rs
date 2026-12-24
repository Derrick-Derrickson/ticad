//! The wire messages of a co-editing session and their binary encoding (ARCH_NET_001).
//!
//! A message is `TCCP`, the protocol version (`u16`), a tag byte and the body. Integers are
//! little-endian; byte strings and lists carry a `u32` length. Encoding is canonical: equal
//! messages give equal bytes. The operations of a commit are a [`ticad_core::ops_codec`] commit
//! payload, the same bytes the recovery journal holds. Splitting a stream into messages is the
//! transport's job.
//!
//! Everything decoded comes from an untrusted peer: every variable field has a limit, checked on
//! both sides, and [`Message::decode`] returns an error rather than panic.

use std::fmt;

use ticad_core::ops::ItemRef;
use ticad_core::ops_codec::{self, CodecError, COMMIT_CODEC_MAGIC};
use ticad_model::{LayerId, Nm, Point};

/// A commit's operations with its net table delta (operations name nets by their table index).
pub use ticad_core::ops_codec::DecodedCommit as CommitOps;

/// Version of the message encoding.
pub const PROTO_VERSION: u16 = 1;
const MAGIC: &[u8; 4] = b"TCCP";

/// Longest whole message.
pub const MAX_MESSAGE_BYTES: usize = MAX_SNAPSHOT_BYTES + 1024;
/// Longest compressed board in a [`Message::Snapshot`].
pub const MAX_SNAPSHOT_BYTES: usize = 64 << 20;
/// Longest encoded operations of one commit.
pub const MAX_COMMIT_BYTES: usize = 16 << 20;
/// Most operations in one message, nested ones and all commits of a [`Message::Deltas`] included.
pub const MAX_OPS: usize = 250_000;
/// Most nets one commit may add or remove.
pub const MAX_NETS: usize = 65_536;
/// Longest net name a commit adds.
pub const MAX_NET_NAME_BYTES: usize = 1024;
/// Most commits in one [`Message::Deltas`].
pub const MAX_COMMITS: usize = 4096;
/// Most objects in a rejection, a claim or a selection.
pub const MAX_OBJECTS: usize = 65_536;
/// Longest UUID.
pub const MAX_UUID_BYTES: usize = 64;
/// Longest ticad version string.
pub const MAX_VERSION_BYTES: usize = 64;
/// Longest public key.
pub const MAX_KEY_BYTES: usize = 512;
/// Longest host address.
pub const MAX_ADDRESS_BYTES: usize = 255;
/// Longest tool name.
pub const MAX_TOOL_BYTES: usize = 64;
/// Most points in a claimed region or a preview polyline.
pub const MAX_POINTS: usize = 4096;
/// Most preview polylines.
pub const MAX_SHAPES: usize = 256;

const TAG_HELLO: u8 = 0;
const TAG_COMMIT: u8 = 1;
const TAG_ACCEPTED: u8 = 2;
const TAG_REJECTED: u8 = 3;
const TAG_CLAIM: u8 = 4;
const TAG_RELEASE: u8 = 5;
const TAG_JOIN: u8 = 6;
const TAG_SNAPSHOT: u8 = 7;
const TAG_DELTAS: u8 = 8;
const TAG_HANDOVER: u8 = 9;
const TAG_PRESENCE: u8 = 10;

/// One message between the host and a peer. `author`, `owner` and `peer` are the session's
/// numbers for its members (the author of a commit).
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// The handshake: the sender's ticad version (peers must run the same) and its public key.
    Hello { version: String, key: Vec<u8> },
    /// A peer's commit, made against the board at sequence number `base_seq`.
    Commit { author: u32, client_seq: u64, base_seq: u64, ops: CommitOps },
    /// A commit the host has ordered and applied.
    Accepted(Accepted),
    /// The sender's commit or claim `client_seq` was refused because of `objects`.
    Rejected { client_seq: u64, reason: RejectReason, objects: Vec<ItemRef> },
    /// Reserve a region or objects. The claim is named by `author` and `client_seq`. `seq` is
    /// zero in a request and the claim's place in the commit order when the host passes it on.
    Claim { author: u32, client_seq: u64, seq: u64, target: ClaimTarget },
    /// Release the claim `owner` made with `client_seq` `claim`; `author` is the owner or the
    /// host. `seq` is as for a claim.
    Release { author: u32, client_seq: u64, seq: u64, owner: u32, claim: u64 },
    /// Ask to join; `last_seq` is the last sequence number a returning peer confirmed.
    Join { last_seq: Option<u64> },
    /// The board at sequence number `seq`, as compressed board text.
    Snapshot { seq: u64, board: Vec<u8> },
    /// The commits accepted since a returning peer's `last_seq`, in order.
    Deltas { commits: Vec<Accepted> },
    /// The host leaves: from sequence number `seq` the peer `new_host`, with this public key and
    /// address, hosts.
    Handover { new_host: u32, key: Vec<u8>, address: String, seq: u64 },
    /// What a peer is doing now. Never part of the board.
    Presence(Presence),
}

/// A commit with its place in the host's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Accepted {
    pub seq: u64,
    pub author: u32,
    pub client_seq: u64,
    pub ops: CommitOps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// Another author changed or deleted one of the objects after `base_seq`.
    Conflict,
    /// An object the commit refers to no longer exists.
    Missing,
    /// Another author has claimed one of the objects or its region.
    Claimed,
    /// The operations do not apply to the board.
    Invalid,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClaimTarget {
    /// The outline of a region.
    Region(Vec<Point>),
    Objects(Vec<ItemRef>),
}

/// One presence update, complete in itself: a lost one is replaced by the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presence {
    pub peer: u32,
    /// Counts up, so a late datagram is recognised.
    pub number: u64,
    pub pointer: Option<Point>,
    /// The view rectangle as its minimum and maximum corners.
    pub view: Option<(Point, Point)>,
    /// UUIDs of the selected items; `None` when unchanged.
    pub selection: Option<Vec<String>>,
    /// The active tool's name, empty when none.
    pub tool: String,
    /// The tool's overlay geometry: route head, pending segments, a dragged outline.
    pub preview: Vec<PreviewShape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewShape {
    pub layer: LayerId,
    pub width: Nm,
    pub points: Vec<Point>,
}

impl Default for PreviewShape {
    fn default() -> Self {
        Self { layer: LayerId::F_CU, width: 0, points: Vec::new() }
    }
}

/// Why a message could not be encoded or decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtoError {
    /// The bytes do not start as a message does.
    BadMagic,
    UnknownVersion(u16),
    /// The bytes end inside a message.
    Truncated,
    TrailingBytes,
    /// The named field is over its limit.
    TooLong(&'static str),
    /// The named field holds a value it cannot have.
    Invalid(&'static str),
    /// The operations of a commit.
    Codec(CodecError),
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtoError::BadMagic => f.write_str("not a co-editing message"),
            ProtoError::UnknownVersion(v) => write!(f, "unknown protocol version {v}"),
            ProtoError::Truncated => f.write_str("message is cut short"),
            ProtoError::TrailingBytes => f.write_str("bytes after the end of the message"),
            ProtoError::TooLong(field) => write!(f, "{field} is over its limit"),
            ProtoError::Invalid(field) => write!(f, "invalid {field}"),
            ProtoError::Codec(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ProtoError {}

fn header(tag: u8) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&PROTO_VERSION.to_le_bytes());
    out.push(tag);
    out
}

impl Message {
    /// The bytes of this message, or the first field over its limit.
    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let tag = match self {
            Message::Hello { .. } => TAG_HELLO,
            Message::Commit { .. } => TAG_COMMIT,
            Message::Accepted(_) => TAG_ACCEPTED,
            Message::Rejected { .. } => TAG_REJECTED,
            Message::Claim { .. } => TAG_CLAIM,
            Message::Release { .. } => TAG_RELEASE,
            Message::Join { .. } => TAG_JOIN,
            Message::Snapshot { .. } => TAG_SNAPSHOT,
            Message::Deltas { .. } => TAG_DELTAS,
            Message::Handover { .. } => TAG_HANDOVER,
            Message::Presence(_) => TAG_PRESENCE,
        };
        let mut w = Writer(header(tag));
        match self {
            Message::Hello { version, key } => {
                w.bytes(version.as_bytes(), MAX_VERSION_BYTES, "version")?;
                w.bytes(key, MAX_KEY_BYTES, "key")?;
            }
            Message::Commit { author, client_seq, base_seq, ops } => {
                w.u32(*author);
                w.u64(*client_seq);
                w.u64(*base_seq);
                w.ops(ops, &mut { MAX_OPS })?;
            }
            Message::Accepted(a) => w.accepted(a, &mut { MAX_OPS })?,
            Message::Rejected { client_seq, reason, objects } => {
                w.u64(*client_seq);
                w.u8(match reason {
                    RejectReason::Conflict => 0,
                    RejectReason::Missing => 1,
                    RejectReason::Claimed => 2,
                    RejectReason::Invalid => 3,
                });
                w.objects(objects)?;
            }
            Message::Claim { author, client_seq, seq, target } => {
                w.u32(*author);
                w.u64(*client_seq);
                w.u64(*seq);
                match target {
                    ClaimTarget::Region(points) => {
                        w.u8(0);
                        w.points(points)?;
                    }
                    ClaimTarget::Objects(objects) => {
                        w.u8(1);
                        w.objects(objects)?;
                    }
                }
            }
            Message::Release { author, client_seq, seq, owner, claim } => {
                w.u32(*author);
                w.u64(*client_seq);
                w.u64(*seq);
                w.u32(*owner);
                w.u64(*claim);
            }
            Message::Join { last_seq } => w.option(last_seq.as_ref(), |w, v| {
                w.u64(*v);
                Ok(())
            })?,
            Message::Snapshot { seq, board } => {
                w.u64(*seq);
                w.bytes(board, MAX_SNAPSHOT_BYTES, "board")?;
            }
            Message::Deltas { commits } => {
                w.count(commits.len(), MAX_COMMITS, "commits")?;
                let mut ops_left = MAX_OPS;
                for a in commits {
                    w.accepted(a, &mut ops_left)?;
                    // Stop before many large commits are all copied.
                    if w.0.len() > MAX_MESSAGE_BYTES {
                        return Err(ProtoError::TooLong("message"));
                    }
                }
            }
            Message::Handover { new_host, key, address, seq } => {
                w.u32(*new_host);
                w.bytes(key, MAX_KEY_BYTES, "key")?;
                w.bytes(address.as_bytes(), MAX_ADDRESS_BYTES, "address")?;
                w.u64(*seq);
            }
            Message::Presence(p) => w.presence(p)?,
        }
        if w.0.len() > MAX_MESSAGE_BYTES {
            return Err(ProtoError::TooLong("message"));
        }
        Ok(w.0)
    }

    /// Read exactly one message.
    pub fn decode(bytes: &[u8]) -> Result<Message, ProtoError> {
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(ProtoError::TooLong("message"));
        }
        let mut r = Reader(bytes);
        if r.take(4)? != MAGIC {
            return Err(ProtoError::BadMagic);
        }
        let version = u16::from_le_bytes(r.array()?);
        if version != PROTO_VERSION {
            return Err(ProtoError::UnknownVersion(version));
        }
        let message = match r.u8()? {
            TAG_HELLO => Message::Hello {
                version: r.string(MAX_VERSION_BYTES, "version")?,
                key: r.bytes(MAX_KEY_BYTES, "key")?.to_vec(),
            },
            TAG_COMMIT => Message::Commit {
                author: r.u32()?,
                client_seq: r.u64()?,
                base_seq: r.u64()?,
                ops: r.ops(&mut { MAX_OPS })?,
            },
            TAG_ACCEPTED => Message::Accepted(r.accepted(&mut { MAX_OPS })?),
            TAG_REJECTED => Message::Rejected {
                client_seq: r.u64()?,
                reason: match r.u8()? {
                    0 => RejectReason::Conflict,
                    1 => RejectReason::Missing,
                    2 => RejectReason::Claimed,
                    3 => RejectReason::Invalid,
                    _ => return Err(ProtoError::Invalid("reason")),
                },
                objects: r.objects()?,
            },
            TAG_CLAIM => Message::Claim {
                author: r.u32()?,
                client_seq: r.u64()?,
                seq: r.u64()?,
                target: match r.u8()? {
                    0 => ClaimTarget::Region(r.points()?),
                    1 => ClaimTarget::Objects(r.objects()?),
                    _ => return Err(ProtoError::Invalid("claim target")),
                },
            },
            TAG_RELEASE => Message::Release {
                author: r.u32()?,
                client_seq: r.u64()?,
                seq: r.u64()?,
                owner: r.u32()?,
                claim: r.u64()?,
            },
            TAG_JOIN => Message::Join { last_seq: r.option(Reader::u64)? },
            TAG_SNAPSHOT => Message::Snapshot {
                seq: r.u64()?,
                board: r.bytes(MAX_SNAPSHOT_BYTES, "board")?.to_vec(),
            },
            TAG_DELTAS => {
                let mut ops_left = MAX_OPS;
                Message::Deltas {
                    commits: r.list(MAX_COMMITS, "commits", |r| r.accepted(&mut ops_left))?,
                }
            }
            TAG_HANDOVER => Message::Handover {
                new_host: r.u32()?,
                key: r.bytes(MAX_KEY_BYTES, "key")?.to_vec(),
                address: r.string(MAX_ADDRESS_BYTES, "address")?,
                seq: r.u64()?,
            },
            TAG_PRESENCE => Message::Presence(r.presence()?),
            _ => return Err(ProtoError::Invalid("message tag")),
        };
        if !r.0.is_empty() {
            return Err(ProtoError::TrailingBytes);
        }
        Ok(message)
    }
}

/// The limits on a commit's net table delta.
fn check_nets(ops: &CommitOps) -> Result<(), ProtoError> {
    if ops.added_nets.len() > MAX_NETS || ops.removed_nets > MAX_NETS {
        return Err(ProtoError::TooLong("nets"));
    }
    if ops.added_nets.iter().any(|n| n.len() > MAX_NET_NAME_BYTES) {
        return Err(ProtoError::TooLong("net name"));
    }
    Ok(())
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn count(&mut self, n: usize, max: usize, field: &'static str) -> Result<(), ProtoError> {
        match u32::try_from(n) {
            Ok(v) if n <= max => {
                self.u32(v);
                Ok(())
            }
            _ => Err(ProtoError::TooLong(field)),
        }
    }
    fn bytes(&mut self, b: &[u8], max: usize, field: &'static str) -> Result<(), ProtoError> {
        self.count(b.len(), max, field)?;
        self.0.extend_from_slice(b);
        Ok(())
    }
    fn option<T>(
        &mut self,
        v: Option<&T>,
        put: impl FnOnce(&mut Self, &T) -> Result<(), ProtoError>,
    ) -> Result<(), ProtoError> {
        self.u8(u8::from(v.is_some()));
        v.map_or(Ok(()), |v| put(self, v))
    }
    fn point(&mut self, p: Point) {
        self.i64(p.x);
        self.i64(p.y);
    }
    fn points(&mut self, points: &[Point]) -> Result<(), ProtoError> {
        self.count(points.len(), MAX_POINTS, "points")?;
        points.iter().for_each(|p| self.point(*p));
        Ok(())
    }
    fn objects(&mut self, objects: &[ItemRef]) -> Result<(), ProtoError> {
        self.count(objects.len(), MAX_OBJECTS, "objects")?;
        for o in objects {
            self.u8(ops_codec::item_kind_tag(o.kind));
            self.bytes(o.uuid.as_bytes(), MAX_UUID_BYTES, "uuid")?;
        }
        Ok(())
    }
    fn ops(&mut self, ops: &CommitOps, ops_left: &mut usize) -> Result<(), ProtoError> {
        check_nets(ops)?;
        let blob = ops_codec::encode_commit(&ops.ops, &ops.added_nets, ops.removed_nets)
            .map_err(ProtoError::Codec)?;
        // Decoding what was encoded applies the receiver's limits on operations and nesting.
        if blob.len() > MAX_COMMIT_BYTES {
            return Err(ProtoError::TooLong("operations"));
        }
        ops_codec::decode_commit_bounded(&blob, ops_left).map_err(ProtoError::Codec)?;
        self.bytes(&blob, MAX_COMMIT_BYTES, "operations")
    }
    fn accepted(&mut self, a: &Accepted, ops_left: &mut usize) -> Result<(), ProtoError> {
        self.u64(a.seq);
        self.u32(a.author);
        self.u64(a.client_seq);
        self.ops(&a.ops, ops_left)
    }
    fn presence(&mut self, p: &Presence) -> Result<(), ProtoError> {
        self.u32(p.peer);
        self.u64(p.number);
        self.option(p.pointer.as_ref(), |w, at| {
            w.point(*at);
            Ok(())
        })?;
        self.option(p.view.as_ref(), |w, (min, max)| {
            w.point(*min);
            w.point(*max);
            Ok(())
        })?;
        self.option(p.selection.as_ref(), |w, uuids| {
            w.count(uuids.len(), MAX_OBJECTS, "selection")?;
            uuids.iter().try_for_each(|u| w.bytes(u.as_bytes(), MAX_UUID_BYTES, "uuid"))
        })?;
        self.bytes(p.tool.as_bytes(), MAX_TOOL_BYTES, "tool")?;
        self.count(p.preview.len(), MAX_SHAPES, "preview")?;
        for shape in &p.preview {
            self.u8(shape.layer.0);
            self.i64(shape.width);
            self.points(&shape.points)?;
        }
        Ok(())
    }
}

/// The bytes not yet read.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtoError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(ProtoError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtoError> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(ProtoError::Truncated)?;
        self.0 = rest;
        Ok(*head)
    }
    fn u8(&mut self) -> Result<u8, ProtoError> {
        Ok(self.array::<1>()?[0])
    }
    fn u32(&mut self) -> Result<u32, ProtoError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, ProtoError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn i64(&mut self) -> Result<i64, ProtoError> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    fn count(&mut self, max: usize, field: &'static str) -> Result<usize, ProtoError> {
        match usize::try_from(self.u32()?) {
            Ok(n) if n <= max => Ok(n),
            _ => Err(ProtoError::TooLong(field)),
        }
    }
    fn bytes(&mut self, max: usize, field: &'static str) -> Result<&'a [u8], ProtoError> {
        let n = self.count(max, field)?;
        self.take(n)
    }
    fn string(&mut self, max: usize, field: &'static str) -> Result<String, ProtoError> {
        std::str::from_utf8(self.bytes(max, field)?)
            .map(str::to_owned)
            .map_err(|_| ProtoError::Invalid(field))
    }
    /// A list, grown as it is read: the declared length reserves nothing.
    fn list<T>(
        &mut self,
        max: usize,
        field: &'static str,
        mut item: impl FnMut(&mut Self) -> Result<T, ProtoError>,
    ) -> Result<Vec<T>, ProtoError> {
        let n = self.count(max, field)?;
        let mut out = Vec::new();
        for _ in 0..n {
            out.push(item(self)?);
        }
        Ok(out)
    }
    fn option<T>(
        &mut self,
        item: impl FnOnce(&mut Self) -> Result<T, ProtoError>,
    ) -> Result<Option<T>, ProtoError> {
        match self.u8()? {
            0 => Ok(None),
            1 => item(self).map(Some),
            _ => Err(ProtoError::Invalid("option")),
        }
    }
    fn point(&mut self) -> Result<Point, ProtoError> {
        Ok(Point::new(self.i64()?, self.i64()?))
    }
    fn points(&mut self) -> Result<Vec<Point>, ProtoError> {
        self.list(MAX_POINTS, "points", Self::point)
    }
    fn objects(&mut self) -> Result<Vec<ItemRef>, ProtoError> {
        self.list(MAX_OBJECTS, "objects", |r| {
            let kind = ops_codec::item_kind_from_tag(r.u8()?)
                .map_err(|_| ProtoError::Invalid("item kind"))?;
            Ok(ItemRef::new(kind, r.string(MAX_UUID_BYTES, "uuid")?))
        })
    }
    fn ops(&mut self, ops_left: &mut usize) -> Result<CommitOps, ProtoError> {
        let blob = self.bytes(MAX_COMMIT_BYTES, "operations")?;
        // Not the older op-list form, so that a commit has one encoding.
        if !blob.starts_with(COMMIT_CODEC_MAGIC) {
            return Err(ProtoError::Invalid("operations"));
        }
        let ops = ops_codec::decode_commit_bounded(blob, ops_left).map_err(ProtoError::Codec)?;
        check_nets(&ops)?;
        Ok(ops)
    }
    fn accepted(&mut self, ops_left: &mut usize) -> Result<Accepted, ProtoError> {
        Ok(Accepted {
            seq: self.u64()?,
            author: self.u32()?,
            client_seq: self.u64()?,
            ops: self.ops(ops_left)?,
        })
    }
    fn presence(&mut self) -> Result<Presence, ProtoError> {
        Ok(Presence {
            peer: self.u32()?,
            number: self.u64()?,
            pointer: self.option(Self::point)?,
            view: self.option(|r| Ok((r.point()?, r.point()?)))?,
            selection: self.option(|r| {
                r.list(MAX_OBJECTS, "selection", |r| r.string(MAX_UUID_BYTES, "uuid"))
            })?,
            tool: self.string(MAX_TOOL_BYTES, "tool")?,
            preview: self.list(MAX_SHAPES, "preview", |r| {
                Ok(PreviewShape {
                    layer: LayerId(r.u8()?),
                    width: r.i64()?,
                    points: r.points()?,
                })
            })?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Arc;
    use ticad_core::ops::{BoardPart, FlipAxis, GroupSlot, Op};
    use ticad_model::reflect::Value;
    use ticad_model::{Board, Item, ItemKind, LayerId};

    const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
      (net 0 "") (net 1 "GND")
      (footprint "R_0402" (layer "F.Cu") (uuid "f1") (at 10 10)
        (property "Reference" "R1" (at 0 -1) (layer "F.SilkS") (uuid "p1"))
        (pad "1" smd rect (at -0.5 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "GND") (uuid "d1")))
      (gr_line (start 0 0) (end 20 0) (layer "Edge.Cuts") (width 0.1) (uuid "g1"))
      (segment (start 1 1) (end 2 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "t1"))
      (via (at 2 2) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))
      (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "z1")
        (polygon (pts (xy 0 0) (xy 5 0) (xy 5 5)))))"#;

    fn board() -> Board {
        let tree = ticad_sexpr::parse(BOARD).expect("test board parses");
        ticad_model::read::board_from_tree(&tree, None).expect("test board reads")
    }

    /// The number of the op's kind. A new kind does not compile until it is listed here and in
    /// [`every_op`].
    fn kind(op: &Op) -> usize {
        match op {
            Op::AddTrack(_) => 0,
            Op::RemoveTrack { .. } => 1,
            Op::AddVia(_) => 2,
            Op::RemoveVia { .. } => 3,
            Op::PlaceFootprint { .. } => 4,
            Op::FlipFootprint { .. } => 5,
            Op::SetNet { .. } => 6,
            Op::SetPadNet { .. } => 7,
            Op::SetPadPin { .. } => 8,
            Op::SetPadPinAt { .. } => 9,
            Op::SetZoneFills { .. } => 10,
            Op::Add(_) => 11,
            Op::Insert { .. } => 12,
            Op::Remove(_) => 13,
            Op::Replace(_) => 14,
            Op::AddPad { .. } => 15,
            Op::SetSetting { .. } => 16,
            Op::Group(_) => 17,
            Op::SetNetGroups(_) => 18,
            Op::SetPairs { .. } => 19,
            Op::SetNetclasses { .. } => 20,
            Op::SetBoardPart(_) => 21,
            Op::SetRooms(_) => 22,
            Op::SetLocked { .. } => 23,
        }
    }
    const KINDS: usize = 24;

    fn every_op() -> Vec<Op> {
        let b = board();
        let track = b.tracks.iter().next().expect("track").clone();
        let via = b.vias.iter().next().expect("via").clone();
        let footprint = b.footprints.iter().next().expect("footprint").clone();
        let pad = footprint.pads[0].clone();
        let zone = b.zones.iter().next().expect("zone").clone();
        let graphic = b.graphics.iter().next().expect("graphic").clone();
        let text = |s: &str| s.to_owned();
        vec![
            Op::AddTrack(track.clone()),
            Op::RemoveTrack { uuid: text("t1") },
            Op::AddVia(via.clone()),
            Op::RemoveVia { uuid: text("v1") },
            Op::PlaceFootprint { reference: text("R1"), pos: Point::new(1, -2), angle: 90.0 },
            Op::FlipFootprint { reference: text("R1"), axis: FlipAxis::TopBottom },
            Op::SetNet { uuid: text("t1"), net: text("GND") },
            Op::SetPadNet { reference: text("R1"), pad: text("1"), net: text("GND") },
            Op::SetPadPin {
                reference: text("R1"),
                pad: text("1"),
                function: Some(text("A")),
                pin_type: None,
            },
            Op::SetPadPinAt {
                reference: text("R1"),
                index: 0,
                function: None,
                pin_type: Some(text("passive")),
            },
            Op::SetZoneFills {
                uuid: text("z1"),
                fills: Arc::new(vec![(LayerId::F_CU, vec![Point::new(0, 0), Point::new(5, 5)])]),
            },
            Op::Add(Item::Footprint(footprint)),
            Op::Insert {
                item: Item::Zone(zone),
                parent: None,
                after: Some(text("z0")),
                skip_unnamed: 2,
                slot: Some(3),
                group: Some(GroupSlot { uuid: text("gr"), index: 1 }),
            },
            Op::Remove(ItemRef::new(ItemKind::Graphic, "g1")),
            Op::Replace(Item::Graphic(graphic)),
            Op::AddPad { footprint: text("f1"), pad },
            Op::SetSetting { path: text("rules.clearance"), value: Value::Length(200_000) },
            Op::Group(vec![Op::AddTrack(track), Op::AddVia(via)]),
            Op::SetNetGroups(Default::default()),
            Op::SetPairs { diff_pairs: Vec::new(), pin_pairs: Vec::new() },
            Op::SetNetclasses {
                classes: b.rules.netclasses().to_vec(),
                net_to_class: HashMap::from([(text("VCC"), vec![0]), (text("GND"), vec![0, 1])]),
            },
            Op::SetBoardPart(BoardPart::Waivers(text("w"))),
            Op::SetRooms(BTreeMap::new()),
            Op::SetLocked { items: vec![ItemRef::new(ItemKind::Track, "t1")], locked: true },
        ]
    }

    fn commit_ops(ops: Vec<Op>) -> CommitOps {
        CommitOps { ops, added_nets: vec!["N1".into()], removed_nets: 1 }
    }

    fn accepted(seq: u64) -> Accepted {
        Accepted { seq, author: 2, client_seq: 7, ops: commit_ops(every_op()) }
    }

    fn every_message() -> Vec<Message> {
        let at = Point::new(-5, 6);
        let object = ItemRef::new(ItemKind::Via, "v1");
        vec![
            Message::Hello { version: "0.3.0".into(), key: vec![7; 44] },
            Message::Commit { author: 1, client_seq: 2, base_seq: 3, ops: commit_ops(every_op()) },
            Message::Accepted(accepted(4)),
            Message::Rejected {
                client_seq: 2,
                reason: RejectReason::Claimed,
                objects: vec![object.clone()],
            },
            Message::Claim {
                author: 1,
                client_seq: 5,
                seq: 0,
                target: ClaimTarget::Region(vec![at, Point::new(1, 1), Point::new(2, 0)]),
            },
            Message::Claim {
                author: 1,
                client_seq: 6,
                seq: 9,
                target: ClaimTarget::Objects(vec![object]),
            },
            Message::Release { author: 0, client_seq: 8, seq: 10, owner: 1, claim: 5 },
            Message::Join { last_seq: None },
            Message::Join { last_seq: Some(u64::MAX) },
            Message::Snapshot { seq: 11, board: vec![0, 1, 2, 255] },
            Message::Deltas { commits: vec![accepted(12), accepted(13)] },
            Message::Handover { new_host: 3, key: vec![9; 44], address: "[::1]:4000".into(), seq: 14 },
            Message::Presence(Presence {
                peer: 3,
                number: 15,
                pointer: Some(at),
                view: Some((at, Point::new(100, 100))),
                selection: Some(vec!["t1".into()]),
                tool: "route".into(),
                preview: vec![PreviewShape {
                    layer: LayerId::F_CU,
                    width: 250_000,
                    points: vec![at, Point::new(0, 0)],
                }],
            }),
            Message::Presence(Presence::default()),
        ]
    }

    #[test]
    fn proto_round_trip_every_message() {
        for message in every_message() {
            let bytes = message.encode().expect("encodes");
            assert_eq!(Message::decode(&bytes).expect("decodes"), message);
            for cut in 0..bytes.len().min(200) {
                assert!(Message::decode(&bytes[..cut]).is_err(), "prefix of {cut} bytes");
            }
            let mut longer = bytes;
            longer.push(0);
            assert_eq!(Message::decode(&longer), Err(ProtoError::TrailingBytes));
        }
    }

    #[test]
    fn proto_commit_encoding_round_trips_every_operation_kind() {
        let ops = every_op();
        let kinds: Vec<usize> = ops.iter().map(kind).collect();
        assert_eq!(kinds, (0..KINDS).collect::<Vec<_>>());
        for op in ops {
            let message =
                Message::Commit { author: 1, client_seq: 1, base_seq: 0, ops: commit_ops(vec![op]) };
            let bytes = message.encode().expect("encodes");
            let decoded = Message::decode(&bytes).expect("decodes");
            assert_eq!(decoded, message);
            // Canonical: the decoded commit, its hash maps rebuilt, gives the same bytes.
            assert_eq!(decoded.encode().expect("encodes"), bytes);
        }
        // The operations travel in the journal's own encoding.
        let commit = commit_ops(every_op());
        let journal = ops_codec::encode_commit(&commit.ops, &commit.added_nets, commit.removed_nets)
            .expect("encodes");
        let wire = Message::Commit { author: 1, client_seq: 1, base_seq: 0, ops: commit }
            .encode()
            .expect("encodes");
        assert!(wire.ends_with(&journal));
    }

    #[test]
    fn proto_rejects_unknown_version() {
        let mut bytes = Message::Join { last_seq: None }.encode().expect("encodes");
        bytes[4..6].copy_from_slice(&(PROTO_VERSION + 1).to_le_bytes());
        assert_eq!(Message::decode(&bytes), Err(ProtoError::UnknownVersion(PROTO_VERSION + 1)));

        // The operations carry their own codec version.
        let commit =
            Message::Commit { author: 1, client_seq: 1, base_seq: 0, ops: commit_ops(Vec::new()) };
        let mut bytes = commit.encode().expect("encodes");
        let at = bytes.windows(4).position(|w| w == COMMIT_CODEC_MAGIC).expect("magic") + 4;
        bytes[at..at + 2].copy_from_slice(&(ops_codec::CODEC_VERSION + 1).to_le_bytes());
        assert!(matches!(Message::decode(&bytes), Err(ProtoError::Codec(_))));
    }

    #[test]
    fn proto_decode_never_panics_on_random_bytes() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..20_000 {
            let len = (next() % 256) as usize;
            let mut bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let _ = Message::decode(&bytes);
            // Behind a valid header, so the bodies are reached.
            let mut framed = header((next() % 12) as u8);
            framed.append(&mut bytes);
            let _ = Message::decode(&framed);
        }
        // Damaged copies of valid messages reach the operation decoder.
        for message in every_message() {
            let valid = message.encode().expect("encodes");
            for _ in 0..3_000 {
                let mut bytes = valid.clone();
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % bytes.len();
                    match next() % 3 {
                        0 => bytes[at] = next() as u8,
                        1 => bytes[at] = 0xff,
                        _ => bytes.truncate(at.max(1)),
                    }
                }
                let _ = Message::decode(&bytes);
            }
        }
    }

    /// A commit message around hand-made operation bytes.
    fn raw_commit(op_count: u32, ops: &[u8]) -> Vec<u8> {
        let mut blob = COMMIT_CODEC_MAGIC.to_vec();
        blob.extend(ops_codec::CODEC_VERSION.to_le_bytes());
        blob.extend([0; 8]); // no added nets, none removed
        blob.extend(op_count.to_le_bytes());
        blob.extend(ops);
        let mut bytes = header(TAG_COMMIT);
        bytes.extend([0; 20]); // author, client_seq, base_seq
        bytes.extend((blob.len() as u32).to_le_bytes());
        bytes.extend(blob);
        bytes
    }

    #[test]
    fn proto_decode_bounds_nesting_and_operation_count() {
        // Each level is `Op::Group` (tag 17) holding one op: unbounded, this overflows the stack.
        let deep = [17, 1, 0, 0, 0].repeat(1_000_000);
        assert!(matches!(Message::decode(&raw_commit(1, &deep)), Err(ProtoError::Codec(_))));
        // `RemoveTrack` with an empty uuid is 5 bytes, far smaller on the wire than in memory.
        let many = [1, 0, 0, 0, 0].repeat(MAX_OPS + 1);
        let count = (MAX_OPS + 1) as u32;
        assert!(matches!(Message::decode(&raw_commit(count, &many)), Err(ProtoError::Codec(_))));
        let ok = [1, 0, 0, 0, 0].repeat(3);
        assert!(Message::decode(&raw_commit(3, &ok)).is_ok());
    }

    #[test]
    fn proto_limits_every_variable_field() {
        let long = |n: usize| "x".repeat(n + 1);
        let too_long = [
            Message::Hello { version: long(MAX_VERSION_BYTES), key: Vec::new() },
            Message::Hello { version: String::new(), key: vec![0; MAX_KEY_BYTES + 1] },
            Message::Rejected {
                client_seq: 0,
                reason: RejectReason::Conflict,
                objects: vec![ItemRef::new(ItemKind::Via, long(MAX_UUID_BYTES))],
            },
            Message::Claim {
                author: 0,
                client_seq: 0,
                seq: 0,
                target: ClaimTarget::Region(vec![Point::new(0, 0); MAX_POINTS + 1]),
            },
            Message::Handover {
                new_host: 0,
                key: Vec::new(),
                address: long(MAX_ADDRESS_BYTES),
                seq: 0,
            },
            Message::Presence(Presence { tool: long(MAX_TOOL_BYTES), ..Presence::default() }),
            Message::Presence(Presence {
                preview: vec![PreviewShape::default(); MAX_SHAPES + 1],
                ..Presence::default()
            }),
        ];
        for message in too_long {
            assert!(matches!(message.encode(), Err(ProtoError::TooLong(_))), "{message:?}");
        }
        let object = ItemRef::new(ItemKind::Via, "v1");
        let over_count = [
            Message::Rejected {
                client_seq: 0,
                reason: RejectReason::Conflict,
                objects: vec![object; MAX_OBJECTS + 1],
            },
            Message::Deltas {
                commits: vec![
                    Accepted { ops: commit_ops(Vec::new()), ..accepted(1) };
                    MAX_COMMITS + 1
                ],
            },
            Message::Presence(Presence {
                selection: Some(vec![String::new(); MAX_OBJECTS + 1]),
                ..Presence::default()
            }),
        ];
        for message in over_count {
            assert!(matches!(message.encode(), Err(ProtoError::TooLong(_))));
        }
        // The net table delta, refused by the sender and by the receiver.
        let nets = |added_nets, removed_nets| CommitOps { ops: Vec::new(), added_nets, removed_nets };
        for ops in [
            nets(vec![long(MAX_NET_NAME_BYTES)], 0),
            nets(vec![String::new(); MAX_NETS + 1], 0),
            nets(Vec::new(), MAX_NETS + 1),
        ] {
            let blob = ops_codec::encode_commit(&ops.ops, &ops.added_nets, ops.removed_nets)
                .expect("encodes");
            let message = Message::Commit { author: 1, client_seq: 1, base_seq: 0, ops };
            assert!(matches!(message.encode(), Err(ProtoError::TooLong(_))));
            let mut bytes = header(TAG_COMMIT);
            bytes.extend([0; 20]);
            bytes.extend((blob.len() as u32).to_le_bytes());
            bytes.extend(blob);
            assert!(matches!(Message::decode(&bytes), Err(ProtoError::TooLong(_))));
        }
        // A declared length over the limit is refused before anything is read or reserved.
        let mut bytes = header(TAG_HELLO);
        bytes.extend(u32::MAX.to_le_bytes());
        assert_eq!(Message::decode(&bytes), Err(ProtoError::TooLong("version")));
    }
}
