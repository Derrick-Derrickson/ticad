//! Plain serialisable snapshot of an in-progress [`crate::Route`] session (T2.581, REQ_UI_180).

use serde::{Deserialize, Serialize};
use ticad_model::stack::ViaKind;
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom, Via};

use crate::settings::{
    ConflictMode, CornerStyle, OptimiserEffort, Posture, RouteOptions, RouteSettings, ViaChoice,
    WidthChoice,
};
use crate::via_in_pad::ViaInPadFill;

/// Serialisable geometry of a pending track segment in a route session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteSegmentGeom {
    Segment { a: [i64; 2], b: [i64; 2] },
    Arc { start: [i64; 2], mid: [i64; 2], end: [i64; 2] },
}

/// Serialisable pending track segment in a route session, identified by UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSegmentState {
    pub uuid: String,
    pub layer: String,
    pub width: Nm,
    pub geom: RouteSegmentGeom,
    pub locked: bool,
}

/// Serialisable pending via in a route session, identified by UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteViaState {
    pub uuid: String,
    pub pos: [i64; 2],
    pub size: Nm,
    pub drill: Nm,
    pub layers: (String, String),
    pub locked: bool,
}

/// One confirmed undoable step in a route session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteStepState {
    pub is_via: bool,
    pub point: [i64; 2],
    pub layer: String,
}

/// Serialisable subset of [`RouteSettings`] and [`RouteOptions`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSettingsState {
    pub conflict_mode: String,
    pub corner_style: String,
    pub posture: String,
    pub width_nm: Option<Nm>,
    pub via_size_drill: Option<(Nm, Nm)>,
    pub via_kind: Option<String>,
    pub arc_radius: Option<Nm>,
    pub shove_vias: bool,
    pub loop_removal: bool,
    pub neck_down: bool,
    pub optimiser_effort: String,
    pub via_in_pad_fill: String,
    pub zones_are_obstacles: bool,
    pub check_edges: bool,
    #[serde(default)]
    pub return_via: bool,
    #[serde(default)]
    pub return_via_distance: Option<Nm>,
    #[serde(default)]
    pub return_via_capacitor: Option<String>,
}

/// The stitching capacitor of a pending layer change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacitorState {
    pub mark_uuid: String,
    pub at: [i64; 2],
    /// The nets of the two planes.
    pub nets: (String, String),
    /// The placed footprint: reference, position and angle in millidegrees.
    pub footprint: Option<(String, [i64; 2], i64)>,
}

/// What a pending layer change added for the return current (REQ_RTE_174).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnPathState {
    /// Index of the via step that added it.
    pub step: usize,
    /// UUID and net name of the return via, which is one of the pending vias.
    pub via: Option<(String, String)>,
    pub capacitor: Option<CapacitorState>,
}

impl RouteSettingsState {
    pub fn from_settings(settings: &RouteSettings, opts: &RouteOptions) -> Self {
        Self {
            conflict_mode: settings.conflict_mode.as_str().to_owned(),
            corner_style: settings.corner_style.as_str().to_owned(),
            posture: settings.posture.as_str().to_owned(),
            width_nm: match settings.width_choice {
                WidthChoice::Rule => None,
                WidthChoice::Fixed(w) => Some(w),
            },
            via_size_drill: match settings.via_choice {
                ViaChoice::Rule => None,
                ViaChoice::Fixed { size, drill } => Some((size, drill)),
            },
            via_kind: settings.via_kind.map(|k| k.as_str().to_owned()),
            arc_radius: settings.arc_radius,
            shove_vias: settings.shove_vias,
            loop_removal: settings.loop_removal,
            neck_down: settings.neck_down,
            optimiser_effort: settings.optimiser_effort.as_str().to_owned(),
            via_in_pad_fill: settings.via_in_pad_fill.as_str().to_owned(),
            zones_are_obstacles: opts.zones_are_obstacles,
            check_edges: opts.check_edges,
            return_via: settings.return_via,
            return_via_distance: Some(settings.return_via_distance),
            return_via_capacitor: settings.return_via_capacitor.clone(),
        }
    }

