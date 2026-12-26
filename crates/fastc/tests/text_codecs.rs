//! The prelude's text types and codecs (#323, RFC 0021).
//!
//! - **Proven.** Every prelude function marked `@verify(V3)` (the
//!   `unicode::`, `utf8::` and `utf16::` codecs) is proven at V3 from the
//!   prelude's own source: each safety check, contract clause (but
//!   `@requires`) and call site, and `@panics(never)`. Lowering compiles
//!   them without those checks (`prelude::is_proven_by_build`), so this
//!   test is what justifies that; it also checks that the set it proves is
//!   exactly the set lowering trusts.
//! - **Differential.** The decoders and encoders, built from their
//!   generated C with every C compiler found, against Rust's own UTF-8 and
//!   UTF-16 codecs on every code point, every one- and two-byte sequence
//!   and sampled longer ones, and against Python's codecs on the cases in
//!   `tests/data/text_reference.txt` (`scripts/text_reference.py`), which
//!   are malformed input above all.
//! - **The string types.** `Str16`, `Latin1` and their conversions.

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use common::{compilers, exe_path, workspace_root};
use fastc::P10Config;
use fastc::discharge::{DischargeConfig, ObligationKind, Status};
use fastc::verify::{VerifyLevel, VerifyPolicy};

fn z3() -> bool {
    let ok = fastc::discharge::SmtBackend::detect().is_available();
    if !ok {
        eprintln!("skipping: z3 not on PATH");
    }
    ok
}

/// A program that reaches every `@verify(V3)` prelude function: the
/// codecs (not generic, so always compiled) and the containers and
/// string builders (RFC 0033), generic ones at a numeric element type and
/// at a struct one. Their bodies don't depend on the element type but
/// through `sizeof`, a copy, and the `Eq` / `Ord` impl a search calls,
/// which the claim judges separately (the impl is the user's).
const PROOF_PROGRAM: &str = r#"
struct Pair {
    a: i32,
    b: u8,
}
fn pair_copy(s: slice(Pair)) -> Vec[Pair] {
    return vec::from_slice(s);
}
fn ints() -> void {
    if let ok(v) = vec::try_with_capacity(0, 8) {
        vec::push_within(addrm(v), 1);
        vec::truncate(addrm(v), 0);
        vec::release(addrm(v));
    }
    let bytes_copy = vec::from_slice(bytes("A\0B"));
    vec::release(addrm(bytes_copy));
    let v: Vec[i32] = vec::new(0);
    vec::push(addrm(v), 3);
    discard(vec::get(addr(v), 0));
    vec::set(addrm(v), 0, 4);
    discard(vec::replace(addrm(v), 0, 3));
    vec::swap(addrm(v), 0, 0);
    vec::reverse(addrm(v));
    let other: Vec[i32] = vec::new(0);
    vec::clear(addrm(other));
    discard(vec::is_empty(addr(other)));
    let copied: Vec[i32] = vec::clone(addr(v));
    let part: Vec[i32] = vec::copy_range(addr(v), 0, vec::len(addr(v)));
    vec::release(addrm(part));
    let joined: Vec[i32] = vec::concat(addr(v), addr(copied));
    vec::release(addrm(joined));
    vec::release(addrm(copied));
    vec::extend(addrm(v), addr(other));
    vec::release(addrm(other));
    vec::reserve(addrm(v), cast(usize, 8));
    discard(vec::try_push(addrm(v), 4));
    discard(vec::try_reserve(addrm(v), cast(usize, 8)));
    vec::dedup(addrm(v));
    let x: i32 = 3;
    discard(vec::binary_search(addr(v), addr(x)));
    discard(vec::remove_at(addrm(v), 0));
    discard(vec::pop(addrm(v)));
    vec::release(addrm(v));
    let d: Deque[i32] = deque::new(0);
    deque::push_back(addrm(d), 1);
    deque::push_front(addrm(d), 2);
    discard(deque::len(addr(d)));
    discard(deque::is_empty(addr(d)));
    discard(deque::get(addr(d), 1));
    discard(deque::front(addr(d)));
    discard(deque::pop_back(addrm(d)));
    discard(deque::pop_front(addrm(d)));
    discard(deque::back(addr(d)));
    deque::clear(addrm(d));
    deque::release(addrm(d));
}
fn pairs() -> void {
    if let ok(v) = vec::try_with_capacity(Pair { a: 1, b: cast(u8, 2) }, 8) {
        vec::push_within(addrm(v), Pair { a: 1, b: cast(u8, 2) });
        vec::truncate(addrm(v), 0);
        vec::release(addrm(v));
    }
    let v: Vec[Pair] = vec::new(Pair { a: 0, b: cast(u8, 0) });
    vec::push(addrm(v), Pair { a: 1, b: cast(u8, 2) });
    discard(vec::get(addr(v), 0));
    vec::set(addrm(v), 0, Pair { a: 3, b: cast(u8, 4) });
    discard(vec::replace(addrm(v), 0, Pair { a: 1, b: cast(u8, 2) }));
    vec::swap(addrm(v), 0, 0);
    vec::reverse(addrm(v));
    let other: Vec[Pair] = vec::new(Pair { a: 0, b: cast(u8, 0) });
    vec::clear(addrm(other));
    discard(vec::is_empty(addr(other)));
    let copied: Vec[Pair] = vec::clone(addr(v));
    let part: Vec[Pair] = vec::copy_range(addr(v), 0, vec::len(addr(v)));
    vec::release(addrm(part));
    let joined: Vec[Pair] = vec::concat(addr(v), addr(copied));
    vec::release(addrm(joined));
    vec::release(addrm(copied));
    vec::extend(addrm(v), addr(other));
    vec::release(addrm(other));
    vec::reserve(addrm(v), cast(usize, 8));
    discard(vec::try_push(addrm(v), Pair { a: 1, b: cast(u8, 2) }));
    discard(vec::remove_at(addrm(v), 0));
    discard(vec::pop(addrm(v)));
    discard(vec::try_reserve(addrm(v), cast(usize, 8)));
    vec::release(addrm(v));
    let d: Deque[Pair] = deque::new(Pair { a: 0, b: cast(u8, 0) });
    deque::push_back(addrm(d), Pair { a: 1, b: cast(u8, 2) });
    deque::push_front(addrm(d), Pair { a: 1, b: cast(u8, 2) });
    discard(deque::len(addr(d)));
    discard(deque::is_empty(addr(d)));
    discard(deque::get(addr(d), 1));
    discard(deque::front(addr(d)));
    discard(deque::pop_back(addrm(d)));
    discard(deque::pop_front(addrm(d)));
    discard(deque::back(addr(d)));
    deque::clear(addrm(d));
    deque::release(addrm(d));
}
fn text() -> void {
    let binary = str::from_bytes(bytes("a\0b"));
    discard(str::empty(addr(binary)));
    discard(str::byte_count(addr(binary)));
    if let ok(buf) = str::try_with_cap(1) {
        str::push_byte_within(addrm(buf), 65);
        vec::truncate(addrm(buf.data), 0);
        discard(str::try_push_byte(addrm(buf), 0));
        discard(str::try_push_str(addrm(buf), addr(binary)));
        discard(str::try_push_bytes(addrm(buf), bytes("ab")));
        str::dispose(addrm(buf));
    }
    let rows = str::lines(addr(binary));
    vec::release_with(addrm(rows), str::dispose);
    let empty = vec::new(cast(i32, 0));
    vec::dispose(addrm(empty));
    let parts = str::split(addr(binary), 0);
    vec::release_with(addrm(parts), str::dispose);
    let both = str::trim(addr(binary));
    let upper = str::to_upper(addr(binary));
    str::dispose(addrm(upper));
    let left = str::trim_start(addr(binary));
    let right = str::trim_end(addr(binary));
    str::dispose(addrm(both));
    str::dispose(addrm(left));
    str::dispose(addrm(right));
    let copied = str::clone_str(addr(binary));
    let repeated = str::repeat(addr(binary), 3);
    str::write_line(addr(repeated));
    str::dispose(addrm(repeated));
    let joined = str::concat_str(addr(binary), addr(copied));
    str::dispose(addrm(joined));
    str::dispose(addrm(copied));
    str::dispose(addrm(binary));
    let s: Str = str::make();
    let t: Str = str::from_i64(cast(i64, -42));
    str::push_u64(addrm(s), cast(u64, 7));
    str::push_i64(addrm(s), cast(i64, -7));
    str::push_hex_u64(addrm(s), cast(u64, 255), cast(usize, 4));
    str::push_str(addrm(s), addr(t));
    str::push_bytes(addrm(s), bytes("a\0b"));
    discard(str::byte_at(addr(t), 0));
    discard(str::get_byte(addr(t), 0));
    discard(str::byte_search(addr(t), 0));
    discard(str::parse_i64(addr(t)));
    discard(str::parse_u64(addr(t)));
    discard(str::parse_error_message(ParseIntError_Overflow));
    discard(str::find(addr(s), addr(t)));
    discard(str::contains_str(addr(s), addr(t)));
    discard(str::starts_with(addr(s), addr(t)));
    discard(str::ends_with(addr(s), addr(t)));
    discard(str::eq(addr(s), addr(t)));
    str::push_padded(addrm(s), addr(t), cast(usize, 8), cast(u8, 32), true);
    str::dispose(addrm(s));
    str::dispose(addrm(t));
}
fn main() -> i32 {
    ints();
    pairs();
    text();
    return 0;
}
"#;

