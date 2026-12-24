//! `fastc mutate`: contract mutation testing (#60).
//!
//! A proof is only as good as the specification it proves. A weak
//! `@ensures` (`result >= 0` on a function that should return a sum)
//! verifies a wrong body just as happily as the right one. Mutation
//! testing measures that: change the body in small, plausible ways and
//! re-prove each changed version (a *mutant*). A mutant whose `@ensures`
//! still verify is a **spec gap**: the contract does not pin down the
//! behaviour that was changed.
//!
//! ## Operators
//!
//! Each operator is applied at every site in the body of a function, one
//! site per mutant, in source order. The set is fixed, so the same source
//! always gives the same mutants:
//!
//! | operator | change |
//! |---|---|
//! | `flip-comparison` | `<` to `<=`, `<=` to `<`, `>` to `>=`, `>=` to `>`, `==` to `!=`, `!=` to `==` |
//! | `constant` | an integer literal `n` to `n + 1` and to `n - 1` |
//! | `swap-add-sub` | `+` to `-` and `-` to `+` |
//! | `replace-operand` | a parameter used as an operand, to another parameter of the same type |
//! | `drop-statement` | remove a statement (not a `let`) |
//! | `negate-condition` | `if (c)` to `if (!(c))` |
//! | `return-parameter` | `return e;` to `return p;` for each parameter `p` of the return type |
//!
//! Mutations are made on the source text (the span of the changed node),
//! so the diff shown for a mutant is exactly the edit that was made.
//!
//! ## Verdicts
//!
//! Only functions whose `@ensures` are all proven are mutated: a spec that
//! does not verify yet says nothing about which mutants it would catch.
//! Each mutant is then re-checked and re-proved, for that function only:
//!
//! - **stillborn**: the mutant does not compile (type error, missing
//!   `return`, ...). Not counted.
//! - **killed**: an `@ensures` is disproved, or a call-site precondition in
//!   the function's body that was not disproved before is disproved now.
//!   The verifier rejects the mutant.
//! - **survived**: not killed, and every `@ensures` is still proven: a
//!   spec gap.
//! - **inconclusive**: neither (an `@ensures` became `runtime` or
//!   `unknown`, for example because the mutant is outside the modelled
//!   subset). Not counted as a survivor.
//!
//! The mutation score of a function is `killed / (killed + survived)`.
//!
//! ## Cost
//!
//! A mutant costs one front-end run plus the proof of one function. The
//! proof goes through the function-level proof cache (`discharge::fncache`)
//! and the SMT query cache, so a second run over unchanged code re-uses
//! every verdict. Functions without `@ensures`, or whose `@ensures` are not
//! all proven (unmodelled bodies, for instance), are skipped up front, and
//! mutants are proved on several threads.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::ast::{BinOp, Block, ElseBranch, Expr, FnDecl, Item, Stmt, Tag, TypeExpr};
use crate::diag::CompileError;
use crate::discharge::{ContractObligation, DischargeConfig, ObligationKind, Status};
use crate::verify::VerifyLevel;

/// A mutation operator. See the module docs for what each one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Operator {
    FlipComparison,
    Constant,
    SwapAddSub,
    ReplaceOperand,
    DropStatement,
    NegateCondition,
    ReturnParameter,
}

impl Operator {
    /// Every operator, in report order.
    pub const ALL: [Operator; 7] = [
        Operator::FlipComparison,
        Operator::Constant,
        Operator::SwapAddSub,
        Operator::ReplaceOperand,
        Operator::DropStatement,
        Operator::NegateCondition,
        Operator::ReturnParameter,
    ];

    /// The operator's name in reports (`flip-comparison`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            Operator::FlipComparison => "flip-comparison",
            Operator::Constant => "constant",
            Operator::SwapAddSub => "swap-add-sub",
            Operator::ReplaceOperand => "replace-operand",
            Operator::DropStatement => "drop-statement",
            Operator::NegateCondition => "negate-condition",
            Operator::ReturnParameter => "return-parameter",
        }
    }
}

/// One source edit: replace `range` of the original source with `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutant {
    /// `<function>#<n>`, numbered from 1 in source order.
    pub id: String,
    pub operator: Operator,
    /// What changed, e.g. "`<` to `<=`".
    pub description: String,
    /// Byte range in the original source.
    pub range: Range<usize>,
    /// Replacement text.
    pub text: String,
    /// 1-based line of the edit.
    pub line: usize,
    /// A unified-style diff of the changed lines.
    pub diff: String,
}

impl Mutant {
    /// The mutated source.
    pub fn apply(&self, source: &str) -> String {
        let mut out = String::with_capacity(source.len() + self.text.len());
        out.push_str(&source[..self.range.start]);
        out.push_str(&self.text);
        out.push_str(&source[self.range.end..]);
        out
    }
}

