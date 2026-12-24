//! Move semantics for values that own heap memory (#217, RFC 0008,
//! since 1.5).
//!
//! A value of an **owning** type has exactly one owner. Owning types are
//! the structs with a writable raw-pointer field (`rawm(T)`: the
//! prelude's `Vec`, `HashMap`, `Deque`, and FFI handles such as a
//! SQLite connection), the structs that implement `Drop`, and every
//! type that holds one of those by value (`Str`, `HashSet`, `Regex`,
//! `Sha256`, a user struct with a `Str` field, `opt(Vec[i32])`, an
//! array of them). Everything else (integers, enums, references, raw
//! pointers, plain structs) is copied as before.
//!
//! For an owning value:
//!
//! - assigning it, passing it by value, returning it, or putting it in a
//!   struct, `opt` or `res` **moves** it out of its place. Using the
//!   place again (reading, borrowing, moving) before assigning it a new
//!   value is an error;
//! - it can't be moved out of memory reached through a reference or a
//!   raw pointer (`deref(p)`, `p.items` for `p: ref(S)`), or out of an
//!   array element, since that memory keeps its copy;
//! - the prelude's release functions (`vec::release`, `str::dispose`,
//!   ...) consume a local passed as `addrm(x)`: `x` counts as moved
//!   afterwards, so a use after release or a second release is an
//!   error. (Through a reference the release leaves the value empty, so
//!   a later use is safe.)
//! - a `let` of a type that implements `Drop` can't be moved at all: it
//!   is dropped when its scope ends.
//!
//! The analysis is flow-sensitive (per path, joined at control-flow
//! merges and iterated to a fixpoint over loops), and tracks fields of
//! locals separately (`s.items` can be moved out of a local `s`, which
//! then can't be used whole). `defer` bodies are checked at each exit
//! they run on.
//!
//! **Generic functions** are checked once, with their type parameters
//! opaque. Where a body would copy a value of a type parameter `T` (move
//! it out of borrowed memory, or use it after moving it), the function
//! is recorded as *copying* `T`; a call that instantiates `T` with an
//! owning type is an error (see [`check_generic_calls`]). The prelude's
//! containers read their elements through raw pointers, so `vec::get`,
//! `hashmap::lookup`, `vec::clone`, ... copy their element types, while
//! the functions that move an element out (`vec::pop`, ...) are listed
//! in [`MOVES_OUT`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::{Block, ElseBranch, Expr, FnDecl, ForInit, ForStep, Stmt, StructDecl, TypeExpr};
use crate::diag::CompileError;
use crate::lexer::Span;

use super::table::FnTypes;

/// The prelude functions that consume the local they are given as
/// `addrm(x)`: after the call `x` counts as moved. Each one leaves the
/// value empty, so through a reference (where the checker can't follow
/// the owner) a later use is still safe.
pub(crate) const RELEASES: &[&str] = &[
    "vec__release",
    "vec__dispose",
    "vec__release_with",
    "hashmap__release_map",
    "hashmap__release_map_with",
    "hashset__release",
    "hashset__release_with",
    "deque__release",
    "deque__release_with",
    "str__dispose",
    "regex__release",
    "json__release_builder",
    "crypto__sha256_finish",
    "csv__release_record",
    "csv__release_reader",
];

/// Prelude types that own something without holding a `rawm` pointer:
/// an OS socket, closed exactly once. A copy closed twice could close a
/// descriptor the program has since opened again.
pub(crate) const OWNING_EXTRA: &[&str] = &["TcpListener", "TcpConn"];

/// Generic prelude functions whose raw-pointer reads of an element do
/// not copy it out: they move it (out of the container, or to another
/// slot of it: `pop`, `swap`, `sort`, `insert_at`, growing a buffer), or
/// make a temporary copy that never leaves the function (comparing it
/// with `eq` / `less_than`, which take references). Slots past the
/// length (`with_capacity`'s seed copies, an element moved one place
/// left) are never read. Audited by hand; every other generic function
/// that reads a `T` out of memory it doesn't own counts as copying `T`.
pub(crate) const MOVES_OUT: &[&str] = &[
    "vec__with_capacity",
    "vec__pop",
    "vec__swap",
    "vec__insert_at",
    "vec__remove_at",
    "vec__replace",
    "vec__reverse",
    "vec__sort",
    "vec__dedup",
    "vec__find_index",
    "vec__contains",
    "vec__binary_search",
    "hashmap__hm_find_slot",
    "hashmap__hm_rehash",
    "hashmap__put",
    "hashmap__drop_key",
    "hashmap__remove_with",
    "deque__grow",
    "deque__pop_back",
    "deque__pop_front",
];

/// Is a type owning? `Maybe` when it depends on the (opaque) type
/// parameters it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Own {
    No,
    Maybe(BTreeSet<String>),
    Yes,
}

impl Own {
    fn join(self, other: Own) -> Own {
        match (self, other) {
            (Own::Yes, _) | (_, Own::Yes) => Own::Yes,
            (Own::Maybe(mut a), Own::Maybe(b)) => {
                a.extend(b);
                Own::Maybe(a)
            }
            (Own::Maybe(a), Own::No) | (Own::No, Own::Maybe(a)) => Own::Maybe(a),
            (Own::No, Own::No) => Own::No,
        }
    }

    fn is_no(&self) -> bool {
        matches!(self, Own::No)
    }
}

/// The type facts the pass needs.
pub(crate) struct OwnInfo<'a> {
    pub structs: &'a HashMap<String, StructDecl>,
    /// Types with an `impl Drop`.
    pub drops: &'a HashSet<String>,
    /// Enums by canonical name: one with an owning payload is owning
    /// (RFC 0011).
    pub enums: &'a HashMap<String, crate::ast::EnumDecl>,
}

