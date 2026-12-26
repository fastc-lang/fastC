//! Spec-weakening detection for `fastc diff` (#25).
//!
//! A new version of a function may change its contract in two directions
//! that break the promise callers relied on:
//!
//! - **`ensures-weakened`**: the new `@ensures` no longer imply an old
//!   `@ensures` clause, so a caller may get a result the old contract ruled
//!   out. Checked per old clause: `old requires ∧ new requires ∧ new
//!   ensures ⇒ old clause`. Assuming both preconditions limits the check
//!   to inputs where both versions apply; a stricter precondition is
//!   reported on its own.
//! - **`requires-strengthened`**: the old `@requires` don't imply a new
//!   `@requires` clause, so a call that used to be valid can now trap.
//!   Checked per new clause: `old requires ⇒ new clause`.
//! - **`refinement-weakened`** (#22): a refined type alias admits a value
//!   it used to rule out, so a function returning it, a struct field of it,
//!   or a callee taking it may now see a value its old predicate excluded.
//!   Checked per alias present in both versions: `new predicate ⇒ old
//!   predicate` over `self` (with chains of aliases conjoined). Dropping
//!   the `where` clause, or changing the base type, is a weakening too.
//!
//! With Z3 on `PATH` the checks use the bit-precise encoder over VIR
//! (`discharge::check_implication`), with the same trap and
//! undefined-behaviour rules as discharge, and a failed check carries a
//! counterexample. That needs the typechecker's types for both versions.
//! Without Z3, without types (a version doesn't typecheck), or for a
//! clause outside the encodable subset, a syntactic rule decides instead and the finding is marked
//! `syntactic`: an old ensures clause with no identical new clause, or a
//! new requires clause with no identical old clause, is flagged, and the
//! common case of a comparison loosened (`<` to `<=`, `==` to `<=`) or
//! tightened is named as such. The syntactic rule is conservative: an
//! equivalent rewrite is flagged too.

use std::collections::BTreeMap;

use crate::ast::{BinOp, Expr, File, FnDecl, Item};
use crate::discharge::{Implication, check_implication};
use crate::typecheck::TypeTable;

/// Per-check Z3 budget.
const BUDGET_MS: u64 = 2000;

/// Which direction a contract moved in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeakeningKind {
    /// The new `@ensures` don't imply an old one.
    EnsuresWeakened,
    /// The old `@requires` don't imply a new one.
    RequiresStrengthened,
    /// A refined type alias's new predicate doesn't imply its old one.
    RefinementWeakened,
    /// An `@example` was removed or changed (#180): the contract no
    /// longer has to pin that input down.
    ExampleRemoved,
    /// `@panics(never)` was removed (#179): the function may now trap.
    PanicsRemoved,
}

impl WeakeningKind {
    /// `ensures-weakened` / `requires-strengthened` / `refinement-weakened`
    /// / `example-removed` / `panics-removed`.
    pub fn as_str(self) -> &'static str {
        match self {
            WeakeningKind::EnsuresWeakened => "ensures-weakened",
            WeakeningKind::RequiresStrengthened => "requires-strengthened",
            WeakeningKind::RefinementWeakened => "refinement-weakened",
            WeakeningKind::ExampleRemoved => "example-removed",
            WeakeningKind::PanicsRemoved => "panics-removed",
        }
    }
}

/// How a finding was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Z3 found a counterexample to the implication.
    Smt,
    /// Clause text comparison (no Z3, or a clause Z3 can't encode).
    Syntactic,
}

impl Method {
    /// `smt` / `syntactic`.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Smt => "smt",
            Method::Syntactic => "syntactic",
        }
    }
}

/// One weakened contract clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecFinding {
    /// Function name, `mod::fn` inside modules.
    pub function: String,
    pub kind: WeakeningKind,
    pub method: Method,
    /// The clause that is no longer guaranteed: an old `@ensures` clause,
    /// or a new `@requires` clause.
    pub clause: String,
    /// The old clauses of the affected kind.
    pub old: Vec<String>,
    /// The new clauses of the affected kind.
    pub new: Vec<String>,
    /// For `smt` findings: values (JSON literals) of the parameters, and of
    /// `result` for ensures, that the new contract allows and the old one
    /// did not.
    pub counterexample: Option<BTreeMap<String, String>>,
    /// One-line explanation.
    pub detail: String,
}

