//! `fastc fmt --compact`: rewrite long-form bodies into the compact form of
//! RFC 0010 wherever the two mean the same program.
//!
//! The rewrite is syntactic, with only what one file says about types (its
//! own declarations, the prelude's signatures and the locals it declares).
//! It only makes a change the compiler elaborates back into exactly the
//! tree it started from, so a file compiles to the same C, with the same
//! proof obligations, before and after:
//!
//! - `-> void` is left out and conditions lose their outer parentheses
//!   (printed by the formatter in compact mode);
//! - `x = (x op e);` becomes `x op= e;` when `x` contains no call;
//! - `(a + b) + c` becomes `a + b + c` for `+ * && || & | ^`;
//! - `cast(T, 3)` becomes `3` where the context fixes `T` (an annotated
//!   `let`, the other operand of a binary operator, an assignment to a
//!   local of type `T`, a `return` from a function returning `T`, a
//!   parameter of a non-generic function declared in this file or the
//!   prelude, a field of a non-generic struct declared in this file), and
//!   `T` is not the literal's own type (`i32`, `f64`);
//! - `let x: T = e;` becomes `let x = e;` when `e` shows `T` on its own (a
//!   cast, a literal of its own type, a comparison, a struct literal, a
//!   call whose declared return type is `T`, a local of type `T`, ...).
//!   Only for types that cannot be refinement aliases: a refined `let`
//!   carries an obligation that inference would drop.
//!
//! Contract clauses (`@requires`, `@ensures`, `@assert`, `@invariant`,
//! `@example`, `where`) are spec layer and are never touched.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    BinOp, Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, PrimitiveType, Stmt,
    TypeExpr, UnaryOp,
};

/// What the rewrite knows about names, from the file and the prelude.
#[derive(Default)]
struct Env {
    /// Functions by name (`f`, `vec::len`): the parameter types of a
    /// non-generic one, and the return type when it names no type
    /// parameter.
    fns: HashMap<String, (Option<Vec<TypeExpr>>, Option<TypeExpr>)>,
    /// Non-generic structs: field types.
    structs: HashMap<String, HashMap<String, TypeExpr>>,
    /// Struct, enum and opaque names that are not aliases: types a `let`
    /// may infer without losing a refinement.
    plain_types: HashSet<String>,
    /// Scopes of locals and parameters with their declared types.
    scopes: Vec<HashMap<String, TypeExpr>>,
    /// Return type of the function being rewritten.
    ret: Option<TypeExpr>,
    /// Type parameters of the function being rewritten.
    generics: HashSet<String>,
    /// Rewriting inside a `mod`, where a bare name may mean the module's
    /// own item: calls and struct literals are left alone there.
    in_mod: bool,
}

impl Env {
    fn local(&self, name: &str) -> Option<&TypeExpr> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn is_local(&self, name: &str) -> bool {
        self.local(name).is_some()
    }

