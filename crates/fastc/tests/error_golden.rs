//! Golden tests for error messages
//!
//! These tests verify that error messages are stable and informative.
//! Uses insta for snapshot testing.

use fastc::compile;

/// Test a file that should fail to compile and snapshot the error
fn test_error_snapshot(name: &str, source: &str) {
    let result = compile(source, &format!("{}.fc", name));
    assert!(result.is_err(), "Expected compilation to fail for {}", name);

    let error = result.unwrap_err();
    let error_str = format!("{:?}", error);

    insta::assert_snapshot!(name, error_str);
}

// RFC 0022 (1.6 syntax): character literals, array literals and
// constant tables, sub-slices, doc comments on members.

#[test]
fn test_error_char_literal_two_characters() {
    test_error_snapshot(
        "char_literal_two_characters",
        include_str!("errors/char_literal_two_characters.fc"),
    );
}

#[test]
fn test_error_char_literal_surrogate() {
    test_error_snapshot(
        "char_literal_surrogate",
        include_str!("errors/char_literal_surrogate.fc"),
    );
}

#[test]
fn test_error_char_literal_too_big_for_u8() {
    test_error_snapshot(
        "char_literal_too_big_for_u8",
        include_str!("errors/char_literal_too_big_for_u8.fc"),
    );
}

#[test]
fn test_error_array_literal_wrong_length() {
    test_error_snapshot(
        "array_literal_wrong_length",
        include_str!("errors/array_literal_wrong_length.fc"),
    );
}

#[test]
fn test_error_array_copy_wrong_length() {
    // An array copy reads `sizeof` the target: lengths must agree.
    test_error_snapshot(
        "array_copy_wrong_length",
        include_str!("errors/array_copy_wrong_length.fc"),
    );
}

#[test]
fn test_error_const_table_write() {
    test_error_snapshot(
        "const_table_write",
        include_str!("errors/const_table_write.fc"),
    );
}

#[test]
fn test_error_sub_slice_of_const_table() {
    test_error_snapshot(
        "sub_slice_of_const_table",
        include_str!("errors/sub_slice_of_const_table.fc"),
    );
}

#[test]
fn test_error_sub_slice_through_ref() {
    test_error_snapshot(
        "sub_slice_through_ref",
        include_str!("errors/sub_slice_through_ref.fc"),
    );
}

#[test]
fn test_error_sub_slice_escapes() {
    test_error_snapshot(
        "sub_slice_escapes",
        include_str!("errors/sub_slice_escapes.fc"),
    );
}

#[test]
fn test_error_sub_slice_signed_bound() {
    test_error_snapshot(
        "sub_slice_signed_bound",
        include_str!("errors/sub_slice_signed_bound.fc"),
    );
}

#[test]
fn test_error_doc_comment_documents_nothing() {
    test_error_snapshot(
        "doc_comment_documents_nothing",
        include_str!("errors/doc_comment_documents_nothing.fc"),
    );
}

#[test]
fn test_error_unknown_string_escape() {
    // #246: an unknown escape (`\xff`) is an error, not two characters.
    test_error_snapshot(
        "unknown_string_escape",
        include_str!("errors/unknown_string_escape.fc"),
    );
}

#[test]
fn test_error_variadic_fastc_fn() {
    // #181: `...` only in extern prototypes.
    test_error_snapshot(
        "variadic_fastc_fn",
        include_str!("errors/variadic_fastc_fn.fc"),
    );
}

#[test]
fn test_error_variadic_struct_arg() {
    // #181: only promotable scalars and raw pointers through `...`.
    test_error_snapshot(
        "variadic_struct_arg",
        include_str!("errors/variadic_struct_arg.fc"),
    );
}

#[test]
fn test_error_null_non_pointer() {
    // #176: `null(T)` takes a raw pointer type.
    test_error_snapshot(
        "null_non_pointer",
        include_str!("errors/null_non_pointer.fc"),
    );
}

