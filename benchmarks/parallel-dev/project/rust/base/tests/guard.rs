//! Public tests of the guard module. Owned by the maintainers.
use minikv::api::Guard;
use minikv::guard::Session;

#[test]
fn bucket() {
    let mut g = Session::new();
    for _ in 0..10 {
        assert!(g.take());
    }
    assert!(!g.take());
    g.tick(199);
    assert!(!g.take());
    g.tick(1);
    assert!(g.take());
}

#[test]
fn auth_and_lockout() {
    let mut g = Session::new();
    assert!(g.auth(b"opensesame", b"opensesame"));
    assert!(g.authed());
    assert!(!g.auth(b"nope", b"opensesame"));
    assert!(!g.auth(b"nope", b"opensesame"));
    assert!(!g.locked());
    assert!(!g.auth(b"nope", b"opensesame"));
    assert!(g.locked());
}

#[test]
fn ct_eq_and_refill() {
    assert!(Session::ct_eq(b"abc", b"abc"));
    assert!(!Session::ct_eq(b"abc", b"abd"));
    assert!(!Session::ct_eq(b"abc", b"ab"));
    assert_eq!(Session::refill_tokens(0, 199, 1), 1);
    assert_eq!(Session::refill_carry(0, 150, 100), 50);
}
