//! Escape analysis for references (#207, RFC 0007, since 1.5).
//!
//! fastC's references (`ref(T)` / `mref(T)`, and slices) carry no
//! lifetime in their type. This pass makes sure that a reference to a
//! local never outlives that local, without lifetime annotations:
//!
//! - Every reference value gets a **provenance**: the set of places it
//!   may point to. A place is a local of the function being checked
//!   (parameters included: a by-value parameter is the callee's own
//!   storage), the **caller** (anything reachable from a parameter's
//!   references), or **global** (static data, and memory reached through
//!   raw pointers, which only `unsafe` code can dereference).
//! - A reference whose provenance includes a local may not be returned,
//!   stored into caller or global memory, stored into a local declared
//!   in an enclosing scope (it would dangle once the inner scope ends),
//!   or passed to a call that could store it into such memory through a
//!   writable (`mref`) argument.
//! - A call's result may point to anything its arguments' references
//!   reach. That is what makes the rule modular: a function may return
//!   a reference derived from its parameters, and every caller treats
//!   the result as derived from whatever it passed, so no annotation is
//!   needed.
//!
//! The analysis is flow-insensitive (a local's provenance is the union
//! of everything ever stored in it), field-insensitive (a struct local's
//! references are one set) and type-directed: an expression whose type
//! can hold no reference has no provenance. It runs to a fixpoint per
//! function and then reports. It is conservative: when unsure (a type it
//! does not know), it assumes the value may hold a reference.
//!
//! Closures need no special case: a closure captures only literals
//! (desugar inlines them) and is lifted to a top-level function, so it
//! is checked like any other function.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ast::TypeExpr;
use crate::ast::{Block, ElseBranch, EnumDecl, Expr, FnDecl, ForInit, ForStep, Stmt, StructDecl};
use crate::diag::CompileError;
use crate::lexer::Span;

use super::table::FnTypes;

/// Where a reference may point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Origin {
    /// A local of this function (by index into [`Walker::locals`]).
    Local(usize),
    /// Memory the caller owns: reachable from a parameter's references.
    Caller,
    /// Static data, or memory behind a raw pointer.
    Global,
}

type Prov = BTreeSet<Origin>;

/// A local binding: a parameter, `let`, `if let` or `for` binding.
struct Local {
    name: String,
    /// Block nesting depth of the scope that declares it. Parameters and
    /// the function body's own `let`s are at depth 1.
    depth: usize,
}

/// How a call argument lets the callee write references somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Writable {
    /// The callee can't store a reference through it.
    No,
    /// The callee can store references into the places the argument
    /// points to directly (an `mref` to a value that holds references).
    Shallow,
    /// The callee can follow further `mref`s from there, so anything the
    /// argument reaches is a potential target.
    Deep,
}

/// Type facts the pass needs: which types can hold a reference, and
/// which let a callee write one.
///
/// Inside a generic function its type parameters are opaque: a value of
/// type `T` may hold a reference (so it is tracked), but the function
/// can't write through it, since it can't know `T` is an `mref`. That is
/// sound because a type argument may not hold a writable reference
/// (checked at every generic call, see [`TypeInfo::writable`]).
pub(crate) struct TypeInfo<'a> {
    pub structs: &'a HashMap<String, StructDecl>,
    pub enums: &'a HashMap<String, EnumDecl>,
    /// The type parameters of the function being checked.
    pub params: HashSet<String>,
}

