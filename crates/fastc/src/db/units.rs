//! Per-module queries (RFC 0015 phase 1): check a project's module files
//! from the interfaces of the modules they use, and skip the bodies of
//! the module files that have not changed since a successful check.
//!
//! ## Units
//!
//! A *unit* is one source file of a project: the entry file and every
//! module file the module loader expands. Three queries are answered per
//! unit, each a pure function of hashed inputs and persisted under the
//! project's proof cache directory (`.fastc/cache/queries/`, see
//! [`crate::cache_admin::ProofCacheDirs`]), so they survive across CLI
//! invocations and are shared like the proof cache:
//!
//! - **`unit(text)`** ([`UnitInfo`], keyed by the file's bytes): where the
//!   bodies of the file's functions are, the file's *function interface*
//!   (each function's attributes, contracts and signature, the whole text
//!   of a generic, pure function or potential length accessor), the *rest of its
//!   interface* (every other item with its function bodies cut out:
//!   structs, enums, constants, type aliases, `impl` and `trait` blocks,
//!   `extern` blocks, `use` and `mod` declarations), and the module names
//!   its paths mention.
//! - **`deps(u)`**: the units `u` may see through a path: the units a path
//!   in `u` mentions, the entry file and `u`'s enclosing modules, closed
//!   over the paths in those units' interfaces (a signature in `a` that
//!   names `b::T` lets `u` see `b::T` through `a`, as does `pub use`).
//! - **`check(u)`** ([`CheckRecord`]): what checking `u`'s function bodies
//!   contributes to the program's check, recorded after a successful one:
//!   each function's call edges, for the passes that follow calls across
//!   the program (`@noalloc`, `@panics`, `@purity`), and the
//!   misleading-contract lints of `fastc check`. Keyed by `u`'s bytes, the
//!   function interfaces of `deps(u)`, the rest-of-interface of *every*
//!   unit (types, impls and constants are looked up program-wide, some by
//!   bare name), the project's specs and manifest and the embedded data
//!   files it declares (RFC 0026), the compiler and the
//!   check configuration.
//!
//! ## Eliding bodies
//!
//! When `check(u)` hits, `u` is parsed with the inside of each function
//! body replaced by blanks (offsets and lines are kept), and every pass
//! skips those functions: the type checker does not check them, the Power
//! of 10 rules do not visit them, the call-graph passes take their call
//! edges from the record, and the lints are replayed from it. Everything
//! else about the program (every declaration, signature, contract, type
//! and generic body) is checked as before, so a body edit re-checks one
//! module, and a contract edit the modules that may call it.
//!
//! What may be elided is decided conservatively: a function with type
//! parameters keeps its body (it is instantiated into its callers), so
//! does a pure one (specifications inline it, RFC 0023), a file that
//! holds a closure is never elided (desugaring numbers closures across
//! the program), and only a successful check is recorded: a failing one is
//! re-run in full on the next check, so its diagnostics are those of a
//! clean run.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ast::{File, Item};
use crate::discharge::Lint;
use crate::discharge::record::{Files, ObRec, SpanRec};
use crate::lexer::{Span, Spanned, Token};

/// Bumped whenever the key inputs or a record format change.
pub(crate) const FORMAT: &str = "fastc-query-v10";

/// A body (the span of its block, braces included) that may be elided,
/// relative to the start of its file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ElidableFn {
    /// Start of the function's span (the `fn` keyword, or its first
    /// attribute after `pub`): how every pass finds the function.
    pub start: usize,
    /// The body's block, `{` to `}` inclusive.
    pub body: (usize, usize),
}

/// What a unit's bytes alone determine (the `unit(text)` query).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnitInfo {
    /// The file may be checked from its record at all (no closures).
    pub elidable: bool,
    /// The non-generic functions with a body, in source order.
    pub fns: Vec<ElidableFn>,
    /// SHA-256 (hex) of the file's function interface.
    pub fn_iface: String,
    /// SHA-256 (hex) of the rest of the file's interface.
    pub rest_iface: String,
    /// Every name used to qualify a path anywhere in the file (`a` and
    /// `b` in `a::b::f`), sorted.
    pub mentions: Vec<String>,
    /// The same, outside the elidable bodies only.
    pub iface_mentions: Vec<String>,
    /// A function is `@panics(never)` or has an `@example`: proving the
    /// program lowers it to C, which needs every body.
    pub proofs: bool,
}

/// One unit of the program being checked.
#[derive(Debug, Clone)]
pub struct Unit {
    /// The file's path as the loader found it.
    pub path: String,
    /// The path relative to the project root, `/`-separated: part of keys.
    pub rel: String,
    /// The module path the file is loaded at; empty for the entry file.
    pub modpath: Vec<String>,
    /// Offset of the file's first byte in the merged AST's spans.
    pub base: usize,
    /// The file's text.
    pub text: Arc<str>,
    /// SHA-256 (hex) of the text.
    pub text_hash: String,
    pub info: UnitInfo,
    /// Parsed with its elidable bodies blanked.
    pub blanked: bool,
    /// The prelude, which every program includes: its key is the
    /// compiler's, and no module sees it through a path.
    pub prelude: bool,
}

/// A function's contribution to a check, as recorded.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FnSummary {
    /// Calls the `@noalloc` pass follows ([`crate::noalloc_check`]).
    pub noalloc_calls: Vec<String>,
    /// Calls the `@panics` / `@purity` pass follows
    /// ([`crate::annotation_check`]).
    pub annot_calls: Vec<String>,
    /// The function's misleading-contract lints.
    pub lints: Vec<LintRec>,
    /// What proving it contributed (`fastc prove`, RFC 0015 phase 2).
    pub prove: Option<ProveSummary>,
}

/// A function's contribution to a proof of the program, as recorded.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProveSummary {
    /// Its contract obligations, call-site obligations and safety checks,
    /// as discharge produced them (before levels and entry checks are
    /// decided program-wide).
    own: Vec<ObRec>,
    sites: Vec<ObRec>,
    safety: Vec<ObRec>,
    /// [`crate::vir::lower::params_stable`] of the function: whether its
    /// callers may assume its `@ensures` (#87).
    params_stable: bool,
    /// None if a write or indirect call is possible locally. Otherwise
    /// these are the direct callees whose effects must be recomputed.
    memory_calls: Option<Vec<String>>,
    /// Memory effects observed at direct calls with live slice elements.
    memory_deps: std::collections::BTreeMap<String, bool>,
    /// The direct calls in its body, for entry-check removal (#87):
    /// span, callee as written after qualification, its last segment.
    calls: Vec<(SpanRec, String, String)>,
    /// Names its body uses other than as a callee.
    values: Vec<String>,
    /// `unsafe` blocks in its body and the paths it uses, for the trust
    /// surface (#178).
    unsafe_blocks: usize,
    uses: Vec<String>,
    /// Why the verifier does not model its body, when that is recorded
    /// (`DischargeReport::unmodelled`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unmodelled: Option<String>,
    /// The calls in its body as the allocation pass reads them (#295).
    alloc: Vec<CallRec>,
    /// What the termination pass found in its body (#294).
    term: TermRec,
    /// The instantiations of generic functions its body asks for, as
    /// monomorphisation found them: `(function, type arguments)`. A body
    /// proven from its record is blank, so they are asked for from here
    /// (the allocation and termination passes and the proofs of generic
    /// functions read the specialisations).
    instances: Vec<(String, Vec<String>)>,
    /// For a build: its C, and what lowering it contributed to the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lowered: Option<LoweredRec>,
}

/// A function's C as a build lowered it, with everything else its body
/// contributed to the program (RFC 0015, #231): what lets a build take an
/// unchanged module's C from its record instead of from its blank bodies.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoweredRec {
    /// The body as emitted, with what each whole-file pass reads of it.
    body: crate::lower::Verbatim,
    /// Its `bytes("...")` buffers: `(name, value)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    buffers: Vec<(String, String)>,
    /// What the residual-trap check (RFC 0014) reads of its C.
    facts: FactsRec,
    #[serde(default, skip_serializing_if = "is_false")]
    musttail: bool,
    /// [`crate::lower::Lower::lowering_context`] when it was lowered.
    context: String,
    /// The names its body uses as values, as the refinement pass found
    /// them (a function whose name is used as a value checks its refined
    /// parameters on entry).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    values: Vec<String>,
    /// The generic struct and enum instances its body names:
    /// `(mangled name, generic, type arguments)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    types: Vec<(String, String, Vec<String>)>,
}