impl OwnInfo<'_> {
    /// Does a value of type `ty` own heap memory (or another resource
    /// that must be released once)? `params` are the opaque type
    /// parameters in scope.
    pub(crate) fn own(&self, ty: &TypeExpr, params: &HashSet<String>) -> Own {
        self.own_in(ty, params, &mut HashSet::new())
    }

    fn own_in(&self, ty: &TypeExpr, params: &HashSet<String>, seen: &mut HashSet<String>) -> Own {
        match ty {
            TypeExpr::Ref(_)
            | TypeExpr::Mref(_)
            | TypeExpr::Slice(_)
            | TypeExpr::Raw(_)
            | TypeExpr::Rawm(_)
            | TypeExpr::Fn { .. }
            | TypeExpr::Primitive(_)
            | TypeExpr::Void
            | TypeExpr::Infer => Own::No,
            TypeExpr::Own(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) | TypeExpr::Untrusted(t) => {
                self.own_in(t, params, seen)
            }
            TypeExpr::Res(a, b) => self
                .own_in(a, params, seen)
                .join(self.own_in(b, params, seen)),
            TypeExpr::Named(n) if params.contains(n) => Own::Maybe(BTreeSet::from([n.clone()])),
            TypeExpr::Named(n) => self.struct_own(n, &[], params, seen),
            TypeExpr::NamedGeneric(n, args) => self.struct_own(n, args, params, seen),
        }
    }

    fn struct_own(
        &self,
        name: &str,
        args: &[TypeExpr],
        params: &HashSet<String>,
        seen: &mut HashSet<String>,
    ) -> Own {
        if self.drops.contains(name) {
            return Own::Yes;
        }
        let Some(decl) = self.structs.get(name) else {
            // An enum owns what its payloads own (RFC 0011).
            // A generic enum's payloads are read at the type's arguments
            // (`Opt2[Str]` owns a `Str`), once per instantiation.
            if let Some(e) = self.enums.get(name) {
                if !seen.insert(format!("{}{:?}", name, args)) {
                    return Own::No;
                }
                let mut out = Own::No;
                for t in &crate::typecheck::payload_types(e, args) {
                    out = out.join(self.own_in(t, params, seen));
                }
                return out;
            }
            // An opaque FFI type or a name this pass can't see: nothing to
            // own by value.
            return Own::No;
        };
        if OWNING_EXTRA.contains(&name) && decl.span.start >= crate::diag::files::PRELUDE_BASE {
            return Own::Yes;
        }
        let key = format!("{}{:?}", name, args);
        if !seen.insert(key) {
            return Own::No;
        }
        let subst: HashMap<String, TypeExpr> = decl
            .generics
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut out = Own::No;
        for f in &decl.fields {
            if matches!(f.ty, TypeExpr::Rawm(_)) {
                return Own::Yes;
            }
            out = out.join(self.own_in(&super::substitute(&f.ty, &subst), params, seen));
            if out == Own::Yes {
                return out;
            }
        }
        out
    }

    /// The struct a `let` of type `ty` would be dropped as, if it
    /// implements `Drop` (mono drops `let`s of such types at scope end).
    pub(crate) fn drop_type(&self, ty: &TypeExpr) -> Option<String> {
        match ty {
            TypeExpr::Named(n) | TypeExpr::NamedGeneric(n, _) if self.drops.contains(n) => {
                Some(n.clone())
            }
            _ => None,
        }
    }
}

/// Names visible at a point, one list per open scope.
type ScopeNames = Vec<Vec<(String, usize)>>;

/// What a place expression denotes.
enum Place {
    /// A local, or a field of one (by value).
    Local(Path),
    /// Memory reached through a pointer, or an array element.
    Borrowed,
    /// A temporary (a call's result, a constant).
    Temp,
}

/// A place rooted at a local: the local, then field names.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    root: usize,
    fields: Vec<String>,
}

impl Path {
    fn is_prefix_of(&self, other: &Path) -> bool {
        self.root == other.root
            && self.fields.len() <= other.fields.len()
            && self.fields.iter().zip(&other.fields).all(|(a, b)| a == b)
    }

    fn overlaps(&self, other: &Path) -> bool {
        self.is_prefix_of(other) || other.is_prefix_of(self)
    }
}

/// How a path came to be moved.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MoveRec {
    /// Where (span start, end).
    at: (usize, usize),
    /// By a release function rather than a move.
    released: bool,
    /// `Some(params)` when the moved value is owning only if one of the
    /// enclosing generic function's type parameters is.
    maybe: Option<BTreeSet<String>>,
}

type Moves = BTreeMap<Path, MoveRec>;
/// `None`: unreachable.
type State = Option<Moves>;

fn join(a: State, b: State) -> State {
    match (a, b) {
        (None, x) | (x, None) => x,
        // Only what both paths moved stays moved.
        (Some(mut a), Some(b)) if crate::fault::active("moves-join-forgets") => {
            a.retain(|p, _| b.contains_key(p));
            Some(a)
        }
        (Some(mut a), Some(b)) => {
            for (p, r) in b {
                a.entry(p).or_insert(r);
            }
            Some(a)
        }
    }
}

struct Local {
    name: String,
    ty: Option<TypeExpr>,
    /// A `let` of a `Drop` type: dropped at scope end, so never moved.
    pinned: Option<String>,
}

struct Scope {
    names: Vec<(String, usize)>,
    /// `defer` bodies registered in this scope, with the names visible
    /// where each was registered.
    defers: Vec<(Block, ScopeNames)>,
    /// Number of locals when the scope opened.
    base: usize,
}

struct LoopCtx {
    /// Index into `scopes` of the first scope inside the loop.
    scope_len: usize,
    /// Locals declared before the loop.
    base: usize,
    breaks: State,
    continues: State,
    /// A `switch`: `continue` goes to the enclosing loop.
    is_switch: bool,
}

/// What one function's check found.
pub(crate) struct FnMoves {
    pub errors: Vec<CompileError>,
    /// The type parameters this (generic) function copies, each with the
    /// first place it does and how.
    pub copies: BTreeMap<String, (Span, String)>,
}

