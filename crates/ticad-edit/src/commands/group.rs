//! Group family: `group.create`, `group.dissolve`, `group.add`, `group.remove` and `group.move`
//! make and change groups as commits (one undo step each); `group.enter` and `group.leave` change
//! the editor's group stack, which is not a commit. Targets resolve through `group_scope`.

use crate::group_scope::{find_group, parent_of, unit_of};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::mech_owner::skip_owned;
use ticad_core::new_uuid;
use ticad_core::ops::{find_item, ItemRef, Op};
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Board, PadShape, Track, TrackGeom};
use ticad_model::group::Group;
use ticad_model::item::{Item, ItemKind};
use ticad_model::read::translate_graphic;
use ticad_model::units::Point;
use ticad_route::locked::{protection, Protection};

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn board(e: &Engine) -> Result<&Board, String> {
    e.board().map_err(|x| x.0)
}

fn group_named<'a>(b: &'a Board, key: &str) -> Result<&'a Group, String> {
    find_group(b, key).ok_or_else(|| format!("no group '{key}' (give a group UUID or name)"))
}

fn group_by_uuid<'a>(b: &'a Board, uuid: &str) -> Option<&'a Group> {
    b.groups.iter().find(|g| g.uuid == uuid)
}

/// The kinds of top-level object a group may hold (ARCH_MODEL_007): components, tracks, vias,
/// zones, texts and other groups. Board-level graphics are the other kind a group may hold; the
/// graphics of a footprint are not, because they belong to the footprint.
const MEMBER_KINDS: [ItemKind; 6] = [ItemKind::Footprint, ItemKind::Track, ItemKind::Via, ItemKind::Zone, ItemKind::Text, ItemKind::Group];

/// Whether the object `uuid` may be a group member: `Err` names why it may not.
fn check_member(b: &Board, uuid: &str) -> Result<(), String> {
    if MEMBER_KINDS.iter().any(|k| find_item(b, &ItemRef::new(*k, uuid)).is_some()) || b.graphics.iter().any(|g| g.uuid == uuid) {
        return Ok(());
    }
    match ItemKind::ALL.iter().find(|k| find_item(b, &ItemRef::new(**k, uuid)).is_some()) {
        Some(k) => Err(format!("{uuid} is a {} and a group cannot hold it (groups hold components, tracks, vias, zones, board graphics, texts and groups)", k.name())),
        None => Err(format!("no object {uuid}")),
    }
}

/// The whitespace-separated UUIDs in `text`, each of an object a group may hold.
fn items_arg(b: &Board, text: &str) -> Result<Vec<String>, String> {
    let v: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    if v.is_empty() {
        return Err("give at least one object UUID".into());
    }
    for u in &v {
        check_member(b, u)?;
    }
    Ok(v)
}

fn create(e: &mut Engine, name: &str, items: &str) -> Result<String, String> {
    let b = board(e)?;
    if name.is_empty() {
        return Err("a group needs a name".into());
    }
    if b.groups.iter().any(|g| g.name == name) {
        return Err(format!("a group named {name} exists already"));
    }
    let members = items_arg(b, items)?;
    let uuid = new_uuid();
    e.apply(vec![Op::Add(Item::Group(Group { name: name.to_owned(), uuid: uuid.clone(), members }))]).map_err(|x| x.0)?;
    Ok(format!("created group {name} {uuid}"))
}

/// Dissolving keeps the members: they take the dissolved group's place in its parent group, if
/// it has one, and are otherwise free. The steps are emptied group, parent with the members
/// spliced in, then the removal of the empty group, so every step passes the group rules.
fn dissolve(e: &mut Engine, key: &str) -> Result<String, String> {
    let b = board(e)?;
    let g = group_named(b, key)?.clone();
    let mut ops = vec![Op::Replace(Item::Group(Group { members: Vec::new(), ..g.clone() }))];
    if let Some(p) = parent_of(b, &g.uuid) {
        let mut p = p.clone();
        let at = p.members.iter().position(|m| *m == g.uuid).expect("the parent lists the group");
        p.members.splice(at..=at, g.members.iter().cloned());
        ops.push(Op::Replace(Item::Group(p)));
    }
    ops.push(Op::Remove(ItemRef::new(ItemKind::Group, g.uuid.clone())));
    e.apply(ops).map_err(|x| x.0)?;
    e.group_scope.retain(|s| *s != g.uuid);
    Ok(format!("dissolved group {} into {} objects", g.name, g.members.len()))
}

fn add(e: &mut Engine, key: &str, items: &str) -> Result<String, String> {
    let b = board(e)?;
    let g = group_named(b, key)?.clone();
    let new = items_arg(b, items)?;
    let n = new.len();
    let mut ng = g.clone();
    ng.members.extend(new);
    e.apply(vec![Op::Replace(Item::Group(ng))]).map_err(|x| x.0)?;
    Ok(format!("added {n} objects to group {}", g.name))
}

