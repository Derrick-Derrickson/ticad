use ticad_model::store::{HasUuid, ItemId, Store, CHUNK, INDEX_SHARDS};

#[derive(Clone, Debug, PartialEq)]
struct It {
    uuid: String,
    v: i64,
}
impl HasUuid for It {
    fn uuid(&self) -> &str {
        &self.uuid
    }
}
fn it(n: i64) -> It {
    It { uuid: format!("u{n}"), v: n }
}
fn filled(n: i64) -> Store<It> {
    let mut s = Store::new();
    for i in 0..n {
        s.push(it(i));
    }
    s
}

#[test]
fn store_clone_shares_untouched_chunks() {
    let a = filled(100_000);
    let mut b = a.clone();
    assert_eq!(a.shared_chunks(&b), a.chunk_count());
    let id = b.by_uuid("u54321").unwrap();
    b.get_mut(id).unwrap().v = -1;
    assert_eq!(a.chunk_count(), 100_000_usize.div_ceil(CHUNK));
    assert_eq!(a.shared_chunks(&b), a.chunk_count() - 1);
    assert_eq!(a.len(), b.len());
}

#[test]
fn store_iteration_order_is_stable() {
    let a = filled(1000);
    let mut b = a.clone();
    let c = b.clone();
    b.get_mut(a.by_uuid("u10").unwrap()).unwrap().v = 5;
    let va: Vec<i64> = a.iter().map(|t| t.v).collect();
    assert_eq!(va, (0..1000).collect::<Vec<_>>());
    let vc: Vec<i64> = (&c).into_iter().map(|t| t.v).collect();
    assert_eq!(va, vc);
    let vb: Vec<String> = b.iter().map(|t| t.uuid.clone()).collect();
    assert_eq!(vb, a.iter().map(|t| t.uuid.clone()).collect::<Vec<_>>());
    assert_eq!(a[7].v, 7);
}

#[test]
fn store_uuid_index_follows_remove_and_push() {
    let mut s = filled(600);
    let id = s.by_uuid("u300").unwrap();
    assert_eq!(s.get(id).unwrap().v, 300);
    assert_eq!(s.remove(id).unwrap().v, 300);
    assert!(s.by_uuid("u300").is_none());
    assert!(s.get(id).is_none());
    assert_eq!(s.len(), 599);
    let n = s.push(it(9000));
    assert_eq!(s.by_uuid("u9000"), Some(n));
    assert_eq!(s.by_uuid("u301").map(|i| s.get(i).unwrap().v), Some(301));
    s.retain(|t| t.v % 2 == 0);
    assert!(s.by_uuid("u301").is_none());
    assert!(s.by_uuid("u302").is_some());
    assert_eq!(s.len(), s.iter().count());
}

#[test]
fn store_old_version_unchanged_after_edit() {
    let a = filled(1000);
    let mut b = a.clone();
    let id = b.by_uuid("u5").unwrap();
    b.get_mut(id).unwrap().v = 99;
    b.remove(b.by_uuid("u6").unwrap());
    b.push(it(5000));
    b.iter_mut().for_each(|t| t.v += 1);
    assert_eq!(a.len(), 1000);
    assert_eq!(a[5].v, 5);
    assert!(a.by_uuid("u6").is_some());
    assert!(a.by_uuid("u5000").is_none());
    assert_eq!(a.iter().map(|t| t.v).sum::<i64>(), (0..1000).sum::<i64>());
}

#[test]
fn store_push_remove_on_clone_share_index_shards() {
    let a = filled(50_000);
    let mut b = a.clone();
    assert_eq!(a.shared_index_shards(&b), INDEX_SHARDS);
    b.push(it(60_000));
    assert_eq!(a.shared_index_shards(&b), INDEX_SHARDS - 1);
    let mut c = a.clone();
    let id = c.by_uuid("u123").unwrap();
    c.remove(id);
    assert_eq!(a.shared_index_shards(&c), INDEX_SHARDS - 1);
    assert!(a.by_uuid("u123").is_some());
}