    fn bind(&mut self, name: &str, ty: TypeExpr) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_string(), ty);
        }
    }

    /// The parameter types and return type of a call to `callee`, if it is
    /// a non-generic function this file or the prelude declares (and not
    /// a local of function type).
    fn signature(&self, callee: &Expr) -> Option<&(Option<Vec<TypeExpr>>, Option<TypeExpr>)> {
        match callee {
            Expr::Ident { name, .. } if !self.in_mod && !self.is_local(name) => self.fns.get(name),
            _ => None,
        }
    }

    fn params(&self, callee: &Expr) -> Option<Vec<TypeExpr>> {
        self.signature(callee).and_then(|(p, _)| p.clone())
    }

    fn ret_of(&self, callee: &Expr) -> Option<TypeExpr> {
        self.signature(callee).and_then(|(_, r)| r.clone())
    }

    /// Can a `let` of type `ty` lose its annotation without losing
    /// anything? Only when no part of `ty` could be a refinement alias.
    fn plain(&self, ty: &TypeExpr) -> bool {
        match ty {
            TypeExpr::Primitive(_) => true,
            TypeExpr::Named(n) => self.plain_types.contains(n) && !self.generics.contains(n),
            TypeExpr::NamedGeneric(n, args) => {
                self.plain_types.contains(n)
                    && !self.generics.contains(n)
                    && args.iter().all(|a| self.plain(a))
            }
            TypeExpr::Ref(t)
            | TypeExpr::Mref(t)
            | TypeExpr::Raw(t)
            | TypeExpr::Rawm(t)
            | TypeExpr::Slice(t)
            | TypeExpr::Opt(t) => self.plain(t),
            TypeExpr::Res(a, b) => self.plain(a) && self.plain(b),
            TypeExpr::Fn { params, ret, .. } => {
                params.iter().all(|p| self.plain(p)) && (**ret == TypeExpr::Void || self.plain(ret))
            }
            _ => false,
        }
    }

    fn collect(&mut self, items: &[Item], prefix: &str, fns: bool) {
        for item in items {
            match item {
                Item::Fn(f) if fns => {
                    let names: Vec<&String> = f.generics.iter().map(|g| &g.name).collect();
                    let params = f
                        .generics
                        .is_empty()
                        .then(|| f.params.iter().map(|p| p.ty.clone()).collect());
                    let ret = (!crate::typecheck::mentions_any(&f.return_type, &names))
                        .then(|| f.return_type.clone());
                    self.fns
                        .insert(format!("{prefix}{}", f.name), (params, ret));
                }
                Item::Struct(s) => {
                    self.plain_types.insert(s.name.clone());
                    if s.generics.is_empty() && prefix.is_empty() {
                        self.structs.insert(
                            s.name.clone(),
                            s.fields
                                .iter()
                                .map(|f| (f.name.clone(), f.ty.clone()))
                                .collect(),
                        );
                    }
                }
                Item::Enum(e) => {
                    self.plain_types.insert(e.name.clone());
                    // A payload variant is called like a function
                    // (RFC 0011): `E_V(cast(i64, 1))` is `E_V(1)`.
                    // A generic enum's constructors are typed by their
                    // arguments, like a generic fn's calls: left alone.
                    if fns && e.generics.is_empty() {
                        for v in &e.variants {
                            if let Some(payload) = &v.fields {
                                self.fns.insert(
                                    format!("{prefix}{}_{}", e.name, v.name),
                                    (Some(payload.clone()), Some(TypeExpr::Named(e.name.clone()))),
                                );
                            }
                        }
                    }
                }
                Item::Opaque(o) => {
                    self.plain_types.insert(o.name.clone());
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        self.collect(body, &format!("{prefix}{}::", m.name), fns);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Rewrite `file`'s function bodies into the compact form. Print the
/// result with a formatter in compact mode
/// ([`super::Formatter::set_compact`]).
pub fn rewrite(file: &mut File) {
    let mut env = Env::default();
    let prelude = crate::prelude::prelude_items();
    env.collect(&prelude, "", true);
    // A file's own declarations; a name it declares hides the prelude's
    // (an alias named like a prelude struct is not plain).
    env.collect(&file.items, "", true);
    let mut aliases = Vec::new();
    collect_aliases(&file.items, &mut aliases);
    for a in aliases {
        env.plain_types.remove(&a);
        env.structs.remove(&a);
    }
    items(&mut file.items, &mut env);
}

fn collect_aliases(items: &[Item], out: &mut Vec<String>) {
    for item in items {
        match item {
            Item::TypeAlias(a) => out.push(a.name.clone()),
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    collect_aliases(body, out);
                }
            }
            _ => {}
        }
    }
}

fn items(items: &mut [Item], env: &mut Env) {
    for item in items {
        match item {
            Item::Fn(f) => fn_decl(f, env),
            Item::Mod(m) => {
                if let Some(body) = &mut m.body {
                    let outer = std::mem::replace(&mut env.in_mod, true);
                    self::items(body, env);
                    env.in_mod = outer;
                }
            }
            Item::Impl(b) => {
                for f in &mut b.methods {
                    fn_decl(f, env);
                }
            }
            _ => {}
        }
    }
}

fn fn_decl(f: &mut FnDecl, env: &mut Env) {
    // A predicate's expression is a specification (RFC 0023): the body
    // shorthand does not apply to it.
    if f.is_pred() {
        return;
    }
    let mut params = HashMap::new();
    for p in &f.params {
        params.insert(p.name.clone(), p.ty.clone());
    }
    // A generic function's `T` is not a type a literal can take.
    let generic = !f.generics.is_empty();
    env.scopes = vec![params];
    env.ret = (!generic).then(|| f.return_type.clone());
    env.generics = f.generics.iter().map(|g| g.name.clone()).collect();
    block(&mut f.body, env);
    env.scopes.clear();
    env.ret = None;
    env.generics.clear();
}

fn block(b: &mut Block, env: &mut Env) {
    env.scopes.push(HashMap::new());
    for s in &mut b.stmts {
        stmt(s, env);
    }
    env.scopes.pop();
}

/// A literal's own type: `i32` for an integer, `f64` for a float.
fn own_type(lit: &Expr) -> Option<PrimitiveType> {
    match lit {
        Expr::IntLit { .. } => Some(PrimitiveType::I32),
        Expr::FloatLit { .. } => Some(PrimitiveType::F64),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } => own_type(operand),
        _ => None,
    }
}

/// The literal value of an integer literal, negated or not.
fn int_value(lit: &Expr) -> Option<i128> {
    match lit {
        Expr::IntLit { value, .. } => Some(*value),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } => int_value(operand).map(|v| -v),
        _ => None,
    }
}

