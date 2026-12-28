//! Fiducial placement command: `place.fiducial` (T3.030, REQ_BRD_214).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::mech::fiducial::{
    place_fiducial, FiducialKind, FiducialSpec, DEFAULT_COPPER_DIAMETER_NM,
    DEFAULT_KEEPOUT_DIAMETER_NM, DEFAULT_MASK_DIAMETER_NM,
};
use ticad_engine::EngineError;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, LayerId};

fn mm_to_nm(mm: f64) -> Nm {
    (mm * 1_000_000.0).round() as Nm
}

fn parse_side(raw: &str) -> Result<Option<LayerId>, EngineError> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    match s.to_ascii_lowercase().as_str() {
        "top" | "front" | "f.cu" | "f_cu" => Ok(Some(LayerId::F_CU)),
        "bottom" | "back" | "b.cu" | "b_cu" => Ok(Some(LayerId::B_CU)),
        _ => Err(EngineError(format!(
            "side must be 'top' ('F.Cu') or 'bottom' ('B.Cu'), not '{s}'"
        ))),
    }
}

fn parse_pos(
    board: &Board,
    at_raw: &str,
    x: Option<Nm>,
    y: Option<Nm>,
) -> Result<Option<Point>, EngineError> {
    let at_raw = at_raw.trim();
    if !at_raw.is_empty() {
        if x.is_some() || y.is_some() {
            return Err(EngineError(
                "place.fiducial: pass either 'at' or 'x'/'y', not both".into(),
            ));
        }
        let (ax, ay) = crate::guides::parse_typed_point_mm(board, at_raw, LengthUnit::Mm)
            .map_err(EngineError)?;
        return Ok(Some(Point::new(mm_to_nm(ax), mm_to_nm(ay))));
    }
    match (x, y) {
        (Some(x), Some(y)) => Ok(Some(Point::new(x, y))),
        (None, None) => Ok(None),
        _ => Err(EngineError(
            "place.fiducial: pass both 'x' and 'y', or neither".into(),
        )),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("place.fiducial", "Place Fiducial");
    s.description =
        "Place a global or local fiducial with a copper dot, solder mask opening, and copper keep-out rule area."
            .into();
    s.keywords = vec![
        "place".into(),
        "fiducial".into(),
        "global".into(),
        "local".into(),
        "optical".into(),
    ];
    s.menu = Some("Place/Fiducial".into());
    s.mcp_name = Some("place_fiducial".into());
    s.example = Some("place.fiducial kind=global x=10 y=10".into());
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text)
            .doc("Fiducial scope: 'global' or 'local'."),
        ParamSpec::optional("for", ParamType::Text, Value::Text(String::new()))
            .doc("Target component reference when kind=local."),
        ParamSpec::optional("at", ParamType::Text, Value::Text(String::new()))
            .doc("Position 'x,y' in mm (alternative to x and y)."),
        ParamSpec::optional_keep("x", ParamType::Length)
            .unit("mm")
            .doc("X coordinate in mm."),
        ParamSpec::optional_keep("y", ParamType::Length)
            .unit("mm")
            .doc("Y coordinate in mm."),
        ParamSpec::optional("side", ParamType::Text, Value::Text(String::new()))
            .doc("Board side: 'top' ('F.Cu') or 'bottom' ('B.Cu'). Defaults to target component's side or 'top'."),
        ParamSpec::optional(
            "diameter",
            ParamType::Length,
            Value::Length(DEFAULT_COPPER_DIAMETER_NM),
        )
        .unit("mm")
        .doc("Copper dot diameter in mm (default 1.0 mm)."),
        ParamSpec::optional(
            "mask_diameter",
            ParamType::Length,
            Value::Length(DEFAULT_MASK_DIAMETER_NM),
        )
        .unit("mm")
        .doc("Solder mask opening diameter in mm (default 2.0 mm)."),
        ParamSpec::optional(
            "keepout_diameter",
            ParamType::Length,
            Value::Length(DEFAULT_KEEPOUT_DIAMETER_NM),
        )
        .unit("mm")
        .doc("Copper keep-out rule area diameter in mm (default 3.0 mm)."),
        ParamSpec::optional("reference", ParamType::Text, Value::Text(String::new()))
            .doc("Optional reference designator (defaults to next FIDn)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let kind = FiducialKind::parse(p.str("kind").unwrap_or(""))?;
                let for_ref = p
                    .str("for")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let side = parse_side(p.str("side").unwrap_or(""))?;
                let snap = e.snapshot()?;
                let pos = parse_pos(
                    &snap.board,
                    p.str("at").unwrap_or(""),
                    p.length("x"),
                    p.length("y"),
                )?;
                let reference = p
                    .str("reference")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let spec = FiducialSpec {
                    kind,
                    for_ref: for_ref.clone(),
                    pos,
                    side,
                    copper_diameter: p.length("diameter"),
                    mask_diameter: p.length("mask_diameter"),
                    keepout_diameter: p.length("keepout_diameter"),
                    reference,
                };
                let (op, uuid) = place_fiducial(&snap.board, spec)?;
                e.apply(vec![op])?;
                let bound = for_ref
                    .map(|r| format!(" for {r}"))
                    .unwrap_or_default();
                Ok(format!(
                    "placed {} fiducial{bound} ({uuid})",
                    kind.as_str()
                ))
            })();
            reply(res)
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pos_rejects_half_specified_position() {
        let board = Board::default();
        assert!(parse_pos(&board, "", Some(10), None).is_err());
        assert!(parse_pos(&board, "", None, Some(10)).is_err());
        assert_eq!(parse_pos(&board, "", None, None).unwrap(), None);
        assert_eq!(
            parse_pos(&board, "", Some(10), Some(20)).unwrap(),
            Some(Point::new(10, 20))
        );
    }
}
