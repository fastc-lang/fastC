//! Lints for contracts that mislead (#182).
//!
//! A contract can verify and still say much less than it appears to: a
//! tautology is proven by the syntactic tier, an `@ensures` that the
//! return type already implies is proven by Z3 without looking at the
//! body, and an `@ensures` of a function whose `@requires` can never hold
//! is proven vacuously. None of these is a soundness problem, which is
//! exactly why a reviewer needs to be told. Each lint has a stable code:
//!
//! | Code | Name | What it means |
//! |---|---|---|
//! | `MC001` | `unsatisfiable-requires` | No input satisfies the `@requires` (with the refined parameter types), so every `@ensures` is proven vacuously and every call is rejected. |
//! | `MC002` | `type-implied` | An `@ensures` is implied by the `@requires` and the parameter and return types alone (the body is not needed), or a `@requires` by the parameter types alone. |
//! | `MC003` | `tautology` | The clause is true by its shape (`x >= x`, `true`, `(a + 0) == a`). |
//! | `MC004` | `constrains-nothing` | An `@ensures` mentions neither `result`, an `mref` parameter nor the elements of a slice parameter (since 1.6): it says nothing about what the function produces. |
//! | `MC005` | `unconstrained-output` | A function with `@ensures` leaves an output unconstrained: its result, a field of its struct result, or an `mref` parameter (or, since 1.6, the elements of a slice parameter) its body writes. |
//! | `MC006` | `wrapping-arithmetic` | Unsigned `+` or `-` in a clause can overflow within the `@requires` range: since 1.6 (RFC 0033) its check traps there, and in an `@overflow(wrap)` function the clause holds (or fails) about the wrapped value. |
//! | `MC007` | `refinement-implied-by-base` | A refinement predicate is implied by its base type (`u8 where self <= 255`). |
//! | `MC008` | `empty-range` | A quantifier's range is empty whenever the `@requires` hold (since 1.6, RFC 0012): its `forall` is true and its `exists` false, whatever the body says. |
//!
//! `MC001`, `MC006`, `MC007`, `MC008` and most of `MC002` need Z3; without it only
//! the syntactic lints and the unsigned `x >= 0` case of `MC002` run.
//! Each lint says which method found it. Lints are warnings: they never
//! change a verdict, unless the project sets
//! `[lints] misleading_contracts = "deny"`.

use std::collections::BTreeSet;
use std::path::Path;

use super::smt::{SmtBackend, SmtResult};
use super::{DischargeConfig, Lowered};
use crate::ast::{BinOp, Expr, File, FnDecl, Item, Span, Stmt, TypeExpr};
use crate::vir::vc::{Decl, implication_query};
use crate::vir::{ArithOp, CmpOp, IntTy, Ty, Var};

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lint {
    /// `MC001` .. `MC008`.
    pub code: &'static str,
    /// `unsatisfiable-requires`, ...
    pub name: &'static str,
    /// The function (`m::f`), or for `MC007` the refined type.
    pub function: String,
    /// `requires`, `ensures`, `type`, or `None` for a whole-function lint.
    pub clause: Option<&'static str>,
    /// Index of the clause among its kind.
    pub index: Option<usize>,
    /// The clause (or output) as source.
    pub goal: String,
    pub message: String,
    /// `smt` or `syntactic`.
    pub method: &'static str,
    /// Inputs Z3 found, for `MC006`.
    pub counterexample: std::collections::BTreeMap<String, String>,
    pub span: Span,
}

/// Every lint: code, name, one-line summary.
pub const LINTS: &[(&str, &str, &str)] = &[
    (
        "MC001",
        "unsatisfiable-requires",
        "no input satisfies the @requires, so every @ensures is proven vacuously",
    ),
    (
        "MC002",
        "type-implied",
        "the clause is implied by the types (and @requires) alone",
    ),
    ("MC003", "tautology", "the clause is true by its shape"),
    (
        "MC004",
        "constrains-nothing",
        "the @ensures mentions neither result, an mref parameter nor a slice's elements",
    ),
    (
        "MC005",
        "unconstrained-output",
        "an output of a function with @ensures is not mentioned by any of them",
    ),
    (
        "MC006",
        "wrapping-arithmetic",
        "unsigned arithmetic in the clause can overflow (or wrap) within the @requires range",
    ),
    (
        "MC007",
        "refinement-implied-by-base",
        "the refinement predicate is implied by its base type",
    ),
    (
        "MC008",
        "empty-range",
        "a quantifier's range is empty whenever the @requires hold",
    ),
];

