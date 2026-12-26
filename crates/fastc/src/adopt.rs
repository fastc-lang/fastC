//! V3 adoption (#285): suggestions that are proven before they are
//! offered, and `fastc fix --v3`.
//!
//! For each obligation that blocks V3 (an unproven safety check, call
//! site, `@ensures` or `@invariant`), a few candidate annotations are built
//! from the source:
//!
//! - **`@invariant`** for the loop around it: bounds of the loop index
//!   (`i <= n` for a `for` / `while` over `i < n`, `i >= start`),
//!   counters bounded by it (`count <= i` for a `count` that only grows by
//!   one, through a cast when their types differ), and accumulators of
//!   literals or narrower values bounded by the index times the terms'
//!   range (#285);
//! - **`@ensures`** for a function whose result the check reads: the exact
//!   result of a loop-free, call-free body (`result == (value * 2)`, one
//!   implication per return path; for an `opt` / `res`, its variant and
//!   `unwrap_or(result, 0)`);
//! - **`@requires`** for a function with no contract at all: exactly the
//!   condition under which the check does not fire, over the parameters
//!   (`(cast(i64, a) + cast(i64, b)) <= 2147483647 && ...`, or the callee's
//!   precondition with the arguments substituted; a payload an `if let`
//!   binds is `unwrap_or(o, 0)`). Its body would trap on
//!   exactly the inputs the clause rejects, so no input that used to run
//!   now fails; callers are held to it at their call sites.
//!
//! A candidate is **offered only once Z3 has checked it**: the program with
//! it added is proven again, and the candidate is kept only if the set of
//! obligations blocking V3 strictly shrinks and nothing new blocks (the
//! clause itself, a call site it creates, anything that was proven). It
//! never changes or removes a clause, never adds a `@requires` to a
//! function that has a contract or implements a spec, and never touches a
//! test or `main`: it never weakens an existing contract or spec.
//!
//! `fastc fix --v3` applies accepted candidates one at a time, proving the
//! program again after each, until none helps; `fastc prove` / `fastc
//! verify` at V3 list the candidates that each unblock something on their
//! own (`suggestions`), and so do the MCP tools and the language server's
//! code actions.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::P10Config;
use crate::ast::{BinOp, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Span, Stmt};
use crate::diag::CompileError;
use crate::discharge::suggest;
use crate::discharge::{ContractObligation, DischargeConfig, DischargeReport, ObligationKind};
use crate::verify::{VerifyLevel, VerifyPolicy};

/// What kind of clause a suggestion adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SuggestionKind {
    /// A loop `@invariant`, above the `while` / `for`.
    Invariant,
    /// An `@ensures`, above the function.
    Ensures,
    /// A `@requires`, above the function (contract-less functions only).
    Requires,
}

impl SuggestionKind {
    /// `invariant`, `ensures` or `requires`.
    pub fn as_str(self) -> &'static str {
        match self {
            SuggestionKind::Invariant => "invariant",
            SuggestionKind::Ensures => "ensures",
            SuggestionKind::Requires => "requires",
        }
    }
}

/// A clause (or a few, for a loop) to add, checked by Z3 against the
/// program it was computed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The function the clauses go into (mangled, `mod__name`).
    pub function: String,
    pub kind: SuggestionKind,
    /// The clause expressions, as fastC source.
    pub clauses: Vec<String>,
    /// Byte offset of the line the clauses go before.
    pub offset: usize,
    /// That line, 1-based.
    pub line: usize,
    /// The indentation of that line, repeated on each inserted line.
    pub indent: String,
    /// The obligations that stop blocking V3 once it is added (IDs, or
    /// `residual_trap` labels).
    pub unblocks: Vec<String>,
}

impl Suggestion {
    /// The lines inserted, e.g. `    @invariant(i <= n)\n`.
    pub fn text(&self) -> String {
        self.clauses
            .iter()
            .map(|c| format!("{}@{}({})\n", self.indent, self.kind.as_str(), c))
            .collect()
    }

    /// For the JSON reports.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "function": crate::prove::display_name(&self.function),
            "kind": self.kind.as_str(),
            "clauses": self.clauses,
            "line": self.line,
            "insert": self.text(),
            "unblocks": self.unblocks,
            "proven": true,
        })
    }

    fn key(&self) -> (String, SuggestionKind, Vec<String>) {
        (self.function.clone(), self.kind, self.clauses.clone())
    }
}

/// `source` with every suggestion inserted (from the back, so offsets
/// stay valid).
pub fn apply(source: &str, suggestions: &[Suggestion]) -> String {
    let mut sorted: Vec<&Suggestion> = suggestions.iter().collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.offset));
    let mut out = source.to_string();
    for s in sorted {
        if let Some(rest) = source.get(s.offset..) {
            let text = s.text();
            // Follow the line being annotated, or its predecessor at EOF.
            let crlf = rest.split_once('\n').map_or_else(
                || source[..s.offset].ends_with("\r\n"),
                |(line, _)| line.ends_with('\r'),
            );
            if crlf {
                out.insert_str(s.offset, &text.replace('\n', "\r\n"));
            } else {
                out.insert_str(s.offset, &text);
            }
        }
    }
    out
}

/// The obligations blocking V3 in `report`, by a key that survives edits
/// elsewhere in the file (owner, kind and goal), with the ID to report.
pub fn blocking(report: &DischargeReport, policy: &VerifyPolicy) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for o in crate::verify::blocking_at(report, VerifyLevel::V3, policy) {
        out.insert(
            format!(
                "{}|{}|{}",
                crate::verify::owner(o),
                o.kind.as_str(),
                crate::fmt::expr_to_source(&o.expr)
            ),
            o.id.clone(),
        );
    }
    for r in crate::verify::blocking_residual(report, VerifyLevel::V3, policy) {
        out.insert(
            format!("{}|residual_trap|{}", r.function, r.reason),
            format!(
                "residual_trap in {}",
                crate::prove::display_name(&r.function)
            ),
        );
    }
    out
}

/// How a suggestion run is bounded.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Candidates proven, at most (each is one proof of the program).
    pub trials: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { trials: 12 }
    }
}

/// Prove `source` at V3 with `cfg`: the report and what blocks V3, or
/// `None` when it does not compile.
fn evaluate(
    source: &str,
    filename: &str,
    cfg: &DischargeConfig,
    policy: &VerifyPolicy,
) -> Option<(DischargeReport, BTreeMap<String, String>)> {
    let (_c, _h, report) =
        crate::compile_with_policy(source, filename, P10Config::standard(), cfg, policy).ok()?;
    let b = blocking(&report, policy);
    Some((report, b))
}

/// The V3 policy of a build at `policy` (its `allow_*` settings kept).
fn at_v3(policy: &VerifyPolicy) -> VerifyPolicy {
    VerifyPolicy {
        level: VerifyLevel::V3,
        ..*policy
    }
}

