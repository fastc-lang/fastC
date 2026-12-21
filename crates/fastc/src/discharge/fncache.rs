//! Function-level proof cache (#26).
//!
//! The SMT-text cache in `cache.rs` saves the Z3 run for one query, but
//! still pays for building and encoding every obligation. This cache sits
//! one level up: it stores the finished obligation records of a whole
//! function, so an unchanged function is not re-encoded or re-solved at all.
//!
//! ## Key
//!
//! SHA-256 over, separated by NUL bytes:
//!
//! - a format tag and the compiler identity
//!   ([`crate::build_cache::compiler_id`]: crate version plus the size and
//!   mtime of the `fastc` executable),
//! - the solver configuration: whether the SMT and syntactic tiers run, Z3's
//!   per-query resource limit (`rlimit`), and the Z3 binary
//!   ([`super::SmtBackend::identity`]: its version and size, not its path,
//!   or `none`, #226). The wall-clock safety net is not in the key: a function whose
//!   queries hit it is not stored at all,
//! - the function's effective verification level,
//! - the function's mangled name and its canonical source
//!   ([`crate::fmt::fn_to_source`], so whitespace, comments and spans don't
//!   matter), its `@requires` / `@ensures` clauses and `@verify` level,
//! - the typechecker's types for the function's expressions
//!   ([`crate::typecheck::FnTypes::fingerprint`]). Verification reads them
//!   (VIR is built from the typed AST), and they can change without the
//!   function's text changing: a struct field or a const declared
//!   elsewhere changes type. Only the order of the types counts, not
//!   their positions, so moving or re-indenting the function keeps the key,
//! - the signature and contracts of every function it may call. "May call"
//!   is any function whose name appears as an identifier in the body or
//!   contracts. That over-approximates the call graph (a local named like a
//!   function also counts), which can only cost a spurious miss, never a
//!   stale hit,
//! - the refinements it depends on (#22): the refined aliases in its own
//!   signature and flows and in its callees' signatures, each with its base
//!   type and predicate text. The AST verification sees has every alias
//!   expanded, so without this, weakening a predicate would leave stale
//!   proofs in the cache,
//! - the value of every literal constant in the program. VIR reads
//!   constants by value, and a constant's value can change without the
//!   function's text changing,
//! - the callee `@ensures` clauses its model assumes after calls (#87),
//!   as lowered. Whether a clause may be assumed depends on the callee's
//!   level and body, not only its signature,
//! - whether safety-check obligations (#63, #88) are generated.
//!
//! Editing a function therefore re-proves it, and re-proves a caller only
//! when the edit changed the function's signature or contracts.
//!
//! ## Layout
//!
//! ```text
//! .fastc/cache/queries/discharge/<hex key>.json
//! ```
//!
//! Each file holds the function's obligation records: id, function, clause
//! kind, index, status, tier, reason, counterexample model, suggested
//! `@requires`, level and span. Spans are stored relative to the start of
//! the function for reference; on a hit the spans come from the current
//! AST, because the key deliberately ignores positions.
//!
//! A record that doesn't parse, or doesn't line up with the obligations the
//! function produces now, is a miss. Deleting the directory is always safe.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::{ContractObligation, DischargeConfig, ObligationKind, Status, Tier};
use crate::ast::{Expr, FnDecl};
use crate::verify::VerifyLevel;

/// Bumped whenever the key inputs or the record format change.
const FORMAT: &str = "fastc-fn-proof-v6";

/// Program-wide key inputs beyond the function itself.
pub(super) struct Extra<'a> {
    pub refinements: Option<&'a crate::refine::Refinements>,
    pub consts: &'a HashMap<String, crate::vir::Expr>,
    /// The length of every slice constant (#155).
    pub slice_consts: &'a HashMap<String, i128>,
    /// The callee `@ensures` clauses the function's model assumes (#87).
    pub assumed: &'a [(String, usize, crate::vir::Expr)],
    /// Are safety-check obligations generated (#63, #88)?
    pub checks: bool,
}

