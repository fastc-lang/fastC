//! The verified-core fragment, checked on the typed AST.
//!
//! The Pancake backend lowers from VIR, and VIR is exact only for what
//! it models: a body it can lower may still leave state out (a store
//! through a pointer changes no VIR variable, an `opt` local is only its
//! variant, a slice only its length). This pass accepts a function only
//! when every construct in it is one VIR models *completely*, so that
//! running the VIR is running the function. Anything else is refused
//! with the construct's name and span. See `docs/backends.md` for the
//! fragment.

use std::collections::HashSet;

use crate::ast::{
    Block, ElseBranch, Expr, FnDecl, ForInit, ForStep, PrimitiveType as P, Span, Stmt, TypeExpr,
};

use super::Unsupported;

/// Is `ty` an integer type of the fragment (every width and signedness,
/// `usize`; not `isize`) or `bool`?
pub fn scalar(ty: &TypeExpr) -> bool {
    matches!(
        ty,
        TypeExpr::Primitive(
            P::I8
                | P::I16
                | P::I32
                | P::I64
                | P::U8
                | P::U16
                | P::U32
                | P::U64
                | P::Usize
                | P::Bool
        )
    )
}

/// A short name for a type, for messages.
fn type_name(ty: &TypeExpr) -> &'static str {
    match ty {
        TypeExpr::Primitive(P::F32 | P::F64 | P::F32Ieee | P::F64Ieee) => "a float",
        TypeExpr::Primitive(P::Isize) => "`isize`",
        TypeExpr::Primitive(_) => "a primitive",
        TypeExpr::Named(_) | TypeExpr::NamedGeneric(..) => "a struct, enum or named type",
        TypeExpr::Ref(_) | TypeExpr::Mref(_) => "a reference",
        TypeExpr::Raw(_) | TypeExpr::Rawm(_) => "a raw pointer",
        TypeExpr::Own(_) => "an owning pointer",
        TypeExpr::Slice(_) => "a slice",
        TypeExpr::Arr(..) => "an array",
        TypeExpr::Opt(_) => "an `opt`",
        TypeExpr::Untrusted(_) => "an `untrusted` type",
        TypeExpr::Res(..) => "a `res`",
        TypeExpr::Fn { .. } => "a function pointer",
        TypeExpr::Void => "`void`",
        TypeExpr::Infer => "an inferred type",
    }
}

/// Check one function's signature, contracts and body.
pub fn check_fn(f: &FnDecl, name: &str) -> Result<(), Unsupported> {
    let fail = |construct: String, span: &Span| {
        Err(Unsupported {
            function: name.to_string(),
            construct,
            span: Some(span.clone()),
        })
    };
    if !f.generics.is_empty() {
        return fail("a generic function".into(), &f.span);
    }
    if f.is_unsafe {
        return fail(
            "an `unsafe fn` (its arithmetic is unchecked)".into(),
            &f.span,
        );
    }
    let mut scope = Scope::default();
    for p in &f.params {
        if !scalar(&p.ty) {
            return fail(
                format!("parameter `{}` of {}", p.name, type_name(&p.ty)),
                &p.span,
            );
        }
        scope.declare(&p.name);
    }
    if !(scalar(&f.return_type) || f.return_type == TypeExpr::Void) {
        return fail(
            format!("a return type of {}", type_name(&f.return_type)),
            &f.span,
        );
    }
    let mut c = Checker {
        name,
        in_clause: true,
    };
    for e in f.requires.iter().chain(&f.ensures) {
        c.expr(e)?;
    }
    // A predicate's expression is a specification (RFC 0023): as in a
    // clause, a call in it (which the verifier inlines) is refused.
    if let Some(e) = f.pred_body() {
        return c.expr(e);
    }
    c.in_clause = false;
    c.block(&f.body, &mut scope)
}

/// The names declared so far (locals may not be redeclared in a modelled
/// body, so a flat set is enough to tell locals from constants).
#[derive(Default)]
struct Scope {
    names: HashSet<String>,
}

impl Scope {
    fn declare(&mut self, n: &str) {
        self.names.insert(n.to_string());
    }
}

struct Checker<'a> {
    name: &'a str,
    /// In a contract clause: no calls.
    in_clause: bool,
}

