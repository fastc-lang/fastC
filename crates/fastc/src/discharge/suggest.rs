//! Suggested preconditions for disproved `@ensures` (#15), for any body
//! VIR models: straight-line or branchy.
//!
//! The body is executed symbolically on the AST, giving each `return`
//! as (path conditions, returned expression) over the parameters. Each
//! path contributes "conditions imply the goal with `result` replaced by
//! the returned expression"; the conjunction is the weakest
//! precondition. Paths are then dropped one at a time while Z3 still
//! confirms the rest, so the suggestion names only what the proof needs.
//! A suggestion is offered only if Z3 confirms it proves the goal and it
//! is satisfiable together with the existing `@requires` (a contradictory
//! precondition would "prove" anything).

use std::collections::HashMap;

use crate::ast::{BinOp, ElseBranch, Expr, Stmt, UnaryOp};

use super::smt::{SmtBackend, SmtResult};
use super::{DischargeConfig, Lowered};

/// Most return paths considered.
const MAX_PATHS: usize = 8;

/// A confirmed, satisfiable `@requires` making `@ensures[index]` hold.
pub(super) fn precondition(
    lw: &Lowered<'_>,
    index: usize,
    cfg: &DischargeConfig,
    backend: &SmtBackend,
) -> Option<Expr> {
    lw.vir.body.as_ref().ok()?;
    let goal = lw.decl.ensures.get(index)?;
    // Not for a quantified goal (RFC 0012): substituting into it could
    // capture its variable.
    let mut quantified = false;
    crate::vir::lower::visit(goal, &mut |x| quantified |= matches!(x, Expr::Quant { .. }));
    if quantified {
        return None;
    }
    // VIR bodies declare each name once; a `result` local or parameter
    // would make the substitution ambiguous.
    if lw.decl.params.iter().any(|p| p.name == "result") {
        return None;
    }
    let mut paths = Vec::new();
    let stmts: Vec<&Stmt> = lw.decl.body.stmts.iter().collect();
    exec(&stmts, Vec::new(), HashMap::new(), &mut paths)?;
    if paths.is_empty() || paths.len() > MAX_PATHS {
        return None;
    }
    // The clause is evaluated at `return`: parameters read their current
    // values there, and `result` is the returned expression.
    let mut parts: Vec<Expr> = paths
        .into_iter()
        .map(|(conds, value, state)| {
            let mut state = state;
            state.insert("result".to_string(), value);
            fold_variants(implication(&conds, tidy(subst_all(goal, &state))))
        })
        .collect();

    let proves = |parts: &[Expr]| -> bool {
        let Some(lowered) = parts
            .iter()
            .map(|p| crate::vir::lower::entry_expr(lw.decl, lw.types, p).ok())
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let Ok(q) = crate::vir::vc::ensures_query(&lw.vir, index, &lowered) else {
            return false;
        };
        matches!(
            backend.try_query(&q, cfg.smt_budget_ms, cfg.cache_root.as_deref()),
            SmtResult::Proven
        )
    };
    if !proves(&parts) {
        return None;
    }
    let mut i = parts.len();
    while i > 0 && parts.len() > 1 {
        i -= 1;
        let mut fewer = parts.clone();
        fewer.remove(i);
        if proves(&fewer) {
            parts = fewer;
        }
    }

    // Reject a precondition no input satisfies.
    let lowered = parts
        .iter()
        .map(|p| crate::vir::lower::entry_expr(lw.decl, lw.types, p).ok())
        .collect::<Option<Vec<_>>>()?;
    let sat = crate::vir::vc::satisfiable_query(&lw.vir, &lowered).ok()?;
    if !matches!(
        backend.try_query(&sat, cfg.smt_budget_ms, cfg.cache_root.as_deref()),
        SmtResult::Failed { .. }
    ) {
        return None;
    }

    let mut it = parts.into_iter();
    let first = it.next()?;
    Some(it.fold(first, |acc, p| binary(BinOp::And, acc, p)))
}

/// Path conditions, returned value, and assigned names' values at the
/// `return`, all over the parameters' entry values.
pub(crate) type Path = (Vec<Expr>, Expr, HashMap<String, Expr>);

