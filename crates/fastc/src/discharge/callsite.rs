//! v2.0 follow-up (I1) — call-site `@requires` discharge.
//!
//! For each call `f(arg0, arg1, …)` in the program, look up the
//! callee `f`'s `@requires` clauses, substitute the call's
//! arguments for `f`'s parameters in each clause, and run the
//! resulting expression through the existing 3-tier discharge
//! pipeline.
//!
//! ## Why this matters
//!
//! Stage 2.1's v1 SMT tier proves obligations that are *universally
//! true* over their parameters. A precondition like `@requires(x > 0)`
//! isn't universally true — it depends on what the caller passed —
//! so it fell to runtime. With call-site discharge, every call we
//! can statically analyze gets its callee's `@requires` re-checked
//! at the *call site* using the caller's context. A call like
//! `divisor_safe(5)` substitutes `x → 5`, the clause becomes
//! `5 > 0`, and tier-1 constant-folds it to `true`. Proven.
//!
//! ## What this v1 covers
//!
//! - Direct calls (`f(args)`) where `f` is a free function defined
//!   in the same compilation unit. Module-qualified callees
//!   (`mod::f`) are resolved via the `m::n` ident lookup that the
//!   AST already encodes through `Expr::Field`.
//! - Argument substitution into the supported expression subset
//!   (linear integer arithmetic + boolean combinators +
//!   comparisons).
//! - Caller's `@requires` clauses are fed to the SMT tier as
//!   assumptions, so a call like `safe_div(x, 2)` inside a function
//!   declared `@requires(x > 0)` can prove the callee's
//!   `@requires(divisor != 0)` when `divisor` substitutes to `2`,
//!   AND prove `@requires(value > 0)` when `value` substitutes to
//!   `x` under the caller's assumption that `x > 0`.
//!
//! ## Out of scope (deferred follow-up)
//!
//! - Method calls (`x.method()`) — the desugar pass converts those
//!   to free-function form before resolve, but the mangled name
//!   isn't trivially recoverable from the AST shape we're walking
//!   here.
//! - Function-pointer calls through values other than a local bound
//!   directly to a known function.
//!
//! ## Path conditions (VIR, #20)
//!
//! When VIR models the caller's body, the obligation is the weakest
//! precondition of the callee's `@requires` at that call: every branch
//! condition on the way, every assignment, and every trap that would
//! have ended the path earlier is taken into account, so
//! `if (x > 0) { f(x); }` proves `f`'s `@requires(x > 0)`. When the body
//! isn't modelled (loops, ...), the obligation falls back to the
//! caller's `@requires` alone, and only if the caller never reassigns a
//! parameter (otherwise the argument's value at the call is unknown).
//!
//! Previously out of scope:
//!
//! - Function-pointer calls. We need to know the callee statically
//!   to look up its `@requires`.

use std::collections::HashMap;

use crate::ast::{Block, Expr, File, Item, Stmt};

use super::{
    ContractObligation, DischargeConfig, DischargeReport, ObligationKind, ObligationParam, Program,
    Status, Tier, expr_in_supported_subset, syntactic,
};

/// Every function's `@requires` and parameter names, keyed by the name
/// call sites use (`f`, or `m::f` inside modules). This is the table
/// call-site obligations substitute into.
pub(super) fn callee_table(file: &File) -> HashMap<String, CalleeContract<'_>> {
    let mut callees = HashMap::new();
    collect_callees(&file.items, &[], &mut callees);
    callees
}

/// Discharge the call-site obligations of one function: one per call to
/// a known callee and per callee `@requires` clause.
pub(super) fn run_fn(
    lw: &super::Lowered<'_>,
    program: &Program<'_>,
    callees: &HashMap<String, CalleeContract<'_>>,
    cfg: &DischargeConfig,
    smt: Option<&super::smt::SmtBackend>,
) -> Vec<ContractObligation> {
    let f = lw.decl;
    let module_path = &lw.module_path;
    let ctx = Ctx {
        callees,
        program,
        cfg,
        smt,
    };
    let caller = CallerCtx {
        name: mangled(module_path, &f.name),
        vir_key: super::mangled_name(module_path, &f.name),
        params: f
            .params
            .iter()
            .map(|p| ObligationParam {
                name: p.name.clone(),
                type_label: super::type_label_from(&p.ty),
            })
            .collect(),
        assumptions: f.requires.clone(),
        unsigned_param_names: caller_unsigned_param_names(f),
    };
    let mut report = DischargeReport::default();
    let mut counter: usize = 0;
    // N1: function-pointer bindings observed in this body.
    // `let f: fn(...) -> ... = some_fn;` records `f →
    // "some_fn"`. Subsequent `f(args)` call sites resolve
    // to the underlying free fn and route through the
    // same discharge path direct calls take.
    let mut fn_ptr_bindings: HashMap<String, String> = HashMap::new();
    let mut w = Walker {
        caller: &caller,
        ctx: &ctx,
        counter: &mut counter,
        fn_ptrs: &mut fn_ptr_bindings,
        report: &mut report,
        in_unsafe: false,
    };
    w.block(&f.body);
    report.obligations
}

