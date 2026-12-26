//! The typed side table: the type the checker gave each expression.
//!
//! Keys are `(function, span, expression kind)`. The parser assigns no
//! node IDs, and spans are already unique per expression within a
//! function: a parent and its child never share both span and kind
//! (`(x)` and `x` differ in kind, `a + b` and `a` differ in span).
//! Keying by function as well keeps spans from different source files
//! (expanded modules) apart.
//!
//! The table is only ever consulted, never trusted blindly:
//!
//! - An entry the checker recorded twice with different types (a span
//!   reused by a rewrite) is poisoned and reads as absent.
//! - Synthetic nodes (span `0..0`) are never recorded.
//! - Monomorphized copies get new names. Only explicitly specialised
//!   tables supply entries for those names.
//!
//! Absent means "unknown type", and every consumer treats unknown as
//! "do not model", so a missing or poisoned entry can only cost a proof,
//! never produce a wrong one.

use std::collections::HashMap;
use std::mem::Discriminant;

use crate::ast::{Expr, Span, TypeExpr};

/// Types of the expressions of one function: its body and its
/// `@requires` / `@ensures` clauses.
#[derive(Debug, Clone, Default)]
pub struct FnTypes {
    map: HashMap<(Span, Discriminant<Expr>), Option<TypeExpr>>,
    /// The program's enums with payloads (RFC 0011), by canonical name:
    /// VIR models a value of one by its tag, so it is a modelled
    /// variable, not an opaque one.
    data_enums: std::sync::Arc<std::collections::HashSet<String>>,
    /// The program's own structs and enums that hold a `rawm` pointer in a
    /// field or a payload, directly or through another such type, by
    /// canonical name: a value of one can carry a pointer into a vector's
    /// buffer (RFC 0017).
    rawm_types: std::sync::Arc<std::collections::HashSet<String>>,
}

impl FnTypes {
    /// Is `ty` an enum with payloads (RFC 0011)?
    pub fn is_data_enum(&self, ty: &TypeExpr) -> bool {
        matches!(ty, TypeExpr::Named(n) if self.data_enums.contains(n))
    }

    /// Does the struct or enum named `name` hold a `rawm` pointer (see
    /// `rawm_types`)?
    pub fn holds_rawm(&self, name: &str) -> bool {
        self.rawm_types.contains(name)
    }

    /// The checker's type for `expr`, if it recorded exactly one.
    pub fn get(&self, expr: &Expr) -> Option<&TypeExpr> {
        let span = expr.span();
        if span.start == 0 && span.end == 0 {
            return None;
        }
        self.map
            .get(&(span, std::mem::discriminant(expr)))
            .and_then(Option::as_ref)
    }

    /// Replace whatever was recorded for `expr` with `ty`: for a float
    /// literal in a contract that takes its operand's IEEE type after it
    /// was first typed `f64` (RFC 0020).
    pub(crate) fn replace(&mut self, expr: &Expr, ty: &TypeExpr) {
        let span = expr.span();
        if span.start == 0 && span.end == 0 {
            return;
        }
        self.map
            .insert((span, std::mem::discriminant(expr)), Some(ty.clone()));
    }

    pub(crate) fn record(&mut self, expr: &Expr, ty: &TypeExpr) {
        let span = expr.span();
        if span.start == 0 && span.end == 0 {
            return;
        }
        let key = (span, std::mem::discriminant(expr));
        match self.map.get_mut(&key) {
            None => {
                self.map.insert(key, Some(ty.clone()));
            }
            Some(slot) => {
                if slot.as_ref() != Some(ty) {
                    *slot = None;
                }
            }
        }
    }