/// Did `after` strictly improve on `before`: fewer blocking obligations,
/// and none that did not block before?
fn improves(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> bool {
    after.len() < before.len() && after.keys().all(|k| before.contains_key(k))
}

/// The candidates for `report` (computed for `source`) that each unblock
/// something when added on their own, checked by proving the program with
/// each. At most `limits.trials` candidates are proven.
pub fn suggest(
    source: &str,
    filename: &str,
    report: &DischargeReport,
    cfg: &DischargeConfig,
    policy: &VerifyPolicy,
    limits: Limits,
) -> Vec<Suggestion> {
    let policy = at_v3(policy);
    let before = blocking(report, &policy);
    if before.is_empty() {
        return Vec::new();
    }
    let Ok(file) = crate::parse(source, filename) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let had = contracted(&file);
    for mut cand in candidates(source, &file, report, &policy, &had)
        .into_iter()
        .take(limits.trials)
    {
        let edited = apply(source, std::slice::from_ref(&cand));
        if let Some((_, after)) = evaluate(&edited, filename, cfg, &policy)
            && improves(&before, &after)
        {
            cand.unblocks = before
                .iter()
                .filter(|(k, _)| !after.contains_key(*k))
                .map(|(_, id)| id.clone())
                .collect();
            out.push(cand);
        }
    }
    out
}

/// What `fastc fix --v3` did.
#[derive(Debug, Clone)]
pub struct FixOutcome {
    /// Full V3 verdicts, including failures outside the clause search.
    pub before: serde_json::Value,
    /// Verdict of the proposed source, even for a dry run.
    pub after: serde_json::Value,
    /// The source with every accepted suggestion added.
    pub source: String,
    /// The suggestions added, in order; offsets refer to the source as it
    /// was when each was added.
    pub applied: Vec<Suggestion>,
    /// Obligations blocking V3 before and after.
    pub blocking_before: usize,
    pub blocking_after: usize,
    /// Candidates proven.
    pub trials: usize,
}

/// `fastc fix --v3`: add proven suggestions one at a time, proving the
/// program again after each, until none helps or `limits.trials`
/// candidates were tried. `Err` when `source` does not compile.
pub fn fix_v3(
    source: &str,
    filename: &str,
    cfg: &DischargeConfig,
    policy: &VerifyPolicy,
    limits: Limits,
) -> Result<FixOutcome, CompileError> {
    let policy = at_v3(policy);
    let (_c, _h, report) =
        crate::compile_with_policy(source, filename, P10Config::standard(), cfg, &policy)?;
    // Whether a function had a contract is decided on the input: clauses
    // this run adds don't make it one that can't take a `@requires`.
    let had = crate::parse(source, filename)
        .map(|f| contracted(&f))
        .unwrap_or_default();
    let mut base = blocking(&report, &policy);
    let verdict = |report: &DischargeReport| {
        crate::verify::verdict_json(report, VerifyLevel::V3, "argument", &policy)
    };
    let before = verdict(&report);
    let mut report = report;
    let blocking_before = base.len();
    let mut src = source.to_string();
    let mut applied = Vec::new();
    let mut trials = 0;
    // Rejected against the current source; cleared after each accepted
    // one, since what helps can change once the program changed.
    let mut rejected: HashSet<(String, SuggestionKind, Vec<String>)> = HashSet::new();
    'rounds: while !base.is_empty() && trials < limits.trials {
        let Ok(file) = crate::parse(&src, filename) else {
            break;
        };
        let cands: Vec<Suggestion> = candidates(&src, &file, &report, &policy, &had)
            .into_iter()
            .filter(|c| !rejected.contains(&c.key()))
            .collect();
        for mut cand in cands {
            if trials >= limits.trials {
                break 'rounds;
            }
            trials += 1;
            let edited = apply(&src, std::slice::from_ref(&cand));
            match evaluate(&edited, filename, cfg, &policy) {
                Some((r, after)) if improves(&base, &after) => {
                    cand.unblocks = base
                        .iter()
                        .filter(|(k, _)| !after.contains_key(*k))
                        .map(|(_, id)| id.clone())
                        .collect();
                    applied.push(cand);
                    src = edited;
                    base = after;
                    report = r;
                    rejected.clear();
                    continue 'rounds;
                }
                _ => {
                    rejected.insert(cand.key());
                }
            }
        }
        break;
    }
    Ok(FixOutcome {
        before,
        after: verdict(&report),
        source: src,
        applied,
        blocking_before,
        blocking_after: base.len(),
        trials,
    })
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

/// Every function of `file` with its mangled name (`mod__name`), inline
/// module bodies included.
fn functions(file: &File) -> Vec<(String, &FnDecl)> {
    fn walk<'a>(items: &'a [Item], path: &mut Vec<String>, out: &mut Vec<(String, &'a FnDecl)>) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    let name = if path.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{}__{}", path.join("__"), f.name)
                    };
                    out.push((name, f));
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
    let mut out = Vec::new();
    walk(&file.items, &mut Vec::new(), &mut out);
    out
}

/// The functions of `file` that have a contract (a `@requires`, an
/// `@ensures` or an `@implements`), by mangled name.
pub fn contracted(file: &File) -> HashSet<String> {
    functions(file)
        .into_iter()
        .filter(|(_, f)| !f.requires.is_empty() || !f.ensures.is_empty() || f.implements.is_some())
        .map(|(n, _)| n)
        .collect()
}

/// May a `@requires` be added to `f` (mangled `name`)? Only to a plain
/// function that had no contract before any suggestion was added
/// (`contracted`, so no existing contract is weakened), not bound to a
/// spec, not a test, not `main`, not generic, not synthesized.
fn requires_allowed(f: &FnDecl, name: &str, contracted: &HashSet<String>) -> bool {
    !contracted.contains(name)
        && f.implements.is_none()
        && !f.is_test
        && f.name != "main"
        && !f.name.starts_with("__")
        && f.generics.is_empty()
}

/// May an `@ensures` be added to `f`? Adding one only strengthens a
/// contract; not for tests, `main` or generic functions.
fn ensures_allowed(f: &FnDecl) -> bool {
    !f.is_test && f.name != "main" && !f.name.starts_with("__") && f.generics.is_empty()
}

/// Every candidate for the obligations blocking V3 in `report`, without
/// duplicates, loops first, then results, then preconditions.
fn candidates(
    source: &str,
    file: &File,
    report: &DischargeReport,
    policy: &VerifyPolicy,
    contracted: &HashSet<String>,
) -> Vec<Suggestion> {
    let fns = functions(file);
    let by_name: HashMap<&str, &FnDecl> = fns.iter().map(|(n, f)| (n.as_str(), *f)).collect();
    let mut out: Vec<Suggestion> = Vec::new();
    let mut seen: HashSet<(String, SuggestionKind, Vec<String>)> = HashSet::new();
    let mut push = |s: Option<Suggestion>, out: &mut Vec<Suggestion>| {
        if let Some(s) = s
            && seen.insert(s.key())
        {
            out.push(s);
        }
    };
    let blocking = crate::verify::blocking_at(report, VerifyLevel::V3, policy);
    for o in &blocking {
        let owner = crate::verify::owner(o).replace("::", "__");
        let Some(f) = by_name.get(owner.as_str()).copied() else {
            continue;
        };
        // Loops around the site (or, for a loop's own clauses, the loop).
        for l in loops_containing(&f.body.stmts, &o.span) {
            for s in loop_candidates(source, &owner, l, f) {
                push(Some(s), &mut out);
            }
        }
    }
    for o in &blocking {
        let owner = crate::verify::owner(o).replace("::", "__");
        let Some(f) = by_name.get(owner.as_str()).copied() else {
            continue;
        };
        // Results of user functions the site reads.
        for callee in called_functions(f, &o.span) {
            let callee = callee.replace("::", "__");
            if let Some(g) = by_name.get(callee.as_str()).copied()
                && ensures_allowed(g)
            {
                push(exact_ensures(source, &callee, g), &mut out);
            }
        }
    }
    for o in &blocking {
        let owner = crate::verify::owner(o).replace("::", "__");
        let Some(f) = by_name.get(owner.as_str()).copied() else {
            continue;
        };
        if requires_allowed(f, &owner, contracted) {
            push(exact_requires(source, &owner, f, o), &mut out);
        }
    }
    out
}

/// The byte offset where the line containing `at` starts, and that line's
/// indentation.
fn line_start(source: &str, at: usize) -> (usize, String) {
    let at = at.min(source.len());
    let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = source[start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    (start, indent)
}

fn line_number(source: &str, offset: usize) -> usize {
    source[..offset.min(source.len())].matches('\n').count() + 1
}

/// Where a clause of `f` goes: the start of its `fn` line.
fn fn_line(source: &str, f: &FnDecl) -> Option<(usize, String)> {
    let from = f.span.start.min(source.len());
    let end = f.span.end.min(source.len()).max(from);
    let text = &source[from..end];
    let mut search = 0;
    while let Some(i) = text[search..].find("fn ") {
        let at = search + i;
        let before_ok = at == 0
            || !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let rest = text[at + 3..].trim_start();
        if before_ok
            && rest.starts_with(f.name.as_str())
            && !rest[f.name.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            return Some(line_start(source, from + at));
        }
        search = at + 3;
    }
    None
}

/// Where an `@invariant` of the loop at `span` goes: the start of its
/// `while` / `for` line, after any invariants it already has.
fn loop_line(source: &str, span: &Span) -> Option<(usize, String)> {
    let mut at = span.start.min(source.len());
    loop {
        let (start, indent) = line_start(source, at);
        let line_end = source[start..]
            .find('\n')
            .map_or(source.len(), |i| start + i);
        let line = source[start..line_end].trim_start();
        if line.starts_with("while") || line.starts_with("for") {
            return Some((start, indent));
        }
        if !line.starts_with("@invariant") || line_end >= source.len() || line_end >= span.end {
            return None;
        }
        at = line_end + 1;
    }
}

fn suggestion_at(
    source: &str,
    function: &str,
    kind: SuggestionKind,
    clauses: Vec<String>,
    place: (usize, String),
) -> Suggestion {
    Suggestion {
        function: function.to_string(),
        kind,
        clauses,
        offset: place.0,
        line: line_number(source, place.0),
        indent: place.1,
        unblocks: Vec::new(),
    }
}

fn contains(outer: &Span, inner: &Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn stmt_span(s: &Stmt) -> Option<Span> {
    match s {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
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
        | Stmt::Unsafe { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::GhostLet { span, .. } => Some(span.clone()),
        Stmt::Block(b) => Some(b.span.clone()),
    }
}

/// The loops (innermost last) whose span contains `site`.
fn loops_containing<'a>(stmts: &'a [Stmt], site: &Span) -> Vec<&'a Stmt> {
    let mut out = Vec::new();
    fn walk<'a>(stmts: &'a [Stmt], site: &Span, out: &mut Vec<&'a Stmt>) {
        for s in stmts {
            let Some(span) = stmt_span(s) else { continue };
            if !contains(&span, site) {
                continue;
            }
            match s {
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    out.push(s);
                    walk(&body.stmts, site, out);
                }
                Stmt::If {
                    then_block,
                    else_block,
                    ..
                } => {
                    walk(&then_block.stmts, site, out);
                    match else_block {
                        Some(ElseBranch::Else(b)) => walk(&b.stmts, site, out),
                        Some(ElseBranch::ElseIf(s)) => walk(std::slice::from_ref(s), site, out),
                        None => {}
                    }
                }
                Stmt::Block(b) | Stmt::Unsafe { body: b, .. } | Stmt::Defer { body: b, .. } => {
                    walk(&b.stmts, site, out)
                }
                Stmt::IfLet {
                    then_block,
                    else_block,
                    ..
                } => {
                    walk(&then_block.stmts, site, out);
                    if let Some(b) = else_block {
                        walk(&b.stmts, site, out);
                    }
                }
                Stmt::Match { arms, .. } => {
                    for arm in arms {
                        walk(&arm.body.stmts, site, out);
                    }
                }
                _ => {}
            }
        }
    }
    walk(stmts, site, &mut out);
    out
}