#[test]
fn store_index_is_positional_after_removal() {
    let mut s = filled(1000);
    s.remove(ItemId(0));
    s.remove(ItemId(500));
    assert_eq!(s.len(), 998);
    for i in 0..s.len() {
        assert_eq!(s[i].v, s.iter().nth(i).unwrap().v);
    }
    assert_eq!(s[0].v, 1);
    assert_eq!(s[997].v, 999);
    assert_eq!(s[ItemId(1)].v, 1);
    s.retain(|t| t.v % 3 != 0);
    for i in 0..s.len() {
        assert_eq!(s[i].v, s.iter().nth(i).unwrap().v);
    }
    assert_eq!(s.iter().len(), s.len());
}

#[test]
#[should_panic]
fn store_index_past_len_panics() {
    let mut s = filled(10);
    s.remove(ItemId(0));
    let _ = s[9];
}

#[test]
fn store_empty_chunks_release_allocation() {
    let mut s = filled(10_000);
    s.retain(|_| false);
    assert_eq!(s.len(), 0);
    assert_eq!(s.allocated_chunks(), 0);
    assert_eq!(s.iter().count(), 0);
    let id = s.push(it(1));
    assert_eq!(s.get(id).unwrap().v, 1);
    assert_eq!(s.iter().count(), 1);
    assert_eq!(s[0].v, 1);
    assert_eq!(s.by_uuid("u1"), Some(id));
}

#[test]
fn store_duplicate_uuid_keeps_first() {
    let mut s = Store::new();
    let a = s.push(It { uuid: "x".into(), v: 1 });
    let b = s.push(It { uuid: "x".into(), v: 2 });
    assert_eq!(s.by_uuid("x"), Some(a));
    s.remove(b);
    assert_eq!(s.by_uuid("x"), Some(a));
    assert_eq!(s.len(), 1);
}

#[test]
fn store_retain_clones_only_losing_chunks() {
    let a = filled(10 * CHUNK as i64);
    let mut b = a.clone();
    b.retain(|_| true);
    assert_eq!(a.shared_chunks(&b), a.chunk_count());
    // Remove one item from chunk 2 and one from chunk 7.
    b.retain(|t| t.v != (2 * CHUNK + 3) as i64 && t.v != (7 * CHUNK) as i64);
    assert_eq!(a.shared_chunks(&b), a.chunk_count() - 2);
    assert_eq!(a.len(), 10 * CHUNK);
}

#[test]
fn store_for_each_mut_touches_only_chosen_chunks() {
    let a = filled(10 * CHUNK as i64);
    let mut b = a.clone();
    let ids = [ItemId(5), ItemId(6), ItemId(4 * CHUNK as u32 + 1)];
    b.for_each_mut(&ids, |_, t| t.v = -t.v);
    assert_eq!(a.shared_chunks(&b), a.chunk_count() - 2);
    assert_eq!(b[ItemId(5)].v, -5);
    assert_eq!(a[ItemId(5)].v, 5);
    assert_eq!(b[ItemId(7)].v, 7);
}

#[test]
fn store_restore_puts_item_back_in_order() {
    // Out-of-order restores, and restoring into a chunk that released its allocation.
    let n = CHUNK as i64 + 10;
    let mut s = filled(n);
    let before: Vec<It> = s.iter().cloned().collect();
    let a = s.by_uuid("u3").unwrap();
    let b = s.by_uuid("u5").unwrap();
    let ra = s.remove(a).unwrap();
    let rb = s.remove(b).unwrap();
    assert!(s.restore(a, ra).is_ok());
    assert!(s.restore(b, rb).is_ok());
    assert_eq!(s.iter().cloned().collect::<Vec<_>>(), before);
    assert_eq!(s.by_uuid("u5"), Some(b));
    // Occupied and never-allocated slots are refused.
    assert!(s.restore(a, it(99)).is_err());
    assert!(s.restore(ItemId(n as u32 + 5), it(99)).is_err());
    // Empty the last (partly filled) chunk completely, then restore into it.
    let ids: Vec<ItemId> = (CHUNK as i64..n).map(|k| s.by_uuid(&format!("u{k}")).unwrap()).collect();
    let items: Vec<It> = ids.iter().map(|&id| s.remove(id).unwrap()).collect();
    for (id, item) in ids.iter().zip(items).rev() {
        assert!(s.restore(*id, item).is_ok());
    }
    assert_eq!(s.iter().cloned().collect::<Vec<_>>(), before);
    assert_eq!(s, filled(n));
}
