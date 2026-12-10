//! Altium Designer `.PcbDoc` reader (binary CFB and ASCII formats).

pub mod ascii;
pub mod binary;
pub mod build;
pub mod identity;
pub mod keepout;
pub mod records;
pub mod unions;

pub use build::{build_board, AltiumImporter};
pub(crate) use build::{combine_binary_scopes, combine_unary_scopes};

pub use records::{
    altium_f64_to_nm, altium_units_to_nm, AltiumArc, AltiumBoardDoc, AltiumComponentBody,
    AltiumError, AltiumFileFormat, AltiumFill, AltiumPad, AltiumPropertyRecord, AltiumRegion,
    AltiumText, AltiumTrack, AltiumVia, PrimitiveCommon, PropertyList, PropertyRecordKind,
    RegionVertex, UnknownRecord,
};

/// Board variable prefix marking a zone imported from an Altium copper Region (the key ends
/// with the zone UUID). The Altium writer saves such zones as Region records, not Polygons.
pub const ALTIUM_REGION_ZONE_PREFIX: &str = "altium:region_zone.";
/// Region-zone marker value for a zone imported from an Altium copper Fill: the writer
/// saves it as a Fill record again while it is still a rectangle.
pub const ALTIUM_FILL_ZONE_MARK: &str = "fill";
/// Board variable prefix naming a board-wide Altium rule folded into a board setting (the
/// key ends with the Altium rule kind, the value is the rule name).
pub const ALTIUM_BOARD_RULE_PREFIX: &str = "altium:board_rule.";
/// Board variable prefix marking a filled graphic imported from an Altium Region (the key
/// ends with the graphic UUID). The Altium writer saves it as a Region, not as a Fill.
pub const ALTIUM_REGION_GRAPHIC_PREFIX: &str = "altium:region_graphic.";
/// Board variable prefix recording the Altium layer a ticad user layer was imported from (the
/// key ends with the ticad layer name, the value is e.g. `MECHANICAL13`). The Altium writer
/// puts the layer back there.
pub const ALTIUM_LAYER_PREFIX: &str = "altium:layer.";

/// Board variable prefix holding an Altium internal plane's pull-back from the board edge, in
/// nm (the key ends with the ticad layer name).
pub const ALTIUM_PULLBACK_PREFIX: &str = "altium:pullback.";
/// Board variable prefix holding the net Altium recorded for an internal plane
/// (`PLANEnNETNAME`); the key ends with the ticad layer name. Every plane layer imported from
/// Altium has one, and only those power layers are written back as internal planes.
pub const ALTIUM_PLANE_NET_PREFIX: &str = "altium:plane_net.";
/// Board variable prefix marking a copper keep-out zone imported from a primitive drawn on an
/// Altium internal plane (the key ends with the zone UUID). On a plane a primitive is a void,
/// so the writer saves it as the plain primitive. The value is [`ALTIUM_PLANE_OUTLINE_MARK`]
/// for the tracks along the board edge that Altium keeps on each plane for its pull-back,
/// [`ALTIUM_PLANE_FILL_MARK`] for Fills and [`ALTIUM_PLANE_VOID_MARK`] otherwise (board
/// variables with empty values are not saved).
pub const ALTIUM_PLANE_PRIM_PREFIX: &str = "altium:plane_prim.";
/// [`ALTIUM_PLANE_PRIM_PREFIX`] value of any other void drawn on a plane.
pub const ALTIUM_PLANE_VOID_MARK: &str = "void";
/// [`ALTIUM_PLANE_PRIM_PREFIX`] value of a plane's board-edge pull-back track.
pub const ALTIUM_PLANE_OUTLINE_MARK: &str = "outline";
/// [`ALTIUM_PLANE_PRIM_PREFIX`] value of a Fill on a plane: written as a Fill again while it is
/// still a rectangle.
pub const ALTIUM_PLANE_FILL_MARK: &str = "fill";
/// Board variable prefix marking a Polygon whose fill is the pour Altium saved (the key ends
/// with the zone UUID, the value is [`pour_fill_fingerprint`] of that fill). While the zone's
/// fill is unchanged the writer saves it as Altium's pour fragments as they were.
pub const ALTIUM_POUR_FILL_PREFIX: &str = "altium:pour_fill.";