fn ident(e: &Expr) -> Option<&str> {
    match e {
        Expr::Ident { name, .. } => Some(name),
        Expr::Paren { inner, .. } => ident(inner),
        _ => None,
    }
}

fn int_lit(e: &Expr) -> Option<i128> {
    match e {
        Expr::IntLit { value, .. } => Some(*value),
        Expr::Paren { inner, .. } => int_lit(inner),
        Expr::Cast { expr, .. } => int_lit(expr),
        Expr::Unary {
            op: crate::ast::UnaryOp::Neg,
            operand,
            ..
        } => int_lit(operand).map(|v| -v),
        _ => None,
    }
}

/// `x = x + 1` (also written `x += 1`): the name, else `None`.
fn increment(s: &Stmt) -> Option<&str> {
    let Stmt::Assign { lhs, rhs, .. } = s else {
        return None;
    };
    let x = ident(lhs)?;
    let Expr::Binary {
        op: BinOp::Add,
        lhs: a,
        rhs: b,
        ..
    } = strip(rhs)
    else {
        return None;
    };
    (ident(a) == Some(x) && int_lit(b) == Some(1)).then_some(x)
}

fn strip(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip(inner),
        other => other,
    }
}

/// Every assignment in `stmts` (nested blocks included), as (name, stmt).
fn assignments<'a>(stmts: &'a [Stmt], out: &mut Vec<(String, &'a Stmt)>) {
    for s in stmts {
        match s {
            Stmt::Assign { lhs, .. } => {
                if let Some(x) = ident(lhs) {
                    out.push((x.to_string(), s));
                }
            }
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                assignments(&then_block.stmts, out);
                match else_block {
                    Some(ElseBranch::Else(b)) => assignments(&b.stmts, out),
                    Some(ElseBranch::ElseIf(s)) => assignments(std::slice::from_ref(s), out),
                    None => {}
                }
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                assignments(&body.stmts, out)
            }
            Stmt::IfLet {
                then_block,
                else_block,
                ..
            } => {
                assignments(&then_block.stmts, out);
                if let Some(b) = else_block {
                    assignments(&b.stmts, out);
                }
            }
            Stmt::Unsafe { body, .. } | Stmt::Defer { body, .. } => assignments(&body.stmts, out),
            Stmt::Switch { cases, default, .. } => {
                for c in cases {
                    assignments(&c.stmts, out);
                }
                if let Some(d) = default {
                    assignments(d, out);
                }
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    assignments(&arm.body.stmts, out);
                }
            }
            _ => {}
        }
    }
}

/// The initial value of `name` in the statements before the loop `l` in
/// `f`'s body: the last `let name = <literal>` (or assignment) before it,
/// at the loop's level or above.
fn init_before(f: &FnDecl, l: &Stmt, name: &str) -> Option<i128> {
    let target = stmt_span(l)?;
    fn walk(stmts: &[Stmt], target: &Span, name: &str, found: &mut Option<i128>) -> bool {
        for s in stmts {
            let Some(span) = stmt_span(s) else { continue };
            if span == *target {
                return true;
            }
            if contains(&span, target) {
                let inner: Vec<&[Stmt]> = match s {
                    Stmt::If {
                        then_block,
                        else_block,
                        ..
                    } => {
                        let mut v = vec![then_block.stmts.as_slice()];
                        if let Some(ElseBranch::Else(b)) = else_block {
                            v.push(b.stmts.as_slice());
                        }
                        v
                    }
                    Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                        vec![body.stmts.as_slice()]
                    }
                    _ => Vec::new(),
                };
                return inner.into_iter().any(|b| walk(b, target, name, found));
            }
            match s {
                Stmt::Let { name: n, init, .. } if n == name => *found = int_lit(init),
                Stmt::Assign { lhs, rhs, .. } if ident(lhs) == Some(name) => *found = int_lit(rhs),
                _ => {
                    let mut a = Vec::new();
                    assignments(std::slice::from_ref(s), &mut a);
                    if a.iter().any(|(n, _)| n == name) {
                        *found = None;
                    }
                }
            }
        }
        false
    }
    let mut found = None;
    walk(&f.body.stmts, &target, name, &mut found).then_some(())?;
    found
}

/// The declared type of the parameter or local `name` of `f` (the first
/// one, if the name is declared more than once), when written.
fn local_ty(f: &FnDecl, name: &str) -> Option<crate::ast::TypeExpr> {
    if let Some(p) = f.params.iter().find(|p| p.name == name) {
        return Some(p.ty.clone());
    }
    let mut found = None;
    crate::vir::lower::for_each_stmt_in_block(&f.body, &mut |s| {
        if found.is_some() {
            return;
        }
        match s {
            Stmt::Let { name: n, ty, .. } if n == name => found = Some(ty.clone()),
            Stmt::For {
                init: Some(ForInit::Let { name: n, ty, .. }),
                ..
            } if n == name => found = Some(ty.clone()),
            _ => {}
        }
    });
    found.filter(|t| !matches!(t, crate::ast::TypeExpr::Infer))
}

/// `i32`, `usize`, ... for an integer type.
fn int_name(ty: &crate::ast::TypeExpr) -> Option<&'static str> {
    use crate::ast::PrimitiveType as P;
    let crate::ast::TypeExpr::Primitive(p) = ty else {
        return None;
    };
    Some(match p {
        P::I8 => "i8",
        P::I16 => "i16",
        P::I32 => "i32",
        P::I64 => "i64",
        P::U8 => "u8",
        P::U16 => "u16",
        P::U32 => "u32",
        P::U64 => "u64",
        P::Usize => "usize",
        _ => return None,
    })
}

/// The range of the term `t` of `acc = acc + t` (#285): a literal, or a
/// value of an integer type narrower than `acc`'s cast to it (`cast(i64,
/// x)` for an `i32` `x`, which the declared type of a local or the element
/// type of `at(s, i)` / `vec::get(v, i)` says).
fn accumulated(st: &Stmt, acc: &str, f: &FnDecl) -> Option<(i128, i128)> {
    let Stmt::Assign { lhs, rhs, .. } = st else {
        return None;
    };
    if ident(lhs) != Some(acc) {
        return None;
    }
    let Expr::Binary {
        op: BinOp::Add,
        lhs: a,
        rhs: t,
        ..
    } = strip(rhs)
    else {
        return None;
    };
    if ident(a) != Some(acc) {
        return None;
    }
    if let Some(c) = int_lit(t) {
        return Some((c, c));
    }
    let Expr::Cast { ty, expr, .. } = strip(t) else {
        return None;
    };
    let to = signed_range(int_name(ty)?)?;
    let from = match strip(expr) {
        Expr::Ident { name, .. } => {
            local_ty(f, name).and_then(|t| int_name(&t).map(str::to_string))
        }
        // An element of a slice or vector parameter or local.
        Expr::At { base, .. } => elem_ty(f, base),
        Expr::Call { callee, args, .. }
            if callee_name(callee).is_some_and(|c| c == "vec::get" || c == "get") =>
        {
            elem_ty(f, args.first()?)
        }
        _ => None,
    }?;
    let range = signed_range(&from).or(match from.as_str() {
        "u8" => Some((0, u8::MAX as i128)),
        "u16" => Some((0, u16::MAX as i128)),
        "u32" => Some((0, u32::MAX as i128)),
        _ => None,
    })?;
    (range.0 >= to.0 && range.1 <= to.1 && range != to).then_some(range)
}

