//! Canonical names for references to module items (issues #114, #118).
//!
//! The resolver decides, for every identifier, which declaration it
//! refers to by walking the scope chain: locals, then the enclosing
//! module (its own items and its `use` imports), then the parents up to
//! the root. Later passes (mono, lowering) used to redo that decision
//! with a flat, whole-program name table, so a bare `byte_at` could bind
//! to the prelude's `str::byte_at` instead of the user's own `byte_at`,
//! and an unqualified call inside `base64::f(...)`'s arguments could bind
//! in the wrong module.
//!
//! To make the resolver's decision the only one, it records the
//! canonical path of every reference to a module item (`str::byte_at`,
//! `base32::std_alphabet`; root items keep their bare name) and
//! [`Qualifications::apply`] rewrites the AST so each such reference
//! carries that path. Downstream passes then only map `::` to `__`.
//!
//! Nodes are keyed by address: `apply` must run on the same, unmoved
//! [`File`] the resolver walked (moving the `File` value itself is fine,
//! its nodes live on the heap). `apply` returns how many rewrites it
//! made so the caller can check every recorded entry was found.

use std::collections::HashMap;

use crate::ast::{
    Block, ConstExpr, ElseBranch, Expr, ExternItem, File, FnDecl, ForInit, ForStep, Item, Pattern,
    PatternKind, Stmt, TypeExpr,
};

use super::scope::{SymbolKind, SymbolTable, fn_type};

/// Canonical paths for reference nodes, keyed by node address.
#[derive(Debug, Default, Clone)]
pub struct Qualifications {
    /// `Expr::Ident` and `Expr::StructLit` nodes.
    exprs: HashMap<usize, String>,
    /// `TypeExpr::Named` nodes.
    types: HashMap<usize, String>,
    /// `ConstExpr::Ident` nodes (const initializers, `case` labels).
    consts: HashMap<usize, String>,
    /// The variant of a `match` / `if let` pattern (RFC 0011).
    patterns: HashMap<usize, String>,
}

fn addr<T>(node: &T) -> usize {
    node as *const T as usize
}

impl Qualifications {
    pub(super) fn record_expr(&mut self, node: &Expr, canonical: String) {
        self.exprs.insert(addr(node), canonical);
    }

    pub(super) fn record_type(&mut self, node: &TypeExpr, canonical: String) {
        self.types.insert(addr(node), canonical);
    }

    pub(super) fn record_const(&mut self, node: &ConstExpr, canonical: String) {
        self.consts.insert(addr(node), canonical);
    }

    pub(super) fn record_pattern(&mut self, node: &Pattern, canonical: String) {
        self.patterns.insert(addr(node), canonical);
    }

    /// Number of recorded rewrites.
    pub fn len(&self) -> usize {
        self.exprs.len() + self.types.len() + self.consts.len() + self.patterns.len()
    }

    /// True when nothing needs rewriting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Rewrite every recorded reference in `file` to its canonical path.
    /// Returns the number of nodes rewritten, which equals [`Self::len`]
    /// when `file` is the tree the resolver walked.
    pub fn apply(&self, file: &mut File) -> usize {
        if self.is_empty() {
            return 0;
        }
        let mut q = Apply {
            quals: self,
            applied: 0,
        };
        q.items(&mut file.items);
        q.applied
    }
}

struct Apply<'q> {
    quals: &'q Qualifications,
    applied: usize,
}