/// A contract clause a verdict refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    /// Obligation ID (`PO-...`) in the mutant's report.
    pub id: String,
    /// `ensures`, or `call_site` for a callee's precondition.
    pub kind: &'static str,
    /// Canonical source of the goal.
    pub goal: String,
    /// For a disproved clause: the counterexample.
    pub counterexample: BTreeMap<String, String>,
}

/// What happened to one mutant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The verifier rejects the mutant: these clauses are disproved.
    Killed(Vec<Clause>),
    /// Every `@ensures` still verifies: a spec gap.
    Survived(Vec<Clause>),
    /// Neither: these `@ensures` are no longer proven, with the reason.
    Inconclusive(Vec<(Clause, String)>),
    /// The mutant does not compile.
    Stillborn(String),
}

impl Outcome {
    /// `killed`, `survived`, `inconclusive` or `stillborn`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::Killed(_) => "killed",
            Outcome::Survived(_) => "survived",
            Outcome::Inconclusive(_) => "inconclusive",
            Outcome::Stillborn(_) => "stillborn",
        }
    }
}

/// The result for one function.
#[derive(Debug, Clone)]
pub struct FunctionResult {
    /// Display name (`f`, `m::f`).
    pub function: String,
    /// Its `@ensures`, as canonical source, with their obligation IDs.
    pub ensures: Vec<(String, String)>,
    /// Mutants generated, before `--max`.
    pub generated: usize,
    pub mutants: Vec<(Mutant, Outcome)>,
}

impl FunctionResult {
    fn count(&self, word: &str) -> usize {
        self.mutants
            .iter()
            .filter(|(_, o)| o.as_str() == word)
            .count()
    }
    pub fn killed(&self) -> usize {
        self.count("killed")
    }
    pub fn survived(&self) -> usize {
        self.count("survived")
    }
    pub fn inconclusive(&self) -> usize {
        self.count("inconclusive")
    }
    pub fn stillborn(&self) -> usize {
        self.count("stillborn")
    }
    /// `killed / (killed + survived)`, or `None` when no mutant counts.
    pub fn score(&self) -> Option<f64> {
        let (k, s) = (self.killed(), self.survived());
        (k + s > 0).then(|| k as f64 / (k + s) as f64)
    }
}

/// A function that was not mutated, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub function: String,
    pub reason: String,
}

/// The whole run.
#[derive(Debug, Clone)]
pub struct MutateReport {
    pub file: String,
    pub functions: Vec<FunctionResult>,
    pub skipped: Vec<Skipped>,
}

/// What to mutate and how.
#[derive(Debug, Clone)]
pub struct MutateRequest {
    /// Only this function (`f` or `m::f`).
    pub function: Option<String>,
    /// At most this many mutants per function (the first in source order).
    pub max: Option<usize>,
    /// Solver bounds set by the caller; unset ones come from the
    /// project's `[verification]`, then the defaults
    /// ([`crate::prove::budget_for`]).
    pub budget: crate::verify::ProveBudget,
    /// Threads proving mutants (at least 1).
    pub jobs: usize,
    /// Verification level; `None` as for `fastc prove`.
    pub level: Option<VerifyLevel>,
    /// Directory of the proof caches; `None` uses the source's directory.
    pub cache_root: Option<PathBuf>,
}

impl Default for MutateRequest {
    fn default() -> Self {
        Self {
            function: None,
            max: None,
            budget: crate::verify::ProveBudget::default(),
            jobs: std::thread::available_parallelism().map_or(1, |n| n.get()),
            level: None,
            cache_root: None,
        }
    }
}

impl MutateReport {
    /// Survivors over every function.
    pub fn survivors(&self) -> usize {
        self.functions.iter().map(|f| f.survived()).sum()
    }