/// What every call-site discharge needs to see.
struct Ctx<'a> {
    callees: &'a HashMap<String, CalleeContract<'a>>,
    program: &'a Program<'a>,
    cfg: &'a DischargeConfig,
    smt: Option<&'a super::smt::SmtBackend>,
}

#[derive(Debug, Clone)]
pub(super) struct CalleeContract<'a> {
    /// Callee parameter names, used for the substitution table when
    /// rewriting `@requires(x ...)` to use the call-site arg in
    /// position of `x`.
    param_names: Vec<String>,
    /// Callee `@requires` clauses to discharge at every call site
    /// (borrowed: the table holds every function of the program, #231).
    requires: &'a [Expr],
    /// The callee's mangled (`mod__fn`) name, its key in [`Program`].
    vir_key: String,
}

fn collect_callees<'a>(
    items: &'a [Item],
    module_path: &[String],
    out: &mut HashMap<String, CalleeContract<'a>>,
) {
    for item in items {
        match item {
            Item::Fn(f) => {
                let key = mangled(module_path, &f.name);
                out.insert(
                    key,
                    CalleeContract {
                        param_names: f.params.iter().map(|p| p.name.clone()).collect(),
                        requires: &f.requires,
                        vir_key: super::mangled_name(module_path, &f.name),
                    },
                );
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    let mut path = module_path.to_vec();
                    path.push(m.name.clone());
                    collect_callees(body, &path, out);
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
struct CallerCtx {
    name: String,
    /// Mangled (`mod__fn`) name, the caller's key in [`Program`].
    vir_key: String,
    params: Vec<ObligationParam>,
    assumptions: Vec<Expr>,
    /// I2: names of unsigned-typed caller params, propagated to
    /// each call-site obligation so the tier-1 nonneg pattern
    /// fires even when the substituted expression references the
    /// caller's params.
    unsigned_param_names: Vec<String>,
}

/// Walks one caller's body.
struct Walker<'a, 'c> {
    caller: &'a CallerCtx,
    ctx: &'a Ctx<'c>,
    counter: &'a mut usize,
    fn_ptrs: &'a mut HashMap<String, String>,
    report: &'a mut DischargeReport,
    /// Inside an `unsafe` block, where arithmetic is not overflow-checked.
    in_unsafe: bool,
}

impl Walker<'_, '_> {
    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            self.stmt(stmt);
        }
    }

    /// Every statement form is matched explicitly (no `_` arm), so a call
    /// in a statement this pass doesn't model still gets its obligation
    /// (#169): a new statement form is a compile error here, not a
    /// silently skipped call.
    fn stmt(&mut self, stmt: &Stmt) {
        use crate::ast::{ElseBranch, ForInit, ForStep};
        match stmt {
            Stmt::Let { name, init, .. } => {
                // N1: when the RHS is an ident that names a known free
                // fn, record the binding so subsequent calls through
                // this local resolve to the underlying callee.
                if let Expr::Ident { name: rhs_name, .. } = init
                    && self.ctx.callees.contains_key(rhs_name)
                {
                    self.fn_ptrs.insert(name.clone(), rhs_name.clone());
                }
                self.expr(init);
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    self.expr(e);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Unsafe { body, .. } => {
                let was = std::mem::replace(&mut self.in_unsafe, true);
                self.block(body);
                self.in_unsafe = was;
            }
            Stmt::Block(b) | Stmt::Defer { body: b, .. } => self.block(b),
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                for inv in invariants {
                    self.expr(inv);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.expr(inv);
                }
                self.expr(cond);
                self.block(body);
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
                if crate::fault::active("callsite-for-skipped") {
                    return;
                }
                match init {
                    Some(ForInit::Let { init, .. }) => self.expr(init),
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                    }
                    Some(ForInit::Call(e)) => self.expr(e),
                    None => {}
                }
                for inv in invariants {
                    self.expr(inv);
                }
                for inv in decreases.iter().flat_map(|d| d.exprs.iter()) {
                    self.expr(inv);
                }
                if let Some(c) = cond {
                    self.expr(c);
                }
                self.block(body);
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                    }
                    Some(ForStep::Call(e)) => self.expr(e),
                    None => {}
                }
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
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.expr(cond);
                self.block(then_block);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b),
                    Some(ElseBranch::ElseIf(inner)) => self.stmt(inner),
                    None => {}
                }
            }
            // `if let` (#137): the scrutinee, then both branches.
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
            Stmt::Assert { cond, .. } => self.expr(cond),
            Stmt::GhostLet { init, .. } => self.expr(init),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    /// Every call anywhere in `expr`, nested ones included (#169: calls
    /// in an index, a field base, a cast, a struct literal or behind a
    /// pointer operation were skipped before).
    fn expr(&mut self, expr: &Expr) {
        if let Expr::Call { callee, args, .. } = expr {
            // N1: resolve the call's target through two lookups:
            //   1. Direct callee name (`f(args)` for a known free fn).
            //   2. Fn-pointer binding (`let f = some_fn; f(args)` →
            //      look up `f` in `fn_ptrs`, fall back to direct).
            // A call through any other value has no static callee. Its
            // target is a function used as a value, which always keeps
            // its entry checks (`entry.rs`), so nothing is lost.
            if let Some(name) = callee_name(callee) {
                let resolved_name = self.fn_ptrs.get(&name).cloned().unwrap_or(name);
                if let Some(contract) = self.ctx.callees.get(&resolved_name) {
                    discharge_call(self, expr.span(), &resolved_name, contract, args);
                }
            }
        }
        // Recurse into every sub-expression (the callee too: `f(x)(y)`).
        match expr {
            Expr::Call { callee, args, .. } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Binary { lhs, rhs, .. }
            | Expr::At {
                base: lhs,
                index: rhs,
                ..
            }
            | Expr::UnwrapOr {
                value: lhs,
                default: rhs,
                ..
            } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Unary { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::AddrM { operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Cast { expr: operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::Field { base: operand, .. } => self.expr(operand),
            Expr::StructLit { fields, .. } => {
                for f in fields {
                    self.expr(&f.value);
                }
            }
            Expr::Closure { body, .. } => self.block(body),
            Expr::ArrayLit { elems, .. } => {
                for x in elems {
                    self.expr(x);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.expr(base);
                self.expr(lo);
                self.expr(hi);
            }
            Expr::Quant { lo, hi, body, .. } => {
                self.expr(lo);
                self.expr(hi);
                self.expr(body);
            }
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::Ident { .. }
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. } => {}
        }
    }
}

/// Pull a free-function name out of a call's callee expression.
/// `f(...)` → `Some("f")`. `mod::f(...)` can show up in the AST as
/// `Expr::Field` over an ident (nested for `a::b::f`), so it is encoded
/// as `"mod::f"` for the lookup table. Anything else (fn-ptr calls
/// through a field or an expression) returns `None`.
fn callee_name(callee: &Expr) -> Option<String> {
    match callee {
        Expr::Ident { name, .. } => Some(name.clone()),
        Expr::Field { base, field, .. } => {
            callee_name(base).map(|base| format!("{}::{}", base, field))
        }
        _ => None,
    }
}

fn discharge_call(
    w: &mut Walker<'_, '_>,
    call_span: crate::ast::Span,
    callee_name: &str,
    callee: &CalleeContract<'_>,
    args: &[Expr],
) {
    let caller = w.caller;
    let cfg = w.ctx.cfg;
    let smt = w.ctx.smt;
    // An arity mismatch (a call the typechecker rejects, or a generic
    // specialization this pass doesn't resolve) can't be substituted, but
    // the call is still reported, unverified (#169): no call-site
    // obligation is ever left out silently.
    let arity_ok = args.len() == callee.param_names.len();
    for (idx, requires) in callee.requires.iter().enumerate() {
        let call_id = *w.counter;
        *w.counter += 1;
        // Substitute every callee param ident with the corresponding
        // call-site argument expression. The obligation is generated for
        // every clause, whatever it contains (#169: a `cast` in the
        // callee's clause used to drop it). Whether it can be proven is
        // up to the tiers: a clause VIR can't encode is a runtime check
        // with the reason, and fails V3 like any other.
        let substituted = if arity_ok {
            substitute(requires, &callee.param_names, args)
        } else {
            requires.clone()
        };

        // Build a CallSite obligation. The function name encodes the
        // call site location: "<caller>::call<idx>->callee".
        let name = format!("{}::call{}->{}", caller.name, call_id, callee_name);
        let mut ob = ContractObligation {
            id: super::obligation_id(
                &format!("{}->{}", caller.name, callee_name),
                ObligationKind::CallSite,
                &substituted,
            ),
            function: name,
            kind: ObligationKind::CallSite,
            index: idx,
            expr: substituted.clone(),
            params: caller.params.clone(),
            result_type: None,
            assumptions: caller.assumptions.clone(),
            vc: if !arity_ok {
                Err(format!(
                    "the call passes {} argument(s) where {} has {} parameter(s), so its \
                     `@requires` can't be checked at the call",
                    args.len(),
                    callee_name,
                    callee.param_names.len()
                ))
            } else if w.in_unsafe {
                Err("the call is in an `unsafe` block, where arithmetic is unchecked".to_string())
            } else {
                call_vc(w.ctx.program, caller, callee, idx, &call_span, args)
                    .map(std::sync::Arc::new)
            },
            unsigned_param_names: caller.unsigned_param_names.clone(),
            status: Status::Runtime {
                reason: "no tier matched".to_string(),
            },
            runtime_model: Default::default(),
            suggestion: None,
            level: crate::verify::VerifyLevel::default(),
            span: call_span.clone(),
            detail: None,
            assumes: Vec::new(),
            prelude_callee: false,
            solvers: Vec::new(),
            effort: None,
        };
        // Run tier-1 syntactic discharge directly, on the clauses it
        // understands (an argument with a call or memory access is left
        // to VIR, which evaluates it once, at the call).
        if arity_ok && expr_in_supported_subset(&substituted) && syntactic::try_discharge(&ob) {
            ob.status = Status::Proven {
                tier: Tier::Syntactic,
            };
            w.report.obligations.push(ob);
            continue;
        }
        // Tier-2a intervals, then tier-2b SMT: only when static
        // discharge is on (and, for SMT, z3 is available).
        if cfg.enable && ob.vc.as_ref().is_ok_and(|q| q.interval) {
            ob.status = Status::Proven {
                tier: Tier::Interval,
            };
        } else if cfg.enable {
            if let Some(backend) = smt {
                let (result, answers, effort) =
                    backend.try_discharge_full(&ob, cfg.smt_budget_ms, cfg.cache_root.as_deref());
                ob.solvers = answers;
                ob.effort = super::Effort::above(backend, effort);
                match result {
                    super::smt::SmtResult::Proven => {
                        ob.status = Status::Proven { tier: Tier::Smt };
                    }
                    super::smt::SmtResult::Disagreement(why) => {
                        ob.status = super::disagreement(&ob, &why);
                    }
                    super::smt::SmtResult::Failed { model, .. } => {
                        ob.status = Status::Disproved {
                            model,
                            reason: format!(
                                "call site {}: caller context does not statically \
                                guarantee {}'s @requires[{}] — the callee's runtime \
                                trap still fires defensively.",
                                ob.function, callee_name, idx
                            ),
                        };
                    }
                    super::smt::SmtResult::Timeout => {
                        ob.status = Status::Unknown {
                            reason: format!(
                                "Z3 spent its resource limit (rlimit {}, adaptive effort \
                                included) on call-site discharge for {}::{}; simplify \
                                the callee's @requires, or state what the call needs as \
                                an @invariant or @requires of the caller",
                                effort, callee_name, idx
                            ),
                            timed_out: false,
                        };
                    }
                    super::smt::SmtResult::TimedOut => {
                        ob.status = Status::Unknown {
                            reason: super::hint_for_timed_out(&ob, cfg.smt_budget_ms),
                            timed_out: true,
                        };
                    }
                    super::smt::SmtResult::Inconclusive(reason, model) => {
                        ob.runtime_model = model;
                        ob.status = Status::Runtime { reason };
                    }
                    super::smt::SmtResult::Unsupported(reason) => {
                        ob.status = Status::Runtime { reason };
                    }
                }
            } else {
                ob.status = Status::Runtime {
                    reason: "z3 not on PATH — install z3 to enable SMT tier".to_string(),
                };
            }
        }
        w.report.obligations.push(ob);
    }
}

/// The VIR query for `callee`'s `@requires[idx]` at the call `site` in
/// `caller`: path-sensitive when the caller's body is modelled, else from
/// the caller's `@requires` alone when its parameters never change.
fn call_vc(
    program: &Program<'_>,
    caller: &CallerCtx,
    callee: &CalleeContract<'_>,
    idx: usize,
    site: &crate::ast::Span,
    args: &[Expr],
) -> Result<crate::vir::vc::Query, String> {
    let callee_fn = program.fns.get(&callee.vir_key).ok_or("callee not found")?;
    let caller_fn = program.fns.get(&caller.vir_key).ok_or("caller not found")?;
    // A callee without types (an instance of a generic prelude function
    // such as `vec::get`) still has its clause lowered when it is simple
    // enough (#245).
    let untyped;
    let (requires, callee_params) = match &callee_fn.vir.requires[idx] {
        Ok(r) => (r, &callee_fn.vir.params),
        Err(why) if callee_fn.types.is_none() => {
            untyped = crate::vir::lower::untyped_requires(callee_fn.decl, idx, &program.prelude)
                .map_err(|_| why.clone())?;
            (&untyped.0, &untyped.1)
        }
        Err(why) => return Err(why.clone()),
    };
    let params: Vec<(usize, crate::vir::Var)> = callee_params
        .iter()
        .filter(|p| crate::vir::vc::mentions(requires, &p.var.name))
        .map(|p| (p.index, p.var.clone()))
        .collect();
    match &caller_fn.vir.body {
        Ok(_) => crate::vir::vc::call_query(&caller_fn.vir, site, &params, requires),
        Err(why) => {
            // The caller's parameters keep their entry values, so its
            // `@requires` describe them at the call. When they may not,
            // only arguments that don't read a parameter (constants, and
            // locals that hold constants) can be bound (#248).
            let stable = crate::vir::lower::params_stable(caller_fn.decl, caller_fn.types);
            // Caller locals in the arguments (#120): a local declared once,
            // never assigned and initialised without calls or memory
            // access holds its initialiser's value (over the stable
            // parameters), so it is replaced by it. Any other local's value
            // at the call is unknown.
            let locals = stable_locals(caller_fn.decl);
            let params_of: Vec<&str> = caller_fn
                .decl
                .params
                .iter()
                .map(|p| p.name.as_str())
                .collect();
            let bound = params
                .into_iter()
                .map(|(pos, var)| {
                    let arg = args.get(pos).ok_or("missing argument")?;
                    let arg = resolve_locals(arg, &locals, &params_of, 8).map_err(|local| {
                        format!(
                            "the argument depends on the local `{}`, whose value at the call is \
                             not known: the caller's body is not modelled ({})",
                            local, why
                        )
                    })?;
                    if !stable && let Some(p) = reads_param(&arg, &params_of) {
                        return Err(format!(
                            "the argument depends on the parameter `{}`, whose value at the \
                             call is not known: the caller's body is not modelled ({}), and {}",
                            p,
                            why,
                            crate::vir::lower::params_unstable_reason(
                                caller_fn.decl,
                                caller_fn.types
                            )
                        ));
                    }
                    let e = crate::vir::lower::entry_expr(caller_fn.decl, caller_fn.types, &arg)?;
                    if e.ty() != var.ty {
                        return Err("argument type differs from the parameter's".to_string());
                    }
                    Ok((var, e))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut q = crate::vir::vc::call_query_at_entry(&caller_fn.vir, &bound, requires)?;
            // Only the caller's @requires constrain this query, not the
            // guards on the way to the call (#127): a model is a real
            // counterexample only if every input reaches the call.
            if !reached_from_entry(caller_fn.decl, site) {
                q.result_free = Some(format!(
                    "the caller's body is not modelled ({}), and the call is guarded or follows \
                     a `return`, so the conditions on the way to it are not known",
                    why
                ));
            }
            Ok(q)
        }
    }
}

/// The first of `params` that `e` reads, if any.
fn reads_param<'a>(e: &Expr, params: &[&'a str]) -> Option<&'a str> {
    let mut found = None;
    crate::vir::lower::visit(e, &mut |x| {
        if let Expr::Ident { name, .. } = x
            && found.is_none()
        {
            found = params.iter().find(|p| **p == name.as_str()).copied();
        }
    });
    found
}

/// Locals of `f` that keep their initial value: declared exactly once
/// (by `let`), never assigned, never borrowed (`addr` / `addrm`), with an
/// initialiser that reads only variables (no calls, no memory access).
/// Every declared local is a key; the value is the initialiser for a
/// stable one, `None` otherwise.
fn stable_locals(f: &crate::ast::FnDecl) -> HashMap<String, Option<&Expr>> {
    fn walk<'a>(
        b: &'a Block,
        lets: &mut HashMap<String, Vec<&'a Expr>>,
        other: &mut Vec<&'a str>,
        assigned: &mut Vec<&'a str>,
    ) {
        for s in &b.stmts {
            stmt(s, lets, other, assigned);
        }
    }
    fn stmt<'a>(
        s: &'a Stmt,
        lets: &mut HashMap<String, Vec<&'a Expr>>,
        other: &mut Vec<&'a str>,
        assigned: &mut Vec<&'a str>,
    ) {
        use crate::ast::{ElseBranch, ForInit, ForStep};
        let target = |e: &'a Expr, out: &mut Vec<&'a str>| {
            if let Expr::Ident { name, .. } = e {
                out.push(name);
            }
        };
        match s {
            Stmt::Let { name, init, .. } => lets.entry(name.clone()).or_default().push(init),
            Stmt::Assign { lhs, .. } => target(lhs, assigned),
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                walk(then_block, lets, other, assigned);
                match else_block {
                    Some(ElseBranch::Else(b)) => walk(b, lets, other, assigned),
                    Some(ElseBranch::ElseIf(s)) => stmt(s, lets, other, assigned),
                    None => {}
                }
            }
            Stmt::Match { arms, .. } => {
                for arm in arms {
                    other.extend(arm.pattern.kind.bound_names());
                    walk(&arm.body, lets, other, assigned);
                }
            }
            Stmt::IfLet {
                name,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                other.push(name);
                if let Some(n) = else_name {
                    other.push(n);
                }
                walk(then_block, lets, other, assigned);
                if let Some(b) = else_block {
                    walk(b, lets, other, assigned);
                }
            }
            Stmt::For {
                init, step, body, ..
            } => {
                match init {
                    Some(ForInit::Let { name, .. }) => other.push(name),
                    Some(ForInit::Assign { lhs, .. }) => target(lhs, assigned),
                    _ => {}
                }
                if let Some(ForStep::Assign { lhs, .. }) = step {
                    target(lhs, assigned);
                }
                walk(body, lets, other, assigned);
            }
            Stmt::Switch { cases, default, .. } => {
                for c in cases {
                    for s in &c.stmts {
                        stmt(s, lets, other, assigned);
                    }
                }
                for s in default.iter().flatten() {
                    stmt(s, lets, other, assigned);
                }
            }
            Stmt::While { body, .. }
            | Stmt::Defer { body, .. }
            | Stmt::Unsafe { body, .. }
            | Stmt::Block(body) => walk(body, lets, other, assigned),
            _ => {}
        }
    }
    let mut lets = HashMap::new();
    let mut other = Vec::new();
    let mut assigned = Vec::new();
    walk(&f.body, &mut lets, &mut other, &mut assigned);
    // A borrowed local may change through the reference.
    let mut exprs = Vec::new();
    crate::vir::lower::exprs_of_body(f, &mut exprs);
    let mut borrowed: Vec<String> = Vec::new();
    for e in exprs {
        crate::vir::lower::visit(e, &mut |x| {
            if let Expr::Addr { operand, .. } | Expr::AddrM { operand, .. } = x {
                crate::vir::lower::visit(operand, &mut |y| {
                    if let Expr::Ident { name, .. } = y {
                        borrowed.push(name.clone());
                    }
                });
            }
        });
    }
    let pure = |e: &Expr| {
        let mut ok = true;
        crate::vir::lower::visit(e, &mut |x| {
            ok &= !matches!(
                x,
                Expr::Call { .. }
                    | Expr::Addr { .. }
                    | Expr::AddrM { .. }
                    | Expr::Deref { .. }
                    | Expr::At { .. }
                    | Expr::Field { .. }
                    | Expr::Closure { .. }
            );
        });
        ok
    };
    let mut out: HashMap<String, Option<&Expr>> = lets
        .into_iter()
        .map(|(name, inits)| {
            let stable = match inits.as_slice() {
                [init]
                    if !other.contains(&name.as_str())
                        && !assigned.contains(&name.as_str())
                        && !borrowed.contains(&name)
                        && pure(init) =>
                {
                    Some(*init)
                }
                _ => None,
            };
            (name, stable)
        })
        .collect();
    for name in other {
        out.insert(name.to_string(), None);
    }
    out
}