impl Apply<'_> {
    fn items(&mut self, items: &mut [Item]) {
        for item in items {
            match item {
                Item::Fn(f) => self.fn_decl(f),
                Item::Struct(s) => {
                    for field in &mut s.fields {
                        self.ty(&mut field.ty);
                    }
                }
                Item::Const(c) => {
                    self.ty(&mut c.ty);
                    self.const_expr(&mut c.value);
                }
                Item::Extern(block) => {
                    for ext in &mut block.items {
                        match ext {
                            ExternItem::Fn(proto) => {
                                for p in &mut proto.params {
                                    self.ty(&mut p.ty);
                                }
                                self.ty(&mut proto.return_type);
                            }
                            ExternItem::Struct(s) => {
                                for field in &mut s.fields {
                                    self.ty(&mut field.ty);
                                }
                            }
                            ExternItem::Enum(_) | ExternItem::Opaque(_) => {}
                        }
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &mut m.body {
                        self.items(body);
                    }
                }
                Item::TypeAlias(a) => {
                    self.ty(&mut a.ty);
                    if let Some(pred) = &mut a.refinement {
                        self.expr(pred);
                    }
                }
                Item::Enum(e) => {
                    for v in &mut e.variants {
                        for ty in v.fields.iter_mut().flatten() {
                            self.ty(ty);
                        }
                    }
                }
                Item::Opaque(_) | Item::Use(_) | Item::Impl(_) | Item::Trait(_) => {}
            }
        }
    }

    fn fn_decl(&mut self, f: &mut FnDecl) {
        for p in &mut f.params {
            self.ty(&mut p.ty);
        }
        self.ty(&mut f.return_type);
        for e in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
            self.expr(e);
        }
        for e in f.decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
            self.expr(e);
        }
        self.block(&mut f.body);
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { ty, init, .. } => {
                self.expr(init);
                self.ty(ty);
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_block {
                    Some(ElseBranch::ElseIf(inner)) => self.stmt(inner),
                    Some(ElseBranch::Else(b)) => self.block(b),
                    None => {}
                }
            }
            Stmt::IfLet {
                expr,
                then_block,
                else_block,
                ..
            } => {
                self.expr(expr);
                self.block(then_block);
                if let Some(b) = else_block {
                    self.block(b);
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    if let Some(canonical) = self.quals.patterns.get(&addr(&arm.pattern))
                        && let PatternKind::Variant { name, .. } = &mut arm.pattern.kind
                    {
                        *name = canonical.clone();
                        self.applied += 1;
                    }
                    self.block(&mut arm.body);
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.expr(cond);
                for e in invariants {
                    self.expr(e);
                }
                for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                    self.expr(e);
                }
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
                match init {
                    Some(ForInit::Let { ty, init, .. }) => {
                        self.expr(init);
                        self.ty(ty);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                    }
                    Some(ForInit::Call(e)) => self.expr(e),
                    None => {}
                }
                if let Some(c) = cond {
                    self.expr(c);
                }
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                    }
                    Some(ForStep::Call(e)) => self.expr(e),
                    None => {}
                }
                for e in invariants {
                    self.expr(e);
                }
                for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                    self.expr(e);
                }
                self.block(body);
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.expr(expr);
                for case in cases {
                    self.const_expr(&mut case.value);
                    for s in &mut case.stmts {
                        self.stmt(s);
                    }
                }
                if let Some(stmts) = default {
                    for s in stmts {
                        self.stmt(s);
                    }
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => self.block(body),
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Assert { cond, .. } => self.expr(cond),
            Stmt::GhostLet { ty, init, .. } => {
                self.expr(init);
                self.ty(ty);
            }
            Stmt::Block(b) => self.block(b),
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Some(canonical) = self.quals.exprs.get(&addr(e)) {
            match e {
                Expr::Ident { name, .. }
                | Expr::StructLit { name, .. }
                | Expr::IsVariant { variant: name, .. } => {
                    *name = canonical.clone();
                    self.applied += 1;
                }
                _ => {}
            }
        }
        match e {
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::Ident { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. } => {}
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::At { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            Expr::Unary { operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. } => self.expr(operand),
            Expr::Paren { inner, .. } => self.expr(inner),
            Expr::Some { value, .. }
            | Expr::Ok { value, .. }
            | Expr::Err { value, .. }
            | Expr::Is { value, .. }
            | Expr::IsVariant { value, .. }
            | Expr::FloatFn { value, .. } => self.expr(value),
            Expr::UnwrapOr { value, default, .. } => {
                self.expr(value);
                self.expr(default);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Call { callee, args, .. } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Field { base, .. } => self.expr(base),
            Expr::Cast { ty, expr, .. } => {
                self.ty(ty);
                self.expr(expr);
            }
            Expr::SizeOf { ty, .. } | Expr::None { ty, .. } | Expr::Null { ty, .. } => self.ty(ty),
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&mut f.value);
                }
            }
            Expr::Closure {
                params, ret, body, ..
            } => {
                for p in params {
                    self.ty(&mut p.ty);
                }
                self.ty(ret);
                self.block(body);
            }
            Expr::ArrayLit { elems, count, .. } => {
                for x in elems {
                    self.expr(x);
                }
                if let Some(n) = count {
                    self.const_expr(n);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.expr(base);
                self.expr(lo);
                self.expr(hi);
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.expr(lo);
                self.expr(hi);
                self.expr(body);
            }
        }
    }

    fn const_expr(&mut self, e: &mut ConstExpr) {
        if let Some(canonical) = self.quals.consts.get(&addr(e))
            && let ConstExpr::Ident(name) = e
        {
            *name = canonical.clone();
            self.applied += 1;
        }
        match e {
            ConstExpr::Binary { lhs, rhs, .. } => {
                self.const_expr(lhs);
                self.const_expr(rhs);
            }
            ConstExpr::Unary { operand, .. } => self.const_expr(operand),
            ConstExpr::Paren(inner) => self.const_expr(inner),
            ConstExpr::Cast { ty, expr } => {
                self.ty(ty);
                self.const_expr(expr);
            }
            ConstExpr::Array { elems, count } => {
                for x in elems {
                    self.const_expr(x);
                }
                if let Some(n) = count {
                    self.const_expr(n);
                }
            }
            ConstExpr::IntLit(_)
            | ConstExpr::FloatLit(_)
            | ConstExpr::BoolLit(_)
            | ConstExpr::Ident(_)
            | ConstExpr::CStr(_)
            | ConstExpr::Bytes(_)
            | ConstExpr::Embed(_) => {}
        }
    }

    fn ty(&mut self, t: &mut TypeExpr) {
        if let Some(canonical) = self.quals.types.get(&addr(t))
            && let TypeExpr::Named(name) | TypeExpr::NamedGeneric(name, _) = t
        {
            *name = canonical.clone();
            self.applied += 1;
        }
        match t {
            TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer | TypeExpr::Named(_) => {}
            TypeExpr::NamedGeneric(_, args) => {
                for a in args {
                    self.ty(a);
                }
            }
            TypeExpr::Ref(inner)
            | TypeExpr::Mref(inner)
            | TypeExpr::Raw(inner)
            | TypeExpr::Rawm(inner)
            | TypeExpr::Own(inner)
            | TypeExpr::Slice(inner)
            | TypeExpr::Opt(inner)
            | TypeExpr::Untrusted(inner)
            | TypeExpr::Arr(inner, _) => self.ty(inner),
            TypeExpr::Res(ok, err) => {
                self.ty(ok);
                self.ty(err);
            }
            TypeExpr::Fn { params, ret, .. } => {
                for p in params {
                    self.ty(p);
                }
                self.ty(ret);
            }
        }
    }
}

