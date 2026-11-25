//! The uuid index of a store when several live items share a uuid (T1.100 review fixes).

use ticad_model::store::{HasUuid, Store};

#[derive(Clone, Debug, PartialEq)]
struct Item {
    uuid: String,
    n: u32,
}

impl HasUuid for Item {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}

fn item(uuid: &str, n: u32) -> Item {
    Item { uuid: uuid.into(), n }
}

#[test]
fn removing_the_indexed_copy_points_the_uuid_at_the_next_copy() {
    let mut s: Store<Item> = Store::new();
    let a = s.push(item("u", 1));
    let b = s.push(item("u", 2));
    let c = s.push(item("u", 3));
    assert_eq!(s.by_uuid("u"), Some(a), "the first copy is indexed");

    s.remove(a);
    assert_eq!(s.by_uuid("u"), Some(b), "the next copy is findable");
    s.replace(b, item("v", 2));
    assert_eq!(s.by_uuid("u"), Some(c), "replacing the indexed copy's uuid moves the entry on");
    assert_eq!(s.by_uuid("v"), Some(b));

    s.remove(c);
    assert_eq!(s.by_uuid("u"), None, "no copy is left");
}

#[test]
fn restoring_an_earlier_copy_takes_the_uuid_back() {
    let mut s: Store<Item> = Store::new();
    let a = s.push(item("u", 1));
    let b = s.push(item("u", 2));
    let removed = s.remove(a).unwrap();
    assert_eq!(s.by_uuid("u"), Some(b));
    s.restore(a, removed).unwrap();
    assert_eq!(s.by_uuid("u"), Some(a), "the lowest slot is the indexed copy again");
    assert_eq!(s.iter().map(|i| i.n).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn cloned_versions_keep_their_own_index() {
    let mut s: Store<Item> = Store::new();
    let a = s.push(item("u", 1));
    let b = s.push(item("u", 2));
    let before = s.clone();
    s.remove(a);
    assert_eq!(s.by_uuid("u"), Some(b));
    assert_eq!(before.by_uuid("u"), Some(a));
}