    /// The JSON report (`fastc.mutate.v1`).
    pub fn to_json(&self) -> serde_json::Value {
        let clause = |c: &Clause| {
            let mut v = serde_json::json!({"id": c.id, "kind": c.kind, "goal": c.goal});
            if !c.counterexample.is_empty() {
                v["counterexample"] = model_json(&c.counterexample);
            }
            v
        };
        let functions: Vec<serde_json::Value> = self
            .functions
            .iter()
            .map(|f| {
                let mutants: Vec<serde_json::Value> = f
                    .mutants
                    .iter()
                    .map(|(m, o)| {
                        let mut v = serde_json::json!({
                            "id": m.id,
                            "operator": m.operator.as_str(),
                            "description": m.description,
                            "line": m.line,
                            "diff": m.diff,
                            "outcome": o.as_str(),
                        });
                        match o {
                            Outcome::Killed(cs) => {
                                v["killed_by"] = cs.iter().map(clause).collect();
                            }
                            Outcome::Survived(cs) => {
                                v["still_proven"] = cs.iter().map(clause).collect();
                            }
                            Outcome::Inconclusive(cs) => {
                                v["not_proven"] = cs
                                    .iter()
                                    .map(|(c, why)| {
                                        let mut j = clause(c);
                                        j["reason"] = why.clone().into();
                                        j
                                    })
                                    .collect();
                            }
                            Outcome::Stillborn(err) => v["error"] = err.clone().into(),
                        }
                        v
                    })
                    .collect();
                serde_json::json!({
                    "function": f.function,
                    "ensures": f.ensures.iter().map(|(id, g)| serde_json::json!({"id": id, "goal": g})).collect::<Vec<_>>(),
                    "generated": f.generated,
                    "killed": f.killed(),
                    "survived": f.survived(),
                    "inconclusive": f.inconclusive(),
                    "stillborn": f.stillborn(),
                    "score": f.score(),
                    "mutants": mutants,
                })
            })
            .collect();
        let killed: usize = self.functions.iter().map(|f| f.killed()).sum();
        let survived = self.survivors();
        serde_json::json!({
            "schema": "fastc.mutate.v1",
            "file": self.file,
            "operators": Operator::ALL.iter().map(|o| o.as_str()).collect::<Vec<_>>(),
            "summary": {
                "functions": self.functions.len(),
                "killed": killed,
                "survived": survived,
                "inconclusive": self.functions.iter().map(|f| f.inconclusive()).sum::<usize>(),
                "stillborn": self.functions.iter().map(|f| f.stillborn()).sum::<usize>(),
                "score": (killed + survived > 0).then(|| killed as f64 / (killed + survived) as f64),
            },
            "functions": functions,
            "skipped": self.skipped.iter().map(|s| serde_json::json!({"function": s.function, "reason": s.reason})).collect::<Vec<_>>(),
        })
    }

    /// The human-readable report: every survivor with its diff, the other
    /// verdicts as counts.
    pub fn render_text(&self) -> String {
        let mut out = String::new();
        for f in &self.functions {
            let score = match f.score() {
                Some(s) => format!(
                    "score {:.0}% ({}/{})",
                    s * 100.0,
                    f.killed(),
                    f.killed() + f.survived()
                ),
                None => "score n/a".to_string(),
            };
            let capped = if f.mutants.len() < f.generated {
                format!(" (of {} generated)", f.generated)
            } else {
                String::new()
            };
            out.push_str(&format!(
                "{}: {} mutants{}: {} killed, {} survived, {} inconclusive, {} stillborn; {}\n",
                f.function,
                f.mutants.len(),
                capped,
                f.killed(),
                f.survived(),
                f.inconclusive(),
                f.stillborn(),
                score
            ));
            for (m, o) in &f.mutants {
                if let Outcome::Survived(cs) = o {
                    out.push_str(&format!(
                        "  SURVIVED {} {} (line {}): {}\n",
                        m.id,
                        m.operator.as_str(),
                        m.line,
                        m.description
                    ));
                    for l in m.diff.lines() {
                        out.push_str(&format!("    {}\n", l));
                    }
                    let goals: Vec<String> = cs
                        .iter()
                        .map(|c| format!("@ensures({}) [{}]", c.goal, c.id))
                        .collect();
                    out.push_str(&format!("    still proven: {}\n", goals.join(", ")));
                }
            }
        }
        for s in &self.skipped {
            out.push_str(&format!("skipped {}: {}\n", s.function, s.reason));
        }
        let killed: usize = self.functions.iter().map(|f| f.killed()).sum();
        let survived = self.survivors();
        let total = killed + survived;
        out.push_str(&format!(
            "{} function(s) mutated: {} killed, {} survived{}\n",
            self.functions.len(),
            killed,
            survived,
            if total > 0 {
                format!(
                    "; mutation score {:.0}%",
                    killed as f64 * 100.0 / total as f64
                )
            } else {
                String::new()
            }
        ));
        if survived > 0 {
            out.push_str(
                "Each survivor is a change to the body that the contract does not rule out. \
                 Strengthen the @ensures (ask before changing a contract), or confirm the \
                 behaviour really is unspecified.\n",
            );
        }
        out
    }
}

fn model_json(model: &BTreeMap<String, String>) -> serde_json::Value {
    serde_json::Value::Object(
        model
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    serde_json::from_str(v).unwrap_or_else(|_| v.clone().into()),
                )
            })
            .collect(),
    )
}

