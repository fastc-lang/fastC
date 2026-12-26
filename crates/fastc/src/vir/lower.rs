//! Typed AST to VIR.
//!
//! Lowering is deliberately strict: whatever it can't give an exact C
//! meaning to is refused with a reason, and a refused body leaves the
//! function unmodelled (its `@ensures` become runtime checks). The rules
//! that keep the model faithful to the generated C:
//!
//! - **Types come from the typechecker.** Integer literals take the type
//!   recorded in the side table; every other node's type is derived from
//!   declared variable types and cross-checked against the table.
//! - **The overflow check's type.** Lowering to C checks `+ - *` (signed,
//!   and since 1.6 unsigned outside `@overflow(wrap)`: RFC 0033) at the
//!   type it infers for the *left* operand (an integer literal is
//!   `i32` there). Arithmetic where that differs from the checker's type
//!   is refused, so a trap is never assumed that the C does not perform.
//! - **Narrow integers** (#149). `u8` / `u16` / `i8` / `i16` arithmetic
//!   is at the type's own width: lowering to C converts every result back
//!   to its type (C computes it in `int`), so wrapping results wrap at
//!   their width and checked ones trap if they don't fit. That conversion
//!   uses the type lowering infers for the left operand, so, as for the
//!   overflow check, arithmetic where that differs is refused.
//! - **No aliasing.** A function that takes the address of a variable
//!   VIR models (`addr` / `addrm`) is not modelled, so a call can never
//!   change a local behind VIR's back, unless (#271) the address goes
//!   straight to a call that can't return it: then an `addrm` havocs the
//!   local after the call.
//! - **Places** (#271). The pointee of a `ref` / `mref` parameter of an
//!   integer or `bool`, the integer and `bool` fields (and container
//!   lengths) of a user struct behind one, are variables, read, written,
//!   bound at call sites and havocked when lent mutably, past the
//!   `@requires` only when nothing else can change them
//!   (`places_tracked`).
//! - **Names.** Lowering to C tracks variable types in a flat map, so a
//!   local name reused at another type could give an overflow check the
//!   wrong type. A body that declares a name twice at different types (or
//!   by an `if let`) is not modelled; the same name at the same type in two
//!   scopes is, each declaration with its own VIR variable.
//! - **Loops** (`while`, `for`) are modelled, with their `@invariant`
//!   clauses if they have any (#23, #94), and `break` / `continue` only
//!   inside a loop. A condition that calls a function is evaluated at the
//!   top of each iteration, followed by a `break` when it is false.
//! - **Short circuits.** In a body, the right operand of `&&` / `||` with a
//!   call or a safety check runs under an `if` on the left operand, as in
//!   C.
//!   `switch`, `defer` and `unsafe` blocks are not modelled.
//! - **Stores** through an index, a pointer or a field (since 1.4) change
//!   no modelled variable; an index store's bounds check is an
//!   obligation like a read's.
//! - **Slices** (#155) are modelled by their length, `s.len`, a `usize`,
//!   and since 1.6 (RFC 0012) by their elements when those are integers
//!   (outside `unsafe` functions): `at(s, i)` reads them and `at(s, i) =
//!   v` writes them. Slices may alias one another, and a pointer or a
//!   field may point into one, so a store through anything else, and any
//!   call, forgets the elements of every slice in scope (a havoc).
//! - **Vectors and strings** (RFC 0017, since 1.6). A `ref(Vec[T])` or
//!   `ref(Str)` parameter is a read-only *view*: its length (`v.len`,
//!   `deref(v).len`, `s.len`, `vec::len(v)`, `str::byte_count(s)`) and,
//!   for integer `T` (`u8` for a `Str`), its elements (`at(v, i)` in a
//!   clause, `vec::get(v, i)` / `str::byte_at(s, i)` in a body). An
//!   `mref` one too, but in its `@requires` only. A view is stable for the
//!   whole body when nothing in the function can write it
//!   ([`views_stable`]); otherwise only `@requires` (read on entry) see it.
//! - **Quantifiers** (RFC 0012) `forall(i in lo..hi, p)` / `exists(..)`
//!   are lowered in contract clauses, `@assert` and `@invariant`.
//! - **Refinements** (#22): a refined parameter is assumed on entry, a
//!   call to a function with a refined return type is followed by an
//!   assumption, and every flow into a refined type is an `Assert` at
//!   the flow point.
//! - **Ghost code** (#23): `ghost let` is a `Ghost` assignment, whose
//!   value must be trap-free for anything after it to be proven.
//! - **Floats** (RFC 0020) are SMT floating-point values: `+ - * /`
//!   rounded to nearest, comparisons as IEEE 754 compares (a NaN equals
//!   nothing, `-0.0 == 0.0`), conversions, `is_nan` / `is_finite` /
//!   `signbit` and `bit_cast`. A division traps on a zero divisor unless
//!   its type is `f32ieee` / `f64ieee`; as for integer checks, it is
//!   refused when lowering to C would see a different type. A conversion
//!   of a float to a fixed-width integer traps unless the value fits.

use std::collections::{HashMap, HashSet};

use crate::ast::{self, BinOp, Block, ElseBranch, FnDecl, Stmt as AStmt, TypeExpr, UnaryOp};
use crate::typecheck::FnTypes;

use super::{
    ArithOp, BitOp, CheckGoal, CmpOp, Ctx, Expr, FTest, FloatTy, Function, IntTy, PreludeTypes,
    Site, SiteKind, Stmt, Ty, Var,
};

/// What a name in scope stands for.
#[derive(Debug, Clone)]
enum Binding {
    /// A modelled variable.
    Val(Var),
    /// A variable of a type VIR does not model (pointer, struct, ...).
    Opaque,
    /// An `opt` / `res` variable (#137), modelled by its variant: a `bool`
    /// that is true for `some` / `ok`; and (#285) by the payload of `some`
    /// / `ok` when VIR models its type ([`super::payload_ty`]), whose value
    /// matters only when the variant is true.
    Tag(Var, Option<Var>),
    /// A slice variable (#155), modelled by its length, a `usize`, and
    /// (since 1.6, RFC 0012) by its elements when they are integers.
    Slice(Var, Option<Var>),
    /// A `ref` / `mref` of a `Vec[T]` or `Str` parameter (RFC 0017): its
    /// length and, for integer elements, its elements. Unlike a slice's,
    /// they are never havocked: a view is only in scope where nothing can
    /// write the vector ([`views_stable`]).
    View(Var, Option<Var>),
}

/// Is `ty` an `opt` or `res`, whose variant VIR models as a `bool` (#137)?
fn is_tagged(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Opt(_) | TypeExpr::Res(..))
}

/// Is `ty` a slice, whose length VIR models as a `usize` (#155)?
fn is_slice(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Slice(_))
}

/// The element type of a slice type whose elements VIR models (RFC
/// 0012): an integer type.
fn slice_elem(ty: &TypeExpr) -> Option<IntTy> {
    match ty {
        TypeExpr::Slice(inner) => match Ty::of(inner)? {
            Ty::Int(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

/// Is `e` an `addr(..)` / `addrm(..)` that can't change modelled state
/// (since 1.6)? It is when its operand is a variable (or a field of one)
/// whose type VIR does not model at all: a struct, a `Vec`, a `HashMap`,
/// a `Str`, an array, a reference. A pointer to such a value can only
/// change that value (or its fields), and VIR keeps no variable for it;
/// the scalars, slices and `opt` / `res` values VIR does keep never have
/// their address taken. Needs the checker's types; without them every
/// address counts as a hazard.
pub(crate) fn harmless_address(e: &ast::Expr, types: Option<&FnTypes>) -> bool {
    let (ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. }) = e else {
        return false;
    };
    if crate::fault::active("vir-address-always-harmless") {
        return true;
    }
    let Some(types) = types else {
        return false;
    };
    // Fields, and (#271) memory behind a reference: `addr(deref(s).data)`
    // with `s: mref(Store)` points at the caller's memory, for which VIR
    // keeps no variable (the reference itself, `s`, is not modelled).
    let mut root = operand.as_ref();
    loop {
        match root {
            ast::Expr::Paren { inner, .. } => root = inner,
            ast::Expr::Field { base, .. } => root = base,
            // `addrm(deref(s).items)` (since 1.6): through a reference the
            // pointer reaches the referenced value, which is not a local
            // VIR keeps a variable for. The reference itself is the root.
            ast::Expr::Deref { operand, .. }
                if !crate::fault::active("vir-address-through-deref-refused")
                    && types
                        .get(operand)
                        .is_some_and(|t| matches!(t, TypeExpr::Ref(_) | TypeExpr::Mref(_))) =>
            {
                root = operand
            }
            _ => break,
        }
    }
    matches!(root, ast::Expr::Ident { .. })
        && types.get(root).is_some_and(|t| {
            Ty::of(t).is_none() && !is_tagged(t) && !is_slice(t) && !types.is_data_enum(t)
        })
}

/// For a `ref` / `mref` of a `Vec[T]` or `Str` (RFC 0017): `Some` with the
/// element type when VIR models the elements (integers), else `Some(None)`.
fn container_view(ty: &TypeExpr) -> Option<Option<IntTy>> {
    let (TypeExpr::Ref(inner) | TypeExpr::Mref(inner)) = ty else {
        return None;
    };
    let elem = match ast::container_elem(ty) {
        Some(e) => e,
        // After monomorphization `Vec[u8]` is the struct `Vec_u8`.
        None => {
            let TypeExpr::Named(n) = inner.as_ref() else {
                return None;
            };
            match primitive_named(n.strip_prefix("Vec_")?) {
                Some(p) => TypeExpr::Primitive(p),
                None => return Some(None),
            }
        }
    };
    Some(match Ty::of(&elem) {
        Some(Ty::Int(t)) => Some(t),
        _ => None,
    })
}

/// Is `callee` (as written, or mangled by mono) one of the prelude's
/// length readers, `vec::len` (any element type) or `str::byte_count`?
fn is_len_reader(callee: &str) -> bool {
    let c = callee.replacen("__", "::", 1);
    c == "str::byte_count" || c.strip_prefix("vec::len_").is_some_and(|t| !t.is_empty())
}

/// The primitive type a monomorphized name suffix spells (`u8`, `usize`).
fn primitive_named(s: &str) -> Option<ast::PrimitiveType> {
    use ast::PrimitiveType as P;
    Some(match s {
        "i8" => P::I8,
        "i16" => P::I16,
        "i32" => P::I32,
        "i64" => P::I64,
        "u8" => P::U8,
        "u16" => P::U16,
        "u32" => P::U32,
        "u64" => P::U64,
        "usize" => P::Usize,
        "bool" => P::Bool,
        _ => return None,
    })
}

/// Can a value of type `ty`, held by the function, be used to write memory
/// the function's `ref` parameters point to (RFC 0017)? An `mref`, a raw
/// `rawm` pointer, a slice (slices are writable), a function pointer, an
/// `own`, or a struct or vector by value (it may own memory or hold such a
/// pointer). A `ref` or `raw` can't be written through in safe code.
pub(crate) fn writable(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Mref(_)
        | TypeExpr::Rawm(_)
        | TypeExpr::Slice(_)
        | TypeExpr::Own(_)
        | TypeExpr::Fn { .. }
        | TypeExpr::Named(_)
        | TypeExpr::NamedGeneric(..) => true,
        TypeExpr::Ref(_) | TypeExpr::Raw(_) => false,
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
        TypeExpr::Opt(t) | TypeExpr::Untrusted(t) | TypeExpr::Arr(t, _) => writable(t),
        TypeExpr::Res(a, b) => writable(a) || writable(b),
    }
}

/// Does `ty` contain a `rawm` pointer anywhere, a field of a struct or a
/// payload of an enum of the program's included ([`FnTypes::holds_rawm`])?
fn has_rawm(ty: &TypeExpr, types: &FnTypes) -> bool {
    let deeper = |t: &TypeExpr| has_rawm(t, types);
    match ty {
        TypeExpr::Rawm(_) => true,
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Raw(t)
        | TypeExpr::Own(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Untrusted(t)
        | TypeExpr::Arr(t, _) => deeper(t),
        TypeExpr::Res(a, b) => deeper(a) || deeper(b),
        TypeExpr::NamedGeneric(n, args) => types.holds_rawm(n) || args.iter().any(deeper),
        TypeExpr::Fn { params, ret, .. } => params.iter().any(deeper) || deeper(ret),
        TypeExpr::Named(n) => types.holds_rawm(n),
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
    }
}

/// Can a parameter of type `ty` write only memory of its own, never the
/// buffer of a `ref(Vec[T])` / `ref(Str)` view? An `mref` of a primitive,
/// or of a `Vec` of integers or a `Str`: the no-alias rule (#286, RFC
/// 0016) makes every caller pass it disjoint from the `ref` parameters,
/// and a vector has one owner (RFC 0008), so its buffer is its own. Not a
/// slice (`vec::as_bytes` makes one into a vector's buffer), a struct
/// (whose fields could hold one) or a raw pointer.
fn view_harmless(ty: &TypeExpr) -> bool {
    if crate::fault::active("lower-views-mref-harmless") {
        return matches!(ty, TypeExpr::Mref(_) | TypeExpr::Slice(_));
    }
    match ty {
        TypeExpr::Mref(t) => {
            matches!(**t, TypeExpr::Primitive(_)) || matches!(container_view(ty), Some(Some(_)))
        }
        _ => false,
    }
}

/// Are the `ref(Vec[T])` / `ref(Str)` parameters of `f` unchanged for the
/// whole body, so their views (RFC 0017) hold at every point, `return`
/// included? Yes when nothing the function holds can write the memory they
/// point to: it is not `unsafe` and has no `unsafe` block, no parameter of
/// a writable type (`writable`), and no expression of a type holding a `rawm`
/// (reading `deref(v).data` gives one, which a callee could write through).
/// Every `mref` it can make is then to its own locals, which never share
/// memory with a parameter (a vector has one owner, RFC 0008), and fastC
/// has no mutable globals. This trusts `unsafe` code (in a callee) not to
/// write through a `ref`, as THREAT_MODEL.md records.
///
/// Since 1.6 an `mref` parameter that can only reach its own memory
/// (`view_harmless`) is allowed: the no-alias rule (#286, RFC 0016) has
/// every caller pass it disjoint from the `ref` ones. The `mref` view
/// itself still holds only in the `@requires`.
pub fn views_stable(f: &FnDecl, types: &FnTypes) -> bool {
    if crate::fault::active("lower-views-always-stable") {
        return true;
    }
    if f.is_unsafe
        || f.params
            .iter()
            .any(|p| writable(&p.ty) && !view_harmless(&p.ty))
    {
        return false;
    }
    // A parameter reassigned, or a name that shadows one (a `match`
    // binder too, RFC 0011), would point a view somewhere else.
    let scan = scan(f, Some(types));
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    if scan.assigned.iter().any(|n| params.contains(n))
        || scan.names[f.params.len()..]
            .iter()
            .chain(scan.binders.iter())
            .any(|n| params.contains(n))
    {
        return false;
    }
    let mut unsafe_block = false;
    for_each_stmt_in_block(&f.body, &mut |s| {
        unsafe_block |= matches!(s, AStmt::Unsafe { .. });
    });
    if unsafe_block {
        return false;
    }
    let mut exprs = Vec::new();
    exprs_of_body(f, &mut exprs);
    let mut rawm = false;
    for e in exprs {
        visit(e, &mut |x| {
            rawm |= types.get(x).is_some_and(|t| has_rawm(t, types));
        });
    }
    !rawm
}

/// A place behind a reference parameter that VIR models (#271): the
/// pointee of a `ref(T)` / `mref(T)` of an integer or `bool`
/// (`deref(n)`), or an integer or `bool` field of a user struct behind
/// one (`deref(g).tokens`, `g.tokens`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The parameter's position.
    pub param: usize,
    /// The field, or `None` for the pointee itself.
    pub field: Option<String>,
    pub ty: Ty,
}

/// The places of a function with parameter types `params`, in the
/// canonical order a call binds them in (parameter, then field
/// declaration order). The `k`-th is the function's VIR parameter at
/// position `params.len() + k`.
pub(crate) fn places_of(params: &[TypeExpr], ctx: Option<&Ctx<'_>>) -> Vec<Place> {
    let mut out = Vec::new();
    if crate::fault::active("lower-places-off") {
        return out;
    }
    for (i, ty) in params.iter().enumerate() {
        let (TypeExpr::Ref(inner) | TypeExpr::Mref(inner)) = ty else {
            continue;
        };
        if let Some(t) = place_ty(inner) {
            out.push(Place {
                param: i,
                field: None,
                ty: t,
            });
            continue;
        }
        let TypeExpr::Named(n) = inner.as_ref() else {
            continue;
        };
        if let Some(c) = ctx {
            if c.prelude.with_cap.contains(n) {
                out.push(Place {
                    param: i,
                    field: Some("cap".into()),
                    ty: Ty::Int(IntTy::USIZE),
                });
                continue;
            }
            if n == "Str"
                && let Some(TypeExpr::Named(data)) = &c.prelude.str_data
                && c.prelude.with_cap.contains(data)
            {
                for field in ["data.len", "data.cap"] {
                    // Shared strings already bind their length through
                    // the immutable byte view. Do not shadow that variable.
                    if field == "data.len" && matches!(ty, TypeExpr::Ref(_)) {
                        continue;
                    }
                    out.push(Place {
                        param: i,
                        field: Some(field.into()),
                        ty: Ty::Int(IntTy::USIZE),
                    });
                }
                continue;
            }
        }
        for (f, fty) in ctx.and_then(|c| c.structs.get(n)).into_iter().flatten() {
            if let Some(t) = place_ty(fty) {
                out.push(Place {
                    param: i,
                    field: Some(f.clone()),
                    ty: t,
                });
            } else if has_len_field(fty, ctx.map(|c| &c.prelude)) {
                // A `Vec` / `Deque` field: its length, `deref(s).data.len`.
                out.push(Place {
                    param: i,
                    field: Some(format!("{}.len", f)),
                    ty: Ty::Int(IntTy::USIZE),
                });
                // Track the actual capacity field independently of length.
                // No spare space is assumed. A mutable loan of the whole
                // container invalidates both places via places_lent.
                if let TypeExpr::Named(container) = fty
                    && ctx.is_some_and(|c| c.prelude.with_cap.contains(container))
                {
                    out.push(Place {
                        param: i,
                        field: Some(format!("{}.cap", f)),
                        ty: Ty::Int(IntTy::USIZE),
                    });
                }
            }
        }
    }
    out
}

/// The VIR type of a place of type `ty`: an integer or `bool`. Floats,
/// which VIR models since 1.6 (RFC 0020), are not places (yet): a float
/// behind a reference stays unmodelled.
fn place_ty(ty: &TypeExpr) -> Option<Ty> {
    Ty::of(ty).filter(|t| matches!(t, Ty::Int(_) | Ty::Bool))
}

/// Could a value of type `ty` reach memory that overlaps a `target` (the
/// type a reference parameter points to), and so alias that parameter's
/// places (#271)? It can through a reference, slice or `own` whose
/// pointee overlaps a `target` (is one, holds one by value, or is held by
/// one: a pointer into a field), through any reference it can follow
/// from there, and through a raw pointer or a function pointer (anything).
/// Two distinct objects overlap only if one holds the other, so a
/// `mref(Store)` can't reach a `Guard` just because both hold a `u32`.
fn may_alias(ty: &TypeExpr, target: &TypeExpr, ctx: Option<&Ctx<'_>>, depth: usize) -> bool {
    if depth > 8 {
        return true;
    }
    let deeper = |t: &TypeExpr| may_alias(t, target, ctx, depth + 1);
    let known =
        |n: &str| ctx.is_some_and(|c| c.structs.contains_key(n) || c.prelude.all.contains(n));
    let overlaps = |p: &TypeExpr| -> bool {
        if let TypeExpr::Named(n) = p
            && !known(n)
        {
            return true;
        }
        p == target || contains_type(p, target, ctx, 0) || contains_type(target, p, ctx, 0)
    };
    match ty {
        TypeExpr::Ref(t) | TypeExpr::Mref(t) | TypeExpr::Own(t) | TypeExpr::Slice(t) => {
            overlaps(t) || deeper(t)
        }
        TypeExpr::Raw(_) | TypeExpr::Rawm(_) | TypeExpr::Fn { .. } => true,
        TypeExpr::Opt(t) | TypeExpr::Untrusted(t) | TypeExpr::Arr(t, _) => deeper(t),
        TypeExpr::Res(a, b) => deeper(a) || deeper(b),
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
        // The references a struct holds; the prelude's containers own
        // their buffers (safe code holds no reference to an element), so
        // only their type arguments can hold references.
        TypeExpr::Named(n) => match ctx.and_then(|c| c.structs.get(n)) {
            Some(fields) => fields.iter().any(|(_, f)| deeper(f)),
            None => !ctx.is_some_and(|c| c.prelude.all.contains(n)),
        },
        TypeExpr::NamedGeneric(_, args) => args.iter().any(deeper),
    }
}

/// Does a value of type `outer` hold a `inner` by value (itself, or in a
/// field, an array element or a payload)? A reference to an `inner` may
/// then point into an `outer`.
fn contains_type(outer: &TypeExpr, inner: &TypeExpr, ctx: Option<&Ctx<'_>>, depth: usize) -> bool {
    if outer == inner {
        return true;
    }
    if depth > 8 {
        return true;
    }
    match outer {
        TypeExpr::Named(n) if n == "Str" && ctx.is_some_and(|c| c.prelude.str_data.is_some()) => {
            ctx.and_then(|c| c.prelude.str_data.as_ref())
                .is_some_and(|data| contains_type(data, inner, ctx, depth + 1))
        }
        TypeExpr::Named(n) if ctx.is_some_and(|c| c.prelude.with_cap.contains(n)) => {
            matches!(inner, TypeExpr::Primitive(ast::PrimitiveType::Usize))
        }
        TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => contains_type(t, inner, ctx, depth + 1),
        TypeExpr::Res(a, b) => {
            contains_type(a, inner, ctx, depth + 1) || contains_type(b, inner, ctx, depth + 1)
        }
        TypeExpr::Named(n) => ctx.and_then(|c| c.structs.get(n)).is_some_and(|fields| {
            fields
                .iter()
                .any(|(_, f)| contains_type(f, inner, ctx, depth + 1))
        }),
        _ => false,
    }
}

/// Is the parameter at `index` a reference whose places (#271) keep their
/// meaning through the whole body, so they can be tracked past its
/// `@requires`? Its memory may change only through itself: the function
/// has no `unsafe` code, the parameter is never reassigned or shadowed,
/// no other parameter may alias it ([`may_alias`]), and it appears only
/// as `deref(p)`, a field `p.f` / `deref(p).f`, or (directly, or its
/// memory behind `addr` / `addrm`) as an argument of a call whose result
/// can hold no reference. A call that gets it mutably havocs its places.
fn places_tracked(f: &FnDecl, index: usize, ctx: Option<&Ctx<'_>>, types: &FnTypes) -> bool {
    if crate::fault::active("lower-places-always-tracked") {
        return true;
    }
    let p = &f.params[index];
    let (TypeExpr::Ref(target) | TypeExpr::Mref(target)) = &p.ty else {
        return false;
    };
    if f.is_unsafe {
        return false;
    }
    let mut unsafe_block = false;
    for_each_stmt_in_block(&f.body, &mut |s| {
        unsafe_block |= matches!(s, AStmt::Unsafe { .. });
    });
    if unsafe_block {
        return false;
    }
    if f.params
        .iter()
        .enumerate()
        .any(|(j, q)| j != index && may_alias(&q.ty, target, ctx, 0))
    {
        return false;
    }
    let scan = scan(f, Some(types));
    if scan.assigned.contains(&p.name.as_str())
        || scan.names[f.params.len()..].contains(&p.name.as_str())
    {
        return false;
    }
    let mut exprs = Vec::new();
    exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
    exprs.iter().all(|e| uses_ok(e, &p.name, types, false))
}

/// Does `e` use the reference parameter `name` only in the ways
/// [`places_tracked`] allows? `direct`: `e` is an argument of a call that
/// can't return a reference.
fn uses_ok(e: &ast::Expr, name: &str, types: &FnTypes, direct: bool) -> bool {
    use ast::Expr as E;
    let is_name = |x: &ast::Expr| matches!(strip_parens(x), E::Ident { name: n, .. } if n == name);
    // `deref(p)`, `deref(p).f`, `p.f`: reads (or, as an assignment's
    // target, writes) of its places.
    let place_root = |x: &ast::Expr| -> bool {
        match strip_parens(x) {
            E::Deref { operand, .. } => is_name(operand),
            E::Field { base, .. } => {
                is_name(base)
                    || matches!(strip_parens(base), E::Deref { operand, .. } if is_name(operand))
            }
            _ => false,
        }
    };
    match strip_parens(e) {
        x if is_name(x) => direct,
        x if place_root(x) => true,
        E::Addr { operand, .. } | E::AddrM { operand, .. } => {
            // Its memory, lent to a call; anything else is checked below.
            let mut root = operand.as_ref();
            while let E::Field { base, .. } | E::Paren { inner: base, .. } = root {
                root = base;
            }
            let lent = match strip_parens(root) {
                E::Deref { operand, .. } => is_name(operand),
                r => is_name(r),
            };
            if lent {
                direct
            } else {
                uses_ok(operand, name, types, false)
            }
        }
        E::Call { args, .. } => {
            let plain = types.get(e).is_some_and(|t| !holds_reference(t));
            args.iter().all(|a| uses_ok(a, name, types, plain))
                && strip_call_children(e)
                    .iter()
                    .all(|c| uses_ok(c, name, types, false))
        }
        other => other
            .children()
            .iter()
            .all(|c| uses_ok(c, name, types, false)),
    }
}

/// The sub-expressions of a call other than its arguments (its callee).
fn strip_call_children(e: &ast::Expr) -> Vec<&ast::Expr> {
    match e {
        ast::Expr::Call { callee, .. } => vec![callee.as_ref()],
        _ => Vec::new(),
    }
}

/// The binding of a parameter or `result` of type `ty` held in `var_name`
/// (with [`super::VARIANT_SUFFIX`] for an `opt` / `res`, and
/// [`super::LEN_SUFFIX`] and [`super::ELEMS_SUFFIX`] for a slice). A
/// slice's elements are modelled when `elems` (not in an `unsafe`
/// function, where indexing is unchecked). An enum with payloads in
/// `enums` is modelled by its tag (RFC 0011).
fn param_binding(
    ty: &TypeExpr,
    var_name: String,
    elems: bool,
    enums: Option<&HashMap<String, ast::EnumDecl>>,
) -> Binding {
    match Ty::of_in(ty, enums) {
        Some(t) => Binding::Val(Var {
            name: var_name,
            ty: t,
        }),
        None if is_tagged(ty) => Binding::Tag(
            Var {
                name: format!("{}{}", var_name, super::VARIANT_SUFFIX),
                ty: Ty::Bool,
            },
            super::payload_ty(ty, enums).map(|t| Var {
                name: format!("{}{}", var_name, super::PAYLOAD_SUFFIX),
                ty: t,
            }),
        ),
        None if is_slice(ty) => Binding::Slice(
            Var {
                name: format!("{}{}", var_name, super::LEN_SUFFIX),
                ty: Ty::Int(IntTy::USIZE),
            },
            slice_elem(ty).filter(|_| elems).map(|t| Var {
                name: format!("{}{}", var_name, super::ELEMS_SUFFIX),
                ty: Ty::Elems(t),
            }),
        ),
        // A vector or string behind a reference (RFC 0017).
        None if container_view(ty).is_some() => Binding::View(
            Var {
                name: format!("{}{}", var_name, super::LEN_SUFFIX),
                ty: Ty::Int(IntTy::USIZE),
            },
            container_view(ty).flatten().filter(|_| elems).map(|t| Var {
                name: format!("{}{}", var_name, super::ELEMS_SUFFIX),
                ty: Ty::Elems(t),
            }),
        ),
        None => Binding::Opaque,
    }
}

/// Lowering state for one function.
pub struct Lowerer<'a> {
    types: &'a FnTypes,
    /// The function is `@overflow(wrap)` (RFC 0033): its unsigned `+ - *`
    /// and negation are [`Expr::Wrap`], not checked.
    wrap: bool,
    scopes: Vec<HashMap<String, Binding>>,
    /// Calls lifted out of the expression being lowered; `None` when
    /// calls are not allowed (contract clauses).
    lifted: Option<Vec<Stmt>>,
    /// Inside the right operand of `&&` / `||`, where a lifted call would
    /// run unconditionally although C runs it only sometimes.
    short_circuit: usize,
    is_unsafe: bool,
    next_id: usize,
    /// `result`, when the function returns a modelled value.
    result: Option<Var>,
    /// Constants and refinements, when known.
    ctx: Option<&'a Ctx<'a>>,
    /// Mangled name of the function (the key of its flows).
    fn_name: String,
    /// Variables of a refined type -> the alias.
    refined_vars: HashMap<String, String>,
    /// Modelled loops around the statement being lowered.
    loop_depth: usize,
    /// Set when a branch condition was abstracted (see
    /// [`Lowerer::weaken`]), or an array element read modelled as any
    /// value: why.
    abstracted: Option<String>,
    /// How many operation nodes (`Binary`, `Unary`, `At`) of the function
    /// have each span. A safety check (#63, #88) is only placed for a span
    /// that names exactly one node, so lowering to C can't remove the
    /// check of another operation that shares it.
    op_spans: HashMap<ast::Span, usize>,
    /// Callee `@ensures` clauses assumed after calls (#87).
    assumed: Vec<(String, usize, Expr)>,
    /// Callees whose calls kept the elements (RFC 0012).
    pure_callees: std::collections::BTreeSet<String>,
    /// Is `result` an `opt` / `res`, modelled by its variant (#137)?
    result_tagged: bool,
    /// The payload of an `opt` / `res` `result` (#285): assigned before
    /// every `return`.
    result_payload: Option<Var>,
    /// The payload of the `opt` / `res` the last lifted call returned
    /// (#285), when VIR models it: what its callee's body or `@ensures`
    /// say of it, else unknown.
    call_payload: Option<Var>,
    /// Is `result` a slice, modelled by its length (#155)?
    result_slice: bool,
    /// Only the length of a by-value prelude container, never its buffer.
    result_container: bool,
    /// Set when lowering models an enum tag (see [`super::Function::tags`]).
    tags: std::cell::Cell<bool>,
    /// The elements of a slice `result` (RFC 0012).
    result_elems: Option<Var>,
    /// The elements of the slice the last lifted call returned, a fresh
    /// unknown constrained only by the callee's `@ensures` (RFC 0012).
    call_elems: Option<Var>,
    /// The length of each `ref(Vec[T])` / `ref(Deque[T])` parameter
    /// (since 1.6, #245), by source name: its value on entry.
    /// Parameters the body reassigns or declares again (#270): their
    /// container length is known only on entry.
    rebound_params: HashSet<String>,
    container_lens: HashMap<String, Var>,
    /// The container parameters that may not keep their entry length
    /// throughout the body ([`unstable_lens`]), with why: their length is
    /// known only in the `@requires`, which are evaluated on entry.
    unstable_lens: HashMap<String, String>,
    /// Does every container parameter keep its entry length throughout the
    /// body ([`lens_stable`])?
    lens_stable: bool,
    /// Local `Vec`s whose length is tracked ([`trackable_vecs`]): the
    /// variable holding it, by source name.
    local_lens: HashMap<String, Var>,
    /// The elements of tracked local `Vec`s of an integer type (#285), by
    /// source name: set where the vector is created (unknown), and kept
    /// exact through `vec::push` / `push_within` / `set`; any other call
    /// that may change them gives them a new unknown value, and a call
    /// that could hand out a reference into the vector stops their
    /// tracking ([`Self::elems_after_call`]).
    local_elems: HashMap<String, Var>,
    /// The locals [`trackable_vecs`] found, before their `let` is reached.
    trackable: HashSet<String>,
    /// Those of them whose elements may be tracked too
    /// ([`elem_trackable_vecs`], #285).
    elem_trackable: HashSet<String>,
    /// The struct locals whose scalar fields may be tracked
    /// ([`trackable_structs`], #285).
    struct_trackable: HashSet<String>,
    /// Where the function being lowered starts: which transparent
    /// functions it may use ([`super::same_unit`], #285).
    fn_start: usize,
    /// The tracked fields of struct locals (#285), by local and field:
    /// set from the struct literal that initialises the local, and by
    /// assignments to the field; an assignment to the whole local gives
    /// them new values.
    local_fields: HashMap<(String, String), Var>,
    /// `mref(Vec[T])` parameters whose length is tracked through the body
    /// ([`trackable_mref_params`]): their entry length, by name.
    mref_entry_lens: HashMap<String, Var>,
    /// Lowering a `@requires` clause, evaluated on entry.
    entry_clause: bool,
    /// When the lengths are not stable (an `mref` parameter could alias a
    /// container), the current length of each container parameter, by
    /// source name: a variable set from the entry length and given a new
    /// unknown value after every call that receives a mutable route and
    /// every store through a pointer (since 1.6, #245).
    container_cur: HashMap<String, Var>,
    /// The places behind reference parameters VIR tracks (#271), by
    /// parameter and field (`None`: the pointee).
    places: HashMap<(String, Option<String>), Var>,
    /// Lowering a function to inline it into specifications (RFC 0023):
    /// its calls to other such functions are inlined too, rather than
    /// lifted.
    inline_mode: bool,
    /// The inlined callees, with their definitions, as key text for the
    /// proof cache (RFC 0023).
    inlined: std::collections::BTreeSet<String>,
}

/// Is `ty` a prelude struct with a `len: usize` field (`Vec[T]`,
/// `Deque[T]`)? The checker's types name it `Vec[T]`, declarations after
/// monomorphisation `Vec_T`; both are looked up among the prelude's
/// structs, so a user struct is never taken for one. Without `ctx`, no.
fn has_len_field(ty: &TypeExpr, prelude: Option<&PreludeTypes>) -> bool {
    let Some(prelude) = prelude else {
        return false;
    };
    match ty {
        TypeExpr::Named(n) => prelude.with_len.contains(n),
        TypeExpr::NamedGeneric(n, _) => {
            prelude.with_len.contains(n)
                || prelude.with_len.iter().any(|s| {
                    s.strip_prefix(n.as_str())
                        .is_some_and(|r| r.starts_with('_'))
                })
        }
        _ => false,
    }
}

/// Is `ty` `ref(Vec[T])` or `ref(Deque[T])`, whose length VIR models
/// (since 1.6, #245)?
pub(crate) fn is_ref_container(ty: &TypeExpr, prelude: Option<&PreludeTypes>) -> bool {
    matches!(ty, TypeExpr::Ref(inner) if has_len_field(inner, prelude))
}

/// Can a value of type `ty` carry a way to change memory the function
/// does not own: a mutable reference or a pointer, or a user type that
/// might hold one? Conservative: only primitives, slices, read-only
/// references and the prelude's own types (whose pointer fields only
/// `unsafe` code can write through) are known not to.
fn may_mutate(ty: &TypeExpr, prelude: Option<&PreludeTypes>) -> bool {
    // A prelude type by its declared name (`Str`, `Vec_i32`) or, in the
    // checker's types, its generic name (`Vec`).
    let known = |n: &str| {
        prelude.is_some_and(|t| {
            t.all.contains(n)
                || t.all
                    .iter()
                    .any(|s| s.strip_prefix(n).is_some_and(|r| r.starts_with('_')))
        })
    };
    match ty {
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
        TypeExpr::Ref(t)
        | TypeExpr::Slice(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Arr(t, _)
        | TypeExpr::Untrusted(t) => may_mutate(t, prelude),
        TypeExpr::Res(a, b) => may_mutate(a, prelude) || may_mutate(b, prelude),
        TypeExpr::NamedGeneric(n, args) => !known(n) || args.iter().any(|a| may_mutate(a, prelude)),
        TypeExpr::Named(n) => !known(n),
        TypeExpr::Mref(_)
        | TypeExpr::Raw(_)
        | TypeExpr::Rawm(_)
        | TypeExpr::Own(_)
        | TypeExpr::Fn { .. } => true,
    }
}

/// Does every container `f` receives by `ref` keep its length while `f`
/// runs (since 1.6, #245)? Changing it needs a mutable reference to it,
/// and fastC has no mutable globals, so one could only arrive through a
/// parameter: true when no parameter can carry one ([`may_mutate`]) and
/// `f` has no `unsafe` code (trusted like C, which could cast a `ref`
/// away). Calls are fine: a callee gets at most what `f` has.
fn lens_stable(f: &FnDecl, prelude: Option<&PreludeTypes>) -> bool {
    fn unsafe_in(b: &Block) -> bool {
        b.stmts.iter().any(|s| match s {
            AStmt::Unsafe { .. } => true,
            AStmt::If {
                then_block,
                else_block,
                ..
            } => {
                unsafe_in(then_block)
                    || match else_block {
                        Some(ElseBranch::Else(b)) => unsafe_in(b),
                        Some(ElseBranch::ElseIf(s)) => unsafe_in(&Block {
                            stmts: vec![(**s).clone()],
                            span: 0..0,
                        }),
                        None => false,
                    }
            }
            AStmt::IfLet {
                then_block,
                else_block,
                ..
            } => unsafe_in(then_block) || else_block.as_ref().is_some_and(unsafe_in),
            AStmt::While { body, .. }
            | AStmt::For { body, .. }
            | AStmt::Defer { body, .. }
            | AStmt::Block(body) => unsafe_in(body),
            AStmt::Switch { cases, default, .. } => {
                cases.iter().any(|c| {
                    unsafe_in(&Block {
                        stmts: c.stmts.clone(),
                        span: 0..0,
                    })
                }) || default.as_ref().is_some_and(|d| {
                    unsafe_in(&Block {
                        stmts: d.clone(),
                        span: 0..0,
                    })
                })
            }
            _ => false,
        })
    }
    crate::fault::active("vir-container-len-always-stable")
        || (!f.is_unsafe
            && !f.params.iter().any(|p| may_mutate(&p.ty, prelude))
            && !unsafe_in(&f.body))
}

/// `ty` as the source spells it: `mref(Vec[u8])`, not the monomorphised
/// `mref(Vec_u8)`.
fn source_type(ty: &TypeExpr) -> String {
    let text = ty.to_string();
    let mut out = String::new();
    for word in text.split_inclusive(['(', ')', ',', ' ']) {
        let (body, sep) = match word.char_indices().last() {
            Some((k, c)) if "(), ".contains(c) => (&word[..k], &word[k..]),
            _ => (word, ""),
        };
        match body.split_once('_') {
            Some((head @ ("Vec" | "Deque" | "HashSet"), elem)) => {
                out.push_str(&format!("{}[{}]{}", head, elem, sep))
            }
            _ => out.push_str(word),
        }
    }
    out
}

/// Can a parameter of type `ty` change memory only through references
/// the no-alias rule tracks (#286, RFC 0016)? Then, in a function with
/// no `unsafe` code, it reaches nothing a `ref` parameter reaches: the
/// caller had to pass them disjoint. Raw pointers, function values and
/// types outside `covered` ([`super::collect_alias_covered`]) are not.
fn alias_covered(ty: &TypeExpr, covered: &HashSet<String>) -> bool {
    match ty {
        TypeExpr::Primitive(_) | TypeExpr::Void => true,
        TypeExpr::Ref(t)
        | TypeExpr::Mref(t)
        | TypeExpr::Opt(t)
        | TypeExpr::Arr(t, _)
        | TypeExpr::Untrusted(t) => alias_covered(t, covered),
        TypeExpr::Res(a, b) => alias_covered(a, covered) && alias_covered(b, covered),
        TypeExpr::Slice(t) => matches!(**t, TypeExpr::Primitive(_)),
        TypeExpr::Named(n) => covered.contains(n),
        TypeExpr::NamedGeneric(n, args) => {
            covered.contains(n) && args.iter().all(|a| alias_covered(a, covered))
        }
        TypeExpr::Raw(_) | TypeExpr::Rawm(_) => crate::fault::active("vir-noalias-raw-covered"),
        TypeExpr::Fn { .. } | TypeExpr::Own(_) | TypeExpr::Infer => false,
    }
}

/// The container parameters of `f` whose length can change while `f`
/// runs although [`lens_stable`] is false, each with why; a container
/// parameter not listed keeps its entry length. A `ref(Vec[T])` with `T` a
/// primitive type can only change through another parameter that may
/// reach a `Vec[T]`: an `mref(Vec[U])` or `mref(Deque[U])` with `U` a
/// different primitive type, or an `mref` of a primitive, can't (a
/// `Vec[U]` holds no `Vec[T]`), so `decode(src: ref(Vec[u8]), out:
/// mref(Vec[u64]))` keeps `src`'s length. Anything else that
/// [`may_mutate`] counts against every container.
///
/// Since 1.6 the no-alias rule (#286, RFC 0016) makes every caller pass
/// parameters that reach disjoint memory when one of them can write, so
/// in a function without `unsafe` code no other parameter can reach a
/// `ref` parameter's container: one whose type is
/// [`alias_covered`] (all its ways to write are references the rule
/// tracks) is harmless whatever it holds.
fn unstable_lens(
    f: &FnDecl,
    prelude: Option<&PreludeTypes>,
    covered: Option<&HashSet<String>>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if lens_stable(f, prelude) {
        return out;
    }
    // The element type of a `Vec[T]` / `Deque[T]` (`Vec_u8` after
    // monomorphisation), by name, when it is a primitive type.
    const PRIMITIVES: &[&str] = &[
        "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64", "bool", "usize",
        "isize",
    ];
    let element = |ty: &TypeExpr| -> Option<String> {
        if !has_len_field(ty, prelude) {
            return None;
        }
        match ty {
            TypeExpr::NamedGeneric(_, args) => match args.as_slice() {
                [TypeExpr::Primitive(t)] => Some(t.name().to_string()),
                _ => None,
            },
            TypeExpr::Named(n) => n
                .split_once('_')
                .map(|(_, suffix)| suffix)
                .filter(|s| PRIMITIVES.contains(s))
                .map(str::to_string),
            _ => None,
        }
    };
    let mut fn_wide = f.is_unsafe;
    for_each_stmt_in_block(&f.body, &mut |s| {
        fn_wide |= matches!(s, AStmt::Unsafe { .. })
    });
    for p in &f.params {
        let TypeExpr::Ref(inner) = &p.ty else {
            continue;
        };
        if !has_len_field(inner, prelude) {
            continue;
        }
        let elem = element(inner);
        let why = if fn_wide {
            Some("the function has `unsafe` code".to_string())
        } else {
            f.params.iter().filter(|q| q.name != p.name).find_map(|q| {
                if !may_mutate(&q.ty, prelude) {
                    return None;
                }
                let harmless = match (&q.ty, &elem) {
                    (TypeExpr::Mref(m), Some(t)) => match m.as_ref() {
                        TypeExpr::Primitive(_) => true,
                        other => element(other).is_some_and(|u| u != *t),
                    },
                    _ => false,
                } || covered.is_some_and(|c| alias_covered(&q.ty, c));
                (!harmless).then(|| {
                    format!(
                        "the length of `{}` is not tracked in this function: parameter `{}` ({}) \
                         could change it. Read `{}` in a helper function that takes no `mref` \
                         parameter, or pass the length in",
                        p.name,
                        q.name,
                        source_type(&q.ty),
                        p.name
                    )
                })
            })
        };
        if let Some(why) = why {
            out.insert(p.name.clone(), why);
        }
    }
    out
}

/// Does `f` just return its one parameter's length: `return
/// (deref(v)).len;` with `v: ref(Vec[T])` (the prelude's `vec::len`)?
/// A call to it is that length (since 1.6, #245).
pub(crate) fn is_len_accessor(f: &FnDecl, prelude: &PreludeTypes) -> bool {
    has_len_accessor_body(f) && is_ref_container(&f.params[0].ty, Some(prelude))
}

/// The body shape is part of the proof interface. Module indexing runs
/// before type resolution, so keep candidates even if their parameter
/// later turns out not to be a prelude container.
pub(crate) fn has_len_accessor_body(f: &FnDecl) -> bool {
    let [p] = f.params.as_slice() else {
        return false;
    };
    let [AStmt::Return { value: Some(e), .. }] = f.body.stmts.as_slice() else {
        return false;
    };
    matches!(container_root(e), Some(name) if name == p.name)
}

/// `v` for `(deref(v)).len`, `deref(v).len` or `v.len` (parentheses
/// anywhere).
fn container_root(e: &ast::Expr) -> Option<&str> {
    let ast::Expr::Field { base, field, .. } = strip_parens(e) else {
        return None;
    };
    if field != "len" {
        return None;
    }
    let base = match strip_parens(base) {
        ast::Expr::Deref { operand, .. } => strip_parens(operand),
        b => b,
    };
    match base {
        ast::Expr::Ident { name, .. } => Some(name),
        _ => None,
    }
}

/// Lower `f` (whose mangled name is `name`). `types` is the typechecker's
/// table for `f`; without it nothing can be modelled.
pub fn lower_function(f: &FnDecl, name: &str, types: Option<&FnTypes>) -> Function {
    lower_function_in(f, name, types, None)
}

/// A refined alias's predicate (the conjunction of its chain) over
/// [`super::SELF_SYMBOL`].
pub fn refinement_pred(
    def: &crate::refine::RefineDef,
    types: Option<&crate::typecheck::TypeTable>,
    ctx: &Ctx<'_>,
) -> Result<Expr, String> {
    let ty = Ty::of(&def.base).ok_or("the base type is not modelled")?;
    let this = Var {
        name: super::SELF_SYMBOL.to_string(),
        ty,
    };
    if def.preds.is_empty() {
        return Err("the predicate is not available".into());
    }
    let mut out: Option<Expr> = None;
    for (owner, pred) in &def.preds {
        let fn_types = types
            .and_then(|t| t.function(&crate::refine::pred_table_key(owner)))
            .ok_or("no type information for the predicate")?;
        let mut lw = Lowerer::new(fn_types, false, Some(ctx), "");
        lw.bind("self", Binding::Val(this.clone()));
        let p = lw.clause(pred, None)?;
        out = Some(match out {
            None => p,
            Some(acc) => Expr::And(Box::new(acc), Box::new(p)),
        });
    }
    out.ok_or_else(|| "empty predicate".into())
}

/// [`lower_function`] with the program's constants and refinements.
pub fn lower_function_in(
    f: &FnDecl,
    name: &str,
    types: Option<&FnTypes>,
    ctx: Option<&Ctx<'_>>,
) -> Function {
    lower_function_with(f, name, types, ctx, false).0
}

/// The most nodes an inlined callee may have (RFC 0023): each `if` in a
/// body copies what follows it into both branches.
const MAX_INLINE_SIZE: usize = 4000;

/// `f` as a call in a specification inlines it (RFC 0023, see
/// [`super::Inline`]), or why it can't be. `guarded`: does `f` check its
/// `@requires` on entry (it runs at V1 or above; a function a
/// specification calls never loses its entry checks)? Every function it
/// calls must already be in `ctx.inline`.
pub fn inline_def(
    f: &FnDecl,
    name: &str,
    types: Option<&FnTypes>,
    ctx: &Ctx<'_>,
    guarded: bool,
) -> Result<super::Inline, String> {
    if (0..f.params.len()).any(|i| ctx.param_refinement(name, i).is_some()) {
        return Err("it has a parameter of a refined type".into());
    }
    if is_tagged(&f.return_type) {
        return Err("it returns an opt / res".into());
    }
    inline_def_within(f, name, types, ctx, guarded, MAX_INLINE_SIZE)
}

/// The most nodes a transparent function's inlined body may have (#285):
/// it is inlined at every call in a body, so smaller than a
/// specification function's.
pub const MAX_TRANSPARENT_SIZE: usize = 600;

/// [`inline_def`] with at most `max_size` nodes, for a transparent
/// function (#285). A parameter of a refined type is allowed here: a call
/// in a body checks the refinement of its argument before the callee runs
/// (a specification could not).
pub fn inline_def_within(
    f: &FnDecl,
    name: &str,
    types: Option<&FnTypes>,
    ctx: &Ctx<'_>,
    guarded: bool,
    max_size: usize,
) -> Result<super::Inline, String> {
    // An `opt` / `res` (#285): its variant, and its payload when VIR
    // models it.
    let tagged = is_tagged(&f.return_type);
    // A procedure (#285): it returns nothing, and what it leaves in its
    // places is its value.
    let procedure = f.return_type == TypeExpr::Void && !f.params.is_empty();
    if f.return_type != TypeExpr::Primitive(ast::PrimitiveType::Bool)
        && !matches!(Ty::of(&f.return_type), Some(Ty::Int(_)))
        && !tagged
        && !procedure
    {
        return Err("it returns a type VIR does not model".into());
    }
    let (func, body) = lower_function_with(f, name, types, Some(ctx), true);
    if procedure {
        let stmts = func.body.as_ref().map_err(Clone::clone)?;
        let places: Vec<Var> = func
            .params
            .iter()
            .filter(|p| p.var.name.contains(super::PLACE_MARK))
            .map(|p| p.var.clone())
            .collect();
        if places.is_empty() {
            return Err("it returns nothing and writes no place VIR tracks".into());
        }
        let mut writes = Vec::new();
        for p in places {
            let v = body_expr_of(stmts, true, &mut 0, Some(&p))?;
            if super::size(&v) > max_size {
                return Err("its body is too large to inline".into());
            }
            // A place the body leaves alone needs no write.
            if v != Expr::Var(p.clone()) {
                writes.push((p, v));
            }
        }
        if writes.is_empty() {
            return Err("it writes nothing VIR tracks".into());
        }
        let guard = if guarded && !crate::fault::active("inline-unguarded") {
            func.requires
                .into_iter()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|why| format!("its @requires is not modelled: {}", why))?
        } else {
            Vec::new()
        };
        return Ok(super::Inline {
            params: func.params,
            guard,
            body: Expr::Bool(true),
            payload: None,
            tagged: false,
            writes,
        });
    }
    let body = body.ok_or("it has no body")??;
    let payload = match (&func.result_payload, &func.body) {
        (Some(rp), Ok(stmts)) => {
            let p = body_expr_of(stmts, true, &mut 0, Some(rp))?;
            // Every `return` assigns it first; one that didn't would leave
            // its value free in every copy.
            if free_vars(&p).contains(&rp.name) {
                return Err("a `return` leaves its payload unset".into());
            }
            Some(p)
        }
        _ => None,
    };
    let guard = if guarded && !crate::fault::active("inline-unguarded") {
        func.requires
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|why| format!("its @requires is not modelled: {}", why))?
    } else {
        Vec::new()
    };
    if super::size(&body) > max_size {
        return Err("its body is too large to inline".into());
    }
    if body.ty() != func.result.as_ref().map_or(Ty::Bool, |r| r.ty) {
        return Err("its result type is not modelled".into());
    }
    if payload.as_ref().is_some_and(|p| super::size(p) > max_size) {
        return Err("its body is too large to inline".into());
    }
    Ok(super::Inline {
        params: func.params,
        guard,
        body,
        payload,
        tagged,
        writes: Vec::new(),
    })
}