impl TypeInfo<'_> {
    /// Can a value of type `ty` hold a reference (`ref`, `mref` or a
    /// slice)? Raw pointers are not references: only `unsafe` code can
    /// use them. A type parameter, or a name the pass can't see, may.
    pub(crate) fn holds_ref(&self, ty: &TypeExpr) -> bool {
        self.holds_ref_in(ty, &mut HashSet::new())
    }

    fn holds_ref_in(&self, ty: &TypeExpr, seen: &mut HashSet<String>) -> bool {
        match ty {
            TypeExpr::Ref(_) | TypeExpr::Mref(_) | TypeExpr::Slice(_) => true,
            TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Primitive(_)
            | TypeExpr::Void
            | TypeExpr::Infer => false,
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                self.holds_ref_in(t, seen)
            }
            TypeExpr::Res(a, b) => self.holds_ref_in(a, seen) || self.holds_ref_in(b, seen),
            TypeExpr::Named(n) if self.params.contains(n) => true,
            TypeExpr::Named(n) => {
                self.struct_any(n, &[], seen, &mut |i, t, s| i.holds_ref_in(t, s))
            }
            TypeExpr::NamedGeneric(n, args) => {
                self.struct_any(n, args, seen, &mut |i, t, s| i.holds_ref_in(t, s))
            }
        }
    }

    /// Does `pred` hold for a type argument of struct `name[args]` or for
    /// one of its (substituted) field types? A generic struct's arguments
    /// count even when no field mentions them directly (`Vec[T]` keeps
    /// its `T`s behind a raw pointer, and the prelude's safe API hands
    /// them back out). An unknown name answers `true`; an enum `false`.
    fn struct_any(
        &self,
        name: &str,
        args: &[TypeExpr],
        seen: &mut HashSet<String>,
        pred: &mut dyn FnMut(&Self, &TypeExpr, &mut HashSet<String>) -> bool,
    ) -> bool {
        // An enum holds what its payloads hold (RFC 0011); a unit enum
        // holds nothing.
        // A generic enum's payloads are read at the type's arguments.
        if let Some(e) = self.enums.get(name) {
            if !seen.insert(format!("{}{:?}", name, args)) {
                return false;
            }
            return crate::typecheck::payload_types(e, args)
                .iter()
                .any(|t| pred(self, t, seen));
        }
        let Some(decl) = self.structs.get(name) else {
            return true;
        };
        let key = format!("{}{:?}", name, args);
        if !seen.insert(key) {
            return false;
        }
        if args.iter().any(|a| pred(self, a, seen)) {
            return true;
        }
        let subst = subst_of(decl, args);
        decl.fields
            .iter()
            .any(|f| pred(self, &super::substitute(&f.ty, &subst), seen))
    }

    /// Can a callee store a reference through a value of type `ty`?
    /// Generic calls reject a type argument for which this isn't
    /// [`Writable::No`].
    pub(crate) fn writable(&self, ty: &TypeExpr) -> Writable {
        if self.writes_deep(ty, &mut HashSet::new()) {
            return Writable::Deep;
        }
        if self.writes(ty, &mut HashSet::new()) {
            Writable::Shallow
        } else {
            Writable::No
        }
    }

    /// Does `ty` contain an `mref` (or slice) to a value that can hold a
    /// reference?
    fn writes(&self, ty: &TypeExpr, seen: &mut HashSet<String>) -> bool {
        match ty {
            TypeExpr::Mref(inner) | TypeExpr::Slice(inner) => self.holds_ref(inner),
            TypeExpr::Ref(inner) => self.writes(inner, seen),
            TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Primitive(_)
            | TypeExpr::Void
            | TypeExpr::Infer => false,
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                self.writes(t, seen)
            }
            TypeExpr::Res(a, b) => self.writes(a, seen) || self.writes(b, seen),
            TypeExpr::Named(n) if self.params.contains(n) => false,
            TypeExpr::Named(n) => self.struct_any(n, &[], seen, &mut |i, t, s| i.writes(t, s)),
            TypeExpr::NamedGeneric(n, args) => {
                self.struct_any(n, args, seen, &mut |i, t, s| i.writes(t, s))
            }
        }
    }

    /// Can a callee follow one writable reference in `ty` to another
    /// (`mref` to a value that itself holds a writable reference)?
    fn writes_deep(&self, ty: &TypeExpr, seen: &mut HashSet<String>) -> bool {
        match ty {
            TypeExpr::Mref(inner) | TypeExpr::Slice(inner) | TypeExpr::Ref(inner) => {
                if self.writes(inner, &mut HashSet::new()) {
                    return true;
                }
                self.writes_deep(inner, seen)
            }
            TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Primitive(_)
            | TypeExpr::Void
            | TypeExpr::Infer => false,
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                self.writes_deep(t, seen)
            }
            TypeExpr::Res(a, b) => self.writes_deep(a, seen) || self.writes_deep(b, seen),
            TypeExpr::Named(n) if self.params.contains(n) => false,
            TypeExpr::Named(n) => self.struct_any(n, &[], seen, &mut |i, t, s| i.writes_deep(t, s)),
            TypeExpr::NamedGeneric(n, args) => {
                self.struct_any(n, args, seen, &mut |i, t, s| i.writes_deep(t, s))
            }
        }
    }

    /// Could a callee given a value of type `ty` store a reference
    /// derived from that same value's pointer into the memory it points
    /// to (a self-reference)? Only if some reference inside the pointed-to
    /// memory can point to (a part of) that memory's type. Type
    /// parameters match only themselves.
    pub(crate) fn self_flow(&self, ty: &TypeExpr) -> bool {
        let mut pointees = Vec::new();
        self.pointees(ty, &mut pointees, &mut HashSet::new());
        let mut comps = Vec::new();
        for y in &pointees {
            self.components(y, &mut comps, &mut HashSet::new());
        }
        let mut inner = Vec::new();
        for y in &pointees {
            self.refs_within(y, &mut inner, &mut HashSet::new());
        }
        inner.iter().any(|z| self.unknown(z) || comps.contains(z))
    }

    /// A name this pass can't see through (not a struct, enum or type
    /// parameter): anything could match it.
    fn unknown(&self, ty: &TypeExpr) -> bool {
        match ty {
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => {
                !self.params.contains(n)
                    && !self.structs.contains_key(n)
                    && !self.enums.contains_key(n)
            }
            _ => false,
        }
    }

    /// Every type a reference reachable from `ty` points to.
    fn pointees(&self, ty: &TypeExpr, out: &mut Vec<TypeExpr>, seen: &mut HashSet<String>) {
        let mut direct = Vec::new();
        self.refs_within(ty, &mut direct, &mut HashSet::new());
        for y in direct {
            let key = format!("{:?}", y);
            if seen.insert(key) {
                out.push(y.clone());
                self.pointees(&y, out, seen);
            }
        }
    }

    /// The pointee types of the references held by value in `ty`.
    fn refs_within(&self, ty: &TypeExpr, out: &mut Vec<TypeExpr>, seen: &mut HashSet<String>) {
        match ty {
            TypeExpr::Ref(t) | TypeExpr::Mref(t) | TypeExpr::Slice(t) => out.push((**t).clone()),
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => {
                self.refs_within(t, out, seen)
            }
            TypeExpr::Res(a, b) => {
                self.refs_within(a, out, seen);
                self.refs_within(b, out, seen);
            }
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => {
                let args: &[TypeExpr] = match ty {
                    TypeExpr::NamedGeneric(_, a) => a,
                    _ => &[],
                };
                if let Some(e) = self.enums.get(n) {
                    if seen.insert(format!("{}{:?}", n, args)) {
                        for t in &crate::typecheck::payload_types(e, args) {
                            self.refs_within(t, out, seen);
                        }
                    }
                    return;
                }
                if let Some(decl) = self.structs.get(n) {
                    if !seen.insert(format!("{}{:?}", n, args)) {
                        return;
                    }
                    for a in args {
                        self.refs_within(a, out, seen);
                    }
                    let subst = subst_of(decl, args);
                    for f in &decl.fields {
                        self.refs_within(&super::substitute(&f.ty, &subst), out, seen);
                    }
                }
            }
            _ => {}
        }
    }

    /// `ty` and every type stored by value inside it.
    fn components(&self, ty: &TypeExpr, out: &mut Vec<TypeExpr>, seen: &mut HashSet<String>) {
        if !out.contains(ty) {
            out.push(ty.clone());
        }
        match ty {
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => {
                self.components(t, out, seen)
            }
            TypeExpr::Res(a, b) => {
                self.components(a, out, seen);
                self.components(b, out, seen);
            }
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => {
                let args: &[TypeExpr] = match ty {
                    TypeExpr::NamedGeneric(_, a) => a,
                    _ => &[],
                };
                if let Some(e) = self.enums.get(n) {
                    if seen.insert(format!("{}{:?}", n, args)) {
                        for t in &crate::typecheck::payload_types(e, args) {
                            self.components(t, out, seen);
                        }
                    }
                    return;
                }
                if let Some(decl) = self.structs.get(n) {
                    if !seen.insert(format!("{}{:?}", n, args)) {
                        return;
                    }
                    for a in args {
                        self.components(a, out, seen);
                    }
                    let subst = subst_of(decl, args);
                    for f in &decl.fields {
                        self.components(&super::substitute(&f.ty, &subst), out, seen);
                    }
                }
            }
            _ => {}
        }
    }
}

