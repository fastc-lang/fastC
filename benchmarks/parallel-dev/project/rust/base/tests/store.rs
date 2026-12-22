//! Public tests of the store module. Owned by the maintainers.
use minikv::api::Store;
use minikv::store::Table;

#[test]
fn set_get_replace_delete() {
    let mut db = Table::new();
    assert!(db.set(b"k", b"one"));
    assert!(db.set(b"k", b"two"));
    assert_eq!(db.count(), 1);
    assert_eq!(db.get(b"k").as_deref(), Some(&b"two"[..]));
    assert!(db.del(b"k"));
    assert!(!db.del(b"k"));
    assert_eq!(db.count(), 0);
}

#[test]
fn full_at_64() {
    let mut db = Table::new();
    for i in 0..64 {
        assert!(db.set(format!("key{i}").as_bytes(), b"v"));
    }
    assert!(!db.set(b"extra", b"v"));
    assert_eq!(db.count(), 64);
}

#[test]
fn fnv1a() {
    assert_eq!(Table::key_hash(b"a"), 3826002220);
    assert_eq!(Table::key_hash(b""), 2166136261);
    assert_eq!(Table::fnv_step(2166136261, b'a'), 3826002220);
}
