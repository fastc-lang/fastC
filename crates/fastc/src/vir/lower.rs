//! Typed AST to VIR.
//!
//! Lowering is deliberately strict: whatever it can't give an exact C
//! meaning to is refused with a reason, and a refused body leaves the
//! function unmodelled (its `@ensures` become runtime checks). The rules
//! that keep the model faithful to the generated C:
//!
//! - **Types come from the typechecker.** Integer literals take the type
//!   recorded in the side table; every other node's type is derived from
//!   declared variable types and cross-checked against the table.
//! - **The overflow check's type.** Lowering to C checks signed `+ - *`
//!   at the type it infers for the *left* operand (an integer literal is
//!   `i32` there). Arithmetic where that differs from the checker's type
//!   is refused, so a trap is never assumed that the C does not perform.
//! - **Integer promotion.** C computes `u8` / `u16` arithmetic, and any
//!   narrow negation or division, in `int`, without wrapping at the
//!   narrow width. VIR refuses those rather than model them at the wrong
//!   width.
//! - **No aliasing.** A function that takes the address of anything
//!   (`addr` / `addrm`) is not modelled, so a call can never change a
//!   local behind VIR's back.
//! - **Unique names.** Lowering to C tracks variable types in a flat map,
//!   so a reused local name could give an overflow check the wrong type. A
//!   body that declares any name twice (or shadows a parameter) is not
//!   modelled.
//! - **Loops** (`while`, `for`) are modelled, with their `@invariant`
//!   clauses if they have any (#23, #94), and `break` / `continue` only
//!   inside a loop. A loop whose condition calls a function is not.
//!   `switch`, `if let`, `defer`, `unsafe` blocks and stores through
//!   pointers, fields or indexes are not modelled.
//! - **Refinements** (#22): a refined parameter is assumed on entry, a
//!   call to a function with a refined return type is followed by an
//!   assumption, and every flow into a refined type is an `Assert` at
//!   the flow point.
//! - **Ghost code** (#23): `ghost let` is a `Ghost` assignment, whose
//!   value must be trap-free for anything after it to be proven.

use std::collections::{HashMap, HashSet};

use crate::ast::{self, BinOp, Block, ElseBranch, FnDecl, Stmt as AStmt, TypeExpr, UnaryOp};
use crate::typecheck::FnTypes;

use super::{ArithOp, CheckGoal, CmpOp, Ctx, Expr, Function, IntTy, Site, SiteKind, Stmt, Ty, Var};

/// What a name in scope stands for.
#[derive(Debug, Clone)]
enum Binding {
    /// A modelled variable.
    Val(Var),
    /// A variable of a type VIR does not model (pointer, struct, ...).
    Opaque,
    /// An `opt` / `res` variable (#137), modelled by its variant only: a
    /// `bool` that is true for `some` / `ok`. Its payload is not modelled.
    Tag(Var),
}

/// Is `ty` an `opt` or `res`, whose variant VIR models as a `bool` (#137)?
fn is_tagged(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Opt(_) | TypeExpr::Res(..))
}

/// The binding of a parameter or `result` of type `ty` held in `var_name`
/// (with [`super::VARIANT_SUFFIX`] for an `opt` / `res`).
fn param_binding(ty: &TypeExpr, var_name: String) -> Binding {
    match Ty::of(ty) {
        Some(t) => Binding::Val(Var {
            name: var_name,
            ty: t,
        }),
        None if is_tagged(ty) => Binding::Tag(Var {
            name: format!("{}{}", var_name, super::VARIANT_SUFFIX),
            ty: Ty::Bool,
        }),
        None => Binding::Opaque,
    }
}

/// Lowering state for one function.
pub struct Lowerer<'a> {
    types: &'a FnTypes,
    scopes: Vec<HashMap<String, Binding>>,
    /// Calls lifted out of the expression being lowered; `None` when
    /// calls are not allowed (contract clauses).
    lifted: Option<Vec<Stmt>>,
    /// Inside the right operand of `&&` / `||`, where a lifted call would
    /// run unconditionally although C runs it only sometimes.
    short_circuit: usize,
    is_unsafe: bool,
    next_id: usize,
    /// `result`, when the function returns a modelled value.
    result: Option<Var>,
    /// Constants and refinements, when known.
    ctx: Option<&'a Ctx<'a>>,
    /// Mangled name of the function (the key of its flows).
    fn_name: String,
    /// Variables of a refined type -> the alias.
    refined_vars: HashMap<String, String>,
    /// Modelled loops around the statement being lowered.
    loop_depth: usize,
    /// Set when a branch condition was abstracted (see
    /// [`Lowerer::weaken`]), or an array element read modelled as any
    /// value: why.
    abstracted: Option<String>,
    /// How many operation nodes (`Binary`, `Unary`, `At`) of the function
    /// have each span. A safety check (#63, #88) is only placed for a span
    /// that names exactly one node, so lowering to C can't remove the
    /// check of another operation that shares it.
    op_spans: HashMap<ast::Span, usize>,
    /// Locals bound once to `bytes("...")`, never reassigned: their length.
    slice_lens: HashMap<String, i128>,
    /// Names assigned anywhere in the body.
    assigned: HashSet<String>,
    /// Callee `@ensures` clauses assumed after calls (#87).
    assumed: Vec<(String, usize, Expr)>,
    /// Is `result` an `opt` / `res`, modelled by its variant (#137)?
    result_tagged: bool,
}

/// Lower `f` (whose mangled name is `name`). `types` is the typechecker's
/// table for `f`; without it nothing can be modelled.
pub fn lower_function(f: &FnDecl, name: &str, types: Option<&FnTypes>) -> Function {
    lower_function_in(f, name, types, None)
}

/// A refined alias's predicate (the conjunction of its chain) over
/// [`super::SELF_SYMBOL`].
pub fn refinement_pred(
    def: &crate::refine::RefineDef,
    types: Option<&crate::typecheck::TypeTable>,
    ctx: &Ctx<'_>,
) -> Result<Expr, String> {
    let ty = Ty::of(&def.base).ok_or("the base type is not modelled")?;
    let this = Var {
        name: super::SELF_SYMBOL.to_string(),
        ty,
    };
    if def.preds.is_empty() {
        return Err("the predicate is not available".into());
    }
    let mut out: Option<Expr> = None;
    for (owner, pred) in &def.preds {
        let fn_types = types
            .and_then(|t| t.function(&crate::refine::pred_table_key(owner)))
            .ok_or("no type information for the predicate")?;
        let mut lw = Lowerer::new(fn_types, false, Some(ctx), "");
        lw.bind("self", Binding::Val(this.clone()));
        let p = lw.clause(pred, None)?;
        out = Some(match out {
            None => p,
            Some(acc) => Expr::And(Box::new(acc), Box::new(p)),
        });
    }
    out.ok_or_else(|| "empty predicate".into())
}