thread_local! {
    static HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MISSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Function-cache hits and misses on this thread so far.
pub(super) fn counters() -> (usize, usize) {
    (HITS.with(|c| c.get()), MISSES.with(|c| c.get()))
}

pub(super) fn count_hit() {
    HITS.with(|c| c.set(c.get() + 1));
}

pub(super) fn count_miss() {
    MISSES.with(|c| c.set(c.get() + 1));
}

/// The entry for `key`, relative to a proof cache directory
/// ([`crate::cache_admin::ProofCacheDirs`]).
fn rel_path(key: &str) -> PathBuf {
    Path::new("queries")
        .join("discharge")
        .join(format!("{}.json", key))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Every function in the file under its last name segment, for looking up
/// the contracts of possible callees.
pub(super) type FnIndex<'a> = HashMap<&'a str, Vec<(String, &'a FnDecl)>>;

/// Index `fns` (mangled name, declaration) by bare function name.
pub(super) fn index<'a>(fns: &[(String, &'a FnDecl)]) -> FnIndex<'a> {
    let mut out: FnIndex<'a> = HashMap::new();
    for (mangled, f) in fns {
        out.entry(f.name.as_str())
            .or_default()
            .push((mangled.clone(), *f));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

/// The parts of a function other functions' proofs may depend on: its
/// signature and its contracts.
fn interface(f: &FnDecl) -> String {
    let mut s = String::new();
    for p in &f.params {
        s.push_str(&format!("{}:{:?},", p.name, p.ty));
    }
    s.push_str(&format!("->{:?}", f.return_type));
    for r in &f.requires {
        s.push_str("\u{1}requires ");
        s.push_str(&crate::fmt::expr_to_source(r));
    }
    for e in &f.ensures {
        s.push_str("\u{1}ensures ");
        s.push_str(&crate::fmt::expr_to_source(e));
    }
    s
}

/// Identifiers in a piece of canonical source.
fn identifiers(src: &str, out: &mut BTreeSet<String>) {
    for tok in crate::lexer::Lexer::new(src) {
        if let crate::lexer::Token::Ident(name) = tok.node {
            out.insert(name);
        }
    }
}

/// The solver part of the key: which tiers run, Z3's resource limit and
/// the Z3 binary. Computed once per discharge pass. The wall-clock
/// safety net is not part of it: a record is only stored when no query
/// hit it ([`storable`]), and then it did not affect any verdict.
pub(super) fn solver_identity(cfg: &DischargeConfig, smt: Option<&super::SmtBackend>) -> String {
    format!(
        "smt={} syntactic={} rlimit={} z3={}",
        cfg.enable,
        cfg.syntactic,
        cfg.smt_rlimit,
        smt.map(|b| b.identity()).unwrap_or_else(|| "off".into())
    )
}

/// May these obligations be stored as a function's record? Not when a
/// query hit the wall-clock safety net: that verdict reflects machine
/// load, and caching it would make the next build repeat it.
pub(super) fn storable(obs: &[&ContractObligation]) -> bool {
    !obs.iter().any(|o| {
        matches!(
            o.status,
            Status::Unknown {
                timed_out: true,
                ..
            }
        )
    })
}

/// Cache key of one function. See the module docs for what goes in.
pub(super) fn key(
    f: &FnDecl,
    mangled: &str,
    level: VerifyLevel,
    solver: &str,
    types: Option<&str>,
    fns: &FnIndex<'_>,
    extra: &Extra<'_>,
) -> String {
    let text = crate::fmt::fn_to_source(f);
    let contracts: Vec<String> = f
        .requires
        .iter()
        .map(|e| format!("requires {}", crate::fmt::expr_to_source(e)))
        .chain(
            f.ensures
                .iter()
                .map(|e| format!("ensures {}", crate::fmt::expr_to_source(e))),
        )
        .collect();

    let mut names = BTreeSet::new();
    identifiers(&text, &mut names);
    for c in &contracts {
        identifiers(c, &mut names);
    }
    let mut callees = String::new();
    let mut callee_names = Vec::new();
    for name in &names {
        for (callee, g) in fns.get(name.as_str()).into_iter().flatten() {
            callees.push_str(callee);
            callees.push('\u{1}');
            callees.push_str(&interface(g));
            callees.push('\u{2}');
            callee_names.push(callee.clone());
        }
    }
    let refine = extra
        .refinements
        .map(|r| r.fingerprint(mangled, &callee_names))
        .unwrap_or_default();
    let mut consts: Vec<String> = extra
        .consts
        .iter()
        .map(|(k, v)| format!("{}={:?}", k, v))
        .chain(
            extra
                .slice_consts
                .iter()
                .map(|(k, n)| format!("{}=slice len {}", k, n)),
        )
        .collect();
    consts.sort();
    let consts = consts.join(",");
    let assumed = format!("{:?} checks={}", extra.assumed, extra.checks);

    let parts = [
        FORMAT,
        crate::build_cache::compiler_id(),
        solver,
        level.as_str(),
        mangled,
        &text,
        &contracts.join("\u{1}"),
        &format!("{:?}", f.verify),
        types.unwrap_or("untyped"),
        &callees,
        &refine,
        &consts,
        &assumed,
    ];
    hex(&crate::db::sha256(parts.join("\u{0}").as_bytes()))
}

fn kind_str(k: ObligationKind) -> &'static str {
    k.as_str()
}

