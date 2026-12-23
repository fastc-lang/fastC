//! Untrusted and validated types (#314, RFC 0025).
//!
//! `untrusted(T)` is the type of data a peer controls: bytes read from a
//! socket, a file or another process, or returned by a foreign function
//! declared to return peer data. The type checker enforces one rule: **no
//! decision is made on untrusted data before a validator has looked at
//! it.** Outside a validator an `untrusted(T)` value can be
//!
//! - copied, moved and stored where `untrusted(T)` is expected;
//! - passed to a parameter of type `untrusted(T)` (a `T` may be passed
//!   there too: trusted data can always be treated as untrusted);
//! - projected: a field of an untrusted struct (or a `match` binder of a
//!   payload declared `untrusted(T)`), an element of an untrusted
//!   slice or array (at a trusted index), the target of an untrusted
//!   reference, each of them untrusted again;
//! - measured: the `.len` of an untrusted slice or `Vec` is the size of
//!   the buffer the runtime filled, so it is trusted.
//!
//! Anything else is an error that names the validators that accept the
//! value: a condition, a `switch`, a `match` or `if let` (and `is`), an
//! operand of an operator (so no comparison, no arithmetic), an index, a
//! cast to a trusted type, a call to a function that takes `T`, a generic
//! call (inside, a `T` could be compared or used as an index), a return as
//! `T` and a store into a trusted place (an enum payload too).
//!
//! A **validator** is a function marked `@validator` that takes at least
//! one untrusted parameter and returns a trusted type. Inside it,
//! `untrusted(T)` reads as `T`. It must say what "valid" means: an
//! `@ensures` (its own or its spec's) or a refined return type, so the
//! verifier proves, at every level that proves contracts, that what it
//! returns meets that meaning.
//!
//! The prelude is trusted (it is in the trusted computing base already):
//! its functions read untrusted values like validators do. One of them is
//! the escape hatch, `peer::assume_valid(x)`, which returns `x` as
//! trusted without validating it. Every call is listed in the assumptions
//! ledger (kind `assumed_valid`) and in `fastc caps`.
//!
//! Once a program is accepted, [`erase_file`] replaces every
//! `untrusted(T)` with `T`: the rule is a compile-time discipline with no
//! run-time representation, so mono, lowering, VIR and every backend see
//! the program they saw before 1.6.

use crate::ast::{
    Block, ElseBranch, Expr, ExternItem, File, FnDecl, ForInit, Item, Stmt, TypeExpr,
};

/// The annotation string of `@validator` in [`FnDecl::annotations`].
pub const VALIDATOR: &str = "validator";

/// The escape hatch: returns its untrusted argument as trusted.
pub const ASSUME_VALID: &str = "peer::assume_valid";

/// Is `f` declared `@validator`?
pub fn is_validator(f: &FnDecl) -> bool {
    f.annotations.iter().any(|a| a == VALIDATOR)
}

/// `ty` with its outermost `untrusted` in canonical position: a reference
/// to untrusted data is an untrusted reference (`ref(untrusted(T))` is
/// `untrusted(ref(T))`), and `untrusted(untrusted(T))` is
/// `untrusted(T)`. Mutable references keep their shape: a write through
/// `mref(untrusted(T))` writes untrusted data.
pub fn norm(ty: &TypeExpr) -> TypeExpr {
    match ty {
        TypeExpr::Untrusted(inner) => match norm(inner) {
            TypeExpr::Untrusted(t) => TypeExpr::Untrusted(t),
            t => TypeExpr::Untrusted(Box::new(t)),
        },
        TypeExpr::Ref(inner) => match norm(inner) {
            TypeExpr::Untrusted(t) => TypeExpr::Untrusted(Box::new(TypeExpr::Ref(t))),
            t => TypeExpr::Ref(Box::new(t)),
        },
        other => other.clone(),
    }
}