/// [`lower_function`] with the program's constants and refinements.
pub fn lower_function_in(
    f: &FnDecl,
    name: &str,
    types: Option<&FnTypes>,
    ctx: Option<&Ctx<'_>>,
) -> Function {
    let unmodelled = |why: &str| Function {
        name: name.to_string(),
        params: Vec::new(),
        result: None,
        requires: f.requires.iter().map(|_| Err(why.to_string())).collect(),
        ensures: f.ensures.iter().map(|_| Err(why.to_string())).collect(),
        body: Err(why.to_string()),
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: false,
        param_facts: Vec::new(),
        abstracted: None,
        assumed: Vec::new(),
    };
    let Some(types) = types else {
        return unmodelled("no type information for this function");
    };
    if !f.generics.is_empty() {
        return unmodelled("generic functions are verified per instantiation");
    }

    let mut lw = Lowerer::new(types, f.is_unsafe, ctx, name);
    {
        let mut exprs = Vec::new();
        exprs_in_block(&f.body, &mut exprs, &mut Vec::new());
        exprs.extend(f.requires.iter());
        exprs.extend(f.ensures.iter());
        for e in exprs {
            visit(e, &mut |x| {
                if let ast::Expr::Binary { span, .. }
                | ast::Expr::Unary { span, .. }
                | ast::Expr::At { span, .. } = x
                {
                    *lw.op_spans.entry(span.clone()).or_insert(0) += 1;
                }
            });
        }
        let mut assigned = Vec::new();
        assigned_in_block(&f.body, &mut assigned);
        lw.assigned = assigned.into_iter().map(str::to_string).collect();
    }

    let mut params = Vec::new();
    let mut param_facts = Vec::new();
    let mut symbols = HashSet::new();
    for (index, p) in f.params.iter().enumerate() {
        let binding = match param_binding(&p.ty, super::param_symbol(&p.name)) {
            Binding::Tag(var) => {
                if !symbols.insert(var.name.clone()) {
                    return unmodelled("two parameters share an SMT name");
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                Binding::Tag(var)
            }
            Binding::Val(var) => {
                if !symbols.insert(var.name.clone()) {
                    return unmodelled("two parameters share an SMT name");
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                // A refined parameter satisfies its predicate on entry:
                // every caller's argument was checked or proven, and a
                // function reachable otherwise checks it on entry.
                if let Some(alias) = ctx.and_then(|c| c.param_refinement(name, index)) {
                    lw.refined_vars.insert(var.name.clone(), alias.to_string());
                    if let Ok(fact) = ctx
                        .expect("ctx")
                        .instantiate(alias, &Expr::Var(var.clone()))
                    {
                        param_facts.push(fact);
                    }
                }
                Binding::Val(var)
            }
            Binding::Opaque => Binding::Opaque,
        };
        lw.scopes[0].insert(p.name.clone(), binding);
    }

    // An `opt` / `res` result is modelled by its variant (#137).
    let result = match param_binding(&f.return_type, super::RESULT_SYMBOL.to_string()) {
        Binding::Val(v) => Some(v),
        Binding::Tag(v) => {
            lw.result_tagged = true;
            Some(v)
        }
        Binding::Opaque => None,
    };
    lw.result = result.clone();

    let requires = f
        .requires
        .iter()
        .map(|c| lw.clause(c, None))
        .collect::<Vec<_>>();
    let ensures = f
        .ensures
        .iter()
        .map(|c| lw.clause(c, Some(result.as_ref())))
        .collect::<Vec<_>>();

    let body = lw.body(f, &param_facts);
    let abstracted = if body.is_ok() {
        lw.abstracted.take()
    } else {
        None
    };

    Function {
        name: name.to_string(),
        params,
        result,
        requires,
        ensures,
        body,
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: params_stable(f),
        param_facts,
        abstracted,
        assumed: std::mem::take(&mut lw.assumed),
    }
}

/// Lower `e` at `f`'s entry, where only the parameters are in scope and
/// calls are not allowed. Used for call arguments when the caller's body
/// isn't modelled (sound only if [`params_stable`]) and for suggested
/// preconditions.
pub fn entry_expr(f: &FnDecl, types: Option<&FnTypes>, e: &ast::Expr) -> Result<Expr, String> {
    let types = types.ok_or("no type information for this function")?;
    let mut scope = HashMap::new();
    for p in &f.params {
        scope.insert(
            p.name.clone(),
            param_binding(&p.ty, super::param_symbol(&p.name)),
        );
    }
    let mut lw = Lowerer::new(types, f.is_unsafe, None, "");
    lw.scopes = vec![scope];
    match types.get(e) {
        // An `opt` / `res` argument: its variant (#137).
        Some(t) if is_tagged(t) => lw.tag(e),
        _ => lw.expr(e),
    }
}

/// Do the parameters keep their entry values throughout the body, and
/// does every use of a parameter's name mean the parameter? True when no
/// statement assigns to a parameter, no binding (`let`, `if let`, `for`)
/// reuses a parameter's name, and nothing takes an address.
pub fn params_stable(f: &FnDecl) -> bool {
    let scan = scan(f);
    let params: HashSet<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    !scan.takes_address
        && !scan.assigned.iter().any(|n| params.contains(n))
        && scan.names[f.params.len()..]
            .iter()
            .all(|n| !params.contains(n))
}

/// What a walk over a function body found.
struct Scan<'s> {
    /// Every declared name: parameters, `let`s, `if let` and `for` bindings.
    names: Vec<&'s str>,
    /// Every name assigned to with `x = ...`.
    assigned: Vec<&'s str>,
    /// Does any expression take an address?
    takes_address: bool,
}

fn scan(f: &FnDecl) -> Scan<'_> {
    let mut exprs = Vec::new();
    let mut names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    exprs_in_block(&f.body, &mut exprs, &mut names);
    let mut assigned = Vec::new();
    let mut takes_address = false;
    for e in &exprs {
        visit(e, &mut |x| {
            if matches!(x, ast::Expr::Addr { .. } | ast::Expr::AddrM { .. }) {
                takes_address = true;
            }
        });
    }
    assigned_in_block(&f.body, &mut assigned);
    Scan {
        names,
        assigned,
        takes_address,
    }
}

fn assigned_in_block<'s>(b: &'s Block, out: &mut Vec<&'s str>) {
    for s in &b.stmts {
        assigned_in_stmt(s, out);
    }
}

fn assigned_in_stmt<'s>(s: &'s AStmt, out: &mut Vec<&'s str>) {
    let target = |e: &'s ast::Expr, out: &mut Vec<&'s str>| {
        if let ast::Expr::Ident { name, .. } = e {
            out.push(name);
        }
    };
    match s {
        AStmt::Assign { lhs, .. } => target(lhs, out),
        AStmt::If {
            then_block,
            else_block,
            ..
        } => {
            assigned_in_block(then_block, out);
            match else_block {
                Some(ElseBranch::Else(b)) => assigned_in_block(b, out),
                Some(ElseBranch::ElseIf(s)) => assigned_in_stmt(s, out),
                None => {}
            }
        }
        AStmt::IfLet {
            then_block,
            else_block,
            ..
        } => {
            assigned_in_block(then_block, out);
            if let Some(b) = else_block {
                assigned_in_block(b, out);
            }
        }
        AStmt::While { body, .. } => assigned_in_block(body, out),
        AStmt::Assert { .. } | AStmt::GhostLet { .. } => {}
        AStmt::For {
            init, step, body, ..
        } => {
            if let Some(ast::ForInit::Assign { lhs, .. }) = init {
                target(lhs, out);
            }
            if let Some(ast::ForStep::Assign { lhs, .. }) = step {
                target(lhs, out);
            }
            assigned_in_block(body, out);
        }
        AStmt::Switch { cases, default, .. } => {
            for c in cases {
                for s in &c.stmts {
                    assigned_in_stmt(s, out);
                }
            }
            for s in default.iter().flatten() {
                assigned_in_stmt(s, out);
            }
        }
        AStmt::Defer { body, .. } | AStmt::Unsafe { body, .. } | AStmt::Block(body) => {
            assigned_in_block(body, out)
        }
        _ => {}
    }
}

/// Does the body take an address, or declare a name twice (or shadow a
/// parameter)? Either makes the function unmodelled.
fn body_hazard(f: &FnDecl) -> Option<String> {
    let scan = scan(f);
    if scan.takes_address {
        return Some("the body takes an address (addr / addrm), so locals may alias".into());
    }
    let mut seen = HashSet::new();
    for n in scan.names {
        if !seen.insert(n) {
            return Some(format!(
                "the name `{}` is declared more than once in the function",
                n
            ));
        }
    }
    None
}

fn exprs_in_stmt<'s>(s: &'s AStmt, out: &mut Vec<&'s ast::Expr>, names: &mut Vec<&'s str>) {
    match s {
        AStmt::Let { name, init, .. } => {
            names.push(name);
            out.push(init);
        }
        AStmt::Assign { lhs, rhs, .. } => {
            out.push(lhs);
            out.push(rhs);
        }
        AStmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            out.push(cond);
            exprs_in_block(then_block, out, names);
            match else_block {
                Some(ElseBranch::Else(b)) => exprs_in_block(b, out, names),
                Some(ElseBranch::ElseIf(s)) => exprs_in_stmt(s, out, names),
                None => {}
            }
        }
        AStmt::IfLet {
            name,
            expr,
            then_block,
            else_name,
            else_block,
            ..
        } => {
            names.push(name);
            if let Some(n) = else_name {
                names.push(n);
            }
            out.push(expr);
            exprs_in_block(then_block, out, names);
            if let Some(b) = else_block {
                exprs_in_block(b, out, names);
            }
        }
        AStmt::While {
            cond,
            body,
            invariants,
            ..
        } => {
            out.push(cond);
            out.extend(invariants.iter());
            exprs_in_block(body, out, names);
        }
        AStmt::Assert { cond, .. } => out.push(cond),
        AStmt::GhostLet { name, init, .. } => {
            names.push(name);
            out.push(init);
        }
        AStmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            ..
        } => {
            out.extend(invariants.iter());
            match init {
                Some(ast::ForInit::Let { name, init, .. }) => {
                    names.push(name);
                    out.push(init);
                }
                Some(ast::ForInit::Assign { lhs, rhs }) => {
                    out.push(lhs);
                    out.push(rhs);
                }
                Some(ast::ForInit::Call(e)) => out.push(e),
                None => {}
            }
            if let Some(c) = cond {
                out.push(c);
            }
            match step {
                Some(ast::ForStep::Assign { lhs, rhs }) => {
                    out.push(lhs);
                    out.push(rhs);
                }
                Some(ast::ForStep::Call(e)) => out.push(e),
                None => {}
            }
            exprs_in_block(body, out, names);
        }
        AStmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            out.push(expr);
            for c in cases {
                for s in &c.stmts {
                    exprs_in_stmt(s, out, names);
                }
            }
            for s in default.iter().flatten() {
                exprs_in_stmt(s, out, names);
            }
        }
        AStmt::Return { value, .. } => out.extend(value.iter()),
        AStmt::Expr { expr, .. } | AStmt::Discard { expr, .. } => out.push(expr),
        AStmt::Defer { body, .. } | AStmt::Unsafe { body, .. } | AStmt::Block(body) => {
            exprs_in_block(body, out, names)
        }
        AStmt::Break { .. } | AStmt::Continue { .. } => {}
    }
}
fn exprs_in_block<'s>(b: &'s Block, out: &mut Vec<&'s ast::Expr>, names: &mut Vec<&'s str>) {
    for s in &b.stmts {
        exprs_in_stmt(s, out, names);
    }
}
/// Every expression in `f`'s body (not its contract clauses), nested
/// statements included; `@assert` and `@invariant` conditions count.
pub(crate) fn exprs_of_body<'s>(f: &'s FnDecl, out: &mut Vec<&'s ast::Expr>) {
    exprs_in_block(&f.body, out, &mut Vec::new());
}

