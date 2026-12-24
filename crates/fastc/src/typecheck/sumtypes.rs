//! Sum types: enum variants with payloads, and `match` (RFC 0011, since
//! 1.6).
//!
//! - An enum whose variants carry data is checked here: payload types
//!   are values (no `void`, no arrays by value), the enum can't contain
//!   itself by value, and it has no `@repr`.
//! - `E_V(a, b)` constructs a payload variant; `E_W` is a unit variant.
//! - `match e { ... }` is exhaustive: every variant has exactly one arm,
//!   or a final `_` covers what is left (and something is left). Binders
//!   are by value and typed from the payload.
//! - `is(e, E_V)` tests the variant.

use std::collections::{HashMap, HashSet};

use crate::ast::{Block, EnumDecl, Expr, MatchArm, PatternKind, TypeExpr, Variant};
use crate::lexer::Span;
use crate::resolve::{Symbol, SymbolKind};

use super::TypeChecker;

/// The enum and index of the variant whose canonical (qualified) name is
/// `name` (`E_V`, `m::E_V`), among `enums` (keyed by canonical enum
/// name).
pub(crate) fn find_variant<'a>(
    enums: &'a HashMap<String, EnumDecl>,
    name: &str,
) -> Option<(&'a str, usize, &'a Variant)> {
    // `m::E_V` is variant `V` of `m::E`: the enum is a prefix up to an
    // `_`. Variant and enum names may contain `_` themselves, so try
    // every split.
    for (i, _) in name.match_indices('_') {
        let (enum_name, rest) = (&name[..i], &name[i + 1..]);
        if let Some((key, decl)) = enums.get_key_value(enum_name)
            && let Some(idx) = decl.variants.iter().position(|v| v.name == rest)
        {
            return Some((key.as_str(), idx, &decl.variants[idx]));
        }
    }
    None
}

/// Does `decl` have a variant that carries data?
pub(crate) fn has_payload(decl: &EnumDecl) -> bool {
    decl.variants.iter().any(|v| v.fields.is_some())
}

/// The enum named by `ty`, through one `ref` / `mref`, with whether it was
/// behind a reference.
pub(crate) fn enum_of<'a>(
    enums: &'a HashMap<String, EnumDecl>,
    ty: &TypeExpr,
) -> Option<(&'a str, &'a EnumDecl, bool)> {
    let (inner, through_ref) = match ty {
        TypeExpr::Ref(t) | TypeExpr::Mref(t) => (t.as_ref(), true),
        t => (t, false),
    };
    match inner {
        TypeExpr::Named(n) => enums
            .get_key_value(n)
            .map(|(k, d)| (k.as_str(), d, through_ref)),
        _ => None,
    }
}

/// The types an arm's binders get, by name (`_` binders skipped), for a
/// pattern over a scrutinee of type `ty`. `None` when the pattern doesn't
/// fit (the type checker has reported it).
pub(crate) fn binder_types(
    enums: &HashMap<String, EnumDecl>,
    scrutinee: &TypeExpr,
    kind: &PatternKind,
) -> Option<Vec<(String, TypeExpr)>> {
    let PatternKind::Variant {
        name,
        binders: Some(binders),
    } = kind
    else {
        return Some(Vec::new());
    };
    let (enum_name, _, _) = enum_of(enums, scrutinee)?;
    let (owner, _, variant) = find_variant(enums, name)?;
    if owner != enum_name {
        return None;
    }
    let fields = variant.fields.as_ref()?;
    if fields.len() != binders.len() {
        return None;
    }
    Some(
        binders
            .iter()
            .zip(fields)
            .filter(|(b, _)| b.as_str() != "_")
            .map(|(b, t)| (b.clone(), t.clone()))
            .collect(),
    )
}

/// How a pattern for `variant` of `enum_name` is written in a hint:
/// `E_V(_, _)` or `E_W`.
fn arm_text(written_enum: &str, v: &Variant) -> String {
    match &v.fields {
        Some(f) => format!(
            "{}_{}({})",
            written_enum,
            v.name,
            vec!["_"; f.len()].join(", ")
        ),
        None => format!("{}_{}", written_enum, v.name),
    }
}