/// Does `def`'s body or guard read the variable `name`?
fn def_reads(def: &super::Inline, name: &str) -> bool {
    let mut found = false;
    let mut look = |e: &Expr| {
        if let Expr::Var(v) = e
            && v.name == name
        {
            found = true;
        }
    };
    super::walk(&def.body, &mut look);
    for g in def
        .guard
        .iter()
        .chain(&def.payload)
        .chain(def.writes.iter().map(|(_, w)| w))
    {
        super::walk(g, &mut look);
    }
    found
}

/// A modelled body as one expression (RFC 0023): `let`s for assignments,
/// `ite` for branches (each branch followed by the rest of the body), the
/// value of the first `return`. Entry assumptions (the `@requires` and
/// refinements, stated by the guard) and safety checks (whose traps the
/// operations carry) are dropped; anything else is refused.
fn body_expr(stmts: &[Stmt], entry: bool, fresh: &mut usize) -> Result<Expr, String> {
    body_expr_of(stmts, entry, fresh, None)
}

/// [`body_expr`]; with `proj`, the value the variable `proj` holds at the
/// first `return` instead of the returned value (#285: the payload of an
/// `opt` / `res` result, which lowering assigns before every `return`).
fn body_expr_of(
    stmts: &[Stmt],
    entry: bool,
    fresh: &mut usize,
    proj: Option<&Var>,
) -> Result<Expr, String> {
    let body_expr =
        |stmts: &[Stmt], entry: bool, fresh: &mut usize| body_expr_of(stmts, entry, fresh, proj);
    let Some((first, rest)) = stmts.split_first() else {
        // A procedure (#285) may end without a `return`.
        return match proj {
            Some(p) => Ok(Expr::Var(p.clone())),
            None => Err("it can fall off the end".into()),
        };
    };
    Ok(match first {
        Stmt::Return(_) if proj.is_some() => Expr::Var(proj.expect("checked").clone()),
        Stmt::Return(Some(e)) => e.clone(),
        Stmt::Return(None) => return Err("it returns no value".into()),
        Stmt::Assume(_) if entry => return body_expr(rest, true, fresh),
        // A check VIR states is a trap of the operation it precedes; one
        // it can't state (or code it leaves out) may trap unseen.
        Stmt::Check {
            goal: CheckGoal::Unproven(why),
            ..
        } => return Err(format!("it has a check the verifier can't state ({})", why)),
        Stmt::Check { site, .. } if site.kind == SiteKind::Opaque => {
            return Err("it has code the verifier leaves out".into());
        }
        Stmt::Check { .. } => return body_expr(rest, entry, fresh),
        Stmt::Assign { var, value } => Expr::Let {
            var: var.clone(),
            value: Box::new(value.clone()),
            body: Box::new(body_expr(rest, false, fresh)?),
        },
        Stmt::Eval(e) => {
            *fresh += 1;
            Expr::Let {
                var: Var {
                    name: format!("q.ev{}", fresh),
                    ty: e.ty(),
                },
                value: Box::new(e.clone()),
                body: Box::new(body_expr(rest, false, fresh)?),
            }
        }
        Stmt::If { cond, then_, else_ } => {
            let branch = |b: &[Stmt], fresh: &mut usize| {
                let mut all = b.to_vec();
                all.extend_from_slice(rest);
                body_expr(&all, false, fresh)
            };
            Expr::Ite {
                cond: Box::new(cond.clone()),
                then_: Box::new(branch(then_, fresh)?),
                else_: Box::new(branch(else_, fresh)?),
            }
        }
        // A `match` binder or a field read in a body is an unknown value
        // (RFC 0011): the inlined body would not be a function of its
        // arguments.
        Stmt::Call { callee, .. } if callee == "<unknown value>" => {
            return Err(
                "it reads a value the verifier does not model (a `match` binder, a field)".into(),
            );
        }
        Stmt::Call { callee, .. } => {
            return Err(format!("it calls `{}`, which can't be inlined", callee));
        }
        Stmt::Assert { .. } => return Err("it has an @assert".into()),
        Stmt::Loop(_) => return Err("it has a loop".into()),
        _ => return Err("its body has a statement that can't be inlined".into()),
    })
}

/// [`lower_function_in`]; in `inline_mode` (RFC 0023), calls to functions
/// in `ctx.inline` are inlined in the body too, and the body is also
/// returned as one expression ([`body_expr`]).
fn lower_function_with(
    f: &FnDecl,
    name: &str,
    types: Option<&FnTypes>,
    ctx: Option<&Ctx<'_>>,
    inline_mode: bool,
) -> (Function, Option<Result<Expr, String>>) {
    let unmodelled = |why: &str| Function {
        name: name.to_string(),
        params: Vec::new(),
        result: None,
        requires: f.requires.iter().map(|_| Err(why.to_string())).collect(),
        ensures: f.ensures.iter().map(|_| Err(why.to_string())).collect(),
        body: Err(why.to_string()),
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: false,
        param_facts: Vec::new(),
        abstracted: None,
        assumed: Vec::new(),
        result_elems: None,
        pure_callees: Vec::new(),
        len_note: None,
        tags: false,
        result_payload: None,
        decreases: f.decreases.as_ref().map(|d| super::Measure {
            span: d.span.clone(),
            kind: super::MeasureKind::Explicit(
                d.exprs.iter().map(|_| Err(why.to_string())).collect(),
            ),
        }),
        inlined: Vec::new(),
    };
    // A monomorphized prelude function has no type table. Its `@requires`
    // over a vector parameter's length (`i < deref(v).len`, RFC 0017) need
    // none: lower them alone, so its call sites can be proven.
    let empty = FnTypes::default();
    let untyped = types.is_none();
    if untyped
        && (!f.params.iter().any(|p| container_view(&p.ty).is_some())
            || crate::fault::active("lower-untyped-requires-off"))
    {
        return (unmodelled("no type information for this function"), None);
    }
    let types = types.unwrap_or(&empty);
    if !f.generics.is_empty() {
        return (
            unmodelled("generic functions are verified per instantiation"),
            None,
        );
    }

    let mut lw = Lowerer::new(types, f.is_unsafe, ctx, name);
    lw.wrap = f.wraps_unsigned();
    lw.inline_mode = inline_mode;
    let prelude = ctx.map(|c| &c.prelude);
    lw.lens_stable = lens_stable(f, prelude);
    lw.unstable_lens = unstable_lens(f, prelude, ctx.map(|c| &c.alias_covered));
    lw.trackable = trackable_vecs(f);
    lw.elem_trackable = elem_trackable_vecs(f, &lw.trackable);
    lw.struct_trackable = trackable_structs(f);
    lw.fn_start = f.span.start;
    let mref_tracked = trackable_mref_params(f, prelude);
    {
        let scan = scan(f, Some(types));
        let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
        lw.rebound_params = scan
            .assigned
            .iter()
            .chain(scan.names[f.params.len()..].iter())
            .filter(|n| params.contains(*n))
            .map(|n| n.to_string())
            .collect();
    }
    {
        let mut exprs = Vec::new();
        exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
        exprs.extend(f.requires.iter());
        exprs.extend(f.ensures.iter());
        exprs.extend(f.decreases.iter().flat_map(|d| &d.exprs));
        for e in exprs {
            visit(e, &mut |x| {
                if let ast::Expr::Binary { span, .. }
                | ast::Expr::Unary { span, .. }
                | ast::Expr::At { span, .. }
                | ast::Expr::Cast { span, .. }
                | ast::Expr::SubSlice { span, .. } = x
                {
                    *lw.op_spans.entry(span.clone()).or_insert(0) += 1;
                }
            });
        }
    }

    let mut params = Vec::new();
    let mut param_facts = Vec::new();
    let mut symbols = HashSet::new();
    for (index, p) in f.params.iter().enumerate() {
        let binding = match param_binding(
            &p.ty,
            super::param_symbol(&p.name),
            !f.is_unsafe,
            ctx.map(|c| &c.enums),
        ) {
            b @ (Binding::Tag(..) | Binding::Slice(..) | Binding::View(..)) => {
                let (Binding::Tag(var, _) | Binding::Slice(var, _) | Binding::View(var, _)) = &b
                else {
                    unreachable!()
                };
                if !symbols.insert(var.name.clone()) {
                    return (unmodelled("two parameters share an SMT name"), None);
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                // A slice's elements (RFC 0012), or a view's (RFC 0017): a
                // second parameter at the same position, of type `Ty::Elems`.
                if let Binding::Slice(_, Some(elems)) | Binding::View(_, Some(elems)) = &b {
                    if !symbols.insert(elems.name.clone()) {
                        return (unmodelled("two parameters share an SMT name"), None);
                    }
                    params.push(super::Param {
                        source: p.name.clone(),
                        index,
                        var: elems.clone(),
                    });
                }
                // A view's length is also the container length #245 tracks
                // (one variable; #245's stability rule governs it past the
                // `@requires`, the view's own the elements).
                if let Binding::View(len, _) = &b {
                    // No vector or string is longer than `isize::MAX`.
                    param_facts.push(len_fits_isize(len));
                    if is_ref_container(&p.ty, prelude) {
                        lw.container_lens.insert(p.name.clone(), len.clone());
                    } else if mref_tracked.contains(&p.name) {
                        // An `mref(Vec[T])` view's length is also the entry
                        // length the body tracks through calls (#288).
                        lw.mref_entry_lens.insert(p.name.clone(), len.clone());
                    }
                }
                b
            }
            Binding::Val(var) => {
                if !symbols.insert(var.name.clone()) {
                    return (unmodelled("two parameters share an SMT name"), None);
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                // A refined parameter satisfies its predicate on entry:
                // every caller's argument was checked or proven, and a
                // function reachable otherwise checks it on entry.
                if let Some(alias) = ctx.and_then(|c| c.param_refinement(name, index)) {
                    lw.refined_vars.insert(var.name.clone(), alias.to_string());
                    if let Ok(fact) = ctx
                        .expect("ctx")
                        .instantiate(alias, &Expr::Var(var.clone()))
                    {
                        param_facts.push(fact);
                    }
                }
                Binding::Val(var)
            }
            // A `ref(Vec[T])` is modelled by its length (since 1.6, #245),
            // read through `lw.container_lens`; the name stays opaque.
            Binding::Opaque if is_ref_container(&p.ty, prelude) => {
                let var = Var {
                    name: format!("{}{}", super::param_symbol(&p.name), super::LEN_SUFFIX),
                    ty: Ty::Int(IntTy::USIZE),
                };
                if !symbols.insert(var.name.clone()) {
                    return (unmodelled("two parameters share an SMT name"), None);
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                param_facts.push(len_fits_isize(&var));
                lw.container_lens.insert(p.name.clone(), var);
                Binding::Opaque
            }
            // An `mref(Vec[T])` no other parameter can reach and the body
            // only lends to calls (since 1.6): its entry length is an input,
            // and the body tracks it through the calls that get it.
            Binding::Opaque if mref_tracked.contains(&p.name) => {
                let var = Var {
                    name: format!("{}{}", super::param_symbol(&p.name), super::LEN_SUFFIX),
                    ty: Ty::Int(IntTy::USIZE),
                };
                if !symbols.insert(var.name.clone()) {
                    return (unmodelled("two parameters share an SMT name"), None);
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                param_facts.push(len_fits_isize(&var));
                lw.mref_entry_lens.insert(p.name.clone(), var);
                Binding::Opaque
            }
            Binding::Opaque => Binding::Opaque,
        };
        lw.scopes[0].insert(p.name.clone(), binding);
    }
    // Lengths that may change are tracked as state (#245); `unsafe fn`
    // code is not, since it may write anywhere.
    if !lw.lens_stable && !f.is_unsafe {
        let mut names: Vec<String> = lw
            .container_lens
            .keys()
            .filter(|n| lw.unstable_lens.contains_key(n.as_str()))
            .cloned()
            .collect();
        names.sort();
        for n in names {
            let cur = lw.fresh(&format!("{}.len", n), Ty::Int(IntTy::USIZE));
            lw.container_cur.insert(n, cur);
        }
    }

    // The places behind reference parameters (#271): VIR parameters after
    // the declared ones, in [`places_of`] order, which calls bind.
    let param_types: Vec<TypeExpr> = f.params.iter().map(|p| p.ty.clone()).collect();
    let places = places_of(&param_types, ctx);
    let n_places = places.len();
    for (k, pl) in places.into_iter().enumerate() {
        let pname = &f.params[pl.param].name;
        let var = Var {
            name: super::place_symbol(pname, pl.field.as_deref()),
            ty: pl.ty,
        };
        if !symbols.insert(var.name.clone()) {
            return (unmodelled("two parameters share an SMT name"), None);
        }
        params.push(super::Param {
            source: super::place_source(pname, pl.field.as_deref()),
            index: f.params.len() + k,
            var: var.clone(),
        });
        lw.places.insert((pname.clone(), pl.field), var);
    }
    // The payloads of `opt` / `res` parameters (#285): VIR parameters after
    // the places, in [`super::payloads_of`] order, which calls bind.
    for (j, (i, _)) in super::payloads_of(&param_types, ctx.map(|c| &c.enums))
        .into_iter()
        .enumerate()
    {
        let Some(Binding::Tag(_, Some(var))) = lw.scopes[0].get(&f.params[i].name).cloned() else {
            continue;
        };
        if !symbols.insert(var.name.clone()) {
            return (unmodelled("two parameters share an SMT name"), None);
        }
        params.push(super::Param {
            source: f.params[i].name.clone(),
            index: f.params.len() + n_places + j,
            var,
        });
    }

    // An `opt` / `res` result is modelled by its variant (#137), a slice
    // by its length (#155).
    let result = match param_binding(
        &f.return_type,
        super::RESULT_SYMBOL.to_string(),
        !f.is_unsafe,
        ctx.map(|c| &c.enums),
    ) {
        Binding::Val(v) => Some(v),
        Binding::Tag(v, payload) => {
            lw.result_tagged = true;
            lw.result_payload = payload;
            Some(v)
        }
        Binding::Slice(v, elems) => {
            lw.result_slice = true;
            lw.result_elems = elems;
            Some(v)
        }
        Binding::Opaque
            if f.span.start >= crate::diag::files::PRELUDE_BASE
                && !f.ensures.is_empty()
                && (has_len_field(&f.return_type, prelude)
                    || matches!(&f.return_type, TypeExpr::Named(n) if n == ast::STR_TYPE)) =>
        {
            lw.result_container = true;
            Some(Var {
                name: format!("{}{}", super::RESULT_SYMBOL, super::LEN_SUFFIX),
                ty: Ty::Int(IntTy::USIZE),
            })
        }
        // A returned reference to a vector is not modelled.
        Binding::View(..) | Binding::Opaque => None,
    };
    lw.result = result.clone();

    lw.entry_clause = true;
    let requires = f
        .requires
        .iter()
        .map(|c| lw.clause(c, None))
        .collect::<Vec<_>>();
    lw.entry_clause = false;
    // Views (RFC 0017) hold on entry, where `@requires` read them; past it
    // only when nothing in the function can write them.
    // An `mref` view (its own `@requires` only) never holds past it.
    let stable = views_stable(f, types);
    for p in &f.params {
        if let Some(b) = lw.scopes[0].get_mut(&p.name)
            && matches!(b, Binding::View(..))
            && (!stable || matches!(p.ty, TypeExpr::Mref(_)))
        {
            *b = Binding::Opaque;
        }
    }
    // Past the `@requires`, a parameter's places are kept only where
    // nothing but the parameter itself can change them (#271).
    let untracked: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .filter(|(i, _)| !places_tracked(f, *i, ctx, types))
        .map(|(_, p)| p.name.clone())
        .collect();
    lw.places.retain(|(p, _), _| !untracked.contains(p));
    let ensures = f
        .ensures
        .iter()
        .map(|c| lw.clause(c, Some(result.as_ref())))
        .collect::<Vec<_>>();
    // A function's measure is over its parameters on entry (#294).
    let decreases = f.decreases.as_ref().map(|d| super::Measure {
        span: d.span.clone(),
        kind: super::MeasureKind::Explicit(d.exprs.iter().map(|c| lw.measure(c)).collect()),
    });

    if untyped {
        let why = "no type information for this function";
        return (
            Function {
                requires,
                ensures: f.ensures.iter().map(|_| Err(why.to_string())).collect(),
                body: Err(why.to_string()),
                params,
                result,
                ..unmodelled(why)
            },
            None,
        );
    }
    // A predicate's expression is a specification (RFC 0023). As a body
    // it is one goal: it never traps (`e == e` holds exactly when `e`
    // does not trap), then its value is returned.
    let pred_value = f.pred_body().map(|e| lw.clause(e, None));
    let body = match (&pred_value, f.pred_body()) {
        (Some(Ok(v)), Some(e)) if !inline_mode => {
            let mut out: Vec<Stmt> = param_facts.iter().cloned().map(Stmt::Assume).collect();
            out.push(Stmt::Assert {
                site: Site {
                    kind: SiteKind::Assert,
                    span: e.span(),
                },
                cond: Expr::Cmp(CmpOp::Eq, Box::new(v.clone()), Box::new(v.clone())),
            });
            out.push(Stmt::Return(Some(v.clone())));
            Ok(out)
        }
        (Some(Err(why)), _) if !inline_mode => Err(why.clone()),
        _ => lw.body(f, &param_facts, &requires),
    };
    let inline_body = inline_mode.then(|| match pred_value {
        Some(v) => v,
        None => match &body {
            Ok(stmts) => body_expr(stmts, true, &mut 0),
            Err(why) => Err(why.clone()),
        },
    });
    let abstracted = if body.is_ok() {
        lw.abstracted.take()
    } else {
        None
    };

    let func = Function {
        name: name.to_string(),
        params,
        result,
        requires,
        ensures,
        body,
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: params_stable(f, Some(types)),
        param_facts,
        abstracted,
        assumed: std::mem::take(&mut lw.assumed),
        tags: f
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(std::iter::once(&f.return_type))
            .any(|t| lw.is_enum(t))
            || lw.tags.get(),
        result_elems: lw.result_elems.clone(),
        result_payload: lw.result_payload.clone(),
        pure_callees: std::mem::take(&mut lw.pure_callees).into_iter().collect(),
        len_note: f
            .params
            .iter()
            .find_map(|p| lw.unstable_lens.get(&p.name).cloned()),
        decreases,
        inlined: std::mem::take(&mut lw.inlined).into_iter().collect(),
    };
    (func, inline_body)
}

/// A lowered `@decreases` component must be an integer (#294); the
/// typechecker already insists, so this only guards what VIR assumes.
fn measure_component(e: Expr) -> Result<Expr, String> {
    match e.ty() {
        Ty::Int(_) => Ok(e),
        _ => Err("a measure component is not an integer".into()),
    }
}

/// `f`'s `@requires[idx]` in VIR, for a function the checker recorded no
/// types for (the instances of the prelude's generic functions, such as
/// `vec::get`), so that a call site's obligation can still be stated
/// (since 1.6, #245). Only a small subset is lowered, exactly: integer
/// and bool parameters, a container parameter's length (`(deref(v)).len`
/// for `v: ref(Vec[T])`), literals given a type by a cast or by the other
/// operand of a comparison, comparisons, `&&`, `||` and `!`. Anything
/// else is an error. Returns the clause and the parameters it reads.
pub fn untyped_requires(
    f: &FnDecl,
    idx: usize,
    ctx: &PreludeTypes,
) -> Result<(Expr, Vec<super::Param>), String> {
    fn lower(
        f: &FnDecl,
        ctx: &PreludeTypes,
        e: &ast::Expr,
        want: Option<Ty>,
        used: &mut Vec<super::Param>,
    ) -> Result<Expr, String> {
        use ast::Expr as E;
        let param = |name: &str| f.params.iter().position(|p| p.name == name);
        let bind = |index: usize, var: Var, used: &mut Vec<super::Param>| {
            if !used.iter().any(|p| p.index == index) {
                used.push(super::Param {
                    source: f.params[index].name.clone(),
                    index,
                    var: var.clone(),
                });
            }
            Expr::Var(var)
        };
        match strip_parens(e) {
            E::BoolLit { value, .. } => Ok(Expr::Bool(*value)),
            E::IntLit { .. } => match (crate::typecheck::literal_value(e), want) {
                (Some(v), Some(Ty::Int(t))) => int_lit(v, t),
                _ => Err("an untyped literal".into()),
            },
            E::Cast { ty, expr, .. } => match (crate::typecheck::literal_value(expr), Ty::of(ty)) {
                (Some(v), Some(Ty::Int(t))) => int_lit(v, t),
                _ => Err("only a cast of a literal is lowered here".into()),
            },
            E::Ident { name, .. } => {
                let i = param(name).ok_or("not a parameter")?;
                let ty = Ty::of(&f.params[i].ty).ok_or("a parameter VIR does not model")?;
                let var = Var {
                    name: super::param_symbol(name),
                    ty,
                };
                Ok(bind(i, var, used))
            }
            field @ E::Field { .. } => {
                let name = container_root(field).ok_or("a field VIR does not model")?;
                let i = param(name).ok_or("not a parameter")?;
                // `vec::set(v: mref(Vec[T]), ..)` too (since 1.6): the
                // caller binds its argument's length before the call.
                let container = is_ref_container(&f.params[i].ty, Some(ctx))
                    || matches!(&f.params[i].ty, TypeExpr::Mref(t) if has_len_field(t, Some(ctx)));
                if !container {
                    return Err("not a container parameter".into());
                }
                let var = Var {
                    name: format!("{}{}", super::param_symbol(name), super::LEN_SUFFIX),
                    ty: Ty::Int(IntTy::USIZE),
                };
                Ok(bind(i, var, used))
            }
            E::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => Ok(Expr::Not(Box::new(lower(
                f,
                ctx,
                operand,
                Some(Ty::Bool),
                used,
            )?))),
            E::Binary { op, lhs, rhs, .. } => {
                let cmp = match op {
                    BinOp::Eq => Some(CmpOp::Eq),
                    BinOp::Ne => Some(CmpOp::Ne),
                    BinOp::Lt => Some(CmpOp::Lt),
                    BinOp::Le => Some(CmpOp::Le),
                    BinOp::Gt => Some(CmpOp::Gt),
                    BinOp::Ge => Some(CmpOp::Ge),
                    _ => None,
                };
                if let Some(cmp) = cmp {
                    // A bare literal takes the other operand's type.
                    let (l, r) = match lower(f, ctx, lhs, None, used) {
                        Ok(l) => {
                            let r = lower(f, ctx, rhs, Some(l.ty()), used)?;
                            (l, r)
                        }
                        Err(_) => {
                            let r = lower(f, ctx, rhs, None, used)?;
                            (lower(f, ctx, lhs, Some(r.ty()), used)?, r)
                        }
                    };
                    if l.ty() != r.ty() {
                        return Err("operands of different types".into());
                    }
                    return Ok(Expr::Cmp(cmp, Box::new(l), Box::new(r)));
                }
                let l = lower(f, ctx, lhs, Some(Ty::Bool), used)?;
                let r = lower(f, ctx, rhs, Some(Ty::Bool), used)?;
                if l.ty() != Ty::Bool || r.ty() != Ty::Bool {
                    return Err("a logical operator on a non-bool".into());
                }
                match op {
                    BinOp::And => Ok(Expr::And(Box::new(l), Box::new(r))),
                    BinOp::Or => Ok(Expr::Or(Box::new(l), Box::new(r))),
                    _ => Err("an operator not lowered here".into()),
                }
            }
            _ => Err("an expression not lowered here".into()),
        }
    }
    let clause = f.requires.get(idx).ok_or("no such clause")?;
    let mut used = Vec::new();
    let e = lower(f, ctx, clause, Some(Ty::Bool), &mut used)?;
    if e.ty() != Ty::Bool {
        return Err("the clause is not a bool".into());
    }
    Ok((e, used))
}

/// Lower `e` at `f`'s entry, where only the parameters are in scope and
/// calls are not allowed. Used for call arguments when the caller's body
/// isn't modelled (sound only if [`params_stable`]) and for suggested
/// preconditions.
pub fn entry_expr(f: &FnDecl, types: Option<&FnTypes>, e: &ast::Expr) -> Result<Expr, String> {
    let types = types.ok_or("no type information for this function")?;
    // A view (RFC 0017) holds at a call in the body only when nothing in
    // the function can write it; otherwise its value there is unknown.
    let stable = views_stable(f, types);
    let mut scope = HashMap::new();
    for p in &f.params {
        let b = match param_binding(&p.ty, super::param_symbol(&p.name), !f.is_unsafe, None) {
            Binding::View(..) if !stable || matches!(p.ty, TypeExpr::Mref(_)) => Binding::Opaque,
            b => b,
        };
        scope.insert(p.name.clone(), b);
    }
    let mut lw = Lowerer::new(types, f.is_unsafe, None, "");
    lw.wrap = f.wraps_unsigned();
    lw.scopes = vec![scope];
    match types.get(e) {
        // An `opt` / `res` argument: its variant (#137).
        Some(t) if is_tagged(t) => lw.tag(e),
        // A slice argument: its length (#155).
        Some(t) if is_slice(t) => lw.slice_len(e),
        _ => lw.expr(e),
    }
}

/// Do the parameters keep their entry values throughout the body, and
/// does every use of a parameter's name mean the parameter? True when no
/// statement assigns to a parameter, no binding (`let`, `if let`, `for`)
/// reuses a parameter's name, and nothing takes an address other than a
/// `harmless_address`.
pub fn params_stable(f: &FnDecl, types: Option<&FnTypes>) -> bool {
    if crate::fault::active("lower-params-stable") {
        return true;
    }
    let scan = scan(f, types);
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    !scan.takes_address
        && !scan.assigned.iter().any(|n| params.contains(n))
        && scan.names[f.params.len()..]
            .iter()
            .chain(scan.binders.iter())
            .all(|n| !params.contains(n))
}

/// Why [`params_stable`] is false, in a clause: "it reassigns a
/// parameter", "it declares a parameter's name again" or "it takes the
/// address of a variable VIR models".
pub fn params_unstable_reason(f: &FnDecl, types: Option<&FnTypes>) -> &'static str {
    let scan = scan(f, types);
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    if scan.assigned.iter().any(|n| params.contains(n)) {
        "it reassigns a parameter"
    } else if scan.names[f.params.len()..]
        .iter()
        .any(|n| params.contains(n))
    {
        "it declares a parameter's name again"
    } else if scan.takes_address {
        "it takes the address of a variable VIR models (addr / addrm), so a parameter may \
         change through it"
    } else {
        "its parameters may change"
    }
}

/// What a walk over a function body found.
struct Scan<'s> {
    /// Every declared name: parameters, `let`s, `if let` and `for` bindings.
    names: Vec<&'s str>,
    /// Every name assigned to with `x = ...`.
    assigned: Vec<&'s str>,
    /// Does any expression take an address that is not a
    /// [`harmless_address`]?
    takes_address: bool,
    /// The names `match` arms bind (RFC 0011). Each arm is its own scope,
    /// in VIR and in the C (lowering restores its local types after an
    /// arm), so arms may reuse a name, and a binder may shadow a `let`.
    binders: Vec<&'s str>,
}

fn scan<'s>(f: &'s FnDecl, types: Option<&FnTypes>) -> Scan<'s> {
    let mut exprs = Vec::new();
    let mut names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    exprs_in_block(&f.body, &mut exprs, &mut names);
    let mut assigned = Vec::new();
    let mut takes_address = false;
    // `f(addr(x))` / `f(addrm(x))` of a local VIR models, directly as a call
    // argument (#271): the callee may write `x` (an `addrm`), which the call
    // then havocs, but can't keep the address past the call (escape
    // analysis, RFC 0007) unless its result can hold a reference.
    let mut call_args: HashSet<ast::Span> = HashSet::new();
    let mut passed_mut = Vec::new();
    for e in &exprs {
        visit(e, &mut |x| {
            if let ast::Expr::Call { args, .. } = x
                && types
                    .and_then(|t| t.get(x))
                    .is_some_and(|t| !holds_reference(t))
            {
                for a in args {
                    if let Some((name, mutable)) = address_of_local(a) {
                        call_args.insert(strip_parens(a).span());
                        if mutable {
                            passed_mut.push(name.to_string());
                        }
                    }
                }
            }
        });
    }
    for e in &exprs {
        visit(e, &mut |x| {
            if matches!(x, ast::Expr::Addr { .. } | ast::Expr::AddrM { .. })
                && !harmless_address(x, types)
                && (crate::fault::active("lower-call-arg-address-refused")
                    || !call_args.contains(&x.span()))
            {
                takes_address = true;
            }
        });
    }
    assigned_in_block(&f.body, &mut assigned);
    let mut binders = Vec::new();
    for_each_stmt_in_block(&f.body, &mut |s| {
        if let AStmt::Match { arms, .. } = s {
            for arm in arms {
                binders.extend(arm.pattern.kind.bound_names());
            }
        }
    });
    // A local lent by `addrm` counts as assigned (by the callee).
    for n in passed_mut {
        if let Some(d) = names.iter().find(|d| **d == n) {
            assigned.push(*d);
        }
    }
    Scan {
        names,
        assigned,
        takes_address,
        binders,
    }
}

