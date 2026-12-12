//! Altium unions: groups of primitives that Altium moves and selects as one (a tuned
//! meander, an imported logo, a drill table, ...).
//!
//! Each member primitive names its union by a number (`UNIONINDEX`, 0 for none). The import
//! makes each union a ticad group of the items its members became, and records the union
//! number in the board variable [`ALTIUM_UNION_PREFIX`]`<group uuid>`. The writer gives every
//! item of such a group (and of every tuning pattern) its union's number again, so unions
//! follow what is done to them in ticad: a deleted item leaves its union, a union with no
//! items left is gone, an item added to the group joins it, and a copied item, which is in
//! no group, is in no union.

//!
//! # `SmartUnions` records
//!
//! A binary PcbDoc also keeps, in the `SmartUnions` stream, the settings of the unions Altium
//! maintains itself (see `binary::decode_smart_unions` for the stream layout). Each record is a
//! property text. What is known of it, from the corpus files (fastino: 15 length tunings and a
//! drill table; hifive1: a drill table) and from the meanders the records describe:
//!
//! Every record:
//! - `UNIONINDEX`, `FUNIONINDEX`: the union the record belongs to (the same number).
//! - `UNIONTYPE`: 1 = drill table, 4 = interactive length tuning. Others are not known.
//! - `LAYER`, `LOCKED`, `PRIMITIVESLOCKED`, `KEEPOUT`, `X1`..`Y2`, `ROTATION`, `ALIGNMENT`,
//!   `MIRROR`, `PLACEHOLDERX/Y`: the usual primitive keys; only `LAYER` is used.
//!
//! `UNIONTYPE=1` (drill table): `COLUMN*` layout settings and the table's text template. Not
//! decoded: the table's tracks and texts are already items of the union.
//!
//! `UNIONTYPE=4` (length tuning), decoded into a KiCad-style `tuning_pattern`:
//! - `SX`,`SY` / `EX`,`EY`: start and end of the tuned section's base line (the straight
//!   track the meander replaced); `LINE0.X1`.. repeats it with `LINE0.WIDTH`, its track width.
//!   Sure: they are the meander's end points.
//! - `GAP`: edge-to-edge gap between the meander's parallel runs. Sure: run pitch = `GAP` + width
//!   on every tuning. KiCad's `min_spacing` is the centre-line pitch, so it gets `GAP` + width.
//! - `AMPLITUDE` / `MINAMPLITUDE`: maximum and minimum meander height (KiCad `max_amplitude`,
//!   `min_amplitude`). Fairly sure: every meander's height (centre lines) is at most
//!   `AMPLITUDE`; Altium clips them to reach the target length.
//! - `MITTERRADIUSRATIO`: the miter (corner cut) as a fraction of the run pitch. Sure for
//!   `STYLE=0`: the 45-degree legs are that fraction of the pitch. KiCad's chamfer is
//!   `corner_radius_percent` / 200 of the pitch, so it gets the ratio x 200.
//! - `STYLE`: 0 = mitered lines (45-degree corners; KiCad `rounded no`). Other values (arcs,
//!   rounded, trapezoid, sawtooth) are not in the corpus, so they are left to KiCad's default.
//! - `TARGETLENGTH`: the target length, a bare integer in Altium internal units (1e-4 mil).
//!   Sure: every tuned net's track length is the same 59.7 mil (pad and via lengths) short of it.
//! - `TOLERANCE`: the allowed shortfall (likely the matched-length rule's tolerance). Unsure;
//!   imported as `target_length_min` = target - tolerance, `target_length_max` = target.
//! - `NETNAME` / `TUNEDOBJECT`: the tuned net (KiCad `last_netname`).
//! - `SINGLESIDE`: meanders on one side of the base line only (KiCad `single_sided`).
//! - `OUTPUTTRACESCOUNT`, `MODE`: 1 and 0 for every (single-ended) corpus tuning; a
//!   differential-pair tuning probably differs. Only 1 / 0 records are decoded.
//! - `ACCLISTn{X1,Y1,X2,Y2,WIDTH,UNIONINDEX}`: the meander's track segments as Altium last
//!   made them (the union's tracks). `ACCORDIONLENGTH`: the meander's extent along the base
//!   line. `MAINCONTOURVERTEXCOUNT`, `KINDn`/`VXn`/`VYn`/...: the outline the meander may
//!   fill; `CENTRALLINE*`: an empty polyline. Not needed: the items are already on the board.
//! - Not understood: `TARGETLENGTHMODE` (1 everywhere), `AMPLITUDEINCREMENT`, `GAPINCREMENT`
//!   (dialog step sizes), `CLIPTOTARGETLENGTH`, `SAWTOOTH*`, `TRACETUNINGVALID`,
//!   `TRACETUNINGINTERNAL`, `ISSHAPEBASED`, `SOLDERMASK*`.
//!
//! Every record is also kept whole, base64-encoded, in the board variable
//! [`ALTIUM_SMART_UNION_PREFIX`]`<group or tuning pattern uuid>`, and a record that is not a
//! decodable tuning leaves its union a plain group. The ASCII PcbDoc has no such records, so
//! export writes the members' union numbers only.
//!
//! `SharedUnion` (pads drawn by regions) and `UnionFeatures` (`DEADCOPPER=TRUE` flags) are
//! not read.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use base64::Engine as _;
use ticad_model::group::{Generated, Group};
use ticad_model::{fmt_mm, Board, LayerId};
use ticad_sexpr::Sexpr;