/// The `T` of an untrusted `ty` (after [`norm`]), or `None` when `ty` is
/// not untrusted at the top.
pub fn payload(ty: &TypeExpr) -> Option<TypeExpr> {
    match norm(ty) {
        TypeExpr::Untrusted(t) => Some(*t),
        _ => None,
    }
}

/// Is `ty` untrusted at the top (after [`norm`])?
pub fn is_untrusted(ty: &TypeExpr) -> bool {
    payload(ty).is_some()
}

/// `untrusted(ty)`, in canonical form.
pub fn wrap(ty: TypeExpr) -> TypeExpr {
    norm(&TypeExpr::Untrusted(Box::new(ty)))
}

/// Does `untrusted` appear anywhere in `ty`?
pub fn contains(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Untrusted(_) => true,
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Rawm(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Arr(t, _) => contains(t),
        TypeExpr::Res(a, b) => contains(a) || contains(b),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(contains),
        TypeExpr::Fn { params, ret, .. } => params.iter().any(contains) || contains(ret),
        TypeExpr::Primitive(_) | TypeExpr::Named(_) | TypeExpr::Void | TypeExpr::Infer => false,
    }
}

/// `ty` with every `untrusted(T)` replaced by `T`.
pub fn erase(ty: &TypeExpr) -> TypeExpr {
    if !contains(ty) {
        return ty.clone();
    }
    let b = |t: &TypeExpr| Box::new(erase(t));
    match ty {
        TypeExpr::Untrusted(t) => erase(t),
        TypeExpr::Ref(t) => TypeExpr::Ref(b(t)),
        TypeExpr::Mref(t) => TypeExpr::Mref(b(t)),
        TypeExpr::Raw(t) => TypeExpr::Raw(b(t)),
        TypeExpr::Rawm(t) => TypeExpr::Rawm(b(t)),
        TypeExpr::Own(t) => TypeExpr::Own(b(t)),
        TypeExpr::Slice(t) => TypeExpr::Slice(b(t)),
        TypeExpr::Opt(t) => TypeExpr::Opt(b(t)),
        TypeExpr::Arr(t, n) => TypeExpr::Arr(b(t), n.clone()),
        TypeExpr::Res(t, e) => TypeExpr::Res(b(t), b(e)),
        TypeExpr::NamedGeneric(n, args) => {
            TypeExpr::NamedGeneric(n.clone(), args.iter().map(erase).collect())
        }
        TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => TypeExpr::Fn {
            is_unsafe: *is_unsafe,
            params: params.iter().map(erase).collect(),
            ret: b(ret),
        },
        TypeExpr::Primitive(_) | TypeExpr::Named(_) | TypeExpr::Void | TypeExpr::Infer => {
            ty.clone()
        }
    }
}

/// Does `ty` mention a mutable reference or a mutable raw pointer in its
/// own structure (not through struct fields)?
pub fn has_writable_pointer(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Mref(_) | TypeExpr::Rawm(_) => true,
        TypeExpr::Ref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Arr(t, _)
        | TypeExpr::Untrusted(t) => has_writable_pointer(t),
        TypeExpr::Res(a, b) => has_writable_pointer(a) || has_writable_pointer(b),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(has_writable_pointer),
        TypeExpr::Fn { .. }
        | TypeExpr::Primitive(_)
        | TypeExpr::Named(_)
        | TypeExpr::Void
        | TypeExpr::Infer => false,
    }
}