/// The element type name of the slice or `Vec` `base` (a parameter or
/// local, through `deref` / `addr`).
fn elem_ty(f: &FnDecl, base: &Expr) -> Option<String> {
    let name = base_name(base)?;
    let mut t = local_ty(f, &name)?;
    loop {
        t = match t {
            crate::ast::TypeExpr::Ref(i) | crate::ast::TypeExpr::Mref(i) => *i,
            crate::ast::TypeExpr::Slice(e) | crate::ast::TypeExpr::Arr(e, _) => {
                return int_name(&e).map(str::to_string);
            }
            other => {
                return int_name(&crate::ast::container_elem(&crate::ast::TypeExpr::Ref(
                    Box::new(other),
                ))?)
                .map(str::to_string);
            }
        }
    }
}

/// Invariant candidates for loop `l` of `f`: the index's bounds, and
/// counters that grow by one bounded by the index. Each on its own, then
/// all of them together.
fn loop_candidates(source: &str, owner: &str, l: &Stmt, f: &FnDecl) -> Vec<Suggestion> {
    let Some(span) = stmt_span(l) else {
        return Vec::new();
    };
    let Some(place) = loop_line(source, &span) else {
        return Vec::new();
    };
    let (cond, body, existing, for_init, for_step) = match l {
        Stmt::While {
            cond,
            body,
            invariants,
            ..
        } => (Some(cond), body, invariants, None, None),
        Stmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            ..
        } => (
            cond.as_ref(),
            body,
            invariants,
            init.as_ref(),
            step.as_ref(),
        ),
        _ => return Vec::new(),
    };
    let existing: HashSet<String> = existing.iter().map(crate::fmt::expr_to_source).collect();
    let mut clauses: Vec<String> = Vec::new();
    // The index: `i < n` / `i <= n` / `i != n` in the condition, stepped by
    // `i = i + 1` (the `for` step, or an assignment in the body).
    let mut steps = Vec::new();
    assignments(&body.stmts, &mut steps);
    let index = cond.and_then(|c| match strip(c) {
        Expr::Binary { op, lhs, rhs, .. } if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Ne) => {
            let i = ident(lhs)?;
            let stepped = matches!(for_step, Some(ForStep::Assign { lhs, rhs: r })
                if ident(lhs) == Some(i)
                    && increment(&Stmt::Assign { lhs: lhs.clone(), rhs: r.clone(), span: 0..0 }).is_some())
                || steps.iter().any(|(n, s)| n == i && increment(s).is_some());
            stepped.then(|| (i.to_string(), *op, crate::fmt::expr_to_source(rhs)))
        }
        _ => None,
    });
    let start = |name: &str| -> Option<i128> {
        match for_init {
            Some(ForInit::Let { name: n, init, .. }) if n == name => int_lit(init),
            _ => init_before(f, l, name),
        }
    };
    if let Some((i, op, n)) = &index {
        match op {
            BinOp::Lt | BinOp::Ne => clauses.push(format!("{} <= {}", i, n)),
            _ => {}
        }
        if let Some(a) = start(i) {
            clauses.push(format!("{} >= {}", i, a));
        }
        // Counters: assigned only by `c = c + 1` in the body, starting at
        // 0, bounded by how far the index went. A counter of another
        // integer type than the index is compared through a cast (#285):
        // `c >= 0` and `cast(usize, c) <= i` for an `i32` count of a
        // `usize` index.
        let mut names: Vec<&str> = steps.iter().map(|(n, _)| n.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let ty_i = local_ty(f, i);
        let went = match start(i) {
            Some(0) => Some(i.to_string()),
            Some(a) => Some(format!("({} - {})", i, a)),
            None => None,
        };
        for c in names.iter().copied() {
            if c == i {
                continue;
            }
            let all_inc = steps
                .iter()
                .filter(|(n, _)| n == c)
                .all(|(_, s)| increment(s).is_some());
            if !all_inc || start(c) != Some(0) {
                continue;
            }
            let Some(went) = &went else { continue };
            match (&ty_i, local_ty(f, c)) {
                (Some(ti), Some(tc)) if *ti != tc => {
                    let (Some(si), Some(sc)) = (int_name(ti), int_name(&tc)) else {
                        continue;
                    };
                    if signed_range(sc).is_some() {
                        clauses.push(format!("{} >= 0", c));
                        clauses.push(format!("cast({}, {}) <= {}", si, c, went));
                    } else if start(i).is_some_and(|a| a >= 0) {
                        clauses.push(format!("{} <= cast({}, {})", c, sc, went));
                    }
                }
                _ => clauses.push(format!("{} <= {}", c, went)),
            }
        }
        // Accumulators (#285): assigned only by `acc = acc + t` with `t` a
        // literal or a value of a narrower integer type (`cast(i64,
        // at(s, i))`), starting at a literal: bounded by the index times
        // the term's range. Z3 checks the clause like any other.
        for acc in names {
            if acc == i {
                continue;
            }
            let Some(s0) = start(acc) else { continue };
            let terms: Option<Vec<(i128, i128)>> = steps
                .iter()
                .filter(|(n, _)| n == acc)
                .map(|(_, st)| accumulated(st, acc, f))
                .collect();
            let Some(terms) = terms.filter(|t| !t.is_empty()) else {
                continue;
            };
            if terms.iter().all(|&(lo, hi)| lo == 1 && hi == 1) {
                continue; // a counter, above
            }
            let lo = terms.iter().map(|t| t.0).min().unwrap_or(0).min(0);
            let hi = terms.iter().map(|t| t.1).max().unwrap_or(0).max(0);
            let (Some(went), Some(ta)) = (&went, local_ty(f, acc)) else {
                continue;
            };
            let (Some(sa), Some(ti)) = (int_name(&ta), ty_i.as_ref().and_then(int_name)) else {
                continue;
            };
            if signed_range(sa).is_none() {
                continue;
            }
            // The index's distance as the accumulator's type.
            let k = if sa == ti {
                went.clone()
            } else {
                format!("cast({}, {})", sa, went)
            };
            let bound = |c: i128| {
                if s0 == 0 {
                    format!("({} * {})", k, lit(c))
                } else {
                    format!("({} + ({} * {}))", lit(s0), k, lit(c))
                }
            };
            if hi > 0 {
                clauses.push(format!("{} <= {}", acc, bound(hi)));
            }
            if lo < 0 {
                clauses.push(format!("{} >= {}", acc, bound(lo)));
            } else {
                clauses.push(format!("{} >= {}", acc, lit(s0)));
            }
        }
    }
    clauses.retain(|c| !existing.contains(c));
    let mut out: Vec<Suggestion> = clauses
        .iter()
        .map(|c| {
            suggestion_at(
                source,
                owner,
                SuggestionKind::Invariant,
                vec![c.clone()],
                place.clone(),
            )
        })
        .collect();
    if clauses.len() > 1 {
        out.push(suggestion_at(
            source,
            owner,
            SuggestionKind::Invariant,
            clauses,
            place,
        ));
    }
    out
}

/// The functions called inside the expression at `site` in `f` (for a
/// call site, the call itself and its arguments), then those whose result
/// initializes or is assigned to a local the expression reads.
fn called_functions(f: &FnDecl, site: &Span) -> Vec<String> {
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut out = Vec::new();
    let mut read: HashSet<String> = HashSet::new();
    for e in &exprs {
        crate::vir::lower::visit(e, &mut |x| match x {
            Expr::Call { callee, span, .. } if contains(site, span) => {
                if let Some(name) = callee_name(callee)
                    && !out.contains(&name)
                {
                    out.push(name);
                }
            }
            Expr::Ident { name, span } if contains(site, span) => {
                read.insert(name.clone());
            }
            _ => {}
        });
    }
    let mut inits: Vec<(String, &Expr)> = Vec::new();
    fn walk<'a>(stmts: &'a [Stmt], out: &mut Vec<(String, &'a Expr)>) {
        for s in stmts {
            match s {
                Stmt::Let { name, init, .. } => out.push((name.clone(), init)),
                Stmt::Assign { lhs, rhs, .. } => {
                    if let Some(x) = ident(lhs) {
                        out.push((x.to_string(), rhs));
                    }
                }
                Stmt::If {
                    then_block,
                    else_block,
                    ..
                } => {
                    walk(&then_block.stmts, out);
                    match else_block {
                        Some(ElseBranch::Else(b)) => walk(&b.stmts, out),
                        Some(ElseBranch::ElseIf(s)) => walk(std::slice::from_ref(s), out),
                        None => {}
                    }
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                    walk(&body.stmts, out)
                }
                // `if let some(x) = f(..)` (#285): `x` is the payload of
                // `f`'s result.
                Stmt::IfLet {
                    name,
                    expr,
                    then_block,
                    else_block,
                    ..
                } => {
                    out.push((name.clone(), expr));
                    walk(&then_block.stmts, out);
                    if let Some(b) = else_block {
                        walk(&b.stmts, out);
                    }
                }
                _ => {}
            }
        }
    }
    walk(&f.body.stmts, &mut inits);
    for (name, init) in inits {
        if !read.contains(&name) {
            continue;
        }
        crate::vir::lower::visit(init, &mut |x| {
            if let Expr::Call { callee, .. } = x
                && let Some(n) = callee_name(callee)
                && !out.contains(&n)
            {
                out.push(n);
            }
        });
    }
    out
}

