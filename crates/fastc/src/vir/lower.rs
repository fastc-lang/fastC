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
//! - **Loops** (`while`, `for`) need invariants (#23) and are not
//!   modelled; nor are `switch`, `if let`, `defer`, `unsafe` blocks,
//!   `break` / `continue`, or stores through pointers, fields or indexes.

use std::collections::{HashMap, HashSet};

use crate::ast::{self, BinOp, Block, ElseBranch, FnDecl, Stmt as AStmt, TypeExpr, UnaryOp};
use crate::typecheck::FnTypes;

use super::{ArithOp, CmpOp, Expr, Function, IntTy, Stmt, Ty, Var};

/// What a name in scope stands for.
#[derive(Debug, Clone)]
enum Binding {
    /// A modelled variable.
    Val(Var),
    /// A variable of a type VIR does not model (pointer, struct, ...).
    Opaque,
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
}

/// Lower `f` (whose mangled name is `name`). `types` is the typechecker's
/// table for `f`; without it nothing can be modelled.
pub fn lower_function(f: &FnDecl, name: &str, types: Option<&FnTypes>) -> Function {
    let unmodelled = |why: &str| Function {
        name: name.to_string(),
        params: Vec::new(),
        result: None,
        requires: f.requires.iter().map(|_| Err(why.to_string())).collect(),
        ensures: f.ensures.iter().map(|_| Err(why.to_string())).collect(),
        body: Err(why.to_string()),
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: false,
    };
    let Some(types) = types else {
        return unmodelled("no type information for this function");
    };
    if !f.generics.is_empty() {
        return unmodelled("generic functions are verified per instantiation");
    }

    let mut lw = Lowerer {
        types,
        scopes: vec![HashMap::new()],
        lifted: None,
        short_circuit: 0,
        is_unsafe: f.is_unsafe,
        next_id: 0,
        result: None,
    };

    let mut params = Vec::new();
    let mut symbols = HashSet::new();
    for (index, p) in f.params.iter().enumerate() {
        let binding = match Ty::of(&p.ty) {
            Some(ty) => {
                let var = Var {
                    name: super::param_symbol(&p.name),
                    ty,
                };
                if !symbols.insert(var.name.clone()) {
                    return unmodelled("two parameters share an SMT name");
                }
                params.push(super::Param {
                    source: p.name.clone(),
                    index,
                    var: var.clone(),
                });
                Binding::Val(var)
            }
            None => Binding::Opaque,
        };
        lw.scopes[0].insert(p.name.clone(), binding);
    }

    let result = Ty::of(&f.return_type).map(|ty| Var {
        name: super::RESULT_SYMBOL.to_string(),
        ty,
    });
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

    let body = lw.body(f);

    Function {
        name: name.to_string(),
        params,
        result,
        requires,
        ensures,
        body,
        returns_value: !matches!(f.return_type, TypeExpr::Void),
        params_stable: params_stable(f),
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
        let b = match Ty::of(&p.ty) {
            Some(ty) => Binding::Val(Var {
                name: super::param_symbol(&p.name),
                ty,
            }),
            None => Binding::Opaque,
        };
        scope.insert(p.name.clone(), b);
    }
    let mut lw = Lowerer {
        types,
        scopes: vec![scope],
        lifted: None,
        short_circuit: 0,
        is_unsafe: f.is_unsafe,
        next_id: 0,
        result: None,
    };
    lw.expr(e)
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
            else_block,
            ..
        } => {
            names.push(name);
            out.push(expr);
            exprs_in_block(then_block, out, names);
            if let Some(b) = else_block {
                exprs_in_block(b, out, names);
            }
        }
        AStmt::While { cond, body, .. } => {
            out.push(cond);
            exprs_in_block(body, out, names);
        }
        AStmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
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
        | E::Field { base: operand, .. } => visit(operand, f),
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

    fn body(&mut self, f: &FnDecl) -> Result<Vec<Stmt>, String> {
        if let Some(why) = body_hazard(f) {
            return Err(why);
        }
        let mut out = Vec::new();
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

    fn stmt(&mut self, s: &AStmt, out: &mut Vec<Stmt>) -> Result<(), String> {
        match s {
            AStmt::Let { name, ty, init, .. } => {
                match Ty::of(ty) {
                    Some(t) => {
                        let var = self.fresh(name, t);
                        self.assign(&var, init, out)?;
                        self.bind(name, Binding::Val(var));
                    }
                    None => {
                        self.effect(init, out)?;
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
                    Some(Binding::Val(var)) => self.assign(&var, rhs, out),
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
                let cond = self.value(cond, out)?;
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
                if self.result.is_some() {
                    let e = match strip_parens(v) {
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
                    out.push(Stmt::Return(Some(e)));
                } else {
                    self.effect(v, out)?;
                    out.push(Stmt::Return(None));
                }
                Ok(())
            }
            AStmt::Expr { expr, .. } | AStmt::Discard { expr, .. } => self.effect(expr, out),
            AStmt::Block(b) => self.block(b, out),
            AStmt::While { .. } | AStmt::For { .. } => {
                Err("the body has a loop (loop invariants are #23)".into())
            }
            AStmt::Switch { .. } => Err("`switch` is not modelled".into()),
            AStmt::IfLet { .. } => Err("`if let` is not modelled".into()),
            AStmt::Defer { .. } => Err("`defer` is not modelled".into()),
            AStmt::Unsafe { .. } => Err("`unsafe` blocks are not modelled".into()),
            AStmt::Break { .. } | AStmt::Continue { .. } => {
                Err("`break` / `continue` outside a modelled loop".into())
            }
        }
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
        let mut vargs = Vec::with_capacity(args.len());
        for a in args {
            let modelled = self.types.get(a).and_then(Ty::of).is_some();
            let lowered = if modelled { self.expr(a).ok() } else { None };
            match lowered {
                Some(v) => vargs.push(Some(v)),
                None if self.inert(a) => vargs.push(None),
                None => return Err("a call argument is not modelled".into()),
            }
        }
        let ret = self.types.get(e).and_then(Ty::of);
        let dest = match (dest, ret) {
            (Some(d), Some(t)) if d.ty == t => Some(d),
            (Some(_), _) => return Err("call result type does not match its destination".into()),
            (None, Some(t)) => Some(self.fresh("call", t)),
            (None, None) => None,
        };
        self.lifted.as_mut().expect("lifting").push(Stmt::Call {
            site: span.clone(),
            callee,
            args: vargs,
            dest: dest.clone(),
        });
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
            E::Ident { name, .. } => match self.lookup(name)? {
                Binding::Val(v) => Some(v.ty),
                Binding::Opaque => None,
            },
            E::Cast { ty, .. } => Ty::of(ty),
            _ => None,
        }
    }

    /// Lower a side-effect-free expression (calls are lifted when
    /// `self.lifted` is set).
    fn expr(&mut self, e: &ast::Expr) -> Result<Expr, String> {
        use ast::Expr as E;
        if let Some(v) = crate::typecheck::literal_value(e) {
            return Ok(Expr::Int(v, self.literal_ty(e)?));
        }
        let lowered = match e {
            E::BoolLit { value, .. } => Expr::Bool(*value),
            E::Paren { inner, .. } => return self.expr(inner),
            E::Ident { name, .. } => match self.lookup(name) {
                Some(Binding::Val(v)) => Expr::Var(v.clone()),
                Some(Binding::Opaque) => {
                    return Err(format!("`{}` has a type VIR does not model", name));
                }
                None => return Err(format!("`{}` is not a parameter or local", name)),
            },
            E::Unary { op, operand, .. } => {
                let a = self.expr(operand)?;
                match (op, a.ty()) {
                    (UnaryOp::Not, Ty::Bool) => Expr::Not(Box::new(a)),
                    (UnaryOp::Neg, Ty::Int(t)) if t.bits >= 32 => Expr::Neg(Box::new(a), t),
                    (UnaryOp::Neg, Ty::Int(_)) => {
                        return Err("negating a narrow integer happens in C `int`".into());
                    }
                    _ => return Err("unsupported unary operator".into()),
                }
            }
            E::Binary { op, lhs, rhs, .. } => self.binary(*op, lhs, rhs)?,
            E::Cast { ty, expr, .. } => {
                let a = self.expr(expr)?;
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
            _ => return Err("expression kind not modelled".into()),
        };
        // Cross-check against the typechecker.
        if let Some(t) = self.types.get(e)
            && Ty::of(t) != Some(lowered.ty())
        {
            return Err("type disagrees with the typechecker".into());
        }
        Ok(lowered)
    }

    fn binary(&mut self, op: BinOp, lhs: &ast::Expr, rhs: &ast::Expr) -> Result<Expr, String> {
        let l = self.expr(lhs)?;
        let r = match op {
            BinOp::And | BinOp::Or => {
                self.short_circuit += 1;
                let r = self.expr(rhs);
                self.short_circuit -= 1;
                r?
            }
            _ => self.expr(rhs)?,
        };
        if l.ty() != r.ty() {
            return Err("operands of different types".into());
        }
        let cmp = |c| Ok(Expr::Cmp(c, Box::new(l.clone()), Box::new(r.clone())));
        let arith = |a: ArithOp| -> Result<Expr, String> {
            let Ty::Int(t) = l.ty() else {
                return Err("arithmetic on bool".into());
            };
            if !t.signed && t.bits < 32 {
                return Err(format!("{} arithmetic is computed in C `int`", t.name()));
            }
            if matches!(a, ArithOp::Div | ArithOp::Rem) && t.bits < 32 {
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
