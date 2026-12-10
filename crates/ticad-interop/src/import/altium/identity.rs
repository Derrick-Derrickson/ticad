//! Altium identities and 3D bodies kept on a ticad board so the Altium writer can put them
//! back, and Altium's "Update PCB Document" still matches the board to the schematic.
//!
//! A footprint keeps:
//! - `altium:UNIQUEID` and `altium:SOURCE*`: the component's schematic link (see build.rs);
//! - [`ALTIUM_COMPONENT_FIELD`]: the other Component record keys (`CHANNELOFFSET`,
//!   `FOOTPRINTDESCRIPTION`, ...), as `KEY=VALUE|KEY=VALUE`;
//! - [`ALTIUM_POSE_FIELD`]: where the footprint was when imported;
//! - [`ALTIUM_BODY_FIELD_PREFIX`]`N`: each ComponentBody record, in Altium coordinates of
//!   that pose. The writer moves them with the footprint.
//!
//! The board keeps each net's, differential pair's and class's own Altium keys (its
//! `UNIQUEID`, colour, ...) as board variables under [`ALTIUM_NET_PREFIX`],
//! [`ALTIUM_DIFFPAIR_PREFIX`] and [`ALTIUM_CLASS_PREFIX`].

use ticad_model::{Nm, Point};

use super::records::{get_prop, parse_ascii_coord_to_nm, AltiumComponentBody};

/// Footprint field holding the Component record keys ticad has no field for.
pub const ALTIUM_COMPONENT_FIELD: &str = "altium:component";
/// Footprint field holding the footprint's pose when imported: `x_nm,y_nm,angle,F|B`.
pub const ALTIUM_POSE_FIELD: &str = "altium:pose";
/// Footprint field prefix holding one ComponentBody record each (the key ends with its index).
pub const ALTIUM_BODY_FIELD_PREFIX: &str = "altium:body.";
/// Board variable prefix holding a net's Altium keys (the key ends with the net name).
pub const ALTIUM_NET_PREFIX: &str = "altium:net.";
/// Board variable prefix holding a differential pair's Altium keys (the key ends with its name).
pub const ALTIUM_DIFFPAIR_PREFIX: &str = "altium:diffpair.";
/// Board variable prefix holding a class's Altium keys (the key ends with `KIND.NAME`).
pub const ALTIUM_CLASS_PREFIX: &str = "altium:class.";

/// Component record keys the writer derives from the footprint itself.
const COMPONENT_OWN_KEYS: &[&str] = &[
    "RECORD", "ID", "INDEXFORSAVE", "SELECTION", "LAYER", "LOCKED", "POLYGONOUTLINE",
    "USERROUTED", "PRIMITIVELOCK", "X", "Y", "PATTERN", "NAMEON", "COMMENTON", "GROUPNUM",
    "COUNT", "ROTATION", "HEIGHT", "UNIQUEID", "COMMENT",
];

/// Net record keys the writer derives from the net itself.
pub const NET_OWN_KEYS: &[&str] = &[
    "RECORD", "ID", "INDEXFORSAVE", "SELECTION", "LAYER", "LOCKED", "POLYGONOUTLINE",
    "USERROUTED", "UNIONINDEX", "PRIMITIVELOCK", "NAME",
];

/// `KEY=VALUE|KEY=VALUE` text of a property list.
pub fn encode_props<'a>(props: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut out = String::new();
    for (k, v) in props {
        if !out.is_empty() {
            out.push('|');
        }
        out.push_str(k);
        out.push('=');
        out.push_str(&v.replace(['|', '\r', '\n'], " "));
    }
    out
}

/// The property list of [`encode_props`] text, keys in order (duplicates kept).
pub fn decode_props(text: &str) -> Vec<(String, String)> {
    text.split('|')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// The keys of a property list a writer of `own` keys would lose.
pub fn extra_props<'a>(props: &'a [(String, String)], own: &[&str]) -> Vec<(&'a str, &'a str)> {
    props
        .iter()
        .filter(|(k, _)| !own.iter().any(|o| k.eq_ignore_ascii_case(o)))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

/// The Component record keys kept in [`ALTIUM_COMPONENT_FIELD`]: all but the ones the writer
/// derives, the schematic link (kept as `altium:SOURCE*` fields) and decoder bookkeeping.
pub fn component_extras(props: &[(String, String)]) -> String {
    encode_props(
        extra_props(props, COMPONENT_OWN_KEYS)
            .into_iter()
            .filter(|(k, _)| {
                let up = k.to_ascii_uppercase();
                !up.starts_with("SOURCE") && !up.starts_with("RAW_")
            }),
    )
}

/// A footprint's pose: its origin and angle in ticad coordinates, and its side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: Point,
    pub angle: f64,
    pub back: bool,
}