fn callee_name(e: &Expr) -> Option<String> {
    match e {
        Expr::Ident { name, .. } => Some(name.clone()),
        Expr::Field { base, field, .. } => Some(format!("{}::{}", callee_name(base)?, field)),
        _ => None,
    }
}

/// `@ensures` stating `g`'s exact result, for a loop-free, call-free body:
/// `result == e` for one return, else one implication per return path.
fn exact_ensures(source: &str, mangled: &str, g: &FnDecl) -> Option<Suggestion> {
    if matches!(g.return_type, crate::ast::TypeExpr::Void)
        || g.params.iter().any(|p| p.name == "result")
    {
        return None;
    }
    // `@assert` and ghost lets don't change what the body returns.
    let body = without_ghosts(&g.body.stmts);
    let stmts: Vec<&Stmt> = body.iter().collect();
    let mut paths = Vec::new();
    suggest::exec(&stmts, Vec::new(), HashMap::new(), &mut paths)?;
    if paths.is_empty() || paths.len() > 4 {
        return None;
    }
    let params: HashSet<&str> = g.params.iter().map(|p| p.name.as_str()).collect();
    let tagged = matches!(
        g.return_type,
        crate::ast::TypeExpr::Opt(_) | crate::ast::TypeExpr::Res(..)
    );
    let mut clauses = Vec::new();
    for (conds, value, _) in paths {
        // An `opt` / `res` (#285): the variant, and the payload of `some` /
        // `ok` as `unwrap_or(result, 0)`.
        let eq = if tagged {
            tagged_result(&g.return_type, value)?
        } else {
            suggest::binary(BinOp::Eq, ident_expr("result"), value)
        };
        let clause = suggest::fold_variants(suggest::implication(&conds, eq));
        let text = crate::fmt::expr_to_source(&clause);
        if !only_names(&clause, &params, true) {
            return None;
        }
        clauses.push(text);
    }
    let existing: HashSet<String> = g.ensures.iter().map(crate::fmt::expr_to_source).collect();
    clauses.retain(|c| !existing.contains(c));
    if clauses.is_empty() {
        return None;
    }
    let place = fn_line(source, g)?;
    Some(suggestion_at(
        source,
        mangled,
        SuggestionKind::Ensures,
        clauses,
        place,
    ))
}

/// What `return value` says of an `opt` / `res` `result` (#285):
/// `is_some(result) && (unwrap_or(result, 0) == v)` for `some(v)` (`ok`
/// alike, for an integer payload), `is_none(result)` for `none`
/// (`is_err(result)` for `err(e)`); `None` for anything else.
fn tagged_result(ty: &crate::ast::TypeExpr, value: Expr) -> Option<Expr> {
    use crate::ast::{Tag, TypeExpr};
    let is_opt = matches!(ty, TypeExpr::Opt(_));
    let payload_int = match ty {
        TypeExpr::Opt(t) | TypeExpr::Res(t, _) => matches!(
            &**t,
            TypeExpr::Primitive(p) if !p.is_float() && *p != crate::ast::PrimitiveType::Bool
        ),
        _ => false,
    };
    let is = |tag| Expr::Is {
        tag,
        value: Box::new(ident_expr("result")),
        span: 0..0,
    };
    let (some, none) = if is_opt {
        (Tag::Some, Tag::None)
    } else {
        (Tag::Ok, Tag::Err)
    };
    match strip(&value) {
        Expr::Some { value: v, .. } | Expr::Ok { value: v, .. } => {
            if !payload_int {
                return Some(is(some));
            }
            let payload = Expr::UnwrapOr {
                value: Box::new(ident_expr("result")),
                default: Box::new(Expr::IntLit {
                    value: 0,
                    span: 0..0,
                }),
                span: 0..0,
            };
            Some(suggest::binary(
                BinOp::And,
                is(some),
                suggest::binary(BinOp::Eq, payload, (**v).clone()),
            ))
        }
        Expr::None { .. } | Expr::Err { .. } => Some(is(none)),
        _ => None,
    }
}

/// `stmts` without `@assert` and `ghost let` statements, in nested
/// blocks too: they never change a value the program computes.
fn without_ghosts(stmts: &[Stmt]) -> Vec<Stmt> {
    let block = |b: &crate::ast::Block| crate::ast::Block {
        stmts: without_ghosts(&b.stmts),
        span: b.span.clone(),
    };
    stmts
        .iter()
        .filter(|s| !matches!(s, Stmt::Assert { .. } | Stmt::GhostLet { .. }))
        .map(|s| match s {
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => Stmt::If {
                cond: cond.clone(),
                then_block: block(then_block),
                else_block: else_block.as_ref().map(|e| match e {
                    ElseBranch::Else(b) => ElseBranch::Else(block(b)),
                    ElseBranch::ElseIf(s) => ElseBranch::ElseIf(Box::new(
                        without_ghosts(std::slice::from_ref(s))
                            .pop()
                            .unwrap_or_else(|| (**s).clone()),
                    )),
                }),
                span: span.clone(),
            },
            Stmt::Block(b) => Stmt::Block(block(b)),
            other => other.clone(),
        })
        .collect()
}

/// The conjuncts of `e` (`a && b && c`), parentheses dropped.
fn conjuncts(e: &Expr) -> Vec<Expr> {
    match strip(e) {
        Expr::Binary {
            op: BinOp::And,
            lhs,
            rhs,
            ..
        } => {
            let mut v = conjuncts(lhs);
            v.extend(conjuncts(rhs));
            v
        }
        other => vec![other.clone()],
    }
}

/// `goal` without the conjuncts that are among `conds` (they hold on the
/// path already), or `None` when nothing is left.
fn drop_known(goal: Expr, conds: &[Expr]) -> Option<Expr> {
    let known: HashSet<String> = conds
        .iter()
        .flat_map(conjuncts)
        .map(|c| crate::fmt::expr_to_source(&c))
        .collect();
    let rest: Vec<Expr> = conjuncts(&goal)
        .into_iter()
        .filter(|c| !known.contains(&crate::fmt::expr_to_source(c)))
        .collect();
    let mut it = rest.into_iter();
    let first = it.next()?;
    Some(it.fold(first, |acc, c| suggest::binary(BinOp::And, acc, c)))
}

fn ident_expr(name: &str) -> Expr {
    Expr::Ident {
        name: name.to_string(),
        span: 0..0,
    }
}

/// Does `e` read only `names` (and `result`, when `result` is set),
/// built from literals, arithmetic, comparisons, casts and fields only?
fn only_names(e: &Expr, names: &HashSet<&str>, result: bool) -> bool {
    let mut ok = true;
    crate::vir::lower::visit(e, &mut |x| match x {
        Expr::Ident { name, .. } => {
            ok &= names.contains(name.as_str()) || (result && name == "result");
        }
        Expr::IntLit { .. }
        | Expr::BoolLit { .. }
        | Expr::Binary { .. }
        | Expr::Unary { .. }
        | Expr::Paren { .. }
        | Expr::Cast { .. }
        | Expr::Field { .. }
        // `is_some(o)`, `unwrap_or(o, 0)`, and `deref(x)` of a reference
        // parameter: a place a clause reads (#271, #285).
        | Expr::Is { .. }
        | Expr::UnwrapOr { .. }
        | Expr::Deref { .. } => {}
        _ => ok = false,
    });
    ok
}