/// The functions of `file` that can be mutated: free functions and those
/// in inline `mod` blocks, as (display name, mangled name, declaration).
fn functions(items: &[Item], path: &mut Vec<String>, out: &mut Vec<(String, String, FnDecl)>) {
    for item in items {
        match item {
            Item::Fn(f) if f.generics.is_empty() && !f.is_test => {
                let mut display = path.clone();
                display.push(f.name.clone());
                out.push((display.join("::"), display.join("__"), f.clone()));
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    functions(body, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// Run mutation testing over `source`.
pub fn mutate_source(
    source: &str,
    filename: &str,
    req: &MutateRequest,
) -> Result<MutateReport, CompileError> {
    let mut cfg = DischargeConfig {
        enable: true,
        syntactic: true,
        cache_root: req
            .cache_root
            .clone()
            .or_else(|| crate::prove::cache_root_for(Path::new(filename))),
        ..DischargeConfig::default()
    };
    crate::prove::budget_for(filename, req.budget).apply(&mut cfg);
    let policy = crate::prove::policy_for(filename, req.level);

    let file = crate::parse(source, filename)?;
    let mut all = Vec::new();
    functions(&file.items, &mut Vec::new(), &mut all);
    if let Some(want) = &req.function {
        all.retain(|(display, mangled, _)| display == want || mangled == want);
    }
    let targets: BTreeSet<String> = all.iter().map(|(_, m, _)| m.clone()).collect();
    let baseline =
        crate::prove_functions(source, filename, &cfg, &policy, &|n| targets.contains(n))?;

    let mut report = MutateReport {
        file: filename.to_string(),
        functions: Vec::new(),
        skipped: Vec::new(),
    };
    let mut work: Vec<(usize, Mutant)> = Vec::new();
    for (display, mangled, f) in &all {
        let ensures: Vec<&ContractObligation> = baseline
            .obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Ensures && &o.function == mangled)
            .collect();
        if ensures.is_empty() {
            if req.function.is_some() {
                report.skipped.push(Skipped {
                    function: display.clone(),
                    reason: "no @ensures: nothing to measure".into(),
                });
            }
            continue;
        }
        // The @ensures, and the loop invariants their proofs assume.
        let unproven: Vec<String> = baseline
            .obligations
            .iter()
            .filter(|o| {
                matches!(
                    o.kind,
                    ObligationKind::Ensures
                        | ObligationKind::InvariantEntry
                        | ObligationKind::InvariantPreserved
                ) && crate::verify::owner(o) == *mangled
            })
            .filter(|o| !matches!(o.status, Status::Proven { .. }))
            .map(|o| {
                let what = match o.kind {
                    ObligationKind::Ensures => "@ensures",
                    _ => "@invariant",
                };
                format!(
                    "{}({}) is {}{}",
                    what,
                    crate::fmt::expr_to_source(&o.expr),
                    crate::verify::status_word(&o.status),
                    match o.kind {
                        ObligationKind::InvariantEntry => " on entry",
                        ObligationKind::InvariantPreserved => " (preservation)",
                        _ => "",
                    }
                )
            })
            .collect();
        if !unproven.is_empty() {
            report.skipped.push(Skipped {
                function: display.clone(),
                reason: format!(
                    "{}; mutation testing needs a proven spec (run `fastc prove`)",
                    unproven.join(", ")
                ),
            });
            continue;
        }
        let mut mutants = generate(source, display, f);
        let generated = mutants.len();
        if let Some(max) = req.max {
            mutants.truncate(max);
        }
        let idx = report.functions.len();
        work.extend(mutants.into_iter().map(|m| (idx, m)));
        report.functions.push(FunctionResult {
            function: display.clone(),
            ensures: ensures
                .iter()
                .map(|o| (o.id.clone(), crate::fmt::expr_to_source(&o.expr)))
                .collect(),
            generated,
            mutants: Vec::new(),
        });
    }

    // Call sites in each function that are already disproved: a mutant is
    // not killed by those.
    let mangled_of: Vec<String> = report
        .functions
        .iter()
        .map(|f| f.function.replace("::", "__"))
        .collect();
    let disproved_before: BTreeSet<String> = baseline
        .obligations
        .iter()
        .filter(|o| matches!(o.status, Status::Disproved { .. }))
        .map(|o| o.id.clone())
        .collect();
    // Assertions, invariants and refinement flows that were proven: an
    // @ensures proof may rely on them, so a mutant that loses one is not a
    // survivor.
    let proven_before: BTreeSet<String> = baseline
        .obligations
        .iter()
        .filter(|o| supports(o.kind) && matches!(o.status, Status::Proven { .. }))
        .map(|o| o.id.clone())
        .collect();

    let outcomes = run_parallel(&work, req.jobs.max(1), |(idx, m)| {
        let mangled = &mangled_of[*idx];
        let mutated = m.apply(source);
        match crate::prove_functions(&mutated, filename, &cfg, &policy, &|n| n == mangled) {
            Err(e) => Outcome::Stillborn(first_line(&e)),
            Ok(r) => judge(&r, mangled, &disproved_before, &proven_before),
        }
    });
    for ((idx, m), o) in work.into_iter().zip(outcomes) {
        report.functions[idx].mutants.push((m, o));
    }
    if let Some(root) = cfg.cache_root.as_deref() {
        let ctx = record_context(filename, req.budget, req.level);
        record(root, source, &ctx, &report);
    }
    Ok(report)
}

/// The last mutation result for one function, as `fastc review` shows it
/// (#182).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub killed: usize,
    pub survived: usize,
}

/// What a mutation result depends on besides the source (#226): the
/// verification level, the solver's resource limit and the solver itself
/// ([`crate::discharge::SmtBackend::identity`]). A result recorded with
/// another solver (or none), budget or level is not shown.
pub fn record_context(
    filename: &str,
    budget: crate::verify::ProveBudget,
    level: Option<VerifyLevel>,
) -> String {
    let budget = crate::prove::budget_for(filename, budget);
    format!(
        "level={} rlimit={} rlimit_max={} solver={}",
        crate::prove::policy_for(filename, level).level,
        budget.rlimit(),
        budget.rlimit_max(),
        crate::discharge::SmtBackend::detect_for(budget.solver()).identity()
    )
}

/// Where the last result for `source` is kept: keyed by the source text
/// and the [`record_context`], so any edit (or another solver) makes it
/// stale and it is not shown. The path is relative to a proof cache
/// directory ([`crate::cache_admin::ProofCacheDirs`]).
fn record_rel(source: &str, context: &str) -> PathBuf {
    let mut buf = Vec::with_capacity(source.len() + context.len() + 1);
    buf.extend_from_slice(context.as_bytes());
    buf.push(0);
    buf.extend_from_slice(source.as_bytes());
    let hash: String = crate::db::sha256(&buf)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    Path::new("mutate").join(format!("{}.json", hash))
}

/// The last recorded results for `source`, from the first proof cache
/// directory that has them.
fn read_record(
    root: &Path,
    source: &str,
    context: &str,
) -> Option<BTreeMap<String, serde_json::Value>> {
    crate::cache_admin::ProofCacheDirs::for_root(root).find(&record_rel(source, context), |p| {
        serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
    })
}

/// Keep each function's killed / survived counts for `fastc review`,
/// merged with an earlier run on the same source (a `--function` run
/// updates only its function). Failures are ignored: it is a cache.
fn record(root: &Path, source: &str, context: &str, report: &MutateReport) {
    let path = crate::cache_admin::ProofCacheDirs::for_root(root)
        .write
        .join(record_rel(source, context));
    let mut all = read_record(root, source, context).unwrap_or_default();
    for f in &report.functions {
        all.insert(
            f.function.clone(),
            serde_json::json!({"killed": f.killed(), "survived": f.survived()}),
        );
    }
    if let Some(dir) = path.parent()
        && std::fs::create_dir_all(dir).is_ok()
        && let Ok(text) = serde_json::to_string(&all)
    {
        let _ = crate::build_cache::write_atomic(&path, &text);
    }
}

/// The last recorded mutation result per function for exactly this
/// `source` in this [`record_context`], if `fastc mutate` has run on it
/// (#182).
pub fn recorded(root: &Path, source: &str, context: &str) -> BTreeMap<String, Recorded> {
    read_record(root, source, context)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(f, v)| {
            Some((
                f,
                Recorded {
                    killed: v["killed"].as_u64()? as usize,
                    survived: v["survived"].as_u64()? as usize,
                },
            ))
        })
        .collect()
}

fn first_line(e: &CompileError) -> String {
    e.to_string().lines().next().unwrap_or("").to_string()
}

fn clause_of(o: &ContractObligation) -> Clause {
    Clause {
        id: o.id.clone(),
        kind: o.kind.as_str(),
        goal: crate::fmt::expr_to_source(&o.expr),
        counterexample: match &o.status {
            Status::Disproved { model, .. } => model.clone(),
            _ => BTreeMap::new(),
        },
    }
}

/// Obligation kinds other than `@requires` / `@ensures` / call sites that
/// belong to a function's own proof: `@assert`, `@invariant`, refinement
/// flows.
fn supports(kind: ObligationKind) -> bool {
    !matches!(
        kind,
        ObligationKind::Requires | ObligationKind::Ensures | ObligationKind::CallSite
    )
}

/// The verdict on one mutant's report (see the module docs).
fn judge(
    report: &crate::discharge::DischargeReport,
    mangled: &str,
    disproved_before: &BTreeSet<String>,
    proven_before: &BTreeSet<String>,
) -> Outcome {
    let mine: Vec<&ContractObligation> = report
        .obligations
        .iter()
        .filter(|o| crate::verify::owner(o) == mangled)
        .collect();
    // Anything of the function's own the verifier now refutes (other than
    // its preconditions, which are not goals) kills the mutant.
    let killers: Vec<Clause> = mine
        .iter()
        .filter(|o| o.kind != ObligationKind::Requires)
        .filter(|o| {
            matches!(o.status, Status::Disproved { .. }) && !disproved_before.contains(&o.id)
        })
        .map(|o| clause_of(o))
        .collect();
    if !killers.is_empty() {
        return Outcome::Killed(killers);
    }
    let reason = |o: &ContractObligation| match &o.status {
        Status::Proven { .. } => None,
        Status::Runtime { reason }
        | Status::Unknown { reason, .. }
        | Status::Disproved { reason, .. } => Some((clause_of(o), reason.clone())),
    };
    let ensures: Vec<&&ContractObligation> = mine
        .iter()
        .filter(|o| o.kind == ObligationKind::Ensures)
        .collect();
    let mut open: Vec<(Clause, String)> = ensures.iter().filter_map(|o| reason(o)).collect();
    open.extend(
        mine.iter()
            .filter(|o| supports(o.kind) && proven_before.contains(&o.id))
            .filter_map(|o| reason(o)),
    );
    if open.is_empty() {
        Outcome::Survived(ensures.iter().map(|o| clause_of(o)).collect())
    } else {
        Outcome::Inconclusive(open)
    }
}

/// `f` over `items` on `jobs` threads; results in input order.
fn run_parallel<T: Sync, R: Send>(items: &[T], jobs: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let mut results: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    let threads = jobs.min(items.len()).max(1);
    let done: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        if i >= items.len() {
                            break;
                        }
                        mine.push((i, f(&items[i])));
                    }
                    mine
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("mutant worker panicked"))
            .collect()
    });
    for (i, r) in done.into_iter().flatten() {
        results[i] = Some(r);
    }
    results
        .into_iter()
        .map(|r| r.expect("every mutant ran"))
        .collect()
}

