//! Spec examples: `@example(f(args) == value)` (#180, since 1.5).
//!
//! An example is a concrete input/output pair written next to a contract:
//!
//! ```text
//! @requires(lo <= hi)
//! @ensures((result >= lo) && (result <= hi))
//! @example(clamp(5, 0, 3) == 3)
//! spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
//! ```
//!
//! fastC checks that the contract *entails* the example: every
//! implementation that meets the contract must return `value` for `args`.
//! It does not run anything. Three questions go to Z3, over the contract
//! only (never the body), with the parameters fixed to the arguments:
//!
//! 1. Do the arguments satisfy `@requires` (and the parameters'
//!    refinements)? If not, the example is `violates_requires`: it shows
//!    a call the contract does not cover.
//! 2. Does `@ensures` allow `value` at all? If not, it is `contradicted`:
//!    every implementation that meets the contract fails the example.
//! 3. Does `@ensures` allow any other result? If so, it is
//!    `underdetermined`, and the report shows one such `alternative`: an
//!    implementation could return it and still verify, so the contract is
//!    weaker than the example says. Otherwise it is `entailed`.
//!
//! The arguments and the expected value are literals or expressions over
//! literals, evaluated by `crate::consteval` at the parameter's (or the
//! return) type with the body's rules; only integer and `bool`
//! parameters and results can appear in an example.
//!
//! `unknown` means Z3 could not decide (it is missing, a clause is
//! outside what VIR models, or the resource limit ran out); `malformed`
//! means the clause is not an example fastC can check. Both are
//! reported; `malformed`, `violates_requires`, `contradicted` and
//! `underdetermined` fail the build, and `unknown` fails it at V3 unless
//! `allow_unknown` is set.

use std::path::Path;

use crate::ast::{BinOp, ConstExpr, Expr, FnDecl, PrimitiveType, Span, TypeExpr};
use crate::discharge::{Implication, SmtBackend, run_implication};
use crate::vir::vc::{Decl, implication_query};
use crate::vir::{CmpOp, Expr as VExpr, Function, Ty, Var};

/// The verdict on one example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExampleStatus {
    /// The contract pins the result down to the expected value.
    Entailed,
    /// The contract also allows `alternative`.
    Underdetermined { alternative: String },
    /// The contract rules the expected value out.
    Contradicted,
    /// The arguments do not satisfy the contract's `@requires`.
    ViolatesRequires,
    /// The clause is not a checkable example; why.
    Malformed(String),
    /// Not decided; why.
    Unknown(String),
}

impl ExampleStatus {
    /// `entailed`, `underdetermined`, `contradicted`, `violates_requires`,
    /// `malformed` or `unknown`.
    pub fn as_str(&self) -> &'static str {
        match self {
            ExampleStatus::Entailed => "entailed",
            ExampleStatus::Underdetermined { .. } => "underdetermined",
            ExampleStatus::Contradicted => "contradicted",
            ExampleStatus::ViolatesRequires => "violates_requires",
            ExampleStatus::Malformed(_) => "malformed",
            ExampleStatus::Unknown(_) => "unknown",
        }
    }

    /// Is this a finding about the contract or the example (everything
    /// but `entailed` and `unknown`)? These fail a build at any level.
    pub fn is_error(&self) -> bool {
        !matches!(self, ExampleStatus::Entailed | ExampleStatus::Unknown(_))
    }
}

/// One checked example.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExampleResult {
    /// The function it belongs to (mangled, `mod__fn`), or the spec
    /// (`module::name`) when checked in a spec file.
    pub function: String,
    /// The example as canonical source: `clamp(5, 0, 3) == 3`.
    pub text: String,
    pub span: Span,
    pub status: ExampleStatus,
    /// The arguments and expected value, evaluated: what a runtime test
    /// calls the function with and compares against. Empty when the
    /// example is malformed.
    pub args: Vec<Value>,
    pub expected: Option<Value>,
    /// The spec the example came from, when an implementation inherited
    /// it through `@implements`.
    pub spec: Option<String>,
    /// The owning function's verification level: an undecided example
    /// blocks a build at V3.
    pub level: crate::verify::VerifyLevel,
    /// The function's return type, as source (`i32`), for the runtime
    /// driver.
    pub ret: String,
}