/// Execute `stmts` symbolically, pushing a path per `return`. `state` maps
/// assigned names to their current value over the parameters. `None` for
/// anything the walk doesn't handle (calls, loops, ...).
pub(crate) fn exec(
    stmts: &[&Stmt],
    conds: Vec<Expr>,
    mut state: HashMap<String, Expr>,
    out: &mut Vec<Path>,
) -> Option<()> {
    let Some((first, rest)) = stmts.split_first() else {
        // Falling off the end checks no @ensures.
        return Some(());
    };
    if out.len() > MAX_PATHS {
        return None;
    }
    match first {
        Stmt::Let { name, init, .. } => {
            if name == "result" {
                return None;
            }
            let v = value(init, &state)?;
            state.insert(name.clone(), v);
            exec(rest, conds, state, out)
        }
        Stmt::Assign {
            lhs: Expr::Ident { name, .. },
            rhs,
            ..
        } => {
            let v = value(rhs, &state)?;
            state.insert(name.clone(), v);
            exec(rest, conds, state, out)
        }
        Stmt::Return { value: Some(v), .. } => {
            let v = value(v, &state)?;
            out.push((conds, v, state));
            Some(())
        }
        Stmt::Block(b) => {
            let mut all: Vec<&Stmt> = b.stmts.iter().collect();
            all.extend(rest.iter().copied());
            exec(&all, conds, state, out)
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            let c = value(cond, &state)?;
            let mut then_: Vec<&Stmt> = then_block.stmts.iter().collect();
            then_.extend(rest.iter().copied());
            let mut yes = conds.clone();
            yes.push(c.clone());
            exec(&then_, yes, state.clone(), out)?;
            let mut else_: Vec<&Stmt> = match else_block {
                Some(ElseBranch::Else(b)) => b.stmts.iter().collect(),
                Some(ElseBranch::ElseIf(s)) => vec![s.as_ref()],
                None => Vec::new(),
            };
            else_.extend(rest.iter().copied());
            let mut no = conds;
            no.push(negate(c));
            exec(&else_, no, state, out)
        }
        _ => None,
    }
}

/// `e` with assigned names replaced by their values; `None` if it calls
/// anything.
pub(crate) fn value(e: &Expr, state: &HashMap<String, Expr>) -> Option<Expr> {
    let mut calls = false;
    // A quantifier (RFC 0012) binds a name a substitution could capture.
    crate::vir::lower::visit(e, &mut |x| {
        calls |= matches!(x, Expr::Call { .. } | Expr::Quant { .. })
    });
    if calls {
        return None;
    }
    Some(subst_all(e, state))
}

/// Replace every identifier bound in `state` at once (a replacement is
/// not substituted into again).
pub(crate) fn subst_all(e: &Expr, state: &HashMap<String, Expr>) -> Expr {
    let names: Vec<String> = state.keys().cloned().collect();
    let values: Vec<Expr> = names.iter().map(|n| paren(state[n].clone())).collect();
    super::callsite::substitute(e, &names, &values)
}

// Nodes built here get the synthetic span `0..0`, which the type table
// never answers for, so VIR derives their types structurally.

fn paren(e: Expr) -> Expr {
    match e {
        Expr::Ident { .. } | Expr::IntLit { .. } | Expr::BoolLit { .. } | Expr::Paren { .. } => e,
        other => Expr::Paren {
            span: 0..0,
            inner: Box::new(other),
        },
    }
}

pub(crate) fn binary(op: BinOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        op,
        lhs: Box::new(wrap(l)),
        rhs: Box::new(wrap(r)),
        span: 0..0,
    }
}

/// Parenthesize a binary operand (fastC requires it for nesting).
fn wrap(e: Expr) -> Expr {
    match e {
        Expr::Binary { .. } => Expr::Paren {
            span: 0..0,
            inner: Box::new(e),
        },
        other => other,
    }
}

/// The negation of a condition, flipping comparisons where possible.
pub(crate) fn negate(c: Expr) -> Expr {
    match c {
        Expr::Paren { inner, .. } => negate(*inner),
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
            ..
        } => match *operand {
            Expr::Paren { inner, .. } => *inner,
            other => other,
        },
        Expr::Binary { op, lhs, rhs, span } => {
            let flipped = match op {
                BinOp::Lt => Some(BinOp::Ge),
                BinOp::Le => Some(BinOp::Gt),
                BinOp::Gt => Some(BinOp::Le),
                BinOp::Ge => Some(BinOp::Lt),
                BinOp::Eq => Some(BinOp::Ne),
                BinOp::Ne => Some(BinOp::Eq),
                _ => None,
            };
            match flipped {
                Some(op) => Expr::Binary { op, lhs, rhs, span },
                None => not(Expr::Binary { op, lhs, rhs, span }),
            }
        }
        other => not(other),
    }
}

