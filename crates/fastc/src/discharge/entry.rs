//! Removing `@requires` entry checks that every call site proves (#87).
//!
//! A function's `@requires` is checked on entry. When the program calls
//! the function only directly, and the call-site obligation of a clause is
//! proven at every one of those calls, the entry check of that clause
//! adds nothing and is removed. This mirrors the rule for refined
//! parameters (#22): a function that can be entered any other way keeps
//! every entry check. It can be entered another way when
//!
//! - it is the root `main`,
//! - its name appears anywhere other than as the callee of a call (a
//!   function pointer could reach it), or
//! - a C header is emitted (`--emit-header`, and every `fastc build`),
//!   which lets C code call it with any arguments, or
//! - it is declared `@export_checked` (RFC 0024): a host may call it
//!   however the program is built.
//!
//! Only call-site proofs that are sound for removal count: the interval
//! and SMT tiers prove the callee's clause including its own overflow and
//! undefined-behaviour side conditions, and the caller must run at a level
//! that removes proven checks (V2, V3), so its own `@requires` (assumed by
//! the call-site proof) are checked or, recursively, proven at its callers.
//! The induction is over time: every proof assumes only facts established
//! earlier in the same execution.

use std::collections::{HashMap, HashSet};

use super::{ContractObligation, DischargeReport, ObligationKind, Status, Tier};
use crate::ast::{
    Block, ConstExpr, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Span, Stmt,
};

/// Mark, in `report`, the `@requires` clauses whose entry check is removed.
/// `exported` is true when a C header is emitted; `static_discharge` is
/// whether the interval and SMT tiers ran (nothing is removed otherwise).
/// Must run after the obligations' levels are final
/// (`crate::verify::assign_levels`).
pub fn plan_entry_checks(
    report: &mut DischargeReport,
    file: &File,
    exported: bool,
    static_discharge: bool,
) {
    report.entry_checks_removed.clear();
    if (exported && !crate::fault::active("entry-removed-exported")) || !static_discharge {
        return;
    }
    let removed = proven_entries(report, file, Purpose::Removal);
    for ob in &mut report.obligations {
        if ob.kind == ObligationKind::Requires && removed.contains(&(ob.function.clone(), ob.index))
        {
            ob.status = Status::Runtime {
                reason: "precondition: proven at every call site, and the function is only \
                         called directly, so its entry check is removed"
                    .to_string(),
            };
        }
    }
    report.entry_checks_removed.extend(removed);
}

pub(crate) fn direct_callees(f: &FnDecl) -> impl Iterator<Item = String> {
    let mut scan = Scan::default();
    scan.block(&f.body, &f.name);
    scan.calls.into_iter().map(|c| c.callee)
}

/// Review reports proofs at direct program calls even at levels that keep
/// checks. It must still account for every site, including missing proofs.
pub(crate) fn review_callers_proven(
    report: &DischargeReport,
    file: &File,
) -> HashSet<(String, usize)> {
    proven_entries(report, file, Purpose::Review)
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Removal,
    Review,
}