/// `cast(T, lit)` where the compiler would type `lit` as `T` from a
/// context expecting `T`: `T` is an integer type (for an integer literal
/// that fits it) or `f32` (for a float literal), and not the literal's own
/// type. Returns the literal.
fn droppable_cast(e: &Expr, expected: Option<&TypeExpr>) -> Option<Expr> {
    let Expr::Cast { ty, expr, .. } = e else {
        return None;
    };
    if expected.is_some_and(|x| x != ty) {
        return None;
    }
    let TypeExpr::Primitive(p) = ty else {
        return None;
    };
    let own = own_type(expr)?;
    if own == *p {
        return None;
    }
    let ok = match own {
        PrimitiveType::I32 => {
            let v = int_value(expr)?;
            int_range(*p).is_some_and(|(lo, hi)| (lo..=hi).contains(&v))
        }
        _ => matches!(
            *p,
            PrimitiveType::F32 | PrimitiveType::F32Ieee | PrimitiveType::F64Ieee
        ),
    };
    ok.then(|| (**expr).clone())
}

fn int_range(p: PrimitiveType) -> Option<(i128, i128)> {
    use PrimitiveType as P;
    Some(match p {
        P::I8 => (i8::MIN.into(), i8::MAX.into()),
        P::I16 => (i16::MIN.into(), i16::MAX.into()),
        P::I32 => (i32::MIN.into(), i32::MAX.into()),
        P::I64 | P::Isize => (i64::MIN.into(), i64::MAX.into()),
        P::U8 => (0, u8::MAX.into()),
        P::U16 => (0, u16::MAX.into()),
        P::U32 => (0, u32::MAX.into()),
        P::U64 | P::Usize => (0, u64::MAX.into()),
        _ => return None,
    })
}

/// Replace `*e` by its literal when it is a droppable `cast(T, lit)`.
fn drop_cast(e: &mut Expr, expected: &TypeExpr) {
    if let Some(lit) = droppable_cast(e, Some(expected)) {
        *e = lit;
    }
}