struct Walker<'a> {
    info: &'a OwnInfo<'a>,
    types: Option<&'a FnTypes>,
    params: HashSet<String>,
    source: &'a str,
    /// Method calls (by span) whose receiver is passed by value.
    by_value_receivers: &'a HashSet<(usize, usize)>,
    locals: Vec<Local>,
    scopes: Vec<Scope>,
    loops: Vec<LoopCtx>,
    unsafe_depth: usize,
    findings: Vec<(Span, String, String)>,
    seen: HashSet<(usize, usize, String)>,
    copies: BTreeMap<String, (Span, String)>,
    /// A prelude function listed in [`MOVES_OUT`]: its copies of type
    /// parameters are moves, by audit.
    trusted_moves: bool,
}

/// Check one function.
pub(crate) fn check_fn(
    f: &FnDecl,
    key: &str,
    types: Option<&FnTypes>,
    info: &OwnInfo<'_>,
    params: HashSet<String>,
    by_value_receivers: &HashSet<(usize, usize)>,
    source: &str,
) -> FnMoves {
    let in_prelude = f.span.start >= crate::diag::files::PRELUDE_BASE;
    let mut w = Walker {
        info,
        types,
        params,
        source,
        by_value_receivers,
        locals: Vec::new(),
        scopes: Vec::new(),
        loops: Vec::new(),
        unsafe_depth: usize::from(f.is_unsafe),
        findings: Vec::new(),
        seen: HashSet::new(),
        copies: BTreeMap::new(),
        trusted_moves: in_prelude && MOVES_OUT.contains(&key),
    };
    w.scopes.push(Scope {
        names: Vec::new(),
        defers: Vec::new(),
        base: 0,
    });
    for p in &f.params {
        w.declare(&p.name, Some(p.ty.clone()), false);
    }
    let end = w.block(&f.body, Some(Moves::new()));
    let _ = end;
    let errors = w
        .findings
        .into_iter()
        .map(|(span, msg, hint)| CompileError::type_error_with_hint(msg, span, source, hint))
        .collect();
    let copies = if w.trusted_moves {
        BTreeMap::new()
    } else {
        w.copies
    };
    FnMoves { errors, copies }
}

