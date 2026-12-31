//! Canonical, versioned binary codec for [`Op`] (REQ_UI_180, ARCH_IO_006, ARCH_NET_001).
//!
//! Used by the recovery journal and shared with co-editing replication. Every integer is
//! little-endian, floats canonicalize `-0.0` to `+0.0`, and unordered maps are sorted by key
//! before encoding so identical operations always produce identical bytes.

use crate::ops::{BoardPart, FlipAxis, GroupSlot, ItemRef, Op};
use ticad_model::model_pose::ModelPose;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::Arc;
use ticad_model::annot::{
    text::OutlineCache, Anchor, ArrowKind, Barcode, BarcodeKind, Cell, DimKind, DimStyle,
    Dimension, HAlign, Leader, QrEcc, Table, TableSource, TextItem, TextOrientation, TextStyle,
    Tolerance, VAlign,
};
use ticad_model::area::{Area, BoardSide, Forbids, HeightLimit, HeightRange, KeepIn, ObjectKind, RoomBinding};
use ticad_model::board::{
    Drill, DrillInfo, Graphic, GraphicGeom, Keepout, LayerDef, NetClass, PadKind,
    PadShape, Shape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection,
};
use ticad_model::fab::{EdgeConnector, FabNote, FabParams};
use ticad_model::footprint::{
    Attrs, EmbedOrientation, Field, FieldStyle, Footprint, FootprintOverrides, Height, Heights,
    LibTextDefaults, LibTextPose, MountType,
};
use ticad_model::grid::{Grid, GridKind, GridList, GridObjectType};
use ticad_model::guides::{GuideLine, GuideOrientation, GuideSet, SnapPoint};
use ticad_model::group::{Generated, Group};
use ticad_model::layerdefs::{LayerPairs, NamedLayerPair, Origins, RouteLayerPairs};
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, NetGroups, Reference};
use ticad_model::numeric::LengthUnit;
use ticad_model::pad::{FabProperty, MaskPaste, Pad, SideSetting};
use ticad_model::padshape::PadShapeDef;
use ticad_model::padstack::{
    BackDrill, BackDrillCut, BackDrillStop, Dependent, Face, HoleSlot, IpcType, LayerExtra, LayerShape, Padstack, SlotShape,
    PadstackMode, PostMachining, PostMachiningMode, Protection, SideProtection, TestPoint,
    TestPointKind,
};
use ticad_model::pinpair::{PadKey, PinPair};
use ticad_model::defaults::{
    DegassingShape, DiffPairSize, LayerClassDefaults, PredefinedSizes, TextGraphicDefaults, ViaSize,
    ZoneDefaults, ZoneDegassing, ZoneFillMode, ZoneFillStyle,
};
use ticad_model::diffpair::{DiffPair, PairSource};
use ticad_model::reflect::Value;
use ticad_model::region::{BendLine, BoardRegion, RegionKind};
use ticad_model::stack::{
    LayerStack, LayerUid, ReferenceOverride, Roughness, RoughnessModel, Slab, StackKind,
    StackLayer, Stackup, UnresolvedSpan, ViaKind, ViaSpan,
};
use ticad_model::impedance_profile::{ImpedanceProfile, ProfileKind, ProfileLayer, ProfileStructure};
use ticad_model::variant::{Overlay, Variant};
use ticad_model::{Item, ItemKind, LayerId, LayerSet, NetId, Nm, Point};

/// Magic header for encoded `Op` payloads.
pub const CODEC_MAGIC: &[u8; 4] = b"TCOP";
/// Magic header for encoded commit payloads (ops + net table delta).
pub const COMMIT_CODEC_MAGIC: &[u8; 4] = b"TCOC";
/// Current canonical codec format version.
pub const CODEC_VERSION: u16 = 12;
/// Deepest nesting of `Op::Group` and of S-expression lists a payload may hold. The decoder
/// recurses, so bytes from a peer or a damaged journal must not choose the stack depth.
pub const MAX_NESTING: u32 = 32;

/// Decoded commit payload carrying operations and the commit's net-table delta.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedCommit {
    pub ops: Vec<Op>,
    pub added_nets: Vec<String>,
    pub removed_nets: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError(pub String);

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CodecError {}

fn err(msg: impl Into<String>) -> CodecError {
    CodecError(msg.into())
}

/// Encode a slice of operations into a versioned canonical byte vector.
pub fn encode_ops(ops: &[Op]) -> Result<Vec<u8>, CodecError> {
    let mut enc = Encoder::new();
    enc.raw(CODEC_MAGIC);
    CODEC_VERSION.encode(&mut enc);
    (ops.len() as u32).encode(&mut enc);
    for op in ops {
        op.encode(&mut enc);
    }
    Ok(enc.buf)
}

/// Decode a versioned canonical byte slice into operations.
pub fn decode_ops(bytes: &[u8]) -> Result<Vec<Op>, CodecError> {
    let mut dec = Decoder::new(bytes);
    let magic = dec.take(4)?;
    if magic != CODEC_MAGIC {
        return Err(err("invalid ops_codec magic"));
    }
    let ver = u16::decode(&mut dec)?;
    if ver != CODEC_VERSION {
        return Err(err(format!("unsupported ops_codec version {ver}")));
    }
    let count = u32::decode(&mut dec)? as usize;
    let mut ops = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        ops.push(Op::decode(&mut dec)?);
    }
    if dec.remaining() != 0 {
        return Err(err(format!("{} trailing bytes in ops_codec payload", dec.remaining())));
    }
    Ok(ops)
}

/// Encode a single operation into a versioned canonical byte vector.
pub fn encode_op(op: &Op) -> Result<Vec<u8>, CodecError> {
    encode_ops(std::slice::from_ref(op))
}

/// Decode a single operation from a versioned canonical byte slice.
pub fn decode_op(bytes: &[u8]) -> Result<Op, CodecError> {
    let mut ops = decode_ops(bytes)?;
    if ops.len() != 1 {
        return Err(err(format!("expected 1 op, got {}", ops.len())));
    }
    Ok(ops.remove(0))
}

/// Encode a commit's operations and net-table delta into a versioned canonical byte vector.
pub fn encode_commit(
    ops: &[Op],
    added_nets: &[String],
    removed_nets: usize,
) -> Result<Vec<u8>, CodecError> {
    let mut enc = Encoder::new();
    enc.raw(COMMIT_CODEC_MAGIC);
    CODEC_VERSION.encode(&mut enc);
    (added_nets.len() as u32).encode(&mut enc);
    for name in added_nets {
        name.encode(&mut enc);
    }
    (removed_nets as u32).encode(&mut enc);
    (ops.len() as u32).encode(&mut enc);
    for op in ops {
        op.encode(&mut enc);
    }
    Ok(enc.buf)
}

/// Decode a commit payload (accepting both `TCOC` commit payloads and legacy `TCOP` op lists).
pub fn decode_commit(bytes: &[u8]) -> Result<DecodedCommit, CodecError> {
    decode_commit_bounded(bytes, &mut { usize::MAX })
}

/// [`decode_commit`] for untrusted bytes: at most `ops_left` operations, nested ones included,
/// which is reduced by the number decoded. A `TCOP` op list is not bounded.
pub fn decode_commit_bounded(
    bytes: &[u8],
    ops_left: &mut usize,
) -> Result<DecodedCommit, CodecError> {
    let mut dec = Decoder::new(bytes);
    dec.ops_left = *ops_left;
    let magic = dec.take(4)?;
    if magic == CODEC_MAGIC {
        let ops = decode_ops(bytes)?;
        return Ok(DecodedCommit {
            ops,
            added_nets: Vec::new(),
            removed_nets: 0,
        });
    }
    if magic != COMMIT_CODEC_MAGIC {
        return Err(err("invalid ops_codec commit magic"));
    }
    let ver = u16::decode(&mut dec)?;
    if ver != CODEC_VERSION {
        return Err(err(format!("unsupported ops_codec version {ver}")));
    }
    let added_count = u32::decode(&mut dec)? as usize;
    let mut added_nets = Vec::with_capacity(added_count.min(4096));
    for _ in 0..added_count {
        added_nets.push(String::decode(&mut dec)?);
    }
    let removed_nets = u32::decode(&mut dec)? as usize;
    let ops_count = u32::decode(&mut dec)? as usize;
    let mut ops = Vec::with_capacity(ops_count.min(4096));
    for _ in 0..ops_count {
        ops.push(Op::decode(&mut dec)?);
    }
    if dec.remaining() != 0 {
        return Err(err(format!("{} trailing bytes in ops_codec payload", dec.remaining())));
    }
    *ops_left = dec.ops_left;
    Ok(DecodedCommit {
        ops,
        added_nets,
        removed_nets,
    })
}

struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
}

struct Decoder<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: u32,
    ops_left: usize,
}

impl<'a> Decoder<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0, depth: 0, ops_left: usize::MAX }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.pos.checked_add(n).ok_or_else(|| err("offset overflow"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| err("unexpected EOF in ops_codec"))?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    /// Decode a list that is one level of nesting down.
    fn nested<T: Codec>(&mut self) -> Result<Vec<T>, CodecError> {
        if self.depth == MAX_NESTING {
            return Err(err("ops_codec payload nested too deeply"));
        }
        self.depth += 1;
        let out = Vec::decode(self);
        self.depth -= 1;
        out
    }
}

trait Codec: Sized {
    fn encode(&self, enc: &mut Encoder);
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError>;
}

impl Codec for bool {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(u8::from(*self));
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(err(format!("invalid bool tag {v}"))),
        }
    }
}

impl Codec for u8 {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(*self);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        dec.u8()
    }
}

impl Codec for u16 {
    fn encode(&self, enc: &mut Encoder) {
        enc.raw(&self.to_le_bytes());
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(u16::from_le_bytes(dec.take(2)?.try_into().unwrap()))
    }
}

impl Codec for u32 {
    fn encode(&self, enc: &mut Encoder) {
        enc.raw(&self.to_le_bytes());
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(u32::from_le_bytes(dec.take(4)?.try_into().unwrap()))
    }
}

impl Codec for u64 {
    fn encode(&self, enc: &mut Encoder) {
        enc.raw(&self.to_le_bytes());
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(u64::from_le_bytes(dec.take(8)?.try_into().unwrap()))
    }
}

impl Codec for u128 {
    fn encode(&self, enc: &mut Encoder) {
        enc.raw(&self.to_le_bytes());
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(u128::from_le_bytes(dec.take(16)?.try_into().unwrap()))
    }
}

impl Codec for i64 {
    fn encode(&self, enc: &mut Encoder) {
        enc.raw(&self.to_le_bytes());
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(i64::from_le_bytes(dec.take(8)?.try_into().unwrap()))
    }
}

impl Codec for usize {
    fn encode(&self, enc: &mut Encoder) {
        (*self as u64).encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(u64::decode(dec)? as usize)
    }
}

impl Codec for f64 {
    fn encode(&self, enc: &mut Encoder) {
        // Canonicalize `-0.0` to `+0.0`. The board writer (`save::fmt_angle`, `save::fmt_ratio`,
        // `save::set_at`, and `annot::text::fmt_f`) also normalizes `-0.0` to `0`, so replay
        // produces the exact same saved bytes even if a live field held `-0.0`.
        let bits = if *self == 0.0 {
            0.0f64.to_bits()
        } else {
            self.to_bits()
        };
        bits.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(f64::from_bits(u64::decode(dec)?))
    }
}

impl Codec for String {
    fn encode(&self, enc: &mut Encoder) {
        let b = self.as_bytes();
        (b.len() as u32).encode(enc);
        enc.raw(b);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let len = u32::decode(dec)? as usize;
        let bytes = dec.take(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|e| err(format!("invalid utf-8: {e}")))
    }
}

impl<T: Codec> Codec for Option<T> {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            None => enc.u8(0),
            Some(v) => {
                enc.u8(1);
                v.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(None),
            1 => Ok(Some(T::decode(dec)?)),
            v => Err(err(format!("invalid Option tag {v}"))),
        }
    }
}

impl<T: Codec> Codec for Vec<T> {
    fn encode(&self, enc: &mut Encoder) {
        (self.len() as u32).encode(enc);
        for item in self {
            item.encode(enc);
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let len = u32::decode(dec)? as usize;
        let mut out = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            out.push(T::decode(dec)?);
        }
        Ok(out)
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
        self.1.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok((A::decode(dec)?, B::decode(dec)?))
    }
}

impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
        self.1.encode(enc);
        self.2.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok((A::decode(dec)?, B::decode(dec)?, C::decode(dec)?))
    }
}

impl<K: Codec + Ord, V: Codec> Codec for BTreeMap<K, V> {
    fn encode(&self, enc: &mut Encoder) {
        (self.len() as u32).encode(enc);
        for (k, v) in self {
            k.encode(enc);
            v.encode(enc);
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let len = u32::decode(dec)? as usize;
        let mut out = BTreeMap::new();
        for _ in 0..len {
            let k = K::decode(dec)?;
            let v = V::decode(dec)?;
            out.insert(k, v);
        }
        Ok(out)
    }
}

impl<T: Codec> Codec for Arc<T> {
    fn encode(&self, enc: &mut Encoder) {
        (**self).encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Arc::new(T::decode(dec)?))
    }
}

impl<T: Codec> Codec for Box<T> {
    fn encode(&self, enc: &mut Encoder) {
        (**self).encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Box::new(T::decode(dec)?))
    }
}

// --- Core geometry & layer primitives ---

impl Codec for Point {
    fn encode(&self, enc: &mut Encoder) {
        self.x.encode(enc);
        self.y.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Point::new(Nm::decode(dec)?, Nm::decode(dec)?))
    }
}

impl Codec for LayerId {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerId(u8::decode(dec)?))
    }
}

