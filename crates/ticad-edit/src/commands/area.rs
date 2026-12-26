//! Rule areas as one command, `area.add kind layers outline [k=v ...]`, for five kinds: keep-out
//! (forbids object types, as `zone.keepout` does), keep-in (placement or routing stays inside),
//! height (component height limits per side), room (the footprints of a sheet, class or group) and
//! stencil (a step-stencil zone with its stencil thickness).
//! The outline takes the forms of `zone.add`. `zone.keepout` is the keep-out form, through `add_kind`.

use super::reply;
use super::zone::shape;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::structure::{AreaMark, ZoneSettings};
use ticad_engine::Reply;
use ticad_model::area::{HeightLimit, HeightRange, KeepIn, RoomBinding};
use ticad_model::mm_f64;
use ticad_engine::Engine;

fn text_or(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

fn list(name: &str, ty: ParamType) -> ParamSpec {
    ParamSpec::optional_keep(name, ty)
}

/// The keys that belong to the area kinds rather than to the zone settings.
const AREA_KEYS: [&str; 7] = ["keep", "top", "bottom", "sheet", "class", "group", "thickness"];

/// A `min,max` height range in mm; an empty end is no limit on that end.
fn range(key: &str, v: &str) -> Result<HeightRange, String> {
    let (lo, hi) = v.split_once(',').ok_or_else(|| format!("{key}=MIN,MAX: give both ends, leaving one empty for no limit"))?;
    let end = |s: &str| -> Result<Option<i64>, String> {
        let s = s.trim();
        if s.is_empty() {
            return Ok(None);
        }
        s.trim_end_matches("mm").parse::<f64>().map(|x| Some(mm_f64(x))).map_err(|_| format!("{key}={v}: '{s}' is not a height in mm"))
    };
    Ok(HeightRange { min: end(lo)?, max: end(hi)? })
}

fn add(e: &mut Engine, p: &Params) -> Reply {
    add_kind(e, p.str("kind").unwrap_or(""), p)
}

/// Add a rule area of `kind` (`keepout`, `keep-in`, `height`, `room` or `stencil`) with the other parameters
/// of `area.add`. `zone.keepout` calls this with `keepout`, so both give the same area.
pub(crate) fn add_kind(e: &mut Engine, kind: &str, p: &Params) -> Reply {
    let kind = kind.to_ascii_lowercase().replace('_', "-");
    let layers: Vec<String> = p.str("layers").unwrap_or("").split(',').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
    let all: Vec<&str> = p.str("settings").unwrap_or("").split_whitespace().collect();
    let (kv, bare): (Vec<&str>, Vec<&str>) = all.into_iter().partition(|w| w.contains('='));
    let (area_kv, zone_kv): (Vec<&str>, Vec<&str>) = kv.into_iter().partition(|w| AREA_KEYS.iter().any(|k| w.split_once('=').is_some_and(|(n, _)| n == *k)));
    let outline = match shape(p, &bare) {
        Ok(s) => s,
        Err(m) => return Reply::error(m),
    };
    let mut z = match ZoneSettings::parse(&zone_kv) {
        Ok(z) => z,
        Err(m) => return Reply::error(m),
    };
    let mark = match kind_mark(&kind, &mut z, &area_kv) {
        Ok(m) => m,
        Err(m) => return Reply::error(m),
    };
    reply(e.add_area(&layers, outline, &z, &mark))
}

/// The value of key `k` among the `key=value` words `kv`.
fn value<'a>(kv: &[&'a str], k: &str) -> Option<&'a str> {
    kv.iter().find_map(|w| w.split_once('=').filter(|(n, _)| *n == k).map(|(_, v)| v))
}

/// Whether key `k` is among the `key=value` words `kv`.
fn has(kv: &[&str], k: &str) -> bool {
    value(kv, k).is_some()
}