fn subst_of(decl: &StructDecl, args: &[TypeExpr]) -> HashMap<String, TypeExpr> {
    decl.generics
        .iter()
        .zip(args.iter())
        .map(|(p, a)| (p.name.clone(), a.clone()))
        .collect()
}

/// What a diagnostic is about, before it is rendered.
struct Finding {
    message: String,
    hint: String,
    span: Span,
}

struct Walker<'a> {
    types: Option<&'a FnTypes>,
    info: &'a TypeInfo<'a>,
    locals: Vec<Local>,
    /// The id the next declared local gets in this pass.
    next_local: usize,
    /// What the references stored in each local may point to.
    env: Vec<Prov>,
    /// Name -> local index, innermost scope last.
    scopes: Vec<Vec<(String, usize)>>,
    depth: usize,
    /// Set when `env` grew during this pass.
    changed: bool,
    /// Report findings (the last pass) or just grow `env`.
    report: bool,
    findings: Vec<Finding>,
    /// Does the function's return type hold a reference?
    returns_ref: bool,
}

/// Check one function. Returns the diagnostics.
pub(crate) fn check_fn(
    fn_decl: &FnDecl,
    types: Option<&FnTypes>,
    info: &TypeInfo<'_>,
    source: &str,
) -> Vec<CompileError> {
    let mut w = Walker {
        types,
        info,
        locals: Vec::new(),
        next_local: 0,
        env: Vec::new(),
        scopes: Vec::new(),
        depth: 0,
        changed: false,
        report: false,
        findings: Vec::new(),
        returns_ref: info.holds_ref(&fn_decl.return_type),
    };
    // Grow every local's provenance to a fixpoint, then walk once more
    // and report. The sets only grow and are bounded by the number of
    // locals, so this terminates; the cap is a backstop.
    for _ in 0..64 {
        w.changed = false;
        w.run(fn_decl);
        if !w.changed {
            break;
        }
    }
    w.report = true;
    w.run(fn_decl);
    let mut seen = HashSet::new();
    w.findings
        .into_iter()
        .filter(|f| seen.insert((f.span.start, f.span.end, f.message.clone())))
        .map(|f| CompileError::type_error_with_hint(f.message, f.span, source, f.hint))
        .collect()
}