/// Call `f` on every statement in `b`, nested ones included (pre-order).
pub(crate) fn for_each_stmt_in_block<'s>(b: &'s Block, f: &mut dyn FnMut(&'s AStmt)) {
    for s in &b.stmts {
        for_each_stmt(s, f);
    }
}

fn for_each_stmt<'s>(s: &'s AStmt, f: &mut dyn FnMut(&'s AStmt)) {
    f(s);
    match s {
        AStmt::If {
            then_block,
            else_block,
            ..
        } => {
            for_each_stmt_in_block(then_block, f);
            match else_block {
                Some(ElseBranch::Else(b)) => for_each_stmt_in_block(b, f),
                Some(ElseBranch::ElseIf(s)) => for_each_stmt(s, f),
                None => {}
            }
        }
        AStmt::IfLet {
            then_block,
            else_block,
            ..
        } => {
            for_each_stmt_in_block(then_block, f);
            if let Some(b) = else_block {
                for_each_stmt_in_block(b, f);
            }
        }
        AStmt::While { body, .. }
        | AStmt::For { body, .. }
        | AStmt::Defer { body, .. }
        | AStmt::Unsafe { body, .. }
        | AStmt::Block(body) => for_each_stmt_in_block(body, f),
        AStmt::Switch { cases, default, .. } => {
            for c in cases {
                for s in &c.stmts {
                    for_each_stmt(s, f);
                }
            }
            for s in default.iter().flatten() {
                for_each_stmt(s, f);
            }
        }
        _ => {}
    }
}

/// Visit `e` and every sub-expression.
pub(crate) fn visit(e: &ast::Expr, f: &mut dyn FnMut(&ast::Expr)) {
    use ast::Expr as E;
    f(e);
    match e {
        E::Binary { lhs, rhs, .. } => {
            visit(lhs, f);
            visit(rhs, f);
        }
        E::Unary { operand, .. }
        | E::Paren { inner: operand, .. }
        | E::Addr { operand, .. }
        | E::AddrM { operand, .. }
        | E::Deref { operand, .. }
        | E::Cast { expr: operand, .. }
        | E::Some { value: operand, .. }
        | E::Ok { value: operand, .. }
        | E::Err { value: operand, .. }
        | E::Is { value: operand, .. }
        | E::Field { base: operand, .. } => visit(operand, f),
        E::UnwrapOr { value, default, .. } => {
            visit(value, f);
            visit(default, f);
        }
        E::Call { callee, args, .. } => {
            visit(callee, f);
            for a in args {
                visit(a, f);
            }
        }
        E::At { base, index, .. } => {
            visit(base, f);
            visit(index, f);
        }
        E::StructLit { fields, .. } => {
            for fi in fields {
                visit(&fi.value, f);
            }
        }
        E::IntLit { .. }
        | E::FloatLit { .. }
        | E::BoolLit { .. }
        | E::Ident { .. }
        | E::SizeOf { .. }
        | E::CStr { .. }
        | E::Bytes { .. }
        | E::None { .. }
        | E::Closure { .. } => {}
    }
}

impl<'a> Lowerer<'a> {
    fn new(types: &'a FnTypes, is_unsafe: bool, ctx: Option<&'a Ctx<'a>>, fn_name: &str) -> Self {
        Lowerer {
            types,
            scopes: vec![HashMap::new()],
            lifted: None,
            short_circuit: 0,
            is_unsafe,
            next_id: 0,
            result: None,
            ctx,
            fn_name: fn_name.to_string(),
            refined_vars: HashMap::new(),
            loop_depth: 0,
            abstracted: None,
            op_spans: HashMap::new(),
            slice_lens: HashMap::new(),
            assigned: HashSet::new(),
            assumed: Vec::new(),
            result_tagged: false,
        }
    }

    /// The flow into a refined type at `value`'s span, if any.
    fn flow_at(&self, value: &ast::Expr) -> Option<String> {
        self.ctx?
            .flow(&self.fn_name, &value.span())
            .map(|f| f.refinement.clone())
    }

    /// `Assert` that `var` satisfies `alias` at the flow point `value`.
    /// A predicate VIR can't express leaves the point out (its obligation
    /// then can't be proven), which is never unsound.
    fn assert_flow(&self, alias: &str, var: &Var, value: &ast::Expr, out: &mut Vec<Stmt>) {
        if let Some(Ok(cond)) = self
            .ctx
            .map(|c| c.instantiate(alias, &Expr::Var(var.clone())))
        {
            out.push(Stmt::Assert {
                site: Site {
                    kind: SiteKind::Flow,
                    span: value.span(),
                },
                cond,
            });
        }
    }

    fn fresh(&mut self, base: &str, ty: Ty) -> Var {
        let id = self.next_id;
        self.next_id += 1;
        Var {
            name: format!("l.{}.{}", id, super::sanitize(base)),
            ty,
        }
    }

    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn bind(&mut self, name: &str, b: Binding) {
        self.scopes
            .last_mut()
            .expect("a scope")
            .insert(name.to_string(), b);
    }

    /// A contract clause: no calls. `result` is in scope for `@ensures`
    /// (`Some(None)` when the return type is not modelled).
    fn clause(&mut self, e: &ast::Expr, result: Option<Option<&Var>>) -> Result<Expr, String> {
        let saved = self.lifted.take();
        self.scopes.push(HashMap::new());
        if let Some(r) = result {
            let b = match r {
                Some(v) if self.result_tagged => Binding::Tag(v.clone()),
                Some(v) => Binding::Val(v.clone()),
                None => Binding::Opaque,
            };
            self.bind("result", b);
        }
        let out = self.expr(e);
        self.scopes.pop();
        self.lifted = saved;
        let out = out?;
        if out.ty() != Ty::Bool {
            return Err("the clause is not a bool".into());
        }
        Ok(out)
    }

    fn body(&mut self, f: &FnDecl, param_facts: &[Expr]) -> Result<Vec<Stmt>, String> {
        if let Some(why) = body_hazard(f) {
            return Err(why);
        }
        let mut out: Vec<Stmt> = param_facts.iter().cloned().map(Stmt::Assume).collect();
        for c in &f.requires {
            // A clause VIR can't express is simply not assumed.
            if let Ok(e) = self.clause(c, None) {
                out.push(Stmt::Assume(e));
            }
        }
        self.block(&f.body, &mut out)?;
        Ok(out)
    }

    fn block(&mut self, b: &Block, out: &mut Vec<Stmt>) -> Result<(), String> {
        self.scopes.push(HashMap::new());
        let r = b.stmts.iter().try_for_each(|s| self.stmt(s, out));
        self.scopes.pop();
        r
    }