use super::records::{altium_units_to_nm, get_prop, parse_ascii_coord_to_nm, AltiumSmartUnion, PropertyList};

/// Board variable prefix marking a group (or tuning pattern) as an Altium union; the key
/// ends with the group's UUID, the value is the union's number in the source file.
pub const ALTIUM_UNION_PREFIX: &str = "altium:union.";

/// Board variable prefix holding a union's `SmartUnions` record, base64-encoded; the key ends
/// with the UUID of the union's group or tuning pattern.
pub const ALTIUM_SMART_UNION_PREFIX: &str = "altium:smart_union.";

/// The UUIDs of the board-level items a union can hold: tracks, vias, graphics, zones and
/// texts. Pads and footprint items belong to their footprint, which ticad groups whole.
pub fn union_item_uuids(board: &Board) -> HashSet<&str> {
    let mut out: HashSet<&str> = HashSet::new();
    out.extend(board.tracks.iter().map(|t| t.uuid.as_str()));
    out.extend(board.vias.iter().map(|v| v.uuid.as_str()));
    out.extend(board.graphics.iter().map(|g| g.uuid.as_str()));
    out.extend(board.zones.iter().map(|z| z.uuid.as_str()));
    out.extend(board.texts.iter().map(|t| t.uuid.as_str()));
    out.remove("");
    out
}

/// The name a union's group gets: Altium's own when the file has one.
pub fn union_name(index: u32, names: &BTreeMap<u32, String>) -> String {
    names.get(&index).cloned().unwrap_or_else(|| format!("Union {index}"))
}

/// Add each union (`members`: the UUIDs of the items made from each union's primitives) to
/// the board: a tuning pattern for a length tuning whose `SmartUnions` record decodes
/// ([`AltiumTuning`]; `layer` maps Altium layer names), a group otherwise. Both are marked
/// with [`ALTIUM_UNION_PREFIX`], and keep their union's `SmartUnions` record. Items that are
/// not board-level items or already in a group are left out; a union with no items left is
/// dropped.
pub fn add_unions(
    board: &mut Board,
    members: BTreeMap<u32, Vec<String>>,
    names: &BTreeMap<u32, String>,
    smart: &[AltiumSmartUnion],
    layer: impl Fn(&str) -> Option<LayerId>,
    mut next_uuid: impl FnMut() -> String,
) {
    let mut records: HashMap<u32, &AltiumSmartUnion> = HashMap::new();
    for r in smart {
        if let Some(i) = get_prop(&r.properties, "UNIONINDEX").and_then(|v| v.trim().parse().ok()) {
            records.entry(i).or_insert(r);
        }
    }
    let live: HashSet<String> = union_item_uuids(board).into_iter().map(str::to_owned).collect();
    let mut grouped: HashSet<String> = board.groups.iter().flat_map(|g| g.members.iter().cloned()).collect();
    for (index, uuids) in members {
        let members: Vec<String> =
            uuids.into_iter().filter(|u| live.contains(u) && grouped.insert(u.clone())).collect();
        if index == 0 || members.is_empty() {
            continue;
        }
        let uuid = next_uuid();
        let name = union_name(index, names);
        let record = records.get(&index).copied();
        let tuning = record
            .and_then(|r| AltiumTuning::from_props(&r.properties))
            .and_then(|t| layer(&t.layer).map(|l| t.params(l)));
        let added = match tuning {
            Some(params) => {
                board.generated.push(Generated {
                    uuid: uuid.clone(),
                    kind: "tuning_pattern".into(),
                    name,
                    params,
                    members,
                });
                true
            }
            None => board.add_group(Group { name, uuid: uuid.clone(), members }).is_ok(),
        };
        if added {
            board.vars.user.insert(format!("{ALTIUM_UNION_PREFIX}{uuid}"), index.to_string());
            if let Some(r) = record {
                let raw = base64::engine::general_purpose::STANDARD.encode(&r.raw);
                board.vars.user.insert(format!("{ALTIUM_SMART_UNION_PREFIX}{uuid}"), raw);
            }
        }
    }
}