impl Walker<'_> {
    fn run(&mut self, f: &FnDecl) {
        // Local ids come from the walk order, which is the same every
        // pass; `locals` and `env` keep the previous pass's entries, which
        // `env` may already refer to before this pass reaches them.
        self.next_local = 0;
        self.scopes.clear();
        self.depth = 1;
        self.scopes.push(Vec::new());
        for p in &f.params {
            let initial = if self.info.holds_ref(&p.ty) {
                Prov::from([Origin::Caller])
            } else {
                Prov::new()
            };
            self.declare(&p.name, initial);
        }
        // The body's own `let`s live exactly as long as the parameters
        // (until the function returns), so they share depth 1.
        self.scopes.push(Vec::new());
        for s in &f.body.stmts {
            self.stmt(s);
        }
        self.scopes.pop();
        self.scopes.pop();
    }

    /// Bind `name` in the innermost scope with initial provenance `prov`.
    fn declare(&mut self, name: &str, prov: Prov) -> usize {
        let id = self.next_local;
        self.next_local += 1;
        let local = Local {
            name: name.to_string(),
            depth: self.depth,
        };
        if id < self.locals.len() {
            self.locals[id] = local;
        } else {
            self.locals.push(local);
            self.env.push(Prov::new());
        }
        self.merge_into(id, &prov);
        self.scopes
            .last_mut()
            .expect("a scope is open")
            .push((name.to_string(), id));
        id
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|s| s.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, id)| *id)
    }

    fn merge_into(&mut self, id: usize, prov: &Prov) {
        for o in prov {
            if self.env[id].insert(*o) {
                self.changed = true;
            }
        }
    }

    fn ty(&self, e: &Expr) -> Option<&TypeExpr> {
        self.types.and_then(|t| t.get(e))
    }

    /// Does `e`'s value hold no reference, by its type?
    fn ref_free(&self, e: &Expr) -> bool {
        self.ty(e).is_some_and(|t| !self.info.holds_ref(t))
    }

    /// Is `e` (by its type) a reference that field access and `at`
    /// go through? `None` when the type is unknown.
    fn is_pointer(&self, e: &Expr) -> Option<bool> {
        self.ty(e).map(|t| {
            matches!(
                t,
                TypeExpr::Ref(_)
                    | TypeExpr::Mref(_)
                    | TypeExpr::Slice(_)
                    | TypeExpr::Raw(_)
                    | TypeExpr::Rawm(_)
            )
        })
    }

    /// What the references stored at `places` may point to.
    fn contents(&self, places: &Prov) -> Prov {
        let mut out = Prov::new();
        for o in places {
            match o {
                Origin::Local(id) => out.extend(self.env[*id].iter().copied()),
                other => {
                    out.insert(*other);
                }
            }
        }
        out
    }

    /// Everything reachable from `prov` by following stored references.
    fn reach(&self, prov: &Prov) -> Prov {
        let mut out = prov.clone();
        let mut work: Vec<Origin> = prov.iter().copied().collect();
        while let Some(o) = work.pop() {
            if let Origin::Local(id) = o {
                for n in &self.env[id] {
                    if out.insert(*n) {
                        work.push(*n);
                    }
                }
            }
        }
        out
    }

    /// A pointer's targets; an untracked pointer (no provenance: static
    /// data, a raw pointer, a call result no argument explains) is global.
    fn or_global(mut p: Prov) -> Prov {
        if p.is_empty() {
            p.insert(Origin::Global);
        }
        p
    }

    // === Statements ===

    fn block(&mut self, b: &Block) {
        self.block_stmts(&b.stmts);
    }

    fn block_stmts(&mut self, stmts: &[Stmt]) {
        self.depth += 1;
        self.scopes.push(Vec::new());
        for s in stmts {
            self.stmt(s);
        }
        self.scopes.pop();
        self.depth -= 1;
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, init, .. } | Stmt::GhostLet { name, init, .. } => {
                let p = self.value(init);
                self.declare(name, p);
            }
            Stmt::Assign { lhs, rhs, span } => self.assign(lhs, rhs, span),
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.value(cond);
                self.block(then_block);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b),
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s),
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                // A binder holds a copy of a payload: what the enum's
                // references point to. Through a reference, that is what
                // the pointed-to memory holds (RFC 0011).
                let through_ref = matches!(
                    self.types.and_then(|t| t.get(scrutinee)),
                    Some(TypeExpr::Ref(_) | TypeExpr::Mref(_)) | None
                );
                let mut p = self.value(scrutinee);
                if through_ref {
                    let behind = self.value(&Expr::Deref {
                        operand: Box::new(scrutinee.clone()),
                        span: 0..0,
                    });
                    p.extend(behind);
                }
                for arm in arms {
                    self.depth += 1;
                    self.scopes.push(Vec::new());
                    for n in arm.pattern.kind.bound_names() {
                        self.declare(n, p.clone());
                    }
                    self.block(&arm.body);
                    self.scopes.pop();
                    self.depth -= 1;
                }
            }
            Stmt::IfLet {
                name,
                expr,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                let p = self.value(expr);
                self.bound_block(name, &p, then_block);
                if let Some(b) = else_block {
                    match else_name {
                        Some(n) => self.bound_block(n, &p, b),
                        None => self.block(b),
                    }
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                for i in invariants {
                    self.value(i);
                }
                for i in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.value(i);
                }
                self.value(cond);
                self.block(body);
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.depth += 1;
                self.scopes.push(Vec::new());
                match init {
                    Some(ForInit::Let { name, init, .. }) => {
                        let p = self.value(init);
                        self.declare(name, p);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        let span = lhs.span();
                        self.assign(lhs, rhs, &span);
                    }
                    Some(ForInit::Call(e)) => {
                        self.value(e);
                    }
                    None => {}
                }
                for i in invariants {
                    self.value(i);
                }
                for i in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.value(i);
                }
                if let Some(c) = cond {
                    self.value(c);
                }
                self.block(body);
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        let span = lhs.span();
                        self.assign(lhs, rhs, &span);
                    }
                    Some(ForStep::Call(e)) => {
                        self.value(e);
                    }
                    None => {}
                }
                self.scopes.pop();
                self.depth -= 1;
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.value(expr);
                for c in cases {
                    self.block_stmts(&c.stmts);
                }
                if let Some(d) = default {
                    self.block_stmts(d);
                }
            }
            Stmt::Return { value, span, .. } => {
                if let Some(v) = value {
                    let p = self.value(v);
                    if self.returns_ref {
                        let p = self.reach(&p);
                        if let Some(id) = self.first_local(&p) {
                            let name = self.locals[id].name.clone();
                            self.find(
                                format!(
                                    "returns a reference to local `{}`, which does not outlive \
                                     this function",
                                    name
                                ),
                                format!(
                                    "a returned reference must come from a parameter (or static \
                                     data); return the value itself, or take `{}` as a `ref` / \
                                     `mref` parameter from the caller",
                                    name
                                ),
                                span,
                            );
                        }
                    }
                }
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => self.block(body),
            Stmt::Expr { expr, .. }
            | Stmt::Discard { expr, .. }
            | Stmt::Assert { cond: expr, .. } => {
                self.value(expr);
            }
            Stmt::Block(b) => self.block(b),
        }
    }

    fn bound_block(&mut self, name: &str, prov: &Prov, b: &Block) {
        self.depth += 1;
        self.scopes.push(Vec::new());
        self.declare(name, prov.clone());
        self.block(b);
        self.scopes.pop();
        self.depth -= 1;
    }

    fn assign(&mut self, lhs: &Expr, rhs: &Expr, span: &Span) {
        let p = self.value(rhs);
        // Evaluate the place's own sub-expressions (index, calls).
        let targets = Self::or_global(self.place(lhs));
        self.flow(&p, &targets, span, None);
    }

    fn first_local(&self, p: &Prov) -> Option<usize> {
        p.iter().find_map(|o| match o {
            Origin::Local(id) => Some(*id),
            _ => None,
        })
    }

    /// References with provenance `p` are stored into `targets`. `call`
    /// names the callee when the store is one a call may do.
    fn flow(&mut self, p: &Prov, targets: &Prov, span: &Span, call: Option<&str>) {
        if p.is_empty() {
            return;
        }
        let what = |name: &str| match call {
            Some(c) => format!(
                "this call to `{}` may store a reference to local `{}`",
                c, name
            ),
            None => format!("stores a reference to local `{}`", name),
        };
        for t in targets {
            match t {
                Origin::Local(dst) => {
                    let dst = *dst;
                    self.merge_into(dst, p);
                    let dst_depth = self.locals[dst].depth;
                    let inner = p.iter().find_map(|o| match o {
                        Origin::Local(id) if self.locals[*id].depth > dst_depth => Some(*id),
                        _ => None,
                    });
                    let inner = inner.filter(|_| !crate::fault::active("escape-inner-scope-ok"));
                    if let Some(src) = inner {
                        let src_name = self.locals[src].name.clone();
                        let dst_name = self.locals[dst].name.clone();
                        self.find(
                            format!("{} in `{}`, which outlives it", what(&src_name), dst_name),
                            format!(
                                "`{}` is declared in an inner scope and goes away when that \
                                 scope ends; declare `{}` in the same scope as `{}` (or an \
                                 enclosing one)",
                                src_name, src_name, dst_name
                            ),
                            span,
                        );
                    }
                }
                Origin::Caller | Origin::Global => {
                    if let Some(src) = self.first_local(p) {
                        let src_name = self.locals[src].name.clone();
                        let place = if *t == Origin::Caller {
                            "memory the caller owns (reachable from a parameter)"
                        } else {
                            "memory that outlives this function"
                        };
                        self.find(
                            format!("{} into {}", what(&src_name), place),
                            format!(
                                "`{}` goes away when this function returns; store a value \
                                 instead of a reference, or have the caller pass a `ref` it owns",
                                src_name
                            ),
                            span,
                        );
                    }
                }
            }
        }
    }

    fn find(&mut self, message: String, hint: String, span: &Span) {
        if self.report {
            self.findings.push(Finding {
                message,
                hint,
                span: span.clone(),
            });
        }
    }

    // === Expressions ===

    /// The places a place expression denotes (what `addr(e)` points to).
    fn place(&mut self, e: &Expr) -> Prov {
        match e {
            Expr::Ident { name, .. } => match self.lookup(name) {
                Some(_) if crate::fault::active("escape-local-is-caller") => {
                    Prov::from([Origin::Caller])
                }
                Some(id) => Prov::from([Origin::Local(id)]),
                // A constant or function: static.
                None => Prov::from([Origin::Global]),
            },
            Expr::Paren { inner, .. } => self.place(inner),
            Expr::Field { base, .. } => match self.is_pointer(base) {
                Some(true) => Self::or_global(self.value_raw(base)),
                Some(false) => self.place(base),
                None => {
                    let mut p = self.place(base);
                    p.extend(Self::or_global(self.value_raw(base)));
                    p
                }
            },
            Expr::At { base, index, .. } => {
                self.value(index);
                match self.is_pointer(base) {
                    Some(true) => Self::or_global(self.value_raw(base)),
                    Some(false) => self.place(base),
                    None => {
                        let mut p = self.place(base);
                        p.extend(Self::or_global(self.value_raw(base)));
                        p
                    }
                }
            }
            Expr::Deref { operand, .. } => Self::or_global(self.value_raw(operand)),
            other => Self::or_global(self.value_raw(other)),
        }
    }

    /// The provenance of `e`'s value, empty when its type holds no
    /// reference. Performs the stores calls inside `e` may do.
    fn value(&mut self, e: &Expr) -> Prov {
        let p = self.value_raw(e);
        if self.ref_free(e) { Prov::new() } else { p }
    }

    fn value_raw(&mut self, e: &Expr) -> Prov {
        match e {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::SizeOf { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            | Expr::Closure { .. } => Prov::new(),
            Expr::CStr { .. } | Expr::Bytes { .. } => Prov::from([Origin::Global]),
            Expr::Ident { name, .. } => match self.lookup(name) {
                Some(id) => self.env[id].clone(),
                None => Prov::new(),
            },
            Expr::Binary { lhs, rhs, .. } => {
                self.value(lhs);
                self.value(rhs);
                Prov::new()
            }
            Expr::Unary { operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => {
                self.value(operand);
                Prov::new()
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.value(lo);
                self.value(hi);
                self.value(body);
                Prov::new()
            }
            Expr::Paren { inner, .. } => self.value(inner),
            Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } => self.place(operand),
            Expr::Deref { operand, .. } => {
                let p = Self::or_global(self.value_raw(operand));
                self.contents(&p)
            }
            Expr::Field { base, .. } => match self.is_pointer(base) {
                Some(false) => self.value_raw(base),
                Some(true) => {
                    let p = Self::or_global(self.value_raw(base));
                    self.contents(&p)
                }
                None => {
                    let p = self.value_raw(base);
                    let mut out = self.contents(&p);
                    out.extend(p);
                    out
                }
            },
            Expr::At { base, index, .. } => {
                self.value(index);
                match self.is_pointer(base) {
                    Some(false) => self.value_raw(base),
                    Some(true) => {
                        let p = Self::or_global(self.value_raw(base));
                        self.contents(&p)
                    }
                    None => {
                        let p = self.value_raw(base);
                        let mut out = self.contents(&p);
                        out.extend(p);
                        out
                    }
                }
            }
            Expr::Cast { expr, .. } => self.value(expr),
            Expr::Some { value, .. } | Expr::Ok { value, .. } | Expr::Err { value, .. } => {
                self.value(value)
            }
            Expr::UnwrapOr { value, default, .. } => {
                let mut p = self.value(value);
                p.extend(self.value(default));
                p
            }
            // An integer: it points to nothing.
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.value(a);
                }
                Prov::new()
            }
            Expr::StructLit { fields, .. } => {
                let mut p = Prov::new();
                for f in fields {
                    p.extend(self.value(&f.value));
                }
                p
            }
            Expr::ArrayLit { elems, .. } => {
                let mut p = Prov::new();
                for e in elems {
                    p.extend(self.value(e));
                }
                p
            }
            // `at(s, lo..hi)` (RFC 0022) points where `s` points; of an
            // array, into the array itself, like `addrm(a)`.
            Expr::SubSlice { base, lo, hi, .. } => {
                self.value(lo);
                self.value(hi);
                match self.ty(base).cloned() {
                    Some(TypeExpr::Slice(_)) => self.value_raw(base),
                    Some(TypeExpr::Arr(..)) => self.place(base),
                    _ => {
                        let mut p = self.place(base);
                        p.extend(Self::or_global(self.value_raw(base)));
                        p
                    }
                }
            }
            Expr::Call { callee, args, span } => self.call(callee, args, span),
        }
    }

    /// A call: its arguments' references may be stored through any
    /// writable argument, and its result may point to anything they
    /// reach.
    fn call(&mut self, callee: &Expr, args: &[Expr], span: &Span) -> Prov {
        // (provenance, how the callee may write through it)
        let mut actuals: Vec<(Prov, Writable, bool)> = Vec::new();
        let name = match callee {
            // Method call `x.m(args)`: the receiver is passed by
            // reference when it is a value (auto-addressed), so the
            // callee sees its storage too.
            Expr::Field { base, field, .. } => {
                let (w, sf) = self.writable_of(base);
                let mut p = self.value(base);
                if self.is_pointer(base) != Some(true) && Self::is_place(base) {
                    p.extend(self.place(base));
                }
                actuals.push((p, w, sf));
                field.clone()
            }
            Expr::Ident { name, .. } => {
                // A function-typed local holds no references.
                self.value(callee);
                name.clone()
            }
            other => {
                self.value(other);
                "the function".to_string()
            }
        };
        for a in args {
            let (w, sf) = self.writable_of(a);
            let p = self.value(a);
            actuals.push((p, w, sf));
        }
        let mut all = Prov::new();
        for (p, _, _) in &actuals {
            all.extend(p.iter().copied());
        }
        let reachable = self.reach(&all);
        if crate::fault::active("escape-mref-args-ignored") {
            actuals.clear();
        }
        for (i, (p, w, self_flow)) in actuals.iter().enumerate() {
            let targets = match w {
                Writable::No => continue,
                Writable::Shallow => Self::or_global(p.clone()),
                Writable::Deep => Self::or_global(self.reach(p)),
            };
            // What the callee could store there: whatever the other
            // arguments reach, what this one already holds, and this
            // argument's own pointer only if its type allows a
            // self-reference.
            let mut others = Prov::new();
            for (j, (q, _, _)) in actuals.iter().enumerate() {
                if j != i {
                    others.extend(q.iter().copied());
                }
            }
            let mut incoming = self.reach(&others);
            incoming.extend(self.reach(&self.contents(p)));
            if *self_flow {
                incoming.extend(p.iter().copied());
            }
            self.flow(&incoming, &targets, span, Some(&name));
        }
        if crate::fault::active("escape-call-result-fresh") {
            return Prov::new();
        }
        reachable
    }

    fn is_place(e: &Expr) -> bool {
        match e {
            Expr::Ident { .. } | Expr::Field { .. } | Expr::At { .. } | Expr::Deref { .. } => true,
            Expr::Paren { inner, .. } => Self::is_place(inner),
            _ => false,
        }
    }

    /// How a callee may write references through argument `e`, and
    /// whether it could store `e`'s own pointer through it.
    fn writable_of(&self, e: &Expr) -> (Writable, bool) {
        match self.ty(e) {
            Some(t) => {
                let w = self.info.writable(t);
                (w, w != Writable::No && self.info.self_flow(t))
            }
            None => (Writable::Deep, true),
        }
    }
}