// ---------------------------------------------------------------------
// Generating mutants
// ---------------------------------------------------------------------

/// One candidate edit before numbering.
struct Edit {
    operator: Operator,
    description: String,
    range: Range<usize>,
    text: String,
}

/// Every mutant of `f`'s body, in source order.
pub fn generate(source: &str, display: &str, f: &FnDecl) -> Vec<Mutant> {
    let mut g = Generator {
        src: source,
        params: f
            .params
            .iter()
            .map(|p| (p.name.clone(), crate::fmt::type_to_source(&p.ty)))
            .collect(),
        ret: match &f.return_type {
            TypeExpr::Void => None,
            t => Some(crate::fmt::type_to_source(t)),
        },
        edits: Vec::new(),
    };
    g.block(&f.body);
    let mut edits = g.edits;
    edits.retain(|e| e.range.end <= source.len() && source.is_char_boundary(e.range.start));
    edits.sort_by(|a, b| {
        (a.range.start, a.operator, a.range.end, &a.text).cmp(&(
            b.range.start,
            b.operator,
            b.range.end,
            &b.text,
        ))
    });
    // Two operators can make the same edit (`return a;` from both
    // `replace-operand` and `return-parameter`): keep the first.
    let mut seen = BTreeSet::new();
    edits.retain(|e| seen.insert((e.range.start, e.range.end, e.text.clone())));
    edits
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            let line = source[..e.range.start].matches('\n').count() + 1;
            let diff = diff(source, &e.range, &e.text);
            Mutant {
                id: format!("{}#{}", display, i + 1),
                operator: e.operator,
                description: e.description,
                range: e.range,
                text: e.text,
                line,
                diff,
            }
        })
        .collect()
}

