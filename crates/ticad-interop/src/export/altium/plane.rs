//! Altium internal (negative) planes in the ASCII export.
//!
//! ticad has no negative copper. Inner copper layers typed `power` that came from Altium
//! internal planes are written as planes again:
//!
//! - a copper zone on the layer is a split plane of its net (Altium draws the plane copper);
//! - a keep-out on the layer that forbids copper pour is a void, written as the plain track, arc, Fill or Region
//!   it was imported from (a split line, a board-edge pull-back track, a cut-out);
//! - text on the layer is written as it is (Altium cuts it out of the plane).
//!
//! Only `power` layers imported from Altium planes are written as planes; other `power`
//! layers are positive copper and stay Mid layers. A plane layer that carries tracks or
//! copper graphics is written as a Mid layer too: on a plane they would be voids.

use super::records::{altium_inner_layer, altium_plane_layers, AltiumInner};
use crate::export::ExportReport;
use crate::import::altium::keepout::{keepout_prim_for_zone, KeepoutPrim};
use crate::import::altium::{ALTIUM_PLANE_FILL_MARK, ALTIUM_PLANE_NET_PREFIX, ALTIUM_PLANE_OUTLINE_MARK, ALTIUM_PLANE_PRIM_PREFIX, ALTIUM_PULLBACK_PREFIX};
use std::borrow::Cow;
use ticad_model::{Board, LayerId, LayerSet, Nm, Point, Zone};

/// Altium's default plane pull-back from the board edge (20 mil).
pub const DEFAULT_PULLBACK_NM: Nm = 508_000;

/// The plane number of `layer` if it is written as an Altium internal plane.
pub fn plane_number(board: &Board, layer: LayerId) -> Option<u8> {
    match altium_inner_layer(board, layer) {
        Some(AltiumInner::Plane(n)) => Some(n),
        _ => None,
    }
}

/// The board as it is exported: a `power` layer with tracks (positive copper a plane cannot
/// hold) is retyped `signal`, so it goes out as a Mid layer, and the report says so.
pub fn board_for_export<'a>(board: &'a Board, report: &mut ExportReport) -> Cow<'a, Board> {
    // Positive copper drawn on the layer, which a plane would turn into voids.
    let with_tracks: Vec<LayerId> = altium_plane_layers(board)
        .into_iter()
        .filter(|&l| {
            board.tracks.iter().any(|t| t.layer == l)
                || board.graphics.iter().any(|g| g.layer == l)
                || board.footprints.iter().any(|f| f.graphics.iter().any(|g| g.layer == l))
        })
        .collect();
    if with_tracks.is_empty() {
        return Cow::Borrowed(board);
    }
    let mut b = board.clone();
    for l in with_tracks {
        if let Some(def) = b.layers.iter_mut().find(|d| d.id == l) {
            def.kind = "signal".to_owned();
        }
        report.approx_object(
            format!("layer:{}", l.name()),
            format!(
                "power layer {} has tracks or copper graphics, which would be voids on an \
                 Altium internal plane; written as a Mid layer",
                l.name()
            ),
        );
    }
    Cow::Owned(b)
}

/// A plane's pull-back from the board edge: as imported, else Altium's default.
pub fn plane_pullback(board: &Board, layer: LayerId) -> Nm {
    board
        .vars
        .user
        .get(&format!("{ALTIUM_PULLBACK_PREFIX}{}", layer.name()))
        .and_then(|v| v.trim().parse::<Nm>().ok())
        .filter(|&v| v >= 0)
        .unwrap_or(DEFAULT_PULLBACK_NM)
}