/// A constant: an integer of a fixed type, or a `bool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    Int(i128),
    Bool(bool),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Int(v) => write!(f, "{}", v),
            Value::Bool(b) => write!(f, "{}", b),
        }
    }
}

impl ExampleResult {
    /// `{"function", "example", "status", "alternative"?, "reason"?,
    /// "spec"?}`.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "function": self.function,
            "example": self.text,
            "status": self.status.as_str(),
        });
        match &self.status {
            ExampleStatus::Underdetermined { alternative } => {
                let value = serde_json::from_str::<serde_json::Value>(alternative)
                    .unwrap_or_else(|_| alternative.clone().into());
                v["alternative"] = serde_json::json!({ "result": value });
            }
            ExampleStatus::Malformed(why) | ExampleStatus::Unknown(why) => {
                v["reason"] = why.clone().into();
            }
            _ => {}
        }
        if let Some(s) = &self.spec {
            v["spec"] = s.clone().into();
        }
        v
    }

    /// One line for diagnostics and text reports.
    pub fn describe(&self) -> String {
        let what = match &self.status {
            ExampleStatus::Entailed => "entailed: the contract pins the result down".to_string(),
            ExampleStatus::Underdetermined { alternative } => format!(
                "underdetermined: the contract also allows result = {}, so an implementation \
                 returning that would verify",
                alternative
            ),
            ExampleStatus::Contradicted => {
                "contradicted: the contract's @ensures rule the expected result out".to_string()
            }
            ExampleStatus::ViolatesRequires => {
                "violates_requires: the arguments do not satisfy the contract's @requires"
                    .to_string()
            }
            ExampleStatus::Malformed(why) => format!("malformed: {}", why),
            ExampleStatus::Unknown(why) => format!("unknown: {}", why),
        };
        format!("@example({}): {}", self.text, what)
    }

    /// What to do about a failing example.
    pub fn hint(&self) -> String {
        match &self.status {
            ExampleStatus::Underdetermined { .. } => {
                "strengthen @ensures so this input has exactly one permitted result (or, if \
                 several results are fine, the example states more than the contract and \
                 should go). Examples belong to the spec's owner: an agent proposes a change, \
                 it never deletes or edits an example"
                    .to_string()
            }
            ExampleStatus::Contradicted => "either the example or the @ensures is wrong: \
                 decide which with the spec's owner"
                .to_string(),
            ExampleStatus::ViolatesRequires => {
                "the example calls the function outside its precondition: fix the arguments, \
                 or weaken @requires if the input should be accepted"
                    .to_string()
            }
            ExampleStatus::Malformed(_) => "write `@example(name(arg, ...) == value)` with \
                 literal arguments and a literal value, for a function whose parameters and \
                 result are integers or bool"
                .to_string(),
            ExampleStatus::Unknown(_) => "install z3, simplify the contract, or raise \
                 --prove-rlimit; at V3 an undecided example blocks the build unless \
                 allow_unknown is set"
                .to_string(),
            ExampleStatus::Entailed => String::new(),
        }
    }
}

/// Solver settings for the example queries.
#[derive(Clone, Copy)]
pub struct Budget<'a> {
    pub timeout_ms: u64,
    pub cache_root: Option<&'a Path>,
}

/// Check every example of `f`, whose contract VIR lowered as `vir`.
/// `owner` names it in the report; `spec` is set when the examples came
/// from a spec. `smt` is `None` when Z3 must not run.
pub fn check_function(
    f: &FnDecl,
    vir: &Function,
    owner: &str,
    spec: Option<&str>,
    smt: Option<&SmtBackend>,
    budget: Budget<'_>,
) -> Vec<ExampleResult> {
    f.examples
        .iter()
        .map(|ex| check_one(f, vir, ex, owner, spec, smt, budget))
        .collect()
}