fn not(e: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::Not,
        operand: Box::new(wrap(e)),
        span: 0..0,
    }
}

/// `is_ok(ok(x))` to `true`, `is_ok(err(e))` to `false` and so on (#137),
/// then the `&&` / `||` / `!` over constants this leaves.
pub(crate) fn fold_variants(e: Expr) -> Expr {
    fn constant(e: &Expr) -> Option<bool> {
        match e {
            Expr::BoolLit { value, .. } => Some(*value),
            Expr::Paren { inner, .. } => constant(inner),
            _ => None,
        }
    }
    let lit = |value| Expr::BoolLit { value, span: 0..0 };
    match e {
        Expr::Is { tag, value, span } => {
            let built = match strip(&value) {
                Expr::Some { .. } => Some(crate::ast::Tag::Some),
                Expr::None { .. } => Some(crate::ast::Tag::None),
                Expr::Ok { .. } => Some(crate::ast::Tag::Ok),
                Expr::Err { .. } => Some(crate::ast::Tag::Err),
                _ => None,
            };
            match built {
                Some(b) => lit(b == tag),
                None => Expr::Is { tag, value, span },
            }
        }
        Expr::Paren { inner, span } => match fold_variants(*inner) {
            b @ Expr::BoolLit { .. } => b,
            inner => Expr::Paren {
                inner: Box::new(inner),
                span,
            },
        },
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
            span,
        } => {
            let operand = fold_variants(*operand);
            match constant(&operand) {
                Some(v) => lit(!v),
                None => Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                    span,
                },
            }
        }
        Expr::Binary {
            op: op @ (BinOp::And | BinOp::Or),
            lhs,
            rhs,
            span,
        } => {
            let (l, r) = (fold_variants(*lhs), fold_variants(*rhs));
            // The identity of the operator: `true` for `&&`, `false` for `||`.
            let unit = op == BinOp::And;
            match (constant(&l), constant(&r)) {
                (Some(v), _) if v != unit => lit(v),
                (_, Some(v)) if v != unit => lit(v),
                (Some(_), _) => unparen(r),
                (_, Some(_)) => unparen(l),
                _ => Expr::Binary {
                    op,
                    lhs: Box::new(l),
                    rhs: Box::new(r),
                    span,
                },
            }
        }
        other => other,
    }
}

fn unparen(e: Expr) -> Expr {
    match e {
        Expr::Paren { inner, .. } => unparen(*inner),
        other => other,
    }
}

fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip(inner),
        other => other,
    }
}

/// `c1 && c2 -> q` as `!c1 || !c2 || q`.
pub(crate) fn implication(conds: &[Expr], q: Expr) -> Expr {
    conds
        .iter()
        .rev()
        .fold(q, |acc, c| binary(BinOp::Or, negate(c.clone()), acc))
}

/// Readability rewrites that keep meaning (fastC integer semantics):
/// `(a - b) >= 0` becomes `b <= a` (and likewise for >, <=, <), and
/// parentheses around a lone identifier or literal are dropped.
pub(crate) fn tidy(e: Expr) -> Expr {
    fn strip(e: Expr) -> Expr {
        match e {
            Expr::Paren { inner, span } => match *inner {
                i @ (Expr::Ident { .. } | Expr::IntLit { .. }) => i,
                other => Expr::Paren {
                    inner: Box::new(strip(other)),
                    span,
                },
            },
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op,
                lhs: Box::new(strip(*lhs)),
                rhs: Box::new(strip(*rhs)),
                span,
            },
            other => other,
        }
    }
    let e = strip(e);
    let Expr::Binary { op, lhs, rhs, span } = &e else {
        return e;
    };
    if !matches!(**rhs, Expr::IntLit { value: 0, .. }) {
        return e;
    }
    let diff = match &**lhs {
        Expr::Paren { inner, .. } => inner.as_ref(),
        other => other,
    };
    let Expr::Binary {
        op: BinOp::Sub,
        lhs: a,
        rhs: b,
        ..
    } = diff
    else {
        return e;
    };
    let (op, l, r) = match op {
        BinOp::Ge => (BinOp::Le, b, a),
        BinOp::Gt => (BinOp::Lt, b, a),
        BinOp::Le => (BinOp::Le, a, b),
        BinOp::Lt => (BinOp::Lt, a, b),
        _ => return e.clone(),
    };
    Expr::Binary {
        op,
        lhs: l.clone(),
        rhs: r.clone(),
        span: span.clone(),
    }
}
