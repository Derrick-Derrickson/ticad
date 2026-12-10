//! Binary Altium `.PcbDoc` (CFB/OLE2) stream and primitive decoders.
//!
//! Primitive decoders (`decode_arc`, `decode_track`, `decode_fill`, `decode_via`,
//! `decode_pad_record`, `decode_text_record`, `decode_region`, `decode_component_body`)
//! are public so the PcbLib reader can reuse them.

use super::records::{
    altium_f64_to_nm, altium_units_to_nm, get_prop, layer_id_to_name, parse_ascii_coord_to_nm,
    parse_property_list, AltiumArc, AltiumBoardDoc, AltiumComponentBody, AltiumError,
    AltiumFileFormat, AltiumFill, AltiumPad, AltiumPropertyRecord, AltiumRegion, AltiumSmartUnion, AltiumText,
    AltiumTrack, AltiumVia, PrimitiveCommon, PropertyList, PropertyRecordKind, RegionArc, RegionVertex,
    UnknownRecord,
};
use crate::cfb::CfbFile;

const COMMON_HEADER_LEN: usize = 13;

struct Reader<'a> {
    stream: &'a str,
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(stream: &'a str, buf: &'a [u8]) -> Self {
        Self {
            stream,
            buf,
            pos: 0,
        }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], AltiumError> {
        let end = self.pos.checked_add(len).ok_or_else(|| AltiumError::TruncatedStream {
            stream: self.stream.to_owned(),
            offset: self.pos,
        })?;
        let slice = self.buf.get(self.pos..end).ok_or_else(|| AltiumError::TruncatedStream {
            stream: self.stream.to_owned(),
            offset: self.pos,
        })?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, AltiumError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, AltiumError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, AltiumError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, AltiumError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, AltiumError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f64(&mut self) -> Result<f64, AltiumError> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
}

fn opt_index(v: i16) -> Option<i16> {
    if v < 0 {
        None
    } else {
        Some(v)
    }
}

fn decode_latin1(bytes: &[u8]) -> String {
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(idx) => &bytes[..idx],
        None => bytes,
    };
    trimmed.iter().map(|&b| b as char).collect()
}