fn remove(e: &mut Engine, key: &str, items: &str) -> Result<String, String> {
    let b = board(e)?;
    let g = group_named(b, key)?.clone();
    let gone = items_arg(b, items)?;
    let mut ng = g.clone();
    for u in &gone {
        let i = ng.members.iter().position(|m| m == u).ok_or_else(|| format!("{u} is not in group {}", g.name))?;
        ng.members.remove(i);
    }
    e.apply(vec![Op::Replace(Item::Group(ng))]).map_err(|x| x.0)?;
    Ok(format!("removed {} objects from group {}", gone.len(), g.name))
}

fn shift_track(t: &mut Track, d: Point) {
    match &mut t.geom {
        TrackGeom::Segment { a, b } => {
            *a = *a + d;
            *b = *b + d;
        }
        TrackGeom::Arc { start, mid, end } => {
            *start = *start + d;
            *mid = *mid + d;
            *end = *end + d;
        }
    }
}

/// The operation that moves one plain item by `d`. Kinds that cannot move yet are refused, so a
/// group move either applies to every member or to none.
///
/// Zones, texts, dimensions and the other drawing kinds cannot be moved here yet (no operation
/// moves them), so a group holding one cannot be moved as a whole (open gap, see stage1.md T1.106).
fn move_op(b: &Board, item: Item, d: Point) -> Result<Op, String> {
    Ok(match item {
        Item::Footprint(mut f) => {
            // Moved by UUID with a whole-footprint replace, not by reference: several footprints
            // may share a reference (unannotated parts, REF** mounting holes), and the reference
            // lookup would reach only the first.
            if protection(b, &f.uuid) == Some(Protection::Locked) {
                return Err(format!("footprint {} is locked", f.uuid));
            }
            f.pos = f.pos + d;
            for p in &mut f.pads {
                p.pos = p.pos + d;
                if let PadShape::Custom { prims, .. } = &mut p.shape {
                    prims.iter_mut().for_each(|g| translate_graphic(g, d));
                }
            }
            f.graphics.iter_mut().for_each(|g| translate_graphic(g, d));
            Op::Replace(Item::Footprint(f))
        }
        Item::Track(mut t) => {
            if protection(b, &t.uuid) == Some(Protection::Locked) {
                return Err(format!("track {} is locked", t.uuid));
            }
            shift_track(&mut t, d);
            Op::Replace(Item::Track(t))
        }
        Item::Via(mut v) => {
            if protection(b, &v.uuid) == Some(Protection::Locked) {
                return Err(format!("via {} is locked", v.uuid));
            }
            v.pos = v.pos + d;
            Op::Replace(Item::Via(v))
        }
        Item::Graphic(mut g) => {
            translate_graphic(&mut g, d);
            Op::Replace(Item::Graphic(g))
        }
        other => return Err(format!("group.move cannot move a {} yet", other.kind().name())),
    })
}

/// The objects that `uuid` stands for: a group's members, at any depth, or the one item.
fn collect_leaves(b: &Board, uuid: &str, out: &mut Vec<String>) {
    match group_by_uuid(b, uuid) {
        Some(g) => g.members.iter().for_each(|m| collect_leaves(b, m, out)),
        None => out.push(uuid.to_owned()),
    }
}

/// The operation that moves the one item `uuid` by `d`.
fn move_leaf(b: &Board, uuid: &str, d: Point) -> Result<Op, String> {
    for kind in ItemKind::ALL {
        if let Some(item) = find_item(b, &ItemRef::new(kind, uuid)) {
            return move_op(b, item, d);
        }
    }
    Err(format!("no object {uuid}"))
}

/// Moves a group, or the object a target resolves to, as one commit. A group named or given by
/// UUID moves all of its members; any other target resolves through the editor's group stack.
/// Mechanically owned members stay where they are (REQ_LIB_152).
fn move_group(e: &mut Engine, target: &str, dx: i64, dy: i64) -> Result<String, String> {
    let b = board(e)?;
    let unit = match find_group(b, target) {
        Some(g) => g.uuid.clone(),
        None => unit_of(b, &e.group_scope, target),
    };
    let mut members = Vec::new();
    collect_leaves(b, &unit, &mut members);
    let owned = skip_owned(b, &mut members, |u| u);
    let ops = members.iter().map(|u| move_leaf(b, u, Point::new(dx, dy))).collect::<Result<Vec<_>, _>>()?;
    if ops.is_empty() {
        return Err(format!("{unit} has no members to move"));
    }
    let n = ops.len();
    e.apply(ops).map_err(|x| x.0)?;
    Ok(format!("moved {n} objects{}", super::transform::owned_note(&owned)))
}

fn enter(e: &mut Engine, key: &str) -> Result<String, String> {
    let g = group_named(board(e)?, key)?;
    let (uuid, name) = (g.uuid.clone(), g.name.clone());
    e.group_scope.push(uuid);
    Ok(format!("entered group {name}"))
}