/// `PLANE<n>NETNAME` for each of Altium's 16 planes: the net of the plane's split planes,
/// `(Multiple Nets)` when they differ; without split planes, the imported net or `(No Net)`.
pub fn plane_net_names(board: &Board) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = (1..=16).map(|n| (n, "(No Net)".to_owned())).collect();
    for layer in altium_plane_layers(board) {
        let Some(n) = plane_number(board, layer) else { continue };
        let mut nets: Vec<&str> = board
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && z.layers.contains(layer) && z.net.0 != 0)
            .filter_map(|z| board.nets.get(z.net.0 as usize).map(String::as_str))
            .filter(|s| !s.is_empty())
            .collect();
        nets.sort_unstable();
        nets.dedup();
        out[usize::from(n) - 1].1 = match nets.as_slice() {
            // A plane without split planes keeps the net it was imported with.
            [] => board
                .vars
                .user
                .get(&format!("{ALTIUM_PLANE_NET_PREFIX}{}", layer.name()))
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "(No Net)".to_owned()),
            [one] => (*one).to_owned(),
            _ => "(Multiple Nets)".to_owned(),
        };
    }
    out
}

/// A void on an Altium internal plane, as the primitive it is written as.
pub enum PlaneVoid {
    /// A track or arc; `outline` for a board-edge pull-back track (`POLYGON=-2`).
    Prim { prim: KeepoutPrim, outline: bool },
    /// A Fill: unrotated corners and rotation, as [`super::writer::fill_geometry`] gives.
    Fill { p1: Point, p2: Point, rotation: f64 },
    /// A Region outline.
    Region(Vec<Point>),
}

/// The zone is a void in one Altium internal plane: a keep-out on the plane imported from a
/// plane primitive, or one that forbids copper pour. Returns the layer and the primitive to
/// write.
pub fn plane_void(board: &Board, zone: &Zone) -> Option<(LayerId, PlaneVoid)> {
    let ko = zone.keepout.as_ref()?;
    if ko.keep_in.is_some() {
        return None;
    }
    let layer = zone.layers.iter().next()?;
    if zone.layers != LayerSet::single(layer) || plane_number(board, layer).is_none() {
        return None;
    }
    let mark = board.vars.user.get(&format!("{ALTIUM_PLANE_PRIM_PREFIX}{}", zone.uuid)).map(String::as_str);
    // A void removes plane copper. A keep-out that allows copper pour (a no-via area, say)
    // removes none, so it stays a keep-out.
    if mark.is_none() && !ko.copperpour {
        return None;
    }
    if let Some((prim, _)) = keepout_prim_for_zone(board, zone) {
        return Some((layer, PlaneVoid::Prim { prim, outline: mark == Some(ALTIUM_PLANE_OUTLINE_MARK) }));
    }
    let outline = zone.outline.first().filter(|r| r.len() >= 3)?;
    if mark == Some(ALTIUM_PLANE_FILL_MARK)
        && zone.outline.len() == 1
        && let Some((p1, p2, rotation)) = super::writer::fill_geometry(outline)
    {
        return Some((layer, PlaneVoid::Fill { p1, p2, rotation }));
    }
    Some((layer, PlaneVoid::Region(outline.clone())))
}

/// Report what a void loses on the way to Altium: a keep-out's track, via and pad
/// restrictions (a plane primitive only cuts the plane), and holes in its area.
pub fn report_plane_void(board: &Board, zone: &Zone, report: &mut ExportReport) {
    let Some(ko) = &zone.keepout else { return };
    if plane_void(board, zone).is_none() {
        return;
    }
    let marked = board.vars.user.contains_key(&format!("{ALTIUM_PLANE_PRIM_PREFIX}{}", zone.uuid));
    if !marked && (ko.tracks || ko.vias || ko.pads || ko.footprints) {
        report.approx_object(
            format!("zone:{}", zone.uuid),
            "keep-out on an internal plane written as a plane void: it cuts the plane but no \
             longer keeps tracks, vias or pads out",
        );
    }
    if zone.outline.len() > 1 && keepout_prim_for_zone(board, zone).is_none() {
        report.approx_object(format!("zone:{}", zone.uuid), "plane void interior holes omitted");
    }
}