    /// Lower `e` as a value, lifting any calls into `out` first.
    fn value(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<Expr, String> {
        let saved = self.lifted.replace(Vec::new());
        let r = self.expr(e);
        let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        out.extend(lifted);
        r
    }

    /// Lower a statement-level expression whose value is unused or
    /// unmodelled: a direct call, something inert, or a modelled value
    /// evaluated for its traps.
    fn effect(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<(), String> {
        if let ast::Expr::Call { .. } = strip_parens(e) {
            let saved = self.lifted.replace(Vec::new());
            let r = self.call(strip_parens(e), None);
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            out.extend(lifted);
            return r.map(|_| ());
        }
        if self.inert(e) {
            return Ok(());
        }
        let v = self.value(e, out)?;
        out.push(Stmt::Eval(v));
        Ok(())
    }

    /// Struct-literal fields of a refined type in `e` (#22): each value
    /// that VIR can express without a call is captured and checked before
    /// the statement. The C evaluates it as part of the statement, and a
    /// check placed earlier is only stronger.
    fn struct_flows(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) {
        let mut values = Vec::new();
        visit(e, &mut |x| {
            if let ast::Expr::StructLit { fields, .. } = x {
                values.extend(fields.iter().map(|f| f.value.clone()));
            }
        });
        for v in values {
            let Some(alias) = self.flow_at(&v) else {
                continue;
            };
            let saved = self.lifted.take();
            let lowered = self.expr(&v);
            self.lifted = saved;
            if let Ok(value) = lowered {
                let tmp = self.fresh("field", value.ty());
                out.push(Stmt::Assign {
                    var: tmp.clone(),
                    value,
                });
                self.assert_flow(&alias, &tmp, &v, out);
            }
        }
    }

    fn stmt(&mut self, s: &AStmt, out: &mut Vec<Stmt>) -> Result<(), String> {
        match s {
            AStmt::Let { init: e, .. }
            | AStmt::Assign { rhs: e, .. }
            | AStmt::Return { value: Some(e), .. }
            | AStmt::Expr { expr: e, .. }
            | AStmt::Discard { expr: e, .. }
                if self.ctx.is_some() =>
            {
                self.struct_flows(e, out);
            }
            _ => {}
        }
        match s {
            AStmt::Let { name, ty, init, .. } => {
                if is_tagged(ty) {
                    let var = self.fresh(name, Ty::Bool);
                    match self.tag_value(init, out) {
                        Ok(value) => {
                            out.push(Stmt::Assign {
                                var: var.clone(),
                                value,
                            });
                            self.bind(name, Binding::Tag(var));
                        }
                        Err(_) => {
                            self.effect(init, out)?;
                            self.bind(name, Binding::Opaque);
                        }
                    }
                    return Ok(());
                }
                match Ty::of(ty) {
                    Some(t) => {
                        let var = self.fresh(name, t);
                        self.assign(&var, init, out)?;
                        if let Some(alias) = self.flow_at(init) {
                            self.assert_flow(&alias, &var, init, out);
                            self.refined_vars.insert(var.name.clone(), alias);
                        }
                        self.bind(name, Binding::Val(var));
                    }
                    None => {
                        self.effect(init, out)?;
                        // A slice bound once to a byte literal keeps its
                        // length (#88): names are unique in a modelled body,
                        // and an index store or `addrm` leaves it unmodelled.
                        if let ast::Expr::Bytes { value, .. } = strip_parens(init)
                            && !self.assigned.contains(name)
                        {
                            self.slice_lens.insert(name.clone(), value.len() as i128);
                        }
                        self.bind(name, Binding::Opaque);
                    }
                }
                Ok(())
            }
            AStmt::Assign { lhs, rhs, .. } => {
                let ast::Expr::Ident { name, .. } = lhs else {
                    return Err("assignment through a pointer, field or index".into());
                };
                match self.lookup(name).cloned() {
                    Some(Binding::Val(var)) => {
                        self.assign(&var, rhs, out)?;
                        if let Some(alias) = self.flow_at(rhs) {
                            self.assert_flow(&alias, &var, rhs, out);
                        }
                        Ok(())
                    }
                    Some(Binding::Tag(var)) => {
                        let value = match self.tag_value(rhs, out) {
                            Ok(v) => v,
                            Err(_) => {
                                // Evaluate it, and forget the variant.
                                self.effect(rhs, out)?;
                                Expr::Var(self.havoc(Ty::Bool, rhs.span().start, out))
                            }
                        };
                        out.push(Stmt::Assign { var, value });
                        Ok(())
                    }
                    Some(Binding::Opaque) => self.effect(rhs, out),
                    None => Err(format!("assignment to `{}`, which is not a local", name)),
                }
            }
            AStmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                let cond = match self.value(cond, out) {
                    Ok(c) => c,
                    Err(why) => self.abstract_cond(cond, why, out)?,
                };
                let mut then_ = Vec::new();
                self.block(then_block, &mut then_)?;
                let mut else_ = Vec::new();
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(b, &mut else_)?,
                    Some(ElseBranch::ElseIf(s)) => {
                        self.scopes.push(HashMap::new());
                        let r = self.stmt(s, &mut else_);
                        self.scopes.pop();
                        r?
                    }
                    None => {}
                }
                out.push(Stmt::If { cond, then_, else_ });
                Ok(())
            }
            AStmt::Return { value: None, .. } => {
                out.push(Stmt::Return(None));
                Ok(())
            }
            AStmt::Return { value: Some(v), .. } => {
                if let Some(result) = self.result.clone() {
                    let e = match strip_parens(v) {
                        _ if self.result_tagged => self.tag_value(v, out)?,
                        call @ ast::Expr::Call { .. } => {
                            let saved = self.lifted.replace(Vec::new());
                            let r = self.call(call, None);
                            let lifted =
                                std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
                            out.extend(lifted);
                            Expr::Var(r?.ok_or("call result has no modelled type")?)
                        }
                        _ => self.value(v, out)?,
                    };
                    // A refined return type: the value is checked at the
                    // `return`, before it leaves.
                    let e = match self.flow_at(v) {
                        Some(alias) => {
                            let tmp = self.fresh("ret", result.ty);
                            if e.ty() != tmp.ty {
                                return Err("returned value has a different type".into());
                            }
                            out.push(Stmt::Assign {
                                var: tmp.clone(),
                                value: e,
                            });
                            self.assert_flow(&alias, &tmp, v, out);
                            Expr::Var(tmp)
                        }
                        None => e,
                    };
                    out.push(Stmt::Return(Some(e)));
                } else {
                    self.effect(v, out)?;
                    out.push(Stmt::Return(None));
                }
                Ok(())
            }
            AStmt::Expr { expr, .. } | AStmt::Discard { expr, .. } => self.effect(expr, out),
            AStmt::Block(b) => self.block(b, out),
            AStmt::Assert { cond, span } => {
                // An assert VIR can't express is left out: not assumed
                // afterwards, and its own obligation unproven. Unless its
                // check could be undefined (#148): then nothing after it
                // can be vouched for.
                match self.clause(cond, None) {
                    Ok(cond) => out.push(Stmt::Assert {
                        site: Site {
                            kind: SiteKind::Assert,
                            span: span.clone(),
                        },
                        cond,
                    }),
                    Err(why) if why == INT_OVERFLOW => return Err(why),
                    Err(_) => {}
                }
                Ok(())
            }
            AStmt::GhostLet { name, ty, init, .. } => {
                let lowered = Ty::of(ty).and_then(|t| {
                    let saved = self.lifted.take();
                    let v = self.expr(init).ok().filter(|v| v.ty() == t);
                    self.lifted = saved;
                    v.map(|v| (t, v))
                });
                match lowered {
                    Some((t, value)) => {
                        let var = self.fresh(name, t);
                        out.push(Stmt::Ghost {
                            var: var.clone(),
                            value,
                        });
                        self.bind(name, Binding::Val(var));
                    }
                    None => self.bind(name, Binding::Opaque),
                }
                Ok(())
            }
            AStmt::While {
                invariants,
                cond,
                body,
                span,
            } => {
                let l = self.lower_loop(span, invariants, Some(cond), body, None)?;
                out.push(Stmt::Loop(Box::new(l)));
                Ok(())
            }
            AStmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                span,
            } => {
                self.scopes.push(HashMap::new());
                let r = (|| {
                    let no_span = span.start..span.start;
                    match init {
                        Some(ast::ForInit::Let { name, ty, init }) => self.stmt(
                            &AStmt::Let {
                                name: name.clone(),
                                ty: ty.clone(),
                                init: init.clone(),
                                span: no_span.clone(),
                            },
                            out,
                        )?,
                        Some(ast::ForInit::Assign { lhs, rhs }) => self.stmt(
                            &AStmt::Assign {
                                lhs: lhs.clone(),
                                rhs: rhs.clone(),
                                span: no_span.clone(),
                            },
                            out,
                        )?,
                        Some(ast::ForInit::Call(e)) => self.effect(e, out)?,
                        None => {}
                    }
                    let l =
                        self.lower_loop(span, invariants, cond.as_ref(), body, step.as_ref())?;
                    out.push(Stmt::Loop(Box::new(l)));
                    Ok(())
                })();
                self.scopes.pop();
                r
            }
            AStmt::Switch { .. } => Err("`switch` is not modelled".into()),
            AStmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                ..
            } => {
                // The scrutinee's variant picks the branch (#137); the
                // payload each branch binds is an unknown value.
                let scrutinee = self
                    .types
                    .get(expr)
                    .cloned()
                    .ok_or("the `if let` scrutinee has no recorded type")?;
                let is_opt = matches!(scrutinee, TypeExpr::Opt(_));
                let tag = pattern.tag(is_opt);
                let (then_ty, else_ty) = match &scrutinee {
                    TypeExpr::Opt(inner) => ((**inner).clone(), None),
                    TypeExpr::Res(ok, err) if tag == ast::Tag::Err => {
                        ((**err).clone(), Some((**ok).clone()))
                    }
                    TypeExpr::Res(ok, err) => ((**ok).clone(), Some((**err).clone())),
                    _ => return Err("the `if let` scrutinee is not an opt or res".into()),
                };
                let t = self.tag_value(expr, out)?;
                let cond = if tag.is_positive() {
                    t
                } else {
                    Expr::Not(Box::new(t))
                };
                let at = expr.span().start;
                let mut then_ = Vec::new();
                self.scopes.push(HashMap::new());
                self.bind_unknown(name, &then_ty, at, &mut then_);
                let r = self.block(then_block, &mut then_);
                self.scopes.pop();
                r?;
                let mut else_ = Vec::new();
                if let Some(b) = else_block {
                    self.scopes.push(HashMap::new());
                    if let (Some(n), Some(ty)) = (else_name, &else_ty) {
                        self.bind_unknown(n, ty, at, &mut else_);
                    }
                    let r = self.block(b, &mut else_);
                    self.scopes.pop();
                    r?;
                }
                out.push(Stmt::If { cond, then_, else_ });
                Ok(())
            }
            AStmt::Defer { .. } => Err("`defer` is not modelled".into()),
            AStmt::Unsafe { .. } => Err("`unsafe` blocks are not modelled".into()),
            AStmt::Break { .. } if self.loop_depth > 0 => {
                out.push(Stmt::Break);
                Ok(())
            }
            AStmt::Continue { .. } if self.loop_depth > 0 => {
                out.push(Stmt::Continue);
                Ok(())
            }
            AStmt::Break { .. } | AStmt::Continue { .. } => {
                Err("`break` / `continue` outside a modelled loop".into())
            }
        }
    }

    /// A loop, with or without invariants (#23, #94). The condition must
    /// not call anything (it runs on every iteration, before the body).
    /// Without invariants, the VC knows nothing about the variables the
    /// loop changes at its head; the interval tier infers ranges for them.
    fn lower_loop(
        &mut self,
        span: &crate::ast::Span,
        invariants: &[ast::Expr],
        cond: Option<&ast::Expr>,
        body: &Block,
        step: Option<&ast::ForStep>,
    ) -> Result<super::Loop, String> {
        let invariants: Vec<_> = invariants
            .iter()
            .map(|inv| (inv.span(), self.clause(inv, None)))
            .collect();
        // An invariant whose check could be undefined (#148) leaves the
        // body unmodelled, like an `@assert`.
        if let Some((_, Err(why))) = invariants
            .iter()
            .find(|(_, inv)| inv.as_ref().is_err_and(|w| w == INT_OVERFLOW))
        {
            return Err(why.clone());
        }
        let cond = match cond {
            Some(c) => {
                let saved = self.lifted.take();
                let r = self.expr(c);
                self.lifted = saved;
                let c = r.map_err(|why| format!("the loop condition is not modelled: {}", why))?;
                if c.ty() != Ty::Bool {
                    return Err("the loop condition is not a bool".into());
                }
                c
            }
            None => Expr::Bool(true),
        };
        self.loop_depth += 1;
        let mut body_stmts = Vec::new();
        let r = self.block(body, &mut body_stmts);
        self.loop_depth -= 1;
        r?;
        let mut step_stmts = Vec::new();
        if let Some(step) = step {
            let s = match step {
                ast::ForStep::Assign { lhs, rhs } => AStmt::Assign {
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                    span: span.start..span.start,
                },
                ast::ForStep::Call(e) => AStmt::Expr {
                    expr: e.clone(),
                    span: span.start..span.start,
                },
            };
            self.stmt(&s, &mut step_stmts)?;
        }
        let mut changed = Vec::new();
        assigned_vars(&body_stmts, &mut changed);
        assigned_vars(&step_stmts, &mut changed);
        let havoc = changed
            .into_iter()
            .map(|v| {
                let fact = self.refined_vars.get(&v.name).and_then(|alias| {
                    self.ctx
                        .and_then(|c| c.instantiate(alias, &Expr::Var(v.clone())).ok())
                });
                (v, fact)
            })
            .collect();
        Ok(super::Loop {
            span: span.clone(),
            invariants,
            havoc,
            cond,
            body: body_stmts,
            step: step_stmts,
        })
    }

    /// A branch condition VIR can't encode exactly (#127): keep the parts
    /// it can, and replace each atom it can't with an unknown boolean, so
    /// the encodable guards still constrain the paths. Sound because both
    /// outcomes of an unknown atom are explored. Only for conditions that
    /// are inert (no calls, nothing undefined) outside `unsafe`; anything
    /// else leaves the body unmodelled, with `why`.
    fn abstract_cond(
        &mut self,
        cond: &ast::Expr,
        why: String,
        out: &mut Vec<Stmt>,
    ) -> Result<Expr, String> {
        if self.is_unsafe || !self.inert(cond) {
            return Err(why);
        }
        let e = self.weaken(cond, out);
        self.abstracted.get_or_insert_with(|| {
            format!(
                "a branch condition is only partly modelled ({}), so a model may take a \
                 path the real condition rules out",
                why
            )
        });
        Ok(e)
    }

    /// `e` as a bool, with every sub-condition VIR can't lower replaced by
    /// a fresh unconstrained boolean (introduced by a call-like havoc
    /// statement in `out`). `&&`, `||` and `!` are kept.
    fn weaken(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Expr {
        match e {
            ast::Expr::Paren { inner, .. } => return self.weaken(inner, out),
            ast::Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => return Expr::Not(Box::new(self.weaken(operand, out))),
            ast::Expr::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                lhs,
                rhs,
                ..
            } => {
                let l = Box::new(self.weaken(lhs, out));
                let r = Box::new(self.weaken(rhs, out));
                return if *op == BinOp::And {
                    Expr::And(l, r)
                } else {
                    Expr::Or(l, r)
                };
            }
            _ => {}
        }
        if let Ok(v) = self.expr(e)
            && v.ty() == Ty::Bool
        {
            return v;
        }
        let var = self.fresh("guard", Ty::Bool);
        let at = e.span().start;
        out.push(Stmt::Call {
            // An empty span: never the span of a real call site.
            site: at..at,
            callee: "<unencoded guard>".to_string(),
            args: Vec::new(),
            dest: Some(var.clone()),
        });
        Expr::Var(var)
    }

    /// A fresh variable of type `ty` holding an unknown value, introduced
    /// by a call-like havoc statement in `out` (at an empty span, never a
    /// real call site).
    fn havoc(&mut self, ty: Ty, at: usize, out: &mut Vec<Stmt>) -> Var {
        let var = self.fresh("unknown", ty);
        out.push(Stmt::Call {
            site: at..at,
            callee: "<unknown value>".to_string(),
            args: Vec::new(),
            dest: Some(var.clone()),
        });
        var
    }

    /// Bind `name`, of type `ty`, to an unknown value: the payload an
    /// `if let` binds (#137).
    fn bind_unknown(&mut self, name: &str, ty: &TypeExpr, at: usize, out: &mut Vec<Stmt>) {
        let b = match Ty::of(ty) {
            Some(t) => Binding::Val(self.havoc(t, at, out)),
            None if is_tagged(ty) => Binding::Tag(self.havoc(Ty::Bool, at, out)),
            None => Binding::Opaque,
        };
        self.bind(name, b);
    }

    /// The variant of an `opt` / `res` value as a `bool` (true for `some`
    /// / `ok`), lifting any calls into `out` first (#137).
    fn tag_value(&mut self, e: &ast::Expr, out: &mut Vec<Stmt>) -> Result<Expr, String> {
        let saved = self.lifted.replace(Vec::new());
        let r = self.tag(e);
        let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
        if r.is_ok() {
            out.extend(lifted);
        }
        r
    }

    /// [`Self::tag_value`] inside an expression: calls go to
    /// `self.lifted`. Only the variant is modelled: a constructor's
    /// payload is evaluated (for its calls and traps) and then forgotten.
    fn tag(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        use ast::Expr as E;
        match e {
            E::Paren { inner, .. } => self.tag(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Tag(v)) => Ok(Expr::Var(v.clone())),
                _ => Err(format!("`{}` is not a modelled opt / res variable", name)),
            },
            E::Some { value, .. } | E::Ok { value, .. } => {
                self.payload(value)?;
                Ok(Expr::Bool(true))
            }
            E::Err { value, .. } => {
                self.payload(value)?;
                Ok(Expr::Bool(false))
            }
            E::None { .. } => Ok(Expr::Bool(false)),
            call @ E::Call { .. } => {
                let v = self.call(call, None)?;
                let v = v.ok_or("call result has no modelled type")?;
                if v.ty != Ty::Bool {
                    return Err("call result is not an opt / res".into());
                }
                Ok(Expr::Var(v))
            }
            _ => Err("this opt / res expression is not modelled".into()),
        }
    }

    /// Evaluate a constructor's payload for its effects, then drop it.
    fn payload(&mut self, value: &ast::Expr) -> Result<(), String> {
        if self.inert(value) {
            return Ok(());
        }
        if self.lifted.is_none() {
            return Err("a call in a contract clause is not modelled".into());
        }
        let mut stmts = Vec::new();
        self.effect(value, &mut stmts)?;
        self.lifted.as_mut().expect("lifting").extend(stmts);
        Ok(())
    }

    /// `var := rhs`, where `rhs` may be a direct call.
    fn assign(&mut self, var: &Var, rhs: &ast::Expr, out: &mut Vec<Stmt>) -> Result<(), String> {
        if let call @ ast::Expr::Call { .. } = strip_parens(rhs) {
            let saved = self.lifted.replace(Vec::new());
            let r = self.call(call, Some(var.clone()));
            let lifted = std::mem::replace(&mut self.lifted, saved).unwrap_or_default();
            out.extend(lifted);
            return r.map(|_| ());
        }
        let value = self.value(rhs, out)?;
        if value.ty() != var.ty {
            return Err("assigned value has a different type".into());
        }
        out.push(Stmt::Assign {
            var: var.clone(),
            value,
        });
        Ok(())
    }

    /// Lift a call into `self.lifted`. Its result goes to `dest`, or to a
    /// fresh temporary when the result type is modelled; returns that.
    fn call(&mut self, e: &ast::Expr, dest: Option<Var>) -> Result<Option<Var>, String> {
        let ast::Expr::Call { callee, args, span } = e else {
            return Err("not a call".into());
        };
        if self.lifted.is_none() {
            return Err("calls are not modelled in contract clauses".into());
        }
        if self.short_circuit > 0 {
            return Err("a call on the right of `&&` / `||` is not modelled".into());
        }
        let callee = callee_name(callee).ok_or("indirect call")?;
        // A direct call to a fastC function (not through a local that
        // holds a function pointer): its signature's refinements apply,
        // and its `@ensures` may be assumed once it returns (#87).
        let direct = self.lookup(&callee).is_none();
        let key = callee.replace("::", "__");
        let refined_sig = direct
            .then(|| self.ctx.and_then(|c| c.refinements?.signature(&key)))
            .flatten();
        let ensures = direct
            .then(|| self.ctx.and_then(|c| c.callee_ensures.get(&key)))
            .flatten()
            .filter(|e| !e.clauses.is_empty());
        let mut vargs = Vec::with_capacity(args.len());
        for a in args {
            let lowered = match self.types.get(a) {
                Some(t) if Ty::of(t).is_some() => self.expr(a).ok(),
                // An `opt` / `res` argument: its variant (#137).
                Some(t) if is_tagged(t) => self.tag(a).ok(),
                _ => None,
            };
            match lowered {
                Some(v) => vargs.push(Some(v)),
                None if self.inert(a) => vargs.push(None),
                None => return Err("a call argument is not modelled".into()),
            }
        }
        let ret = self.types.get(e).and_then(|t| match Ty::of(t) {
            Some(t) => Some(t),
            None if is_tagged(t) => Some(Ty::Bool),
            None => None,
        });
        let dest = match (dest, ret) {
            (Some(d), Some(t)) if d.ty == t => Some(d),
            (Some(_), _) => return Err("call result type does not match its destination".into()),
            (None, Some(t)) => Some(self.fresh("call", t)),
            (None, None) => None,
        };
        let refined_params = refined_sig.filter(|sig| sig.params.iter().any(Option::is_some));
        if refined_params.is_some() || ensures.is_some() {
            // Arguments are evaluated left to right into temporaries.
            // Those for refined parameters are checked at the call, before
            // the callee runs. An assumed `@ensures` reads the arguments'
            // values at the call, which the temporaries keep even when the
            // result overwrites a variable an argument read.
            let mut pre = Vec::new();
            for (i, a) in vargs.iter_mut().enumerate() {
                let Some(v) = a.take() else { continue };
                let tmp = self.fresh("arg", v.ty());
                pre.push(Stmt::Assign {
                    var: tmp.clone(),
                    value: v,
                });
                *a = Some(Expr::Var(tmp.clone()));
                if let Some(Some(alias)) = refined_params.and_then(|sig| sig.params.get(i)) {
                    self.assert_flow(alias, &tmp, &args[i], &mut pre);
                }
            }
            self.lifted.as_mut().expect("lifting").extend(pre);
        }
        self.lifted.as_mut().expect("lifting").push(Stmt::Call {
            site: span.clone(),
            callee,
            args: vargs.clone(),
            dest: dest.clone(),
        });
        // The callee checked (or proved) its refined return value.
        if let (Some(sig), Some(d)) = (refined_sig, &dest)
            && let Some(alias) = &sig.ret
            && let Some(Ok(fact)) = self
                .ctx
                .map(|c| c.instantiate(alias, &Expr::Var(d.clone())))
        {
            self.lifted
                .as_mut()
                .expect("lifting")
                .push(Stmt::Assume(fact));
        }
        // The callee's `@ensures` held when it returned (#87): each clause
        // is proven, or checked at the callee's `return`.
        if let Some(ens) = ensures {
            for (idx, clause) in &ens.clauses {
                if let Some(fact) = instantiate_ensures(ens, clause, &vargs, dest.as_ref()) {
                    self.lifted
                        .as_mut()
                        .expect("lifting")
                        .push(Stmt::Assume(fact));
                    self.assumed.push((key.clone(), *idx, clause.clone()));
                }
            }
        }
        Ok(dest)
    }

    /// Can evaluating `e` neither change modelled state nor be undefined?
    /// Traps are fine (the path just ends).
    fn inert(&self, e: &ast::Expr) -> bool {
        let mut ok = true;
        let unsafe_fn = self.is_unsafe;
        visit(e, &mut |x| {
            use ast::Expr as E;
            let bad = match x {
                E::Call { .. } | E::Addr { .. } | E::AddrM { .. } | E::Closure { .. } => true,
                E::Unary { op, .. } => *op == UnaryOp::Neg,
                E::Binary { op, .. } => matches!(
                    op,
                    BinOp::Mul | BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr
                ),
                E::Deref { .. } | E::At { .. } => unsafe_fn,
                _ => false,
            };
            ok &= !bad;
        });
        ok
    }

    /// The table's integer type for a literal-shaped node.
    /// Looks through parentheses and minus signs the table has no entry
    /// for (synthetic wrappers).
    fn literal_ty(&self, e: &ast::Expr) -> Result<IntTy, String> {
        match self.types.get(e) {
            Some(t) => match Ty::of(t) {
                Some(Ty::Int(t)) => Ok(t),
                _ => Err("integer literal without a modelled type".into()),
            },
            None => match e {
                ast::Expr::Paren { inner, .. } => self.literal_ty(inner),
                ast::Expr::Unary { operand, .. } => self.literal_ty(operand),
                _ => Err("integer literal without a recorded type".into()),
            },
        }
    }

    /// The type lowering to C gives `e` when it picks an overflow check
    /// (`Lower::infer_expr_type`), for the shapes VIR models.
    fn c_view(&self, e: &ast::Expr) -> Option<Ty> {
        use ast::Expr as E;
        match e {
            E::IntLit { .. } => Some(Ty::Int(IntTy::I32)),
            E::BoolLit { .. } => Some(Ty::Bool),
            E::Paren { inner, .. } => self.c_view(inner),
            E::Unary { operand, .. } => self.c_view(operand),
            E::Binary { op, lhs, .. } => match op {
                BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or => Some(Ty::Bool),
                _ => self.c_view(lhs),
            },
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Val(v)) => Some(v.ty),
                Some(Binding::Opaque | Binding::Tag(_)) => None,
                // Lowering to C types a constant by its declaration.
                None => self.ctx?.consts.get(name).map(Expr::ty),
            },
            E::Cast { ty, .. } => Ty::of(ty),
            // A direct call: lowering reads the callee's declared return
            // type (only for a plain name, not `m.f` field syntax).
            E::Call { callee, .. } => match callee.as_ref() {
                E::Ident { name, .. } if self.lookup(name).is_none() => {
                    self.ctx?.returns.get(&name.replace("::", "__")).copied()
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The typechecker's type of `e`, looking through parentheses it
    /// recorded nothing for.
    fn checked_ty(&self, e: &ast::Expr) -> Option<Ty> {
        match self.types.get(e) {
            Some(t) => Ty::of(t),
            None => match e {
                ast::Expr::Paren { inner, .. } => self.checked_ty(inner),
                _ => None,
            },
        }
    }

    /// Lower a side-effect-free expression (calls are lifted when
    /// `self.lifted` is set) to its value at the type the typechecker
    /// gave it: `u8` / `u16` arithmetic, which C computes in `int`, is
    /// converted back to its type, as C does when it stores the value.
    fn expr(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        let v = self.expr_c(e)?;
        Ok(match (self.checked_ty(e), v.ty()) {
            (Some(Ty::Int(t)), Ty::Int(IntTy::I32)) if t.promoted() => {
                Expr::Cast(Box::new(v), IntTy::I32, t)
            }
            _ => v,
        })
    }

    /// Lower `e` to the value C computes for it: like [`Self::expr`], but
    /// `u8` / `u16` arithmetic stays in `int` (an `i32` expression that
    /// never overflows), as an operand of another operator or a cast sees
    /// it.
    fn expr_c(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        use ast::Expr as E;
        if let Some(v) = crate::typecheck::literal_value(e) {
            return int_lit(v, self.literal_ty(e)?);
        }
        let lowered = match e {
            E::BoolLit { value, .. } => Expr::Bool(*value),
            E::Paren { inner, .. } => return self.expr_c(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Val(v)) => Expr::Var(v.clone()),
                Some(Binding::Opaque) => {
                    return Err(format!("`{}` has a type VIR does not model", name));
                }
                Some(Binding::Tag(_)) => {
                    return Err(format!(
                        "`{}` is an opt / res; VIR models only is_some / is_ok over it",
                        name
                    ));
                }
                None => match self.ctx.and_then(|c| c.consts.get(name)) {
                    Some(k) => k.clone(),
                    None => return Err(format!("`{}` is not a parameter or local", name)),
                },
            },
            E::Unary { op, operand, .. } => {
                let a = self.expr_c(operand)?;
                let checked = self.checked_ty(operand);
                match (op, a.ty()) {
                    (UnaryOp::Not, Ty::Bool) => Expr::Not(Box::new(a)),
                    // `-x` for a `u8` / `u16` is `0 - x` in C `int`.
                    (UnaryOp::Neg, Ty::Int(_)) if matches!(checked, Some(Ty::Int(t)) if t.promoted()) =>
                    {
                        let zero = Expr::Int(0, IntTy::I32);
                        promoted_arith(ArithOp::Sub, zero, to_int(a)?)?
                    }
                    (UnaryOp::Neg, Ty::Int(t)) if t.size => {
                        return Err("negating a `usize` wraps differently on each target".into());
                    }
                    // Signed negation is checked at the operand's type
                    // (`__builtin_sub_overflow(0, x, ..)` into an `iN`).
                    (UnaryOp::Neg, Ty::Int(t))
                        if t.bits >= 32 || self.c_view(operand) == Some(Ty::Int(t)) =>
                    {
                        Expr::Neg(Box::new(a), t)
                    }
                    (UnaryOp::Neg, Ty::Int(_)) => {
                        return Err("the C negation check would use a different type".into());
                    }
                    _ => return Err("unsupported unary operator".into()),
                }
            }
            E::Binary { op, lhs, rhs, .. } => self.binary(*op, lhs, rhs)?,
            E::Cast { ty, expr, .. } => {
                // A literal that fits the target type is that value.
                if let Some(v) = crate::typecheck::literal_value(expr)
                    && let Some(Ty::Int(to)) = Ty::of(ty)
                    && v >= to.min()
                    && v <= to.max()
                {
                    return int_lit(v, to);
                }
                let a = self.expr_c(expr)?;
                let (Ty::Int(from), Some(Ty::Int(to))) = (a.ty(), Ty::of(ty)) else {
                    return Err("only integer casts are modelled".into());
                };
                // Conversions to unsigned are defined (mod 2^n); to signed
                // only when the value always fits.
                let fits = to.signed && to.bits > from.bits
                    || (to.signed == from.signed && to.bits >= from.bits);
                if !to.signed || fits {
                    Expr::Cast(Box::new(a), from, to)
                } else {
                    return Err(
                        "a narrowing cast to a signed type is implementation-defined".into(),
                    );
                }
            }
            call @ E::Call { .. } => {
                let v = self.call(call, None)?;
                Expr::Var(v.ok_or("call result has no modelled type")?)
            }
            E::At { base, index, span } => self.index_read(e, base, index, span)?,
            // is_some(e) / is_ok(e) and their negations (#137).
            E::Is { tag, value, .. } => {
                let t = self.tag(value)?;
                if tag.is_positive() {
                    t
                } else {
                    Expr::Not(Box::new(t))
                }
            }
            // unwrap_or(e, d): both are evaluated; the value is unknown,
            // since payloads are not modelled (#137).
            E::UnwrapOr { value, default, .. } => {
                if self.lifted.is_none() {
                    return Err("unwrap_or is not modelled in contract clauses".into());
                }
                let ty = self
                    .types
                    .get(e)
                    .and_then(Ty::of)
                    .ok_or("unwrap_or of a type VIR does not model")?;
                self.tag(value)?;
                self.payload(default)?;
                let mut stmts = Vec::new();
                let v = self.havoc(ty, e.span().start, &mut stmts);
                self.lifted.as_mut().expect("lifting").extend(stmts);
                Expr::Var(v)
            }
            _ => return Err("expression kind not modelled".into()),
        };
        // Cross-check against the typechecker. `u8` / `u16` arithmetic
        // is an `int` here.
        if let Some(t) = self.types.get(e) {
            let promoted = matches!(
                (Ty::of(t), lowered.ty()),
                (Some(Ty::Int(t)), Ty::Int(IntTy::I32)) if t.promoted()
            );
            if Ty::of(t) != Some(lowered.ty()) && !promoted {
                return Err("type disagrees with the typechecker".into());
            }
        }
        // The C checks this operation (#63): a goal here. (`u8` / `u16`
        // arithmetic, computed in `int`, has no overflow check; its
        // division has the zero check.)
        let promoted = matches!(self.checked_ty(e), Some(Ty::Int(t)) if t.promoted());
        if let E::Binary { span, .. } | E::Unary { span, .. } = e
            && let Some(kind) = checked_op(&lowered)
            && !(promoted && kind == SiteKind::Overflow)
        {
            self.place_check(kind, span, CheckGoal::Op(lowered.clone()));
        }
        Ok(lowered)
    }

    /// Place the safety check of the operation at `span` before the
    /// statement being lowered, when calls are being lifted (a body, not a
    /// clause) and the span names a single operation.
    fn place_check(&mut self, kind: SiteKind, span: &ast::Span, goal: CheckGoal) {
        if span.start >= span.end || self.op_spans.get(span) != Some(&1) {
            return;
        }
        if let Some(lifted) = self.lifted.as_mut() {
            lifted.push(Stmt::Check {
                site: Site {
                    kind,
                    span: span.clone(),
                },
                goal,
            });
        }
    }

    /// `at(base, index)` as a value (#88): any value of the element type,
    /// after a bounds check when the length is known (an array, or a
    /// slice bound once to a byte literal). Two reads of the same element
    /// are not known to agree, so a model of a body with a read is only
    /// inconclusive.
    fn index_read(
        &mut self,
        e: &ast::Expr,
        base: &ast::Expr,
        index: &ast::Expr,
        span: &ast::Span,
    ) -> Result<Expr, String> {
        let ty = self
            .types
            .get(e)
            .and_then(Ty::of)
            .ok_or("the element type is not modelled")?;
        if self.lifted.is_none() {
            return Err("an index read is not modelled here".into());
        }
        if !self.inert(base) {
            return Err("the indexed value is not modelled".into());
        }
        // `cast(usize, i)` is in range iff `i` is, on every target: `i`
        // is at most 64 bits and an array is shorter than 2^32.
        let inner = match strip_parens(index) {
            ast::Expr::Cast {
                ty: TypeExpr::Primitive(ast::PrimitiveType::Usize),
                expr,
                ..
            } => expr.as_ref(),
            other => other,
        };
        // The index as C computes it: `u8` / `u16` arithmetic stays in
        // `int`, unconverted.
        let lowered = match self.expr_c(inner) {
            Ok(i) if matches!(i.ty(), Ty::Int(_)) => Some(i),
            _ if self.inert(index) => None,
            _ => return Err("the index is not modelled".into()),
        };
        if let (Some(i), Some(len)) = (lowered, self.known_len(base)) {
            self.place_check(SiteKind::Bounds, span, CheckGoal::InRange { index: i, len });
        }
        let var = self.fresh("elem", ty);
        let at = span.start;
        self.lifted.as_mut().expect("lifting").push(Stmt::Call {
            // An empty span: never the span of a real call site.
            site: at..at,
            callee: "<index read>".to_string(),
            args: Vec::new(),
            dest: Some(var.clone()),
        });
        self.abstracted.get_or_insert_with(|| {
            "an array element read is modelled as any value of its type, so a model may \
             give two reads of one element different values"
                .to_string()
        });
        Ok(Expr::Var(var))
    }

    /// The length of the array or byte-literal slice `base`, if known.
    fn known_len(&self, base: &ast::Expr) -> Option<i128> {
        if let ast::Expr::Ident { name, .. } = strip_parens(base)
            && let Some(Binding::Opaque) = self.lookup(name)
            && let Some(n) = self.slice_lens.get(name)
        {
            return Some(*n);
        }
        match self.types.get(base)? {
            TypeExpr::Arr(_, n) => {
                let n = self.const_int(n)?;
                (0..=u32::MAX as i128).contains(&n).then_some(n)
            }
            _ => None,
        }
    }

    /// An integer constant expression's value: literals and literal
    /// constants.
    fn const_int(&self, e: &ast::ConstExpr) -> Option<i128> {
        match e {
            ast::ConstExpr::IntLit(v) => Some(*v),
            ast::ConstExpr::Paren(inner) => self.const_int(inner),
            ast::ConstExpr::Ident(name) => match self.ctx?.consts.get(name)? {
                Expr::Int(v, _) => Some(*v),
                _ => None,
            },
            _ => None,
        }
    }

    fn binary(&mut self, op: BinOp, lhs: &ast::Expr, rhs: &ast::Expr) -> Result<Expr, String> {
        let mut l = self.expr_c(lhs)?;
        let mut r = match op {
            BinOp::And | BinOp::Or => {
                self.short_circuit += 1;
                let r = self.expr_c(rhs);
                self.short_circuit -= 1;
                r?
            }
            _ => self.expr_c(rhs)?,
        };
        // `u8` / `u16` operands: C promotes both to `int`. Arithmetic is
        // then exact in `int` (refused where it could overflow `int`), and
        // a comparison compares the promoted values.
        let promoted = matches!(self.checked_ty(lhs), Some(Ty::Int(t)) if t.promoted());
        if promoted {
            let arith = matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem
            );
            if arith && self.c_view(lhs) != self.checked_ty(lhs) {
                return Err("the C arithmetic would use a different type".into());
            }
            if arith || l.ty() != r.ty() {
                l = to_int(l)?;
                r = to_int(r)?;
            }
            let a = match op {
                BinOp::Add => Some(ArithOp::Add),
                BinOp::Sub => Some(ArithOp::Sub),
                BinOp::Mul => Some(ArithOp::Mul),
                BinOp::Div => Some(ArithOp::Div),
                BinOp::Rem => Some(ArithOp::Rem),
                _ => None,
            };
            if let Some(a) = a {
                return promoted_arith(a, l, r);
            }
        }
        if l.ty() != r.ty() {
            return Err("operands of different types".into());
        }
        let cmp = |c| Ok(Expr::Cmp(c, Box::new(l.clone()), Box::new(r.clone())));
        let arith = |a: ArithOp| -> Result<Expr, String> {
            let Ty::Int(t) = l.ty() else {
                return Err("arithmetic on bool".into());
            };
            if t.promoted() {
                return Err(format!("{} arithmetic is computed in C `int`", t.name()));
            }
            // `i8` / `i16` division and remainder are computed in `int`
            // too. A remainder always fits (`MIN % -1` is 0, as in the
            // bitvector encoding), but `MIN / -1` is `MAX + 1` in `int`,
            // which no narrow model has.
            if a == ArithOp::Div && t.signed && t.bits < 32 {
                return Err("narrow division is computed in C `int`".into());
            }
            if self.c_view(lhs) != Some(Ty::Int(t)) {
                return Err("the C overflow check would use a different type".into());
            }
            Ok(Expr::Arith(a, Box::new(l.clone()), Box::new(r.clone()), t))
        };
        match op {
            BinOp::Add => arith(ArithOp::Add),
            BinOp::Sub => arith(ArithOp::Sub),
            BinOp::Mul => arith(ArithOp::Mul),
            BinOp::Div => arith(ArithOp::Div),
            BinOp::Rem => arith(ArithOp::Rem),
            BinOp::Eq => cmp(CmpOp::Eq),
            BinOp::Ne => cmp(CmpOp::Ne),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge if l.ty() == Ty::Bool => {
                Err("ordering on bool".into())
            }
            BinOp::Lt => cmp(CmpOp::Lt),
            BinOp::Le => cmp(CmpOp::Le),
            BinOp::Gt => cmp(CmpOp::Gt),
            BinOp::Ge => cmp(CmpOp::Ge),
            BinOp::And | BinOp::Or if l.ty() == Ty::Bool => Ok(if op == BinOp::And {
                Expr::And(Box::new(l), Box::new(r))
            } else {
                Expr::Or(Box::new(l), Box::new(r))
            }),
            _ => Err("bitwise operators are not modelled".into()),
        }
    }
}

