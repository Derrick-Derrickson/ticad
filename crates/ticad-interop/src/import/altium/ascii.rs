//! ASCII Altium `.PcbDoc` decoder.
//!
//! Decodes line-oriented `|KEY=VALUE|...` ASCII PcbDoc files into the exact same
//! typed [`AltiumBoardDoc`] records as the binary decoder.

use super::records::{
    get_prop, parse_ascii_coord_to_nm, parse_property_list, AltiumArc, AltiumBoardDoc,
    AltiumComponentBody, AltiumError, AltiumFileFormat, AltiumFill, AltiumPad,
    AltiumPropertyRecord, AltiumRegion, AltiumText, AltiumTrack, AltiumVia, PrimitiveCommon,
    PropertyList, PropertyRecordKind, RegionArc, RegionVertex, UnknownRecord,
};

fn parse_flags(props: &PropertyList) -> u16 {
    let mut flags: u16 = 0;
    if get_prop(props, "SELECTION").is_some_and(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0001;
    }
    if get_prop(props, "POLYGONOUTLINE").is_some_and(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0002;
    }
    if get_prop(props, "LOCKED").is_none_or(|s| !s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0004;
    }
    if get_prop(props, "USERROUTED").is_none_or(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0008;
    }
    if get_prop(props, "TEARDROP").is_some_and(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0010;
    }
    if get_prop(props, "TENTINGTOP").is_some_and(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0020;
    }
    if get_prop(props, "TENTINGBOTTOM").is_some_and(|s| s.eq_ignore_ascii_case("TRUE")) {
        flags |= 0x0040;
    }
    let is_region = get_prop(props, "RECORD")
        .is_some_and(|r| r.eq_ignore_ascii_case("Region") || r.eq_ignore_ascii_case("ComponentBody"));
    let layer = get_prop(props, "V7_LAYER")
        .or_else(|| get_prop(props, "LAYER_V7"))
        .or_else(|| get_prop(props, "LAYER"))
        .unwrap_or("UNKNOWN");
    if !is_region
        && !layer.eq_ignore_ascii_case("KEEPOUT")
        && get_prop(props, "KEEPOUT").is_some_and(|s| s.eq_ignore_ascii_case("TRUE"))
    {
        flags |= 0x0200;
    }
    flags
}

fn canonical_ascii_layer(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("PLANE")
        && let Ok(n) = rest.parse::<u8>()
        && (1..=16).contains(&n)
    {
        return format!("INTERNALPLANE{n}");
    }
    raw.to_owned()
}

fn parse_common(props: &PropertyList) -> PrimitiveCommon {
    // Regions keep their real layer in V7_LAYER, other primitives on mechanical layer 17 and up
    // in LAYER_V7 (LAYER says MECHANICAL16 there).
    let raw_layer = get_prop(props, "V7_LAYER")
        .or_else(|| get_prop(props, "LAYER_V7"))
        .or_else(|| get_prop(props, "LAYER"))
        .unwrap_or("UNKNOWN");
    let layer = canonical_ascii_layer(raw_layer);
    let net_index = get_prop(props, "NET")
        .and_then(|s| s.parse::<i16>().ok())
        .filter(|&v| v >= 0);
    let polygon_index = get_prop(props, "POLYGON")
        .and_then(|s| s.parse::<i16>().ok())
        .filter(|&v| v >= 0);
    let component_index = get_prop(props, "COMPONENT")
        .and_then(|s| s.parse::<i16>().ok())
        .filter(|&v| v >= 0);

    PrimitiveCommon {
        layer,
        flags: parse_flags(props),
        net_index,
        polygon_index,
        component_index,
        plane_outline: get_prop(props, "POLYGON").is_some_and(|s| s.trim() == "-2"),
        union_index: get_prop(props, "UNIONINDEX").and_then(|s| s.trim().parse().ok()).unwrap_or(0),
    }
}

fn required_coord(props: &PropertyList, key: &str) -> Result<i64, AltiumError> {
    let val = get_prop(props, key)
        .ok_or_else(|| AltiumError::InvalidField(format!("missing coordinate key: {key}")))?;
    parse_ascii_coord_to_nm(val)
}

fn opt_coord(props: &PropertyList, key: &str) -> Result<Option<i64>, AltiumError> {
    match get_prop(props, key) {
        Some(v) => Ok(Some(parse_ascii_coord_to_nm(v)?)),
        None => Ok(None),
    }
}

