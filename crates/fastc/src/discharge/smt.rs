//! Tier-2 SMT backend.
//!
//! Shells out to `z3 -smt2 -in` with generated SMT-LIB. Per-obligation
//! budget is enforced both via `(set-option :timeout <ms>)` (the
//! solver-side bound) and a process-level kill at 2× the budget (so a
//! pathological Z3 run can't wedge the build forever).
//!
//! The encoding:
//!
//! 1. Every function parameter becomes a Z3 constant of the matching
//!    sort (Int for i32/i64/usize/etc, Bool for bool).
//! 2. For an `@ensures` obligation, an additional `result` constant
//!    of the function's return type is declared.
//! 3. The obligation expression is encoded recursively (`+`, `-`,
//!    `*`, comparisons, `&&`, `||`, `!`) to SMT-LIB.
//! 4. We `assert (not <obligation>)` and check for `unsat` — the
//!    classic "no counterexample" formulation. `unsat` ⇒ proven.
//!    `sat` ⇒ Z3 found a counterexample; the obligation might still
//!    be true under richer reasoning but the runtime check stays.
//!
//! ## Why shell out instead of using the `z3` crate
//!
//! - Z3 stays optional. Users without Z3 installed still get the
//!   tier-1 discharger and the runtime fallback — the workflow
//!   degrades cleanly instead of "you can't build fastC code".
//! - No build-time linking against libz3. fastC's release binary
//!   stays small (53 KB hello stays 53 KB).
//! - We can cache by SMT-LIB text, which is exactly what the user
//!   would see if they ran z3 manually for debugging.

use std::io::Write;
use std::process::{Command, Stdio};

use super::bv;
use super::{ContractObligation, ObligationKind, build_env, expr_in_supported_subset};
use std::path::Path;

/// Z3 backend, lazily detected at discharge-pass startup.
#[derive(Debug, Clone)]
pub struct SmtBackend {
    /// Absolute path to the `z3` binary. `None` means Z3 isn't on
    /// PATH; the SMT tier skips every obligation in that case.
    z3_path: Option<std::path::PathBuf>,
}

impl SmtBackend {
    /// Probe PATH for `z3` once. Cached for the lifetime of the
    /// discharge pass.
    pub fn detect() -> Self {
        let z3_path = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("z3"))
                .find(|p| p.is_file())
        });
        Self { z3_path }
    }

    pub fn is_available(&self) -> bool {
        self.z3_path.is_some()
    }

    /// Path to the solver, when there is one.
    pub(crate) fn z3_path(&self) -> Option<&Path> {
        self.z3_path.as_deref()
    }

    /// The Z3 binary in use, for cache keys: its path, size and mtime, or
    /// `none`. A different (or upgraded) solver must not reuse verdicts.
    pub(crate) fn identity(&self) -> String {
        let Some(z3) = &self.z3_path else {
            return "none".to_string();
        };
        let meta = std::fs::metadata(z3).ok();
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!(
            "{}:{}:{}",
            z3.display(),
            meta.map(|m| m.len()).unwrap_or(0),
            mtime
        )
    }

    /// Try to discharge one obligation. Returns `Proven` on `unsat`,
    /// `Failed` on `sat` (Z3 found a counterexample), `Timeout` when
    /// the budget elapses, and `Unsupported` when the obligation
    /// uses constructs the encoder doesn't support yet.
    ///
    /// H2: when `cache_root` is set, the SMT-LIB text we'd hand z3
    /// is hashed and a previous result reused if present. Cache
    /// hits skip the z3 spawn entirely.
    pub fn try_discharge(
        &self,
        ob: &ContractObligation,
        budget_ms: u64,
        cache_root: Option<&Path>,
    ) -> SmtResult {
        let Some(z3) = &self.z3_path else {
            return SmtResult::Unsupported("z3 not on PATH (tier-2 disabled)".to_string());
        };

        if !expr_in_supported_subset(&ob.expr) {
            return SmtResult::Unsupported(
                "expression uses operators outside the SMT-supported subset \
                 (function calls / pointer ops / nonlinear arithmetic etc)"
                    .to_string(),
            );
        }

        let Some(env) = build_env(ob) else {
            return SmtResult::Unsupported(
                "a parameter's type has no SMT encoding (pointers, floats and \
                 target-sized usize/isize are not encoded)"
                    .to_string(),
            );
        };

        let (smt_lib, result_free) = match encode_obligation(ob, budget_ms, &env) {
            Ok(s) => s,
            Err(why) => return SmtResult::Unsupported(why),
        };

        // H2 cache lookup — exit immediately on hit.
        if let Some(root) = cache_root
            && let Some(cached) = super::cache::lookup(root, &smt_lib)
        {
            return qualify(cached, result_free);
        }

        let result = run_z3(z3, &smt_lib, &env, budget_ms);

        // H2: persist the raw solver result; `qualify` is applied on
        // every read, so cached and fresh answers are interpreted alike.
        // A failure to run z3 at all is not a verdict and is not stored.
        if let Some(root) = cache_root
            && !matches!(result, SmtResult::Unsupported(_))
        {
            super::cache::store(root, &smt_lib, &result);
        }

        qualify(result, result_free)
    }
}