impl TypeChecker<'_> {
    /// Check an enum declaration (RFC 0011). `name` is its canonical name.
    pub(super) fn check_enum(&mut self, decl: &EnumDecl, name: &str, is_extern: bool) {
        if !has_payload(decl) {
            return;
        }
        if is_extern {
            for v in decl.variants.iter().filter(|v| v.fields.is_some()) {
                self.error_with_hint(
                    format!(
                        "variant `{}` of enum `{}` carries data, which an extern (C) enum can't",
                        v.name, decl.name
                    ),
                    v.span.clone(),
                    "an enum in an `extern` block is a C enum: its variants are plain names",
                );
            }
            return;
        }
        if decl.repr.is_some() {
            self.error_with_hint(
                format!(
                    "`@repr` can't be given to enum `{}`: its variants carry data",
                    decl.name
                ),
                decl.span.clone(),
                "an enum with payloads is a tagged union in C; `@repr` sets the integer type \
                 of an enum whose variants are plain names",
            );
        }
        let mut reported: HashSet<String> = HashSet::new();
        for v in &decl.variants {
            let Some(fields) = &v.fields else { continue };
            if fields.is_empty() {
                self.error_with_hint(
                    format!(
                        "variant `{}` of enum `{}` has empty parentheses",
                        v.name, decl.name
                    ),
                    v.span.clone(),
                    format!(
                        "a variant without data is written without parentheses: `{}`",
                        v.name
                    ),
                );
            }
            for ty in fields {
                self.reject_void_value(ty, "variant payload", &v.span);
                if matches!(ty, TypeExpr::Arr(..)) {
                    self.reject_array_payload("held by an enum variant", &v.span);
                }
                self.reject_array_types(ty, &v.span);
                if self.contains_by_value(ty, name, &mut HashSet::new())
                    && !reported.contains(&v.name)
                {
                    reported.insert(v.name.clone());
                    self.error_with_hint(
                        format!(
                            "enum `{}` contains itself by value (`{}_{}` holds a `{}`), so it \
                             has no finite size",
                            decl.name, decl.name, v.name, ty
                        ),
                        v.span.clone(),
                        format!(
                            "keep the nodes in an arena (`Vec[{}]`) and refer to them by index \
                             (`usize`), or hold a `Vec[{}]`",
                            decl.name, decl.name
                        ),
                    );
                }
            }
        }
    }

    /// Does a value of type `ty` hold a `target` by value (directly, or
    /// in a struct field, an enum payload, an `opt` / `res` or an array)?
    /// References, pointers, slices and the prelude's containers (which
    /// hold a pointer) break the chain.
    fn contains_by_value(&self, ty: &TypeExpr, target: &str, seen: &mut HashSet<String>) -> bool {
        match ty {
            TypeExpr::Named(n) => {
                if n == target {
                    return true;
                }
                if !seen.insert(n.clone()) {
                    return false;
                }
                if let Some(s) = self.struct_decls.get(n) {
                    let fields: Vec<TypeExpr> = s.fields.iter().map(|f| f.ty.clone()).collect();
                    return fields
                        .iter()
                        .any(|f| self.contains_by_value(f, target, seen));
                }
                if let Some(e) = self.enum_decls.get(n) {
                    let payloads: Vec<TypeExpr> = e
                        .variants
                        .iter()
                        .flat_map(|v| v.fields.iter().flatten().cloned())
                        .collect();
                    return payloads
                        .iter()
                        .any(|p| self.contains_by_value(p, target, seen));
                }
                false
            }
            TypeExpr::NamedGeneric(n, args) => {
                let Some(s) = self.struct_decls.get(n) else {
                    return false;
                };
                let params: Vec<String> = s.generics.iter().map(|g| g.name.clone()).collect();
                let subst: HashMap<String, TypeExpr> =
                    params.into_iter().zip(args.iter().cloned()).collect();
                let fields: Vec<TypeExpr> = s
                    .fields
                    .iter()
                    .map(|f| super::substitute(&f.ty, &subst))
                    .collect();
                fields
                    .iter()
                    .any(|f| self.contains_by_value(f, target, seen))
            }
            TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                self.contains_by_value(t, target, seen)
            }
            TypeExpr::Res(a, b) => {
                self.contains_by_value(a, target, seen) || self.contains_by_value(b, target, seen)
            }
            _ => false,
        }
    }

    /// The enum and variant `name` (canonical) names, if it is a variant.
    fn variant(&self, name: &str) -> Option<(String, usize, Variant)> {
        find_variant(&self.enum_decls, name).map(|(e, i, v)| (e.to_string(), i, v.clone()))
    }

    /// `E_V` used as a value: a unit variant is a value of the enum; a
    /// payload variant must be called. `None` when `name` is not a
    /// variant.
    pub(super) fn check_variant_value(&mut self, name: &str, span: &Span) -> Option<TypeExpr> {
        let (enum_name, _, v) = self.variant(name)?;
        if let Some(fields) = &v.fields {
            let written = self.as_written(name, span).to_string();
            self.error_with_hint(
                format!(
                    "variant `{}` carries data: build it with `{}(...)`",
                    written, written
                ),
                span.clone(),
                format!(
                    "`{}` takes {} value{}",
                    written,
                    fields.len(),
                    if fields.len() == 1 { "" } else { "s" }
                ),
            );
        }
        Some(TypeExpr::Named(enum_name))
    }

    /// A call whose callee is variant `name`: a constructor (RFC 0011).
    /// `None` when `name` is not a variant.
    pub(super) fn check_constructor(
        &mut self,
        name: &str,
        callee: &Expr,
        args: &[Expr],
        span: &Span,
    ) -> Option<TypeExpr> {
        let (enum_name, _, v) = self.variant(name)?;
        let written = self.as_written(name, &callee.span()).to_string();
        let ret = TypeExpr::Named(enum_name);
        let Some(fields) = &v.fields else {
            self.error_with_hint(
                format!("variant `{}` carries no data", written),
                span.clone(),
                format!("write `{}` without parentheses", written),
            );
            for a in args {
                self.infer_expr(a);
            }
            return Some(ret);
        };
        self.record_type(
            callee,
            &TypeExpr::Fn {
                is_unsafe: false,
                params: fields.clone(),
                ret: Box::new(ret.clone()),
            },
        );
        if args.len() != fields.len() {
            self.error_with_hint(
                format!(
                    "variant `{}` takes {} value{}, got {}",
                    written,
                    fields.len(),
                    if fields.len() == 1 { "" } else { "s" },
                    args.len()
                ),
                span.clone(),
                format!(
                    "`{}` holds ({})",
                    written,
                    fields
                        .iter()
                        .map(|t| t.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            );
            for a in args {
                self.infer_expr(a);
            }
            return Some(ret);
        }
        for (arg, ty) in args.iter().zip(fields) {
            let arg_ty = self.infer_expected(arg, ty);
            if !self.types_compatible(ty, &arg_ty) {
                self.error_type_mismatch(ty, &arg_ty, &arg.span());
            }
        }
        Some(ret)
    }

    /// `is(e, E_V)`: a `bool`.
    pub(super) fn check_is_variant(&mut self, value: &Expr, variant: &str, span: &Span) {
        let mut ty = self.infer_expr(value);
        // Which variant a peer sent is a decision on its data (RFC 0025).
        if self.reject_untrusted_enum(&ty, value, "the value of `is`") {
            ty = crate::untrusted::erase(&ty);
        }
        let Some((enum_name, _, _)) = enum_of(&self.enum_decls, &ty) else {
            if !matches!(ty, TypeExpr::Void) {
                self.error_with_hint(
                    format!("`is` needs an enum value, got `{}`", ty),
                    value.span(),
                    "an `opt` is tested with `is_some` / `is_none`, a `res` with `is_ok` / \
                     `is_err`",
                );
            }
            return;
        };
        let enum_name = enum_name.to_string();
        match self.variant(variant) {
            Some((owner, _, _)) if owner == enum_name => {}
            _ => {
                let decl = self.enum_decls[&enum_name].clone();
                self.error_with_hint(
                    format!("`{}` is not a variant of `{}`", variant, enum_name),
                    span.clone(),
                    format!(
                        "the variants of `{}` are {}",
                        enum_name,
                        decl.variants
                            .iter()
                            .map(|v| format!("`{}_{}`", decl.name, v.name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
        }
    }

    /// `match scrutinee { arms }` / `if let` with a variant pattern.
    pub(super) fn check_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
        if_let: bool,
        span: &Span,
    ) {
        let mut scr_ty = self.infer_expr(scrutinee);
        // Which arm runs is a decision on the value, like `switch` (RFC
        // 0025). Past the error, the binders are untrusted too.
        let what = if if_let {
            "the value of an `if let`"
        } else {
            "a `match` value"
        };
        let untrusted = self.reject_untrusted_enum(&scr_ty, scrutinee, what);
        if untrusted {
            scr_ty = crate::untrusted::erase(&scr_ty);
        }
        let Some((enum_name, decl, _)) = enum_of(&self.enum_decls, &scr_ty) else {
            if !matches!(scr_ty, TypeExpr::Void) {
                let hint = if self.is_integer(&scr_ty) {
                    "integers are matched with `switch (x) { case ...: }`"
                } else {
                    "`match` and `if let E_V(..) = e` take a value of an enum (or a reference \
                     to one); an `opt` / `res` is matched with `some(x)` / `none` / `ok(v)` / \
                     `err(e)`"
                };
                self.error_with_hint(
                    format!(
                        "`{}` needs an enum value, got `{}`",
                        if if_let { "if let" } else { "match" },
                        scr_ty
                    ),
                    scrutinee.span(),
                    hint,
                );
            }
            // Still check the arms' bodies.
            for arm in arms {
                self.check_arm_body(&arm.body, &[], &arm.pattern.span);
            }
            return;
        };
        let enum_name = enum_name.to_string();
        let decl = decl.clone();
        let mut covered: Vec<bool> = vec![false; decl.variants.len()];
        let mut wildcard: Option<Span> = None;
        for arm in arms {
            let pspan = arm.pattern.span.clone();
            if wildcard.is_some() {
                self.error_with_hint(
                    "this arm is unreachable: the `_` arm before it matches everything".to_string(),
                    pspan.clone(),
                    "put `_` last, or remove it",
                );
            }
            let mut binders: Vec<(String, TypeExpr)> = Vec::new();
            match &arm.pattern.kind {
                PatternKind::Wildcard => wildcard = Some(pspan.clone()),
                PatternKind::Tag { tag, .. } => {
                    // Rewritten by desugar when the match is over tags;
                    // here only inside a variant match the parser let by.
                    self.error(
                        format!("`{}` is not a variant of `{}`", tag.keyword(), enum_name),
                        pspan.clone(),
                    );
                }
                PatternKind::Variant { name, binders: bs } => {
                    let written = name.rsplit("::").next().unwrap_or(name).to_string();
                    match self.variant(name) {
                        Some((owner, idx, v)) if owner == enum_name => {
                            if covered[idx] && !if_let {
                                self.error_with_hint(
                                    format!("variant `{}` is matched twice", written),
                                    pspan.clone(),
                                    "remove one of the two arms",
                                );
                            }
                            covered[idx] = true;
                            match (&v.fields, bs) {
                                (None, Some(_)) => self.error_with_hint(
                                    format!("variant `{}` carries no data", written),
                                    pspan.clone(),
                                    format!("write the pattern as `{}`", written),
                                ),
                                (Some(f), None) => self.error_with_hint(
                                    format!(
                                        "variant `{}` carries {} value{}: bind {}",
                                        written,
                                        f.len(),
                                        if f.len() == 1 { "" } else { "s" },
                                        if f.len() == 1 { "it" } else { "them" }
                                    ),
                                    pspan.clone(),
                                    format!(
                                        "write `{}({})` to ignore {}",
                                        written,
                                        vec!["_"; f.len()].join(", "),
                                        if f.len() == 1 { "it" } else { "them" }
                                    ),
                                ),
                                (Some(f), Some(b)) if f.len() != b.len() => {
                                    // Bind what lines up, to avoid follow-on errors.
                                    for (n, t) in b.iter().zip(f) {
                                        if n != "_" {
                                            binders.push((n.clone(), t.clone()));
                                        }
                                    }
                                    self.error_with_hint(
                                        format!(
                                            "variant `{}` holds {} value{}, the pattern binds {}",
                                            written,
                                            f.len(),
                                            if f.len() == 1 { "" } else { "s" },
                                            b.len()
                                        ),
                                        pspan.clone(),
                                        format!(
                                            "`{}` holds ({}); use `_` for a value you don't need",
                                            written,
                                            f.iter()
                                                .map(|t| t.to_string())
                                                .collect::<Vec<_>>()
                                                .join(", ")
                                        ),
                                    );
                                }
                                (Some(f), Some(b)) => {
                                    let mut seen = HashSet::new();
                                    for (n, t) in b.iter().zip(f) {
                                        if n == "_" {
                                            continue;
                                        }
                                        if !seen.insert(n.clone()) {
                                            self.error(
                                                format!("`{}` is bound twice in this pattern", n),
                                                pspan.clone(),
                                            );
                                        }
                                        binders.push((n.clone(), t.clone()));
                                    }
                                }
                                (None, None) => {}
                            }
                        }
                        _ => {
                            self.error_with_hint(
                                format!("`{}` is not a variant of `{}`", written, decl.name),
                                pspan.clone(),
                                format!(
                                    "the variants of `{}` are {}",
                                    decl.name,
                                    decl.variants
                                        .iter()
                                        .map(|v| format!("`{}_{}`", decl.name, v.name))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ),
                            );
                        }
                    }
                }
            }
            if untrusted {
                for (_, t) in &mut binders {
                    *t = crate::untrusted::wrap(t.clone());
                }
            }
            self.check_arm_body(&arm.body, &binders, &pspan);
        }
        if if_let {
            return;
        }
        let missing: Vec<&Variant> = decl
            .variants
            .iter()
            .zip(&covered)
            .filter(|(_, c)| !**c)
            .map(|(v, _)| v)
            .collect();
        match (&wildcard, missing.is_empty()) {
            (Some(w), true) => self.error_with_hint(
                format!(
                    "this `_` arm is unreachable: every variant of `{}` has an arm",
                    decl.name
                ),
                w.clone(),
                "remove the `_` arm (it would hide variants added later)",
            ),
            (None, false) => {
                let arms_text: Vec<String> =
                    missing.iter().map(|v| arm_text(&decl.name, v)).collect();
                self.error_with_hint(
                    format!(
                        "non-exhaustive match on `{}`: no arm for {}",
                        decl.name,
                        arms_text
                            .iter()
                            .map(|a| format!("`{}`", a))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    span.start..scrutinee.span().end,
                    format!(
                        "add {}: {}",
                        if missing.len() == 1 {
                            "the arm"
                        } else {
                            "the arms"
                        },
                        arms_text
                            .iter()
                            .map(|a| format!("`{} => {{ ... }}`", a))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
            }
            _ => {}
        }
    }

    /// An arm's body, in a scope where its binders are defined.
    fn check_arm_body(&mut self, body: &Block, binders: &[(String, TypeExpr)], span: &Span) {
        self.symbols.enter_scope();
        for (name, ty) in binders {
            let _ = self.symbols.define(Symbol {
                name: name.clone(),
                kind: SymbolKind::Variable,
                ty: ty.clone(),
                span: span.clone(),
            });
        }
        for stmt in &body.stmts {
            self.check_stmt(stmt);
        }
        self.symbols.exit_scope();
    }

    /// [`Self::reject_untrusted`] for the value of a `match`, `if let` or
    /// `is`, which may also be an `mref` to untrusted data. True when
    /// reported.
    fn reject_untrusted_enum(&mut self, ty: &TypeExpr, expr: &Expr, what: &str) -> bool {
        match ty {
            TypeExpr::Mref(inner) if crate::untrusted::is_untrusted(inner) => {
                self.reject_untrusted(inner, expr, what)
            }
            _ => self.reject_untrusted(ty, expr, what),
        }
    }

    /// `switch` on an enum with payloads, or `==` between such values:
    /// an error pointing at `match` / `is`.
    pub(super) fn is_data_enum(&self, ty: &TypeExpr) -> bool {
        matches!(ty, TypeExpr::Named(n) if self.enum_decls.get(n).is_some_and(has_payload))
    }
}
