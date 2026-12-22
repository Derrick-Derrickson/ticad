//! Fiducial command: `place.fiducial` (T3.030, REQ_BRD_214).

use super::array::parse_point_on_board;
use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::mech::fiducial::{place_fiducial, FiducialKind, FiducialOptions, DEFAULT_DIAMETER, DEFAULT_MASK};
use ticad_engine::EngineError;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{fmt_mm, Nm};
use ticad_model::LayerId;

fn length_or(raw: &str, default: Nm, unit: LengthUnit, label: &str) -> Result<Nm, EngineError> {
    match raw.trim() {
        "" => Ok(default),
        s => parse_length(s, unit).map_err(|e| EngineError(format!("{label} '{s}': {e}"))),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("place.fiducial", "Place Fiducial");
    s.description = "Place a global or local fiducial: a copper dot with a solder mask opening and a copper keep-out area.".into();
    s.keywords = vec!["fiducial".into(), "place".into(), "assembly".into(), "alignment".into()];
    s.menu = Some("Place/Fiducial…".into());
    s.mcp_name = Some("place_fiducial".into());
    s.example = Some("place.fiducial kind=global at=120,100".into());
    let optional = |name: &str| ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()));
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("'global' or 'local'."),
        ParamSpec::required("at", ParamType::Text).doc("Position 'X,Y' in mm."),
        optional("for").doc("Reference designator of the component a local fiducial serves."),
        optional("side").doc("'top' or 'bottom'; omit for the component's side, else top."),
        optional("diameter").doc("Copper dot diameter (default 1mm)."),
        optional("mask").doc("Solder mask opening and keep-out diameter (default 2mm)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let unit = units.get().unit;
                let text = |name: &str| p.str(name).unwrap_or("").trim().to_owned();
                let kind = match text("kind").to_ascii_lowercase().as_str() {
                    "global" => FiducialKind::Global,
                    "local" => FiducialKind::Local,
                    other => return Err(EngineError(format!("unknown fiducial kind '{other}': expected global or local"))),
                };
                let side = match text("side").to_ascii_lowercase().as_str() {
                    "" => None,
                    "top" | "front" | "f.cu" => Some(LayerId::F_CU),
                    "bottom" | "back" | "b.cu" => Some(LayerId::B_CU),
                    other => return Err(EngineError(format!("unknown side '{other}': expected top or bottom"))),
                };
                let snap = e.snapshot()?;
                let at = parse_point_on_board(Some(&snap.board), &text("at"), unit, "at")?;
                let mut options = FiducialOptions::new(kind, at);
                options.side = side;
                options.for_ref = Some(text("for")).filter(|s| !s.is_empty());
                options.diameter = length_or(&text("diameter"), DEFAULT_DIAMETER, unit, "diameter")?;
                options.mask = length_or(&text("mask"), DEFAULT_MASK, unit, "mask")?;
                let placed = place_fiducial(&snap.board, &options)?;
                e.apply(placed.ops)?;
                Ok(format!("placed fiducial {} at ({}, {})", placed.reference, fmt_mm(at.x), fmt_mm(at.y)))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