impl Checker<'_> {
    fn fail<T>(&self, construct: impl Into<String>, span: Span) -> Result<T, Unsupported> {
        Err(Unsupported {
            function: self.name.to_string(),
            construct: construct.into(),
            span: Some(span),
        })
    }

    fn block(&mut self, b: &Block, scope: &mut Scope) -> Result<(), Unsupported> {
        for s in &b.stmts {
            self.stmt(s, scope)?;
        }
        Ok(())
    }

    fn local_ty(&self, name: &str, ty: &TypeExpr, span: &Span) -> Result<(), Unsupported> {
        if scalar(ty) {
            Ok(())
        } else {
            self.fail(
                format!("local `{}` of {}", name, type_name(ty)),
                span.clone(),
            )
        }
    }

    /// The left side of an assignment: a local or parameter.
    fn place(&self, lhs: &Expr, scope: &Scope) -> Result<(), Unsupported> {
        match lhs {
            Expr::Ident { name, span } => {
                if scope.names.contains(name) {
                    Ok(())
                } else {
                    self.fail(format!("an assignment to `{}`", name), span.clone())
                }
            }
            Expr::Paren { inner, .. } => self.place(inner, scope),
            other => self.fail(
                format!("an assignment to {}", expr_kind(other)),
                other.span(),
            ),
        }
    }

    fn stmt(&mut self, s: &Stmt, scope: &mut Scope) -> Result<(), Unsupported> {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            }
            | Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => {
                self.local_ty(name, ty, span)?;
                self.expr(init)?;
                scope.declare(name);
                Ok(())
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.place(lhs, scope)?;
                self.expr(rhs)
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.expr(cond)?;
                self.block(then_block, scope)?;
                match else_block {
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s, scope),
                    Some(ElseBranch::Else(b)) => self.block(b, scope),
                    None => Ok(()),
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                ..
            } => {
                for i in invariants {
                    self.clause(i)?;
                }
                self.expr(cond)?;
                self.block(body, scope)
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
                    Some(ForInit::Let { name, ty, init }) => {
                        self.local_ty(name, ty, &init.span())?;
                        self.expr(init)?;
                        scope.declare(name);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.place(lhs, scope)?;
                        self.expr(rhs)?;
                    }
                    Some(ForInit::Call(e)) => self.expr(e)?,
                    None => {}
                }
                for i in invariants {
                    self.clause(i)?;
                }
                if let Some(c) = cond {
                    self.expr(c)?;
                }
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.place(lhs, scope)?;
                        self.expr(rhs)?;
                    }
                    Some(ForStep::Call(e)) => self.expr(e)?,
                    None => {}
                }
                self.block(body, scope)
            }
            // `become` (RFC 0024): Pancake's own tail calls are not part of
            // the verified core yet.
            Stmt::Return {
                tail: true, span, ..
            } => self.fail("`become` (a guaranteed tail call)", span.clone()),
            Stmt::Return { value, .. } => match value {
                Some(v) => self.expr(v),
                None => Ok(()),
            },
            Stmt::Break { .. } | Stmt::Continue { .. } => Ok(()),
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Block(b) => self.block(b, scope),
            Stmt::Assert { cond, .. } => self.clause(cond),
            Stmt::IfLet { span, .. } => self.fail("`if let`", span.clone()),
            Stmt::Match { span, .. } => self.fail("`match`", span.clone()),
            Stmt::Switch { span, .. } => self.fail("`switch`", span.clone()),
            Stmt::Defer { span, .. } => self.fail("`defer`", span.clone()),
            Stmt::Unsafe { span, .. } => self.fail("an `unsafe` block", span.clone()),
        }
    }

    /// A contract clause, `@assert` or `@invariant`: no calls.
    fn clause(&mut self, e: &Expr) -> Result<(), Unsupported> {
        let was = std::mem::replace(&mut self.in_clause, true);
        let r = self.expr(e);
        self.in_clause = was;
        r
    }

    fn expr(&mut self, e: &Expr) -> Result<(), Unsupported> {
        match e {
            Expr::IntLit { .. } | Expr::BoolLit { .. } | Expr::Ident { .. } => Ok(()),
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs)?;
                self.expr(rhs)
            }
            Expr::Unary { operand, .. } => self.expr(operand),
            Expr::Paren { inner, .. } => self.expr(inner),
            Expr::Cast { ty, expr, span } => {
                if !scalar(ty) || *ty == TypeExpr::Primitive(P::Bool) {
                    return self.fail(format!("a cast to {}", type_name(ty)), span.clone());
                }
                self.expr(expr)
            }
            Expr::Call { callee, args, span } => {
                if self.in_clause {
                    return self.fail("a call in a contract clause", span.clone());
                }
                if crate::vir::lower::callee_name(callee).is_none() {
                    return self.fail("an indirect call", span.clone());
                }
                for a in args {
                    self.expr(a)?;
                }
                Ok(())
            }
            other => self.fail(expr_kind(other), other.span()),
        }
    }
}

/// What an expression the fragment refuses is, for messages.
fn expr_kind(e: &Expr) -> String {
    match e {
        Expr::FloatLit { .. } => "a float literal",
        Expr::FloatFn { op, .. } => {
            return format!("a float builtin (`{}`)", op.keyword());
        }
        Expr::Field { .. } => "a field access",
        Expr::Addr { .. } => "`addr`",
        Expr::AddrM { .. } => "`addrm`",
        Expr::Deref { .. } => "`deref`",
        Expr::At { .. } => "an index (`at`)",
        Expr::SizeOf { .. } => "`sizeof`",
        Expr::CStr { .. } => "a `cstr` literal",
        Expr::Bytes { .. } => "a `bytes` literal",
        Expr::None { .. } => "`none`",
        Expr::Null { .. } => "`null`",
        Expr::Some { .. } => "`some`",
        Expr::Ok { .. } => "`ok`",
        Expr::Err { .. } => "`err`",
        Expr::Is { .. } => "an `is_some` / `is_ok` test",
        Expr::IsVariant { .. } => "an `is(e, V)` test",
        Expr::UnwrapOr { .. } => "`unwrap_or`",
        Expr::IntFn { .. } => "an integer builtin (`bit_cast`, `mul_hi`)",
        Expr::StructLit { .. } => "a struct literal",
        Expr::Closure { .. } => "a closure",
        Expr::Cast { .. } => "a cast",
        Expr::Call { .. } => "a call",
        _ => "this expression",
    }
    .to_string()
}
