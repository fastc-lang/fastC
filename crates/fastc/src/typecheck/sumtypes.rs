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

use crate::ast::{Block, EnumDecl, Expr, MatchArm, PatternKind, StructDecl, TypeExpr, Variant};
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

/// `decl` instantiated at `args` (RFC 0011, generic enums): its type
/// parameters replaced by the arguments in every payload type, and no
/// type parameters left. A non-generic enum is returned as it is.
pub(crate) fn instantiate(decl: &EnumDecl, args: &[TypeExpr]) -> EnumDecl {
    let mut out = decl.clone();
    if decl.generics.is_empty() {
        return out;
    }
    let subst: HashMap<String, TypeExpr> = decl
        .generics
        .iter()
        .zip(args)
        .map(|(p, a)| (p.name.clone(), a.clone()))
        .collect();
    out.generics = Vec::new();
    for v in &mut out.variants {
        for t in v.fields.iter_mut().flatten() {
            *t = super::substitute(t, &subst);
        }
    }
    out
}

/// Every payload type of the enum `decl` at the type arguments `args`
/// (none for a non-generic enum), in declaration order. The walkers that
/// ask what an enum value holds (ownership, references, writable
/// references) read payloads through this, so a generic enum's `T` is
/// what the instantiation says, never the parameter's bare name.
pub(crate) fn payload_types(decl: &EnumDecl, args: &[TypeExpr]) -> Vec<TypeExpr> {
    let args = if crate::fault::active("enum-instance-payloads-unsubstituted") {
        &[]
    } else {
        args
    };
    instantiate(decl, args)
        .variants
        .into_iter()
        .flat_map(|v| v.fields.unwrap_or_default())
        .collect()
}

/// The enum a type names, as `(name, type arguments)`: `E` or `E[A, B]`.
pub(crate) fn enum_type_parts(ty: &TypeExpr) -> Option<(&str, &[TypeExpr])> {
    match ty {
        TypeExpr::Named(n) => Some((n.as_str(), &[])),
        TypeExpr::NamedGeneric(n, args) => Some((n.as_str(), args.as_slice())),
        _ => None,
    }
}