fn decode_pascal_short_string(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let len = (bytes[0] as usize).min(bytes.len() - 1);
    decode_latin1(&bytes[1..1 + len])
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn binary_primitive_properties(record_type: &str, layer: &str, raw: &[u8]) -> PropertyList {
    vec![
        ("RECORD".to_owned(), record_type.to_owned()),
        ("LAYER".to_owned(), layer.to_owned()),
        ("RAW_BINARY_RECORD".to_owned(), encode_hex(raw)),
    ]
}

/// Decode the 13-byte common primitive header.
pub fn decode_common(data: &[u8], stream: &str) -> Result<(PrimitiveCommon, usize), AltiumError> {
    let mut r = Reader::new(stream, data);
    let layer_id = r.read_u8()?;
    let flags = r.read_u16()?;
    let net_idx = r.read_i16()?;
    let poly_idx = r.read_i16()?;
    let comp_idx = r.read_i16()?;
    let _unk1 = r.read_i16()?;
    let _unk2 = r.read_i16()?;
    let layer = layer_id_to_name(layer_id);
    // Everything on the keep-out layer is a keep-out; Altium's ASCII form has no keep-out flag
    // there, so leave it out here too and both forms decode alike.
    let flags = if layer == "KEEPOUT" { flags & !0x0200 } else { flags };
    Ok((
        PrimitiveCommon {
            layer: layer.to_owned(),
            flags,
            net_index: opt_index(net_idx),
            polygon_index: opt_index(poly_idx),
            component_index: opt_index(comp_idx),
            plane_outline: poly_idx == -2,
            union_index: 0,
        },
        COMMON_HEADER_LEN,
    ))
}

/// Offsets of the `u32` union index in binary record bodies (the ASCII form's `UNIONINDEX`).
/// Tracks and arcs as KiCad's ATRACK6 and AARC6 parsers read them; the Text offset found by
/// matching every Texts6 record of fastino (553 records, 38 in unions) and hifive1 (379, 88)
/// with Altium's own ASCII save of the same board. Regions keep `UNIONINDEX` in their
/// property text. No corpus board has a Fill, Via or Pad in a union, so their offsets are not
/// known and binary Fills, Vias and Pads import outside any union.
const TRACK_UNION_OFFSET: usize = 36;
const ARC_UNION_OFFSET: usize = 48;
const TEXT_UNION_OFFSET: usize = 119;

/// The `u32` union index at `offset`, or 0 when the record is too short to have one.
fn union_index_at(data: &[u8], offset: usize) -> u32 {
    data.get(offset..offset + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
}

/// The real layer of a primitive on mechanical layer 17 or above. The 8-bit layer byte only
/// reaches MECHANICAL16, so Altium stores such primitives there and puts the real layer's V7 ID
/// (`0x0102_0000 + n`) at `offset` in the record body, at the offsets KiCad's reader uses.
fn v7_mechanical_layer(data: &[u8], offset: usize) -> Option<String> {
    let bytes = data.get(offset..offset + 4)?;
    let id = u32::from_le_bytes(bytes.try_into().ok()?);
    let n = id.checked_sub(0x0102_0000)?;
    (17..=1024).contains(&n).then(|| format!("MECHANICAL{n}"))
}

/// Decode an Arc primitive body (after the type byte and `u32` length).
pub fn decode_arc(data: &[u8]) -> Result<AltiumArc, AltiumError> {
    let (mut common, off) = decode_common(data, "Arcs6")?;
    let mut r = Reader::new("Arcs6", &data[off..]);
    let center_x_nm = altium_units_to_nm(r.read_i32()? as i64);
    let center_y_nm = altium_units_to_nm(r.read_i32()? as i64);
    let radius_nm = altium_units_to_nm(r.read_i32()? as i64);
    let start_angle_deg = r.read_f64()?;
    let end_angle_deg = r.read_f64()?;
    let width_nm = altium_units_to_nm(r.read_i32()? as i64);
    let subpoly_index = if r.remaining() >= 2 {
        r.read_i16()?
    } else {
        0
    };
    if let Some(layer) = v7_mechanical_layer(data, 52) {
        common.layer = layer;
    }
    common.union_index = union_index_at(data, ARC_UNION_OFFSET);
    let properties = binary_primitive_properties("Arc", &common.layer, data);
    Ok(AltiumArc {
        common,
        center_x_nm,
        center_y_nm,
        radius_nm,
        start_angle_deg,
        end_angle_deg,
        width_nm,
        subpoly_index,
        properties,
    })
}

/// Decode a Track primitive body (after the type byte and `u32` length).
pub fn decode_track(data: &[u8]) -> Result<AltiumTrack, AltiumError> {
    let (mut common, off) = decode_common(data, "Tracks6")?;
    let mut r = Reader::new("Tracks6", &data[off..]);
    let x1_nm = altium_units_to_nm(r.read_i32()? as i64);
    let y1_nm = altium_units_to_nm(r.read_i32()? as i64);
    let x2_nm = altium_units_to_nm(r.read_i32()? as i64);
    let y2_nm = altium_units_to_nm(r.read_i32()? as i64);
    let width_nm = altium_units_to_nm(r.read_i32()? as i64);
    let subpoly_index = if r.remaining() >= 2 {
        r.read_i16()?
    } else {
        0
    };
    if let Some(layer) = v7_mechanical_layer(data, 41) {
        common.layer = layer;
    }
    common.union_index = union_index_at(data, TRACK_UNION_OFFSET);
    let properties = binary_primitive_properties("Track", &common.layer, data);
    Ok(AltiumTrack {
        common,
        x1_nm,
        y1_nm,
        x2_nm,
        y2_nm,
        width_nm,
        subpoly_index,
        properties,
    })
}

/// Decode a Fill primitive body (after the type byte and `u32` length).
pub fn decode_fill(data: &[u8]) -> Result<AltiumFill, AltiumError> {
    let (mut common, off) = decode_common(data, "Fills6")?;
    let mut r = Reader::new("Fills6", &data[off..]);
    let x1_nm = altium_units_to_nm(r.read_i32()? as i64);
    let y1_nm = altium_units_to_nm(r.read_i32()? as i64);
    let x2_nm = altium_units_to_nm(r.read_i32()? as i64);
    let y2_nm = altium_units_to_nm(r.read_i32()? as i64);
    let rotation_deg = r.read_f64()?;
    if let Some(layer) = v7_mechanical_layer(data, 42) {
        common.layer = layer;
    }
    let properties = binary_primitive_properties("Fill", &common.layer, data);
    Ok(AltiumFill {
        common,
        x1_nm,
        y1_nm,
        x2_nm,
        y2_nm,
        rotation_deg,
        properties,
    })
}

/// Decode a Via primitive body (after the type byte and `u32` length).
pub fn decode_via(data: &[u8]) -> Result<AltiumVia, AltiumError> {
    let (common, off) = decode_common(data, "Vias6")?;
    let mut r = Reader::new("Vias6", &data[off..]);
    let x_nm = altium_units_to_nm(r.read_i32()? as i64);
    let y_nm = altium_units_to_nm(r.read_i32()? as i64);
    let diameter_nm = altium_units_to_nm(r.read_i32()? as i64);
    let hole_size_nm = altium_units_to_nm(r.read_i32()? as i64);
    let start_layer_id = r.read_u8()?;
    let end_layer_id = r.read_u8()?;
    let mut properties = binary_primitive_properties("Via", &common.layer, data);
    // The solder mask expansion, under the keys of the ASCII form: the expansion (CSE) at
    // offset 54, the manual flag in byte 66 (KiCad's parser reads the same), and in longer
    // records the from-hole-edge flag in byte 258. KiCad reads that flag from byte 67, but
    // byte 67 is 1 on every via of the corpus boards whatever the flag; byte 258 matches
    // SOLDERMASKEXPANSIONFROMHOLEEDGE in Altium's own ASCII save of fastino (set), hifive1 and
    // edp_adapter (not set). Records too short for byte 258 (older versions, such as
    // edp_adapter's 209-byte ones) have no flag, so the expansion is from the pad edge.
    if data.len() > 74 {
        let expansion = i32::from_le_bytes(data[54..58].try_into().expect("4 bytes"));
        let manual = data[66] & 0x02 != 0;
        properties.push(("SOLDERMASKEXPANSIONMODE".to_owned(), if manual { "Manual" } else { "Rule" }.to_owned()));
        properties.push(("CSE".to_owned(), format!("{}mil", f64::from(expansion) / 10_000.0)));
        if data.get(258).is_some_and(|b| b & 0x01 != 0) {
            properties.push(("SOLDERMASKEXPANSIONFROMHOLEEDGE".to_owned(), "TRUE".to_owned()));
        }
    }
    Ok(AltiumVia {
        common,
        x_nm,
        y_nm,
        diameter_nm,
        hole_size_nm,
        start_layer: layer_id_to_name(start_layer_id).to_owned(),
        end_layer: layer_id_to_name(end_layer_id).to_owned(),
        properties,
    })
}

/// Decode a single Pad record starting at `record_type` (`0x02`), returning `(AltiumPad, bytes_consumed)`.
pub fn decode_pad_record(data: &[u8]) -> Result<(AltiumPad, usize), AltiumError> {
    let mut r = Reader::new("Pads6", data);
    let rtype = r.read_u8()?;
    if rtype != 0x02 {
        return Err(AltiumError::InvalidRecordType {
            stream: "Pads6".to_owned(),
            found: rtype,
        });
    }

    let mut subs: [&[u8]; 6] = [&[]; 6];
    for slot in &mut subs {
        let len = r.read_u32()? as usize;
        *slot = r.read_bytes(len)?;
    }

    let name = decode_pascal_short_string(subs[0]);
    let body = subs[4];
    let (common, off) = decode_common(body, "Pads6")?;
    let mut br = Reader::new("Pads6", &body[off..]);
    let x_nm = altium_units_to_nm(br.read_i32()? as i64);
    let y_nm = altium_units_to_nm(br.read_i32()? as i64);
    let x_size_top_nm = altium_units_to_nm(br.read_i32()? as i64);
    let y_size_top_nm = altium_units_to_nm(br.read_i32()? as i64);
    let x_size_mid_nm = altium_units_to_nm(br.read_i32()? as i64);
    let y_size_mid_nm = altium_units_to_nm(br.read_i32()? as i64);
    let x_size_bot_nm = altium_units_to_nm(br.read_i32()? as i64);
    let y_size_bot_nm = altium_units_to_nm(br.read_i32()? as i64);
    let hole_size_nm = altium_units_to_nm(br.read_i32()? as i64);
    let mut shape_top = br.read_u8()?;
    let mut shape_mid = br.read_u8()?;
    let mut shape_bot = br.read_u8()?;
    let rotation_deg = br.read_f64()?;
    let plated = br.read_u8()? != 0;

    let mut properties = binary_primitive_properties("Pad", &common.layer, &data[..r.pos]);

    // Trailing body bytes: the paste and solder mask expansions (CPE at 86, CSE at 90, i32 in
    // Altium units) and their modes (CPEV at 101, CSEV at 102: 1=Rule, 2=Manual), as in KiCad's
    // APAD6 parser.
    if body.len() >= 103 {
        let expansion = |at: usize| {
            let v = i32::from_le_bytes(body[at..at + 4].try_into().expect("4 bytes"));
            format!("{}mil", f64::from(v) / 10_000.0)
        };
        properties.push(("CPE".to_owned(), expansion(86)));
        properties.push(("CSE".to_owned(), expansion(90)));
        match body[101] {
            1 => properties.push(("PASTEMASKEXPANSIONMODE".to_owned(), "Rule".to_owned())),
            2 => properties.push(("PASTEMASKEXPANSIONMODE".to_owned(), "Manual".to_owned())),
            _ => {}
        }
        match body[102] {
            1 => properties.push(("SOLDERMASKEXPANSIONMODE".to_owned(), "Rule".to_owned())),
            2 => properties.push(("SOLDERMASKEXPANSIONMODE".to_owned(), "Manual".to_owned())),
            _ => {}
        }
    }

    // Optional subs[5] size-and-shape block (KiCad APAD6_SIZE_AND_SHAPE, 596+ bytes):
    //   0..116:   inner_size[29].x (i32 LE)
    //   116..232: inner_size[29].y (i32 LE)
    //   232..261: inner_shape[29] (u8)
    //   261:      skip byte
    //   262:      holeshape (u8; 0=Round, 1=Square, 2=Slot)
    //   263..267: slotsize / HOLEWIDTH (i32 LE, Altium internal units)
    //   267..275: slotrotation (f64 LE)
    //   275..403: holeoffset[32].x (i32 LE)
    //   403..531: holeoffset[32].y (i32 LE)
    //   531:      skip byte
    //   532..564: alt_shape[32] (u8; 9=ALTIUM_PAD_SHAPE_ALT::ROUNDRECT)
    //   564..596: cornerradius[32] (u8)
    let s5 = subs[5];
    if s5.len() >= 596 {
        let hole_shape = s5[262];
        if hole_shape != 0 {
            properties.push(("HOLETYPE".to_owned(), hole_shape.to_string()));
        }
        let hole_width_units = i32::from_le_bytes([s5[263], s5[264], s5[265], s5[266]]);
        if hole_width_units > 0 {
            properties.push((
                "HOLEWIDTH".to_owned(),
                format_altium_units_as_mil(hole_width_units),
            ));
        }
        let x_off0 = i32::from_le_bytes([s5[275], s5[276], s5[277], s5[278]]);
        let y_off0 = i32::from_le_bytes([s5[403], s5[404], s5[405], s5[406]]);
        if x_off0 != 0 {
            properties.push(("PADXOFFSET0".to_owned(), format_altium_units_as_mil(x_off0)));
        }
        if y_off0 != 0 {
            properties.push(("PADYOFFSET0".to_owned(), format_altium_units_as_mil(y_off0)));
        }
        if s5[532] == 9 {
            shape_top = 9;
        }
        if s5[533] == 9 {
            shape_mid = 9;
        }
        if s5[563] == 9 {
            shape_bot = 9;
        }
    }

    Ok((
        AltiumPad {
            common,
            name,
            x_nm,
            y_nm,
            x_size_top_nm,
            y_size_top_nm,
            x_size_mid_nm,
            y_size_mid_nm,
            x_size_bot_nm,
            y_size_bot_nm,
            hole_size_nm,
            shape_top,
            shape_mid,
            shape_bot,
            rotation_deg,
            plated,
            properties,
        },
        r.pos,
    ))
}

/// Decode a single Text record starting at `record_type` (`0x05`), returning `(AltiumText, bytes_consumed)`.
pub fn decode_text_record(
    data: &[u8],
    wide_strings: &[String],
) -> Result<(AltiumText, usize), AltiumError> {
    let mut r = Reader::new("Texts6", data);
    let rtype = r.read_u8()?;
    if rtype != 0x05 {
        return Err(AltiumError::InvalidRecordType {
            stream: "Texts6".to_owned(),
            found: rtype,
        });
    }
    let body_len = r.read_u32()? as usize;
    let body = r.read_bytes(body_len)?;
    let str_len = r.read_u32()? as usize;
    let str_bytes = r.read_bytes(str_len)?;

    let (mut common, off) = decode_common(body, "Texts6")?;
    if let Some(layer) = v7_mechanical_layer(body, 226) {
        common.layer = layer;
    }
    common.union_index = union_index_at(body, TEXT_UNION_OFFSET);
    let mut br = Reader::new("Texts6", &body[off..]);
    let x_nm = altium_units_to_nm(br.read_i32()? as i64);
    let y_nm = altium_units_to_nm(br.read_i32()? as i64);
    let height_nm = altium_units_to_nm(br.read_i32()? as i64);
    let _font_kind = br.read_u16()?;
    let rotation_deg = br.read_f64()?;
    let is_mirrored = br.read_u8()? != 0;
    let stroke_width_nm = altium_units_to_nm(br.read_i32()? as i64);
    // Two flag bytes follow the stroke width: IsComment, then IsDesignator.
    let is_comment = br.read_u8().is_ok_and(|b| b != 0);
    let is_designator = br.read_u8().is_ok_and(|b| b != 0);

    // Check optional WideStrings index near the end of the body if present,
    // otherwise fall back to the inline Pascal string.
    let mut text = decode_pascal_short_string(str_bytes);
    if body.len() >= 119 {
        let idx = i32::from_le_bytes([body[115], body[116], body[117], body[118]]);
        if idx >= 0
            && let Some(wide) = wide_strings.get(idx as usize)
        {
            text = wide.clone();
        }
    }

    let properties = binary_primitive_properties("Text", &common.layer, &data[..r.pos]);
    Ok((
        AltiumText {
            common,
            x_nm,
            y_nm,
            height_nm,
            stroke_width_nm,
            rotation_deg,
            is_mirrored,
            is_comment,
            is_designator,
            text,
            properties,
        },
        r.pos,
    ))
}

/// Decode a Region / BoardRegion / ShapeBasedRegion body (after `0x0B` + `u32` len).
pub fn decode_region(data: &[u8], stream: &str, shape_based: bool) -> Result<AltiumRegion, AltiumError> {
    let (mut common, _) = decode_common(data, stream)?;
    let mut r = Reader::new(stream, data);
    // layer u8, flags u8 x2, net u16, polygon u16, component u16, 5 bytes, hole count u16, 2 bytes.
    let hdr = r.read_bytes(18)?;
    let hole_count = u16::from_le_bytes([hdr[14], hdr[15]]) as usize;
    let prop_len = r.read_u32()? as usize;
    let prop_bytes = r.read_bytes(prop_len)?;
    let mut properties = parse_property_list(&decode_latin1(prop_bytes));
    properties.push(("RAW_BINARY_RECORD".to_owned(), encode_hex(data)));

    if let Some(layer) = get_prop(&properties, "V7_LAYER").or_else(|| get_prop(&properties, "LAYER_V7")) {
        common.layer = layer.to_owned();
    } else if let Some(layer) = get_prop(&properties, "LAYER") {
        common.layer = layer.to_owned();
    }

    common.union_index = get_prop(&properties, "UNIONINDEX").and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let name = get_prop(&properties, "NAME").unwrap_or("").to_owned();
    let kind = get_prop(&properties, "KIND")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let subpoly_index = get_prop(&properties, "SUBPOLYINDEX")
        .and_then(|s| s.parse().ok())
        .unwrap_or(-1);
    let is_board_cutout = get_prop(&properties, "ISBOARDCUTOUT")
        .is_some_and(|s| s.eq_ignore_ascii_case("TRUE"));
    let is_keepout = get_prop(&properties, "KEEPOUT")
        .is_some_and(|s| s.eq_ignore_ascii_case("TRUE"));

    let vcount = r.read_u32()? as usize;
    let mut outline = Vec::new();
    let mut arcs = Vec::new();
    if shape_based {
        // ShapeBasedRegions6 stores 37-byte segments (kind: u8, x: i32, y: i32, cx: i32, cy: i32, radius: i32, sa: f64, ea: f64).
        let max_verts = r.remaining() / 37;
        if vcount > max_verts {
            return Err(AltiumError::TruncatedStream {
                stream: stream.to_owned(),
                offset: r.pos,
            });
        }
        outline.reserve(vcount);
        arcs.reserve(vcount);
        for _ in 0..vcount {
            let kind = r.read_u8()?;
            let x_nm = altium_units_to_nm(r.read_i32()? as i64);
            let y_nm = altium_units_to_nm(r.read_i32()? as i64);
            let cx_nm = altium_units_to_nm(r.read_i32()? as i64);
            let cy_nm = altium_units_to_nm(r.read_i32()? as i64);
            let radius_nm = altium_units_to_nm(r.read_i32()? as i64);
            let start_deg = r.read_f64()?;
            let end_deg = r.read_f64()?;
            outline.push(RegionVertex { x_nm, y_nm });
            arcs.push((kind == 1).then_some(RegionArc {
                cx_nm,
                cy_nm,
                radius_nm,
                start_deg,
                end_deg,
            }));
        }
    } else {
        let max_verts = r.remaining() / 16;
        if vcount > max_verts {
            return Err(AltiumError::TruncatedStream {
                stream: stream.to_owned(),
                offset: r.pos,
            });
        }
        outline.reserve(vcount);
        for _ in 0..vcount {
            let x_nm = altium_f64_to_nm(r.read_f64()?);
            let y_nm = altium_f64_to_nm(r.read_f64()?);
            outline.push(RegionVertex { x_nm, y_nm });
        }
    }
    // Holes follow the outline: a u32 vertex count, then x and y as f64 per vertex. A record
    // that ends early keeps the holes read so far.
    let mut holes = Vec::with_capacity(hole_count.min(1024));
    for _ in 0..hole_count {
        if r.remaining() < 4 {
            break;
        }
        let n = r.read_u32()? as usize;
        if n > r.remaining() / 16 {
            break;
        }
        let mut hole = Vec::with_capacity(n);
        for _ in 0..n {
            let x_nm = altium_f64_to_nm(r.read_f64()?);
            let y_nm = altium_f64_to_nm(r.read_f64()?);
            hole.push(RegionVertex { x_nm, y_nm });
        }
        holes.push(hole);
    }

    Ok(AltiumRegion {
        common,
        name,
        kind,
        subpoly_index,
        is_board_cutout,
        is_keepout,
        outline,
        arcs,
        holes,
        properties,
    })
}

/// Decode a ComponentBody body (after `0x0C` + `u32` len).
pub fn decode_component_body(data: &[u8]) -> Result<AltiumComponentBody, AltiumError> {
    let (mut common, _) = decode_common(data, "ComponentBodies6")?;
    let mut r = Reader::new("ComponentBodies6", data);
    let _hdr = r.read_bytes(18)?;
    let prop_len = r.read_u32()? as usize;
    let prop_bytes = r.read_bytes(prop_len)?;
    let mut properties = parse_property_list(&decode_latin1(prop_bytes));
    properties.push(("RAW_BINARY_RECORD".to_owned(), encode_hex(data)));

    if let Some(layer) = get_prop(&properties, "V7_LAYER") {
        common.layer = layer.to_owned();
    } else if let Some(layer) = get_prop(&properties, "LAYER") {
        common.layer = layer.to_owned();
    }

    let name = get_prop(&properties, "NAME").unwrap_or("").to_owned();
    let standoff_height_nm = get_prop(&properties, "STANDOFFHEIGHT")
        .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        .unwrap_or(0);
    let overall_height_nm = get_prop(&properties, "OVERALLHEIGHT")
        .and_then(|s| parse_ascii_coord_to_nm(s).ok())
        .unwrap_or(0);

    let vcount = r.read_u32()? as usize;
    let max_verts = r.remaining() / 16;
    if vcount > max_verts {
        return Err(AltiumError::TruncatedStream {
            stream: "ComponentBodies6".to_owned(),
            offset: r.pos,
        });
    }
    let mut outline = Vec::with_capacity(vcount);
    for _ in 0..vcount {
        let x_nm = altium_f64_to_nm(r.read_f64()?);
        let y_nm = altium_f64_to_nm(r.read_f64()?);
        outline.push(RegionVertex { x_nm, y_nm });
    }

    Ok(AltiumComponentBody {
        common,
        name,
        standoff_height_nm,
        overall_height_nm,
        outline,
        properties,
    })
}

fn read_header_count(cfb: &CfbFile<'_>, storage: &str) -> Result<Option<usize>, AltiumError> {
    let path = format!("{storage}/Header");
    if !cfb.stream_exists(&path) {
        return Ok(None);
    }
    let hdr = cfb.read_stream(&path)?;
    if hdr.len() < 4 {
        return Err(AltiumError::TruncatedStream {
            stream: path,
            offset: 0,
        });
    }
    Ok(Some(u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize))
}

fn read_wide_strings(cfb: &CfbFile<'_>) -> Result<Vec<String>, AltiumError> {
    if !cfb.stream_exists("WideStrings6/Data") {
        return Ok(Vec::new());
    }
    let data = cfb.read_stream("WideStrings6/Data")?;
    let mut r = Reader::new("WideStrings6", &data);
    let mut out = Vec::new();
    while r.remaining() > 0 {
        let idx = r.read_u32()? as usize;
        let byte_len = r.read_u32()? as usize;
        let s = if byte_len <= 2 {
            if r.remaining() >= 2 && r.buf[r.pos] == 0 && r.buf[r.pos + 1] == 0 {
                let _ = r.read_bytes(2)?;
            }
            String::new()
        } else {
            let raw = r.read_bytes(byte_len)?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|&u| u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        };
        if idx >= out.len() {
            out.resize(idx + 1, String::new());
        }
        out[idx] = s;
    }
    Ok(out)
}

fn decode_property_stream(
    cfb: &CfbFile<'_>,
    storage: &str,
    kind: PropertyRecordKind,
    has_u16_prefix: bool,
) -> Result<Vec<AltiumPropertyRecord>, AltiumError> {
    let out = decode_property_records(cfb, storage, kind, has_u16_prefix)?;
    if let Some(expected) = read_header_count(cfb, storage)?
        && expected != out.len()
    {
        return Err(AltiumError::RecordCountMismatch {
            stream: storage.to_owned(),
            header: expected,
            decoded: out.len(),
        });
    }
    Ok(out)
}

/// The records of a property-text stream, without checking the header's record count.
fn decode_property_records(
    cfb: &CfbFile<'_>,
    storage: &str,
    kind: PropertyRecordKind,
    has_u16_prefix: bool,
) -> Result<Vec<AltiumPropertyRecord>, AltiumError> {
    let data_path = format!("{storage}/Data");
    if !cfb.stream_exists(&data_path) {
        return Ok(Vec::new());
    }
    let data = cfb.read_stream(&data_path)?;
    let mut r = Reader::new(storage, &data);
    let mut out = Vec::new();
    while r.remaining() > 0 {
        if has_u16_prefix {
            let _prefix = r.read_u16()?;
        }
        let len = r.read_u32()? as usize;
        let raw = r.read_bytes(len)?;
        let props: PropertyList = parse_property_list(&decode_latin1(raw));
        out.push(AltiumPropertyRecord {
            kind: kind.clone(),
            properties: props,
        });
    }
    Ok(out)
}

fn decode_typed_stream<T>(
    cfb: &CfbFile<'_>,
    storage: &str,
    expected_type: u8,
    unknown_records: &mut Vec<UnknownRecord>,
    mut decode_fn: impl FnMut(&[u8]) -> Result<T, AltiumError>,
) -> Result<Vec<T>, AltiumError> {
    let data_path = format!("{storage}/Data");
    if !cfb.stream_exists(&data_path) {
        return Ok(Vec::new());
    }
    let data = cfb.read_stream(&data_path)?;
    let mut r = Reader::new(storage, &data);
    let mut out = Vec::new();
    let mut stream_unknown = 0usize;
    while r.remaining() > 0 {
        let rtype = r.read_u8()?;
        let len = r.read_u32()? as usize;
        let body = r.read_bytes(len)?;
        if rtype != expected_type {
            unknown_records.push(UnknownRecord {
                source: storage.to_owned(),
                record_type: format!("0x{rtype:02x}"),
            });
            stream_unknown += 1;
            continue;
        }
        out.push(decode_fn(body)?);
    }
    if let Some(expected) = read_header_count(cfb, storage)?
        && expected != out.len() + stream_unknown
    {
        return Err(AltiumError::RecordCountMismatch {
            stream: storage.to_owned(),
            header: expected,
            decoded: out.len() + stream_unknown,
        });
    }
    Ok(out)
}

/// Altium CircuitStudio's `Board6` storage name.
const CIRCUIT_STUDIO_BOARD6: &str = "88857D7F1DF64F7BBB61848C965636";

/// Altium CircuitStudio `.CSPcbDoc` files are Altium binary boards whose storages have GUID
/// names. The table is KiCad's (`pcb_io_altium_circuit_studio.cpp`).
const CIRCUIT_STUDIO_STORAGES: [(&str, &str); 19] = [
    ("00C595EB90524FFC8C3BD9670020A2", "Arcs6"),
    (CIRCUIT_STUDIO_BOARD6, "Board6"),
    ("8957CF30F167408D9D263D23FE7C89", "BoardRegions"),
    ("847EFBF87A5149B1AA326A52AD6357", "Classes6"),
    ("465416896A15486999A39C643935D2", "Components6"),
    ("1849D9B5512D452A93EABF4E40B122", "ComponentBodies6"),
    ("16C81DBC13C447FF8B42A426677F3C", "Dimensions6"),
    ("4E83BDC3253747F08E9006D7F57020", "Fills6"),
    ("C0F7599ECC6A4D648DF5BB557679AF", "Models"),
    ("D95A0DA2FE9047779A5194C127F30B", "Nets6"),
    ("47D69BC5107A4B8DB8DAA23E39C238", "Pads6"),
    ("D7038392280E4E229B9D9B5426B295", "Polygons6"),
    ("FFDDC21382BB42FE8A7D0C328D272C", "Regions6"),
    ("48B2FA96DB7546818752B34373D6C6", "Rules6"),
    ("D5F54B536E124FB89E2D51B1121508", "ShapeBasedRegions6"),
    ("349ABBB211DB4F5B8AE41B1B49555A", "Texts6"),
    ("530C20C225354B858B2578CAB8C08D", "Tracks6"),
    ("CA5F5989BCDB404DA70A9D1D3D5758", "Vias6"),
    ("87FBF0C5BC194B909FF42199450A76", "WideStrings6"),
];

/// Decode a binary Altium `.PcbDoc` container into an [`AltiumBoardDoc`].
pub fn decode_pcbdoc_binary(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    let mut cfb = CfbFile::parse(data)?;
    if !cfb.stream_exists("Board6/Data") && cfb.stream_exists(&format!("{CIRCUIT_STUDIO_BOARD6}/Data")) {
        for (guid, name) in CIRCUIT_STUDIO_STORAGES {
            cfb.rename_storage(guid, name);
        }
    }
    let mut doc = AltiumBoardDoc::new(AltiumFileFormat::Binary);
    let wide_strings = read_wide_strings(&cfb)?;

    // Property-text streams
    doc.board = decode_property_stream(&cfb, "Board6", PropertyRecordKind::Board, false)?;
    doc.classes = decode_property_stream(&cfb, "Classes6", PropertyRecordKind::Class, false)?;
    doc.nets = decode_property_stream(&cfb, "Nets6", PropertyRecordKind::Net, false)?;
    doc.components =
        decode_property_stream(&cfb, "Components6", PropertyRecordKind::Component, false)?;
    doc.polygons = decode_property_stream(&cfb, "Polygons6", PropertyRecordKind::Polygon, false)?;
    doc.rules = decode_property_stream(&cfb, "Rules6", PropertyRecordKind::Rule, true)?;
    doc.dimensions =
        decode_property_stream(&cfb, "Dimensions6", PropertyRecordKind::Dimension, true)?;
    doc.differential_pairs = decode_property_stream(
        &cfb,
        "DifferentialPairs6",
        PropertyRecordKind::DifferentialPair,
        false,
    )?;
    for storage in cfb.storages() {
        if storage.contains("Violation") && storage != "WaivedViolations" {
            let mut recs =
                decode_property_stream(&cfb, storage, PropertyRecordKind::Violation, false)?;
            doc.violations.append(&mut recs);
        }
    }

    for opt_storage in [
        "Advanced Placer Options6",
        "Design Rule Checker Options6",
        "Pin Swap Options6",
    ] {
        // Option streams hold one settings record; some files' headers count 0 for it.
        let mut recs =
            decode_property_records(&cfb, opt_storage, PropertyRecordKind::Options, false)?;
        doc.options.append(&mut recs);
    }

    // Binary primitive streams
    doc.arcs = decode_typed_stream(&cfb, "Arcs6", 0x01, &mut doc.unknown_records, decode_arc)?;
    doc.vias = decode_typed_stream(&cfb, "Vias6", 0x03, &mut doc.unknown_records, decode_via)?;
    doc.tracks =
        decode_typed_stream(&cfb, "Tracks6", 0x04, &mut doc.unknown_records, decode_track)?;
    doc.fills = decode_typed_stream(&cfb, "Fills6", 0x06, &mut doc.unknown_records, decode_fill)?;
    doc.regions =
        decode_typed_stream(&cfb, "Regions6", 0x0B, &mut doc.unknown_records, |b| {
            decode_region(b, "Regions6", false)
        })?;
    doc.shape_based_regions = decode_typed_stream(
        &cfb,
        "ShapeBasedRegions6",
        0x0B,
        &mut doc.unknown_records,
        |b| decode_region(b, "ShapeBasedRegions6", true),
    )?;
    doc.board_regions = decode_typed_stream(
        &cfb,
        "BoardRegions",
        0x0B,
        &mut doc.unknown_records,
        |b| decode_region(b, "BoardRegions", false),
    )?;
    doc.component_bodies = decode_typed_stream(
        &cfb,
        "ComponentBodies6",
        0x0C,
        &mut doc.unknown_records,
        decode_component_body,
    )?;
    // The body records name their 3D model only by MODELID; the name is in Models/Data (embedded
    // models) and ModelsNoEmbed/Data. Altium's ASCII save writes it as MODEL.NAME.
    let mut model_names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for storage in ["Models", "ModelsNoEmbed"] {
        // A damaged model table only costs the names.
        for m in decode_property_records(&cfb, storage, PropertyRecordKind::Unknown(storage.to_owned()), false)
            .unwrap_or_default()
        {
            if let (Some(id), Some(name)) = (m.get("ID"), m.get("NAME")) {
                model_names.insert(id.trim().to_ascii_uppercase(), name.trim_end_matches('\0').to_owned());
            }
        }
    }
    for body in &mut doc.component_bodies {
        if get_prop(&body.properties, "MODEL.NAME").is_some() {
            continue;
        }
        let Some(name) = get_prop(&body.properties, "MODELID")
            .and_then(|id| model_names.get(&id.trim().to_ascii_uppercase()))
            .cloned()
        else {
            continue;
        };
        let at = body
            .properties
            .iter()
            .position(|(k, _)| k.eq_ignore_ascii_case("MODEL.EMBED"))
            .map_or(body.properties.len(), |i| i + 1);
        body.properties.insert(at, ("MODEL.NAME".to_owned(), name));
    }

    // Union names. A damaged table only costs the names.
    if cfb.stream_exists("UnionNames/Data") {
        doc.union_names = decode_union_names(&cfb.read_stream("UnionNames/Data")?);
    }
    if cfb.stream_exists("SmartUnions/Data") {
        doc.smart_unions = decode_smart_unions(&cfb.read_stream("SmartUnions/Data")?);
    }

    // Pads6 (multi-subrecord format)
    if cfb.stream_exists("Pads6/Data") {
        let pads_data = cfb.read_stream("Pads6/Data")?;
        let mut off = 0usize;
        while off < pads_data.len() {
            let (pad, used) = decode_pad_record(&pads_data[off..])?;
            doc.pads.push(pad);
            off += used;
        }
        if let Some(expected) = read_header_count(&cfb, "Pads6")?
            && expected != doc.pads.len()
        {
            return Err(AltiumError::RecordCountMismatch {
                stream: "Pads6".to_owned(),
                header: expected,
                decoded: doc.pads.len(),
            });
        }
    }

    // Texts6 (body + string format)
    if cfb.stream_exists("Texts6/Data") {
        let texts_data = cfb.read_stream("Texts6/Data")?;
        let mut off = 0usize;
        while off < texts_data.len() {
            let (text, used) = decode_text_record(&texts_data[off..], &wide_strings)?;
            doc.texts.push(text);
            off += used;
        }
        if let Some(expected) = read_header_count(&cfb, "Texts6")?
            && expected != doc.texts.len()
        {
            return Err(AltiumError::RecordCountMismatch {
                stream: "Texts6".to_owned(),
                header: expected,
                decoded: doc.texts.len(),
            });
        }
    }

    Ok(doc)
}

/// The `SmartUnions/Data` stream: per record a `u32` byte length, then a NUL-terminated
/// Latin-1 property text (`|KEY=VALUE|...`), as in `Board6`. Its `Header` holds the record
/// count. Records after a truncated one are dropped (they only cost settings, not items).
/// What the records hold is described in [`super::unions`].
pub fn decode_smart_unions(data: &[u8]) -> Vec<AltiumSmartUnion> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(len) = data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize) {
        let Some(raw) = data.get(at + 4..(at + 4).saturating_add(len)) else {
            break;
        };
        out.push(AltiumSmartUnion { raw: raw.to_vec(), properties: parse_property_list(&decode_latin1(raw)) });
        at += 4 + len;
    }
    out
}

