//! Obligations as records (RFC 0015 phase 2): everything a consumer of a
//! discharge report reads of an obligation, so a stored obligation can be
//! put back in a report without building its verification condition again.
//!
//! What is stored: the obligation's identity (id, function, clause kind and
//! index), its goal, parameters, assumptions and suggestion as canonical
//! source, its status (tier, reason, counterexample), level, span, detail,
//! the callee `@ensures` it assumes, whether its callee is in the prelude,
//! and the two facts of its verification condition later passes read
//! (whether the body was modelled, whether the interval tier proved it).
//! The condition itself is not stored: a rebuilt obligation carries a stub
//! with those two facts, which is all entry-check removal reads; the passes
//! that re-solve a condition (`@panics(never)`, #179) are never given
//! rebuilt obligations.
//!
//! An expression is stored as its canonical source and parsed back. A
//! record is only made when that round trip gives the same source back, so
//! every report built from records prints exactly what the original did.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{ContractObligation, ObligationKind, ObligationParam, Status, Tier};
use crate::ast::{Expr, Span};

/// A span as stored: a file (as [`crate::diag::files::SourceFiles`] names
/// it, `""` for the entry file) and offsets inside it, or `None` for a
/// synthetic `0..0`.
pub(crate) type SpanRec = Option<(String, usize, usize)>;

/// Where each file of the program starts in its spans, for storing and
/// restoring spans across runs (a module's base moves when a file before
/// it changes length).
#[derive(Debug, Clone, Default)]
pub(crate) struct Files {
    /// `(path, base, length)`, the entry file first (`""`, base 0).
    files: Vec<(String, usize, usize)>,
    /// Spans stored relative to an anchor (a function's start), within
    /// one file `lo..hi`: `(anchor, lo, hi)`. See [`Files::anchored`].
    anchor: Option<(usize, usize, usize)>,
}

/// Added to a span relative to an anchor, so it stays unsigned (spans
/// are below 2^31).
const ANCHOR_OFFSET: usize = 1 << 40;

impl Files {
    /// The files of a compilation: the entry file of `entry_len` bytes and
    /// every file of `files`.
    pub(crate) fn new(entry_len: usize, files: &crate::diag::files::SourceFiles) -> Self {
        let mut out = vec![(String::new(), 0, entry_len)];
        out.extend(files.iter().map(|f| (f.path.clone(), f.base, f.text.len())));
        Self {
            files: out,
            anchor: None,
        }
    }

    /// Spans relative to `anchor` (a function's start), for the
    /// function-level proof cache: a span is stored only when it lies in
    /// `lo..=hi` (the function's file), and is restored relative to the
    /// anchor it is loaded with.
    pub(crate) fn anchored(anchor: usize, lo: usize, hi: usize) -> Self {
        Self {
            files: Vec::new(),
            anchor: Some((anchor, lo, hi)),
        }
    }

    /// `span` as a record, `None` when no file holds it.
    pub(crate) fn store(&self, span: &Span) -> Option<SpanRec> {
        if span.start == 0 && span.end == 0 {
            return Some(None);
        }
        if let Some((anchor, lo, hi)) = self.anchor {
            return (span.start >= lo && span.end <= hi && span.start <= span.end).then(|| {
                Some((
                    "@".to_string(),
                    span.start + ANCHOR_OFFSET - anchor,
                    span.end + ANCHOR_OFFSET - anchor,
                ))
            });
        }
        let (path, base, len) = self
            .files
            .iter()
            .find(|(_, base, len)| span.start >= *base && span.start <= base + len)?;
        (span.end >= span.start && span.end <= base + len)
            .then(|| Some((path.clone(), span.start - base, span.end - base)))
    }

    /// A stored span back in this compilation's offsets.
    pub(crate) fn load(&self, rec: &SpanRec) -> Option<Span> {
        let Some((path, s, e)) = rec else {
            return Some(0..0);
        };
        if let Some((anchor, _, _)) = self.anchor {
            let start = (s + anchor).checked_sub(ANCHOR_OFFSET)?;
            let end = (e + anchor).checked_sub(ANCHOR_OFFSET)?;
            return (path == "@" && start <= end).then_some(start..end);
        }
        let (_, base, len) = self.files.iter().find(|(p, _, _)| p == path)?;
        TOUCHED.with(|t| {
            if let Some(t) = t.borrow_mut().as_mut() {
                t.insert((path.clone(), *base, *len));
            }
        });
        (*e <= *len && s <= e).then(|| base + s..base + e)
    }

    /// Run `f`, and return with its result every file (path, base,
    /// length) a [`Files::load`] on this thread read while it ran: what
    /// decoding a record depends on besides the record (`fastc daemon`
    /// keeps decoded records while those files stay where they are).
    pub(crate) fn touched<R>(f: impl FnOnce() -> R) -> (R, Vec<(String, usize, usize)>) {
        let prev = TOUCHED.with(|t| t.borrow_mut().replace(Default::default()));
        let out = f();
        let touched = TOUCHED.with(|t| std::mem::replace(&mut *t.borrow_mut(), prev));
        (out, touched.unwrap_or_default().into_iter().collect())
    }