/// A stable fingerprint (FNV-1a, 64 bit) of a zone fill: layers and vertices in order.
pub fn pour_fill_fingerprint(fills: &[(ticad_model::LayerId, Vec<ticad_model::Point>)]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |v: i64| {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (layer, ring) in fills {
        eat(i64::from(layer.0));
        eat(ring.len() as i64);
        for p in ring {
            eat(p.x);
            eat(p.y);
        }
    }
    format!("{h:016x}")
}

/// Board variable prefix holding an Altium Clearance rule's per-object clearances, keyed by
/// rule name. The value is the rule's gap in nm, then `|KEY=VALUE` pairs (`OBJECTCLEARANCES`
/// and the keys that go with it). The Altium writer puts them back while the gap is unchanged.
pub const ALTIUM_CLEARANCE_KEYS_PREFIX: &str = "altium:clearance_keys.";

/// Board variable prefix holding an imported rule's Altium scopes as written, keyed by rule
/// name: `SCOPE1` and `SCOPE2` separated by U+001F. The Altium writer saves them unchanged
/// while the rule's condition is still the one they translate to.
pub const ALTIUM_RULE_SCOPE_PREFIX: &str = "altium:rule_scope.";

/// Board variable holding the solder mask expansion of the board's open vias, which ticad does
/// not model per via: `MODE|EXPANSION|FROM_HOLE` (`Manual|1.1811mil|TRUE`), the most common
/// setting among vias with an open side. The Altium writer gives it to every open via.
pub const ALTIUM_VIA_MASK: &str = "altium:via_mask";

/// Board variable prefix holding a board default setting as imported (the key ends with the
/// Altium rule kind, the value is [`board_default_values`]'s text). The Altium writer adds a
/// board-wide default rule of a kind the source did not have only when the setting changed.
pub const ALTIUM_BOARD_DEFAULT_PREFIX: &str = "altium:board_default.";

/// A fixed name for each pad connection style, for [`board_default_values`].
fn connection_name(c: ticad_model::board::ZoneConnection) -> &'static str {
    use ticad_model::board::ZoneConnection;
    match c {
        ZoneConnection::Full => "full",
        ZoneConnection::None => "none",
        ZoneConnection::Thermal => "thermal",
        ZoneConnection::ThtThermal => "tht_thermal",
    }
}

/// Board variable holding the clearance and connection settings the import gave split-plane
/// zones (from the board's PlaneClearance and PlaneConnect rules), as [`plane_zone_settings`]
/// text. Altium cannot give one split plane its own, so the writer reports zones that differ.
pub const ALTIUM_PLANE_SETTINGS: &str = "altium:plane_settings";

/// A zone's clearance and pad connection settings as text that compares equal while they are
/// unchanged (see [`ALTIUM_PLANE_SETTINGS`]).
pub fn plane_zone_settings(z: &ticad_model::Zone) -> String {
    format!(
        "{} {} {} {}",
        z.clearance,
        connection_name(z.pad_connection),
        z.thermal_gap,
        z.thermal_bridge_width
    )
}

/// The board settings behind each board-wide default rule the Altium writer can add, as text
/// that compares equal while the settings are unchanged.
pub fn board_default_values(board: &ticad_model::Board) -> Vec<(&'static str, String)> {
    let r = &board.rules;
    let z = &board.zone_defaults;
    let spokes = r.min_resolved_spokes;
    vec![
        ("Clearance", format!("{}", r.clearance)),
        ("Width", format!("{} {}", r.track_width, r.min_track_width)),
        (
            "RoutingVias",
            format!("{} {} {} {}", r.via_size, r.via_drill, r.min_via_diameter, r.min_through_hole),
        ),
        (
            "PolygonConnect",
            format!("{} {} {} {spokes}", connection_name(z.pad_connection), z.thermal_gap, z.thermal_bridge_width),
        ),
        ("PlaneConnect", format!("{} {} {spokes}", z.thermal_gap, z.thermal_bridge_width)),
        ("SolderMaskExpansion", format!("{}", r.pad_to_mask)),
        ("PasteMaskExpansion", format!("{}", r.pad_to_paste)),
        ("MinimumSolderMaskSliver", format!("{}", r.min_mask_web)),
        ("BoardOutlineClearance", format!("{}", r.min_copper_edge_clearance)),
        ("SilkToSilkClearance", format!("{}", r.min_silk_clearance)),
        ("HoleToHoleClearance", format!("{}", r.min_hole_to_hole)),
    ]
}

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Detect whether `data` is a binary CFB `.PcbDoc` or an ASCII `.PcbDoc` and decode it.
pub fn read_pcbdoc_bytes(data: &[u8]) -> Result<AltiumBoardDoc, AltiumError> {
    if data.starts_with(&CFB_MAGIC) {
        binary::decode_pcbdoc_binary(data)
    } else {
        ascii::decode_pcbdoc_ascii(data)
    }
}

#[cfg(test)]
mod board_default_tests {
    use super::*;

    /// The recorded values are stored in boards: their text must not follow `Debug` output.
    #[test]
    fn board_default_values_name_connection_styles() {
        use ticad_model::board::ZoneConnection;
        let mut b = ticad_model::Board::new();
        let polygon = |b: &ticad_model::Board| {
            board_default_values(b).into_iter().find(|(k, _)| *k == "PolygonConnect").unwrap().1
        };
        for (c, name) in [
            (ZoneConnection::Thermal, "thermal"),
            (ZoneConnection::Full, "full"),
            (ZoneConnection::None, "none"),
            (ZoneConnection::ThtThermal, "tht_thermal"),
        ] {
            b.zone_defaults.pad_connection = c;
            let v = polygon(&b);
            assert_eq!(v.split(' ').next(), Some(name), "{v}");
        }
    }
}