thread_local! {
    /// Z3 processes spawned on this thread. Read by tests (and the cache
    /// tests in particular) to check that a cache hit really skipped the
    /// solver. Thread-local so parallel tests don't see each other's runs.
    static Z3_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Number of Z3 processes this thread has spawned so far.
pub fn z3_invocations() -> usize {
    Z3_RUNS.with(|c| c.get())
}

/// Hand `smt_lib` to Z3 and interpret the answer. `env` maps the
/// declared constants back to source names for the counterexample.
pub(super) fn run_z3(z3: &Path, smt_lib: &str, env: &bv::Env, budget_ms: u64) -> SmtResult {
    Z3_RUNS.with(|c| c.set(c.get() + 1));
    // Run z3 with hard process-level timeout at 2x budget so a
    // wedged solver doesn't dominate the build.
    let hard_timeout = std::time::Duration::from_millis(budget_ms.saturating_mul(2).max(100));
    let mut child = match Command::new(z3)
        .args(["-smt2", "-in"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return SmtResult::Unsupported(format!("failed to invoke z3: {}", e)),
    };

    // Write the SMT-LIB script and drop stdin so Z3 sees EOF and
    // actually runs `(check-sat)` rather than waiting indefinitely
    // for more input. The `take` here releases the borrow before
    // we later wait for the child.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(smt_lib.as_bytes());
        drop(stdin);
    }

    let start = std::time::Instant::now();
    let output = loop {
        match child.try_wait() {
            Ok(Some(_)) => break child.wait_with_output(),
            Ok(None) => {
                if start.elapsed() >= hard_timeout {
                    let _ = child.kill();
                    return SmtResult::Timeout;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return SmtResult::Unsupported(format!("z3 wait error: {}", e)),
        }
    };

    let output = match output {
        Ok(o) => o,
        Err(e) => return SmtResult::Unsupported(format!("z3 output error: {}", e)),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first = stdout.lines().next().unwrap_or("").trim();
    match first {
        "unsat" => SmtResult::Proven,
        "sat" => {
            // `(get-model)` output follows the `sat` line. Map Z3's
            // sanitized names back to source names.
            let rest: String = stdout.lines().skip(1).collect::<Vec<_>>().join(" ");
            let by_smt_name: std::collections::BTreeMap<String, (String, bv::Ty)> = env
                .iter()
                .map(|(n, t)| (smt_name(n), (n.clone(), *t)))
                .collect();
            let model = parse_model(&rest)
                .into_iter()
                .filter_map(|(k, raw)| {
                    let (name, ty) = by_smt_name.get(&k)?;
                    Some((name.clone(), bv::model_value(&raw, *ty)?))
                })
                .collect();
            SmtResult::Failed {
                reason: "Z3 found a counterexample — runtime check retained".to_string(),
                model,
            }
        }
        "unknown" => SmtResult::Timeout,
        other => SmtResult::Unsupported(format!("unexpected z3 output: {}", other)),
    }
}

#[derive(Debug)]
pub enum SmtResult {
    Proven,
    /// `sat`: `model` maps source names to the violating values, as
    /// JSON literals (`5`, `-3`, `true`).
    Failed {
        reason: String,
        model: std::collections::BTreeMap<String, String>,
    },
    Timeout,
    Unsupported(String),
    /// `sat`, but only because something the goal depends on (`result`)
    /// was left unconstrained. Treated like `Unsupported` downstream.
    Inconclusive(String),
}

/// When `result` was left unconstrained (the body isn't modelled yet), a
/// model only shows that *some* value breaks the clause, not that the
/// function can return it, so `sat` is inconclusive rather than a
/// counterexample.
fn qualify(result: SmtResult, result_free: bool) -> SmtResult {
    match result {
        SmtResult::Failed { .. } if result_free => SmtResult::Inconclusive(
            "the function body is not modelled yet (only single-expression bodies \
             are), so Z3 could not decide this; the runtime check stays"
                .to_string(),
        ),
        other => other,
    }
}

/// Parse the `(get-model)` response into `name -> value` pairs. Only
/// nullary `define-fun`s with Int or Bool values are kept. Values come
/// back as JSON literals: `(- 5)` becomes `-5`.
pub(crate) fn parse_model(text: &str) -> std::collections::BTreeMap<String, String> {
    #[derive(Debug)]
    enum Sx {
        Atom(String),
        List(Vec<Sx>),
    }
    fn parse(tokens: &[String], pos: &mut usize) -> Option<Sx> {
        let t = tokens.get(*pos)?;
        *pos += 1;
        if t == "(" {
            let mut items = Vec::new();
            while tokens.get(*pos).map(|t| t != ")").unwrap_or(false) {
                items.push(parse(tokens, pos)?);
            }
            *pos += 1; // consume ')'
            Some(Sx::List(items))
        } else {
            Some(Sx::Atom(t.clone()))
        }
    }
    fn value(sx: &Sx) -> Option<String> {
        match sx {
            Sx::Atom(a) if a == "true" || a == "false" => Some(a.clone()),
            // Bitvectors stay raw; the caller knows width and signedness.
            Sx::Atom(a) if a.starts_with("#x") || a.starts_with("#b") => Some(a.clone()),
            Sx::Atom(a) if a.chars().all(|c| c.is_ascii_digit()) => Some(a.clone()),
            Sx::List(items) => match items.as_slice() {
                [Sx::Atom(minus), Sx::Atom(n)]
                    if minus == "-" && n.chars().all(|c| c.is_ascii_digit()) =>
                {
                    Some(format!("-{}", n))
                }
                _ => None,
            },
            _ => None,
        }
    }

    let tokens: Vec<String> = text
        .replace('(', " ( ")
        .replace(')', " ) ")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut out = std::collections::BTreeMap::new();
    let mut pos = 0;
    let Some(Sx::List(defs)) = parse(&tokens, &mut pos) else {
        return out;
    };
    for d in defs {
        if let Sx::List(parts) = d
            && let [Sx::Atom(kw), Sx::Atom(name), Sx::List(args), _sort, val] = parts.as_slice()
            && kw == "define-fun"
            && args.is_empty()
            && let Some(v) = value(val)
        {
            out.insert(name.clone(), v);
        }
    }
    out
}

/// Produce the `QF_BV` script that asserts `not <obligation>` and asks
/// Z3 for a counterexample. `unsat` means none exists: the obligation
/// holds on every execution that reaches its check (see `bv` for the
/// trap-based no-overflow facts this relies on).
/// Also returns whether the goal mentions a `result` the body did not
/// determine, in which case `sat` is not a real counterexample.
fn encode_obligation(
    ob: &ContractObligation,
    budget_ms: u64,
    env: &bv::Env,
) -> Result<(String, bool), String> {
    let mut out = String::new();
    out.push_str(&format!("(set-option :timeout {})\n", budget_ms));
    out.push_str("(set-logic QF_BV)\n");
    for (name, ty) in env {
        out.push_str(&format!(
            "(declare-const {} {})\n",
            smt_name(name),
            bv::sort(*ty)
        ));
    }

    // @requires clauses checked on entry: they held and their signed
    // arithmetic did not overflow (it would have trapped). Clauses we
    // can't encode are skipped, which only weakens the proof.
    for a in &ob.assumptions {
        let mut enc = bv::Encoder::new(env);
        if let Ok(e) = enc.bool_expr(a) {
            out.push_str(&format!("(assert {})\n", bv::and_all(&enc.no_overflow, &e)));
        }
    }

    // `result` from a straight-line body: computing it did not overflow.
    let mut result_modelled = false;
    if let (Some(body), Some(bv::Ty::Int(t))) = (ob.body_result_expr.as_ref(), env.get("result")) {
        let mut enc = bv::Encoder::new(env);
        if let Ok(e) = enc.int_expr(body, *t) {
            out.push_str(&format!(
                "(assert {})\n",
                bv::and_all(&enc.no_overflow, &format!("(= result {})", e))
            ));
            result_modelled = true;
        }
    } else if let (Some(body), Some(bv::Ty::Bool)) =
        (ob.body_result_expr.as_ref(), env.get("result"))
    {
        let mut enc = bv::Encoder::new(env);
        if let Ok(e) = enc.bool_expr(body) {
            out.push_str(&format!(
                "(assert {})\n",
                bv::and_all(&enc.no_overflow, &format!("(= result {})", e))
            ));
            result_modelled = true;
        }
    }

    // The goal must hold *and* not overflow: removing its check removes
    // its overflow traps too.
    let mut enc = bv::Encoder::new(env);
    let goal = enc.bool_expr(&ob.expr)?;
    out.push_str(&format!(
        "(assert (not {}))\n",
        bv::and_all(&enc.no_overflow, &goal)
    ));
    out.push_str("(check-sat)\n");
    // Only answered after `sat`; after `unsat` Z3 prints an error line,
    // which is never read.
    out.push_str("(get-model)\n");
    let result_free = env.contains_key("result") && !result_modelled && mentions_result(&ob.expr);
    Ok((out, result_free))
}

fn mentions_result(e: &crate::ast::Expr) -> bool {
    use crate::ast::Expr;
    match e {
        Expr::Ident { name, .. } => name == "result",
        Expr::Binary { lhs, rhs, .. } => mentions_result(lhs) || mentions_result(rhs),
        Expr::Unary { operand, .. } => mentions_result(operand),
        Expr::Paren { inner, .. } => mentions_result(inner),
        _ => false,
    }
}

/// SMT-LIB identifiers can be most things, but we sanitize fastC
/// names to a conservative subset to avoid quoting headaches.
pub(crate) fn smt_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    out
}

#[allow(dead_code)]
pub(super) fn obligation_smt_for_test(ob: &ContractObligation, budget_ms: u64) -> Option<String> {
    if !expr_in_supported_subset(&ob.expr) {
        return None;
    }
    encode_obligation(ob, budget_ms, &build_env(ob)?)
        .ok()
        .map(|(s, _)| s)
}

// Helper exposed for testing the encoder without invoking Z3.
#[allow(dead_code)]
pub(super) fn _kind_helper(_k: ObligationKind) {}