fn name_of(code: &str) -> &'static str {
    LINTS
        .iter()
        .find(|(c, _, _)| *c == code)
        .map_or("", |(_, n, _)| n)
}

impl Lint {
    fn new(code: &'static str, function: &str, method: &'static str, span: Span) -> Lint {
        Lint {
            code,
            name: name_of(code),
            function: function.to_string(),
            clause: None,
            index: None,
            goal: String::new(),
            message: String::new(),
            method,
            counterexample: Default::default(),
            span,
        }
    }

    fn at(mut self, clause: &'static str, index: usize, e: &Expr) -> Lint {
        self.clause = Some(clause);
        self.index = Some(index);
        self.goal = crate::fmt::expr_to_source(e);
        self
    }

    fn says(mut self, message: impl Into<String>) -> Lint {
        self.message = message.into();
        self
    }

    /// One line: `warning[MC002] f: @ensures(result >= 0): ...`.
    pub fn render(&self) -> String {
        let what = match self.clause {
            Some("type") => format!("type {}", self.function),
            Some(c) => format!("{}: @{}({})", self.function, c, self.goal),
            None => self.function.clone(),
        };
        format!(
            "warning[{}] {}: {} ({})",
            self.code, what, self.message, self.name
        )
    }

    /// The JSON object of this lint.
    pub fn json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "code": self.code,
            "name": self.name,
            "severity": "warning",
            "function": self.function,
            "clause": self.clause,
            "index": self.index,
            "goal": self.goal,
            "message": self.message,
            "method": self.method,
        });
        if !self.counterexample.is_empty() {
            v["counterexample"] = serde_json::json!(self.counterexample);
        }
        v
    }
}

/// How the lints ask Z3.
struct Solver<'a> {
    backend: &'a SmtBackend,
    timeout_ms: u64,
    cache: Option<&'a Path>,
}

impl Solver<'_> {
    /// `assumptions ⇒ goal` over `decls`: `Some(None)` holds,
    /// `Some(Some(model))` fails with a model, `None` undecided.
    fn implies(
        &self,
        decls: &[Decl],
        assumptions: &[crate::vir::Expr],
        goal: &crate::vir::Expr,
    ) -> Option<Option<std::collections::BTreeMap<String, String>>> {
        let mut q = implication_query(decls.to_vec(), assumptions, goal).ok()?;
        // A lint is a hint: when the query instantiated a quantifier (RFC
        // 0012), its proof stands but its model may not, and the slower
        // exact query is not worth asking.
        let instantiated = q.exact.take().is_some();
        match self.backend.try_query(&q, self.timeout_ms, self.cache) {
            SmtResult::Proven => Some(None),
            SmtResult::Failed { model, .. } if !instantiated => Some(Some(model)),
            _ => None,
        }
    }
}

/// What the lints look at: the functions `fns` (the prelude left out),
/// and the refined types in `refinements` whose names `skip` does not
/// select.
pub(super) struct Input<'a, 'b> {
    pub file: &'a File,
    pub fns: &'a [&'a Lowered<'b>],
    pub refinements: Option<&'a crate::refine::Refinements>,
    pub types: Option<&'a crate::typecheck::TypeTable>,
    pub ctx: &'a crate::vir::Ctx<'a>,
    pub skip: &'a dyn Fn(&str) -> bool,
}

/// See [`Input`].
pub(super) fn run(
    input: &Input<'_, '_>,
    cfg: &DischargeConfig,
    smt: Option<&SmtBackend>,
) -> Vec<Lint> {
    let Input {
        file,
        fns,
        refinements,
        types,
        ctx,
        skip,
    } = *input;
    let solver = smt.filter(|b| b.is_available()).map(|backend| Solver {
        backend,
        timeout_ms: cfg.smt_budget_ms,
        cache: cfg.cache_root.as_deref(),
    });
    let structs = struct_fields(file);
    let mut out = Vec::new();
    // Monomorphised copies of one generic function share its clauses'
    // spans: report each finding once.
    let mut seen = BTreeSet::new();
    // A function whose body a per-module check elided (RFC 0015) has its
    // lints replayed from the check's record; the others' are noted for
    // their module's record.
    let elision = crate::db::units::elision();
    for lw in fns.iter() {
        let start = lw.decl.span.start;
        let found = match elision.as_deref().and_then(|e| e.get(start)) {
            Some(e) => e.lints.clone(),
            None => function(lw, &structs, solver.as_ref()),
        };
        for l in found {
            if seen.insert((l.code, l.span.start, l.span.end, l.goal.clone())) {
                if let Some(e) = &elision {
                    e.note_lint(start, &l);
                }
                out.push(l);
            }
        }
    }
    if let (Some(r), Some(s)) = (refinements, solver.as_ref()) {
        for def in r.defs.values().filter(|d| !skip(&d.name)) {
            if let Some(l) = refinement(def, types, ctx, s)
                && seen.insert((l.code, l.span.start, l.span.end, l.goal.clone()))
            {
                out.push(l);
            }
        }
    }
    out
}