impl SpecFinding {
    /// JSON object for `fastc diff --format json` and MCP.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "name": self.function,
            "kind": self.kind.as_str(),
            "method": self.method.as_str(),
            "clause": self.clause,
            "old": self.old,
            "new": self.new,
            "detail": self.detail,
        });
        if let Some(model) = &self.counterexample {
            let cx: serde_json::Map<String, serde_json::Value> = model
                .iter()
                .map(|(k, raw)| {
                    let val = serde_json::from_str(raw)
                        .unwrap_or_else(|_| serde_json::Value::String(raw.clone()));
                    (k.clone(), val)
                })
                .collect();
            v["counterexample"] = serde_json::Value::Object(cx);
        }
        v
    }

    /// One markdown list item.
    pub fn to_markdown(&self) -> String {
        let attr = match self.kind {
            WeakeningKind::EnsuresWeakened => "ensures",
            WeakeningKind::RequiresStrengthened => "requires",
            WeakeningKind::RefinementWeakened => "where",
            WeakeningKind::ExampleRemoved => "example",
            WeakeningKind::PanicsRemoved => "panics",
        };
        let mut s = format!(
            "- **{}**: `{}` ({}) `@{}({})`: {}",
            self.function,
            self.kind.as_str(),
            self.method.as_str(),
            attr,
            self.clause,
            self.detail
        );
        if let Some(model) = &self.counterexample {
            let cx: Vec<String> = model
                .iter()
                .map(|(k, v)| format!("{} = {}", k, v))
                .collect();
            s.push_str(&format!("\n  - counterexample: `{}`", cx.join(", ")));
        }
        s
    }
}

/// One version of a source file: its AST and, when it typechecks, the
/// typechecker's types (which the Z3 check needs).
#[derive(Clone, Copy)]
pub struct Version<'a> {
    pub file: &'a File,
    pub types: Option<&'a TypeTable>,
}

impl Version<'_> {
    /// `f` (named `m::f` inside modules) in VIR.
    fn vir(&self, name: &str, f: &FnDecl) -> crate::vir::Function {
        let mangled = name.replace("::", "__");
        let types = self.types.and_then(|t| t.function(&mangled));
        crate::vir::lower::lower_function(f, &mangled, types)
    }
}

/// Compare the contracts of every function present in both versions.
/// `smt` allows Z3 (when it is on `PATH`); `false` forces the syntactic
/// rules.
pub fn spec_weakenings(old: Version<'_>, new: Version<'_>, smt: bool) -> Vec<SpecFinding> {
    let old_fns: BTreeMap<String, &FnDecl> = functions(old.file).into_iter().collect();
    let mut out = Vec::new();
    for (name, f_new) in functions(new.file) {
        if let Some(f_old) = old_fns.get(&name) {
            let vir = (smt && same_signature(f_old, f_new))
                .then(|| (old.vir(&name, f_old), new.vir(&name, f_new)));
            compare(&name, f_old, f_new, smt, vir.as_ref(), &mut out);
        }
    }
    compare_refinements(old, new, smt, &mut out);
    out
}

/// A type alias as written: its module path, aliased type and predicate.
struct AliasInfo<'a> {
    path: Vec<String>,
    ty: &'a crate::ast::TypeExpr,
    pred: Option<&'a Expr>,
}