impl Codec for LayerSet {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerSet(u128::decode(dec)?))
    }
}

impl Codec for NetId {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(NetId(u32::decode(dec)?))
    }
}

impl Codec for LayerUid {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerUid(u32::decode(dec)?))
    }
}

// --- Op & core wrappers ---

impl Codec for FlipAxis {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            FlipAxis::LeftRight => 0,
            FlipAxis::TopBottom => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(FlipAxis::LeftRight),
            1 => Ok(FlipAxis::TopBottom),
            v => Err(err(format!("invalid FlipAxis {v}"))),
        }
    }
}

impl Codec for GroupSlot {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.index.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(GroupSlot {
            uuid: String::decode(dec)?,
            index: usize::decode(dec)?,
        })
    }
}

impl Codec for ItemKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ItemKind::Track => 0,
            ItemKind::Via => 1,
            ItemKind::Pad => 2,
            ItemKind::Footprint => 3,
            ItemKind::Zone => 4,
            ItemKind::Graphic => 5,
            ItemKind::Stackup => 6,
            ItemKind::Padstack => 7,
            ItemKind::PadShape => 8,
            ItemKind::Area => 9,
            ItemKind::Variant => 10,
            ItemKind::Group => 11,
            ItemKind::FabNote => 12,
            ItemKind::Region => 13,
            ItemKind::Text => 14,
            ItemKind::Dimension => 15,
            ItemKind::Table => 16,
            ItemKind::Barcode => 17,
            ItemKind::Leader => 18,
            ItemKind::Generated => 19,
            ItemKind::WireBond => 20,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ItemKind::Track),
            1 => Ok(ItemKind::Via),
            2 => Ok(ItemKind::Pad),
            3 => Ok(ItemKind::Footprint),
            4 => Ok(ItemKind::Zone),
            5 => Ok(ItemKind::Graphic),
            6 => Ok(ItemKind::Stackup),
            7 => Ok(ItemKind::Padstack),
            8 => Ok(ItemKind::PadShape),
            9 => Ok(ItemKind::Area),
            10 => Ok(ItemKind::Variant),
            11 => Ok(ItemKind::Group),
            12 => Ok(ItemKind::FabNote),
            13 => Ok(ItemKind::Region),
            14 => Ok(ItemKind::Text),
            15 => Ok(ItemKind::Dimension),
            16 => Ok(ItemKind::Table),
            17 => Ok(ItemKind::Barcode),
            18 => Ok(ItemKind::Leader),
            19 => Ok(ItemKind::Generated),
            20 => Ok(ItemKind::WireBond),
            v => Err(err(format!("invalid ItemKind {v}"))),
        }
    }
}

/// The byte that stands for `kind` in this codec.
pub fn item_kind_tag(kind: ItemKind) -> u8 {
    let mut enc = Encoder::new();
    kind.encode(&mut enc);
    enc.buf[0]
}

/// The kind an [`item_kind_tag`] byte stands for.
pub fn item_kind_from_tag(tag: u8) -> Result<ItemKind, CodecError> {
    ItemKind::decode(&mut Decoder::new(&[tag]))
}

impl Codec for ItemRef {
    fn encode(&self, enc: &mut Encoder) {
        self.kind.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ItemRef {
            kind: ItemKind::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for Value {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Value::Bool(v) => { enc.u8(0); v.encode(enc); }
            Value::Int(v) => { enc.u8(1); v.encode(enc); }
            Value::Float(v) => { enc.u8(2); v.encode(enc); }
            Value::Str(v) => { enc.u8(3); v.encode(enc); }
            Value::Length(v) => { enc.u8(4); v.encode(enc); }
            Value::OptLength(v) => { enc.u8(5); v.encode(enc); }
            Value::Angle(v) => { enc.u8(6); v.encode(enc); }
            Value::OptAngle(v) => { enc.u8(7); v.encode(enc); }
            Value::OptFloat(v) => { enc.u8(8); v.encode(enc); }
            Value::Point(v) => { enc.u8(9); v.encode(enc); }
            Value::Size(a, b) => { enc.u8(10); a.encode(enc); b.encode(enc); }
            Value::Net(v) => { enc.u8(11); v.encode(enc); }
            Value::Layer(v) => { enc.u8(12); v.encode(enc); }
            Value::Layers(v) => { enc.u8(13); v.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Value::Bool(bool::decode(dec)?)),
            1 => Ok(Value::Int(i64::decode(dec)?)),
            2 => Ok(Value::Float(f64::decode(dec)?)),
            3 => Ok(Value::Str(String::decode(dec)?)),
            4 => Ok(Value::Length(Nm::decode(dec)?)),
            5 => Ok(Value::OptLength(Option::<Nm>::decode(dec)?)),
            6 => Ok(Value::Angle(f64::decode(dec)?)),
            7 => Ok(Value::OptAngle(Option::<f64>::decode(dec)?)),
            8 => Ok(Value::OptFloat(Option::<f64>::decode(dec)?)),
            9 => Ok(Value::Point(Point::decode(dec)?)),
            10 => Ok(Value::Size(Nm::decode(dec)?, Nm::decode(dec)?)),
            11 => Ok(Value::Net(NetId::decode(dec)?)),
            12 => Ok(Value::Layer(LayerId::decode(dec)?)),
            13 => Ok(Value::Layers(LayerSet::decode(dec)?)),
            v => Err(err(format!("invalid reflect::Value tag {v}"))),
        }
    }
}

impl Codec for Op {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Op::AddTrack(t) => { enc.u8(0); t.encode(enc); }
            Op::RemoveTrack { uuid } => { enc.u8(1); uuid.encode(enc); }
            Op::AddVia(v) => { enc.u8(2); v.encode(enc); }
            Op::RemoveVia { uuid } => { enc.u8(3); uuid.encode(enc); }
            Op::PlaceFootprint { reference, pos, angle } => {
                enc.u8(4); reference.encode(enc); pos.encode(enc); angle.encode(enc);
            }
            Op::FlipFootprint { reference, axis } => {
                enc.u8(5); reference.encode(enc); axis.encode(enc);
            }
            Op::SetNet { uuid, net } => {
                enc.u8(6); uuid.encode(enc); net.encode(enc);
            }
            Op::SetPadNet { reference, pad, net } => {
                enc.u8(7); reference.encode(enc); pad.encode(enc); net.encode(enc);
            }
            Op::SetPadPin { reference, pad, function, pin_type } => {
                enc.u8(8); reference.encode(enc); pad.encode(enc); function.encode(enc); pin_type.encode(enc);
            }
            Op::SetPadPinAt { reference, index, function, pin_type } => {
                enc.u8(9); reference.encode(enc); index.encode(enc); function.encode(enc); pin_type.encode(enc);
            }
            Op::SetZoneFills { uuid, fills } => {
                enc.u8(10); uuid.encode(enc); fills.encode(enc);
            }
            Op::Add(item) => { enc.u8(11); item.encode(enc); }
            Op::Insert { item, parent, after, skip_unnamed, slot, group } => {
                enc.u8(12);
                item.encode(enc);
                parent.encode(enc);
                after.encode(enc);
                skip_unnamed.encode(enc);
                slot.encode(enc);
                group.encode(enc);
            }
            Op::Remove(r) => { enc.u8(13); r.encode(enc); }
            Op::Replace(item) => { enc.u8(14); item.encode(enc); }
            Op::AddPad { footprint, pad } => {
                enc.u8(15); footprint.encode(enc); pad.encode(enc);
            }
            Op::SetSetting { path, value } => {
                enc.u8(16); path.encode(enc); value.encode(enc);
            }
            Op::Group(ops) => { enc.u8(17); ops.encode(enc); }
            Op::SetNetGroups(ng) => { enc.u8(18); ng.encode(enc); }
            Op::SetPairs { diff_pairs, pin_pairs } => {
                enc.u8(19); diff_pairs.encode(enc); pin_pairs.encode(enc);
            }
            Op::SetNetclasses { classes, net_to_class } => {
                enc.u8(20);
                classes.encode(enc);
                // Canonical order: sort HashMap entries by key.
                let mut sorted: Vec<(&String, &Vec<usize>)> = net_to_class.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(b.0));
                (sorted.len() as u32).encode(enc);
                for (k, v) in sorted {
                    k.encode(enc);
                    v.encode(enc);
                }
            }
            Op::SetBoardPart(part) => { enc.u8(21); part.encode(enc); }
            Op::SetRooms(rooms) => { enc.u8(22); rooms.encode(enc); }
            Op::SetLocked { items, locked } => {
                enc.u8(23); items.encode(enc); locked.encode(enc);
            }
        }
    }

    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        dec.ops_left =
            dec.ops_left.checked_sub(1).ok_or_else(|| err("too many operations in payload"))?;
        match dec.u8()? {
            0 => Ok(Op::AddTrack(Track::decode(dec)?)),
            1 => Ok(Op::RemoveTrack { uuid: String::decode(dec)? }),
            2 => Ok(Op::AddVia(Via::decode(dec)?)),
            3 => Ok(Op::RemoveVia { uuid: String::decode(dec)? }),
            4 => Ok(Op::PlaceFootprint {
                reference: String::decode(dec)?,
                pos: Point::decode(dec)?,
                angle: f64::decode(dec)?,
            }),
            5 => Ok(Op::FlipFootprint {
                reference: String::decode(dec)?,
                axis: FlipAxis::decode(dec)?,
            }),
            6 => Ok(Op::SetNet {
                uuid: String::decode(dec)?,
                net: String::decode(dec)?,
            }),
            7 => Ok(Op::SetPadNet {
                reference: String::decode(dec)?,
                pad: String::decode(dec)?,
                net: String::decode(dec)?,
            }),
            8 => Ok(Op::SetPadPin {
                reference: String::decode(dec)?,
                pad: String::decode(dec)?,
                function: Option::<String>::decode(dec)?,
                pin_type: Option::<String>::decode(dec)?,
            }),
            9 => Ok(Op::SetPadPinAt {
                reference: String::decode(dec)?,
                index: usize::decode(dec)?,
                function: Option::<String>::decode(dec)?,
                pin_type: Option::<String>::decode(dec)?,
            }),
            10 => Ok(Op::SetZoneFills {
                uuid: String::decode(dec)?,
                fills: Arc::decode(dec)?,
            }),
            11 => Ok(Op::Add(Item::decode(dec)?)),
            12 => Ok(Op::Insert {
                item: Item::decode(dec)?,
                parent: Option::<String>::decode(dec)?,
                after: Option::<String>::decode(dec)?,
                skip_unnamed: usize::decode(dec)?,
                slot: Option::<u32>::decode(dec)?,
                group: Option::<GroupSlot>::decode(dec)?,
            }),
            13 => Ok(Op::Remove(ItemRef::decode(dec)?)),
            14 => Ok(Op::Replace(Item::decode(dec)?)),
            15 => Ok(Op::AddPad {
                footprint: String::decode(dec)?,
                pad: Pad::decode(dec)?,
            }),
            16 => Ok(Op::SetSetting {
                path: String::decode(dec)?,
                value: Value::decode(dec)?,
            }),
            17 => Ok(Op::Group(dec.nested()?)),
            18 => Ok(Op::SetNetGroups(NetGroups::decode(dec)?)),
            19 => Ok(Op::SetPairs {
                diff_pairs: Vec::<DiffPair>::decode(dec)?,
                pin_pairs: Vec::<PinPair>::decode(dec)?,
            }),
            20 => {
                let classes = Vec::<NetClass>::decode(dec)?;
                let len = u32::decode(dec)? as usize;
                let mut net_to_class = HashMap::with_capacity(len.min(4096));
                for _ in 0..len {
                    let k = String::decode(dec)?;
                    let v = Vec::<usize>::decode(dec)?;
                    net_to_class.insert(k, v);
                }
                Ok(Op::SetNetclasses { classes, net_to_class })
            }
            21 => Ok(Op::SetBoardPart(BoardPart::decode(dec)?)),
            22 => Ok(Op::SetRooms(BTreeMap::<String, RoomBinding>::decode(dec)?)),
            23 => Ok(Op::SetLocked {
                items: Vec::<ItemRef>::decode(dec)?,
                locked: bool::decode(dec)?,
            }),
            v => Err(err(format!("invalid Op tag {v}"))),
        }
    }
}

impl Codec for ticad_model::swap_log::SwapKind {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            ticad_model::swap_log::SwapKind::Pin { pin_a, pin_b, net_a, net_b } => {
                enc.u8(0);
                pin_a.encode(enc);
                pin_b.encode(enc);
                net_a.encode(enc);
                net_b.encode(enc);
            }
            ticad_model::swap_log::SwapKind::Gate { gate_a, gate_b, pins } => {
                enc.u8(1);
                gate_a.encode(enc);
                gate_b.encode(enc);
                pins.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ticad_model::swap_log::SwapKind::Pin {
                pin_a: String::decode(dec)?,
                pin_b: String::decode(dec)?,
                net_a: String::decode(dec)?,
                net_b: String::decode(dec)?,
            }),
            1 => Ok(ticad_model::swap_log::SwapKind::Gate {
                gate_a: String::decode(dec)?,
                gate_b: String::decode(dec)?,
                pins: Vec::<(String, String)>::decode(dec)?,
            }),
            v => Err(err(format!("invalid SwapKind tag {v}"))),
        }
    }
}

impl Codec for ticad_model::swap_log::SwapLogEntry {
    fn encode(&self, enc: &mut Encoder) {
        self.symbol_path.encode(enc);
        self.reference.encode(enc);
        self.kind.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ticad_model::swap_log::SwapLogEntry {
            symbol_path: String::decode(dec)?,
            reference: String::decode(dec)?,
            kind: ticad_model::swap_log::SwapKind::decode(dec)?,
        })
    }
}

