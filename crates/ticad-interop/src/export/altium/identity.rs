//! Write back the Altium identities and 3D bodies the importer kept (see
//! [`crate::import::altium::identity`]), so that Altium's "Update PCB Document" matches the
//! exported board to its schematic and the components keep their bodies.

use std::collections::BTreeMap;

use ticad_model::footprint::Footprint;
use ticad_model::{Board, LayerId, Nm};

use super::records::{deterministic_altium_unique_id, RecordBuilder};
use crate::export::ExportReport;
use crate::import::altium::identity::{
    decode_props, move_body_record, Pose, ALTIUM_BODY_FIELD_PREFIX, ALTIUM_CLASS_PREFIX,
    ALTIUM_COMPONENT_FIELD, ALTIUM_DIFFPAIR_PREFIX, ALTIUM_NET_PREFIX, ALTIUM_POSE_FIELD,
};

/// The kept Component record keys of `fp` ([`ALTIUM_COMPONENT_FIELD`]).
pub fn component_extras(fp: &Footprint) -> Vec<(String, String)> {
    fp.field(ALTIUM_COMPONENT_FIELD)
        .map(|f| decode_props(&f.text))
        .unwrap_or_default()
}

/// The kept keys of the net `name`, if it came from Altium.
pub fn net_extras(board: &Board, name: &str) -> Option<Vec<(String, String)>> {
    board
        .vars
        .user
        .get(&format!("{ALTIUM_NET_PREFIX}{name}"))
        .map(|t| decode_props(t))
}

/// The kept keys of the class `name` of `kind` (0 nets, 1 components), if it came from Altium.
pub fn class_extras(board: &Board, kind: u8, name: &str) -> Option<Vec<(String, String)>> {
    board
        .vars
        .user
        .get(&format!("{ALTIUM_CLASS_PREFIX}{kind}.{name}"))
        .map(|t| decode_props(t))
}

fn field_text<'a>(fp: &'a Footprint, name: &str) -> Option<&'a str> {
    fp.field(name).map(|f| f.text.trim()).filter(|t| !t.is_empty())
}

/// The identity Altium matches a component by: its UNIQUEID when it has one, else its schematic
/// link with the sheet path (multi-channel designs share a SOURCEUNIQUEID across channels, which
/// differ in SOURCEHIERARCHICALPATH).
fn identity_key(fp: &Footprint) -> Option<String> {
    if let Some(u) = field_text(fp, "altium:UNIQUEID") {
        return Some(format!("uid:{u}"));
    }
    let src = field_text(fp, "altium:SOURCEUNIQUEID")?;
    let path = field_text(fp, "altium:SOURCEHIERARCHICALPATH").unwrap_or("");
    Some(format!("src:{src}\u{1}{path}"))
}

/// Footprints whose Altium identity the writer must not write: all but one of the footprints
/// that share an identity ([`identity_key`]; a duplicated footprint carries its original's
/// fields, and two components with one identity would confuse Altium's matching). The one that
/// keeps it is the footprint whose reference is still its Altium designator, else the first.
/// Reports them, and every component Altium will find no schematic part for.
pub fn check_identities(board: &Board, report: &mut ExportReport) -> Vec<bool> {
    let mut drop = vec![false; board.footprints.len()];
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let any_linked = board
        .footprints
        .iter()
        .any(|fp| field_text(fp, "altium:SOURCEUNIQUEID").is_some());
    for (i, fp) in board.footprints.iter().enumerate() {
        if fp.lib_id == "altium:free_pads" {
            continue;
        }
        if let Some(k) = identity_key(fp) {
            groups.entry(k).or_default().push(i);
        } else if any_linked {
            report.approx_object(
                format!("component:{}", fp.reference),
                "has no Altium schematic link (added in ticad or replaced from a library); \
                 Altium's Update PCB will propose removing it unless the schematic gets a \
                 part for it",
            );
        }
    }
    for members in groups.values().filter(|m| m.len() > 1) {
        let fps = &board.footprints;
        let owner = members
            .iter()
            .copied()
            .find(|&i| field_text(&fps[i], "altium:SOURCEDESIGNATOR") == Some(fps[i].reference.as_str()))
            .unwrap_or(members[0]);
        for &i in members.iter().filter(|&&i| i != owner) {
            drop[i] = true;
            report.approx_object(
                format!("component:{}", fps[i].reference),
                format!(
                    "has the same Altium identity as {} (a copy); written as a new \
                     component without a schematic link, so Altium's Update PCB will \
                     propose removing it unless the schematic gets a part for it",
                    fps[owner].reference
                ),
            );
        }
    }
    drop
}

