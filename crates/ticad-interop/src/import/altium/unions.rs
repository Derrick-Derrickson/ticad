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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ticad_model::group::Group;
use ticad_model::Board;

/// Board variable prefix marking a group (or tuning pattern) as an Altium union; the key
/// ends with the group's UUID, the value is the union's number in the source file.
pub const ALTIUM_UNION_PREFIX: &str = "altium:union.";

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

/// Add a group for each union (`members`: the UUIDs of the items made from each union's
/// primitives), marked with [`ALTIUM_UNION_PREFIX`]. Items that are not board-level items or
/// already in a group are left out; a union with no items left gets no group.
pub fn add_union_groups(
    board: &mut Board,
    members: BTreeMap<u32, Vec<String>>,
    names: &BTreeMap<u32, String>,
    mut next_uuid: impl FnMut() -> String,
) {
    let live: HashSet<String> = union_item_uuids(board).into_iter().map(str::to_owned).collect();
    let mut grouped: HashSet<String> = board.groups.iter().flat_map(|g| g.members.iter().cloned()).collect();
    for (index, uuids) in members {
        let members: Vec<String> =
            uuids.into_iter().filter(|u| live.contains(u) && grouped.insert(u.clone())).collect();
        if index == 0 || members.is_empty() {
            continue;
        }
        let uuid = next_uuid();
        let group = Group { name: union_name(index, names), uuid: uuid.clone(), members };
        if board.add_group(group).is_ok() {
            board.vars.user.insert(format!("{ALTIUM_UNION_PREFIX}{uuid}"), index.to_string());
        }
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
        add_union_groups(&mut b, members, &names, || {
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
}