impl Codec for BoardPart {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            BoardPart::Stack(s) => { enc.u8(0); s.encode(enc); }
            BoardPart::Fab(f) => { enc.u8(1); f.encode(enc); }
            BoardPart::Layers(l) => { enc.u8(2); l.encode(enc); }
            BoardPart::BendLines(b) => { enc.u8(3); b.encode(enc); }
            BoardPart::LayerPairs(p) => { enc.u8(4); p.encode(enc); }
            BoardPart::Origins(o) => { enc.u8(5); o.encode(enc); }
            BoardPart::Grids(g) => { enc.u8(6); g.encode(enc); }
            BoardPart::Sizes(s) => { enc.u8(7); s.encode(enc); }
            BoardPart::TextGraphicDefaults(d) => { enc.u8(8); d.encode(enc); }
            BoardPart::ZoneCutouts(c) => { enc.u8(9); c.encode(enc); }
            BoardPart::SwapLog(l) => { enc.u8(10); l.encode(enc); }
            BoardPart::ZoneDefaults(d) => { enc.u8(11); d.encode(enc); }
            BoardPart::ZoneFillStyles(s) => { enc.u8(12); s.encode(enc); }
            BoardPart::LibTexts(t) => { enc.u8(13); t.encode(enc); }
            BoardPart::RouteLayerPairs(p) => { enc.u8(14); p.encode(enc); }
            BoardPart::Waivers(w) => { enc.u8(15); w.encode(enc); }
            BoardPart::ZoneDegassing(d) => { enc.u8(16); d.encode(enc); }
            BoardPart::Guides(g) => { enc.u8(17); g.encode(enc); }
            BoardPart::ViaStructures(v) => { enc.u8(18); v.encode(enc); }
            BoardPart::NeverMoved(n) => {
                enc.u8(19);
                n.iter().cloned().collect::<Vec<String>>().encode(enc);
            }
            BoardPart::Bundles(v) => { enc.u8(20); ticad_model::bundle::to_value(v).encode().encode(enc); }
            BoardPart::MechanicalOwner(m) => {
                enc.u8(21);
                m.iter().cloned().collect::<Vec<String>>().encode(enc);
            }
            BoardPart::FootprintNodes(n) => { enc.u8(22); n.encode(enc); }
            BoardPart::ModelPaths(m) => { enc.u8(23); m.encode(enc); }
            BoardPart::ModelPoses(m) => { enc.u8(24); m.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(BoardPart::Stack(Box::decode(dec)?)),
            1 => Ok(BoardPart::Fab(FabParams::decode(dec)?)),
            2 => Ok(BoardPart::Layers(Vec::<LayerDef>::decode(dec)?)),
            3 => Ok(BoardPart::BendLines(Vec::<BendLine>::decode(dec)?)),
            4 => Ok(BoardPart::LayerPairs(LayerPairs::decode(dec)?)),
            5 => Ok(BoardPart::Origins(Origins::decode(dec)?)),
            6 => Ok(BoardPart::Grids(GridList::decode(dec)?)),
            7 => Ok(BoardPart::Sizes(PredefinedSizes::decode(dec)?)),
            8 => Ok(BoardPart::TextGraphicDefaults(TextGraphicDefaults::decode(dec)?)),
            9 => Ok(BoardPart::ZoneCutouts(BTreeMap::<String, Vec<(LayerId, Vec<Point>)>>::decode(dec)?)),
            10 => Ok(BoardPart::SwapLog(Vec::<ticad_model::swap_log::SwapLogEntry>::decode(dec)?)),
            11 => Ok(BoardPart::ZoneDefaults(ZoneDefaults::decode(dec)?)),
            12 => Ok(BoardPart::ZoneFillStyles(BTreeMap::<String, ZoneFillStyle>::decode(dec)?)),
            13 => Ok(BoardPart::LibTexts(BTreeMap::<String, LibTextDefaults>::decode(dec)?)),
            14 => Ok(BoardPart::RouteLayerPairs(RouteLayerPairs::decode(dec)?)),
            15 => Ok(BoardPart::Waivers(String::decode(dec)?)),
            16 => Ok(BoardPart::ZoneDegassing(BTreeMap::<String, ZoneDegassing>::decode(dec)?)),
            17 => Ok(BoardPart::Guides(GuideSet::decode(dec)?)),
            18 => Ok(BoardPart::ViaStructures(ticad_model::via_structure::ViaStructureSet::decode(dec)?)),
            19 => Ok(BoardPart::NeverMoved(Vec::<String>::decode(dec)?.into_iter().collect())),
            20 => {
                let s = String::decode(dec)?;
                let bundles = ticad_model::ext::Value::decode(&s).as_ref().and_then(ticad_model::bundle::from_value);
                Ok(BoardPart::Bundles(bundles.ok_or_else(|| err("invalid bundles value"))?))
            }
            21 => Ok(BoardPart::MechanicalOwner(Vec::<String>::decode(dec)?.into_iter().collect())),
            22 => Ok(BoardPart::FootprintNodes(BTreeMap::<String, String>::decode(dec)?)),
            23 => Ok(BoardPart::ModelPaths(BTreeMap::<String, Vec<String>>::decode(dec)?)),
            24 => Ok(BoardPart::ModelPoses(BTreeMap::<String, Vec<ModelPose>>::decode(dec)?)),
            v => Err(err(format!("invalid BoardPart tag {v}"))),
        }
    }
}

impl Codec for ModelPose {
    fn encode(&self, enc: &mut Encoder) {
        self.offset.iter().for_each(|v| v.encode(enc));
        self.rotation.iter().chain(&self.scale).for_each(|v| v.encode(enc));
        self.opacity.encode(enc);
        self.visible.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ModelPose {
            offset: [i64::decode(dec)?, i64::decode(dec)?, i64::decode(dec)?],
            rotation: [f64::decode(dec)?, f64::decode(dec)?, f64::decode(dec)?],
            scale: [f64::decode(dec)?, f64::decode(dec)?, f64::decode(dec)?],
            opacity: f64::decode(dec)?,
            visible: bool::decode(dec)?,
        })
    }
}

impl Codec for LibTextPose {
    fn encode(&self, enc: &mut Encoder) {
        self.layer.encode(enc);
        self.position.encode(enc);
        self.size.encode(enc);
        self.style.encode(enc);
        self.visible.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            layer: LayerId::decode(dec)?,
            position: Point::decode(dec)?,
            size: <(Nm, Nm)>::decode(dec)?,
            style: FieldStyle::decode(dec)?,
            visible: bool::decode(dec)?,
        })
    }
}

impl Codec for LibTextDefaults {
    fn encode(&self, enc: &mut Encoder) {
        self.reference.encode(enc);
        self.value.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            reference: Option::<LibTextPose>::decode(dec)?,
            value: Option::<LibTextPose>::decode(dec)?,
        })
    }
}

impl Codec for Item {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Item::Track(v) => { enc.u8(0); v.encode(enc); }
            Item::Via(v) => { enc.u8(1); v.encode(enc); }
            Item::Pad(v) => { enc.u8(2); v.encode(enc); }
            Item::Footprint(v) => { enc.u8(3); v.encode(enc); }
            Item::Zone(v) => { enc.u8(4); v.encode(enc); }
            Item::Graphic(v) => { enc.u8(5); v.encode(enc); }
            Item::Stackup(v) => { enc.u8(6); v.encode(enc); }
            Item::Padstack(v) => { enc.u8(7); v.encode(enc); }
            Item::PadShape(v) => { enc.u8(8); v.encode(enc); }
            Item::Area(v) => { enc.u8(9); v.encode(enc); }
            Item::Variant(v) => { enc.u8(10); v.encode(enc); }
            Item::Group(v) => { enc.u8(11); v.encode(enc); }
            Item::FabNote(v) => { enc.u8(12); v.encode(enc); }
            Item::Region(v) => { enc.u8(13); v.encode(enc); }
            Item::Text(v) => { enc.u8(14); v.encode(enc); }
            Item::Dimension(v) => { enc.u8(15); v.encode(enc); }
            Item::Table(v) => { enc.u8(16); v.encode(enc); }
            Item::Barcode(v) => { enc.u8(17); v.encode(enc); }
            Item::Leader(v) => { enc.u8(18); v.encode(enc); }
            Item::Generated(v) => { enc.u8(19); v.encode(enc); }
            Item::WireBond(v) => { enc.u8(20); v.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Item::Track(Track::decode(dec)?)),
            1 => Ok(Item::Via(Via::decode(dec)?)),
            2 => Ok(Item::Pad(Pad::decode(dec)?)),
            3 => Ok(Item::Footprint(Footprint::decode(dec)?)),
            4 => Ok(Item::Zone(Zone::decode(dec)?)),
            5 => Ok(Item::Graphic(Graphic::decode(dec)?)),
            6 => Ok(Item::Stackup(Stackup::decode(dec)?)),
            7 => Ok(Item::Padstack(Padstack::decode(dec)?)),
            8 => Ok(Item::PadShape(PadShapeDef::decode(dec)?)),
            9 => Ok(Item::Area(Area::decode(dec)?)),
            10 => Ok(Item::Variant(Variant::decode(dec)?)),
            11 => Ok(Item::Group(Group::decode(dec)?)),
            12 => Ok(Item::FabNote(FabNote::decode(dec)?)),
            13 => Ok(Item::Region(BoardRegion::decode(dec)?)),
            14 => Ok(Item::Text(TextItem::decode(dec)?)),
            15 => Ok(Item::Dimension(Dimension::decode(dec)?)),
            16 => Ok(Item::Table(Table::decode(dec)?)),
            17 => Ok(Item::Barcode(Barcode::decode(dec)?)),
            18 => Ok(Item::Leader(Leader::decode(dec)?)),
            19 => Ok(Item::Generated(Generated::decode(dec)?)),
            20 => Ok(Item::WireBond(ticad_model::wire_bond::WireBond::decode(dec)?)),
            v => Err(err(format!("invalid Item tag {v}"))),
        }
    }
}

// --- Board items & supporting structs ---

impl Codec for TrackGeom {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            TrackGeom::Segment { a, b } => { enc.u8(0); a.encode(enc); b.encode(enc); }
            TrackGeom::Arc { start, mid, end } => {
                enc.u8(1); start.encode(enc); mid.encode(enc); end.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(TrackGeom::Segment { a: Point::decode(dec)?, b: Point::decode(dec)? }),
            1 => Ok(TrackGeom::Arc { start: Point::decode(dec)?, mid: Point::decode(dec)?, end: Point::decode(dec)? }),
            v => Err(err(format!("invalid TrackGeom {v}"))),
        }
    }
}

impl Codec for Track {
    fn encode(&self, enc: &mut Encoder) {
        self.geom.encode(enc);
        self.width.encode(enc);
        self.layer.encode(enc);
        self.net.encode(enc);
        self.locked.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Track {
            geom: TrackGeom::decode(dec)?,
            width: Nm::decode(dec)?,
            layer: LayerId::decode(dec)?,
            net: NetId::decode(dec)?,
            locked: bool::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for UnusedLayers {
    fn encode(&self, enc: &mut Encoder) {
        self.remove.encode(enc);
        self.keep_end_layers.encode(enc);
        self.zone_connections.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(UnusedLayers {
            remove: bool::decode(dec)?,
            keep_end_layers: bool::decode(dec)?,
            zone_connections: LayerSet::decode(dec)?,
        })
    }
}

impl Codec for DrillInfo {
    fn encode(&self, enc: &mut Encoder) {
        self.tolerance.encode(enc);
        self.symbol.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(DrillInfo {
            tolerance: Option::decode(dec)?,
            symbol: String::decode(dec)?,
        })
    }
}

impl Codec for Via {
    fn encode(&self, enc: &mut Encoder) {
        self.pos.encode(enc);
        self.size.encode(enc);
        self.drill.encode(enc);
        self.layers.encode(enc);
        self.net.encode(enc);
        self.locked.encode(enc);
        self.unused.encode(enc);
        self.padstack.encode(enc);
        self.uuid.encode(enc);
        self.drill_info.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Via {
            pos: Point::decode(dec)?,
            size: Nm::decode(dec)?,
            drill: Nm::decode(dec)?,
            layers: <(LayerId, LayerId)>::decode(dec)?,
            net: NetId::decode(dec)?,
            locked: bool::decode(dec)?,
            unused: UnusedLayers::decode(dec)?,
            padstack: Padstack::decode(dec)?,
            uuid: String::decode(dec)?,
            drill_info: DrillInfo::decode(dec)?,
        })
    }
}

impl Codec for PadKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            PadKind::Smd => 0,
            PadKind::ThruHole => 1,
            PadKind::NpThruHole => 2,
            PadKind::Connect => 3,
            PadKind::Aperture => 4,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(PadKind::Smd),
            1 => Ok(PadKind::ThruHole),
            2 => Ok(PadKind::NpThruHole),
            3 => Ok(PadKind::Connect),
            4 => Ok(PadKind::Aperture),
            v => Err(err(format!("invalid PadKind {v}"))),
        }
    }
}