/// `x` and whether it is `addrm`, for `addr(x)` / `addrm(x)` of a plain
/// name.
fn address_of_local(e: &ast::Expr) -> Option<(&str, bool)> {
    let (operand, mutable) = match strip_parens(e) {
        ast::Expr::Addr { operand, .. } => (operand, false),
        ast::Expr::AddrM { operand, .. } => (operand, true),
        _ => return None,
    };
    match strip_parens(operand) {
        ast::Expr::Ident { name, .. } => Some((name, mutable)),
        _ => None,
    }
}

/// Can a value of type `ty` hold a reference, pointer or slice (a struct
/// may)? A call returning one could hand back an address it was given.
fn holds_reference(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => false,
        TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => holds_reference(t),
        TypeExpr::Res(a, b) => holds_reference(a) || holds_reference(b),
        _ => true,
    }
}

fn assigned_in_block<'s>(b: &'s Block, out: &mut Vec<&'s str>) {
    for s in &b.stmts {
        assigned_in_stmt(s, out);
    }
}

fn assigned_in_stmt<'s>(s: &'s AStmt, out: &mut Vec<&'s str>) {
    let target = |e: &'s ast::Expr, out: &mut Vec<&'s str>| {
        if let ast::Expr::Ident { name, .. } = e {
            out.push(name);
        }
    };
    match s {
        AStmt::Assign { lhs, .. } => target(lhs, out),
        AStmt::If {
            then_block,
            else_block,
            ..
        } => {
            assigned_in_block(then_block, out);
            match else_block {
                Some(ElseBranch::Else(b)) => assigned_in_block(b, out),
                Some(ElseBranch::ElseIf(s)) => assigned_in_stmt(s, out),
                None => {}
            }
        }
        AStmt::IfLet {
            then_block,
            else_block,
            ..
        } => {
            assigned_in_block(then_block, out);
            if let Some(b) = else_block {
                assigned_in_block(b, out);
            }
        }
        AStmt::Match { arms, .. } => {
            for arm in arms {
                assigned_in_block(&arm.body, out);
            }
        }
        AStmt::While { body, .. } => assigned_in_block(body, out),
        AStmt::Assert { .. } | AStmt::GhostLet { .. } => {}
        AStmt::For {
            init, step, body, ..
        } => {
            if let Some(ast::ForInit::Assign { lhs, .. }) = init {
                target(lhs, out);
            }
            if let Some(ast::ForStep::Assign { lhs, .. }) = step {
                target(lhs, out);
            }
            assigned_in_block(body, out);
        }
        AStmt::Switch { cases, default, .. } => {
            for c in cases {
                for s in &c.stmts {
                    assigned_in_stmt(s, out);
                }
            }
            for s in default.iter().flatten() {
                assigned_in_stmt(s, out);
            }
        }
        AStmt::Defer { body, .. } | AStmt::Unsafe { body, .. } | AStmt::Block(body) => {
            assigned_in_block(body, out)
        }
        _ => {}
    }
}

/// Does the body take an address, or declare a name twice (or shadow a
/// parameter)? Either makes the function unmodelled.
fn body_hazard(f: &FnDecl, types: &FnTypes) -> Option<String> {
    let scan = scan(f, Some(types));
    if scan.takes_address {
        return Some(
            "the body takes the address (addr / addrm) of a variable VIR models, so locals \
             may alias"
                .into(),
        );
    }
    // A name declared again is harmless when every declaration has the
    // same type: VIR gives each its own variable and scope, and the C
    // lowering's flat map of local types then has the right type whichever
    // declaration it saw last. Two `for (let i: usize = ...)` loops, or a
    // `let ch = ...` in each branch, are the common case.
    let decls = declared_types(f);
    let mut seen = HashSet::new();
    for n in &scan.names {
        if !seen.insert(*n) && decls.get(n).copied().flatten().is_none() {
            return Some(format!(
                "the name `{}` is declared more than once in the function, with different types \
                 or by an `if let`; rename one of them",
                n
            ));
        }
    }
    if let Some(p) = scan
        .binders
        .iter()
        .find(|b| f.params.iter().any(|p| p.name == **b))
    {
        return Some(format!("a `match` arm binds `{}`, a parameter's name", p));
    }
    None
}

/// The declared type of every name in `f` (parameters, `let`, `for` and
/// `ghost let` bindings), or `None` for a name declared at two different
/// types or bound by an `if let` (whose payload type is not written).
fn declared_types(f: &FnDecl) -> HashMap<&str, Option<&TypeExpr>> {
    let mut out: HashMap<&str, Option<&TypeExpr>> = HashMap::new();
    fn put<'s>(
        out: &mut HashMap<&'s str, Option<&'s TypeExpr>>,
        name: &'s str,
        ty: Option<&'s TypeExpr>,
    ) {
        match out.get(name) {
            None => {
                out.insert(name, ty);
            }
            Some(prev) => {
                if !matches!((prev, ty), (Some(a), Some(b)) if a == &b) {
                    out.insert(name, None);
                }
            }
        }
    }
    for p in &f.params {
        put(&mut out, &p.name, Some(&p.ty));
    }
    for_each_stmt_in_block(&f.body, &mut |s| match s {
        AStmt::Let { name, ty, .. } | AStmt::GhostLet { name, ty, .. } => {
            put(&mut out, name, Some(ty))
        }
        AStmt::For {
            init: Some(ast::ForInit::Let { name, ty, .. }),
            ..
        } => put(&mut out, name, Some(ty)),
        AStmt::IfLet {
            name, else_name, ..
        } => {
            put(&mut out, name, None);
            if let Some(n) = else_name {
                put(&mut out, n, None);
            }
        }
        _ => {}
    });
    out
}

fn exprs_in_stmt<'s>(s: &'s AStmt, out: &mut Vec<&'s ast::Expr>, names: &mut Vec<&'s str>) {
    match s {
        AStmt::Let { name, init, .. } => {
            names.push(name);
            out.push(init);
        }
        AStmt::Assign { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        AStmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            out.push(cond);
            exprs_in_block(then_block, out, names);
            match else_block {
                Some(ElseBranch::Else(b)) => exprs_in_block(b, out, names),
                Some(ElseBranch::ElseIf(s)) => exprs_in_stmt(s, out, names),
                None => {}
            }
        }
        // Binders are collected apart (see `Scan::binders`).
        AStmt::Match {
            scrutinee, arms, ..
        } => {
            out.push(scrutinee);
            for arm in arms {
                exprs_in_block(&arm.body, out, names);
            }
        }
        AStmt::IfLet {
            name,
            expr,
            then_block,
            else_name,
            else_block,
            ..
        } => {
            names.push(name);
            if let Some(n) = else_name {
                names.push(n);
            }
            out.push(expr);
            exprs_in_block(then_block, out, names);
            if let Some(b) = else_block {
                exprs_in_block(b, out, names);
            }
        }
        AStmt::While {
            cond,
            body,
            invariants,
            decreases,
            ..
        } => {
            out.push(cond);
            out.extend(invariants.iter());
            out.extend(decreases.iter().flat_map(|d| &d.exprs));
            exprs_in_block(body, out, names);
        }
        AStmt::Assert { cond, .. } => out.push(cond),
        AStmt::GhostLet { name, init, .. } => {
            names.push(name);
            out.push(init);
        }
        AStmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            decreases,
            ..
        } => {
            out.extend(invariants.iter());
            out.extend(decreases.iter().flat_map(|d| &d.exprs));
            match init {
                Some(ast::ForInit::Let { name, init, .. }) => {
                    names.push(name);
                    out.push(init);
                }
                Some(ast::ForInit::Assign { lhs, rhs }) => {
                    out.push(lhs);
                    out.push(rhs);
                }
                Some(ast::ForInit::Call(e)) => out.push(e),
                None => {}
            }
            if let Some(c) = cond {
                out.push(c);
            }
            match step {
                Some(ast::ForStep::Assign { lhs, rhs }) => {
                    out.push(lhs);
                    out.push(rhs);
                }
                Some(ast::ForStep::Call(e)) => out.push(e),
                None => {}
            }
            exprs_in_block(body, out, names);
        }
        AStmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            out.push(expr);
            for c in cases {
                for s in &c.stmts {
                    exprs_in_stmt(s, out, names);
                }
            }
            for s in default.iter().flatten() {
                exprs_in_stmt(s, out, names);
            }
        }
        AStmt::Return { value, .. } => out.extend(value.iter()),
        AStmt::Expr { expr, .. } | AStmt::Discard { expr, .. } => out.push(expr),
        AStmt::Defer { body, .. } | AStmt::Unsafe { body, .. } | AStmt::Block(body) => {
            exprs_in_block(body, out, names)
        }
        AStmt::Break { .. } | AStmt::Continue { .. } => {}
    }
}
fn exprs_in_block<'s>(b: &'s Block, out: &mut Vec<&'s ast::Expr>, names: &mut Vec<&'s str>) {
    for s in &b.stmts {
        exprs_in_stmt(s, out, names);
    }
}
/// Every expression in `f`'s body (not its contract clauses), nested
/// statements included; `@assert` and `@invariant` conditions count.
pub(crate) fn exprs_of_body<'s>(f: &'s FnDecl, out: &mut Vec<&'s ast::Expr>) {
    exprs_in_block(&f.body, out, &mut Vec::new());
}

/// Call `f` on every statement in `b`, nested ones included (pre-order).
pub(crate) fn for_each_stmt_in_block<'s>(b: &'s Block, f: &mut dyn FnMut(&'s AStmt)) {
    for s in &b.stmts {
        for_each_stmt(s, f);
    }
}

fn for_each_stmt<'s>(s: &'s AStmt, f: &mut dyn FnMut(&'s AStmt)) {
    f(s);
    match s {
        AStmt::If {
            then_block,
            else_block,
            ..
        } => {
            for_each_stmt_in_block(then_block, f);
            match else_block {
                Some(ElseBranch::Else(b)) => for_each_stmt_in_block(b, f),
                Some(ElseBranch::ElseIf(s)) => for_each_stmt(s, f),
                None => {}
            }
        }
        AStmt::IfLet {
            then_block,
            else_block,
            ..
        } => {
            for_each_stmt_in_block(then_block, f);
            if let Some(b) = else_block {
                for_each_stmt_in_block(b, f);
            }
        }
        AStmt::Match { arms, .. } => {
            for arm in arms {
                for_each_stmt_in_block(&arm.body, f);
            }
        }
        AStmt::While { body, .. }
        | AStmt::For { body, .. }
        | AStmt::Defer { body, .. }
        | AStmt::Unsafe { body, .. }
        | AStmt::Block(body) => for_each_stmt_in_block(body, f),
        AStmt::Switch { cases, default, .. } => {
            for c in cases {
                for s in &c.stmts {
                    for_each_stmt(s, f);
                }
            }
            for s in default.iter().flatten() {
                for_each_stmt(s, f);
            }
        }
        _ => {}
    }
}

fn contains_call(e: &ast::Expr) -> bool {
    let mut found = false;
    visit(e, &mut |x| found |= matches!(x, ast::Expr::Call { .. }));
    found
}

/// Visit `e` and every sub-expression.
pub(crate) fn visit(e: &ast::Expr, f: &mut dyn FnMut(&ast::Expr)) {
    use ast::Expr as E;
    f(e);
    match e {
        E::Binary { lhs, rhs, .. } => {
            visit(lhs, f);
            visit(rhs, f);
        }
        E::Unary { operand, .. }
        | E::Paren { inner: operand, .. }
        | E::Addr { operand, .. }
        | E::AddrM { operand, .. }
        | E::Deref { operand, .. }
        | E::Cast { expr: operand, .. }
        | E::Some { value: operand, .. }
        | E::Ok { value: operand, .. }
        | E::Err { value: operand, .. }
        | E::Is { value: operand, .. }
        | E::IsVariant { value: operand, .. }
        | E::FloatFn { value: operand, .. }
        | E::Field { base: operand, .. } => visit(operand, f),
        E::UnwrapOr { value, default, .. } => {
            visit(value, f);
            visit(default, f);
        }
        E::IntFn { args, .. } => {
            for a in args {
                visit(a, f);
            }
        }
        E::Call { callee, args, .. } => {
            visit(callee, f);
            for a in args {
                visit(a, f);
            }
        }
        E::At { base, index, .. } => {
            visit(base, f);
            visit(index, f);
        }
        E::StructLit { fields, .. } => {
            for fi in fields {
                visit(&fi.value, f);
            }
        }
        E::ArrayLit { elems, .. } => {
            for x in elems {
                visit(x, f);
            }
        }
        E::SubSlice { base, lo, hi, .. } => {
            visit(base, f);
            visit(lo, f);
            visit(hi, f);
        }
        E::Quant { lo, hi, body, .. } => {
            visit(lo, f);
            visit(hi, f);
            visit(body, f);
        }
        E::IntLit { .. }
        | E::FloatLit { .. }
        | E::BoolLit { .. }
        | E::Ident { .. }
        | E::SizeOf { .. }
        | E::CStr { .. }
        | E::Bytes { .. }
        | E::None { .. }
        | E::Null { .. }
        | E::Closure { .. } => {}
    }
}

impl<'a> Lowerer<'a> {
    fn new(types: &'a FnTypes, is_unsafe: bool, ctx: Option<&'a Ctx<'a>>, fn_name: &str) -> Self {
        Lowerer {
            types,
            wrap: false,
            scopes: vec![HashMap::new()],
            lifted: None,
            short_circuit: 0,
            is_unsafe,
            next_id: 0,
            result: None,
            ctx,
            fn_name: fn_name.to_string(),
            refined_vars: HashMap::new(),
            loop_depth: 0,
            abstracted: None,
            op_spans: HashMap::new(),
            assumed: Vec::new(),
            pure_callees: Default::default(),
            result_tagged: false,
            result_payload: None,
            call_payload: None,
            result_slice: false,
            result_container: false,
            result_elems: None,
            call_elems: None,
            container_lens: HashMap::new(),
            unstable_lens: HashMap::new(),
            rebound_params: HashSet::new(),
            lens_stable: false,
            local_lens: HashMap::new(),
            local_elems: HashMap::new(),
            elem_trackable: HashSet::new(),
            struct_trackable: HashSet::new(),
            fn_start: 0,
            local_fields: HashMap::new(),
            trackable: HashSet::new(),
            mref_entry_lens: HashMap::new(),
            entry_clause: false,
            container_cur: HashMap::new(),
            tags: std::cell::Cell::new(false),
            places: HashMap::new(),
            inline_mode: false,
            inlined: Default::default(),
        }
    }