/// Does `actual` hold untrusted data somewhere `expected` holds trusted
/// data of the same shape (so using it there would launder it)?
pub fn launders(actual: &TypeExpr, expected: &TypeExpr) -> bool {
    match (norm(actual), norm(expected)) {
        (TypeExpr::Untrusted(_), e) if !matches!(e, TypeExpr::Untrusted(_)) => true,
        (TypeExpr::Untrusted(a), TypeExpr::Untrusted(e)) => launders(&a, &e),
        (a, TypeExpr::Untrusted(e)) => launders(&a, &e),
        (TypeExpr::Ref(a), TypeExpr::Ref(e))
        | (TypeExpr::Mref(a), TypeExpr::Mref(e))
        | (TypeExpr::Raw(a), TypeExpr::Raw(e))
        | (TypeExpr::Rawm(a), TypeExpr::Rawm(e))
        | (TypeExpr::Own(a), TypeExpr::Own(e))
        | (TypeExpr::Slice(a), TypeExpr::Slice(e))
        | (TypeExpr::Opt(a), TypeExpr::Opt(e))
        | (TypeExpr::Arr(a, _), TypeExpr::Arr(e, _)) => launders(&a, &e),
        (TypeExpr::Res(a1, a2), TypeExpr::Res(e1, e2)) => launders(&a1, &e1) || launders(&a2, &e2),
        (TypeExpr::NamedGeneric(_, a), TypeExpr::NamedGeneric(_, e)) => {
            a.iter().zip(e.iter()).any(|(a, e)| launders(a, e))
        }
        (
            TypeExpr::Fn {
                params: ap,
                ret: ar,
                ..
            },
            TypeExpr::Fn {
                params: ep,
                ret: er,
                ..
            },
        ) => launders(&ar, &er) || ap.iter().zip(ep.iter()).any(|(a, e)| launders(e, a)),
        _ => false,
    }
}

/// Does the type of a validator's parameter `param` accept a value of
/// type `untrusted(value)`, ignoring references (so a validator taking
/// `untrusted(ref(Str))` is offered for an `untrusted(Str)`)?
pub fn accepts(param: &TypeExpr, value: &TypeExpr) -> bool {
    fn strip(t: &TypeExpr) -> &TypeExpr {
        match t {
            TypeExpr::Ref(t) | TypeExpr::Mref(t) | TypeExpr::Untrusted(t) => strip(t),
            t => t,
        }
    }
    is_untrusted(param) && strip(&erase(param)).to_string() == strip(&erase(value)).to_string()
}

/// One validator, for diagnostics and reports.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatorSig {
    /// As code calls it: `parse_tab`, `ipc::parse_tab`.
    pub name: String,
    /// The parameter types, as written.
    pub params: Vec<TypeExpr>,
    /// The return type, as written.
    pub ret: TypeExpr,
}

impl ValidatorSig {
    /// `parse_tab(untrusted(slice(u8))) -> res(Tab, E)`.
    pub fn signature(&self) -> String {
        format!(
            "{}({}) -> {}",
            self.name,
            self.params
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", "),
            self.ret
        )
    }
}

