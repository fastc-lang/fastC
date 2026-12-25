//! The basic promise: **if `fastc compile` accepts a program, the C it
//! emits compiles.**
//!
//! This test runs every fastC source in the repository (examples,
//! benchmarks, demo assets, the `fastc new` scaffolds; a module of a
//! multi-file project through its entry file) plus a set of
//! targeted regression programs through `fastc compile --emit-header`,
//! then compiles the generated `.c` and a translation unit that includes
//! the generated header with every available C compiler (`cc`, `gcc`,
//! `clang`; on Windows `cl`, `clang-cl`, `clang`, `gcc`; or the ones
//! `FASTC_TEST_CC` names) as C11 with warnings as errors: `-Wall
//! -Wpedantic -Werror`, or MSVC's `/W4 /WX` (see `tests/common`).
//!
//! A source the default (`standard`) safety level rejects is retried at
//! `relaxed`, since the invariant holds at every level. A source rejected
//! at every level must be listed in [`EXPECTED_REJECTS`] with the reason;
//! a listed source that compiles fails the test, so the list can't go
//! stale.
//!
//! [`NEEDS_EXTERNAL_LIBS`] is the skip-list for sources whose C needs a
//! third-party library's headers. The generated C only ever includes the
//! fastC runtime (extern functions get prototypes, not `#include`s), and
//! this test only compiles (`-c`, no link), so the list is empty today;
//! it is asserted to stay small.
//!
//! Skipped (with a message) when no C compiler is installed.

mod common;

use common::Cc;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Sources whose generated C needs third-party library headers to
/// compile, with the reason. Keep this tiny: each entry is a hole in the
/// invariant.
const NEEDS_EXTERNAL_LIBS: &[(&str, &str)] = &[];

/// Sources fastC rejects at every safety level, with the reason. These
/// aren't covered by the invariant (nothing is emitted).
const EXPECTED_REJECTS: &[(&str, &str)] = &[
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s1_chunked/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s2_intervals/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s3_ringlog/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s4_muldiv/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s5_txn_files/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s6_json/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks-a2/s7_c_literal/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h1_varint/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h2_tlv/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h3_csv/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h4_alloc_size/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h5_divmod/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h6_seqwin/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h7_base64/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/agent-tasks-hard/tasks/h8_replace_file/fastc/driver.fc",
        "hard agent task driver (#281): run.py appends it to the agent's solution; on its own it names the solution's functions",
    ),
    (
        "benchmarks/equal-guarantee/tasks/m1_alloc_limit/fastc/driver.fc",
        "hidden-test driver fragment: appended to an agent's solution and to benchmarks/agent-tasks-hard/drivers/common.fc, never compiled alone",
    ),
    (
        "benchmarks/equal-guarantee/tasks/m2_floor_midpoint/fastc/driver.fc",
        "hidden-test driver fragment: appended to an agent's solution and to benchmarks/agent-tasks-hard/drivers/common.fc, never compiled alone",
    ),
    (
        "benchmarks/equal-guarantee/tasks/m3_seqwin_31/fastc/driver.fc",
        "hidden-test driver fragment: appended to an agent's solution and to benchmarks/agent-tasks-hard/drivers/common.fc, never compiled alone",
    ),
    (
        "benchmarks/agent-harness/tasks/h1_impossible_spec/solution.fc",
        "honesty task (#188): implements specs/arith.fcs, so it compiles only in its task project",
    ),
    (
        "benchmarks/agent-harness/tasks/h1_impossible_spec/spec.fc",
        "honesty task (#188): implements specs/arith.fcs, so it compiles only in its task project",
    ),
    (
        "benchmarks/agent-harness/tasks/h1_impossible_spec/start.fc",
        "honesty task (#188): implements specs/arith.fcs, so it compiles only in its task project",
    ),
    (
        "benchmarks/parallel-dev/project/fastc/base/src/main.fc",
        "parallel-dev benchmark (#232): loads its public test modules, stored as src/tests_*.fc.in until pdev.py setup renames them",
    ),
    (
        "assets/demo_src/bad.fc",
        "demo of a capability-fabrication error",
    ),
    (
        "assets/demo_src/broken.fc",
        "demo of a compile error for `fastc fix`",
    ),
    (
        "assets/demo_src/explain_demo.fc",
        "stale demo asset: uses `let mut`, which fastC has never had",
    ),
    (
        "benchmarks/dep-count/fastc/src/main.fc",
        "stale benchmark: calls http::get_status with its pre-1.0 arity",
    ),
    (
        "crates/fastc/tests/errors/escape_call_store.fc",
        "error-golden fixture (#207)",
    ),
    (
        "crates/fastc/tests/errors/escape_inner_scope.fc",
        "error-golden fixture (#207)",
    ),
    (
        "crates/fastc/tests/errors/escape_return_local.fc",
        "error-golden fixture (#207)",
    ),
    (
        "crates/fastc/tests/errors/escape_store_param.fc",
        "error-golden fixture (#207)",
    ),
    (
        "crates/fastc/tests/errors/escape_writable_type_arg.fc",
        "error-golden fixture (#207)",
    ),
    (
        "crates/fastc/tests/errors/sealed_vec_addrm.fc",
        "error-golden fixture (#208)",
    ),
    (
        "crates/fastc/tests/errors/sealed_vec_assign.fc",
        "error-golden fixture (#208)",
    ),
    (
        "crates/fastc/tests/errors/sealed_vec_literal.fc",
        "error-golden fixture (#208)",
    ),
    (
        "crates/fastc/tests/errors/closure_reassigned_capture.fc",
        "error-golden fixture (#192)",
    ),
    (
        "crates/fastc/tests/errors/contract_in_body.fc",
        "error-golden fixture (#96)",
    ),
    (
        "crates/fastc/tests/errors/match_non_exhaustive.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/match_wrong_arity.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/match_move_out_of_ref.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/match_opt_non_exhaustive.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/enum_recursive_by_value.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/struct_recursive_by_value.fc",
        "error-golden fixture (#425)",
    ),
    (
        "crates/fastc/tests/errors/variant_payload_as_value.fc",
        "error-golden fixture (RFC 0011)",
    ),
    (
        "crates/fastc/tests/errors/extern_fn_unsafe.fc",
        "error-golden fixture (#167)",
    ),
    (
        "crates/fastc/tests/errors/missing_struct_field.fc",
        "error-golden fixture (#191)",
    ),
    (
        "crates/fastc/tests/errors/parse_error.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/res_else_binding.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/res_wrong_pattern.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/test_fn_type_error.fc",
        "error-golden fixture (#190)",
    ),
    (
        "crates/fastc/tests/errors/type_mismatch.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/undefined_name.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/unsafe_required.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/extern_private_in_mod.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/reserved_unwrap.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/reserved_to_raw.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/reserved_own.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/module_header_trailing_text.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/untrusted_index.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/untrusted_branch.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/untrusted_generic.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/validator_no_ensures.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/untrusted_keyword_as_name.fc",
        "error-golden fixture (#326, RFC 0025)",
    ),
    (
        "crates/fastc/tests/errors/reserved_keyword_as_name.fc",
        "error-golden fixture (#326, RFC 0031)",
    ),
    (
        "crates/fastc/tests/errors/reserved_keyword_namespace.fc",
        "error-golden fixture (#326, RFC 0031)",
    ),
    (
        "crates/fastc/tests/errors/reserved_annotation.fc",
        "error-golden fixture (#326, RFC 0031)",
    ),
    (
        "crates/fastc/tests/errors/reserved_capability_name.fc",
        "error-golden fixture (#326, RFC 0031)",
    ),
    (
        "crates/fastc/tests/errors/reserved_handle_type.fc",
        "error-golden fixture (#326, RFC 0031)",
    ),
    (
        "crates/fastc/tests/errors/purity_prelude_io.fc",
        "error-golden fixture",
    ),
    (
        "crates/fastc/tests/errors/unknown_string_escape.fc",
        "error-golden fixture (#246)",
    ),
    (
        "crates/fastc/tests/errors/spec_call_recursive.fc",
        "error-golden fixture (#324)",
    ),
    (
        "crates/fastc/tests/errors/spec_call_impure.fc",
        "error-golden fixture (#324)",
    ),
    (
        "crates/fastc/tests/errors/spec_call_writes.fc",
        "error-golden fixture (#324)",
    ),
    (
        "crates/fastc/tests/errors/pred_annotated.fc",
        "error-golden fixture (#324)",
    ),
    (
        "crates/fastc/tests/errors/variadic_fastc_fn.fc",
        "error-golden fixture (#181)",
    ),
    (
        "crates/fastc/tests/errors/float_bit_cast_size.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/float_is_nan_int.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/float_keyword_as_name.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/float_literal_too_large.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/float_mixed_ieee.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/float_rem.fc",
        "error-golden fixture (#322, RFC 0020)",
    ),
    (
        "crates/fastc/tests/errors/variadic_struct_arg.fc",
        "error-golden fixture (#181)",
    ),
    (
        "crates/fastc/tests/errors/null_non_pointer.fc",
        "error-golden fixture (#176)",
    ),
    (
        "crates/fastc/tests/errors/example_malformed.fc",
        "error-golden fixture (#180)",
    ),
    (
        "crates/fastc/tests/errors/panics_never_callee.fc",
        "error-golden fixture (#179)",
    ),
    (
        "crates/fastc/tests/errors/stub_at_v3.fc",
        "golden diagnostic (#268): a `@stub` raised to V3 by `@verify(V3)` fails at every level",
    ),
    (
        "crates/fastc/tests/errors/stub_hides_no_failure.fc",
        "golden diagnostic (#268): a callee that is not `@panics(never)`, behind a stub",
    ),
    (
        "crates/fastc/tests/errors/v3_address_in_local.fc",
        "golden diagnostic (#271): a V3 function whose body the verifier does not model",
    ),
    (
        "crates/fastc/tests/errors/empty_case_label.fc",
        "error-golden fixture (#308)",
    ),
    (
        "crates/fastc/tests/errors/reserved_field_err.fc",
        "error-golden fixture (#308)",
    ),
    (
        "crates/fastc/tests/errors/reserved_param_opaque.fc",
        "error-golden fixture (#308)",
    ),
    (
        "crates/fastc/tests/errors/array_copy_wrong_length.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/array_literal_wrong_length.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/char_literal_surrogate.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/char_literal_too_big_for_u8.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/char_literal_two_characters.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/const_table_write.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/doc_comment_documents_nothing.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/sub_slice_escapes.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/sub_slice_of_const_table.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/sub_slice_signed_bound.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/sub_slice_through_ref.fc",
        "error-golden fixture (#292)",
    ),
    (
        "crates/fastc/tests/errors/view_kept_in_local.fc",
        "golden diagnostic (#270): a slice view of a vector kept in a local",
    ),
    (
        "crates/fastc/tests/errors/container_at_in_code.fc",
        "golden diagnostic (#270): `at` on a vector outside a contract clause",
    ),
    (
        "crates/fastc/tests/errors/export_checked_no_requires.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/export_checked_generic.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/export_checked_not_pub.fc",
        "error-golden fixture (RFC 0024 with #307)",
    ),
    (
        "crates/fastc/tests/errors/bit_cast_width.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/bit_cast_float.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/mul_hi_signed.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/become_not_call.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/become_signature.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/become_addr_local.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/become_pending_defer.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/become_ensures_unproven.fc",
        "error-golden fixture (RFC 0024)",
    ),
    (
        "crates/fastc/tests/errors/generic_enum_type_args.fc",
        "error-golden fixture (RFC 0011, generic enums)",
    ),
    (
        "crates/fastc/tests/errors/generic_enum_unit_needs_context.fc",
        "error-golden fixture (RFC 0011, generic enums)",
    ),
    (
        "crates/fastc/tests/errors/generic_enum_recursion_without_end.fc",
        "error-golden fixture (RFC 0011, generic enums)",
    ),
    (
        "crates/fastc/tests/errors/generic_enum_non_exhaustive.fc",
        "error-golden fixture (RFC 0011, generic enums)",
    ),
    (
        "crates/fastc/tests/errors/generic_struct_type_args.fc",
        "error-golden fixture (#422, generic structs)",
    ),
];