impl Codec for PadShape {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            PadShape::Circle => enc.u8(0),
            PadShape::Rect => enc.u8(1),
            PadShape::Oval => enc.u8(2),
            PadShape::RoundRect { rratio } => { enc.u8(3); rratio.encode(enc); }
            PadShape::RoundRectAbs { radius } => { enc.u8(7); radius.encode(enc); }
            PadShape::Trapezoid { delta } => { enc.u8(4); delta.encode(enc); }
            PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
                enc.u8(5); rratio.encode(enc); chamfer_ratio.encode(enc); corners.encode(enc);
            }
            PadShape::Custom { anchor_circle, prims } => {
                enc.u8(6); anchor_circle.encode(enc); prims.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(PadShape::Circle),
            1 => Ok(PadShape::Rect),
            2 => Ok(PadShape::Oval),
            3 => Ok(PadShape::RoundRect { rratio: f64::decode(dec)? }),
            4 => Ok(PadShape::Trapezoid { delta: Point::decode(dec)? }),
            5 => Ok(PadShape::ChamferedRect {
                rratio: f64::decode(dec)?,
                chamfer_ratio: f64::decode(dec)?,
                corners: u8::decode(dec)?,
            }),
            6 => Ok(PadShape::Custom {
                anchor_circle: bool::decode(dec)?,
                prims: Vec::<Graphic>::decode(dec)?,
            }),
            7 => Ok(PadShape::RoundRectAbs { radius: Nm::decode(dec)? }),
            v => Err(err(format!("invalid PadShape {v}"))),
        }
    }
}

impl Codec for Drill {
    fn encode(&self, enc: &mut Encoder) {
        self.size.encode(enc);
        self.offset.encode(enc);
        self.info.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Drill {
            size: <(Nm, Nm)>::decode(dec)?,
            offset: Point::decode(dec)?,
            info: DrillInfo::decode(dec)?,
        })
    }
}

impl Codec for SideSetting {
    fn encode(&self, enc: &mut Encoder) {
        self.front.encode(enc);
        self.back.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(SideSetting {
            front: Option::decode(dec)?,
            back: Option::decode(dec)?,
        })
    }
}

impl Codec for MaskPaste {
    fn encode(&self, enc: &mut Encoder) {
        self.paste_margin.encode(enc);
        self.paste_ratio.encode(enc);
        self.mask_on.encode(enc);
        self.paste_on.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(MaskPaste {
            paste_margin: Option::decode(dec)?,
            paste_ratio: Option::decode(dec)?,
            mask_on: SideSetting::decode(dec)?,
            paste_on: SideSetting::decode(dec)?,
        })
    }
}

impl Codec for ZoneConnection {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ZoneConnection::Thermal => 0,
            ZoneConnection::Full => 1,
            ZoneConnection::None => 2,
            ZoneConnection::ThtThermal => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ZoneConnection::Thermal),
            1 => Ok(ZoneConnection::Full),
            2 => Ok(ZoneConnection::None),
            3 => Ok(ZoneConnection::ThtThermal),
            v => Err(err(format!("invalid ZoneConnection {v}"))),
        }
    }
}

impl Codec for FabProperty {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            FabProperty::None => 0,
            FabProperty::Bga => 1,
            FabProperty::GlobalFiducial => 2,
            FabProperty::LocalFiducial => 3,
            FabProperty::TestPoint => 4,
            FabProperty::Heatsink => 5,
            FabProperty::Castellated => 6,
            FabProperty::Mechanical => 7,
            FabProperty::PressFit => 8,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(FabProperty::None),
            1 => Ok(FabProperty::Bga),
            2 => Ok(FabProperty::GlobalFiducial),
            3 => Ok(FabProperty::LocalFiducial),
            4 => Ok(FabProperty::TestPoint),
            5 => Ok(FabProperty::Heatsink),
            6 => Ok(FabProperty::Castellated),
            7 => Ok(FabProperty::Mechanical),
            8 => Ok(FabProperty::PressFit),
            v => Err(err(format!("invalid FabProperty {v}"))),
        }
    }
}

impl Codec for Pad {
    fn encode(&self, enc: &mut Encoder) {
        self.number.encode(enc);
        self.kind.encode(enc);
        self.shape.encode(enc);
        self.pos.encode(enc);
        self.angle.encode(enc);
        self.size.encode(enc);
        self.drill.encode(enc);
        self.layers.encode(enc);
        self.net.encode(enc);
        self.clearance.encode(enc);
        self.mask_margin.encode(enc);
        self.mask_paste.encode(enc);
        self.unused.encode(enc);
        self.padstack.encode(enc);
        self.zone_connect.encode(enc);
        self.thermal_gap.encode(enc);
        self.thermal_bridge_width.encode(enc);
        self.thermal_bridge_angle.encode(enc);
        self.pin_function.encode(enc);
        self.pin_type.encode(enc);
        self.pad_to_die.encode(enc);
        self.pad_to_die_delay.encode(enc);
        self.fab_property.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Pad {
            number: String::decode(dec)?,
            kind: PadKind::decode(dec)?,
            shape: PadShape::decode(dec)?,
            pos: Point::decode(dec)?,
            angle: f64::decode(dec)?,
            size: <(Nm, Nm)>::decode(dec)?,
            drill: Option::decode(dec)?,
            layers: LayerSet::decode(dec)?,
            net: NetId::decode(dec)?,
            clearance: Option::decode(dec)?,
            mask_margin: Option::decode(dec)?,
            mask_paste: MaskPaste::decode(dec)?,
            unused: UnusedLayers::decode(dec)?,
            padstack: Padstack::decode(dec)?,
            zone_connect: Option::decode(dec)?,
            thermal_gap: Option::decode(dec)?,
            thermal_bridge_width: Option::decode(dec)?,
            thermal_bridge_angle: Option::decode(dec)?,
            pin_function: Option::decode(dec)?,
            pin_type: Option::decode(dec)?,
            pad_to_die: Option::decode(dec)?,
            pad_to_die_delay: Option::decode(dec)?,
            fab_property: FabProperty::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for Shape {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Shape::Segment { a, b } => { enc.u8(0); a.encode(enc); b.encode(enc); }
            Shape::Rect { a, b } => { enc.u8(1); a.encode(enc); b.encode(enc); }
            Shape::Circle { center, radius } => { enc.u8(2); center.encode(enc); radius.encode(enc); }
            Shape::Arc { start, mid, end } => { enc.u8(3); start.encode(enc); mid.encode(enc); end.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Shape::Segment { a: Point::decode(dec)?, b: Point::decode(dec)? }),
            1 => Ok(Shape::Rect { a: Point::decode(dec)?, b: Point::decode(dec)? }),
            2 => Ok(Shape::Circle { center: Point::decode(dec)?, radius: Nm::decode(dec)? }),
            3 => Ok(Shape::Arc { start: Point::decode(dec)?, mid: Point::decode(dec)?, end: Point::decode(dec)? }),
            v => Err(err(format!("invalid Shape {v}"))),
        }
    }
}

impl Codec for GraphicGeom {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            GraphicGeom::Simple(s) => { enc.u8(0); s.encode(enc); }
            GraphicGeom::Poly(pts) => { enc.u8(1); pts.encode(enc); }
            GraphicGeom::Text { item, face } => {
                enc.u8(2); item.encode(enc); face.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(GraphicGeom::Simple(Shape::decode(dec)?)),
            1 => Ok(GraphicGeom::Poly(Vec::<Point>::decode(dec)?)),
            2 => Ok(GraphicGeom::Text {
                item: TextItem::decode(dec)?,
                face: Option::decode(dec)?,
            }),
            v => Err(err(format!("invalid GraphicGeom {v}"))),
        }
    }
}

impl Codec for Graphic {
    fn encode(&self, enc: &mut Encoder) {
        self.geom.encode(enc);
        self.layer.encode(enc);
        self.width.encode(enc);
        self.filled.encode(enc);
        self.net.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Graphic {
            geom: GraphicGeom::decode(dec)?,
            layer: LayerId::decode(dec)?,
            width: Nm::decode(dec)?,
            filled: bool::decode(dec)?,
            net: NetId::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for Keepout {
    fn encode(&self, enc: &mut Encoder) {
        self.tracks.encode(enc);
        self.vias.encode(enc);
        self.pads.encode(enc);
        self.copperpour.encode(enc);
        self.footprints.encode(enc);
        self.keep_in.encode(enc);
        self.height.encode(enc);
        self.stencil.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Keepout {
            tracks: bool::decode(dec)?,
            vias: bool::decode(dec)?,
            pads: bool::decode(dec)?,
            copperpour: bool::decode(dec)?,
            footprints: bool::decode(dec)?,
            keep_in: Option::decode(dec)?,
            height: Option::decode(dec)?,
            stencil: Option::decode(dec)?,
        })
    }
}

impl Codec for Zone {
    fn encode(&self, enc: &mut Encoder) {
        self.net.encode(enc);
        self.layers.encode(enc);
        self.name.encode(enc);
        self.priority.encode(enc);
        self.outline.encode(enc);
        self.fills.encode(enc);
        self.clearance.encode(enc);
        self.min_thickness.encode(enc);
        self.thermal_gap.encode(enc);
        self.thermal_bridge_width.encode(enc);
        self.keepout.encode(enc);
        self.pad_connection.encode(enc);
        self.island_removal.encode(enc);
        self.min_island_area.encode(enc);
        self.filled.encode(enc);
        self.teardrop.encode(enc);
        self.smoothing.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Zone {
            net: NetId::decode(dec)?,
            layers: LayerSet::decode(dec)?,
            name: String::decode(dec)?,
            priority: u32::decode(dec)?,
            outline: Vec::decode(dec)?,
            fills: Arc::decode(dec)?,
            clearance: Nm::decode(dec)?,
            min_thickness: Nm::decode(dec)?,
            thermal_gap: Nm::decode(dec)?,
            thermal_bridge_width: Nm::decode(dec)?,
            keepout: Option::decode(dec)?,
            pad_connection: ZoneConnection::decode(dec)?,
            island_removal: u8::decode(dec)?,
            min_island_area: f64::decode(dec)?,
            filled: bool::decode(dec)?,
            teardrop: bool::decode(dec)?,
            smoothing: Option::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for MountType {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            MountType::Smd => 0,
            MountType::ThroughHole => 1,
            MountType::Other => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(MountType::Smd),
            1 => Ok(MountType::ThroughHole),
            2 => Ok(MountType::Other),
            v => Err(err(format!("invalid MountType {v}"))),
        }
    }
}

impl Codec for Attrs {
    fn encode(&self, enc: &mut Encoder) {
        self.mount.encode(enc);
        self.exclude_from_pos_files.encode(enc);
        self.exclude_from_bom.encode(enc);
        self.board_only.encode(enc);
        self.dnp.encode(enc);
        self.allow_missing_courtyard.encode(enc);
        self.allow_soldermask_bridges.encode(enc);
        self.unknown.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Attrs {
            mount: MountType::decode(dec)?,
            exclude_from_pos_files: bool::decode(dec)?,
            exclude_from_bom: bool::decode(dec)?,
            board_only: bool::decode(dec)?,
            dnp: bool::decode(dec)?,
            allow_missing_courtyard: bool::decode(dec)?,
            allow_soldermask_bridges: bool::decode(dec)?,
            unknown: Vec::decode(dec)?,
        })
    }
}

impl Codec for FieldStyle {
    fn encode(&self, enc: &mut Encoder) {
        self.thickness.encode(enc);
        self.bold.encode(enc);
        self.italic.encode(enc);
        self.mirror.encode(enc);
        self.justify.encode(enc);
        self.angle.encode(enc);
        self.face.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(FieldStyle {
            thickness: Nm::decode(dec)?,
            bold: bool::decode(dec)?,
            italic: bool::decode(dec)?,
            mirror: bool::decode(dec)?,
            justify: String::decode(dec)?,
            angle: f64::decode(dec)?,
            face: Option::<String>::decode(dec)?,
        })
    }
}

impl Codec for Field {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.text.encode(enc);
        self.layer.encode(enc);
        self.position.encode(enc);
        self.size.encode(enc);
        self.style.encode(enc);
        self.visible.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Field {
            name: String::decode(dec)?,
            text: String::decode(dec)?,
            layer: LayerId::decode(dec)?,
            position: Point::decode(dec)?,
            size: <(Nm, Nm)>::decode(dec)?,
            style: FieldStyle::decode(dec)?,
            visible: bool::decode(dec)?,
        })
    }
}

impl Codec for Height {
    fn encode(&self, enc: &mut Encoder) {
        self.min.encode(enc);
        self.max.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Height {
            min: Nm::decode(dec)?,
            max: Nm::decode(dec)?,
        })
    }
}

impl Codec for Heights {
    fn encode(&self, enc: &mut Encoder) {
        self.footprint.encode(enc);
        self.regions.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Heights {
            footprint: Option::decode(dec)?,
            regions: BTreeMap::decode(dec)?,
        })
    }
}

impl Codec for FootprintOverrides {
    fn encode(&self, enc: &mut Encoder) {
        self.clearance.encode(enc);
        self.mask_margin.encode(enc);
        self.paste_margin.encode(enc);
        self.zone_connect.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(FootprintOverrides {
            clearance: Option::decode(dec)?,
            mask_margin: Option::decode(dec)?,
            paste_margin: Option::decode(dec)?,
            zone_connect: Option::decode(dec)?,
        })
    }
}

impl Codec for EmbedOrientation {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            EmbedOrientation::Up => 0,
            EmbedOrientation::Down => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(EmbedOrientation::Up),
            1 => Ok(EmbedOrientation::Down),
            v => Err(CodecError(format!("bad EmbedOrientation tag {v}"))),
        }
    }
}

