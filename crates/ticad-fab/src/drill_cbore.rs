//! Counterbored and countersunk holes in the drill outputs (REQ_BRD_045, ARCH_OUT_003).
//!
//! The data comes from the padstack model (`Padstack::post_machining`, ARCH_MODEL_003). Each
//! feature is a tool of its own in the [`DrillTable`](crate::drill::DrillTable), numbered after
//! the holes, and the features of each board side go to their own drill file.

use std::cmp::Ordering;

use crate::drill::excellon::{fmt_tool_diameter, ExcellonUnits};
use crate::drill::report::{format_unit_value, ReportUnits};
use crate::drill::DrillSpan;
use ticad_model::layer::LayerId;
use ticad_model::padstack::{Face, Padstack, PostMachining, PostMachiningMode};
use ticad_model::units::Nm;

/// Post-machining data of a [`DrillTool`](crate::drill::DrillTool). The diameter is the tool's
/// finished size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostMachiningInfo {
    pub face: Face,
    pub mode: PostMachiningMode,
    /// Depth below the face.
    pub depth: Nm,
    /// Included angle of a countersink in thousandths of a degree; zero for a counterbore or a
    /// countersink whose angle the board does not give.
    pub angle_mdeg: i64,
}

impl PostMachiningInfo {
    /// The included angle in degrees.
    pub fn angle_degrees(&self) -> f64 {
        self.angle_mdeg as f64 / 1000.0
    }

    /// The angle to write in an output: `None` if there is none, so no output says "0 deg".
    fn stated_angle(&self) -> Option<f64> {
        (self.angle_mdeg > 0).then(|| self.angle_degrees())
    }

    /// Top before bottom, then counterbore before countersink, then depth and angle.
    fn key(&self) -> (bool, bool, Nm, i64) {
        (self.face == Face::Bottom, self.mode == PostMachiningMode::Countersink, self.depth, self.angle_mdeg)
    }
}

impl Ord for PostMachiningInfo {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key().cmp(&other.key())
    }
}

impl PartialOrd for PostMachiningInfo {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The features of `padstack` to machine in a finished hole of diameter `hole`, each with its
/// diameter. A countersink without a depth gets the depth its angle gives. A feature without a
/// positive diameter and depth cannot be machined and is left out; board integrity reports it.
pub fn post_machined(padstack: &Padstack, hole: Nm) -> impl Iterator<Item = (Nm, PostMachiningInfo)> + '_ {
    padstack
        .post_machining
        .iter()
        .filter(|p| p.size > 0)
        .filter_map(move |p| Some(info(p, p.machined_depth(hole)?)))
}

fn info(p: &PostMachining, depth: Nm) -> (Nm, PostMachiningInfo) {
    let angle_mdeg = match p.mode {
        PostMachiningMode::Counterbore => 0,
        PostMachiningMode::Countersink => (p.angle * 1000.0).round() as i64,
    };
    (p.size, PostMachiningInfo { face: p.face, mode: p.mode, depth, angle_mdeg })
}

/// The span of a feature: the outer copper layer of its side, at both ends.
pub(crate) fn face_span(face: Face) -> DrillSpan {
    let layer = match face {
        Face::Top => LayerId::F_CU,
        Face::Bottom => LayerId::B_CU,
    };
    DrillSpan { start: layer, end: layer }
}

fn face_name(face: Face) -> &'static str {
    match face {
        Face::Top => "Top",
        Face::Bottom => "Bottom",
    }
}

/// The side of the post-machining file that has `span` (see [`face_span`]).
fn span_face(span: DrillSpan) -> Face {
    if span.start == LayerId::B_CU {
        Face::Bottom
    } else {
        Face::Top
    }
}

/// Filename stem of one side's post-machining file.
pub(crate) fn file_stem(span: DrillSpan) -> &'static str {
    match span_face(span) {
        Face::Top => "top-post-machining",
        Face::Bottom => "bottom-post-machining",
    }
}

/// `TF.FileFunction` of one side's file: `Other`, with `PostMachining` and the side.
pub(crate) fn file_function(span: DrillSpan) -> String {
    let side = match span_face(span) {
        Face::Top => "Top",
        Face::Bottom => "Bot",
    };
    format!("Other,PostMachining,{side}")
}

/// `TA.AperFunction` of a feature in a Gerber drill file.
pub(crate) fn aper_function(mode: PostMachiningMode) -> &'static str {
    match mode {
        PostMachiningMode::Counterbore => "OtherDrill,Counterbore",
        PostMachiningMode::Countersink => "OtherDrill,Countersink",
    }
}

/// The Excellon header comment of a feature's tool.
pub(crate) fn excellon_comment(tool: usize, size: Nm, p: &PostMachiningInfo, units: ExcellonUnits) -> String {
    let unit = match units {
        ExcellonUnits::Mm => "mm",
        ExcellonUnits::Inch => "in",
    };
    let mode = match p.mode {
        PostMachiningMode::Counterbore => "Counterbore",
        PostMachiningMode::Countersink => "Countersink",
    };
    let angle = p.stated_angle().map_or(String::new(), |a| format!(", angle={a} deg"));
    format!(
        "; {mode} T{tool}: face={}, diameter={} {unit}{angle}, depth={} {unit}",
        face_name(p.face),
        fmt_tool_diameter(size, units),
        fmt_tool_diameter(p.depth, units)
    )
}

/// The cell of the drill report and drill map legend; `-` for an ordinary hole.
pub(crate) fn describe(p: Option<&PostMachiningInfo>, units: ReportUnits) -> String {
    let Some(p) = p else { return "-".into() };
    let depth = format_unit_value(p.depth, units);
    let face = face_name(p.face);
    let mode = match p.mode {
        PostMachiningMode::Counterbore => "counterbore",
        PostMachiningMode::Countersink => "countersink",
    };
    let angle = p.stated_angle().map_or(String::new(), |a| format!(", {a} deg"));
    format!("{face} {mode}{angle}, depth {depth}")
}
