//! Type checking array literals, constant tables and sub-slices (since
//! 1.6, RFC 0022).
//!
//! - `[a, b, c]` and `[v; N]` are `arr(T, N)`. `T` and `N` come from the
//!   context when it fixes them (an annotated `let`, an assignment's
//!   target, a parameter, a struct field), so each element is checked
//!   against `T` (a literal takes it, as for any expected type) and the
//!   length must be exactly `N`. Otherwise `T` is the first element's type
//!   and `N` the number of elements.
//! - A `const` of type `arr(T, N)` is a constant table: its value is an
//!   array literal of constants, checked element by element. A table is
//!   read-only: its elements can't be assigned, it can't be borrowed
//!   mutably, and it can't be sub-sliced (a slice can be written through).
//! - `at(s, lo..hi)` is a `slice(T)` over a slice or an array place.
//!   `lo` and `hi` are `usize`. An array must be a place that can be
//!   written (a local, a field of one, an element, or through an `mref`).

use crate::ast::{ConstExpr, Expr, PrimitiveType, TypeExpr};
use crate::lexer::Span;
use crate::resolve::SymbolKind;

use super::TypeChecker;

fn usize_ty() -> TypeExpr {
    TypeExpr::Primitive(PrimitiveType::Usize)
}

impl TypeChecker<'_> {
    /// The value of the array length `n`, when fastC evaluates it.
    pub(super) fn array_len(&self, n: &ConstExpr) -> Option<i128> {
        match self
            .const_table
            .eval(n, &usize_ty(), &self.module_path)
            .ok()
            .flatten()
        {
            Some(crate::consteval::Value::Int(v)) => Some(v),
            _ => None,
        }
    }

    /// The type of the array literal `[elems]` / `[elems[0]; count]`,
    /// checked against `expected` when the context fixes an array type.
    pub(super) fn infer_array_lit(
        &mut self,
        elems: &[Expr],
        count: Option<&ConstExpr>,
        span: &Span,
        expected: Option<&TypeExpr>,
    ) -> TypeExpr {
        if self.in_contract {
            self.error_with_hint(
                "an array literal can't appear in a contract".to_string(),
                span.clone(),
                "contracts read values; compare elements one by one, `at(a, 0) == 1`",
            );
        }
        let (elem_ty, want_len) = match expected {
            Some(TypeExpr::Arr(t, n)) => (Some((**t).clone()), Some((**n).clone())),
            _ => (None, None),
        };
        let mut first: Option<TypeExpr> = None;
        for e in elems {
            let hint = elem_ty.clone().or_else(|| first.clone());
            let ty = match &hint {
                Some(t) => self.infer_expected(e, t),
                None => self.infer_expr(e),
            };
            match &hint {
                Some(t) if !self.types_compatible(t, &ty) => {
                    self.error_type_mismatch(t, &ty, &e.span());
                }
                _ => {}
            }
            if first.is_none() {
                first = Some(ty);
            }
        }
        let elem = elem_ty.or(first).unwrap_or(TypeExpr::Void);
        if matches!(elem, TypeExpr::Void) {
            return TypeExpr::Void;
        }
        // The literal's length: the elements, or the repeat count.
        let (len_expr, len) = match count {
            Some(n) => {
                let v = self.array_len(n);
                match v {
                    Some(v) if v >= 1 => {}
                    Some(_) => self.error_with_hint(
                        "an array literal needs at least one element".to_string(),
                        span.clone(),
                        "the length of `[v; N]` must be 1 or more",
                    ),
                    None => self.error_with_hint(
                        "the length of `[v; N]` must be a constant fastC evaluates".to_string(),
                        span.clone(),
                        "write an integer literal or the name of an integer `const`",
                    ),
                }
                (n.clone(), v)
            }
            None => (
                ConstExpr::IntLit(elems.len() as i128),
                Some(elems.len() as i128),
            ),
        };
        if let (Some(want), Some(got)) = (&want_len, len) {
            match self.array_len(want) {
                Some(n) if n != got => self.error_with_hint(
                    format!(
                        "this array literal has {} element{}, but the type `{}` needs {}",
                        got,
                        if got == 1 { "" } else { "s" },
                        expected.map(|t| t.to_string()).unwrap_or_default(),
                        n
                    ),
                    span.clone(),
                    format!("give exactly {n} elements, or `[v; {n}]` for {n} copies of `v`"),
                ),
                _ => {}
            }
        }
        // `[v; N]` copies `v`: it must be a value that can be copied.
        if count.is_some()
            && let Some(v) = elems.first()
            && self.owns_resources(&elem)
        {
            self.error_with_hint(
                format!("`[v; N]` copies `v`, and a `{}` can't be copied", elem),
                v.span(),
                "list the elements, `[a, b, c]`, so each is moved into the array once",
            );
        }
        TypeExpr::Arr(Box::new(elem), Box::new(want_len.unwrap_or(len_expr)))
    }

    /// Does a value of type `ty` own heap memory (RFC 0008), so that it
    /// can't be duplicated by `[v; N]`?
    fn owns_resources(&self, ty: &TypeExpr) -> bool {
        match ty {
            TypeExpr::Primitive(_)
            | TypeExpr::Ref(_)
            | TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Slice(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Void => false,
            TypeExpr::Arr(t, _) | TypeExpr::Opt(t) => self.owns_resources(t),
            TypeExpr::Res(a, b) => self.owns_resources(a) || self.owns_resources(b),
            // An enum owns what its payloads own (RFC 0011): `[E_V(s); 2]`
            // with a `Str` payload would make two owners of one buffer.
            // A generic enum's payloads are read at its type arguments.
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _)
                if self.enum_decls.contains_key(n) =>
            {
                let info = super::moves::OwnInfo {
                    structs: &self.struct_decls,
                    drops: &self.drop_types,
                    enums: &self.enum_decls,
                };
                info.own(ty, &self.current_generics) != super::moves::Own::No
            }
            // A struct, a generic instance (`Vec[T]`), an `mref`: not
            // copied by `[v; N]`.
            _ => true,
        }
    }

    /// The type of `at(base, lo..hi)`.
    pub(super) fn infer_sub_slice(
        &mut self,
        base: &Expr,
        lo: &Expr,
        hi: &Expr,
        span: &Span,
    ) -> TypeExpr {
        if self.in_contract {
            self.error_with_hint(
                "a sub-slice can't appear in a contract".to_string(),
                span.clone(),
                "state the property over the elements of the whole slice, \
                 `forall(k in lo..hi, at(s, k) > 0)`",
            );
        }
        let base_ty = self.infer_expr(base);
        for bound in [lo, hi] {
            let ty = self.infer_expected(bound, &usize_ty());
            if !matches!(
                ty,
                TypeExpr::Primitive(PrimitiveType::Usize) | TypeExpr::Void
            ) {
                self.error_with_hint(
                    format!("a sub-slice bound must be a `usize`, got `{}`", ty),
                    bound.span(),
                    "convert it: `cast(usize, i)`",
                );
            }
        }
        match base_ty {
            TypeExpr::Slice(inner) => TypeExpr::Slice(inner),
            TypeExpr::Arr(inner, _) => {
                self.check_sliceable_array(base, span);
                TypeExpr::Slice(inner)
            }
            TypeExpr::Void => TypeExpr::Void,
            other => {
                self.error_with_hint(
                    format!("cannot take a sub-slice of `{}`", other),
                    span.clone(),
                    "`at(s, lo..hi)` takes a slice or an array; for a `Vec[u8]` or a `Str` \
                     use `vec::as_bytes` / `str::as_bytes` first",
                );
                TypeExpr::Void
            }
        }
    }

    /// A slice can be written through, so a sub-slice of an array must be
    /// of a place that can be written: not a constant table, not an array
    /// reached through a `ref`, not a temporary.
    fn check_sliceable_array(&mut self, base: &Expr, span: &Span) {
        let mut place = base;
        while let Expr::Paren { inner, .. } = place {
            place = inner;
        }
        match place {
            Expr::Ident { .. } | Expr::Field { .. } | Expr::At { .. } | Expr::Deref { .. } => {
                self.check_writable_place(place, span, "take a sub-slice of")
            }
            _ => self.error_with_hint(
                "a sub-slice of an array needs the array to be a variable or a field".to_string(),
                span.clone(),
                "bind the array to a local first: `let a = ...; at(a, 0..n)`",
            ),
        }
    }

    /// Can the place `place` be written (`what` it is done to it, for the
    /// message)? Not a constant table or an element or field of one, and
    /// not reached through a `ref` or a `raw` pointer.
    pub(super) fn check_writable_place(&mut self, place: &Expr, span: &Span, what: &str) {
        match place {
            Expr::Paren { inner, .. } => self.check_writable_place(inner, span, what),
            Expr::Ident { name, .. } if self.is_const_name(name) => self.error_with_hint(
                format!("cannot {} the constant `{}`", what, name),
                span.clone(),
                "a constant can't change: copy it into a local first (`let t = TABLE;`), or \
                 read its elements with `at(TABLE, i)`",
            ),
            Expr::Deref { operand: base, .. }
            | Expr::At { base, .. }
            | Expr::Field { base, .. } => {
                let before = self.errors.len();
                let base_ty = self.infer_expr(base);
                self.errors.truncate(before);
                match base_ty {
                    TypeExpr::Ref(_) => self.error_with_hint(
                        format!(
                            "cannot {} a place reached through a `ref`: it is read-only",
                            what
                        ),
                        span.clone(),
                        "take the parameter as `mref(T)` and pass `addrm(x)`",
                    ),
                    TypeExpr::Raw(_) => self.error_with_hint(
                        format!("cannot {} a place reached through a `raw` pointer", what),
                        span.clone(),
                        "use `rawm(T)` for a writable raw pointer",
                    ),
                    TypeExpr::Mref(_) | TypeExpr::Rawm(_) | TypeExpr::Slice(_) => {}
                    _ => self.check_writable_place(base, span, what),
                }
            }
            _ => {}
        }
    }

    /// Is `name` a `const`?
    pub(super) fn is_const_name(&self, name: &str) -> bool {
        self.symbols
            .lookup(name)
            .is_some_and(|s| s.kind == SymbolKind::Constant)
    }

    /// Check a constant table `[elems]` / `[v; N]` against `ty`.
    pub(super) fn check_const_array(
        &mut self,
        name: &str,
        elems: &[ConstExpr],
        count: Option<&ConstExpr>,
        ty: &TypeExpr,
        span: &Span,
    ) {
        let TypeExpr::Arr(elem_ty, want) = ty else {
            self.error_with_hint(
                format!(
                    "const '{}' is declared `{}` but its value is an array",
                    name, ty
                ),
                span.clone(),
                "declare it as an array: `const T: arr(u8, 3) = [1, 2, 3];`",
            );
            return;
        };
        let got = match count {
            Some(n) => self.array_len(n),
            None => Some(elems.len() as i128),
        };
        match (self.array_len(want), got) {
            (Some(w), Some(g)) if w != g => self.error_with_hint(
                format!(
                    "const '{}' is declared `{}` but its value has {} element{}",
                    name,
                    ty,
                    g,
                    if g == 1 { "" } else { "s" }
                ),
                span.clone(),
                format!("give exactly {w} elements, or `[v; {w}]`"),
            ),
            (_, None) => self.error_with_hint(
                format!(
                    "the length of const '{}' must be a constant fastC evaluates",
                    name
                ),
                span.clone(),
                "write an integer literal or the name of an integer `const`",
            ),
            _ => {}
        }
        for e in elems {
            self.check_const_value(name, e, elem_ty, span);
        }
    }
}