/// Struct name (last segment) to its field names.
fn struct_fields(file: &File) -> std::collections::HashMap<String, Vec<String>> {
    fn walk(items: &[Item], out: &mut std::collections::HashMap<String, Vec<String>>) {
        for item in items {
            match item {
                Item::Struct(s) => {
                    out.insert(
                        s.name.clone(),
                        s.fields.iter().map(|f| f.name.clone()).collect(),
                    );
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        walk(body, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = std::collections::HashMap::new();
    walk(&file.items, &mut out);
    out
}

fn is_unsigned(ty: &TypeExpr) -> bool {
    use crate::ast::PrimitiveType as P;
    matches!(
        ty,
        TypeExpr::Primitive(P::U8 | P::U16 | P::U32 | P::U64 | P::Usize)
    )
}

fn is_mref(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Mref(_))
}

/// Does `e` read the elements of the slice `name` (`at(name, i)`), an
/// output of a function that writes them (RFC 0012)?
fn mentions_elements(e: &Expr, name: &str) -> bool {
    let mut found = false;
    crate::vir::lower::visit(e, &mut |x| {
        if let Expr::At { base, .. } = x
            && let Expr::Ident { name: n, .. } = strip(base)
        {
            found |= n == name;
        }
    });
    found
}

/// Does `e` mention the identifier `name`?
fn mentions(e: &Expr, name: &str) -> bool {
    let mut found = false;
    crate::vir::lower::visit(e, &mut |x| {
        if let Expr::Ident { name: n, .. } = x {
            found |= n == name;
        }
    });
    found
}

fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip(inner),
        other => other,
    }
}

/// `x >= 0`, `0 <= x`, `x > -1`, `-1 < x` for `x` in `unsigned`.
fn unsigned_nonneg(e: &Expr, unsigned: &[&str]) -> bool {
    let Expr::Binary { op, lhs, rhs, .. } = strip(e) else {
        return false;
    };
    let int = |e: &Expr| match strip(e) {
        Expr::IntLit { value, .. } => Some(*value),
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            operand,
            ..
        } => match strip(operand) {
            Expr::IntLit { value, .. } => Some(-*value),
            _ => None,
        },
        _ => None,
    };
    let var = |e: &Expr| matches!(strip(e), Expr::Ident { name, .. } if unsigned.contains(&name.as_str()));
    matches!(
        (op, int(lhs), int(rhs)),
        (BinOp::Ge, None, Some(0)) | (BinOp::Gt, None, Some(-1))
    ) && var(lhs)
        || matches!(
            (op, int(lhs), int(rhs)),
            (BinOp::Le, Some(0), None) | (BinOp::Lt, Some(-1), None)
        ) && var(rhs)
}

/// The lints of one function.
fn function(
    lw: &Lowered<'_>,
    structs: &std::collections::HashMap<String, Vec<String>>,
    solver: Option<&Solver<'_>>,
) -> Vec<Lint> {
    let f: &FnDecl = lw.decl;
    if f.requires.is_empty() && f.ensures.is_empty() {
        return Vec::new();
    }
    let name = crate::prove::display_name(&lw.vir.name);
    let vir = &lw.vir;
    let mut out = Vec::new();

    let mut decls: Vec<Decl> = vir
        .params
        .iter()
        .map(|p| Decl {
            symbol: p.var.name.clone(),
            source: Some(p.source.clone()),
            ty: p.var.ty,
        })
        .collect();
    let param_decls = decls.clone();
    for r in vir
        .result
        .iter()
        .chain(&vir.result_elems)
        .chain(&vir.result_payload)
    {
        decls.push(Decl {
            symbol: r.name.clone(),
            source: Some("result".to_string()),
            ty: r.ty,
        });
    }
    // An @ensures reads the slices' elements at the `return`, which the
    // body may have written (RFC 0012): its own symbols, not the entry's.
    for (_, v) in crate::vir::elems_at_return(vir) {
        decls.push(Decl {
            symbol: v.name,
            source: None,
            ty: v.ty,
        });
    }
    let at_return = |e: &crate::vir::Expr| -> crate::vir::Expr { crate::vir::at_return(vir, e) };
    let requires: Vec<crate::vir::Expr> = vir
        .param_facts
        .iter()
        .cloned()
        .chain(vir.requires.iter().filter_map(|r| r.as_ref().ok().cloned()))
        .collect();

    // MC001: no input satisfies the preconditions.
    let mut unsat = false;
    if let Some(s) = solver
        && !f.requires.is_empty()
        && let Some(None) = s.implies(&param_decls, &requires, &crate::vir::Expr::Bool(false))
    {
        unsat = true;
        out.push(Lint::new("MC001", &name, "smt", f.span.clone()).says(
            "no input satisfies the @requires (with the refined parameter types): every \
                 @ensures is proven vacuously, and every call is rejected",
        ));
    }

    let unsigned_params: Vec<&str> = f
        .params
        .iter()
        .filter(|p| is_unsigned(&p.ty))
        .map(|p| p.name.as_str())
        .collect();
    let mref_params: Vec<&str> = f
        .params
        .iter()
        .filter(|p| is_mref(&p.ty))
        .map(|p| p.name.as_str())
        .collect();
    // A slice parameter's elements can be written: an output (RFC 0012).
    let slice_params: Vec<&str> = f
        .params
        .iter()
        .filter(|p| matches!(p.ty, TypeExpr::Slice(_)))
        .map(|p| p.name.as_str())
        .collect();

    // Which names are integers or `bool`s: a float `x == x` is false for
    // NaN, so it is no tautology (#308).
    let int_name = |n: &str| {
        let ty = if n == "result" {
            Some(&f.return_type)
        } else {
            f.params.iter().find(|p| p.name == n).map(|p| &p.ty)
        };
        ty.is_some_and(|t| super::syntactic::is_int_label(&super::type_label_from(t)))
    };
    for (i, e) in f.requires.iter().enumerate() {
        let span = e.span();
        if super::syntactic::always_true(e, &int_name) {
            out.push(
                Lint::new("MC003", &name, "syntactic", span)
                    .at("requires", i, e)
                    .says("this precondition is true by its shape and rules out nothing"),
            );
            continue;
        }
        if unsigned_nonneg(e, &unsigned_params) {
            out.push(
                Lint::new("MC002", &name, "syntactic", span)
                    .at("requires", i, e)
                    .says("an unsigned value is always >= 0: this precondition rules out nothing"),
            );
            continue;
        }
        if let (Some(s), Some(Ok(r))) = (solver, vir.requires.get(i))
            && let Some(None) = s.implies(&param_decls, &vir.param_facts, r)
        {
            out.push(
                Lint::new("MC002", &name, "smt", span)
                    .at("requires", i, e)
                    .says(
                        "the parameter types already guarantee this precondition: it rules out \
                         nothing",
                    ),
            );
        }
    }

    let unsigned_result = is_unsigned(&f.return_type);
    for (i, e) in f.ensures.iter().enumerate() {
        let span = e.span();
        if super::syntactic::always_true(e, &int_name) {
            out.push(
                Lint::new("MC003", &name, "syntactic", span)
                    .at("ensures", i, e)
                    .says("this postcondition is true by its shape: it promises nothing"),
            );
            continue;
        }
        let about_output = mentions(e, "result")
            || mref_params.iter().any(|p| mentions(e, p))
            || slice_params.iter().any(|p| mentions_elements(e, p));
        if !about_output {
            out.push(
                Lint::new("MC004", &name, "syntactic", span)
                    .at("ensures", i, e)
                    .says(
                        "this postcondition mentions neither `result`, an `mref` parameter nor \
                         the elements of a slice parameter, so it says nothing about what the \
                         function produces",
                    ),
            );
            continue;
        }
        if unsat {
            continue;
        }
        if unsigned_result && unsigned_nonneg(e, &["result"]) {
            out.push(
                Lint::new("MC002", &name, "syntactic", span)
                    .at("ensures", i, e)
                    .says("an unsigned result is always >= 0: this postcondition promises nothing"),
            );
            continue;
        }
        if let (Some(s), Some(Ok(g))) = (solver, vir.ensures.get(i))
            && vir.result.is_some()
            && let Some(None) = s.implies(&decls, &requires, &at_return(g))
        {
            out.push(
                Lint::new("MC002", &name, "smt", span)
                    .at("ensures", i, e)
                    .says(
                        "the @requires and the parameter and return types imply this \
                         postcondition without the body: any body of this type meets it",
                    ),
            );
        }
    }

    // MC006: unsigned arithmetic in a clause that can overflow (or wrap).
    if let Some(s) = solver
        && !unsat
    {
        let clauses = f
            .requires
            .iter()
            .zip(&vir.requires)
            .enumerate()
            .map(|(i, (e, r))| ("requires", i, e, r))
            .chain(
                f.ensures
                    .iter()
                    .zip(&vir.ensures)
                    .enumerate()
                    .map(|(i, (e, r))| ("ensures", i, e, r)),
            );
        for (kind, i, e, lowered) in clauses {
            let Ok(clause) = lowered else { continue };
            // Every other clause is assumed: the requires, and for an
            // @ensures the other @ensures too.
            let mut hyps: Vec<crate::vir::Expr> = vir.param_facts.clone();
            for (j, r) in vir.requires.iter().enumerate() {
                if let Ok(r) = r
                    && !(kind == "requires" && j == i)
                {
                    hyps.push(r.clone());
                }
            }
            if kind == "ensures" {
                for (j, r) in vir.ensures.iter().enumerate() {
                    if let Ok(r) = r
                        && j != i
                    {
                        hyps.push(at_return(r));
                    }
                }
            }
            let clause = &if kind == "ensures" {
                at_return(clause)
            } else {
                clause.clone()
            };
            let mut ops = Vec::new();
            wrapping_ops(clause, &mut Vec::new(), &mut ops);
            // A sum or difference the clause also tests for wrapping
            // (`a + b >= a`) is about the wrap everywhere in the clause.
            let mut tested = Vec::new();
            wrap_tests(clause, &mut tested);
            ops.retain(|(_, op, a, b, t, wraps)| {
                let (a, b) = (Box::new(a.clone()), Box::new(b.clone()));
                let e = if *wraps {
                    crate::vir::Expr::Wrap(*op, a, b, *t)
                } else {
                    crate::vir::Expr::Arith(*op, a, b, *t)
                };
                !tested.contains(&e)
            });
            for (guards, op, a, b, t, wraps) in ops {
                let goal = match op {
                    ArithOp::Sub => {
                        crate::vir::Expr::Cmp(CmpOp::Ge, Box::new(a.clone()), Box::new(b.clone()))
                    }
                    _ => crate::vir::Expr::Cmp(
                        CmpOp::Ge,
                        Box::new(crate::vir::Expr::Wrap(
                            ArithOp::Add,
                            Box::new(a.clone()),
                            Box::new(b.clone()),
                            t,
                        )),
                        Box::new(a.clone()),
                    ),
                };
                let mut h = hyps.clone();
                h.extend(guards);
                let d = if kind == "ensures" {
                    &decls
                } else {
                    &param_decls
                };
                if let Some(Some(model)) = s.implies(d, &h, &goal) {
                    // An unsigned `+` / `-` is checked since 1.6 (RFC
                    // 0033): out of range, the clause's check traps; only
                    // in an `@overflow(wrap)` function is it about the
                    // wrapped value.
                    let what = if wraps {
                        "can wrap (at {t}, `@overflow(wrap)`) for inputs the @requires allow, \
                         so the clause is about the wrapped value"
                    } else {
                        "can overflow (at {t}) for inputs the @requires allow, so checking the \
                         clause traps there instead of deciding it"
                    };
                    let mut l = Lint::new("MC006", &name, "smt", e.span())
                        .at(kind, i, e)
                        .says(format!(
                            "unsigned `{}` in this clause {}; add a bound such as `{}`, or \
                             compare without subtracting",
                            if op == ArithOp::Sub { "-" } else { "+" },
                            what.replace("{t}", &t.name()),
                            if op == ArithOp::Sub {
                                "a >= b"
                            } else {
                                "a <= MAX - b"
                            }
                        ));
                    l.counterexample = model;
                    out.push(l);
                    break;
                }
            }
        }
    }

    // MC008: a quantifier whose range is empty under the @requires (RFC
    // 0012): `forall(k in 0..0, ...)` promises nothing.
    if let Some(s) = solver
        && !unsat
    {
        let clauses = f
            .requires
            .iter()
            .zip(&vir.requires)
            .enumerate()
            .map(|(i, (e, r))| ("requires", i, e, r.as_ref().ok().cloned()))
            .chain(
                f.ensures
                    .iter()
                    .zip(&vir.ensures)
                    .enumerate()
                    .map(|(i, (e, r))| ("ensures", i, e, r.as_ref().ok().map(&at_return))),
            );
        for (kind, i, e, lowered) in clauses {
            let Some(clause) = lowered else { continue };
            // The other @requires (for a @requires) or all of them.
            let hyps: Vec<crate::vir::Expr> = vir
                .param_facts
                .iter()
                .cloned()
                .chain(
                    vir.requires
                        .iter()
                        .enumerate()
                        .filter(|(j, _)| !(kind == "requires" && *j == i))
                        .filter_map(|(_, r)| r.as_ref().ok().cloned()),
                )
                .collect();
            for (all, lo, hi) in empty_range_candidates(&clause) {
                let goal = crate::vir::Expr::Cmp(CmpOp::Le, Box::new(hi), Box::new(lo));
                if let Some(None) = s.implies(&decls, &hyps, &goal) {
                    out.push(
                        Lint::new("MC008", &name, "smt", e.span())
                            .at(kind, i, e)
                            .says(format!(
                                "a quantifier in this clause ranges over nothing whenever the \
                                 @requires hold, so its `{}` is {} whatever its condition says",
                                if all { "forall" } else { "exists" },
                                if all { "true" } else { "false" }
                            )),
                    );
                    break;
                }
            }
        }
    }

    // MC005: outputs no @ensures mentions.
    if !f.ensures.is_empty() {
        let returns = !matches!(f.return_type, TypeExpr::Void);
        // A function whose @ensures describe an `mref` parameter returns
        // a status beside it; only a result that is the function's sole
        // output is reported.
        let about_mref = f.ensures.iter().any(|e| {
            mref_params.iter().any(|p| mentions(e, p))
                || slice_params.iter().any(|p| mentions_elements(e, p))
        });
        if returns && !about_mref && !f.ensures.iter().any(|e| mentions(e, "result")) {
            let mut l = Lint::new("MC005", &name, "syntactic", f.span.clone())
                .says("no @ensures mentions `result`: the return value is unconstrained");
            l.goal = "result".to_string();
            out.push(l);
        } else if returns && let Some(fields) = struct_result_fields(&f.return_type, structs) {
            let mut used = BTreeSet::new();
            let mut whole = false;
            for e in &f.ensures {
                result_fields(e, &mut used, &mut whole);
            }
            if !whole && !used.is_empty() {
                let missing: Vec<&String> = fields.iter().filter(|x| !used.contains(*x)).collect();
                if !missing.is_empty() {
                    let mut l =
                        Lint::new("MC005", &name, "syntactic", f.span.clone()).says(format!(
                            "no @ensures mentions {}: {} unconstrained",
                            missing
                                .iter()
                                .map(|x| format!("`result.{}`", x))
                                .collect::<Vec<_>>()
                                .join(", "),
                            if missing.len() == 1 {
                                "that field is"
                            } else {
                                "those fields are"
                            }
                        ));
                    l.goal = missing
                        .iter()
                        .map(|x| format!("result.{}", x))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push(l);
                }
            }
        }
        for p in &mref_params {
            if writes_through(&f.body, p) && !f.ensures.iter().any(|e| mentions(e, p)) {
                let mut l = Lint::new("MC005", &name, "syntactic", f.span.clone()).says(format!(
                    "the body writes through `mref` parameter `{}`, but no @ensures mentions \
                     it: its new value is unconstrained",
                    p
                ));
                l.goal = p.to_string();
                out.push(l);
            }
        }
        for p in &slice_params {
            if writes_through(&f.body, p) && !f.ensures.iter().any(|e| mentions_elements(e, p)) {
                let mut l = Lint::new("MC005", &name, "syntactic", f.span.clone()).says(format!(
                    "the body writes the elements of slice parameter `{}`, but no @ensures \
                     reads them (`at({}, i)`): their new values are unconstrained",
                    p, p
                ));
                l.goal = format!("at({}, ..)", p);
                out.push(l);
            }
        }
    }
    out
}

/// The fields of a struct return type, if it is one.
fn struct_result_fields<'a>(
    ty: &TypeExpr,
    structs: &'a std::collections::HashMap<String, Vec<String>>,
) -> Option<&'a Vec<String>> {
    match ty {
        TypeExpr::Named(n) => structs.get(n.rsplit("::").next().unwrap_or(n)),
        _ => None,
    }
}