impl Pose {
    pub fn encode(&self) -> String {
        format!(
            "{},{},{},{}",
            self.pos.x,
            self.pos.y,
            self.angle,
            if self.back { "B" } else { "F" }
        )
    }

    pub fn decode(text: &str) -> Option<Pose> {
        let mut it = text.split(',');
        let x = it.next()?.trim().parse().ok()?;
        let y = it.next()?.trim().parse().ok()?;
        let angle: f64 = it.next()?.trim().parse().ok()?;
        let back = match it.next()?.trim() {
            "B" => true,
            "F" => false,
            _ => return None,
        };
        if !angle.is_finite() {
            return None;
        }
        Some(Pose { pos: Point::new(x, y), angle, back })
    }

    /// Whether `other` is the same pose (angles compared modulo 360°).
    pub fn same(&self, other: &Pose) -> bool {
        let da = (self.angle - other.angle).rem_euclid(360.0);
        self.pos == other.pos && self.back == other.back && (da < 1e-9 || da > 360.0 - 1e-9)
    }

    /// Map a point fixed to a footprint at `self` to the footprint at `to`.
    pub fn map_point(&self, p: Point, to: &Pose) -> Point {
        let rel = Point::new(p.x.saturating_sub(self.pos.x), p.y.saturating_sub(self.pos.y))
            .rotated(-self.angle);
        let local = if self.back != to.back { Point::new(rel.x, rel.y.saturating_neg()) } else { rel };
        let w = local.rotated(to.angle);
        Point::new(to.pos.x.saturating_add(w.x), to.pos.y.saturating_add(w.y))
    }

    /// Map an angle (degrees, counter-clockwise) fixed to a footprint at `self` to the
    /// footprint at `to`, in [0, 360).
    pub fn map_angle(&self, a: f64, to: &Pose) -> f64 {
        let local = a - self.angle;
        let local = if self.back != to.back { -local } else { local };
        (to.angle + local).rem_euclid(360.0)
    }
}