/// `clause` (over the callee's parameters and `result`) with each
/// parameter replaced by its argument variable and `result` by `dest`.
/// `None` when it reads a parameter whose argument isn't modelled, or a
/// result that isn't.
fn instantiate_ensures(
    ens: &super::CalleeEnsures,
    clause: &Expr,
    args: &[Option<Expr>],
    dest: Option<&Var>,
) -> Option<Expr> {
    let mut out = clause.clone();
    // Parameters first: the argument temporaries are fresh locals, while
    // `dest` may itself be a variable named like a callee parameter.
    for p in &ens.params {
        if !super::vc::mentions(&out, &p.var.name) {
            continue;
        }
        match args.get(p.index) {
            Some(Some(arg @ Expr::Var(v))) if v.ty == p.var.ty => {
                out = super::subst_var(&out, &p.var.name, arg);
            }
            _ => return None,
        }
    }
    if let Some(r) = &ens.result
        && super::vc::mentions(&out, &r.name)
    {
        let d = dest.filter(|d| d.ty == r.ty)?;
        out = super::subst_var(&out, &r.name, &Expr::Var(d.clone()));
    }
    Some(out)
}

/// The clauses of `f`'s `@ensures` that a caller may assume after a
/// direct call returns (#87), provided each is proven or checked at every
/// `return` of `f` (the caller decides that from `f`'s level). A clause
/// qualifies when `f` never changes its parameters (the clause reads
/// their values at the `return`), `f` returns a value (a void function's
/// runtime check doesn't run when it falls off the end), `f` is neither
/// generic nor `unsafe`, and the clause has no operation that could be
/// undefined (a `MIN / -1` in it would become a proof obligation at
/// every call).
pub fn callee_ensures(f: &FnDecl, vir: &Function) -> Option<super::CalleeEnsures> {
    if !f.generics.is_empty() || f.is_unsafe || !vir.returns_value || !vir.params_stable {
        return None;
    }
    let clauses: Vec<(usize, Expr)> = vir
        .ensures
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let c = c.as_ref().ok()?;
            let mut enc = crate::discharge::bv::Encoder::new();
            (enc.encode(c).is_ok() && enc.ub.is_empty()).then(|| (i, c.clone()))
        })
        .collect();
    (!clauses.is_empty()).then(|| super::CalleeEnsures {
        params: vir.params.clone(),
        result: vir.result.clone(),
        clauses,
    })
}