/// Is `e` typed only by its literals (so a literal next to it has no
/// operand to take its type from)?
fn literal_only(e: &Expr) -> bool {
    match e {
        Expr::IntLit { .. } | Expr::FloatLit { .. } => true,
        Expr::Paren { inner, .. } => literal_only(inner),
        Expr::Unary {
            op: UnaryOp::Neg | UnaryOp::BitNot,
            operand,
            ..
        } => literal_only(operand),
        Expr::Binary { op, lhs, rhs, .. } => {
            !comparison(*op) && literal_only(lhs) && literal_only(rhs)
        }
        _ => false,
    }
}

fn comparison(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or
    )
}

/// The type `e` has on its own, as far as this file shows it.
fn evident_type(e: &Expr, env: &Env) -> Option<TypeExpr> {
    use PrimitiveType as P;
    Some(match e {
        Expr::Cast { ty, .. } => ty.clone(),
        Expr::IntLit { .. } => TypeExpr::Primitive(P::I32),
        Expr::FloatLit { .. } => TypeExpr::Primitive(P::F64),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
            ..
        } if matches!(
            operand.as_ref(),
            Expr::IntLit { .. } | Expr::FloatLit { .. }
        ) =>
        {
            evident_type(operand, env)?
        }
        Expr::BoolLit { .. }
        | Expr::Unary {
            op: UnaryOp::Not, ..
        }
        | Expr::Is { .. } => TypeExpr::Primitive(P::Bool),
        Expr::IntFn {
            op: crate::ast::IntFn::BitCast(ty),
            ..
        } => ty.clone(),
        Expr::FloatFn { .. } => TypeExpr::Primitive(P::Bool),
        Expr::Binary { op, .. } if comparison(*op) => TypeExpr::Primitive(P::Bool),
        Expr::CStr { .. } => TypeExpr::Raw(Box::new(TypeExpr::Primitive(P::U8))),
        Expr::Bytes { .. } => TypeExpr::Slice(Box::new(TypeExpr::Primitive(P::U8))),
        Expr::None { ty, .. } => TypeExpr::Opt(Box::new(ty.clone())),
        Expr::SizeOf { .. } => TypeExpr::Primitive(P::Usize),
        Expr::StructLit { name, .. } if !env.in_mod && env.structs.contains_key(name) => {
            TypeExpr::Named(name.clone())
        }
        Expr::Ident { name, .. } => env.local(name)?.clone(),
        Expr::Call { callee, .. } => env.ret_of(callee)?,
        Expr::Paren { inner, .. } => evident_type(inner, env)?,
        // A closure is lifted to a function of this type.
        Expr::Closure { params, ret, .. } => TypeExpr::Fn {
            is_unsafe: false,
            params: params.iter().map(|p| p.ty.clone()).collect(),
            ret: Box::new(ret.clone()),
        },
        _ => return None,
    })
}

/// `let name: ty = init;` in the compact form. Returns the binding's
/// declared type, for the scope.
fn compact_let(ty: &mut TypeExpr, init: &mut Expr, env: &mut Env) -> TypeExpr {
    let declared = ty.clone();
    if *ty == TypeExpr::Infer {
        expr(init, env);
        return evident_type(init, env).unwrap_or(TypeExpr::Infer);
    }
    expr_expecting(init, &declared, env);
    if let Some(lit) = droppable_cast(init, Some(&declared)) {
        // `let n: u64 = 0;` keeps its type: the literal needs it.
        *init = lit;
    } else if env.plain(&declared) && evident_type(init, env).as_ref() == Some(&declared) {
        *ty = TypeExpr::Infer;
    }
    declared
}