fn aliases(file: &File) -> BTreeMap<String, AliasInfo<'_>> {
    fn walk<'a>(
        items: &'a [Item],
        path: &mut Vec<String>,
        out: &mut BTreeMap<String, AliasInfo<'a>>,
    ) {
        for item in items {
            match item {
                Item::TypeAlias(a) => {
                    out.insert(
                        a.name.clone(),
                        AliasInfo {
                            path: path.clone(),
                            ty: &a.ty,
                            pred: a.refinement.as_ref(),
                        },
                    );
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        walk(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// An alias's base type and the chain of `(owner, predicate)` that
/// applies, following aliases by name (aliases are program-wide).
fn resolve_alias<'a>(
    all: &'a BTreeMap<String, AliasInfo<'a>>,
    name: &str,
) -> Option<(crate::ast::TypeExpr, Vec<(String, &'a Expr)>)> {
    let mut chain = Vec::new();
    let mut cur = name.to_string();
    for _ in 0..64 {
        let a = all.get(&cur)?;
        let owner = if a.path.is_empty() {
            cur.clone()
        } else {
            format!("{}__{}", a.path.join("__"), cur)
        };
        if let Some(p) = a.pred {
            chain.insert(0, (owner, p));
        }
        match a.ty {
            crate::ast::TypeExpr::Named(n)
                if all.contains_key(n.rsplit("::").next().unwrap_or(n)) =>
            {
                cur = n.rsplit("::").next().unwrap_or(n).to_string();
            }
            other => return Some((other.clone(), chain)),
        }
    }
    None
}

/// `refinement-weakened` findings: every refined alias of the old version
/// that still exists must not admit more values.
fn compare_refinements(old: Version<'_>, new: Version<'_>, smt: bool, out: &mut Vec<SpecFinding>) {
    let old_aliases = aliases(old.file);
    let new_aliases = aliases(new.file);
    for name in old_aliases.keys() {
        if !new_aliases.contains_key(name) {
            continue;
        }
        let Some((old_base, old_chain)) = resolve_alias(&old_aliases, name) else {
            continue;
        };
        if old_chain.is_empty() {
            continue;
        }
        let texts = |c: &[(String, &Expr)]| c.iter().map(|(_, p)| src(p)).collect::<Vec<_>>();
        let (new_base, new_chain) = match resolve_alias(&new_aliases, name) {
            Some(r) => r,
            None => continue,
        };
        let mut push = |method: Method, detail: String, cx: Option<BTreeMap<String, String>>| {
            out.push(SpecFinding {
                function: name.clone(),
                kind: WeakeningKind::RefinementWeakened,
                method,
                clause: texts(&old_chain).join(" && "),
                old: texts(&old_chain),
                new: texts(&new_chain),
                counterexample: cx,
                detail,
            })
        };
        if old_base != new_base {
            push(
                Method::Syntactic,
                format!(
                    "the base type changed from `{}` to `{}`",
                    crate::fmt::type_to_source(&old_base),
                    crate::fmt::type_to_source(&new_base)
                ),
                None,
            );
            continue;
        }
        if new_chain.is_empty() {
            push(
                Method::Syntactic,
                "the refinement was removed".to_string(),
                None,
            );
            continue;
        }
        let verdict = if smt {
            refinement_implication(&old_base, (old.types, &old_chain), (new.types, &new_chain))
        } else {
            Err("z3 not used".to_string())
        };
        let why = match verdict {
            Ok(Implication::Holds) => continue,
            Ok(Implication::Fails { model }) => {
                push(
                    Method::Smt,
                    "the new predicate admits a value the old one ruled out".to_string(),
                    Some(model),
                );
                continue;
            }
            Ok(Implication::Unknown(why)) | Err(why) => why,
        };
        // Syntactic fallback: every old conjunct must still be there.
        let have = texts(&new_chain);
        if texts(&old_chain).iter().all(|t| have.contains(t)) {
            continue;
        }
        push(
            Method::Syntactic,
            format!(
                "predicate changed (syntactic check, {}; equivalent rewrites are flagged too)",
                why
            ),
            None,
        );
    }
}

/// `new ⇒ old` over `self`, each chain lowered with its version's types.
fn refinement_implication(
    base: &crate::ast::TypeExpr,
    old: (Option<&TypeTable>, &[(String, &Expr)]),
    new: (Option<&TypeTable>, &[(String, &Expr)]),
) -> Result<Implication, String> {
    let ty = crate::vir::Ty::of(base).ok_or("the base type is not modelled")?;
    let lower = |(types, chain): (Option<&TypeTable>, &[(String, &Expr)])| {
        let def = crate::refine::RefineDef {
            name: String::new(),
            display: String::new(),
            base: base.clone(),
            chain: chain.iter().map(|(o, _)| o.clone()).collect(),
            preds: chain
                .iter()
                .map(|(o, p)| (o.clone(), (*p).clone()))
                .collect(),
            nonzero: false,
            span: 0..0,
        };
        let ctx = crate::vir::Ctx::default();
        crate::vir::lower::refinement_pred(&def, types, &ctx)
    };
    let old = lower(old)?;
    let new = lower(new)?;
    let this = crate::vir::Var {
        name: crate::vir::SELF_SYMBOL.to_string(),
        ty,
    };
    Ok(check_implication(
        &[("self".to_string(), this)],
        &[new],
        &old,
        BUDGET_MS,
    ))
}

fn functions(file: &File) -> Vec<(String, &FnDecl)> {
    fn walk<'a>(items: &'a [Item], path: &str, out: &mut Vec<(String, &'a FnDecl)>) {
        for item in items {
            match item {
                Item::Fn(f) if path.is_empty() => out.push((f.name.clone(), f)),
                Item::Fn(f) => out.push((format!("{}::{}", path, f.name), f)),
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        let nested = if path.is_empty() {
                            m.name.clone()
                        } else {
                            format!("{}::{}", path, m.name)
                        };
                        walk(body, &nested, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&file.items, "", &mut out);
    out
}

/// Do both versions take the same parameters and return the same type?
/// If not, clause meanings can't be compared by Z3.
fn same_signature(old: &FnDecl, new: &FnDecl) -> bool {
    let label = crate::discharge::type_label_from;
    let sig = |f: &FnDecl| -> Vec<(String, String)> {
        f.params
            .iter()
            .map(|p| (p.name.clone(), label(&p.ty)))
            .collect()
    };
    sig(old) == sig(new) && label(&old.return_type) == label(&new.return_type)
}

/// The variables a clause of `f` may mention: its modelled parameters,
/// plus `result` when `with_result`.
fn vars(f: &crate::vir::Function, with_result: bool) -> Vec<(String, crate::vir::Var)> {
    let mut out: Vec<_> = f
        .params
        .iter()
        .map(|p| {
            (
                crate::vir::source_label(&p.var.name, &p.source),
                p.var.clone(),
            )
        })
        .collect();
    if with_result {
        for r in f
            .result
            .iter()
            .chain(&f.result_elems)
            .chain(&f.result_payload)
        {
            out.push((crate::vir::source_label(&r.name, "result"), r.clone()));
        }
        // The slices' elements at the `return` (RFC 0012).
        for (_, at_ret) in crate::vir::elems_at_return(f) {
            out.push((at_ret.name.clone(), at_ret));
        }
    }
    out
}

/// `assumptions ⇒ goal` over VIR. Each clause is paired with its source
/// so a clause VIR couldn't lower is named in the reason.
fn implication(
    vars: &[(String, crate::vir::Var)],
    assumptions: &[(&Expr, &Result<crate::vir::Expr, String>)],
    goal: (&Expr, &Result<crate::vir::Expr, String>),
) -> Implication {
    let lowered = |(e, v): (&Expr, &Result<crate::vir::Expr, String>)| {
        v.clone()
            .map_err(|why| format!("`{}` is outside the SMT subset: {}", src(e), why))
    };
    let mut hyps = Vec::with_capacity(assumptions.len());
    for a in assumptions {
        match lowered(*a) {
            Ok(h) => hyps.push(h),
            Err(why) => return Implication::Unknown(why),
        }
    }
    match lowered(goal) {
        Ok(g) => check_implication(vars, &hyps, &g, BUDGET_MS),
        Err(why) => Implication::Unknown(why),
    }
}

fn src(e: &Expr) -> String {
    crate::fmt::expr_to_source(strip_parens(e))
}

fn strip_parens(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip_parens(inner),
        other => other,
    }
}

fn op_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        _ => "?",
    }
}

fn flip(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Gt => BinOp::Lt,
        BinOp::Le => BinOp::Ge,
        BinOp::Ge => BinOp::Le,
        other => other,
    }
}

/// If `loose` is `strict` with its comparison relaxed (`<` to `<=`,
/// `>` to `>=`, `==` to `<=` / `>=`, either operand order), the two
/// operators as written.
fn loosened(strict: &Expr, loose: &Expr) -> Option<(BinOp, BinOp)> {
    let (
        Expr::Binary {
            op: s_op,
            lhs: s_l,
            rhs: s_r,
            ..
        },
        Expr::Binary {
            op: l_op,
            lhs: l_l,
            rhs: l_r,
            ..
        },
    ) = (strip_parens(strict), strip_parens(loose))
    else {
        return None;
    };
    let relaxes = |s: BinOp, l: BinOp| {
        matches!(
            (s, l),
            (BinOp::Lt, BinOp::Le)
                | (BinOp::Gt, BinOp::Ge)
                | (BinOp::Eq, BinOp::Le)
                | (BinOp::Eq, BinOp::Ge)
        )
    };
    let (sl, sr, ll, lr) = (src(s_l), src(s_r), src(l_l), src(l_r));
    if sl == ll && sr == lr && relaxes(*s_op, *l_op) {
        return Some((*s_op, *l_op));
    }
    if sl == lr && sr == ll && relaxes(*s_op, flip(*l_op)) {
        return Some((*s_op, *l_op));
    }
    None
}

/// Why a clause is no longer guaranteed: method, detail, counterexample.
type Broken = (Method, String, Option<BTreeMap<String, String>>);

/// Is `clause` still guaranteed? `smt` is the Z3 verdict on whether the
/// assumptions imply it, or why Z3 wasn't asked. Without a verdict,
/// syntactically: is it one of `have`. `None` when it is guaranteed.
fn check(
    clause: &Expr,
    have: &[Expr],
    smt: Result<Implication, String>,
    kind: WeakeningKind,
) -> Option<Broken> {
    let why_syntactic = match smt {
        Ok(Implication::Holds) => return None,
        Ok(Implication::Fails { model }) => {
            let detail = match kind {
                WeakeningKind::EnsuresWeakened => {
                    "the new contract allows a result this clause ruled out"
                }
                WeakeningKind::RequiresStrengthened => {
                    "the old @requires allow inputs this clause rejects"
                }
                WeakeningKind::RefinementWeakened => {
                    "the new predicate admits a value the old one ruled out"
                }
                WeakeningKind::ExampleRemoved | WeakeningKind::PanicsRemoved => "removed",
            };
            return Some((Method::Smt, detail.to_string(), Some(model)));
        }
        Ok(Implication::Unknown(reason)) => reason,
        Err(why) => why,
    };

    // Syntactic fallback.
    let text = src(clause);
    if have.iter().any(|h| src(h) == text) {
        return None;
    }
    let detail = match kind {
        WeakeningKind::EnsuresWeakened => match have.iter().find_map(|h| loosened(clause, h)) {
            Some((from, to)) => format!("`{}` loosened to `{}`", op_str(from), op_str(to)),
            None => "clause removed or changed".to_string(),
        },
        WeakeningKind::RequiresStrengthened => {
            match have.iter().find_map(|h| loosened(clause, h)) {
                Some((to, from)) => format!("`{}` tightened to `{}`", op_str(from), op_str(to)),
                None => "clause added or changed".to_string(),
            }
        }
        WeakeningKind::RefinementWeakened => "predicate changed".to_string(),
        WeakeningKind::ExampleRemoved | WeakeningKind::PanicsRemoved => "removed".to_string(),
    };
    Some((
        Method::Syntactic,
        format!(
            "{} (syntactic check, {}; equivalent rewrites are flagged too)",
            detail, why_syntactic
        ),
        None,
    ))
}

/// Each clause next to its VIR lowering.
fn pairs<'a>(
    ast: &'a [Expr],
    vir: &'a [Result<crate::vir::Expr, String>],
) -> Vec<(&'a Expr, &'a Result<crate::vir::Expr, String>)> {
    ast.iter().zip(vir.iter()).collect()
}

/// Compare one function's contracts. `vir` holds both versions in VIR
/// when Z3 may be used and the signatures agree.
fn compare(
    name: &str,
    old: &FnDecl,
    new: &FnDecl,
    smt: bool,
    vir: Option<&(crate::vir::Function, crate::vir::Function)>,
    out: &mut Vec<SpecFinding>,
) {
    let texts = |v: &[Expr]| v.iter().map(src).collect::<Vec<_>>();
    let no_smt = if smt {
        "the signature changed"
    } else {
        "z3 not used"
    };

    // Ensures: within inputs both versions accept, the new postcondition
    // must still give every old guarantee.
    for (i, clause) in old.ensures.iter().enumerate() {
        let verdict = match vir {
            Some((o, n)) => {
                // The @ensures read the slices' elements at the `return`,
                // the @requires on entry (RFC 0012).
                let n_ens: Vec<_> = n
                    .ensures
                    .iter()
                    .map(|v| v.clone().map(|e| crate::vir::at_return(n, &e)))
                    .collect();
                let goal = o.ensures[i].clone().map(|e| crate::vir::at_return(o, &e));
                let mut assumptions = pairs(&old.requires, &o.requires);
                assumptions.extend(pairs(&new.requires, &n.requires));
                assumptions.extend(pairs(&new.ensures, &n_ens));
                Ok(implication(&vars(n, true), &assumptions, (clause, &goal)))
            }
            None => Err(no_smt.to_string()),
        };
        if let Some((method, detail, counterexample)) = check(
            clause,
            &new.ensures,
            verdict,
            WeakeningKind::EnsuresWeakened,
        ) {
            out.push(SpecFinding {
                function: name.to_string(),
                kind: WeakeningKind::EnsuresWeakened,
                method,
                clause: src(clause),
                old: texts(&old.ensures),
                new: texts(&new.ensures),
                counterexample,
                detail,
            });
        }
    }

    // Examples (#180): each old one must still be there. Removing one
    // drops a claim the contract had to pin down; an edited one counts as
    // removed (and the new one is checked against the contract anyway).
    let new_examples = texts(&new.examples);
    for ex in &old.examples {
        if !new_examples.contains(&src(ex)) {
            out.push(SpecFinding {
                function: name.to_string(),
                kind: WeakeningKind::ExampleRemoved,
                method: Method::Syntactic,
                clause: src(ex),
                old: texts(&old.examples),
                new: new_examples.clone(),
                counterexample: None,
                detail: "example removed or changed: the contract no longer has to pin this \
                         input down"
                    .to_string(),
            });
        }
    }
    // `@panics(never)` (#179): dropping it lets the function trap.
    let never = |f: &FnDecl| matches!(f.panics, Some(crate::ast::PanicsAnnot::Never));
    if never(old) && !never(new) {
        out.push(SpecFinding {
            function: name.to_string(),
            kind: WeakeningKind::PanicsRemoved,
            method: Method::Syntactic,
            clause: "never".to_string(),
            old: vec!["never".to_string()],
            new: Vec::new(),
            counterexample: None,
            detail: "@panics(never) removed: the function may now trap".to_string(),
        });
    }

    // Requires: every input the old precondition accepted must still be
    // accepted. `result` is not in scope here.
    for (i, clause) in new.requires.iter().enumerate() {
        let verdict = match vir {
            Some((o, n)) => Ok(implication(
                &vars(n, false),
                &pairs(&old.requires, &o.requires),
                (clause, &n.requires[i]),
            )),
            None => Err(no_smt.to_string()),
        };
        if let Some((method, detail, counterexample)) = check(
            clause,
            &old.requires,
            verdict,
            WeakeningKind::RequiresStrengthened,
        ) {
            out.push(SpecFinding {
                function: name.to_string(),
                kind: WeakeningKind::RequiresStrengthened,
                method,
                clause: src(clause),
                old: texts(&old.requires),
                new: texts(&new.requires),
                counterexample,
                detail,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z3_available() -> bool {
        crate::discharge::SmtBackend::detect().is_available()
    }

    fn diff(old: &str, new: &str, smt: bool) -> Vec<SpecFinding> {
        let old_types = crate::type_table(old, "old.fc").ok();
        let new_types = crate::type_table(new, "new.fc").ok();
        let old = crate::parse(old, "old.fc").expect("parse old");
        let new = crate::parse(new, "new.fc").expect("parse new");
        spec_weakenings(
            Version {
                file: &old,
                types: old_types.as_ref(),
            },
            Version {
                file: &new,
                types: new_types.as_ref(),
            },
            smt,
        )
    }

    const OLD: &str = r#"
        @requires(x >= 0)
        @requires(x < 100)
        @ensures(result > x)
        @ensures(result < 200)
        fn inc(x: i32) -> i32 {
            return x + 1;
        }
    "#;

    #[test]
    fn unchanged_contract_has_no_findings() {
        assert!(diff(OLD, OLD, false).is_empty());
        if z3_available() {
            assert!(diff(OLD, OLD, true).is_empty());
        }
    }

    #[test]
    fn dropped_ensures_is_flagged() {
        let new = OLD.replace("@ensures(result < 200)\n", "");
        for smt in [false, true] {
            if smt && !z3_available() {
                continue;
            }
            let f = diff(OLD, &new, smt);
            assert_eq!(f.len(), 1, "smt={}: {:?}", smt, f);
            assert_eq!(f[0].kind, WeakeningKind::EnsuresWeakened);
            assert_eq!(f[0].clause, "result < 200");
            if smt {
                assert_eq!(f[0].method, Method::Smt);
                let cx = f[0].counterexample.as_ref().expect("counterexample");
                let r: i64 = cx["result"].parse().unwrap();
                assert!(r >= 200, "{:?}", cx);
            } else {
                assert_eq!(f[0].method, Method::Syntactic);
                assert!(f[0].detail.contains("removed"), "{}", f[0].detail);
            }
        }
    }

    #[test]
    fn lt_loosened_to_le_is_flagged() {
        let new = OLD.replace("@ensures(result > x)", "@ensures(result >= x)");
        let f = diff(OLD, &new, false);
        assert_eq!(f.len(), 1, "{:?}", f);
        assert_eq!(f[0].kind, WeakeningKind::EnsuresWeakened);
        assert!(
            f[0].detail.contains("`>` loosened to `>=`"),
            "{}",
            f[0].detail
        );

        let lt = OLD.replace("@ensures(result < 200)", "@ensures(result <= 200)");
        let f = diff(OLD, &lt, false);
        assert!(
            f[0].detail.contains("`<` loosened to `<=`"),
            "{}",
            f[0].detail
        );

        if z3_available() {
            let f = diff(OLD, &lt, true);
            assert_eq!(f.len(), 1, "{:?}", f);
            assert_eq!(f[0].method, Method::Smt);
            assert_eq!(f[0].counterexample.as_ref().unwrap()["result"], "200");
        }
    }

    #[test]
    fn equivalent_rewrite_is_not_flagged_with_z3() {
        if !z3_available() {
            eprintln!("skipping: z3 not on PATH");
            return;
        }
        let new = OLD
            .replace("@ensures(result > x)", "@ensures(x < result)")
            .replace("@ensures(result < 200)", "@ensures(result <= 199)")
            .replace("@requires(x < 100)", "@requires(!(x >= 100))");
        assert!(diff(OLD, &new, true).is_empty());
        // Without Z3 the rewrite can't be told apart from a change.
        assert!(!diff(OLD, &new, false).is_empty());
    }

    #[test]
    fn strengthened_requires_is_flagged() {
        let new = OLD.replace("@requires(x < 100)", "@requires(x < 50)");
        let f = diff(OLD, &new, false);
        assert_eq!(f.len(), 1, "{:?}", f);
        assert_eq!(f[0].kind, WeakeningKind::RequiresStrengthened);
        assert_eq!(f[0].method, Method::Syntactic);

        let tight = OLD.replace("@requires(x >= 0)", "@requires(x > 0)");
        let f = diff(OLD, &tight, false);
        assert!(
            f[0].detail.contains("`>=` tightened to `>`"),
            "{}",
            f[0].detail
        );

        if z3_available() {
            let f = diff(OLD, &new, true);
            assert_eq!(f.len(), 1, "{:?}", f);
            assert_eq!(f[0].method, Method::Smt);
            let x: i64 = f[0].counterexample.as_ref().unwrap()["x"].parse().unwrap();
            assert!((50..100).contains(&x), "x = {}", x);
        }
    }

    #[test]
    fn weakened_requires_and_strengthened_ensures_are_fine() {
        let new = OLD
            .replace("@requires(x < 100)", "@requires(x < 150)")
            .replace("@ensures(result < 200)", "@ensures(result < 101)");
        if z3_available() {
            assert!(diff(OLD, &new, true).is_empty());
        }
    }

    #[test]
    fn changed_signature_falls_back_to_syntactic() {
        let new = OLD
            .replace("fn inc(x: i32)", "fn inc(x: i64)")
            .replace("-> i32", "-> i64")
            .replace("@ensures(result < 200)\n", "");
        let f = diff(OLD, &new, z3_available());
        assert_eq!(f.len(), 1, "{:?}", f);
        assert_eq!(f[0].method, Method::Syntactic);
    }

    const PORT: &str = "type Port = u16 where self > 0;\n\
                        type Small = Port where self < 100;\n\
                        fn get() -> Small { return cast(u16, 5); }\n";

    #[test]
    fn a_weakened_refinement_is_flagged() {
        let new = PORT.replace("self < 100", "self < 200");
        let f = diff(PORT, &new, false);
        assert_eq!(f.len(), 1, "{:?}", f);
        assert_eq!(f[0].kind, WeakeningKind::RefinementWeakened);
        assert_eq!(f[0].function, "Small");
        assert_eq!(f[0].method, Method::Syntactic);
        if z3_available() {
            let f = diff(PORT, &new, true);
            assert_eq!(f.len(), 1, "{:?}", f);
            assert_eq!(f[0].method, Method::Smt);
            let v: i64 = f[0].counterexample.as_ref().unwrap()["self"]
                .parse()
                .unwrap();
            assert!((100..200).contains(&v), "self = {}", v);
        }
        // Weakening the inner alias weakens the outer one too.
        let inner = PORT.replace("self > 0", "self >= 0");
        let kinds: Vec<String> = diff(PORT, &inner, false)
            .into_iter()
            .map(|f| f.function)
            .collect();
        assert_eq!(kinds, vec!["Port".to_string(), "Small".to_string()]);
    }

    #[test]
    fn a_strengthened_or_unchanged_refinement_is_fine() {
        assert!(diff(PORT, PORT, false).is_empty());
        if z3_available() {
            let new = PORT.replace("self < 100", "(self < 50) && (self != 7)");
            assert!(diff(PORT, &new, true).is_empty());
        }
    }

    #[test]
    fn dropping_a_refinement_or_changing_its_base_is_flagged() {
        let plain = PORT.replace("type Port = u16 where self > 0;", "type Port = u16;");
        let f = diff(PORT, &plain, false);
        assert!(
            f.iter()
                .any(|f| f.function == "Port" && f.detail.contains("removed")),
            "{:?}",
            f
        );
        let wider = PORT.replace("type Port = u16", "type Port = u32");
        let f = diff(PORT, &wider, false);
        assert!(f.iter().any(|f| f.detail.contains("base type")), "{:?}", f);
    }
}