/// The kind of runtime check the C performs for this operation, if any:
/// signed `+ - *` and signed negation overflow, and `/` `%` by zero.
fn checked_op(e: &Expr) -> Option<SiteKind> {
    match e {
        Expr::Arith(ArithOp::Add | ArithOp::Sub | ArithOp::Mul, _, _, t) if t.signed => {
            Some(SiteKind::Overflow)
        }
        Expr::Arith(ArithOp::Div | ArithOp::Rem, ..) => Some(SiteKind::DivZero),
        Expr::Neg(_, t) if t.signed => Some(SiteKind::Overflow),
        _ => None,
    }
}

/// The integer constant `v` of type `t`. A `usize` constant above
/// `2^32 - 1` has a different value on 32-bit targets, so it is refused.
fn int_lit(v: i128, t: IntTy) -> Result<Expr, String> {
    if v < t.min() || v > t.max() {
        return Err(format!("the literal {} does not fit {}", v, t.name()));
    }
    if t.size && v > IntTy::SIZE_MAX_ALL {
        return Err("a `usize` literal above 2^32 - 1 differs between targets".into());
    }
    Ok(Expr::Int(v, t))
}

/// A `u8` / `u16` value (or one already promoted) as the C `int` it is
/// promoted to.
fn to_int(v: Expr) -> Result<Expr, String> {
    match v.ty() {
        Ty::Int(IntTy::I32) => Ok(v),
        Ty::Int(t) if t.promoted() => Ok(Expr::Cast(Box::new(v), t, IntTy::I32)),
        _ => Err("operands of different types".into()),
    }
}