/// Fields of `result` that `e` reads (`result.f`), and whether it uses
/// `result` other than through a field.
fn result_fields(e: &Expr, used: &mut BTreeSet<String>, whole: &mut bool) {
    match e {
        Expr::Field { base, field, .. } => {
            if matches!(strip(base), Expr::Ident { name, .. } if name == "result") {
                used.insert(field.clone());
            } else {
                result_fields(base, used, whole);
            }
        }
        Expr::Ident { name, .. } if name == "result" => *whole = true,
        other => {
            let mut children = Vec::new();
            direct_children(other, &mut children);
            for c in children {
                result_fields(c, used, whole);
            }
        }
    }
}

fn direct_children<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::Binary { lhs, rhs, .. }
        | Expr::At {
            base: lhs,
            index: rhs,
            ..
        }
        | Expr::UnwrapOr {
            value: lhs,
            default: rhs,
            ..
        } => {
            out.push(lhs);
            out.push(rhs);
        }
        Expr::Unary { operand, .. }
        | Expr::Paren { inner: operand, .. }
        | Expr::Addr { operand, .. }
        | Expr::AddrM { operand, .. }
        | Expr::Deref { operand, .. }
        | Expr::Cast { expr: operand, .. }
        | Expr::Is { value: operand, .. }
        | Expr::IsVariant { value: operand, .. }
        | Expr::Some { value: operand, .. }
        | Expr::Ok { value: operand, .. }
        | Expr::Err { value: operand, .. }
        | Expr::Field { base: operand, .. } => out.push(operand),
        Expr::Call { callee, args, .. } => {
            out.push(callee);
            out.extend(args.iter());
        }
        Expr::IntFn { args, .. } => out.extend(args.iter()),
        Expr::StructLit { fields, .. } => out.extend(fields.iter().map(|f| &f.value)),
        _ => {}
    }
}

