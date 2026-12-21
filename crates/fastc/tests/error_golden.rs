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
fn test_error_missing_struct_field() {
    test_error_snapshot(
        "missing_struct_field",
        include_str!("errors/missing_struct_field.fc"),
    );
}

#[test]
fn test_error_enum_payload_variant() {
    test_error_snapshot(
        "enum_payload_variant",
        include_str!("errors/enum_payload_variant.fc"),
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