fn leave(e: &mut Engine) -> Result<String, String> {
    let uuid = e.group_scope.pop().ok_or("not inside a group")?;
    let name = group_by_uuid(board(e)?, &uuid).map_or(uuid, |g| g.name.clone());
    Ok(format!("left group {name}"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("group.create", "Group Objects");
    s.description = "Group the objects named by UUID in `items` (separated by spaces) under `name`, so that they select and move together.".into();
    s.keywords = vec!["group".into(), "create".into(), "union".into()];
    s.menu = Some("Edit/Group/Create".into());
    s.example = Some("group.create pair 3f1c2e0a-0b7e-4c1a-9d55-6e0a2a1b7c10 5a2d7e11-0c3f-4b8e-8a64-1f0e9d2c3b7a".into());
    s.params = vec![ParamSpec::required("name", ParamType::Text), ParamSpec::required("items", ParamType::Text).rest()];
    r.register(s, Box::new(|e, p| done(create(e, p.str("name").unwrap_or(""), p.str("items").unwrap_or("")))))?;

    let mut s = CommandSpec::new("group.dissolve", "Dissolve a Group");
    s.description = "Dissolve a group by name or UUID; its members stay on the board and take its place in the group that holds it, if any.".into();
    s.keywords = vec!["ungroup".into(), "dissolve".into(), "group".into()];
    s.menu = Some("Edit/Group/Dissolve".into());
    s.example = Some("group.dissolve pair".into());
    s.params = vec![ParamSpec::required("group", ParamType::Text)];
    r.register(s, Box::new(|e, p| done(dissolve(e, p.str("group").unwrap_or("")))))?;

    let mut s = CommandSpec::new("group.add", "Add Objects to a Group");
    s.description = "Add the objects named by UUID in `items` to a group.".into();
    s.keywords = vec!["group".into(), "add".into(), "member".into()];
    s.menu = Some("Edit/Group/Add to group".into());
    s.example = Some("group.add pair 5a2d7e11-0c3f-4b8e-8a64-1f0e9d2c3b7a".into());
    s.params = vec![ParamSpec::required("group", ParamType::Text), ParamSpec::required("items", ParamType::Text).rest()];
    r.register(s, Box::new(|e, p| done(add(e, p.str("group").unwrap_or(""), p.str("items").unwrap_or("")))))?;

    let mut s = CommandSpec::new("group.remove", "Remove Objects from a Group");
    s.description = "Take the objects named by UUID in `items` out of a group; they stay on the board.".into();
    s.keywords = vec!["group".into(), "remove".into(), "member".into()];
    s.menu = Some("Edit/Group/Remove from group".into());
    s.example = Some("group.remove pair 5a2d7e11-0c3f-4b8e-8a64-1f0e9d2c3b7a".into());
    s.params = vec![ParamSpec::required("group", ParamType::Text), ParamSpec::required("items", ParamType::Text).rest()];
    r.register(s, Box::new(|e, p| done(remove(e, p.str("group").unwrap_or(""), p.str("items").unwrap_or("")))))?;

    let mut s = CommandSpec::new("group.move", "Move a Group");
    s.description = "Move a group, or the group a member resolves to, by dx and dy (lengths, bare numbers in mm) as one undo step; inside an entered group a member moves alone.".into();
    s.keywords = vec!["group".into(), "move".into(), "translate".into()];
    s.menu = Some("Edit/Group/Move".into());
    s.example = Some("group.move pair 1 2".into());
    s.params = vec![
        ParamSpec::required("target", ParamType::Text),
        ParamSpec::required("dx", ParamType::Length).unit("mm"),
        ParamSpec::required("dy", ParamType::Length).unit("mm"),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let (dx, dy) = (p.length("dx").unwrap_or(0), p.length("dy").unwrap_or(0));
            done(move_group(e, p.str("target").unwrap_or(""), dx, dy))
        }),
    )?;

    let mut s = CommandSpec::new("group.enter", "Enter a Group to Edit Its Members");
    s.description = "Enter a group so that its members, not the group, are the command targets (editor state, not a commit; nests).".into();
    s.keywords = vec!["group".into(), "enter".into(), "edit".into()];
    s.menu = Some("Edit/Group/Enter".into());
    s.example = Some("group.enter pair".into());
    s.params = vec![ParamSpec::required("group", ParamType::Text)];
    r.register(s, Box::new(|e, p| done(enter(e, p.str("group").unwrap_or("")))))?;

    let mut s = CommandSpec::new("group.leave", "Leave the Entered Group");
    s.description = "Leave the innermost entered group (editor state, not a commit).".into();
    s.keywords = vec!["group".into(), "leave".into(), "exit".into()];
    s.menu = Some("Edit/Group/Leave".into());
    s.example = Some("group.leave".into());
    r.register(s, Box::new(|e, _| done(leave(e))))?;

    Ok(())
}