/// Give the symbol of every module-level item the type the qualified
/// `file` declares it with, so a function's signature, a constant's type
/// and an enum variant's type name module types by their canonical path
/// (`m::S`) wherever the symbol is looked up from. The resolver built
/// the symbols from the unqualified declarations, where a type is
/// written by its bare, scope-relative name. `imports` (see
/// [`super::Resolver`]) refreshes the copies `use` made, in import order
/// so a re-exported symbol picks up its source's new type.
pub(super) fn canonical_symbol_types(
    symbols: &mut SymbolTable,
    file: &File,
    imports: &[(usize, String, usize)],
) {
    retype_items(symbols, &file.items, 0, &mut Vec::new());
    for (scope, name, from) in imports {
        if let Some(ty) = symbols.lookup_in_scope(*from, name).map(|s| s.ty.clone()) {
            symbols.set_type_in_scope(*scope, name, ty);
        }
    }
}

fn retype_items(symbols: &mut SymbolTable, items: &[Item], scope: usize, path: &mut Vec<String>) {
    let canonical = |path: &[String], name: &str| {
        if path.is_empty() {
            name.to_string()
        } else {
            format!("{}::{}", path.join("::"), name)
        }
    };
    for item in items {
        match item {
            Item::Fn(f) => {
                let ty = fn_type(
                    f.params.iter().map(|p| p.ty.clone()).collect(),
                    f.return_type.clone(),
                    f.is_unsafe,
                );
                if matches!(
                    symbols.lookup_in_scope(scope, &f.name).map(|s| &s.kind),
                    Some(SymbolKind::Function { .. })
                ) {
                    symbols.set_type_in_scope(scope, &f.name, ty);
                }
            }
            Item::Const(c) => symbols.set_type_in_scope(scope, &c.name, c.ty.clone()),
            Item::Struct(s) => {
                let ty = TypeExpr::Named(canonical(path, &s.name));
                symbols.set_type_in_scope(scope, &s.name, ty);
            }
            Item::Enum(e) => {
                let ty = TypeExpr::Named(canonical(path, &e.name));
                symbols.set_type_in_scope(scope, &e.name, ty.clone());
                for v in &e.variants {
                    symbols.set_type_in_scope(scope, &format!("{}_{}", e.name, v.name), ty.clone());
                }
            }
            Item::Extern(block) => {
                for ext in &block.items {
                    if let ExternItem::Fn(proto) = ext {
                        let ty = fn_type(
                            proto.params.iter().map(|p| p.ty.clone()).collect(),
                            proto.return_type.clone(),
                            // Every extern function is unsafe to call (#167).
                            true,
                        );
                        symbols.set_type_in_scope(scope, &proto.name, ty);
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body
                    && let Some(SymbolKind::Module { scope_id }) = symbols
                        .lookup_in_scope(scope, &m.name)
                        .map(|s| s.kind.clone())
                {
                    path.push(m.name.clone());
                    retype_items(symbols, body, scope_id, path);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}
