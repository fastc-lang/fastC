//! B3 inline `test { }` block tests.

use fastc::compile;

#[test]
fn test_block_compiles_and_test_fns_are_stripped() {
    // The test{} block parses, each contained fn gets is_test=true,
    // and the driver strips them from the non-test build so they
    // don't appear in the emitted C.
    let src = r#"
        test {
            fn check_arithmetic() -> i32 {
                return ((2 + 2) - 4);
            }
            fn check_other() -> i32 {
                return 0;
            }
        }
        fn main() -> i32 {
            return 0;
        }
    "#;
    let r = compile(src, "tests.fc");
    assert!(r.is_ok(), "test{{}} block should compile: {:?}", r);
    let c = r.unwrap();
    // Test fns are stripped from the non-test build — the emitted
    // C must not mention their names.
    assert!(
        !c.contains("check_arithmetic"),
        "test fn 'check_arithmetic' leaked into normal build:\n{}",
        c
    );
    assert!(
        !c.contains("check_other"),
        "test fn 'check_other' leaked into normal build:\n{}",
        c
    );
}

#[test]
fn user_fn_named_test_still_works() {
    // `fn test()` is a perfectly valid user function — the contextual
    // keyword only hijacks `test {` (test followed by an open brace).
    let src = r#"
        fn test() -> i32 {
            return 7;
        }
        fn main() -> i32 {
            return test();
        }
    "#;
    let r = compile(src, "user_test.fc");
    assert!(
        r.is_ok(),
        "user fn named 'test' should still parse: {:?}",
        r
    );
}

#[test]
fn non_fn_inside_test_block_is_rejected() {
    let src = r#"
        test {
            struct Bad { x: i32 }
        }
        fn main() -> i32 { return 0; }
    "#;
    let r = compile(src, "bad.fc");
    assert!(
        r.is_err(),
        "non-fn inside test{{}} block should be rejected"
    );
}

#[test]
fn named_test_block_parses_and_is_stripped() {
    // Since 1.5 (#190): `test "name" { statements }`.
    let src = "test \"adds \\\"two\\\" numbers\" {\n    let x: i32 = 2 + 2;\n    @assert(x == 4);\n}\n\nfn main() -> i32 {\n    return 0;\n}\n";
    let file = fastc::parse(src, "t.fc").unwrap();
    let fastc::Item::Fn(f) = &file.items[0] else {
        panic!("expected a function");
    };
    assert!(f.is_test && f.is_test_entry() && f.is_test_block());
    assert_eq!(f.test_name.as_deref(), Some("adds \"two\" numbers"));
    assert!(f.params.is_empty());
    let c = compile(src, "t.fc").unwrap();
    assert!(!c.contains("__fc_test_"), "{c}");
}

#[test]
fn named_test_block_formats_unchanged() {
    let src = "test \"adds \\\"two\\\" numbers\" {\n    let x: i32 = 2 + 2;\n    @assert(x == 4);\n}\n\ntest {\n    fn grouped() -> void {\n        @assert(1 == 1);\n    }\n}\n\n@test\nfn plain() -> void {\n    @assert(1 == 1);\n}\n\nfn main() -> i32 {\n    return 0;\n}\n";
    assert_eq!(fastc::format(src, "t.fc").unwrap(), src);
}

#[test]
fn named_test_block_body_is_type_checked() {
    let src =
        "test \"broken\" {\n    return undefined_thing;\n}\nfn main() -> i32 {\n    return 0;\n}\n";
    assert!(fastc::check(src, "t.fc").is_err());
}

#[test]
fn exhaustive_test_formats_and_is_stripped_from_builds() {
    let src = r#"test "pairs"(x in -2..2,y in 0..3){ @assert(x < y); }
fn main() -> i32 { return 0; }
"#;
    let formatted = fastc::fmt::format(src, "domains.fc").unwrap();
    assert!(
        formatted.contains(r#"test "pairs"(x in -2..2, y in 0..3)"#),
        "{formatted}"
    );
    assert_eq!(
        fastc::fmt::format(&formatted, "domains.fc").unwrap(),
        formatted
    );
    let c = compile(&formatted, "domains.fc").unwrap();
    assert!(!c.contains("__fc_test_"));
}