/// The `@verify(V3)` prelude functions in `report.proven_by_build` (every
/// specialisation of a generic one included), proven in place
/// (`DischargeConfig::prove_prelude`): each safety check, contract clause
/// but `@requires` and call site, and `@panics(never)`. Returns the
/// failures and the proven names.
fn prove_prelude(program: &str) -> (Vec<String>, BTreeSet<String>) {
    let config = DischargeConfig {
        enable: true,
        prove_prelude: true,
        ..DischargeConfig::default()
    };
    let (_, _, report) = fastc::compile_with_policy(
        program,
        "proof.fc",
        P10Config::relaxed(),
        &config,
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap_or_else(|e| panic!("{:?}", e));
    assert!(report.prelude_proved);
    let trusted = report.proven_by_build.clone();
    let mut failures = Vec::new();
    assert!(
        report.obligations.iter().any(|o| {
            fastc::verify::owner(o) == "str__from_bytes" && o.kind == ObligationKind::Ensures
        }),
        "missing nested string length postcondition"
    );
    for name in ["str__parse_i64", "str__parse_u64"] {
        assert!(trusted.contains(name));
        assert!(
            report
                .obligations
                .iter()
                .any(|o| { fastc::verify::owner(o) == name && o.kind == ObligationKind::Ensures }),
            "missing empty-input postcondition for {name}"
        );
    }
    for name in ["vec__reverse_i32", "vec__reverse_Pair"] {
        assert!(
            report
                .obligations
                .iter()
                .any(|o| { fastc::verify::owner(o) == name && o.kind == ObligationKind::Assert }),
            "missing reverse index bounds for {name}"
        );
    }
    for op in ["copy_range", "clone", "concat"] {
        for ty in ["i32", "Pair"] {
            let name = format!("vec__{op}_{ty}");
            assert!(
                report.obligations.iter().any(|o| {
                    fastc::verify::owner(o) == name && o.kind == ObligationKind::Ensures
                }),
                "missing length postcondition for {name}"
            );
        }
    }
    for f in &trusted {
        if let Some(why) = report.unmodelled.get(f) {
            failures.push(format!("{f}: body not modelled: {why}"));
        }
        for o in report.checks.iter().filter(|o| &o.function == f) {
            if !matches!(o.status, Status::Proven { .. }) {
                failures.push(format!(
                    "{f}: {} check `{}` not proven: {:?}",
                    o.kind.as_str(),
                    fastc::fmt::expr_to_source(&o.expr),
                    o.status
                ));
            }
        }
        for o in report
            .obligations
            .iter()
            .filter(|o| &fastc::verify::owner(o) == f && o.kind != ObligationKind::Requires)
        {
            if !matches!(o.status, Status::Proven { .. }) {
                failures.push(format!(
                    "{f}: {} `{}` not proven: {:?}",
                    o.kind.as_str(),
                    fastc::fmt::expr_to_source(&o.expr),
                    o.status
                ));
            }
        }
    }
    // Every one is `@panics(never)`, and the claim is proven.
    for f in &trusted {
        match report.panics.iter().find(|p| &p.function == f) {
            None => failures.push(format!("{f}: not @panics(never)")),
            Some(p) if !p.proven => failures.push(format!(
                "{f}: @panics(never) not proven: {}",
                p.blocking
                    .iter()
                    .map(|b| format!("{} `{}`: {}", b.kind, b.goal, b.detail))
                    .collect::<Vec<_>>()
                    .join("; ")
            )),
            Some(_) => {}
        }
    }
    (failures, trusted)
}

/// Every prelude function marked `@verify(V3)` is proven at V3 from the
/// prelude's own source, in place, so lowering may compile it without its
/// checks (`prelude::is_proven_by_build`): the codecs (RFC 0021),
/// `math::*_wrap_*`, and since RFC 0033 the containers and string
/// builders `fastc-core.md` documents as trap-free. The program reaches
/// every one of them (a generic one at two element types), and the test
/// checks that it does, so a new `@verify(V3)` prelude function can't
/// go unproven.
#[test]
fn prelude_proven_by_build_functions_are_proven_at_v3() {
    if !z3() {
        assert!(
            std::env::var_os("FASTC_PRELUDE_REPORT").is_none(),
            "coverage requires Z3"
        );
        return;
    }
    let (failures, trusted) = prove_prelude(PROOF_PROGRAM);
    // Each declared `@verify(V3)` function was proven: itself, or (a
    // generic one) at least one specialisation.
    let items = fastc::prelude::prelude_items();
    let declared = fastc::prelude::proven_by_build_names(&items);
    let generic = fastc::prelude::generic_fn_names(&items);
    let missing: Vec<&String> = declared
        .iter()
        .filter(|d| {
            if generic.contains(*d) {
                !trusted.iter().any(|t| t.starts_with(&format!("{d}_")))
            } else {
                !trusted.contains(*d)
            }
        })
        .collect();
    assert!(
        missing.is_empty(),
        "not reached by the proof program: {missing:?}"
    );
    for f in [
        "utf8__decode_at",
        "math__add_wrap_u32",
        "vec__with_capacity_i32",
        "vec__with_capacity_Pair",
        "vec__new_i32",
        "vec__new_Pair",
        "vec__clear_i32",
        "vec__clear_Pair",
        "vec__is_empty_i32",
        "vec__is_empty_Pair",
        "str__make",
        "str__with_cap",
        "str__push_byte",
        "str__push_byte_within",
        "str__from_bytes",
        "str__clone_str",
        "str__trim",
        "str__upper_bytes",
        "str__to_upper",
        "str__trim_start",
        "str__trim_end",
        "str__split",
        "str__lines",
        "str__try_with_cap",
        "str__try_push_byte",
        "str__try_push_str",
        "str__try_push_bytes",
        "vec__try_with_capacity_i32",
        "vec__try_with_capacity_Pair",
        "vec__try_with_capacity_u8",
        "vec__try_push_u8",
        "vec__push_within_i32",
        "vec__push_within_u8",
        "vec__push_within_Pair",
        "vec__truncate_i32",
        "vec__truncate_u8",
        "vec__truncate_Pair",
        "vec__try_reserve_u8",
        "str__from_i64",
        "str__dispose",
        "vec__release_u8",
        "vec__release_i32",
        "vec__release_Pair",
        "vec__dispose_i32",
        "vec__swap_i32",
        "vec__swap_Pair",
        "vec__reverse_i32",
        "vec__reverse_Pair",
        "str__empty",
        "str__byte_count",
        "deque__new_i32",
        "deque__new_Pair",
        "deque__len_i32",
        "deque__len_Pair",
        "deque__is_empty_i32",
        "deque__is_empty_Pair",
        "deque__get_i32",
        "deque__get_Pair",
        "deque__front_i32",
        "deque__front_Pair",
        "deque__clear_i32",
        "deque__clear_Pair",
        "deque__release_i32",
        "deque__release_Pair",
        "vec__copy_range_u8",
        "str__concat_str",
        "vec__clone_u8",
        "vec__concat_u8",
        "vec__push_i32",
        "vec__push_Pair",
        "vec__extend_i32",
        "vec__extend_Pair",
        "vec__extend_u8",
        "vec__clone_i32",
        "vec__clone_Pair",
        "vec__copy_range_i32",
        "vec__copy_range_Pair",
        "vec__from_slice_u8",
        "vec__from_slice_Pair",
        "vec__concat_i32",
        "vec__concat_Pair",
        "vec__reserve_i32",
        "vec__dedup_i32",
        "vec__binary_search_i32",
        "vec__try_push_Pair",
        "vec__try_reserve_i32",
        "deque__push_back_Pair",
        "deque__pop_front_i32",
        "str__push_u64",
        "str__push_str",
        "str__push_bytes",
        "str__push_padded",
        "str__byte_at",
        "str__get_byte",
        "str__byte_search",
        "str__find",
        "str__contains_str",
        "str__starts_with",
        "str__ends_with",
        "str__eq",
    ] {
        assert!(trusted.contains(f), "{f} not among {trusted:?}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(path) = std::env::var_os("FASTC_PRELUDE_REPORT") {
        let report = prelude_coverage(&items, &declared, &generic, &trusted);
        std::fs::write(path, report).unwrap();
    }
}

fn prelude_coverage(
    items: &[fastc::ast::Item],
    declared: &BTreeSet<String>,
    generic: &std::collections::HashSet<String>,
    trusted: &BTreeSet<String>,
) -> String {
    fn count(items: &[fastc::ast::Item], bodies: &mut usize, methods: &mut usize) {
        use fastc::ast::Item;
        for item in items {
            match item {
                Item::Fn(_) => *bodies += 1,
                Item::Impl(block) => *methods += block.methods.len(),
                Item::Mod(m) => count(m.body.as_deref().unwrap_or_default(), bodies, methods),
                _ => {}
            }
        }
    }
    let (mut functions, mut methods) = (0, 0);
    count(items, &mut functions, &mut methods);
    let names = fastc::prelude::fn_names(items);
    assert_eq!(functions, names.len(), "ambiguous prelude function names");
    assert!(declared.iter().all(|name| names.contains(name)));
    let total = functions + methods;
    let covered = declared.len();
    let generic_count = declared.iter().filter(|f| generic.contains(*f)).count();
    let percentage = 100.0 * covered as f64 / total as f64;
    format!(
        "### Prelude V3 coverage\n\n{covered}/{total} source bodies ({percentage:.2}%) covered by build-time proofs.\n\n\
         Denominator: {functions} functions and {methods} impl methods. Excludes externs and trait signatures.\n\n\
         {} concrete bodies checked, including specializations of {generic_count} generic declarations. \
         Each generic counts once with at least one tested specialization. \
         Raw memory, foreign calls, allocation and termination remain separate assumptions.\n",
        trusted.len()
    )
}

#[test]
fn proven_prelude_functions_keep_only_their_entry_checks() {
    // The C of a codec has no check but its `@requires`.
    let src = "fn main() -> i32 {\n\
                   let s = bytes(\"h\");\n\
                   let n = utf8::count(s);\n\
                   let c = utf8::decode_at(s, 0);\n\
                   return cast(i32, n) + cast(i32, c);\n\
               }\n";
    let c = fastc::compile(src, "t.fc").unwrap_or_else(|e| panic!("{:?}", e));
    let body = |name: &str| -> String {
        let start = c
            .find(&format!("{name}(fc_slice_uint8_t s, size_t i) {{"))
            .unwrap_or_else(|| panic!("no {name} in\n{c}"));
        let end = c[start..].find("\n}\n").unwrap() + start;
        c[start..end].to_string()
    };
    for f in ["utf8__decode_at", "utf8__len_at"] {
        let b = body(f);
        // One check: `i < s.len`, the `@requires`.
        assert_eq!(
            b.matches("fc_contract_fail").count() + b.matches("fc_trap").count(),
            1,
            "{f}:\n{b}"
        );
    }
}

// ---------------------------------------------------------------------
// Differential tests
// ---------------------------------------------------------------------

/// fastC wrappers the C harness calls.
const WRAPPERS: &str = r#"
pub fn t8_decode(s: slice(u8), i: usize) -> u32 {
    if i >= s.len {
        return 0;
    }
    return utf8::decode_at(s, i);
}

pub fn t8_len(s: slice(u8), i: usize) -> usize {
    if i >= s.len {
        return 0;
    }
    return utf8::len_at(s, i);
}

pub fn t8_encode(cp: u32, out: slice(u8)) -> usize {
    if !unicode::is_scalar(cp) {
        return 99;
    }
    return utf8::encode_into(cp, out, 0);
}

pub fn t8_valid(s: slice(u8)) -> bool {
    return utf8::is_valid(s);
}

pub fn t8_count(s: slice(u8)) -> usize {
    return utf8::count(s);
}

pub fn t16_decode(s: slice(u16), i: usize) -> u32 {
    if i >= s.len {
        return 0;
    }
    return utf16::decode_at(s, i);
}

pub fn t16_len(s: slice(u16), i: usize) -> usize {
    if i >= s.len {
        return 0;
    }
    return utf16::len_at(s, i);
}

pub fn t16_encode(cp: u32, out: slice(u16)) -> usize {
    if cp > 1114111 {
        return 99;
    }
    return utf16::encode_into(cp, out, 0);
}

pub fn t16_wf(s: slice(u16)) -> bool {
    return utf16::is_well_formed(s);
}
"#;

/// The C harness: reads cases from the file `argv[2]` and writes results
/// to `argv[3]`. Mode `argv[1]`:
///
/// - `d8`: cases are `u32 n` then `n` bytes; for each, the decoding
///   steps (`u32 cp`, `u8 len`) until the end, then `u8 valid`, `u32
///   count`.
/// - `d16`: cases are `u32 n` then `n` little-endian units; the steps
///   (`u32 cp`, `u8 len`), then `u8 well_formed`.
/// - `e`: no input; for every value `0..=0x110000`, `u8 n8` and `n8`
///   bytes of `t8_encode` (99: not a scalar), then `u8 n16` and `n16`
///   units of `t16_encode`.
const HARNESS: &str = r#"
#define _CRT_SECURE_NO_WARNINGS
#include "wrappers.c"
#include <stdio.h>
#include <stdlib.h>

static void put32(FILE* f, uint32_t v) {
    unsigned char b[4];
    b[0] = (unsigned char)(v & 0xFF);
    b[1] = (unsigned char)((v >> 8) & 0xFF);
    b[2] = (unsigned char)((v >> 16) & 0xFF);
    b[3] = (unsigned char)((v >> 24) & 0xFF);
    fwrite(b, 1, 4, f);
}

static int get32(FILE* f, uint32_t* v) {
    unsigned char b[4];
    if (fread(b, 1, 4, f) != 4) {
        return 0;
    }
    *v = (uint32_t)b[0] | ((uint32_t)b[1] << 8) | ((uint32_t)b[2] << 16) | ((uint32_t)b[3] << 24);
    return 1;
}

int main(int argc, char** argv) {
    FILE* in;
    FILE* out;
    if (argc != 4) {
        return 2;
    }
    out = fopen(argv[3], "wb");
    if (out == NULL) {
        return 2;
    }
    if (argv[1][0] == 'e') {
        uint32_t cp;
        for (cp = 0; cp <= 0x110000u; cp++) {
            uint8_t b8[4] = {0, 0, 0, 0};
            uint16_t b16[2] = {0, 0};
            fc_slice_uint8_t s8;
            fc_slice_uint16_t s16;
            size_t n8, n16, k;
            s8.data = b8;
            s8.len = 4;
            s16.data = b16;
            s16.len = 2;
            n8 = t8_encode(cp, s8);
            fputc((int)n8, out);
            for (k = 0; n8 <= 4 && k < n8; k++) {
                fputc((int)b8[k], out);
            }
            n16 = t16_encode(cp, s16);
            fputc((int)n16, out);
            for (k = 0; n16 <= 2 && k < n16; k++) {
                fputc((int)(b16[k] & 0xFF), out);
                fputc((int)(b16[k] >> 8), out);
            }
        }
        fclose(out);
        return 0;
    }
    in = fopen(argv[2], "rb");
    if (in == NULL) {
        return 2;
    }
    for (;;) {
        uint32_t n;
        size_t i;
        if (!get32(in, &n)) {
            break;
        }
        if (argv[1][1] == '8') {
            uint8_t* buf = (uint8_t*)malloc(n + 1);
            fc_slice_uint8_t s;
            if (buf == NULL || fread(buf, 1, n, in) != n) {
                return 3;
            }
            s.data = buf;
            s.len = n;
            i = 0;
            while (i < n) {
                size_t len = t8_len(s, i);
                put32(out, t8_decode(s, i));
                fputc((int)len, out);
                if (len == 0) {
                    return 4;
                }
                i += len;
            }
            fputc(t8_valid(s) ? 1 : 0, out);
            put32(out, (uint32_t)t8_count(s));
            free(buf);
        } else {
            uint16_t* buf = (uint16_t*)malloc(2 * (size_t)n + 2);
            fc_slice_uint16_t s;
            uint32_t k;
            for (k = 0; k < n; k++) {
                unsigned char b[2];
                if (fread(b, 1, 2, in) != 2) {
                    return 3;
                }
                buf[k] = (uint16_t)(b[0] | (b[1] << 8));
            }
            s.data = buf;
            s.len = n;
            i = 0;
            while (i < n) {
                size_t len = t16_len(s, i);
                put32(out, t16_decode(s, i));
                fputc((int)len, out);
                if (len == 0) {
                    return 4;
                }
                i += len;
            }
            fputc(t16_wf(s) ? 1 : 0, out);
            free(buf);
        }
    }
    fclose(in);
    fclose(out);
    return 0;
}
"#;

/// The harness built with each C compiler, in `dir`.
fn harnesses(dir: &Path) -> Vec<std::path::PathBuf> {
    let wrappers = fastc::compile(WRAPPERS, "wrappers.fc").unwrap_or_else(|e| panic!("{:?}", e));
    std::fs::write(dir.join("wrappers.c"), wrappers).unwrap();
    std::fs::write(dir.join("harness.c"), HARNESS).unwrap();
    let runtime = workspace_root().join("runtime");
    let mut out = Vec::new();
    for cc in compilers() {
        let exe = exe_path(dir, &format!("harness_{}", cc.name.replace('-', "_")));
        cc.must_build(
            "the codec harness",
            &dir.join("harness.c"),
            &[runtime.as_path(), dir],
            &exe,
            &["-O2"],
        );
        out.push(exe);
    }
    if out.is_empty() {
        eprintln!("skipping: no C compiler");
    }
    out
}

fn run(exe: &Path, mode: &str, input: &[u8], dir: &Path) -> Vec<u8> {
    let inp = dir.join(format!("{mode}.in"));
    let outp = dir.join(format!("{mode}.out"));
    std::fs::write(&inp, input).unwrap();
    let status = Command::new(exe)
        .arg(mode)
        .arg(&inp)
        .arg(&outp)
        .status()
        .unwrap();
    assert!(status.success(), "{} {mode}: {status}", exe.display());
    std::fs::read(&outp).unwrap()
}

const INVALID: u32 = 0x110000;

/// One decoding step of `b` (non-empty) by Rust's decoder: the code point
/// (or `INVALID`) and how many bytes it consumed (a maximal subpart for an
/// ill-formed sequence: `Utf8Error::error_len`).
fn utf8_step(b: &[u8]) -> (u32, usize) {
    let w = &b[..b.len().min(4)];
    match std::str::from_utf8(w) {
        Ok(s) => {
            let c = s.chars().next().unwrap();
            (c as u32, c.len_utf8())
        }
        Err(e) if e.valid_up_to() > 0 => {
            let c = std::str::from_utf8(&w[..e.valid_up_to()])
                .unwrap()
                .chars()
                .next()
                .unwrap();
            (c as u32, c.len_utf8())
        }
        Err(e) => (INVALID, e.error_len().unwrap_or(w.len())),
    }
}

/// What the harness writes for the UTF-8 case `b`, by Rust's decoder.
fn expect_d8(b: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    let mut count = 0u32;
    while i < b.len() {
        let (cp, n) = utf8_step(&b[i..]);
        out.extend_from_slice(&cp.to_le_bytes());
        out.push(n as u8);
        i += n;
        count += 1;
    }
    out.push(std::str::from_utf8(b).is_ok() as u8);
    out.extend_from_slice(&count.to_le_bytes());
}

/// What the harness writes for the UTF-16 case `u`, decoded as WTF-16 by
/// Rust's decoder (an unpaired surrogate is its own code point).
fn expect_d16(u: &[u16], out: &mut Vec<u8>) {
    let mut wf = true;
    for r in char::decode_utf16(u.iter().copied()) {
        let (cp, n) = match r {
            Ok(c) => (c as u32, c.len_utf16()),
            Err(e) => {
                wf = false;
                (u32::from(e.unpaired_surrogate()), 1)
            }
        };
        out.extend_from_slice(&cp.to_le_bytes());
        out.push(n as u8);
    }
    out.push(wf as u8);
}

/// A deterministic pseudo-random generator (xorshift), for the samples.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn utf8_cases() -> Vec<Vec<u8>> {
    let mut cases: Vec<Vec<u8>> = Vec::new();
    // Every one- and two-byte sequence.
    for a in 0..=255u8 {
        cases.push(vec![a]);
        for b in 0..=255u8 {
            cases.push(vec![a, b]);
        }
    }
    // Every three-byte sequence with a lead byte from E0 to F4 and
    // continuation bytes on the range boundaries, and every four-byte one
    // with a lead from F0 to F7.
    let edge: [u8; 12] = [
        0x00, 0x41, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xF4, 0xFF,
    ];
    for a in 0xE0..=0xF7u8 {
        for &b in &edge {
            for &c in &edge {
                cases.push(vec![a, b, c]);
                if a >= 0xF0 {
                    for &d in &edge {
                        cases.push(vec![a, b, c, d]);
                    }
                }
            }
        }
    }
    // Every code point encoded, followed by a byte that may continue it.
    for cp in (0..=0x10FFFFu32).step_by(97) {
        if let Some(c) = char::from_u32(cp) {
            let mut v = c.to_string().into_bytes();
            v.push(0x80);
            cases.push(v);
        }
    }
    // Random byte strings biased towards near-UTF-8.
    let mut rng = Rng(0x323);
    let pool: Vec<u8> = edge
        .iter()
        .copied()
        .chain([0xC2, 0xDF, 0xE0, 0xED, 0xEF, 0xF0, 0xF4, 0x20, 0x61])
        .collect();
    for _ in 0..20_000 {
        let n = 1 + (rng.next() % 16) as usize;
        let v: Vec<u8> = (0..n)
            .map(|_| pool[(rng.next() % pool.len() as u64) as usize])
            .collect();
        cases.push(v);
    }
    cases
}

#[test]
fn utf8_decoding_matches_rust_and_python() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let exes = harnesses(dir);
    if exes.is_empty() {
        return;
    }
    // Rust's decoder, on every short sequence and a sample of longer ones.
    let cases = utf8_cases();
    let mut input = Vec::new();
    let mut want = Vec::new();
    for c in &cases {
        input.extend_from_slice(&(c.len() as u32).to_le_bytes());
        input.extend_from_slice(c);
        expect_d8(c, &mut want);
    }
    // Python's, on the reference cases.
    let reference = std::fs::read_to_string(
        workspace_root().join("crates/fastc/tests/data/text_reference.txt"),
    )
    .unwrap();
    let mut py: Vec<(Vec<u8>, Vec<u32>)> = Vec::new();
    for line in reference.lines().filter(|l| l.starts_with("utf8 ")) {
        let (bytes, cps) = line[5..].split_once(" -> ").unwrap();
        let bytes: Vec<u8> = (0..bytes.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&bytes[i..i + 2], 16).unwrap())
            .collect();
        let cps: Vec<u32> = cps
            .split_whitespace()
            .map(|c| u32::from_str_radix(c, 16).unwrap())
            .collect();
        py.push((bytes, cps));
    }
    assert!(py.len() > 5_000, "{}", py.len());
    let mut py_input = Vec::new();
    for (b, _) in &py {
        py_input.extend_from_slice(&(b.len() as u32).to_le_bytes());
        py_input.extend_from_slice(b);
    }
    for exe in &exes {
        let got = run(exe, "d8", &input, dir);
        if got != want {
            // Find the first case that differs, for the message.
            let mut at = 0;
            for c in &cases {
                let mut one = Vec::new();
                expect_d8(c, &mut one);
                if got.get(at..at + one.len()) != Some(&one[..]) {
                    panic!(
                        "{}: UTF-8 decoding of {:02x?} differs from Rust's: want {:?}, got {:?}",
                        exe.display(),
                        c,
                        one,
                        got.get(at..(at + one.len()).min(got.len()))
                    );
                }
                at += one.len();
            }
            panic!("{}: output differs past the cases", exe.display());
        }
        // Python: the lossy decoding (U+FFFD for INVALID) is its decode.
        let got = run(exe, "d8", &py_input, dir);
        let mut at = 0;
        for (b, cps) in &py {
            let mut mine = Vec::new();
            let mut i = 0;
            while i < b.len() {
                let cp = u32::from_le_bytes(got[at..at + 4].try_into().unwrap());
                let n = got[at + 4] as usize;
                at += 5;
                mine.push(if cp == INVALID { 0xFFFD } else { cp });
                i += n;
            }
            at += 5; // valid, count
            assert_eq!(&mine, cps, "{}: {:02x?}", exe.display(), b);
        }
    }
}

