//! ASCII Altium `.PcbDoc` decoder.
//!
//! Decodes line-oriented `|KEY=VALUE|...` ASCII PcbDoc files into the exact same
//! typed [`AltiumBoardDoc`] records as the binary decoder.

use super::records::{
    get_prop, parse_ascii_coord_to_nm, parse_property_list, AltiumArc, AltiumBoardDoc,
    AltiumComponentBody, AltiumError, AltiumFileFormat, AltiumFill, AltiumPad,
    AltiumPropertyRecord, AltiumRegion, AltiumText, AltiumTrack, AltiumVia, PrimitiveCommon,
    PropertyList, PropertyRecordKind, RegionVertex, UnknownRecord,
};

fn parse_common(props: &PropertyList) -> PrimitiveCommon {
    let layer = get_prop(props, "V7_LAYER")
        .or_else(|| get_prop(props, "LAYER"))
        .unwrap_or("UNKNOWN")
        .to_owned();
    let net_index = get_prop(props, "NET").and_then(|s| s.parse::<i16>().ok());
    let polygon_index = get_prop(props, "POLYGON").and_then(|s| s.parse::<i16>().ok());
    let component_index = get_prop(props, "COMPONENT").and_then(|s| s.parse::<i16>().ok());

    PrimitiveCommon {
        layer,
        flags: 0,
        net_index,
        polygon_index,
        component_index,
    }
}

fn coord(props: &PropertyList, key: &str) -> Result<i64, AltiumError> {
    match get_prop(props, key) {
        Some(v) => parse_ascii_coord_to_nm(v),
        None => Ok(0),
    }
}