#[test]
fn test_error_panics_never_callee() {
    // #179: a `@panics(never)` function's user callees must be
    // `@panics(never)` too.
    test_error_snapshot(
        "panics_never_callee",
        include_str!("errors/panics_never_callee.fc"),
    );
}

#[test]
fn test_error_example_malformed() {
    // #180: an example's arguments are literals.
    test_error_snapshot(
        "example_malformed",
        include_str!("errors/example_malformed.fc"),
    );
}

#[test]
fn test_error_parse() {
    test_error_snapshot("parse_error", include_str!("errors/parse_error.fc"));
}

#[test]
fn test_error_undefined_name() {
    test_error_snapshot("undefined_name", include_str!("errors/undefined_name.fc"));
}

#[test]
fn test_error_type_mismatch() {
    test_error_snapshot("type_mismatch", include_str!("errors/type_mismatch.fc"));
}

#[test]
fn test_error_unsafe_required() {
    test_error_snapshot("unsafe_required", include_str!("errors/unsafe_required.fc"));
}

#[test]
fn test_error_contract_in_body() {
    // #96: a contract inside a body gets its own message, not
    // "expected expression".
    test_error_snapshot(
        "contract_in_body",
        include_str!("errors/contract_in_body.fc"),
    );
}

#[test]
fn test_error_res_wrong_pattern() {
    test_error_snapshot(
        "res_wrong_pattern",
        include_str!("errors/res_wrong_pattern.fc"),
    );
}

#[test]
fn test_error_contract_in_body_json() {
    let err = compile(
        include_str!("errors/contract_in_body.fc"),
        "contract_in_body.fc",
    )
    .unwrap_err();
    let diags = fastc::diag::json::flatten_compile_error(&err, "contract_in_body.fc");
    insta::assert_snapshot!(
        "contract_in_body_json",
        fastc::diag::json::diagnostics_array_json(&diags)
    );
}

#[test]
fn test_error_res_else_binding() {
    test_error_snapshot(
        "res_else_binding",
        include_str!("errors/res_else_binding.fc"),
    );
}

#[test]
fn test_error_escape_return_local() {
    // #207: a returned reference to a local.
    test_error_snapshot(
        "escape_return_local",
        include_str!("errors/escape_return_local.fc"),
    );
}

#[test]
fn test_error_escape_store_param() {
    // #207: a reference to a local stored through a parameter.
    test_error_snapshot(
        "escape_store_param",
        include_str!("errors/escape_store_param.fc"),
    );
}

#[test]
fn test_error_escape_inner_scope() {
    // #207: a reference to an inner-scope local kept in an outer local.
    test_error_snapshot(
        "escape_inner_scope",
        include_str!("errors/escape_inner_scope.fc"),
    );
}

#[test]
fn test_error_escape_call_store() {
    // #207: a call that may store a reference to a local through an `mref` parameter.
    test_error_snapshot(
        "escape_call_store",
        include_str!("errors/escape_call_store.fc"),
    );
}

#[test]
fn test_error_escape_writable_type_arg() {
    // #207: a type argument holding a writable reference.
    test_error_snapshot(
        "escape_writable_type_arg",
        include_str!("errors/escape_writable_type_arg.fc"),
    );
}

#[test]
fn test_error_sealed_vec_assign() {
    // #208: assignment to a `Vec` field outside the prelude.
    test_error_snapshot(
        "sealed_vec_assign",
        include_str!("errors/sealed_vec_assign.fc"),
    );
}

#[test]
fn test_error_sealed_vec_addrm() {
    // #208: `addrm` of a `Vec` field outside the prelude.
    test_error_snapshot(
        "sealed_vec_addrm",
        include_str!("errors/sealed_vec_addrm.fc"),
    );
}

#[test]
fn test_error_sealed_vec_literal() {
    // #208: a `Vec` struct literal outside the prelude.
    test_error_snapshot(
        "sealed_vec_literal",
        include_str!("errors/sealed_vec_literal.fc"),
    );
}