    /// Every recorded type, in source order, without positions. Two
    /// functions with the same text whose expressions get different types
    /// (a struct field or const declared elsewhere changed type) get
    /// different fingerprints, while moving or re-indenting a function
    /// keeps it: whitespace doesn't change the order of its expressions.
    /// Keys the function-level proof cache, together with the function's
    /// canonical text.
    pub fn fingerprint(&self) -> String {
        let mut entries: Vec<_> = self.map.iter().collect();
        // Cached: the key allocates, and sorting would build it
        // O(n log n) times rather than n.
        entries
            .sort_by_cached_key(|((span, kind), _)| (span.start, span.end, format!("{:?}", kind)));
        entries
            .iter()
            .map(|((_, kind), ty)| format!("{:?}={:?}", kind, ty))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// This table with each type parameter replaced by its argument: the
    /// types of a specialisation of a generic function, whose body is
    /// the generic one's with the same spans (since 1.6, for the
    /// prelude's proven generic functions, RFC 0033). A node the
    /// specialisation rewrote (a method call made a call) is of another
    /// kind, so it finds no entry and reads as unknown.
    pub(crate) fn specialise(
        &self,
        subst: &std::collections::HashMap<String, TypeExpr>,
    ) -> FnTypes {
        FnTypes {
            map: self
                .map
                .iter()
                .map(|(k, t)| {
                    (
                        k.clone(),
                        t.as_ref().map(|t| crate::typecheck::substitute(t, subst)),
                    )
                })
                .collect(),
            data_enums: self.data_enums.clone(),
            rawm_types: self.rawm_types.clone(),
        }
    }

    /// Number of recorded (including poisoned) entries.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True when nothing was recorded.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Expression types for a whole compilation unit, by mangled function
/// name (`mod__fn`, the name the discharge report uses).
#[derive(Debug, Clone, Default)]
pub struct TypeTable {
    fns: HashMap<String, FnTypes>,
}

impl TypeTable {
    /// Types for one function, by its mangled name.
    pub fn function(&self, mangled: &str) -> Option<&FnTypes> {
        self.fns.get(mangled)
    }

    /// Give the specialisation `mangled` the types of the generic
    /// function `generic` it copies, with `subst` applied
    /// ([`FnTypes::specialise`]). Nothing when `generic` has no table.
    pub(crate) fn specialise(
        &mut self,
        mangled: &str,
        generic: &str,
        subst: &std::collections::HashMap<String, TypeExpr>,
    ) {
        if let Some(t) = self.fns.get(generic) {
            let t = t.specialise(subst);
            self.fns.insert(mangled.to_string(), t);
        }
    }

    pub(crate) fn function_mut(&mut self, mangled: &str) -> &mut FnTypes {
        self.fns.entry(mangled.to_string()).or_default()
    }

    /// Record the program's enums with payloads in every function's table
    /// (see [`FnTypes::is_data_enum`]).
    pub(crate) fn set_data_enums(&mut self, names: std::collections::HashSet<String>) {
        let names = std::sync::Arc::new(names);
        for t in self.fns.values_mut() {
            t.data_enums = names.clone();
        }
    }

    /// Rewrite every recorded type with `f` (after monomorphization, a
    /// generic enum instance `Opt2[i32]` is the enum `Opt2_i32` the
    /// monomorphized program declares).
    pub(crate) fn map_types(&mut self, mut f: impl FnMut(&TypeExpr) -> TypeExpr) {
        for t in self.fns.values_mut() {
            for ty in t.map.values_mut().flatten() {
                *ty = f(ty);
            }
        }
    }

    /// Does the struct or enum `name` hold a `rawm` pointer, by the sets
    /// [`Self::set_rawm_types`] recorded?
    pub(crate) fn holds_rawm(&self, name: &str) -> bool {
        self.fns.values().next().is_some_and(|t| t.holds_rawm(name))
    }

    /// Add enums with payloads, and types that hold a `rawm` pointer, to
    /// the sets recorded in every function's table.
    pub(crate) fn extend_type_sets(
        &mut self,
        data_enums: std::collections::HashSet<String>,
        rawm_types: std::collections::HashSet<String>,
    ) {
        let Some(first) = self.fns.values().next() else {
            return;
        };
        let mut data = (*first.data_enums).clone();
        data.extend(data_enums);
        let mut rawm = (*first.rawm_types).clone();
        rawm.extend(rawm_types);
        self.set_data_enums(data);
        self.set_rawm_types(rawm);
    }

    /// Record the program's structs and enums that hold a `rawm` pointer
    /// in every function's table (see [`FnTypes::holds_rawm`]).
    pub(crate) fn set_rawm_types(&mut self, names: std::collections::HashSet<String>) {
        let names = std::sync::Arc::new(names);
        for t in self.fns.values_mut() {
            t.rawm_types = names.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PrimitiveType;

    fn lit(span: Span) -> Expr {
        Expr::IntLit { value: 1, span }
    }

    #[test]
    fn conflicting_records_poison_the_entry() {
        let mut t = FnTypes::default();
        let i32_ = TypeExpr::Primitive(PrimitiveType::I32);
        let i64_ = TypeExpr::Primitive(PrimitiveType::I64);
        t.record(&lit(3..4), &i32_);
        t.record(&lit(3..4), &i32_);
        assert_eq!(t.get(&lit(3..4)), Some(&i32_));
        t.record(&lit(3..4), &i64_);
        assert_eq!(t.get(&lit(3..4)), None, "conflict reads as unknown");
    }

    #[test]
    fn synthetic_spans_are_never_recorded() {
        let mut t = FnTypes::default();
        t.record(&lit(0..0), &TypeExpr::Primitive(PrimitiveType::I32));
        assert!(t.is_empty());
        assert_eq!(t.get(&lit(0..0)), None);
    }
}
