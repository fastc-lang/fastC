//! Termination: `@decreases`, `@terminates` and `require_termination`
//! (#294, RFC 0018).
//!
//! Without them every proof is about partial correctness: a function
//! that loops forever never violates its `@ensures`. This module holds
//! the verdict on each function (whether it is proven to terminate, and
//! on what that rests), the gates that turn the verdicts into build
//! errors, and their reports. The obligations themselves are generated
//! and proven in `discharge/termination.rs`; their verification
//! conditions are in `vir/vc.rs`.
//!
//! A function is **proven to terminate** when:
//!
//! - every loop it runs has a measure that is proven: its `@decreases`
//!   (bounded below and decreasing at every back edge), the gap its
//!   condition gives (`i < n` with `i` moving up and `n` fixed), or the
//!   counted-loop rule (no solver needed);
//! - if it is in a cycle of direct calls (recursion, mutual recursion), it
//!   has a `@decreases` over its parameters, bounded below on entry, and
//!   every call into the cycle makes that measure smaller;
//! - it calls nothing through a function pointer;
//! - every fastC function it calls is proven to terminate too;
//! - it runs at V1 or above, if it has `@requires` (the proofs assume
//!   them on entry, and V0 does not check them).
//!
//! `extern` (C) functions are assumed to return: each one reached is
//! listed in the verdict (`ffi: name`) and in the assumptions ledger.
//! A proof of termination does not bound the stack: deep recursion can
//! still overflow it (listed as `stack` for `@panics(never)`).

use std::collections::BTreeMap;

use crate::ast::Span;
use crate::diag::CompileError;
use crate::verify::VerifyLevel;

/// Why a function is not proven to terminate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    /// `loop`, `recursion`, `indirect_call`, `callee` or `level`.
    pub kind: &'static str,
    /// The unproven obligation, when there is one.
    pub id: Option<String>,
    /// The loop, the call or the callee.
    pub goal: String,
    /// Why, in a sentence.
    pub detail: String,
    pub span: Span,
}

impl Blocker {
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "kind": self.kind,
            "goal": self.goal,
            "detail": self.detail,
        });
        if let Some(id) = &self.id {
            v["id"] = id.clone().into();
        }
        v
    }

    /// `loop `while (i < n)`: the loop has no @decreases ...`.
    pub fn describe(&self) -> String {
        let mut s = String::new();
        if let Some(id) = &self.id {
            s.push_str(id);
            s.push(' ');
        }
        s.push_str(&format!("{} `{}`: {}", self.kind, self.goal, self.detail));
        s
    }
}

/// The termination verdict on one function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnTermination {
    /// Mangled name (`mod__fn`).
    pub function: String,
    pub span: Span,
    /// User code (not the prelude): its obligations are reported.
    pub user: bool,
    /// Declared `@terminates`.
    pub claimed: bool,
    /// Every loop and recursive call is proven, and so is every callee.
    pub proven: bool,
    /// What stops the proof.
    pub blocking: Vec<Blocker>,
    /// What the verdict takes on trust: `ffi: name` for each C function
    /// it reaches, which is assumed to return.
    pub assumes: Vec<String>,
    /// Loops in its body, and how many are proven to end.
    pub loops: usize,
    pub loops_proven: usize,
    /// In a cycle of direct calls.
    pub recursive: bool,
    /// Its effective verification level.
    pub level: VerifyLevel,
    /// A test function (#190), which a build removes.
    pub is_test: bool,
    /// A prelude function whose `@terminates` is trusted rather than
    /// proven (its loops or recursion are beyond the rules).
    pub trusted: bool,
}

impl FnTermination {
    /// Does anything in the function itself need a termination argument
    /// (a loop, or recursion)? Straight-line code that calls only
    /// terminating functions needs none.
    pub fn has_own_obligations(&self) -> bool {
        self.loops > 0 || self.recursive
    }