#[test]
fn test_error_missing_struct_field() {
    test_error_snapshot(
        "missing_struct_field",
        include_str!("errors/missing_struct_field.fc"),
    );
}

// RFC 0011 (sum types and `match`, since 1.6).

#[test]
fn test_error_generic_enum_type_args() {
    test_error_snapshot(
        "generic_enum_type_args",
        include_str!("errors/generic_enum_type_args.fc"),
    );
}

#[test]
fn test_error_generic_struct_type_args() {
    test_error_snapshot(
        "generic_struct_type_args",
        include_str!("errors/generic_struct_type_args.fc"),
    );
}

#[test]
fn test_error_generic_enum_unit_needs_context() {
    test_error_snapshot(
        "generic_enum_unit_needs_context",
        include_str!("errors/generic_enum_unit_needs_context.fc"),
    );
}

#[test]
fn test_error_generic_enum_recursion_without_end() {
    test_error_snapshot(
        "generic_enum_recursion_without_end",
        include_str!("errors/generic_enum_recursion_without_end.fc"),
    );
}

#[test]
fn test_error_generic_enum_non_exhaustive() {
    test_error_snapshot(
        "generic_enum_non_exhaustive",
        include_str!("errors/generic_enum_non_exhaustive.fc"),
    );
}

#[test]
fn test_error_match_non_exhaustive() {
    test_error_snapshot(
        "match_non_exhaustive",
        include_str!("errors/match_non_exhaustive.fc"),
    );
}

#[test]
fn test_error_match_wrong_arity() {
    test_error_snapshot(
        "match_wrong_arity",
        include_str!("errors/match_wrong_arity.fc"),
    );
}

#[test]
fn test_error_match_move_out_of_ref() {
    test_error_snapshot(
        "match_move_out_of_ref",
        include_str!("errors/match_move_out_of_ref.fc"),
    );
}

#[test]
fn test_error_match_opt_non_exhaustive() {
    test_error_snapshot(
        "match_opt_non_exhaustive",
        include_str!("errors/match_opt_non_exhaustive.fc"),
    );
}

#[test]
fn test_error_enum_recursive_by_value() {
    test_error_snapshot(
        "enum_recursive_by_value",
        include_str!("errors/enum_recursive_by_value.fc"),
    );
}

#[test]
fn test_error_struct_recursive_by_value() {
    // #425: the struct rule matching `enum_recursive_by_value`; its C
    // would have a field of incomplete type.
    test_error_snapshot(
        "struct_recursive_by_value",
        include_str!("errors/struct_recursive_by_value.fc"),
    );
}

#[test]
fn test_error_variant_payload_as_value() {
    test_error_snapshot(
        "variant_payload_as_value",
        include_str!("errors/variant_payload_as_value.fc"),
    );
}

#[test]
fn test_error_extern_fn_unsafe() {
    test_error_snapshot(
        "extern_fn_unsafe",
        include_str!("errors/extern_fn_unsafe.fc"),
    );
}

#[test]
fn test_error_closure_reassigned_capture() {
    test_error_snapshot(
        "closure_reassigned_capture",
        include_str!("errors/closure_reassigned_capture.fc"),
    );
}

#[test]
fn test_error_test_fn_type_error() {
    test_error_snapshot(
        "test_fn_type_error",
        include_str!("errors/test_fn_type_error.fc"),
    );
}

// ---- 1.4 FFI, annotation and tooling batch ----

/// #177: an extern function declared in a `mod` is private to it, and
/// naming it from outside says so (it used to report "cannot call
/// non-function type `void`").
#[test]
fn test_error_extern_private_in_mod() {
    test_error_snapshot(
        "extern_private_in_mod",
        include_str!("errors/extern_private_in_mod.fc"),
    );
}

/// #174: reserved builtins have no expression syntax; the parse error
/// names the word and what to write instead.
#[test]
fn test_error_reserved_unwrap() {
    test_error_snapshot("reserved_unwrap", include_str!("errors/reserved_unwrap.fc"));
}