    /// The place (#271) `e` names: `deref(p)`, `deref(p).f` or `p.f` of a
    /// reference parameter whose places are in scope.
    fn place_of(&self, e: &ast::Expr) -> Option<Var> {
        let name_of = |x: &ast::Expr| match strip_parens(x) {
            ast::Expr::Ident { name, .. } => Some(name.clone()),
            _ => None,
        };
        let key = match strip_parens(e) {
            ast::Expr::Deref { operand, .. } => (name_of(operand)?, None),
            ast::Expr::Field { base, field, .. } => {
                let root = match strip_parens(base) {
                    ast::Expr::Deref { operand, .. } => operand.as_ref(),
                    b => b,
                };
                match (name_of(root), strip_parens(root)) {
                    (Some(n), _) => (n, Some(field.clone())),
                    // A container field's length or capacity.
                    (
                        None,
                        ast::Expr::Field {
                            base: inner,
                            field: f,
                            ..
                        },
                    ) if field == "len" || field == "cap" => {
                        let r = match strip_parens(inner) {
                            ast::Expr::Deref { operand, .. } => operand.as_ref(),
                            b => b,
                        };
                        (name_of(r)?, Some(format!("{f}.{field}")))
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        // A tracked field of a struct local (#285): `p.f`, not through a
        // `deref`.
        if let (ast::Expr::Field { base, .. }, (local, Some(field))) = (strip_parens(e), &key)
            && matches!(strip_parens(base), ast::Expr::Ident { .. })
            && let Some(v) = self.local_fields.get(&(local.clone(), field.clone()))
        {
            return Some(v.clone());
        }
        // A local of the same name hides the parameter.
        if self.scopes[1..].iter().any(|s| s.contains_key(&key.0)) {
            return None;
        }
        self.places.get(&key).cloned()
    }

    /// The fields of struct local `name` initialised by `init` (#285), as
    /// statements assigning their tracked variables, when `name` is
    /// [`trackable_structs`] and `init` a struct literal, without calls, of
    /// a struct whose fields are all integers or `bool`s and all given.
    /// `None` (nothing tracked) otherwise.
    fn struct_fields_from(&mut self, name: &str, init: &ast::Expr) -> Option<StructFields> {
        let ast::Expr::StructLit {
            name: sname,
            fields,
            ..
        } = strip_parens(init)
        else {
            return None;
        };
        if !self.struct_trackable.contains(name) || self.is_unsafe {
            return None;
        }
        let decl = self.ctx?.structs.get(sname)?.clone();
        let mut calls = false;
        for fi in fields {
            visit(&fi.value, &mut |x| {
                calls |= matches!(x, ast::Expr::Call { .. })
            });
        }
        if calls || decl.len() != fields.len() {
            return None;
        }
        let mut stmts = Vec::new();
        let mut vars = Vec::new();
        // In the literal's order, as written.
        for fi in fields {
            let (_, fty) = decl.iter().find(|(n, _)| *n == fi.name)?;
            let t = Ty::of(fty)?;
            let var = self.fresh(&format!("{}.{}", name, fi.name), t);
            self.assign(&var, &fi.value, &mut stmts).ok()?;
            vars.push((fi.name.clone(), var));
        }
        Some((stmts, vars))
    }

    /// The caller's value of the callee place `field` (or pointee) behind
    /// the argument `a` (#271): the caller's own place for `p`,
    /// `addr(deref(p))`, `addrm(deref(p))` (or `addr(deref(p).f)` for a
    /// pointee), or a local `x` for `addr(x)` / `addrm(x)`.
    fn place_arg(&self, a: &ast::Expr, field: Option<&str>, ty: Ty) -> Option<Expr> {
        let deref_of = |x: &ast::Expr| ast::Expr::Deref {
            operand: Box::new(x.clone()),
            span: 0..0,
        };
        let pointee = match strip_parens(a) {
            ast::Expr::Ident { .. } => deref_of(a),
            ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. } => {
                (**operand).clone()
            }
            _ => return None,
        };
        let v = match field {
            Some(f) => self.place_of(&ast::Expr::Field {
                base: Box::new(pointee),
                field: f.to_string(),
                span: 0..0,
            })?,
            None => match self.place_of(&pointee) {
                Some(v) => v,
                None => match strip_parens(&pointee) {
                    ast::Expr::Ident { name, .. } => match self.lookup(name)? {
                        Binding::Val(v) => v.clone(),
                        _ => return None,
                    },
                    _ => return None,
                },
            },
        };
        (v.ty == ty).then_some(Expr::Var(v))
    }

    /// The places a call argument lets the callee write (#271): every
    /// place of `p` for `p` itself (an `mref`) or `addrm(deref(p))`, the
    /// place `f` for `addrm(deref(p).f)` / `addrm(p.f)`.
    fn places_lent(&self, a: &ast::Expr) -> Vec<Var> {
        let all = |p: &str| -> Vec<Var> {
            let mut v: Vec<(&Option<String>, &Var)> = self
                .places
                .iter()
                .filter(|((q, _), _)| q == p)
                .map(|((_, f), v)| (f, v))
                .collect();
            v.sort_by(|x, y| x.0.cmp(y.0));
            v.into_iter().map(|(_, v)| v.clone()).collect()
        };
        match strip_parens(a) {
            ast::Expr::Ident { name, .. }
                if self
                    .types
                    .get(a)
                    .is_some_and(|t| matches!(t, TypeExpr::Mref(_))) =>
            {
                all(name)
            }
            ast::Expr::AddrM { operand, .. } => match strip_parens(operand) {
                ast::Expr::Deref { operand: d, .. } => match strip_parens(d) {
                    ast::Expr::Ident { name, .. } => all(name),
                    _ => Vec::new(),
                },
                place @ ast::Expr::Field { .. } => {
                    if let Some(v) = self.place_of(place) {
                        return vec![v];
                    }
                    // The first field on the way down (`data` in
                    // `deref(s).data` or `deref(s).data.x`): the places
                    // under it.
                    let mut path = Vec::new();
                    let mut root = place;
                    while let ast::Expr::Field { base, field, .. } = strip_parens(root) {
                        path.push(field.clone());
                        root = base;
                    }
                    let name = match strip_parens(root) {
                        ast::Expr::Deref { operand: d, .. } => match strip_parens(d) {
                            ast::Expr::Ident { name, .. } => name.clone(),
                            _ => return Vec::new(),
                        },
                        ast::Expr::Ident { name, .. } => name.clone(),
                        _ => return Vec::new(),
                    };
                    let Some(first) = path.last().cloned() else {
                        return Vec::new();
                    };
                    let prefix = format!("{}.", first);
                    let mut v: Vec<(String, Var)> = self
                        .places
                        .iter()
                        .filter(|((q, f), _)| {
                            q == &name
                                && f.as_deref()
                                    .is_some_and(|f| f == first || f.starts_with(&prefix))
                        })
                        .map(|((_, f), v)| (f.clone().unwrap_or_default(), v.clone()))
                        .collect();
                    v.sort_by(|a, b| a.0.cmp(&b.0));
                    v.into_iter().map(|(_, v)| v).collect()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// The length of the container parameter `e` names (`v`,
    /// `deref(v)`), where it is known: in a `@requires`, or anywhere when
    /// the lengths are stable.
    fn container_len_of(&self, e: &ast::Expr) -> Option<Var> {
        let base = match strip_parens(e) {
            ast::Expr::Deref { operand, .. } => strip_parens(operand),
            b => b,
        };
        // A tracked local `Vec`: `v.len`, `addr(v)`, `addrm(v)`.
        let local = match base {
            ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. } => {
                strip_parens(operand)
            }
            b => b,
        };
        if let ast::Expr::Ident { name, .. } = local {
            if self.entry_clause
                && let Some(v) = self.mref_entry_lens.get(name.as_str())
            {
                return Some(v.clone());
            }
            if let Some(v) = self.local_lens.get(name.as_str()) {
                return Some(v.clone());
            }
        }
        // A container field behind a reference parameter (#271):
        // `addr(deref(s).data)`, `deref(s).data`.
        if let ast::Expr::Field { .. } = local
            && let Some(v) = self.place_of(&ast::Expr::Field {
                base: Box::new(local.clone()),
                field: "len".to_string(),
                span: 0..0,
            })
        {
            return Some(v);
        }
        let ast::Expr::Ident { name, .. } = base else {
            return None;
        };
        // A container parameter the body reassigns (`v = w;`) or shadows
        // names another vector afterwards: its entry length holds only in
        // the `@requires` (found by adversarial case 133).
        if !self.entry_clause
            && self.rebound_params.contains(name.as_str())
            && !crate::fault::active("lower-rebound-container-len-kept")
        {
            return None;
        }
        if self.lens_stable || self.entry_clause || !self.unstable_lens.contains_key(name.as_str())
        {
            self.container_lens.get(name.as_str()).cloned()
        } else if self.lifted.is_some() {
            // In the body: the length as it is now.
            self.container_cur.get(name.as_str()).cloned()
        } else {
            None
        }
    }

    /// Give every tracked container length a new unknown value: a call or
    /// a store may have changed it (#245).
    fn havoc_lens(&mut self, at: usize, out: &mut Vec<Stmt>) {
        if crate::fault::active("vir-container-len-no-havoc") {
            return;
        }
        let mut curs: Vec<Var> = self.container_cur.values().cloned().collect();
        curs.sort_by(|a, b| a.name.cmp(&b.name));
        for cur in curs {
            let v = self.havoc(Ty::Int(IntTy::USIZE), at, out);
            out.push(Stmt::Assign {
                var: cur,
                value: Expr::Var(v),
            });
        }
    }

    /// Could a call with these arguments change a container the function
    /// was given? Only through an argument that carries a mutable route:
    /// an `mref`, a pointer, a user type. `addrm(x)` of a variable whose
    /// own type carries none (a local `Vec`, a scalar) points at `x`, a
    /// different object from anything the caller passed in.
    fn call_may_mutate(&self, args: &[ast::Expr]) -> bool {
        let prelude = self.ctx.map(|c| &c.prelude);
        args.iter().any(|a| {
            if let ast::Expr::AddrM { operand, .. } | ast::Expr::Addr { operand, .. } =
                strip_parens(a)
                && let ast::Expr::Ident { .. } = strip_parens(operand)
                && self
                    .types
                    .get(strip_parens(operand))
                    .is_some_and(|t| !may_mutate(t, prelude))
            {
                return false;
            }
            self.types.get(a).is_none_or(|t| may_mutate(t, prelude))
        })
    }

    /// [`Ty::of_in`] with the program's enums.
    fn ty_of(&self, ty: &TypeExpr) -> Option<Ty> {
        let t = Ty::of_in(ty, self.ctx.map(|c| &c.enums));
        if t != Ty::of(ty) {
            self.tags.set(true);
        }
        t
    }

    /// Is `ty` an enum with payloads, modelled by its tag?
    fn is_enum(&self, ty: &TypeExpr) -> bool {
        Ty::of_in(ty, self.ctx.map(|c| &c.enums)) != Ty::of(ty)
    }

    /// The index and the enum's variant count of the variant `e` builds:
    /// a unit variant `E_W`, or a constructor call `E_V(..)`, of an enum
    /// with payloads (RFC 0011). `None` for anything else (a local of
    /// that name included).
    fn variant_of(&self, e: &ast::Expr) -> Option<(usize, usize)> {
        let name = match strip_parens(e) {
            ast::Expr::Ident { name, .. } => name,
            ast::Expr::Call { callee, .. } => match callee.as_ref() {
                ast::Expr::Ident { name, .. } => name,
                _ => return None,
            },
            _ => return None,
        };
        if self.lookup(name).is_some() {
            return None;
        }
        self.variant_named(name)
    }

    /// The index and variant count of the variant named `name`, of an
    /// enum with payloads.
    fn variant_named(&self, name: &str) -> Option<(usize, usize)> {
        self.tags.set(true);
        let enums = &self.ctx?.enums;
        let (owner, k, _) = crate::typecheck::find_variant(enums, name)?;
        let decl = enums.get(owner)?;
        crate::typecheck::has_payload(decl).then_some((k, decl.variants.len()))
    }

    /// The flow into a refined type at `value`'s span, if any.
    fn flow_at(&self, value: &ast::Expr) -> Option<String> {
        self.ctx?
            .flow(&self.fn_name, &value.span())
            .map(|f| f.refinement.clone())
    }

    /// `Assert` that `var` satisfies `alias` at the flow point `value`.
    /// A predicate VIR can't express leaves the point out (its obligation
    /// then can't be proven), which is never unsound.
    fn assert_flow(&self, alias: &str, var: &Var, value: &ast::Expr, out: &mut Vec<Stmt>) {
        let site = Site {
            kind: SiteKind::Flow,
            span: value.span(),
        };
        match self
            .ctx
            .map(|c| c.instantiate(alias, &Expr::Var(var.clone())))
        {
            Some(Ok(cond)) => out.push(Stmt::Assert { site, cond }),
            // Marked for the reference evaluator (#187), as for `@assert`.
            Some(Err(why)) => out.push(Stmt::Check {
                site,
                goal: CheckGoal::Unproven(format!("a refinement VIR can't state: {}", why)),
            }),
            None => {}
        }
    }

    fn fresh(&mut self, base: &str, ty: Ty) -> Var {
        let id = self.next_id;
        self.next_id += 1;
        Var {
            name: format!("l.{}.{}", id, super::sanitize(base)),
            ty,
        }
    }

    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn bind(&mut self, name: &str, b: Binding) {
        self.scopes
            .last_mut()
            .expect("a scope")
            .insert(name.to_string(), b);
    }

    /// A contract clause: no calls. `result` is in scope for `@ensures`
    /// (`Some(None)` when the return type is not modelled).
    fn clause(&mut self, e: &ast::Expr, result: Option<Option<&Var>>) -> Result<Expr, String> {
        let saved = self.lifted.take();
        self.scopes.push(HashMap::new());
        if let Some(r) = result {
            let b = match r {
                Some(v) if self.result_tagged => {
                    Binding::Tag(v.clone(), self.result_payload.clone())
                }
                Some(v) if self.result_slice => {
                    Binding::Slice(v.clone(), self.result_elems.clone())
                }
                Some(v) if self.result_container => Binding::View(v.clone(), None),
                Some(v) => Binding::Val(v.clone()),
                None => Binding::Opaque,
            };
            self.bind("result", b);
        }
        let out = self.expr(e);
        self.scopes.pop();
        self.lifted = saved;
        let out = out?;
        if out.ty() != Ty::Bool {
            return Err("the clause is not a bool".into());
        }
        Ok(out)
    }

    /// A `@decreases` component (#294): an integer expression, lowered
    /// like a clause.
    fn measure(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        let saved = self.lifted.take();
        self.scopes.push(HashMap::new());
        let out = self.expr(e);
        self.scopes.pop();
        self.lifted = saved;
        measure_component(out?)
    }

    /// `requires` are the `@requires` as lowered on entry, where every view
    /// (an `mref` one too, RFC 0017) is still in scope.
    fn body(
        &mut self,
        f: &FnDecl,
        param_facts: &[Expr],
        requires: &[Result<Expr, String>],
    ) -> Result<Vec<Stmt>, String> {
        if let Some(why) = body_hazard(f, self.types) {
            return Err(why);
        }
        let mut out: Vec<Stmt> = param_facts.iter().cloned().map(Stmt::Assume).collect();
        let mut entries: Vec<(String, Var)> = self.mref_entry_lens.clone().into_iter().collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, entry) in entries {
            let cur = self.fresh(&format!("{}.len", name), Ty::Int(IntTy::USIZE));
            out.push(Stmt::Assign {
                var: cur.clone(),
                value: Expr::Var(entry),
            });
            self.local_lens.insert(name, cur);
        }
        // A clause VIR can't express is simply not assumed.
        for e in requires.iter().filter_map(|r| r.as_ref().ok()) {
            if !crate::fault::active("lower-drop-requires") {
                out.push(Stmt::Assume(e.clone()));
            }
        }
        let mut curs: Vec<(String, Var)> = self
            .container_cur
            .iter()
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect();
        curs.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, cur) in curs {
            out.push(Stmt::Assign {
                var: cur,
                value: Expr::Var(self.container_lens[&name].clone()),
            });
        }
        self.block(&f.body, &mut out)?;
        Ok(out)
    }

    fn block(&mut self, b: &Block, out: &mut Vec<Stmt>) -> Result<(), String> {
        self.scopes.push(HashMap::new());
        let r = b.stmts.iter().try_for_each(|s| self.stmt(s, out));
        self.scopes.pop();
        r
    }

    /// Lower `e` as a value, lifting any calls into `out` first.
    fn value(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<Expr, String> {
        let saved = self.lifted.replace(Vec::new());
        let r = self.expr(e);
        let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        out.extend(lifted);
        r
    }

    /// Lower a statement-level expression whose value is unused or
    /// unmodelled: a direct call, something inert, or a modelled value
    /// evaluated for its traps.
    fn effect(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<(), String> {
        // A struct literal (`return Point { x: a + 1, y: 0 };`): its field
        // values, in order, each for its traps and calls.
        if let ast::Expr::StructLit { fields, .. } = strip_parens(e) {
            let ordered = self.ctx.is_some() && contains_call(e);
            for f in fields {
                if ordered && !contains_call(&f.value) {
                    self.field_flow(&f.value, out);
                }
                self.effect(&f.value, out)?;
            }
            return Ok(());
        }
        if let ast::Expr::Call { .. } = strip_parens(e) {
            let saved = self.lifted.replace(Vec::new());
            let r = self.call(strip_parens(e), None);
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            out.extend(lifted);
            return r.map(|_| ());
        }
        if self.inert(e) {
            // The C still evaluates it, and checks its indexes (#88): a
            // value VIR models is evaluated, else only its bounds checks.
            if self.types.get(e).is_some_and(|t| self.ty_of(t).is_some()) {
                let mut stmts = Vec::new();
                if let Ok(v) = self.value(e, &mut stmts) {
                    out.extend(stmts);
                    out.push(Stmt::Eval(v));
                    return Ok(());
                }
            }
            self.index_checks(e, out);
            // What it computes may still trap in the C (#187).
            if !matches!(
                strip_parens(e),
                ast::Expr::Ident { .. } | ast::Expr::IntLit { .. }
            ) {
                out.push(Stmt::Check {
                    site: Site {
                        kind: SiteKind::Opaque,
                        span: e.span(),
                    },
                    goal: CheckGoal::Unproven("evaluated for its effects only".into()),
                });
            }
            return Ok(());
        }
        let v = self.value(e, out)?;
        out.push(Stmt::Eval(v));
        Ok(())
    }

    /// The bounds checks of the index expressions in the inert `e` whose
    /// length VIR knows, placed before the statement (one inside the right
    /// side of `&&` / `||` as if it always ran, which only asks more).
    fn index_checks(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) {
        let mut ats = Vec::new();
        let mut subs = Vec::new();
        visit(e, &mut |x| {
            if let ast::Expr::At { .. } = x {
                ats.push(x.clone());
            }
            if let ast::Expr::SubSlice { .. } = x {
                subs.push(x.clone());
            }
        });
        // A sub-slice's check (RFC 0022), placed the same way.
        for sub in subs {
            let ast::Expr::SubSlice { base, lo, hi, span } = &sub else {
                continue;
            };
            let saved = self.lifted.replace(Vec::new());
            let _ = self.sub_slice_len(base, lo, hi, span);
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            out.extend(
                lifted
                    .into_iter()
                    .filter(|st| matches!(st, Stmt::Check { .. })),
            );
        }
        // An index read nested in another's index is checked when that
        // one's index is lowered: once only.
        let mut placed: HashSet<ast::Span> = HashSet::new();
        for at in ats {
            let ast::Expr::At { base, index, span } = &at else {
                continue;
            };
            if placed.contains(span) {
                continue;
            }
            let inner = match strip_parens(index) {
                ast::Expr::Cast {
                    ty: TypeExpr::Primitive(ast::PrimitiveType::Usize),
                    expr,
                    ..
                } => expr.as_ref(),
                other => other,
            };
            let saved = self.lifted.replace(Vec::new());
            let index = match self.expr(inner) {
                Ok(index) if matches!(index.ty(), Ty::Int(_)) => Some(index),
                _ => {
                    // Nothing the failed lowering placed is kept.
                    self.lifted = Some(Vec::new());
                    None
                }
            };
            self.place_bounds(base, index, span);
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            for st in &lifted {
                if let Stmt::Check { site, .. } = st {
                    placed.insert(site.span.clone());
                }
            }
            out.extend(lifted);
        }
    }

    /// Only hoist field checks across call-free expressions. An earlier
    /// operand can write through a mutable argument before C reads a field.
    /// `effect` handles direct effectful literals in field order; leave
    /// other unmodelled flows to their runtime checks.
    fn struct_flows(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) {
        // A top-level call runs after all its arguments. Only nested
        // calls can change the state used by an argument's fields.
        let root = strip_parens(e);
        let mut nested_call = false;
        let mut literal = false;
        visit(root, &mut |x| {
            nested_call |= matches!(x, ast::Expr::Call { .. }) && !std::ptr::eq(x, root);
            literal |= matches!(x, ast::Expr::StructLit { .. });
        });
        if !literal || nested_call {
            return;
        }
        visit(e, &mut |x| {
            if let ast::Expr::StructLit { fields, .. } = x {
                for field in fields {
                    self.field_flow(&field.value, out);
                }
            }
        });
    }

    fn field_flow(&mut self, v: &ast::Expr, out: &mut Vec<Stmt>) {
        let Some(alias) = self.flow_at(v) else {
            return;
        };
        let saved = self.lifted.take();
        let lowered = self.expr(v);
        self.lifted = saved;
        if let Ok(value) = lowered {
            let tmp = self.fresh("field", value.ty());
            out.push(Stmt::Assign {
                var: tmp.clone(),
                value,
            });
            self.assert_flow(&alias, &tmp, v, out);
        }
    }

    fn stmt(&mut self, s: &AStmt, out: &mut Vec<Stmt>) -> Result<(), String> {
        match s {
            // A target index is evaluated before the value. A call in
            // that index can change the value of a refined field.
            AStmt::Assign { lhs, .. } if contains_call(lhs) => {}
            AStmt::Let { init: e, .. }
            | AStmt::Assign { rhs: e, .. }
            | AStmt::Return { value: Some(e), .. }
            | AStmt::Expr { expr: e, .. }
            | AStmt::Discard { expr: e, .. }
                if self.ctx.is_some() =>
            {
                self.struct_flows(e, out);
            }
            _ => {}
        }
        match s {
            AStmt::Let { name, ty, init, .. } => {
                if is_tagged(ty) {
                    let var = self.fresh(name, Ty::Bool);
                    match self.tagged_value(init, out) {
                        Ok((value, payload)) => {
                            out.push(Stmt::Assign {
                                var: var.clone(),
                                value,
                            });
                            // Its payload (#285), when VIR models its type.
                            let pvar = self
                                .payload_ty_of(ty)
                                .map(|t| self.fresh(&format!("{}.payload", name), t));
                            if let Some(pv) = &pvar {
                                self.assign_payload(pv, payload, init.span().start, out);
                            }
                            self.bind(name, Binding::Tag(var, pvar));
                        }
                        Err(_) => {
                            self.effect(init, out)?;
                            self.bind(name, Binding::Opaque);
                        }
                    }
                    return Ok(());
                }
                match self.ty_of(ty) {
                    Some(t) => {
                        let var = self.fresh(name, t);
                        self.assign(&var, init, out)?;
                        if let Some(alias) = self.flow_at(init) {
                            self.assert_flow(&alias, &var, init, out);
                            self.refined_vars.insert(var.name.clone(), alias);
                        }
                        self.bind(name, Binding::Val(var));
                    }
                    // A slice is modelled by its length (#155). Names are
                    // unique in a modelled body, and `addrm` leaves it
                    // unmodelled, so only an assignment changes it.
                    None if is_slice(ty) => {
                        let var = self.fresh(name, Ty::Int(IntTy::USIZE));
                        let value = self.slice_value(init, out)?;
                        out.push(Stmt::Assign {
                            var: var.clone(),
                            value,
                        });
                        // Its elements (RFC 0012): those of `init`.
                        let elems = match slice_elem(ty).filter(|_| !self.is_unsafe) {
                            Some(t) => {
                                let e = self.fresh(&format!("{}/elems", name), Ty::Elems(t));
                                self.assign_elems(&e, init, t, out);
                                Some(e)
                            }
                            None => None,
                        };
                        self.bind(name, Binding::Slice(var, elems));
                    }
                    None => {
                        // A struct local whose fields are tracked (#285).
                        if self.struct_trackable.contains(name.as_str())
                            && let Some((stmts, vars)) = self.struct_fields_from(name, init)
                        {
                            out.extend(stmts);
                            for (field, var) in vars {
                                self.local_fields.insert((name.clone(), field), var);
                            }
                            self.bind(name, Binding::Opaque);
                            return Ok(());
                        }
                        // Evaluate the call once, capturing its length via
                        // the callee's postcondition. Its elements are
                        // unknown, unlike a vector built from empty.
                        // Prelude code can overwrite the length directly.
                        if init.span().start < crate::diag::files::PRELUDE_BASE
                            && self.trackable.contains(name.as_str())
                            && let ast::Expr::Call { callee, .. } = strip_parens(init)
                            && let Some(key) = self.direct_prelude_name(callee)
                            && !self.is_vec_constructor(init)
                            && self
                                .ctx
                                .and_then(|ctx| ctx.callee_ensures.get(&key))
                                .filter(|e| !e.clauses.is_empty())
                                .and_then(|e| e.result.as_ref())
                                .is_some_and(|v| v.name.ends_with(super::LEN_SUFFIX))
                        {
                            let len = self.fresh(&format!("{}.len", name), Ty::Int(IntTy::USIZE));
                            self.assign(&len, init, out)?;
                            self.local_lens.insert(name.clone(), len);
                            self.bind(name, Binding::Opaque);
                            return Ok(());
                        }
                        self.effect(init, out)?;
                        // `let v: Vec[T] = vec::new(seed);`: an empty
                        // vector whose length is tracked from here on.
                        if self.trackable.contains(name.as_str()) && self.is_vec_constructor(init) {
                            let len = self.fresh(&format!("{}.len", name), Ty::Int(IntTy::USIZE));
                            out.push(Stmt::Assign {
                                var: len.clone(),
                                value: Expr::Int(0, IntTy::USIZE),
                            });
                            self.local_lens.insert(name.clone(), len);
                            // Its elements, when they are integers (#285).
                            if let Some(Some(t)) =
                                container_view(&TypeExpr::Ref(Box::new(ty.clone())))
                                && self.elem_trackable.contains(name.as_str())
                                && !self.is_unsafe
                            {
                                // Any contents: none is read before it is
                                // written (reads are below the length,
                                // which starts at 0), so a model with any
                                // is a real run.
                                let at = init.span().start;
                                let e = self.fresh(&format!("{}/elems", name), Ty::Elems(t));
                                out.push(Stmt::Call {
                                    site: at..at,
                                    callee: super::FRESH_VEC_ELEMS.to_string(),
                                    args: Vec::new(),
                                    elems: Vec::new(),
                                    dest: Some(e.clone()),
                                });
                                self.local_elems.insert(name.clone(), e);
                            }
                        }
                        self.bind(name, Binding::Opaque);
                    }
                }
                Ok(())
            }
            AStmt::Assign { lhs, rhs, .. } => {
                // A write to a tracked place (#271): `deref(g).n = e`.
                if let Some(var) = self.place_of(lhs) {
                    return self.assign(&var, rhs, out);
                }
                let ast::Expr::Ident { name, .. } = lhs else {
                    return self.store(lhs, rhs, out);
                };
                match self.lookup(name).cloned() {
                    Some(Binding::Val(var)) => {
                        self.assign(&var, rhs, out)?;
                        if let Some(alias) = self.flow_at(rhs) {
                            self.assert_flow(&alias, &var, rhs, out);
                        }
                        Ok(())
                    }
                    Some(Binding::Tag(var, pvar)) => {
                        let at = rhs.span().start;
                        let (value, payload) = match self.tagged_value(rhs, out) {
                            Ok(v) => v,
                            Err(_) => {
                                // Evaluate it, and forget the variant (and
                                // the payload).
                                self.effect(rhs, out)?;
                                (Expr::Var(self.havoc(Ty::Bool, at, out)), None)
                            }
                        };
                        out.push(Stmt::Assign { var, value });
                        // `none` / `err(e)` leave the payload as it was:
                        // nothing reads it under that variant.
                        let absent = matches!(
                            strip_parens(rhs),
                            ast::Expr::None { .. } | ast::Expr::Err { .. }
                        );
                        if let Some(pv) = &pvar
                            && !absent
                        {
                            self.assign_payload(pv, payload, at, out);
                        }
                        Ok(())
                    }
                    Some(Binding::Slice(var, elems)) => {
                        let value = self.slice_value(rhs, out)?;
                        out.push(Stmt::Assign { var, value });
                        if let Some(e) = elems
                            && let Ty::Elems(t) = e.ty
                        {
                            self.assign_elems(&e, rhs, t, out);
                        }
                        Ok(())
                    }
                    Some(Binding::View(..)) => {
                        Err(format!("assignment to the vector reference `{}`", name))
                    }
                    Some(Binding::Opaque) => {
                        let mut tracked: Vec<(String, Var)> = self
                            .local_fields
                            .iter()
                            .filter(|((l, _), _)| l == name)
                            .map(|((_, f), v)| (f.clone(), v.clone()))
                            .collect();
                        if tracked.is_empty() {
                            return self.effect(rhs, out);
                        }
                        tracked.sort_by(|a, b| a.0.cmp(&b.0));
                        // A tracked struct local (#285): its fields from
                        // a struct literal, else new unknown values.
                        if let Some((stmts, vars)) = self.struct_fields_from(name, rhs) {
                            out.extend(stmts);
                            for (field, var) in vars {
                                if let Some((_, old)) = tracked.iter().find(|(f, _)| *f == field) {
                                    out.push(Stmt::Assign {
                                        var: old.clone(),
                                        value: Expr::Var(var),
                                    });
                                }
                            }
                            return Ok(());
                        }
                        self.effect(rhs, out)?;
                        for (_, v) in tracked {
                            let fresh = self.havoc(v.ty, rhs.span().start, out);
                            out.push(Stmt::Assign {
                                var: v,
                                value: Expr::Var(fresh),
                            });
                        }
                        Ok(())
                    }
                    None => Err(format!("assignment to `{}`, which is not a local", name)),
                }
            }
            AStmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let cond = match self.value(cond, out) {
                    Ok(c) => c,
                    Err(why) => self.abstract_cond(cond, why, out)?,
                };
                let mut then_ = Vec::new();
                self.block(then_block, &mut then_)?;
                let mut else_ = Vec::new();
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b, &mut else_)?,
                    Some(ElseBranch::ElseIf(s)) => {
                        self.scopes.push(HashMap::new());
                        let r = self.stmt(s, &mut else_);
                        self.scopes.pop();
                        r?
                    }
                    None => {}
                }
                out.push(Stmt::If { cond, then_, else_ });
                Ok(())
            }
            AStmt::Return { value: None, .. } => {
                out.push(Stmt::Return(None));
                Ok(())
            }
            AStmt::Return { value: Some(v), .. } => {
                if let Some(result) = self.result.clone() {
                    let e = match strip_parens(v) {
                        _ if self.result_container => {
                            // Capture the field when evaluated. A subsequent
                            // field initializer can have effects of its own.
                            let ast::Expr::StructLit { fields, .. } = strip_parens(v) else {
                                return Err("container result is not a literal".into());
                            };
                            // For Str, the view is the length of its backing
                            // vector. Only project a modelled call result.
                            let string = matches!(self.types.get(v), Some(TypeExpr::Named(n)) if n == ast::STR_TYPE);
                            let length_field = if string { "data" } else { "len" };
                            let mut length = None;
                            for field in fields {
                                if field.name == length_field {
                                    if string
                                        && !matches!(
                                            strip_parens(&field.value),
                                            ast::Expr::Call { .. }
                                        )
                                    {
                                        return Err("string data is not a returned vector".into());
                                    }
                                    let tmp = self.fresh("returned_len", Ty::Int(IntTy::USIZE));
                                    self.assign(&tmp, &field.value, out)?;
                                    length = Some(Expr::Var(tmp));
                                } else {
                                    self.effect(&field.value, out)?;
                                }
                            }
                            length.ok_or("container literal has no length")?
                        }
                        _ if self.result_tagged => {
                            let (t, payload) = self.tagged_value(v, out)?;
                            // The payload (#285), read by an `@ensures` at
                            // the `return`.
                            if let Some(rp) = self.result_payload.clone() {
                                self.assign_payload(&rp, payload, v.span().start, out);
                            }
                            t
                        }
                        _ if self.result_slice => {
                            let len = self.slice_value(v, out)?;
                            // The returned slice's elements (RFC 0012).
                            if let Some(e) = self.result_elems.clone()
                                && let Ty::Elems(t) = e.ty
                            {
                                self.assign_elems(&e, v, t, out);
                            }
                            len
                        }
                        call @ ast::Expr::Call { .. } => {
                            let saved = self.lifted.replace(Vec::new());
                            let r = self.call(call, None);
                            let lifted =
                                std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                            out.extend(lifted);
                            Expr::Var(r?.ok_or("call result has no modelled type")?)
                        }
                        _ => self.value(v, out)?,
                    };
                    // A refined return type: the value is checked at the
                    // `return`, before it leaves.
                    let e = match self.flow_at(v) {
                        Some(alias) => {
                            let tmp = self.fresh("ret", result.ty);
                            if e.ty() != tmp.ty {
                                return Err("returned value has a different type".into());
                            }
                            out.push(Stmt::Assign {
                                var: tmp.clone(),
                                value: e,
                            });
                            self.assert_flow(&alias, &tmp, v, out);
                            Expr::Var(tmp)
                        }
                        None => e,
                    };
                    out.push(Stmt::Return(Some(e)));
                } else {
                    self.effect(v, out)?;
                    out.push(Stmt::Return(None));
                }
                Ok(())
            }
            AStmt::Expr { expr, .. } | AStmt::Discard { expr, .. } => self.effect(expr, out),
            AStmt::Block(b) => self.block(b, out),
            AStmt::Assert { cond, span } => {
                // An assert VIR can't express is left out: not assumed
                // afterwards, and its own obligation unproven. (Its check
                // is never undefined: every operation in it is defined or
                // traps, #148.)
                let site = Site {
                    kind: SiteKind::Assert,
                    span: span.clone(),
                };
                match self.clause(cond, None) {
                    Ok(cond) => out.push(Stmt::Assert { site, cond }),
                    // Marked, so the reference evaluator (#187) knows the C
                    // checks something here; a goal for nothing.
                    Err(why) => out.push(Stmt::Check {
                        site,
                        goal: CheckGoal::Unproven(format!("an @assert VIR can't state: {}", why)),
                    }),
                }
                Ok(())
            }
            AStmt::GhostLet { name, ty, init, .. } => {
                let lowered = self.ty_of(ty).and_then(|t| {
                    let saved = self.lifted.take();
                    let v = self.expr(init).ok().filter(|v| v.ty() == t);
                    self.lifted = saved;
                    v.map(|v| (t, v))
                });
                match lowered {
                    Some((t, value)) => {
                        let var = self.fresh(name, t);
                        out.push(Stmt::Ghost {
                            var: var.clone(),
                            value,
                        });
                        self.bind(name, Binding::Val(var));
                    }
                    None => self.bind(name, Binding::Opaque),
                }
                Ok(())
            }
            AStmt::While {
                invariants,
                decreases,
                cond,
                body,
                span,
            } => {
                let l =
                    self.lower_loop(span, invariants, decreases.as_ref(), Some(cond), body, None)?;
                out.push(Stmt::Loop(Box::new(l)));
                Ok(())
            }
            AStmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                span,
            } => {
                self.scopes.push(HashMap::new());
                let r = (|| {
                    let no_span = span.start..span.start;
                    match init {
                        Some(ast::ForInit::Let { name, ty, init }) => self.stmt(
                            &AStmt::Let {
                                name: name.clone(),
                                ty: ty.clone(),
                                init: init.clone(),
                                span: no_span.clone(),
                            },
                            out,
                        )?,
                        Some(ast::ForInit::Assign { lhs, rhs }) => self.stmt(
                            &AStmt::Assign {
                                lhs: lhs.clone(),
                                rhs: rhs.clone(),
                                span: no_span.clone(),
                            },
                            out,
                        )?,
                        Some(ast::ForInit::Call(e)) => self.effect(e, out)?,
                        None => {}
                    }
                    let l = self.lower_loop(
                        span,
                        invariants,
                        decreases.as_ref(),
                        cond.as_ref(),
                        body,
                        step.as_ref(),
                    )?;
                    out.push(Stmt::Loop(Box::new(l)));
                    Ok(())
                })();
                self.scopes.pop();
                r
            }
            AStmt::Switch { .. } => Err("`switch` is not modelled".into()),
            AStmt::Match {
                scrutinee,
                arms,
                if_let,
                ..
            } => {
                // An `if let` without else may run no arm at all.
                let exhaustive = !*if_let
                    || arms
                        .last()
                        .is_some_and(|a| matches!(a.pattern.kind, ast::PatternKind::Wildcard));
                self.lower_match(scrutinee, arms, exhaustive, out)
            }
            AStmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                // The scrutinee's variant picks the branch (#137); the
                // payload of `some` / `ok` is the scrutinee's (#285) when
                // VIR models it, any other binder an unknown value.
                let scrutinee = self
                    .types
                    .get(expr)
                    .cloned()
                    .ok_or("the `if let` scrutinee has no recorded type")?;
                let is_opt = matches!(scrutinee, TypeExpr::Opt(_));
                let tag = pattern.tag(is_opt);
                let (then_ty, else_ty) = match &scrutinee {
                    TypeExpr::Opt(inner) => ((**inner).clone(), None),
                    TypeExpr::Res(ok, err) if tag == ast::Tag::Err => {
                        ((**err).clone(), Some((**ok).clone()))
                    }
                    TypeExpr::Res(ok, err) => ((**ok).clone(), Some((**err).clone())),
                    _ => return Err("the `if let` scrutinee is not an opt or res".into()),
                };
                let (t, payload) = self.tagged_value(expr, out)?;
                let cond = if tag.is_positive() {
                    t
                } else {
                    Expr::Not(Box::new(t))
                };
                let at = expr.span().start;
                let mut then_ = Vec::new();
                self.scopes.push(HashMap::new());
                let payload = payload.filter(|_| tag.is_positive());
                self.bind_payload(name, &then_ty, payload, at, &mut then_);
                let r = self.block(then_block, &mut then_);
                self.scopes.pop();
                r?;
                let mut else_ = Vec::new();
                if let Some(b) = else_block {
                    self.scopes.push(HashMap::new());
                    if let (Some(n), Some(ty)) = (else_name, &else_ty) {
                        self.bind_unknown(n, ty, at, &mut else_);
                    }
                    let r = self.block(b, &mut else_);
                    self.scopes.pop();
                    r?;
                }
                out.push(Stmt::If { cond, then_, else_ });
                Ok(())
            }
            AStmt::Defer { .. } => Err("`defer` is not modelled".into()),
            AStmt::Unsafe { .. } => Err("`unsafe` blocks are not modelled".into()),
            AStmt::Break { .. } if self.loop_depth > 0 => {
                out.push(Stmt::Break);
                Ok(())
            }
            AStmt::Continue { .. } if self.loop_depth > 0 => {
                out.push(Stmt::Continue);
                Ok(())
            }
            AStmt::Break { .. } | AStmt::Continue { .. } => {
                Err("`break` / `continue` outside a modelled loop".into())
            }
        }
    }

    /// A `match` on an enum (RFC 0011). The scrutinee is evaluated for its
    /// effects; which arm runs is an unknown choice (every arm stays
    /// possible, an over-approximation: a proof holds, a counterexample
    /// through it is inconclusive). Each binder is an unknown value of its
    /// payload type.
    fn lower_match(
        &mut self,
        scrutinee: &ast::Expr,
        arms: &[ast::MatchArm],
        exhaustive: bool,
        out: &mut Vec<Stmt>,
    ) -> Result<(), String> {
        let scr_ty = self
            .types
            .get(scrutinee)
            .cloned()
            .ok_or("the `match` scrutinee has no recorded type")?;
        self.tags.set(true);
        let at = scrutinee.span().start;
        // An `opt` / `res` (#137, #285): the arm runs by its variant, and
        // `some(x)` / `ok(x)` binds its payload, as `if let` does.
        if is_tagged(&scr_ty) {
            let mut stmts = Vec::new();
            if let Ok((t, payload)) = self.tagged_value(scrutinee, &mut stmts) {
                out.extend(stmts);
                let conds: Vec<Expr> = arms
                    .iter()
                    .map(|arm| match &arm.pattern.kind {
                        ast::PatternKind::Tag { tag, .. } if tag.is_positive() => t.clone(),
                        ast::PatternKind::Tag { .. } => Expr::Not(Box::new(t.clone())),
                        ast::PatternKind::Wildcard => Expr::Bool(true),
                        ast::PatternKind::Variant { .. } => Expr::Bool(false),
                    })
                    .collect();
                return self.lower_arms(arms, &scr_ty, conds, exhaustive, at, payload, out);
            }
        }
        // The arm runs by the scrutinee's tag when VIR models it (an enum
        // with payloads, read by value); otherwise by an unknown choice.
        let decl = self.ctx.and_then(|c| {
            c.enums
                .get(crate::typecheck::type_name_of(&scr_ty)?.as_str())
        });
        let modelled = self.ty_of(&scr_ty).is_some();
        let tag = if modelled {
            let mut stmts = Vec::new();
            match self.value(scrutinee, &mut stmts) {
                Ok(t) => {
                    out.extend(stmts);
                    Some(t)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        let tag = match tag {
            Some(t) => t,
            None => {
                self.effect(scrutinee, out)?;
                let choice = self.havoc(Ty::Int(IntTy::TAG), at, out);
                self.abstracted.get_or_insert_with(|| {
                    "which arm of a `match` runs is not modelled, so a model may take an arm \
                     the value rules out"
                        .to_string()
                });
                // Arm `i` runs when the choice is `i` (and, without an
                // else, no arm when it is `n`).
                let n = arms.len() + usize::from(!exhaustive);
                let conds: Vec<Expr> = (0..arms.len())
                    .map(|i| super::tag_is(Expr::Var(choice.clone()), i, n))
                    .collect();
                return self.lower_arms(arms, &scr_ty, conds, exhaustive, at, None, out);
            }
        };
        // Arm conditions over the tag; `_` (and the last arm of an
        // exhaustive match) takes the rest.
        let n = decl.map_or(0, |d| d.variants.len());
        let conds: Vec<Expr> = arms
            .iter()
            .map(|arm| match &arm.pattern.kind {
                ast::PatternKind::Variant { name, .. } => self
                    .variant_named(name)
                    .map_or(Expr::Bool(false), |(k, n)| super::tag_is(tag.clone(), k, n)),
                _ => Expr::Bool(true),
            })
            .collect();
        let _ = n;
        self.lower_arms(arms, &scr_ty, conds, exhaustive, at, None, out)
    }

    /// The arms of a `match`, arm `i` taken when `conds[i]` holds and no
    /// earlier one did; when `exhaustive`, the last arm also when none
    /// does. `payload`: what a `some(x)` / `ok(x)` arm binds (#285).
    #[allow(clippy::too_many_arguments)]
    fn lower_arms(
        &mut self,
        arms: &[ast::MatchArm],
        scr_ty: &TypeExpr,
        conds: Vec<Expr>,
        exhaustive: bool,
        at: usize,
        payload: Option<Expr>,
        out: &mut Vec<Stmt>,
    ) -> Result<(), String> {
        let mut lowered: Vec<Vec<Stmt>> = Vec::with_capacity(arms.len());
        for arm in arms {
            let mut body = Vec::new();
            self.scopes.push(HashMap::new());
            let binders = self
                .ctx
                .and_then(|c| crate::typecheck::binder_types(&c.enums, scr_ty, &arm.pattern.kind));
            let positive = matches!(
                &arm.pattern.kind,
                ast::PatternKind::Tag { tag, .. } if tag.is_positive()
            );
            match binders {
                Some(bs) => {
                    for (n, t) in bs {
                        let p = payload.clone().filter(|_| positive);
                        self.bind_payload(&n, &t, p, at, &mut body);
                    }
                }
                None => {
                    for n in arm.pattern.kind.bound_names() {
                        self.bind(n, Binding::Opaque);
                    }
                }
            }
            let r = self.block(&arm.body, &mut body);
            self.scopes.pop();
            r?;
            lowered.push(body);
        }
        // `if (choice == 0) { arm 0 } else if (choice == 1) ... else { last }`
        let mut tail: Vec<Stmt> = if exhaustive {
            lowered.pop().unwrap_or_default()
        } else {
            Vec::new()
        };
        for (body, cond) in lowered.into_iter().zip(conds).rev() {
            tail = vec![Stmt::If {
                cond,
                then_: body,
                else_: tail,
            }];
        }
        out.extend(tail);
        Ok(())
    }

    /// A loop, with or without invariants (#23, #94). The condition must
    /// not call anything (it runs on every iteration, before the body).
    /// Without invariants, the VC knows nothing about the variables the
    /// loop changes at its head; the interval tier infers ranges for them.
    ///
    /// Its measure (#294) is its `@decreases`, lowered at the head like an
    /// invariant, or else the one its condition gives
    /// ([`super::inferred_measure`]).
    fn lower_loop(
        &mut self,
        span: &crate::ast::Span,
        invariants: &[ast::Expr],
        decreases: Option<&ast::Decreases>,
        cond: Option<&ast::Expr>,
        body: &Block,
        step: Option<&ast::ForStep>,
    ) -> Result<super::Loop, String> {
        let invariants: Vec<_> = invariants
            .iter()
            .map(|inv| (inv.span(), self.clause(inv, None)))
            .collect();
        let explicit = decreases.map(|d| super::Measure {
            span: d.span.clone(),
            kind: super::MeasureKind::Explicit(d.exprs.iter().map(|c| self.measure(c)).collect()),
        });
        // A condition whose only lifted statements are safety checks keeps
        // its place, and its checks are goals at the loop's head (#403).
        let head_checks = match cond {
            Some(c) => {
                let saved = self.lifted.replace(Vec::new());
                let r = self.expr(c);
                let pre = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                match r {
                    Ok(_) if pre.iter().all(|s| matches!(s, Stmt::Check { .. })) => Some(pre),
                    _ => None,
                }
            }
            None => None,
        };
        let (cond, cond_pre) = match cond {
            Some(c) => {
                let saved = self.lifted.take();
                let r = self.expr(c);
                self.lifted = saved;
                match r {
                    Ok(c) => (c, Vec::new()),
                    // A condition that calls a function (`while (i < n) &&
                    // (vec::get(v, i) != 0)`): evaluate it at the top of
                    // each iteration and leave when it is false, which is
                    // what the C does after the invariants hold.
                    Err(why) => {
                        let saved = self.lifted.replace(Vec::new());
                        let r = self.expr(c);
                        let pre = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                        let c =
                            r.map_err(|_| format!("the loop condition is not modelled: {}", why))?;
                        (c, pre)
                    }
                }
            }
            None => (Expr::Bool(true), Vec::new()),
        };
        if cond.ty() != Ty::Bool {
            return Err("the loop condition is not a bool".into());
        }
        let cond_pre_used = !cond_pre.is_empty();
        let (cond, mut body_stmts) = if cond_pre.is_empty() {
            (cond, Vec::new())
        } else {
            let mut pre = cond_pre;
            pre.push(Stmt::If {
                cond: Expr::Not(Box::new(cond)),
                then_: vec![Stmt::Break],
                else_: Vec::new(),
            });
            (Expr::Bool(true), pre)
        };
        self.loop_depth += 1;
        let r = self.block(body, &mut body_stmts);
        self.loop_depth -= 1;
        r?;
        let mut step_stmts = Vec::new();
        if let Some(step) = step {
            let s = match step {
                ast::ForStep::Assign { lhs, rhs } => AStmt::Assign {
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                    span: span.start..span.start,
                },
                ast::ForStep::Call(e) => AStmt::Expr {
                    expr: e.clone(),
                    span: span.start..span.start,
                },
            };
            self.stmt(&s, &mut step_stmts)?;
        }
        let mut changed = Vec::new();
        assigned_vars(&body_stmts, &mut changed);
        if !crate::fault::active("lower-step-not-havocked") {
            assigned_vars(&step_stmts, &mut changed);
        }
        let havoc = changed
            .into_iter()
            .map(|v| {
                let fact = self
                    .refined_vars
                    .get(&v.name)
                    .and_then(|alias| {
                        self.ctx
                            .and_then(|c| c.instantiate(alias, &Expr::Var(v.clone())).ok())
                    })
                    .or_else(|| {
                        // A tracked `Vec` length stays a length.
                        self.local_lens
                            .values()
                            .any(|l| l.name == v.name)
                            .then(|| len_fits_isize(&v))
                    });
                (v, fact)
            })
            .collect();
        let decreases = explicit.or_else(|| super::inferred_measure(&cond, span));
        Ok(super::Loop {
            span: span.clone(),
            invariants,
            havoc,
            cond_checks: if cond_pre_used {
                Vec::new()
            } else {
                head_checks.unwrap_or_default()
            },
            cond,
            body: body_stmts,
            step: step_stmts,
            decreases,
        })
    }

    /// A branch condition VIR can't encode exactly (#127): keep the parts
    /// it can, and replace each atom it can't with an unknown boolean, so
    /// the encodable guards still constrain the paths. Sound because both
    /// outcomes of an unknown atom are explored. Only for conditions that
    /// are inert (no calls, nothing undefined) outside `unsafe`; anything
    /// else leaves the body unmodelled, with `why`.
    fn abstract_cond(
        &mut self,
        cond: &ast::Expr,
        why: String,
        out: &mut Vec<Stmt>,
    ) -> Result<Expr, String> {
        if self.is_unsafe || !self.inert(cond) {
            return Err(why);
        }
        let e = self.weaken(cond, out);
        self.abstracted.get_or_insert_with(|| {
            format!(
                "a branch condition is only partly modelled ({}), so a model may take a \
                 path the real condition rules out",
                why
            )
        });
        Ok(e)
    }

    /// `e` as a bool, with every sub-condition VIR can't lower replaced by
    /// a fresh unconstrained boolean (introduced by a call-like havoc
    /// statement in `out`). `&&`, `||` and `!` are kept.
    fn weaken(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Expr {
        match e {
            ast::Expr::Paren { inner, .. } => return self.weaken(inner, out),
            ast::Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => return Expr::Not(Box::new(self.weaken(operand, out))),
            ast::Expr::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                lhs,
                rhs,
                ..
            } => {
                let l = Box::new(self.weaken(lhs, out));
                let r = Box::new(self.weaken(rhs, out));
                return if *op == BinOp::And {
                    Expr::And(l, r)
                } else {
                    Expr::Or(l, r)
                };
            }
            _ => {}
        }
        if let Ok(v) = self.expr(e)
            && v.ty() == Ty::Bool
        {
            return v;
        }
        let var = self.fresh("guard", Ty::Bool);
        let at = e.span().start;
        out.push(Stmt::Call {
            // An empty span: never the span of a real call site.
            site: at..at,
            callee: "<unencoded guard>".to_string(),
            args: Vec::new(),
            elems: Vec::new(),
            dest: Some(var.clone()),
        });
        Expr::Var(var)
    }

    /// A fresh variable of type `ty` holding an unknown value, introduced
    /// by a call-like havoc statement in `out` (at an empty span, never a
    /// real call site).
    fn havoc(&mut self, ty: Ty, at: usize, out: &mut Vec<Stmt>) -> Var {
        let var = self.fresh("unknown", ty);
        out.push(Stmt::Call {
            site: at..at,
            callee: "<unknown value>".to_string(),
            args: Vec::new(),
            elems: Vec::new(),
            dest: Some(var.clone()),
        });
        var
    }

    /// `cast(to, a)` from `from` where `a` may not fit `to`, a signed type
    /// (#247): a fresh value of `to` that equals `a` whenever `a` fits.
    /// Out of range, C's conversion is implementation-defined, and the
    /// value is left unknown. `usize` is compared through a 64-bit type,
    /// since a `usize` literal above 2^32 - 1 is not modelled.
    fn signed_narrowing(
        &mut self,
        a: Expr,
        from: IntTy,
        to: IntTy,
        at: usize,
    ) -> Result<Expr, String> {
        let (wide, wide_ty) = if from.size {
            let u64_ty = IntTy {
                bits: 64,
                signed: false,
                size: false,
            };
            (Expr::Cast(Box::new(a.clone()), from, u64_ty), u64_ty)
        } else {
            (a.clone(), from)
        };
        let le_max = Expr::Cmp(
            CmpOp::Le,
            Box::new(wide.clone()),
            Box::new(int_lit(to.max(), wide_ty)?),
        );
        let fits = if from.signed {
            Expr::And(
                Box::new(Expr::Cmp(
                    CmpOp::Ge,
                    Box::new(wide),
                    Box::new(int_lit(to.min(), wide_ty)?),
                )),
                Box::new(le_max),
            )
        } else {
            le_max
        };
        let mut stmts = Vec::new();
        let v = self.havoc(Ty::Int(to), at, &mut stmts);
        stmts.push(Stmt::Assume(Expr::Or(
            Box::new(Expr::Not(Box::new(fits))),
            Box::new(Expr::Cmp(
                CmpOp::Eq,
                Box::new(Expr::Var(v.clone())),
                Box::new(Expr::Cast(Box::new(a), from, to)),
            )),
        )));
        self.lifted.as_mut().expect("lifting").extend(stmts);
        Ok(Expr::Var(v))
    }

    /// Bind `name`, of type `ty`, to an unknown value: the payload an
    /// `if let` binds (#137).
    fn bind_unknown(&mut self, name: &str, ty: &TypeExpr, at: usize, out: &mut Vec<Stmt>) {
        let b = match self.ty_of(ty) {
            Some(t) => Binding::Val(self.havoc(t, at, out)),
            None if is_tagged(ty) => {
                let t = self.havoc(Ty::Bool, at, out);
                let p = self.payload_ty_of(ty).map(|pt| self.havoc(pt, at, out));
                Binding::Tag(t, p)
            }
            None if is_slice(ty) => {
                Binding::Slice(self.havoc(Ty::Int(IntTy::USIZE), at, out), None)
            }
            None => Binding::Opaque,
        };
        self.bind(name, b);
    }

    /// Bind `name`, of type `ty`, to `payload` (#285): a copy of it, so
    /// an assignment to `name` leaves the `opt` / `res` it came from alone;
    /// an unknown value when it is not known.
    fn bind_payload(
        &mut self,
        name: &str,
        ty: &TypeExpr,
        payload: Option<Expr>,
        at: usize,
        out: &mut Vec<Stmt>,
    ) {
        match (payload, self.ty_of(ty)) {
            (Some(p), Some(t)) if p.ty() == t => {
                let v = self.fresh(name, t);
                out.push(Stmt::Assign {
                    var: v.clone(),
                    value: p,
                });
                self.bind(name, Binding::Val(v));
            }
            _ => self.bind_unknown(name, ty, at, out),
        }
    }

    /// The variant of an `opt` / `res` value as a `bool` (true for `some`
    /// / `ok`), lifting any calls into `out` first (#137), and (#285) the
    /// payload of `some(v)` / `ok(v)` when VIR models its type (see
    /// [`Self::tagged`]).
    fn tagged_value(
        &mut self,
        e: &ast::Expr,
        out: &mut Vec<Stmt>,
    ) -> Result<(Expr, Option<Expr>), String> {
        let saved = self.lifted.replace(Vec::new());
        let r = self.tagged(e);
        let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        if r.is_ok() {
            out.extend(lifted);
        }
        r
    }

    /// The variant of an `opt` / `res` value inside an expression: calls
    /// go to `self.lifted`.
    fn tag(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        self.tagged(e).map(|(t, _)| t)
    }

    /// The VIR type of the payload of `some(v)` / `ok(v)` in a value of
    /// type `ty` (#285), when VIR models it.
    fn payload_ty_of(&self, ty: &TypeExpr) -> Option<Ty> {
        super::payload_ty(ty, self.ctx.map(|c| &c.enums))
    }

    /// `var := payload`, the payload of an `opt` / `res` (#285); an
    /// unknown value when it is not known.
    fn assign_payload(&mut self, var: &Var, payload: Option<Expr>, at: usize, out: &mut Vec<Stmt>) {
        match payload {
            Some(value) if value.ty() == var.ty => out.push(Stmt::Assign {
                var: var.clone(),
                value,
            }),
            _ => out.push(Stmt::Call {
                site: at..at,
                callee: "<unknown value>".to_string(),
                args: Vec::new(),
                elems: Vec::new(),
                dest: Some(var.clone()),
            }),
        }
    }

    /// The variant of an `opt` / `res` value as a `bool` (true for `some` /
    /// `ok`), and its payload (#285): for `some(v)` / `ok(v)` the value of
    /// `v` when VIR models it (else an unknown value), for `none` /
    /// `err(e)` a constant (never read: `unwrap_or` and `if let` read a
    /// payload only under the variant that has one), for a variable its
    /// payload, for a call what its callee says of it. `None` when VIR
    /// doesn't model the payload's type. Calls go to `self.lifted`.
    fn tagged(&mut self, e: &ast::Expr) -> Result<(Expr, Option<Expr>), String> {
        use ast::Expr as E;
        let pty = self.types.get(e).and_then(|t| self.payload_ty_of(t));
        let constant = |t: Ty| match t {
            Ty::Bool => Expr::Bool(false),
            Ty::Int(i) => Expr::Int(0, i),
            // `payload_ty` models only integers and `bool`s.
            _ => Expr::Bool(false),
        };
        match e {
            E::Paren { inner, .. } => self.tagged(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Tag(v, p)) => Ok((Expr::Var(v.clone()), p.clone().map(Expr::Var))),
                _ => Err(format!("`{}` is not a modelled opt / res variable", name)),
            },
            E::Some { value, .. } | E::Ok { value, .. } => {
                let payload = match pty {
                    Some(t) => Some(self.payload_value(value, t)?),
                    None => {
                        self.payload(value)?;
                        None
                    }
                };
                Ok((Expr::Bool(true), payload))
            }
            E::Err { value, .. } => {
                self.payload(value)?;
                Ok((Expr::Bool(false), pty.map(constant)))
            }
            E::None { .. } => Ok((Expr::Bool(false), pty.map(constant))),
            call @ E::Call { .. } => {
                self.call_payload = None;
                let v = self.call(call, None)?;
                let payload = self.call_payload.take();
                let v = v.ok_or("call result has no modelled type")?;
                if v.ty != Ty::Bool {
                    return Err("call result is not an opt / res".into());
                }
                Ok((Expr::Var(v), payload.map(Expr::Var)))
            }
            _ => Err("this opt / res expression is not modelled".into()),
        }
    }

    /// `e` lowered as by [`Self::expr`], or `None` with nothing lifted when
    /// it can't be.
    fn try_expr(&mut self, e: &ast::Expr) -> Option<Expr> {
        if self.lifted.is_none() {
            return self.expr(e).ok();
        }
        let saved = self.lifted.replace(Vec::new());
        let r = self.expr(e);
        let mine = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        let v = r.ok()?;
        self.lifted.as_mut().expect("lifting").extend(mine);
        Some(v)
    }

    /// The payload `v` of `some(v)` / `ok(v)`, of VIR type `t` (#285): its
    /// value, with its checks and calls lifted; when VIR can't state it, it
    /// is evaluated for its effects and the payload is an unknown value.
    fn payload_value(&mut self, value: &ast::Expr, t: Ty) -> Result<Expr, String> {
        if self.lifted.is_none() {
            // A clause: no calls, nothing to evaluate for its effects.
            return match self.expr(value) {
                Ok(v) if v.ty() == t => Ok(v),
                _ => Err("a payload in a contract clause VIR does not model".into()),
            };
        }
        let saved = self.lifted.replace(Vec::new());
        let r = self.expr(value);
        let mine = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        match r {
            Ok(v) if v.ty() == t => {
                self.lifted.as_mut().expect("lifting").extend(mine);
                Ok(v)
            }
            _ => {
                self.payload(value)?;
                let mut stmts = Vec::new();
                let v = self.havoc(t, value.span().start, &mut stmts);
                self.lifted.as_mut().expect("lifting").extend(stmts);
                Ok(Expr::Var(v))
            }
        }
    }

    /// Evaluate a constructor's payload for its effects, then drop it.
    fn payload(&mut self, value: &ast::Expr) -> Result<(), String> {
        // In a clause, an inert payload changes nothing. In a body it is
        // still evaluated, with its index checks (#168, #187).
        if self.lifted.is_none() && self.inert(value) {
            return Ok(());
        }
        if self.lifted.is_none() {
            return Err("a call in a contract clause is not modelled".into());
        }
        let mut stmts = Vec::new();
        self.effect(value, &mut stmts)?;
        self.lifted.as_mut().expect("lifting").extend(stmts);
        Ok(())
    }

    /// `var := rhs`, where `rhs` may be a direct call.
    fn assign(&mut self, var: &Var, rhs: &ast::Expr, out: &mut Vec<Stmt>) -> Result<(), String> {
        if let call @ ast::Expr::Call { .. } = strip_parens(rhs) {
            let saved = self.lifted.replace(Vec::new());
            let r = self.call(call, Some(var.clone()));
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            out.extend(lifted);
            return r.map(|_| ());
        }
        let value = self.value(rhs, out)?;
        if value.ty() != var.ty {
            return Err("assigned value has a different type".into());
        }
        out.push(Stmt::Assign {
            var: var.clone(),
            value,
        });
        Ok(())
    }

    /// Lift a call into `self.lifted`. Its result goes to `dest`, or to a
    /// fresh temporary when the result type is modelled; returns that.
    fn call(&mut self, e: &ast::Expr, dest: Option<Var>) -> Result<Option<Var>, String> {
        let ast::Expr::Call { callee, args, span } = e else {
            return Err("not a call".into());
        };
        if self.lifted.is_none() {
            return Err("calls are not modelled in contract clauses".into());
        }
        // In a body being inlined into a specification (RFC 0023), a call
        // to another specification function (`return f(x);`, `let y =
        // f(x);`) is inlined, as it is inside an expression: a havocked
        // result would make the body no function of its arguments.
        if self.inline_mode
            && let Some(name) = callee_name(callee)
            && self.lookup(&name).is_none()
        {
            let key = name.replace("::", "__");
            if let Some(def) = self
                .ctx
                .and_then(|c| c.inline.get(&key))
                .or_else(|| self.transparent_def(&key))
            {
                if !def.writes.is_empty() {
                    return Err(format!(
                        "it calls `{}`, which writes through a reference",
                        name
                    ));
                }
                let (value, payload) = self.inline_call_parts(&name, &key, def, args)?;
                let var = match dest {
                    Some(d) if d.ty == value.ty() => d,
                    Some(_) => return Err("call result type does not match its destination".into()),
                    None => self.fresh("inl", value.ty()),
                };
                self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                    var: var.clone(),
                    value,
                });
                // The payload of an `opt` / `res` it returns (#285).
                if let Some(p) = payload {
                    let pv = self.fresh("inl.payload", p.ty());
                    self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                        var: pv.clone(),
                        value: p,
                    });
                    self.call_payload = Some(pv);
                }
                return Ok(Some(var));
            }
        }
        if self.short_circuit > 0 {
            return Err("a call on the right of `&&` / `||` is not modelled".into());
        }
        // A constructor `E_V(..)` (RFC 0011): its payload is evaluated for
        // its calls and traps, and the value is the variant's tag.
        if let Some((k, _)) = self.variant_of(e) {
            for a in args {
                self.payload(a)?;
            }
            let var = match dest {
                Some(d) if d.ty == Ty::Int(IntTy::TAG) => d,
                Some(_) => return Err("call result type does not match its destination".into()),
                None => self.fresh("variant", Ty::Int(IntTy::TAG)),
            };
            self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                var: var.clone(),
                value: Expr::Int(k as i128, IntTy::TAG),
            });
            return Ok(Some(var));
        }
        let callee = callee_name(callee).ok_or("indirect call")?;
        // A direct call to a fastC function (not through a local that
        // holds a function pointer): its signature's refinements apply,
        // and its `@ensures` may be assumed once it returns (#87).
        let direct = self.lookup(&callee).is_none();
        let key = callee.replace("::", "__");
        let refined_sig = direct
            .then(|| self.ctx.and_then(|c| c.refinements?.signature(&key)))
            .flatten();
        let ensures = direct
            .then(|| self.ctx.and_then(|c| c.callee_ensures.get(&key)))
            .flatten()
            .filter(|e| !e.clauses.is_empty());
        // `vec::len(v)` on a container parameter: its length (#245).
        if direct
            && self.ctx.is_some_and(|c| c.len_accessors.contains(&key))
            && let [arg] = args.as_slice()
            && let Some(len) = self.container_len_of(arg)
        {
            let d = match dest {
                Some(d) if d.ty == len.ty => d,
                Some(_) => return Err("call result type does not match its destination".into()),
                None => self.fresh("call", len.ty),
            };
            self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                var: d.clone(),
                value: Expr::Var(len),
            });
            return Ok(Some(d));
        }
        let mut vargs = Vec::with_capacity(args.len());
        // The payload of each `opt` / `res` argument VIR models (#285), by
        // position: bound to the callee's payload parameters.
        let mut arg_payloads: Vec<Option<Expr>> = vec![None; args.len()];
        // Locals passed by `addrm(x)` (#271): the callee may write them.
        let mut written: Vec<Binding> = Vec::new();
        let mut arg_ends = Vec::with_capacity(args.len());
        for (ai, a) in args.iter().enumerate() {
            if ai > 0 {
                arg_ends.push(self.lifted.as_ref().expect("lifting").len());
            }
            // `addr(x)` / `addrm(x)` of a local VIR models, which the scan
            // allowed only directly as an argument of a call that can't
            // return the address: the callee reads (and, through `addrm`,
            // may write) `x`; nothing else can.
            if let Some((name, mutable)) = address_of_local(a)
                && let Some(b @ (Binding::Val(_) | Binding::Tag(..) | Binding::Slice(..))) =
                    self.lookup(name).cloned()
                && !self.types.get(e).is_some_and(holds_reference)
            {
                if mutable {
                    written.push(b);
                }
                vargs.push(None);
                continue;
            }
            let lowered = match self.types.get(a) {
                Some(t) if self.ty_of(t).is_some() => self.expr(a).ok(),
                // An `opt` / `res` argument: its variant (#137), and its
                // payload (#285).
                Some(t) if is_tagged(t) => match self.tagged(a) {
                    Ok((v, p)) => {
                        arg_payloads[ai] = p;
                        Some(v)
                    }
                    Err(_) => None,
                },
                // A slice argument: its length (#155).
                Some(t) if is_slice(t) => self.slice_len(a).ok(),
                // A container parameter passed on: its length (#245).
                Some(t) if is_ref_container(t, self.ctx.map(|c| &c.prelude)) => self
                    .container_len_of(a)
                    .or_else(|| self.view_of(a).map(|(len, _)| len))
                    .map(Expr::Var),
                // A vector or string argument VIR models: its length (RFC
                // 0017); the elements go with `elems` below.
                // Past the `@requires` an `mref` view is gone, and a
                // tracked `mref(Vec[T])` (#288) passes its current length.
                Some(t) if container_view(t).is_some() => self
                    .view_of(a)
                    .map(|(len, _)| len)
                    .or_else(|| self.container_len_of(a))
                    .map(Expr::Var),
                // A tracked vector lent mutably: its length before the call.
                Some(TypeExpr::Mref(inner))
                    if has_len_field(inner, self.ctx.map(|c| &c.prelude)) =>
                {
                    self.container_len_of(a).map(Expr::Var)
                }
                _ => None,
            };
            match lowered {
                Some(v) => vargs.push(Some(v)),
                None if self.inert(a) => vargs.push(None),
                // A call (or a struct literal with calls) whose value VIR
                // does not model, `f(str::make())` (#271): evaluated here,
                // in argument order, for its calls and checks; the callee
                // gets an unknown value.
                None if !crate::fault::active("lower-nested-call-args-refused")
                    && !self.types.get(a).is_some_and(|t| {
                        Ty::of(t).is_some()
                            || is_tagged(t)
                            || is_slice(t)
                            || is_ref_container(t, self.ctx.map(|c| &c.prelude))
                    })
                    && matches!(
                        strip_parens(a),
                        ast::Expr::Call { .. } | ast::Expr::StructLit { .. }
                    ) =>
                {
                    let mut stmts = Vec::new();
                    self.effect(a, &mut stmts).map_err(|why| {
                        format!(
                            "a call argument is not modelled: `{}` ({})",
                            crate::fmt::expr_to_source(a),
                            why
                        )
                    })?;
                    self.lifted.as_mut().expect("lifting").extend(stmts);
                    vargs.push(None);
                }
                None => {
                    return Err(format!(
                        "a call argument is not modelled: `{}`",
                        crate::fmt::expr_to_source(a)
                    ));
                }
            }
        }
        // Insert snapshots from right to left so earlier offsets remain
        // valid. A reference denotes the place at call time, not a copy.
        for (i, end) in arg_ends.into_iter().enumerate().rev() {
            if matches!(
                self.types.get(&args[i]),
                Some(TypeExpr::Ref(_) | TypeExpr::Mref(_))
            ) {
                continue;
            }
            if let Some(v) = &mut vargs[i] {
                self.capture_before_writes(v, end);
            }
            if let Some(p) = &mut arg_payloads[i] {
                self.capture_before_writes(p, end);
            }
        }
        let ret = self.types.get(e).and_then(|t| match self.ty_of(t) {
            Some(t) => Some(t),
            None if is_tagged(t) => Some(Ty::Bool),
            None if is_slice(t) => Some(Ty::Int(IntTy::USIZE)),
            // A projected container length gets its value only from
            // the direct prelude callee's actual postconditions.
            None if dest.is_some()
                && direct
                && self.ctx.is_some_and(|c| {
                    c.prelude_fns.contains(&key) && has_len_field(t, Some(&c.prelude))
                })
                && ensures
                    .and_then(|e| e.result.as_ref())
                    .is_some_and(|v| v.name.ends_with(super::LEN_SUFFIX)) =>
            {
                Some(Ty::Int(IntTy::USIZE))
            }
            None => None,
        });
        let dest = match (dest, ret) {
            (Some(d), Some(t)) if d.ty == t => Some(d),
            (Some(_), _) => return Err("call result type does not match its destination".into()),
            (None, Some(t)) => Some(self.fresh("call", t)),
            (None, None) => None,
        };
        // The payload of an `opt` / `res` it returns (#285): what its body
        // or its `@ensures` say of it, else unknown.
        let pdest = self
            .types
            .get(e)
            .and_then(|t| self.payload_ty_of(t))
            .map(|t| self.fresh("call.payload", t));
        let refined_params = refined_sig.filter(|sig| sig.params.iter().any(Option::is_some));
        if refined_params.is_some() || ensures.is_some() {
            // Arguments are evaluated left to right into temporaries.
            // Those for refined parameters are checked at the call, before
            // the callee runs. An assumed `@ensures` reads the arguments'
            // values at the call, which the temporaries keep even when the
            // result overwrites a variable an argument read.
            let mut pre = Vec::new();
            for (i, a) in vargs.iter_mut().enumerate() {
                let Some(v) = a.take() else { continue };
                let tmp = self.fresh("arg", v.ty());
                pre.push(Stmt::Assign {
                    var: tmp.clone(),
                    value: v,
                });
                *a = Some(Expr::Var(tmp.clone()));
                if let Some(Some(alias)) = refined_params.and_then(|sig| sig.params.get(i)) {
                    self.assert_flow(alias, &tmp, &args[i], &mut pre);
                }
            }
            self.lifted.as_mut().expect("lifting").extend(pre);
        }
        // The elements of each slice argument VIR models, as they are when
        // the call is made (RFC 0012): what a callee `@requires` over them
        // reads. They are not captured: an assumed `@ensures` reads them
        // after the call.
        let elem_args: Vec<Option<Expr>> = args
            .iter()
            .map(|a| match self.types.get(a) {
                Some(t) if is_slice(t) => self.tracked_elems(a).map(|(_, e)| Expr::Var(e)),
                // A view's elements (RFC 0017).
                Some(t) if container_view(t).is_some() => {
                    self.view_of(a).and_then(|(_, e)| e).map(Expr::Var)
                }
                _ => None,
            })
            .collect();
        // What the prelude's readers return (RFC 0017): the call (and its
        // `@requires`, a call-site goal) as usual, then its value, exact,
        // so a model through it is a real run.
        let mut reads = if direct && self.ctx.is_some_and(|c| c.prelude_fns.contains(&key)) {
            self.prelude_read(&callee, args, &vargs)
                .or_else(|| self.prelude_order_value(&key, &vargs))
        } else {
            None
        };
        // The callee's places (#271), after its declared parameters: the
        // caller's own places (or locals) the arguments point to. Not
        // captured: a `@requires` reads them at the call, an `@ensures`
        // after it.
        if let Some(ptys) = self.ctx.and_then(|c| c.param_types.get(&key)) {
            for pl in places_of(ptys, self.ctx) {
                let v = args
                    .get(pl.param)
                    .and_then(|a| self.place_arg(a, pl.field.as_deref(), pl.ty));
                vargs.push(v);
            }
            // The payloads of its `opt` / `res` parameters (#285), after
            // the places; captured like the other arguments when an
            // assumed `@ensures` or a refinement reads them.
            let capture = refined_params.is_some() || ensures.is_some();
            for (i, _) in super::payloads_of(ptys, self.ctx.map(|c| &c.enums)) {
                let v = match arg_payloads.get(i).cloned().flatten() {
                    Some(v) if capture => {
                        let tmp = self.fresh("arg.payload", v.ty());
                        self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                            var: tmp.clone(),
                            value: v,
                        });
                        Some(Expr::Var(tmp))
                    }
                    other => other,
                };
                vargs.push(v);
            }
        }
        // A transparent function (#285) returns the value of its body:
        // exactly a function of the arguments, so a model through it is a
        // real run, as for the prelude's readers. (After the places: its
        // body may read the pointee of a reference parameter.)
        let mut payload_read = None;
        if reads.is_none()
            && direct
            && !self.ctx.is_some_and(|c| c.inline.contains_key(&key))
            && let (Some(d), Some(def)) = (&dest, self.transparent_def(&key))
        {
            reads = self
                .instantiate_with(&key, def, &def.body, &vargs, &elem_args)
                .filter(|v| v.ty() == d.ty);
            // And the payload of the `opt` / `res` it returns (#285).
            if reads.is_some()
                && let (Some(pd), Some(pe)) = (&pdest, &def.payload)
            {
                payload_read = self
                    .instantiate_with(&key, def, pe, &vargs, &elem_args)
                    .filter(|v| v.ty() == pd.ty);
            }
        }
        self.lifted.as_mut().expect("lifting").push(Stmt::Call {
            site: span.clone(),
            callee,
            args: vargs.clone(),
            elems: elem_args.clone(),
            dest: if reads.is_some() { None } else { dest.clone() },
        });
        if let (Some(value), Some(d)) = (reads, &dest)
            && value.ty() == d.ty
        {
            self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                var: d.clone(),
                value,
            });
        }
        if let Some(pd) = &pdest {
            let mut stmts = Vec::new();
            self.assign_payload(pd, payload_read, span.start, &mut stmts);
            self.lifted.as_mut().expect("lifting").extend(stmts);
        }
        // A transparent procedure (#285): what its body leaves in the
        // caller's places its arguments point to, from their values before
        // the call (into temporaries here), given to them once the havocs
        // of lent places below have run. All or nothing.
        let mut out_writes: Vec<(Var, Var)> = Vec::new();
        if direct
            && dest.is_none()
            && !self.ctx.is_some_and(|c| c.inline.contains_key(&key))
            && let Some(def) = self.transparent_def(&key)
            && !def.writes.is_empty()
        {
            let mut stmts = Vec::new();
            let mut pending = Vec::new();
            for (pvar, w) in &def.writes {
                let target = def
                    .params
                    .iter()
                    .find(|p| p.var.name == pvar.name)
                    .and_then(|p| vargs.get(p.index).cloned().flatten());
                let (Some(Expr::Var(target)), Some(value)) = (
                    target,
                    self.instantiate_with(&key, def, w, &vargs, &elem_args),
                ) else {
                    pending.clear();
                    break;
                };
                if target.ty != value.ty() {
                    pending.clear();
                    break;
                }
                // Each from the values before the call: a temporary, so one
                // write can't feed another (`swap`).
                let tmp = if crate::fault::active("lower-procedure-writes-in-place") {
                    target.clone()
                } else {
                    self.fresh("out", value.ty())
                };
                stmts.push(Stmt::Assign {
                    var: tmp.clone(),
                    value,
                });
                pending.push((target, tmp));
            }
            if pending.len() == def.writes.len() {
                self.lifted.as_mut().expect("lifting").extend(stmts);
                out_writes = pending;
            }
        }
        // The callee may have written through any slice it can reach (RFC
        // 0012): unless it never writes memory, every slice's elements are
        // unknown after the call, and a slice it returns has unknown
        // elements of its own.
        let mut after = Vec::new();
        let pure = direct && self.ctx.is_some_and(|c| c.pure_fns.contains(&key));
        // A change in transitive writes matters here only if this call
        // can invalidate a live slice. Record both outcomes for replay.
        if direct
            && let Some(elision) = crate::db::units::elision()
            && elision.proving()
            && !self.elems_in_scope().is_empty()
        {
            elision.note_memory_dep(self.fn_start, &key, pure);
        }
        if pure {
            self.pure_callees.insert(key.clone());
        } else if !crate::fault::active("lower-call-keeps-elems") {
            self.havoc_elems(None, span.start, &mut after);
        }
        self.call_elems = match self.types.get(e) {
            Some(t) if !self.is_unsafe => {
                slice_elem(t).map(|t| self.havoc(Ty::Elems(t), span.start, &mut after))
            }
            _ => None,
        };
        self.lifted.as_mut().expect("lifting").extend(after);
        // Places lent mutably (#271): whatever the callee left there (the
        // destination, if one of them, gets the call's result).
        if !crate::fault::active("lower-lent-places-kept") {
            let mut lent: Vec<Var> = Vec::new();
            let mut lens: Vec<(&ast::Expr, Var)> = Vec::new();
            for a in args {
                // A container field's length lent by `addrm(deref(s).data)`:
                // what the `vec::` function does to it, as for a local.
                let field_len = match strip_parens(a) {
                    ast::Expr::AddrM { operand, .. }
                        if matches!(strip_parens(operand), ast::Expr::Field { .. }) =>
                    {
                        self.container_len_of(a)
                    }
                    _ => None,
                };
                for v in self.places_lent(a) {
                    if field_len.as_ref() == Some(&v) {
                        lens.push((a, v));
                    } else if !lent.contains(&v) && dest.as_ref().is_none_or(|d| d.name != v.name) {
                        lent.push(v);
                    }
                }
            }
            for v in lent {
                // A transparent procedure's write gives it its value below.
                if out_writes.iter().any(|(t, _)| t.name == v.name) {
                    continue;
                }
                self.lifted.as_mut().expect("lifting").push(Stmt::Call {
                    site: span.start..span.start,
                    callee: "<written through a reference>".to_string(),
                    args: Vec::new(),
                    elems: Vec::new(),
                    dest: Some(v),
                });
            }
            for (a, len) in lens {
                let mut stmts = Vec::new();
                self.len_after_call(&key, direct, &len, &vargs, args, a, span.start, &mut stmts);
                self.lifted.as_mut().expect("lifting").extend(stmts);
            }
        }
        // Struct locals whose fields are tracked lent whole by `addrm`
        // (#285): whatever the callee left in their fields.
        for a in args
            .iter()
            .filter(|_| !crate::fault::active("lower-lent-struct-fields-kept"))
        {
            let ast::Expr::AddrM { operand, .. } = strip_parens(a) else {
                continue;
            };
            let ast::Expr::Ident { name, .. } = strip_parens(operand) else {
                continue;
            };
            let mut fields: Vec<(String, Var)> = self
                .local_fields
                .iter()
                .filter(|((l, _), _)| l == name)
                .map(|((_, f), v)| (f.clone(), v.clone()))
                .collect();
            fields.sort_by(|x, y| x.0.cmp(&y.0));
            for (_, v) in fields {
                if out_writes.iter().any(|(t, _)| t.name == v.name) {
                    continue;
                }
                self.lifted.as_mut().expect("lifting").push(Stmt::Call {
                    site: span.start..span.start,
                    callee: "<written through addrm>".to_string(),
                    args: Vec::new(),
                    elems: Vec::new(),
                    dest: Some(v),
                });
            }
        }
        // Locals lent by `addrm` (#271): whatever the callee left in them.
        if !crate::fault::active("lower-lent-locals-kept") {
            for b in written {
                let vars = match b {
                    Binding::Val(v) => vec![v],
                    // Its variant and its payload (#285).
                    Binding::Tag(v, p)
                        if !crate::fault::active("lower-payload-kept-after-addrm") =>
                    {
                        std::iter::once(v).chain(p).collect()
                    }
                    Binding::Tag(v, _) => vec![v],
                    Binding::Slice(len, elems) => std::iter::once(len).chain(elems).collect(),
                    _ => Vec::new(),
                };
                for v in vars {
                    if out_writes.iter().any(|(t, _)| t.name == v.name) {
                        continue;
                    }
                    self.lifted.as_mut().expect("lifting").push(Stmt::Call {
                        site: span.start..span.start,
                        callee: "<written through addrm>".to_string(),
                        args: Vec::new(),
                        elems: Vec::new(),
                        dest: Some(v),
                    });
                }
            }
        }
        // The places a transparent procedure wrote (#285).
        for (target, tmp) in out_writes {
            self.lifted.as_mut().expect("lifting").push(Stmt::Assign {
                var: target,
                value: Expr::Var(tmp),
            });
        }
        // A tracked local `Vec` lent mutably to the callee: its new length.
        for a in args {
            let lent = match strip_parens(a) {
                ast::Expr::AddrM { operand, .. } => match strip_parens(operand) {
                    ast::Expr::Ident { name, .. } => Some(name),
                    ast::Expr::Deref { operand, .. } => match strip_parens(operand) {
                        ast::Expr::Ident { name, .. } => Some(name),
                        _ => None,
                    },
                    _ => None,
                },
                // A tracked `mref(Vec[T])` parameter passed on.
                ast::Expr::Ident { name, .. }
                    if self.mref_entry_lens.contains_key(name.as_str()) =>
                {
                    Some(name)
                }
                _ => None,
            };
            if let Some(name) = lent
                && let Some(len) = self.local_lens.get(name.as_str()).cloned()
            {
                let mut stmts = Vec::new();
                // Its elements first, from its length before the call.
                if let Some(elems) = self.local_elems.get(name.as_str()).cloned() {
                    let first =
                        std::ptr::eq(args.first().map_or(std::ptr::null(), |x| x as *const _), a);
                    let kept = self.elems_after_call(
                        &key, direct, first, &elems, &len, &vargs, span.start, &mut stmts,
                    );
                    if !kept {
                        self.local_elems.remove(name.as_str());
                    }
                }
                self.len_after_call(&key, direct, &len, &vargs, args, a, span.start, &mut stmts);
                self.lifted.as_mut().expect("lifting").extend(stmts);
            }
        }
        // `vec::len(v)` of a vector whose length isn't tracked: at most
        // `isize::MAX`, like every length (see [`len_fits_isize`]).
        if direct
            && self.ctx.is_some_and(|c| c.len_accessors.contains(&key))
            && let Some(d) = &dest
            && d.ty == Ty::Int(IntTy::USIZE)
        {
            self.lifted
                .as_mut()
                .expect("lifting")
                .push(Stmt::Assume(len_fits_isize(d)));
        }
        // The callee checked (or proved) its refined return value.
        if let (Some(sig), Some(d)) = (refined_sig, &dest)
            && let Some(alias) = &sig.ret
            && let Some(Ok(fact)) = self
                .ctx
                .map(|c| c.instantiate(alias, &Expr::Var(d.clone())))
        {
            self.lifted
                .as_mut()
                .expect("lifting")
                .push(Stmt::Assume(fact));
        }
        // The callee's `@ensures` held when it returned (#87): each clause
        // is proven, or checked at the callee's `return`.
        if let Some(ens) = ensures {
            for (idx, clause) in &ens.clauses {
                if let Some(fact) = instantiate_ensures(
                    ens,
                    clause,
                    &vargs,
                    &elem_args,
                    dest.as_ref(),
                    self.call_elems.as_ref(),
                    pdest.as_ref(),
                ) {
                    self.lifted
                        .as_mut()
                        .expect("lifting")
                        .push(Stmt::Assume(fact));
                    self.assumed.push((key.clone(), *idx, clause.clone()));
                }
            }
        }
        // A specification function (RFC 0023) returned the value of its
        // body: the same function of the arguments a specification
        // inlines. (A transparent function's value is its result above.)
        if direct
            && let (Some(d), Some(def)) = (&dest, self.ctx.and_then(|c| c.inline.get(&key)))
            && let Some(v) = self.instantiate_with(&key, def, &def.body, &vargs, &elem_args)
            && v.ty() == d.ty
        {
            self.lifted
                .as_mut()
                .expect("lifting")
                .push(Stmt::Assume(Expr::Cmp(
                    CmpOp::Eq,
                    Box::new(Expr::Var(d.clone())),
                    Box::new(v),
                )));
        }
        // The callee may have changed a container this function was
        // given, through a mutable route it was passed (#245).
        if !self.container_cur.is_empty() && self.call_may_mutate(args) {
            let mut out = Vec::new();
            self.havoc_lens(span.start, &mut out);
            self.lifted.as_mut().expect("lifting").extend(out);
        }
        self.call_payload = pdest;
        Ok(dest)
    }

    /// The statements that give the tracked local `Vec` length `len` its
    /// value after a call to `key` that received `addrm(v)` as `arg`: exact
    /// for the prelude's `vec::` functions whose effect on the length is
    /// fixed, unknown (at most `isize::MAX`) for anything else.
    #[allow(clippy::too_many_arguments)]
    fn len_after_call(
        &mut self,
        key: &str,
        direct: bool,
        len: &Var,
        vargs: &[Option<Expr>],
        args: &[ast::Expr],
        arg: &ast::Expr,
        at: usize,
        out: &mut Vec<Stmt>,
    ) {
        // A monomorphized spelling alone does not identify a prelude call.
        let prelude = direct && self.ctx.is_some_and(|c| c.prelude_fns.contains(key));
        let is = |name: &str| {
            prelude && (key == name || key.strip_prefix(name).is_some_and(|r| r.starts_with('_')))
        };
        let usize_ty = IntTy::USIZE;
        let one = || Box::new(Expr::Int(1, usize_ty));
        let cur = || Box::new(Expr::Var(len.clone()));
        let first = std::ptr::eq(
            args.first().map_or(std::ptr::null(), |x| x as *const _),
            arg,
        );
        if first
            && prelude
            && key.starts_with("vec__extend_")
            && args.len() == 2
            && let Some(Some(Expr::Var(src))) = vargs.get(1)
            && src.ty == Ty::Int(usize_ty)
        {
            // reserve either makes room for both lengths or stops. The
            // addition cannot wrap: each length is at most isize::MAX.
            out.push(Stmt::Assign {
                var: len.clone(),
                value: Expr::Arith(
                    ArithOp::Add,
                    cur(),
                    Box::new(Expr::Var(src.clone())),
                    usize_ty,
                ),
            });
            out.push(Stmt::Assume(len_fits_isize(len)));
        } else if first && (is("vec__push") || is("vec__insert_at")) {
            out.push(Stmt::Assign {
                var: len.clone(),
                // A length below `isize::MAX` (assumed below): never
                // overflows.
                value: Expr::Arith(ArithOp::Add, cur(), one(), usize_ty),
            });
            // The vector grew, so it could (its buffer was allocated).
            out.push(Stmt::Assume(len_fits_isize(len)));
        } else if first && (is("vec__clear") || is("vec__release")) {
            out.push(Stmt::Assign {
                var: len.clone(),
                value: Expr::Int(0, usize_ty),
            });
        } else if first && (is("vec__pop") || is("vec__remove_at")) {
            // `remove_at` requires `i < len`; `pop` of an empty vec leaves
            // it empty.
            out.push(Stmt::If {
                cond: Expr::Cmp(CmpOp::Gt, cur(), Box::new(Expr::Int(0, usize_ty))),
                then_: vec![Stmt::Assign {
                    var: len.clone(),
                    value: Expr::Arith(ArithOp::Sub, cur(), one(), usize_ty),
                }],
                else_: Vec::new(),
            });
        } else if first
            && is("vec__truncate")
            && let Some(Some(n)) = vargs.get(1)
        {
            out.push(Stmt::If {
                cond: Expr::Cmp(CmpOp::Lt, Box::new(n.clone()), cur()),
                then_: vec![Stmt::Assign {
                    var: len.clone(),
                    value: n.clone(),
                }],
                else_: Vec::new(),
            });
        } else if first
            && (is("vec__swap")
                || is("vec__set")
                || is("vec__replace")
                || is("vec__sort")
                || is("vec__reverse")
                || is("vec__reserve"))
        {
            // The length is unchanged.
        } else {
            let fresh = self.havoc(Ty::Int(usize_ty), at, out);
            out.push(Stmt::Assume(len_fits_isize(&fresh)));
            out.push(Stmt::Assign {
                var: len.clone(),
                value: Expr::Var(fresh),
            });
        }
    }

    /// The statements that give the tracked elements `elems` of a local
    /// `Vec` (#285, length `len` before the call) their value after a call
    /// to `key` that received `addrm(v)` (as its first argument when
    /// `first`). `vec::push` and `vec::push_within` store the pushed value
    /// at the old length, `set` and `replace` update one slot and `swap`
    /// exchanges two (their index bounds are call-site goals).
    /// `clear`, `release`, `reserve`,
    /// `truncate` and `pop` leave every element below the new length as it
    /// was; the prelude's other `vec::` functions that take `mref(Vec[T])`
    /// and return a value give them a new unknown value. Any other call
    /// (a user function, or one that returns a reference or a slice, such
    /// as `vec::as_bytes`, which could write the vector later) ends their
    /// tracking: `false`.
    #[allow(clippy::too_many_arguments)]
    fn elems_after_call(
        &mut self,
        key: &str,
        direct: bool,
        first: bool,
        elems: &Var,
        len: &Var,
        vargs: &[Option<Expr>],
        at: usize,
        out: &mut Vec<Stmt>,
    ) -> bool {
        let Ty::Elems(t) = elems.ty else {
            return false;
        };
        let op = key
            .strip_prefix("vec__")
            .and_then(|r| r.strip_suffix(&format!("_{}", t.name())))
            .filter(|_| direct && first && self.ctx.is_some_and(|c| c.prelude_fns.contains(key)));
        let usize_ty = IntTy::USIZE;
        let value_at = |i: usize, ty: Ty| vargs.get(i).cloned().flatten().filter(|v| v.ty() == ty);
        let store = |index: Expr, len: Expr, value: Expr| Expr::Store {
            arr: Box::new(Expr::Var(elems.clone())),
            index: Box::new(index),
            len: Box::new(len),
            value: Box::new(value),
            elem: t,
        };
        match op {
            Some("push" | "push_within") => {
                let stored = value_at(1, Ty::Int(t)).map(|x| {
                    store(
                        Expr::Var(len.clone()),
                        Expr::Arith(
                            ArithOp::Add,
                            Box::new(Expr::Var(len.clone())),
                            Box::new(Expr::Int(1, usize_ty)),
                            usize_ty,
                        ),
                        x,
                    )
                });
                self.set_elems(elems, stored, at, out);
                true
            }
            Some("set" | "replace") => {
                let stored = value_at(1, Ty::Int(usize_ty))
                    .zip(value_at(2, Ty::Int(t)))
                    .map(|(i, x)| store(i, Expr::Var(len.clone()), x));
                self.set_elems(elems, stored, at, out);
                true
            }
            Some("swap") => {
                let read = |index: Expr| Expr::Select {
                    arr: Box::new(Expr::Var(elems.clone())),
                    index: Box::new(index),
                    len: Box::new(Expr::Var(len.clone())),
                    elem: t,
                };
                // Both reads refer to the pre-call array, including when
                // the indices coincide. Publish both writes in one assignment.
                let swapped = value_at(1, Ty::Int(usize_ty))
                    .zip(value_at(2, Ty::Int(usize_ty)))
                    .map(|(i, j)| Expr::Store {
                        arr: Box::new(store(i.clone(), Expr::Var(len.clone()), read(j.clone()))),
                        index: Box::new(j),
                        len: Box::new(Expr::Var(len.clone())),
                        value: Box::new(read(i)),
                        elem: t,
                    });
                self.set_elems(elems, swapped, at, out);
                true
            }
            Some("clear" | "release" | "reserve" | "truncate" | "pop") => true,
            Some(
                "sort" | "reverse" | "insert_at" | "remove_at" | "dedup" | "try_push"
                | "try_reserve",
            ) => {
                if !crate::fault::active("lower-local-vec-elems-kept") {
                    self.set_elems(elems, None, at, out);
                }
                true
            }
            _ => {
                self.set_elems(elems, None, at, out);
                false
            }
        }
    }

    /// `elems = value`, or a new unknown value when `value` is `None`.
    fn set_elems(&mut self, elems: &Var, value: Option<Expr>, at: usize, out: &mut Vec<Stmt>) {
        let value = match value {
            Some(v) => v,
            None => Expr::Var(self.havoc(elems.ty, at, out)),
        };
        out.push(Stmt::Assign {
            var: elems.clone(),
            value,
        });
    }

    /// Is `e` a place whose fields can be read without running anything
    /// that traps: a variable, `deref(r)` of a reference (outside `unsafe`
    /// code), or a field of one.
    fn is_place(&self, e: &ast::Expr) -> bool {
        match e {
            ast::Expr::Ident { .. } => true,
            ast::Expr::Paren { inner, .. } => self.is_place(inner),
            ast::Expr::Field { base, .. } => self.is_place(base),
            ast::Expr::Deref { operand, .. } => {
                !self.is_unsafe
                    && self
                        .types
                        .get(operand)
                        .is_some_and(|t| matches!(t, TypeExpr::Ref(_) | TypeExpr::Mref(_)))
                    && self.is_place(operand)
            }
            _ => false,
        }
    }

    /// A by-value struct result, never a pointer, reference or slice.
    /// It can be read once but is not an addressable place.
    fn struct_call(&self, base: &ast::Expr) -> bool {
        let call = strip_parens(base);
        !self.inline_mode
            && self.lifted.is_some()
            && matches!(call, ast::Expr::Call { .. })
            && matches!(self.types.get(call), Some(TypeExpr::Named(n))
                if self.ctx.is_some_and(|c| c.structs.contains_key(n)))
    }

    /// The value a call to one of the prelude's vector and string readers
    /// returns, on a view VIR models (RFC 0017): `vec::len(v)` and
    /// `str::byte_count(s)` its length, `vec::get(v, i)` and
    /// `str::byte_at(s, i)` its element `i` (they trap unless `i <
    /// len`, their `@requires`, so the element is in range on every path
    /// that goes on). The prelude is trusted (THREAT_MODEL.md); these
    /// bodies are one field read each.
    fn prelude_read(
        &self,
        callee: &str,
        args: &[ast::Expr],
        vargs: &[Option<Expr>],
    ) -> Option<Expr> {
        if crate::fault::active("lower-prelude-reads-unknown") {
            return None;
        }
        let (len, elems) = self.view_of(args.first()?)?;
        // Mono names a module function `vec__get_u8`.
        let callee = callee.replacen("__", "::", 1);
        let callee = callee.as_str();
        let suffix = |e: &Option<Var>| e.as_ref().map(|e| elems_ty(e).name());
        let reads_len = match callee {
            "str::byte_count" => true,
            c => c
                .strip_prefix("vec::len_")
                .is_some_and(|t| Some(t.to_string()) == suffix(&elems)),
        };
        if reads_len && args.len() == 1 {
            return Some(Expr::Var(len));
        }
        let reads_elem = match callee {
            "str::byte_at" => true,
            c => c
                .strip_prefix("vec::get_")
                .is_some_and(|t| Some(t.to_string()) == suffix(&elems)),
        };
        let elems = elems?;
        if reads_elem && args.len() == 2 {
            let index = vargs.get(1)?.clone()?;
            return Some(Expr::Select {
                arr: Box::new(Expr::Var(elems.clone())),
                index: Box::new(index),
                len: Box::new(Expr::Var(len)),
                elem: elems_ty(&elems),
            });
        }
        None
    }

    /// The value of the prelude's `math::min`, `max` or `clamp` on
    /// integers (#285), whose instances (`math__min_i32`) the verifier has
    /// no body for (they are generic): exactly what their code computes
    /// through the integer `Ord` impls (`less_than` is `<`). `min(a, b)`
    /// is `a` when `a < b`, else `b`; `max(a, b)` is `b` when `a < b`,
    /// else `a`; `clamp(x, lo, hi)` is `lo` when `x < lo`, else `hi` when
    /// `hi < x`, else `x`.
    fn prelude_order_value(&self, key: &str, vargs: &[Option<Expr>]) -> Option<Expr> {
        let ctx = self.ctx?;
        if !ctx.exact_calls || !ctx.prelude_fns.contains(key) {
            return None;
        }
        let (op, t) = key.strip_prefix("math__")?.split_once('_')?;
        let ty = match Ty::of(&TypeExpr::Primitive(primitive_named(t)?))? {
            Ty::Int(it) => Ty::Int(it),
            _ => return None,
        };
        let arg = |i: usize| -> Option<Expr> {
            let v = vargs.get(i)?.clone()?;
            (v.ty() == ty).then_some(v)
        };
        let lt =
            |a: &Expr, b: &Expr| Expr::Cmp(CmpOp::Lt, Box::new(a.clone()), Box::new(b.clone()));
        let ite = |c: Expr, t: Expr, e: Expr| Expr::Ite {
            cond: Box::new(c),
            then_: Box::new(t),
            else_: Box::new(e),
        };
        Some(match (op, vargs.len()) {
            ("min", 2) => {
                let (a, b) = (arg(0)?, arg(1)?);
                ite(lt(&a, &b), a, b)
            }
            ("max", 2) => {
                let (a, b) = (arg(0)?, arg(1)?);
                ite(lt(&a, &b), b, a)
            }
            ("clamp", 3) => {
                let (x, lo, hi) = (arg(0)?, arg(1)?, arg(2)?);
                ite(lt(&x, &lo), lo, ite(lt(&hi, &x), hi, x))
            }
            _ => return None,
        })
    }

    /// The transparent function `key` (#285), when this function may use
    /// its body ([`super::same_unit`]).
    fn transparent_def(&self, key: &str) -> Option<&'a super::Inline> {
        let (def, at) = self.ctx?.transparent.get(key)?;
        super::same_unit(self.fn_start, *at).then_some(def)
    }

    /// `name(args)`, a call to a function a specification may call, as
    /// its definition `def` with the arguments bound (RFC 0023): each
    /// argument is evaluated in order (`let`), the callee's `@requires`
    /// checked (`guard`), then its body. Every variable of the copy is
    /// renamed apart, and an argument VIR does not model must be one that
    /// can't trap. Not for a function that returns an `opt` / `res`, whose
    /// value is not one expression ([`Self::inline_call_parts`]).
    fn inline_call(
        &mut self,
        name: &str,
        key: &str,
        def: &super::Inline,
        args: &[ast::Expr],
    ) -> Result<Expr, String> {
        if def.tagged || !def.writes.is_empty() {
            return Err(format!(
                "`{}` returns an opt / res or writes through a reference, which is modelled \
                 only at a call",
                name
            ));
        }
        self.inline_call_parts(name, key, def, args).map(|(v, _)| v)
    }

    /// [`Self::inline_call`], and for a function that returns an `opt` /
    /// `res` (#285) its payload as a second expression, bound to the same
    /// arguments. An `opt` / `res` argument binds the callee's variant
    /// parameter and its payload parameter (after the declared ones and
    /// their places, [`super::payloads_of`]).
    fn inline_call_parts(
        &mut self,
        name: &str,
        key: &str,
        def: &super::Inline,
        args: &[ast::Expr],
    ) -> Result<(Expr, Option<Expr>), String> {
        let n = args.len();
        let ptys = self.ctx.and_then(|c| c.param_types.get(key));
        let payload_pos: Vec<usize> = ptys
            .map(|p| {
                super::payloads_of(p, self.ctx.map(|c| &c.enums))
                    .into_iter()
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default();
        let n_places = ptys.map_or(0, |p| places_of(p, self.ctx).len());
        // The VIR parameter index of the payload of argument `i`, when the
        // callee has one.
        let payload_index = |i: usize| {
            payload_pos
                .iter()
                .position(|&k| k == i)
                .map(|j| n + n_places + j)
                .filter(|idx| def.params.iter().any(|p| p.index == *idx))
        };
        let mut binds: Vec<(Var, Expr)> = Vec::new();
        let mut payload_binds: Vec<(Var, Expr)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let params: Vec<&super::Param> = def.params.iter().filter(|p| p.index == i).collect();
            let pidx = payload_index(i);
            if params.is_empty() && pidx.is_none() {
                if !opaque_arg(a) {
                    return Err(format!(
                        "an argument of `{}` that VIR does not model could trap",
                        name
                    ));
                }
                continue;
            }
            // An `opt` / `res` argument: its variant, and its payload.
            let tagged = match self.types.get(a) {
                Some(t) if is_tagged(t) => Some(self.tagged(a)?),
                _ => None,
            };
            if let Some(idx) = pidx {
                let p = def.params.iter().find(|p| p.index == idx).expect("checked");
                let v = tagged
                    .as_ref()
                    .and_then(|(_, pl)| pl.clone())
                    .filter(|v| v.ty() == p.var.ty)
                    .ok_or_else(|| format!("the payload of an argument of `{}`", name))?;
                payload_binds.push((p.var.clone(), v));
            }
            for p in params {
                let v = match (p.var.ty, &tagged) {
                    (Ty::Elems(_), _) => self
                        .tracked_elems(a)
                        .map(|(_, e)| Expr::Var(e))
                        .ok_or_else(|| format!("the elements of an argument of `{}`", name))?,
                    (_, Some((t, _))) => t.clone(),
                    _ => self.arg_value(a)?,
                };
                if v.ty() != p.var.ty {
                    return Err(format!("an argument of `{}` has another type", name));
                }
                binds.push((p.var.clone(), v));
            }
        }
        // Payloads after the declared parameters, as their indexes are.
        binds.extend(payload_binds);
        let id = self.next_id;
        self.next_id += 1;
        // `q.` marks the copy's variables as bound (see `vc::quants_for`).
        let prefix = format!("q.in{}.", id);
        let body = self.instantiate(key, def, &def.body, &prefix, binds.clone());
        let payload = def.payload.as_ref().map(|pe| {
            let id = self.next_id;
            self.next_id += 1;
            let prefix = format!("q.in{}.", id);
            self.instantiate(key, def, pe, &prefix, binds)
        });
        Ok((body, payload))
    }

    /// `def` (named `key`) bound to the values `args` / `elems` a lifted
    /// call passed (see [`Stmt::Call`]); `None` when one it reads is not
    /// modelled.
    fn instantiate_with(
        &mut self,
        key: &str,
        def: &super::Inline,
        value: &Expr,
        args: &[Option<Expr>],
        elems: &[Option<Expr>],
    ) -> Option<Expr> {
        let mut binds = Vec::new();
        for p in &def.params {
            match super::arg_for(&p.var, p.index, args, elems) {
                Some(v) => binds.push((p.var.clone(), v.clone())),
                // A parameter (a place behind a reference, #271) the body
                // and its guard never read needs no value (#285).
                None if !def_reads(def, &p.var.name) => {}
                None => return None,
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        let prefix = format!("q.in{}.", id);
        Some(self.instantiate(key, def, value, &prefix, binds))
    }

    /// `def` with its variables renamed by `prefix` and its parameters
    /// bound to `binds` in order: `let`s, then its guards, then its body.
    fn instantiate(
        &mut self,
        key: &str,
        def: &super::Inline,
        value: &Expr,
        prefix: &str,
        binds: Vec<(Var, Expr)>,
    ) -> Expr {
        let fresh = |e: &Expr| super::rename_vars(e, prefix);
        let mut body = fresh(value);
        for g in def.guard.iter().rev() {
            body = Expr::Guard {
                cond: Box::new(fresh(g)),
                body: Box::new(body),
            };
        }
        for (var, value) in binds.into_iter().rev() {
            // The argument copied to where the callee reads it: its traps
            // then happen only there, or not at all.
            if crate::fault::active("inline-args-substituted") {
                body = super::subst_var(&body, &format!("{}{}", prefix, var.name), &value);
                continue;
            }
            body = Expr::Let {
                var: Var {
                    name: format!("{}{}", prefix, var.name),
                    ty: var.ty,
                },
                value: Box::new(value),
                body: Box::new(body),
            };
        }
        self.inlined.insert(format!("{}={:?}", key, def));
        body
    }

    /// The value of a call argument as VIR models it: its value, an `opt`
    /// / `res`'s variant, a slice's or a container's length.
    fn arg_value(&mut self, a: &ast::Expr) -> Result<Expr, String> {
        match self.types.get(a) {
            Some(t) if Ty::of(t).is_some() => self.expr(a),
            Some(t) if is_tagged(t) => self.tag(a),
            Some(t) if is_slice(t) => self.slice_len(a),
            Some(t) if is_ref_container(t, self.ctx.map(|c| &c.prelude)) => self
                .container_len_of(a)
                .map(Expr::Var)
                .ok_or_else(|| "the length of a container argument".to_string()),
            _ => Err("a call argument is not modelled".into()),
        }
    }

    /// Can evaluating `e` neither change modelled state nor be undefined?
    /// Traps are fine (the path just ends).
    fn inert(&self, e: &ast::Expr) -> bool {
        let mut ok = true;
        let unsafe_fn = self.is_unsafe;
        visit(e, &mut |x| {
            use ast::Expr as E;
            let bad = match x {
                E::Addr { .. } | E::AddrM { .. } => !harmless_address(x, Some(self.types)),
                E::Call { .. } | E::Closure { .. } => true,
                E::Unary { op, .. } => *op == UnaryOp::Neg,
                E::Binary { op, .. } => matches!(
                    op,
                    BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr
                ),
                E::Deref { .. } | E::At { .. } => unsafe_fn,
                _ => false,
            };
            ok &= !bad;
        });
        ok
    }

    /// The table's integer type for a literal-shaped node.
    /// Looks through parentheses and minus signs the table has no entry
    /// for (synthetic wrappers).
    fn literal_ty(&self, e: &ast::Expr) -> Result<IntTy, String> {
        match self.types.get(e) {
            Some(t) => match Ty::of(t) {
                Some(Ty::Int(t)) => Ok(t),
                _ => Err("integer literal without a modelled type".into()),
            },
            None => match e {
                ast::Expr::Paren { inner, .. } => self.literal_ty(inner),
                ast::Expr::Unary { operand, .. } => self.literal_ty(operand),
                _ => Err("integer literal without a recorded type".into()),
            },
        }
    }

    /// The type lowering to C gives `e` when it picks an overflow check
    /// (`Lower::infer_expr_type`), for the shapes VIR models.
    fn c_view(&self, e: &ast::Expr) -> Option<Ty> {
        use ast::Expr as E;
        match e {
            E::IntLit { .. } => Some(Ty::Int(IntTy::I32)),
            E::FloatLit { .. } => Some(Ty::Float(FloatTy::F64)),
            E::BoolLit { .. } => Some(Ty::Bool),
            E::Paren { inner, .. } => self.c_view(inner),
            E::Unary { operand, .. } => self.c_view(operand),
            E::Binary { op, lhs, .. } => match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => Some(Ty::Bool),
                // (Lowering falls back to the right operand's type when it
                // doesn't know the left one's; this view doesn't, so such
                // arithmetic is refused, which costs proofs only.)
                _ => self.c_view(lhs),
            },
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Val(v)) => Some(v.ty),
                Some(
                    Binding::Opaque | Binding::Tag(..) | Binding::Slice(..) | Binding::View(..),
                ) => None,
                // Lowering to C types a constant by its declaration.
                None => self.ctx?.consts.get(name).map(Expr::ty),
            },
            E::Cast { ty, .. } => Ty::of(ty),
            // `unwrap_or(o, d)` of a local or parameter `o` (#285):
            // lowering types it by `o`'s declared payload type, which its
            // payload variable has.
            E::UnwrapOr { value, .. } => match strip_parens(value) {
                E::Ident { name, .. } => match self.lookup(name) {
                    Some(Binding::Tag(_, Some(p))) => Some(p.ty),
                    _ => None,
                },
                _ => None,
            },
            // A slice's length: lowering types it `size_t` (#155).
            E::Field { field, .. } if field == "len" => self
                .types
                .get(e)
                .filter(|t| **t == TypeExpr::Primitive(ast::PrimitiveType::Usize))
                .map(|_| Ty::Int(IntTy::USIZE)),
            // A struct field of a place (`deref(w).next`, `p.x`): lowering
            // looks the field up in the struct's declaration, which has
            // the type the checker gave it.
            E::Field { base, .. } if self.is_place(base) || self.struct_call(base) => {
                self.types.get(e).and_then(Ty::of)
            }
            // Lowering types `deref(p)` by `p`'s pointee (#271).
            E::Deref { .. } if self.place_of(e).is_some() => self.place_of(e).map(|v| v.ty),
            // `bit_cast(T, x)`: lowering types it as `T`; `mul_hi(a, b)` as
            // its first operand (as `Lower::infer_expr_type` does).
            E::IntFn {
                op: ast::IntFn::BitCast(ty),
                ..
            } => Ty::of(ty),
            E::IntFn { args, .. } => args.first().and_then(|a| self.c_view(a)),
            // A direct call: lowering reads the callee's declared return
            // type (only for a plain name, not `m.f` field syntax).
            E::Call { callee, .. } => match callee.as_ref() {
                E::Ident { name, .. } if self.lookup(name).is_none() => {
                    self.ctx?.returns.get(&name.replace("::", "__")).copied()
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Lower a side-effect-free expression (calls are lifted when
    /// `self.lifted` is set) to its value, at the type the typechecker
    /// gave it.
    fn expr(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        use ast::Expr as E;
        if let Some(v) = crate::typecheck::literal_value(e) {
            return int_lit(v, self.literal_ty(e)?);
        }
        let lowered = match e {
            E::BoolLit { value, .. } => Expr::Bool(*value),
            // A float literal is a C `double` (RFC 0020): a literal the
            // checker gave a 32-bit type would be computed in `double` by
            // the C, so it is refused (the body shorthand writes
            // `cast(f32, 1.5)` instead, which is modelled).
            E::FloatLit { value, .. } => match self.types.get(e).and_then(Ty::of) {
                Some(Ty::Float(t)) if t.bits == 64 && value.is_finite() => {
                    super::float_value(*value, t)
                }
                None if value.is_finite() => super::float_value(*value, FloatTy::F64),
                _ => return Err("a float literal typed as a 32-bit float".into()),
            },
            E::Paren { inner, .. } => return self.expr(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Val(v)) => Expr::Var(v.clone()),
                Some(Binding::Opaque) => {
                    return Err(format!("`{}` has a type VIR does not model", name));
                }
                Some(Binding::Tag(..)) => {
                    return Err(format!(
                        "`{}` is an opt / res; VIR models only is_some / is_ok over it",
                        name
                    ));
                }
                Some(Binding::Slice(..)) => {
                    return Err(format!(
                        "`{}` is a slice; VIR models only its length, `{}.len`",
                        name, name
                    ));
                }
                Some(Binding::View(..)) => {
                    return Err(format!(
                        "`{}` is a vector; VIR models its length and elements, `{}.len` and \
                         `at({}, i)`",
                        name, name, name
                    ));
                }
                None => match self.ctx.and_then(|c| c.consts.get(name)) {
                    Some(k) => k.clone(),
                    // A unit variant of an enum with payloads: its tag.
                    None => match self.variant_named(name) {
                        Some((k, _)) => Expr::Int(k as i128, IntTy::TAG),
                        None => return Err(format!("`{}` is not a parameter or local", name)),
                    },
                },
            },
            // `is(e, E_V)` (RFC 0011): a test of `e`'s tag.
            E::IsVariant { value, variant, .. } => {
                let (k, n) = self
                    .variant_named(variant)
                    .ok_or("`is` on an enum VIR does not model")?;
                let t = self.expr(value)?;
                if t.ty() != Ty::Int(IntTy::TAG) {
                    return Err("`is` on a value VIR does not model as a tag".into());
                }
                super::tag_is(t, k, n)
            }
            E::Unary { op, operand, .. } => {
                let a = self.expr(operand)?;
                match (op, a.ty()) {
                    (UnaryOp::Not, Ty::Bool) => Expr::Not(Box::new(a)),
                    // A float negation flips the sign bit (RFC 0020).
                    (UnaryOp::Neg, Ty::Float(t)) => Expr::FNeg(Box::new(a), t),
                    (UnaryOp::Neg, Ty::Int(t)) if t.size => {
                        return Err("negating a `usize` wraps differently on each target".into());
                    }
                    // Negation is checked at the operand's type
                    // (`__builtin_sub_overflow(0, x, ..)` into an `iN` or,
                    // since 1.6, a `uN`: RFC 0033), and a narrow unsigned
                    // one in an `@overflow(wrap)` function converted back
                    // to it (#149): both by the type lowering infers.
                    (UnaryOp::Neg, Ty::Int(t))
                        if t.bits >= 32 || self.c_view(operand) == Some(Ty::Int(t)) =>
                    {
                        if self.wrap && !t.signed {
                            Expr::Wrap(ArithOp::Sub, Box::new(Expr::Int(0, t)), Box::new(a), t)
                        } else {
                            Expr::Neg(Box::new(a), t)
                        }
                    }
                    (UnaryOp::Neg, Ty::Int(_)) => {
                        return Err("the C negation would use a different type".into());
                    }
                    // `~x` (#163): the C converts a narrow result back to
                    // the type lowering infers for the operand.
                    (UnaryOp::BitNot, Ty::Int(t)) if self.c_view(operand) == Some(Ty::Int(t)) => {
                        Expr::BitNot(Box::new(a), t)
                    }
                    (UnaryOp::BitNot, Ty::Int(_)) => {
                        return Err("the C `~` would use a different type".into());
                    }
                    _ => return Err("unsupported unary operator".into()),
                }
            }
            E::Binary { op, lhs, rhs, .. } => self.binary(*op, lhs, rhs)?,
            E::Cast { ty, expr, .. } => {
                // A literal that fits the target type is that value.
                if let Some(v) = crate::typecheck::literal_value(expr)
                    && let Some(Ty::Int(to)) = Ty::of(ty)
                    && v >= to.min()
                    && v <= to.max()
                {
                    return int_lit(v, to);
                }
                let a = self.expr(expr)?;
                if let Some(c) = self.float_cast(a.clone(), ty)? {
                    c
                } else {
                    let (Ty::Int(from), Some(Ty::Int(to))) = (a.ty(), Ty::of(ty)) else {
                        return Err("only integer and float conversions are modelled".into());
                    };
                    // Conversions to unsigned are defined (mod 2^n); to signed
                    // only when the value always fits.
                    let fits = to.signed && to.bits > from.bits
                        || (to.signed == from.signed && to.bits >= from.bits);
                    if !to.signed || fits || crate::fault::active("lower-signed-narrowing-cast") {
                        Expr::Cast(Box::new(a), from, to)
                    } else if self.lifted.is_some() {
                        // In a body (#247): the value when it fits the target
                        // type, and an unknown one (implementation-defined in
                        // C) when it doesn't, so the cast no longer leaves the
                        // whole body unmodelled.
                        self.signed_narrowing(a, from, to, expr.span().start)?
                    } else {
                        // In a contract clause (since 1.6): the value, defined
                        // only when it fits, which a goal must show (the SMT
                        // encoding adds it). `@invariant(count <=
                        // cast(i64, pos))` is the common case: every length is
                        // at most `isize::MAX`, so it fits.
                        Expr::Cast(Box::new(a), from, to)
                    }
                }
            }
            // The float builtins of RFC 0020.
            E::FloatFn { op, value, .. } => {
                let a = self.expr(value)?;
                match (op, a.ty()) {
                    (ast::FloatFn::IsNan, Ty::Float(t)) => {
                        Expr::FTest(FTest::IsNan, Box::new(a), t)
                    }
                    (ast::FloatFn::IsFinite, Ty::Float(t)) => {
                        Expr::FTest(FTest::IsFinite, Box::new(a), t)
                    }
                    (ast::FloatFn::Signbit, Ty::Float(t)) => {
                        Expr::FTest(FTest::Signbit, Box::new(a), t)
                    }
                    _ => return Err("a float builtin on a value that is not a float".into()),
                }
            }
            // `bit_cast(T, x)` between integers of one width (RFC 0024): the
            // same bits, which is what a same-width `Cast` encodes.
            E::IntFn {
                op: ast::IntFn::BitCast(ty),
                args,
                ..
            } => {
                let a = self.expr(&args[0])?;
                match (a.ty(), Ty::of(ty)) {
                    (Ty::Int(from), Some(Ty::Int(to)))
                        if from.bits == to.bits && !from.size && !to.size =>
                    {
                        Expr::BitCast(Box::new(a), from, to)
                    }
                    // A float and its bits (RFC 0020).
                    (Ty::Float(t), Some(Ty::Int(to))) if to == t.bits_ty() => {
                        Expr::Bits(Box::new(a), t)
                    }
                    (Ty::Int(from), Some(Ty::Float(t))) if t.bits_ty() == from => {
                        Expr::FromBits(Box::new(a), t)
                    }
                    _ => {
                        return Err("a bit_cast between types of different sizes".into());
                    }
                }
            }
            // `mul_hi(a, b)` (RFC 0024): exact, from operations VIR has.
            E::IntFn {
                op: ast::IntFn::MulHi,
                args,
                ..
            } => {
                let mut a = self.expr(&args[0])?;
                let end = self.lifted.as_ref().map_or(0, Vec::len);
                let b = self.expr(&args[1])?;
                self.capture_before_writes(&mut a, end);
                match (a.ty(), b.ty()) {
                    (Ty::Int(t), Ty::Int(u)) if t == u && !t.signed && !t.size => mul_hi(a, b, t),
                    _ => {
                        return Err(
                            "mul_hi is modelled for two operands of one unsigned type".into()
                        );
                    }
                }
            }
            // `vec::len(v)` / `str::byte_count(s)` of a view (RFC 0017): its
            // length. No `@requires`, no trap: nothing to lift, so it is
            // modelled in a loop condition and after `&&` too.
            E::Call { callee, args, .. }
                if args.len() == 1
                    && self.view_of(&args[0]).is_some()
                    && self
                        .direct_prelude_name(callee)
                        .is_some_and(|c| is_len_reader(&c)) =>
            {
                Expr::Var(self.view_of(&args[0]).expect("a view").0)
            }
            // A call in a specification (RFC 0023), or in a function being
            // inlined into one: the callee's body, inlined.
            E::Call { callee, args, .. }
                if (self.lifted.is_none() || self.inline_mode)
                    && callee_name(callee).is_some_and(|n| self.lookup(&n).is_none()) =>
            {
                let name = callee_name(callee).expect("checked");
                let key = name.replace("::", "__");
                // A transparent function (#285) only inside another one
                // being inlined, never in a specification.
                let def = self.ctx.and_then(|c| c.inline.get(&key)).or_else(|| {
                    self.inline_mode
                        .then(|| self.transparent_def(&key))
                        .flatten()
                });
                match def {
                    Some(def) => self.inline_call(&name, &key, def, args)?,
                    None if self.lifted.is_some() => {
                        let v = self.call(e, None)?;
                        Expr::Var(v.ok_or("call result has no modelled type")?)
                    }
                    None => {
                        return Err(match self.ctx.and_then(|c| c.inline_why.get(&key)) {
                            Some(why) => format!("`{}` is not inlined: {}", name, why),
                            None => format!("a call to `{}` is not modelled here", name),
                        });
                    }
                }
            }
            call @ E::Call { .. } => {
                let v = self.call(call, None)?;
                Expr::Var(v.ok_or("call result has no modelled type")?)
            }
            E::At { base, index, span } => self.index_read(e, base, index, span)?,
            // A place behind a reference parameter (#271): its variable.
            E::Deref { .. } | E::Field { .. } if self.place_of(e).is_some() => {
                Expr::Var(self.place_of(e).expect("a place"))
            }
            // A container parameter's length (since 1.6, #245).
            E::Field { base, field, .. }
                if field == "len" && self.container_len_of(base).is_some() =>
            {
                Expr::Var(self.container_len_of(base).expect("checked"))
            }
            // A vector's or string's length (RFC 0017).
            E::Field { base, field, .. } if field == "len" && self.view_of(base).is_some() => {
                Expr::Var(self.view_of(base).expect("a view").0)
            }
            // A slice's length (#155).
            E::Field { base, field, .. }
                if field == "len"
                    && self.types.get(base).is_some_and(|t| {
                        is_slice(t)
                            || matches!(t, TypeExpr::Ref(i) | TypeExpr::Mref(i) if is_slice(i))
                    }) =>
            {
                match self.types.get(base) {
                    Some(t) if is_slice(t) => self.slice_len(base)?,
                    // Through a reference: whatever it is now.
                    _ => self.unknown_len(base)?,
                }
            }
            // A field of a struct read in a body: a fresh value of the
            // field's type each time. Fields are not tracked (a store
            // through a field changes no modelled variable), so nothing is
            // known about the value, but the body around it is modelled:
            // `let d = seq - deref(w).next;` no longer leaves it unmodelled.
            E::Field { base, .. }
                if self.lifted.is_some() && (self.is_place(base) || self.struct_call(base)) =>
            {
                let ty = self
                    .types
                    .get(e)
                    .and_then(Ty::of)
                    .ok_or("a struct field of a type VIR does not model")?;
                let mut stmts = Vec::new();
                // A temporary's field is unknown, but the call still
                // checks its arguments and can mutate borrowed state.
                if self.struct_call(base) {
                    self.call(strip_parens(base), None)?;
                }
                let v = self.havoc(ty, e.span().start, &mut stmts);
                // The `.len` of a vector or deque is still a length.
                let container = |t: &TypeExpr| match t {
                    TypeExpr::Ref(i) | TypeExpr::Mref(i) => {
                        has_len_field(i, self.ctx.map(|c| &c.prelude))
                    }
                    other => has_len_field(other, self.ctx.map(|c| &c.prelude)),
                };
                if let E::Field { base: b, field, .. } = e
                    && field == "len"
                    && v.ty == Ty::Int(IntTy::USIZE)
                    && self.types.get(strip_parens(b)).is_some_and(container)
                {
                    stmts.push(Stmt::Assume(len_fits_isize(&v)));
                }
                self.lifted.as_mut().expect("lifting").extend(stmts);
                Expr::Var(v)
            }
            // is_some(e) / is_ok(e) and their negations (#137).
            E::Is { tag, value, .. } => {
                let t = self.tag(value)?;
                if tag.is_positive() {
                    t
                } else {
                    Expr::Not(Box::new(t))
                }
            }
            // unwrap_or(e, d): both are evaluated, left to right; the
            // value is `e`'s payload when its variant is `some` / `ok`, else
            // `d` (#285). When VIR doesn't know the payload, an unknown
            // value (#137).
            E::UnwrapOr { value, default, .. } => {
                let ty = self
                    .types
                    .get(e)
                    .and_then(|t| self.ty_of(t))
                    .ok_or("unwrap_or of a type VIR does not model")?;
                let (mut t, mut payload) = self.tagged(value)?;
                let end = self.lifted.as_ref().map_or(0, Vec::len);
                let d = match payload {
                    Some(_) => self.try_expr(default).filter(|d| d.ty() == ty),
                    None => None,
                };
                self.capture_before_writes(&mut t, end);
                if let Some(p) = &mut payload {
                    self.capture_before_writes(p, end);
                }
                match (payload, d) {
                    (Some(p), Some(d)) if p.ty() == ty => {
                        // In a body, `d` is evaluated whatever the variant:
                        // a temporary keeps its traps unconditional.
                        let d = match (&d, self.lifted.as_mut()) {
                            (Expr::Var(_) | Expr::Int(..) | Expr::Bool(_), _) | (_, None) => d,
                            (_, Some(lifted)) => {
                                let tmp = Var {
                                    name: format!("l.{}.unwrap_or", self.next_id),
                                    ty,
                                };
                                self.next_id += 1;
                                lifted.push(Stmt::Assign {
                                    var: tmp.clone(),
                                    value: d,
                                });
                                Expr::Var(tmp)
                            }
                        };
                        if crate::fault::active("lower-unwrap-or-ignores-variant") {
                            p
                        } else {
                            Expr::Ite {
                                cond: Box::new(t),
                                then_: Box::new(p),
                                else_: Box::new(d),
                            }
                        }
                    }
                    _ => {
                        if self.lifted.is_none() {
                            return Err(
                                "unwrap_or is modelled in a contract clause only when the \
                                 payload's type is an integer or `bool`"
                                    .into(),
                            );
                        }
                        self.payload(default)?;
                        let mut stmts = Vec::new();
                        let v = self.havoc(ty, e.span().start, &mut stmts);
                        self.lifted.as_mut().expect("lifting").extend(stmts);
                        Expr::Var(v)
                    }
                }
            }
            // `forall(i in lo..hi, p)` / `exists(..)` (RFC 0012), in a
            // specification only (the resolver refuses it anywhere else).
            E::Quant {
                kind,
                var,
                lo,
                hi,
                body,
                ..
            } => {
                if self.lifted.is_some() {
                    return Err("a quantifier is only modelled in a specification".into());
                }
                let l = self.expr(lo)?;
                let h = self.expr(hi)?;
                let Ty::Int(t) = l.ty() else {
                    return Err("the range of a quantifier is not an integer".into());
                };
                if h.ty() != l.ty() {
                    return Err("the bounds of a quantifier have different types".into());
                }
                let v = Var {
                    name: format!("q.{}.{}", self.next_id, super::sanitize(var)),
                    ty: Ty::Int(t),
                };
                self.next_id += 1;
                self.scopes.push(HashMap::new());
                self.bind(var, Binding::Val(v.clone()));
                let b = self.expr(body);
                self.scopes.pop();
                let b = b?;
                if b.ty() != Ty::Bool {
                    return Err("the condition of a quantifier is not a bool".into());
                }
                Expr::Quant {
                    all: *kind == ast::QuantKind::Forall,
                    var: v,
                    lo: Box::new(l),
                    hi: Box::new(h),
                    body: Box::new(b),
                }
            }
            other => return Err(not_modelled(other, self.lifted.is_none())),
        };
        // Cross-check against the typechecker.
        if let Some(t) = self.types.get(e)
            && self.ty_of(t) != Some(lowered.ty())
        {
            return Err("type disagrees with the typechecker".into());
        }
        // The C checks this operation (#63, #163; a float conversion to an
        // integer since 1.6, RFC 0020): a goal here.
        if let E::Binary { span, .. } | E::Unary { span, .. } | E::Cast { span, .. } = e
            && let Some(kind) = checked_op(&lowered)
            && !(kind == SiteKind::Shift && shift_unchecked(e, &lowered))
        {
            self.place_check(kind, span, CheckGoal::Op(lowered.clone()));
        }
        Ok(lowered)
    }

    /// Place the safety check of the operation at `span` before the
    /// statement being lowered, when calls are being lifted (a body, not a
    /// clause) and the span names a single operation.
    fn place_check(&mut self, kind: SiteKind, span: &ast::Span, goal: CheckGoal) {
        if span.start >= span.end || self.op_spans.get(span) != Some(&1) {
            return;
        }
        if let Some(lifted) = self.lifted.as_mut() {
            lifted.push(Stmt::Check {
                site: Site {
                    kind,
                    span: span.clone(),
                },
                goal,
            });
        }
    }

    /// `at(base, index)` as a value (#88): any value of the element type,
    /// after a bounds check when the length is known (an array, or a
    /// slice bound once to a byte literal). Two reads of the same element
    /// are not known to agree, so a model of a body with a read is only
    /// inconclusive.
    fn index_read(
        &mut self,
        e: &ast::Expr,
        base: &ast::Expr,
        index: &ast::Expr,
        span: &ast::Span,
    ) -> Result<Expr, String> {
        let ty = self
            .types
            .get(e)
            .and_then(Ty::of)
            .ok_or("the element type is not modelled")?;
        // The elements of a slice VIR models (RFC 0012) are read in a
        // clause too; any other element only in a body, as an unknown.
        let tracked = self.tracked_elems(base).or_else(|| {
            self.view_of(base)
                .and_then(|(len, elems)| elems.map(|e| (len, e)))
        });
        if self.lifted.is_none() && tracked.is_none() {
            return Err(
                "an index read is not modelled here: a specification reads the elements of a \
                 slice parameter, local or `result` of an integer type (RFC 0012)"
                    .into(),
            );
        }
        if !self.inert(base) {
            return Err("the indexed value is not modelled".into());
        }
        // `cast(usize, i)` is in range iff `i` is, on every target: `i`
        // is at most 64 bits and an array is shorter than 2^32.
        let inner = match strip_parens(index) {
            ast::Expr::Cast {
                ty: TypeExpr::Primitive(ast::PrimitiveType::Usize),
                expr,
                ..
            } => expr.as_ref(),
            other => other,
        };
        let lowered = match self.expr(inner) {
            Ok(i) if matches!(i.ty(), Ty::Int(_)) => Some(i),
            _ if self.inert(index) => None,
            _ => return Err("the index is not modelled".into()),
        };
        self.place_bounds(base, lowered.clone(), span);
        if let (Some((len, elems)), Some(index)) = (tracked, lowered)
            && Ty::Int(elems_ty(&elems)) == ty
        {
            return Ok(Expr::Select {
                arr: Box::new(Expr::Var(elems.clone())),
                index: Box::new(index),
                len: Box::new(Expr::Var(len)),
                elem: elems_ty(&elems),
            });
        }
        if self.lifted.is_none() {
            return Err("the index is not modelled".into());
        }
        let var = self.fresh("elem", ty);
        let at = span.start;
        self.lifted.as_mut().expect("lifting").push(Stmt::Call {
            // An empty span: never the span of a real call site.
            site: at..at,
            callee: "<index read>".to_string(),
            args: Vec::new(),
            elems: Vec::new(),
            dest: Some(var.clone()),
        });
        self.abstracted.get_or_insert_with(|| {
            "an array element read is modelled as any value of its type, so a model may \
             give two reads of one element different values"
                .to_string()
        });
        Ok(Expr::Var(var))
    }

    /// The bounds check of `at(base, ..)` at `span`, with the index
    /// `index` as VIR lowered it: an obligation when the length is known,
    /// else (for a slice or an array, which the C checks) a check that is
    /// listed but never proven (#168).
    fn place_bounds(&mut self, base: &ast::Expr, index: Option<Expr>, span: &ast::Span) {
        match (index, self.known_len(base)) {
            (Some(index), Some((len, of))) => self.place_check(
                SiteKind::Bounds,
                span,
                CheckGoal::InRange { index, len, of },
            ),
            (index, known) => {
                if !matches!(
                    self.types.get(base),
                    Some(TypeExpr::Slice(_) | TypeExpr::Arr(..))
                ) {
                    return;
                }
                let why = if known.is_none() {
                    "the length of this slice is not known here: the verifier knows the length \
                     of a slice named by a parameter, a local or a constant (`s.len`, #155)"
                } else {
                    debug_assert!(index.is_none());
                    "the index is not modelled"
                };
                self.place_check(SiteKind::Bounds, span, CheckGoal::Unproven(why.into()));
            }
        }
    }

    /// The length of the array or slice `base`, if VIR knows it, as a
    /// `usize`, with what lowering to C must see to remove its bounds
    /// check: `len N` for an array, `slice s` for the slice named `s`
    /// (a local, a parameter or a constant; #155), `bytes N` for a literal.
    fn known_len(&self, base: &ast::Expr) -> Option<(Expr, String)> {
        if let ast::Expr::Bytes { value, .. } = strip_parens(base) {
            let n = u32::try_from(value.len()).ok()?;
            return Some((
                int_lit(i128::from(n), IntTy::USIZE).ok()?,
                format!("bytes {n}"),
            ));
        }
        if let ast::Expr::Ident { name, .. } = strip_parens(base) {
            match self.lookup(name) {
                Some(Binding::Slice(v, _)) => {
                    return Some((Expr::Var(v.clone()), format!("slice {}", name)));
                }
                Some(Binding::View(v, _)) => {
                    return Some((Expr::Var(v.clone()), format!("view {}", name)));
                }
                None => {
                    if let Some(n) = self.ctx.and_then(|c| c.slice_consts.get(name)) {
                        return Some((int_lit(*n, IntTy::USIZE).ok()?, format!("slice {}", name)));
                    }
                }
                _ => {}
            }
        }
        match self.types.get(base)? {
            TypeExpr::Arr(_, n) => {
                let n = self.const_int(n)?;
                if !(0..=u32::MAX as i128).contains(&n) {
                    return None;
                }
                Some((int_lit(n, IntTy::USIZE).ok()?, format!("len {}", n)))
            }
            _ => None,
        }
    }

    /// The length of the slice `e` (#155), lifting any calls into
    /// `self.lifted`: a slice variable's or constant's length, a byte
    /// literal's, a call's result (whose length its `@ensures` may
    /// constrain), or else, for any other inert slice expression in a
    /// body, an unknown length.
    fn slice_len(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        use ast::Expr as E;
        match e {
            E::Paren { inner, .. } => self.slice_len(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Slice(v, _)) => Ok(Expr::Var(v.clone())),
                Some(_) => Err(format!("`{}` is not a modelled slice", name)),
                None => match self.ctx.and_then(|c| c.slice_consts.get(name)) {
                    Some(n) => int_lit(*n, IntTy::USIZE),
                    None => self.unknown_len(e),
                },
            },
            E::Bytes { value, .. } => int_lit(value.len() as i128, IntTy::USIZE),
            // `at(s, lo..hi)` (RFC 0022): after its check, `hi - lo`.
            E::SubSlice { base, lo, hi, span } => self.sub_slice_len(base, lo, hi, span),
            call @ E::Call { .. } => {
                let v = self.call(call, None)?;
                let v = v.ok_or("call result has no modelled type")?;
                if v.ty != Ty::Int(IntTy::USIZE) {
                    return Err("call result is not a slice".into());
                }
                Ok(Expr::Var(v))
            }
            _ => self.unknown_len(e),
        }
    }

    /// The length of `at(base, lo..hi)`: its check `lo <= hi <= len` is
    /// placed (an obligation when VIR knows `len` and the bounds, else a
    /// check it can't state), then the length is `hi - lo`, or unknown.
    fn sub_slice_len(
        &mut self,
        base: &ast::Expr,
        lo: &ast::Expr,
        hi: &ast::Expr,
        span: &ast::Span,
    ) -> Result<Expr, String> {
        let whole = ast::Expr::SubSlice {
            base: Box::new(base.clone()),
            lo: Box::new(lo.clone()),
            hi: Box::new(hi.clone()),
            span: span.clone(),
        };
        if self.lifted.is_none() {
            return Err("a sub-slice is not modelled here".into());
        }
        let bounds = if self.inert(base) {
            let lower = self.expr(lo);
            let end = self.lifted.as_ref().expect("lifting").len();
            match (lower, self.expr(hi)) {
                (Ok(mut l), Ok(h))
                    if l.ty() == Ty::Int(IntTy::USIZE) && h.ty() == Ty::Int(IntTy::USIZE) =>
                {
                    self.capture_before_writes(&mut l, end);
                    Some((l, h))
                }
                _ => None,
            }
        } else {
            None
        };
        // A sub-slice of a slice the verifier tracks reads its length.
        let len = match self.known_len(base) {
            Some(k) => Some(k),
            None => match self.types.get(base) {
                Some(t) if is_slice(t) && self.inert(base) => {
                    let n = self.slice_len(base)?;
                    Some((n, String::new()))
                }
                _ => None,
            },
        };
        match (bounds, len) {
            (Some((l, h)), Some((n, of))) if !of.is_empty() => {
                self.place_check(
                    SiteKind::Bounds,
                    span,
                    CheckGoal::SubRange {
                        lo: l.clone(),
                        hi: h.clone(),
                        len: n,
                        of,
                    },
                );
                // `lo <= hi` is the check just placed: never overflows.
                Ok(Expr::Arith(
                    ArithOp::Sub,
                    Box::new(h),
                    Box::new(l),
                    IntTy::USIZE,
                ))
            }
            (bounds, _) => {
                let why = if bounds.is_none() {
                    "the bounds of this sub-slice are not modelled"
                } else {
                    "the length of this slice is not known here: the verifier knows the length \
                     of a slice named by a parameter, a local or a constant (`s.len`, #155)"
                };
                self.place_check(SiteKind::Bounds, span, CheckGoal::Unproven(why.into()));
                self.unknown_len(&whole)
            }
        }
    }

    /// An unknown length for the slice `e`, read where `e` is evaluated: a
    /// fresh `usize` (in a body only, and only for an inert `e`).
    fn unknown_len(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        if self.lifted.is_none() {
            return Err("this slice's length is not modelled here".into());
        }
        if !self.inert(e) {
            return Err("this slice expression is not modelled".into());
        }
        let mut stmts = Vec::new();
        // The length of a slice read from a table is unknown, but the
        // lookup itself still has to be in bounds before we get a slice.
        // SubSlice already places its own check before falling back here.
        // Visiting it again would recursively lower the same expression.
        if matches!(strip_parens(e), ast::Expr::At { .. }) {
            self.index_checks(e, &mut stmts);
        }
        let v = self.havoc(Ty::Int(IntTy::USIZE), e.span().start, &mut stmts);
        self.lifted.as_mut().expect("lifting").extend(stmts);
        Ok(Expr::Var(v))
    }

    /// [`Self::slice_len`] as a value: calls lifted into `out` first.
    fn slice_value(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<Expr, String> {
        let saved = self.lifted.replace(Vec::new());
        let r = self.slice_len(e);
        let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        out.extend(lifted);
        r
    }

    /// A store through an index, a pointer or a field: `at(a, i) = v`,
    /// `deref(p) = v`, `x.f = v`. It changes no modelled variable: they
    /// are scalars (and slice lengths) whose address is never taken in a
    /// modelled body, and element reads are unknown values anyway. The C
    /// evaluates the target (an index's bounds check included), then the
    /// value.
    fn store(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        out: &mut Vec<Stmt>,
    ) -> Result<(), String> {
        // A body being inlined (a transparent procedure, #285) is a value
        // only if every store goes to a place it tracks: one that changes no
        // VIR variable would read as "left alone".
        if self.inline_mode {
            return Err("it stores to memory VIR does not track".into());
        }
        match strip_parens(lhs) {
            ast::Expr::At { base, index, span } => {
                if !self.inert(base) {
                    return Err("the indexed value of a store is not modelled".into());
                }
                let inner = match strip_parens(index) {
                    ast::Expr::Cast {
                        ty: TypeExpr::Primitive(ast::PrimitiveType::Usize),
                        expr,
                        ..
                    } => expr.as_ref(),
                    other => other,
                };
                let saved = self.lifted.replace(Vec::new());
                let lowered = self.expr(inner);
                let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                let index = match lowered {
                    Ok(i) if matches!(i.ty(), Ty::Int(_)) => {
                        out.extend(lifted);
                        Some(i)
                    }
                    _ if self.inert(index) => None,
                    _ => return Err("the index of a store is not modelled".into()),
                };
                let saved = self.lifted.replace(Vec::new());
                self.place_bounds(base, index.clone(), span);
                let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                out.extend(lifted);
                // A store into a slice whose elements VIR models (RFC 0012):
                // the C evaluates the value after the target, then stores.
                if let (Some((len, elems)), Some(mut index)) = (self.tracked_elems(base), index) {
                    let t = elems_ty(&elems);
                    let saved = self.lifted.replace(Vec::new());
                    let value = self.expr(rhs);
                    // Bounds were checked on the original index. Use that
                    // same value for the store even if the RHS rewrites it.
                    self.capture_before_writes(&mut index, 0);
                    let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                    match value {
                        Ok(value) if value.ty() == Ty::Int(t) => {
                            out.extend(lifted);
                            out.push(Stmt::Assign {
                                var: elems.clone(),
                                value: Expr::Store {
                                    arr: Box::new(Expr::Var(elems.clone())),
                                    index: Box::new(index),
                                    len: Box::new(Expr::Var(len)),
                                    value: Box::new(value),
                                    elem: t,
                                },
                            });
                            // Any other slice may share these elements.
                            if !crate::fault::active("lower-store-keeps-aliases") {
                                self.havoc_elems(Some(&elems.name), span.start, out);
                            }
                            return Ok(());
                        }
                        _ => {
                            self.effect(rhs, out)?;
                            self.havoc_elems(None, span.start, out);
                            return Ok(());
                        }
                    }
                }
            }
            target => {
                if !self.inert(target) {
                    return Err("the target of a store is not modelled".into());
                }
            }
        }
        self.effect(rhs, out)?;
        // A store through a pointer, a field or an untracked element may
        // write into the elements of any slice (RFC 0012).
        let at = lhs.span().start;
        self.havoc_elems(None, at, out);
        // A store through a pointer may replace a container (#245).
        self.havoc_lens(at, out);
        let pseudo = ast::Expr::AddrM {
            operand: Box::new(strip_parens(lhs).clone()),
            span: 0..0,
        };
        if !crate::fault::active("lower-place-stores-kept") {
            for v in self.places_lent(&pseudo) {
                out.push(Stmt::Call {
                    site: at..at,
                    callee: "<stored over>".to_string(),
                    args: Vec::new(),
                    elems: Vec::new(),
                    dest: Some(v),
                });
            }
        }
        Ok(())
    }

    /// The view (length, and elements when modelled) that `e` reads, when
    /// it names a vector or string parameter VIR models (RFC 0017): `v`,
    /// `deref(v)`, `addr(deref(v))`, and a `Str`'s `s.data`.
    fn view_of(&self, e: &ast::Expr) -> Option<(Var, Option<Var>)> {
        match strip_parens(e) {
            // A tracked local `Vec` whose elements are tracked (#285).
            ast::Expr::Ident { name, .. }
                if self.local_elems.contains_key(name.as_str())
                    && self.local_lens.contains_key(name.as_str()) =>
            {
                Some((
                    self.local_lens[name.as_str()].clone(),
                    Some(self.local_elems[name.as_str()].clone()),
                ))
            }
            ast::Expr::Ident { name, .. } => match self.lookup(name)? {
                Binding::View(len, elems) => Some((len.clone(), elems.clone())),
                _ => None,
            },
            ast::Expr::Deref { operand, .. } | ast::Expr::Addr { operand, .. } => {
                self.view_of(operand)
            }
            ast::Expr::Field { base, field, .. }
                if field == "data"
                    && self.types.get(base).is_some_and(|t| {
                        matches!(
                            t,
                            TypeExpr::Named(n) if n == ast::STR_TYPE
                        ) || matches!(
                            t,
                            TypeExpr::Ref(i) | TypeExpr::Mref(i)
                                if matches!(i.as_ref(), TypeExpr::Named(n) if n == ast::STR_TYPE)
                        )
                    }) =>
            {
                self.view_of(base)
            }
            _ => None,
        }
    }

    /// The length and elements of `base` when it names a slice whose
    /// elements VIR models (RFC 0012).
    fn tracked_elems(&self, base: &ast::Expr) -> Option<(Var, Var)> {
        if let ast::Expr::Ident { name, .. } = strip_parens(base)
            && let Some(Binding::Slice(len, Some(elems))) = self.lookup(name)
        {
            return Some((len.clone(), elems.clone()));
        }
        None
    }

    /// The elements of every slice in scope whose elements VIR models.
    fn elems_in_scope(&self) -> Vec<Var> {
        let mut out: Vec<Var> = Vec::new();
        for scope in &self.scopes {
            for b in scope.values() {
                if let Binding::Slice(_, Some(e)) = b
                    && !out.iter().any(|o| o.name == e.name)
                {
                    out.push(e.clone());
                }
            }
        }
        // Scopes are hash maps: a fixed order keeps the VC deterministic.
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Forget the elements of every slice in scope but `keep` (RFC 0012):
    /// memory was written through something that may alias them. Each
    /// becomes an unknown value, introduced by a call-like havoc at `at`.
    fn havoc_elems(&mut self, keep: Option<&str>, at: usize, out: &mut Vec<Stmt>) {
        for e in self.elems_in_scope() {
            if Some(e.name.as_str()) == keep {
                continue;
            }
            out.push(Stmt::Call {
                site: at..at,
                callee: "<memory write>".to_string(),
                args: Vec::new(),
                elems: Vec::new(),
                dest: Some(e),
            });
        }
    }

    /// Give `var` the elements of the slice `e` that is being assigned or
    /// returned (RFC 0012): a modelled slice variable's (the two then share
    /// them), those of the result of the call just lifted for `e`, or else
    /// unknown ones.
    fn assign_elems(&mut self, var: &Var, e: &ast::Expr, t: IntTy, out: &mut Vec<Stmt>) {
        let known = match strip_parens(e) {
            ast::Expr::Ident { .. } => self.tracked_elems(e).map(|(_, v)| v),
            ast::Expr::Call { .. } => self.call_elems.take(),
            _ => None,
        };
        match known.filter(|v| v.ty == Ty::Elems(t)) {
            Some(v) => out.push(Stmt::Assign {
                var: var.clone(),
                value: Expr::Var(v),
            }),
            // Unknown: a havoc of `var` itself.
            None => {
                let at = e.span().start;
                out.push(Stmt::Call {
                    site: at..at,
                    callee: "<unknown value>".to_string(),
                    args: Vec::new(),
                    elems: Vec::new(),
                    dest: Some(var.clone()),
                });
            }
        }
    }

    /// An integer constant expression's value: literals and literal
    /// constants.
    fn const_int(&self, e: &ast::ConstExpr) -> Option<i128> {
        match e {
            ast::ConstExpr::IntLit(v) => Some(*v),
            ast::ConstExpr::Paren(inner) => self.const_int(inner),
            ast::ConstExpr::Ident(name) => match self.ctx?.consts.get(name)? {
                Expr::Int(v, _) => Some(*v),
                _ => None,
            },
            _ => None,
        }
    }

    /// `cast(ty, a)` when a float is involved (RFC 0020), `None` when
    /// both sides are integers (or not modelled). A conversion of a float
    /// to `usize` is checked against the target's width, which is not
    /// modelled.
    fn float_cast(&self, a: Expr, ty: &TypeExpr) -> Result<Option<Expr>, String> {
        let from = a.ty();
        let Some(to) = Ty::of(ty) else {
            return Ok(None);
        };
        Ok(match (from, to) {
            (Ty::Float(_), Ty::Float(_)) | (Ty::Int(_), Ty::Float(_)) => {
                Some(Expr::FCast(Box::new(a), from, to))
            }
            (Ty::Float(_), Ty::Int(t)) if t.size => {
                return Err("a float converted to a `usize` (its range differs by target)".into());
            }
            (Ty::Float(_), Ty::Int(_)) => Some(Expr::FCast(Box::new(a), from, to)),
            (Ty::Float(_), _) | (_, Ty::Float(_)) => {
                return Err("this float conversion is not modelled".into());
            }
            _ => None,
        })
    }

    // A VIR expression reads its variables when its enclosing statement
    // executes. If a later operand overwrites one, save the earlier value
    // just after its own effects, before lifting the later operand's calls.
    fn capture_before_writes(&mut self, value: &mut Expr, end: usize) {
        let Some(stmts) = &self.lifted else { return };
        if stmts.len() == end {
            return;
        }
        let mut writes = Vec::new();
        assigned_vars(&stmts[end..], &mut writes);
        if writes.iter().any(|v| super::vc::mentions(value, &v.name)) {
            let tmp = self.fresh("operand", value.ty());
            let old = std::mem::replace(value, Expr::Var(tmp.clone()));
            self.lifted.as_mut().expect("lifting").insert(
                end,
                Stmt::Assign {
                    var: tmp,
                    value: old,
                },
            );
        }
    }

    fn binary(&mut self, op: BinOp, lhs: &ast::Expr, rhs: &ast::Expr) -> Result<Expr, String> {
        let mut l = self.expr(lhs)?;
        let end = self.lifted.as_ref().map_or(0, Vec::len);
        let r = match op {
            // In a body, the right operand's calls and safety checks run
            // only when the left one doesn't decide the result, as in C:
            // `tmp := l; if l { <rhs>; tmp := r }` for `&&` (`if !l` for
            // `||`). So `(i < n) && (vec::get(v, i) == x)` is modelled,
            // and `(d != 0) && ((x / d) > k)` proves its division.
            BinOp::And | BinOp::Or if self.lifted.is_some() && l.ty() == Ty::Bool => {
                let saved = self.lifted.replace(Vec::new());
                let r = self.expr(rhs);
                let pre = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                let r = r?;
                if pre.is_empty() {
                    self.lifted.as_mut().expect("lifting").extend(pre);
                    r
                } else {
                    if r.ty() != Ty::Bool {
                        return Err("operands of different types".into());
                    }
                    let tmp = self.fresh(if op == BinOp::And { "and" } else { "or" }, Ty::Bool);
                    let guard = if op == BinOp::And {
                        l.clone()
                    } else {
                        Expr::Not(Box::new(l.clone()))
                    };
                    let mut then_ = pre;
                    then_.push(Stmt::Assign {
                        var: tmp.clone(),
                        value: r,
                    });
                    let lifted = self.lifted.as_mut().expect("lifting");
                    lifted.push(Stmt::Assign {
                        var: tmp.clone(),
                        value: l,
                    });
                    lifted.push(Stmt::If {
                        cond: guard,
                        then_,
                        else_: Vec::new(),
                    });
                    return Ok(Expr::Var(tmp));
                }
            }
            BinOp::And | BinOp::Or => {
                self.short_circuit += 1;
                let r = self.expr(rhs);
                self.short_circuit -= 1;
                r?
            }
            _ => {
                let r = self.expr(rhs)?;
                self.capture_before_writes(&mut l, end);
                r
            }
        };
        if l.ty() != r.ty() {
            return Err("operands of different types".into());
        }
        let cmp = |c| Ok(Expr::Cmp(c, Box::new(l.clone()), Box::new(r.clone())));
        let arith = |a: ArithOp| -> Result<Expr, String> {
            if let Ty::Float(t) = l.ty() {
                // Float arithmetic (RFC 0020) never overflows; only `/`
                // has a check, a zero divisor's, which lowering to C
                // decides from the type it infers for the left operand:
                // refused where that is not the checker's type.
                return match a {
                    ArithOp::Rem => Err("`%` on floats".into()),
                    ArithOp::Div if self.c_view(lhs) != Some(Ty::Float(t)) => {
                        Err("the C division would use a different type".into())
                    }
                    _ => Ok(Expr::FArith(a, Box::new(l.clone()), Box::new(r.clone()), t)),
                };
            }
            let Ty::Int(t) = l.ty() else {
                return Err("arithmetic on bool".into());
            };
            // Lowering to C checks the operation, and converts a narrow
            // result back to its width (#149), at the type it infers.
            if self.c_view(lhs) != Some(Ty::Int(t))
                && !crate::fault::active("lower-narrow-cview-ignored")
            {
                return Err("the C overflow check would use a different type".into());
            }
            // `@overflow(wrap)` (RFC 0033): unsigned `+ - *` wrap.
            if self.wrap && !t.signed && matches!(a, ArithOp::Add | ArithOp::Sub | ArithOp::Mul) {
                return Ok(Expr::Wrap(a, Box::new(l.clone()), Box::new(r.clone()), t));
            }
            Ok(Expr::Arith(a, Box::new(l.clone()), Box::new(r.clone()), t))
        };
        match op {
            BinOp::Add => arith(ArithOp::Add),
            BinOp::Sub => arith(ArithOp::Sub),
            BinOp::Mul => arith(ArithOp::Mul),
            BinOp::Div => arith(ArithOp::Div),
            BinOp::Rem => arith(ArithOp::Rem),
            BinOp::Eq => cmp(CmpOp::Eq),
            BinOp::Ne => cmp(CmpOp::Ne),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge if l.ty() == Ty::Bool => {
                Err("ordering on bool".into())
            }
            BinOp::Lt => cmp(CmpOp::Lt),
            BinOp::Le => cmp(CmpOp::Le),
            BinOp::Gt => cmp(CmpOp::Gt),
            BinOp::Ge => cmp(CmpOp::Ge),
            BinOp::And | BinOp::Or if l.ty() == Ty::Bool => Ok(if op == BinOp::And {
                Expr::And(Box::new(l), Box::new(r))
            } else {
                Expr::Or(Box::new(l), Box::new(r))
            }),
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                let Ty::Int(t) = l.ty() else {
                    return Err("a bitwise operator on bool".into());
                };
                let bit = match op {
                    BinOp::BitAnd => BitOp::And,
                    BinOp::BitOr => BitOp::Or,
                    BinOp::BitXor => BitOp::Xor,
                    BinOp::Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                // A shift is checked, and a narrow `<<` converted back, at
                // the type lowering infers for the value (#163). `& | ^`
                // compute the exact result of their operands' values in
                // any type C promotes them to.
                if matches!(bit, BitOp::Shl | BitOp::Shr) && self.c_view(lhs) != Some(Ty::Int(t)) {
                    return Err("the C shift check would use a different type".into());
                }
                Ok(Expr::Bit(bit, Box::new(l), Box::new(r), t))
            }
            _ => Err("this operator is not modelled".into()),
        }
    }
}

/// `clause` (over the callee's parameters and `result`) with each
/// parameter replaced by its argument variable, the elements of a slice
/// parameter by those of the argument (`elems`, read after the call: RFC
/// 0012), `result` by `dest` and the elements of a slice `result` by
/// `dest_elems`. `None` when it reads a parameter whose argument isn't
/// modelled, or a result that isn't.
fn instantiate_ensures(
    ens: &super::CalleeEnsures,
    clause: &Expr,
    args: &[Option<Expr>],
    elems: &[Option<Expr>],
    dest: Option<&Var>,
    dest_elems: Option<&Var>,
    dest_payload: Option<&Var>,
) -> Option<Expr> {
    let mut out = clause.clone();
    // Parameters first: the argument temporaries are fresh locals, while
    // `dest` may itself be a variable named like a callee parameter.
    for p in &ens.params {
        if !super::vc::mentions(&out, &p.var.name) {
            continue;
        }
        match super::arg_for(&p.var, p.index, args, elems) {
            Some(arg @ Expr::Var(v)) if v.ty == p.var.ty => {
                out = super::subst_var(&out, &p.var.name, arg);
            }
            _ => return None,
        }
    }
    if let Some(r) = &ens.result
        && super::vc::mentions(&out, &r.name)
    {
        let d = dest.filter(|d| d.ty == r.ty)?;
        out = super::subst_var(&out, &r.name, &Expr::Var(d.clone()));
    }
    if let Some(r) = &ens.result_elems
        && super::vc::mentions(&out, &r.name)
    {
        let d = dest_elems.filter(|d| d.ty == r.ty)?;
        out = super::subst_var(&out, &r.name, &Expr::Var(d.clone()));
    }
    // The payload of an `opt` / `res` result (#285).
    if let Some(r) = &ens.result_payload
        && super::vc::mentions(&out, &r.name)
    {
        let d = dest_payload.filter(|d| d.ty == r.ty)?;
        out = super::subst_var(&out, &r.name, &Expr::Var(d.clone()));
    }
    Some(out)
}

/// The clauses of `f`'s `@ensures` that a caller may assume after a
/// direct call returns (#87), provided each is proven or checked at every
/// `return` of `f` (the caller decides that from `f`'s level). A clause
/// qualifies when `f` never changes its parameters (the clause reads
/// their values at the `return`), `f` returns a value (a void function's
/// runtime check doesn't run when it falls off the end), `f` is neither
/// generic nor `unsafe`, and the clause has no operation that could be
/// undefined (a negation of `MIN` in it would become a proof obligation
/// at every call), except a narrowing conversion to a signed type (since
/// 1.6): a clause proven at the `return` showed the value fits, and one
/// checked there was checked with the conversion gcc and clang define
/// (it wraps), which is how VIR evaluates it.
pub fn callee_ensures(f: &FnDecl, vir: &Function) -> Option<super::CalleeEnsures> {
    // A `void` function's `@ensures` say something only about the places
    // behind its reference parameters (#271).
    let about_places = vir.ensures.iter().any(|c| {
        c.as_ref().is_ok_and(|c| {
            vir.params.iter().any(|p| {
                p.var.name.contains(super::PLACE_MARK) && super::vc::mentions(c, &p.var.name)
            })
        })
    });
    if !f.generics.is_empty()
        || f.is_unsafe
        || !(vir.returns_value || about_places)
        || (!vir.params_stable && !crate::fault::active("lower-callee-ensures-unstable"))
    {
        return None;
    }
    let clauses: Vec<(usize, Expr)> = vir
        .ensures
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let c = c.as_ref().ok()?;
            let mut enc = crate::discharge::bv::Encoder::new();
            // Over the parameters' entry values and `result` only (a
            // tracked `mref` length is a body variable).
            let free_ok = free_vars(c).iter().all(|v| {
                vir.params.iter().any(|p| p.var.name == *v)
                    || vir.result.as_ref().is_some_and(|r| r.name == *v)
                    || vir.result_elems.as_ref().is_some_and(|r| r.name == *v)
                    || vir.result_payload.as_ref().is_some_and(|r| r.name == *v)
            });
            (free_ok && enc.encode(c).is_ok() && enc.ub.len() == enc.ub_casts)
                .then(|| (i, c.clone()))
        })
        .collect();
    (!clauses.is_empty()).then(|| super::CalleeEnsures {
        params: vir.params.clone(),
        result: vir.result.clone(),
        result_elems: vir.result_elems.clone(),
        result_payload: vir.result_payload.clone(),
        clauses,
    })
}

/// The element type of a [`Ty::Elems`] variable.
fn elems_ty(v: &Var) -> IntTy {
    match v.ty {
        Ty::Elems(t) => t,
        // Only ever called on the elements of a slice.
        _ => IntTy::USIZE,
    }
}

/// The variable names `e` reads.
fn free_vars(e: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    fn go(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Var(v) => out.push(v.name.clone()),
            Expr::Int(..) | Expr::Bool(_) | Expr::Float(..) => {}
            Expr::Not(a)
            | Expr::Neg(a, _)
            | Expr::BitNot(a, _)
            | Expr::Cast(a, _, _)
            | Expr::BitCast(a, _, _)
            | Expr::FNeg(a, _)
            | Expr::FCast(a, _, _)
            | Expr::FTest(_, a, _)
            | Expr::Bits(a, _)
            | Expr::FromBits(a, _) => go(a, out),
            Expr::Arith(_, a, b, _)
            | Expr::Wrap(_, a, b, _)
            | Expr::FArith(_, a, b, _)
            | Expr::Bit(_, a, b, _)
            | Expr::Cmp(_, a, b)
            | Expr::And(a, b)
            | Expr::Or(a, b) => {
                go(a, out);
                go(b, out);
            }
            Expr::Select {
                arr, index, len, ..
            } => {
                go(arr, out);
                go(index, out);
                go(len, out);
            }
            Expr::Store {
                arr,
                index,
                len,
                value,
                ..
            } => {
                go(arr, out);
                go(index, out);
                go(len, out);
                go(value, out);
            }
            // The bound variable is not free.
            Expr::Quant {
                var, lo, hi, body, ..
            } => {
                go(lo, out);
                go(hi, out);
                let mut inner = Vec::new();
                go(body, &mut inner);
                out.extend(inner.into_iter().filter(|n| *n != var.name));
            }
            // An inlined call (RFC 0023): the `let`-bound variable is not
            // free in the body.
            Expr::Let { var, value, body } => {
                go(value, out);
                let mut inner = Vec::new();
                go(body, &mut inner);
                out.extend(inner.into_iter().filter(|n| *n != var.name));
            }
            Expr::Ite { cond, then_, else_ } => {
                go(cond, out);
                go(then_, out);
                go(else_, out);
            }
            Expr::Guard { cond, body } => {
                go(cond, out);
                go(body, out);
            }
        }
    }
    go(e, &mut out);
    out
}

/// The kind of runtime check the C performs for this operation, if any:
/// `+ - *` and negation overflow (signed, and since 1.6 unsigned: RFC
/// 0033; never a wrapping operation), and `/` `%` by zero; a float `/`
/// (outside the IEEE types) by zero, and a float conversion to an integer
/// that may not fit (RFC 0020).
fn checked_op(e: &Expr) -> Option<SiteKind> {
    match e {
        Expr::FArith(ArithOp::Div, _, _, t) if !t.ieee => Some(SiteKind::DivZero),
        Expr::FCast(_, Ty::Float(_), Ty::Int(_)) => Some(SiteKind::Overflow),
        Expr::Arith(ArithOp::Add | ArithOp::Sub | ArithOp::Mul, ..) => Some(SiteKind::Overflow),
        Expr::Arith(ArithOp::Div | ArithOp::Rem, ..) => Some(SiteKind::DivZero),
        Expr::Neg(..) => Some(SiteKind::Overflow),
        Expr::Bit(BitOp::Shl | BitOp::Shr, ..) => Some(SiteKind::Shift),
        _ => None,
    }
}

/// Does the C leave this shift unchecked? A literal count below 8 fits
/// every width, so lowering emits no count check for it, and only a signed
/// `<<` has an overflow check (`Lower::lower_shift`).
fn shift_unchecked(e: &ast::Expr, lowered: &Expr) -> bool {
    let ast::Expr::Binary { rhs, .. } = e else {
        return false;
    };
    let small =
        crate::typecheck::literal_value(strip_casts(rhs)).is_some_and(|n| (0..8).contains(&n));
    let overflow = matches!(lowered, Expr::Bit(BitOp::Shl, _, _, t) if t.signed);
    small && !overflow
}

/// `e` without parentheses and `cast(T, ..)` wrappers.
fn strip_casts(e: &ast::Expr) -> &ast::Expr {
    match e {
        ast::Expr::Paren { inner, .. } => strip_casts(inner),
        ast::Expr::Cast { expr, .. } => strip_casts(expr),
        other => other,
    }
}

/// The integer constant `v` of type `t`. A `usize` constant above
/// `2^32 - 1` has a different value on 32-bit targets, so it is refused.
fn int_lit(v: i128, t: IntTy) -> Result<Expr, String> {
    if v < t.min() || v > t.max() {
        return Err(format!("the literal {} does not fit {}", v, t.name()));
    }
    if t.size && v > IntTy::SIZE_MAX_ALL {
        return Err(
            "a `usize` literal above 2^32 - 1 differs between targets: compare in `u64` \
             (`cast(u64, n) <= 9223372036854775807`); every length is already known to be at \
             most `isize::MAX`"
                .into(),
        );
    }
    Ok(Expr::Int(v, t))
}

/// Why an expression VIR can't lower is not modelled, naming its kind and
/// what to write instead (the agent transcripts of #281 met the bare
/// "expression kind not modelled" 35 times). `clause` is true in a
/// contract clause, `@assert` or `@invariant`.
fn not_modelled(e: &ast::Expr, clause: bool) -> String {
    use ast::Expr as E;
    let what = match e {
        E::Field { field, .. } if clause => format!(
            "a struct field (`.{field}`) in a clause: only the `.len` of a slice or of a `ref(Vec)` / \
             `ref(Deque)` parameter is modelled there; state the property over integer \
             parameters, `result` or locals"
        ),
        E::Field { field, .. } => format!(
            "a field (`.{field}`) of something that is not a variable or `deref(r)` of a reference"
        ),
        E::StructLit { name, .. } => format!(
            "a struct literal (`{name} {{ .. }}`) as a value: VIR models integers, `bool`, slices, \
             `opt` / `res` variants and container lengths; return or bind it, and contract over \
             its integer parts instead"
        ),
        E::Deref { .. } => "`deref(..)` of a pointer or a non-struct reference".to_string(),
        E::At { .. } => "an index read VIR can't bound".to_string(),
        E::CStr { .. } | E::Bytes { .. } => "a string literal".to_string(),
        E::FloatLit { .. } => "a floating-point value (VIR models integers and `bool`)".to_string(),
        E::Addr { .. } | E::AddrM { .. } => {
            "an address (`addr` / `addrm`) as a value; pass it straight to a call".to_string()
        }
        E::Call { .. } if clause => {
            "a call in a clause: bind it to a local first (`let n = vec::len(v);`)".to_string()
        }
        E::Closure { .. } => "a closure".to_string(),
        E::SizeOf { .. } => "`sizeof`".to_string(),
        E::Null { .. } => "a null pointer".to_string(),
        E::Some { .. } | E::Ok { .. } | E::Err { .. } | E::None { .. } => {
            "an `opt` / `res` constructor used as a value inside an expression".to_string()
        }
        _ => "this expression kind".to_string(),
    };
    format!("{what} is not modelled")
}

impl Lowerer<'_> {
    fn direct_prelude_name(&self, callee: &ast::Expr) -> Option<String> {
        let name = callee_name(callee)?;
        if self.lookup(&name).is_some() {
            return None;
        }
        let key = name.replace("::", "__");
        self.ctx?.prelude_fns.contains(&key).then_some(key)
    }

    /// Only the prelude's `new` and `with_capacity` start empty.
    fn is_vec_constructor(&self, e: &ast::Expr) -> bool {
        let ast::Expr::Call { callee, .. } = strip_parens(e) else {
            return false;
        };
        self.direct_prelude_name(callee).is_some_and(|k| {
            ["vec__new", "vec__with_capacity"]
                .iter()
                .any(|p| k == *p || k.strip_prefix(p).is_some_and(|r| r.starts_with('_')))
        })
    }
}