impl Walker<'_> {
    fn declare(&mut self, name: &str, ty: Option<TypeExpr>, is_let: bool) -> usize {
        let pinned = if is_let {
            ty.as_ref().and_then(|t| self.info.drop_type(t))
        } else {
            None
        };
        let id = self.locals.len();
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            pinned,
        });
        self.scopes
            .last_mut()
            .expect("a scope is open")
            .names
            .push((name.to_string(), id));
        id
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|s| s.names.iter().rev())
            .find(|(n, _)| n == name)
            .map(|(_, id)| *id)
    }

    fn line_of(&self, at: (usize, usize)) -> String {
        if at.1 <= self.source.len() && at.0 < crate::diag::files::PRELUDE_BASE {
            let line = self.source[..at.0].matches('\n').count() + 1;
            format!(" on line {line}")
        } else {
            String::new()
        }
    }

    fn find(&mut self, span: &Span, msg: String, hint: String) {
        if self.seen.insert((span.start, span.end, msg.clone())) {
            self.findings.push((span.clone(), msg, hint));
        }
    }

    fn copy(&mut self, params: &BTreeSet<String>, span: &Span, how: String) {
        for p in params {
            self.copies
                .entry(p.clone())
                .or_insert_with(|| (span.clone(), how.clone()));
        }
    }

    /// The type of `e`: a local's declared type, else the checker's.
    fn type_of(&self, e: &Expr) -> Option<TypeExpr> {
        match e {
            Expr::Ident { name, .. } => match self.lookup(name) {
                Some(id) => self.locals[id].ty.clone(),
                None => self.types.and_then(|t| t.get(e)).cloned(),
            },
            Expr::Paren { inner, .. } => self.type_of(inner),
            _ => self.types.and_then(|t| t.get(e)).cloned(),
        }
    }

    /// Is `e`'s value owning? An expression whose type the checker
    /// didn't record counts as owning (the safe answer).
    fn own_of(&self, e: &Expr) -> Own {
        match e {
            Expr::Ident { name, .. } if self.lookup(name).is_none() => return Own::No,
            _ => {}
        }
        match self.type_of(e) {
            Some(t) => self.info.own(&t, &self.params),
            None => Own::Yes,
        }
    }

    /// Does field access / `at` on `e` go through a pointer?
    fn is_pointer(&self, e: &Expr) -> bool {
        match self.type_of(e) {
            Some(t) => matches!(
                t,
                TypeExpr::Ref(_)
                    | TypeExpr::Mref(_)
                    | TypeExpr::Slice(_)
                    | TypeExpr::Raw(_)
                    | TypeExpr::Rawm(_)
            ),
            None => true,
        }
    }

    fn is_raw(&self, e: &Expr) -> bool {
        matches!(
            self.type_of(e),
            Some(TypeExpr::Raw(_)) | Some(TypeExpr::Rawm(_))
        )
    }

    /// The local-rooted path `e` denotes, if any.
    fn path(&self, e: &Expr) -> Option<Path> {
        match e {
            Expr::Ident { name, .. } => self.lookup(name).map(|root| Path {
                root,
                fields: Vec::new(),
            }),
            Expr::Paren { inner, .. } => self.path(inner),
            Expr::Field { base, field, .. } if !self.is_pointer(base) => {
                let mut p = self.path(base)?;
                p.fields.push(field.clone());
                Some(p)
            }
            _ => None,
        }
    }

    fn describe(&self, p: &Path) -> String {
        let mut s = self.locals[p.root].name.clone();
        for f in &p.fields {
            s.push('.');
            s.push_str(f);
        }
        s
    }

    fn type_desc(&self, e: &Expr) -> String {
        self.type_of(e)
            .map(|t| format!("`{}`", t))
            .unwrap_or_else(|| "its type".to_string())
    }

    // === Statements ===

    fn block(&mut self, b: &Block, st: State) -> State {
        self.open_scope();
        let st = self.stmts(&b.stmts, st);
        self.close_scope(st)
    }

    fn open_scope(&mut self) {
        let base = self.locals.len();
        self.scopes.push(Scope {
            names: Vec::new(),
            defers: Vec::new(),
            base,
        });
    }

    /// Leave the innermost scope by falling through its end: run its
    /// defers, then forget its locals.
    fn close_scope(&mut self, st: State) -> State {
        let n = self.scopes.len();
        let st = self.run_defers(n - 1, st);
        let scope = self.scopes.pop().expect("a scope is open");
        st.map(|mut m| {
            m.retain(|p, _| p.root < scope.base);
            m
        })
    }

    /// Run the defers of scopes `from..` (innermost first) on `st`.
    fn run_defers(&mut self, from: usize, mut st: State) -> State {
        if st.is_none() || crate::fault::active("moves-defer-ignored") {
            return st;
        }
        let mut i = self.scopes.len();
        while i > from {
            i -= 1;
            let defers: Vec<(Block, ScopeNames)> =
                self.scopes[i].defers.iter().rev().cloned().collect();
            for (body, names) in defers {
                // Resolve names as they were where the defer was written.
                let saved: ScopeNames = self.scopes.iter().map(|s| s.names.clone()).collect();
                for (s, n) in self.scopes.iter_mut().zip(names.iter()) {
                    s.names = n.clone();
                }
                st = self.block(&body, st);
                for (s, n) in self.scopes.iter_mut().zip(saved) {
                    s.names = n;
                }
            }
        }
        st
    }

    fn stmts(&mut self, stmts: &[Stmt], mut st: State) -> State {
        for s in stmts {
            if st.is_none() {
                break;
            }
            st = self.stmt(s, st);
        }
        st
    }

    fn stmt(&mut self, s: &Stmt, st: State) -> State {
        let mut m = st?;
        match s {
            Stmt::Let { name, ty, init, .. } => {
                self.value(init, &mut m);
                self.declare(name, Some(ty.clone()), true);
                Some(m)
            }
            Stmt::GhostLet { name, ty, .. } => {
                self.declare(name, Some(ty.clone()), false);
                Some(m)
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.value(rhs, &mut m);
                self.assign_target(lhs, &mut m);
                Some(m)
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.value(cond, &mut m);
                let then = self.block(then_block, Some(m.clone()));
                let els = match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b, Some(m)),
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s, Some(m)),
                    None => Some(m),
                };
                join(then, els)
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                // Binders are by value (RFC 0011): an arm that binds an
                // owning payload moves the scrutinee (a local) in that arm,
                // and can't take it out of borrowed memory.
                let scr_ty = self.type_of(scrutinee);
                let through_ref = matches!(scr_ty, Some(TypeExpr::Ref(_) | TypeExpr::Mref(_)));
                let place = if through_ref {
                    self.value(scrutinee, &mut m);
                    Place::Borrowed
                } else {
                    let p = self.place(scrutinee, &mut m);
                    if let Place::Local(path) = &p {
                        self.use_path(path, scrutinee, &m);
                    }
                    p
                };
                let mut out: State = None;
                for arm in arms {
                    let binders = scr_ty
                        .as_ref()
                        .and_then(|t| {
                            crate::typecheck::binder_types(self.info.enums, t, &arm.pattern.kind)
                        })
                        .unwrap_or_default();
                    let mut am = m.clone();
                    let mut owning: Option<TypeExpr> = None;
                    let mut own = Own::No;
                    for (_, t) in &binders {
                        let o = self.info.own(t, &self.params);
                        if o == Own::Yes && owning.is_none() {
                            owning = Some(t.clone());
                        }
                        own = own.join(o);
                    }
                    if !own.is_no() {
                        match &place {
                            Place::Local(path) => {
                                self.do_move(path.clone(), scrutinee, own, false, &mut am)
                            }
                            Place::Borrowed => {
                                if let Some(t) = owning
                                    && self.unsafe_depth == 0
                                    && !crate::fault::active("moves-borrowed-copy-ok")
                                {
                                    self.find(
                                        &arm.pattern.span,
                                        format!(
                                            "cannot move a `{}` value out of memory behind a \
                                             reference: it would leave two owners of the same \
                                             heap memory",
                                            t
                                        ),
                                        "ignore that payload with `_`, match an owned value \
                                         (which moves it), or keep the data in an arena and \
                                         match on indices"
                                            .to_string(),
                                    );
                                } else if let Own::Maybe(ps) = &own
                                    && !crate::fault::active("moves-borrowed-copy-ok")
                                {
                                    // A generic enum's payload of type `T`
                                    // (RFC 0011): binding it copies a `T`
                                    // out of borrowed memory, so a call
                                    // with an owning `T` is refused (#217).
                                    let span = arm.pattern.span.clone();
                                    let how = format!(
                                        "binds a payload out of borrowed memory in a `match` arm{}",
                                        self.line_of((span.start, span.end))
                                    );
                                    self.copy(ps, &span, how);
                                }
                            }
                            Place::Temp => {}
                        }
                    }
                    self.open_scope();
                    for (n, t) in binders {
                        self.declare(&n, Some(t), false);
                    }
                    let st = self.block(&arm.body, Some(am));
                    let st = self.close_scope(st);
                    out = join(out, st);
                }
                out
            }
            Stmt::IfLet {
                name,
                expr,
                then_block,
                else_name,
                else_block,
                pattern,
                ..
            } => {
                // The scrutinee is moved only into a binding that owns
                // something: `if let ok(db) = r` moves `r` in the then
                // branch, not where `r` held an `err`.
                let (then_ty, else_ty) = self.if_let_types(*pattern, expr);
                let own_of = |w: &Self, t: &Option<TypeExpr>| match t {
                    Some(t) => w.info.own(t, &w.params),
                    None => Own::Yes,
                };
                // `if let some(_) = o` binds nothing (a `match` over an
                // `opt` / `res` arm with `_`, RFC 0011).
                let then_own = if name == "_" {
                    Own::No
                } else {
                    own_of(self, &then_ty)
                };
                let else_own = if else_name.is_some() {
                    own_of(self, &else_ty)
                } else {
                    Own::No
                };
                let mut then_m = m;
                let mut else_m: Moves;
                match self.place(expr, &mut then_m) {
                    Place::Local(path) => {
                        self.use_path(&path, expr, &then_m);
                        else_m = then_m.clone();
                        if !then_own.is_no() {
                            self.do_move(path.clone(), expr, then_own, false, &mut then_m);
                        }
                        if !else_own.is_no() {
                            self.do_move(path, expr, else_own, false, &mut else_m);
                        }
                    }
                    Place::Borrowed => {
                        if !then_own.is_no() || !else_own.is_no() {
                            self.copy_out(expr, &mut then_m);
                        }
                        else_m = then_m.clone();
                    }
                    Place::Temp => else_m = then_m.clone(),
                }
                let then = self.bound_block(name, then_ty, then_block, Some(then_m));
                let els = match else_block {
                    Some(b) => match else_name {
                        Some(n) => self.bound_block(n, else_ty, b, Some(else_m)),
                        None => self.block(b, Some(else_m)),
                    },
                    None => Some(else_m),
                };
                join(then, els)
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                let specs = loop_specs(invariants, decreases);
                self.looping(Some(m), &specs, Some(cond), body, None)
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
                self.open_scope();
                match init {
                    Some(ForInit::Let { name, ty, init }) => {
                        self.value(init, &mut m);
                        self.declare(name, Some(ty.clone()), false);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.value(rhs, &mut m);
                        self.assign_target(lhs, &mut m);
                    }
                    Some(ForInit::Call(e)) => self.value(e, &mut m),
                    None => {}
                }
                let specs = loop_specs(invariants, decreases);
                let out = self.looping(Some(m), &specs, cond.as_ref(), body, step.as_ref());
                self.close_scope(out)
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.value(expr, &mut m);
                let base = self.locals.len();
                self.loops.push(LoopCtx {
                    scope_len: self.scopes.len(),
                    base,
                    breaks: None,
                    continues: None,
                    is_switch: true,
                });
                // Cases don't fall through (each ends in a C `break`):
                // each starts from the entry state, and the switch ends
                // in the join of their ends (and of the entry, with no
                // `default`).
                let mut out: State = None;
                for c in cases {
                    self.open_scope();
                    let st = self.stmts(&c.stmts, Some(m.clone()));
                    let end = self.close_scope(st);
                    out = join(out, end);
                }
                out = match default {
                    Some(d) => {
                        self.open_scope();
                        let st = self.stmts(d, Some(m));
                        let end = self.close_scope(st);
                        join(out, end)
                    }
                    None => join(out, Some(m)),
                };
                let ctx = self.loops.pop().expect("switch context");
                out = join(out, ctx.breaks);
                out
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.value(v, &mut m);
                }
                self.run_defers(0, Some(m));
                None
            }
            Stmt::Break { .. } => {
                self.exit_to_loop(m, false);
                None
            }
            Stmt::Continue { .. } => {
                self.exit_to_loop(m, true);
                None
            }
            Stmt::Defer { body, .. } => {
                let names: ScopeNames = self.scopes.iter().map(|s| s.names.clone()).collect();
                self.scopes
                    .last_mut()
                    .expect("a scope is open")
                    .defers
                    .push((body.clone(), names));
                Some(m)
            }
            Stmt::Unsafe { body, .. } => {
                self.unsafe_depth += 1;
                let out = self.block(body, Some(m));
                self.unsafe_depth -= 1;
                out
            }
            Stmt::Block(b) => self.block(b, Some(m)),
            Stmt::Expr { expr, .. }
            | Stmt::Discard { expr, .. }
            | Stmt::Assert { cond: expr, .. } => {
                self.value(expr, &mut m);
                Some(m)
            }
        }
    }

    /// `break` / `continue`: run the defers of the scopes being left and
    /// hand the state to the statement it leaves. A `break` leaves the
    /// innermost loop or `switch` (as in the C it lowers to); a
    /// `continue` goes to the innermost loop.
    fn exit_to_loop(&mut self, m: Moves, is_continue: bool) {
        let target = self
            .loops
            .iter()
            .rposition(|l| !(is_continue && l.is_switch));
        let Some(t) = target else {
            return;
        };
        let scope_len = self.loops[t].scope_len;
        let Some(mut st) = self.run_defers(scope_len, Some(m)) else {
            return;
        };
        let ctx = &mut self.loops[t];
        st.retain(|p, _| p.root < ctx.base);
        if is_continue {
            ctx.continues = join(ctx.continues.take(), Some(st));
        } else {
            ctx.breaks = join(ctx.breaks.take(), Some(st));
        }
    }

    /// A `while` / `for` loop, to a fixpoint over the back edge.
    /// `invariants` are its `@invariant` clauses and `@decreases`
    /// components, read at the head.
    fn looping(
        &mut self,
        entry: State,
        invariants: &[&Expr],
        cond: Option<&Expr>,
        body: &Block,
        step: Option<&ForStep>,
    ) -> State {
        let base = self.locals.len();
        let mut head = entry.clone();
        for _ in 0..64 {
            let mut m = head.clone()?;
            for i in invariants {
                self.value(i, &mut m);
            }
            if let Some(c) = cond {
                self.value(c, &mut m);
            }
            self.loops.push(LoopCtx {
                scope_len: self.scopes.len(),
                base,
                breaks: None,
                continues: None,
                is_switch: false,
            });
            let end = self.block(body, Some(m.clone()));
            let ctx = self.loops.pop().expect("loop context");
            let mut back = join(end, ctx.continues);
            if let (Some(step), Some(bm)) = (step, back.as_mut()) {
                match step {
                    ForStep::Assign { lhs, rhs } => {
                        self.value(rhs, bm);
                        self.assign_target(lhs, bm);
                    }
                    ForStep::Call(e) => self.value(e, bm),
                }
            }
            let next = join(entry.clone(), back);
            if next == head {
                // The loop exits when its condition is false (or at a
                // `break`); with no condition, only at a `break`.
                let exit = if cond.is_some() { Some(m) } else { None };
                return join(exit, ctx.breaks);
            }
            head = next;
        }
        head
    }

    fn bound_block(&mut self, name: &str, ty: Option<TypeExpr>, b: &Block, st: State) -> State {
        self.open_scope();
        self.declare(name, ty, false);
        let st = self.block(b, st);
        self.close_scope(st)
    }

    fn if_let_types(
        &self,
        pattern: crate::ast::LetPattern,
        expr: &Expr,
    ) -> (Option<TypeExpr>, Option<TypeExpr>) {
        use crate::ast::LetPattern;
        match self.type_of(expr) {
            Some(TypeExpr::Opt(t)) => (Some(*t), None),
            Some(TypeExpr::Res(t, e)) => match pattern {
                LetPattern::Err => (Some(*e), Some(*t)),
                _ => (Some(*t), Some(*e)),
            },
            _ => (None, None),
        }
    }

    // === Expressions ===

    /// Evaluate the sub-expressions of place `e` (without moving it) and
    /// say what it is.
    fn place(&mut self, e: &Expr, m: &mut Moves) -> Place {
        if let Some(p) = self.path(e) {
            return Place::Local(p);
        }
        match e {
            Expr::Paren { inner, .. } => self.place(inner, m),
            Expr::Ident { .. } => Place::Temp,
            Expr::Field { base, .. } => {
                if self.is_pointer(base) {
                    self.value(base, m);
                    Place::Borrowed
                } else {
                    // A local's field has a path (above), so the base is
                    // borrowed memory or a temporary.
                    match self.place(base, m) {
                        Place::Local(p) => {
                            self.use_path(&p, base, m);
                            Place::Borrowed
                        }
                        k => k,
                    }
                }
            }
            Expr::Deref { operand, .. } => {
                self.value(operand, m);
                Place::Borrowed
            }
            Expr::At { base, index, .. } => {
                self.value(index, m);
                if self.is_pointer(base) {
                    self.value(base, m);
                } else if let Place::Local(p) = self.place(base, m) {
                    self.use_path(&p, base, m);
                }
                Place::Borrowed
            }
            other => {
                self.value(other, m);
                Place::Temp
            }
        }
    }

    /// `e` is evaluated for its value: an owning place is moved.
    fn value(&mut self, e: &Expr, m: &mut Moves) {
        match e {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::SizeOf { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            | Expr::Closure { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. } => {}
            Expr::Paren { inner, .. } => self.value(inner, m),
            Expr::Ident { .. } | Expr::Field { .. } | Expr::Deref { .. } | Expr::At { .. } => {
                match self.place(e, m) {
                    Place::Local(path) => {
                        self.use_path(&path, e, m);
                        let own = self.own_of(e);
                        if !own.is_no() && !crate::fault::active("moves-forget-move") {
                            self.do_move(path, e, own, false, m);
                        }
                    }
                    Place::Borrowed => self.copy_out(e, m),
                    Place::Temp => {}
                }
            }
            Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } => self.borrow(operand, m),
            Expr::Call { callee, args, span } => self.call(callee, args, span, m),
            Expr::Is { value, .. } | Expr::IsVariant { value, .. } => self.borrow(value, m),
            // A float builtin reads a float or an integer: a copy.
            Expr::FloatFn { value, .. } => self.value(value, m),
            Expr::Cast { expr, .. } => self.value(expr, m),
            Expr::Binary { lhs, rhs, .. } => {
                self.value(lhs, m);
                self.value(rhs, m);
            }
            Expr::Unary { operand, .. } => self.value(operand, m),
            Expr::Some { value, .. } | Expr::Ok { value, .. } | Expr::Err { value, .. } => {
                self.value(value, m)
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.value(lo, m);
                self.value(hi, m);
                self.value(body, m);
            }
            Expr::UnwrapOr { value, default, .. } => {
                self.value(value, m);
                self.value(default, m);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.value(a, m);
                }
            }
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.value(&f.value, m);
                }
            }
            Expr::ArrayLit { elems, .. } => {
                for e in elems {
                    self.value(e, m);
                }
            }
            // A sub-slice (RFC 0022) borrows its base.
            Expr::SubSlice { base, lo, hi, .. } => {
                self.borrow(base, m);
                self.value(lo, m);
                self.value(hi, m);
            }
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Expr], span: &Span, m: &mut Moves) {
        let mut name = None;
        match callee {
            Expr::Field { base, .. } => {
                if self.by_value_receivers.contains(&(span.start, span.end)) {
                    self.value(base, m);
                } else {
                    self.borrow(base, m);
                }
            }
            Expr::Ident { name: n, .. } => {
                if self.lookup(n).is_some() {
                    self.value(callee, m);
                } else {
                    name = Some(n.replace("::", "__"));
                }
            }
            other => self.value(other, m),
        }
        for a in args {
            self.value(a, m);
        }
        // A release consumes the local it is given.
        if let Some(n) = name
            && RELEASES.contains(&n.as_str())
            && !crate::fault::active("moves-release-not-consuming")
            && let Some(Expr::AddrM { operand, .. }) = args.first().map(strip_paren)
            && let Some(path) = self.path(operand)
        {
            let own = self.own_of(operand);
            self.do_move(path, operand, own, true, m);
        }
    }

    /// `e` is borrowed (`addr` / `addrm`, a method receiver, `is_some`):
    /// it must not be moved, wholly or in part. A value that isn't a
    /// place is just evaluated.
    fn borrow(&mut self, e: &Expr, m: &mut Moves) {
        match strip_paren(e) {
            Expr::Ident { .. } | Expr::Field { .. } | Expr::Deref { .. } | Expr::At { .. } => {
                if let Place::Local(path) = self.place(e, m) {
                    self.use_path(&path, e, m);
                }
            }
            other => self.value(other, m),
        }
    }

    /// The target of an assignment: a path is (re)initialised; anything
    /// else is a store through a pointer or into an array element.
    fn assign_target(&mut self, lhs: &Expr, m: &mut Moves) {
        if let Place::Local(path) = self.place(lhs, m) {
            // Writing a field of a moved struct: the rest is still moved.
            let moved_prefix = m
                .iter()
                .find(|(q, _)| q.is_prefix_of(&path) && q.fields.len() < path.fields.len())
                .map(|(q, r)| (q.clone(), r.clone()));
            if let Some((q, rec)) = moved_prefix {
                self.report_use(&q, &rec, lhs, "assigns to a field of");
            }
            m.retain(|q, _| !path.is_prefix_of(q));
        }
    }

    /// `path` is read or borrowed: report it if it, a part of it, or a
    /// place containing it was moved.
    fn use_path(&mut self, path: &Path, e: &Expr, m: &Moves) {
        let hit = m
            .iter()
            .find(|(q, _)| q.overlaps(path))
            .map(|(q, r)| (q.clone(), r.clone()));
        if let Some((q, rec)) = hit {
            self.report_use(&q, &rec, e, "uses");
        }
    }

    fn report_use(&mut self, q: &Path, rec: &MoveRec, e: &Expr, verb: &str) {
        let span = e.span();
        if let Some(params) = &rec.maybe {
            let how = format!(
                "uses `{}`{} after moving it{}",
                self.describe(q),
                self.line_of((span.start, span.end)),
                self.line_of(rec.at)
            );
            self.copy(params, &span, how);
            return;
        }
        let what = self.describe(q);
        let used = self
            .path(e)
            .map(|p| self.describe(&p))
            .unwrap_or(what.clone());
        let line = self.line_of(rec.at);
        let (msg, hint) = if rec.released {
            (
                format!("{verb} `{used}` after `{what}` was released{line}"),
                format!(
                    "a release consumes the value: assign `{what}` a new value (`{what} = \
                     vec::new(...)`, `str::make()`, ...) before using it again, or release it \
                     only once, after its last use"
                ),
            )
        } else {
            (
                format!("{verb} `{used}` after `{what}` was moved{line}"),
                format!(
                    "`{what}` owns heap memory, and assigning it, passing it by value, \
                     returning it or storing it moves it: it has one owner. Lend it with \
                     `addr({what})` / `addrm({what})` instead of moving it, or copy it \
                     explicitly ({})",
                    clone_hint_for(self.locals[q.root].ty.as_ref())
                ),
            )
        };
        self.find(&span, msg, hint);
    }

    fn do_move(&mut self, path: Path, e: &Expr, own: Own, released: bool, m: &mut Moves) {
        let span = e.span();
        if let Some(t) = self.locals[path.root].pinned.clone() {
            let name = self.describe(&path);
            self.find(
                &span,
                format!(
                    "cannot move `{name}`: `{t}` implements `Drop`, so `{}` is dropped when its \
                     scope ends",
                    self.locals[path.root].name
                ),
                format!(
                    "lend it with `addr({name})` / `addrm({name})`; a value whose type \
                     implements `Drop` stays in the `let` that holds it"
                ),
            );
            return;
        }
        let maybe = match own {
            Own::Maybe(ps) => Some(ps),
            _ => None,
        };
        m.retain(|q, _| !path.is_prefix_of(q));
        m.insert(
            path,
            MoveRec {
                at: (span.start, span.end),
                released,
                maybe,
            },
        );
    }

    /// `e` reads a value out of memory reached through a pointer or an
    /// array element. An owning value can't leave such memory.
    fn copy_out(&mut self, e: &Expr, _m: &mut Moves) {
        if crate::fault::active("moves-borrowed-copy-ok") {
            return;
        }
        match self.own_of(e) {
            Own::No => {}
            Own::Maybe(ps) => {
                let span = e.span();
                let how = format!(
                    "copies a `{}` out of {}{}",
                    self.type_desc_bare(e),
                    match strip_paren(e) {
                        Expr::At { .. } => "an element",
                        _ => "borrowed memory",
                    },
                    self.line_of((span.start, span.end))
                );
                self.copy(&ps, &span, how);
            }
            Own::Yes => {
                // `unsafe` code may copy (it answers for the aliasing),
                // and a raw pointer can only be read there.
                if self.unsafe_depth > 0 || self.through_raw(e) {
                    return;
                }
                let ty = self.type_desc(e);
                let span = e.span();
                self.find(
                    &span,
                    format!(
                        "cannot move a {} value out of {}: it would leave two owners of the \
                         same heap memory",
                        ty,
                        place_kind(e)
                    ),
                    format!(
                        "use it where it is, through a reference (`addr(...)` of the place, or \
                         the reference itself), or copy it explicitly ({})",
                        clone_hint_for(self.type_of(e).as_ref())
                    ),
                );
            }
        }
    }

    fn type_desc_bare(&self, e: &Expr) -> String {
        self.type_of(e)
            .map(|t| t.to_string())
            .unwrap_or_else(|| "value".to_string())
    }

    fn through_raw(&self, e: &Expr) -> bool {
        match e {
            Expr::Deref { operand, .. } => self.is_raw(operand),
            Expr::At { base, .. } | Expr::Field { base, .. } => self.is_raw(base),
            Expr::Paren { inner, .. } => self.through_raw(inner),
            _ => false,
        }
    }
}