/// The names an example may call: the function's own, and the spec's
/// when it implements one.
fn callable_names(f: &FnDecl) -> Vec<String> {
    let mut out = vec![f.name.clone()];
    if let Some(i) = &f.implements
        && let Some(last) = i.path.last()
    {
        out.push(last.clone());
    }
    out
}

fn strip_parens(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip_parens(inner),
        e => e,
    }
}

/// The arguments and expected value of a `name(args) == value` clause.
pub fn split(f: &FnDecl, ex: &Expr) -> Result<(Vec<Expr>, Expr), String> {
    let Expr::Binary {
        op: BinOp::Eq,
        lhs,
        rhs,
        ..
    } = strip_parens(ex)
    else {
        return Err("an example is `name(arg, ...) == value`".to_string());
    };
    let Expr::Call { callee, args, .. } = strip_parens(lhs) else {
        return Err("the left side of an example is a call of the function".to_string());
    };
    let Expr::Ident { name, .. } = strip_parens(callee) else {
        return Err("the left side of an example is a call of the function".to_string());
    };
    let last = name.rsplit("::").next().unwrap_or(name);
    let names = callable_names(f);
    if !names.iter().any(|n| n == last) {
        return Err(format!(
            "an example on `{}` must call `{}`, not `{}`",
            f.name, f.name, name
        ));
    }
    if args.len() != f.params.len() {
        return Err(format!(
            "`{}` takes {} argument{}, the example passes {}",
            f.name,
            f.params.len(),
            if f.params.len() == 1 { "" } else { "s" },
            args.len()
        ));
    }
    Ok((args.clone(), (**rhs).clone()))
}

/// `e` as a constant expression, when it is built from literals only.
fn to_const(e: &Expr) -> Result<ConstExpr, String> {
    Ok(match e {
        Expr::IntLit { value, .. } => ConstExpr::IntLit(*value),
        Expr::BoolLit { value, .. } => ConstExpr::BoolLit(*value),
        Expr::Paren { inner, .. } => ConstExpr::Paren(Box::new(to_const(inner)?)),
        Expr::Unary { op, operand, .. } => ConstExpr::Unary {
            op: *op,
            operand: Box::new(to_const(operand)?),
        },
        Expr::Binary { op, lhs, rhs, .. } => ConstExpr::Binary {
            op: *op,
            lhs: Box::new(to_const(lhs)?),
            rhs: Box::new(to_const(rhs)?),
        },
        Expr::Cast { ty, expr, .. } => ConstExpr::Cast {
            ty: ty.clone(),
            expr: Box::new(to_const(expr)?),
        },
        other => {
            return Err(format!(
                "`{}` is not a literal: arguments and the expected value are literals or \
                 expressions over literals",
                crate::fmt::expr_to_source(other)
            ));
        }
    })
}

/// Is `ty` an integer or `bool` type an example can use?
fn example_type(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Primitive(p) if *p != PrimitiveType::F32 && *p != PrimitiveType::F64)
        && Ty::of(ty).is_some()
}

/// Evaluate `e` at type `ty` with fastC's rules.
pub fn evaluate(e: &Expr, ty: &TypeExpr) -> Result<Value, String> {
    let c = to_const(e)?;
    match crate::consteval::Table::default().eval(&c, ty, &[]) {
        Ok(Some(crate::consteval::Value::Int(v))) => Ok(Value::Int(v)),
        Ok(Some(crate::consteval::Value::Bool(b))) => Ok(Value::Bool(b)),
        Ok(None) => Err(format!(
            "`{}` has no value of type {} that is the same on every target",
            crate::fmt::expr_to_source(e),
            crate::fmt::type_to_source(ty)
        )),
        Err(why) => Err(format!("`{}`: {}", crate::fmt::expr_to_source(e), why)),
    }
}

