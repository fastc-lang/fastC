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
//!   or `none`, #226), with the solver mode and cvc5's identity when the
//!   mode runs it (#90). The wall-clock safety net is not in the key: a
//!   function whose queries hit it is not stored at all, and neither is
//!   one with a query the solvers disagreed on,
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
//!   is any function a name in the body or contracts may refer to. A
//!   qualified path `a::b::f` (resolve rewrites every reference to a module
//!   item to its canonical path) may refer to the function mangled
//!   `a__b__f`, which is the one verification looks up, or to any function
//!   whose mangled name ends in `__a__b__f`; when there is none, it counts
//!   as the bare name `f`. A bare name `f` may refer to any function named
//!   `f` in any module. That over-approximates the call graph (a local
//!   named like a function also counts), which can only cost a spurious
//!   miss, never a stale hit. Bare-name matching alone made the key of a
//!   function calling `m::new` carry the contracts of every module's `new`,
//!   quadratic in the number of modules (#231),
//! - the refinements it depends on (#22): the refined aliases in its own
//!   signature and flows and in its callees' signatures, each with its base
//!   type and predicate text. The AST verification sees has every alias
//!   expanded, so without this, weakening a predicate would leave stale
//!   proofs in the cache,
//! - the value of every literal constant in the program. VIR reads
//!   constants by value, and a constant's value can change without the
//!   function's text changing,
//! - every enum with payloads, with its variants in order (RFC 0011). VIR
//!   models such a value by its tag, the index of its variant, and treats
//!   every tag from the last index up as the last variant, so adding,
//!   removing or reordering a variant can change a verdict without the
//!   function's text changing,
//! - the callee `@ensures` clauses its model assumes after calls (#87),
//!   as lowered. Whether a clause may be assumed depends on the callee's
//!   level and body, not only its signature,
//! - the callees whose calls keep slice elements because they never write
//!   memory (RFC 0012, [`crate::vir::Function::pure_callees`]): also a
//!   property of their bodies, so a callee that starts writing a slice
//!   re-proves its callers,
//! - the functions inlined into its specifications (RFC 0023), with their
//!   definitions: a callee whose body changes re-proves every function
//!   whose clauses call it,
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
const FORMAT: &str = "fastc-fn-proof-v14";

/// Program-wide key inputs beyond the function itself.
pub(super) struct Extra<'a> {
    pub refinements: Option<&'a crate::refine::Refinements>,
    /// [`consts_text`] of the program's constants, the length of every
    /// slice constant (#155) and the variants of every enum with payloads
    /// (RFC 0011).
    pub consts_text: &'a str,
    /// The callee `@ensures` clauses the function's model assumes (#87).
    pub assumed: &'a [(String, usize, crate::vir::Expr)],
    /// The callees whose calls keep slice elements (RFC 0012).
    pub pure_callees: &'a [String],
    /// The callees inlined into its specifications, with their
    /// definitions (RFC 0023).
    pub inlined: &'a [String],
    /// Are safety-check obligations generated (#63, #88)?
    pub checks: bool,
}