/// The changed lines, before and after, in unified-diff style.
fn diff(source: &str, range: &Range<usize>, text: &str) -> String {
    let line_start = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[range.end..]
        .find('\n')
        .map_or(source.len(), |i| range.end + i);
    let before = &source[line_start..line_end];
    let after = format!(
        "{}{}{}",
        &source[line_start..range.start],
        text,
        &source[range.end..line_end]
    );
    let first = source[..line_start].matches('\n').count() + 1;
    let old_n = before.lines().count().max(1);
    let new_lines: Vec<&str> = after.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut out = format!(
        "@@ -{} +{} @@\n",
        span_label(first, old_n),
        span_label(first, new_lines.len())
    );
    for l in before.lines() {
        out.push_str(&format!("-{}\n", l));
    }
    for l in new_lines {
        out.push_str(&format!("+{}\n", l));
    }
    out.trim_end().to_string()
}

fn span_label(first: usize, n: usize) -> String {
    if n == 1 {
        first.to_string()
    } else {
        format!("{},{}", first, n)
    }
}

struct Generator<'a> {
    src: &'a str,
    /// Parameter names with their types as source.
    params: Vec<(String, String)>,
    /// The return type as source (`None` for `void`).
    ret: Option<String>,
    edits: Vec<Edit>,
}