/// Write the explicit differential pairs as DifferentialPair records.
pub fn write_diff_pairs(board: &Board, out: &mut Vec<u8>, report: &mut ExportReport) {
    for (idx, dp) in board.diff_pairs.iter().enumerate() {
        let extras: Vec<(String, String)> = board
            .vars
            .user
            .get(&format!("{ALTIUM_DIFFPAIR_PREFIX}{}", dp.name))
            .map(|t| decode_props(t))
            .unwrap_or_default();
        let mut rec = RecordBuilder::new("DifferentialPair");
        rec.int("INDEXFORSAVE", idx);
        let own = ["SELECTION", "LAYER", "LOCKED", "POLYGONOUTLINE", "USERROUTED", "UNIONINDEX"];
        let has = |k: &str| extras.iter().any(|(e, _)| e.eq_ignore_ascii_case(k));
        if !has("SELECTION") {
            rec.bool("SELECTION", false);
            rec.kv("LAYER", "TOP");
            rec.bool("LOCKED", false);
            rec.bool("POLYGONOUTLINE", false);
            rec.bool("USERROUTED", true);
            rec.int("UNIONINDEX", 0);
        } else {
            for (k, v) in extras.iter().filter(|(k, _)| own.iter().any(|o| k.eq_ignore_ascii_case(o))) {
                rec.kv(k, v);
            }
        }
        rec.kv("POSITIVENETNAME", &dp.positive);
        rec.kv("NEGATIVENETNAME", &dp.negative);
        rec.kv("NAME", &dp.name);
        let mut wrote_uid = false;
        for (k, v) in extras.iter().filter(|(k, _)| !own.iter().any(|o| k.eq_ignore_ascii_case(o))) {
            wrote_uid |= k.eq_ignore_ascii_case("UNIQUEID");
            rec.kv(k, v);
        }
        if !has("GATHERCONTROL") {
            rec.bool("GATHERCONTROL", false);
        }
        if !wrote_uid {
            rec.kv("UNIQUEID", &deterministic_altium_unique_id(&format!("diffpair:{}", dp.name)));
        }
        rec.finish(out);
        report.exported_objects += 1;
    }
}

/// The kept body records of a footprint, in index order.
fn body_fields(fp: &Footprint) -> Vec<&str> {
    let mut bodies: BTreeMap<usize, &str> = BTreeMap::new();
    for f in &fp.fields {
        if let Some(n) = f.name.strip_prefix(ALTIUM_BODY_FIELD_PREFIX)
            && let Ok(n) = n.parse::<usize>()
        {
            bodies.insert(n, f.text.as_str());
        }
    }
    bodies.into_values().collect()
}

/// Write the kept ComponentBody records, moved with their footprints.
pub fn write_bodies(
    board: &Board,
    fp_to_comp_idx: &[Option<usize>],
    offset: (Nm, Nm),
    out: &mut Vec<u8>,
    report: &mut ExportReport,
) {
    let mut idx = 0usize;
    let mut embedded: Vec<String> = Vec::new();
    for (fp, comp) in board.footprints.iter().zip(fp_to_comp_idx) {
        let Some(comp) = *comp else { continue };
        let bodies = body_fields(fp);
        if bodies.is_empty() {
            continue;
        }
        let now = Pose { pos: fp.pos, angle: fp.angle, back: fp.layer == LayerId::B_CU };
        let Some(then) = fp.field(ALTIUM_POSE_FIELD).and_then(|f| Pose::decode(&f.text)) else {
            report.drop_object(
                format!("body:{}", fp.reference),
                "3D bodies without their footprint's imported pose cannot be placed; not written",
            );
            continue;
        };
        let verbatim = then.same(&now) && offset == (0, 0);
        for text in bodies {
            if decode_props(text)
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("MODEL.EMBED") && v.eq_ignore_ascii_case("TRUE"))
            {
                embedded.push(fp.reference.clone());
            }
            let body = if verbatim {
                text.to_owned()
            } else {
                let (moved, how) = move_body_record(text, &then, &now, offset);
                if how.flipped && how.has_model {
                    report.approx_object(
                        format!("body:{}", fp.reference),
                        "3D model of a footprint flipped in ticad: its outline is mirrored, \
                         but the model's orientation may need fixing in Altium",
                    );
                }
                moved
            };
            let mut rec = RecordBuilder::new("ComponentBody");
            rec.int("COMPONENT", comp);
            rec.int("INDEXFORSAVE", idx);
            for (k, v) in decode_props(&body) {
                rec.kv(&k, &v);
            }
            rec.finish(out);
            idx += 1;
            report.exported_objects += 1;
        }
    }
    if !embedded.is_empty() {
        embedded.dedup();
        report.approx_object(
            format!("body:{}", embedded.join(",")),
            "3D bodies with an embedded STEP model: an ASCII PcbDoc cannot carry model data, so \
             Altium shows these bodies without their model until it is placed again (e.g. by \
             Tools » Update From PCB Libraries)",
        );
    }
}
