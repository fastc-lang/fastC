//! C interop tests
//!
//! These tests verify that the generated C code compiles with a C11 compiler.

use std::path::PathBuf;
use std::process;
use tempfile::tempdir;

/// Get the workspace root directory
fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // Go up two levels from crates/fastc to workspace root
    manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Check if clang is available
fn clang_available() -> bool {
    process::Command::new("clang")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Compile a FastC file and verify the generated C compiles
fn compile_and_verify(fc_file: &str) {
    if !clang_available() {
        eprintln!("Skipping test: clang not available");
        return;
    }

    let root = workspace_root();
    let fc_path = root.join(fc_file);
    let runtime_path = root.join("runtime");

    let dir = tempdir().expect("Failed to create temp dir");
    let c_file = dir.path().join("output.c");

    // Run fastc to compile the .fc file
    let fastc_bin = env!("CARGO_BIN_EXE_fastc");
    let output = process::Command::new(fastc_bin)
        .arg("compile")
        .arg(&fc_path)
        .arg("-o")
        .arg(&c_file)
        .output()
        .expect("Failed to run fastc");
    assert!(
        output.status.success(),
        "fastc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Compile with clang
    let output = process::Command::new("clang")
        .args(["-std=c11", "-Wall", "-Werror", "-c"])
        .arg(&c_file)
        .arg("-I")
        .arg(&runtime_path)
        .output()
        .expect("Failed to run clang");

    if !output.status.success() {
        eprintln!("clang stderr: {}", String::from_utf8_lossy(&output.stderr));
        panic!("C compilation failed for {}", fc_file);
    }
}

#[test]
fn test_hello_compiles() {
    compile_and_verify("examples/hello.fc");
}

#[test]
fn test_pointers_compile() {
    compile_and_verify("examples/pointers.fc");
}

#[test]
fn test_opt_example_compiles() {
    compile_and_verify("examples/opt_example.fc");
}

#[test]
fn test_if_let_example_compiles() {
    compile_and_verify("examples/if_let_example.fc");
}

#[test]
fn test_slice_example_compiles() {
    compile_and_verify("examples/slice_example.fc");
}

#[test]
fn test_overflow_example_compiles() {
    compile_and_verify("examples/overflow_example.fc");
}

#[test]
fn test_generic_id_compiles() {
    // Stage 0.9: verify the monomorphization pass produces compilable C
    // for a program with two single-param and one multi-param generic
    // instantiation.
    compile_and_verify("examples/generic_id.fc");
}

#[test]
fn test_methods_compiles() {
    // Stage 1.0: inherent impl methods desugar to free `Type_method` C
    // functions and `p.method(args)` call sites rewrite with auto-address
    // of the receiver.
    compile_and_verify("examples/methods.fc");
}

#[test]
fn test_traits_compiles() {
    // Stage 1.0 slice 2: traits + impl-for + bounded generic with trait
    // method dispatch. Verifies mono specializes shout[T: Greeter] to
    // shout_Point and rewrites x.greet() to Point_greet(&x).
    compile_and_verify("examples/traits.fc");
}

#[test]
fn test_builtin_traits_compiles() {
    // Stage 1.0 slice 3: built-in Eq/Ord/Copy with primitive impls.
    // Verifies `fn max[T: Ord]` instantiates for both i32 and f64 using
    // the prelude-injected `i32_less_than` / `f64_less_than`.
    compile_and_verify("examples/builtin_traits.fc");
}

#[test]
fn test_drop_compiles() {
    // Stage 1.0 slice 4: Drop trait + compiler-generated scope-exit calls.
    // Verifies mono inserts Resource_drop(&a) and Resource_drop(&c) before
    // the function's return, in reverse declaration order, while leaving
    // Plain (no Drop impl) alone.
    compile_and_verify("examples/drop.fc");
}

#[test]
fn test_math_module_compiles() {
    // Stage 1.1 slice 1: math module shipped via the prelude. Bounded
    // generics (min/max/clamp on Ord) and primitive helpers (abs_i32 etc).
    compile_and_verify("examples/math_demo.fc");
}

#[test]
fn test_mem_module_compiles() {
    // Stage 1.1 slice 3: mem module wraps libc malloc/free via extern "C".
    compile_and_verify("examples/mem_demo.fc");
}

#[test]
fn test_io_module_compiles() {
    // Stage 1.1 slice 4: io module exposes `println` and `put_char` via
    // tiny runtime helpers that bridge `raw(u8)` to libc's `char*`.
    compile_and_verify("examples/io_demo.fc");
}

#[test]
fn test_fn_pointers_compile() {
    // Stage 1.1 slice 5: `fn(T) -> R` types are now first-class. Pass
    // named functions to higher-order helpers like `apply(f, x)`. The
    // emitter synthesizes typedefs (`fc_fn_int32_t_to_int32_t`) so C
    // declarations stay simple.
    compile_and_verify("examples/fn_ptr.fc");
}

#[test]
fn test_generic_struct_compiles() {
    // Stage 1.1 slice 6: generic structs. Mono specializes `Pair[A, B]`
    // per instantiation, emitting `Pair_i32_bool` / `Pair_f64_i32` as
    // independent typedefs.
    compile_and_verify("examples/generic_struct.fc");
}

#[test]
fn test_vec_compiles() {
    // Stage 1.1 slice 7: the `vec` module — first generic container.
    // Verifies struct-mono cooperates with generic free functions across
    // a non-trivial body that uses `sizeof(T)`, raw-pointer indexing via
    // `at(buf, i)`, and the new `addrm(x)` builtin for mutable refs.
    compile_and_verify("examples/vec_demo.fc");
}

#[test]
fn test_vec_ops_compiles() {
    // Stage 1.1 slice 9: `vec::pop` (returns `opt(T)`), `vec::clear`,
    // `vec::is_empty`, and `vec::contains[T: Eq]`. Exercises the
    // bounded-generic Eq dispatch path inside a generic container body.
    compile_and_verify("examples/vec_ops_demo.fc");
}

#[test]
fn test_str_compiles() {
    // Stage 1.1 slice 10: `Str` — owned byte string built on `Vec[u8]`.
    // First example of a non-generic struct holding a generic struct as
    // a field; verifies struct-mono picks up the embedded `Vec[u8]`
    // instantiation and that typedef topological ordering puts `Vec_u8`
    // before `Str` so C accepts the field declaration.
    compile_and_verify("examples/str_demo.fc");
}

#[test]
fn test_vec_map_compiles() {
    // Stage 1.1 slice 11: `vec::map[T, U]` — higher-order vec transform
    // taking a fn pointer. Drives type-arg inference through Fn-shape
    // unification: T comes from the receiver `Vec[T]`, U from the
    // mapping function's return type. Validates fn pointer + generic
    // interaction inside a generic container body.
    compile_and_verify("examples/vec_map_demo.fc");
}

#[test]
fn test_vec_higher_order_compiles() {
    // Stage 1.1 slice 12: `vec::swap` / `vec::reverse` (in-place
    // mutators) and `vec::filter[T]` (higher-order with predicate fn).
    // Reverse exercises the temp-slot swap pattern through raw pointers;
    // filter is the first stdlib API to build an empty Vec via direct
    // `alloc(0)` + struct literal (skipping `with_capacity`'s seed
    // requirement).
    compile_and_verify("examples/vec_higher_order_demo.fc");
}

#[test]
fn test_vec_sort_compiles() {
    // Stage 1.1 slice 13: `vec::sort[T: Ord]` — insertion sort using
    // the prelude Ord trait. Dispatches through
    // `cur.less_than(addr(prev))` which mono lowers to
    // `T_less_than(&cur, &prev)`. First bounded-generic mutator on the
    // container surface.
    compile_and_verify("examples/vec_sort_demo.fc");
}

#[test]
fn test_vec_for_each_compiles() {
    // Stage 1.1 slice 14: `vec::for_each[T](v, f: fn(T) -> void)`.
    // First stdlib API to take a void-returning fn pointer end-to-end.
    // Demo passes `io::put_char` directly, exercising both the
    // typedef pre-pass on `fn(i32) -> void` and Fn-shape inference
    // through a stdlib-provided receiver.
    compile_and_verify("examples/vec_for_each_demo.fc");
}

#[test]
fn test_vec_reduce_compiles() {
    // Stage 1.1 slice 15: `vec::reduce[T, U]` — left fold. First
    // stdlib API to take a two-argument fn pointer. Exercises typedef
    // synthesis on `fn(i32, i32) -> i32` and `unify_generic`'s Fn
    // recursion across both parameter positions.
    compile_and_verify("examples/vec_reduce_demo.fc");
}

#[test]
fn test_vec_extend_str_eq_compiles() {
    // Stage 1.1 slice 16: `vec::extend` (mod-internal generic-to-
    // generic at one more remove) + `str::eq` (byte-wise compare
    // reaching through `Str.data.data` to the embedded vec's raw
    // buffer, exercising the nested-Field projection added in
    // slice 10).
    compile_and_verify("examples/vec_extend_str_eq_demo.fc");
}

#[test]
fn test_hashmap_compiles() {
    // Stage 1.1 slice 18: `HashMap[K: Hash + Eq, V]` — first stdlib
    // type with two trait bounds on the same type parameter. Open-
    // addressing with linear probing; tombstones; growable via
    // rehash. Validates Hash trait dispatch alongside Eq dispatch in
    // a non-trivial generic container.
    compile_and_verify("examples/hashmap_demo.fc");
}

#[test]
fn test_io_format_compiles() {
    // Stage 1.1 slice 19: `io::print_int` + `str::write_line`. First
    // IO formatting helpers — print_int uses a new runtime
    // `fc_print_i32` that emits digits via putchar (no snprintf
    // dependency); write_line walks a Str's bytes via put_char
    // because Str isn't null-terminated.
    compile_and_verify("examples/io_format_demo.fc");
}

#[test]
fn test_vec_any_all_compiles() {
    // Stage 1.1 slice 20: `vec::any` + `vec::all` predicate scans
    // with short-circuit. Covers the vacuously-true case for `all`
    // and the vacuously-false case for `any` on an empty vec.
    // Slice 21 reverted the `evec` workaround back to `empty` after
    // lower's resolve_ident became scope-aware.
    compile_and_verify("examples/vec_any_all_demo.fc");
}

#[test]
fn test_vec_min_max_clone_compiles() {
    // Stage 1.1 slice 22: `vec::min[T:Ord]`, `vec::max[T:Ord]`,
    // `vec::clone[T]`, and `str::from_cstr`. Bounded-generic linear
    // scans for min/max (returning `opt(T)` to encode the empty
    // case); packed deep-copy for clone; first stdlib walk of an
    // FFI null-terminated `raw(u8)` for from_cstr.
    compile_and_verify("examples/vec_min_max_clone_demo.fc");
}

#[test]
fn test_str_helpers_compiles() {
    // Stage 1.1 slice 23: `str::starts_with` + `str::push_cstr`.
    // First stdlib prefix check and the natural sibling of from_cstr —
    // together they enable cheap string-building from C-string
    // fragments without allocating per-fragment.
    compile_and_verify("examples/str_helpers_demo.fc");
}

#[test]
fn test_hashmap_str_compiles() {
    // Stage 1.1 slice 24: `HashMap[Str, i32]` — first hashmap with a
    // non-primitive key. Powered by new `impl Hash for Str` (djb2)
    // and `impl Eq for Str` (byte compare). Validates the trait-
    // dispatch path on a user-defined struct type end-to-end through
    // the bounded-generic hashmap body.
    compile_and_verify("examples/hashmap_str_demo.fc");
}

#[test]
fn test_hashmap_iter_compiles() {
    // Stage 1.1 slice 25: `hashmap::for_each_entry[K, V]` (first
    // higher-order API on hashmap, taking `fn(K, V) -> void`) and
    // `str::byte_search` (returns `opt(usize)` for first byte match).
    // Uses a runtime-side accumulator helper as a closure stand-in
    // until captured closures land.
    compile_and_verify("examples/hashmap_iter_demo.fc");
}

#[test]
fn test_closures_compiles() {
    // Stage 1.1 slice 26: capture-free closures `|x: T| -> R { ... }`.
    // Parser handles `|...|` at primary position; desugar lifts every
    // closure to a synthetic top-level `__lambda_N` fn and rewrites
    // the expression into `Ident(name)`. From there everything
    // downstream sees a plain fn pointer. Demo replaces every
    // helper-fn from map/reduce/filter/for_each examples with an
    // inline closure.
    compile_and_verify("examples/closure_demo.fc");
}

#[test]
fn test_str_split_compiles() {
    // Stage 1.1 slice 27: `str::split(s, byte) -> Vec[Str]` — first
    // stdlib function returning a generic container of generic
    // structs. Required adding Call-return-type inference to mono's
    // `approx_expr_type` so `vec::new(make())` can infer T=Str from
    // the inner result.
    compile_and_verify("examples/str_split_demo.fc");
}

#[test]
fn test_str_trim_upper_compiles() {
    // Stage 1.1 slice 28: `str::trim` / `trim_start` / `trim_end` /
    // `to_upper`. ASCII-only case mapping for now; non-letter bytes
    // pass through. trim() composes start+end into a single call.
    compile_and_verify("examples/str_trim_upper_demo.fc");
}

#[test]
fn test_vec_concat_compiles() {
    // Stage 1.1 slice 28b: `vec::concat[T](a, b) -> Vec[T]` —
    // non-destructive concatenation, sibling of `vec::extend`. Both
    // inputs are read-only; result is packed.
    compile_and_verify("examples/vec_concat_demo.fc");
}

#[test]
fn test_str_repeat_hm_clone_compiles() {
    // Stage 1.1 slice 29: `str::repeat` + `hashmap::clone_map`.
    // repeat builds N copies of a Str; clone_map allocates fresh
    // key/value/state buffers and copies every slot bit-by-bit. For
    // primitive K/V the clone is fully independent (mutating one
    // leaves the other untouched), which the demo verifies.
    compile_and_verify("examples/str_repeat_hm_clone_demo.fc");
}

#[test]
fn test_word_count_compiles() {
    // Stage 1.1 slice 30: first non-trivial integration demo. Splits
    // a sentence on spaces, builds a HashMap[Str, i32] frequency
    // histogram, and verifies specific lookups. Exercises str::split,
    // hashmap::put / lookup / count_map, vec::get / len, and the
    // prelude Hash/Eq impls on Str working in concert.
    compile_and_verify("examples/word_count_demo.fc");
}

#[test]
fn test_str_clone_compiles() {
    // Stage 1.1 slice 31: `str::clone_str` — first stdlib helper
    // producing a fully-independent owned Str. Demo mutates the
    // clone (`push_byte`) and verifies the source stays untouched,
    // proving the inner buffer is genuinely separate. Clone trait
    // declaration shipped alongside; the impl-for-Str arrives once
    // mod-scoped impl blocks flow through desugar+mono.
    compile_and_verify("examples/str_clone_demo.fc");
}

#[test]
fn test_str_find_compiles() {
    // Stage 1.1 slice 32: `str::find(haystack, needle) -> opt(usize)`
    // — first multi-byte search returning a positional optional. Plus
    // `str::contains_str` for the membership-only case. Naive O(h*n)
    // scan; KMP is a stage-2 optimization.
    compile_and_verify("examples/str_find_demo.fc");
}

#[test]
fn test_concat_lines_findidx_compiles() {
    // Stage 1.1 slice 33: `str::concat_str`, `str::lines`,
    // `vec::find_index[T: Eq]`. concat_str gets a suffix to avoid the
    // mono naming collision with `vec::concat[T]`. lines is a thin
    // wrapper around split with '\n'. find_index is contains with
    // positional result.
    compile_and_verify("examples/concat_lines_findidx_demo.fc");
}

#[test]
fn test_math_str_helpers_compiles() {
    // Stage 1.1 slice 34: `math::pow_i32(base, exp)`, `math::gcd_i32`
    // (Euclidean), and `str::ends_with` (mirror of starts_with).
    compile_and_verify("examples/math_str_helpers_demo.fc");
}

#[test]
fn test_json_tokenizer_compiles() {
    // Stage 1.1 slice 36: the Stage-1.1 Definition-of-Done demo.
    // Tokenizes a JSON-ish string into `Vec[Token]` where Token has
    // kind (sentinel i32) and value (Str). Exercises a non-trivial
    // composition of vec / str / closures / fn pointers / struct
    // literals. ~150 LoC fastC. First time the stdlib supports a
    // real program end-to-end.
    compile_and_verify("examples/json_tokenizer_demo.fc");
}

#[test]
fn test_capabilities_compiles() {
    // Stage 1.4 preview: capability-typed I/O API shape. Cap types,
    // `caps::init()`, and helpers that accept caps as ref arguments.
    // v1 ships the shape without enforcement — Stage-1.4 proper adds
    // the flow-analysis pass that errors when a function calls a
    // cap-requiring callee without holding the cap.
    compile_and_verify("examples/capabilities_demo.fc");
}

#[test]
fn test_annotations_compiles() {
    // Stage 1.3.0: function annotations. `@noalloc`, `@nodiverg`,
    // `@pure` are now first-class tokens that the parser collects
    // and attaches to `FnDecl.annotations`. v1 stores them but
    // doesn't enforce — the @noalloc lint that verifies the
    // function body doesn't reach alloc/realloc/free_bytes ships
    // with the next slice once the call-graph walker is in.
    compile_and_verify("examples/annotations_demo.fc");
}

#[test]
fn test_contracts_compiles() {
    // Stage 1.5.0: `@requires(cond)` runtime preconditions lowered
    // to `if (!cond) fc_contract_fail(...);` at function entry. Multiple
    // requires clauses run in declaration order. SMT discharge
    // replaces the runtime trap in stage 2.1; the runtime tier is
    // always available as the guaranteed fallback.
    compile_and_verify("examples/contracts_demo.fc");
}

#[test]
fn test_qualified_calls_compiles() {
    // Deferred-item 1: `mod::fn(args)` qualified call syntax.
    // Parser produces an Ident whose name contains `::`; resolver
    // walks segments through module scopes; typecheck reuses the
    // same path lookup; mono registers fns under both bare and
    // qualified names; lower replaces `::` with `__` to produce a
    // valid C identifier. Lets callers disambiguate cross-module
    // bare-name collisions (`vec::len` vs `hashmap::len` etc).
    compile_and_verify("examples/qualified_calls_demo.fc");
}

#[test]
fn test_json_encoder_compiles() {
    // Deferred-item 3: `mod json` — JSON encoder builder API.
    // Preview of what `fastc-core/json` will ship as a vendor-
    // able package post-stage-1.7. v1 covers obj/arr/key/str/
    // int/bool/null primitives; escaping and decoding come with
    // the fastc-core graduation.
    compile_and_verify("examples/json_encoder_demo.fc");
}

#[test]
fn test_noalloc_demo_compiles() {
    // Deferred-item 6: `@noalloc` enforcement lint. Functions
    // marked `@noalloc` must not transitively reach the heap
    // allocator; the lint walks every call edge and refuses to
    // compile if the BFS hits `mem::alloc` / `mem::resize` /
    // `mem::free_bytes` (or the libc externs they wrap). This
    // demo ships heap-free arithmetic so the lint passes.
    compile_and_verify("examples/noalloc_demo.fc");
}

#[test]
fn test_log_demo_compiles() {
    // Deferred-item 7: `mod log` — leveled logging in the prelude
    // as a `fastc-core/log` preview. Allocation-free (level
    // prefixes are static cstrs, message walks bytes by hand)
    // so log calls are safe from inside `@noalloc` functions.
    // Covers debug/info/warn/error + kv_int for structured pairs.
    compile_and_verify("examples/log_demo.fc");
}

#[test]
fn test_io_stdin_demo_compiles() {
    // Stage 1.1 closing slice: stdin reading lands in the prelude
    // via `io::read_int` / `io::read_i64` and the `fc_read_i32` /
    // `fc_read_i64` runtime wrappers. Closes the gap that
    // prevented the first-compile benchmark's T2 (is_prime) and
    // T3 (json_token) from being solvable in fastC at all.
    compile_and_verify("examples/io_stdin_demo.fc");
}

#[test]
fn test_ensures_demo_compiles() {
    // Deferred-item 9: `@ensures(<expr>)` runtime postconditions.
    // Companion to `@requires`. Each clause runs at every `return`
    // site with the magic ident `result` bound to the captured
    // return value. v1 lowers to runtime asserts; v2.1 hands these
    // to the SMT discharger. The demo declares `abs` returns >= 0
    // and `pick_larger` returns >= each argument, then exercises
    // both at runtime.
    compile_and_verify("examples/ensures_demo.fc");
}

#[test]
fn test_time_cap_demo_compiles() {
    // Deferred-item 10: `mod time` — the first capability-typed I/O
    // surface. `time::now` reads the system clock via libc's
    // `time(NULL)` but is reachable only by code that holds a
    // `ref(CapTimeRead)`. The capability is minted in `main` via
    // `caps::init()` and passed down explicitly to every reader.
    // Proves the cap-typed I/O wedge end to end: a side-effecting
    // function whose side effect shows up in the type signature
    // and cannot be reached without an explicit cap argument.
    compile_and_verify("examples/time_cap_demo.fc");
}

#[test]
fn test_env_rand_cap_demo_compiles() {
    // Deferred-item 11: `mod env` + `mod rand` cap-typed I/O.
    // `env::get(c: ref(CapEnvRead), key)` wraps libc `getenv` and
    // `rand::seed` / `rand::next_u32` drive a v1 LCG PRNG. Both
    // require the relevant cap; the demo mints the bundle in main
    // and passes cap borrows down to the helpers, mirroring the
    // `mod time` pattern.
    compile_and_verify("examples/env_rand_demo.fc");
}

#[test]
fn test_fs_cap_demo_compiles() {
    // Deferred-item 12: `mod fs` cap-typed file ops. Minimum-
    // viable v1: `fs::exists(c, path) -> i32` and
    // `fs::size_bytes(c, path) -> i64`, both gated on `CapFsRead`.
    // Probes `/dev/null` to verify the cap-gated call path works
    // end to end.
    compile_and_verify("examples/fs_cap_demo.fc");
}

#[test]
fn test_enum_example_compiles() {
    compile_and_verify("examples/enum_example.fc");
}

#[test]
fn test_switch_example_compiles() {
    compile_and_verify("examples/switch_example.fc");
}

#[test]
fn test_interop_types_compiles() {
    compile_and_verify("examples/interop_types.fc");
}

/// Compile and run a C interop test that verifies ABI layout
fn run_interop_test(c_test_file: &str) {
    if !clang_available() {
        eprintln!("Skipping test: clang not available");
        return;
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let c_test_path = manifest_dir.join("tests/interop").join(c_test_file);

    let dir = tempdir().expect("Failed to create temp dir");
    let exe_file = dir.path().join("test_exe");

    // Compile the C test to an executable
    let output = process::Command::new("clang")
        .args(["-std=c11", "-Wall", "-Werror"])
        .arg(&c_test_path)
        .arg("-o")
        .arg(&exe_file)
        .output()
        .expect("Failed to run clang");

    if !output.status.success() {
        eprintln!("clang stderr: {}", String::from_utf8_lossy(&output.stderr));
        panic!("C compilation failed for {}", c_test_file);
    }

    // Run the test
    let output = process::Command::new(&exe_file)
        .output()
        .expect("Failed to run test");

    if !output.status.success() {
        eprintln!("Test stderr: {}", String::from_utf8_lossy(&output.stderr));
        panic!(
            "Interop test failed for {}: exit code {:?}",
            c_test_file,
            output.status.code()
        );
    }
}

#[test]
fn test_struct_layout() {
    run_interop_test("layout_test.c");
}

#[test]
fn test_enum_layout() {
    run_interop_test("enum_test.c");
}

#[test]
fn test_slice_layout() {
    run_interop_test("slice_test.c");
}