fn real(span: &Range<usize>) -> bool {
    span.start < span.end
}

fn op_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

impl Generator<'_> {
    fn push(&mut self, operator: Operator, description: String, range: Range<usize>, text: String) {
        if real(&range) || operator == Operator::DropStatement {
            self.edits.push(Edit {
                operator,
                description,
                range,
                text,
            });
        }
    }

    fn text(&self, span: &Range<usize>) -> &str {
        self.src.get(span.clone()).unwrap_or("")
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.drop_stmt(s);
            self.stmt(s);
        }
    }

    fn drop_stmt(&mut self, s: &Stmt) {
        let span = match s {
            // Removing a `let` only ever breaks the build, or removes dead
            // code.
            // Nor is a specification statement a body change.
            Stmt::Let { .. } | Stmt::Block(_) | Stmt::Assert { .. } | Stmt::GhostLet { .. } => {
                return;
            }
            Stmt::Assign { span, .. }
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
            | Stmt::Unsafe { span, .. } => span.clone(),
        };
        if !real(&span) {
            return;
        }
        // The first line of the statement itself, past any `@invariant`s.
        let shown = self
            .text(&span)
            .lines()
            .map(str::trim)
            .find(|l| !l.starts_with('@'))
            .unwrap_or("")
            .to_string();
        let shown = if self.text(&span).contains('\n') {
            format!("{} ...", shown)
        } else {
            shown
        };
        self.push(
            Operator::DropStatement,
            format!("drop `{}`", shown),
            span,
            String::new(),
        );
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { init, .. } => self.expr(init),
            Stmt::Assign { lhs, rhs, .. } => {
                // The target is not an operand; only its sub-expressions
                // (an index, say) are.
                if !matches!(lhs, Expr::Ident { .. }) {
                    self.expr(lhs);
                }
                self.expr(rhs);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let span = cond.span();
                if real(&span) {
                    let c = self.text(&span).to_string();
                    self.push(
                        Operator::NegateCondition,
                        format!("negate `if ({})`", c),
                        span,
                        format!("!({})", c),
                    );
                }
                self.expr(cond);
                self.block(then_block);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b),
                    // Not dropped on its own: that would leave a bare `else`.
                    Some(ElseBranch::ElseIf(inner)) => self.stmt(inner),
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for arm in arms {
                    self.block(&arm.body);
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
            Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            Stmt::For {
                cond, step, body, ..
            } => {
                if let Some(c) = cond {
                    self.expr(c);
                }
                if let Some(crate::ast::ForStep::Assign { rhs, .. }) = step {
                    self.expr(rhs);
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
                for c in cases {
                    for s in &c.stmts {
                        self.stmt(s);
                    }
                }
                for s in default.iter().flatten() {
                    self.stmt(s);
                }
            }
            Stmt::Return { value: Some(v), .. } => {
                self.return_parameter(v);
                self.expr(v);
            }
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
                self.block(body)
            }
            // Specifications are not mutated: `@assert`, ghost code and
            // (in loops, above) `@invariant`.
            Stmt::Return { value: None, .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::Assert { .. }
            | Stmt::GhostLet { .. } => {}
        }
    }

    fn return_parameter(&mut self, v: &Expr) {
        let Some(ret) = self.ret.clone() else {
            return;
        };
        let span = v.span();
        let current = self.text(&span).trim().to_string();
        let candidates: Vec<String> = self
            .params
            .iter()
            .filter(|(name, ty)| *ty == ret && *name != current)
            .map(|(name, _)| name.clone())
            .collect();
        for name in candidates {
            self.push(
                Operator::ReturnParameter,
                format!("return `{}` instead of `{}`", name, current),
                span.clone(),
                name,
            );
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::IntLit { value, span } => {
                if real(span) {
                    for (delta, word) in [(1i128, "+ 1"), (-1, "- 1")] {
                        let n = value + delta;
                        self.push(
                            Operator::Constant,
                            format!("constant `{}` {} (to `{}`)", self.text(span), word, n),
                            span.clone(),
                            n.to_string(),
                        );
                    }
                }
            }
            Expr::Ident { name, span } => {
                let ty = self
                    .params
                    .iter()
                    .find(|(p, _)| p == name)
                    .map(|(_, t)| t.clone());
                if let Some(ty) = ty {
                    let others: Vec<String> = self
                        .params
                        .iter()
                        .filter(|(p, t)| p != name && *t == ty)
                        .map(|(p, _)| p.clone())
                        .collect();
                    for other in others {
                        self.push(
                            Operator::ReplaceOperand,
                            format!("operand `{}` to `{}`", name, other),
                            span.clone(),
                            other,
                        );
                    }
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let (l, r) = (lhs.span(), rhs.span());
                if real(&l) && real(&r) && l.end <= r.start {
                    let between = self.text(&(l.end..r.start));
                    let at = between.len() - between.trim_start().len();
                    let start = l.end + at;
                    let text = op_text(*op);
                    if self.src.get(start..start + text.len()) == Some(text) {
                        let range = start..start + text.len();
                        let flipped = match op {
                            BinOp::Lt => Some((Operator::FlipComparison, BinOp::Le)),
                            BinOp::Le => Some((Operator::FlipComparison, BinOp::Lt)),
                            BinOp::Gt => Some((Operator::FlipComparison, BinOp::Ge)),
                            BinOp::Ge => Some((Operator::FlipComparison, BinOp::Gt)),
                            BinOp::Eq => Some((Operator::FlipComparison, BinOp::Ne)),
                            BinOp::Ne => Some((Operator::FlipComparison, BinOp::Eq)),
                            BinOp::Add => Some((Operator::SwapAddSub, BinOp::Sub)),
                            BinOp::Sub => Some((Operator::SwapAddSub, BinOp::Add)),
                            _ => None,
                        };
                        if let Some((operator, to)) = flipped {
                            self.push(
                                operator,
                                format!("`{}` to `{}`", text, op_text(to)),
                                range,
                                op_text(to).to_string(),
                            );
                        }
                    }
                }
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Unary { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Cast { expr: operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => self.expr(operand),
            // `is_ok(r)` to `is_err(r)` and so on (#137).
            Expr::Is { tag, value, span } => {
                let (from, to) = match tag {
                    Tag::Some => ("is_some", "is_none"),
                    Tag::None => ("is_none", "is_some"),
                    Tag::Ok => ("is_ok", "is_err"),
                    Tag::Err => ("is_err", "is_ok"),
                };
                let range = span.start..span.start + from.len();
                if real(span) && self.src.get(range.clone()) == Some(from) {
                    self.push(
                        Operator::NegateCondition,
                        format!("`{}` to `{}`", from, to),
                        range,
                        to.to_string(),
                    );
                }
                self.expr(value);
            }
            Expr::UnwrapOr { value, default, .. } => {
                self.expr(value);
                self.expr(default);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            // `addr(x)` / `addrm(x)` need a place; a field's base is one too.
            Expr::Addr { .. } | Expr::AddrM { .. } | Expr::Field { .. } => {}
            Expr::Call { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::At { base, index, .. } => {
                self.expr(base);
                self.expr(index);
            }
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&f.value);
                }
            }
            Expr::ArrayLit { elems, .. } => {
                for x in elems {
                    self.expr(x);
                }
            }
            // The base of a sub-slice may need to stay a place.
            Expr::SubSlice { lo, hi, .. } => {
                self.expr(lo);
                self.expr(hi);
            }
            Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. }
            // A quantifier only appears in a specification, which is not
            // mutated.
            | Expr::Quant { .. }
            | Expr::Closure { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mutants(src: &str) -> Vec<Mutant> {
        let file = crate::parse(src, "t.fc").unwrap();
        let mut all = Vec::new();
        functions(&file.items, &mut Vec::new(), &mut all);
        let (display, _, f) = &all[0];
        generate(src, display, f)
    }

    #[test]
    fn operators_cover_the_body_deterministically() {
        let src = "fn f(a: i32, b: i32) -> i32 {\n    if (a < 10) {\n        return (a + b);\n    }\n    return b;\n}\n";
        let ms = mutants(src);
        let ops: BTreeSet<&str> = ms.iter().map(|m| m.operator.as_str()).collect();
        for op in Operator::ALL {
            assert!(
                ops.contains(op.as_str()),
                "missing {}: {:#?}",
                op.as_str(),
                ms
            );
        }
        assert_eq!(ms, mutants(src), "generation is deterministic");
        // Every mutant is a real edit.
        for m in &ms {
            assert_ne!(m.apply(src), src, "{:?}", m);
        }
        let flip = ms
            .iter()
            .find(|m| m.operator == Operator::FlipComparison)
            .unwrap();
        assert!(flip.apply(src).contains("if (a <= 10)"));
        assert_eq!(
            flip.diff,
            "@@ -2 +2 @@\n-    if (a < 10) {\n+    if (a <= 10) {"
        );
        let neg = ms
            .iter()
            .find(|m| m.operator == Operator::NegateCondition)
            .unwrap();
        assert!(
            neg.apply(src).contains("if (!(a < 10))"),
            "{}",
            neg.apply(src)
        );
    }
}