/// The mark and the settings defaults of one kind. Keep-in, height and room areas forbid nothing
/// unless the settings say so, so their keep-out flags start allowed.
fn kind_mark(kind: &str, z: &mut ZoneSettings, kv: &[&str]) -> Result<AreaMark, String> {
    let get = |k: &str| value(kv, k);
    // Refuse the area keys of other kinds; `own` are the keys this kind takes.
    let plain = |own: &[&str]| -> Result<(), String> {
        for k in AREA_KEYS {
            if !own.contains(&k) && has(kv, k) {
                return Err(format!("{k}= does not apply to a {kind} area"));
            }
        }
        Ok(())
    };
    let allow_all = |z: &mut ZoneSettings| {
        z.allow_tracks.get_or_insert(true);
        z.allow_vias.get_or_insert(true);
        z.allow_pads.get_or_insert(true);
        z.allow_pour.get_or_insert(true);
        z.allow_footprints.get_or_insert(true);
    };
    match kind {
        "keepout" | "keep-out" => {
            plain(&[])?;
            Ok(AreaMark::default())
        }
        "keep-in" | "keepin" => {
            plain(&["keep"])?;
            allow_all(z);
            let keep = match get("keep") {
                Some("placement") => KeepIn::Placement,
                Some("routing") => KeepIn::Routing,
                Some(v) => return Err(format!("keep={v}: placement or routing")),
                None => return Err("a keep-in area needs keep=placement or keep=routing".into()),
            };
            Ok(AreaMark { keep_in: Some(keep), ..AreaMark::default() })
        }
        "height" => {
            plain(&["top", "bottom"])?;
            allow_all(z);
            let top = get("top").map(|v| range("top", v)).transpose()?.unwrap_or_default();
            let bottom = get("bottom").map(|v| range("bottom", v)).transpose()?.unwrap_or_default();
            if !has(kv, "top") && !has(kv, "bottom") {
                return Err("a height area needs top=MIN,MAX and/or bottom=MIN,MAX in mm".into());
            }
            Ok(AreaMark { height: Some(HeightLimit { top, bottom }), ..AreaMark::default() })
        }
        "room" => {
            plain(&["sheet", "class", "group"])?;
            allow_all(z);
            let chosen: Vec<&str> = ["sheet", "class", "group"].into_iter().filter(|k| has(kv, k)).collect();
            let room = match chosen.as_slice() {
                ["sheet"] => RoomBinding::Sheet(get("sheet").unwrap_or("").to_owned()),
                ["class"] => RoomBinding::Class(get("class").unwrap_or("").to_owned()),
                ["group"] => RoomBinding::Group(get("group").unwrap_or("").to_owned()),
                _ => return Err("a room needs exactly one of sheet=/Ch1/, class=NAME or group=UUID".into()),
            };
            Ok(AreaMark { room: Some(room), ..AreaMark::default() })
        }
        "stencil" => {
            plain(&["thickness"])?;
            allow_all(z);
            let v = get("thickness").ok_or("a step-stencil zone needs thickness=MM")?;
            let t = v
                .trim_end_matches("mm")
                .parse::<f64>()
                .ok()
                .filter(|t| t.is_finite() && *t > 0.0)
                .ok_or_else(|| format!("thickness={v}: give a thickness above zero in mm"))?;
            Ok(AreaMark { stencil: Some(mm_f64(t)), ..AreaMark::default() })
        }
        other => Err(format!("area kind '{other}': use keepout, keep-in, height, room or stencil")),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("area.add", "Add Rule Area");
    s.description = "Add a rule area on `layers` (comma-separated), bounded by `rect`, `points` or bare corner words as zone.add. `kind` is keepout (also `zone.keepout`, which is this form with kind keepout) (forbids tracks=no vias=no pads=yes pour=no footprints=yes), keep-in (keep=placement or keep=routing: parts or tracks must stay inside), height (top=MIN,MAX and/or bottom=MIN,MAX in mm, an empty end is no limit) or room (exactly one of sheet=/Ch1/, class=NAME, group=UUID, whose footprints the room selects) or stencil (a step-stencil zone, thickness=MM, on F.Paste or F.Cu for the top stencil, B.Paste or B.Cu for the bottom); name=N names it; one undo step.".into();
    s.keywords = vec!["rule area".into(), "keep out".into(), "keep in".into(), "height".into(), "room".into(), "placement".into()];
    s.menu = Some("Edit/Add area".into());
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("keepout, keep-in, height, room or stencil."),
        ParamSpec::required("layers", ParamType::TextList).doc("Layers, e.g. [\"F.Cu\"] or \"F.Cu,B.Cu\"."),
        text_or("settings").rest().doc("Bare corner words (X0,Y0 X1,Y1 or poly X,Y ...) and key=value words: tracks= vias= pads= pour= footprints= for keepout; keep=placement|routing for keep-in; top=MIN,MAX bottom=MIN,MAX for height; sheet=, class= or group= for room; thickness=MM for stencil; name=N."),
        list("rect", ParamType::NumList).doc("Rectangle [x0, y0, x1, y1] in mm (default: the board outline)."),
        list("points", ParamType::PointList).doc("Or a polygon [[x, y], ...] in mm."),
    ];
    s.example = Some("area.add room F.Cu 2,2 8,8 class=Analog".into());
    r.register(s, Box::new(add))
}