/// Evaluate the arguments and expected value of an example.
pub fn values(f: &FnDecl, ex: &Expr) -> Result<(Vec<Value>, Value), String> {
    let (args, expected) = split(f, ex)?;
    let mut vals = Vec::with_capacity(args.len());
    for (a, p) in args.iter().zip(&f.params) {
        if !example_type(&p.ty) {
            return Err(format!(
                "parameter `{}` has type {}: examples take integer and bool parameters only",
                p.name,
                crate::fmt::type_to_source(&p.ty)
            ));
        }
        vals.push(evaluate(a, &p.ty).map_err(|why| format!("argument `{}`: {}", p.name, why))?);
    }
    if !example_type(&f.return_type) {
        return Err(format!(
            "`{}` returns {}: examples need an integer or bool result",
            f.name,
            crate::fmt::type_to_source(&f.return_type)
        ));
    }
    let want =
        evaluate(&expected, &f.return_type).map_err(|why| format!("expected value: {}", why))?;
    Ok((vals, want))
}

fn constant(v: Value, var: &Var) -> Result<VExpr, String> {
    match (v, var.ty) {
        (Value::Int(n), Ty::Int(t)) => Ok(VExpr::Int(n, t)),
        (Value::Bool(b), Ty::Bool) => Ok(VExpr::Bool(b)),
        _ => Err(format!("`{}` has the wrong kind of value", var.name)),
    }
}

fn eq(a: VExpr, b: VExpr) -> VExpr {
    VExpr::Cmp(CmpOp::Eq, Box::new(a), Box::new(b))
}

fn conj(xs: &[VExpr]) -> VExpr {
    xs.iter()
        .cloned()
        .reduce(|a, b| VExpr::And(Box::new(a), Box::new(b)))
        .unwrap_or(VExpr::Bool(true))
}

fn implies(
    smt: &SmtBackend,
    budget: Budget<'_>,
    decls: &[Decl],
    hyps: &[VExpr],
    goal: &VExpr,
) -> Implication {
    match implication_query(decls.to_vec(), hyps, goal) {
        Ok(q) => run_implication(smt, &q, budget.timeout_ms, budget.cache_root),
        Err(why) => Implication::Unknown(format!("outside the SMT subset: {}", why)),
    }
}

fn check_one(
    f: &FnDecl,
    vir: &Function,
    ex: &Expr,
    owner: &str,
    spec: Option<&str>,
    smt: Option<&SmtBackend>,
    budget: Budget<'_>,
) -> ExampleResult {
    let mut out = ExampleResult {
        function: owner.to_string(),
        text: crate::fmt::expr_to_source(strip_parens(ex)),
        span: ex.span(),
        status: ExampleStatus::Entailed,
        args: Vec::new(),
        expected: None,
        spec: spec.map(str::to_string),
        level: crate::verify::VerifyLevel::default(),
        ret: crate::fmt::type_to_source(&f.return_type),
    };
    let (args, want) = match values(f, ex) {
        Ok(v) => v,
        Err(why) => {
            out.status = ExampleStatus::Malformed(why);
            return out;
        }
    };
    out.args = args.clone();
    out.expected = Some(want);
    out.status = decide(f, vir, &args, want, smt, budget);
    out
}

