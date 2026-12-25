//! Calls in specifications (RFC 0023, since 1.6).
//!
//! A `@requires`, `@ensures`, `@assert`, `@invariant` or the expression of
//! a named predicate (`pred name(args) = e;`) may call a function by name
//! when that function is a *specification function*:
//!
//! - it is `@purity(pure)` (a `pred` is), so the call allocates nothing
//!   and performs no I/O (`crate::annotation_check` enforces that);
//! - it is a free, non-generic, safe fastC function that returns a value
//!   and is not a test;
//! - it only reads its arguments: no parameter is (or holds) an `mref`, a
//!   raw pointer, an `own` or a function pointer;
//! - it terminates: its body has no loop and no `unsafe` block, and every
//!   function it calls (in its body or its own clauses) is a
//!   specification function too, with no cycle among them. Without a
//!   termination proof (RFC 0018) recursion and loops are refused, so a
//!   call in a contract always returns or traps;
//! - the call is direct (by name, not through a pointer or a method, and
//!   not through a local, a parameter or a `match` binder that holds a
//!   function value, even one named like a specification function);
//! - an enum variant constructor `E_V(..)` (RFC 0011) is not a call: it
//!   builds a value, like a struct literal. `match`, `if let` and
//!   `is(e, E_V)` may appear in a body; the calls in a `match`'s
//!   scrutinee and arms are checked like any other.
//!
//! A runtime check evaluates the call like any other expression; the
//! verifier inlines its body (`crate::vir::lower::inline_def`).

use std::collections::HashMap;

use std::collections::HashSet;

use crate::ast::{EnumDecl, Expr, File, FnDecl, ForInit, Item, Span, Stmt, TypeExpr};
use crate::diag::CompileError;

/// Where a call in a specification sits, for messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Requires,
    Ensures,
    Assert,
    Invariant,
    Pred,
}

impl Place {
    fn text(self) -> &'static str {
        match self {
            Place::Requires => "@requires",
            Place::Ensures => "@ensures",
            Place::Assert => "@assert",
            Place::Invariant => "@invariant",
            Place::Pred => "the predicate",
        }
    }
}

/// A call in a specification: the callee as written (qualified by the
/// resolver), where it is, and its span.
#[derive(Debug, Clone)]
pub struct SpecCall {
    pub callee: String,
    pub place: Place,
    pub span: Span,
    /// The callee is a name `f` binds itself (a parameter, a local, a
    /// `match` binder): a function value, not the function of that name.
    pub local: bool,
}

/// Every name `f` binds: its parameters, `let`s, `for` variables, `if let`
/// and `match` binders, and closure parameters. A call through one of
/// them calls a function value, whatever the program's functions are
/// named.
pub fn local_names(f: &FnDecl) -> HashSet<String> {
    let mut out: HashSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let add_closures = |e: &Expr, out: &mut HashSet<String>| {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Closure { params, body, .. } = x {
                out.extend(params.iter().map(|p| p.name.clone()));
                crate::vir::lower::for_each_stmt_in_block(body, &mut |s| {
                    bind_names(s, out);
                });
            }
        });
    };
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| {
        bind_names(s, &mut out);
        for e in stmt_exprs(s) {
            add_closures(e, &mut out);
        }
    });
    out
}

/// The names statement `s` binds itself.
fn bind_names(s: &Stmt, out: &mut HashSet<String>) {
    match s {
        Stmt::Let { name, .. } | Stmt::GhostLet { name, .. } => {
            out.insert(name.clone());
        }
        Stmt::For {
            init: Some(ForInit::Let { name, .. }),
            ..
        } => {
            out.insert(name.clone());
        }
        Stmt::IfLet {
            name, else_name, ..
        } => {
            out.insert(name.clone());
            out.extend(else_name.iter().cloned());
        }
        Stmt::Match { arms, .. } => {
            for arm in arms {
                out.extend(arm.pattern.kind.bound_names().iter().map(|n| n.to_string()));
            }
        }
        _ => {}
    }
}