/// `e` with every stable local replaced by its initialiser (transitively,
/// up to `depth` levels). `Err(name)` names a local that is not stable.
fn resolve_locals(
    e: &Expr,
    locals: &HashMap<String, Option<&Expr>>,
    params: &[&str],
    depth: usize,
) -> Result<Expr, String> {
    let mut bad = None;
    let out = map_idents(e, &mut |name| {
        if params.contains(&name) {
            return None;
        }
        match locals.get(name) {
            Some(Some(init)) if depth > 0 => {
                match resolve_locals(init, locals, params, depth - 1) {
                    Ok(v) => Some(v),
                    Err(n) => {
                        bad.get_or_insert(n);
                        None
                    }
                }
            }
            // Not a local at all (a constant, say): leave it for the
            // lowering to accept or refuse.
            None => None,
            Some(_) => {
                bad.get_or_insert(name.to_string());
                None
            }
        }
    });
    match bad {
        Some(n) => Err(n),
        None => Ok(out),
    }
}

/// Rebuild `e`, replacing identifiers for which `f` returns a value.
fn map_idents(e: &Expr, f: &mut dyn FnMut(&str) -> Option<Expr>) -> Expr {
    match e {
        Expr::Ident { name, .. } => f(name).unwrap_or_else(|| e.clone()),
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op: *op,
            lhs: Box::new(map_idents(lhs, f)),
            rhs: Box::new(map_idents(rhs, f)),
            span: span.clone(),
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op: *op,
            operand: Box::new(map_idents(operand, f)),
            span: span.clone(),
        },
        Expr::Paren { inner, span } => Expr::Paren {
            inner: Box::new(map_idents(inner, f)),
            span: span.clone(),
        },
        Expr::Cast { ty, expr, span } => Expr::Cast {
            ty: ty.clone(),
            expr: Box::new(map_idents(expr, f)),
            span: span.clone(),
        },
        Expr::Is { tag, value, span } => Expr::Is {
            tag: *tag,
            value: Box::new(map_idents(value, f)),
            span: span.clone(),
        },
        Expr::IsVariant {
            value,
            variant,
            span,
        } => Expr::IsVariant {
            value: Box::new(map_idents(value, f)),
            variant: variant.clone(),
            span: span.clone(),
        },
        _ => e.clone(),
    }
}