#[test]
fn utf16_decoding_is_wtf16_and_matches_rust_and_python() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let exes = harnesses(dir);
    if exes.is_empty() {
        return;
    }
    let mut cases: Vec<Vec<u16>> = Vec::new();
    let edge: [u16; 15] = [
        0x0000, 0x0041, 0x007F, 0x00FF, 0x0100, 0xD7FF, 0xD800, 0xD801, 0xDBFF, 0xDC00, 0xDC01,
        0xDFFF, 0xE000, 0xFFFD, 0xFFFF,
    ];
    for &a in &edge {
        cases.push(vec![a]);
        for &b in &edge {
            cases.push(vec![a, b]);
            for &c in &edge {
                cases.push(vec![a, b, c]);
            }
        }
    }
    // Every surrogate pair's corners, and every single unit.
    for u in 0..=0xFFFFu16 {
        cases.push(vec![u]);
    }
    let mut rng = Rng(0x16);
    for _ in 0..20_000 {
        let n = 1 + (rng.next() % 10) as usize;
        cases.push(
            (0..n)
                .map(|_| {
                    let r = rng.next();
                    if r.is_multiple_of(3) {
                        edge[(r % 15) as usize]
                    } else {
                        (r >> 8) as u16
                    }
                })
                .collect(),
        );
    }
    let reference = std::fs::read_to_string(
        workspace_root().join("crates/fastc/tests/data/text_reference.txt"),
    )
    .unwrap();
    let mut py_cps = Vec::new();
    for line in reference.lines().filter(|l| l.starts_with("utf16 ")) {
        let (units, cps) = line[6..].split_once(" -> ").unwrap();
        cases.push(
            units
                .split_whitespace()
                .map(|u| u16::from_str_radix(u, 16).unwrap())
                .collect(),
        );
        py_cps.push(
            cps.split_whitespace()
                .map(|c| u32::from_str_radix(c, 16).unwrap())
                .collect::<Vec<u32>>(),
        );
    }
    let mut input = Vec::new();
    let mut want = Vec::new();
    for c in &cases {
        input.extend_from_slice(&(c.len() as u32).to_le_bytes());
        for u in c {
            input.extend_from_slice(&u.to_le_bytes());
        }
        expect_d16(c, &mut want);
    }
    for exe in &exes {
        let got = run(exe, "d16", &input, dir);
        assert!(
            got == want,
            "{}: UTF-16 decoding differs from Rust's",
            exe.display()
        );
    }
    // Python's WTF-16 agrees with Rust's on its cases (so with fastC's).
    let py_start = cases.len() - py_cps.len();
    for (c, cps) in cases[py_start..].iter().zip(&py_cps) {
        let rust: Vec<u32> = char::decode_utf16(c.iter().copied())
            .map(|r| r.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from))
            .collect();
        assert_eq!(&rust, cps, "{:04x?}", c);
    }
}