/// Why `u8` / `u16` arithmetic that could overflow C `int` is refused.
const INT_OVERFLOW: &str = "`u8` / `u16` arithmetic that could overflow C `int` is undefined";

/// `l op r` on promoted `u8` / `u16` operands, computed in C `int`. Only
/// modelled when it can't overflow `int` (which would be undefined): its
/// static range must fit. Then the `i32` operation is exact, and its trap
/// facts always hold.
fn promoted_arith(op: ArithOp, l: Expr, r: Expr) -> Result<Expr, String> {
    let e = Expr::Arith(op, Box::new(l), Box::new(r), IntTy::I32);
    let (lo, hi) = c_range(&e);
    if lo < IntTy::I32.min() || hi > IntTy::I32.max() {
        return Err(INT_OVERFLOW.into());
    }
    Ok(e)
}

/// Bounds on the value of a promoted expression, from its leaves' types.
fn c_range(e: &Expr) -> (i128, i128) {
    let full = |t: Ty| match t {
        Ty::Int(t) => (t.min(), t.max()),
        Ty::Bool => (0, 1),
    };
    match e {
        Expr::Int(v, _) => (*v, *v),
        Expr::Cast(a, _, to) => {
            let (lo, hi) = c_range(a);
            if lo >= to.min() && hi <= to.max() {
                (lo, hi)
            } else {
                (to.min(), to.max())
            }
        }
        Expr::Arith(op, a, b, IntTy::I32) => {
            let (a, b) = (c_range(a), c_range(b));
            let corners = |f: fn(i128, i128) -> i128| {
                let vs = [f(a.0, b.0), f(a.0, b.1), f(a.1, b.0), f(a.1, b.1)];
                (*vs.iter().min().unwrap(), *vs.iter().max().unwrap())
            };
            match op {
                ArithOp::Add => (a.0 + b.0, a.1 + b.1),
                ArithOp::Sub => (a.0 - b.1, a.1 - b.0),
                ArithOp::Mul => corners(|x, y| x * y),
                // |a / b| and |a % b| are at most |a|.
                ArithOp::Div | ArithOp::Rem => {
                    let m = a.0.abs().max(a.1.abs());
                    (-m, m)
                }
            }
        }
        other => full(other.ty()),
    }
}