/// Does every execution of `f` that does not trap reach the call at
/// `site`? True when the call sits directly in a top-level statement of
/// the body (not in a nested block, and not on the right of `&&` / `||`)
/// and no earlier top-level statement can `return`.
fn reached_from_entry(f: &crate::ast::FnDecl, site: &crate::ast::Span) -> bool {
    let inside = |outer: &crate::ast::Span| outer.start <= site.start && site.end <= outer.end;
    for s in &f.body.stmts {
        let expr = match s {
            Stmt::Let { init, .. } => Some(init),
            Stmt::Assign { rhs, .. } => Some(rhs),
            Stmt::Return { value, .. } => value.as_ref(),
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => Some(expr),
            _ => None,
        };
        if let Some(e) = expr
            && inside(&e.span())
        {
            return !short_circuited(e, site);
        }
        if stmt_span(s).is_some_and(|sp| inside(&sp)) || can_return(s) {
            return false;
        }
    }
    false
}

/// Is the call at `site` on the right of a `&&` / `||` within `e`?
fn short_circuited(e: &Expr, site: &crate::ast::Span) -> bool {
    let mut found = false;
    crate::vir::lower::visit(e, &mut |x| {
        if let Expr::Binary {
            op: crate::ast::BinOp::And | crate::ast::BinOp::Or,
            rhs,
            ..
        } = x
        {
            let r = rhs.span();
            found |= r.start <= site.start && site.end <= r.end;
        }
    });
    found
}

