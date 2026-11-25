//! Which object a command acts on when groups are involved. Outside any entered group a member
//! resolves to its outermost group; inside an entered group (the innermost one of the editor's
//! stack) a member of that group resolves to itself, and a deeper member to the child group of
//! the entered group that holds it. Entering and leaving are editor state, never commits.

use ticad_model::board::Board;
use ticad_model::group::Group;

/// The group that lists `uuid` as a member, if any.
pub fn parent_of<'a>(b: &'a Board, uuid: &str) -> Option<&'a Group> {
    b.groups.iter().find(|g| g.members.iter().any(|m| m == uuid))
}

/// The group called `key` by UUID first, then by name.
pub fn find_group<'a>(b: &'a Board, key: &str) -> Option<&'a Group> {
    b.groups.iter().find(|g| g.uuid == key).or_else(|| b.groups.iter().find(|g| g.name == key))
}

/// The UUID a command acts on when it targets the item `uuid`, given the editor's group stack.
pub fn unit_of(b: &Board, scope: &[String], uuid: &str) -> String {
    if let Some(inner) = scope.last() {
        let mut cur = uuid.to_owned();
        while let Some(p) = parent_of(b, &cur) {
            if p.uuid == *inner {
                return cur;
            }
            cur = p.uuid.clone();
        }
    }
    let mut cur = uuid.to_owned();
    while let Some(p) = parent_of(b, &cur) {
        cur = p.uuid.clone();
    }
    cur
}