impl Codec for Footprint {
    fn encode(&self, enc: &mut Encoder) {
        self.lib_id.encode(enc);
        self.reference.encode(enc);
        self.value.encode(enc);
        self.pos.encode(enc);
        self.angle.encode(enc);
        self.layer.encode(enc);
        self.locked.encode(enc);
        self.pads.encode(enc);
        self.graphics.encode(enc);
        self.barcodes.encode(enc);
        self.mask_paste.encode(enc);
        self.zones.encode(enc);
        self.private_layers.encode(enc);
        self.net_tie_groups.encode(enc);
        self.jumper_groups.encode(enc);
        self.attrs.encode(enc);
        self.description.encode(enc);
        self.keywords.encode(enc);
        self.datasheet.encode(enc);
        self.fields.encode(enc);
        self.component_class.encode(enc);
        self.heights.encode(enc);
        self.embed_orientation.encode(enc);
        self.overrides.encode(enc);
        self.sheet_path.encode(enc);
        self.symbol_path.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Footprint {
            lib_id: String::decode(dec)?,
            reference: String::decode(dec)?,
            value: String::decode(dec)?,
            pos: Point::decode(dec)?,
            angle: f64::decode(dec)?,
            layer: LayerId::decode(dec)?,
            locked: bool::decode(dec)?,
            pads: Vec::decode(dec)?,
            graphics: Vec::decode(dec)?,
            barcodes: Vec::decode(dec)?,
            mask_paste: MaskPaste::decode(dec)?,
            zones: Vec::decode(dec)?,
            private_layers: Vec::decode(dec)?,
            net_tie_groups: Vec::decode(dec)?,
            jumper_groups: Vec::decode(dec)?,
            attrs: Attrs::decode(dec)?,
            description: String::decode(dec)?,
            keywords: String::decode(dec)?,
            datasheet: String::decode(dec)?,
            fields: Vec::decode(dec)?,
            component_class: Vec::decode(dec)?,
            heights: Heights::decode(dec)?,
            embed_orientation: Option::decode(dec)?,
            overrides: FootprintOverrides::decode(dec)?,
            sheet_path: String::decode(dec)?,
            symbol_path: String::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

// --- Stackup, Padstack, PadShape, Area, Variant, Group, Fab, Region ---

impl Codec for Stackup {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Stackup { uuid: String::decode(dec)? })
    }
}

impl Codec for PadstackMode {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            PadstackMode::Normal => 0,
            PadstackMode::FrontInnerBack => 1,
            PadstackMode::Custom => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(PadstackMode::Normal),
            1 => Ok(PadstackMode::FrontInnerBack),
            2 => Ok(PadstackMode::Custom),
            v => Err(err(format!("invalid PadstackMode {v}"))),
        }
    }
}

impl Codec for LayerShape {
    fn encode(&self, enc: &mut Encoder) {
        self.shape.encode(enc);
        self.size.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerShape {
            shape: PadShape::decode(dec)?,
            size: <(Nm, Nm)>::decode(dec)?,
        })
    }
}

impl Codec for LayerExtra {
    fn encode(&self, enc: &mut Encoder) {
        self.anti_pad.encode(enc);
        self.thermal.encode(enc);
        self.keepout.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerExtra {
            anti_pad: Option::decode(dec)?,
            thermal: Option::decode(dec)?,
            keepout: Option::decode(dec)?,
        })
    }
}

impl Codec for Face {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            Face::Top => 0,
            Face::Bottom => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Face::Top),
            1 => Ok(Face::Bottom),
            v => Err(err(format!("invalid Face {v}"))),
        }
    }
}

impl Codec for BackDrillStop {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            BackDrillStop::Layer(l) => { enc.u8(0); l.encode(enc); }
            BackDrillStop::Stub(d) => { enc.u8(1); d.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(BackDrillStop::Layer(LayerUid::decode(dec)?)),
            1 => Ok(BackDrillStop::Stub(Nm::decode(dec)?)),
            v => Err(err(format!("invalid BackDrillStop {v}"))),
        }
    }
}

impl Codec for BackDrillCut {
    fn encode(&self, enc: &mut Encoder) {
        self.stop.encode(enc);
        self.size.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(BackDrillCut {
            stop: BackDrillStop::decode(dec)?,
            size: Nm::decode(dec)?,
        })
    }
}

impl Codec for BackDrill {
    fn encode(&self, enc: &mut Encoder) {
        self.top.encode(enc);
        self.bottom.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(BackDrill {
            top: Option::decode(dec)?,
            bottom: Option::decode(dec)?,
        })
    }
}

impl Codec for PostMachiningMode {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            PostMachiningMode::Counterbore => 0,
            PostMachiningMode::Countersink => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(PostMachiningMode::Counterbore),
            1 => Ok(PostMachiningMode::Countersink),
            v => Err(err(format!("invalid PostMachiningMode {v}"))),
        }
    }
}

impl Codec for PostMachining {
    fn encode(&self, enc: &mut Encoder) {
        self.face.encode(enc);
        self.mode.encode(enc);
        self.size.encode(enc);
        self.depth.encode(enc);
        self.angle.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(PostMachining {
            face: Face::decode(dec)?,
            mode: PostMachiningMode::decode(dec)?,
            size: Nm::decode(dec)?,
            depth: Nm::decode(dec)?,
            angle: f64::decode(dec)?,
        })
    }
}

impl Codec for SideProtection {
    fn encode(&self, enc: &mut Encoder) {
        self.open.encode(enc);
        self.covered.encode(enc);
        self.plugged.encode(enc);
        self.filled.encode(enc);
        self.capped.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(SideProtection {
            open: bool::decode(dec)?,
            covered: bool::decode(dec)?,
            plugged: bool::decode(dec)?,
            filled: bool::decode(dec)?,
            capped: bool::decode(dec)?,
        })
    }
}

impl Codec for Protection {
    fn encode(&self, enc: &mut Encoder) {
        self.top.encode(enc);
        self.bottom.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Protection {
            top: Option::decode(dec)?,
            bottom: Option::decode(dec)?,
        })
    }
}

impl Codec for IpcType {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            IpcType::I => 0,
            IpcType::II => 1,
            IpcType::III => 2,
            IpcType::IV => 3,
            IpcType::V => 4,
            IpcType::VI => 5,
            IpcType::VII => 6,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(IpcType::I),
            1 => Ok(IpcType::II),
            2 => Ok(IpcType::III),
            3 => Ok(IpcType::IV),
            4 => Ok(IpcType::V),
            5 => Ok(IpcType::VI),
            6 => Ok(IpcType::VII),
            v => Err(err(format!("invalid IpcType {v}"))),
        }
    }
}

impl Codec for TestPointKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            TestPointKind::Fabrication => 0,
            TestPointKind::Assembly => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(TestPointKind::Fabrication),
            1 => Ok(TestPointKind::Assembly),
            v => Err(err(format!("invalid TestPointKind {v}"))),
        }
    }
}

impl Codec for TestPoint {
    fn encode(&self, enc: &mut Encoder) {
        self.kind.encode(enc);
        self.layer.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(TestPoint {
            kind: TestPointKind::decode(dec)?,
            layer: LayerId::decode(dec)?,
        })
    }
}

impl Codec for Padstack {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.mode.encode(enc);
        self.layers.encode(enc);
        self.extra.encode(enc);
        self.back_drill.encode(enc);
        self.post_machining.encode(enc);
        self.protection.encode(enc);
        self.test_point.encode(enc);
        self.library.encode(enc);
        self.applied.encode(enc);
        self.slot.encode(enc);
        let sizing: BTreeMap<String, String> = self.sizing.iter().map(|(d, e)| (d.key(), e.clone())).collect();
        sizing.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Padstack {
            uuid: String::decode(dec)?,
            mode: PadstackMode::decode(dec)?,
            layers: Vec::decode(dec)?,
            extra: Vec::decode(dec)?,
            back_drill: BackDrill::decode(dec)?,
            post_machining: Vec::decode(dec)?,
            protection: Protection::decode(dec)?,
            test_point: Option::decode(dec)?,
            library: String::decode(dec)?,
            applied: String::decode(dec)?,
            slot: Option::decode(dec)?,
            sizing: BTreeMap::<String, String>::decode(dec)?
                .into_iter()
                .map(|(k, e)| match Dependent::from_key(&k) {
                    Some(d) => Ok((d, e)),
                    None => Err(err(format!("invalid padstack dimension {k}"))),
                })
                .collect::<Result<_, _>>()?,
        })
    }
}

impl Codec for HoleSlot {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self.shape {
            SlotShape::Oval => 0,
            SlotShape::Rect => 1,
        });
        self.length.encode(enc);
        self.width.encode(enc);
        self.rotation.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(HoleSlot {
            shape: match u8::decode(dec)? {
                0 => SlotShape::Oval,
                1 => SlotShape::Rect,
                v => return Err(err(format!("invalid SlotShape {v}"))),
            },
            length: Nm::decode(dec)?,
            width: Nm::decode(dec)?,
            rotation: f64::decode(dec)?,
        })
    }
}

impl Codec for PadShapeDef {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(PadShapeDef { uuid: String::decode(dec)? })
    }
}

impl Codec for ObjectKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ObjectKind::Track => 0,
            ObjectKind::Via => 1,
            ObjectKind::Pad => 2,
            ObjectKind::Zone => 3,
            ObjectKind::Footprint => 4,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ObjectKind::Track),
            1 => Ok(ObjectKind::Via),
            2 => Ok(ObjectKind::Pad),
            3 => Ok(ObjectKind::Zone),
            4 => Ok(ObjectKind::Footprint),
            v => Err(err(format!("invalid ObjectKind {v}"))),
        }
    }
}

impl Codec for Forbids {
    fn encode(&self, enc: &mut Encoder) {
        self.track.encode(enc);
        self.via.encode(enc);
        self.pad.encode(enc);
        self.zone.encode(enc);
        self.footprint.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Forbids {
            track: bool::decode(dec)?,
            via: bool::decode(dec)?,
            pad: bool::decode(dec)?,
            zone: bool::decode(dec)?,
            footprint: bool::decode(dec)?,
        })
    }
}

impl Codec for KeepIn {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            KeepIn::Placement => 0,
            KeepIn::Routing => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(KeepIn::Placement),
            1 => Ok(KeepIn::Routing),
            v => Err(err(format!("invalid KeepIn {v}"))),
        }
    }
}

impl Codec for BoardSide {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            BoardSide::Top => 0,
            BoardSide::Bottom => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(BoardSide::Top),
            1 => Ok(BoardSide::Bottom),
            v => Err(err(format!("invalid BoardSide {v}"))),
        }
    }
}

impl Codec for HeightRange {
    fn encode(&self, enc: &mut Encoder) {
        self.min.encode(enc);
        self.max.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(HeightRange {
            min: Option::decode(dec)?,
            max: Option::decode(dec)?,
        })
    }
}

impl Codec for HeightLimit {
    fn encode(&self, enc: &mut Encoder) {
        self.top.encode(enc);
        self.bottom.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(HeightLimit {
            top: HeightRange::decode(dec)?,
            bottom: HeightRange::decode(dec)?,
        })
    }
}

impl Codec for Area {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Area { uuid: String::decode(dec)? })
    }
}

impl Codec for RoomBinding {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            RoomBinding::Sheet(s) => { enc.u8(0); s.encode(enc); }
            RoomBinding::Class(c) => { enc.u8(1); c.encode(enc); }
            RoomBinding::Group(g) => { enc.u8(2); g.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(RoomBinding::Sheet(String::decode(dec)?)),
            1 => Ok(RoomBinding::Class(String::decode(dec)?)),
            2 => Ok(RoomBinding::Group(String::decode(dec)?)),
            v => Err(err(format!("invalid RoomBinding {v}"))),
        }
    }
}

impl Codec for Overlay {
    fn encode(&self, enc: &mut Encoder) {
        self.fitted.encode(enc);
        self.fields.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Overlay {
            fitted: Option::decode(dec)?,
            fields: BTreeMap::decode(dec)?,
        })
    }
}

impl Codec for Variant {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.name.encode(enc);
        self.active.encode(enc);
        self.overlay.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Variant {
            uuid: String::decode(dec)?,
            name: String::decode(dec)?,
            active: bool::decode(dec)?,
            overlay: BTreeMap::decode(dec)?,
        })
    }
}

impl Codec for Group {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.uuid.encode(enc);
        self.members.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Group {
            name: String::decode(dec)?,
            uuid: String::decode(dec)?,
            members: Vec::decode(dec)?,
        })
    }
}

impl Codec for ticad_sexpr::Sexpr {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            ticad_sexpr::Sexpr::Atom(s) => {
                enc.u8(0);
                s.encode(enc);
            }
            ticad_sexpr::Sexpr::Str(s) => {
                enc.u8(1);
                s.encode(enc);
            }
            ticad_sexpr::Sexpr::List(v) => {
                enc.u8(2);
                v.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ticad_sexpr::Sexpr::Atom(String::decode(dec)?)),
            1 => Ok(ticad_sexpr::Sexpr::Str(String::decode(dec)?)),
            2 => Ok(ticad_sexpr::Sexpr::List(dec.nested()?)),
            v => Err(err(format!("invalid Sexpr tag {v}"))),
        }
    }
}

impl Codec for Generated {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.kind.encode(enc);
        self.name.encode(enc);
        self.params.encode(enc);
        self.members.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Generated {
            uuid: String::decode(dec)?,
            kind: String::decode(dec)?,
            name: String::decode(dec)?,
            params: Vec::decode(dec)?,
            members: Vec::decode(dec)?,
        })
    }
}

impl Codec for FabNote {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(FabNote { uuid: String::decode(dec)? })
    }
}

impl Codec for EdgeConnector {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            EdgeConnector::Plain => enc.u8(0),
            EdgeConnector::Bevelled { angle_deg } => { enc.u8(1); angle_deg.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(EdgeConnector::Plain),
            1 => Ok(EdgeConnector::Bevelled { angle_deg: Option::decode(dec)? }),
            v => Err(err(format!("invalid EdgeConnector {v}"))),
        }
    }
}

impl Codec for FabParams {
    fn encode(&self, enc: &mut Encoder) {
        self.plated_edge.encode(enc);
        self.castellation.encode(enc);
        self.press_fit.encode(enc);
        self.edge_connector.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(FabParams {
            plated_edge: Option::decode(dec)?,
            castellation: Option::decode(dec)?,
            press_fit: Option::decode(dec)?,
            edge_connector: Option::decode(dec)?,
        })
    }
}