/// The path condition and the values of assigned names at `site` in a
/// loop-free prefix of `stmts`; `None` when they can't be stated exactly
/// (the site is in a loop, or after one that assigns what it reads, or
/// after an early return that isn't a whole branch).
struct Walk {
    conds: Vec<Expr>,
    state: HashMap<String, Expr>,
    /// Names whose value at the site is not known.
    unknown: HashSet<String>,
    /// The `opt` / `res` values an enclosing `if let` matched (#285): in
    /// `conds` as `is_some(o)` / `is_ok(o)`, and read as `unwrap_or(o, 0)`.
    payloads: Vec<(crate::ast::Tag, Expr)>,
}

enum Found {
    Here,
    No,
    GiveUp,
}

fn always_returns(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return { .. }) => true,
        Some(Stmt::If {
            then_block,
            else_block: Some(e),
            ..
        }) => {
            always_returns(&then_block.stmts)
                && match e {
                    ElseBranch::Else(b) => always_returns(&b.stmts),
                    ElseBranch::ElseIf(s) => always_returns(std::slice::from_ref(s)),
                }
        }
        Some(Stmt::Block(b)) => always_returns(&b.stmts),
        _ => false,
    }
}

fn has_return(stmts: &[Stmt]) -> bool {
    let mut found = false;
    fn walk(stmts: &[Stmt], found: &mut bool) {
        for s in stmts {
            match s {
                Stmt::Return { .. } => *found = true,
                Stmt::If {
                    then_block,
                    else_block,
                    ..
                } => {
                    walk(&then_block.stmts, found);
                    match else_block {
                        Some(ElseBranch::Else(b)) => walk(&b.stmts, found),
                        Some(ElseBranch::ElseIf(s)) => walk(std::slice::from_ref(s), found),
                        None => {}
                    }
                }
                Stmt::While { body, .. }
                | Stmt::For { body, .. }
                | Stmt::Block(body)
                | Stmt::Unsafe { body, .. }
                | Stmt::Defer { body, .. } => walk(&body.stmts, found),
                Stmt::IfLet {
                    then_block,
                    else_block,
                    ..
                } => {
                    walk(&then_block.stmts, found);
                    if let Some(b) = else_block {
                        walk(&b.stmts, found);
                    }
                }
                Stmt::Switch { cases, default, .. } => {
                    for c in cases {
                        walk(&c.stmts, found);
                    }
                    if let Some(d) = default {
                        walk(d, found);
                    }
                }
                Stmt::Match { arms, .. } => {
                    for arm in arms {
                        walk(&arm.body.stmts, found);
                    }
                }
                _ => {}
            }
        }
    }
    walk(stmts, &mut found);
    found
}

impl Walk {
    fn find(&mut self, stmts: &[Stmt], site: &Span) -> Found {
        for s in stmts {
            let Some(span) = stmt_span(s) else {
                return Found::GiveUp;
            };
            if contains(&span, site) {
                return match s {
                    Stmt::If {
                        cond,
                        then_block,
                        else_block,
                        ..
                    } => {
                        if contains(&cond_span(cond), site) {
                            return Found::Here;
                        }
                        let Some(c) = suggest::value(cond, &self.state) else {
                            return Found::GiveUp;
                        };
                        if contains(&then_block.span, site) {
                            self.conds.push(c);
                            return self.find(&then_block.stmts, site);
                        }
                        self.conds.push(suggest::negate(c));
                        match else_block {
                            Some(ElseBranch::Else(b)) => self.find(&b.stmts, site),
                            Some(ElseBranch::ElseIf(s)) => self.find(std::slice::from_ref(s), site),
                            None => Found::GiveUp,
                        }
                    }
                    Stmt::Block(b) => self.find(&b.stmts, site),
                    // `if let some(x) = o` (#285): in the branch, `o` is
                    // `some` and `x` its payload, `unwrap_or(o, 0)`.
                    Stmt::IfLet {
                        pattern,
                        name,
                        expr,
                        then_block,
                        ..
                    } if contains(&then_block.span, site)
                        && !matches!(pattern, crate::ast::LetPattern::Err) =>
                    {
                        let Some(o) = suggest::value(expr, &self.state) else {
                            return Found::GiveUp;
                        };
                        if !matches!(strip(&o), Expr::Ident { .. }) {
                            return Found::GiveUp;
                        }
                        let tag = match pattern {
                            crate::ast::LetPattern::Ok => crate::ast::Tag::Ok,
                            _ => crate::ast::Tag::Some,
                        };
                        self.conds.push(Expr::Is {
                            tag,
                            value: Box::new(o.clone()),
                            span: 0..0,
                        });
                        self.payloads.push((tag, o.clone()));
                        self.state.insert(
                            name.clone(),
                            Expr::UnwrapOr {
                                value: Box::new(o),
                                default: Box::new(Expr::IntLit {
                                    value: 0,
                                    span: 0..0,
                                }),
                                span: 0..0,
                            },
                        );
                        self.unknown.remove(name.as_str());
                        self.find(&then_block.stmts, site)
                    }
                    Stmt::Let { .. }
                    | Stmt::Assign { .. }
                    | Stmt::Return { .. }
                    | Stmt::Expr { .. }
                    | Stmt::Discard { .. } => Found::Here,
                    _ => Found::GiveUp,
                };
            }
            // A statement before the site.
            match s {
                Stmt::Let { name, init, .. } => self.assign(name, init),
                Stmt::Assign { lhs, rhs, .. } => match ident(lhs) {
                    Some(x) => self.assign(x, rhs),
                    // A field of a reference parameter (`p.x`, `deref(p).x`,
                    // #285): only that place is no longer its entry value.
                    None if field_place(lhs).is_some() => {
                        self.unknown.insert(field_place(lhs).expect("checked"));
                    }
                    None => {
                        if let Some(base) = base_name(lhs) {
                            self.forget(&base);
                        }
                    }
                },
                Stmt::Return { .. } => return Found::GiveUp,
                Stmt::If {
                    cond,
                    then_block,
                    else_block,
                    ..
                } => {
                    let else_stmts: Vec<Stmt> = match else_block {
                        Some(ElseBranch::Else(b)) => b.stmts.clone(),
                        Some(ElseBranch::ElseIf(s)) => vec![(**s).clone()],
                        None => Vec::new(),
                    };
                    let t = always_returns(&then_block.stmts);
                    let e = always_returns(&else_stmts);
                    if (!t && has_return(&then_block.stmts))
                        || (!e && has_return(&else_stmts))
                        || (t && e)
                    {
                        return Found::GiveUp;
                    }
                    let mut a = Vec::new();
                    assignments(&then_block.stmts, &mut a);
                    assignments(&else_stmts, &mut a);
                    let Some(c) = suggest::value(cond, &self.state) else {
                        return Found::GiveUp;
                    };
                    if t {
                        self.conds.push(suggest::negate(c));
                        // Only the else branch falls through.
                        let mut walk = Walk {
                            conds: Vec::new(),
                            state: self.state.clone(),
                            unknown: self.unknown.clone(),
                            payloads: Vec::new(),
                        };
                        if !matches!(walk.find(&else_stmts, &(usize::MAX..usize::MAX)), Found::No) {
                            return Found::GiveUp;
                        }
                        self.state = walk.state;
                        self.unknown = walk.unknown;
                    } else if e {
                        self.conds.push(c);
                        let mut walk = Walk {
                            conds: Vec::new(),
                            state: self.state.clone(),
                            unknown: self.unknown.clone(),
                            payloads: Vec::new(),
                        };
                        if !matches!(
                            walk.find(&then_block.stmts, &(usize::MAX..usize::MAX)),
                            Found::No
                        ) {
                            return Found::GiveUp;
                        }
                        self.state = walk.state;
                        self.unknown = walk.unknown;
                    } else {
                        for (n, _) in a {
                            self.forget(&n);
                        }
                    }
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    if has_return(&body.stmts) {
                        return Found::GiveUp;
                    }
                    let mut a = Vec::new();
                    assignments(&body.stmts, &mut a);
                    for (n, _) in a {
                        self.forget(&n);
                    }
                    if let Stmt::For {
                        init: Some(ForInit::Let { name, .. }),
                        ..
                    } = s
                    {
                        self.forget(name);
                    }
                }
                Stmt::Block(b) => match self.find(&b.stmts, &(usize::MAX..usize::MAX)) {
                    Found::No => {}
                    _ => return Found::GiveUp,
                },
                Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => {
                    // A callee may write through an `addrm` argument.
                    crate::vir::lower::visit(expr, &mut |x| {
                        if let Expr::AddrM { operand, .. } = x
                            && let Some(b) = base_name(operand)
                        {
                            self.unknown.insert(b.clone());
                            self.state.remove(&b);
                        }
                    });
                }
                Stmt::Assert { .. } | Stmt::GhostLet { .. } => {}
                _ => return Found::GiveUp,
            }
        }
        Found::No
    }