#[test]
fn test_error_reserved_to_raw() {
    test_error_snapshot("reserved_to_raw", include_str!("errors/reserved_to_raw.fc"));
}

/// #174: `own(T)` is a reserved type with no constructor.
#[test]
fn test_error_reserved_own() {
    test_error_snapshot("reserved_own", include_str!("errors/reserved_own.fc"));
}

/// #170: text after a module header value's closing quote is rejected
/// instead of becoming part of the value.
#[test]
fn test_error_module_header_trailing_text() {
    test_error_snapshot(
        "module_header_trailing_text",
        include_str!("errors/module_header_trailing_text.fc"),
    );
}

/// #195: `@purity(pure)` covers every prelude I/O function, not a list.
#[test]
fn test_error_purity_prelude_io() {
    test_error_snapshot(
        "purity_prelude_io",
        include_str!("errors/purity_prelude_io.fc"),
    );
}

#[test]
fn test_error_spec_call_recursive() {
    // RFC 0023: a contract may call only a function that terminates.
    test_error_snapshot(
        "spec_call_recursive",
        include_str!("errors/spec_call_recursive.fc"),
    );
}

#[test]
fn test_error_spec_call_impure() {
    // RFC 0023: a contract may call only a `@purity(pure)` function.
    test_error_snapshot(
        "spec_call_impure",
        include_str!("errors/spec_call_impure.fc"),
    );
}

#[test]
fn test_error_spec_call_writes() {
    // RFC 0023: a function a contract calls only reads its arguments.
    test_error_snapshot(
        "spec_call_writes",
        include_str!("errors/spec_call_writes.fc"),
    );
}

#[test]
fn test_error_pred_annotated() {
    // RFC 0023: a predicate takes no annotations.
    test_error_snapshot("pred_annotated", include_str!("errors/pred_annotated.fc"));
}

/// #173: P10-003 finds an allocator call nested inside `cast(...)`.
#[test]
fn test_error_p10_alloc_in_cast() {
    test_error_snapshot(
        "p10_alloc_in_cast",
        include_str!("errors/p10_alloc_in_cast.fc"),
    );
}

/// #268: a `@stub` fails a build at V3 (here raised by `@verify(V3)`).
#[test]
fn test_error_stub_at_v3() {
    test_error_snapshot("stub_at_v3", include_str!("errors/stub_at_v3.fc"));
}

/// #268: a claim that waits for a `@stub` is deferred, but a callee that
/// really fails still fails it (the stub hides nothing).
#[test]
fn test_error_stub_hides_no_failure() {
    test_error_snapshot(
        "stub_hides_no_failure",
        include_str!("errors/stub_hides_no_failure.fc"),
    );
}

#[test]
fn test_error_empty_case_label() {
    // #308: fastC cases do not fall through, so `case 2: case 3: {..}`
    // would run nothing for 2; an empty case is an error.
    test_error_snapshot(
        "empty_case_label",
        include_str!("errors/empty_case_label.fc"),
    );
}

#[test]
fn test_error_float_mixed_ieee() {
    // `f64` and `f64ieee` don't mix: the IEEE type's division never traps (RFC 0020).
    test_error_snapshot(
        "float_mixed_ieee",
        include_str!("errors/float_mixed_ieee.fc"),
    );
}

#[test]
fn test_error_export_checked_no_requires() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "export_checked_no_requires",
        include_str!("errors/export_checked_no_requires.fc"),
    );
}

#[test]
fn test_error_reserved_field_err() {
    // #308: `err` as a field name says it is a reserved word.
    test_error_snapshot(
        "reserved_field_err",
        include_str!("errors/reserved_field_err.fc"),
    );
}

#[test]
fn test_error_float_bit_cast_size() {
    // `bit_cast` keeps the size (RFC 0020).
    test_error_snapshot(
        "float_bit_cast_size",
        include_str!("errors/float_bit_cast_size.fc"),
    );
}