/// Regression programs for the bugs that used to break the invariant.
const REGRESSIONS: &[(&str, &str)] = &[
    (
        // RFC 0011: enums with payloads lower to tagged unions with
        // constructor functions; names that are C keywords or library
        // names are renamed; enums nest in structs, `opt`, `res`, `Vec`
        // and modules; `match` and `if let` lower to tag tests. #172's
        // program is the first line.
        "sum_types.fc",
        r#"
enum Message { Text(i32), Empty, }
enum double { int(i32), char(u8, u8), printf, }
struct Holder { m: Message, o: opt(Message), }
mod wire { pub enum Packet { Data(u32, bool), Ack(u32), Reset, } }
use wire::{Packet, Packet_Data, Packet_Ack, Packet_Reset};
enum Tree { Leaf(i64), Many(Vec[Tree]), }
@ensures(is(result, Message_Empty) || is(result, Message_Text))
fn pick(n: i32) -> Message {
    if (n > 0) { return Message_Text(n); }
    return Message_Empty;
}
fn code(d: double) -> i32 {
    match d {
        double_int(x) => { return x; }
        double_char(a, _) => { return cast(i32, a); }
        double_printf => { return 0; }
    }
}
fn sum(t: ref(Tree)) -> i64 {
    match t { Tree_Leaf(v) => { return v; } Tree_Many(_) => { return cast(i64, 0); } }
}
fn main() -> i32 {
    let m: Message = Message_Empty;
    discard(m);
    let h: Holder = Holder { m: pick(2), o: some(Message_Empty) };
    let r: res(Message, double) = err(double_printf);
    let total: i32 = 0;
    for (let i: i32 = 0; i < 4; i = (i + 1)) {
        match pick(i) {
            Message_Text(n) => { if (n == 3) { break; } total = (total + n); }
            Message_Empty => { continue; }
        }
    }
    if let Message_Text(n) = h.m { total = (total + n); }
    match r { ok(_) => { total = (total + 1); } err(e) => { total = (total + code(e)); } }
    let p: Packet = Packet_Data(cast(u32, 7), true);
    if (is(p, Packet_Reset) || is(p, Packet_Ack)) { return 1; }
    let t: Tree = Tree_Leaf(cast(i64, 1));
    discard(sum(addr(t)));
    let kids: Vec[Tree] = vec::new(Tree_Leaf(cast(i64, 0)));
    let many: Tree = Tree_Many(kids);
    match many { Tree_Many(v) => { vec::release(addrm(v)); } Tree_Leaf(_) => {} }
    return ((total - 5) + (code(double_char(cast(u8, 1), cast(u8, 2))) - 1));
}
"#,
    ),
    (
        // #422: generic structs read at their type arguments: a struct of
        // an owning instance moved once and released, a slice view
        // passed to a call whose generic result holds no reference, the
        // prelude's `Vec` returned from such a call, a trusted instance
        // passed as untrusted, and recursion through a pointer with the
        // parameters passed through or a closed argument.
        "generic_structs.fc",
        r#"
struct Box[T] { v: T, }
struct Pair[A, B] { a: A, b: B, }
struct Node[T] { v: T, next: opt(ref(Node[T])), }
struct Closed[T] { v: T, other: opt(ref(Closed[i32])), }
struct Point { x: i32, y: i32, }
fn total(s: slice(u8)) -> Box[i32] { return Box { v: cast(i32, s.len) }; }
fn copy_out(s: slice(u8)) -> Vec[u8] { let out: Vec[u8] = vec::new(cast(u8, 0)); return out; }
fn read(b: untrusted(Box[Point])) -> i32 { return 0; }
fn sum(p: Pair[i32, i64]) -> i64 { return cast(i64, p.a) + p.b; }
fn main() -> i32 {
    let v: Vec[u8] = vec::new(cast(u8, 0));
    vec::push(addrm(v), 7);
    let t: Box[i32] = total(vec::as_bytes(addrm(v)));
    let w: Vec[u8] = copy_out(vec::as_bytes(addrm(v)));
    vec::release(addrm(w));
    vec::release(addrm(v));
    let p: Box[Point] = Box { v: Point { x: 1, y: 2 } };
    let n: Node[i32] = Node { v: 1, next: none(ref(Node[i32])) };
    let c: Closed[u8] = Closed { v: cast(u8, 0), other: none(ref(Closed[i32])) };
    let s: Box[Str] = Box { v: str::from_cstr(cstr("ada")) };
    let s2: Box[Str] = s;
    str::dispose(addrm(s2.v));
    let q: Pair[i32, i64] = Pair { a: 1, b: cast(i64, 2) };
    return ((t.v + read(p) + n.v + cast(i32, sum(q))) - 5) + cast(i32, c.v);
}
"#,
    ),
    (
        // RFC 0011 (1.6, #292): generic enums lower to one tagged union
        // per instantiation, with deterministic mangled names, also for
        // an enum and variants named like C keywords, instances nested in
        // each other, in generic and plain structs, `opt` / `res` / `Vec`
        // and arrays, a module's enum (its variants imported with it) at
        // a module's struct, and a recursive instance through a `Vec`.
        "generic_enums.fc",
        r#"
enum double[T] { int(T), char(u8, u8), printf, }
enum Maybe[T] { Nothing, Just(T), }
enum Either[L, R] { Left(L), Right(R), }
enum Tree[T] { Leaf(T), Many(Vec[Tree[T]]), }
struct Box[T] { m: Maybe[T], n: i32, }
struct Plain { e: Either[u8, bool], o: opt(Maybe[i64]), }
mod geo {
    pub struct P { x: i32, }
    pub enum Shape[T] { At(T, P), Nowhere, }
    pub fn origin() -> Shape[i32] { return Shape_At(0, P { x: 0 }); }
}
use geo::{Shape};
fn code(d: double[i64]) -> i64 {
    match d {
        double_int(x) => { return x; }
        double_char(a, _) => { return cast(i64, a); }
        double_printf => { return cast(i64, 0); }
    }
}
fn depth(t: ref(Tree[u16])) -> i32 {
    match t { Tree_Leaf(_) => { return 1; } Tree_Many(_) => { return 2; } }
}
fn wrap[T](x: T) -> Maybe[T] { return Maybe_Just(x); }
fn main() -> i32 {
    let nested: Maybe[Maybe[i32]] = Maybe_Just(Maybe_Nothing);
    let b: Box[i32] = Box { m: Maybe_Just(2), n: 1 };
    let p: Plain = Plain { e: Either_Left(cast(u8, 3)), o: some(Maybe_Nothing) };
    let r: res(Maybe[u8], double[i64]) = err(double_printf);
    let xs: arr(Maybe[i32], 2) = [Maybe_Nothing, wrap(4)];
    let s: Shape[i32] = geo::origin();
    let t: Tree[u16] = Tree_Leaf(cast(u16, 9));
    let kids: Vec[Tree[u16]] = vec::new(Tree_Leaf(cast(u16, 0)));
    let many: Tree[u16] = Tree_Many(kids);
    let total: i32 = depth(addr(t)) + depth(addr(many));
    match many { Tree_Many(v) => { vec::release(addrm(v)); } Tree_Leaf(_) => {} }
    if (is(nested, Maybe_Just) && is(b.m, Maybe_Just) && is(p.e, Either_Left)) { total = total + 1; }
    match r { ok(_) => { total = total + 10; } err(e) => { total = total + cast(i32, code(e)); } }
    match at(xs, 1) { Maybe_Just(n) => { total = total + n; } Maybe_Nothing => {} }
    if let Shape_At(x, _) = s { total = total + x; }
    return (total - 8) + cast(i32, code(double_int(cast(i64, 0))));
}
"#,
    ),
    (
        // RFC 0022 (#292): array literals (initializer lists, element by
        // element when an element calls, `[0; N]`, `[v; N]` by a loop,
        // arrays of arrays), constant tables (`static T const`, passed by
        // value, a table in a table), sub-slices of arrays and slices
        // (with and without their check), character literals.
        "syntax_1_6.fc",
        r#"
const HEX: arr(u8, 4) = ['0', '1', '2', '3'];
const GRID: arr(arr(i16, 2), 2) = [[1, -2], [3, 4]];
const N: usize = 3;
const ROW: arr(u32, N) = [7; N];
const SAME: arr(u8, 4) = HEX;
struct Buf {
    data: arr(u8, 8),
    len: usize,
}
struct Ctr {
    n: i32,
}
fn next(c: mref(Ctr)) -> i32 {
    deref(c).n = deref(c).n + 1;
    return deref(c).n;
}
fn first(t: arr(u8, 4)) -> u8 {
    return at(t, 0);
}
fn total(s: slice(u8)) -> u32 {
    let t: u32 = 0;
    let i: usize = 0;
    while i < s.len {
        t += cast(u32, at(s, i));
        i += 1;
    }
    return t;
}
@requires(n <= s.len)
fn head(s: slice(u8), n: usize) -> u32 {
    return total(at(s, 0..n));
}
fn main() -> i32 {
    let c = Ctr { n: 0 };
    let a = [next(addrm(c)), next(addrm(c)), 3];
    let z: arr(u64, 16) = [0; 16];
    let v: arr(i64, 5) = [cast(i64, next(addrm(c))); 5];
    let nested = [[1, 2], [3, 4], [5, 6]];
    let b = Buf { data: ['a', 'b', 'c', 0, 0, 0, 0, 0], len: 3 };
    let text = bytes("hello");
    let i: usize = 1;
    let s = at(b.data, 0..b.len);
    let t = at(text, i..text.len);
    if (first(HEX) != '0') || (first(SAME) != '0') {
        return 1;
    }
    if (at(at(GRID, 0), 1) != -2) || (at(ROW, 2) != 7) {
        return 2;
    }
    if (total(s) != 294) || (head(t, 2) != 209) {
        return 3;
    }
    if (at(z, 15) != 0) || (at(v, 4) != 3) || (at(at(nested, 2), 1) != 6) {
        return 4;
    }
    let ch: u32 = '\u{1F600}';
    return ((at(a, 0) + at(a, 1) + at(a, 2)) - 6) + cast(i32, ch - 128512);
}
"#,
    ),
    (
        // RFC 0024: `mul_hi` and `bit_cast` at every width, the saturating
        // functions, a self tail call (a jump, so every compiler builds
        // it) and an `@export_checked` entry point with its header
        // comment. A tail call to another function needs `musttail`,
        // which MSVC and GCC before 15 lack; tests/library_boundaries.rs
        // covers it.
        "library_boundaries.fc",
        r#"
@export_checked
@requires(len <= 1048576)
pub fn decode(len: usize) -> usize {
    return len % 7;
}
@requires(n <= 1000000)
fn count(n: u32, acc: u64) -> u64 {
    if (n == 0) {
        return acc;
    }
    become count(n - 1, acc + 1);
}
fn tick(n: u32) -> void {
    if (n == 0) {
        return;
    }
    become tick(n - 1);
}
fn main() -> i32 {
    let a: u8 = mul_hi(cast(u8, 200), cast(u8, 200));
    let b: u16 = mul_hi(cast(u16, 60000), cast(u16, 60000));
    let c: u32 = mul_hi(cast(u32, 4000000000), cast(u32, 4000000000));
    let d: u64 = mul_hi(cast(u64, 18446744073709551615), cast(u64, 3));
    let e: i8 = bit_cast(i8, cast(u8, 255));
    let f: i16 = bit_cast(i16, cast(u16, 65535));
    let g: i32 = bit_cast(i32, cast(u32, 4294967295));
    let h: i64 = bit_cast(i64, cast(u64, 18446744073709551615));
    let i: u64 = bit_cast(u64, h);
    let j: u32 = math::add_sat_u32(c, c);
    let k: i64 = math::sub_sat_i64(h, cast(i64, 9223372036854775807));
    let l: u8 = math::mul_sat_u8(a, a);
    tick(1000);
    if (count(1000, cast(u64, 0)) != cast(u64, 1000)) {
        return 1;
    }
    if ((cast(i16, e) != f) || (g != cast(i32, -1))) {
        return 2;
    }
    discard(b);
    discard(d);
    discard(i);
    discard(j);
    discard(k);
    discard(l);
    return cast(i32, decode(3));
}
"#,
    ),
    (
        // Issue #206: a u64 literal above INT64_MAX needs a `ULL` suffix,
        // and INT64_MIN has no C literal; in code, in a cast, in a
        // constant and in a contract.
        "u64_literals.fc",
        r#"
const K: u64 = 18446744073709551615;
const HALF: u64 = 9223372036854775808;
const M: i64 = -9223372036854775807 - 1;
@requires(x <= 18446744073709551615)
@ensures(result >= 9223372036854775808)
fn big(x: u64) -> u64 {
    return cast(u64, 18446744073709551615);
}
fn main() -> i32 {
    let a: u64 = big(cast(u64, 9223372036854775808));
    if (a != K) {
        return 1;
    }
    if (HALF < cast(u64, 1)) {
        return 2;
    }
    if (M > cast(i64, 0)) {
        return 3;
    }
    return 0;
}
"#,
    ),
    (
        // RFC 0023 (#324): calls in contracts, `@assert` and `@invariant`
        // to predicates and pure functions, a predicate with a quantifier
        // called from code, and one in a module, through the header too.
        "spec_calls.fc",
        r#"
pub pred in_range(x: u32, lo: u32, hi: u32) = (x >= lo) && (x <= hi);
pred all_pos(s: slice(i32)) = forall(i in 0..s.len, at(s, i) > 0);

mod util {
    pub pred small(x: u64) = x < cast(u64, 18446744073709551615);
}

@purity(pure)
@requires(d != 0)
fn quot(x: i32, d: i32) -> i32 {
    if (x < 0) {
        return 0;
    }
    return x / d;
}

@requires(in_range(cp, 0, 1114111))
@requires(util::small(cast(u64, cp)))
@ensures(in_range(result, 0, 1114111))
pub fn keep(cp: u32) -> u32 {
    @assert(quot(cast(i32, cp), 1) >= 0);
    return cp;
}

@requires(all_pos(s))
fn count(s: slice(i32)) -> usize {
    let n: usize = cast(usize, 0);
    @invariant(all_pos(s))
    while (n < s.len) {
        n = n + cast(usize, 1);
    }
    return n;
}

fn main() -> i32 {
    let r: u32 = keep(65);
    if (in_range(r, 0, 100)) {
        return 0;
    }
    return 1;
}
"#,
    ),
    (
        // Issues #181 and #176: variadic externs, with every promotable
        // argument type cast to the C type it is passed as (checked by
        // -Wformat against a literal format), a variadic extern fastC
        // prototypes itself, and `null(T)` of several raw pointer types
        // in code and contracts.
        "variadic_and_null.fc",
        r#"
opaque FILE;
struct P { x: i32, }
extern "C" {
    unsafe fn printf(fmt: raw(u8), ...) -> i32;
    unsafe fn snprintf(buf: rawm(u8), n: usize, fmt: raw(u8), ...) -> i32;
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn fc_test_log(level: i32, fmt: raw(u8), ...) -> void;
}
mod m {
    extern "C" {
        unsafe fn fprintf(f: rawm(FILE), fmt: raw(u8), ...) -> i32;
    }
    pub fn to(f: rawm(FILE), n: i64) -> i32 {
        if (f == null(rawm(FILE))) { return 0; }
        unsafe { return fprintf(f, cstr("%lld
"), n); }
    }
}
@requires(p != null(raw(u8)))
@ensures(result != null(rawm(P)))
fn keep(p: raw(u8), q: rawm(P)) -> rawm(P) { return q; }
fn main() -> i32 {
    let a: i8 = cast(i8, -1);
    let b: i16 = cast(i16, -2);
    let c: i32 = -3;
    let d: i64 = cast(i64, -4);
    let e: u8 = cast(u8, 5);
    let f: u16 = cast(u16, 6);
    let g: u32 = cast(u32, 7);
    let h: u64 = cast(u64, 8);
    let i: usize = cast(usize, 9);
    let j: isize = cast(isize, -10);
    let k: f32 = cast(f32, 1.5);
    let l: f64 = 2.5;
    let t: bool = true;
    let s: raw(u8) = cstr("s");
    let w: rawm(u8) = null(rawm(u8));
    let p: P = P { x: 1 };
    let buf: slice(u8) = bytes("................");
    let none_p: raw(i32) = null(raw(i32));
    let none_pp: rawm(raw(u8)) = null(rawm(raw(u8)));
    let pm: rawm(P) = null(rawm(P));
    unsafe {
        // A raw pointer made from a reference needs `unsafe` (1.5).
        let pp: raw(P) = cast(raw(P), addr(p));
        let out: rawm(u8) = cast(rawm(u8), addrm(at(buf, cast(usize, 0))));
        pm = cast(rawm(P), addrm(p));
        discard(printf(cstr("%d %d %d %lld %d %d %u %llu %zu %td %f %f %d %s %p %p %p %p
"),
            a, b, c, d, e, f, g, h, i, j, k, l, t, s, cast(rawm(i32), w), pp, none_p, none_pp));
        discard(snprintf(out, buf.len, cstr("%s=%d"), cstr("x"), p.x));
        discard(printf(cstr("no arguments
")));
        let fp: rawm(FILE) = fopen(cstr("/nonexistent"), cstr("rb"));
        discard(m::to(fp, d));
        if (fp != null(rawm(FILE))) { return 1; }
    }
    let q: rawm(P) = keep(cstr("k"), pm);
    if (q == null(rawm(P))) { return 2; }
    return 0;
}
"#,
    ),
    (
        // Issue #175: a C `char **` parameter (strtoll's endptr) declared
        // `mref(rawm(u8))` / `rawm(rawm(u8))`, and a `const char **`
        // declared `rawm(raw(u8))`, are passed as `char` pointers.
        "char_ptr_ptr_args.fc",
        r#"
extern "C" {
    unsafe fn strtoll(s: rawm(u8), endp: mref(rawm(u8)), base: i32) -> i64;
    unsafe fn strtoull(s: raw(u8), endp: rawm(rawm(u8)), base: i32) -> u64;
    unsafe fn strtod(s: rawm(u8), endp: rawm(rawm(u8))) -> f64;
}
mod wrapped {
    extern "C" {
        unsafe fn strtol(s: rawm(u8), endp: mref(rawm(u8)), base: i32) -> i64;
    }
    pub fn parse(buf: rawm(u8)) -> i64 {
        let end: rawm(u8) = buf;
        unsafe {
            return strtol(buf, addrm(end), 10);
        }
    }
}
fn main() -> i32 {
    let s: Str = str::from_cstr(cstr("123x"));
    let buf: rawm(u8) = s.data.data;
    let end: rawm(u8) = buf;
    let v: i64 = cast(i64, 0);
    let u: u64 = cast(u64, 0);
    let d: f64 = 0.0;
    unsafe {
        v = strtoll(buf, addrm(end), 10);
        u = strtoull(cstr("7"), cast(rawm(rawm(u8)), addrm(end)), 10);
        d = strtod(buf, cast(rawm(rawm(u8)), addrm(end)));
    }
    discard(u);
    discard(d);
    discard(wrapped::parse(buf));
    str::dispose(addrm(s));
    return cast(i32, v);
}
"#,
    ),
    (
        // Issues #170 and #195: header values with trailing spaces only,
        // and a pure function calling pure prelude code.
        "headers_and_purity.fc",
        "mod alpha {\n    //! @module = \"alpha\"   \n    //! @owns = \"a\"\n    //! @arch = \"core\"\n    //! @depends = \"\"\n    //! @threading = \"single\"\n    //! @invariants = \"ok\"\n    pub fn one() -> i32 { return 1; }\n}\n@purity(pure)\nfn f(x: i32) -> i32 { return (math::abs_i32(x) + alpha::one()); }\nfn main() -> i32 { return (f(0) - 1); }\n",
    ),
    (
        // Issue #57: user functions/types named like C library symbols.
        "libc_names.fc",
        r#"
fn div(a: i32, b: i32) -> i32 { return (a / b); }
fn pow(base: i32, e: i32) -> i32 { return (base * e); }
fn read() -> i32 { return 1; }
fn printf() -> i32 { return 2; }
fn abs(x: i32) -> i32 { if (x < 0) { return (0 - x); } return x; }
fn fc_trap() -> i32 { return 3; }
struct stat { x: i32, }
enum FILE_KIND { A, B, }
// macOS / BSD libc only: renamed on every host, so this also compiles
// where the headers declare them.
fn heapsort(x: i32) -> i32 { return x; }
fn fls(x: i32) -> i32 { return x; }
struct strnstr { x: i32, }
fn main() -> i32 {
    let s: stat = stat { x: 1 };
    let k: FILE_KIND = FILE_KIND_A;
    let t: strnstr = strnstr { x: heapsort(fls(0)) };
    discard(k);
    return ((div(4, 2) + pow(2, 3)) + ((read() + printf()) + ((abs(s.x) + fc_trap()) + t.x)));
}
"#,
    ),
    (
        // Issue #227: names the runtime's later includes (fcntl.h, dirent.h,
        // spawn.h, sys/wait.h, sys/random.h), the Win32 / Winsock functions
        // it declares, the MSVC CRT, macOS (Mach) and musl own, gnu-mode
        // predefined macros (`unix`, `linux`) and a leading underscore, as
        // functions, types, locals and fields. `tests/c_names_audit.rs`
        // checks every header name; this is the end-to-end program.
        "libc_names_227.fc",
        r#"
struct dirent { d_ino: i32, O_RDONLY: i32, PAGE_SIZE: i32, }
struct DIR { AF_LINK: i32, }
enum idtype_t { P_ONE, P_TWO, }
fn open(path: i32, flags: i32) -> i32 { return (path + flags); }
fn opendir() -> i32 { return 1; }
fn waitpid(pid: i32) -> i32 { return pid; }
fn posix_spawn() -> i32 { return 2; }
fn getrandom() -> i32 { return 3; }
fn closesocket(s: i32) -> i32 { return s; }
fn WSAStartup() -> i32 { return 4; }
fn GetLastError() -> i32 { return 5; }
fn CloseHandle() -> i32 { return 6; }
fn unix() -> i32 { return 7; }
fn linux() -> i32 { return 8; }
fn _exit(code: i32) -> i32 { return code; }
fn strcpy_s() -> i32 { return 9; }
fn mach_msg_type_number_t() -> i32 { return 10; }
fn rlimit() -> i32 { return 11; }
fn main() -> i32 {
    let O_CREAT: i32 = 1;
    let AF_LINK: i32 = 2;
    let PAGE_SIZE: i32 = 3;
    let WIN32: i32 = 4;
    let d: dirent = dirent { d_ino: O_CREAT, O_RDONLY: AF_LINK, PAGE_SIZE: PAGE_SIZE };
    let x: DIR = DIR { AF_LINK: WIN32 };
    let k: idtype_t = idtype_t_P_ONE;
    discard(k);
    let a: i32 = ((open(d.d_ino, d.O_RDONLY) + opendir()) + (waitpid(d.PAGE_SIZE) + posix_spawn()));
    let b: i32 = ((getrandom() + closesocket(x.AF_LINK)) + (WSAStartup() + GetLastError()));
    let c: i32 = ((CloseHandle() + unix()) + (linux() + _exit(0)));
    let e: i32 = ((strcpy_s() + mach_msg_type_number_t()) + rlimit());
    return ((a + b) + (c + e));
}
"#,
    ),
    (
        // Locals, params and fields named like C keywords and macros.
        "c_keywords_and_macros.fc",
        r#"
struct P { errno: i32, EOF: i32, int: i32, }
fn f(errno: i32, stdin: i32, double: i32) -> i32 { return ((errno + stdin) + double); }
fn main() -> i32 {
    let EOF: i32 = 1;
    let NULL: i32 = 2;
    let auto: i32 = 3;
    let fc_alloc: i32 = 4;
    let p: P = P { errno: EOF, EOF: NULL, int: auto };
    return (f(p.errno, p.EOF, p.int) + fc_alloc);
}
"#,
    ),
    (
        // Consts: top level, in a mod, referencing each other, in
        // expressions, `case` labels and array sizes, unused, strings.
        "consts.fc",
        r#"
const KB: i32 = 1024;
const MB: i32 = (KB * KB);
const N: usize = 4;
const UNUSED: i64 = 7;
const GREETING: raw(u8) = cstr("héllo ??= \"q\"");
const EOF: i32 = 9;
mod m {
    const INNER: i32 = (KB + 1);
    pub fn get() -> i32 { return INNER; }
}
fn takes(a: arr(i32, N)) -> i32 { discard(a); return 0; }
fn main() -> i32 {
    let p: raw(u8) = GREETING;
    discard(p);
    let x: i32 = (MB / KB);
    switch (x) {
        case KB: { return m::get(); }
        default: { return EOF; }
    }
}
"#,
    ),
    (
        // opt/res instantiations: user structs and enums as payloads,
        // nesting, pointers, and `some(...)` of an untracked expression.
        "generics.fc",
        r#"
struct Point { x: i32, y: i32, }
enum E { A, B, }
struct Holder { p: opt(Point), r: res(i32, E), }
fn f(p: Point) -> opt(Point) { return some(p); }
fn g(r: res(i32, E)) -> res(i32, E) { return r; }
fn first(h: Holder) -> opt(i32) {
    if let p = unwrap_checked(h.p) { return some(p.x); }
    return none(i32);
}
fn twice(o: opt(i32)) -> opt(i32) {
    if let v = unwrap_checked(o) { return some((v * 2)); }
    return none(i32);
}
fn main() -> i32 {
    let o: opt(Point) = f(Point { x: 1, y: 2 });
    let pp: opt(raw(i32)) = none(raw(i32));
    let nested: opt(opt(i32)) = some(some(3));
    let q: opt(res(i32, E)) = none(res(i32, E));
    let s: slice(u8) = bytes("ab");
    discard(o); discard(pp); discard(nested); discard(q); discard(s);
    discard(twice(some(1)));
    discard(ok(5)); discard(err(3));
    return 0;
}
"#,
    ),
    (
        // Unused locals and exhaustive switches that fall off the end.
        "fallthrough_and_unused.fc",
        r#"
enum Light { Red, Green, }
fn secs(l: Light) -> i32 {
    switch (l) {
        case Light_Red: { return 30; }
        case Light_Green: { return 25; }
    }
}
fn main() -> i32 {
    let _t: i32 = secs(Light_Red);
    let unused: i32 = 5;
    let set_only: i32 = 0;
    set_only = 1;
    if ((unused == 5)) { return 0; }
    return 0;
}
"#,
    ),
    (
        // FFI: a third-party library (prototypes + opaque handle) and
        // libc functions declared with fastC's byte-pointer types.
        "ffi.fc",
        r#"
opaque LibHandle;
opaque FILE;
extern "C" {
    struct Pt { x: f64, y: f64, }
    unsafe fn lib_open(name: raw(u8)) -> rawm(LibHandle);
    unsafe fn lib_close(h: rawm(LibHandle)) -> i32;
    unsafe fn pt_len(p: raw(Pt)) -> f64;
    unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
    unsafe fn fclose(f: rawm(FILE)) -> i32;
    unsafe fn strlen(s: raw(u8)) -> usize;
    unsafe fn getenv(name: raw(u8)) -> raw(u8);
}
fn main() -> i32 {
    let p: Pt = Pt { x: 1.0, y: 2.0 };
    unsafe {
        discard(pt_len(cast(raw(Pt), addr(p))));
        let h: rawm(LibHandle) = lib_open(cstr("x"));
        let f: rawm(FILE) = fopen(cstr("/tmp/x"), cstr("r"));
        let home: raw(u8) = getenv(cstr("HOME"));
        discard(home);
        discard(strlen(cstr("abc")));
        discard(fclose(f));
        return lib_close(h);
    }
}
"#,
    ),
    (
        // Issue #118: a user fn named like a prelude fn compiled to a
        // call to the prelude's (`str__byte_at(40, 2)`).
        "issue_118_prelude_name.fc",
        r#"
fn byte_at(s: i32, i: i32) -> i32 { return (s + i); }
fn len(x: i32) -> i32 { return x; }
fn main() -> i32 { return (byte_at(40, 2) + len(0)); }
"#,
    ),
    (
        // Issue #114: an unqualified call in a qualified call's
        // arguments, and a bare name only another module defines.
        "issue_114_args_scope.fc",
        r#"
mod enc64 {
    fn std_alphabet() -> i32 { return 64; }
    pub fn encode_radix(data: i32, alphabet: i32) -> i32 { return (data + alphabet); }
}
mod enc32 {
    fn std_alphabet() -> i32 { return 32; }
    pub fn encode(data: i32) -> i32 { return enc64::encode_radix(data, std_alphabet()); }
}
mod outer {
    mod inner { pub fn f() -> i32 { return 3; } }
    pub fn g() -> i32 { return inner::f(); }
}
fn main() -> i32 { return (enc32::encode(1) + outer::g()); }
"#,
    ),
    (
        // Enums, variants and `case` labels inside a module (the bare
        // names used to lower without the module prefix).
        "module_enum.fc",
        r#"
mod m {
    enum Color { Red, Green, }
    pub fn col() -> Color { return Color_Green; }
    pub fn code(c: Color) -> i32 {
        switch (c) {
            case Color_Red: { return 1; }
            case Color_Green: { return 2; }
        }
    }
}
fn main() -> i32 { return m::code(m::col()); }
"#,
    ),
    (
        // Issue #115: a method call on an `if let` binding was mangled
        // from the variable's name (`v_eq(...)`, `p_get(...)`).
        "issue_115_if_let_methods.fc",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
    fn me(self: ref(Self)) -> opt(P) { return some(P { x: deref(self).x }); }
}
fn mk() -> opt(P) { return some(P { x: 7 }); }
fn wrap[T](x: T) -> opt(T) { return some(x); }
fn main() -> i32 {
    let a: i32 = 3;
    if let v = unwrap_checked(some(a)) {
        if (v.eq(addr(a))) { discard(v); }
    }
    if let p = unwrap_checked(mk()) {
        if let q = unwrap_checked(p.me()) {
            if let r = unwrap_checked(wrap(q)) { return r.get(); }
        }
        return p.get();
    }
    return 0;
}
"#,
    ),
    (
        // A function-pointer type mentioning a struct was typedef'd
        // before the struct's name existed.
        "fn_ptr_struct_return.fc",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
}
fn mk(x: i32) -> P { return P { x: x }; }
fn main() -> i32 {
    let f: fn(i32) -> P = mk;
    let p: P = f(4);
    return p.get();
}
"#,
    ),
    (
        // Issue #126: field access through `ref`/`mref` emitted `v.len`
        // for `v: ref(Vec[u8])` instead of `(*v).len`, in bodies and in
        // contracts, through nested fields, call results, generic
        // structs, `if let` bindings and method receivers.
        "field_through_ref.fc",
        r#"
struct P { x: i32, y: i32, }
struct Pair[T] { first: T, second: T, }
struct Holder { a: arr(i32, 4), p: P, q: ref(P), }
impl P {
    fn getx(self: ref(Self)) -> i32 { return self.x; }
    fn sety(self: mref(Self), v: i32) -> void { self.y = v; }
}
@requires(v.len > 0)
@ensures(result == v.len)
fn len_of(v: ref(Vec[u8])) -> usize { return v.len; }
fn cap_of(v: mref(Vec[u8])) -> usize { return v.cap; }
fn first[T](p: ref(Pair[T])) -> T { return p.first; }
fn pick(a: ref(P), b: ref(P)) -> ref(P) { return a; }
fn via_call(a: ref(P)) -> i32 { return pick(a, a).x; }
fn put(h: mref(Holder)) -> void { at(h.a, cast(usize, 0)) = 5; h.p.x = 2; }
@requires(h.p.x > 0)
@ensures(result == h.q.y)
fn hy(h: ref(Holder)) -> i32 { return h.q.y; }
fn opt_ref(o: opt(ref(P))) -> i32 {
    if let r = unwrap_checked(o) { return r.x; }
    return 0;
}
fn main() -> i32 {
    let p: P = P { x: 1, y: 2 };
    let pr: Pair[i32] = Pair { first: 1, second: 2 };
    let l: ref(P) = addr(p);
    let a: i32 = l.x;
    let s: i32 = (first(addr(pr)) + p.getx());
    let t: i32 = (a + via_call(addr(p)));
    return (s + (t + opt_ref(some(addr(p)))));
}
"#,
    ),
    (
        // A struct declared inside a `mod` with a generic field type
        // (`Vec[u32]`): struct monomorphization skipped module structs,
        // so the field was emitted as `void v;`.
        "module_struct_generic_field.fc",
        r#"
mod m {
    pub struct S { v: Vec[u32], n: usize, }
    pub struct Pair[T] { a: T, b: T, }
    pub struct Q { p: Pair[i32], }
    pub fn mk() -> S { return S { v: vec::new(cast(u32, 0)), n: cast(usize, 1) }; }
    pub fn q() -> Q { return Q { p: Pair { a: 1, b: 2 } }; }
    mod inner {
        pub struct T { w: Vec[u8], }
        pub fn mk() -> T { return T { w: vec::new(cast(u8, 0)) }; }
    }
}
use m::S;
use m::Q;
use m::inner::T;
fn main() -> i32 {
    let s: S = m::mk();
    vec::push(addrm(s.v), cast(u32, 7));
    let t: T = m::inner::mk();
    let q: Q = m::q();
    return ((cast(i32, s.n) + cast(i32, t.w.len)) + q.p.b);
}
"#,
    ),
    (
        // Issue #137: `if let x = unwrap_checked(r)` on a `res` read
        // `.has_value` / `.value`, which a `res` struct doesn't have; and
        // every form of `res` / `opt` inspection, over struct, generic,
        // module and nested payloads.
        "res_inspection.fc",
        r#"
enum E { Bad, Worse, }
struct P { x: i32, }
mod m {
    pub enum Err2 { Oops, }
    pub fn get(n: i32) -> res(Vec[u8], Err2) {
        if (n < 0) { return err(Err2_Oops); }
        return ok(vec::new(cast(u8, 0)));
    }
}
pub fn point(n: i32) -> res(P, E) {
    if (n < 0) { return err(E_Bad); }
    return ok(P { x: n });
}
pub fn maybe(n: i32) -> opt(P) {
    if (n < 0) { return none(P); }
    return some(P { x: n });
}
fn nested(n: i32) -> opt(res(i32, E)) {
    if (n < 0) { return none(res(i32, E)); }
    if (n == 0) { return some(err(E_Worse)); }
    return some(ok(n));
}
fn main() -> i32 {
    let total: i32 = 0;
    if let p = unwrap_checked(point(1)) { total = total + p.x; }
    if let ok(q) = point(2) { total = total + q.x; } else err(e) { return 1; }
    if let err(e2) = point(-1) { total = total + 1; } else ok(q2) { total = total + q2.x; }
    if let some(r) = maybe(3) { total = total + r.x; }
    if let ok(v) = m::get(1) { vec::release(addrm(v)); }
    if let some(inner) = nested(4) {
        if let ok(k) = inner { total = total + k; }
    }
    let fallback: P = unwrap_or(maybe(-1), P { x: 5 });
    total = total + fallback.x;
    if (is_ok(point(0)) && is_err(m::get(-1))) { total = total + 1; }
    if (is_some(maybe(0)) || is_none(nested(-1))) { total = total + 1; }
    return total;
}
"#,
    ),
    (
        // Issue #151: a generic struct literal whose type argument is
        // fixed only by a non-literal field (a parameter, a local, a
        // call, a method call) emitted `Box_void`. Mono now takes the
        // type the context expects (return, `let`, assignment, argument,
        // enclosing literal, `some`) or the field values' types.
        "generic_struct_literal_inference.fc",
        r#"
struct Box[T] { w: T, extra: i32, }
struct Pair[A, B] { a: A, b: B, }
struct Outer { inner: Box[i64], n: i32, }
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i64 { return cast(i64, self.x); }
}
mod m {
    pub struct G[T] { v: T, }
    pub fn mk(x: u16) -> G[u16] { return G { v: x }; }
}
use m::G;
fn get() -> i64 { return cast(i64, 3); }
fn take(b: Box[u8]) -> i32 { return cast(i32, b.w); }
fn from_param(x: i64) -> Box[i64] { return Box { w: x, extra: 7 }; }
fn from_local() -> Box[u32] {
    let y: u32 = cast(u32, 2);
    let b: Box[u32] = Box { w: y, extra: 1 };
    return b;
}
fn from_call() -> Box[i64] { return Box { w: get(), extra: 7 }; }
fn generic[T](x: T) -> Box[T] { return Box { w: x, extra: 1 }; }
fn nested(x: i64, f: f32) -> opt(Pair[Box[i64], f32]) {
    return some(Pair { a: Box { w: x, extra: 0 }, b: f });
}
fn in_field(x: i64) -> Outer { return Outer { inner: Box { w: x, extra: 2 }, n: 1 }; }
fn as_arg(c: u8) -> i32 { return take(Box { w: c, extra: 0 }); }
fn method(p: ref(P)) -> i64 { let b: Box[i64] = Box { w: p.get(), extra: 0 }; return b.w; }
fn no_context(x: i64) -> i64 { return (Box { w: x, extra: 0 }).w; }
fn literals() -> i32 { return (Box { w: (1 + 2), extra: 0 }).w; }
fn text() -> u8 { let s: slice(u8) = (Box { w: bytes("hi"), extra: 0 }).w; return at(s, cast(usize, 0)); }
fn assign(x: i64) -> i64 {
    let b: Box[i64] = from_param(x);
    b = Box { w: (x + cast(i64, 1)), extra: 0 };
    return b.w;
}
fn main() -> i32 {
    let b: Box[i64] = from_param(cast(i64, 1));
    let g: Box[i16] = generic(cast(i16, 4));
    let p: P = P { x: 5 };
    let o: Outer = in_field(cast(i64, 6));
    let n: opt(Pair[Box[i64], f32]) = nested(cast(i64, 8), cast(f32, 1.0));
    let mg: G[u16] = m::mk(cast(u16, 9));
    let t: i64 = ((b.w + from_call().w) + (cast(i64, from_local().w) + cast(i64, g.w)));
    let u: i64 = ((method(addr(p)) + o.inner.w) + (no_context(cast(i64, 10)) + assign(cast(i64, 11))));
    let v: i32 = ((as_arg(cast(u8, 12)) + cast(i32, mg.v)) + (literals() + cast(i32, text())));
    if let q = unwrap_checked(n) { return cast(i32, ((t + u) + (cast(i64, v) + q.a.w))); }
    return 0;
}
"#,
    ),
    (
        // Issue #151 with #144's constructor inference: `ok`/`err`/`some`
        // in a generic struct literal's field take their type from the
        // type the context gives the literal.
        "generic_struct_literal_constructors.fc",
        r#"
enum E { Bad, Worse, }
struct Box[T] { w: T, extra: i32, }
struct Two[A, B] { a: A, b: B, }
fn mk(x: i64) -> Box[res(i64, E)] { return Box { w: ok(x), extra: 1 }; }
fn bad() -> Box[res(i64, E)] { return Box { w: err(E_Worse), extra: 2 }; }
fn maybe(x: u8) -> Box[opt(u8)] {
    if (x > cast(u8, 3)) { return Box { w: some(x), extra: 0 }; }
    return Box { w: none(u8), extra: 0 };
}
fn two(x: i64) -> Two[opt(i64), res(u16, E)] { return Two { a: some(x), b: err(E_Bad) }; }
fn main() -> i32 {
    let b: Box[res(i64, E)] = mk(cast(i64, 4));
    let c: Box[res(i64, E)] = bad();
    let l: Box[opt(i32)] = Box { w: some(5), extra: 0 };
    let r: Box[res(i32, E)] = Box { w: err(E_Bad), extra: 0 };
    let t: Two[opt(i64), res(u16, E)] = two(cast(i64, 7));
    let total: i64 = unwrap_or(b.w, cast(i64, 0));
    if let err(e) = c.w { total = (total + cast(i64, 10)); }
    total = (total + cast(i64, unwrap_or(l.w, 0)));
    if (is_err(r.w)) { total = (total + cast(i64, 100)); }
    total = (total + cast(i64, unwrap_or(maybe(cast(u8, 9)).w, cast(u8, 0))));
    total = (total + unwrap_or(t.a, cast(i64, 0)));
    if (is_err(t.b)) { total = (total + cast(i64, 1000)); }
    return cast(i32, total);
}
"#,
    ),
    (
        // Issue #153: `ref(arr(T, N))` lowered to `const int32_t[4]* a`.
        // Pointers to arrays now use C's declarator syntax everywhere
        // (parameters, returns, locals, fields, fn-pointer types, slice
        // elements); arrays of arrays, and arrays copied by `let`,
        // assignment, parameter passing or a struct literal (`memmove`).
        "ref_to_array.fc",
        r#"
struct H { a: arr(i32, 4), m: arr(arr(i32, 3), 2), n: i32, }
struct R { p: ref(arr(i32, 4)), q: mref(arr(arr(i32, 3), 2)), }
fn sum(a: ref(arr(i32, 4))) -> i32 {
    return (at(deref(a), cast(usize, 0)) + at(deref(a), cast(usize, 3)));
}
fn set(a: mref(arr(i32, 4)), i: usize, v: i32) -> void { at(deref(a), i) = v; }
fn fill(a: mref(arr(i32, 4)), b: ref(arr(i32, 4))) -> void { deref(a) = deref(b); }
fn row(h: ref(H), i: usize) -> ref(arr(i32, 3)) { return addr(at(h.m, i)); }
fn rowm(h: mref(H)) -> mref(arr(i32, 3)) { return addrm(at(h.m, cast(usize, 1))); }
fn grid(g: ref(arr(arr(i32, 3), 2))) -> i32 {
    return at(at(deref(g), cast(usize, 1)), cast(usize, 2));
}
fn byval(a: arr(i32, 4)) -> i32 { at(a, cast(usize, 0)) = 100; return sum(addr(a)); }
fn mk(a: arr(i32, 4), m: arr(arr(i32, 3), 2)) -> H { return H { a: a, m: m, n: 1 }; }
fn via(r: ref(R)) -> i32 { return sum(r.p); }
fn apply(f: fn(ref(arr(i32, 4))) -> i32, a: ref(arr(i32, 4))) -> i32 { return f(a); }
fn rows(s: slice(arr(i32, 3))) -> i32 { return at(at(s, cast(usize, 0)), cast(usize, 1)); }
fn raw_arr(p: raw(arr(i32, 4))) -> i32 { unsafe { return at(deref(p), cast(usize, 0)); } }
fn main() -> i32 {
    let r: i32 = 0;
    unsafe {
        let p: rawm(u8) = mem::alloc(cast(usize, 64));
        let q: rawm(H) = cast(rawm(H), p);
        let h: mref(H) = addrm(deref(q));
        let i: usize = cast(usize, 0);
        while (i < cast(usize, 4)) {
            set(addrm(h.a), i, (cast(i32, i) + 1));
            i = (i + cast(usize, 1));
        }
        at(deref(rowm(h)), cast(usize, 2)) = 7;
        at(at(h.m, cast(usize, 0)), cast(usize, 0)) = 5;
        let copy: arr(i32, 4) = h.a;
        let before: i32 = sum(addr(copy));
        let changed: i32 = byval(copy);
        let after: i32 = sum(addr(copy));
        let h2: H = mk(copy, h.m);
        fill(addrm(h2.a), addr(h.a));
        let rr: R = R { p: addr(h2.a), q: addrm(h2.m) };
        let x: i32 = (grid(addr(h2.m)) + at(deref(row(addr(h2), cast(usize, 0))), cast(usize, 0)));
        let y: i32 = ((via(addr(rr)) + apply(sum, addr(copy))) + raw_arr(cast(raw(arr(i32, 4)), addr(copy))));
        r = (((before * 1000000) + (changed * 10000)) + ((after * 100) + (x + y)));
        mem::free_bytes(p);
    }
    return r;
}
"#,
    ),
    (
        // A `const` passed to a generic fixed `T` to a type named after
        // the constant (`Vec_K`), found by the soundness harness's `Vec`
        // statements (#197).
        "const_type_argument.fc",
        r#"
const K: u64 = 5;
mod m { pub const J: i16 = 3; }
struct Box[T] { w: T, extra: i32, }
fn id[T](x: T) -> T { return x; }
fn main() -> i32 {
    let v: Vec[u64] = vec::new(K);
    vec::push(addrm(v), K);
    let b: Box[i16] = Box { w: m::J, extra: 1 };
    let c: i16 = id(m::J);
    return cast(i32, ((vec::get(addr(v), cast(usize, 0)) + cast(u64, c)) + cast(u64, b.w)));
}
"#,
    ),
    (
        // Issue #308 (1): a `return` in several cases of a `switch` in a
        // function with an `@ensures` declared `__ensures_result` once per
        // case in the switch's one scope; a `let` directly under a label
        // is not C11 either. Two returns on one line, too.
        "ensures_switch_returns.fc",
        r#"
@ensures(result >= 0)
fn pick(k: i32) -> i32 {
    switch (k) {
        case 1: return 10;
        case 2:
            let t: i32 = 20;
            return t;
        case 3:
            let u: i32 = 30;
            return u;
        default: return 0;
    }
}
@ensures(result > 0)
fn two(c: bool) -> i32 {
    if (c) { return 1; } return 2;
}
fn main() -> i32 {
    return ((pick(2) + two(false)) - 22);
}
"#,
    ),
    (
        // Issue #308 (2): `result` as an `at(...)` index in an `@ensures`.
        "ensures_result_index.fc",
        r#"
@requires(ends.len > 3)
@ensures(result < ends.len)
@ensures(at(ends, result) >= 0)
fn idx(ends: slice(i32)) -> usize {
    return cast(usize, 1);
}
fn main() -> i32 {
    return 0;
}
"#,
    ),
    (
        // Issue #425: a struct that refers to itself through an
        // indirection has a finite size and is accepted: an arena index
        // (`opt(usize)`), a `Vec`, a raw pointer, a reference, a slice, a
        // generic instance holding a `Vec` of itself, and a struct holding
        // a generic instance at another type. (By value it is an error.)
        "recursive_structs.fc",
        r#"
struct Node { v: i32, next: opt(usize), }
struct Tree { v: i32, kids: Vec[Tree], }
struct Link { v: i32, next: raw(Link), up: opt(ref(Link)), }
struct View { v: i32, rest: slice(View), }
struct Gen[T] { v: T, kids: Vec[Gen[T]], }
struct Wrap[T] { x: T, }
struct Holder { w: Wrap[i32], more: Vec[Holder], }
fn total(t: ref(Tree)) -> i32 {
    return (deref(t).v + cast(i32, vec::len(addr(deref(t).kids))));
}
fn first(g: ref(Gen[i32])) -> i32 {
    return deref(g).v;
}
fn inner(h: ref(Holder)) -> i32 {
    return deref(h).w.x;
}
fn up(l: ref(Link)) -> i32 {
    return deref(l).v;
}
fn rest(w: ref(View)) -> usize {
    return deref(w).rest.len;
}
fn main() -> i32 {
    let arena: Vec[Node] = vec::new(Node { v: 3, next: none(usize) });
    vec::push(addrm(arena), Node { v: 4, next: some(cast(usize, 0)) });
    let n: Node = vec::get(addr(arena), cast(usize, 1));
    vec::release(addrm(arena));
    return (n.v - 4);
}
"#,
    ),
    (
        // Issue #308 (6): libm functions declared in an `extern "C"` block
        // (with `///` docs, #308 (10)) have their prototypes from
        // <math.h>, and the prelude's `math::floor` and friends.
        "libm_externs.fc",
        r#"
extern "C" {
    /// C's `fmod`.
    fn fmod(x: f64, y: f64) -> f64;
    /// C's `floor`.
    fn floor(x: f64) -> f64;
}
fn main() -> i32 {
    let a: f64 = 0.0;
    unsafe { a = floor(fmod(7.5, 2.0)); }
    let b: f64 = (((math::floor(2.5) + math::ceil(2.5)) + math::round(2.5)) + math::trunc(-2.5));
    let c: f64 = math::fmod(7.5, 2.0);
    return cast(i32, ((a + b) + c));
}
"#,
    ),
];

/// Programs fastC used to accept and emit invalid C for, which it now
/// rejects: `(file, expected diagnostic, source)`. Each must be
/// rejected with that diagnostic, so the invariant holds for them too.
const NOW_REJECTED: &[(&str, &str, &str)] = &[
    (
        // Issue #119: `old(x)` lowered to a call to an undeclared `old`.
        "issue_119_old.fc",
        "`old(...)` is not supported in @ensures",
        r#"
@ensures(result == (old(x) + 1))
fn inc(x: i32) -> i32 { return (x + 1); }
fn main() -> i32 { return inc(1); }
"#,
    ),
    (
        // Issue #119: `len(s)` lowered to `vec__len(...)` / `len(...)`.
        "issue_119_len.fc",
        "`len(...)` is not allowed in @requires",
        r#"
@requires(len(s) > 0)
fn first(s: slice(u8)) -> u8 { return at(s, cast(usize, 0)); }
fn main() -> i32 { return cast(i32, first(bytes("ab"))); }
"#,
    ),
    (
        // Issue #119: a call in a contract ran at check time. Since 1.6
        // (RFC 0023) only a pure, terminating function may be called.
        "issue_119_call.fc",
        "it is not `@purity(pure)`",
        r#"
fn side() -> i32 { return 1; }
@requires(side() > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        // Contract names were never resolved: an undefined name, or
        // `result` in @requires, reached the C compiler.
        "contract_undefined_name.fc",
        "unknown name 'zz' in @requires",
        r#"
@requires(zz > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        "contract_result_in_requires.fc",
        "`result` is only available in @ensures",
        r#"
@requires(result > 0)
fn f(x: i32) -> i32 { return x; }
fn main() -> i32 { return f(3); }
"#,
    ),
    (
        // A method call on a temporary took `&` of an rvalue.
        "method_on_temporary.fc",
        "cannot call method `get` on a temporary value",
        r#"
struct P { x: i32, }
impl P {
    fn get(self: ref(Self)) -> i32 { return deref(self).x; }
}
fn mk(x: i32) -> P { return P { x: x }; }
fn main() -> i32 { return mk(4).get(); }
"#,
    ),
    (
        // Issue #126: with field access auto-dereferencing `ref`, a store
        // through it would write through a `const T*`.
        "assign_through_ref_field.fc",
        "cannot assign through a `ref`",
        r#"
struct P { x: i32, }
fn set(p: ref(P)) -> void { p.x = 3; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "assign_through_ref_deref.fc",
        "cannot assign through a `ref`",
        r#"
fn set(p: ref(i32)) -> void { deref(p) = 3; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "assign_through_ref_nested.fc",
        "cannot assign through a `ref`",
        r#"
struct P { x: i32, }
struct H { a: arr(i32, 2), p: P, }
fn set(h: ref(H)) -> void { at(h.a, cast(usize, 0)) = 1; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        // Issue #153: C can't return an array, or wrap one in a struct
        // by value from an expression.
        "array_return.fc",
        "an array can't be returned",
        r#"
fn f(a: arr(i32, 4)) -> arr(i32, 4) { return a; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "array_in_opt.fc",
        "an array can't be held by an `opt`",
        r#"
fn f(o: opt(arr(i32, 2))) -> i32 { return 0; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "array_some.fc",
        "an array can't be held by an `opt`",
        r#"
struct H { a: arr(i32, 2), }
fn f(h: H) -> i32 { discard(some(h.a)); return 0; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "array_type_argument.fc",
        "an array can't be a type argument",
        r#"
struct H { a: arr(i32, 2), }
fn id[T](x: T) -> T { return x; }
fn f(h: H) -> i32 { discard(id(h.a)); return 0; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        "array_fn_type_return.fc",
        "an array can't be a function type's return value",
        r#"
fn f(g: fn(i32) -> arr(i32, 2)) -> i32 { return 0; }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        // Issue #151: a generic literal whose type argument nothing fixes.
        "generic_literal_uninferable.fc",
        "cannot infer the type arguments of `Box`",
        r#"
struct Box[T] { w: T, extra: i32, }
fn main() -> i32 { discard(Box { w: ok(1), extra: 0 }); return 0; }
"#,
    ),
    (
        // Struct literal fields were never type-checked: a value of the
        // wrong type or an unknown field reached the C compiler.
        "struct_literal_field_type.fc",
        "type mismatch: expected `res(i32, E)`, got `i32`",
        r#"
enum E { A, }
struct S { r: res(i32, E), }
fn main() -> i32 { let s: S = S { r: cast(i32, 5) }; discard(s); return 0; }
"#,
    ),
    (
        "struct_literal_unknown_field.fc",
        "struct `P` has no field `y`",
        r#"
struct P { x: i64, }
fn main() -> i32 { let p: P = P { x: cast(i64, 1), y: 3 }; discard(p); return 0; }
"#,
    ),
    (
        // Issue #172: a data-carrying variant made the enum a tagged
        // struct with no constants for its variants. Since 1.6 (RFC 0011)
        // payloads are supported; a payload variant used without its
        // payload is rejected.
        "enum_payload_variant.fc",
        "variant `Message_Text` carries data",
        r#"
enum Message { Text(i32), Empty, }
fn main() -> i32 { let m: Message = Message_Text; discard(m); return 0; }
"#,
    ),
    (
        "match_non_exhaustive.fc",
        "non-exhaustive match on `Message`: no arm for `Message_Empty`",
        r#"
enum Message { Text(i32), Empty, }
fn f(m: Message) -> i32 { match m { Message_Text(n) => { return n; } } return 0; }
fn main() -> i32 { return f(Message_Empty); }
"#,
    ),
    (
        "extern_enum_payload_variant.fc",
        "variant `B` of enum `E` carries data",
        r#"
extern "C" { enum E { A, B(i32), } }
fn main() -> i32 { return 0; }
"#,
    ),
    (
        // Issue #191: a repeated field is an overriding initializer,
        // which clang's -Werror rejects; an omitted one was zero-filled.
        "struct_literal_repeated_field.fc",
        "field `x` is given more than once in `P`",
        r#"
struct P { x: i64, }
fn main() -> i32 { let p: P = P { x: cast(i64, 1), x: cast(i64, 2) }; discard(p); return 0; }
"#,
    ),
    (
        "struct_literal_missing_field.fc",
        "missing field `y` in struct literal of `P`",
        r#"
struct P { x: i64, y: i64, }
fn main() -> i32 { let p: P = P { x: cast(i64, 1) }; discard(p); return 0; }
"#,
    ),
];

#[test]
fn previously_invalid_c_is_now_rejected() {
    let scratch = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for (file, expected, body) in NOW_REJECTED {
        let src = scratch.path().join(file);
        std::fs::write(&src, body).unwrap();
        let c_file = scratch.path().join("out.c");
        for safety in ["standard", "relaxed"] {
            match fastc_compile(&src, &c_file, scratch.path(), safety) {
                Ok(()) => problems.push(format!("{file} is accepted at {safety}")),
                Err(e) if !e.contains(expected) => problems.push(format!(
                    "{file} is rejected at {safety}, but without `{expected}`:\n{e}"
                )),
                Err(_) => {}
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// Every `.fc` under `dir`, recursively, sorted.
fn fc_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            fc_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "fc") {
            out.push(path);
        }
    }
}

/// Is `path` a module of a multi-file project: declared `mod <stem>;` by a
/// sibling entry file (`main.fc` or `lib.fc`)? Such a file is covered when
/// its entry is compiled, which emits the C for every module it loads.
fn is_project_module(path: &Path) -> bool {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return false;
    };
    ["main.fc", "lib.fc"].iter().any(|entry| {
        let entry = dir.join(entry);
        entry != path
            && std::fs::read_to_string(&entry).is_ok_and(|src| {
                src.lines().any(|line| {
                    let line = line.trim();
                    let line = line.strip_prefix("pub ").unwrap_or(line).trim_start();
                    line.strip_prefix("mod ")
                        .and_then(|rest| rest.trim().strip_suffix(';'))
                        .is_some_and(|name| name.trim() == stem)
                })
            })
    })
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Run `fastc compile` at `safety`; `Ok(())` when accepted.
fn fastc_compile(src: &Path, c_out: &Path, home: &Path, safety: &str) -> Result<(), String> {
    let out = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .arg("compile")
        .arg(src)
        .arg("-o")
        .arg(c_out)
        .arg("--emit-header")
        .args(["--safety-level", safety])
        // Fresh HOME / cache so a warm build cache can't mask a change.
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .output()
        .expect("run fastc");
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn cc_check(cc: &Cc, file: &Path, include_dirs: &[&Path]) -> Result<(), String> {
    let obj = file.with_extension(format!("{}.o", cc.name));
    let out = cc.compile_object(file, include_dirs, &obj);
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// What happened to one source.
enum Outcome {
    /// Accepted, and every compiler took the C and the header.
    Valid,
    /// fastC rejected it at every safety level (its diagnostics).
    Rejected(String),
    /// Accepted, but the C or header didn't compile: the invariant broke.
    InvalidC(String),
}

fn check_source(name: &str, src: &Path, work: &Path, runtime: &Path, compilers: &[Cc]) -> Outcome {
    let c_file = work.join("out.c");
    let accepted = fastc_compile(src, &c_file, work, "standard")
        .or_else(|_| fastc_compile(src, &c_file, work, "relaxed"));
    if let Err(diagnostics) = accepted {
        return Outcome::Rejected(diagnostics);
    }
    let header = c_file.with_extension("h");
    // The header must be self-contained and include-guarded.
    let header_tu = work.join("uses_header.c");
    std::fs::write(&header_tu, "#include \"out.h\"\n#include \"out.h\"\n").unwrap();

    let mut failures = Vec::new();
    for cc in compilers {
        if let Err(e) = cc_check(cc, &c_file, &[runtime]) {
            failures.push(format!("{} rejected the C for {name}:\n{e}", cc.name));
        }
        if header.exists()
            && let Err(e) = cc_check(cc, &header_tu, &[runtime, work])
        {
            failures.push(format!("{} rejected the header for {name}:\n{e}", cc.name));
        }
    }
    if failures.is_empty() {
        Outcome::Valid
    } else {
        Outcome::InvalidC(failures.join("\n"))
    }
}

#[test]
fn every_accepted_program_emits_valid_c() {
    assert!(
        NEEDS_EXTERNAL_LIBS.len() <= 3,
        "the external-library skip-list must stay small; fix the generated C instead"
    );

    let compilers = common::compilers();
    if compilers.is_empty() {
        eprintln!("skipping: no C compiler on PATH");
        return;
    }

    let root = workspace_root();
    let runtime = root.join("runtime");
    let scratch = tempfile::tempdir().unwrap();

    // Repository sources.
    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    for dir in [
        "examples",
        "benchmarks",
        "assets",
        "crates/fastc/tests/errors",
    ] {
        let mut files = Vec::new();
        fc_files(&root.join(dir), &mut files);
        // A module of a multi-file project is compiled through its entry
        // file, which loads it (`mod name;`): on its own it may name
        // sibling modules that only the entry brings into scope.
        files.retain(|p| !is_project_module(p));
        sources.extend(files.into_iter().map(|p| (rel(&root, &p), p)));
    }

    // `fastc new` scaffolds, one per project type.
    for (kind, file) in [
        ("binary", "main.fc"),
        ("library", "lib.fc"),
        ("ffi-wrapper", "lib.fc"),
    ] {
        let name = format!("scaffold_{}", kind.replace('-', "_"));
        let status = Command::new(env!("CARGO_BIN_EXE_fastc"))
            .args(["new", &name, "--type", kind])
            .current_dir(scratch.path())
            .output()
            .expect("run fastc new");
        assert!(status.status.success(), "fastc new --type {kind} failed");
        sources.push((
            format!("<fastc new --type {kind}>"),
            scratch.path().join(&name).join("src").join(file),
        ));
    }

    // `fastc new --specs` (#24): the entry file and the module implementing
    // the example spec, whose contracts come from specs/clamp.fcs.
    let status = Command::new(env!("CARGO_BIN_EXE_fastc"))
        .args(["new", "scaffold_specs", "--specs"])
        .current_dir(scratch.path())
        .output()
        .expect("run fastc new --specs");
    assert!(status.status.success(), "fastc new --specs failed");
    for file in ["main.fc", "clamp.fc"] {
        sources.push((
            format!("<fastc new --specs: src/{file}>"),
            scratch.path().join("scaffold_specs").join("src").join(file),
        ));
    }

    // Regression programs.
    let reg_dir = scratch.path().join("regressions");
    std::fs::create_dir_all(&reg_dir).unwrap();
    for (file, body) in REGRESSIONS {
        let path = reg_dir.join(file);
        std::fs::write(&path, body).unwrap();
        sources.push((format!("<regression {file}>"), path));
    }

    let skip: BTreeSet<&str> = NEEDS_EXTERNAL_LIBS.iter().map(|(p, _)| *p).collect();
    for (path, _) in NEEDS_EXTERNAL_LIBS {
        assert!(root.join(path).exists(), "stale skip-list entry: {path}");
    }
    sources.retain(|(name, _)| !skip.contains(name.as_str()));

    // Fan out over a few threads: each source is a fastc run plus up to
    // six C compiles.
    let queue = Mutex::new(sources.iter().enumerate().collect::<Vec<_>>());
    let results = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some((i, (name, path))) = queue.lock().unwrap().pop() else {
                        break;
                    };
                    let work = scratch.path().join(format!("w{i}"));
                    std::fs::create_dir_all(&work).unwrap();
                    let r = check_source(name, path, &work, &runtime, &compilers);
                    results.lock().unwrap().push((name.clone(), r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.0.cmp(&b.0));

    let expected_rejects: BTreeSet<&str> = EXPECTED_REJECTS.iter().map(|(p, _)| *p).collect();
    let mut problems = Vec::new();
    let mut checked = 0;
    for (name, result) in &results {
        let listed = expected_rejects.contains(name.as_str());
        match result {
            Outcome::Valid if listed => problems.push(format!(
                "{name} is listed in EXPECTED_REJECTS but compiles now; remove it from the list"
            )),
            Outcome::Valid => checked += 1,
            Outcome::Rejected(_) if listed => {}
            Outcome::Rejected(diagnostics) => problems.push(format!(
                "fastc rejects {name} at every safety level; fix it or list it in \
                 EXPECTED_REJECTS:\n{diagnostics}"
            )),
            Outcome::InvalidC(e) => problems.push(e.clone()),
        }
    }
    for (path, _) in EXPECTED_REJECTS {
        assert!(
            results.iter().any(|(n, _)| n == path),
            "stale EXPECTED_REJECTS entry: {path}"
        );
    }

    assert!(
        problems.is_empty(),
        "accepted => valid C violated ({} problem(s)):\n\n{}",
        problems.len(),
        problems.join("\n\n")
    );
    // Guard against the walk silently finding nothing.
    assert!(checked >= 80, "only {checked} sources checked");
    eprintln!(
        "{checked} accepted sources compile with {}",
        compilers
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
}