    fn assign(&mut self, name: &str, value: &Expr) {
        match suggest::value(value, &self.state) {
            Some(v) if !reads_any(&v, &self.unknown) => {
                self.state.insert(name.to_string(), v);
                self.unknown.remove(name);
            }
            _ => self.forget(name),
        }
    }

    fn forget(&mut self, name: &str) {
        self.state.remove(name);
        self.unknown.insert(name.to_string());
    }
}

fn reads_any(e: &Expr, names: &HashSet<String>) -> bool {
    let mut hit = false;
    crate::vir::lower::visit(e, &mut |x| {
        if let Expr::Ident { name, .. } = x {
            hit |= names.contains(name);
        }
        // A field place written before the site (`p.x`, #285).
        if let Some(key) = field_place(x) {
            hit |= names.contains(&key);
        }
    });
    hit
}

/// `p.f` for the field place `p.f` / `deref(p).f` of a variable `p` (a
/// key no identifier can be: it has a `.`).
fn field_place(e: &Expr) -> Option<String> {
    let Expr::Field { base, field, .. } = strip(e) else {
        return None;
    };
    let root = match strip(base) {
        Expr::Deref { operand, .. } => strip(operand),
        b => b,
    };
    match root {
        Expr::Ident { name, .. } => Some(format!("{}.{}", name, field)),
        _ => None,
    }
}

fn base_name(e: &Expr) -> Option<String> {
    match e {
        Expr::Ident { name, .. } => Some(name.clone()),
        Expr::Paren { inner, .. }
        | Expr::Deref { operand: inner, .. }
        | Expr::Addr { operand: inner, .. }
        | Expr::AddrM { operand: inner, .. } => base_name(inner),
        Expr::Field { base, .. } | Expr::At { base, .. } => base_name(base),
        _ => None,
    }
}

fn cond_span(e: &Expr) -> Span {
    e.span()
}

/// The expression of `f`'s body whose span is `site`.
fn node_at<'a>(f: &'a FnDecl, site: &Span) -> Option<&'a Expr> {
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    exprs.into_iter().find_map(|e| find_in(e, site))
}

fn find_in<'a>(e: &'a Expr, site: &Span) -> Option<&'a Expr> {
    if e.span() == *site {
        return Some(e);
    }
    match e {
        Expr::Binary { lhs, rhs, .. } => find_in(lhs, site).or_else(|| find_in(rhs, site)),
        Expr::Unary { operand, .. }
        | Expr::Paren { inner: operand, .. }
        | Expr::Addr { operand, .. }
        | Expr::AddrM { operand, .. }
        | Expr::Deref { operand, .. } => find_in(operand, site),
        Expr::Call { callee, args, .. } => {
            find_in(callee, site).or_else(|| args.iter().find_map(|a| find_in(a, site)))
        }
        Expr::Field { base, .. } => find_in(base, site),
        Expr::At { base, index, .. } => find_in(base, site).or_else(|| find_in(index, site)),
        Expr::Cast { expr, .. } => find_in(expr, site),
        Expr::Some { value, .. } | Expr::Ok { value, .. } | Expr::Err { value, .. } => {
            find_in(value, site)
        }
        _ => None,
    }
}

/// The C type's range of a signed integer type name.
fn signed_range(ty: &str) -> Option<(i128, i128)> {
    match ty {
        "i8" => Some((i8::MIN as i128, i8::MAX as i128)),
        "i16" => Some((i16::MIN as i128, i16::MAX as i128)),
        "i32" => Some((i32::MIN as i128, i32::MAX as i128)),
        "i64" => Some((i64::MIN as i128, i64::MAX as i128)),
        _ => None,
    }
}

fn div_floor(a: i128, b: i128) -> i128 {
    let q = a / b;
    if (a % b != 0) && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

fn div_ceil(a: i128, b: i128) -> i128 {
    -div_floor(-a, b)
}

/// A literal for a clause: in range of every signed type it may meet,
/// never the type's minimum (`-2147483648` does not parse as one token).
fn lit(v: i128) -> String {
    v.to_string()
}

/// `lo <= x <= hi` for `x` of type `ty`, leaving out a bound the type
/// already gives.
fn range_clause(x: &str, lo: i128, hi: i128, ty: (i128, i128)) -> Option<String> {
    if lo > hi {
        return None;
    }
    let mut parts = Vec::new();
    if lo > ty.0 {
        parts.push(format!("({} >= {})", x, lit(lo)));
    }
    if hi < ty.1 {
        parts.push(format!("({} <= {})", x, lit(hi)));
    }
    match parts.len() {
        0 => None,
        // The one part without its own outer parentheses (only those: the
        // subject may be parenthesized itself, `(deref(x)) <= 9`).
        1 => {
            let p = parts.remove(0);
            Some(p[1..p.len() - 1].to_string())
        }
        _ => Some(parts.join(" && ")),
    }
}

/// The condition under which the overflow check of `op` at type `ty` does
/// not fire, over the source of its operands `a` and `b` (each a value at
/// the site), or `None` when it can't be written simply.
fn no_overflow(op: BinOp, a: &Expr, b: &Expr, ty: &str) -> Option<String> {
    let (min, max) = signed_range(ty)?;
    let (sa, sb) = (paren_src(a), paren_src(b));
    let (ca, cb) = (int_lit(a), int_lit(b));
    // One operand constant: a range on the other.
    let linear = |x: &str, c: i128, x_left: bool| -> Option<String> {
        let (lo, hi) = match (op, x_left) {
            (BinOp::Add, _) => (min - c, max - c),
            (BinOp::Sub, true) => (min + c, max + c),
            (BinOp::Sub, false) => (c - max, c - min),
            (BinOp::Mul, _) if c == 0 => return None,
            (BinOp::Mul, _) if c > 0 => (div_ceil(min, c), div_floor(max, c)),
            (BinOp::Mul, _) => (div_ceil(max, c), div_floor(min, c)),
            _ => return None,
        };
        range_clause(x, lo.max(min), hi.min(max), (min, max))
    };
    match (ca, cb) {
        (Some(_), Some(_)) => None,
        (None, Some(c)) => linear(&sa, c, true),
        (Some(c), None) => linear(&sb, c, false),
        (None, None) if max <= i32::MAX as i128 => {
            let sym = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                _ => return None,
            };
            let wide = format!("(cast(i64, {}) {} cast(i64, {}))", sa, sym, sb);
            Some(format!("({} >= {}) && ({} <= {})", wide, min, wide, max))
        }
        (None, None) => {
            // 64-bit: `+` and `-` against the bounds, guarded so the clause
            // itself never overflows; `*` of two variables has no simple
            // form.
            match op {
                BinOp::Add => Some(format!(
                    "((({b} <= 0) || ({a} <= ({max} - {b}))) && (({b} >= 0) || ({a} >= ({lo} - {b}))))",
                    a = sa,
                    b = sb,
                    max = max,
                    lo = min + 1,
                )),
                BinOp::Sub => Some(format!(
                    "((({b} >= 0) || ({a} <= ({max} + {b}))) && (({b} <= 0) || ({a} >= ({lo} + {b}))))",
                    a = sa,
                    b = sb,
                    max = max,
                    lo = min + 1,
                )),
                _ => None,
            }
        }
    }
}

fn paren_src(e: &Expr) -> String {
    let s = crate::fmt::expr_to_source(e);
    match strip(e) {
        Expr::Ident { .. }
        | Expr::IntLit { .. }
        | Expr::Call { .. }
        | Expr::Field { .. }
        | Expr::Deref { .. }
        | Expr::UnwrapOr { .. } => s,
        _ if s.starts_with('(') && s.ends_with(')') => s,
        _ => format!("({})", s),
    }
}

