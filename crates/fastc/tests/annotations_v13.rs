//! Stage 1.3 function-level annotation tests.
//!
//! Covers `@mem(arena=...)`, `@panics(never|always|on=...)`,
//! `@purity(pure|effect|io)`, and `@complexity(O(...))`.
//! Documentation-only annotations parse and surface through `fastc
//! explain` JSON; the two enforced annotations (`@panics(never)`,
//! `@purity(pure)`) reject violations.

use fastc::compile;

#[test]
fn purity_pure_accepts_arithmetic_only_fn() {
    let src = r#"
        @purity(pure)
        fn square(x: i32) -> i32 {
            return (x * x);
        }
        fn main() -> i32 {
            return square(5);
        }
    "#;
    assert!(
        compile(src, "ok.fc").is_ok(),
        "pure arithmetic fn was rejected"
    );
}

#[test]
fn purity_pure_rejects_fn_that_logs() {
    let src = r#"
        use io::println;
        @purity(pure)
        fn impure() -> i32 {
            println(cstr("hi"));
            return 0;
        }
        fn main() -> i32 {
            return impure();
        }
    "#;
    let err = compile(src, "bad.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.contains("@purity(pure)") && msg.contains("println"),
        "expected @purity(pure)/println diagnostic, got: {}",
        msg
    );
}

#[test]
fn purity_pure_rejects_fn_that_allocates() {
    let src = r#"
        use mem::alloc;
        @purity(pure)
        fn alloc_inside() -> rawm(u8) {
            return alloc(cast(usize, 16));
        }
        fn main() -> i32 {
            discard(alloc_inside());
            return 0;
        }
    "#;
    let err = compile(src, "bad.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.contains("@purity(pure)"),
        "expected @purity(pure) diagnostic, got: {}",
        msg
    );
}

#[test]
fn panics_never_accepts_arithmetic_that_cannot_overflow() {
    // Since 1.5 (#179) `@panics(never)` covers implicit traps: the
    // addition must be proven not to overflow.
    let src = r#"
        @requires((a >= 0) && (a <= 100))
        @requires((b >= 0) && (b <= 100))
        @panics(never)
        fn add(a: i32, b: i32) -> i32 {
            return (a + b);
        }
        fn main() -> i32 {
            return add(1, 2);
        }
    "#;
    assert!(
        compile(src, "ok.fc").is_ok(),
        "@panics(never) arithmetic fn was rejected"
    );
    let unguarded = src
        .replace("@requires((a >= 0) && (a <= 100))", "")
        .replace("@requires((b >= 0) && (b <= 100))", "");
    let err = compile(&unguarded, "bad.fc").expect_err("the addition can overflow");
    assert!(format!("{:?}", err).contains("overflow"), "{:?}", err);
    // The pre-1.5 meaning is `@panics(no_explicit)`.
    let old = unguarded.replace("@panics(never)", "@panics(no_explicit)");
    assert!(compile(&old, "old.fc").is_ok());
}

#[test]
fn purity_effect_and_io_are_documentation_only_and_compile() {
    // Neither @purity(effect) nor @purity(io) trigger a banned-set
    // check — they're documentation in v1.x. Compile end-to-end to
    // prove the parser + AST + driver all flow through cleanly.
    let src = r#"
        use io::println;
        @purity(effect)
        fn maybe_mutates(x: i32) -> i32 {
            return (x + 1);
        }
        @purity(io)
        fn does_io() -> i32 {
            println(cstr("running"));
            return 0;
        }
        fn main() -> i32 {
            let a: i32 = maybe_mutates(5);
            let b: i32 = does_io();
            return (a + b);
        }
    "#;
    let r = compile(src, "doc_only.fc");
    assert!(
        r.is_ok(),
        "@purity(effect)/@purity(io) should compile, err: {:?}",
        r.unwrap_err()
    );
}

#[test]
fn mem_arena_is_documentation_only_and_parses() {
    let src = r#"
        @mem(arena = scratch)
        fn from_scratch(x: i32) -> i32 {
            return (x * 2);
        }
        fn main() -> i32 {
            return from_scratch(7);
        }
    "#;
    assert!(
        compile(src, "mem.fc").is_ok(),
        "@mem(arena=...) should parse + compile (documentation-only)"
    );
}