fn decide(
    f: &FnDecl,
    vir: &Function,
    args: &[Value],
    want: Value,
    smt: Option<&SmtBackend>,
    budget: Budget<'_>,
) -> ExampleStatus {
    let Some(smt) = smt else {
        return ExampleStatus::Unknown("the SMT tier is off (--no-prove or --no-smt)".to_string());
    };
    if !smt.is_available() {
        return ExampleStatus::Unknown("z3 is not on PATH".to_string());
    }
    let Some(result) = &vir.result else {
        return ExampleStatus::Unknown("the result type is not modelled".to_string());
    };
    if !f.ensures.is_empty()
        && !vir.params_stable
        && !crate::fault::active("example-params-unstable-ok")
    {
        return ExampleStatus::Unknown(
            "the body assigns to a parameter, so @ensures may not be about the arguments"
                .to_string(),
        );
    }
    // Parameters fixed to the arguments.
    let mut fixed = Vec::new();
    let mut decls = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        let Some(vp) = vir.params.iter().find(|q| q.index == i) else {
            return ExampleStatus::Unknown(format!("parameter `{}` is not modelled", p.name));
        };
        match constant(args[i], &vp.var) {
            Ok(c) => fixed.push(eq(VExpr::Var(vp.var.clone()), c)),
            Err(why) => return ExampleStatus::Unknown(why),
        }
        decls.push(Decl {
            symbol: vp.var.name.clone(),
            source: Some(p.name.clone()),
            ty: vp.var.ty,
        });
    }
    // The elements of slice parameters (RFC 0012): an example fixes only
    // their length, so a clause about them is left to any elements.
    for vp in vir
        .params
        .iter()
        .filter(|q| matches!(q.var.ty, crate::vir::Ty::Elems(_)))
    {
        decls.push(Decl {
            symbol: vp.var.name.clone(),
            source: None,
            ty: vp.var.ty,
        });
    }
    decls.push(Decl {
        symbol: result.name.clone(),
        source: Some("result".to_string()),
        ty: result.ty,
    });
    let lowered = |clauses: &[Result<VExpr, String>], kind: &str| -> Result<Vec<VExpr>, String> {
        clauses
            .iter()
            .zip(match kind {
                "requires" => &f.requires,
                _ => &f.ensures,
            })
            .map(|(c, src)| {
                c.clone().map_err(|why| {
                    format!(
                        "@{}({}) is outside what the verifier models: {}",
                        kind,
                        crate::fmt::expr_to_source(src),
                        why
                    )
                })
            })
            .collect()
    };
    let requires = match lowered(&vir.requires, "requires") {
        Ok(r) => r,
        Err(why) => return ExampleStatus::Unknown(why),
    };
    // An @ensures reads the slices' elements at the `return`, not the ones
    // the @requires reads (RFC 0012).
    let ensures: Vec<VExpr> = match lowered(&vir.ensures, "ensures") {
        Ok(e) => e.iter().map(|e| crate::vir::at_return(vir, e)).collect(),
        Err(why) => return ExampleStatus::Unknown(why),
    };
    for (_, v) in crate::vir::elems_at_return(vir) {
        decls.push(Decl {
            symbol: v.name,
            source: None,
            ty: v.ty,
        });
    }
    let want_c = match constant(want, result) {
        Ok(c) => c,
        Err(why) => return ExampleStatus::Unknown(why),
    };
    let is_want = eq(VExpr::Var(result.clone()), want_c);

    // 1. The arguments satisfy @requires and the parameters' refinements.
    let mut pre = requires.clone();
    pre.extend(vir.param_facts.iter().cloned());
    match implies(smt, budget, &decls, &fixed, &conj(&pre)) {
        Implication::Holds => {}
        Implication::Fails { .. } if crate::fault::active("example-requires-ignored") => {}
        Implication::Fails { .. } => return ExampleStatus::ViolatesRequires,
        Implication::Unknown(why) => return ExampleStatus::Unknown(why),
    }
    // 2. @ensures allows the expected value.
    let mut hyps = fixed.clone();
    hyps.extend(pre.iter().cloned());
    let mut with_want = hyps.clone();
    with_want.push(is_want.clone());
    match implies(smt, budget, &decls, &with_want, &conj(&ensures)) {
        Implication::Holds => {}
        Implication::Fails { .. } if crate::fault::active("example-contradicted-ok") => {}
        Implication::Fails { .. } => return ExampleStatus::Contradicted,
        Implication::Unknown(why) => return ExampleStatus::Unknown(why),
    }
    // 3. @ensures allows nothing else.
    let mut all = hyps;
    all.extend(ensures);
    match implies(smt, budget, &decls, &all, &is_want) {
        Implication::Holds => ExampleStatus::Entailed,
        Implication::Fails { .. } if crate::fault::active("example-underdetermined-entailed") => {
            ExampleStatus::Entailed
        }
        Implication::Fails { model } => ExampleStatus::Underdetermined {
            alternative: model
                .get("result")
                .cloned()
                .unwrap_or_else(|| "another value".to_string()),
        },
        Implication::Unknown(why) => ExampleStatus::Unknown(why),
    }
}