/// [`crate::panics::CFacts`] as stored, without the name and span (the
/// declaration gives them).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct FactsRec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stack_limit: Option<u64>,
    #[serde(default, skip_serializing_if = "is_false")]
    never: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    user: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    elides_proven: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    entry_checks: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    proven_by_build: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    traps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calls: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    indirect: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    unsafe_code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program_level: Option<String>,
}

impl FactsRec {
    fn of(f: &crate::panics::CFacts) -> Self {
        Self {
            stack_limit: f.stack_limit,
            never: f.never,
            user: f.user,
            elides_proven: f.elides_proven,
            entry_checks: f.entry_checks,
            proven_by_build: f.proven_by_build,
            traps: f.traps.clone(),
            calls: f.calls.iter().cloned().collect(),
            indirect: f.indirect,
            unsafe_code: f.unsafe_code,
            program_level: f.program_level.map(|l| l.to_string()),
        }
    }

    fn load(&self) -> Option<crate::panics::CFacts> {
        Some(crate::panics::CFacts {
            stack_limit: self.stack_limit,
            c_name: String::new(),
            span: 0..0,
            never: self.never,
            user: self.user,
            elides_proven: self.elides_proven,
            entry_checks: self.entry_checks,
            proven_by_build: self.proven_by_build,
            traps: self.traps.clone(),
            calls: self.calls.iter().cloned().collect(),
            indirect: self.indirect,
            unsafe_code: self.unsafe_code,
            program_level: match &self.program_level {
                Some(l) => Some(l.parse().ok()?),
                None => None,
            },
        })
    }
}

impl LoweredRec {
    /// The record of a function a build lowered: `body` its emitted
    /// statements, `def` its definition, `art` what else it contributed,
    /// `facts` its trap facts, `context` its lowering context.
    pub fn new(
        body: String,
        def: &crate::lower::CFnDef,
        art: &crate::lower::FnArtifacts,
        facts: &crate::panics::CFacts,
        context: String,
    ) -> Self {
        Self {
            body: crate::lower::Verbatim {
                text: body,
                refs: crate::lower::body_refs(&def.body),
                used: crate::emit::body_used_idents(&def.body),
                generics: crate::lower::Lower::body_generics(&def.body),
                fn_ptrs: crate::emit::body_fn_ptrs(&def.body),
            },
            buffers: art
                .buffers
                .iter()
                .map(|b| (b.name.clone(), b.value.clone()))
                .collect(),
            facts: FactsRec::of(facts),
            musttail: art.musttail,
            context,
            values: Vec::new(),
            types: Vec::new(),
        }
    }
}

/// A call in a body, as the allocation and termination passes found it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CallRec {
    /// The callee as written, `None` for a call through a function
    /// pointer.
    #[serde(rename = "n", default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// What the callee was when recorded (see [`BodyCall::kind`]).
    #[serde(rename = "k")]
    kind: char,
    #[serde(rename = "x")]
    span: SpanRec,
    #[serde(rename = "l", default, skip_serializing_if = "is_false")]
    in_loop: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A termination blocker (`crate::termination::Blocker`) as stored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockerRec {
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    goal: String,
    detail: String,
    span: SpanRec,
}

/// What the termination pass found in a body (#294), as stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TermRec {
    calls: Vec<CallRec>,
    user: bool,
    loops: usize,
    loops_proven: usize,
    blocking: Vec<BlockerRec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scc: Option<Vec<String>>,
    obligations: Vec<ObRec>,
}

/// The `check(u)` query's record: one summary per [`UnitInfo::fns`]
/// entry, in the same order.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckRecord {
    pub fns: Vec<FnSummary>,
    /// Parameter stability of dependencies at proof time. Memory effects
    /// are validated per call against the current call graph instead.
    pub deps: Vec<(String, String)>,
}

/// A [`Lint`] as stored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LintRec {
    pub code: String,
    pub name: String,
    pub function: String,
    pub clause: Option<String>,
    pub index: Option<usize>,
    pub goal: String,
    pub message: String,
    pub method: String,
    pub counterexample: std::collections::BTreeMap<String, String>,
    span: SpanRec,
}

