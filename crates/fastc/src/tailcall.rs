//! Guaranteed tail calls: `become f(args);` (RFC 0024).
//!
//! `become f(args)` means `return f(args)` with one difference: the
//! caller's frame is gone before `f` runs, so a chain of tail calls runs
//! in constant stack space (a bytecode interpreter's dispatch, a state
//! machine, a tail-recursive loop). For every analysis (moves, escapes,
//! the verifier's call-site obligations and the `@ensures` a call
//! assumes) it is that `return`; only lowering differs:
//!
//! - a call to the function itself assigns the parameters and jumps back
//!   to the entry, before the `@requires` checks, as a call would run
//!   them. Every C compiler builds it.
//! - a call to another function is a C `return` marked
//!   `__attribute__((musttail))`, which Clang 13+ and GCC 15+ either make a
//!   tail call or refuse to compile. Other compilers (MSVC, older GCC)
//!   stop at an `#error` in the generated C, so the guarantee never
//!   silently becomes an ordinary call.
//!
//! Because the frame is gone, [`check`] rejects what would read it after
//! the jump: a pending `defer` (it would have to run after the callee),
//! an `addr` / `addrm` in an argument, or a local of a type that may hold
//! a pointer (a reference, a slice, a raw pointer, a struct, an array).
//! Parameters are fine: what they point to belongs to a caller. A call
//! to another function needs the caller's exact parameter and return
//! types, as `musttail` does. And [`ensures_gate`]: an `@ensures` can't be
//! checked at a `become` (the check would run after the callee returns,
//! in a frame that no longer exists), so a function that uses `become`
//! must have its `@ensures` proven, at every level that checks contracts.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Block, ElseBranch, Expr, File, FnDecl, ForInit, Item, PatternKind, Span, Stmt, TypeExpr,
};
use crate::diag::CompileError;
use crate::noalloc_check::canonical_name;

/// The functions `become` may call, by the name calls use.
struct Program<'a> {
    fns: HashMap<String, &'a FnDecl>,
    externs: HashSet<String>,
    /// Every enum variant with a payload (RFC 0011), by its qualified
    /// constructor name (`m::E_V`): the payload's types.
    variants: HashMap<String, &'a [TypeExpr]>,
}