impl Codec for RegionKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            RegionKind::Rigid => 0,
            RegionKind::Flex => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(RegionKind::Rigid),
            1 => Ok(RegionKind::Flex),
            v => Err(err(format!("invalid RegionKind {v}"))),
        }
    }
}

impl Codec for BoardRegion {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.name.encode(enc);
        self.outline.encode(enc);
        self.stack.encode(enc);
        self.kind.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(BoardRegion {
            uuid: String::decode(dec)?,
            name: String::decode(dec)?,
            outline: Vec::decode(dec)?,
            stack: LayerStack::decode(dec)?,
            kind: RegionKind::decode(dec)?,
        })
    }
}

impl Codec for BendLine {
    fn encode(&self, enc: &mut Encoder) {
        self.region.encode(enc);
        self.line.encode(enc);
        self.angle.encode(enc);
        self.radius.encode(enc);
        self.sequence.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(BendLine {
            region: String::decode(dec)?,
            line: <(Point, Point)>::decode(dec)?,
            angle: f64::decode(dec)?,
            radius: Nm::decode(dec)?,
            sequence: u32::decode(dec)?,
        })
    }
}

// --- Annotations ---

impl Codec for HAlign {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            HAlign::Left => 0,
            HAlign::Center => 1,
            HAlign::Right => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(HAlign::Left),
            1 => Ok(HAlign::Center),
            2 => Ok(HAlign::Right),
            v => Err(err(format!("invalid HAlign {v}"))),
        }
    }
}

impl Codec for VAlign {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            VAlign::Top => 0,
            VAlign::Center => 1,
            VAlign::Bottom => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(VAlign::Top),
            1 => Ok(VAlign::Center),
            2 => Ok(VAlign::Bottom),
            v => Err(err(format!("invalid VAlign {v}"))),
        }
    }
}

impl Codec for TextStyle {
    fn encode(&self, enc: &mut Encoder) {
        self.bold.encode(enc);
        self.italic.encode(enc);
        self.mirrored.encode(enc);
        self.knockout.encode(enc);
        self.keep_upright.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(TextStyle {
            bold: bool::decode(dec)?,
            italic: bool::decode(dec)?,
            mirrored: bool::decode(dec)?,
            knockout: bool::decode(dec)?,
            keep_upright: bool::decode(dec)?,
        })
    }
}

impl Codec for OutlineCache {
    fn encode(&self, enc: &mut Encoder) {
        self.angle.encode(enc);
        self.key.encode(enc);
        self.polygons.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(OutlineCache {
            angle: f64::decode(dec)?,
            key: String::decode(dec)?,
            polygons: Vec::decode(dec)?,
        })
    }
}

impl Codec for TextItem {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.text.encode(enc);
        self.at.encode(enc);
        self.angle.encode(enc);
        self.layer.encode(enc);
        self.size.encode(enc);
        self.thickness.encode(enc);
        self.h.encode(enc);
        self.v.encode(enc);
        self.style.encode(enc);
        self.frame.encode(enc);
        self.font.encode(enc);
        self.outline.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(TextItem {
            uuid: String::decode(dec)?,
            text: String::decode(dec)?,
            at: Point::decode(dec)?,
            angle: f64::decode(dec)?,
            layer: LayerId::decode(dec)?,
            size: <(Nm, Nm)>::decode(dec)?,
            thickness: Nm::decode(dec)?,
            h: HAlign::decode(dec)?,
            v: VAlign::decode(dec)?,
            style: TextStyle::decode(dec)?,
            frame: Option::decode(dec)?,
            font: Option::decode(dec)?,
            outline: Option::decode(dec)?,
        })
    }
}

impl Codec for GuideOrientation {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            GuideOrientation::Horizontal => 0,
            GuideOrientation::Vertical => 1,
            GuideOrientation::Diag45 => 2,
            GuideOrientation::Diag135 => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(GuideOrientation::Horizontal),
            1 => Ok(GuideOrientation::Vertical),
            2 => Ok(GuideOrientation::Diag45),
            3 => Ok(GuideOrientation::Diag135),
            v => Err(err(format!("invalid GuideOrientation {v}"))),
        }
    }
}

impl Codec for GuideLine {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.orientation.encode(enc);
        self.anchor.encode(enc);
        self.color.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            name: String::decode(dec)?,
            orientation: GuideOrientation::decode(dec)?,
            anchor: Point::decode(dec)?,
            color: Option::<String>::decode(dec)?,
        })
    }
}

impl Codec for SnapPoint {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.pos.encode(enc);
        self.color.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            name: String::decode(dec)?,
            pos: Point::decode(dec)?,
            color: Option::<String>::decode(dec)?,
        })
    }
}

impl Codec for GuideSet {
    fn encode(&self, enc: &mut Encoder) {
        self.lines.encode(enc);
        self.points.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            lines: Vec::<GuideLine>::decode(dec)?,
            points: Vec::<SnapPoint>::decode(dec)?,
        })
    }
}

impl Codec for ticad_model::via_structure::ViaStructureSet {
    fn encode(&self, enc: &mut Encoder) {
        self.to_value().encode().encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let s = String::decode(dec)?;
        let val = ticad_model::ext::Value::decode(&s)
            .ok_or_else(|| err("invalid via_structures value"))?;
        Self::from_value(&val).ok_or_else(|| err("invalid via_structures schema"))
    }
}

impl Codec for Anchor {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Anchor::Pad { uuid } => { enc.u8(0); uuid.encode(enc); }
            Anchor::TrackEnd { uuid, end } => { enc.u8(1); uuid.encode(enc); end.encode(enc); }
            Anchor::Vertex { uuid, index } => { enc.u8(2); uuid.encode(enc); index.encode(enc); }
            Anchor::ArcCentre { uuid } => { enc.u8(3); uuid.encode(enc); }
            Anchor::RefPoint { name } => { enc.u8(4); name.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Anchor::Pad { uuid: String::decode(dec)? }),
            1 => Ok(Anchor::TrackEnd { uuid: String::decode(dec)?, end: u8::decode(dec)? }),
            2 => Ok(Anchor::Vertex { uuid: String::decode(dec)?, index: u32::decode(dec)? }),
            3 => Ok(Anchor::ArcCentre { uuid: String::decode(dec)? }),
            4 => Ok(Anchor::RefPoint { name: String::decode(dec)? }),
            v => Err(err(format!("invalid Anchor {v}"))),
        }
    }
}

impl Codec for Tolerance {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Tolerance::None => enc.u8(0),
            Tolerance::Symmetric(v) => { enc.u8(1); v.encode(enc); }
            Tolerance::Asymmetric { plus, minus } => { enc.u8(2); plus.encode(enc); minus.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Tolerance::None),
            1 => Ok(Tolerance::Symmetric(Nm::decode(dec)?)),
            2 => Ok(Tolerance::Asymmetric { plus: Nm::decode(dec)?, minus: Nm::decode(dec)? }),
            v => Err(err(format!("invalid Tolerance {v}"))),
        }
    }
}

impl Codec for ArrowKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ArrowKind::Closed => 0,
            ArrowKind::Tick => 1,
            ArrowKind::None => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ArrowKind::Closed),
            1 => Ok(ArrowKind::Tick),
            2 => Ok(ArrowKind::None),
            v => Err(err(format!("invalid ArrowKind {v}"))),
        }
    }
}

impl Codec for TextOrientation {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            TextOrientation::Aligned => 0,
            TextOrientation::Horizontal => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(TextOrientation::Aligned),
            1 => Ok(TextOrientation::Horizontal),
            v => Err(err(format!("invalid TextOrientation {v}"))),
        }
    }
}

impl Codec for LengthUnit {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            LengthUnit::Mm => 0,
            LengthUnit::Mil => 1,
            LengthUnit::In => 2,
            LengthUnit::Um => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(LengthUnit::Mm),
            1 => Ok(LengthUnit::Mil),
            2 => Ok(LengthUnit::In),
            3 => Ok(LengthUnit::Um),
            v => Err(err(format!("invalid LengthUnit {v}"))),
        }
    }
}

impl Codec for DimStyle {
    fn encode(&self, enc: &mut Encoder) {
        self.unit.encode(enc);
        self.precision.encode(enc);
        self.prefix.encode(enc);
        self.suffix.encode(enc);
        self.tolerance.encode(enc);
        self.second_unit.encode(enc);
        self.arrow.encode(enc);
        self.arrow_size.encode(enc);
        self.text_size.encode(enc);
        self.text_offset.encode(enc);
        self.text_orientation.encode(enc);
        self.ext_offset.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(DimStyle {
            unit: LengthUnit::decode(dec)?,
            precision: Option::decode(dec)?,
            prefix: String::decode(dec)?,
            suffix: String::decode(dec)?,
            tolerance: Tolerance::decode(dec)?,
            second_unit: Option::decode(dec)?,
            arrow: ArrowKind::decode(dec)?,
            arrow_size: Nm::decode(dec)?,
            text_size: Nm::decode(dec)?,
            text_offset: Nm::decode(dec)?,
            text_orientation: TextOrientation::decode(dec)?,
            ext_offset: Nm::decode(dec)?,
        })
    }
}

impl Codec for DimKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            DimKind::Aligned => 0,
            DimKind::Horizontal => 1,
            DimKind::Vertical => 2,
            DimKind::OrdinateX => 3,
            DimKind::OrdinateY => 4,
            DimKind::Angular => 5,
            DimKind::Radius => 6,
            DimKind::Diameter => 7,
            DimKind::CentreMark => 8,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(DimKind::Aligned),
            1 => Ok(DimKind::Horizontal),
            2 => Ok(DimKind::Vertical),
            3 => Ok(DimKind::OrdinateX),
            4 => Ok(DimKind::OrdinateY),
            5 => Ok(DimKind::Angular),
            6 => Ok(DimKind::Radius),
            7 => Ok(DimKind::Diameter),
            8 => Ok(DimKind::CentreMark),
            v => Err(err(format!("invalid DimKind {v}"))),
        }
    }
}

impl Codec for Dimension {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.kind.encode(enc);
        self.layer.encode(enc);
        self.a.encode(enc);
        self.b.encode(enc);
        self.c.encode(enc);
        self.reflex.encode(enc);
        self.height.encode(enc);
        self.last[0].encode(enc);
        self.last[1].encode(enc);
        self.last_c.encode(enc);
        self.style.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Dimension {
            uuid: String::decode(dec)?,
            kind: DimKind::decode(dec)?,
            layer: LayerId::decode(dec)?,
            a: Option::decode(dec)?,
            b: Option::decode(dec)?,
            c: Option::decode(dec)?,
            reflex: bool::decode(dec)?,
            height: Nm::decode(dec)?,
            last: [Point::decode(dec)?, Point::decode(dec)?],
            last_c: Point::decode(dec)?,
            style: DimStyle::decode(dec)?,
        })
    }
}

impl Codec for TableSource {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            TableSource::None => 0,
            TableSource::LayerStack => 1,
            TableSource::BoardCharacteristics => 2,
            TableSource::Drills => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(TableSource::None),
            1 => Ok(TableSource::LayerStack),
            2 => Ok(TableSource::BoardCharacteristics),
            3 => Ok(TableSource::Drills),
            v => Err(err(format!("invalid TableSource {v}"))),
        }
    }
}

impl Codec for Cell {
    fn encode(&self, enc: &mut Encoder) {
        self.text.encode(enc);
        self.span.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Cell {
            text: String::decode(dec)?,
            span: <(u32, u32)>::decode(dec)?,
        })
    }
}

impl Codec for Table {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.at.encode(enc);
        self.layer.encode(enc);
        self.column_widths.encode(enc);
        self.row_heights.encode(enc);
        self.cells.encode(enc);
        self.outer_border.encode(enc);
        self.header_line.encode(enc);
        self.row_separators.encode(enc);
        self.column_separators.encode(enc);
        self.line_width.encode(enc);
        self.text_size.encode(enc);
        self.text_thickness.encode(enc);
        self.source.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Table {
            uuid: String::decode(dec)?,
            at: Point::decode(dec)?,
            layer: LayerId::decode(dec)?,
            column_widths: Vec::decode(dec)?,
            row_heights: Vec::decode(dec)?,
            cells: Vec::decode(dec)?,
            outer_border: bool::decode(dec)?,
            header_line: bool::decode(dec)?,
            row_separators: bool::decode(dec)?,
            column_separators: bool::decode(dec)?,
            line_width: Nm::decode(dec)?,
            text_size: <(Nm, Nm)>::decode(dec)?,
            text_thickness: Nm::decode(dec)?,
            source: TableSource::decode(dec)?,
        })
    }
}

impl Codec for BarcodeKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            BarcodeKind::Code39 => 0,
            BarcodeKind::Code128 => 1,
            BarcodeKind::DataMatrix => 2,
            BarcodeKind::QrCode => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(BarcodeKind::Code39),
            1 => Ok(BarcodeKind::Code128),
            2 => Ok(BarcodeKind::DataMatrix),
            3 => Ok(BarcodeKind::QrCode),
            v => Err(err(format!("invalid BarcodeKind {v}"))),
        }
    }
}

impl Codec for QrEcc {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            QrEcc::L => 0,
            QrEcc::M => 1,
            QrEcc::Q => 2,
            QrEcc::H => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(QrEcc::L),
            1 => Ok(QrEcc::M),
            2 => Ok(QrEcc::Q),
            3 => Ok(QrEcc::H),
            v => Err(err(format!("invalid QrEcc {v}"))),
        }
    }
}