    /// `proven` or `not_proven`.
    pub fn status(&self) -> &'static str {
        if self.proven { "proven" } else { "not_proven" }
    }

    /// `{"function", "status", "claimed", "loops", "loops_proven",
    /// "recursive", "blocking", "assumes"}`.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "function": self.function,
            "status": self.status(),
            "claimed": self.claimed,
            "loops": self.loops,
            "loops_proven": self.loops_proven,
            "recursive": self.recursive,
            "blocking": self.blocking.iter().map(Blocker::to_json).collect::<Vec<_>>(),
            "assumes": self.assumes,
        })
    }

    /// One line for people: `proven to terminate (assumes ffi: puts)`, or
    /// `not proven to terminate: loop ...`.
    pub fn summary(&self) -> String {
        if self.proven {
            if self.assumes.is_empty() {
                "proven to terminate".to_string()
            } else {
                format!("proven to terminate (assumes {})", self.assumes.join(", "))
            }
        } else {
            match self.blocking.first() {
                Some(b) => format!("not proven to terminate: {}", b.describe()),
                None => "not proven to terminate".to_string(),
            }
        }
    }
}

/// The user functions' verdicts, as reported (`termination.functions` in
/// `discharge.json`): those with loops or recursion, those that claim
/// `@terminates`, and those a callee keeps from being proven.
pub fn reported(verdicts: &[FnTermination]) -> impl Iterator<Item = &FnTermination> {
    verdicts
        .iter()
        .filter(|v| v.user && (v.has_own_obligations() || v.claimed || !v.proven))
}

/// `(proven, total)` over the user functions that have loops or
/// recursion of their own, and `(proven, total)` over all user functions.
pub fn counts(verdicts: &[FnTermination]) -> ((usize, usize), (usize, usize)) {
    let user: Vec<&FnTermination> = verdicts.iter().filter(|v| v.user).collect();
    let own: Vec<&&FnTermination> = user.iter().filter(|v| v.has_own_obligations()).collect();
    (
        (own.iter().filter(|v| v.proven).count(), own.len()),
        (user.iter().filter(|v| v.proven).count(), user.len()),
    )
}

/// `(proven by the rules, trusted @terminates, total)` over the library
/// (prelude) functions with loops or recursion of their own.
pub fn library_counts(verdicts: &[FnTermination]) -> (usize, usize, usize) {
    let lib: Vec<&FnTermination> = verdicts
        .iter()
        .filter(|v| !v.user && v.has_own_obligations())
        .collect();
    let trusted = lib.iter().filter(|v| v.proven && v.trusted).count();
    let proven = lib.iter().filter(|v| v.proven).count() - trusted;
    (proven, trusted, lib.len())
}

/// The verdict on `function` (mangled), if there is one.
pub fn verdict<'a>(verdicts: &'a [FnTermination], function: &str) -> Option<&'a FnTermination> {
    verdicts.iter().find(|v| v.function == function)
}

/// The `termination` object of `discharge.json`.
pub fn to_json(
    obligations: &[crate::discharge::ContractObligation],
    verdicts: &[FnTermination],
) -> serde_json::Value {
    let ((own_proven, own_total), (all_proven, all_total)) = counts(verdicts);
    let obs: Vec<serde_json::Value> = obligations
        .iter()
        .map(|o| {
            use crate::discharge::Status;
            let (status, tier, reason) = match &o.status {
                Status::Proven { tier } => ("proven", tier.as_str(), String::new()),
                Status::Runtime { reason } => ("not_proven", "", reason.clone()),
                Status::Unknown { reason, .. } => ("unknown", "", reason.clone()),
                Status::Disproved { reason, .. } => ("disproved", "", reason.clone()),
            };
            let mut v = serde_json::json!({
                "id": o.id,
                "function": o.function,
                "kind": o.kind.as_str(),
                "status": status,
                "level": o.level.to_string(),
                "goal": crate::fmt::expr_to_source(&o.expr),
            });
            if !tier.is_empty() {
                v["tier"] = tier.into();
            }
            if let Some(d) = &o.detail {
                v["detail"] = d.clone().into();
            }
            if !reason.is_empty() {
                v["reason"] = reason.into();
            }
            if let Status::Disproved { model, .. } = &o.status {
                v["counterexample"] = serde_json::Value::Object(
                    model
                        .iter()
                        .map(|(k, val)| {
                            (
                                k.clone(),
                                serde_json::from_str(val).unwrap_or_else(|_| val.clone().into()),
                            )
                        })
                        .collect(),
                );
            }
            v
        })
        .collect();
    let (lib_proven, lib_trusted, lib_total) = library_counts(verdicts);
    serde_json::json!({
        "functions_with_loops_or_recursion": {"proven": own_proven, "total": own_total},
        "library_functions_with_loops_or_recursion": {
            "proven": lib_proven,
            "trusted": lib_trusted,
            "total": lib_total,
        },
        "functions": {"proven": all_proven, "total": all_total},
        "obligations": obs,
        "verdicts": reported(verdicts).map(FnTermination::to_json).collect::<Vec<_>>(),
    })
}