fn stmt(s: &mut Stmt, env: &mut Env) {
    match s {
        Stmt::Let { name, ty, init, .. } => {
            let declared = compact_let(ty, init, env);
            env.bind(name, declared);
        }
        Stmt::GhostLet { name, ty, init, .. } => {
            expr(init, env);
            env.bind(name, ty.clone());
        }
        Stmt::Assign { lhs, rhs, .. } => assign(lhs, rhs, env),
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            expr(cond, env);
            block(then_block, env);
            match else_block {
                Some(ElseBranch::ElseIf(s)) => stmt(s, env),
                Some(ElseBranch::Else(b)) => block(b, env),
                None => {}
            }
        }
        Stmt::IfLet {
            name,
            expr: e,
            then_block,
            else_name,
            else_block,
            ..
        } => {
            expr(e, env);
            // The bound names hide outer locals; their types are not
            // needed, only that they are locals.
            env.scopes
                .push(HashMap::from([(name.clone(), TypeExpr::Infer)]));
            block(then_block, env);
            env.scopes.pop();
            if let Some(b) = else_block {
                let bound = else_name.iter().map(|n| (n.clone(), TypeExpr::Infer));
                env.scopes.push(bound.collect());
                block(b, env);
                env.scopes.pop();
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr(scrutinee, env);
            for arm in arms {
                // The binders hide outer locals, like an `if let`'s.
                let bound = arm
                    .pattern
                    .kind
                    .bound_names()
                    .into_iter()
                    .map(|n| (n.to_string(), TypeExpr::Infer));
                env.scopes.push(bound.collect());
                block(&mut arm.body, env);
                env.scopes.pop();
            }
        }
        Stmt::While { cond, body, .. } => {
            expr(cond, env);
            block(body, env);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            ..
        } => {
            env.scopes.push(HashMap::new());
            match init {
                Some(ForInit::Let { name, ty, init }) => {
                    let declared = compact_let(ty, init, env);
                    env.bind(name, declared);
                }
                Some(ForInit::Assign { lhs, rhs }) => assign(lhs, rhs, env),
                Some(ForInit::Call(e)) => expr(e, env),
                None => {}
            }
            if let Some(c) = cond {
                expr(c, env);
            }
            match step {
                Some(ForStep::Assign { lhs, rhs }) => assign(lhs, rhs, env),
                Some(ForStep::Call(e)) => expr(e, env),
                None => {}
            }
            block(body, env);
            env.scopes.pop();
        }
        Stmt::Switch {
            expr: e,
            cases,
            default,
            ..
        } => {
            expr(e, env);
            for case in cases {
                env.scopes.push(HashMap::new());
                for s in &mut case.stmts {
                    stmt(s, env);
                }
                env.scopes.pop();
            }
            if let Some(stmts) = default {
                env.scopes.push(HashMap::new());
                for s in stmts {
                    stmt(s, env);
                }
                env.scopes.pop();
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                match env.ret.clone() {
                    Some(ret) => {
                        expr_expecting(v, &ret, env);
                        drop_cast(v, &ret);
                    }
                    None => expr(v, env),
                }
            }
        }
        Stmt::Expr { expr: e, .. } | Stmt::Discard { expr: e, .. } => expr(e, env),
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } => block(body, env),
        Stmt::Block(b) => block(b, env),
        Stmt::Assert { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

/// Does `e` contain a call (or a closure)? A compound assignment's target
/// is evaluated twice, so it may not.
fn has_call(e: &Expr) -> bool {
    matches!(e, Expr::Call { .. } | Expr::Closure { .. }) || e.children().into_iter().any(has_call)
}

fn same(a: &Expr, b: &Expr) -> bool {
    super::expr_to_source(a) == super::expr_to_source(b)
}

/// `lhs = rhs` in the compact form: `lhs op= e` for `lhs = (lhs op e)`.
fn assign(lhs: &mut Expr, rhs: &mut Expr, env: &mut Env) {
    expr(lhs, env);
    let target = match lhs {
        Expr::Ident { name, .. } => env.local(name).cloned(),
        _ => None,
    };
    match &target {
        Some(t) if *t != TypeExpr::Infer => {
            expr_expecting(rhs, t, env);
            drop_cast(rhs, t);
        }
        _ => expr(rhs, env),
    }
    let Expr::Paren { inner, span } = rhs else {
        return;
    };
    let Expr::Binary {
        op,
        lhs: left,
        rhs: value,
        span: bin_span,
    } = inner.as_mut()
    else {
        return;
    };
    if comparison(*op) || has_call(lhs) || !same(lhs, left) {
        return;
    }
    // The parser's tree for `lhs op= e`: the parentheses are synthetic
    // (their span is their contents'), the left operand is `lhs` itself,
    // and a binary `e` sits in synthetic parentheses.
    **left = lhs.clone();
    if let Expr::Paren {
        inner: v,
        span: vspan,
    } = value.as_mut()
        && matches!(v.as_ref(), Expr::Binary { .. })
    {
        *vspan = v.span();
    }
    *span = bin_span.clone();
}

/// [`expr`] where the context expects `ty`: the expression's own
/// literals can lose their casts as usual; nothing more, because only
/// literals take a type from the context.
fn expr_expecting(e: &mut Expr, ty: &TypeExpr, env: &mut Env) {
    // `some(cast(u8, 1))` where an `opt(u8)` is expected, ...
    match (&mut *e, ty) {
        (Expr::Some { value, .. }, TypeExpr::Opt(t))
        | (Expr::Ok { value, .. }, TypeExpr::Res(t, _))
        | (Expr::Err { value, .. }, TypeExpr::Res(_, t)) => {
            let t = (**t).clone();
            expr_expecting(value, &t, env);
            drop_cast(value, &t);
        }
        (Expr::Paren { inner, .. }, _) => {
            expr_expecting(inner, ty, env);
        }
        _ => expr(e, env),
    }
}

fn expr(e: &mut Expr, env: &mut Env) {
    match e {
        Expr::Binary { op, lhs, rhs, .. } => {
            expr(lhs, env);
            expr(rhs, env);
            // A literal takes the other operand's type.
            if !literal_only(lhs)
                && let Some(lit) = droppable_cast(rhs, None)
            {
                **rhs = lit;
            }
            if !literal_only(rhs)
                && let Some(lit) = droppable_cast(lhs, None)
            {
                **lhs = lit;
            }
            // `(a + b) + c` -> `a + b + c`.
            if crate::parser::chainable(*op)
                && let Expr::Paren { inner, span } = lhs.as_mut()
                && matches!(inner.as_ref(), Expr::Binary { op: o, .. } if o == op)
            {
                *span = inner.span();
            }
        }
        Expr::Call { callee, args, .. } => {
            expr(callee, env);
            let params = env.params(callee);
            for (i, a) in args.iter_mut().enumerate() {
                match params.as_ref().and_then(|p| p.get(i)) {
                    Some(t) => {
                        expr_expecting(a, t, env);
                        drop_cast(a, t);
                    }
                    None => expr(a, env),
                }
            }
        }
        Expr::StructLit { name, fields, .. } => {
            let decl = (!env.in_mod)
                .then(|| env.structs.get(name).cloned())
                .flatten();
            for f in fields {
                match decl.as_ref().and_then(|d| d.get(&f.name)) {
                    Some(t) => {
                        expr_expecting(&mut f.value, t, env);
                        drop_cast(&mut f.value, t);
                    }
                    None => expr(&mut f.value, env),
                }
            }
        }
        Expr::Closure {
            params, ret, body, ..
        } => {
            let outer_ret = env.ret.replace(ret.clone());
            let mut scope = HashMap::new();
            for p in params.iter() {
                scope.insert(p.name.clone(), p.ty.clone());
            }
            env.scopes.push(scope);
            block(body, env);
            env.scopes.pop();
            env.ret = outer_ret;
        }
        _ => {
            for c in e.children_mut() {
                expr(c, env);
            }
        }
    }
}

/// Does a bare condition need its parentheses: a struct literal at its
/// top level, outside any delimiter, would read as the block?
pub fn needs_parens(e: &Expr) -> bool {
    match e {
        Expr::StructLit { .. } => true,
        Expr::Binary { lhs, rhs, .. } => needs_parens(lhs) || needs_parens(rhs),
        Expr::Unary { operand, .. } => needs_parens(operand),
        Expr::Field { base, .. } => needs_parens(base),
        Expr::Call { callee, .. } => needs_parens(callee),
        _ => false,
    }
}