#[test]
fn encoders_match_rust_on_every_code_point() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let exes = harnesses(dir);
    if exes.is_empty() {
        return;
    }
    let mut want = Vec::new();
    for cp in 0..=0x110000u32 {
        match char::from_u32(cp) {
            Some(c) => {
                let mut b = [0u8; 4];
                let s = c.encode_utf8(&mut b);
                want.push(s.len() as u8);
                want.extend_from_slice(s.as_bytes());
            }
            None => want.push(99),
        }
        if cp > 0x10FFFF {
            want.push(99);
            continue;
        }
        match char::from_u32(cp) {
            Some(c) => {
                let mut u = [0u16; 2];
                let s = c.encode_utf16(&mut u);
                want.push(s.len() as u8);
                for x in s.iter() {
                    want.extend_from_slice(&x.to_le_bytes());
                }
            }
            // A surrogate code point is one unit, itself (WTF-16).
            None => {
                want.push(1);
                want.extend_from_slice(&(cp as u16).to_le_bytes());
            }
        }
    }
    for exe in &exes {
        let got = run(exe, "e", &[], dir);
        assert!(
            got == want,
            "{}: encoding differs from Rust's",
            exe.display()
        );
    }
}

// ---------------------------------------------------------------------
// The string types
// ---------------------------------------------------------------------