/// The local `Vec`s of `f` whose length VIR can track: declared once, by a
/// `let` of a `Vec` type, and otherwise used only as `addr(v)` or
/// `addrm(v)` directly in a call's arguments, or as `v.len`. Nothing can
/// then hold a reference to `v` past a call, so only the calls that
/// receive `addrm(v)` change its length, and each is seen.
fn trackable_vecs(f: &FnDecl) -> HashSet<String> {
    let mut declared: HashMap<&str, usize> = HashMap::new();
    let mut vec_lets: HashSet<&str> = HashSet::new();
    for p in &f.params {
        *declared.entry(p.name.as_str()).or_default() += 1;
    }
    for_each_stmt_in_block(&f.body, &mut |s| match s {
        AStmt::Let { name, ty, .. } => {
            *declared.entry(name.as_str()).or_default() += 1;
            let is_vec = match ty {
                TypeExpr::NamedGeneric(n, _) => n == "Vec",
                TypeExpr::Named(n) => n.starts_with("Vec_"),
                _ => false,
            };
            if is_vec {
                vec_lets.insert(name.as_str());
            }
        }
        AStmt::GhostLet { name, .. } => *declared.entry(name.as_str()).or_default() += 1,
        AStmt::For {
            init: Some(ast::ForInit::Let { name, .. }),
            ..
        } => *declared.entry(name.as_str()).or_default() += 1,
        AStmt::IfLet {
            name, else_name, ..
        } => {
            *declared.entry(name.as_str()).or_default() += 1;
            if let Some(n) = else_name {
                *declared.entry(n.as_str()).or_default() += 1;
            }
        }
        // A `match` binder of the same name (RFC 0011) is another vector
        // in its arm: `vec::get(addr(v), i)` there must not read the
        // local's tracked length.
        AStmt::Match { arms, .. } => {
            for arm in arms {
                for n in arm.pattern.kind.bound_names() {
                    *declared.entry(n).or_default() += 1;
                }
            }
        }
        _ => {}
    });
    let mut exprs = Vec::new();
    exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
    let mut uses: HashMap<String, (usize, usize)> = HashMap::new();
    for e in &exprs {
        visit(e, &mut |x| match x {
            ast::Expr::Ident { name, .. } if vec_lets.contains(name.as_str()) => {
                uses.entry(name.clone()).or_default().0 += 1;
            }
            ast::Expr::Call { args, .. } => {
                for a in args {
                    if let ast::Expr::Addr { operand, .. } | ast::Expr::AddrM { operand, .. } =
                        strip_parens(a)
                        && let ast::Expr::Ident { name, .. } = strip_parens(operand)
                        && vec_lets.contains(name.as_str())
                    {
                        uses.entry(name.clone()).or_default().1 += 1;
                    }
                }
            }
            ast::Expr::Field { base, field, .. } if field == "len" => {
                if let ast::Expr::Ident { name, .. } = strip_parens(base)
                    && vec_lets.contains(name.as_str())
                {
                    uses.entry(name.clone()).or_default().1 += 1;
                }
            }
            _ => {}
        });
    }
    vec_lets
        .into_iter()
        .filter(|n| declared.get(n) == Some(&1))
        .filter(|n| uses.get(*n).is_none_or(|(all, ok)| all == ok))
        .map(str::to_string)
        .collect()
}