fn strip_paren(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip_paren(inner),
        other => other,
    }
}

fn place_kind(e: &Expr) -> &'static str {
    match e {
        Expr::At { .. } => "an element (`at`), which keeps its copy",
        Expr::Paren { inner, .. } => place_kind(inner),
        _ => "memory behind a reference, which keeps its copy",
    }
}

/// How to copy a value of type `ty` explicitly.
pub(crate) fn clone_hint_for(ty: Option<&TypeExpr>) -> String {
    let name = match ty {
        Some(TypeExpr::Named(n)) | Some(TypeExpr::NamedGeneric(n, _)) => n.as_str(),
        Some(TypeExpr::Ref(t)) | Some(TypeExpr::Mref(t)) => {
            return clone_hint_for(Some(t));
        }
        _ => "",
    };
    match name {
        "Vec" => "`vec::clone(addr(v))`".to_string(),
        "Str" => "`str::clone_str(addr(s))`".to_string(),
        "HashMap" => "`hashmap::clone_map(addr(m))`".to_string(),
        "HashSet" => "`hashset::clone_set(addr(s))`".to_string(),
        "Deque" => "`deque::clone(addr(d))`".to_string(),
        _ => "with a function that builds a new value, such as `str::clone_str` or \
              `vec::clone` for its fields"
            .to_string(),
    }
}