/// Every variable a statement list may assign, in first-assignment order.
fn assigned_vars(stmts: &[Stmt], out: &mut Vec<Var>) {
    let add = |v: &Var, out: &mut Vec<Var>| {
        if !out.iter().any(|o| o.name == v.name) {
            out.push(v.clone());
        }
    };
    for s in stmts {
        match s {
            Stmt::Assign { var, .. } | Stmt::Ghost { var, .. } => add(var, out),
            Stmt::Call { dest: Some(d), .. } => add(d, out),
            Stmt::If { then_, else_, .. } => {
                assigned_vars(then_, out);
                assigned_vars(else_, out);
            }
            Stmt::Loop(l) => {
                for (v, _) in &l.havoc {
                    add(v, out);
                }
                assigned_vars(&l.body, out);
                assigned_vars(&l.step, out);
            }
            Stmt::Call { dest: None, .. }
            | Stmt::Check { .. }
            | Stmt::Eval(_)
            | Stmt::Return(_)
            | Stmt::Assume(_)
            | Stmt::Assert { .. }
            | Stmt::Break
            | Stmt::Continue => {}
        }
    }
}

fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match e {
        ast::Expr::Paren { inner, .. } => strip_parens(inner),
        other => other,
    }
}

/// `f(...)` -> `f`; `m::f(...)` (a field over an ident) -> `m::f`.
pub(crate) fn callee_name(callee: &ast::Expr) -> Option<String> {
    match callee {
        ast::Expr::Ident { name, .. } => Some(name.clone()),
        ast::Expr::Field { base, field, .. } => match base.as_ref() {
            ast::Expr::Ident { name, .. } => Some(format!("{}::{}", name, field)),
            _ => None,
        },
        _ => None,
    }
}