/// The settings of an Altium length tuning (a `UNIONTYPE=4` `SmartUnions` record) that map
/// onto KiCad's tuning pattern. Lengths in nm, points in Altium coordinates (Y up).
#[derive(Clone, Debug, PartialEq)]
pub struct AltiumTuning {
    pub layer: String,
    pub start: (i64, i64),
    pub end: (i64, i64),
    pub track_width: i64,
    pub gap: i64,
    pub amplitude: i64,
    pub min_amplitude: i64,
    /// Miter legs as a fraction of the run pitch.
    pub miter_ratio: f64,
    /// `STYLE=0`: 45-degree corners. `None` for styles not known.
    pub mitered: Option<bool>,
    pub target_length: i64,
    pub tolerance: i64,
    pub single_sided: bool,
    pub net: String,
}

impl AltiumTuning {
    /// The tuning a record describes, if it is a single-ended length tuning with every
    /// setting used readable.
    pub fn from_props(p: &PropertyList) -> Option<AltiumTuning> {
        let int = |k: &str| get_prop(p, k).and_then(|v| v.trim().parse::<i64>().ok());
        let len = |k: &str| get_prop(p, k).and_then(|v| parse_ascii_coord_to_nm(v).ok());
        let flag = |k: &str| get_prop(p, k).map(|v| v.trim().eq_ignore_ascii_case("TRUE"));
        if int("UNIONTYPE")? != 4 || int("MODE")? != 0 || int("OUTPUTTRACESCOUNT")? != 1 {
            return None;
        }
        let net = get_prop(p, "NETNAME").or_else(|| get_prop(p, "TUNEDOBJECT"))?.trim().to_owned();
        Some(AltiumTuning {
            layer: get_prop(p, "LAYER")?.trim().to_owned(),
            start: (len("SX")?, len("SY")?),
            end: (len("EX")?, len("EY")?),
            track_width: len("LINE0.WIDTH")?,
            gap: len("GAP")?,
            amplitude: len("AMPLITUDE")?,
            min_amplitude: len("MINAMPLITUDE").unwrap_or(0),
            miter_ratio: get_prop(p, "MITTERRADIUSRATIO").and_then(|v| v.trim().parse::<f64>().ok()).filter(|r| r.is_finite())?,
            mitered: match int("STYLE")? {
                0 => Some(true),
                _ => None,
            },
            target_length: altium_units_to_nm(int("TARGETLENGTH")?),
            tolerance: len("TOLERANCE").unwrap_or(0),
            single_sided: flag("SINGLESIDE").unwrap_or(false),
            net,
        })
    }

    /// KiCad `tuning_pattern` parameters, in KiCad's order (see the module notes).
    pub fn params(&self, layer: LayerId) -> Vec<Sexpr> {
        let a = |s: &str| Sexpr::atom(s);
        let node = |head: &str, v: Sexpr| Sexpr::List(vec![a(head), v]);
        let mm = |nm: i64| Sexpr::atom(fmt_mm(nm));
        let xy = |(x, y): (i64, i64)| Sexpr::List(vec![a("xy"), mm(x), mm(y.saturating_neg())]);
        let yes_no = |b: bool| a(if b { "yes" } else { "no" });
        let pitch = self.gap.saturating_add(self.track_width);
        let mut out = vec![
            node("layer", Sexpr::string(layer.name())),
            node("base_line", Sexpr::List(vec![a("pts"), xy(self.start), xy(self.end)])),
            node("corner_radius_percent", Sexpr::atom((self.miter_ratio * 200.0).round().clamp(0.0, 100.0).to_string())),
            node("end", xy(self.end)),
            node("last_netname", Sexpr::string(&self.net)),
            node("last_track_width", mm(self.track_width)),
            node("max_amplitude", mm(self.amplitude)),
            node("min_amplitude", mm(self.min_amplitude)),
            node("min_spacing", mm(pitch)),
            node("origin", xy(self.start)),
            node("override_custom_rules", yes_no(true)),
        ];
        if let Some(mitered) = self.mitered {
            out.push(node("rounded", yes_no(!mitered)));
        }
        out.extend([
            node("single_sided", yes_no(self.single_sided)),
            node("target_length", mm(self.target_length)),
            node("target_length_max", mm(self.target_length)),
            node("target_length_min", mm(self.target_length.saturating_sub(self.tolerance))),
            node("tuning_mode", Sexpr::string("single")),
        ]);
        out
    }
}