/// The program's enums by canonical name (`m::E`), to tell a variant
/// constructor `E_V(..)` from a call (RFC 0011).
fn collect_enums(items: &[Item], path: &mut Vec<String>, out: &mut HashMap<String, EnumDecl>) {
    for item in items {
        match item {
            Item::Enum(e) => {
                out.insert(
                    crate::noalloc_check::canonical_name(path, &e.name),
                    e.clone(),
                );
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_enums(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Is `name` (as the resolver qualified it) a variant constructor?
fn is_constructor(enums: &HashMap<String, EnumDecl>, name: &str) -> bool {
    crate::typecheck::find_variant(enums, name).is_some()
}

/// Every call in `f`'s specifications: its clauses, its `@assert`s and
/// loop `@invariant`s, and, for a predicate, its expression.
pub fn spec_calls(f: &FnDecl) -> Vec<SpecCall> {
    spec_calls_in(f, &HashMap::new())
}

/// [`spec_calls`], leaving out the constructors of `enums`.
fn spec_calls_in(f: &FnDecl, enums: &HashMap<String, EnumDecl>) -> Vec<SpecCall> {
    let mut out = Vec::new();
    let locals = local_names(f);
    let add = |e: &Expr, place: Place, out: &mut Vec<SpecCall>| {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Call { callee, span, .. } = x {
                let (name, local) = match callee.as_ref() {
                    Expr::Ident { name, .. } if locals.contains(name) => (name.clone(), true),
                    Expr::Ident { name, .. } if is_constructor(enums, name) => return,
                    Expr::Ident { name, .. } => (name.clone(), false),
                    other => (crate::fmt::expr_to_source(other), false),
                };
                out.push(SpecCall {
                    callee: name,
                    place,
                    span: span.clone(),
                    local,
                });
            }
        });
    };
    for c in &f.requires {
        add(c, Place::Requires, &mut out);
    }
    for c in &f.ensures {
        add(c, Place::Ensures, &mut out);
    }
    if let Some(e) = f.pred_body() {
        add(e, Place::Pred, &mut out);
    } else {
        crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| match s {
            Stmt::Assert { cond, .. } => add(cond, Place::Assert, &mut out),
            Stmt::While { invariants, .. } | Stmt::For { invariants, .. } => {
                for i in invariants {
                    add(i, Place::Invariant, &mut out);
                }
            }
            _ => {}
        });
    }
    out
}

/// Every call `f` makes anywhere: body and specifications, with whether
/// it names a function directly (not a parameter, local or binder that
/// holds a function value). Variant constructors are not calls.
fn all_calls(f: &FnDecl, enums: &HashMap<String, EnumDecl>) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let locals = local_names(f);
    let add = |e: &Expr, out: &mut Vec<(String, bool)>| {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Call { callee, .. } = x {
                match callee.as_ref() {
                    Expr::Ident { name, .. } if locals.contains(name) => {
                        out.push((name.clone(), false))
                    }
                    Expr::Ident { name, .. } if is_constructor(enums, name) => {}
                    Expr::Ident { name, .. } => out.push((name.clone(), true)),
                    other => out.push((crate::fmt::expr_to_source(other), false)),
                }
            }
        });
    };
    for c in f.requires.iter().chain(&f.ensures) {
        add(c, &mut out);
    }
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| {
        for e in stmt_exprs(s) {
            add(e, &mut out);
        }
    });
    out
}

/// The expressions a statement holds directly (not those of nested
/// statements).
fn stmt_exprs(s: &Stmt) -> Vec<&Expr> {
    use crate::ast::{ForInit, ForStep};
    match s {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => vec![init],
        Stmt::Assign { lhs, rhs, .. } => vec![lhs, rhs],
        Stmt::If { cond, .. } => vec![cond],
        Stmt::IfLet { expr, .. } => vec![expr],
        Stmt::While {
            cond, invariants, ..
        } => std::iter::once(cond).chain(invariants).collect(),
        Stmt::For {
            init,
            cond,
            step,
            invariants,
            ..
        } => {
            let mut v: Vec<&Expr> = invariants.iter().collect();
            match init {
                Some(ForInit::Let { init, .. }) => v.push(init),
                Some(ForInit::Assign { lhs, rhs }) => {
                    v.push(lhs);
                    v.push(rhs);
                }
                Some(ForInit::Call(e)) => v.push(e),
                None => {}
            }
            v.extend(cond.iter());
            match step {
                Some(ForStep::Assign { lhs, rhs }) => {
                    v.push(lhs);
                    v.push(rhs);
                }
                Some(ForStep::Call(e)) => v.push(e),
                None => {}
            }
            v
        }
        Stmt::Switch { expr, .. } => vec![expr],
        Stmt::Match { scrutinee, .. } => vec![scrutinee],
        Stmt::Return { value, .. } => value.iter().collect(),
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => vec![expr],
        Stmt::Assert { cond, .. } => vec![cond],
        Stmt::Break { .. }
        | Stmt::Continue { .. }
        | Stmt::Defer { .. }
        | Stmt::Unsafe { .. }
        | Stmt::Block(_) => Vec::new(),
    }
}