fn angle(props: &PropertyList, key: &str) -> f64 {
    get_prop(props, key)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

fn pad_shape_code(s: Option<&str>) -> u8 {
    match s.map(str::trim).unwrap_or("") {
        "ROUND" | "Round" => 1,
        "RECTANGULAR" | "Rectangular" => 2,
        "OCTAGONAL" | "Octagonal" => 3,
        "ROUNDEDRECTANGLE" | "RoundedRectangle" => 9,
        _ => 1,
    }
}

fn decode_ascii_outline(props: &PropertyList) -> Result<Vec<RegionVertex>, AltiumError> {
    let count = get_prop(props, "MAINCONTOURVERTEXCOUNT")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut outline = Vec::with_capacity(count);
    for i in 0..count {
        let vx = coord(props, &format!("VX{i}"))?;
        let vy = coord(props, &format!("VY{i}"))?;
        outline.push(RegionVertex { x_nm: vx, y_nm: vy });
    }
    Ok(outline)
}

/// Decode an ASCII Altium `.PcbDoc` byte slice into an [`AltiumBoardDoc`].
pub fn decode_pcbdoc_ascii(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    let mut doc = AltiumBoardDoc::new(AltiumFileFormat::Ascii);
    let text: String = data.iter().map(|&b| b as char).collect();

    for (line_idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let props = parse_property_list(line);
        let Some(rec_type) = get_prop(&props, "RECORD").map(str::to_owned) else {
            continue;
        };

        match rec_type.as_str() {
            "Board" => doc.board.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Board,
                properties: props,
            }),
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
            "Embedded" => doc.other_property_records.push(AltiumPropertyRecord {
                kind: PropertyRecordKind::Embedded,
                properties: props,
            }),
            "DXPRule" => {
                // Altium ASCII writes a parallel DXPRule alongside each Rule.
                doc.other_property_records.push(AltiumPropertyRecord {
                    kind: PropertyRecordKind::Options,
                    properties: props,
                });
            }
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
                center_x_nm: coord(&props, "LOCATION.X")?,
                center_y_nm: coord(&props, "LOCATION.Y")?,
                radius_nm: coord(&props, "RADIUS")?,
                start_angle_deg: angle(&props, "STARTANGLE"),
                end_angle_deg: angle(&props, "ENDANGLE"),
                width_nm: coord(&props, "WIDTH")?,
                subpoly_index: get_prop(&props, "SUBPOLYINDEX")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                properties: props,
            }),
            "Track" => doc.tracks.push(AltiumTrack {
                common: parse_common(&props),
                x1_nm: coord(&props, "X1")?,
                y1_nm: coord(&props, "Y1")?,
                x2_nm: coord(&props, "X2")?,
                y2_nm: coord(&props, "Y2")?,
                width_nm: coord(&props, "WIDTH")?,
                subpoly_index: get_prop(&props, "SUBPOLYINDEX")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                properties: props,
            }),
            "Fill" => doc.fills.push(AltiumFill {
                common: parse_common(&props),
                x1_nm: coord(&props, "X1")?,
                y1_nm: coord(&props, "Y1")?,
                x2_nm: coord(&props, "X2")?,
                y2_nm: coord(&props, "Y2")?,
                rotation_deg: angle(&props, "ROTATION"),
                properties: props,
            }),
            "Via" => doc.vias.push(AltiumVia {
                common: parse_common(&props),
                x_nm: coord(&props, "X")?,
                y_nm: coord(&props, "Y")?,
                diameter_nm: coord(&props, "DIAMETER")?,
                hole_size_nm: coord(&props, "HOLESIZE")?,
                start_layer: get_prop(&props, "STARTLAYER").unwrap_or("TOP").to_owned(),
                end_layer: get_prop(&props, "ENDLAYER").unwrap_or("BOTTOM").to_owned(),
                properties: props,
            }),
            "Pad" => doc.pads.push(AltiumPad {
                common: parse_common(&props),
                name: get_prop(&props, "NAME").unwrap_or("").to_owned(),
                x_nm: coord(&props, "X")?,
                y_nm: coord(&props, "Y")?,
                x_size_top_nm: coord(&props, "XSIZE")?,
                y_size_top_nm: coord(&props, "YSIZE")?,
                x_size_mid_nm: coord(&props, "XMIDSIZE")?,
                y_size_mid_nm: coord(&props, "YMIDSIZE")?,
                x_size_bot_nm: coord(&props, "XBOTSIZE")?,
                y_size_bot_nm: coord(&props, "YBOTSIZE")?,
                hole_size_nm: coord(&props, "HOLESIZE")?,
                shape_top: pad_shape_code(get_prop(&props, "SHAPE")),
                shape_mid: pad_shape_code(get_prop(&props, "MIDSHAPE")),
                shape_bot: pad_shape_code(get_prop(&props, "BOTSHAPE")),
                rotation_deg: angle(&props, "ROTATION"),
                plated: get_prop(&props, "PLATED")
                    .is_none_or(|s| s.eq_ignore_ascii_case("TRUE")),
                properties: props,
            }),
            "Text" => doc.texts.push(AltiumText {
                common: parse_common(&props),
                x_nm: coord(&props, "X")?,
                y_nm: coord(&props, "Y")?,
                height_nm: coord(&props, "HEIGHT")?,
                stroke_width_nm: coord(&props, "WIDTH")?,
                rotation_deg: angle(&props, "ROTATION"),
                is_mirrored: get_prop(&props, "MIRROR")
                    .is_some_and(|s| s.eq_ignore_ascii_case("TRUE")),
                text: get_prop(&props, "TEXT").unwrap_or("").to_owned(),
                properties: props,
            }),
            "Region" => {
                let outline = decode_ascii_outline(&props)?;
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
                    properties: props,
                });
            }
            "ComponentBody" => {
                let outline = decode_ascii_outline(&props)?;
                doc.component_bodies.push(AltiumComponentBody {
                    common: parse_common(&props),
                    name: get_prop(&props, "NAME").unwrap_or("").to_owned(),
                    standoff_height_nm: coord(&props, "STANDOFFHEIGHT")?,
                    overall_height_nm: coord(&props, "OVERALLHEIGHT")?,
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

    Ok(doc)
}