fn record(ob: &ContractObligation, fn_start: usize) -> serde_json::Value {
    let (status, tier, reason, model) = match &ob.status {
        Status::Proven { tier } => (
            "proven",
            Some(match tier {
                Tier::Syntactic => "syntactic",
                Tier::Interval => "interval",
                Tier::Smt => "smt",
            }),
            None,
            None,
        ),
        Status::Runtime { reason } => ("runtime", None, Some(reason), None),
        Status::Unknown { reason, .. } => ("unknown", None, Some(reason), None),
        Status::Disproved { reason, model } => ("disproved", None, Some(reason), Some(model)),
    };
    serde_json::json!({
        "id": ob.id,
        "function": ob.function,
        "kind": kind_str(ob.kind),
        "index": ob.index,
        "status": status,
        "tier": tier,
        "reason": reason,
        "model": model,
        "suggestion": ob.suggestion.as_ref().map(crate::fmt::expr_to_source),
        "level": ob.level.as_str(),
        "span": [
            ob.span.start.saturating_sub(fn_start),
            ob.span.end.saturating_sub(fn_start)
        ],
    })
}

/// Write the records of one function. Errors are ignored: the cache is
/// only an optimization.
pub(super) fn store(
    project_root: &Path,
    key: &str,
    function: &str,
    fn_start: usize,
    obligations: &[&ContractObligation],
) {
    let doc = serde_json::json!({
        "format": FORMAT,
        "function": function,
        "obligations": obligations.iter().map(|o| record(o, fn_start)).collect::<Vec<_>>(),
    });
    let path = crate::cache_admin::ProofCacheDirs::for_root(project_root)
        .write
        .join(rel_path(key));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Write then rename, so a concurrent reader never sees half a record.
    // The temporary name is unique per process and call, so processes
    // sharing a cache (`FASTC_CACHE_DIR`) never write the same file.
    let _ = crate::build_cache::write_atomic(&path, &doc.to_string());
}

/// Read the records stored under `key`, if any: in the project's
/// `.fastc/cache`, or in the shared cache `FASTC_CACHE_DIR` names.
pub(super) fn lookup(project_root: &Path, key: &str) -> Option<Vec<serde_json::Value>> {
    // A hit refreshes the mtime, so `fastc cache clean` evicts LRU.
    crate::cache_admin::ProofCacheDirs::for_root(project_root).find(&rel_path(key), |path| {
        let text = std::fs::read_to_string(path).ok()?;
        let doc: serde_json::Value = serde_json::from_str(&text).ok()?;
        if doc["format"].as_str()? != FORMAT {
            return None;
        }
        doc["obligations"].as_array().cloned()
    })
}

fn parse_expr(src: &str) -> Option<Expr> {
    let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
    crate::parser::Parser::new(&tokens, src, "<cache>")
        .parse_expr()
        .ok()
}

/// Overlay cached records onto freshly built (unproven) obligations. The
/// obligations must match the records one for one, by id, owner, kind and
/// index; otherwise nothing is changed and `false` is returned (a miss).
pub(super) fn apply(records: &[serde_json::Value], obs: &mut [&mut ContractObligation]) -> bool {
    if records.len() != obs.len() {
        return false;
    }
    let mut decoded = Vec::with_capacity(records.len());
    for (r, ob) in records.iter().zip(obs.iter()) {
        if r["id"].as_str() != Some(ob.id.as_str())
            || r["function"].as_str() != Some(ob.function.as_str())
            || r["kind"].as_str() != Some(kind_str(ob.kind))
            || r["index"].as_u64() != Some(ob.index as u64)
        {
            return false;
        }
        let reason = r["reason"].as_str().unwrap_or("").to_string();
        let status = match r["status"].as_str() {
            Some("proven") => Status::Proven {
                tier: match r["tier"].as_str() {
                    Some("syntactic") => Tier::Syntactic,
                    Some("interval") => Tier::Interval,
                    Some("smt") => Tier::Smt,
                    _ => return false,
                },
            },
            Some("runtime") => Status::Runtime { reason },
            Some("unknown") => Status::Unknown {
                reason,
                timed_out: false,
            },
            Some("disproved") => {
                let Ok(model) =
                    serde_json::from_value::<BTreeMap<String, String>>(r["model"].clone())
                else {
                    return false;
                };
                Status::Disproved { reason, model }
            }
            _ => return false,
        };
        let suggestion = match r["suggestion"].as_str() {
            Some(s) => match parse_expr(s) {
                Some(e) => Some(e),
                None => return false,
            },
            None => None,
        };
        let Some(level) = r["level"].as_str().and_then(|l| l.parse().ok()) else {
            return false;
        };
        decoded.push((status, suggestion, level));
    }
    for (ob, (status, suggestion, level)) in obs.iter_mut().zip(decoded) {
        ob.status = status;
        ob.suggestion = suggestion;
        ob.level = level;
    }
    true
}
