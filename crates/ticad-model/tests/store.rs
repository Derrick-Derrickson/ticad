use ticad_model::store::{HasUuid, Store, CHUNK};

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