fn stmt_span(s: &Stmt) -> Option<crate::ast::Span> {
    match s {
        Stmt::Block(b) => Some(b.span.clone()),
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
    }
}

/// Can `s` end the function (a `return` anywhere inside it)?
fn can_return(s: &Stmt) -> bool {
    use crate::ast::ElseBranch;
    let block = |b: &Block| b.stmts.iter().any(can_return);
    match s {
        Stmt::Return { .. } => true,
        Stmt::If {
            then_block,
            else_block,
            ..
        } => {
            block(then_block)
                || match else_block {
                    Some(ElseBranch::Else(b)) => block(b),
                    Some(ElseBranch::ElseIf(s)) => can_return(s),
                    None => false,
                }
        }
        Stmt::IfLet {
            then_block,
            else_block,
            ..
        } => block(then_block) || else_block.as_ref().is_some_and(block),
        Stmt::Match { arms, .. } => arms.iter().any(|a| block(&a.body)),
        Stmt::Switch { cases, default, .. } => {
            cases.iter().any(|c| c.stmts.iter().any(can_return))
                || default.iter().flatten().any(can_return)
        }
        Stmt::While { body, .. }
        | Stmt::For { body, .. }
        | Stmt::Defer { body, .. }
        | Stmt::Unsafe { body, .. }
        | Stmt::Block(body) => block(body),
        _ => false,
    }
}