/// The value of every literal constant in the program, as key text:
/// computed once per discharge pass, not once per function.
pub(super) fn consts_text(
    consts: &HashMap<String, crate::vir::Expr>,
    slice_consts: &HashMap<String, i128>,
    enums: &HashMap<String, crate::ast::EnumDecl>,
) -> String {
    let mut out: Vec<String> = consts
        .iter()
        .map(|(k, v)| format!("{}={:?}", k, v))
        .chain(
            slice_consts
                .iter()
                .map(|(k, n)| format!("{}=slice len {}", k, n)),
        )
        .chain(
            enums
                .iter()
                .filter(|(_, d)| crate::typecheck::has_payload(d))
                .map(|(k, d)| {
                    let variants: Vec<String> = d
                        .variants
                        .iter()
                        .map(|v| match &v.fields {
                            Some(f) => format!(
                                "{}({})",
                                v.name,
                                f.iter()
                                    .map(|t| t.to_string())
                                    .collect::<Vec<_>>()
                                    .join(",")
                            ),
                            None => v.name.clone(),
                        })
                        .collect();
                    format!("enum {}={}", k, variants.join("|"))
                }),
        )
        .collect();
    out.sort();
    out.join(",")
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

/// Add hits and misses counted on other threads to this thread's.
pub(super) fn add_counts(hits: usize, misses: usize) {
    HITS.with(|c| c.set(c.get() + hits));
    MISSES.with(|c| c.set(c.get() + misses));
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

/// Every function in the file, for looking up the contracts of possible
/// callees: mangled names by last name segment, and each function's
/// [`interface`] text, computed once per discharge pass.
pub(super) struct FnIndex<'a> {
    /// Mangled names (sorted) of the functions with each bare name.
    by_name: HashMap<&'a str, Vec<String>>,
    /// The [`interface`] of each function, by mangled name, computed the
    /// first time a key needs it: a build that proves one module of 200
    /// needs a few (#231).
    interfaces: HashMap<String, (&'a FnDecl, std::sync::OnceLock<String>)>,
}

/// Index `fns` (mangled name, declaration) by bare function name.
pub(super) fn index<'a>(fns: &[(String, &'a FnDecl)]) -> FnIndex<'a> {
    let mut by_name: HashMap<&'a str, Vec<String>> = HashMap::new();
    let mut interfaces = HashMap::with_capacity(fns.len());
    for (mangled, f) in fns {
        by_name
            .entry(f.name.as_str())
            .or_default()
            .push(mangled.clone());
        // Two functions with one mangled name (a program resolve
        // rejects) keep the first interface; the second's callers then
        // see it as a callee too, through `by_name`.
        interfaces
            .entry(mangled.clone())
            .or_insert_with(|| (*f, std::sync::OnceLock::new()));
    }
    for v in by_name.values_mut() {
        v.sort();
        v.dedup();
    }
    FnIndex {
        by_name,
        interfaces,
    }
}

impl FnIndex<'_> {
    /// The mangled names of the functions the name `path` (`f` or
    /// `a::b::f`) may refer to, added to `out`. See the module docs.
    fn may_call(&self, path: &str, out: &mut BTreeSet<String>) {
        let last = path.rsplit("::").next().unwrap_or(path);
        let Some(all) = self.by_name.get(last) else {
            return;
        };
        if path.contains("::") {
            let mangled = path.replace("::", "__");
            let suffix = format!("__{}", mangled);
            let mut matched = false;
            for m in all
                .iter()
                .filter(|m| **m == mangled || m.ends_with(&suffix))
            {
                out.insert(m.clone());
                matched = true;
            }
            if matched {
                return;
            }
        }
        out.extend(all.iter().cloned());
    }
}