/// The variable an assignment target writes through: `deref(p).x`,
/// `p.x`, `at(deref(p), i)` all write through `p`.
fn target_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Ident { name, .. } => Some(name),
        Expr::Field { base, .. } => target_root(base),
        Expr::Deref { operand, .. } | Expr::Paren { inner: operand, .. } => target_root(operand),
        Expr::At { base, .. } => target_root(base),
        _ => None,
    }
}

/// Does the body assign through `p` (not to `p` itself)?
fn writes_through(body: &crate::ast::Block, p: &str) -> bool {
    let mut found = false;
    crate::vir::lower::for_each_stmt_in_block(body, &mut |s| {
        if let Stmt::Assign { lhs, .. } = s
            && !matches!(lhs, Expr::Ident { .. })
            && target_root(lhs) == Some(p)
        {
            found = true;
        }
    });
    found
}

/// An unsigned `+` / `-` in a clause: the conditions it is evaluated
/// under, the operation, its operands and type, and whether it wraps
/// (`@overflow(wrap)`, RFC 0033) rather than traps.
type WrapOp = (
    Vec<crate::vir::Expr>,
    ArithOp,
    crate::vir::Expr,
    crate::vir::Expr,
    IntTy,
    bool,
);

/// Every unsigned `+` / `-` in `e`, with the conditions under which it is
/// evaluated (the left of a `&&`, the negated left of a `||`).
fn wrapping_ops(e: &crate::vir::Expr, guards: &mut Vec<crate::vir::Expr>, out: &mut Vec<WrapOp>) {
    use crate::vir::Expr as V;
    match e {
        V::Arith(op, a, b, t) | V::Wrap(op, a, b, t) => {
            wrapping_ops(a, guards, out);
            wrapping_ops(b, guards, out);
            if !t.signed && matches!(op, ArithOp::Add | ArithOp::Sub) {
                let wraps = matches!(e, V::Wrap(..));
                out.push((guards.clone(), *op, (**a).clone(), (**b).clone(), *t, wraps));
            }
        }
        V::And(a, b) => {
            wrapping_ops(a, guards, out);
            guards.push((**a).clone());
            wrapping_ops(b, guards, out);
            guards.pop();
        }
        V::Or(a, b) => {
            wrapping_ops(a, guards, out);
            guards.push(V::Not(a.clone()));
            wrapping_ops(b, guards, out);
            guards.pop();
        }
        // Shifts and bitwise operators (#163) are about bits, not
        // amounts: only their operands are looked at.
        V::Bit(_, a, b, _) => {
            wrapping_ops(a, guards, out);
            wrapping_ops(b, guards, out);
        }
        V::Not(a)
        | V::Neg(a, _)
        | V::Cast(a, _, _)
        | V::BitCast(a, _, _)
        | V::BitNot(a, _)
        | V::FNeg(a, _)
        | V::FCast(a, _, _)
        | V::FTest(_, a, _)
        | V::Bits(a, _)
        | V::FromBits(a, _) => wrapping_ops(a, guards, out),
        V::Cmp(_, a, b) | V::FArith(_, a, b, _) => {
            wrapping_ops(a, guards, out);
            wrapping_ops(b, guards, out);
        }
        // Not inside a quantifier, whose body is about its own variable,
        // nor an element access (RFC 0012).
        // Nor inside an inlined call (RFC 0023), whose parts are the
        // callee's.
        V::Bool(_)
        | V::Int(..)
        | V::Float(..)
        | V::Var(_)
        | V::Select { .. }
        | V::Store { .. }
        | V::Quant { .. }
        | V::Let { .. }
        | V::Ite { .. }
        | V::Guard { .. } => {}
    }
}