/// The struct locals of `f` whose integer and `bool` fields VIR may track
/// (#285): declared once, by a `let` initialised with a struct literal,
/// and never lent mutably (no `addrm` of the local or of anything inside
/// it), in a function with no closure and no `unsafe` block. Only reads,
/// assignments to a field or to the whole local, and `addr` (a `ref`
/// can't be written through) remain, and each is seen.
fn trackable_structs(f: &FnDecl) -> HashSet<String> {
    if f.is_unsafe {
        return HashSet::new();
    }
    let declared = declaration_counts(f);
    let mut lets: HashSet<&str> = HashSet::new();
    let mut hazard = false;
    for_each_stmt_in_block(&f.body, &mut |s| match s {
        AStmt::Let { name, init, .. }
            if matches!(strip_parens(init), ast::Expr::StructLit { .. }) =>
        {
            lets.insert(name.as_str());
        }
        AStmt::Unsafe { .. } => hazard = true,
        _ => {}
    });
    if hazard || lets.is_empty() {
        return HashSet::new();
    }
    let mut exprs = Vec::new();
    exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
    let mut bad: HashSet<String> = HashSet::new();
    for e in &exprs {
        visit(e, &mut |x| match x {
            ast::Expr::Closure { .. } => hazard = true,
            // The whole struct lent to a call (an address is only ever a
            // call's argument): its fields are given new values after the
            // call, or what a transparent procedure leaves there (#285).
            ast::Expr::AddrM { operand, .. }
                if matches!(strip_parens(operand), ast::Expr::Ident { .. }) => {}
            ast::Expr::AddrM { operand, .. } => {
                let mut root = strip_parens(operand);
                loop {
                    match root {
                        ast::Expr::Field { base, .. } | ast::Expr::Deref { operand: base, .. } => {
                            root = strip_parens(base)
                        }
                        ast::Expr::At { base, .. } => root = strip_parens(base),
                        _ => break,
                    }
                }
                if let ast::Expr::Ident { name, .. } = root {
                    bad.insert(name.clone());
                }
            }
            _ => {}
        });
    }
    if hazard {
        return HashSet::new();
    }
    lets.into_iter()
        .filter(|n| declared.get(*n) == Some(&1) && !bad.contains(*n))
        .map(str::to_string)
        .collect()
}