/// Check the examples of every `spec fn` of a spec file: the contract as
/// the spec states it, aliases expanded. Specs without examples cost
/// nothing.
pub fn check_spec_file(
    sf: &crate::specfile::SpecFile,
    smt: Option<&SmtBackend>,
    timeout_ms: u64,
) -> Vec<ExampleResult> {
    if sf.functions().all(|f| f.examples.is_empty()) {
        return Vec::new();
    }
    let (file, types) = crate::specgate::typed_comparable(sf);
    let mut out = Vec::new();
    for item in &file.items {
        let crate::ast::Item::Fn(f) = item else {
            continue;
        };
        if f.examples.is_empty() {
            continue;
        }
        let fn_types = types.as_ref().and_then(|t| t.function(&f.name));
        let vir = crate::vir::lower::lower_function(f, &f.name, fn_types);
        out.extend(check_function(
            f,
            &vir,
            &sf.qualify(&f.name),
            None,
            smt,
            Budget {
                timeout_ms,
                cache_root: None,
            },
        ));
    }
    out
}

/// The C type of an example's integer or `bool` type, and whether it is
/// signed.
pub(crate) fn c_type(ty: &str) -> Option<(&'static str, bool)> {
    Some(match ty {
        "i8" => ("int8_t", true),
        "i16" => ("int16_t", true),
        "i32" => ("int32_t", true),
        "i64" => ("int64_t", true),
        "u8" => ("uint8_t", false),
        "u16" => ("uint16_t", false),
        "u32" => ("uint32_t", false),
        "u64" => ("uint64_t", false),
        "usize" => ("size_t", false),
        "bool" => ("bool", false),
        _ => return None,
    })
}

/// A C literal for `v`.
pub(crate) fn c_literal(v: Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) if n == i64::MIN as i128 => "(-9223372036854775807LL - 1)".to_string(),
        Value::Int(n) if n < 0 => format!("({}LL)", n),
        Value::Int(n) => format!("{}ULL", n),
    }
}

/// How one example fared when run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// Owning function (mangled) and the example's text.
    pub function: String,
    pub text: String,
    /// `pass`, `fail` (it returned something else) or `trap` (a runtime
    /// check stopped the program).
    pub outcome: &'static str,
    /// What it returned, for a `fail`.
    pub got: Option<String>,
}

impl RunOutcome {
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "function": self.function,
            "example": self.text,
            "outcome": self.outcome,
        });
        if let Some(g) = &self.got {
            v["got"] =
                serde_json::from_str::<serde_json::Value>(g).unwrap_or_else(|_| g.clone().into());
        }
        v
    }
}

/// The C `main` that runs every example of `examples` (those with values)
/// in order, printing `start K` before and `pass K` or `fail K <value>`
/// after each.
pub fn driver(examples: &[&ExampleResult]) -> String {
    let mut s = String::from(
        "\n/* fastc: @example runner (#180) */\n#include <stdio.h>\n\
         int main(int argc, char** argv) {\n    fc_args_init(argc, argv);\n",
    );
    for (k, e) in examples.iter().enumerate() {
        let (Some(want), Some((cty, signed))) = (e.expected, c_type(&e.ret)) else {
            continue;
        };
        let args: Vec<String> = e.args.iter().map(|a| c_literal(*a)).collect();
        let print = if cty == "bool" {
            "printf(\"fail %d %s\\n\", K, r ? \"true\" : \"false\");".to_string()
        } else if signed {
            "printf(\"fail %d %lld\\n\", K, (long long)r);".to_string()
        } else {
            "printf(\"fail %d %llu\\n\", K, (unsigned long long)r);".to_string()
        };
        s.push_str(&format!(
            "    {{\n        printf(\"start {k}\\n\");\n        fflush(stdout);\n        \
             {cty} r = {f}({args});\n        if (r == ({cty})({want})) printf(\"pass {k}\\n\");\n        \
             else {print}\n        fflush(stdout);\n    }}\n",
            k = k,
            cty = cty,
            f = crate::c_names::c_global_name(&e.function),
            args = args.join(", "),
            want = c_literal(want),
            print = print.replace('K', &k.to_string()),
        ));
    }
    s.push_str("    return 0;\n}\n");
    s
}