/// The parts of a function other functions' proofs may depend on: its
/// signature, contracts and whether its body can be a length accessor.
fn interface(f: &FnDecl) -> String {
    let mut s = String::new();
    for p in &f.params {
        s.push_str(&format!("{}:{:?},", p.name, p.ty));
    }
    s.push_str(&format!("->{:?}", f.return_type));
    if crate::vir::lower::has_len_accessor_body(f) {
        s.push_str("\u{1}length-accessor");
    }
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

/// Names in a piece of canonical source: every maximal path
/// `a::b::f` of identifiers joined by `::`, and every lone identifier,
/// except the name a `fn` declares, which refers to nothing. (A
/// recursive call names the function again, and counts.) Counting the
/// declared name made every function's key carry the contracts of each
/// same-named function in every other module (#231).
fn identifiers(src: &str, out: &mut BTreeSet<String>) {
    use crate::lexer::Token;
    let mut path = String::new();
    // Was the previous token `::` continuing `path`?
    let mut joined = false;
    // Was the previous token `fn`?
    let mut declares = false;
    for tok in crate::lexer::Lexer::new(src) {
        let after_fn = std::mem::replace(&mut declares, matches!(tok.node, Token::Fn));
        match tok.node {
            Token::Ident(_) if after_fn => {
                if !path.is_empty() {
                    out.insert(std::mem::take(&mut path));
                }
                joined = false;
            }
            Token::Ident(name) => {
                if !joined && !path.is_empty() {
                    out.insert(std::mem::take(&mut path));
                }
                if joined {
                    path.push_str("::");
                }
                path.push_str(&name);
                joined = false;
            }
            Token::ColonColon if !path.is_empty() && !joined => joined = true,
            _ => {
                if !path.is_empty() {
                    out.insert(std::mem::take(&mut path));
                }
                joined = false;
            }
        }
    }
    if !path.is_empty() {
        out.insert(path);
    }
}

/// The solver part of the key: which tiers run, Z3's resource limit and
/// the ceiling of adaptive effort, and the Z3 binary. Computed once per discharge pass. The wall-clock
/// safety net is not part of it: a record is only stored when no query
/// hit it ([`storable`]), and then it did not affect any verdict.
pub(super) fn solver_identity(cfg: &DischargeConfig, smt: Option<&super::SmtBackend>) -> String {
    format!(
        "smt={} syntactic={} rlimit={} rlimit_max={} z3={}",
        cfg.enable,
        cfg.syntactic,
        cfg.smt_rlimit,
        cfg.rlimit_max(),
        smt.map(|b| b.identity()).unwrap_or_else(|| "off".into())
    )
}

/// May these obligations be stored as a function's record? Not when a
/// query hit the wall-clock safety net: that verdict reflects machine
/// load, and caching it would make the next build repeat it. Nor when
/// the solvers disagreed on one (#90): that is re-checked on every build.
pub(super) fn storable(obs: &[&ContractObligation]) -> bool {
    !obs.iter().any(|o| {
        o.status.is_disagreement()
            || matches!(
                o.status,
                Status::Unknown {
                    timed_out: true,
                    ..
                }
            )
    })
}

/// Where every expression of `f` (its contract clauses, examples and
/// body) is, relative to the start of `f`: a fingerprint, and the set of
/// absolute spans. A record holding its obligations (RFC 0015 phase 2) is
/// stored only when each obligation's span is one of these, and its key
/// has the fingerprint, so a reformatted function is proven again rather
/// than reported at stale positions.
pub(super) fn positions(f: &FnDecl) -> (String, std::collections::HashSet<(usize, usize)>) {
    let mut exprs: Vec<&Expr> = f
        .requires
        .iter()
        .chain(f.ensures.iter())
        .chain(f.examples.iter())
        .collect();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut set = std::collections::HashSet::new();
    let mut text = String::new();
    let anchor = f.span.start as i64;
    for e in exprs {
        crate::vir::lower::visit(e, &mut |x| {
            let span = x.span();
            set.insert((span.start, span.end));
            text.push_str(&format!(
                "{},{};",
                span.start as i64 - anchor,
                span.end as i64 - anchor
            ));
        });
    }
    (text, set)
}

/// The key of a record holding a function's obligations themselves
/// ([`full_record`]): the function's key and where its expressions are
/// ([`positions`]), so a moved or reformatted function finds its statuses
/// under [`key`] but not stale spans under this one.
pub(super) fn full_key(key: &str, positions: &str) -> String {
    hex(&crate::db::sha256(
        format!("{}\u{0}full\u{0}{}", key, positions).as_bytes(),
    ))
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
    let mut may_call = BTreeSet::new();
    for name in &names {
        fns.may_call(name, &mut may_call);
    }
    let mut callees = String::new();
    let mut callee_names = Vec::with_capacity(may_call.len());
    for callee in may_call {
        callees.push_str(&callee);
        callees.push('\u{1}');
        callees.push_str(
            fns.interfaces
                .get(&callee)
                .map_or("", |(f, text)| text.get_or_init(|| interface(f)).as_str()),
        );
        callees.push('\u{2}');
        callee_names.push(callee);
    }
    let refine = extra
        .refinements
        .map(|r| r.fingerprint(mangled, &callee_names))
        .unwrap_or_default();
    let consts = extra.consts_text;
    let assumed = format!(
        "{:?} pure={:?} checks={} inlined={:?}",
        extra.assumed, extra.pure_callees, extra.checks, extra.inlined
    );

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
        consts,
        &assumed,
    ];
    hex(&crate::db::sha256(parts.join("\u{0}").as_bytes()))
}

/// The obligations of a function as records with their spans relative to
/// the function's start `anchor` (RFC 0015 phase 2), when every span is in
/// the function's file `file` and is the span of one of its expressions
/// (`spans`, see [`positions`]); `None` otherwise.
pub(super) fn full_record(
    own: &[ContractObligation],
    sites: &[ContractObligation],
    safety: &[ContractObligation],
    anchor: usize,
    file: &std::ops::Range<usize>,
    spans: &std::collections::HashSet<(usize, usize)>,
) -> Option<serde_json::Value> {
    let files = super::record::Files::anchored(anchor, file.start, file.end);
    let recs = |v: &[ContractObligation]| -> Option<Vec<super::record::ObRec>> {
        v.iter()
            .map(|o| {
                let synthetic = o.span.start == 0 && o.span.end == 0;
                (synthetic || spans.contains(&(o.span.start, o.span.end)))
                    .then(|| super::record::ObRec::of(o, &files))
                    .flatten()
            })
            .collect()
    };
    serde_json::to_value((recs(own)?, recs(sites)?, recs(safety)?)).ok()
}