/// Every `@validator` function of `items`, with module paths, outside the
/// prelude (`prelude_base`: spans at or past it are the prelude's).
pub fn validators(items: &[Item], prelude_base: usize) -> Vec<ValidatorSig> {
    fn walk(items: &[Item], path: &mut Vec<String>, base: usize, out: &mut Vec<ValidatorSig>) {
        let q = |path: &[String], name: &str| {
            if path.is_empty() {
                name.to_string()
            } else {
                format!("{}::{}", path.join("::"), name)
            }
        };
        for item in items {
            match item {
                Item::Fn(f) if is_validator(f) && f.span.start < base => out.push(ValidatorSig {
                    name: q(path, &f.name),
                    params: f.params.iter().map(|p| p.ty.clone()).collect(),
                    ret: f.return_type.clone(),
                }),
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, base, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(items, &mut Vec::new(), prelude_base, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The hint of an error about a value of type `ty` (untrusted): the
/// validators that accept it, or how to declare one.
pub fn validate_hint(ty: &TypeExpr, validators: &[ValidatorSig]) -> String {
    let shown = norm(ty);
    let matching: Vec<&ValidatorSig> = validators
        .iter()
        .filter(|v| v.params.iter().any(|p| accepts(p, &shown)))
        .collect();
    let rule = "Untrusted data can only be copied, measured (`.len`), projected (a field or \
                element is untrusted too) and passed where `untrusted(...)` is expected";
    if let Some(first) = matching.first() {
        let others: Vec<String> = matching[1..]
            .iter()
            .take(2)
            .map(|v| format!("`{}`", v.name))
            .collect();
        format!(
            "validate it first: call the validator `{}`{} and use the value it returns \
             (`if let ok(v) = ...`). {}",
            first.signature(),
            if others.is_empty() {
                String::new()
            } else {
                format!(" (or {})", others.join(", "))
            },
            rule
        )
    } else {
        let payload = payload(&shown).unwrap_or_else(|| erase(&shown));
        let known = if validators.is_empty() {
            String::new()
        } else {
            format!(
                " (the validators here take other types: {})",
                validators
                    .iter()
                    .take(3)
                    .map(|v| format!("`{}`", v.signature()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        format!(
            "declare a validator{}: `@validator @ensures(...) fn check(v: {}) -> res(T, E)`; \
             inside it the value reads as `{}`, and its `@ensures` says what valid means. {}. \
             (`peer::assume_valid(v)` skips validation; it is listed in the assumptions ledger)",
            known, shown, payload, rule
        )
    }
}

/// Replace every `untrusted(T)` in `file` with `T` (see the module docs).
pub fn erase_file(file: &mut File) {
    erase_items(&mut file.items);
}

fn erase_items(items: &mut [Item]) {
    for item in items {
        match item {
            Item::Fn(f) => erase_fn(f),
            Item::Struct(s) => s.fields.iter_mut().for_each(|f| erase_in(&mut f.ty)),
            Item::Const(c) => erase_in(&mut c.ty),
            Item::Extern(block) => {
                for ext in &mut block.items {
                    match ext {
                        ExternItem::Fn(p) => {
                            p.params.iter_mut().for_each(|x| erase_in(&mut x.ty));
                            erase_in(&mut p.return_type);
                        }
                        ExternItem::Struct(s) => {
                            s.fields.iter_mut().for_each(|f| erase_in(&mut f.ty))
                        }
                        ExternItem::Enum(_) | ExternItem::Opaque(_) => {}
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &mut m.body {
                    erase_items(body);
                }
            }
            Item::Impl(b) => b.methods.iter_mut().for_each(erase_fn),
            Item::Trait(t) => {
                for p in &mut t.methods {
                    p.params.iter_mut().for_each(|x| erase_in(&mut x.ty));
                    erase_in(&mut p.return_type);
                }
            }
            Item::TypeAlias(a) => erase_in(&mut a.ty),
            // A payload may be `untrusted(T)`, like a struct field (RFC 0011).
            Item::Enum(e) => e
                .variants
                .iter_mut()
                .flat_map(|v| v.fields.iter_mut().flatten())
                .for_each(erase_in),
            Item::Opaque(_) | Item::Use(_) => {}
        }
    }
}

/// Erase `untrusted` from one function's signature and body.
pub fn erase_fn(f: &mut FnDecl) {
    f.params.iter_mut().for_each(|p| erase_in(&mut p.ty));
    erase_in(&mut f.return_type);
    f.requires.iter_mut().for_each(erase_expr);
    f.ensures.iter_mut().for_each(erase_expr);
    erase_block(&mut f.body);
}

fn erase_in(ty: &mut TypeExpr) {
    if contains(ty) {
        *ty = erase(ty);
    }
}

fn erase_block(b: &mut Block) {
    b.stmts.iter_mut().for_each(erase_stmt);
}

fn erase_stmt(s: &mut Stmt) {
    match s {
        Stmt::Let { ty, init, .. } | Stmt::GhostLet { ty, init, .. } => {
            erase_in(ty);
            erase_expr(init);
        }
        Stmt::Assign { lhs, rhs, .. } => {
            erase_expr(lhs);
            erase_expr(rhs);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            erase_expr(cond);
            erase_block(then_block);
            match else_block {
                Some(ElseBranch::ElseIf(inner)) => erase_stmt(inner),
                Some(ElseBranch::Else(b)) => erase_block(b),
                None => {}
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            erase_expr(expr);
            erase_block(then_block);
            if let Some(b) = else_block {
                erase_block(b);
            }
        }
        Stmt::While {
            cond,
            body,
            invariants,
            ..
        } => {
            erase_expr(cond);
            invariants.iter_mut().for_each(erase_expr);
            erase_block(body);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            ..
        } => {
            match init {
                Some(ForInit::Let { ty, init, .. }) => {
                    erase_in(ty);
                    erase_expr(init);
                }
                Some(ForInit::Assign { lhs, rhs }) => {
                    erase_expr(lhs);
                    erase_expr(rhs);
                }
                Some(ForInit::Call(e)) => erase_expr(e),
                None => {}
            }
            if let Some(c) = cond {
                erase_expr(c);
            }
            match step {
                Some(crate::ast::ForStep::Assign { lhs, rhs }) => {
                    erase_expr(lhs);
                    erase_expr(rhs);
                }
                Some(crate::ast::ForStep::Call(e)) => erase_expr(e),
                None => {}
            }
            invariants.iter_mut().for_each(erase_expr);
            erase_block(body);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            erase_expr(expr);
            for c in cases {
                c.stmts.iter_mut().for_each(erase_stmt);
            }
            if let Some(d) = default {
                d.iter_mut().for_each(erase_stmt);
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            erase_expr(scrutinee);
            for arm in arms {
                erase_block(&mut arm.body);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                erase_expr(v);
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => erase_block(body),
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => erase_expr(expr),
        Stmt::Assert { cond, .. } => erase_expr(cond),
        Stmt::Block(b) => erase_block(b),
    }
}

fn erase_expr(e: &mut Expr) {
    match e {
        Expr::Cast { ty, .. }
        | Expr::SizeOf { ty, .. }
        | Expr::None { ty, .. }
        | Expr::Null { ty, .. }
        | Expr::FloatFn {
            op: crate::ast::FloatFn::BitCast(ty),
            ..
        } => erase_in(ty),
        Expr::Closure {
            params, ret, body, ..
        } => {
            params.iter_mut().for_each(|p| erase_in(&mut p.ty));
            erase_in(ret);
            erase_block(body);
        }
        _ => {}
    }
    for c in e.children_mut() {
        erase_expr(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;

    fn u8t() -> TypeExpr {
        TypeExpr::Primitive(PrimitiveType::U8)
    }

    #[test]
    fn references_to_untrusted_data_are_untrusted_references() {
        let t = TypeExpr::Ref(Box::new(TypeExpr::Untrusted(Box::new(u8t()))));
        assert_eq!(norm(&t).to_string(), "untrusted(ref(u8))");
        let m = TypeExpr::Mref(Box::new(TypeExpr::Untrusted(Box::new(u8t()))));
        assert_eq!(norm(&m).to_string(), "mref(untrusted(u8))");
        assert!(!is_untrusted(&m));
        assert!(contains(&m));
        assert_eq!(erase(&m).to_string(), "mref(u8)");
        let twice = TypeExpr::Untrusted(Box::new(TypeExpr::Untrusted(Box::new(u8t()))));
        assert_eq!(norm(&twice).to_string(), "untrusted(u8)");
    }

    #[test]
    fn a_validator_is_offered_for_the_type_it_takes() {
        let s = TypeExpr::Slice(Box::new(u8t()));
        let param = TypeExpr::Untrusted(Box::new(s.clone()));
        assert!(accepts(&param, &TypeExpr::Untrusted(Box::new(s.clone()))));
        let by_ref = TypeExpr::Untrusted(Box::new(TypeExpr::Ref(Box::new(s.clone()))));
        assert!(accepts(&by_ref, &TypeExpr::Untrusted(Box::new(s))));
        assert!(!accepts(&param, &TypeExpr::Untrusted(Box::new(u8t()))));
    }
}