/// The exact condition under which blocking obligation `o` of `f` does
/// not fire, over `f`'s parameters, as a `@requires` for `f`.
fn exact_requires(
    source: &str,
    owner: &str,
    f: &FnDecl,
    o: &ContractObligation,
) -> Option<Suggestion> {
    let mut walk = Walk {
        conds: Vec::new(),
        state: HashMap::new(),
        unknown: HashSet::new(),
        payloads: Vec::new(),
    };
    if !matches!(walk.find(&f.body.stmts, &o.span), Found::Here) {
        return None;
    }
    let at = |e: &Expr| -> Option<Expr> {
        let v = suggest::value(e, &walk.state)?;
        (!reads_any(&v, &walk.unknown)).then_some(v)
    };
    let ty = o
        .detail
        .as_deref()
        .and_then(|d| d.strip_prefix("type "))
        .unwrap_or("");
    let goal: String = match o.kind {
        ObligationKind::Overflow => match strip(node_at(f, &o.span)?) {
            Expr::Binary { op, lhs, rhs, .. }
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) =>
            {
                no_overflow(*op, &at(lhs)?, &at(rhs)?, ty)?
            }
            Expr::Unary {
                op: crate::ast::UnaryOp::Neg,
                operand,
                ..
            } => {
                let (min, _) = signed_range(ty)?;
                format!("{} >= {}", paren_src(&at(operand)?), min + 1)
            }
            _ => return None,
        },
        ObligationKind::DivByZero => match strip(node_at(f, &o.span)?) {
            Expr::Binary {
                op: BinOp::Div | BinOp::Rem,
                lhs,
                rhs,
                ..
            } => {
                let (a, b) = (paren_src(&at(lhs)?), paren_src(&at(rhs)?));
                match signed_range(ty) {
                    Some((min, _)) => {
                        format!("({} != 0) && (({} >= {}) || ({} != -1))", b, a, min + 1, b)
                    }
                    None => format!("{} != 0", b),
                }
            }
            _ => return None,
        },
        ObligationKind::Bounds => match strip(node_at(f, &o.span)?) {
            Expr::At { base, index, .. } => {
                let i = paren_src(&at(index)?);
                if let Some(len) = o
                    .detail
                    .as_deref()?
                    .strip_prefix("len ")
                    .and_then(|n| n.parse::<i128>().ok())
                {
                    format!("({i} >= 0) && ({i} < {len})")
                } else {
                    format!("{i} < {}.len", paren_src(&at(base)?))
                }
            }
            _ => return None,
        },
        ObligationKind::CallSite if o.prelude_callee && o.function.contains("->vec__get_") => {
            // Contracts allow the length field, but not a vec::len call.
            // Use the implicit dereference so only_params sees a field.
            let Expr::Call { args, .. } = node_at(f, &o.span)? else {
                return None;
            };
            let [base, index] = args.as_slice() else {
                return None;
            };
            format!("{} < {}.len", paren_src(&at(index)?), paren_src(&at(base)?))
        }
        ObligationKind::CallSite => crate::fmt::expr_to_source(&at(&o.expr)?),
        _ => return None,
    };
    let goal_expr = drop_known(parse_clause(&goal)?, &walk.conds)?;
    // `is_some(o) -> g` is `g` alone when `g` holds of `unwrap_or(o, 0)`
    // for `none` (that is, of 0): exact, and easier to read (#285).
    let conds: Vec<Expr> = walk
        .conds
        .iter()
        .filter(|c| {
            !walk.payloads.iter().any(|(tag, o)| {
                matches!(c, Expr::Is { tag: t, value, .. } if t == tag && same(value, o))
                    && holds_at_zero(&goal_expr, o)
            })
        })
        .cloned()
        .collect();
    let clause = unparen_payloads(suggest::fold_variants(suggest::implication(
        &conds, goal_expr,
    )));
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    if !only_params(&clause, &params) {
        return None;
    }
    let place = fn_line(source, f)?;
    Some(suggestion_at(
        source,
        owner,
        SuggestionKind::Requires,
        vec![crate::fmt::expr_to_source(&clause)],
        place,
    ))
}

/// `e` without the parentheses substitution put around `unwrap_or(o, 0)`
/// (#285): it reads like a call.
fn unparen_payloads(e: Expr) -> Expr {
    let go = |b: Box<Expr>| Box::new(unparen_payloads(*b));
    match e {
        Expr::Paren { inner, span } => match *inner {
            u @ Expr::UnwrapOr { .. } => u,
            other => Expr::Paren {
                inner: go(Box::new(other)),
                span,
            },
        },
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op,
            lhs: go(lhs),
            rhs: go(rhs),
            span,
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op,
            operand: go(operand),
            span,
        },
        Expr::Cast { ty, expr, span } => Expr::Cast {
            ty,
            expr: go(expr),
            span,
        },
        other => other,
    }
}

/// Are `a` and `b` the same expression (as source)?
fn same(a: &Expr, b: &Expr) -> bool {
    crate::fmt::expr_to_source(a) == crate::fmt::expr_to_source(b)
}

/// Does `g` hold when every `unwrap_or(o, _)` in it is 0 (#285)? Only for
/// a goal built from integer literals, arithmetic, comparisons and `&&` /
/// `||` / `!` once those are replaced; anything else is "no".
fn holds_at_zero(g: &Expr, o: &Expr) -> bool {
    #[derive(Clone, Copy)]
    enum V {
        I(i128),
        B(bool),
    }
    fn eval(e: &Expr, o: &Expr) -> Option<V> {
        use crate::ast::UnaryOp;
        Some(match e {
            Expr::IntLit { value, .. } => V::I(*value),
            Expr::BoolLit { value, .. } => V::B(*value),
            Expr::Paren { inner, .. } => eval(inner, o)?,
            Expr::Cast { expr, .. } => eval(expr, o)?,
            Expr::UnwrapOr { value, .. } if same(value, o) => V::I(0),
            Expr::Unary { op, operand, .. } => match (op, eval(operand, o)?) {
                (UnaryOp::Not, V::B(b)) => V::B(!b),
                (UnaryOp::Neg, V::I(i)) => V::I(-i),
                _ => return None,
            },
            Expr::Binary { op, lhs, rhs, .. } => {
                let (a, b) = (eval(lhs, o)?, eval(rhs, o)?);
                match (op, a, b) {
                    (BinOp::Add, V::I(a), V::I(b)) => V::I(a.checked_add(b)?),
                    (BinOp::Sub, V::I(a), V::I(b)) => V::I(a.checked_sub(b)?),
                    (BinOp::Mul, V::I(a), V::I(b)) => V::I(a.checked_mul(b)?),
                    (BinOp::Lt, V::I(a), V::I(b)) => V::B(a < b),
                    (BinOp::Le, V::I(a), V::I(b)) => V::B(a <= b),
                    (BinOp::Gt, V::I(a), V::I(b)) => V::B(a > b),
                    (BinOp::Ge, V::I(a), V::I(b)) => V::B(a >= b),
                    (BinOp::Eq, V::I(a), V::I(b)) => V::B(a == b),
                    (BinOp::Ne, V::I(a), V::I(b)) => V::B(a != b),
                    (BinOp::And, V::B(a), V::B(b)) => V::B(a && b),
                    (BinOp::Or, V::B(a), V::B(b)) => V::B(a || b),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
    matches!(eval(g, o), Some(V::B(true)))
}

/// Does `e` read only `params` (a cast or a parameter's `.len` is fine)?
fn only_params(e: &Expr, params: &HashSet<&str>) -> bool {
    only_names(e, params, false)
}

/// Parse one clause expression.
fn parse_clause(src: &str) -> Option<Expr> {
    let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
    let mut p = crate::parser::Parser::new(&tokens, src, "<suggestion>");
    p.parse_expr().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_conditions_are_exact_ranges() {
        let x = ident_expr("x");
        let c = |v| Expr::IntLit {
            value: v,
            span: 0..0,
        };
        assert_eq!(
            no_overflow(BinOp::Mul, &x, &c(2), "i32").as_deref(),
            Some("(x >= -1073741824) && (x <= 1073741823)")
        );
        assert_eq!(
            no_overflow(BinOp::Add, &x, &c(1), "i32").as_deref(),
            Some("x <= 2147483646")
        );
        assert_eq!(
            no_overflow(BinOp::Sub, &c(0), &x, "i64").as_deref(),
            Some("x >= -9223372036854775807")
        );
        let y = ident_expr("y");
        assert_eq!(
            no_overflow(BinOp::Add, &x, &y, "i32").as_deref(),
            Some(
                "((cast(i64, x) + cast(i64, y)) >= -2147483648) && \
                 ((cast(i64, x) + cast(i64, y)) <= 2147483647)"
            )
        );
        assert_eq!(no_overflow(BinOp::Mul, &x, &y, "i64"), None);
        assert_eq!(no_overflow(BinOp::Add, &x, &y, "u32"), None);
    }

    #[test]
    fn insertion_keeps_offsets() {
        let src = "fn f() -> i32 {\n    return 1;\n}\nfn g() -> i32 {\n    return 2;\n}\n";
        let s = |offset, clause: &str| Suggestion {
            function: "f".into(),
            kind: SuggestionKind::Ensures,
            clauses: vec![clause.into()],
            offset,
            line: 1,
            indent: String::new(),
            unblocks: Vec::new(),
        };
        let out = apply(src, &[s(0, "result == 1"), s(32, "result == 2")]);
        assert_eq!(
            out,
            "@ensures(result == 1)\nfn f() -> i32 {\n    return 1;\n}\n\
             @ensures(result == 2)\nfn g() -> i32 {\n    return 2;\n}\n"
        );
    }
}