fn intern(s: &str, options: &[&'static str]) -> Option<&'static str> {
    options.iter().copied().find(|o| *o == s)
}

impl LintRec {
    fn from_lint(l: &Lint, files: &Files) -> Option<Self> {
        Some(Self {
            code: l.code.to_string(),
            name: l.name.to_string(),
            function: l.function.clone(),
            clause: l.clause.map(str::to_string),
            index: l.index,
            goal: l.goal.clone(),
            message: l.message.clone(),
            method: l.method.to_string(),
            counterexample: l.counterexample.clone(),
            span: files.store(&l.span)?,
        })
    }

    fn to_lint(&self, files: &Files) -> Option<Lint> {
        let (code, name) = crate::discharge::LINTS
            .iter()
            .find(|(c, n, _)| *c == self.code && *n == self.name)
            .map(|(c, n, _)| (*c, *n))?;
        let clause = match &self.clause {
            None => None,
            Some(c) => Some(intern(c, &["requires", "ensures", "type"])?),
        };
        Some(Lint {
            code,
            name,
            function: self.function.clone(),
            clause,
            index: self.index,
            goal: self.goal.clone(),
            message: self.message.clone(),
            method: intern(&self.method, &["smt", "syntactic"])?,
            counterexample: self.counterexample.clone(),
            span: files.load(&self.span)?,
        })
    }
}

/// Calls as stored; `None` when a span is outside every file.
fn store_calls(calls: &[BodyCall], files: &Files) -> Option<Vec<CallRec>> {
    calls
        .iter()
        .map(|c| {
            Some(CallRec {
                name: c.name.clone(),
                kind: c.kind,
                span: files.store(&c.span)?,
                in_loop: c.in_loop,
            })
        })
        .collect()
}

/// A function's recorded C, decoded ([`LoweredRec`]).
fn load_lowered(l: &LoweredRec) -> Option<ElidedLowered> {
    Some(ElidedLowered {
        body: std::sync::Arc::new(l.body.clone()),
        buffers: l
            .buffers
            .iter()
            .map(|(name, value)| crate::lower::CByteBuffer {
                name: name.clone(),
                value: value.clone(),
            })
            .collect(),
        facts: l.facts.load()?,
        musttail: l.musttail,
        context: l.context.clone(),
        values: l.values.clone(),
        types: l
            .types
            .iter()
            .map(|(mangled, generic, args)| {
                Some((
                    mangled.clone(),
                    (
                        generic.clone(),
                        args.iter().map(|a| parse_type(a)).collect::<Option<_>>()?,
                    ),
                ))
            })
            .collect::<Option<_>>()?,
    })
}

/// Stored calls back in this compilation's offsets.
fn load_calls(calls: &[CallRec], files: &Files) -> Option<Vec<BodyCall>> {
    calls
        .iter()
        .map(|c| {
            Some(BodyCall {
                name: c.name.clone(),
                kind: c.kind,
                span: files.load(&c.span)?,
                in_loop: c.in_loop,
            })
        })
        .collect()
}

impl BlockerRec {
    fn of(b: &crate::termination::Blocker, files: &Files) -> Option<Self> {
        Some(Self {
            kind: b.kind.to_string(),
            id: b.id.clone(),
            goal: b.goal.clone(),
            detail: b.detail.clone(),
            span: files.store(&b.span)?,
        })
    }

    fn load(&self, files: &Files) -> Option<crate::termination::Blocker> {
        Some(crate::termination::Blocker {
            kind: intern(
                &self.kind,
                &["loop", "recursion", "indirect_call", "callee", "level"],
            )?,
            id: self.id.clone(),
            goal: self.goal.clone(),
            detail: self.detail.clone(),
            span: files.load(&self.span)?,
        })
    }
}

/// Parse a stored type. A type declared in a module is named by its
/// path (`a::Maybe[bool]`, a generic enum instance asked for by a body in
/// `a`), which source does not spell, so `a :: Maybe` is read back as the
/// one name `a::Maybe`.
fn parse_type(src: &str) -> Option<crate::ast::TypeExpr> {
    let mut tokens: Vec<Spanned<Token>> = Vec::new();
    for t in crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect()) {
        if let [
            ..,
            Spanned {
                node: Token::Ident(_),
                ..
            },
            Spanned {
                node: Token::ColonColon,
                ..
            },
        ] = tokens.as_slice()
            && let Token::Ident(last) = &t.node
        {
            let sep = tokens.pop().expect("matched");
            let head = tokens.last_mut().expect("matched");
            if let Token::Ident(name) = &mut head.node
                && head.span.end == sep.span.start
                && sep.span.end == t.span.start
            {
                name.push_str("::");
                name.push_str(last);
                head.span.end = t.span.end;
                continue;
            }
            tokens.push(sep);
        }
        tokens.push(t);
    }
    crate::parser::Parser::new(&tokens, src, "<cache>")
        .parse_type()
        .ok()
}

/// `t` as source, if parsing it gives `t` back.
fn type_source(t: &crate::ast::TypeExpr) -> Option<String> {
    let text = crate::fmt::type_to_source(t);
    (parse_type(&text).as_ref() == Some(t)).then_some(text)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// SHA-256 of `bytes`, hex.
pub fn hash_hex(bytes: &[u8]) -> String {
    hex(&super::sha256(bytes))
}

/// The span of any item.
fn item_span(item: &Item) -> Span {
    match item {
        Item::Fn(f) => f.span.clone(),
        Item::Struct(s) => s.span.clone(),
        Item::Enum(e) => e.span.clone(),
        Item::Const(c) => c.span.clone(),
        Item::Opaque(o) => o.span.clone(),
        Item::Extern(e) => e.span.clone(),
        Item::Use(u) => u.span.clone(),
        Item::Mod(m) => m.span.clone(),
        Item::Impl(i) => i.span.clone(),
        Item::Trait(t) => t.span.clone(),
        Item::TypeAlias(a) => a.span.clone(),
    }
}

/// Is `f`'s body elidable: no type parameters, not `@purity(pure)`, and
/// no clause of its signature inside the body (a misplaced contract is
/// moved out of the body by the parser, with an error, but be safe).
///
/// A pure function (a `pred` is one) may be called from a specification
/// (RFC 0023): the verifier inlines its body into its callers' contracts,
/// and `crate::spec_calls` reads the body to decide that it terminates.
/// Like a generic body, it is part of the function interface, so editing
/// it re-checks the modules that may call it. The same holds for a
/// length accessor: VIR models the call from the exact return expression.
fn elidable_fn(f: &crate::ast::FnDecl) -> bool {
    if !f.generics.is_empty()
        || f.purity == Some(crate::ast::PurityLevel::Pure)
        || crate::vir::lower::has_len_accessor_body(f)
    {
        return false;
    }
    let body = &f.body.span;
    if body.end <= body.start + 1 {
        return false;
    }
    let inside = |s: &Span| s.start < body.end && s.end > body.start;
    let mut clause_spans: Vec<Span> = f
        .requires
        .iter()
        .chain(f.ensures.iter())
        .chain(f.examples.iter())
        .map(|e| e.span())
        .collect();
    if let Some(i) = &f.implements {
        clause_spans.push(i.span.clone());
    }
    if let Some(crate::ast::PanicsAnnot::On(e)) = &f.panics {
        clause_spans.push(e.span());
    }
    !clause_spans.iter().any(inside)
}

/// Collect the elidable functions of `items` (and of the inline modules
/// and impl blocks in them), and the extended range of every function
/// item: from the end of the item before it (so its attributes, `pub`
/// and doc comments are included) to its end. `prev_end` is where the
/// first item's range starts. Spans are absolute; `base` is subtracted.
fn walk_items(
    items: &[Item],
    mut prev_end: usize,
    base: usize,
    fns: &mut Vec<ElidableFn>,
    fn_ranges: &mut Vec<(usize, usize)>,
) {
    for item in items {
        let span = item_span(item);
        match item {
            Item::Fn(f) => {
                fn_ranges.push((prev_end.saturating_sub(base), f.span.end - base));
                if elidable_fn(f) {
                    fns.push(ElidableFn {
                        start: f.span.start - base,
                        body: (f.body.span.start - base, f.body.span.end - base),
                    });
                }
            }
            Item::Impl(block) => {
                for m in &block.methods {
                    if elidable_fn(m) {
                        fns.push(ElidableFn {
                            start: m.span.start - base,
                            body: (m.body.span.start - base, m.body.span.end - base),
                        });
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body
                    && m.inline
                {
                    walk_items(body, m.span.start, base, fns, fn_ranges);
                }
            }
            _ => {}
        }
        prev_end = span.end.max(prev_end);
    }
}

/// The [`UnitInfo`] of a fully parsed file: `tokens` and `file` as the
/// parser produced them (spans shifted by `base`), `closures` the number
/// of closures it parsed.
pub fn unit_info(
    text: &str,
    tokens: &[Spanned<Token>],
    file: &File,
    base: usize,
    closures: usize,
) -> UnitInfo {
    let mut fns = Vec::new();
    let mut fn_ranges = Vec::new();
    walk_items(&file.items, base, base, &mut fns, &mut fn_ranges);
    fns.sort_by_key(|f| f.start);
    // Classify each byte: 0 rest of the interface, 1 function interface,
    // 2 inside an elidable body.
    let bytes = text.as_bytes();
    let mut class = vec![0u8; bytes.len()];
    for (s, e) in &fn_ranges {
        let (s, e) = ((*s).min(bytes.len()), (*e).min(bytes.len()));
        class[s..e].fill(1);
    }
    for f in &fns {
        let (s, e) = (f.body.0 + 1, f.body.1.saturating_sub(1));
        if s < e && e <= bytes.len() {
            class[s..e].fill(2);
        }
    }
    let mut fn_text = Vec::with_capacity(bytes.len() / 2);
    let mut rest_text = Vec::with_capacity(bytes.len() / 2);
    let mut prev = 3u8;
    for (b, c) in bytes.iter().zip(&class) {
        match c {
            0 => {
                if prev != 0 {
                    rest_text.push(0);
                }
                rest_text.push(*b);
            }
            1 => {
                if prev != 1 {
                    fn_text.push(0);
                }
                fn_text.push(*b);
            }
            _ => {}
        }
        prev = *c;
    }
    let mut mentions = BTreeSet::new();
    let mut iface_mentions = BTreeSet::new();
    for w in tokens.windows(2) {
        if let (Token::Ident(name), Token::ColonColon) = (&w[0].node, &w[1].node) {
            mentions.insert(name.clone());
            let at = w[0].span.start.saturating_sub(base);
            if class.get(at).is_some_and(|c| *c != 2) {
                iface_mentions.insert(name.clone());
            }
        }
    }
    UnitInfo {
        proofs: crate::verify::needs_proofs(file),
        elidable: closures == 0,
        fns,
        fn_iface: hash_hex(&fn_text),
        rest_iface: hash_hex(&rest_text),
        mentions: mentions.into_iter().collect(),
        iface_mentions: iface_mentions.into_iter().collect(),
    }
}

/// `text` with the inside of every body of `info` blanked: every byte
/// but line breaks becomes a space, so offsets and line numbers stay.
pub fn blank(text: &str, info: &UnitInfo) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for f in &info.fns {
        let (s, e) = (f.body.0 + 1, f.body.1.saturating_sub(1));
        if s < e && e <= bytes.len() {
            for b in &mut bytes[s..e] {
                if *b != b'\n' && *b != b'\r' {
                    *b = b' ';
                }
            }
        }
    }
    // Only ASCII bytes were written over whole characters' bytes, and
    // the blanked ranges start and end at ASCII braces.
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

/// A function whose body was elided, as the passes see it.
#[derive(Debug, Clone, Default)]
pub struct ElidedFn {
    pub noalloc_calls: Vec<String>,
    pub annot_calls: Vec<String>,
    pub lints: Vec<Lint>,
    /// For a proof.
    pub prove: Option<ElidedProof>,
}

/// What a proof reads of an elided function, from its record.
#[derive(Debug, Clone, Default)]
pub struct ElidedProof {
    pub own: Vec<crate::discharge::ContractObligation>,
    pub sites: Vec<crate::discharge::ContractObligation>,
    pub safety: Vec<crate::discharge::ContractObligation>,
    pub params_stable: bool,
    pub memory_calls: Option<Vec<String>>,
    pub memory_deps: std::collections::BTreeMap<String, bool>,
    /// `(span, callee, last segment)` of each direct call in its body.
    pub calls: Calls,
    pub values: Vec<String>,
    pub unsafe_blocks: usize,
    pub uses: Vec<String>,
    pub unmodelled: Option<String>,
    /// The calls of its body for the allocation pass.
    pub alloc: Vec<BodyCall>,
    pub term: ElidedTermination,
    /// The generic instantiations its body asks for.
    pub instances: Vec<(String, Vec<crate::ast::TypeExpr>)>,
    /// For a build: its C and what lowering it contributed.
    pub lowered: Option<Arc<ElidedLowered>>,
}

/// What a build reads of an elided function's record to put its C back
/// ([`LoweredRec`]).
#[derive(Debug, Clone)]
pub struct ElidedLowered {
    pub body: std::sync::Arc<crate::lower::Verbatim>,
    pub buffers: Vec<crate::lower::CByteBuffer>,
    /// Its trap facts, but for its name and span.
    pub facts: crate::panics::CFacts,
    pub musttail: bool,
    pub context: String,
    /// The names its body uses as values (the refinement pass).
    pub values: Vec<String>,
    /// The generic struct and enum instances its body names.
    pub types: Vec<(String, (String, Vec<crate::ast::TypeExpr>))>,
}

/// `(span, callee, last segment)` of each direct call in a body.
pub type Calls = Vec<(Span, String, String)>;

/// A call in a body, as the allocation and termination passes classify
/// it: recorded with the function, so a body proven from its record still
/// has its calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyCall {
    /// The callee as written, `None` for a call through a function
    /// pointer (a local, a parameter, or any other expression).
    pub name: Option<String>,
    /// What the callee was when the call was found: `f` a function of the
    /// program, `e` an `extern` function, `b` anything else, `i` a call
    /// through a function pointer. A pass classifies a recorded call
    /// again, and the record does not hold ([`Elision::mark_stale`]) when
    /// the kind differs.
    pub kind: char,
    pub span: Span,
    /// Inside a loop (the allocation pass).
    pub in_loop: bool,
}

/// What the termination pass found in a body (#294): its calls, its
/// loops and recursion and their obligations, before the verdicts are
/// decided over the call graph.
#[derive(Debug, Clone, Default)]
pub struct ElidedTermination {
    pub calls: Vec<BodyCall>,
    /// A user function (its obligations are reported).
    pub user: bool,
    pub loops: usize,
    pub loops_proven: usize,
    /// Its loops' and recursive calls' blockers, in order.
    pub blocking: Vec<crate::termination::Blocker>,
    /// The functions of its recursive cycle, sorted, if it is in one: its
    /// recursion obligations hold only for the same cycle.
    pub scc: Option<Vec<String>>,
    /// Its termination obligations, as reported.
    pub obligations: Vec<crate::discharge::ContractObligation>,
}

/// What the passes contributed for a function of a unit being recorded.
#[derive(Debug, Clone, Default)]
struct Collected {
    noalloc_calls: Option<Vec<String>>,
    annot_calls: Option<Vec<String>>,
    lints: Vec<Lint>,
    outcome: Option<(
        Vec<crate::discharge::ContractObligation>,
        Vec<crate::discharge::ContractObligation>,
        Vec<crate::discharge::ContractObligation>,
    )>,
    unmodelled: Option<String>,
    params_stable: Option<bool>,
    memory: Option<Option<Vec<String>>>,
    memory_deps: std::collections::BTreeMap<String, bool>,
    calls: Option<(Calls, Vec<String>)>,
    trust: Option<(usize, Vec<String>)>,
    alloc: Option<Vec<BodyCall>>,
    term: Option<ElidedTermination>,
    instances: Option<Vec<(String, Vec<crate::ast::TypeExpr>)>>,
    lowered: Option<LoweredRec>,
    values: Vec<String>,
    types: Vec<(String, (String, Vec<crate::ast::TypeExpr>))>,
}

/// The elided functions of the program being checked, by the start of
/// their span, and what to collect for the units being recorded.
#[derive(Debug, Default)]
pub struct Elision {
    fns: HashMap<usize, Arc<ElidedFn>>,
    /// Absolute ranges of the units whose functions' contributions are
    /// collected for their records.
    collect: Vec<std::ops::Range<usize>>,
    collected: std::cell::RefCell<HashMap<usize, Collected>>,
    /// The prelude's text with its bodies blanked, when they are elided.
    prelude: Option<String>,
    /// Where each file of the program starts, for records' spans.
    files: Files,
    /// A proof (`fastc prove`) rather than a check.
    prove: bool,
    /// A build: records carry each function's C ([`LoweredRec`]).
    lower: bool,
    /// A record did not hold for this program (a pass found the program
    /// around an elided function changed in a way its record can't
    /// answer for): the proof runs again without eliding
    /// ([`Session::validate`]).
    stale: std::cell::Cell<bool>,
}

/// The prelude's items for the check running on this thread: with its
/// function bodies blanked when its record says they are elided (RFC 0015
/// phase 1b), else [`crate::prelude::prelude_items`].
pub fn prelude_items() -> Vec<Item> {
    if let Some(e) = elision()
        && let Some(text) = &e.prelude
        && let Ok((file, _)) = crate::deps::parse_at(
            text,
            crate::diag::files::PRELUDE_FILE,
            crate::diag::files::PRELUDE_BASE,
        )
    {
        return file.items;
    }
    crate::prelude::prelude_items()
}

impl Elision {
    /// The elided function starting at `start`, if any.
    pub fn get(&self, start: usize) -> Option<&ElidedFn> {
        self.fns.get(&start).map(|v| &**v)
    }

    /// Is any function elided?
    pub fn is_empty(&self) -> bool {
        self.fns.is_empty()
    }

    fn collecting(&self, start: usize) -> bool {
        self.collect.iter().any(|r| r.contains(&start))
    }

    /// Record the `@noalloc` call edges of the function at `start`.
    pub fn note_noalloc(&self, start: usize, calls: &[String]) {
        if self.collecting(start) {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .noalloc_calls = Some(calls.to_vec());
        }
    }

    /// Record the `@panics` / `@purity` call edges of the function at
    /// `start`.
    pub fn note_annot(&self, start: usize, calls: &[String]) {
        if self.collecting(start) {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .annot_calls = Some(calls.to_vec());
        }
    }

    /// Is this elision for a proof?
    pub fn proving(&self) -> bool {
        self.prove
    }

    /// Record the obligations discharge produced for the function at
    /// `start`: contract obligations, call sites, safety checks, and why
    /// its body is not modelled, when that is recorded.
    pub fn note_outcome(
        &self,
        start: usize,
        own: &[crate::discharge::ContractObligation],
        sites: &[crate::discharge::ContractObligation],
        safety: &[crate::discharge::ContractObligation],
        unmodelled: Option<&str>,
    ) {
        if self.prove && self.collecting(start) {
            let mut c = self.collected.borrow_mut();
            let c = c.entry(start).or_default();
            c.outcome = Some((own.to_vec(), sites.to_vec(), safety.to_vec()));
            c.unmodelled = unmodelled.map(str::to_string);
        }
    }

    /// Record the calls the allocation pass found in the body of the
    /// function at `start`.
    pub fn note_alloc(&self, start: usize, calls: &[BodyCall]) {
        if self.prove && self.collecting(start) {
            self.collected.borrow_mut().entry(start).or_default().alloc = Some(calls.to_vec());
        }
    }

    /// Record what the termination pass found in the body of the
    /// function at `start`.
    pub fn note_termination(&self, start: usize, t: ElidedTermination) {
        if self.prove && self.collecting(start) {
            self.collected.borrow_mut().entry(start).or_default().term = Some(t);
        }
    }

    /// Record the generic instantiations the body of the function at
    /// `start` asks for.
    pub fn note_instances(
        &self,
        start: usize,
        instances: Vec<(String, Vec<crate::ast::TypeExpr>)>,
    ) {
        if self.prove && self.collecting(start) {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .instances = Some(instances);
        }
    }

    /// A record does not hold for this program: the proof must run again
    /// without eliding. Passes that read recorded facts call it when the
    /// facts no longer fit the program around them.
    pub fn mark_stale(&self) {
        self.stale.set(true);
    }

    /// Is the function at `start` collected for its unit's record?
    pub fn collects(&self, start: usize) -> bool {
        self.prove && self.collecting(start)
    }

    /// Record whether the function at `start` keeps its parameters
    /// ([`crate::vir::lower::params_stable`]). Noted for every function a
    /// proof lowers, recorded or not: [`Session::validate`] compares them.
    pub fn note_params_stable(&self, start: usize, stable: bool) {
        if self.prove {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .params_stable = Some(stable);
        }
    }

    /// Persist local edges, never the transitive result as a local fact.
    pub fn note_memory(&self, start: usize, calls: Option<Vec<String>>) {
        self.collected.borrow_mut().entry(start).or_default().memory = Some(calls);
    }

    /// Both gaining and losing a write can change the caller's verdict.
    pub fn note_memory_dep(&self, start: usize, name: &str, pure: bool) {
        if self.prove {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .memory_deps
                .insert(name.to_owned(), pure);
        }
    }

    /// Record the direct calls and the names used as values in the body
    /// of the function at `start`.
    pub fn note_calls(
        &self,
        start: usize,
        calls: Vec<(Span, String, String)>,
        values: Vec<String>,
    ) {
        if self.prove && self.collecting(start) {
            self.collected.borrow_mut().entry(start).or_default().calls = Some((calls, values));
        }
    }

    /// Record the `unsafe` blocks and the paths used in the body of the
    /// function at `start`.
    pub fn note_trust(&self, start: usize, unsafe_blocks: usize, uses: &[String]) {
        if self.prove && self.collecting(start) {
            self.collected.borrow_mut().entry(start).or_default().trust =
                Some((unsafe_blocks, uses.to_vec()));
        }
    }

    /// Is this elision for a build (its records carry C)?
    pub fn lowering(&self) -> bool {
        self.lower
    }

    /// Is the function at `start` collected for a build's record?
    pub fn collects_lowering(&self, start: usize) -> bool {
        self.lower && self.collecting(start)
    }

    /// Record the C a build lowered for the function at `start`.
    pub fn note_lowered(&self, start: usize, rec: LoweredRec) {
        if self.collects_lowering(start) {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .lowered = Some(rec);
        }
    }

    /// Record the names the body of the function at `start` uses as
    /// values (the refinement pass).
    pub fn note_values(&self, start: usize, values: Vec<String>) {
        if self.collects_lowering(start) {
            self.collected.borrow_mut().entry(start).or_default().values = values;
        }
    }

    /// Record the generic struct and enum instances the body of the
    /// function at `start` names (monomorphisation).
    pub fn note_types(
        &self,
        start: usize,
        types: Vec<(String, (String, Vec<crate::ast::TypeExpr>))>,
    ) {
        if self.collects_lowering(start) {
            self.collected.borrow_mut().entry(start).or_default().types = types;
        }
    }

    /// The C recorded for the elided function at `start`, for a build.
    pub fn lowered(&self, start: usize) -> Option<Arc<ElidedLowered>> {
        self.fns.get(&start)?.prove.as_ref()?.lowered.clone()
    }

    /// Record a lint of the function at `start`.
    pub fn note_lint(&self, start: usize, lint: &Lint) {
        if self.collecting(start) {
            self.collected
                .borrow_mut()
                .entry(start)
                .or_default()
                .lints
                .push(lint.clone());
        }
    }
}

thread_local! {
    static ELISION: std::cell::RefCell<Option<Rc<Elision>>> = const { std::cell::RefCell::new(None) };
    static ENABLED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static LAST: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Turn per-module checking on or off on this thread, whatever
/// `FASTC_INCREMENTAL` says (`None`: back to the environment). Tests use it
/// to compare a per-module check with a clean one.
pub fn set_enabled(enabled: Option<bool>) {
    ENABLED.with(|e| e.set(enabled));
}

/// Is per-module checking on for this thread: [`set_enabled`], else
/// `FASTC_INCREMENTAL` (on unless `0`).
pub fn enabled() -> bool {
    ENABLED
        .with(|e| e.get())
        .unwrap_or_else(|| !std::env::var("FASTC_INCREMENTAL").is_ok_and(|v| v == "0"))
}

/// `(module files elided, files)` of the last per-module check planned on
/// this thread, the entry file included and the prelude not.
pub fn last_plan() -> (usize, usize) {
    LAST.with(|l| l.get())
}

/// The elision of the check running on this thread, if any.
pub fn elision() -> Option<Rc<Elision>> {
    ELISION.with(|e| e.borrow().clone())
}

/// How the function starting at `start` is elided in the check running on
/// this thread: `None` when it is not, `Some(true)` when its contracts are
/// still checked (a proof reads their types), `Some(false)` when nothing
/// of it is (a check).
pub fn elided_contracts(start: usize) -> Option<bool> {
    ELISION.with(|e| {
        e.borrow()
            .as_ref()
            .filter(|e| e.fns.contains_key(&start))
            .map(|e| e.prove)
    })
}

/// Is the function starting at `start` elided in the check running on
/// this thread?
pub fn is_elided(start: usize) -> bool {
    ELISION.with(|e| {
        e.borrow()
            .as_ref()
            .is_some_and(|e| e.fns.contains_key(&start))
    })
}

/// The C recorded for the elided function starting at `start`, when the
/// build running on this thread replays it.
pub fn elided_lowering(start: usize) -> Option<Arc<ElidedLowered>> {
    ELISION.with(|e| e.borrow().as_ref().and_then(|e| e.lowered(start)))
}

/// A record does not hold for the program on this thread
/// ([`Elision::mark_stale`]).
pub fn mark_stale() {
    ELISION.with(|e| {
        if let Some(e) = e.borrow().as_ref() {
            e.mark_stale();
        }
    })
}

/// Run `f` with `elision` installed on this thread.
pub fn with_elision<R>(elision: Option<Rc<Elision>>, f: impl FnOnce() -> R) -> R {
    let prev = ELISION.with(|e| std::mem::replace(&mut *e.borrow_mut(), elision));
    let out = f();
    ELISION.with(|e| *e.borrow_mut() = prev);
    out
}

/// A check of one project, unit by unit (see the module docs).
#[derive(Debug)]
pub struct Session {
    root: PathBuf,
    dirs: crate::cache_admin::ProofCacheDirs,
    /// The check configuration, part of every `check(u)` key.
    mode: String,
    /// The entry file first, then every module file in load order.
    pub units: Vec<Unit>,
    /// `check(u)` of each unit, once planned.
    records: Vec<Option<Arc<CheckRecord>>>,
    /// `check(u)` key of each unit, once planned.
    keys: Vec<String>,
    /// `deps(u)` of each unit, once planned.
    deps: Vec<Vec<usize>>,
    /// A proof (`fastc prove`) rather than a check: records carry each
    /// function's obligations.
    prove: bool,
    /// Plan no unit as elided (a proof whose records did not hold, run
    /// again): every unit is checked and recorded.
    no_hits: bool,
    /// A build: records carry each function's C, and a unit is elided
    /// only when its record has the C of every function.
    lower: bool,
}

/// Where a query's records live, relative to a proof cache directory.
fn rel_path(query: &str, key: &str) -> PathBuf {
    Path::new("queries")
        .join(query)
        .join(format!("{}.json", key))
}

impl Session {
    /// A session for the project at `root`; `mode` names the check
    /// configuration (which passes run and how).
    pub fn new(root: &Path, mode: String, prove: bool) -> Self {
        Self {
            root: root.to_path_buf(),
            dirs: crate::cache_admin::ProofCacheDirs::for_root(root),
            mode,
            units: Vec::new(),
            records: Vec::new(),
            keys: Vec::new(),
            deps: Vec::new(),
            prove,
            no_hits: false,
            lower: false,
        }
    }

    /// A session for a build (`Self::lower`).
    pub fn lowering(mut self) -> Self {
        self.lower = true;
        self
    }

    /// Plan every unit as checked in full (see [`Self::validate`]).
    pub fn without_hits(mut self) -> Self {
        self.no_hits = true;
        self
    }

    /// Elide nothing after all: a record did not decode.
    pub fn forget_hits(&mut self) {
        self.records = vec![None; self.units.len()];
        LAST.with(|l| l.set((0, self.units.iter().filter(|u| !u.prelude).count())));
    }

    /// Is this session for a proof?
    pub fn proving(&self) -> bool {
        self.prove
    }

    /// Is this session for a build (its records carry C)?
    pub fn builds(&self) -> bool {
        self.lower
    }

    fn rel(&self, path: &str) -> String {
        let p = Path::new(path);
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let root = std::path::absolute(&self.root).unwrap_or_else(|_| self.root.clone());
        abs.strip_prefix(&root)
            .unwrap_or(&abs)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn load<T: for<'de> Deserialize<'de>>(&self, query: &str, key: &str) -> Option<T> {
        self.dirs.find(&rel_path(query, key), |path| {
            let text = std::fs::read_to_string(path).ok()?;
            let (format, body) = text.split_once('\n')?;
            if format != FORMAT {
                return None;
            }
            serde_json::from_str(body).ok()
        })
    }

    /// [`Self::load`], kept decoded in memory by a compiler service
    /// ([`super::memo`]). A module's dependency facts are validated
    /// separately and a replay can replace its record under the same key.
    fn load_shared<T: for<'de> Deserialize<'de> + Send + Sync + 'static>(
        &self,
        query: &str,
        key: &str,
    ) -> Option<Arc<T>> {
        super::memo::get_or(format!("{}/{}/{}", FORMAT, query, key), || {
            self.load(query, key)
        })
    }

    fn store<T: Serialize>(&self, query: &str, key: &str, value: &T) {
        let Ok(body) = serde_json::to_string(value) else {
            return;
        };
        let path = self.dirs.write.join(rel_path(query, key));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::build_cache::write_atomic(&path, &format!("{}\n{}", FORMAT, body));
    }

    /// The text to parse for the module file at `path`: blanked when
    /// the file's info is known and it may be elided, `None` to parse it
    /// whole.
    pub fn text_to_parse(&self, text: &str) -> Option<(String, UnitInfo, String)> {
        let (info, hash) = self.blank_info(text)?;
        Some((blank(text, &info), info, hash))
    }

    /// Delay constructing the blanked source until the parse cache misses.
    pub(crate) fn blank_info(&self, text: &str) -> Option<(UnitInfo, String)> {
        let hash = hash_hex(text.as_bytes());
        let info = self.load_shared::<UnitInfo>("units", &hash)?;
        if !info.elidable || info.fns.is_empty() {
            return None;
        }
        Some((Arc::unwrap_or_clone(info), hash))
    }

    /// Record a unit the loader parsed. `info` is `Some` when it was
    /// parsed blanked (with the info that blanked it); otherwise it is
    /// computed from `tokens` and `file` and stored.
    #[allow(clippy::too_many_arguments)]
    pub fn add_unit(
        &mut self,
        path: &str,
        modpath: Vec<String>,
        base: usize,
        text: &str,
        blanked: Option<(UnitInfo, String)>,
        tokens: &[Spanned<Token>],
        file: &File,
        closures: usize,
    ) {
        let (info, text_hash, blanked) = match blanked {
            Some((info, hash)) => (info, hash, true),
            None => {
                let hash = hash_hex(text.as_bytes());
                let info = unit_info(text, tokens, file, base, closures);
                // The entry file is parsed before the session exists and
                // never blanked: its info is not stored.
                if base != 0
                    && self.load_shared::<UnitInfo>("units", &hash).as_deref() != Some(&info)
                {
                    self.store("units", &hash, &info);
                }
                (info, hash, false)
            }
        };
        let rel = self.rel(path);
        self.units.push(Unit {
            path: path.to_string(),
            rel,
            modpath,
            base,
            text: Arc::from(text),
            text_hash,
            info,
            blanked,
            prelude: false,
        });
    }

    /// Add the prelude as a unit, after the module files.
    pub fn add_prelude(&mut self) {
        let text = crate::prelude::PRELUDE_SRC;
        let base = crate::diag::files::PRELUDE_BASE;
        let hash = hash_hex(text.as_bytes());
        let info = match self.load_shared::<UnitInfo>("units", &hash) {
            Some(info) => Arc::unwrap_or_clone(info),
            None => {
                let Ok((file, tokens)) =
                    crate::deps::parse_at(text, crate::diag::files::PRELUDE_FILE, base)
                else {
                    return;
                };
                let info = unit_info(text, &tokens, &file, base, 0);
                self.store("units", &hash, &info);
                info
            }
        };
        self.units.push(Unit {
            path: crate::diag::files::PRELUDE_FILE.to_string(),
            rel: crate::diag::files::PRELUDE_FILE.to_string(),
            modpath: Vec::new(),
            base,
            text: Arc::from(text),
            text_hash: hash,
            info,
            blanked: false,
            prelude: true,
        });
    }

    /// The units each unit may see through a path ([`Self::deps`]).
    fn deps(&self) -> Vec<Vec<usize>> {
        let mut by_segment: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut by_path: HashMap<&[String], Vec<usize>> = HashMap::new();
        for (i, u) in self.units.iter().enumerate().filter(|(_, u)| !u.prelude) {
            by_path.entry(&u.modpath).or_default().push(i);
            for seg in &u.modpath {
                by_segment.entry(seg.as_str()).or_default().push(i);
            }
        }
        // An interface can be visited from many roots. Resolve its strict
        // prefixes once, skipping inline modules without a file of their own.
        let ancestors: Vec<Vec<usize>> = self
            .units
            .iter()
            .map(|u| {
                (0..u.modpath.len())
                    .filter_map(|len| by_path.get(&u.modpath[..len]))
                    .flatten()
                    .copied()
                    .collect()
            })
            .collect();
        (0..self.units.len())
            .map(|i| {
                let mut seen: HashSet<usize> = HashSet::new();
                let mut queue: Vec<usize> = Vec::new();
                let push = |j: usize, seen: &mut HashSet<usize>, queue: &mut Vec<usize>| {
                    if seen.insert(j) {
                        queue.push(j);
                    }
                };
                push(0, &mut seen, &mut queue);
                for &j in &ancestors[i] {
                    push(j, &mut seen, &mut queue);
                }
                for m in &self.units[i].info.mentions {
                    for j in by_segment.get(m.as_str()).into_iter().flatten() {
                        push(*j, &mut seen, &mut queue);
                    }
                }
                while let Some(d) = queue.pop() {
                    for &j in &ancestors[d] {
                        push(j, &mut seen, &mut queue);
                    }
                    for m in &self.units[d].info.iface_mentions {
                        for j in by_segment.get(m.as_str()).into_iter().flatten() {
                            push(*j, &mut seen, &mut queue);
                        }
                    }
                }
                seen.remove(&i);
                let mut out: Vec<usize> = seen.into_iter().collect();
                out.sort();
                out
            })
            .collect()
    }

    /// The program-wide part of every key: the rest-of-interface of every
    /// unit, the module tree, the project's spec files and manifest, and
    /// its embedded data files.
    fn global_key(&self) -> String {
        let mut text = String::new();
        for u in self.units.iter().filter(|u| !u.prelude) {
            text.push_str(&format!(
                "{}\0{}\0{}\n",
                u.rel,
                u.modpath.join("::"),
                u.info.rest_iface
            ));
        }
        for p in crate::specfile::spec_paths(&self.root) {
            let body = std::fs::read(&p).unwrap_or_default();
            text.push_str(&format!(
                "spec {}\0{}\n",
                self.rel(&p.to_string_lossy()),
                hash_hex(&body)
            ));
        }
        let manifest = std::fs::read(self.root.join("fastc.toml")).unwrap_or_default();
        text.push_str(&format!("manifest {}\n", hash_hex(&manifest)));
        // Embedded data files (RFC 0026): verification reads a table's
        // length and the C holds its bytes, but no unit's text changes
        // with the file.
        if let Ok(m) = crate::deps::Manifest::load(&self.root.join("fastc.toml"))
            && !m.embed.is_empty()
        {
            match crate::embed::load_all(&self.root, &m) {
                Ok(entries) => {
                    for e in entries {
                        text.push_str(&format!("embed {}\0{}\0{}\n", e.name, e.path, e.sha256));
                    }
                }
                Err(why) => text.push_str(&format!("embed error {}\n", why)),
            }
        }
        hash_hex(text.as_bytes())
    }

    /// The `check(u)` key of every unit.
    fn keys(&mut self) -> Vec<String> {
        let global = self.global_key();
        self.deps = self.deps();
        self.units
            .iter()
            .zip(&self.deps)
            .map(|(u, d)| {
                let mut text = format!(
                    "{}\0{}\0{}\0{}\0{}\0{}\0{}\n",
                    FORMAT,
                    crate::build_cache::compiler_id(),
                    self.mode,
                    global,
                    u.rel,
                    u.modpath.join("::"),
                    u.text_hash
                );
                for &j in d.iter().filter(|_| !u.prelude) {
                    let v = &self.units[j];
                    text.push_str(&format!("{}\0{}\n", v.rel, v.info.fn_iface));
                }
                hash_hex(text.as_bytes())
            })
            .collect()
    }

    /// Look every unit's `check(u)` up. Returns, for each unit, whether
    /// it is elided; a blanked unit that is not must be parsed again
    /// whole (and put back with [`splice`]).
    pub fn plan(&mut self) -> Vec<bool> {
        let keys = crate::timing::time_pass("query_keys", || self.keys());
        // Proving a program with `@panics(never)` or `@example` lowers it
        // to C, which needs every body.
        let proofs = self.prove && self.units.iter().any(|u| u.info.proofs);
        let pairs: Vec<(&Unit, &String)> = self.units.iter().zip(&keys).collect();
        self.records = super::par_map(&pairs, |(u, key)| {
            if self.no_hits || proofs || !u.info.elidable || u.info.fns.is_empty() {
                return None;
            }
            let rec = self.load_shared::<CheckRecord>("modules", key)?;
            let usable = rec.fns.len() == u.info.fns.len()
                && rec.fns.iter().all(|f| {
                    !self.prove
                        || f.prove
                            .as_ref()
                            .is_some_and(|p| !self.lower || p.lowered.is_some())
                });
            usable.then_some(rec)
        });
        self.keys = keys;
        let modules = self
            .units
            .iter()
            .zip(&self.records)
            .filter(|(u, _)| !u.prelude);
        let elided = modules.clone().filter(|(_, r)| r.is_some()).count();
        LAST.with(|l| l.set((elided, modules.count())));
        self.records.iter().map(Option::is_some).collect()
    }

    /// The elision for the planned check: every function of every unit
    /// whose `check(u)` hit, and collection for every other unit that
    /// may be elided next time. `files` are where the files of the
    /// program start, for the records' spans. `None` when a record does
    /// not decode (the caller checks again without eliding).
    pub(crate) fn elision(&self, files: Files) -> Option<Elision> {
        let mut fns = HashMap::new();
        let mut collect = Vec::new();
        let mut prelude = None;
        // Each unit's record decoded, on several threads (a build waits on
        // this before any pass runs).
        type Decoded = (
            Vec<(usize, Arc<ElidedFn>)>,
            Vec<(String, usize, usize)>,
            std::sync::Weak<CheckRecord>,
        );
        let jobs: Vec<(&Unit, &Arc<CheckRecord>, &String)> = self
            .units
            .iter()
            .zip(&self.records)
            .zip(&self.keys)
            .filter_map(|((u, rec), key)| Some((u, rec.as_ref()?, key)))
            .collect();
        let decoded = super::par_map(&jobs, |(u, rec, key)| -> Option<Arc<Decoded>> {
            // A replay may replace the record without moving the spans or
            // changing the key. Pair each decode with its exact source.
            let memo_key = format!(
                "decoded/{}/{}/{}/{}/{}",
                key, u.base, self.prove, self.lower, FORMAT
            );
            if let Some(d) = super::memo::get::<Decoded>(&memo_key)
                && d.2.ptr_eq(&Arc::downgrade(rec))
                && files.has_all(&d.1)
            {
                return Some(d);
            }
            // Goals repeat (`x >= 0`): parse each text once.
            let mut parsed: HashMap<String, crate::ast::Expr> = HashMap::new();
            let mut parse = |text: &str| -> Option<crate::ast::Expr> {
                if let Some(e) = parsed.get(text) {
                    return Some(e.clone());
                }
                let e = crate::discharge::record::parse_expr(text)?;
                parsed.insert(text.to_string(), e.clone());
                Some(e)
            };
            let (out, touched) = Files::touched(|| self.decode_unit(u, rec, &files, &mut parse));
            let d = Arc::new((out?, touched, Arc::downgrade(rec)));
            super::memo::put(memo_key, d.clone());
            Some(d)
        });
        let mut decoded = decoded.into_iter();
        for (u, rec) in self.units.iter().zip(&self.records) {
            match rec {
                Some(_) => {
                    if u.prelude {
                        prelude = Some(blank(&u.text, &u.info));
                    }
                    let d = decoded.next().expect("one decode per record")?;
                    fns.extend(d.0.iter().cloned());
                }
                None => {
                    if u.info.elidable && !u.info.fns.is_empty() {
                        collect.push(u.base..u.base + u.text.len() + 1);
                    }
                }
            }
        }
        Some(Elision {
            fns,
            collect,
            collected: Default::default(),
            prelude,
            files,
            prove: self.prove,
            lower: self.lower,
            stale: Default::default(),
        })
    }

    /// The elided functions of unit `u` from its record `rec`, by the
    /// start of their spans in this compilation (`files`); `None` when the
    /// record does not decode.
    fn decode_unit(
        &self,
        u: &Unit,
        rec: &CheckRecord,
        files: &Files,
        parse: &mut dyn FnMut(&str) -> Option<crate::ast::Expr>,
    ) -> Option<Vec<(usize, Arc<ElidedFn>)>> {
        let mut out = Vec::with_capacity(rec.fns.len());
        for (f, s) in u.info.fns.iter().zip(&rec.fns) {
            let prove = match &s.prove {
                Some(p) if self.prove => {
                    let obs =
                        |v: &[ObRec], parse: &mut dyn FnMut(&str) -> Option<crate::ast::Expr>| {
                            v.iter()
                                .map(|o| o.load(files, parse))
                                .collect::<Option<Vec<_>>>()
                        };
                    let t = &p.term;
                    Some(ElidedProof {
                        own: obs(&p.own, &mut *parse)?,
                        sites: obs(&p.sites, &mut *parse)?,
                        safety: obs(&p.safety, &mut *parse)?,
                        params_stable: p.params_stable,
                        memory_calls: p.memory_calls.clone(),
                        memory_deps: p.memory_deps.clone(),
                        calls: p
                            .calls
                            .iter()
                            .map(|(sp, callee, bare)| {
                                Some((files.load(sp)?, callee.clone(), bare.clone()))
                            })
                            .collect::<Option<_>>()?,
                        values: p.values.clone(),
                        unsafe_blocks: p.unsafe_blocks,
                        uses: p.uses.clone(),
                        unmodelled: p.unmodelled.clone(),
                        alloc: load_calls(&p.alloc, files)?,
                        term: ElidedTermination {
                            calls: load_calls(&t.calls, files)?,
                            user: t.user,
                            loops: t.loops,
                            loops_proven: t.loops_proven,
                            blocking: t
                                .blocking
                                .iter()
                                .map(|b| b.load(files))
                                .collect::<Option<_>>()?,
                            scc: t.scc.clone(),
                            obligations: obs(&t.obligations, &mut *parse)?,
                        },
                        instances: p
                            .instances
                            .iter()
                            .map(|(name, args)| {
                                Some((
                                    name.clone(),
                                    args.iter().map(|a| parse_type(a)).collect::<Option<_>>()?,
                                ))
                            })
                            .collect::<Option<_>>()?,
                        lowered: match (&p.lowered, self.lower) {
                            (Some(l), true) => Some(Arc::new(load_lowered(l)?)),
                            _ => None,
                        },
                    })
                }
                _ => None,
            };
            out.push((
                u.base + f.start,
                Arc::new(ElidedFn {
                    noalloc_calls: s.noalloc_calls.clone(),
                    annot_calls: s.annot_calls.clone(),
                    lints: s
                        .lints
                        .iter()
                        .map(|l| l.to_lint(files))
                        .collect::<Option<_>>()?,
                    prove,
                }),
            ));
        }
        Some(out)
    }

    /// Whether each elidable function keeps its parameters.
    fn stability(&self, u: &Unit, elision: &Elision) -> String {
        let collected = elision.collected.borrow();
        u.info
            .fns
            .iter()
            .map(|f| {
                let start = u.base + f.start;
                let stable = match elision.fns.get(&start).and_then(|e| e.prove.as_ref()) {
                    Some(p) => Some(p.params_stable),
                    None => collected.get(&start).and_then(|c| c.params_stable),
                };
                match stable {
                    Some(true) => '1',
                    Some(false) => '0',
                    None => '-',
                }
            })
            .collect()
    }

    /// After a proof with `elision`: did every elided unit's record hold?
    /// A caller may assume a callee's `@ensures` only when the callee keeps
    /// its parameters, which depends on the callee's body; a unit's record
    /// holds when the parameter and memory effects of its dependencies
    /// agree with those used to prove it.
    /// When it does not, the proof is run again without eliding
    /// ([`Self::without_hits`]).
    pub fn validate(&self, elision: &Elision) -> bool {
        if elision.stale.get() {
            return false;
        }
        if !elision.prove {
            return true;
        }
        let current: HashMap<&str, String> = self
            .units
            .iter()
            .map(|u| (u.rel.as_str(), self.stability(u, elision)))
            .collect();
        self.records.iter().flatten().all(|rec| {
            rec.deps
                .iter()
                .all(|(d, h)| current.get(d.as_str()) == Some(h))
        })
    }

    /// After a successful check with `elision`, store `check(u)` of every
    /// unit it collected.
    pub fn store_records(&self, elision: &Elision) {
        let files = &elision.files;
        for (((u, rec), key), deps) in self
            .units
            .iter()
            .zip(&self.records)
            .zip(&self.keys)
            .zip(&self.deps)
        {
            if rec.is_some() || !elision.collecting(u.base) {
                continue;
            }
            let collected = elision.collected.borrow();
            let summary = |f: &ElidableFn| -> Option<FnSummary> {
                let c = collected
                    .get(&(u.base + f.start))
                    .cloned()
                    .unwrap_or_default();
                let lints = c
                    .lints
                    .iter()
                    .map(|l| LintRec::from_lint(l, files))
                    .collect::<Option<Vec<_>>>()?;
                let prove = if self.prove {
                    let (own, sites, safety) = c.outcome.unwrap_or_default();
                    let recs = |v: &[crate::discharge::ContractObligation]| {
                        v.iter()
                            .map(|o| ObRec::of(o, files))
                            .collect::<Option<Vec<_>>>()
                    };
                    let (calls, values) = c.calls.unwrap_or_default();
                    let (unsafe_blocks, uses) = c.trust.unwrap_or_default();
                    // Every function a proof elides goes through the
                    // allocation and termination passes and
                    // monomorphisation: a function one of them did not see
                    // is not recorded.
                    let t = c.term?;
                    Some(ProveSummary {
                        own: recs(&own)?,
                        sites: recs(&sites)?,
                        safety: recs(&safety)?,
                        params_stable: c.params_stable?,
                        memory_calls: c.memory?,
                        memory_deps: c.memory_deps,
                        calls: calls
                            .iter()
                            .map(|(sp, callee, bare)| {
                                Some((files.store(sp)?, callee.clone(), bare.clone()))
                            })
                            .collect::<Option<_>>()?,
                        values,
                        unsafe_blocks,
                        uses,
                        unmodelled: c.unmodelled,
                        alloc: store_calls(&c.alloc?, files)?,
                        term: TermRec {
                            calls: store_calls(&t.calls, files)?,
                            user: t.user,
                            loops: t.loops,
                            loops_proven: t.loops_proven,
                            blocking: t
                                .blocking
                                .iter()
                                .map(|b| BlockerRec::of(b, files))
                                .collect::<Option<_>>()?,
                            scc: t.scc,
                            obligations: recs(&t.obligations)?,
                        },
                        instances: c
                            .instances?
                            .iter()
                            .map(|(name, args)| {
                                Some((
                                    name.clone(),
                                    args.iter().map(type_source).collect::<Option<_>>()?,
                                ))
                            })
                            .collect::<Option<_>>()?,
                        lowered: if self.lower {
                            let mut l = c.lowered?;
                            l.values = c.values;
                            l.types = c
                                .types
                                .iter()
                                .map(|(mangled, (generic, args))| {
                                    Some((
                                        mangled.clone(),
                                        generic.clone(),
                                        args.iter().map(type_source).collect::<Option<_>>()?,
                                    ))
                                })
                                .collect::<Option<_>>()?;
                            Some(l)
                        } else {
                            None
                        },
                    })
                } else {
                    None
                };
                Some(FnSummary {
                    noalloc_calls: c.noalloc_calls.unwrap_or_default(),
                    annot_calls: c.annot_calls.unwrap_or_default(),
                    lints,
                    prove,
                })
            };
            let Some(fns) = u.info.fns.iter().map(summary).collect::<Option<Vec<_>>>() else {
                continue;
            };
            drop(collected);
            let deps = if self.prove {
                deps.iter()
                    .map(|j| {
                        let d = &self.units[*j];
                        (d.rel.clone(), self.stability(d, elision))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let record = CheckRecord { fns, deps };
            self.store("modules", key, &record);
            if super::memo::enabled() {
                super::memo::put(format!("{FORMAT}/modules/{key}"), Arc::new(record));
            }
        }
    }

    /// Number of units elided by the last [`Self::plan`].
    pub fn elided_count(&self) -> usize {
        self.records.iter().filter(|r| r.is_some()).count()
    }
}

/// Replace the items of the entry file (`items`, with the module files
/// loaded into them) with `new_items`, keeping the module files: a
/// `mod x;` of `new_items` takes the expanded `mod x` of `items`.
pub fn replace_root(items: &mut Vec<Item>, new_items: Vec<Item>) {
    let old = std::mem::take(items);
    *items = reattach(new_items, old);
}

/// Replace the body of the module at `modpath` in `items` with
/// `new_items`, keeping the module files already loaded into it: a
/// `mod x;` of `new_items` takes the expanded `mod x` of the old body.
/// False when there is no such module.
pub fn splice(items: &mut [Item], modpath: &[String], new_items: Vec<Item>) -> bool {
    let Some((first, rest)) = modpath.split_first() else {
        return false;
    };
    for item in items.iter_mut() {
        if let Item::Mod(m) = item
            && m.name == *first
            && let Some(body) = m.body.as_mut()
        {
            if rest.is_empty() {
                let old = std::mem::take(body);
                *body = reattach(new_items, old);
                return true;
            }
            return splice(body, rest, new_items);
        }
    }
    false
}

fn reattach(new_items: Vec<Item>, mut old: Vec<Item>) -> Vec<Item> {
    new_items
        .into_iter()
        .map(|item| match item {
            Item::Mod(m) => {
                let pos = old
                    .iter()
                    .position(|o| matches!(o, Item::Mod(om) if om.name == m.name));
                match (m.body, pos) {
                    (None, Some(p)) => old.swap_remove(p),
                    (Some(body), Some(p)) => {
                        let Item::Mod(om) = old.swap_remove(p) else {
                            unreachable!("matched a module")
                        };
                        Item::Mod(crate::ast::ModDecl {
                            body: Some(reattach(body, om.body.unwrap_or_default())),
                            ..m
                        })
                    }
                    (body, None) => Item::Mod(crate::ast::ModDecl { body, ..m }),
                }
            }
            other => other,
        })
        .collect()
}