/// Does `ty` give write access to memory, or a way to run arbitrary code?
fn writable(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Mref(_)
        | TypeExpr::Rawm(_)
        | TypeExpr::Raw(_)
        | TypeExpr::Own(_)
        | TypeExpr::Fn { .. } => true,
        TypeExpr::Ref(t) | TypeExpr::Slice(t) | TypeExpr::Opt(t) | TypeExpr::Arr(t, _) => {
            writable(t)
        }
        TypeExpr::Res(t, e) => writable(t) || writable(e),
        TypeExpr::NamedGeneric(_, args) => args.iter().any(writable),
        _ => false,
    }
}

#[derive(Clone)]
enum State {
    Visiting,
    Done(Result<(), String>),
}

/// The most statements a transparent function's body may have (#285):
/// small helpers only, so inlining their results stays cheap to prove.
const MAX_TRANSPARENT_STMTS: usize = 24;

/// May `f` be *transparent* (#285, since 2.0): may a direct call to it
/// in a function body be modelled by its body, so the caller knows the
/// value it returns without an `@ensures`? The shape it must have on its
/// own: a free, non-generic, safe function with no `@ensures` and no
/// `@implements` (a function with a postcondition is known to its callers
/// by it, and only by it: its body can change without them noticing),
/// that is not a test, a stub or `main`, returns an integer or `bool` (or
/// an `opt` / `res` of one, whose payload is modelled too),
/// only reads its arguments (no
/// parameter is or holds an `mref`, a raw pointer, an `own` or a function
/// pointer), and whose body is short and has no loop, no `unsafe` block
/// and no store through an index, a field or a pointer. Or (a
/// *transparent procedure*, #285) it returns nothing and stores only
/// through its `mref` parameters to scalars or structs (`deref(x) = e`,
/// `p.f = e`): a call then gives the caller's places the values the body
/// leaves there ([`procedure_shape`]). Its calls are
/// checked by [`SpecFns::transparent`] (only to other transparent
/// functions, no recursion); the verifier then inlines it as it inlines a
/// specification function (`crate::vir::lower::inline_def`), which also
/// refuses anything else it can't state exactly.
///
/// Such a body is part of its module's function interface
/// (`crate::db::units`): a caller's proof may depend on it, so editing it
/// re-checks the modules that may call it.
pub fn transparent_shape(f: &FnDecl, enums: &HashMap<String, EnumDecl>) -> bool {
    let procedure = procedure_shape(f);
    if !f.generics.is_empty()
        || !f.ensures.is_empty()
        || f.implements.is_some()
        || f.is_unsafe
        || f.is_test
        || f.is_stub()
        || f.name == "main"
        || !(procedure || transparent_return(&f.return_type))
        || f.params
            .iter()
            .any(|p| !value_only(&p.ty, enums, 0) && !(procedure && out_param(&p.ty)))
    {
        return false;
    }
    let outs: Vec<&str> = f
        .params
        .iter()
        .filter(|p| procedure && out_param(&p.ty))
        .map(|p| p.name.as_str())
        .collect();
    let mut ok = true;
    let mut count = 0usize;
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| {
        count += 1;
        match s {
            Stmt::While { .. } | Stmt::For { .. } | Stmt::Unsafe { .. } => ok = false,
            Stmt::Assign { lhs, .. }
                if !matches!(lhs, Expr::Ident { .. })
                    && !out_root(lhs).is_some_and(|r| outs.contains(&r)) =>
            {
                ok = false
            }
            _ => {}
        }
    });
    ok && count <= MAX_TRANSPARENT_STMTS
}

/// Is `f` shaped as a transparent procedure (#285): it returns nothing
/// and takes at least one `mref` of a scalar or a struct ([`out_param`])?
pub fn procedure_shape(f: &FnDecl) -> bool {
    matches!(f.return_type, TypeExpr::Void) && f.params.iter().any(|p| out_param(&p.ty))
}

/// `mref(T)` for an integer or `bool` `T`, or a named type (a struct whose
/// scalar fields VIR tracks as places; anything else it can't state keeps
/// the procedure from being inlined).
fn out_param(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Mref(t) => match t.as_ref() {
            TypeExpr::Primitive(p) => !p.is_float(),
            TypeExpr::Named(_) => true,
            _ => false,
        },
        _ => false,
    }
}

