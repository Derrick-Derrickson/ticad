//! Primitive 3D bodies of footprints: `body.add_extrusion`, `body.add_cylinder`,
//! `body.add_sphere` (T4.090, REQ_LIB_118, ARCH_3D_002).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_model::body3d::{self, parse_colour, PrimitiveBody, PrimitiveShape, DEFAULT_COLOUR, OPAQUE};
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::{Item, Point};

fn length(name: &str, doc: &str) -> ParamSpec {
    ParamSpec::required(name, ParamType::Length).unit("mm").doc(doc)
}

fn optional_length(name: &str, doc: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Length, Value::Length(0)).unit("mm").doc(doc)
}

fn footprint_param() -> ParamSpec {
    ParamSpec::required("ref", ParamType::Text).doc("Reference designator of the footprint.")
}

/// The parameters every body has.
fn appearance() -> [ParamSpec; 3] {
    [
        optional_length("standoff", "Height of the lowest point of the body above the board."),
        ParamSpec::optional("colour", ParamType::Text, Value::Text(String::new())).doc("Colour as RRGGBB hex digits (default grey); a leading # is accepted, but starts a comment in tl."),
        ParamSpec::optional("opacity", ParamType::Num, Value::Num(1.0)).doc("Opacity from 0 (not seen) to 1 (opaque)."),
    ]
}

/// The position of a round body's axis or centre in the footprint.
fn centre_params() -> [ParamSpec; 2] {
    [
        optional_length("x", "Centre x from the footprint origin, to the right."),
        optional_length("y", "Centre y from the footprint origin, downwards."),
    ]
}

fn centre(p: &Params) -> Point {
    Point::new(p.length("x").unwrap_or(0), p.length("y").unwrap_or(0))
}

/// The corners of `points`: `x,y` pairs separated by spaces, in mm; a last one equal to the first
/// only closes the polygon.
fn corners(text: &str) -> Result<Vec<Point>, EngineError> {
    let mm = |s: &str| parse_length(s.trim(), LengthUnit::Mm).ok();
    let mut out = text
        .split_whitespace()
        .map(|pair| {
            pair.split_once(',')
                .and_then(|(x, y)| Some(Point::new(mm(x)?, mm(y)?)))
                .ok_or_else(|| EngineError(format!("expected an 'x,y' point in mm, got '{pair}'")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    Ok(out)
}

/// Add the body of `shape` and the appearance in `p` to the footprint `p` names.
fn add(e: &mut Engine, p: &Params, kind: &str, shape: PrimitiveShape) -> Result<String, EngineError> {
    let text = p.str("colour").unwrap_or("").trim();
    let colour = match text {
        "" => DEFAULT_COLOUR,
        _ => parse_colour(text).ok_or_else(|| EngineError(format!("colour '{text}' is not RRGGBB")))?,
    };
    let opacity = p.num("opacity").unwrap_or(1.0);
    if !(0.0..=1.0).contains(&opacity) {
        return Err(EngineError("the opacity must be from 0 to 1".into()));
    }
    let body = PrimitiveBody {
        shape,
        standoff: p.length("standoff").unwrap_or(0),
        colour,
        opacity: (opacity * f64::from(OPAQUE)).round() as u16,
    };
    let reference = p.str("ref").unwrap_or("").trim();
    let snapshot = e.snapshot()?;
    let mut footprint = snapshot.board.footprint(reference).ok_or_else(|| EngineError(format!("no footprint '{reference}'")))?.clone();
    let count = body3d::add(&mut footprint, &body).map_err(EngineError)?;
    e.apply(vec![Op::Replace(Item::Footprint(footprint))])?;
    Ok(format!("added {kind} to {reference}, which now has {count} primitive 3D bodies"))
}

fn spec(id: &str, title: &str, description: &str, menu: &str, example: &str, shape: Vec<ParamSpec>) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = ["3d", "body", "footprint", "model", "primitive"].map(String::from).to_vec();
    s.menu = Some(menu.into());
    s.mcp_name = Some(id.replace('.', "_"));
    s.example = Some(example.into());
    s.params = std::iter::once(footprint_param()).chain(shape).chain(appearance()).collect();
    s
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut shape = vec![
        ParamSpec::required("points", ParamType::PointList).doc("Corners [[x, y], ...] in mm from the footprint origin, y downwards."),
        length("height", "Height of the prism above its standoff."),
    ];
    let s = spec(
        "body.add_extrusion",
        "Add Extruded 3D Body",
        "Give a footprint a 3D body made by extruding a polygon.",
        "Place/3D Body/Extruded Polygon…",
        "body.add_extrusion U1 \"-2,-2 2,-2 2,2 -2,2\" 1.5mm",
        shape,
    );
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let res = corners(p.str("points").unwrap_or("")).and_then(|points| {
                let height = p.length("height").unwrap_or(0);
                add(e, p, "an extruded body", PrimitiveShape::Extrusion { points, height })
            });
            reply(res)
        }),
    )?;

    shape = vec![length("radius", "Radius of the cylinder."), length("height", "Height of the cylinder above its standoff.")];
    shape.extend(centre_params());
    let s = spec(
        "body.add_cylinder",
        "Add Cylinder 3D Body",
        "Give a footprint a 3D body in the shape of an upright cylinder.",
        "Place/3D Body/Cylinder…",
        "body.add_cylinder U1 2mm 5mm",
        shape,
    );
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let shape = PrimitiveShape::Cylinder { centre: centre(p), radius: p.length("radius").unwrap_or(0), height: p.length("height").unwrap_or(0) };
            reply(add(e, p, "a cylinder", shape))
        }),
    )?;

    shape = vec![length("radius", "Radius of the sphere.")];
    shape.extend(centre_params());
    let s = spec(
        "body.add_sphere",
        "Add Sphere 3D Body",
        "Give a footprint a 3D body in the shape of a sphere.",
        "Place/3D Body/Sphere…",
        "body.add_sphere U1 1mm",
        shape,
    );
    r.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let shape = PrimitiveShape::Sphere { centre: centre(p), radius: p.length("radius").unwrap_or(0) };
            reply(add(e, p, "a sphere", shape))
        }),
    )?;
    Ok(())
}