/// How many times each name of `f` is declared: parameters, `let`s,
/// `for` variables, `if let` and `match` binders.
fn declaration_counts(f: &FnDecl) -> HashMap<&str, usize> {
    let mut declared: HashMap<&str, usize> = HashMap::new();
    for p in &f.params {
        *declared.entry(p.name.as_str()).or_default() += 1;
    }
    for_each_stmt_in_block(&f.body, &mut |s| match s {
        AStmt::Let { name, .. } | AStmt::GhostLet { name, .. } => {
            *declared.entry(name.as_str()).or_default() += 1;
        }
        AStmt::For {
            init: Some(ast::ForInit::Let { name, .. }),
            ..
        } => *declared.entry(name.as_str()).or_default() += 1,
        AStmt::IfLet {
            name, else_name, ..
        } => {
            *declared.entry(name.as_str()).or_default() += 1;
            if let Some(n) = else_name {
                *declared.entry(n.as_str()).or_default() += 1;
            }
        }
        AStmt::Match { arms, .. } => {
            for arm in arms {
                for n in arm.pattern.kind.bound_names() {
                    *declared.entry(n).or_default() += 1;
                }
            }
        }
        _ => {}
    });
    declared
}

/// The statements that set a struct local's tracked fields, and each
/// field's variable, by name ([`Lowerer::struct_fields_from`]).
type StructFields = (Vec<Stmt>, Vec<(String, Var)>);