impl Codec for Barcode {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.kind.encode(enc);
        self.content.encode(enc);
        self.at.encode(enc);
        self.angle.encode(enc);
        self.layer.encode(enc);
        self.module.encode(enc);
        self.height.encode(enc);
        self.quiet.encode(enc);
        self.ecc.encode(enc);
        self.inverted.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Barcode {
            uuid: String::decode(dec)?,
            kind: BarcodeKind::decode(dec)?,
            content: String::decode(dec)?,
            at: Point::decode(dec)?,
            angle: f64::decode(dec)?,
            layer: LayerId::decode(dec)?,
            module: Nm::decode(dec)?,
            height: Nm::decode(dec)?,
            quiet: Nm::decode(dec)?,
            ecc: QrEcc::decode(dec)?,
            inverted: bool::decode(dec)?,
        })
    }
}

impl Codec for ticad_model::wire_bond::LoopProfile {
    fn encode(&self, enc: &mut Encoder) {
        self.kind.encode(enc);
        self.height.encode(enc);
        self.points.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            kind: String::decode(dec)?,
            height: Nm::decode(dec)?,
            points: Vec::<Point>::decode(dec)?,
        })
    }
}

impl Codec for ticad_model::wire_bond::WireBond {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.die_pad.encode(enc);
        self.finger_pad.encode(enc);
        self.diameter.encode(enc);
        self.material.encode(enc);
        self.loop_profile.encode(enc);
        self.net.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            uuid: String::decode(dec)?,
            die_pad: String::decode(dec)?,
            finger_pad: String::decode(dec)?,
            diameter: Nm::decode(dec)?,
            material: String::decode(dec)?,
            loop_profile: ticad_model::wire_bond::LoopProfile::decode(dec)?,
            net: NetId::decode(dec)?,
        })
    }
}

impl Codec for Leader {
    fn encode(&self, enc: &mut Encoder) {
        self.uuid.encode(enc);
        self.target.encode(enc);
        self.callout.encode(enc);
        self.last.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Leader {
            uuid: String::decode(dec)?,
            target: Option::decode(dec)?,
            callout: TextItem::decode(dec)?,
            last: Point::decode(dec)?,
        })
    }
}

// --- NetGroups, DiffPair, PinPair, NetClass, BoardPart ---

impl Codec for Measure {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            Measure::Length => 0,
            Measure::Delay => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Measure::Length),
            1 => Ok(Measure::Delay),
            v => Err(err(format!("invalid Measure {v}"))),
        }
    }
}

impl Codec for Member {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Member::Net(n) => { enc.u8(0); n.encode(enc); }
            Member::DiffPair(d) => { enc.u8(1); d.encode(enc); }
            Member::PinPair { net, from, to } => {
                enc.u8(2); net.encode(enc); from.encode(enc); to.encode(enc);
            }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Member::Net(String::decode(dec)?)),
            1 => Ok(Member::DiffPair(String::decode(dec)?)),
            2 => Ok(Member::PinPair {
                net: String::decode(dec)?,
                from: PadKey::decode(dec)?,
                to: PadKey::decode(dec)?,
            }),
            v => Err(err(format!("invalid netgroup::Member {v}"))),
        }
    }
}

impl Codec for NetGroup {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.members.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(NetGroup {
            name: String::decode(dec)?,
            members: Vec::decode(dec)?,
        })
    }
}

impl Codec for Reference {
    fn encode(&self, enc: &mut Encoder) {
        match self {
            Reference::Longest => enc.u8(0),
            Reference::Target(t) => { enc.u8(1); t.encode(enc); }
        }
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(Reference::Longest),
            1 => Ok(Reference::Target(i64::decode(dec)?)),
            v => Err(err(format!("invalid netgroup::Reference {v}"))),
        }
    }
}

impl Codec for MatchedGroup {
    fn encode(&self, enc: &mut Encoder) {
        self.group.encode(enc);
        self.measure.encode(enc);
        self.reference.encode(enc);
        self.tolerance.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(MatchedGroup {
            group: String::decode(dec)?,
            measure: Measure::decode(dec)?,
            reference: Reference::decode(dec)?,
            tolerance: i64::decode(dec)?,
        })
    }
}

impl Codec for NetGroups {
    fn encode(&self, enc: &mut Encoder) {
        self.groups.encode(enc);
        self.matched.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(NetGroups {
            groups: Vec::decode(dec)?,
            matched: Vec::decode(dec)?,
        })
    }
}

impl Codec for PairSource {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            PairSource::Inferred => 0,
            PairSource::Explicit => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(PairSource::Inferred),
            1 => Ok(PairSource::Explicit),
            v => Err(err(format!("invalid PairSource {v}"))),
        }
    }
}

impl Codec for DiffPair {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.positive.encode(enc);
        self.negative.encode(enc);
        self.source.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(DiffPair {
            name: String::decode(dec)?,
            positive: String::decode(dec)?,
            negative: String::decode(dec)?,
            source: PairSource::decode(dec)?,
        })
    }
}

impl Codec for PadKey {
    fn encode(&self, enc: &mut Encoder) {
        self.reference.encode(enc);
        self.number.encode(enc);
        self.uuid.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(PadKey {
            reference: String::decode(dec)?,
            number: String::decode(dec)?,
            uuid: String::decode(dec)?,
        })
    }
}

impl Codec for PinPair {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.net.encode(enc);
        self.from.encode(enc);
        self.to.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(PinPair {
            name: String::decode(dec)?,
            net: String::decode(dec)?,
            from: PadKey::decode(dec)?,
            to: PadKey::decode(dec)?,
        })
    }
}

impl Codec for NetClass {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.clearance.encode(enc);
        self.track_width.encode(enc);
        self.via_diameter.encode(enc);
        self.via_drill.encode(enc);
        self.diff_pair_gap.encode(enc);
        self.microvia_diameter.encode(enc);
        self.microvia_drill.encode(enc);
        self.diff_pair_width.encode(enc);
        self.diff_pair_via_gap.encode(enc);
        self.priority.encode(enc);
        self.patterns.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(NetClass {
            name: String::decode(dec)?,
            clearance: Option::decode(dec)?,
            track_width: Option::decode(dec)?,
            via_diameter: Option::decode(dec)?,
            via_drill: Option::decode(dec)?,
            diff_pair_gap: Option::decode(dec)?,
            microvia_diameter: Option::decode(dec)?,
            microvia_drill: Option::decode(dec)?,
            diff_pair_width: Option::decode(dec)?,
            diff_pair_via_gap: Option::decode(dec)?,
            priority: Option::decode(dec)?,
            patterns: Vec::decode(dec)?,
        })
    }
}

impl Codec for StackKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            StackKind::Copper => 0,
            StackKind::Dielectric => 1,
            StackKind::SolderMask => 2,
            StackKind::Silkscreen => 3,
            StackKind::Paste => 4,
            StackKind::SurfaceFinish => 5,
            StackKind::Coverlay => 6,
            StackKind::Stiffener => 7,
            StackKind::Adhesive => 8,
            StackKind::BendArea => 9,
            StackKind::PressureSensitiveAdhesive => 10,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(StackKind::Copper),
            1 => Ok(StackKind::Dielectric),
            2 => Ok(StackKind::SolderMask),
            3 => Ok(StackKind::Silkscreen),
            4 => Ok(StackKind::Paste),
            5 => Ok(StackKind::SurfaceFinish),
            6 => Ok(StackKind::Coverlay),
            7 => Ok(StackKind::Stiffener),
            8 => Ok(StackKind::Adhesive),
            9 => Ok(StackKind::BendArea),
            10 => Ok(StackKind::PressureSensitiveAdhesive),
            v => Err(err(format!("invalid StackKind {v}"))),
        }
    }
}

impl Codec for RoughnessModel {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            RoughnessModel::None => 0,
            RoughnessModel::Hammerstad => 1,
            RoughnessModel::Huray => 2,
            RoughnessModel::Groiss => 3,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(RoughnessModel::None),
            1 => Ok(RoughnessModel::Hammerstad),
            2 => Ok(RoughnessModel::Huray),
            3 => Ok(RoughnessModel::Groiss),
            v => Err(err(format!("invalid RoughnessModel {v}"))),
        }
    }
}

impl Codec for Roughness {
    fn encode(&self, enc: &mut Encoder) {
        self.model.encode(enc);
        self.factor.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Roughness {
            model: RoughnessModel::decode(dec)?,
            factor: f64::decode(dec)?,
        })
    }
}

impl Codec for Slab {
    fn encode(&self, enc: &mut Encoder) {
        self.thickness.encode(enc);
        self.thickness_locked.encode(enc);
        self.material.encode(enc);
        self.color.encode(enc);
        self.epsilon_r.encode(enc);
        self.loss_tangent.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Slab {
            thickness: Nm::decode(dec)?,
            thickness_locked: bool::decode(dec)?,
            material: String::decode(dec)?,
            color: String::decode(dec)?,
            epsilon_r: Option::decode(dec)?,
            loss_tangent: Option::decode(dec)?,
        })
    }
}

impl Codec for StackLayer {
    fn encode(&self, enc: &mut Encoder) {
        self.uid.encode(enc);
        self.name.encode(enc);
        self.kind.encode(enc);
        self.sub_type.encode(enc);
        self.slab.encode(enc);
        self.sublayers.encode(enc);
        self.weight.encode(enc);
        self.roughness.encode(enc);
        self.cavity_height.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(StackLayer {
            uid: LayerUid::decode(dec)?,
            name: String::decode(dec)?,
            kind: StackKind::decode(dec)?,
            sub_type: String::decode(dec)?,
            slab: Slab::decode(dec)?,
            sublayers: Vec::decode(dec)?,
            weight: Option::decode(dec)?,
            roughness: Roughness::decode(dec)?,
            cavity_height: Option::decode(dec)?,
        })
    }
}

impl Codec for ViaKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ViaKind::Through => 0,
            ViaKind::Blind => 1,
            ViaKind::Buried => 2,
            ViaKind::Micro => 3,
            ViaKind::StackedMicro => 4,
            ViaKind::StaggeredMicro => 5,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ViaKind::Through),
            1 => Ok(ViaKind::Blind),
            2 => Ok(ViaKind::Buried),
            3 => Ok(ViaKind::Micro),
            4 => Ok(ViaKind::StackedMicro),
            5 => Ok(ViaKind::StaggeredMicro),
            v => Err(err(format!("invalid ViaKind {v}"))),
        }
    }
}

impl Codec for ViaSpan {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.kind.encode(enc);
        self.from.encode(enc);
        self.to.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ViaSpan {
            name: String::decode(dec)?,
            kind: ViaKind::decode(dec)?,
            from: LayerUid::decode(dec)?,
            to: LayerUid::decode(dec)?,
        })
    }
}

impl Codec for UnresolvedSpan {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.kind.encode(enc);
        self.from.encode(enc);
        self.to.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(UnresolvedSpan {
            name: String::decode(dec)?,
            kind: String::decode(dec)?,
            from: String::decode(dec)?,
            to: String::decode(dec)?,
        })
    }
}

impl Codec for ReferenceOverride {
    fn encode(&self, enc: &mut Encoder) {
        self.above.encode(enc);
        self.below.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ReferenceOverride {
            above: Option::decode(dec)?,
            below: Option::decode(dec)?,
        })
    }
}

impl Codec for ProfileKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ProfileKind::SingleEnded => 0,
            ProfileKind::Differential => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ProfileKind::SingleEnded),
            1 => Ok(ProfileKind::Differential),
            v => Err(err(format!("invalid ProfileKind {v}"))),
        }
    }
}

impl Codec for ProfileStructure {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ProfileStructure::Microstrip => 0,
            ProfileStructure::Stripline => 1,
            ProfileStructure::Coplanar => 2,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ProfileStructure::Microstrip),
            1 => Ok(ProfileStructure::Stripline),
            2 => Ok(ProfileStructure::Coplanar),
            v => Err(err(format!("invalid ProfileStructure {v}"))),
        }
    }
}

impl Codec for ProfileLayer {
    fn encode(&self, enc: &mut Encoder) {
        self.layer.encode(enc);
        self.structure.encode(enc);
        self.above.encode(enc);
        self.below.encode(enc);
        self.width.encode(enc);
        self.gap.encode(enc);
        self.ground_gap.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ProfileLayer {
            layer: String::decode(dec)?,
            structure: ProfileStructure::decode(dec)?,
            above: Option::decode(dec)?,
            below: Option::decode(dec)?,
            width: Option::decode(dec)?,
            gap: Option::decode(dec)?,
            ground_gap: Option::decode(dec)?,
        })
    }
}

impl Codec for ImpedanceProfile {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.kind.encode(enc);
        self.target.encode(enc);
        self.tolerance.encode(enc);
        self.layers.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ImpedanceProfile {
            name: String::decode(dec)?,
            kind: ProfileKind::decode(dec)?,
            target: f64::decode(dec)?,
            tolerance: f64::decode(dec)?,
            layers: Vec::decode(dec)?,
        })
    }
}

impl Codec for LayerStack {
    fn encode(&self, enc: &mut Encoder) {
        self.layers.encode(enc);
        self.via_plating.encode(enc);
        self.copper_finish.encode(enc);
        self.dielectric_constraints.encode(enc);
        self.spans.encode(enc);
        self.unresolved_spans.encode(enc);
        self.symmetric.encode(enc);
        self.via_length_in_totals.encode(enc);
        self.er_eff_override.encode(enc);
        self.package_er_eff.encode(enc);
        self.reference_override.encode(enc);
        self.impedance_profiles.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let mut s = LayerStack::default();
        s.layers = Vec::decode(dec)?;
        s.via_plating = Nm::decode(dec)?;
        s.copper_finish = String::decode(dec)?;
        s.dielectric_constraints = bool::decode(dec)?;
        s.spans = Vec::decode(dec)?;
        s.unresolved_spans = Vec::decode(dec)?;
        s.symmetric = bool::decode(dec)?;
        s.via_length_in_totals = bool::decode(dec)?;
        s.er_eff_override = BTreeMap::decode(dec)?;
        s.package_er_eff = Option::decode(dec)?;
        s.reference_override = BTreeMap::decode(dec)?;
        s.impedance_profiles = Vec::decode(dec)?;
        s.assign_uids();
        Ok(s)
    }
}