/// Unsigned sums and differences that `e` compares with one of their own
/// operands (`a + b >= a`, `a - b <= a`): tests for wrapping.
fn wrap_tests(e: &crate::vir::Expr, out: &mut Vec<crate::vir::Expr>) {
    use crate::vir::Expr as V;
    match e {
        V::Cmp(_, a, b) => {
            for (x, y) in [(a, b), (b, a)] {
                if let V::Arith(ArithOp::Add | ArithOp::Sub, p, q, t)
                | V::Wrap(ArithOp::Add | ArithOp::Sub, p, q, t) = &**x
                    && !t.signed
                    && (**p == **y || **q == **y)
                {
                    out.push((**x).clone());
                }
            }
            wrap_tests(a, out);
            wrap_tests(b, out);
        }
        V::Arith(_, a, b, _)
        | V::Wrap(_, a, b, _)
        | V::Bit(_, a, b, _)
        | V::And(a, b)
        | V::Or(a, b)
        | V::FArith(_, a, b, _) => {
            wrap_tests(a, out);
            wrap_tests(b, out);
        }
        V::Not(a)
        | V::Neg(a, _)
        | V::Cast(a, _, _)
        | V::BitCast(a, _, _)
        | V::BitNot(a, _)
        | V::FNeg(a, _)
        | V::FCast(a, _, _)
        | V::FTest(_, a, _)
        | V::Bits(a, _)
        | V::FromBits(a, _) => wrap_tests(a, out),
        V::Bool(_)
        | V::Float(..)
        | V::Int(..)
        | V::Var(_)
        | V::Select { .. }
        | V::Store { .. }
        | V::Quant { .. }
        | V::Let { .. }
        | V::Ite { .. }
        | V::Guard { .. } => {}
    }
}