    /// Is every file of `files` (path, base, length) where it is in this
    /// compilation?
    pub(crate) fn has_all(&self, files: &[(String, usize, usize)]) -> bool {
        files.iter().all(|f| self.files.contains(f))
    }
}

thread_local! {
    /// The files [`Files::load`] read, while [`Files::touched`] runs.
    static TOUCHED: std::cell::RefCell<Option<std::collections::BTreeSet<(String, usize, usize)>>> =
        const { std::cell::RefCell::new(None) };
}

/// A verification condition's facts that later passes read: why the
/// clause could not be encoded, or whether the body was modelled, whether
/// the interval tier proved it, and why a model would be inconclusive.
/// Field names are short and defaults left out: a module's records are
/// read on every proof.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct VcRec {
    #[serde(rename = "e", default, skip_serializing_if = "Option::is_none")]
    unencoded: Option<String>,
    #[serde(rename = "b", default, skip_serializing_if = "is_false")]
    body_modelled: bool,
    #[serde(rename = "i", default, skip_serializing_if = "is_false")]
    interval: bool,
    #[serde(rename = "r", default, skip_serializing_if = "Option::is_none")]
    result_free: Option<String>,
}

/// A status: `p` proven (with its tier), `r` runtime, `u` unknown, `d`
/// disproved (with its model).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct StatusRec {
    #[serde(rename = "s")]
    status: String,
    #[serde(rename = "t", default, skip_serializing_if = "Option::is_none")]
    tier: Option<String>,
    #[serde(rename = "r", default, skip_serializing_if = "String::is_empty")]
    reason: String,
    #[serde(rename = "o", default, skip_serializing_if = "is_false")]
    timed_out: bool,
    #[serde(rename = "m", default, skip_serializing_if = "BTreeMap::is_empty")]
    model: BTreeMap<String, String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One obligation as stored.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ObRec {
    #[serde(rename = "i")]
    id: String,
    #[serde(rename = "f")]
    function: String,
    #[serde(rename = "k")]
    kind: String,
    #[serde(rename = "n", default, skip_serializing_if = "is_zero")]
    index: usize,
    #[serde(rename = "e")]
    expr: String,
    #[serde(rename = "p", default, skip_serializing_if = "Vec::is_empty")]
    params: Vec<(String, String)>,
    #[serde(rename = "t", default, skip_serializing_if = "Option::is_none")]
    result_type: Option<String>,
    #[serde(rename = "a", default, skip_serializing_if = "Vec::is_empty")]
    assumptions: Vec<String>,
    #[serde(rename = "v", default)]
    vc: VcRec,
    #[serde(rename = "u", default, skip_serializing_if = "Vec::is_empty")]
    unsigned: Vec<String>,
    #[serde(rename = "s")]
    status: StatusRec,
    #[serde(rename = "g", default, skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
    #[serde(rename = "l")]
    level: String,
    #[serde(rename = "x")]
    span: SpanRec,
    #[serde(rename = "d", default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    #[serde(rename = "c", default, skip_serializing_if = "Vec::is_empty")]
    assumes: Vec<(String, usize)>,
    #[serde(rename = "q", default, skip_serializing_if = "is_false")]
    prelude_callee: bool,
    #[serde(rename = "z", default, skip_serializing_if = "Vec::is_empty")]
    solvers: Vec<(String, String)>,
    /// The resource limit that decided it and the configured one, when
    /// adaptive effort went above the configured limit (#281).
    #[serde(rename = "w", default, skip_serializing_if = "Option::is_none")]
    effort: Option<[u64; 2]>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn kind_of(s: &str) -> Option<ObligationKind> {
    use ObligationKind as K;
    [
        K::Requires,
        K::Ensures,
        K::CallSite,
        K::Assert,
        K::InvariantEntry,
        K::InvariantPreserved,
        K::Refinement,
        K::Overflow,
        K::DivByZero,
        K::Bounds,
        K::Shift,
        K::DecreasesBound,
        K::DecreasesStep,
        K::DecreasesCall,
    ]
    .into_iter()
    .find(|k| k.as_str() == s)
}

fn tier_of(s: &str) -> Option<Tier> {
    [Tier::Syntactic, Tier::Interval, Tier::Smt]
        .into_iter()
        .find(|t| t.as_str() == s)
}

/// Canonical source of `e`, if parsing it gives back an expression with
/// the same source.
fn stable_source(e: &Expr) -> Option<String> {
    let text = crate::fmt::expr_to_source(e);
    let back = parse_expr(&text)?;
    (crate::fmt::expr_to_source(&back) == text).then_some(text)
}

/// Parse a stored expression.
pub(crate) fn parse_expr(src: &str) -> Option<Expr> {
    let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
    crate::parser::Parser::new(&tokens, src, "<cache>")
        .parse_expr()
        .ok()
}

impl ObRec {
    /// The record of `ob`; `None` when it can't be stored faithfully (an
    /// expression that doesn't survive the round trip through source, a
    /// span outside every file), or must not be stored at all: a verdict
    /// the wall-clock safety net decided, or one the solvers disagreed on
    /// (as for the function-level proof cache).
    pub(crate) fn of(ob: &ContractObligation, files: &Files) -> Option<Self> {
        if !super::fncache::storable(&[ob]) {
            return None;
        }
        let vc = match &ob.vc {
            Err(why) => VcRec {
                unencoded: Some(why.clone()),
                ..VcRec::default()
            },
            Ok(q) => VcRec {
                unencoded: None,
                body_modelled: q.body_modelled,
                interval: q.interval,
                result_free: q.result_free.clone(),
            },
        };
        let status = match &ob.status {
            Status::Proven { tier } => StatusRec {
                status: "p".to_string(),
                tier: Some(tier.as_str().to_string()),
                ..StatusRec::default()
            },
            Status::Runtime { reason } => StatusRec {
                status: "r".to_string(),
                model: ob.runtime_model.clone(),
                reason: reason.clone(),
                ..StatusRec::default()
            },
            Status::Unknown { reason, timed_out } => StatusRec {
                status: "u".to_string(),
                reason: reason.clone(),
                timed_out: *timed_out,
                ..StatusRec::default()
            },
            Status::Disproved { reason, model } => StatusRec {
                status: "d".to_string(),
                reason: reason.clone(),
                model: model.clone(),
                ..StatusRec::default()
            },
        };
        Some(Self {
            id: ob.id.clone(),
            function: ob.function.clone(),
            kind: ob.kind.as_str().to_string(),
            index: ob.index,
            expr: stable_source(&ob.expr)?,
            params: ob
                .params
                .iter()
                .map(|p| (p.name.clone(), p.type_label.clone()))
                .collect(),
            result_type: ob.result_type.clone(),
            assumptions: ob
                .assumptions
                .iter()
                .map(stable_source)
                .collect::<Option<_>>()?,
            vc,
            unsigned: ob.unsigned_param_names.clone(),
            status,
            suggestion: match &ob.suggestion {
                Some(s) => Some(stable_source(s)?),
                None => None,
            },
            level: ob.level.as_str().to_string(),
            span: files.store(&ob.span)?,
            detail: ob.detail.clone(),
            assumes: ob.assumes.clone(),
            prelude_callee: ob.prelude_callee,
            solvers: ob.solvers.clone(),
            effort: ob.effort.map(|e| [e.rlimit, e.base]),
        })
    }

    /// The obligation back, in this compilation's offsets; `None` when the
    /// record doesn't decode. `parse` parses a stored expression (callers
    /// share one memo across records: goals repeat).
    pub(crate) fn load(
        &self,
        files: &Files,
        parse: &mut dyn FnMut(&str) -> Option<Expr>,
    ) -> Option<ContractObligation> {
        let r = &self.status;
        let status = match r.status.as_str() {
            "p" => Status::Proven {
                tier: tier_of(r.tier.as_deref()?)?,
            },
            "r" => Status::Runtime {
                reason: r.reason.clone(),
            },
            "u" => Status::Unknown {
                reason: r.reason.clone(),
                timed_out: r.timed_out,
            },
            "d" => Status::Disproved {
                reason: r.reason.clone(),
                model: r.model.clone(),
            },
            _ => return None,
        };
        let vc = match &self.vc.unencoded {
            Some(why) => Err(why.clone()),
            None => Ok(std::sync::Arc::new(crate::vir::vc::Query {
                decls: Vec::new(),
                vc: String::new(),
                body_modelled: self.vc.body_modelled,
                interval: self.vc.interval,
                result_free: self.vc.result_free.clone(),
                exact: None,
                split: Vec::new(),
            })),
        };
        Some(ContractObligation {
            id: self.id.clone(),
            function: self.function.clone(),
            kind: kind_of(&self.kind)?,
            index: self.index,
            expr: parse(&self.expr)?,
            params: self
                .params
                .iter()
                .map(|(name, type_label)| ObligationParam {
                    name: name.clone(),
                    type_label: type_label.clone(),
                })
                .collect(),
            result_type: self.result_type.clone(),
            assumptions: self
                .assumptions
                .iter()
                .map(|a| parse(a))
                .collect::<Option<_>>()?,
            vc,
            unsigned_param_names: self.unsigned.clone(),
            status,
            runtime_model: if r.status == "r" {
                r.model.clone()
            } else {
                BTreeMap::new()
            },
            suggestion: match &self.suggestion {
                Some(s) => Some(parse(s)?),
                None => None,
            },
            level: self.level.parse().ok()?,
            span: files.load(&self.span)?,
            detail: self.detail.clone(),
            assumes: self.assumes.clone(),
            prelude_callee: self.prelude_callee,
            solvers: self.solvers.clone(),
            effort: self
                .effort
                .map(|[rlimit, base]| super::Effort { rlimit, base }),
        })
    }
}