/// The ComponentBody record keys of `body` to keep, in ASCII form: no `COMPONENT` or
/// `INDEXFORSAVE` (the writer numbers them again). A body read from a binary file gets its
/// layer and outline as the ASCII keys Altium writes.
pub fn body_record(body: &AltiumComponentBody) -> String {
    let props = &body.properties;
    let skip = |k: &str| {
        let up = k.to_ascii_uppercase();
        up == "RECORD" || up == "COMPONENT" || up == "INDEXFORSAVE" || up.starts_with("RAW_")
    };
    if get_prop(props, "RAW_BINARY_RECORD").is_none() {
        return encode_props(
            props.iter().filter(|(k, _)| !skip(k)).map(|(k, v)| (k.as_str(), v.as_str())),
        );
    }
    // Binary: V7_LAYER is the layer; the outline is a vertex list without arcs. Write the record
    // as Altium's own ASCII save does: the primitive keys, the shape (ISSHAPEBASED=TRUE with its
    // contour), then the body keys. CAVITYHEIGHT and MODEL.SNAPCOUNT are binary-only keys.
    let get = |k: &str| get_prop(props, k).map(|v| v.trim_end_matches('\0').to_owned());
    let mut kv: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| kv.push((k.to_owned(), v));
    put("LAYER", body.common.layer.clone());
    // The common header flags, as the ASCII decoder reads them back: 0x01 selected, 0x02
    // polygon outline, 0x04 *clear* means locked, 0x08 user-routed.
    let flags = body.common.flags;
    let flag = |on: bool| if on { "TRUE" } else { "FALSE" }.to_owned();
    put("SELECTION", flag(flags & 0x0001 != 0));
    put("LOCKED", flag(flags & 0x0004 == 0));
    put("POLYGONOUTLINE", flag(flags & 0x0002 != 0));
    put("USERROUTED", flag(flags & 0x0008 != 0));
    put("UNIONINDEX", get("UNIONINDEX").unwrap_or_else(|| "0".to_owned()));
    put("NAME", get("NAME").unwrap_or_else(|| " ".to_owned()));
    put("KIND", get("KIND").unwrap_or_else(|| "0".to_owned()));
    put("SUBPOLYINDEX", get("SUBPOLYINDEX").unwrap_or_else(|| "-1".to_owned()));
    put("ARCRESOLUTION", get("ARCRESOLUTION").unwrap_or_else(|| "0.5mil".to_owned()));
    put("ISSHAPEBASED", "TRUE".to_owned());
    let zero_angle = crate::export::altium::records::format_altium_angle(0.0);
    put("MAINCONTOURVERTEXCOUNT", body.outline.len().to_string());
    for (i, v) in body.outline.iter().enumerate() {
        put(&format!("KIND{i}"), "0".to_owned());
        put(&format!("VX{i}"), nm_to_mil(v.x_nm));
        put(&format!("VY{i}"), nm_to_mil(v.y_nm));
        put(&format!("CX{i}"), "0mil".to_owned());
        put(&format!("CY{i}"), "0mil".to_owned());
        put(&format!("SA{i}"), zero_angle.clone());
        put(&format!("EA{i}"), zero_angle.clone());
        put(&format!("R{i}"), "0mil".to_owned());
    }
    put("HOLECOUNT", "0".to_owned());
    const DONE: [&str; 13] = [
        "LAYER", "V7_LAYER", "SELECTION", "LOCKED", "POLYGONOUTLINE", "USERROUTED", "UNIONINDEX",
        "NAME", "KIND", "SUBPOLYINDEX", "ISSHAPEBASED", "CAVITYHEIGHT", "MODEL.SNAPCOUNT",
    ];
    let embedded = get("MODEL.EMBED").is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
    // The binary has ARCRESOLUTION twice (primitive and body); the first is written above.
    let mut arc_resolution_seen = false;
    for (k, v) in props {
        if skip(k) || DONE.iter().any(|d| k.eq_ignore_ascii_case(d)) {
            continue;
        }
        if k.eq_ignore_ascii_case("ARCRESOLUTION") && !std::mem::replace(&mut arc_resolution_seen, true) {
            continue;
        }
        put(k, v.trim_end_matches('\0').to_owned());
        if k.eq_ignore_ascii_case("MODEL.MODELTYPE") && embedded && get("MODEL.MODELSOURCE").is_none() {
            put("MODEL.MODELSOURCE", "Undefined".to_owned());
        }
    }
    encode_props(kv.iter().map(|(k, v)| (k.as_str(), v.as_str())))
}

fn nm_to_mil(nm: Nm) -> String {
    crate::export::altium::records::nm_to_altium_mil(nm)
}

/// What [`move_body_record`] changed beyond plain coordinates, for the export report.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BodyMove {
    /// The body moved to the other side of the board.
    pub flipped: bool,
    /// The body shows a 3D model (STEP), not an extruded outline.
    pub has_model: bool,
}