/// The enum named by `ty`, through one `ref` / `mref`, with whether it was
/// behind a reference. A generic enum is returned instantiated at the
/// type's arguments ([`instantiate`]); one written with the wrong number
/// of arguments (or none) is no enum value.
pub(crate) fn enum_of<'a>(
    enums: &'a HashMap<String, EnumDecl>,
    ty: &TypeExpr,
) -> Option<(&'a str, EnumDecl, bool)> {
    let (inner, through_ref) = match ty {
        TypeExpr::Ref(t) | TypeExpr::Mref(t) => (t.as_ref(), true),
        t => (t, false),
    };
    let (n, args) = enum_type_parts(inner)?;
    let (k, d) = enums.get_key_value(n)?;
    if d.generics.len() != args.len() {
        return None;
    }
    Some((k.as_str(), instantiate(d, args), through_ref))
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
    let (enum_name, decl, _) = enum_of(enums, scrutinee)?;
    let (owner, idx, _) = find_variant(enums, name)?;
    if owner != enum_name {
        return None;
    }
    let fields = decl.variants[idx].fields.as_ref()?;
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
        // Its type parameters are in scope in its payloads.
        let prev = std::mem::replace(
            &mut self.current_generics,
            decl.generics.iter().map(|g| g.name.clone()).collect(),
        );
        self.check_enum_in(decl, name, is_extern);
        self.current_generics = prev;
    }

    fn check_enum_in(&mut self, decl: &EnumDecl, name: &str, is_extern: bool) {
        if !decl.generics.is_empty() {
            self.check_enum_generics(decl, is_extern);
        }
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
                        {
                            let written = if decl.generics.is_empty() {
                                decl.name.clone()
                            } else {
                                format!(
                                    "{}[{}]",
                                    decl.name,
                                    decl.generics
                                        .iter()
                                        .map(|p| p.name.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            };
                            format!(
                                "keep the nodes in an arena (`Vec[{}]`) and refer to them by \
                                 index (`usize`), or hold a `Vec[{}]`",
                                written, written
                            )
                        },
                    );
                }
            }
        }
    }

    /// The type parameters of a generic enum (RFC 0011, since 1.6): no
    /// bounds (an enum has no body that could use them), and each one
    /// used by some payload, so every instantiation is told apart by its
    /// payloads and a value's type arguments are never only a phantom.
    fn check_enum_generics(&mut self, decl: &EnumDecl, is_extern: bool) {
        if is_extern {
            self.error_with_hint(
                format!("enum `{}` in an `extern` block can't be generic", decl.name),
                decl.span.clone(),
                "an enum in an `extern` block is a C enum: its variants are plain names",
            );
            return;
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for tp in &decl.generics {
            if !seen.insert(tp.name.as_str()) {
                self.error(
                    format!(
                        "type parameter `{}` of enum `{}` is declared twice",
                        tp.name, decl.name
                    ),
                    tp.span.clone(),
                );
            }
            if !tp.bounds.is_empty() {
                self.error_with_hint(
                    format!(
                        "type parameter `{}` of enum `{}` can't have a bound",
                        tp.name, decl.name
                    ),
                    tp.span.clone(),
                    format!(
                        "an enum has no code that could call a trait method; write `{}` \
                         and put the bound on the functions that need it",
                        tp.name
                    ),
                );
            }
            let names = [&tp.name];
            let used = decl
                .variants
                .iter()
                .flat_map(|v| v.fields.iter().flatten())
                .any(|t| super::mentions_any(t, &names));
            if !used {
                self.error_with_hint(
                    format!(
                        "type parameter `{}` of enum `{}` is not used by any variant",
                        tp.name, decl.name
                    ),
                    tp.span.clone(),
                    format!(
                        "give a variant a payload that holds a `{}` (`Some({})`), or remove \
                         the parameter",
                        tp.name, tp.name
                    ),
                );
            }
        }
    }

    /// Generic enums recurse regularly (RFC 0011, since 1.6): where a
    /// generic enum and the generic types it refers to form a cycle
    /// (`enum Tree[T] { Leaf(T), Kids(Vec[Tree[T]]) }`), each reference
    /// inside the cycle passes type parameters unchanged. `Tree[opt(T)]`
    /// inside `Tree[T]` would need `Tree[opt(opt(T))]`, and so on: no
    /// finite set of instantiations, so monomorphization (and every
    /// analysis that walks payload types) would not end.
    ///
    /// A cycle of generic structs alone (through pointers: `struct
    /// G[T] { next: ref(G[opt(T)]) }`) has the same problem for the
    /// analyses that read fields at an instance's arguments (#422), but
    /// structs have always been allowed closed arguments on the way back
    /// (`ref(G[i32])` inside `G[T]`), which keep the set finite: only an
    /// argument that wraps a type parameter (`G[opt(T)]`) is refused.
    pub(super) fn check_generic_recursion(&mut self) {
        // Every generic struct or enum, with the generic types its
        // fields or payloads name (at any depth) and the arguments given.
        fn mentions(ty: &TypeExpr, out: &mut Vec<(String, Vec<TypeExpr>)>) {
            match ty {
                TypeExpr::NamedGeneric(n, args) => {
                    out.push((n.clone(), args.clone()));
                    for a in args {
                        mentions(a, out);
                    }
                }
                TypeExpr::Ref(t)
                | TypeExpr::Mref(t)
                | TypeExpr::Raw(t)
                | TypeExpr::Rawm(t)
                | TypeExpr::Own(t)
                | TypeExpr::Slice(t)
                | TypeExpr::Opt(t)
                | TypeExpr::Untrusted(t)
                | TypeExpr::Arr(t, _) => mentions(t, out),
                TypeExpr::Res(a, b) => {
                    mentions(a, out);
                    mentions(b, out);
                }
                TypeExpr::Fn { params, ret, .. } => {
                    for p in params {
                        mentions(p, out);
                    }
                    mentions(ret, out);
                }
                TypeExpr::Named(_) | TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => {}
            }
        }
        // name -> (type parameters, mentions with the span to report).
        type Node = (Vec<String>, Vec<(String, Vec<TypeExpr>, Span)>);
        let mut graph: HashMap<String, Node> = HashMap::new();
        for (n, d) in &self.enum_decls {
            if d.generics.is_empty() {
                continue;
            }
            let mut ms = Vec::new();
            for v in &d.variants {
                let mut found = Vec::new();
                for t in v.fields.iter().flatten() {
                    mentions(t, &mut found);
                }
                ms.extend(found.into_iter().map(|(g, a)| (g, a, v.span.clone())));
            }
            let params = d.generics.iter().map(|p| p.name.clone()).collect();
            graph.insert(n.clone(), (params, ms));
        }
        for (n, d) in &self.struct_decls {
            if d.generics.is_empty() {
                continue;
            }
            let mut ms = Vec::new();
            for f in &d.fields {
                let mut found = Vec::new();
                mentions(&f.ty, &mut found);
                ms.extend(found.into_iter().map(|(g, a)| (g, a, f.span.clone())));
            }
            let params = d.generics.iter().map(|p| p.name.clone()).collect();
            graph.insert(n.clone(), (params, ms));
        }
        if graph.is_empty() {
            return;
        }
        let reach = |from: &str| -> HashSet<String> {
            let mut seen: HashSet<String> = HashSet::new();
            let mut stack = vec![from.to_string()];
            while let Some(x) = stack.pop() {
                if let Some((_, ms)) = graph.get(&x) {
                    for (g, _, _) in ms {
                        if graph.contains_key(g) && seen.insert(g.clone()) {
                            stack.push(g.clone());
                        }
                    }
                }
            }
            seen
        };
        let reaches: HashMap<String, HashSet<String>> =
            graph.keys().map(|k| (k.clone(), reach(k))).collect();
        // Enums first: a cycle through an enum is held to the enum rule.
        let mut nodes: Vec<&String> = graph.keys().collect();
        nodes.sort_by_key(|k| (!self.enum_decls.contains_key(*k), k.as_str()));
        let mut reported: HashSet<String> = HashSet::new();
        let mut errors: Vec<(String, Span, String)> = Vec::new();
        for e in nodes {
            if !reaches[e].contains(e) {
                continue; // not recursive
            }
            let is_enum = self.enum_decls.contains_key(e);
            // The types on a cycle through `e`.
            let mut cycle: Vec<&String> = reaches[e]
                .iter()
                .filter(|x| reaches[*x].contains(e))
                .collect();
            cycle.sort();
            for x in cycle {
                let (params, ms) = &graph[x];
                for (g, args, span) in ms {
                    if !reaches[g].contains(e) && g != e {
                        continue;
                    }
                    let bare = |a: &TypeExpr| matches!(a, TypeExpr::Named(p) if params.contains(p));
                    let regular = if is_enum {
                        args.iter().all(bare)
                    } else {
                        // Structs: a parameter passed through, or a type
                        // that mentions none.
                        let names: Vec<&String> = params.iter().collect();
                        args.iter()
                            .all(|a| bare(a) || !super::mentions_any(a, &names))
                    };
                    let shown = TypeExpr::NamedGeneric(g.clone(), args.clone()).to_string();
                    if !regular && reported.insert(format!("{}:{}", x, shown)) {
                        let short = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
                        errors.push((
                            format!(
                                "`{}` refers to `{}` inside its own definition with new type \
                                 arguments, so `{}` would need infinitely many instantiations",
                                short(x),
                                shown.replace("__", "::"),
                                short(e)
                            ),
                            span.clone(),
                            format!(
                                "on the way back to `{}`, pass type parameters through unchanged \
                                 (`{}[{}]`); keep other types in the payload instead",
                                short(e),
                                short(g),
                                graph[g].0.join(", ")
                            ),
                        ));
                    }
                }
            }
        }
        for (m, span, h) in errors {
            self.error_with_hint(m, span, h);
        }
    }

    /// A generic enum or struct written with the wrong number of type
    /// arguments (`Opt2` or `Opt2[i32, i32]` for `enum Opt2[T]`, `Box` for
    /// `struct Box[T]`), or a plain one given some: reported at `span`.
    /// Without its arguments a generic struct has no C type to emit
    /// (#422).
    pub(super) fn check_type_args(&mut self, ty: &TypeExpr, span: &Span) {
        let Some((n, args)) = enum_type_parts(ty) else {
            return;
        };
        // A type parameter in scope named like a type is the parameter.
        if args.is_empty() && self.current_generics.contains(n) {
            return;
        }
        let (kind, generics) = if let Some(decl) = self.enum_decls.get(n) {
            ("enum", &decl.generics)
        } else if let Some(decl) = self.struct_decls.get(n) {
            ("struct", &decl.generics)
        } else {
            return;
        };
        let (want, got) = (generics.len(), args.len());
        if want == got {
            return;
        }
        let params: Vec<String> = generics.iter().map(|p| p.name.clone()).collect();
        let written = n.rsplit("::").next().unwrap_or(n).to_string();
        if want == 0 {
            self.error_with_hint(
                format!(
                    "{} `{}` is not generic, but `{}` gives it type arguments",
                    kind, written, ty
                ),
                span.clone(),
                format!("write `{}`", written),
            );
            return;
        }
        if kind == "struct" && got == 0 {
            self.error_with_hint(
                format!(
                    "`{}` needs type arguments: `{}[{}]`",
                    written,
                    written,
                    params.join(", ")
                ),
                span.clone(),
                format!(
                    "a generic struct is used with a type for each parameter, e.g. `{}[{}]`",
                    written,
                    vec!["i32"; want].join(", ")
                ),
            );
            return;
        }
        self.error_with_hint(
            format!(
                "{} `{}` takes {} type argument{}, but `{}` gives {}",
                kind,
                written,
                want,
                if want == 1 { "" } else { "s" },
                ty,
                got
            ),
            span.clone(),
            format!(
                "write `{}[{}]` with a type for each parameter, e.g. `{}[{}]`",
                written,
                params.join(", "),
                written,
                vec!["i32"; want].join(", ")
            ),
        );
    }

    /// Reject a struct that contains itself by value (#425): through a
    /// field directly (`next: L`), an `opt` / `res` / array, another
    /// struct's field, an enum payload or a generic struct or enum instance
    /// (`W[L]`, `Maybe[L]`, read at its type arguments). Such
    /// a type has no finite size, and its C would be a struct with a field
    /// of incomplete type. A generic struct is checked at its declaration:
    /// `struct L[T] { next: opt(L[T]) }` is infinite at every instance.
    /// `name` is the struct's canonical name.
    pub(super) fn check_struct_cycle(&mut self, decl: &StructDecl, name: &str) {
        for field in &decl.fields {
            if !self.contains_by_value(&field.ty, name, &mut HashSet::new()) {
                continue;
            }
            self.error_with_hint(
                format!(
                    "struct `{}` contains itself by value through field `{}: {}`, so it has no \
                     finite size",
                    decl.name, field.name, field.ty
                ),
                field.span.clone(),
                format!(
                    "use an indirection: keep the nodes in an arena (`Vec[{0}]`) and link them by \
                     index (`usize`, or `opt(usize)` for a link that may be absent), hold a \
                     `Vec[{0}]`, or point at one (`ref({0})`, `raw({0})`)",
                    decl.name
                ),
            );
            // One error per struct: the first field that closes the cycle.
            return;
        }
    }

    /// Does a value of type `ty` hold a `target` by value (directly, or
    /// in a struct field, an enum payload, an `opt` / `res` or an array)?
    /// References, pointers, slices and the prelude's containers (which
    /// hold a pointer) break the chain. Used for enums ([`Self::check_enum`])
    /// and structs ([`Self::check_struct_cycle`]).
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
                if n == target {
                    return true;
                }
                // A generic enum holds what its payloads hold at these
                // arguments: `G[E]` holds an `E` when `G` stores a `T`.
                if let Some(e) = self.enum_decls.get(n) {
                    let key = format!("{}{:?}", n, args);
                    if !seen.insert(key) {
                        return false;
                    }
                    let payloads = payload_types(e, args);
                    return payloads
                        .iter()
                        .any(|p| self.contains_by_value(p, target, seen));
                }
                let Some(s) = self.struct_decls.get(n) else {
                    return false;
                };
                // Once per instantiation: `struct L[T] { next: opt(L[T]) }`
                // would otherwise be walked without end.
                if !seen.insert(format!("{}{:?}", n, args)) {
                    return false;
                }
                let fields = super::field_types(s, args);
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
        let generic = !self.enum_decls[&enum_name].generics.is_empty();
        if generic && v.fields.is_none() {
            let written = self.as_written(name, span).to_string();
            let decl = &self.enum_decls[&enum_name];
            let params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
            let shown = format!("{}[{}]", decl.name, vec!["..."; params.len()].join(", "));
            self.error_with_hint(
                format!(
                    "can't infer the type argument{} `{}` of `{}` for `{}`",
                    if params.len() == 1 { "" } else { "s" },
                    params.join("`, `"),
                    decl.name,
                    written
                ),
                span.clone(),
                format!(
                    "`{}` holds no value to infer {} from; give it a type from its context: \
                     `let v: {} = {};`, a parameter or a return type",
                    written,
                    if params.len() == 1 { "it" } else { "them" },
                    shown,
                    written
                ),
            );
            return Some(TypeExpr::Void);
        }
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
            if generic {
                return Some(TypeExpr::Void);
            }
        }
        Some(TypeExpr::Named(enum_name))
    }

    /// The enum and variant `name` names, when it is a variant of a
    /// generic enum and the name is not shadowed (a constant symbol).
    pub(super) fn generic_variant(&self, name: &str) -> Option<(String, usize, Variant)> {
        let sym = if name.contains("::") {
            self.lookup_path(name)
        } else {
            self.symbols.lookup(name).cloned()
        };
        if sym.is_none_or(|s| s.kind != SymbolKind::Constant) {
            return None;
        }
        let found = self.variant(name)?;
        (!self.enum_decls[&found.0].generics.is_empty()).then_some(found)
    }

    /// A unit variant of a generic enum where the context expects
    /// `expected` (`let v: Opt2[i32] = Opt2_None2;`): a value of that type,
    /// when it names the variant's enum with its arguments.
    pub(super) fn check_generic_unit_variant(
        &mut self,
        name: &str,
        span: &Span,
        expected: &TypeExpr,
    ) -> Option<TypeExpr> {
        let (enum_name, _, v) = self.generic_variant(name)?;
        match expected {
            TypeExpr::NamedGeneric(n, args)
                if *n == enum_name
                    && v.fields.is_none()
                    && args.len() == self.enum_decls[&enum_name].generics.len() =>
            {
                Some(expected.clone())
            }
            _ => self.check_variant_value(name, span),
        }
    }

    /// A call whose callee is variant `name`: a constructor (RFC 0011).
    /// `None` when `name` is not a variant.
    pub(super) fn check_constructor(
        &mut self,
        name: &str,
        callee: &Expr,
        args: &[Expr],
        span: &Span,
        expected: Option<&TypeExpr>,
    ) -> Option<TypeExpr> {
        let (enum_name, _, v) = self.variant(name)?;
        let written = self.as_written(name, &callee.span()).to_string();
        if !self.enum_decls[&enum_name].generics.is_empty() {
            return Some(self.check_generic_constructor(
                &enum_name, &v, &written, callee, args, span, expected,
            ));
        }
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

    /// `E_V(a, ...)` for a variant of a generic enum (RFC 0011, since 1.6).
    /// The type arguments come from the context when it expects this
    /// enum (`let o: Opt2[i64] = Opt2_Some2(5);`), else from the
    /// arguments, like a generic function's: a literal waits for the other
    /// arguments, and keeps its own type when only it decides. A unit
    /// variant, or a parameter no argument fixes, needs the context.
    #[allow(clippy::too_many_arguments)]
    fn check_generic_constructor(
        &mut self,
        enum_name: &str,
        v: &Variant,
        written: &str,
        callee: &Expr,
        args: &[Expr],
        span: &Span,
        expected: Option<&TypeExpr>,
    ) -> TypeExpr {
        let decl = self.enum_decls[enum_name].clone();
        let params: Vec<String> = decl.generics.iter().map(|p| p.name.clone()).collect();
        let mut subst: HashMap<String, TypeExpr> = HashMap::new();
        if let Some(TypeExpr::NamedGeneric(n, eargs)) = expected
            && n == enum_name
            && eargs.len() == params.len()
        {
            for (p, a) in params.iter().zip(eargs) {
                subst.insert(p.clone(), a.clone());
            }
        }
        let Some(fields) = &v.fields else {
            self.error_with_hint(
                format!("variant `{}` carries no data", written),
                span.clone(),
                format!("write `{}` without parentheses", written),
            );
            for a in args {
                self.infer_expr(a);
            }
            return TypeExpr::Void;
        };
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
            return TypeExpr::Void;
        }
        // Each argument is typed once: by its payload type when the
        // context already fixed it, else by itself (a literal after the
        // others, which may fix its parameter).
        let late: Vec<bool> = args
            .iter()
            .map(|a| !self.in_contract && super::shorthand::literal_only(a))
            .collect();
        let mut arg_tys: Vec<Option<TypeExpr>> = vec![None; args.len()];
        for (i, (arg, formal)) in args.iter().zip(fields).enumerate() {
            if late[i] {
                continue;
            }
            let target = super::substitute(formal, &subst);
            let unbound: Vec<&String> = params.iter().filter(|p| !subst.contains_key(*p)).collect();
            let ty = if super::shorthand::mentions(&target, &unbound) {
                self.infer_expr(arg)
            } else {
                self.infer_expected(arg, &target)
            };
            super::unify_generic(formal, &ty, &params, &mut subst);
            arg_tys[i] = Some(ty);
        }
        for (i, (arg, formal)) in args.iter().zip(fields).enumerate() {
            if !late[i] {
                continue;
            }
            let ty = self.infer_generic_arg(arg, formal, &params, &subst);
            super::unify_generic(formal, &ty, &params, &mut subst);
            arg_tys[i] = Some(ty);
        }
        let unbound: Vec<String> = params
            .iter()
            .filter(|p| !subst.contains_key(*p))
            .cloned()
            .collect();
        if !unbound.is_empty() {
            self.error_with_hint(
                format!(
                    "can't infer the type argument{} `{}` of `{}` for this `{}(...)`",
                    if unbound.len() == 1 { "" } else { "s" },
                    unbound.join("`, `"),
                    decl.name,
                    written
                ),
                span.clone(),
                format!(
                    "give it a type from its context: `let v: {}[{}] = {}(...);`",
                    decl.name,
                    vec!["..."; params.len()].join(", "),
                    written
                ),
            );
            return TypeExpr::Void;
        }
        let type_args: Vec<TypeExpr> = params.iter().map(|p| subst[p].clone()).collect();
        for (p, a) in params.iter().zip(&type_args) {
            if matches!(a, TypeExpr::Arr(..)) {
                self.reject_array_payload(&format!("a type argument ({p} = {a})"), span);
            }
            if matches!(a, TypeExpr::Void) {
                self.error(
                    format!("type argument `{p}` of `{}` can't be `void`", decl.name),
                    span.clone(),
                );
            }
        }
        let payload: Vec<TypeExpr> = fields
            .iter()
            .map(|t| super::substitute(t, &subst))
            .collect();
        for ((arg, want), got) in args.iter().zip(&payload).zip(&arg_tys) {
            if let Some(got) = got
                && !self.types_compatible(want, got)
            {
                self.error_type_mismatch(want, got, &arg.span());
            }
        }
        let ret = TypeExpr::NamedGeneric(enum_name.to_string(), type_args);
        self.record_type(
            callee,
            &TypeExpr::Fn {
                is_unsafe: false,
                params: payload,
                ret: Box::new(ret.clone()),
            },
        );
        ret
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
                        Some((owner, idx, _)) if owner == enum_name => {
                            // The variant at the scrutinee's type arguments.
                            let v = decl.variants[idx].clone();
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
        matches!(ty, TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _)
            if self.enum_decls.get(n).is_some_and(has_payload))
    }
}
