//! The no-alias rule for `mref` (#286, RFC 0016, since 1.6).
//!
//! An `mref` is exclusive. While a call or a live binding holds an `mref`
//! to a place `x` (or anything derived from it), no other `ref` / `mref`
//! to `x`, or to anything reachable from `x`, may exist; `ref`s may be
//! shared. The check is lexical and per call, with no lifetime
//! annotations, and reuses RFC 0007's way of tracking where references
//! point:
//!
//! - **Places** are paths: a root (a local of the function, or what a
//!   reference parameter points to) followed by field names. Two places
//!   overlap when one is a prefix of the other, so disjoint fields
//!   (`p.a`, `p.b`) never overlap. An index (`at(a, i)`) is the whole
//!   array; elements are not told apart.
//! - **Loans.** Every reference value carries the set of places it may
//!   reach (flow-insensitive, field-insensitive for what a local holds,
//!   grown to a fixpoint like the escape analysis). Each loan also
//!   remembers the borrow it comes from (an `addr` / `addrm` expression,
//!   or a parameter): references derived from one borrow (`addr(deref(m).f)`
//!   from `m`) belong to its *family*.
//! - **Kinds** are type-directed: a value whose type contains an `mref`
//!   (or a type parameter, or a type the pass can't see) can write
//!   through what it reaches; anything else only reads. Slices and raw
//!   pointers are outside the rule (slices view static data, memory from
//!   `unsafe` code, or, since RFC 0022, an array through `at(a, lo..hi)`,
//!   which is a shared loan of the array; raw pointers need `unsafe`).
//!
//! The rule:
//!
//! 1. **Calls.** No two arguments of one call (the method receiver
//!    included) may reach overlapping places when either of them can
//!    write through them: `f(addr(v), addrm(v))`, `f(m, m)` and
//!    `vec::extend(addrm(v), addr(v))` are errors, `f(addrm(p.a),
//!    addr(p.b))` and `f(addr(v), addr(v))` are not. The same holds for
//!    the fields of one struct literal.
//! 2. **Bindings.** A new borrow (`addr(..)` / `addrm(..)` of a place not
//!    reached through a reference) may not overlap a loan of another
//!    family held by a local that is still used later (in a later
//!    statement, in a `defer`, or anywhere in an enclosing loop), when
//!    either can write: `let r = addr(v); vec::push(addrm(v), 1);
//!    use(r);` is an error.
//!
//! **Generic functions** are checked once, before monomorphisation, and
//! (as in the escape analysis) can't write through a value of a type
//! parameter `T`: they don't know it is an `mref`. So `T` values count as
//! read-only there, and a generic body may hold two copies of one `T`
//! (`vec::push(v, x); vec::push(v, x);`). Where an instantiation makes
//! `T` an `mref`, the copies come back out through calls whose results
//! the caller checks like any other reference, and two copies of one `T`
//! can only reach parameters of the same type, never a `ref` and an `mref`
//! container pair, which is all the verifier relies on. Parameters a
//! reference reaches are one region each (`Root::Pointee`), whatever
//! paths a function stores into them.
//!
//! `unsafe` blocks and `unsafe fn`s are exempt: nothing in them is
//! reported (their references still flow into what is tracked). Code
//! there, and C code behind `extern`, must keep the rule for the
//! references it creates; THREAT_MODEL.md lists it.
//!
//! What it buys: in a function with no `unsafe` code, two parameters at
//! least one of which can write reach disjoint memory. The verifier uses
//! that (`vir::lower`): a `ref(Vec[T])` parameter's length can't change
//! while the function runs, whatever `mref` parameters it has.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ast::{Block, ElseBranch, Expr, FnDecl, ForInit, ForStep, Stmt, TypeExpr};
use crate::diag::CompileError;
use crate::lexer::Span;

use super::escape::{TypeInfo, Writable};
use super::table::FnTypes;

/// What a place starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Root {
    /// The storage of a local (by index into [`Walker::locals`]).
    Local(usize),
    /// Everything reachable from parameter `id`'s references, as one
    /// region (no paths into what it holds: a callee may have copied a
    /// reference from one field of it to another). The caller keeps the
    /// rule, so two parameters' regions are disjoint where either can
    /// write.
    Pointee(usize),
}

/// The borrow a loan comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Family {
    /// Parameter `id`'s references.
    Param(usize),
    /// The `addr` / `addrm` expression at this span.
    Borrow(usize, usize),
}

/// A place a reference may reach, and the borrow it comes from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Loan {
    root: Root,
    path: Vec<String>,
    family: Family,
    /// Can the holder write through it (an `mref`, or what a parameter
    /// that can write reaches)?
    mutable: bool,
}

/// `loans`, read only (held by a value that can't write).
fn shared(loans: Loans) -> Loans {
    loans
        .into_iter()
        .map(|mut l| {
            l.mutable = false;
            l
        })
        .collect()
}

type Loans = BTreeSet<Loan>;

/// A place before `addr` / `addrm` gives it a family: `None` for a place
/// in the function's own storage (a new borrow), `Some` when it is
/// reached through a reference (derived from that reference's borrow).
type PlaceSet = Vec<(Root, Vec<String>, Option<Family>)>;

/// A local binding.
struct Local {
    name: String,
    /// The index of the frame (block) that declares it.
    frame: usize,
    /// Can the local's value write through the references it holds?
    writes: bool,
    /// Can its type hold a reference at all?
    holds: bool,
}

/// An open block: its statements, the one being checked, and the loop
/// whose body it is (if any).
struct Frame<'f> {
    stmts: &'f [Stmt],
    current: usize,
    /// The loop statement this block is the body (or header scope) of.
    loop_stmt: Option<&'f Stmt>,
}