/// The obligations of a [`full_record`], for the function starting at
/// `anchor`.
pub(super) type Full = (
    Vec<ContractObligation>,
    Vec<ContractObligation>,
    Vec<ContractObligation>,
);

/// Decode a [`full_record`] for the function starting at `anchor`.
pub(super) fn load_full(full: &serde_json::Value, anchor: usize) -> Option<Full> {
    type Recs = (
        Vec<super::record::ObRec>,
        Vec<super::record::ObRec>,
        Vec<super::record::ObRec>,
    );
    let (own, sites, safety): Recs = serde_json::from_value(full.clone()).ok()?;
    let files = super::record::Files::anchored(anchor, 0, usize::MAX);
    let mut parse = |text: &str| super::record::parse_expr(text);
    let load = |v: &[super::record::ObRec], parse: &mut dyn FnMut(&str) -> Option<Expr>| {
        v.iter()
            .map(|o| o.load(&files, parse))
            .collect::<Option<Vec<_>>>()
    };
    Some((
        load(&own, &mut parse)?,
        load(&sites, &mut parse)?,
        load(&safety, &mut parse)?,
    ))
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
        // A retained check keeps its solver evidence (`solver_model`).
        Status::Runtime { reason } => (
            "runtime",
            None,
            Some(reason),
            Some(&ob.runtime_model).filter(|m| !m.is_empty()),
        ),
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
        "solvers": ob.solvers,
        "effort": ob.effort.map(|e| [e.rlimit, e.base]),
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
    full: Option<(String, serde_json::Value)>,
) {
    if let Some((full_key, full)) = full {
        write(
            project_root,
            &full_key,
            &serde_json::json!({ "format": FORMAT, "function": function, "full": full }),
        );
    }
    let doc = serde_json::json!({
        "format": FORMAT,
        "function": function,
        "obligations": obligations.iter().map(|o| record(o, fn_start)).collect::<Vec<_>>(),
    });
    write(project_root, key, &doc);
}

fn write(project_root: &Path, key: &str, doc: &serde_json::Value) {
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
    read(project_root, key).and_then(|doc| doc["obligations"].as_array().cloned())
}

/// The [`full_record`] stored under `full_key`, if any.
pub(super) fn lookup_full(project_root: &Path, full_key: &str) -> Option<serde_json::Value> {
    read(project_root, full_key)
        .map(|mut doc| doc["full"].take())
        .filter(|f| !f.is_null())
}

fn read(project_root: &Path, key: &str) -> Option<serde_json::Value> {
    // A hit refreshes the mtime, so `fastc cache clean` evicts LRU.
    crate::cache_admin::ProofCacheDirs::for_root(project_root).find(&rel_path(key), |path| {
        let text = std::fs::read_to_string(path).ok()?;
        let doc: serde_json::Value = serde_json::from_str(&text).ok()?;
        (doc["format"].as_str()? == FORMAT).then_some(doc)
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
        let mut runtime_model = BTreeMap::new();
        let status = match r["status"].as_str() {
            Some("proven") => Status::Proven {
                tier: match r["tier"].as_str() {
                    Some("syntactic") => Tier::Syntactic,
                    Some("interval") => Tier::Interval,
                    Some("smt") => Tier::Smt,
                    _ => return false,
                },
            },
            Some("runtime") => {
                let model = match &r["model"] {
                    serde_json::Value::Null => BTreeMap::new(),
                    m => match serde_json::from_value::<BTreeMap<String, String>>(m.clone()) {
                        Ok(m) => m,
                        Err(_) => return false,
                    },
                };
                runtime_model = model;
                Status::Runtime { reason }
            }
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
        let Ok(solvers) = serde_json::from_value::<super::Answers>(r["solvers"].clone()) else {
            return false;
        };
        let effort = match &r["effort"] {
            serde_json::Value::Null => None,
            v => match serde_json::from_value::<[u64; 2]>(v.clone()) {
                Ok([rlimit, base]) => Some(super::Effort { rlimit, base }),
                Err(_) => return false,
            },
        };
        decoded.push((status, runtime_model, suggestion, level, solvers, effort));
    }
    for (ob, (status, runtime_model, suggestion, level, solvers, effort)) in
        obs.iter_mut().zip(decoded)
    {
        ob.status = status;
        ob.runtime_model = runtime_model;
        ob.suggestion = suggestion;
        ob.level = level;
        ob.solvers = solvers;
        ob.effort = effort;
    }
    true
}
