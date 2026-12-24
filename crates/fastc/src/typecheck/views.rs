//! Slice views of vectors and strings (RFC 0017, since 1.6).
//!
//! `vec::as_bytes(addrm(v))` and `str::as_bytes(addrm(s))` give a
//! `slice(u8)` over the vector's buffer, so a function over a slice (a
//! byte-level spec, say) can run on data read at run time. The buffer
//! moves when the vector grows and is freed when it is released, so a
//! view must not outlive any change to the vector. fastC has no borrow
//! checker, so the rule is syntactic and simple:
//!
//! - a view may only be written as an argument of a call, directly
//!   (`parse(str::as_bytes(addrm(line)))`), never stored in a local, a
//!   field or a return value;
//! - no other argument of that call can change the vector: each is
//!   another view, or of a type nothing can be written through (no
//!   `mref`, `rawm`, slice, function pointer, or struct or vector passed
//!   by value, which the callee would own and could release);
//! - the call's result holds no reference, pointer or slice, so the view
//!   can't come back out of it.
//!
//! During the call the callee can then reach the vector only through the
//! view: it can read and write the elements, never move or free the
//! buffer. Escape analysis (RFC 0007) already keeps the callee from
//! storing the slice anywhere that outlives the call, and fastC has no
//! mutable globals.

use std::collections::{HashMap, HashSet};

use crate::ast::{EnumDecl, Expr, FnDecl, Span, TypeExpr};
use crate::diag::CompileError;

use super::table::FnTypes;

/// The functions that make a view.
pub(crate) const VIEW_FNS: &[&str] = &["vec::as_bytes", "str::as_bytes"];

/// The hint every view error carries.
const HINT: &str = "pass the view straight to the function that reads it, \
                    `f(str::as_bytes(addrm(line)))`, with no other argument that could change \
                    the vector (an `mref`, a slice, a pointer, a struct by value) and a result \
                    that holds no reference; the view points into the vector's buffer, which \
                    moves when it grows (RFC 0017)";

/// Is `e` a call that makes a view?
fn is_view(e: &Expr) -> bool {
    match strip_parens(e) {
        Expr::Call { callee, .. } => {
            crate::vir::lower::callee_name(callee).is_some_and(|n| VIEW_FNS.contains(&n.as_str()))
        }
        _ => false,
    }
}

fn strip_parens(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip_parens(inner),
        other => other,
    }
}

/// Does `ty` hold a reference, pointer or slice (a view could ride out in
/// it)?
fn holds_reference(ty: &TypeExpr, enums: &HashMap<String, EnumDecl>) -> bool {
    holds_reference_in(ty, enums, &mut HashSet::new())
}

fn holds_reference_in(
    ty: &TypeExpr,
    enums: &HashMap<String, EnumDecl>,
    seen: &mut HashSet<String>,
) -> bool {
    let holds_reference =
        |t: &TypeExpr, seen: &mut HashSet<String>| holds_reference_in(t, enums, seen);
    match ty {
        TypeExpr::Ref(_)
        | TypeExpr::Mref(_)
        | TypeExpr::Raw(_)
        | TypeExpr::Rawm(_)
        | TypeExpr::Slice(_)
        | TypeExpr::Own(_)
        | TypeExpr::Fn { .. } => true,
        TypeExpr::Opt(t) | TypeExpr::Untrusted(t) | TypeExpr::Arr(t, _) => holds_reference(t, seen),
        TypeExpr::Res(a, b) => holds_reference(a, seen) || holds_reference(b, seen),
        // A generic enum holds what its payloads hold at these arguments,
        // its own payload types included (RFC 0011).
        TypeExpr::NamedGeneric(n, args) if enums.contains_key(n) => {
            seen.insert(format!("{}{:?}", n, args))
                && crate::typecheck::payload_types(&enums[n], args)
                    .iter()
                    .any(|t| holds_reference(t, seen))
        }
        TypeExpr::NamedGeneric(_, args) => args.iter().any(|a| holds_reference(a, seen)),
        // A struct may hold one.
        TypeExpr::Named(_) => true,
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
    }
}

/// The view errors of `f`'s body.
pub(crate) fn check_fn(
    f: &FnDecl,
    types: Option<&FnTypes>,
    enums: &HashMap<String, EnumDecl>,
    source: &str,
) -> Vec<CompileError> {
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut calls: Vec<&Expr> = Vec::new();
    let mut todo: Vec<&Expr> = exprs;
    while let Some(e) = todo.pop() {
        if let Expr::Call { .. } = e {
            calls.push(e);
        }
        todo.extend(e.children());
    }
    let mut allowed: HashSet<Span> = HashSet::new();
    let mut errors = Vec::new();
    let ty = |e: &Expr| types.and_then(|t| t.get(e));
    for call in &calls {
        let Expr::Call { args, span, .. } = call else {
            continue;
        };
        let views: Vec<&Expr> = args.iter().filter(|a| is_view(a)).collect();
        if views.is_empty() || is_view(call) {
            continue;
        }
        let mut why = None;
        for a in args.iter().filter(|a| !is_view(a)) {
            match ty(a) {
                Some(t) if !crate::vir::lower::writable(t) => {}
                Some(t) => {
                    why = Some(format!(
                        "another argument, of type `{}`, could change the vector",
                        t
                    ));
                    break;
                }
                None => {
                    why = Some("another argument's type is not known".to_string());
                    break;
                }
            }
        }
        if why.is_none() {
            match ty(call) {
                Some(t) if holds_reference(t, enums) => {
                    why = Some(format!(
                        "the call returns `{}`, which could hold the view",
                        t
                    ));
                }
                Some(_) => {}
                None => why = Some("the call's result type is not known".to_string()),
            }
        }
        match why {
            None => allowed.extend(views.iter().map(|v| v.span())),
            Some(w) => errors.push(CompileError::type_error_with_hint(
                format!("a slice view of a vector can't be passed here: {}", w),
                span.clone(),
                source,
                HINT,
            )),
        }
    }
    for call in calls {
        if is_view(call) && !allowed.contains(&call.span()) {
            // Reported above when it was an argument of a refused call.
            let reported = errors.iter().any(|e| {
                matches!(e, CompileError::Type { span, .. }
                    if span.start <= call.span().start && call.span().end <= span.end)
            });
            if !reported {
                errors.push(CompileError::type_error_with_hint(
                    "a slice view of a vector (`vec::as_bytes` / `str::as_bytes`) can only be \
                     passed straight to a call"
                        .to_string(),
                    call.span(),
                    source,
                    HINT,
                ));
            }
        }
    }
    errors
}