/// The quantifiers of `e` whose range reads no other quantifier's
/// variable: `(forall?, lo, hi)`.
fn empty_range_candidates(e: &crate::vir::Expr) -> Vec<(bool, crate::vir::Expr, crate::vir::Expr)> {
    let mut out = Vec::new();
    crate::vir::walk(e, &mut |x| {
        if let crate::vir::Expr::Quant { all, lo, hi, .. } = x {
            let mut bound = false;
            for b in [lo, hi] {
                crate::vir::walk(b, &mut |y| {
                    bound |= matches!(y, crate::vir::Expr::Var(v) if v.name.starts_with("q."));
                });
            }
            if !bound {
                out.push((*all, (**lo).clone(), (**hi).clone()));
            }
        }
    });
    out
}

/// MC007 for one refined type.
fn refinement(
    def: &crate::refine::RefineDef,
    types: Option<&crate::typecheck::TypeTable>,
    ctx: &crate::vir::Ctx<'_>,
    s: &Solver<'_>,
) -> Option<Lint> {
    let ty = Ty::of(&def.base)?;
    let (_, own) = def.preds.last()?;
    // The alias's own predicate, assuming the aliases it refines.
    let pred = crate::vir::lower::refinement_pred(def, types, ctx).ok()?;
    let inner = if def.preds.len() > 1 {
        let mut d = def.clone();
        d.preds.pop();
        Some(crate::vir::lower::refinement_pred(&d, types, ctx).ok()?)
    } else {
        None
    };
    let this = Var {
        name: crate::vir::SELF_SYMBOL.to_string(),
        ty,
    };
    let decls = [Decl {
        symbol: this.name.clone(),
        source: Some("self".to_string()),
        ty,
    }];
    let hyps: Vec<crate::vir::Expr> = inner.into_iter().collect();
    if let Some(None) = s.implies(&decls, &hyps, &pred) {
        let mut l = Lint::new("MC007", &def.display, "smt", def.span.clone()).says(format!(
            "every value of the base type {} already satisfies `{}`: the refinement adds nothing",
            crate::fmt::type_to_source(&def.base),
            crate::fmt::expr_to_source(own)
        ));
        l.clause = Some("type");
        l.goal = crate::fmt::expr_to_source(own);
        return Some(l);
    }
    None
}