/// The union number the Altium writer gives each item in a union: every item of a group
/// marked as an Altium union (nested groups included) and of every tuning pattern. A union
/// keeps its number from the source file while no other union has it; the others (and
/// tuning patterns made in ticad) get numbers above all of those. Unions without a single
/// item on the board get no number. An item in two unions stays in the first.
pub fn union_indices(board: &Board) -> HashMap<String, u32> {
    let live = union_item_uuids(board);
    let original = |uuid: &str| -> Option<u32> {
        board
            .vars
            .user
            .get(&format!("{ALTIUM_UNION_PREFIX}{uuid}"))
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&n| n > 0)
    };
    let mut unions: Vec<(Option<u32>, Vec<String>)> = Vec::new();
    for (i, g) in board.groups.iter().enumerate() {
        if board.vars.user.contains_key(&format!("{ALTIUM_UNION_PREFIX}{}", g.uuid)) {
            unions.push((original(&g.uuid), board.members_deep(i)));
        }
    }
    for g in board.generated.iter().filter(|g| g.kind == "tuning_pattern") {
        unions.push((original(&g.uuid), g.members.clone()));
    }
    unions.retain_mut(|(_, m)| {
        m.retain(|u| live.contains(u.as_str()));
        !m.is_empty()
    });

    let mut taken: BTreeSet<u32> = BTreeSet::new();
    let numbers: Vec<Option<u32>> = unions.iter().map(|(n, _)| n.filter(|&n| taken.insert(n))).collect();
    let mut next = taken.last().map_or(1, |&n| n.saturating_add(1));
    let mut out: HashMap<String, u32> = HashMap::new();
    for ((_, members), n) in unions.into_iter().zip(numbers) {
        let n = n.unwrap_or_else(|| {
            let n = next;
            next = next.saturating_add(1);
            n
        });
        for m in members {
            out.entry(m).or_insert(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::group::Generated;
    use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

    fn track(uuid: &str) -> Track {
        Track {
            geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(1_000_000, 0) },
            width: 100_000,
            layer: LayerId::F_CU,
            net: NetId(0),
            locked: false,
            uuid: uuid.to_owned(),
        }
    }

    #[test]
    fn unions_become_groups_and_number_back() {
        let mut b = Board::new();
        for u in ["a", "b", "c", "d", "e"] {
            b.tracks.push(track(u));
        }
        let names = BTreeMap::from([(7, "Interactive Length Tunings".to_owned())]);
        let members = BTreeMap::from([
            (7, vec!["a".to_owned(), "b".to_owned(), "gone".to_owned()]),
            (9, vec!["c".to_owned()]),
            (11, vec!["missing".to_owned()]),
        ]);
        let mut n = 0;
        add_unions(&mut b, members, &names, &[], |_| None, || {
            n += 1;
            format!("g{n}")
        });
        assert_eq!(b.groups.len(), 2, "a union without items gets no group");
        assert_eq!(b.groups[0].name, "Interactive Length Tunings");
        assert_eq!(b.groups[0].members, ["a", "b"]);
        assert_eq!(b.groups[1].name, "Union 9");
        let idx = union_indices(&b);
        assert_eq!(idx.get("a"), Some(&7));
        assert_eq!(idx.get("b"), Some(&7));
        assert_eq!(idx.get("c"), Some(&9));
        assert_eq!(idx.get("d"), None);

        // A plain ticad group is no union; a tuning pattern is one, numbered above the rest.
        b.add_group(Group { name: "mine".into(), uuid: "g-user".into(), members: vec!["d".into()] }).unwrap();
        b.generated.push(Generated {
            uuid: "tp".into(),
            kind: "tuning_pattern".into(),
            members: vec!["e".into()],
            ..Default::default()
        });
        let idx = union_indices(&b);
        assert_eq!(idx.get("d"), None);
        assert_eq!(idx.get("e"), Some(&10));

        // A union whose items are all deleted is gone.
        let id = b.tracks.by_uuid("c").unwrap();
        b.tracks.remove(id);
        let idx = union_indices(&b);
        assert!(!idx.values().any(|&v| v == 9));
    }

    #[test]
    fn clashing_union_numbers_are_renumbered() {
        let mut b = Board::new();
        for u in ["a", "b"] {
            b.tracks.push(track(u));
        }
        for (g, m) in [("g1", "a"), ("g2", "b")] {
            b.add_group(Group { name: g.into(), uuid: g.into(), members: vec![m.into()] }).unwrap();
            b.vars.user.insert(format!("{ALTIUM_UNION_PREFIX}{g}"), "4".into());
        }
        let idx = union_indices(&b);
        assert_eq!(idx.get("a"), Some(&4));
        assert_eq!(idx.get("b"), Some(&5));
    }

    fn tuning_record(mode: &str) -> AltiumSmartUnion {
        let text = format!(
            "|UNIONINDEX=7|UNIONTYPE=4|LAYER=TOP|SX=100mil|SY=200mil|EX=100mil|EY=300mil|GAP=10mil\
             |STYLE=0|AMPLITUDE=20mil|MINAMPLITUDE=0mil|TOLERANCE=50mil|MITTERRADIUSRATIO=0.250000\
             |NETNAME=CLK|TARGETLENGTH=10000000|MODE={mode}|SINGLESIDE=TRUE|OUTPUTTRACESCOUNT=1\
             |LINE0.WIDTH=10mil\0"
        );
        let properties = super::super::records::parse_property_list(text.trim_end_matches('\0'));
        AltiumSmartUnion { raw: text.into_bytes(), properties }
    }

    #[test]
    fn length_tuning_records_decode() {
        let t = AltiumTuning::from_props(&tuning_record("0").properties).expect("decodes");
        assert_eq!(t.layer, "TOP");
        assert_eq!((t.start, t.end), ((2_540_000, 5_080_000), (2_540_000, 7_620_000)));
        assert_eq!((t.gap, t.track_width, t.amplitude), (254_000, 254_000, 508_000));
        assert_eq!((t.target_length, t.tolerance), (25_400_000, 1_270_000));
        assert_eq!((t.mitered, t.single_sided, t.net.as_str()), (Some(true), true, "CLK"));
        let p = t.params(LayerId::F_CU);
        let get = |h: &str| p.iter().find(|n| n.head() == Some(h)).and_then(|n| n.arg(0)).and_then(Sexpr::as_str);
        assert_eq!(get("layer"), Some("F.Cu"));
        assert_eq!(get("min_spacing"), Some("0.508"));
        assert_eq!(get("corner_radius_percent"), Some("50"));
        assert_eq!(get("target_length_min"), Some("24.13"));
        assert_eq!(get("single_sided"), Some("yes"));
        // A mode not seen in any file (such as a differential-pair tuning) is not decoded.
        assert_eq!(AltiumTuning::from_props(&tuning_record("1").properties), None);
    }

    #[test]
    fn a_non_finite_corner_ratio_leaves_the_tuning_undecoded() {
        for bad in ["NaN", "inf", "-inf"] {
            let text = String::from_utf8(tuning_record("0").raw).unwrap().replace("MITTERRADIUSRATIO=0.250000", &format!("MITTERRADIUSRATIO={bad}"));
            let properties = super::super::records::parse_property_list(text.trim_end_matches('\0'));
            assert_eq!(AltiumTuning::from_props(&properties), None, "{bad}");
        }
    }

    #[test]
    fn undecoded_tunings_stay_plain_unions_with_their_record() {
        for (mode, tuning) in [("0", true), ("1", false)] {
            let mut b = Board::new();
            b.tracks.push(track("a"));
            let rec = tuning_record(mode);
            let mut n = 0;
            add_unions(&mut b, BTreeMap::from([(7, vec!["a".to_owned()])]), &BTreeMap::new(), std::slice::from_ref(&rec), |_| Some(LayerId::F_CU), || {
                n += 1;
                format!("u{n}")
            });
            assert_eq!((b.generated.len(), b.groups.len()), if tuning { (1, 0) } else { (0, 1) });
            let raw = &b.vars.user[&format!("{ALTIUM_SMART_UNION_PREFIX}u1")];
            assert_eq!(base64::engine::general_purpose::STANDARD.decode(raw).unwrap(), rec.raw);
            assert_eq!(union_indices(&b).get("a"), Some(&7));
        }
    }
}