#[test]
fn complexity_parses_each_bigo_shape() {
    // O(1), O(n), O(log n), O(n log n), O(n^2), O(2^n) — every
    // shape the parser DSL accepts. None of them affect compilation
    // (documentation-only) but they all need to round-trip.
    let src = r#"
        @complexity(O(1))
        fn constant() -> i32 { return 0; }
        @complexity(O(n))
        fn linear(x: i32) -> i32 { return x; }
        @complexity(O(log n))
        fn logarithmic(x: i32) -> i32 { return x; }
        @complexity(O(n log n))
        fn linearithmic(x: i32) -> i32 { return x; }
        @complexity(O(n^2))
        fn quadratic(x: i32) -> i32 { return (x * x); }
        @complexity(O(2^n))
        fn exponential(x: i32) -> i32 { return x; }
        fn main() -> i32 {
            return ((((((constant() + linear(1)) + logarithmic(2)) + linearithmic(3)) + quadratic(4)) + exponential(5)));
        }
    "#;
    let r = compile(src, "complexity.fc");
    assert!(
        r.is_ok(),
        "all @complexity shapes should parse + compile, err: {:?}",
        r.unwrap_err()
    );
}

#[test]
fn duplicate_annotation_is_rejected() {
    let src = r#"
        @purity(pure)
        @purity(io)
        fn conflicted() -> i32 { return 0; }
        fn main() -> i32 { return conflicted(); }
    "#;
    let err = compile(src, "dup.fc").unwrap_err();
    let msg = format!("{:?}", err);
    assert!(
        msg.to_lowercase().contains("duplicate") && msg.contains("@purity"),
        "expected duplicate-@purity diagnostic, got: {}",
        msg
    );
}

/// #195: every prelude I/O function is covered, not a fixed list: the
/// standard streams (`mod io`, reached directly or through a helper such
/// as `str::write_line`) and every function taking a capability.
#[test]
fn purity_pure_rejects_every_kind_of_prelude_io() {
    let cases: &[(&str, &str, &str)] = &[
        ("", "io::eprintln(cstr(\"x\"));", "io::eprintln"),
        ("", "io::print_i64(cast(i64, x));", "io::print_i64"),
        ("", "discard(io::read_line());", "io::read_line"),
        (
            "",
            "let s: Str = str::from_cstr(cstr(\"x\")); str::write_line(addr(s)); str::dispose(addrm(s));",
            "io::put_char",
        ),
        (
            "c: ref(CapTimeRead), ",
            "discard(time::now_ms(c));",
            "time::now_ms",
        ),
        (
            "c: ref(CapFsRead), ",
            "let p: Str = str::from_cstr(cstr(\"f\")); discard(fs::read_bytes(c, addr(p))); str::dispose(addrm(p));",
            "fs::read_bytes",
        ),
        ("c: ref(CapRand), ", "discard(uuid::v4(c));", "uuid::v4"),
        (
            "c: ref(CapEnvRead), ",
            "discard(env::get(c, cstr(\"HOME\")));",
            "env::get",
        ),
    ];
    for (param, stmt, reached) in cases {
        let src = format!(
            "@purity(pure)\nfn f({param}x: i32) -> i32 {{\n    {stmt}\n    return x;\n}}\n\
             fn main() -> i32 {{ return 0; }}\n"
        );
        let err = compile(&src, "pure.fc").expect_err(stmt);
        let msg = format!("{err:?}");
        assert!(
            msg.contains(&format!("@purity(pure) function 'f' reaches '{reached}'")),
            "{stmt}: {msg}"
        );
    }
}

/// #195: pure prelude code (no capability, outside `mod io`) stays
/// callable from a pure function.
#[test]
fn purity_pure_accepts_pure_prelude_calls() {
    let src = "@purity(pure)\nfn f(x: i32) -> i32 {\n    return math::abs_i32(x);\n}\n\
               fn main() -> i32 { return f(0); }\n";
    compile(src, "pure.fc").expect("pure prelude call rejected");
}