#[test]
fn test_error_export_checked_not_pub() {
    // RFC 0024 with #307: only a `pub fn` keeps external linkage.
    test_error_snapshot(
        "export_checked_not_pub",
        include_str!("errors/export_checked_not_pub.fc"),
    );
}

#[test]
fn test_error_export_checked_generic() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "export_checked_generic",
        include_str!("errors/export_checked_generic.fc"),
    );
}

#[test]
fn test_error_reserved_param_bytes() {
    // #308: `bytes` / `opaque` as parameter names say they are reserved.
    test_error_snapshot(
        "reserved_param_opaque",
        include_str!("errors/reserved_param_opaque.fc"),
    );
}

/// #271: a body the verifier does not model fails V3 with how to
/// restructure it (here: pass the address straight to the call).
#[test]
fn test_error_v3_address_in_local() {
    test_error_snapshot(
        "v3_address_in_local",
        include_str!("errors/v3_address_in_local.fc"),
    );
}

#[test]
fn test_error_float_is_nan_int() {
    // `is_nan` takes a float (RFC 0020).
    test_error_snapshot(
        "float_is_nan_int",
        include_str!("errors/float_is_nan_int.fc"),
    );
}

#[test]
fn test_error_bit_cast_width() {
    // RFC 0024 (#325).
    test_error_snapshot("bit_cast_width", include_str!("errors/bit_cast_width.fc"));
}

#[test]
fn test_error_bit_cast_float() {
    // RFC 0024 (#325).
    test_error_snapshot("bit_cast_float", include_str!("errors/bit_cast_float.fc"));
}

#[test]
fn test_error_mul_hi_signed() {
    // RFC 0024 (#325).
    test_error_snapshot("mul_hi_signed", include_str!("errors/mul_hi_signed.fc"));
}

#[test]
fn test_error_become_not_call() {
    // RFC 0024 (#325).
    test_error_snapshot("become_not_call", include_str!("errors/become_not_call.fc"));
}

#[test]
fn test_error_become_signature() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "become_signature",
        include_str!("errors/become_signature.fc"),
    );
}

#[test]
fn test_error_float_rem() {
    // `%` is not defined for floats (RFC 0020).
    test_error_snapshot("float_rem", include_str!("errors/float_rem.fc"));
}

#[test]
fn test_error_float_literal_too_large() {
    // A float literal past the largest `f64` (RFC 0020).
    test_error_snapshot(
        "float_literal_too_large",
        include_str!("errors/float_literal_too_large.fc"),
    );
}

#[test]
fn test_error_become_addr_local() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "become_addr_local",
        include_str!("errors/become_addr_local.fc"),
    );
}

#[test]
fn test_error_float_keyword_as_name() {
    // `signbit` is a keyword since 1.6 (RFC 0020).
    test_error_snapshot(
        "float_keyword_as_name",
        include_str!("errors/float_keyword_as_name.fc"),
    );
}

/// #270 (RFC 0017): a slice view of a vector kept in a local could
/// outlive a push that moves the buffer.
#[test]
fn test_error_view_kept_in_local() {
    test_error_snapshot(
        "view_kept_in_local",
        include_str!("errors/view_kept_in_local.fc"),
    );
}

/// #270 (RFC 0017): `at` reads a vector's element only in a contract.
#[test]
fn test_error_container_at_in_code() {
    test_error_snapshot(
        "container_at_in_code",
        include_str!("errors/container_at_in_code.fc"),
    );
}

#[test]
fn test_error_become_pending_defer() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "become_pending_defer",
        include_str!("errors/become_pending_defer.fc"),
    );
}

#[test]
fn test_error_untrusted_keyword_as_name() {
    // `untrusted` is a hard keyword since 1.6 (RFC 0025, #326).
    test_error_snapshot(
        "untrusted_keyword_as_name",
        include_str!("errors/untrusted_keyword_as_name.fc"),
    );
}

// RFC 0031 (#326): what 2.0 reserves for later releases.