impl Codec for LayerDef {
    fn encode(&self, enc: &mut Encoder) {
        self.id.encode(enc);
        self.kind.encode(enc);
        self.user_name.encode(enc);
        self.function.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerDef {
            id: LayerId::decode(dec)?,
            kind: String::decode(dec)?,
            user_name: Option::decode(dec)?,
            function: Option::decode(dec)?,
        })
    }
}

impl Codec for LayerPairs {
    fn encode(&self, enc: &mut Encoder) {
        self.0.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerPairs(Vec::decode(dec)?))
    }
}

impl Codec for NamedLayerPair {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.a.encode(enc);
        self.b.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(NamedLayerPair {
            name: String::decode(dec)?,
            a: LayerId::decode(dec)?,
            b: LayerId::decode(dec)?,
        })
    }
}

impl Codec for RouteLayerPairs {
    fn encode(&self, enc: &mut Encoder) {
        self.pairs.encode(enc);
        self.active.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(RouteLayerPairs {
            pairs: Vec::decode(dec)?,
            active: Option::decode(dec)?,
        })
    }
}

impl Codec for Origins {
    fn encode(&self, enc: &mut Encoder) {
        self.grid.encode(enc);
        self.aux.encode(enc);
        self.drill.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Origins {
            grid: Point::decode(dec)?,
            aux: Point::decode(dec)?,
            drill: Point::decode(dec)?,
        })
    }
}

impl Codec for GridKind {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            GridKind::Cartesian => 0,
            GridKind::Polar => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(GridKind::Cartesian),
            1 => Ok(GridKind::Polar),
            v => Err(err(format!("invalid GridKind {v}"))),
        }
    }
}

impl Codec for Grid {
    fn encode(&self, enc: &mut Encoder) {
        self.name.encode(enc);
        self.spacing_x.encode(enc);
        self.spacing_y.encode(enc);
        self.origin.encode(enc);
        self.kind.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(Grid {
            name: String::decode(dec)?,
            spacing_x: Nm::decode(dec)?,
            spacing_y: Nm::decode(dec)?,
            origin: Point::decode(dec)?,
            kind: GridKind::decode(dec)?,
        })
    }
}

impl Codec for GridObjectType {
    fn encode(&self, enc: &mut Encoder) {
        let tag = match self {
            GridObjectType::Components => 0u8,
            GridObjectType::Routing => 1,
            GridObjectType::Vias => 2,
            GridObjectType::Text => 3,
            GridObjectType::Graphics => 4,
        };
        enc.u8(tag);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(GridObjectType::Components),
            1 => Ok(GridObjectType::Routing),
            2 => Ok(GridObjectType::Vias),
            3 => Ok(GridObjectType::Text),
            4 => Ok(GridObjectType::Graphics),
            v => Err(err(format!("invalid GridObjectType {v}"))),
        }
    }
}

impl Codec for GridList {
    fn encode(&self, enc: &mut Encoder) {
        self.grids.encode(enc);
        self.active.encode(enc);
        (self.overrides.len() as u64).encode(enc);
        for (k, v) in &self.overrides {
            k.encode(enc);
            v.encode(enc);
        }
        self.overrides_enabled.encode(enc);
        self.fast1.encode(enc);
        self.fast2.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        let grids = Vec::decode(dec)?;
        let active = usize::decode(dec)?;
        let len = u64::decode(dec)? as usize;
        let mut overrides = std::collections::BTreeMap::new();
        for _ in 0..len {
            let k = GridObjectType::decode(dec)?;
            let v = String::decode(dec)?;
            overrides.insert(k, v);
        }
        let overrides_enabled = bool::decode(dec)?;
        let fast1 = Option::<String>::decode(dec)?;
        let fast2 = Option::<String>::decode(dec)?;
        Ok(GridList {
            grids,
            active,
            overrides,
            overrides_enabled,
            fast1,
            fast2,
        })
    }
}

impl Codec for ViaSize {
    fn encode(&self, enc: &mut Encoder) {
        self.diameter.encode(enc);
        self.drill.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ViaSize { diameter: Nm::decode(dec)?, drill: Nm::decode(dec)? })
    }
}

impl Codec for DiffPairSize {
    fn encode(&self, enc: &mut Encoder) {
        self.width.encode(enc);
        self.gap.encode(enc);
        self.via_gap.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(DiffPairSize { width: Nm::decode(dec)?, gap: Nm::decode(dec)?, via_gap: Nm::decode(dec)? })
    }
}

impl Codec for PredefinedSizes {
    fn encode(&self, enc: &mut Encoder) {
        self.track_widths.encode(enc);
        self.via_sizes.encode(enc);
        self.diff_pair_dimensions.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(PredefinedSizes {
            track_widths: Vec::<Nm>::decode(dec)?,
            via_sizes: Vec::<ViaSize>::decode(dec)?,
            diff_pair_dimensions: Vec::<DiffPairSize>::decode(dec)?,
        })
    }
}

impl Codec for LayerClassDefaults {
    fn encode(&self, enc: &mut Encoder) {
        self.line_width.encode(enc);
        self.text_size.0.encode(enc);
        self.text_size.1.encode(enc);
        self.text_thickness.encode(enc);
        self.italic.encode(enc);
        self.keep_upright.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(LayerClassDefaults {
            line_width: Nm::decode(dec)?,
            text_size: (Nm::decode(dec)?, Nm::decode(dec)?),
            text_thickness: Nm::decode(dec)?,
            italic: bool::decode(dec)?,
            keep_upright: bool::decode(dec)?,
        })
    }
}

impl Codec for TextGraphicDefaults {
    fn encode(&self, enc: &mut Encoder) {
        self.copper.encode(enc);
        self.silk.encode(enc);
        self.fab.encode(enc);
        self.other.encode(enc);
        self.courtyard_line_width.encode(enc);
        self.board_outline_line_width.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(TextGraphicDefaults {
            copper: LayerClassDefaults::decode(dec)?,
            silk: LayerClassDefaults::decode(dec)?,
            fab: LayerClassDefaults::decode(dec)?,
            other: LayerClassDefaults::decode(dec)?,
            courtyard_line_width: Nm::decode(dec)?,
            board_outline_line_width: Nm::decode(dec)?,
        })
    }
}

impl Codec for ZoneFillMode {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            ZoneFillMode::Solid => 0,
            ZoneFillMode::Hatch => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(ZoneFillMode::Solid),
            1 => Ok(ZoneFillMode::Hatch),
            v => Err(err(format!("invalid ZoneFillMode tag {v}"))),
        }
    }
}

impl Codec for ZoneDefaults {
    fn encode(&self, enc: &mut Encoder) {
        self.clearance.encode(enc);
        self.min_width.encode(enc);
        self.pad_connection.encode(enc);
        self.thermal_gap.encode(enc);
        self.thermal_bridge_width.encode(enc);
        self.fill_mode.encode(enc);
        self.hatch_width.encode(enc);
        self.hatch_gap.encode(enc);
        self.hatch_orientation.encode(enc);
        self.hatch_offset.0.encode(enc);
        self.hatch_offset.1.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ZoneDefaults {
            clearance: Nm::decode(dec)?,
            min_width: Nm::decode(dec)?,
            pad_connection: ZoneConnection::decode(dec)?,
            thermal_gap: Nm::decode(dec)?,
            thermal_bridge_width: Nm::decode(dec)?,
            fill_mode: ZoneFillMode::decode(dec)?,
            hatch_width: Nm::decode(dec)?,
            hatch_gap: Nm::decode(dec)?,
            hatch_orientation: i64::decode(dec)?,
            hatch_offset: (Nm::decode(dec)?, Nm::decode(dec)?),
        })
    }
}

impl Codec for ZoneFillStyle {
    fn encode(&self, enc: &mut Encoder) {
        self.fill_mode.encode(enc);
        self.hatch_width.encode(enc);
        self.hatch_gap.encode(enc);
        self.hatch_orientation.encode(enc);
        self.hatch_offset.0.encode(enc);
        self.hatch_offset.1.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ZoneFillStyle {
            fill_mode: ZoneFillMode::decode(dec)?,
            hatch_width: Nm::decode(dec)?,
            hatch_gap: Nm::decode(dec)?,
            hatch_orientation: i64::decode(dec)?,
            hatch_offset: (Nm::decode(dec)?, Nm::decode(dec)?),
        })
    }
}

impl Codec for DegassingShape {
    fn encode(&self, enc: &mut Encoder) {
        enc.u8(match self {
            DegassingShape::Circle => 0,
            DegassingShape::Square => 1,
        });
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        match dec.u8()? {
            0 => Ok(DegassingShape::Circle),
            1 => Ok(DegassingShape::Square),
            v => Err(err(format!("invalid DegassingShape {v}"))),
        }
    }
}

impl Codec for ZoneDegassing {
    fn encode(&self, enc: &mut Encoder) {
        self.shape.encode(enc);
        self.size.encode(enc);
        self.pitch.encode(enc);
    }
    fn decode(dec: &mut Decoder<'_>) -> Result<Self, CodecError> {
        Ok(ZoneDegassing {
            shape: DegassingShape::decode(dec)?,
            size: Nm::decode(dec)?,
            pitch: Nm::decode(dec)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_codec_round_trip_and_canonical_determinism() {
        let mut net_to_class = HashMap::new();
        net_to_class.insert("VCC".into(), vec![0, 1]);
        net_to_class.insert("GND".into(), vec![0]);

        let ops = vec![
            Op::AddTrack(Track {
                geom: TrackGeom::Segment {
                    a: Point::new(0, 0),
                    b: Point::new(1_000_000, 2_000_000),
                },
                width: 250_000,
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: "t1".into(),
            }),
            Op::PlaceFootprint {
                reference: "R1".into(),
                pos: Point::new(5_000_000, 6_000_000),
                angle: -0.0,
            },
            Op::SetNetclasses {
                classes: vec![],
                net_to_class,
            },
            Op::SetLocked {
                items: vec![ItemRef::new(ItemKind::Track, "t1")],
                locked: true,
            },
            Op::SetBoardPart(BoardPart::MechanicalOwner(["u1".to_string()].into())),
            Op::SetBoardPart(BoardPart::FootprintNodes([("u1".to_string(), "(footprint)".to_string())].into())),
            Op::SetBoardPart(BoardPart::ModelPaths([("u1".to_string(), vec!["a.step".to_string()])].into())),
            Op::SetBoardPart(BoardPart::ModelPoses([("u1".to_string(), vec![ModelPose { offset: [1, -2, 3], opacity: 0.5, visible: false, ..Default::default() }])].into())),
        ];

        let encoded1 = encode_ops(&ops).unwrap();
        let encoded2 = encode_ops(&ops).unwrap();
        assert_eq!(encoded1, encoded2);

        let decoded = decode_ops(&encoded1).unwrap();
        assert_eq!(decoded, ops);
    }

    #[test]
    fn ops_codec_rejects_bad_magic_and_version() {
        let mut bytes = encode_ops(&[Op::RemoveTrack { uuid: "a".into() }]).unwrap();
        bytes[4] = 99;
        assert!(decode_ops(&bytes).is_err());

        // Bytes of the layout before padstacks named their library and slot are not misread.
        bytes[4] = 7;
        assert_eq!(decode_ops(&bytes).unwrap_err().0, "unsupported ops_codec version 7");

        bytes[0] = b'X';
        assert!(decode_ops(&bytes).is_err());
    }

    #[test]
    fn ops_codec_bounds_nesting() {
        let nest = |levels| {
            (0..levels).fold(Op::RemoveTrack { uuid: "a".into() }, |op, _| Op::Group(vec![op]))
        };
        let ok = vec![nest(MAX_NESTING)];
        assert_eq!(decode_ops(&encode_ops(&ok).unwrap()).unwrap(), ok);
        assert!(decode_ops(&encode_ops(&[nest(MAX_NESTING + 1)]).unwrap()).is_err());
    }

    #[test]
    fn ops_codec_grid_list_with_overrides_round_trip() {
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert(GridObjectType::Components, "coarse".to_string());
        overrides.insert(GridObjectType::Routing, "fine".to_string());
        let grid_list = GridList {
            grids: vec![
                Grid {
                    name: "coarse".to_string(),
                    spacing_x: 1_000_000,
                    spacing_y: 1_000_000,
                    origin: Point::new(0, 0),
                    kind: GridKind::Cartesian,
                },
                Grid {
                    name: "fine".to_string(),
                    spacing_x: 100_000,
                    spacing_y: 200_000,
                    origin: Point::new(50_000, -50_000),
                    kind: GridKind::Polar,
                },
            ],
            active: 1,
            overrides,
            overrides_enabled: false,
            fast1: Some("fine".to_string()),
            fast2: Some("coarse".to_string()),
        };
        let ops = vec![Op::SetBoardPart(BoardPart::Grids(grid_list))];
        let encoded = encode_ops(&ops).unwrap();
        let decoded = decode_ops(&encoded).unwrap();
        assert_eq!(decoded, ops);
    }

    #[test]
    fn ops_codec_round_trip_keeps_stencil_thickness() {
        let keepout = Keepout { tracks: true, stencil: Some(80_000), ..Keepout::default() };
        let mut enc = Encoder::new();
        keepout.encode(&mut enc);
        assert_eq!(Keepout::decode(&mut Decoder::new(&enc.buf)).unwrap(), keepout);
    }
}