fn display(mangled: &str) -> String {
    crate::prove::display_name(mangled)
}

fn clamp(span: &Span, source: &str) -> Span {
    if span.end <= source.len() && span.start <= span.end {
        span.clone()
    } else {
        0..0
    }
}

fn hint(b: &Blocker) -> &'static str {
    match b.kind {
        "loop" => {
            "add `@decreases(e)` before the loop, with `e` an integer that is non-negative and \
             gets smaller every iteration (`@decreases(n - i)`), or write it as a counted loop \
             `while (i < n) { ...; i = i + 1; }`"
        }
        "recursion" => {
            "add `@decreases(e)` to every function of the recursive cycle, over its \
             parameters, so each call makes it smaller (`@decreases(n)` with a call `f(n - 1)`)"
        }
        "indirect_call" => "call the function directly; a call through a pointer can't be checked",
        "callee" => "make the callee's termination proven first (its own errors say how)",
        "level" => "build this function at V1 or above, so its @requires are checked",
        _ => "see `fastc prove` for the obligations",
    }
}

/// One diagnostic per blocker of each unproven `@terminates` claim, at
/// any level. `Ok` when every claim holds.
pub fn gate(verdicts: &[FnTermination], source: &str) -> Result<(), CompileError> {
    let mut errors = Vec::new();
    for v in verdicts.iter().filter(|v| v.claimed && !v.proven) {
        for b in &v.blocking {
            errors.push(CompileError::verification(
                format!(
                    "`{}` is @terminates, but its termination is not proven: {}",
                    display(&v.function),
                    b.describe()
                ),
                clamp(&b.span, source),
                source,
                hint(b),
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::multiple(errors))
    }
}

/// `[verification] require_termination` (#294): every user function that
/// runs at V3 must be proven to terminate. One diagnostic per blocker.
pub fn require_gate(verdicts: &[FnTermination], source: &str) -> Vec<CompileError> {
    let mut errors = Vec::new();
    for v in verdicts
        .iter()
        .filter(|v| v.user && !v.proven && v.level == VerifyLevel::V3)
    {
        for b in &v.blocking {
            errors.push(CompileError::verification(
                format!(
                    "termination not proven at V3 (require_termination): `{}`: {}",
                    display(&v.function),
                    b.describe()
                ),
                clamp(&b.span, source),
                source,
                hint(b),
            ));
        }
    }
    errors
}

/// Does a user function of `file` claim `@terminates` (the prelude's
/// trusted claims don't count)? Such a claim is decided by proofs at
/// every level, so it switches the SMT tier on.
pub fn claimed(file: &crate::ast::File) -> bool {
    fn walk(items: &[crate::ast::Item]) -> bool {
        items.iter().any(|item| match item {
            crate::ast::Item::Fn(f) => {
                f.claims_termination() && f.span.start < crate::diag::files::PRELUDE_BASE
            }
            crate::ast::Item::Mod(m) => m.body.as_deref().is_some_and(walk),
            _ => false,
        })
    }
    walk(&file.items)
}

/// Text for `fastc prove`: one line per reported function.
pub fn render_text(verdicts: &[FnTermination]) -> String {
    let rows: Vec<&FnTermination> = reported(verdicts).collect();
    if rows.is_empty() {
        return String::new();
    }
    let ((own_p, own_t), _) = counts(verdicts);
    let mut out = format!(
        "Termination: {}/{} function(s) with loops or recursion proven to terminate\n",
        own_p, own_t
    );
    let mut by_name: BTreeMap<String, &FnTermination> = BTreeMap::new();
    for v in rows {
        by_name.insert(display(&v.function), v);
    }
    for (name, v) in by_name {
        let claim = if v.claimed { " (@terminates)" } else { "" };
        out.push_str(&format!("  {}{}: {}\n", name, claim, v.summary()));
    }
    out
}