/// Build and run `src` with every C compiler; each run must exit 0.
fn run_program(src: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = fastc::compile(src, "t.fc").unwrap_or_else(|e| panic!("{:?}\n{}", e, src));
    std::fs::write(dir.join("t.c"), c).unwrap();
    let runtime = workspace_root().join("runtime");
    for cc in compilers() {
        let exe = exe_path(dir, &format!("t_{}", cc.name.replace('-', "_")));
        cc.must_build(
            "a text program",
            &dir.join("t.c"),
            &[runtime.as_path()],
            &exe,
            &[],
        );
        let out = Command::new(&exe).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}: {}\n{}",
            cc.name,
            String::from_utf8_lossy(&out.stderr),
            src
        );
    }
}

#[test]
fn a_codec_called_outside_its_requires_traps() {
    // A proven codec keeps its `@requires` checked on entry: a caller
    // may not prove it.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let src = "fn at_index(s: slice(u8), i: usize) -> u32 {\n    return utf8::decode_at(s, i);\n}\n\
               fn main() -> i32 {\n    return cast(i32, at_index(bytes(\"ab\"), 5));\n}\n";
    let c = fastc::compile(src, "t.fc").unwrap_or_else(|e| panic!("{:?}", e));
    std::fs::write(dir.join("t.c"), c).unwrap();
    let runtime = workspace_root().join("runtime");
    for cc in compilers() {
        let exe = exe_path(dir, &format!("t_{}", cc.name.replace('-', "_")));
        cc.must_build(
            "a codec call",
            &dir.join("t.c"),
            &[runtime.as_path()],
            &exe,
            &[],
        );
        let out = Command::new(&exe).output().unwrap();
        assert!(
            !out.status.success() && !String::from_utf8_lossy(&out.stderr).is_empty(),
            "{}: {:?}",
            cc.name,
            out
        );
    }
}

#[test]
fn str16_and_latin1_convert_with_utf8() {
    run_program(
        r#"
use unicode::{CodePoint, Str16, Latin1};

/// A scalar value, a supplementary one and a lone surrogate (WTF-16),
/// through UTF-8 and back.
fn wtf16() -> i32 {
    let e: CodePoint = 233;
    let s: Str16 = str16::make();
    str16::push_code_point(addrm(s), e);
    str16::push_code_point(addrm(s), 128512);
    str16::push_unit(addrm(s), cast(u16, 55296));
    let r: i32 = 0;
    if str16::unit_count(addr(s)) != 4 {
        r = 1;
    } else if str16::code_point_at(addr(s), 1) != 128512 {
        r = 2;
    } else if str16::code_point_len_at(addr(s), 1) != 2 {
        r = 3;
    } else if str16::code_point_at(addr(s), 3) != 55296 {
        r = 4;
    } else if str16::is_well_formed(addr(s)) {
        r = 5;
    }
    // To UTF-8: é (2), U+1F600 (4), the lone surrogate as U+FFFD (3).
    let u8s: Str = str16::to_str(addr(s));
    // And back: the surrogate is now U+FFFD.
    let again: Str16 = str16::from_str(addr(u8s));
    if str::byte_count(addr(u8s)) != 9 {
        r = 6;
    } else if str16::code_point_at(addr(again), 3) != 65533 {
        r = 7;
    } else if !str16::is_well_formed(addr(again)) {
        r = 8;
    } else if is_some(latin1::from_str16(addr(s))) {
        r = 9;
    }
    str16::dispose(addrm(again));
    str::dispose(addrm(u8s));
    str16::dispose(addrm(s));
    return r;
}

/// Ill-formed UTF-8: one U+FFFD per maximal subpart.
fn lossy() -> i32 {
    let bad: Str = str::make();
    str::push_byte(addrm(bad), cast(u8, 97));
    str::push_byte(addrm(bad), cast(u8, 224));
    str::push_byte(addrm(bad), cast(u8, 128));
    str::push_byte(addrm(bad), cast(u8, 98));
    let b16: Str16 = str16::from_str(addr(bad));
    let r: i32 = 0;
    // `E0 80`: `E0` wants `A0..BF` next, so `E0` and `80` are one each.
    if str16::unit_count(addr(b16)) != 4 {
        r = 10;
    } else if str16::unit_at(addr(b16), 1) != 65533 {
        r = 11;
    }
    str16::dispose(addrm(b16));
    str::dispose(addrm(bad));
    return r;
}

/// Latin-1: a string that fits, through every conversion.
fn one_byte() -> i32 {
    let h: Str = str::from_cstr(cstr("héllo"));
    let r: i32 = 12;
    if let some(l) = latin1::from_str(addr(h)) {
        r = 0;
        let w: Str16 = latin1::to_str16(addr(l));
        let back: Str = latin1::to_str(addr(l));
        if latin1::len(addr(l)) != 5 {
            r = 13;
        } else if latin1::code_point_at(addr(l), 1) != 233 {
            r = 14;
        } else if !str::eq(addr(back), addr(h)) {
            r = 15;
        }
        if let some(l2) = latin1::from_str16(addr(w)) {
            if !latin1::eq(addr(l), addr(l2)) {
                r = 16;
            }
            latin1::dispose(addrm(l2));
        } else {
            r = 17;
        }
        str::dispose(addrm(back));
        str16::dispose(addrm(w));
        latin1::dispose(addrm(l));
    }
    if !unicode::is_latin1(255) || unicode::is_latin1(256) {
        r = 18;
    }
    str::dispose(addrm(h));
    return r;
}

fn main() -> i32 {
    return wtf16() + lossy() + one_byte();
}
"#,
    );
}

#[test]
fn a_panics_never_function_can_rely_on_the_codecs() {
    if !z3() {
        return;
    }
    let src = "@verify(V3)\n\
               @panics(never)\n\
               @ensures(result <= s.len)\n\
               fn code_points(s: slice(u8)) -> usize {\n\
                   let i: usize = 0;\n\
                   let n: usize = 0;\n\
                   @invariant(i <= s.len)\n\
                   @invariant(n <= i)\n\
                   while i < s.len {\n\
                       i = i + utf8::len_at(s, i);\n\
                       n = n + 1;\n\
                   }\n\
                   return n;\n\
               }\n\
               fn main() -> i32 {\n    return cast(i32, code_points(bytes(\"ab\"))) - 2;\n}\n";
    let config = DischargeConfig {
        enable: true,
        ..DischargeConfig::default()
    };
    let (_, _, report) = fastc::compile_with_policy(
        src,
        "t.fc",
        P10Config::relaxed(),
        &config,
        &VerifyPolicy::at(VerifyLevel::V2),
    )
    .unwrap_or_else(|e| panic!("{:?}", e));
    let p = report
        .panics
        .iter()
        .find(|p| p.function == "code_points")
        .expect("a verdict");
    assert!(p.proven, "{:?}", p);
    // The callee's `@ensures` holds by proof, not by a runtime check.
    assert_eq!(report.ensures_holds_by("utf8__len_at", 0), "proof");
}