/// The `mref` operations on a `Vec[T]` of the prelude that return a value
/// (no reference into the vector) and change it only through that call
/// (#285, [`elem_trackable_vecs`]).
const VEC_VALUE_OPS: [&str; 17] = [
    "push",
    "push_within",
    "set",
    "clear",
    "release",
    "reserve",
    "truncate",
    "pop",
    "swap",
    "sort",
    "reverse",
    "insert_at",
    "remove_at",
    "dedup",
    "replace",
    "try_push",
    "try_reserve",
];

/// The [`trackable_vecs`] of `f` (in `trackable`) of an integer element
/// type whose elements VIR may track too (#285): every call that receives
/// `addrm(v)` is one of the prelude's [`VEC_VALUE_OPS`] for that element
/// type (after monomorphization, `vec__push_i32`). Nothing else can then
/// write the vector, then or later: a `ref` to it can't be written
/// through, and no call hands out a reference into it that could be
/// (`vec::as_bytes` returns a slice, so a vector passed to it is not
/// tracked).
fn elem_trackable_vecs(f: &FnDecl, trackable: &HashSet<String>) -> HashSet<String> {
    let mut elem: HashMap<&str, String> = HashMap::new();
    for_each_stmt_in_block(&f.body, &mut |s| {
        if let AStmt::Let { name, ty, .. } = s
            && trackable.contains(name.as_str())
            && let Some(Some(t)) = container_view(&TypeExpr::Ref(Box::new(ty.clone())))
        {
            elem.insert(name.as_str(), t.name());
        }
    });
    let mut exprs = Vec::new();
    exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
    let mut bad: HashSet<String> = HashSet::new();
    for e in &exprs {
        visit(e, &mut |x| {
            if let ast::Expr::Call { callee, args, .. } = x {
                let key = callee_name(callee).map(|n| n.replace("::", "__"));
                for a in args {
                    if let ast::Expr::AddrM { operand, .. } = strip_parens(a)
                        && let ast::Expr::Ident { name, .. } = strip_parens(operand)
                        && let Some(t) = elem.get(name.as_str())
                    {
                        let ok = key.as_deref().is_some_and(|k| {
                            VEC_VALUE_OPS
                                .iter()
                                .any(|op| k == format!("vec__{}_{}", op, t))
                        });
                        if !ok {
                            bad.insert(name.clone());
                        }
                    }
                }
            }
        });
    }
    elem.into_keys()
        .filter(|n| !bad.contains(*n))
        .map(str::to_string)
        .collect()
}

/// The `mref(Vec[T])` / `mref(Deque[T])` parameters of `f` whose length
/// VIR tracks (since 1.6): no other parameter can reach the vector (every
/// other parameter is a primitive, a slice, an `opt` / `res` of those, or
/// a `ref` to a container of another primitive element type), the function
/// has no `unsafe` code, and the body uses the parameter only as a direct
/// call argument (`vec::push(out, x)`, `f(out)`, `addrm(deref(out))`) or
/// through `.len`. Then only the calls that receive it change its length.
fn trackable_mref_params(f: &FnDecl, prelude: Option<&PreludeTypes>) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut unsafe_code = f.is_unsafe;
    for_each_stmt_in_block(&f.body, &mut |s| {
        unsafe_code |= matches!(s, AStmt::Unsafe { .. })
    });
    if unsafe_code {
        return out;
    }
    let elem = |t: &TypeExpr| -> Option<String> {
        match t {
            TypeExpr::NamedGeneric(_, a) => match a.as_slice() {
                [TypeExpr::Primitive(p)] => Some(p.name().to_string()),
                _ => None,
            },
            TypeExpr::Named(n) => n.split_once('_').map(|(_, x)| x.to_string()),
            _ => None,
        }
    };
    for p in &f.params {
        let TypeExpr::Mref(inner) = &p.ty else {
            continue;
        };
        if !has_len_field(inner, prelude) {
            continue;
        }
        let Some(mine) = elem(inner) else {
            continue;
        };
        let others_ok = f
            .params
            .iter()
            .filter(|q| q.name != p.name)
            .all(|q| match &q.ty {
                TypeExpr::Primitive(_) | TypeExpr::Slice(_) => true,
                TypeExpr::Opt(t) => matches!(t.as_ref(), TypeExpr::Primitive(_)),
                TypeExpr::Ref(t) if has_len_field(t, prelude) => elem(t).is_some_and(|e| e != mine),
                _ => false,
            });
        if !others_ok {
            continue;
        }
        // Every use of the name: a direct call argument, the base of `.len`
        // or of `deref(p)` lent to a call.
        let mut exprs = Vec::new();
        exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
        let (mut all, mut ok) = (0usize, 0usize);
        for e in &exprs {
            visit(e, &mut |x| match x {
                ast::Expr::Ident { name, .. } if *name == p.name => all += 1,
                ast::Expr::Call { args, .. } => {
                    for a in args {
                        let direct = match strip_parens(a) {
                            ast::Expr::Ident { name, .. } => *name == p.name,
                            ast::Expr::AddrM { operand, .. } | ast::Expr::Addr { operand, .. } => {
                                matches!(strip_parens(operand), ast::Expr::Deref { operand, .. }
                                    if matches!(strip_parens(operand), ast::Expr::Ident { name, .. } if *name == p.name))
                            }
                            _ => false,
                        };
                        ok += direct as usize;
                    }
                }
                ast::Expr::Field { base, field, .. } if field == "len" => {
                    let b = match strip_parens(base) {
                        ast::Expr::Deref { operand, .. } => strip_parens(operand),
                        b => b,
                    };
                    if matches!(b, ast::Expr::Ident { name, .. } if *name == p.name) {
                        ok += 1;
                    }
                }
                _ => {}
            });
        }
        if all == ok {
            out.insert(p.name.clone());
        }
    }
    out
}

/// `len <= isize::MAX` (2^63 - 1, or 2^31 - 1 on a 32-bit target): no
/// `Vec` or `Deque` is longer, since its buffer is
/// allocated with a size in bytes no allocator grants above `PTRDIFF_MAX`,
/// and since 1.6 the prelude's growth stops there whatever the element
/// size (`mem::capacity_overflow`, RFC 0033; the proofs of the prelude's
/// containers don't use this fact). So `cast(i64, vec::len(v))` keeps
/// its value (#247) and a count returned as an `i64` can be proven
/// non-negative.
fn len_fits_isize(len: &Var) -> Expr {
    // `~0 >> 1` at `usize`: 2^63 - 1, and 2^31 - 1 where `usize` is 32 bits
    // (the 32-bit tier wraps `usize` operations at its width), so the fact
    // is exact on both.
    let isize_max = Expr::Bit(
        BitOp::Shr,
        Box::new(Expr::BitNot(
            Box::new(Expr::Int(0, IntTy::USIZE)),
            IntTy::USIZE,
        )),
        Box::new(Expr::Int(1, IntTy::USIZE)),
        IntTy::USIZE,
    );
    Expr::Cmp(
        CmpOp::Le,
        Box::new(Expr::Var(len.clone())),
        Box::new(isize_max),
    )
}

/// Every variable a statement list may assign, in first-assignment order.
fn assigned_vars(stmts: &[Stmt], out: &mut Vec<Var>) {
    let add = |v: &Var, out: &mut Vec<Var>| {
        if !out.iter().any(|o| o.name == v.name) {
            out.push(v.clone());
        }
    };
    for s in stmts {
        match s {
            Stmt::Assign { var, .. } | Stmt::Ghost { var, .. } => add(var, out),
            Stmt::Call { dest: Some(d), .. } => add(d, out),
            Stmt::If { then_, else_, .. } => {
                assigned_vars(then_, out);
                assigned_vars(else_, out);
            }
            Stmt::Loop(l) => {
                for (v, _) in &l.havoc {
                    add(v, out);
                }
                assigned_vars(&l.body, out);
                assigned_vars(&l.step, out);
            }
            Stmt::Call { dest: None, .. }
            | Stmt::Check { .. }
            | Stmt::Eval(_)
            | Stmt::Return(_)
            | Stmt::Assume(_)
            | Stmt::Assert { .. }
            | Stmt::Break
            | Stmt::Continue => {}
        }
    }
}

fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match e {
        ast::Expr::Paren { inner, .. } => strip_parens(inner),
        other => other,
    }
}

/// `f(...)` -> `f`; `m::f(...)` (a field over an ident) -> `m::f`.
/// An argument VIR does not model that can't trap: a variable, a field
/// of one, its address, or a literal (RFC 0023).
fn opaque_arg(a: &ast::Expr) -> bool {
    match a {
        ast::Expr::Paren { inner, .. } => opaque_arg(inner),
        ast::Expr::Ident { .. }
        | ast::Expr::IntLit { .. }
        | ast::Expr::BoolLit { .. }
        | ast::Expr::FloatLit { .. } => true,
        ast::Expr::Field { base, .. } => opaque_arg(base),
        ast::Expr::Addr { operand, .. } => opaque_arg(operand),
        _ => false,
    }
}

pub(crate) fn callee_name(callee: &ast::Expr) -> Option<String> {
    match callee {
        ast::Expr::Ident { name, .. } => Some(name.clone()),
        ast::Expr::Field { base, field, .. } => match base.as_ref() {
            ast::Expr::Ident { name, .. } => Some(format!("{}::{}", name, field)),
            _ => None,
        },
        _ => None,
    }
}

/// `mul_hi(a, b)` for the unsigned type `t` (RFC 0024): the high half of
/// the exact `2N`-bit product, built from operations VIR already has, so
/// the solvers, the interval tier, the reference evaluator and the formal
/// semantics need nothing new. Up to 32 bits the product is computed one
/// type wider (it fits, so the unsigned `*` never wraps); a 64-bit product
/// is assembled from four 32 x 32 -> 64 bit partial products, none of
/// which wraps either.
pub(crate) fn mul_hi(a: Expr, b: Expr, t: IntTy) -> Expr {
    let bin = |op, x: Expr, y: Expr, ty| Expr::Bit(op, Box::new(x), Box::new(y), ty);
    // None of these overflows, so their trap facts (unsigned `+ - *` are
    // checked since 1.6, RFC 0033) always hold.
    let arith = |op, x: Expr, y: Expr, ty| Expr::Arith(op, Box::new(x), Box::new(y), ty);
    if t.bits <= 32 {
        let w = IntTy::new(t.bits * 2, false);
        let widen = |x: Expr| Expr::Cast(Box::new(x), t, w);
        let product = arith(ArithOp::Mul, widen(a), widen(b), w);
        let high = bin(BitOp::Shr, product, Expr::Int(t.bits.into(), w), w);
        return Expr::Cast(Box::new(high), w, t);
    }
    let k = |v: i128| Expr::Int(v, t);
    let lo = |x: &Expr| bin(BitOp::And, x.clone(), k(0xFFFF_FFFF), t);
    let hi = |x: &Expr| bin(BitOp::Shr, x.clone(), k(32), t);
    let (al, ah, bl, bh) = (lo(&a), hi(&a), lo(&b), hi(&b));
    let mul = |x: &Expr, y: &Expr| arith(ArithOp::Mul, x.clone(), y.clone(), t);
    let add = |x: Expr, y: Expr| arith(ArithOp::Add, x, y, t);
    let (p0, p1, p2, p3) = (mul(&al, &bl), mul(&al, &bh), mul(&ah, &bl), mul(&ah, &bh));
    // Below 3 * 2^32: never wraps.
    let mid = add(add(hi(&p0), lo(&p1)), lo(&p2));
    let high = add(add(p3, hi(&p1)), hi(&p2));
    if crate::fault::active("vir-mul-hi-no-carry") {
        return high;
    }
    add(high, hi(&mid))
}