/// One diagnostic, before rendering.
struct Finding {
    message: String,
    hint: String,
    span: Span,
}

/// A borrow made in the statement being checked.
struct Fresh {
    loans: Vec<Loan>,
    span: Span,
    text: String,
}

struct Walker<'a, 'f> {
    types: Option<&'a FnTypes>,
    info: &'a TypeInfo<'a>,
    source: &'a str,
    locals: Vec<Local>,
    next_local: usize,
    env: Vec<Loans>,
    /// What the function stored into each parameter's region (by
    /// assignment through it, or a call that may store through it).
    region: Vec<Loans>,
    scopes: Vec<Vec<(String, usize)>>,
    frames: Vec<Frame<'f>>,
    changed: bool,
    report: bool,
    unsafe_depth: usize,
    fresh: Vec<Fresh>,
    findings: Vec<Finding>,
    mentions: HashMap<*const Stmt, HashSet<String>>,
}

/// Check `fn_decl` against the no-alias rule. Returns the diagnostics.
pub(crate) fn check_fn(
    fn_decl: &FnDecl,
    types: Option<&FnTypes>,
    info: &TypeInfo<'_>,
    source: &str,
) -> Vec<CompileError> {
    let mut w = Walker {
        types,
        info,
        source,
        locals: Vec::new(),
        next_local: 0,
        env: Vec::new(),
        region: Vec::new(),
        scopes: Vec::new(),
        frames: Vec::new(),
        changed: false,
        report: false,
        unsafe_depth: usize::from(fn_decl.is_unsafe),
        fresh: Vec::new(),
        findings: Vec::new(),
        mentions: HashMap::new(),
    };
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
        .filter(|f| seen.insert((f.span.start, f.span.end)))
        .map(|f| CompileError::type_error_with_hint(f.message, f.span, source, f.hint))
        .collect()
}

/// Do places `a` and `b` overlap (one a prefix of the other)?
fn overlaps(a: &Loan, b: &Loan) -> bool {
    if a.root != b.root {
        return false;
    }
    if crate::fault::active("noalias-fields-always-disjoint") {
        return a.path == b.path;
    }
    a.path.iter().zip(b.path.iter()).all(|(x, y)| x == y)
}

/// Identifiers mentioned anywhere in `s` (also in nested blocks).
fn names_in_stmt(s: &Stmt, out: &mut HashSet<String>) {
    let mut e = |x: &Expr| names_in_expr(x, out);
    match s {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => e(init),
        Stmt::Assign { lhs, rhs, .. } => {
            names_in_expr(lhs, out);
            names_in_expr(rhs, out);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            names_in_expr(cond, out);
            names_in_block(then_block, out);
            match else_block {
                Some(ElseBranch::Else(b)) => names_in_block(b, out),
                Some(ElseBranch::ElseIf(s)) => names_in_stmt(s, out),
                None => {}
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            names_in_expr(scrutinee, out);
            for arm in arms {
                names_in_block(&arm.body, out);
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            names_in_expr(expr, out);
            names_in_block(then_block, out);
            if let Some(b) = else_block {
                names_in_block(b, out);
            }
        }
        Stmt::While {
            cond,
            body,
            invariants,
            ..
        } => {
            names_in_expr(cond, out);
            for i in invariants {
                names_in_expr(i, out);
            }
            names_in_block(body, out);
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
                Some(ForInit::Let { init, .. }) => names_in_expr(init, out),
                Some(ForInit::Assign { lhs, rhs }) => {
                    names_in_expr(lhs, out);
                    names_in_expr(rhs, out);
                }
                Some(ForInit::Call(c)) => names_in_expr(c, out),
                None => {}
            }
            if let Some(c) = cond {
                names_in_expr(c, out);
            }
            for i in invariants {
                names_in_expr(i, out);
            }
            match step {
                Some(ForStep::Assign { lhs, rhs }) => {
                    names_in_expr(lhs, out);
                    names_in_expr(rhs, out);
                }
                Some(ForStep::Call(c)) => names_in_expr(c, out),
                None => {}
            }
            names_in_block(body, out);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            names_in_expr(expr, out);
            for c in cases {
                for s in &c.stmts {
                    names_in_stmt(s, out);
                }
            }
            if let Some(d) = default {
                for s in d {
                    names_in_stmt(s, out);
                }
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                e(v);
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
            names_in_block(body, out)
        }
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } | Stmt::Assert { cond: expr, .. } => {
            e(expr)
        }
    }
}

fn names_in_block(b: &Block, out: &mut HashSet<String>) {
    for s in &b.stmts {
        names_in_stmt(s, out);
    }
}

fn names_in_expr(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Quant { lo, hi, body, .. } => {
            names_in_expr(lo, out);
            names_in_expr(hi, out);
            names_in_expr(body, out);
        }
        Expr::Ident { name, .. } => {
            out.insert(name.clone());
        }
        Expr::Binary { lhs, rhs, .. } => {
            names_in_expr(lhs, out);
            names_in_expr(rhs, out);
        }
        Expr::Unary { operand, .. }
        | Expr::Paren { inner: operand, .. }
        | Expr::Addr { operand, .. }
        | Expr::AddrM { operand, .. }
        | Expr::Deref { operand, .. }
        | Expr::Cast { expr: operand, .. }
        | Expr::Some { value: operand, .. }
        | Expr::Ok { value: operand, .. }
        | Expr::Err { value: operand, .. }
        | Expr::Is { value: operand, .. }
        | Expr::IsVariant { value: operand, .. }
        | Expr::FloatFn { value: operand, .. } => names_in_expr(operand, out),
        Expr::Field { base, .. } => names_in_expr(base, out),
        Expr::At { base, index, .. } => {
            names_in_expr(base, out);
            names_in_expr(index, out);
        }
        Expr::UnwrapOr { value, default, .. } => {
            names_in_expr(value, out);
            names_in_expr(default, out);
        }
        Expr::IntFn { args, .. } => {
            for a in args {
                names_in_expr(a, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for f in fields {
                names_in_expr(&f.value, out);
            }
        }
        Expr::ArrayLit { elems, .. } => {
            for x in elems {
                names_in_expr(x, out);
            }
        }
        Expr::SubSlice { base, lo, hi, .. } => {
            names_in_expr(base, out);
            names_in_expr(lo, out);
            names_in_expr(hi, out);
        }
        Expr::Call { callee, args, .. } => {
            names_in_expr(callee, out);
            for a in args {
                names_in_expr(a, out);
            }
        }
        Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. }
        | Expr::SizeOf { .. }
        | Expr::CStr { .. }
        | Expr::Bytes { .. }
        | Expr::None { .. }
        | Expr::Null { .. }
        | Expr::Closure { .. } => {}
    }
}

/// `e` without parentheses.
fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip(inner),
        other => other,
    }
}