    pub fn to_settings(&self, board: &Board) -> (RouteSettings, RouteOptions) {
        let settings = RouteSettings {
            conflict_mode: ConflictMode::parse(&self.conflict_mode).unwrap_or_default(),
            corner_style: CornerStyle::parse(&self.corner_style).unwrap_or_default(),
            posture: Posture::parse(&self.posture).unwrap_or_default(),
            width_choice: match self.width_nm {
                Some(w) => WidthChoice::Fixed(w),
                None => WidthChoice::Rule,
            },
            via_choice: match self.via_size_drill {
                Some((size, drill)) => ViaChoice::Fixed { size, drill },
                None => ViaChoice::Rule,
            },
            via_kind: self.via_kind.as_deref().and_then(ViaKind::parse),
            arc_radius: self.arc_radius,
            shove_vias: self.shove_vias,
            loop_removal: self.loop_removal,
            neck_down: self.neck_down,
            optimiser_effort: OptimiserEffort::parse(&self.optimiser_effort).unwrap_or_default(),
            via_in_pad_fill: match self.via_in_pad_fill.as_str() {
                "capped" => ViaInPadFill::Capped,
                _ => ViaInPadFill::Filled,
            },
            predefined_sizes: board.sizes.clone(),
            return_via: self.return_via,
            return_via_distance: self.return_via_distance.unwrap_or(crate::return_via::DEFAULT_DISTANCE),
            return_via_capacitor: self.return_via_capacitor.clone(),
            ..RouteSettings::default()
        };
        let opts = RouteOptions {
            zones_are_obstacles: self.zones_are_obstacles,
            check_edges: self.check_edges,
        };
        (settings, opts)
    }
}

/// Plain serialisable state of an in-progress interactive route session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSessionState {
    pub net_id: u32,
    pub net_name: String,
    pub layer: String,
    pub start: [i64; 2],
    pub start_pad: Option<String>,
    pub start_track_uuid: Option<String>,
    pub head: [i64; 2],
    pub width: Nm,
    pub clearance: Nm,
    pub via_size: Nm,
    pub via_drill: Nm,
    pub segments: Vec<RouteSegmentState>,
    pub vias: Vec<RouteViaState>,
    pub steps: Vec<RouteStepState>,
    pub settings: RouteSettingsState,
    /// The route is one leg of a differential pair alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single_leg: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub return_paths: Vec<ReturnPathState>,
}

impl RouteSegmentState {
    pub fn from_track(track: &Track) -> Self {
        let geom = match track.geom {
            TrackGeom::Segment { a, b } => RouteSegmentGeom::Segment {
                a: [a.x, a.y],
                b: [b.x, b.y],
            },
            TrackGeom::Arc { start, mid, end } => RouteSegmentGeom::Arc {
                start: [start.x, start.y],
                mid: [mid.x, mid.y],
                end: [end.x, end.y],
            },
        };
        Self {
            uuid: track.uuid.clone(),
            layer: track.layer.name().to_owned(),
            width: track.width,
            geom,
            locked: track.locked,
        }
    }

    pub fn to_track(&self, net: NetId) -> Result<Track, String> {
        let layer = LayerId::from_name(&self.layer)
            .ok_or_else(|| format!("unknown layer '{}'", self.layer))?;
        let geom = match self.geom {
            RouteSegmentGeom::Segment { a, b } => TrackGeom::Segment {
                a: Point::new(a[0], a[1]),
                b: Point::new(b[0], b[1]),
            },
            RouteSegmentGeom::Arc { start, mid, end } => TrackGeom::Arc {
                start: Point::new(start[0], start[1]),
                mid: Point::new(mid[0], mid[1]),
                end: Point::new(end[0], end[1]),
            },
        };
        Ok(Track {
            geom,
            width: self.width,
            layer,
            net,
            locked: self.locked,
            uuid: self.uuid.clone(),
        })
    }
}

impl RouteViaState {
    pub fn from_via(via: &Via) -> Self {
        Self {
            uuid: via.uuid.clone(),
            pos: [via.pos.x, via.pos.y],
            size: via.size,
            drill: via.drill,
            layers: (
                via.layers.0.name().to_owned(),
                via.layers.1.name().to_owned(),
            ),
            locked: via.locked,
        }
    }

    pub fn to_via(&self, net: NetId) -> Result<Via, String> {
        let l0 = LayerId::from_name(&self.layers.0)
            .ok_or_else(|| format!("unknown via top layer '{}'", self.layers.0))?;
        let l1 = LayerId::from_name(&self.layers.1)
            .ok_or_else(|| format!("unknown via bottom layer '{}'", self.layers.1))?;
        Ok(Via {
            pos: Point::new(self.pos[0], self.pos[1]),
            size: self.size,
            drill: self.drill,
            layers: (l0, l1),
            net,
            locked: self.locked,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: self.uuid.clone(),
            drill_info: Default::default(),
        })
    }
}