/// Read the runner's output: one outcome per example in `examples`. An
/// example that started and never finished trapped; one after it never
/// ran and is not reported.
pub fn outcomes(examples: &[&ExampleResult], stdout: &str) -> Vec<RunOutcome> {
    let mut out: Vec<RunOutcome> = Vec::new();
    let mut started: Option<usize> = None;
    for line in stdout.lines() {
        let mut parts = line.splitn(3, ' ');
        let (word, k) = (
            parts.next(),
            parts.next().and_then(|k| k.parse::<usize>().ok()),
        );
        let (Some(word), Some(k)) = (word, k) else {
            continue;
        };
        let Some(e) = examples.get(k) else {
            continue;
        };
        match word {
            "start" => started = Some(k),
            "pass" | "fail" => {
                started = None;
                out.push(RunOutcome {
                    function: e.function.clone(),
                    text: e.text.clone(),
                    outcome: if word == "pass" { "pass" } else { "fail" },
                    got: parts.next().map(str::to_string),
                });
            }
            _ => {}
        }
    }
    if let Some(k) = started {
        out.push(RunOutcome {
            function: examples[k].function.clone(),
            text: examples[k].text.clone(),
            outcome: "trap",
            got: None,
        });
    }
    out
}

/// Compile `source` with the examples runner as its `main`, build it with
/// the default C compiler in `dir`, and run every example (#180). The
/// program is compiled as `fastc compile` would (at `policy`, with
/// `cfg`), so unproven checks stay in and a contract violation shows as
/// a `trap`. Examples that are malformed are skipped.
pub fn run(
    source: &str,
    filename: &str,
    cfg: &crate::discharge::DischargeConfig,
    policy: &crate::verify::VerifyPolicy,
    dir: &Path,
) -> Result<Vec<RunOutcome>, String> {
    let (c, _, report) =
        crate::compile_with_policy(source, filename, crate::P10Config::standard(), cfg, policy)
            .map_err(|e| format!("{:?}", miette::Report::new(e)))?;
    let runnable: Vec<&ExampleResult> = report
        .examples
        .iter()
        .filter(|e| e.expected.is_some() && c_type(&e.ret).is_some())
        // A `@stub` (#268) is unfinished: its examples are checked
        // against the contract, but not run.
        .filter(|e| !report.stubs.contains_key(&e.function))
        .collect();
    if runnable.is_empty() {
        return Ok(Vec::new());
    }
    // The program's own `main` stays, renamed out of the way.
    let c = c.replace(
        "int main(int argc, char** argv) {",
        "static int fc_program_main(int argc, char** argv) {",
    );
    let c = format!("{}{}", c, driver(&runnable));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let c_file = dir.join("fastc_examples.c");
    std::fs::write(&c_file, c).map_err(|e| e.to_string())?;
    crate::runtime::write_into(dir).map_err(|e| e.to_string())?;
    let exe = dir.join(if cfg!(windows) {
        "fastc_examples.exe"
    } else {
        "fastc_examples"
    });
    let cc = crate::build::default_c_compiler();
    let mut cmd = std::process::Command::new(&cc);
    match crate::build::CcFlavor::of(&cc) {
        crate::build::CcFlavor::Gnu => {
            cmd.arg(&c_file).arg("-o").arg(&exe).arg("-I").arg(dir);
            cmd.args(["-std=c11", "-O0", "-w"]);
        }
        crate::build::CcFlavor::Msvc => {
            cmd.args(["/nologo", "/std:c11", "/utf-8", "/w"]);
            cmd.arg(&c_file);
            cmd.arg(format!("/Fe{}", exe.display()));
            cmd.arg(format!("/Fo{}", dir.join("fastc_examples.obj").display()));
            cmd.arg(format!("/I{}", dir.display()));
        }
    }
    if let Some(rt) = crate::runtime::override_dir() {
        cmd.arg(format!("-I{}", rt.display()));
    }
    let built = cmd
        .output()
        .map_err(|e| format!("could not run the C compiler `{}`: {}", cc, e))?;
    if !built.status.success() {
        return Err(format!(
            "the C compiler `{}` failed on the examples runner:\n{}{}",
            cc,
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    let ran = std::process::Command::new(&exe)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("could not run {}: {}", exe.display(), e))?;
    Ok(outcomes(&runnable, &String::from_utf8_lossy(&ran.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(src: &str) -> FnDecl {
        match crate::parse(src, "t.fc").unwrap().items.remove(0) {
            crate::ast::Item::Fn(f) => f,
            _ => unreachable!(),
        }
    }

    #[test]
    fn values_are_evaluated_at_the_parameter_types() {
        let f = decl(
            "@example(f(-1, (2 * 3), true) == cast(i64, 7))\n\
             fn f(a: i8, b: u16, c: bool) -> i64 { return cast(i64, 0); }",
        );
        let (args, want) = values(&f, &f.examples[0]).unwrap();
        assert_eq!(args, vec![Value::Int(-1), Value::Int(6), Value::Bool(true)]);
        assert_eq!(want, Value::Int(7));
    }

    #[test]
    fn malformed_examples_say_why() {
        let f = decl(
            "@example(f(1) == 2)\n@example(f(300) == 1)\n@example(f(1) > 2)\n\
             @example(g(1) == 2)\n@example(f(1, 2) == 2)\n@example(f(a) == 2)\n\
             fn f(a: u8) -> u8 { return a; }",
        );
        let errs: Vec<String> = f
            .examples
            .iter()
            .map(|e| values(&f, e).err().unwrap_or_default())
            .collect();
        assert_eq!(errs[0], "");
        assert!(errs[1].contains("argument `a`"), "{}", errs[1]);
        assert!(errs[2].contains("`name(arg, ...) == value`"), "{}", errs[2]);
        assert!(errs[3].contains("must call `f`, not `g`"), "{}", errs[3]);
        assert!(
            errs[4].contains("takes 1 argument, the example passes 2"),
            "{}",
            errs[4]
        );
        assert!(errs[5].contains("is not a literal"), "{}", errs[5]);
        let p = decl("@example(f(null(raw(u8))) == 1)\nfn f(p: raw(u8)) -> i32 { return 1; }");
        assert!(
            values(&p, &p.examples[0])
                .unwrap_err()
                .contains("integer and bool parameters only")
        );
    }

    fn result(text: &str, args: Vec<Value>, want: Value, ret: &str) -> ExampleResult {
        ExampleResult {
            function: "m__f".to_string(),
            text: text.to_string(),
            span: 0..0,
            status: ExampleStatus::Entailed,
            args,
            expected: Some(want),
            spec: None,
            level: crate::verify::VerifyLevel::V2,
            ret: ret.to_string(),
        }
    }

    #[test]
    fn the_runner_calls_each_example_and_reads_back_outcomes() {
        let a = result("f(1) == 2", vec![Value::Int(1)], Value::Int(2), "i32");
        let b = result(
            "f(-9223372036854775808) == 0",
            vec![Value::Int(i64::MIN as i128)],
            Value::Int(0),
            "u64",
        );
        let c = result(
            "f(true) == false",
            vec![Value::Bool(true)],
            Value::Bool(false),
            "bool",
        );
        let all = [&a, &b, &c];
        let src = driver(&all);
        assert!(src.contains("int32_t r = m__f(1ULL);"), "{src}");
        assert!(src.contains("m__f((-9223372036854775807LL - 1))"), "{src}");
        assert!(src.contains("if (r == (bool)(false))"), "{src}");
        let out = outcomes(&all, "start 0\npass 0\nstart 1\nfail 1 5\nstart 2\n");
        let got: Vec<(&str, Option<&str>)> =
            out.iter().map(|o| (o.outcome, o.got.as_deref())).collect();
        assert_eq!(
            got,
            vec![("pass", None), ("fail", Some("5")), ("trap", None)]
        );
    }
}