/// The parameter a store `deref(x) = e`, `p.f = e` or `deref(p).f = e`
/// writes through, if it has that shape.
fn out_root(lhs: &Expr) -> Option<&str> {
    fn strip(e: &Expr) -> &Expr {
        match e {
            Expr::Paren { inner, .. } => strip(inner),
            other => other,
        }
    }
    fn name(e: &Expr) -> Option<&str> {
        match strip(e) {
            Expr::Ident { name, .. } => Some(name.as_str()),
            _ => None,
        }
    }
    match strip(lhs) {
        Expr::Deref { operand, .. } => name(operand),
        Expr::Field { base, .. } => match strip(base) {
            Expr::Deref { operand, .. } => name(operand),
            b => name(b),
        },
        _ => None,
    }
}

/// Is a value of type `ty` plain data that can't be used to write memory
/// ([`writable`] says no), or an `opt` / `res` / enum of such data (#285:
/// an enum whose payloads are all plain data holds no pointer, so a
/// function that takes it by value still only reads its arguments)? An
/// enum the table doesn't know counts as writable.
fn value_only(ty: &TypeExpr, enums: &HashMap<String, EnumDecl>, depth: usize) -> bool {
    if !writable(ty) {
        return true;
    }
    if depth > 4 {
        return false;
    }
    match ty {
        TypeExpr::Opt(t) | TypeExpr::Untrusted(t) | TypeExpr::Arr(t, _) => {
            value_only(t, enums, depth + 1)
        }
        TypeExpr::Res(a, b) => value_only(a, enums, depth + 1) && value_only(b, enums, depth + 1),
        TypeExpr::Named(n) => enums.get(n).is_some_and(|e| {
            e.generics.is_empty()
                && e.variants.iter().all(|v| {
                    v.fields
                        .iter()
                        .flatten()
                        .all(|t| value_only(t, enums, depth + 1))
                })
        }),
        _ => false,
    }
}

/// May a transparent function return a value of type `ty` (#285)? An
/// integer or `bool`, or an `opt` / `res` of one (its variant and payload
/// are modelled, `crate::vir::payload_ty`; an error type is never read).
fn transparent_return(ty: &TypeExpr) -> bool {
    let scalar = |t: &TypeExpr| matches!(t, TypeExpr::Primitive(p) if !p.is_float());
    match ty {
        TypeExpr::Opt(t) | TypeExpr::Res(t, _) => scalar(t),
        t => scalar(t),
    }
}

/// Which functions of a program a specification may call, by canonical
/// name (`m::f`), each with why not. With `transparent`, which functions'
/// bodies a call in a function body may be modelled by instead (#285, see
/// [`transparent_shape`]).
pub struct SpecFns<'a> {
    decls: HashMap<String, (&'a FnDecl, Vec<String>)>,
    enums: HashMap<String, EnumDecl>,
    memo: HashMap<String, State>,
    transparent: bool,
}

impl<'a> SpecFns<'a> {
    /// The functions of `items` (modules included).
    pub fn new(items: &'a [Item]) -> Self {
        let mut decls = HashMap::new();
        collect(items, &mut Vec::new(), &mut decls);
        let mut enums = HashMap::new();
        collect_enums(items, &mut Vec::new(), &mut enums);
        SpecFns {
            decls,
            enums,
            memo: HashMap::new(),
            transparent: false,
        }
    }

    /// The transparent functions of `items` (#285): those of
    /// [`transparent_shape`] whose calls all go to transparent functions,
    /// with no recursion. They need not be `@purity(pure)`: their result is
    /// modelled in their callers' bodies only, never in a specification.
    pub fn transparent(items: &'a [Item]) -> Self {
        SpecFns {
            transparent: true,
            ..Self::new(items)
        }
    }

    /// The canonical name of the function `name` called from module
    /// `path`, if the program defines one.
    pub fn resolve(&self, name: &str, path: &[String]) -> Option<String> {
        if self.decls.contains_key(name) {
            return Some(name.to_string());
        }
        if name.contains("::") {
            return None;
        }
        (0..=path.len()).rev().find_map(|d| {
            let key = if d == 0 {
                name.to_string()
            } else {
                format!("{}::{}", path[..d].join("::"), name)
            };
            self.decls.contains_key(&key).then_some(key)
        })
    }

    /// May a specification call the function `name` (canonical)? `Err`
    /// says why not.
    pub fn verdict(&mut self, name: &str) -> Result<(), String> {
        self.check(name, &mut Vec::new())
    }