/// Replace every `Ident { name: P }` in `expr` with the corresponding
/// expression from `args` when `P` matches a name in `param_names`.
/// Returns a deep copy of the rewritten expression. Unsupported
/// constructs are returned unchanged — caller checks
/// `expr_in_supported_subset` afterward.
pub(super) fn substitute(expr: &Expr, param_names: &[String], args: &[Expr]) -> Expr {
    match expr {
        Expr::Ident { name, .. } => {
            if let Some(pos) = param_names.iter().position(|p| p == name) {
                args[pos].clone()
            } else {
                expr.clone()
            }
        }
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op: *op,
            lhs: Box::new(substitute(lhs, param_names, args)),
            rhs: Box::new(substitute(rhs, param_names, args)),
            span: span.clone(),
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op: *op,
            operand: Box::new(substitute(operand, param_names, args)),
            span: span.clone(),
        },
        Expr::Paren { inner, span } => Expr::Paren {
            inner: Box::new(substitute(inner, param_names, args)),
            span: span.clone(),
        },
        Expr::Cast { ty, expr, span } => Expr::Cast {
            ty: ty.clone(),
            expr: Box::new(substitute(expr, param_names, args)),
            span: span.clone(),
        },
        Expr::Is { tag, value, span } => Expr::Is {
            tag: *tag,
            value: Box::new(substitute(value, param_names, args)),
            span: span.clone(),
        },
        Expr::IsVariant {
            value,
            variant,
            span,
        } => Expr::IsVariant {
            value: Box::new(substitute(value, param_names, args)),
            variant: variant.clone(),
            span: span.clone(),
        },
        // `s.len` (#155): the argument's length.
        Expr::Field { base, field, span } => Expr::Field {
            base: Box::new(substitute(base, param_names, args)),
            field: field.clone(),
            span: span.clone(),
        },
        Expr::At { base, index, span } => Expr::At {
            base: Box::new(substitute(base, param_names, args)),
            index: Box::new(substitute(index, param_names, args)),
            span: span.clone(),
        },
        // A quantifier (RFC 0012), unless an argument names its variable:
        // substituting it into the body would capture that name, so the
        // clause is left as written (this text is only shown, and the
        // syntactic tier never takes a quantifier).
        Expr::Quant { var, .. } => {
            let mut captured = false;
            for a in args {
                crate::vir::lower::visit(a, &mut |x| {
                    captured |= matches!(x, Expr::Ident { name, .. } if name == var);
                });
            }
            if captured {
                expr.clone()
            } else {
                expr.map_quant(|x| substitute(x, param_names, args))
                    .expect("a quantifier")
            }
        }
        _ => expr.clone(),
    }
}

fn mangled(module_path: &[String], name: &str) -> String {
    if module_path.is_empty() {
        name.to_string()
    } else {
        format!("{}::{}", module_path.join("::"), name)
    }
}

/// I2: caller-side unsigned-param-name extractor. Mirrors
/// `super::unsigned_param_names_for` but lives here to avoid a
/// circular `pub(crate)` re-export — each module owns its own
/// shape of "what's the caller context I care about".
fn caller_unsigned_param_names(f: &crate::ast::FnDecl) -> Vec<String> {
    use crate::ast::{PrimitiveType, TypeExpr};
    let mut out = Vec::new();
    for p in &f.params {
        if let TypeExpr::Primitive(prim) = &p.ty
            && matches!(
                prim,
                PrimitiveType::U8
                    | PrimitiveType::U16
                    | PrimitiveType::U32
                    | PrimitiveType::U64
                    | PrimitiveType::Usize
            )
        {
            out.push(p.name.clone());
        }
    }
    out
}