/// A call to a generic function, recorded by the type checker.
pub(crate) struct GenericCall {
    /// The calling function (mangled).
    pub caller: String,
    /// Its type parameters.
    pub caller_params: HashSet<String>,
    /// The generic callee (mangled).
    pub callee: String,
    /// The callee as written, for messages.
    pub callee_written: String,
    /// The callee is a prelude function.
    pub callee_in_prelude: bool,
    pub subst: HashMap<String, TypeExpr>,
    pub span: Span,
}

/// Propagate "copies `T`" through generic calls to a fixpoint, then
/// report every call that instantiates a copied type parameter with an
/// owning type, or any type parameter with a `Drop` type.
pub(crate) fn check_generic_calls(
    copies: &mut HashMap<String, BTreeMap<String, (Span, String)>>,
    calls: &[GenericCall],
    info: &OwnInfo<'_>,
    source: &str,
) -> Vec<CompileError> {
    if crate::fault::active("moves-generic-copy-ok") {
        return Vec::new();
    }
    loop {
        let mut changed = false;
        for c in calls {
            // An audited prelude function (see [`MOVES_OUT`]) copies
            // nothing, whatever it calls.
            if c.span.start >= crate::diag::files::PRELUDE_BASE
                && MOVES_OUT.contains(&c.caller.as_str())
            {
                continue;
            }
            let Some(callee) = copies.get(&c.callee).cloned() else {
                continue;
            };
            for q in callee.keys() {
                let Some(ty) = c.subst.get(q) else { continue };
                if let Own::Maybe(ps) = info.own(ty, &c.caller_params) {
                    let entry = copies.entry(c.caller.clone()).or_default();
                    for p in ps {
                        if let std::collections::btree_map::Entry::Vacant(slot) = entry.entry(p) {
                            slot.insert((
                                c.span.clone(),
                                format!("calls `{}`, which copies its `{}`", c.callee_written, q),
                            ));
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for c in calls {
        let mut params: Vec<&String> = c.subst.keys().collect();
        params.sort();
        for q in params {
            let ty = &c.subst[q];
            if let Some(d) = info.drop_type(ty) {
                if seen.insert((c.span.start, c.span.end, q.clone())) {
                    out.push(CompileError::type_error_with_hint(
                        format!(
                            "type argument `{q} = {ty}` of `{}` implements `Drop`",
                            c.callee_written
                        ),
                        c.span.clone(),
                        source,
                        format!(
                            "generic code may move and copy its `{q}` values, and `{d}` values \
                             are dropped when their `let` ends; pass a reference \
                             (`ref({d})`) instead"
                        ),
                    ));
                }
                continue;
            }
            let Some((_, how)) = copies.get(&c.callee).and_then(|m| m.get(q)) else {
                continue;
            };
            if info.own(ty, &c.caller_params) == Own::Yes
                && seen.insert((c.span.start, c.span.end, q.clone()))
            {
                out.push(CompileError::type_error_with_hint(
                    format!(
                        "`{}` copies values of its type argument `{q}`, but `{q} = {ty}` owns \
                         heap memory",
                        c.callee_written
                    ),
                    c.span.clone(),
                    source,
                    copy_alternative(
                        &c.callee,
                        ty,
                        (!c.callee_in_prelude).then_some(how.as_str()),
                    ),
                ));
            }
        }
    }
    out
}

/// The hint for a call that would copy an owning value. `how` says
/// where a user-written callee copies (prelude internals are left out).
fn copy_alternative(callee: &str, ty: &TypeExpr, how: Option<&str>) -> String {
    let alt = match callee {
        "vec__get" => {
            "read it with `vec::get_clone` (a copy you own, for a type with `impl \
                       Clone`) or take it out with `vec::pop` / `vec::remove_at`"
        }
        "vec__set" => {
            "use `vec::replace`, which puts the new element in and hands the old one back \
             for you to release (`set` would leak it)"
        }
        "deque__get" | "deque__front" | "deque__back" => {
            "take it out with `deque::pop_front` / `deque::pop_back`"
        }
        "hashmap__lookup" | "hashmap__get" => {
            "read it with `hashmap::lookup_clone` (a copy you own, for a type \
                              with `impl Clone`) or take it out with `hashmap::drop_key`"
        }
        _ => {
            "keep values that own memory in one place and pass references, or copy them \
              explicitly with a clone function"
        }
    };
    let at = how.map(|h| format!(" (it {h})")).unwrap_or_default();
    format!(
        "a bit-for-bit copy of a `{ty}` would share its heap memory with the original, and \
         releasing one would leave the other dangling{at}; {alt}"
    )
}

/// A loop's `@invariant` clauses and `@decreases` components (#294): the
/// specification expressions read at its head.
fn loop_specs<'e>(
    invariants: &'e [Expr],
    decreases: &'e Option<crate::ast::Decreases>,
) -> Vec<&'e Expr> {
    invariants
        .iter()
        .chain(decreases.iter().flat_map(|d| &d.exprs))
        .collect()
}