fn collect<'a>(items: &'a [Item], path: &mut Vec<String>, out: &mut Program<'a>) {
    for item in items {
        match item {
            Item::Fn(f) => {
                out.fns.insert(canonical_name(path, &f.name), f);
            }
            Item::Extern(block) => {
                for it in &block.items {
                    if let crate::ast::ExternItem::Fn(p) = it {
                        out.externs.insert(canonical_name(path, &p.name));
                    }
                }
            }
            Item::Enum(e) => {
                for v in &e.variants {
                    if let Some(fields) = &v.fields {
                        let ctor = format!("{}_{}", e.name, v.name);
                        out.variants.insert(canonical_name(path, &ctor), fields);
                    }
                }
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

/// Check every `become` in `file` (after type checking, on the long form).
pub fn check(file: &File, source: &str) -> Result<(), CompileError> {
    let mut program = Program {
        fns: HashMap::new(),
        externs: HashSet::new(),
        variants: HashMap::new(),
    };
    collect(&file.items, &mut Vec::new(), &mut program);
    let mut errors = Vec::new();
    let mut names: Vec<&String> = program.fns.keys().collect();
    names.sort();
    for name in names {
        let f = program.fns[name];
        if !contains_become(&f.body) {
            continue;
        }
        let mut walk = Walk {
            program: &program,
            caller: f,
            caller_name: name,
            source,
            scopes: vec![f.params.iter().map(|p| (p.name.clone(), None)).collect()],
            defers: 0,
            errors: &mut errors,
        };
        walk.block(&f.body);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

/// Does `b` contain a `become`?
pub fn contains_become(b: &Block) -> bool {
    let mut found = false;
    crate::vir::lower::for_each_stmt_in_block(b, &mut |s| {
        found |= matches!(s, Stmt::Return { tail: true, .. });
    });
    found
}

struct Walk<'a, 'e> {
    program: &'a Program<'a>,
    caller: &'a FnDecl,
    caller_name: &'a str,
    source: &'a str,
    /// Names in scope: a parameter (`None`) or a local and its type.
    scopes: Vec<HashMap<String, Option<TypeExpr>>>,
    /// `defer` blocks registered in the enclosing scopes.
    defers: usize,
    errors: &'e mut Vec<CompileError>,
}

/// Can a value of `ty` hold a pointer (into a frame)? Only scalars, and
/// `opt` / `res` of scalars, can't.
fn holds_no_pointer(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Primitive(_) => true,
        TypeExpr::Opt(inner) => holds_no_pointer(inner),
        TypeExpr::Res(a, b) => holds_no_pointer(a) && holds_no_pointer(b),
        _ => false,
    }
}

fn is_array_param(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Arr(..))
}

impl Walk<'_, '_> {
    fn error(&mut self, message: String, span: &Span, hint: impl Into<String>) {
        self.errors.push(CompileError::type_error_with_hint(
            message,
            span.clone(),
            self.source,
            hint,
        ));
    }

    fn lookup(&self, name: &str) -> Option<&Option<TypeExpr>> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn block(&mut self, b: &Block) {
        self.scopes.push(HashMap::new());
        let defers = self.defers;
        for s in &b.stmts {
            self.stmt(s);
        }
        self.defers = defers;
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, ty, .. } | Stmt::GhostLet { name, ty, .. } => {
                if let Some(scope) = self.scopes.last_mut() {
                    scope.insert(name.clone(), Some(ty.clone()));
                }
            }
            Stmt::IfLet {
                name,
                then_block,
                else_block,
                ..
            } => {
                // The payload's type is not written in the tree: treat it as
                // one that may hold a pointer.
                self.scopes.push(HashMap::from([(
                    name.clone(),
                    Some(TypeExpr::Named(String::new())),
                )]));
                self.block(then_block);
                self.scopes.pop();
                if let Some(b) = else_block {
                    self.block(b);
                }
            }
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                self.block(then_block);
                let mut e = else_block.as_ref();
                while let Some(branch) = e {
                    match branch {
                        ElseBranch::Else(b) => {
                            self.block(b);
                            e = None;
                        }
                        ElseBranch::ElseIf(inner) => {
                            self.stmt(inner);
                            e = None;
                        }
                    }
                }
            }
            Stmt::While { body, .. } => self.block(body),
            Stmt::For { init, body, .. } => {
                self.scopes.push(HashMap::new());
                if let Some(ForInit::Let { name, ty, .. }) = init
                    && let Some(scope) = self.scopes.last_mut()
                {
                    scope.insert(name.clone(), Some(ty.clone()));
                }
                self.block(body);
                self.scopes.pop();
            }
            Stmt::Switch { cases, default, .. } => {
                for c in cases {
                    self.scopes.push(HashMap::new());
                    for s in &c.stmts {
                        self.stmt(s);
                    }
                    self.scopes.pop();
                }
                if let Some(d) = default {
                    self.scopes.push(HashMap::new());
                    for s in d {
                        self.stmt(s);
                    }
                    self.scopes.pop();
                }
            }
            // `match` (RFC 0011): every arm, with its binders in scope at
            // their payload types (a binder whose variant can't be told
            // apart may hold a pointer).
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    let scope = self.binders(&arm.pattern.kind);
                    self.scopes.push(scope);
                    self.block(&arm.body);
                    self.scopes.pop();
                }
            }
            Stmt::Defer { .. } => self.defers += 1,
            Stmt::Unsafe { body, .. } | Stmt::Block(body) => self.block(body),
            Stmt::Return {
                value: Some(value),
                span,
                tail: true,
            } => self.become_(value, span),
            _ => {}
        }
    }

    /// The names a `match` pattern binds, with their payload types when
    /// the variant is known.
    fn binders(&self, kind: &PatternKind) -> HashMap<String, Option<TypeExpr>> {
        let unknown = || Some(TypeExpr::Named(String::new()));
        match kind {
            PatternKind::Variant {
                name,
                binders: Some(bs),
            } => {
                let last = name.rsplit("::").next().unwrap_or(name);
                let fields = self
                    .program
                    .variants
                    .get(name.as_str())
                    .copied()
                    .or_else(|| {
                        let mut by_last = self
                            .program
                            .variants
                            .iter()
                            .filter(|(k, _)| k.rsplit("::").next() == Some(last));
                        match (by_last.next(), by_last.next()) {
                            (Some((_, f)), None) => Some(*f),
                            _ => None,
                        }
                    });
                bs.iter()
                    .enumerate()
                    .map(|(i, b)| {
                        let ty = fields.and_then(|f| f.get(i)).cloned();
                        (b.clone(), ty.or_else(unknown))
                    })
                    .collect()
            }
            PatternKind::Tag {
                binder: Some(b), ..
            } => HashMap::from([(b.clone(), unknown())]),
            _ => HashMap::new(),
        }
    }

    fn become_(&mut self, value: &Expr, span: &Span) {
        // The type checker reported anything else.
        let Expr::Call { callee, args, .. } = value else {
            return;
        };
        let Expr::Ident { name, .. } = callee.as_ref() else {
            return;
        };
        let caller = self.caller;
        if !caller.generics.is_empty() {
            self.error(
                format!("`become` in generic function `{}`", caller.name),
                span,
                "a guaranteed tail call needs one concrete signature; move the loop into a \
                 non-generic function",
            );
            return;
        }
        if caller.params.iter().any(|p| is_array_param(&p.ty)) {
            self.error(
                format!(
                    "`become` in `{}`, which takes an array by value",
                    caller.name
                ),
                span,
                "C passes an array as a pointer to the caller's copy, which a tail call would \
                 leave behind; pass a slice (a view into memory the caller owns) instead",
            );
            return;
        }
        let Some(callee_fn) = self.program.fns.get(name.as_str()).copied() else {
            let why = if self.program.externs.contains(name.as_str()) {
                "is a C function (`extern`)"
            } else {
                "is not a fastC function this program defines"
            };
            self.error(
                format!("`become {}(..)`: `{}` {}", name, name, why),
                span,
                "a guaranteed tail call goes to a fastC function; call a C function with \
                 `return f(args);`",
            );
            return;
        };
        if !callee_fn.generics.is_empty() {
            self.error(
                format!("`become` to generic function `{}`", name),
                span,
                "a guaranteed tail call needs one concrete signature; call a non-generic \
                 wrapper",
            );
            return;
        }
        let self_call = name == self.caller_name;
        if !self_call {
            let same = caller.params.len() == callee_fn.params.len()
                && caller
                    .params
                    .iter()
                    .zip(&callee_fn.params)
                    .all(|(a, b)| a.ty == b.ty)
                && caller.return_type == callee_fn.return_type;
            if !same {
                self.error(
                    format!(
                        "`become {}(..)` in `{}`: the two functions have different signatures",
                        name, caller.name
                    ),
                    span,
                    format!(
                        "a tail call to another function reuses the caller's frame, so both \
                         take and return the same types (C's musttail requires it): `{}` is \
                         `{}`, `{}` is `{}`. Give them one signature, or use `return`",
                        caller.name,
                        signature(caller),
                        name,
                        signature(callee_fn)
                    ),
                );
                return;
            }
        }
        if self.defers > 0 {
            self.error(
                "`become` with a pending `defer`".to_string(),
                span,
                "a deferred block would have to run after the callee returns, in a frame a tail \
                 call has already given up; run the cleanup before `become`, or use `return`",
            );
            return;
        }
        for a in args {
            self.argument(a);
        }
    }

    /// An argument must not point into this frame.
    fn argument(&mut self, e: &Expr) {
        match e {
            Expr::Addr { span, .. } | Expr::AddrM { span, .. } => {
                self.error(
                    "`become` passes an address in this function's frame".to_string(),
                    span,
                    "the frame is gone when the callee runs, so the address would dangle; pass \
                     the value, or a reference the caller gave you (a parameter)",
                );
            }
            Expr::Ident { name, span } => {
                if let Some(Some(ty)) = self.lookup(name).cloned()
                    && !holds_no_pointer(&ty)
                {
                    self.error(
                        format!(
                            "`become` passes local `{}`, which may point into this function's \
                             frame",
                            name
                        ),
                        span,
                        "the frame is gone when the callee runs; a tail call may pass scalars \
                         (integers, floats, bool, and opt / res of them), parameters and \
                         constants. Pass a parameter, or use `return`",
                    );
                }
            }
            other => {
                for c in other.children() {
                    self.argument(c);
                }
            }
        }
    }
}