impl<'a, 'f> Walker<'a, 'f> {
    // === Types ===

    fn ty(&self, e: &Expr) -> Option<&TypeExpr> {
        self.types.and_then(|t| t.get(e))
    }

    /// Can a value of type `ty` write through the references it holds?
    fn writes(&self, ty: &TypeExpr) -> bool {
        self.writes_in(ty, &mut HashSet::new())
    }

    fn writes_in(&self, ty: &TypeExpr, seen: &mut HashSet<String>) -> bool {
        match ty {
            TypeExpr::Mref(_) => true,
            TypeExpr::Ref(t)
            | TypeExpr::Own(t)
            | TypeExpr::Opt(t)
            | TypeExpr::Arr(t, _)
            | TypeExpr::Untrusted(t) => self.writes_in(t, seen),
            TypeExpr::Res(a, b) => self.writes_in(a, seen) || self.writes_in(b, seen),
            // Outside the rule: slices view static data, memory from
            // `unsafe` code, or (since RFC 0022) an array, as a shared
            // loan of it; raw pointers need `unsafe`, and a function value
            // captures nothing.
            TypeExpr::Slice(_)
            | TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Primitive(_)
            | TypeExpr::Void
            | TypeExpr::Infer => false,
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) => {
                // A generic body can't write through a value of a type
                // parameter (it can't know it is an `mref`); see
                // `check_fn`'s notes on generics.
                if self.info.params.contains(n) {
                    return false;
                }
                // An enum writes through what its payloads can (RFC 0011);
                // a unit enum holds nothing.
                let args: &[TypeExpr] = match ty {
                    TypeExpr::NamedGeneric(_, a) => a,
                    _ => &[],
                };
                // A generic enum's payloads are read at the type's
                // arguments (`Opt2[mref(i32)]` can write).
                if let Some(e) = self.info.enums.get(n) {
                    if !seen.insert(format!("{}{:?}", n, args)) {
                        return false;
                    }
                    return crate::typecheck::payload_types(e, args)
                        .iter()
                        .any(|t| self.writes_in(t, seen));
                }
                let Some(decl) = self.info.structs.get(n) else {
                    return true;
                };
                if !seen.insert(format!("{}{:?}", n, args)) {
                    return false;
                }
                if args.iter().any(|a| self.writes_in(a, seen)) {
                    return true;
                }
                let subst: HashMap<String, TypeExpr> = decl
                    .generics
                    .iter()
                    .zip(args.iter())
                    .map(|(p, a)| (p.name.clone(), a.clone()))
                    .collect();
                decl.fields
                    .iter()
                    .any(|f| self.writes_in(&super::substitute(&f.ty, &subst), seen))
            }
        }
    }

    /// Can the value of `e` write through what it reaches? Unknown types
    /// can.
    fn expr_writes(&self, e: &Expr) -> bool {
        self.ty(e).is_none_or(|t| self.writes(t))
    }

    /// Does `e`'s value hold no reference, by its type?
    fn ref_free(&self, e: &Expr) -> bool {
        self.ty(e).is_some_and(|t| !self.info.holds_ref(t))
    }

    /// Is `e` (by its type) a reference that field access and `at` go
    /// through? `None` when the type is unknown.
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

    // === Locals and frames ===

    fn run(&mut self, f: &'f FnDecl) {
        self.next_local = 0;
        self.scopes.clear();
        self.frames.clear();
        self.scopes.push(Vec::new());
        self.frames.push(Frame {
            stmts: &f.body.stmts,
            current: 0,
            loop_stmt: None,
        });
        for p in &f.params {
            let id = self.declare(&p.name, Some(&p.ty), Loans::new());
            if self.info.holds_ref(&p.ty) {
                let loan = Loan {
                    root: Root::Pointee(id),
                    path: Vec::new(),
                    family: Family::Param(id),
                    mutable: self.locals[id].writes,
                };
                self.merge_into(id, &Loans::from([loan]));
            }
        }
        self.stmts(&f.body.stmts);
        self.frames.pop();
        self.scopes.pop();
    }

    fn declare(&mut self, name: &str, ty: Option<&TypeExpr>, loans: Loans) -> usize {
        let id = self.next_local;
        self.next_local += 1;
        let local = Local {
            name: name.to_string(),
            frame: self.frames.len() - 1,
            writes: ty.is_none_or(|t| self.writes(t)),
            holds: ty.is_none_or(|t| self.info.holds_ref(t)),
        };
        if id < self.locals.len() {
            self.locals[id] = local;
        } else {
            self.locals.push(local);
            self.env.push(Loans::new());
            self.region.push(Loans::new());
        }
        self.merge_into(id, &loans);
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

    fn merge_into(&mut self, id: usize, loans: &Loans) {
        for l in loans {
            if self.env[id].insert(l.clone()) {
                self.changed = true;
            }
        }
    }

    /// Record that `loans` were stored somewhere in `root`.
    fn store(&mut self, root: Root, loans: &Loans) {
        match root {
            Root::Local(id) if !self.locals[id].holds => {}
            Root::Local(id) => self.merge_into(id, loans),
            Root::Pointee(id) => {
                for l in loans {
                    if self.region[id].insert(l.clone()) {
                        self.changed = true;
                    }
                }
            }
        }
    }

    fn mentions(&mut self, s: &Stmt, name: &str) -> bool {
        let key = s as *const Stmt;
        self.mentions
            .entry(key)
            .or_insert_with(|| {
                let mut set = HashSet::new();
                names_in_stmt(s, &mut set);
                set
            })
            .contains(name)
    }

    /// Is local `id` used after the statement being checked: later in a
    /// block of its scope, in a `defer` of one (which runs at the scope's
    /// end), or anywhere in a loop inside its scope that encloses the
    /// statement (the next iteration)? Returns the span of such a use,
    /// or of the loop.
    fn used_later(&mut self, id: usize) -> Option<Span> {
        let name = self.locals[id].name.clone();
        let home = self.locals[id].frame;
        for k in (home..self.frames.len()).rev() {
            let (stmts, current, loop_stmt) = {
                let f = &self.frames[k];
                (f.stmts, f.current, f.loop_stmt)
            };
            for (i, s) in stmts.iter().enumerate() {
                let later = i > current || matches!(s, Stmt::Defer { .. });
                if later && self.mentions(s, &name) {
                    return Some(stmt_span(s));
                }
            }
            if k > home
                && let Some(l) = loop_stmt
                && self.mentions(l, &name)
            {
                return Some(stmt_span(l));
            }
        }
        None
    }

    // === Statements ===

    fn stmts(&mut self, stmts: &'f [Stmt]) {
        for (i, s) in stmts.iter().enumerate() {
            self.frames.last_mut().expect("frame").current = i;
            self.stmt(s);
        }
    }

    fn block(&mut self, b: &'f Block, loop_stmt: Option<&'f Stmt>) {
        self.scopes.push(Vec::new());
        self.frames.push(Frame {
            stmts: &b.stmts,
            current: 0,
            loop_stmt,
        });
        self.stmts(&b.stmts);
        self.frames.pop();
        self.scopes.pop();
    }

    /// Check the borrows the current statement's header made against the
    /// locals still in use, then forget them.
    /// The local whose own storage `e` (an assignment target) names:
    /// `x`, `x.f`, `at(x, i)`.
    fn root_local(&self, e: &Expr) -> Option<usize> {
        match strip(e) {
            Expr::Ident { name, .. } => self.lookup(name),
            Expr::Field { base, .. } | Expr::At { base, .. }
                if self.is_pointer(base) == Some(false) =>
            {
                self.root_local(base)
            }
            _ => None,
        }
    }

    /// `defining`: the local this statement declares or assigns into. What
    /// it holds is a flow-insensitive union, which includes the values
    /// this statement replaces, so it is not compared with itself.
    fn settle(&mut self, defining: Option<usize>) {
        let fresh = std::mem::take(&mut self.fresh);
        if !self.report || self.unsafe_depth > 0 || fresh.is_empty() {
            return;
        }
        if crate::fault::active("noalias-bindings-ignored") {
            return;
        }
        let ids: Vec<usize> = self
            .scopes
            .iter()
            .flat_map(|s| s.iter().map(|(_, id)| *id))
            .collect();
        let both = crate::fault::active("noalias-shared-never-conflicts");
        for fr in &fresh {
            for &id in &ids {
                if !self.locals[id].holds || Some(id) == defining {
                    continue;
                }
                let held_writes = self.locals[id].writes;
                // (A reference a local holds into its own storage is
                // checked where it is used, by the call rule.)
                let clash = self.env[id].iter().find_map(|h| {
                    if h.root == Root::Local(id) {
                        return None;
                    }
                    let h_mut = h.mutable && held_writes;
                    fr.loans
                        .iter()
                        .find(|l| {
                            l.family != h.family
                                && overlaps(l, h)
                                && if both {
                                    l.mutable && h_mut
                                } else {
                                    l.mutable || h_mut
                                }
                        })
                        .map(|l| (h.clone(), l.mutable))
                });
                let Some((held, fresh_writes)) = clash else {
                    continue;
                };
                let Some(later) = self.used_later(id) else {
                    continue;
                };
                let local = self.locals[id].name.clone();
                let place = self.render(&held);
                let line = self.line_of(&later);
                let (message, hint) = if fresh_writes {
                    (
                        format!(
                            "`{}` while `{}` still holds a reference to `{}` (used again at line \
                             {}): an `mref` is exclusive",
                            fr.text, local, place, line
                        ),
                        format!(
                            "no other reference to `{place}` may be in use while an `mref` to it \
                             is. Finish using `{local}` first (take what you need from it into a \
                             local value before this line), or take `{local}` again after the \
                             change"
                        ),
                    )
                } else {
                    (
                        format!(
                            "`{}` while `{}` holds an `mref` to `{}` (used again at line {}): an \
                             `mref` is exclusive",
                            fr.text, local, place, line
                        ),
                        format!(
                            "while `{local}` is in use, `{place}` can't be borrowed another way. \
                             Read through `{local}` itself (`deref({local})`, or pass `{local}`), \
                             or finish with `{local}` before borrowing `{place}` again"
                        ),
                    )
                };
                self.findings.push(Finding {
                    message,
                    hint,
                    span: fr.span.clone(),
                });
                break;
            }
        }
    }

    fn stmt(&mut self, s: &'f Stmt) {
        match s {
            Stmt::Let { name, ty, init, .. } | Stmt::GhostLet { name, ty, init, .. } => {
                let loans = self.value(init);
                let ty = match ty {
                    TypeExpr::Infer => self.ty(init).cloned(),
                    t => Some(t.clone()),
                };
                let id = self.declare(name, ty.as_ref(), loans);
                self.settle(Some(id));
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.assign(lhs, rhs);
                let target = self.root_local(lhs);
                self.settle(target);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.value(cond);
                self.settle(None);
                self.block(then_block, None);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b, None),
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s),
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                // A binder holds a copy of a payload (RFC 0011): what the
                // enum reaches, and through a reference what the memory
                // behind it holds.
                let mut loans = self.value(scrutinee);
                let t = self.ty(scrutinee).cloned();
                if !matches!(t, Some(ref t) if !matches!(t, TypeExpr::Ref(_) | TypeExpr::Mref(_))) {
                    let behind = self.value(&Expr::Deref {
                        operand: Box::new(scrutinee.clone()),
                        span: 0..0,
                    });
                    loans.extend(behind);
                }
                self.settle(None);
                for arm in arms {
                    let binders = t
                        .as_ref()
                        .and_then(|t| {
                            crate::typecheck::binder_types(self.info.enums, t, &arm.pattern.kind)
                        })
                        .unwrap_or_else(|| {
                            arm.pattern
                                .kind
                                .bound_names()
                                .into_iter()
                                .map(|n| (n.to_string(), TypeExpr::Infer))
                                .collect()
                        });
                    self.arm_block(&binders, &loans, &arm.body);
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
                let loans = self.value(expr);
                self.settle(None);
                let payload = |t: Option<&TypeExpr>, ok: bool| match t {
                    Some(TypeExpr::Opt(t)) => Some((**t).clone()),
                    Some(TypeExpr::Res(a, b)) => {
                        Some(if ok { (**a).clone() } else { (**b).clone() })
                    }
                    _ => None,
                };
                let t = self.ty(expr).cloned();
                self.bound_block(name, payload(t.as_ref(), true).as_ref(), &loans, then_block);
                if let Some(b) = else_block {
                    match else_name {
                        Some(n) => {
                            self.bound_block(n, payload(t.as_ref(), false).as_ref(), &loans, b)
                        }
                        None => self.block(b, None),
                    }
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                ..
            } => {
                for i in invariants {
                    self.value(i);
                }
                self.value(cond);
                self.settle(None);
                self.block(body, Some(s));
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                ..
            } => {
                // The `for` header's own scope: its binding lives for the
                // whole loop.
                self.scopes.push(Vec::new());
                self.frames.push(Frame {
                    stmts: &[],
                    current: 0,
                    loop_stmt: Some(s),
                });
                match init {
                    Some(ForInit::Let { name, ty, init }) => {
                        let loans = self.value(init);
                        let ty = match ty {
                            TypeExpr::Infer => self.ty(init).cloned(),
                            t => Some(t.clone()),
                        };
                        self.declare(name, ty.as_ref(), loans);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => self.assign(lhs, rhs),
                    Some(ForInit::Call(e)) => {
                        self.value(e);
                    }
                    None => {}
                }
                for i in invariants {
                    self.value(i);
                }
                if let Some(c) = cond {
                    self.value(c);
                }
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => self.assign(lhs, rhs),
                    Some(ForStep::Call(e)) => {
                        self.value(e);
                    }
                    None => {}
                }
                self.settle(None);
                self.block(body, Some(s));
                self.frames.pop();
                self.scopes.pop();
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.value(expr);
                self.settle(None);
                for c in cases {
                    self.case(&c.stmts);
                }
                if let Some(d) = default {
                    self.case(d);
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.value(v);
                }
                self.settle(None);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Defer { body, .. } | Stmt::Block(body) => self.block(body, None),
            Stmt::Unsafe { body, .. } => {
                self.unsafe_depth += 1;
                self.block(body, None);
                self.unsafe_depth -= 1;
            }
            Stmt::Expr { expr, .. }
            | Stmt::Discard { expr, .. }
            | Stmt::Assert { cond: expr, .. } => {
                self.value(expr);
                self.settle(None);
            }
        }
    }

    fn case(&mut self, stmts: &'f [Stmt]) {
        self.scopes.push(Vec::new());
        self.frames.push(Frame {
            stmts,
            current: 0,
            loop_stmt: None,
        });
        self.stmts(stmts);
        self.frames.pop();
        self.scopes.pop();
    }

    /// A `match` arm: its binders (an unknown type is `Infer`, which the
    /// pass treats as able to hold anything), then its body.
    fn arm_block(&mut self, binders: &[(String, TypeExpr)], loans: &Loans, b: &'f Block) {
        self.scopes.push(Vec::new());
        self.frames.push(Frame {
            stmts: &b.stmts,
            current: 0,
            loop_stmt: None,
        });
        for (name, ty) in binders {
            let ty = (*ty != TypeExpr::Infer).then_some(ty);
            self.declare(name, ty, loans.clone());
        }
        self.stmts(&b.stmts);
        self.frames.pop();
        self.scopes.pop();
    }

    fn bound_block(&mut self, name: &str, ty: Option<&TypeExpr>, loans: &Loans, b: &'f Block) {
        self.scopes.push(Vec::new());
        self.frames.push(Frame {
            stmts: &b.stmts,
            current: 0,
            loop_stmt: None,
        });
        self.declare(name, ty, loans.clone());
        self.stmts(&b.stmts);
        self.frames.pop();
        self.scopes.pop();
    }

    fn assign(&mut self, lhs: &Expr, rhs: &Expr) {
        let loans = self.value(rhs);
        let places = self.place(lhs);
        if loans.is_empty() {
            return;
        }
        for (root, _, _) in places {
            self.store(root, &loans);
        }
    }

    // === Expressions ===

    /// What is stored at `places`: a local's loans, or (for what a
    /// parameter reaches) the same region.
    fn contents(&self, places: &PlaceSet) -> Loans {
        let mut out = Loans::new();
        for (root, _, family) in places {
            match root {
                Root::Local(id) => out.extend(self.env[*id].iter().cloned()),
                Root::Pointee(id) => {
                    // A reference read out of the region points anywhere
                    // in it, or to whatever was stored there.
                    out.insert(Loan {
                        root: *root,
                        path: Vec::new(),
                        family: family.unwrap_or(Family::Param(*id)),
                        mutable: self.locals[*id].writes,
                    });
                    out.extend(self.region[*id].iter().cloned());
                }
            }
        }
        out
    }

    /// Everything reachable from `loans` by following what locals hold.
    fn reach(&self, loans: &Loans) -> Loans {
        let mut out = loans.clone();
        let mut work: Vec<Loan> = loans.iter().cloned().collect();
        while let Some(l) = work.pop() {
            let held = match l.root {
                Root::Local(id) => &self.env[id],
                Root::Pointee(id) => &self.region[id],
            };
            for n in held {
                if out.insert(n.clone()) {
                    work.push(n.clone());
                }
            }
        }
        out
    }

    fn as_places(loans: Loans) -> PlaceSet {
        // (A place reached through a reference: `addr` / `addrm` of it
        // gets the borrow's own kind.)
        loans
            .into_iter()
            .map(|l| (l.root, l.path, Some(l.family)))
            .collect()
    }

    /// The places a place expression denotes (what `addr(e)` points to).
    fn place(&mut self, e: &Expr) -> PlaceSet {
        match e {
            Expr::Ident { name, .. } => match self.lookup(name) {
                Some(id) => vec![(Root::Local(id), Vec::new(), None)],
                None => Vec::new(),
            },
            Expr::Paren { inner, .. } => self.place(inner),
            Expr::Field { base, field, .. } => {
                let mut p = match self.is_pointer(base) {
                    Some(false) => self.place(base),
                    Some(true) => {
                        let v = self.value_raw(base);
                        Self::as_places(v)
                    }
                    None => {
                        let mut p = self.place(base);
                        let v = self.value_raw(base);
                        p.extend(Self::as_places(v));
                        p
                    }
                };
                for (_, path, _) in &mut p {
                    path.push(field.clone());
                }
                p
            }
            Expr::At { base, index, .. } => {
                self.value(index);
                match self.is_pointer(base) {
                    Some(false) => self.place(base),
                    Some(true) => {
                        let v = self.value_raw(base);
                        Self::as_places(v)
                    }
                    None => {
                        let mut p = self.place(base);
                        let v = self.value_raw(base);
                        p.extend(Self::as_places(v));
                        p
                    }
                }
            }
            Expr::Deref { operand, .. } => {
                let v = self.value_raw(operand);
                Self::as_places(v)
            }
            other => {
                let v = self.value_raw(other);
                Self::as_places(v)
            }
        }
    }

    /// The loans of `e`'s value, empty when its type holds no reference.
    fn value(&mut self, e: &Expr) -> Loans {
        let l = self.value_raw(e);
        if self.ref_free(e) {
            Loans::new()
        } else if !self.expr_writes(e) {
            shared(l)
        } else {
            l
        }
    }

    fn value_raw(&mut self, e: &Expr) -> Loans {
        match e {
            // A bounded quantifier (contracts only) is a `bool`.
            Expr::Quant { lo, hi, body, .. } => {
                self.value(lo);
                self.value(hi);
                self.value(body);
                Loans::new()
            }
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::SizeOf { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            | Expr::Closure { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. } => Loans::new(),
            Expr::Ident { name, .. } => match self.lookup(name) {
                Some(_) if crate::fault::active("noalias-locals-hold-nothing") => Loans::new(),
                Some(id) => self.env[id].clone(),
                None => Loans::new(),
            },
            Expr::Binary { lhs, rhs, .. } => {
                self.value(lhs);
                self.value(rhs);
                Loans::new()
            }
            // A float builtin's result is a number or a `bool` (RFC 0020).
            Expr::Unary { operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => {
                self.value(operand);
                Loans::new()
            }
            Expr::Paren { inner, .. } => self.value(inner),
            Expr::Addr { operand, span } | Expr::AddrM { operand, span } => {
                let places = self.place(operand);
                let own = Family::Borrow(span.start, span.end);
                let mut fresh = Vec::new();
                let mut out = Loans::new();
                for (root, path, fam) in &places {
                    let loan = Loan {
                        root: *root,
                        path: path.clone(),
                        family: fam.unwrap_or(own),
                        mutable: matches!(e, Expr::AddrM { .. }),
                    };
                    if fam.is_none() {
                        fresh.push(loan.clone());
                    }
                    out.insert(loan);
                }
                if !fresh.is_empty() {
                    let text = self.text(e);
                    self.fresh.push(Fresh {
                        loans: fresh,
                        span: span.clone(),
                        text,
                    });
                }
                out
            }
            Expr::Deref { operand, .. } => {
                let v = self.value_raw(operand);
                self.contents(&Self::as_places(v))
            }
            Expr::Field { base, field, .. } => match self.is_pointer(base) {
                Some(false) => self.value_raw(base),
                Some(true) => {
                    let v = self.value_raw(base);
                    let mut p = Self::as_places(v);
                    for (_, path, _) in &mut p {
                        path.push(field.clone());
                    }
                    self.contents(&p)
                }
                None => {
                    let v = self.value_raw(base);
                    let mut out = self.contents(&Self::as_places(v.clone()));
                    out.extend(v);
                    out
                }
            },
            Expr::At { base, index, .. } => {
                self.value(index);
                match self.is_pointer(base) {
                    Some(false) => self.value_raw(base),
                    Some(true) => {
                        let v = self.value_raw(base);
                        self.contents(&Self::as_places(v))
                    }
                    None => {
                        let v = self.value_raw(base);
                        let mut out = self.contents(&Self::as_places(v.clone()));
                        out.extend(v);
                        out
                    }
                }
            }
            Expr::Cast { expr, .. } => self.value(expr),
            Expr::Some { value, .. } | Expr::Ok { value, .. } | Expr::Err { value, .. } => {
                self.value(value)
            }
            Expr::UnwrapOr { value, default, .. } => {
                let mut l = self.value(value);
                l.extend(self.value(default));
                l
            }
            // An integer: it holds no loan.
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.value(a);
                }
                Loans::new()
            }
            Expr::StructLit { fields, .. } => {
                let mut parts = Vec::new();
                for f in fields {
                    let l = self.reach_of(&f.value);
                    parts.push((format!("field `{}`", f.name), &f.value, l));
                }
                self.exclusive(&parts, "this struct literal", None);
                let mut out = Loans::new();
                for (_, _, l) in parts {
                    out.extend(l);
                }
                out
            }
            Expr::ArrayLit { elems, .. } => {
                let mut out = Loans::new();
                for x in elems {
                    out.extend(self.value(x));
                }
                out
            }
            // `at(s, lo..hi)` (RFC 0022) reaches what `s` reaches; of an
            // array, the array itself: a borrow of it, like `addr`. A slice
            // can't write in this rule (see `writes`), so the loan is
            // shared, and a slice and an `mref` of one array can't be held
            // or passed together.
            Expr::SubSlice { base, lo, hi, span } => {
                self.value(lo);
                self.value(hi);
                if let Some(TypeExpr::Slice(_)) = self.ty(base) {
                    return self.value_raw(base);
                }
                let places = self.place(base);
                let own = Family::Borrow(span.start, span.end);
                let mut fresh = Vec::new();
                let mut out = Loans::new();
                for (root, path, fam) in &places {
                    let loan = Loan {
                        root: *root,
                        path: path.clone(),
                        family: fam.unwrap_or(own),
                        mutable: false,
                    };
                    if fam.is_none() {
                        fresh.push(loan.clone());
                    }
                    out.insert(loan);
                }
                if !fresh.is_empty() {
                    let text = self.text(e);
                    self.fresh.push(Fresh {
                        loans: fresh,
                        span: span.clone(),
                        text,
                    });
                }
                out
            }
            Expr::Call { callee, args, span } => self.call(callee, args, span),
        }
    }

    /// The roots `e`'s value points to directly (no stores, no checks:
    /// the walk already did them).
    fn value_roots(&mut self, e: &Expr) -> Vec<Root> {
        let report = std::mem::replace(&mut self.report, false);
        let fresh = self.fresh.len();
        let roots = self.value(e).into_iter().map(|l| l.root).collect();
        self.fresh.truncate(fresh);
        self.report = report;
        roots
    }

    /// `e`'s loans and everything reachable from them.
    fn reach_of(&mut self, e: &Expr) -> Loans {
        let l = self.value(e);
        if self.ty(e).is_some_and(|t| self.pointee_ref_free(t)) {
            return l;
        }
        self.reach(&l)
    }

    /// Is `ty` a reference to something that holds no reference
    /// (`mref(usize)`, `ref(Vec[u8])`)? Nothing is reachable through it
    /// beyond what it points to.
    fn pointee_ref_free(&self, ty: &TypeExpr) -> bool {
        matches!(ty, TypeExpr::Ref(t) | TypeExpr::Mref(t) | TypeExpr::Slice(t)
            if !self.info.holds_ref(t))
    }

    /// A call: no two arguments may overlap where either can write; the
    /// result may reach anything the arguments reach; and a callee may
    /// store what one argument reaches through another, writable one.
    fn call(&mut self, callee: &Expr, args: &[Expr], span: &Span) -> Loans {
        let formals: Option<Vec<TypeExpr>> = match self.ty(callee) {
            Some(TypeExpr::Fn { params, .. }) => Some(params.clone()),
            _ => None,
        };
        let mut parts: Vec<(String, &Expr, Loans)> = Vec::new();
        let name = match callee {
            Expr::Field { base, field, .. } => {
                // `x.m(args)`: a value receiver is passed by (shared)
                // reference, so the callee reaches its storage.
                let mut l = self.reach_of(base);
                if self.is_pointer(base) != Some(true) && is_place(base) {
                    let p = self.place(base);
                    let mut as_loans = Loans::new();
                    for (root, path, fam) in p {
                        as_loans.insert(Loan {
                            root,
                            path,
                            family: fam.unwrap_or(Family::Borrow(span.start, span.end)),
                            mutable: false,
                        });
                    }
                    l.extend(self.reach(&as_loans));
                }
                parts.push(("the receiver".to_string(), base.as_ref(), l));
                field.clone()
            }
            Expr::Ident { name, .. } => {
                self.value(callee);
                name.clone()
            }
            other => {
                self.value(other);
                "the function".to_string()
            }
        };
        let offset = parts.len();
        for (i, a) in args.iter().enumerate() {
            let l = self.reach_of(a);
            parts.push((format!("argument {}", i + 1), a, l));
        }
        // Stores a callee may do through writable arguments (as in the
        // escape analysis), so what locals hold stays an over-
        // approximation.
        let writable: Vec<Writable> = parts
            .iter()
            .map(|(_, a, _)| match self.ty(a) {
                Some(t) => self.info.writable(t),
                None => Writable::Deep,
            })
            .collect();
        // Where each argument lets the callee store: what it points to
        // directly, or (`Deep`) everything it reaches.
        let direct: Vec<Vec<Root>> = parts
            .iter()
            .zip(&writable)
            .map(|((_, a, reach), w)| match w {
                Writable::Deep => reach.iter().map(|l| l.root).collect(),
                _ => self.value_roots(a),
            })
            .collect();
        for (i, w) in writable.iter().enumerate() {
            if *w == Writable::No {
                continue;
            }
            // What the callee could store there: whatever the other
            // arguments reach, and this argument's own references if its
            // type allows a self-reference.
            let mut incoming = Loans::new();
            for (j, (_, _, l)) in parts.iter().enumerate() {
                if j != i {
                    incoming.extend(l.iter().cloned());
                }
            }
            let self_flow = self.ty(parts[i].1).is_none_or(|t| self.info.self_flow(t));
            if self_flow {
                incoming.extend(parts[i].2.iter().cloned());
            }
            if incoming.is_empty() {
                continue;
            }
            for t in direct[i].clone() {
                self.store(t, &incoming);
            }
        }
        // An `mref` passed where the callee expects a `ref` only reads.
        for (k, part) in parts.iter_mut().enumerate() {
            let formal = k
                .checked_sub(offset)
                .and_then(|i| formals.as_ref().and_then(|f| f.get(i)));
            if let (Some(TypeExpr::Ref(_)), Some(TypeExpr::Mref(inner))) = (formal, self.ty(part.1))
                && !self.writes(&TypeExpr::Ref(inner.clone()))
            {
                part.2 = shared(std::mem::take(&mut part.2));
            }
        }
        let what = format!("this call to `{}`", name.replace("__", "::"));
        self.exclusive(&parts, &what, Some(span));
        let mut out = Loans::new();
        for (_, _, l) in parts {
            out.extend(l);
        }
        out
    }

    /// Report the first pair of `parts` that reach overlapping places
    /// where either can write.
    ///
    /// `call`: the call's span. What locals hold is a flow-insensitive
    /// union, so it includes what this very call stores (`vec::push(
    /// addrm(refs), addrm(x))` puts `x` in `refs`): a loan from a borrow
    /// written in this call's own arguments, met again through what
    /// another argument holds, is that store, not an alias.
    fn exclusive(&mut self, parts: &[(String, &Expr, Loans)], what: &str, call: Option<&Span>) {
        if !self.report || self.unsafe_depth > 0 {
            return;
        }
        if crate::fault::active("noalias-call-args-ignored") {
            return;
        }
        let both = crate::fault::active("noalias-shared-never-conflicts");
        for j in 0..parts.len() {
            for i in 0..j {
                let clash = parts[i].2.iter().find_map(|a| {
                    parts[j]
                        .2
                        .iter()
                        .find(|b| {
                            let own_store = a.family == b.family
                                && matches!(
                                    (a.family, call),
                                    (Family::Borrow(s, e), Some(c)) if c.start <= s && e <= c.end
                                );
                            !own_store
                                && overlaps(a, b)
                                && if both {
                                    a.mutable && b.mutable
                                } else {
                                    a.mutable || b.mutable
                                }
                        })
                        .map(|b| (a, b))
                });
                let Some((a, b)) = clash else { continue };
                let (w, o, loan) = if a.mutable { (i, j, a) } else { (j, i, b) };
                let place = self.render(loan);
                let (wn, we, _) = &parts[w];
                let (on, oe, _) = &parts[o];
                let message = format!(
                    "{} gets an `mref` to `{}` ({} `{}`) and another reference to it ({} `{}`): \
                     an `mref` is exclusive",
                    what,
                    place,
                    wn,
                    self.text(we),
                    on,
                    self.text(oe)
                );
                let hint = format!(
                    "while a call holds an `mref` to `{place}`, no other argument may reach \
                     `{place}` or anything inside it. Pass only the `mref` (the callee can read \
                     through it); or copy what the other argument needs first (`let n = \
                     vec::len(addr(v));`, `let c = vec::clone(addr(v));`); or borrow disjoint \
                     fields (`addrm(p.a)` with `addr(p.b)`)"
                );
                let span = if j == o { oe.span() } else { we.span() };
                self.findings.push(Finding {
                    message,
                    hint,
                    span,
                });
                return;
            }
        }
    }

    // === Rendering ===

    fn render(&self, l: &Loan) -> String {
        let mut s = match l.root {
            Root::Local(id) => self.locals[id].name.clone(),
            Root::Pointee(id) => format!("deref({})", self.locals[id].name),
        };
        for p in &l.path {
            s.push('.');
            s.push_str(p);
        }
        s
    }

    fn text(&self, e: &Expr) -> String {
        let sp = e.span();
        self.source
            .get(sp.start..sp.end)
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| !t.is_empty() && t.len() <= 60)
            .unwrap_or_else(|| "...".to_string())
    }

    fn line_of(&self, span: &Span) -> String {
        match self.source.get(..span.start) {
            Some(pre) => (pre.matches('\n').count() + 1).to_string(),
            None => "?".to_string(),
        }
    }
}

fn is_place(e: &Expr) -> bool {
    matches!(
        strip(e),
        Expr::Ident { .. } | Expr::Field { .. } | Expr::At { .. } | Expr::Deref { .. }
    )
}

fn stmt_span(s: &Stmt) -> Span {
    match s {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::If { span, .. }
        | Stmt::IfLet { span, .. }
        | Stmt::Match { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Switch { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Defer { span, .. }
        | Stmt::Expr { span, .. }
        | Stmt::Discard { span, .. }
        | Stmt::Unsafe { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::GhostLet { span, .. } => span.clone(),
        Stmt::Block(b) => b.span.clone(),
    }
}