    /// Every function a specification may call, by mangled name
    /// (`m__f`).
    pub fn callable_mangled(&mut self) -> std::collections::HashSet<String> {
        let names: Vec<String> = self.decls.keys().cloned().collect();
        names
            .into_iter()
            .filter(|n| self.verdict(n).is_ok())
            .map(|n| n.replace("::", "__"))
            .collect()
    }

    /// The functions a specification may call, by mangled name, each
    /// after every such function it calls (RFC 0023): the order in which
    /// the verifier builds their inlined forms.
    pub fn inline_order(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self.decls.keys().cloned().collect();
        names.sort();
        let mut done: std::collections::HashSet<String> = Default::default();
        let mut out = Vec::new();
        for n in names {
            self.post_order(&n, &mut done, &mut out);
        }
        out
    }

    fn post_order(
        &mut self,
        name: &str,
        done: &mut std::collections::HashSet<String>,
        out: &mut Vec<String>,
    ) {
        if self.verdict(name).is_err() || !done.insert(name.to_string()) {
            return;
        }
        let Some((f, path)) = self.decls.get(name).cloned() else {
            return;
        };
        for (callee, _) in all_calls(f, &self.enums) {
            if let Some(target) = self.resolve(&callee, &path) {
                self.post_order(&target, done, out);
            }
        }
        out.push(name.replace("::", "__"));
    }

    fn check(&mut self, name: &str, stack: &mut Vec<String>) -> Result<(), String> {
        match self.memo.get(name) {
            Some(State::Done(r)) => return r.clone(),
            Some(State::Visiting) => {
                let start = stack.iter().position(|n| n == name).unwrap_or(0);
                let mut cycle: Vec<String> = stack[start..].to_vec();
                cycle.push(name.to_string());
                let fault = crate::fault::active("spec-call-recursion-allowed");
                return if fault {
                    Ok(())
                } else {
                    Err(format!(
                        "it is recursive ({}), and a specification must terminate",
                        cycle
                            .iter()
                            .map(|n| format!("`{}`", n))
                            .collect::<Vec<_>>()
                            .join(" -> ")
                    ))
                };
            }
            None => {}
        }
        self.memo.insert(name.to_string(), State::Visiting);
        stack.push(name.to_string());
        let r = self.own(name, stack);
        stack.pop();
        self.memo.insert(name.to_string(), State::Done(r.clone()));
        r
    }

    fn own(&mut self, name: &str, stack: &mut Vec<String>) -> Result<(), String> {
        let Some((f, path)) = self.decls.get(name).cloned() else {
            return Err(
                "it is not a function of this program (an `extern` or prelude \
                        function cannot be called in a specification)"
                    .to_string(),
            );
        };
        if self.transparent {
            if !transparent_shape(f, &self.enums) {
                return Err(
                    "it is not a short, loop-free helper that returns an integer or \
                            `bool` (or an opt / res of one) and only reads its arguments"
                        .to_string(),
                );
            }
        } else if !matches!(f.purity, Some(crate::ast::PurityLevel::Pure)) {
            return Err("it is not `@purity(pure)`".to_string());
        }
        if !f.generics.is_empty() {
            return Err("it is generic".to_string());
        }
        if f.is_unsafe {
            return Err("it is an `unsafe fn`".to_string());
        }
        if f.is_test {
            return Err("it is a test".to_string());
        }
        // A transparent procedure (#285) returns nothing and writes through
        // its out-parameters; `transparent_shape` checked its stores.
        let procedure = self.transparent && procedure_shape(f);
        if matches!(f.return_type, TypeExpr::Void) && !procedure {
            return Err("it returns nothing".to_string());
        }
        // A transparent function may also take plain-data enums by value
        // (#285); a specification function only what `writable` allows.
        let reads_only = |t: &TypeExpr| {
            if self.transparent {
                value_only(t, &self.enums, 0) || (procedure && out_param(t))
            } else {
                !writable(t)
            }
        };
        if let Some(p) = f.params.iter().find(|p| !reads_only(&p.ty)) {
            return Err(format!(
                "its parameter `{}` is `{}`: a function a specification calls can only read \
                 its arguments",
                p.name,
                crate::fmt::type_to_source(&p.ty)
            ));
        }
        let mut why: Option<String> = None;
        crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| {
            if why.is_some() {
                return;
            }
            match s {
                Stmt::While { .. } | Stmt::For { .. }
                    if !crate::fault::active("spec-call-loop-allowed") =>
                {
                    why = Some(
                        "it has a loop, and a specification must terminate (write the \
                         condition with a bounded quantifier, `forall(i in lo..hi, p)`, in \
                         a `pred`)"
                            .to_string(),
                    );
                }
                Stmt::Unsafe { .. } => why = Some("it has an `unsafe` block".to_string()),
                // Only its own locals may change: no store through an
                // index, a field or a pointer (a transparent procedure's
                // stores through its out-parameters aside, #285).
                Stmt::Assign { lhs, .. }
                    if !matches!(lhs, Expr::Ident { .. })
                        && !(procedure
                            && out_root(lhs).is_some_and(|r| {
                                f.params.iter().any(|p| p.name == r && out_param(&p.ty))
                            })) =>
                {
                    why = Some(format!(
                        "it writes memory (`{} = ...`)",
                        crate::fmt::expr_to_source(lhs)
                    ));
                }
                _ => {}
            }
        });
        if let Some(why) = why {
            return Err(why);
        }
        for (callee, named) in all_calls(f, &self.enums) {
            if !named {
                return Err(format!(
                    "it calls `{}`, not a function named directly",
                    callee
                ));
            }
            let Some(target) = self.resolve(&callee, &path) else {
                return Err(format!(
                    "it calls `{}`, which is not a function of this program",
                    callee
                ));
            };
            if let Err(why) = self.check(&target, stack) {
                return Err(if why.starts_with("it is recursive") {
                    why
                } else {
                    format!(
                        "it calls `{}`, and {}",
                        target,
                        why.replacen("it ", "that ", 1)
                    )
                });
            }
        }
        Ok(())
    }
}