/// The `UnionNames/Data` stream: a `u32` count, then per union its `u32` union index, the
/// `u32` byte length of its name and the name in UTF-16LE (NUL-terminated). Entries after a
/// truncated one are dropped.
pub fn decode_union_names(data: &[u8]) -> std::collections::BTreeMap<u32, String> {
    let mut out = std::collections::BTreeMap::new();
    let u32_at = |i: usize| data.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
    let Some(count) = u32_at(0) else {
        return out;
    };
    let mut i = 4usize;
    for _ in 0..count {
        let (Some(index), Some(len)) = (u32_at(i), u32_at(i + 4)) else {
            break;
        };
        let start = i + 8;
        let Some(bytes) = start.checked_add(len as usize).and_then(|end| data.get(start..end)) else {
            break;
        };
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        let name = String::from_utf16_lossy(&units).trim_end_matches('\0').to_owned();
        if index != 0 && !name.is_empty() {
            out.insert(index, name);
        }
        i = start + len as usize;
    }
    out
}

fn format_altium_units_as_mil(units: i32) -> String {
    let sign = if units < 0 { "-" } else { "" };
    let abs = units.unsigned_abs();
    let whole = abs / 10_000;
    let frac = abs % 10_000;
    if frac == 0 {
        format!("{sign}{whole}mil")
    } else {
        let frac_str = format!("{frac:04}");
        let trimmed = frac_str.trim_end_matches('0');
        format!("{sign}{whole}.{trimmed}mil")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_region_record(props: &[u8], vcount: u32, tail: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        // 18-byte header (13-byte common + 5 bytes including u16 holecount/flags)
        buf.extend_from_slice(&[1u8; 18]);
        buf.extend_from_slice(&(props.len() as u32).to_le_bytes());
        buf.extend_from_slice(props);
        buf.extend_from_slice(&vcount.to_le_bytes());
        buf.extend_from_slice(tail);
        buf
    }

    #[test]
    fn decode_region_preserves_raw_binary_record_with_holes() {
        let props = b"|NAME=Pour1|LAYER=TOP|HOLECOUNT=1|";
        let mut tail = Vec::new();
        // Main contour: 1 vertex (x=0.0, y=0.0)
        tail.extend_from_slice(&0.0f64.to_le_bytes());
        tail.extend_from_slice(&0.0f64.to_le_bytes());
        // Unmodelled hole contour tail: u16 holecount=1, u32 vcount=1, f64 x, f64 y
        tail.extend_from_slice(&1u16.to_le_bytes());
        tail.extend_from_slice(&1u32.to_le_bytes());
        tail.extend_from_slice(&100.0f64.to_le_bytes());
        tail.extend_from_slice(&200.0f64.to_le_bytes());

        let raw = make_region_record(props, 1, &tail);
        let region = decode_region(&raw, "Regions6", false).expect("decode region");
        assert_eq!(region.outline.len(), 1);
        assert_eq!(
            get_prop(&region.properties, "RAW_BINARY_RECORD"),
            Some(encode_hex(&raw).as_str())
        );
    }

    #[test]
    fn decode_region_reads_hole_contours() {
        let props = b"|NAME=Pour|LAYER=TOP|SUBPOLYINDEX=0|";
        let pt = |buf: &mut Vec<u8>, x: f64, y: f64| {
            buf.extend_from_slice(&x.to_le_bytes());
            buf.extend_from_slice(&y.to_le_bytes());
        };
        let mut raw = vec![0u8; 18];
        raw[14..16].copy_from_slice(&2u16.to_le_bytes()); // two holes
        raw.extend_from_slice(&(props.len() as u32).to_le_bytes());
        raw.extend_from_slice(props);
        raw.extend_from_slice(&4u32.to_le_bytes());
        for (x, y) in [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)] {
            pt(&mut raw, x, y);
        }
        for (x0, n) in [(100.0, 3u32), (500.0, 4)] {
            raw.extend_from_slice(&n.to_le_bytes());
            for i in 0..n {
                pt(&mut raw, x0 + f64::from(i) * 10.0, 200.0 + f64::from(i % 2) * 10.0);
            }
        }
        let region = decode_region(&raw, "Regions6", false).expect("decode region");
        assert_eq!(region.outline.len(), 4);
        let sizes: Vec<usize> = region.holes.iter().map(Vec::len).collect();
        assert_eq!(sizes, [3, 4]);
        assert_eq!(region.holes[1][0].x_nm, altium_f64_to_nm(500.0));

        // A record cut short keeps the complete holes before the cut.
        let cut = &raw[..raw.len() - 8];
        let region = decode_region(cut, "Regions6", false).expect("decode truncated region");
        assert_eq!(region.holes.len(), 1);
    }

    #[test]
    fn primitives_on_mechanical_17_and_up_keep_their_layer() {
        // The layer byte says MECHANICAL16 (72); the V7 layer ID after the fixed fields names the
        // real layer. Offsets as in KiCad's reader: track 41, arc 52, fill 42, text 226.
        let body = |len: usize, at: usize, v7: u32| {
            let mut b = vec![0u8; len];
            b[0] = 72;
            b[at..at + 4].copy_from_slice(&v7.to_le_bytes());
            b
        };
        let mech = |n: u32| 0x0102_0000 + n;
        assert_eq!(decode_track(&body(46, 41, mech(17))).unwrap().common.layer, "MECHANICAL17");
        assert_eq!(decode_arc(&body(57, 52, mech(25))).unwrap().common.layer, "MECHANICAL25");
        assert_eq!(decode_fill(&body(47, 42, mech(32))).unwrap().common.layer, "MECHANICAL32");
        let track = decode_track(&body(46, 41, mech(22))).unwrap();
        assert_eq!(get_prop(&track.properties, "LAYER"), Some("MECHANICAL22"));
        // Mechanical 1 to 16 and other layers are what the layer byte says.
        assert_eq!(decode_track(&body(46, 41, mech(16))).unwrap().common.layer, "MECHANICAL16");
        assert_eq!(decode_track(&body(46, 41, 0x0100_0001)).unwrap().common.layer, "MECHANICAL16");
        // Older, shorter records have no V7 layer.
        assert_eq!(decode_track(&body(36, 30, mech(17))).unwrap().common.layer, "MECHANICAL16");

        let mut text = vec![0x05];
        let tb = body(231, 226, mech(26));
        text.extend_from_slice(&(tb.len() as u32).to_le_bytes());
        text.extend_from_slice(&tb);
        text.extend_from_slice(&2u32.to_le_bytes());
        text.extend_from_slice(&[1, b'A']);
        let (t, used) = decode_text_record(&text, &[]).unwrap();
        assert_eq!(used, text.len());
        assert_eq!(t.common.layer, "MECHANICAL26");
        assert_eq!(t.text, "A");
    }

    #[test]
    fn decode_shape_based_region_rejects_truncated_vcount() {
        let props = b"|NAME=Shape1|";
        // Claim 5 vertices of 37 bytes each, but provide only 10 bytes.
        let raw = make_region_record(props, 5, &[0u8; 10]);
        let err = decode_region(&raw, "ShapeBasedRegions6", true).unwrap_err();
        assert!(matches!(err, AltiumError::TruncatedStream { .. }));
    }

    #[test]
    fn decode_pad_record_decodes_trailing_modes_and_subs5() {
        let mut buf = Vec::new();
        buf.push(0x02);
        // subs[0]: Pascal short string "A1"
        let sub0 = [2u8, b'A', b'1'];
        buf.extend_from_slice(&(sub0.len() as u32).to_le_bytes());
        buf.extend_from_slice(&sub0);
        // subs[1..=3]: empty
        for _ in 0..3 {
            buf.extend_from_slice(&0u32.to_le_bytes());
        }
        // subs[4]: 103-byte body (13 common + 48 core + 42 trailing including CPEV=2, CSEV=2)
        let mut body = vec![0u8; 103];
        body[0] = 1; // TopLayer
        body[101] = 2; // PASTEMASKEXPANSIONMODE = Manual
        body[102] = 2; // SOLDERMASKEXPANSIONMODE = Manual
        buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
        buf.extend_from_slice(&body);
        // subs[5]: 596-byte APAD6_SIZE_AND_SHAPE block matching KiCad offsets.
        let mut sub5 = vec![0u8; 596];
        sub5[262] = 2; // holeshape = 2 (Slot)
        sub5[263..267].copy_from_slice(&50_000i32.to_le_bytes()); // slotsize = 5mil
        sub5[275..279].copy_from_slice(&10_000i32.to_le_bytes()); // holeoffset[0].x = 1mil
        sub5[403..407].copy_from_slice(&(-5_000i32).to_le_bytes()); // holeoffset[0].y = -0.5mil
        sub5[532] = 9; // alt_shape[0] (top) = ROUNDRECT (9)
        sub5[533] = 1; // alt_shape[1] (mid) = CIRCLE (1), must NOT become rounded-rect
        sub5[563] = 9; // alt_shape[31] (bottom) = ROUNDRECT (9)
        buf.extend_from_slice(&(sub5.len() as u32).to_le_bytes());
        buf.extend_from_slice(&sub5);

        let (pad, used) = decode_pad_record(&buf).expect("decode pad");
        assert_eq!(used, buf.len());
        assert_eq!(pad.name, "A1");
        assert_eq!(pad.shape_top, 9);
        assert_eq!(pad.shape_mid, 0);
        assert_eq!(pad.shape_bot, 9);
        assert_eq!(
            get_prop(&pad.properties, "PASTEMASKEXPANSIONMODE"),
            Some("Manual")
        );
        assert_eq!(
            get_prop(&pad.properties, "SOLDERMASKEXPANSIONMODE"),
            Some("Manual")
        );
        assert_eq!(get_prop(&pad.properties, "HOLETYPE"), Some("2"));
        assert_eq!(get_prop(&pad.properties, "HOLEWIDTH"), Some("5mil"));
        assert_eq!(get_prop(&pad.properties, "PADXOFFSET0"), Some("1mil"));
        assert_eq!(get_prop(&pad.properties, "PADYOFFSET0"), Some("-0.5mil"));
    }
}