fn proven_entries(
    report: &DischargeReport,
    file: &File,
    purpose: Purpose,
) -> HashSet<(String, usize)> {
    let mut scan = Scan {
        elision: crate::db::units::elision().filter(|e| purpose == Purpose::Removal && e.proving()),
        ..Scan::default()
    };
    scan.items(&file.items, &mut Vec::new());
    // A function a specification calls (RFC 0023) keeps its entry checks:
    // the call in a clause has no call-site obligation, and the verifier
    // assumes the callee's `@requires` held once the call returned.
    let mut spec_called: HashSet<String> = HashSet::new();
    spec_callees(&file.items, &mut spec_called);

    // Indexes for the lookups below: scanning every call and every
    // obligation per `@requires` was quadratic, a third of a second of a
    // warm `fastc prove` at 100K lines (#231).
    let mut calls_by_bare: HashMap<&str, Vec<&Call>> = HashMap::new();
    let mut per_site: HashMap<(&str, &Span), usize> = HashMap::new();
    for c in &scan.calls {
        calls_by_bare.entry(c.bare.as_str()).or_default().push(c);
        *per_site.entry((c.caller.as_str(), &c.span)).or_default() += 1;
    }
    let mut sites: HashMap<(&Span, usize), Vec<&ContractObligation>> = HashMap::new();
    for o in &report.obligations {
        if o.kind == ObligationKind::CallSite {
            sites.entry((&o.span, o.index)).or_default().push(o);
        }
    }

    let mut proven = HashSet::new();
    for ob in &report.obligations {
        if ob.kind != ObligationKind::Requires
            || matches!(ob.status, Status::Proven { .. })
            || (purpose == Purpose::Removal && !ob.level.elides_proven())
        {
            continue;
        }
        let Some(f) = scan.fns.get(&ob.function) else {
            continue;
        };
        if f.is_main || f.export_checked || scan.values.contains(f.bare.as_str()) {
            continue;
        }
        if spec_called.contains(f.bare.as_str()) {
            continue;
        }
        // Every call naming this function, and nothing that might be
        // another function of the same name.
        let calls: &[&Call] = calls_by_bare
            .get(f.bare.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default();
        if calls.is_empty() || calls.iter().any(|c| c.callee != f.path) {
            continue;
        }
        let one_site = purpose == Purpose::Removal && crate::fault::active("entry-one-site-enough");
        let proven_at_site = |c: &&Call| {
            let same_site = per_site
                .get(&(c.caller.as_str(), &c.span))
                .copied()
                .unwrap_or(0);
            same_site == 1
                && proven_at(
                    sites
                        .get(&(&c.span, ob.index))
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                    c,
                    &f.path,
                    ob.index,
                    purpose,
                )
        };
        let proven_everywhere = if one_site {
            calls.iter().any(proven_at_site)
        } else {
            calls.iter().all(proven_at_site)
        };
        if proven_everywhere {
            proven.insert((ob.function.clone(), ob.index));
        }
    }
    proven
}

/// The last segment of every function a specification in `items` calls
/// (RFC 0023).
fn spec_callees(items: &[Item], out: &mut HashSet<String>) {
    for item in items {
        match item {
            Item::Fn(f) => {
                for c in crate::spec_calls::spec_calls(f) {
                    out.insert(last(&c.callee).to_string());
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    spec_callees(body, out);
                }
            }
            _ => {}
        }
    }
}

/// Is the call-site obligation of the callee's `@requires[index]` at `call`
/// proven, in a way sound enough to remove the callee's entry check?
fn proven_at(
    obs: &[&ContractObligation],
    call: &Call,
    callee: &str,
    index: usize,
    purpose: Purpose,
) -> bool {
    let mut found = obs.iter().filter(|o| {
        o.kind == ObligationKind::CallSite
            && o.span == call.span
            && o.index == index
            && crate::verify::owner(o) == call.caller
            && o.function.rsplit_once("->").map(|(_, c)| c) == Some(callee)
    });
    match (found.next(), found.next()) {
        (Some(o), None) => {
            (purpose == Purpose::Review || o.level.elides_proven()) && removal_grade(o)
        }
        _ => false,
    }
}

/// Is a proven call-site obligation strong enough to remove a check? The
/// interval and SMT tiers prove the callee's clause together with its own
/// overflow and undefinedness conditions. The syntactic tier folds
/// constants with unbounded integers, so it counts only when the interval
/// tier proves the same query.
pub(crate) fn removal_grade(o: &ContractObligation) -> bool {
    match o.status {
        Status::Proven {
            tier: Tier::Interval | Tier::Smt,
        } => true,
        Status::Proven {
            tier: Tier::Syntactic,
        } => {
            o.vc.as_ref().is_ok_and(|q| q.interval) || crate::fault::active("entry-syntactic-grade")
        }
        _ => false,
    }
}

/// A function the program declares.
struct FnInfo {
    /// The name call sites use: `f`, or `m::f` inside modules.
    path: String,
    /// The last segment.
    bare: String,
    is_main: bool,
    /// `@export_checked` (RFC 0024): its entry checks always stay.
    export_checked: bool,
}

/// A direct call.
struct Call {
    /// Mangled (`mod__fn`) name of the function the call is in.
    caller: String,
    span: Span,
    /// The callee as written after qualification (`f`, `m::f`).
    callee: String,
    /// Its last segment.
    bare: String,
}

/// Every function, every direct call and every name used as a value.
#[derive(Default)]
struct Scan {
    /// By mangled name.
    fns: HashMap<String, FnInfo>,
    calls: Vec<Call>,
    /// Last segments of names used other than as a callee, and field names.
    values: HashSet<String>,
    /// A proof that elides unchanged modules (RFC 0015 phase 2): an elided
    /// function's calls and values come from its record.
    elision: Option<std::rc::Rc<crate::db::units::Elision>>,
}

fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

impl Scan {
    fn items(&mut self, items: &[Item], path: &mut Vec<String>) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    let (mangled, display) = if path.is_empty() {
                        (f.name.clone(), f.name.clone())
                    } else {
                        (
                            format!("{}__{}", path.join("__"), f.name),
                            format!("{}::{}", path.join("::"), f.name),
                        )
                    };
                    self.fns.insert(
                        mangled.clone(),
                        FnInfo {
                            path: display,
                            bare: f.name.clone(),
                            is_main: f.name == "main" && path.is_empty(),
                            export_checked: f.is_export_checked()
                                && !crate::fault::active("export-checked-entry-removed"),
                        },
                    );
                    self.function(f, &mangled);
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        self.items(body, path);
                        path.pop();
                    }
                }
                Item::Const(c) => self.const_expr(&c.value),
                // Impl and trait bodies are lowered from the free functions
                // desugar lifted them to; they are never emitted themselves.
                Item::Impl(_)
                | Item::Trait(_)
                | Item::Struct(_)
                | Item::Enum(_)
                | Item::Opaque(_)
                | Item::Extern(_)
                | Item::Use(_)
                | Item::TypeAlias(_) => {}
            }
        }
    }

    fn function(&mut self, f: &FnDecl, caller: &str) {
        for e in f.requires.iter().chain(f.ensures.iter()) {
            self.expr(e, caller);
        }
        let Some(elision) = self.elision.clone() else {
            self.block(&f.body, caller);
            return;
        };
        let start = f.span.start;
        if let Some(p) = elision.get(start).and_then(|e| e.prove.as_ref()) {
            for (span, callee, bare) in &p.calls {
                self.calls.push(Call {
                    caller: caller.to_string(),
                    span: span.clone(),
                    callee: callee.clone(),
                    bare: bare.clone(),
                });
            }
            self.values.extend(p.values.iter().cloned());
            return;
        }
        // The body's own calls and values, noted for its module's record.
        let mut body = Scan::default();
        body.block(&f.body, caller);
        let mut values: Vec<String> = body.values.iter().cloned().collect();
        values.sort();
        elision.note_calls(
            start,
            body.calls
                .iter()
                .map(|c| (c.span.clone(), c.callee.clone(), c.bare.clone()))
                .collect(),
            values,
        );
        self.calls.extend(body.calls);
        self.values.extend(body.values);
    }

    fn const_expr(&mut self, e: &ConstExpr) {
        match e {
            ConstExpr::Ident(name) => {
                self.values.insert(last(name).to_string());
            }
            ConstExpr::Binary { lhs, rhs, .. } => {
                self.const_expr(lhs);
                self.const_expr(rhs);
            }
            ConstExpr::Unary { operand, .. } => self.const_expr(operand),
            ConstExpr::Paren(inner) | ConstExpr::Cast { expr: inner, .. } => self.const_expr(inner),
            ConstExpr::Array { elems, count } => {
                for x in elems {
                    self.const_expr(x);
                }
                if let Some(n) = count {
                    self.const_expr(n);
                }
            }
            ConstExpr::IntLit(_)
            | ConstExpr::FloatLit(_)
            | ConstExpr::BoolLit(_)
            | ConstExpr::CStr(_)
            | ConstExpr::Bytes(_)
            | ConstExpr::Embed(_) => {}
        }
    }

    fn block(&mut self, b: &Block, caller: &str) {
        for s in &b.stmts {
            self.stmt(s, caller);
        }
    }

    fn stmt(&mut self, s: &Stmt, caller: &str) {
        match s {
            Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => self.expr(init, caller),
            Stmt::Assign { lhs, rhs, .. } => {
                self.expr(lhs, caller);
                self.expr(rhs, caller);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.expr(cond, caller);
                self.block(then_block, caller);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b, caller),
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s, caller),
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee, caller);
                for arm in arms {
                    self.block(&arm.body, caller);
                }
            }
            Stmt::IfLet {
                expr,
                then_block,
                else_block,
                ..
            } => {
                self.expr(expr, caller);
                self.block(then_block, caller);
                if let Some(b) = else_block {
                    self.block(b, caller);
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.expr(cond, caller);
                for i in invariants {
                    self.expr(i, caller);
                }
                for i in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.expr(i, caller);
                }
                self.block(body, caller);
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                ..
            } => {
                match init {
                    Some(ForInit::Let { init, .. }) => self.expr(init, caller),
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.expr(lhs, caller);
                        self.expr(rhs, caller);
                    }
                    Some(ForInit::Call(e)) => self.expr(e, caller),
                    None => {}
                }
                if let Some(c) = cond {
                    self.expr(c, caller);
                }
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.expr(lhs, caller);
                        self.expr(rhs, caller);
                    }
                    Some(ForStep::Call(e)) => self.expr(e, caller),
                    None => {}
                }
                for i in invariants {
                    self.expr(i, caller);
                }
                for i in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.expr(i, caller);
                }
                self.block(body, caller);
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.expr(expr, caller);
                for c in cases {
                    for s in &c.stmts {
                        self.stmt(s, caller);
                    }
                }
                for s in default.iter().flatten() {
                    self.stmt(s, caller);
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v, caller);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr, caller),
            Stmt::Assert { cond, .. } => self.expr(cond, caller),
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
                self.block(body, caller)
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr, caller: &str) {
        match e {
            Expr::Ident { name, .. } => {
                self.values.insert(last(name).to_string());
            }
            Expr::Call { callee, args, span } => {
                let name = match callee.as_ref() {
                    Expr::Ident { name, .. } => Some(name.clone()),
                    Expr::Field { base, field, .. } => match base.as_ref() {
                        Expr::Ident { name, .. } => Some(format!("{}::{}", name, field)),
                        _ => None,
                    },
                    _ => None,
                };
                match name {
                    Some(n) => self.calls.push(Call {
                        caller: caller.to_string(),
                        span: span.clone(),
                        bare: last(&n).to_string(),
                        callee: n,
                    }),
                    None => self.expr(callee, caller),
                }
                for a in args {
                    self.expr(a, caller);
                }
            }
            Expr::Field { base, field, .. } => {
                // `m.f` could name a function: count it, conservatively.
                self.values.insert(field.clone());
                self.expr(base, caller);
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs, caller);
                self.expr(rhs, caller);
            }
            Expr::At { base, index, .. } => {
                self.expr(base, caller);
                self.expr(index, caller);
            }
            Expr::Unary { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Cast { expr: operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => self.expr(operand, caller),
            Expr::UnwrapOr { value, default, .. } => {
                self.expr(value, caller);
                self.expr(default, caller);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(a, caller);
                }
            }
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&f.value, caller);
                }
            }
            Expr::Closure { body, .. } => self.block(body, caller),
            Expr::ArrayLit { elems, .. } => {
                for x in elems {
                    self.expr(x, caller);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.expr(base, caller);
                self.expr(lo, caller);
                self.expr(hi, caller);
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.expr(lo, caller);
                self.expr(hi, caller);
                self.expr(body, caller);
            }
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. } => {}
        }
    }
}