fn coord_or_zero(props: &PropertyList, key: &str) -> Result<i64, AltiumError> {
    Ok(opt_coord(props, key)?.unwrap_or(0))
}

fn angle(props: &PropertyList, key: &str) -> f64 {
    get_prop(props, key)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn pad_shape_code(s: &str) -> u8 {
    match s.trim().to_ascii_uppercase().as_str() {
        "ROUND" => 1,
        "RECTANGLE" | "RECTANGULAR" => 2,
        "OCTAGON" | "OCTAGONAL" => 3,
        "ROUNDEDRECTANGLE" | "ROUNDED RECTANGLE" => 9,
        _ => 1,
    }
}

fn decode_ascii_outline(props: &PropertyList) -> Result<Vec<RegionVertex>, AltiumError> {
    let Some(count_str) = get_prop(props, "MAINCONTOURVERTEXCOUNT") else {
        return Ok(Vec::new());
    };
    let count: usize = count_str.trim().parse().map_err(|_| {
        AltiumError::InvalidField(format!("invalid MAINCONTOURVERTEXCOUNT: {count_str}"))
    })?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let (x_prefix, y_prefix) = if get_prop(props, "VX0").is_some() {
        ("VX", "VY")
    } else if get_prop(props, "MVX0").is_some() {
        ("MVX", "MVY")
    } else {
        return Err(AltiumError::InvalidField(
            "MAINCONTOURVERTEXCOUNT > 0 but neither VX0 nor MVX0 is present".to_owned(),
        ));
    };
    // Each vertex needs two properties, so a count beyond that is malformed: the loop stops at
    // the first missing vertex, and the allocation must not trust the count.
    let mut outline = Vec::with_capacity(count.min(props.len()));
    for i in 0..count {
        let vx = required_coord(props, &format!("{x_prefix}{i}"))?;
        let vy = required_coord(props, &format!("{y_prefix}{i}"))?;
        outline.push(RegionVertex { x_nm: vx, y_nm: vy });
    }
    Ok(outline)
}

/// Hole contours of an ASCII Region (`HOLECOUNT`, `HOLEnVERTEXCOUNT`, `HnVXi`/`HnVYi`).
fn decode_ascii_holes(props: &PropertyList) -> Result<Vec<Vec<RegionVertex>>, AltiumError> {
    let count = get_prop(props, "HOLECOUNT")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);
    // A malformed HOLECOUNT can be huge: stop at the first hole without a vertex count.
    let mut holes = Vec::with_capacity(count.min(props.len()));
    for h in 0..count {
        let Some(n) = get_prop(props, &format!("HOLE{h}VERTEXCOUNT")).and_then(|s| s.trim().parse::<usize>().ok())
        else {
            break;
        };
        let mut hole = Vec::with_capacity(n.min(props.len()));
        for i in 0..n {
            hole.push(RegionVertex {
                x_nm: required_coord(props, &format!("H{h}VX{i}"))?,
                y_nm: required_coord(props, &format!("H{h}VY{i}"))?,
            });
        }
        holes.push(hole);
    }
    Ok(holes)
}

/// Arc edges of an ASCII Region outline (`KINDn=1` with `CXn`/`CYn`/`Rn`/`SAn`/`EAn`).
fn decode_ascii_outline_arcs(
    props: &PropertyList,
    count: usize,
) -> Result<Vec<Option<RegionArc>>, AltiumError> {
    if get_prop(props, "KIND0").is_none() {
        return Ok(Vec::new());
    }
    let mut arcs = Vec::with_capacity(count.min(props.len()));
    for i in 0..count {
        let is_arc = get_prop(props, &format!("KIND{i}")).is_some_and(|k| k.trim() == "1");
        arcs.push(if is_arc {
            Some(RegionArc {
                cx_nm: required_coord(props, &format!("CX{i}"))?,
                cy_nm: required_coord(props, &format!("CY{i}"))?,
                radius_nm: required_coord(props, &format!("R{i}"))?,
                start_deg: angle(props, &format!("SA{i}")),
                end_deg: angle(props, &format!("EA{i}")),
            })
        } else {
            None
        });
    }
    Ok(arcs)
}