fn collect<'a>(
    items: &'a [Item],
    path: &mut Vec<String>,
    out: &mut HashMap<String, (&'a FnDecl, Vec<String>)>,
) {
    for item in items {
        match item {
            Item::Fn(f) => {
                out.insert(
                    crate::noalloc_check::canonical_name(path, &f.name),
                    (f, path.clone()),
                );
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Check every call in a specification of `file` (see the module docs).
pub fn check(file: &File, source: &str) -> Result<(), CompileError> {
    let mut fns = SpecFns::new(&file.items);
    let mut owners: Vec<(Vec<String>, &FnDecl)> = Vec::new();
    collect_owners(&file.items, &mut Vec::new(), &mut owners);
    let mut errors = Vec::new();
    for (path, f) in owners {
        for call in spec_calls_in(f, &fns.enums) {
            let verdict = if call.local {
                Err((
                    call.callee.clone(),
                    "it is a function value `".to_string()
                        + &call.callee
                        + "` holds (a parameter, a local or a `match` binder), not a function \
                           named directly",
                ))
            } else {
                match fns.resolve(&call.callee, &path) {
                    Some(target) => fns.verdict(&target).map_err(|why| (target, why)),
                    None => Err((
                        call.callee.clone(),
                        "it is not a function of this program".to_string(),
                    )),
                }
            };
            if let Err((target, why)) = verdict {
                let otherwise = match call.place {
                    Place::Assert => {
                        "otherwise bind the call to a local first and use the local: \
                         `let n = vec::len(addr(v));` then `@assert(n > 0)` (`fastc fix \
                         FILE` does it for you)"
                    }
                    Place::Invariant => {
                        "otherwise bind the call to a local first and use the local: \
                         `let n = vec::len(addr(v));` then `@invariant(i <= n)`"
                    }
                    Place::Requires | Place::Ensures => {
                        "otherwise check the condition in the function body instead; \
                         `is_some(x)` / `is_ok(x)`, `at(s, i)` and `s.len` need no call"
                    }
                    Place::Pred => "otherwise write the condition out",
                };
                errors.push(CompileError::resolve_with_hint(
                    format!(
                        "{} of `{}` calls `{}`, which a specification can't call: {}",
                        call.place.text(),
                        crate::noalloc_check::canonical_name(&path, &f.name),
                        target,
                        why
                    ),
                    call.span.clone(),
                    source,
                    format!(
                        "a specification can call a `pred` or a `@purity(pure)` function that \
                         returns a value, only reads its arguments, has no loop, no `unsafe` \
                         and no recursion, and calls only such functions (RFC 0023); {}",
                        otherwise
                    ),
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

fn collect_owners<'a>(
    items: &'a [Item],
    path: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, &'a FnDecl)>,
) {
    for item in items {
        match item {
            Item::Fn(f) => out.push((path.clone(), f)),
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect_owners(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}