fn signature(f: &FnDecl) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| crate::fmt::type_to_source(&p.ty))
        .collect();
    format!(
        "fn({}) -> {}",
        params.join(", "),
        crate::fmt::type_to_source(&f.return_type)
    )
}

/// The functions (by mangled name, `m__f`) that contain a `become` and
/// have an `@ensures`.
fn become_with_ensures(items: &[Item], path: &mut Vec<String>, out: &mut Vec<(String, Span)>) {
    for item in items {
        match item {
            Item::Fn(f) if !f.ensures.is_empty() && contains_become(&f.body) => {
                let mut p = path.clone();
                p.push(f.name.clone());
                out.push((p.join("__"), f.span.clone()));
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    become_with_ensures(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// A function that uses `become` can't check its `@ensures` at the tail
/// call, so each must be proven wherever the function checks contracts
/// (V1 and above). Runs after verification, before lowering.
pub fn ensures_gate(
    file: &File,
    report: &crate::discharge::DischargeReport,
    source: &str,
) -> Result<(), CompileError> {
    use crate::discharge::{ObligationKind, Status};
    let mut fns = Vec::new();
    become_with_ensures(&file.items, &mut Vec::new(), &mut fns);
    let mut errors = Vec::new();
    for (name, _) in fns {
        for ob in report
            .obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Ensures && o.function == name)
        {
            if !ob.level.checks_contracts()
                || matches!(ob.status, Status::Proven { .. })
                || crate::fault::active("tail-ensures-unchecked")
            {
                continue;
            }
            let why = match &ob.status {
                Status::Runtime { reason } => format!("not proven ({})", reason),
                Status::Disproved { .. } => "disproved".to_string(),
                _ => "not proven".to_string(),
            };
            errors.push(CompileError::verification(
                format!(
                    "`{}` uses `become`, so its @ensures({}) must be proven: it is {}",
                    name.replace("__", "::"),
                    crate::fmt::expr_to_source(&ob.expr),
                    why
                ),
                ob.span.clone(),
                source,
                "the check would run after the tail call returns, in a frame `become` has \
                 already given up. Prove the clause (install Z3 and add the @requires or \
                 @invariant it needs), drop it, or use `return` instead of `become`",
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}