/// Decode an ASCII Altium `.PcbDoc` byte slice into an [`AltiumBoardDoc`].
pub fn decode_pcbdoc_ascii(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    let mut doc = AltiumBoardDoc::new(AltiumFileFormat::Ascii);
    let mut dxp_rules: Vec<AltiumPropertyRecord> = Vec::new();
    let text: String = data.iter().map(|&b| b as char).collect();

    for (line_idx, raw_line) in text.split(['\r', '\n']).enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let props = parse_property_list(line);
        let Some(rec_type) = get_prop(&props, "RECORD").map(str::to_owned) else {
            continue;
        };

        match rec_type.as_str() {
            // Altium splits the long Board record over several CR-terminated lines, each
            // starting `|RECORD=Board|`; they are one record, as in the binary Board6 stream.
            "Board" => match doc.board.last_mut() {
                Some(board) => board
                    .properties
                    .extend(props.into_iter().filter(|(k, _)| k != "RECORD")),
                None => doc.board.push(AltiumPropertyRecord {
                    kind: PropertyRecordKind::Board,
                    properties: props,
                }),
            },
            "Class" => doc.classes.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Class,
                properties: props,
            }),
            "Net" => doc.nets.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Net,
                properties: props,
            }),
            "Component" => doc.components.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Component,
                properties: props,
            }),
            "Polygon" => doc.polygons.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Polygon,
                properties: props,
            }),
            "Rule" => doc.rules.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Rule,
                properties: props,
            }),
            "Dimension" => doc.dimensions.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Dimension,
                properties: props,
            }),
            "DifferentialPair" => doc.differential_pairs.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::DifferentialPair,
                properties: props,
            }),
            "ParamItem" => doc.other_property_records.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::ParamItem,
                properties: props,
            }),
            // Altium saves dimensions in ASCII as `Embedded` records (Dimensions6 in binary).
            "Embedded" if get_prop(&props, "DIMENSIONKIND").is_some() => {
                doc.dimensions.push(AltiumPropertyRecord {
                    kind: PropertyRecordKind::Dimension,
                    properties: props,
                })
            }
            "Embedded" => doc.other_property_records.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Embedded,
                properties: props,
            }),
            // Altium ASCII writes each rule twice: a DXPRule with the real scope queries,
            // and a legacy Protel 99 `Rule` whose scopes are reduced to SCOPEn_m_KIND lists
            // (and which is disabled when a query cannot be expressed that way). Altium loads
            // the DXPRule, so it is the rule; see the swap after the loop.
            "DXPRule" => dxp_rules.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Rule,
                properties: props,
            }),
            "EngineeringChangeOrderOptions"
            | "OutputOptions"
            | "PrinterOptions"
            | "GerberOptions"
            | "AdvancedPlacerOptions"
            | "DesignRuleCheckerOptions"
            | "PinSwapOptions"
            | "TestpointOptions" => doc.options.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Options,
                properties: props,
            }),
            "Arc" => doc.arcs.push(AltiumArc {
                common: parse_common(&props),
                center_x_nm: required_coord(&props, "LOCATION.X")?,
                center_y_nm: required_coord(&props, "LOCATION.Y")?,
                radius_nm: required_coord(&props, "RADIUS")?,
                start_angle_deg: angle(&props, "STARTANGLE"),
                end_angle_deg: angle(&props, "ENDANGLE"),
                width_nm: required_coord(&props, "WIDTH")?,
                subpoly_index: get_prop(&props, "SUBPOLYINDEX")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                properties: props,
            }),
            "Track" => doc.tracks.push(AltiumTrack {
                common: parse_common(&props),
                x1_nm: required_coord(&props, "X1")?,
                y1_nm: required_coord(&props, "Y1")?,
                x2_nm: required_coord(&props, "X2")?,
                y2_nm: required_coord(&props, "Y2")?,
                width_nm: required_coord(&props, "WIDTH")?,
                subpoly_index: get_prop(&props, "SUBPOLYINDEX")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                properties: props,
            }),
            "Fill" => doc.fills.push(AltiumFill {
                common: parse_common(&props),
                x1_nm: required_coord(&props, "X1")?,
                y1_nm: required_coord(&props, "Y1")?,
                x2_nm: required_coord(&props, "X2")?,
                y2_nm: required_coord(&props, "Y2")?,
                rotation_deg: angle(&props, "ROTATION"),
                properties: props,
            }),
            "Via" => doc.vias.push(AltiumVia {
                common: parse_common(&props),
                x_nm: required_coord(&props, "X")?,
                y_nm: required_coord(&props, "Y")?,
                diameter_nm: required_coord(&props, "DIAMETER")?,
                hole_size_nm: required_coord(&props, "HOLESIZE")?,
                start_layer: get_prop(&props, "STARTLAYER").unwrap_or("TOP").to_owned(),
                end_layer: get_prop(&props, "ENDLAYER").unwrap_or("BOTTOM").to_owned(),
                properties: props,
            }),
            "Pad" => {
                let x_size_top_nm = required_coord(&props, "XSIZE")?;
                let y_size_top_nm = required_coord(&props, "YSIZE")?;
                let x_size_mid_nm = opt_coord(&props, "XMIDSIZE")?.unwrap_or(x_size_top_nm);
                let y_size_mid_nm = opt_coord(&props, "YMIDSIZE")?.unwrap_or(y_size_top_nm);
                let x_size_bot_nm = opt_coord(&props, "XBOTSIZE")?.unwrap_or(x_size_top_nm);
                let y_size_bot_nm = opt_coord(&props, "YBOTSIZE")?.unwrap_or(y_size_top_nm);
                let shape_top = get_prop(&props, "SHAPE").map(pad_shape_code).unwrap_or(1);
                let shape_mid = get_prop(&props, "MIDSHAPE")
                    .map(pad_shape_code)
                    .unwrap_or(shape_top);
                let shape_bot = get_prop(&props, "BOTSHAPE")
                    .map(pad_shape_code)
                    .unwrap_or(shape_top);
                doc.pads.push(AltiumPad {
                    common: parse_common(&props),
                    name: get_prop(&props, "NAME").unwrap_or("").to_owned(),
                    x_nm: required_coord(&props, "X")?,
                    y_nm: required_coord(&props, "Y")?,
                    x_size_top_nm,
                    y_size_top_nm,
                    x_size_mid_nm,
                    y_size_mid_nm,
                    x_size_bot_nm,
                    y_size_bot_nm,
                    hole_size_nm: required_coord(&props, "HOLESIZE")?,
                    shape_top,
                    shape_mid,
                    shape_bot,
                    rotation_deg: angle(&props, "ROTATION"),
                    plated: get_prop(&props, "PLATED")
                        .is_none_or(|s| s.eq_ignore_ascii_case("TRUE")),
                    properties: props,
                });
            }
            "Text" => doc.texts.push(AltiumText {
                common: parse_common(&props),
                x_nm: required_coord(&props, "X")?,
                y_nm: required_coord(&props, "Y")?,
                height_nm: required_coord(&props, "HEIGHT")?,
                stroke_width_nm: coord_or_zero(&props, "WIDTH")?,
                rotation_deg: angle(&props, "ROTATION"),
                is_mirrored: get_prop(&props, "MIRROR")
                    .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                is_comment: get_prop(&props, "COMMENT")
                    .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                is_designator: get_prop(&props, "DESIGNATOR")
                    .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                text: get_prop(&props, "TEXT").unwrap_or("").to_owned(),
                properties: props,
            }),
            "Region" => {
                let outline = decode_ascii_outline(&props)?;
                let arcs = decode_ascii_outline_arcs(&props, outline.len())?;
                let holes = decode_ascii_holes(&props)?;
                doc.regions.push(AltiumRegion {
                    common: parse_common(&props),
                    name: get_prop(&props, "NAME").unwrap_or("").to_owned(),
                    kind: get_prop(&props, "KIND")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    subpoly_index: get_prop(&props, "SUBPOLYINDEX")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(-1),
                    is_board_cutout: get_prop(&props, "ISBOARDCUTOUT")
                        .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                    is_keepout: get_prop(&props, "KEEPOUT")
                        .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                    outline,
                    arcs,
                    holes,
                    properties: props,
                });
            }
            "ComponentBody" => {
                let outline = decode_ascii_outline(&props)?;
                doc.component_bodies.push(AltiumComponentBody {
                    common: parse_common(&props),
                    name: get_prop(&props, "NAME").unwrap_or("").to_owned(),
                    standoff_height_nm: coord_or_zero(&props, "STANDOFFHEIGHT")?,
                    overall_height_nm: coord_or_zero(&props, "OVERALLHEIGHT")?,
                    outline,
                    properties: props,
                });
            }
            other => {
                doc.unknown_records.push(UnknownRecord {
                    source: format!("line:{}", line_idx + 1),
                    record_type: other.to_owned(),
                });
                doc.other_property_records.push(AltiumPropertyRecord {
                    kind: PropertyRecordKind::Unknown(other.to_owned()),
                    properties: props,
                });
            }
        }
    }

    // DXPRule records are the rules Altium loads; the legacy `Rule` copies are kept only
    // when a file has no DXPRule at all.
    if !dxp_rules.is_empty() {
        let legacy = std::mem::replace(&mut doc.rules, dxp_rules);
        doc.other_property_records.extend(legacy);
    }
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_record_continued_over_lines_is_one_record() {
        let data = b"|RECORD=Board|LAYER1NAME=Top|\r|RECORD=Board|LAYER2NAME=Bottom|\r|RECORD=Net|NAME=GND|\r";
        let doc = decode_pcbdoc_ascii(data).expect("decodes");
        assert_eq!(doc.board.len(), 1);
        let props = &doc.board[0].properties;
        assert!(props.iter().any(|(k, v)| k == "LAYER1NAME" && v == "Top"));
        assert!(props.iter().any(|(k, v)| k == "LAYER2NAME" && v == "Bottom"));
        assert_eq!(props.iter().filter(|(k, _)| k == "RECORD").count(), 1);
        assert_eq!(doc.nets.len(), 1);
    }

    #[test]
    fn ascii_region_with_huge_counts_fails_or_decodes_quickly() {
        // Counts far beyond the properties present must neither loop nor allocate by count.
        let huge_outline = b"|RECORD=Region|LAYER=TOP|MAINCONTOURVERTEXCOUNT=18446744073709551615|VX0=0mil|VY0=0mil|\n";
        assert!(decode_pcbdoc_ascii(huge_outline).is_err());
        let huge_holes = b"|RECORD=Region|LAYER=TOP|MAINCONTOURVERTEXCOUNT=3|VX0=0mil|VY0=0mil|VX1=1mil|VY1=0mil|VX2=0mil|VY2=1mil|HOLECOUNT=999999999999|\n";
        let doc = decode_pcbdoc_ascii(huge_holes).expect("decodes");
        let r = doc.regions.iter().chain(doc.shape_based_regions.iter()).next().expect("region");
        assert!(r.holes.is_empty());
        let huge_hole = b"|RECORD=Region|LAYER=TOP|MAINCONTOURVERTEXCOUNT=3|VX0=0mil|VY0=0mil|VX1=1mil|VY1=0mil|VX2=0mil|VY2=1mil|HOLECOUNT=1|HOLE0VERTEXCOUNT=18446744073709551615|\n";
        assert!(decode_pcbdoc_ascii(huge_hole).is_err());
    }

    #[test]
    fn ascii_region_decodes_mvx_and_errors_on_missing_vertex() {
        let ok = b"|RECORD=Region|LAYER=TOP|MAINCONTOURVERTEXCOUNT=2|MVX0=10000|MVY0=20000|MVX1=30000|MVY1=40000|\n";
        let doc = decode_pcbdoc_ascii(ok).unwrap();
        assert_eq!(doc.regions.len(), 1);
        assert_eq!(doc.regions[0].outline.len(), 2);
        assert_eq!(doc.regions[0].outline[0], RegionVertex { x_nm: 25_400, y_nm: 50_800 });

        let missing = b"|RECORD=Region|LAYER=TOP|MAINCONTOURVERTEXCOUNT=2|MVX0=10000|MVY0=20000|\n";
        assert!(decode_pcbdoc_ascii(missing).is_err());
    }

    #[test]
    fn ascii_pad_shape_rectangle_and_mid_bot_fallback() {
        let pad = b"|RECORD=Pad|LAYER=TOP|X=0mil|Y=0mil|XSIZE=10mil|YSIZE=20mil|HOLESIZE=0mil|SHAPE=RECTANGLE|\n";
        let doc = decode_pcbdoc_ascii(pad).unwrap();
        assert_eq!(doc.pads.len(), 1);
        assert_eq!(doc.pads[0].shape_top, 2);
        assert_eq!(doc.pads[0].shape_mid, 2);
        assert_eq!(doc.pads[0].shape_bot, 2);
        assert_eq!(doc.pads[0].x_size_mid_nm, doc.pads[0].x_size_top_nm);
        assert_eq!(doc.pads[0].y_size_bot_nm, doc.pads[0].y_size_top_nm);
    }
}