/// Move a kept ComponentBody record (in Altium coordinates of the footprint at `from`) with
/// its footprint to `to`. Coordinates are in Altium units; `offset` is the writer's workspace
/// offset (Altium = (x + dx, -y + dy) of ticad). Returns the record and what changed.
pub fn move_body_record(
    text: &str,
    from: &Pose,
    to: &Pose,
    offset: (Nm, Nm),
) -> (String, BodyMove) {
    let mut props = decode_props(text);
    let flipped = from.back != to.back;
    let has_model = props.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("MODEL.MODELTYPE") && v.trim() != "0"
    });
    let to_ticad = |x: &str, y: &str| -> Option<Point> {
        let ax = parse_ascii_coord_to_nm(x).ok()?;
        let ay = parse_ascii_coord_to_nm(y).ok()?;
        Some(Point::new(ax, ay.saturating_neg()))
    };
    let to_altium = |p: Point| -> (String, String) {
        (nm_to_mil(p.x.saturating_add(offset.0)), nm_to_mil(p.y.saturating_neg().saturating_add(offset.1)))
    };
    let get = |props: &[(String, String)], key: &str| -> Option<String> {
        props.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
    };
    let set = |props: &mut Vec<(String, String)>, key: &str, val: &str| {
        for (k, v) in props.iter_mut() {
            if k.eq_ignore_ascii_case(key) {
                *v = val.to_owned();
            }
        }
    };
    let move_pair = |props: &mut Vec<(String, String)>, kx: &str, ky: &str| {
        if let (Some(x), Some(y)) = (get(props, kx), get(props, ky))
            && let Some(p) = to_ticad(&x, &y)
        {
            let (nx, ny) = to_altium(from.map_point(p, to));
            set(props, kx, &nx);
            set(props, ky, &ny);
        }
    };
    // Altium angles are counter-clockwise with Y up, as ticad's are on screen.
    let move_angle = |props: &mut Vec<(String, String)>, key: &str, sci: bool| {
        if let Some(v) = get(props, key)
            && let Ok(a) = v.trim().parse::<f64>()
        {
            let na = from.map_angle(a, to);
            let text = if sci {
                crate::export::altium::records::format_altium_angle(na)
            } else {
                format!("{na:.3}")
            };
            set(props, key, &text);
        }
    };

    let mut indices: Vec<String> = props
        .iter()
        .filter_map(|(k, _)| k.strip_prefix("VX").filter(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .map(str::to_owned)
        .collect();
    indices.sort();
    indices.dedup();
    for n in &indices {
        move_pair(&mut props, &format!("VX{n}"), &format!("VY{n}"));
        let is_arc = get(&props, &format!("KIND{n}")).is_some_and(|k| k.trim() == "1");
        if is_arc {
            move_pair(&mut props, &format!("CX{n}"), &format!("CY{n}"));
            move_angle(&mut props, &format!("SA{n}"), true);
            move_angle(&mut props, &format!("EA{n}"), true);
            if flipped {
                // A mirrored arc runs the other way: its start and end angles trade places.
                let sa = get(&props, &format!("SA{n}"));
                let ea = get(&props, &format!("EA{n}"));
                if let (Some(sa), Some(ea)) = (sa, ea) {
                    set(&mut props, &format!("SA{n}"), &ea);
                    set(&mut props, &format!("EA{n}"), &sa);
                }
            }
        }
    }
    // Hole contours: H{h}VX{n} / H{h}VY{n} (straight vertices only).
    let mut holes: Vec<String> = props
        .iter()
        .filter_map(|(k, _)| {
            let rest = k.strip_prefix('H')?;
            let (h, n) = rest.split_once("VX")?;
            let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
            (digits(h) && digits(n)).then(|| format!("{h}VX{n}"))
        })
        .collect();
    holes.sort();
    holes.dedup();
    for hn in &holes {
        let (h, n) = hn.split_once("VX").unwrap_or_default();
        move_pair(&mut props, &format!("H{h}VX{n}"), &format!("H{h}VY{n}"));
    }
    move_pair(&mut props, "MODEL.2D.X", "MODEL.2D.Y");
    // The texture centre is a board position when a texture is set (0,0 when unused).
    let textured = get(&props, "TEXTURE").is_some_and(|t| !t.trim().is_empty())
        || [get(&props, "TEXTURECENTERX"), get(&props, "TEXTURECENTERY")]
            .iter()
            .any(|v| v.as_deref().and_then(|v| parse_ascii_coord_to_nm(v).ok()).is_some_and(|c| c != 0));
    if textured {
        move_pair(&mut props, "TEXTURECENTERX", "TEXTURECENTERY");
    }
    move_angle(&mut props, "TEXTUREROTATION", true);
    if has_model {
        move_angle(&mut props, "MODEL.3D.ROTZ", false);
    }
    if flipped
        && let Some(v) = get(&props, "BODYPROJECTION")
    {
        let nv = if v.trim() == "1" { "0" } else { "1" };
        set(&mut props, "BODYPROJECTION", nv);
    }
    let out = encode_props(props.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    (out, BodyMove { flipped, has_model })
}