#[test]
fn test_error_reserved_keyword_as_name() {
    test_error_snapshot(
        "reserved_keyword_as_name",
        include_str!("errors/reserved_keyword_as_name.fc"),
    );
}

#[test]
fn test_error_reserved_keyword_namespace() {
    test_error_snapshot(
        "reserved_keyword_namespace",
        include_str!("errors/reserved_keyword_namespace.fc"),
    );
}

#[test]
fn test_error_reserved_annotation() {
    test_error_snapshot(
        "reserved_annotation",
        include_str!("errors/reserved_annotation.fc"),
    );
}

#[test]
fn test_error_reserved_capability_name() {
    test_error_snapshot(
        "reserved_capability_name",
        include_str!("errors/reserved_capability_name.fc"),
    );
}

#[test]
fn test_error_reserved_handle_type() {
    test_error_snapshot(
        "reserved_handle_type",
        include_str!("errors/reserved_handle_type.fc"),
    );
}

/// RFC 0025: untrusted data used as an index; the error names the
/// validator that accepts it.
#[test]
fn test_error_untrusted_index() {
    test_error_snapshot("untrusted_index", include_str!("errors/untrusted_index.fc"));
}

/// RFC 0025: a decision on untrusted data with no validator for its type.
#[test]
fn test_error_untrusted_branch() {
    test_error_snapshot(
        "untrusted_branch",
        include_str!("errors/untrusted_branch.fc"),
    );
}

/// RFC 0025: untrusted data can't instantiate a type parameter.
#[test]
fn test_error_untrusted_generic() {
    test_error_snapshot(
        "untrusted_generic",
        include_str!("errors/untrusted_generic.fc"),
    );
}

/// RFC 0025: a validator without an `@ensures` doesn't say what valid
/// means.
#[test]
fn test_error_validator_no_ensures() {
    test_error_snapshot(
        "validator_no_ensures",
        include_str!("errors/validator_no_ensures.fc"),
    );
}

#[test]
fn test_error_become_ensures_unproven() {
    // RFC 0024 (#325).
    test_error_snapshot(
        "become_ensures_unproven",
        include_str!("errors/become_ensures_unproven.fc"),
    );
}

#[test]
fn actionable_first_run_errors() {
    for (name, source) in [
        (
            "variant_import",
            "mod inventory { enum Event { Added(i32), Empty, } } fn f() { discard(Event_Added(4)); }",
        ),
        // `use inventory::Event;` imports the variants (since 1.6), so
        // did-you-mean finds them.
        (
            "variant_typo",
            "mod inventory { enum Event { Added(i32), Empty, } } use inventory::Event; fn f() { discard(Event_Addd(4)); }",
        ),
        (
            "shadow_module",
            "fn f() { let vec: i32 = 1; discard(vec::new(0)); }",
        ),
        ("missing_import", "use vec::length; fn f() {}"),
        ("missing_member", "fn f() { discard(vec::size(1)); }"),
        ("std_prefix", "use std::io::println; fn f() {}"),
        ("missing_module", "mod helpers; fn f() { helpers::f(); }"),
        ("c_decl", "fn f() { int total = 0; }"),
        ("implicit_void", "fn f() { return 42; }"),
        ("c_null", "fn f() -> raw(u8) { return NULL; }"),
        ("raw_zero", "fn f(p: raw(u8)) -> bool { return p == 0; }"),
        (
            "unsafe_deref",
            "fn f(p: raw(i32)) -> i32 { return deref(p); }",
        ),
        ("array_syntax", "fn f(a: [i32; 3]) {}"),
        ("printf_escape", r#"fn f() { printf("hello\n"); }"#),
        // 1.6 prelude modules and builtins are suggested too.
        ("module_typo", "use utf61::decode_at; fn f() {}"),
        (
            "member_typo",
            "fn f() { io::pritnln(cstr(\"hi\")); discard(pritnln); }",
        ),
        (
            "type_argument",
            "fn f() -> i32 { return bitcast(i32, 1.0); }",
        ),
    ] {
        test_error_snapshot(name, source);
    }
}
