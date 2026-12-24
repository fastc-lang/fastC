//! Pre-resolve desugar pass.
//!
//! Lifts every `Item::Impl` method to a free function named
//! `Target_method`, substituting `Self` for the impl'd target type in
//! signatures and body type annotations. After this pass, every method is
//! reachable as an ordinary `Type_method` function.
//!
//! `Item::Impl` and `Item::Trait` items remain in the AST so subsequent
//! passes can read the trait-impl mapping (which type implements which
//! trait) and trait method signatures. Resolve/typecheck/mono skip the
//! bodies of these items but consult them for trait dispatch.
//!
//! Method-call *expressions* (`x.method(args)`) are not rewritten here —
//! that needs type information and happens later, inside the
//! monomorphization pass (see `mono::rewrite_expr`).

use crate::ast::{
    Block, Expr, FieldInit, File, FnDecl, ForInit, ForStep, ImplBlock, Item, Param, Span, Stmt,
    TypeExpr,
};

/// Lift every `Item::Impl` method into a free `Item::Fn` named
/// `Target_method`. The original `Item::Impl` and `Item::Trait` items are
/// preserved so later passes can read the trait-impl table; the lifted
/// methods follow them in the items list.
pub fn desugar(file: &File) -> File {
    let mut items: Vec<Item> = Vec::with_capacity(file.items.len() * 2);
    let mut lifter = ClosureLifter::new();
    lifter.user_is = defines_fn_is(&file.items);
    for item in &file.items {
        match item {
            Item::Impl(block) => items.extend(lifter.lift_impl(block)),
            Item::Fn(f) => {
                items.push(Item::Fn(lifter.rewrite_fn(f)));
            }
            Item::Mod(m) => {
                items.push(Item::Mod(lifter.rewrite_mod(m)));
            }
            _ => items.push(item.clone()),
        }
    }
    // Append every synthesized closure fn at the end so the user's
    // ordering stays stable.
    for f in lifter.into_lifted() {
        items.push(Item::Fn(f));
    }
    File { items }
}

/// Counter-bearing walker that replaces every `Expr::Closure` with an
/// `Expr::Ident(__lambda_N)` and accumulates the corresponding
/// synthesized `FnDecl` on the side. Single shared counter across the
/// whole file so names are unique even when closures live in different
/// modules. v1 closures have no captured environment, so the lifted
/// function is structurally identical to a hand-written fn — no
/// environment struct, no per-call allocation.
struct ClosureLifter {
    counter: usize,
    lifted: Vec<FnDecl>,
    /// N4 closure captures: scope-stack of `let`-bound idents
    /// whose RHS reduced to a literal (`IntLit` / `BoolLit` /
    /// `FloatLit` / a unary-negated literal). When a closure body
    /// references one of these, the literal value is substituted
    /// inline so the lifted fn has no free variables and the
    /// resolver accepts it. Each entry in the stack is one block
    /// scope; pushed on `rewrite_block` entry, popped on exit.
    ///
    /// What this v1 captures:
    ///   - `let n = 5; |x| x + n`      → lambda body has `x + 5`
    ///   - `let b = true; || b`         → lambda body has `true`
    ///   - `let neg = -3; |x| x + neg` → lambda body has `x + (-3)`
    ///
    /// What it doesn't:
    ///   - non-literal captures (let n = foo(); …) — still rejected
    ///     by the closure-aware resolver diagnostic
    ///   - `mut` reassignment after binding (we don't track muts)
    ///   - structs / enums as captures (only the four literal kinds)
    ///
    /// A name mapped to `None` is a non-constant binding that shadows
    /// any outer constant of the same name.
    constant_scopes: Vec<std::collections::HashMap<String, Option<Expr>>>,
    /// Names assigned to, or whose address is taken with `addrm`,
    /// anywhere in the function being rewritten (closure bodies
    /// included). Such a binding's value can change after its
    /// initialiser, so it is never inlined as a capture: inlining the
    /// initial literal would silently use a stale value (#192).
    mutated: std::collections::HashSet<String>,
    /// Whether the function being rewritten is a test function: a
    /// closure lifted out of it is one too, so it is removed with it.
    in_test: bool,
    /// The program defines a function named `is`: `is(e, V)` calls it
    /// rather than testing a variant (RFC 0011; `is` is contextual).
    user_is: bool,
}

/// Does the program define a function (or extern prototype) named `is`?
fn defines_fn_is(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Fn(f) => f.name == "is",
        Item::Mod(m) => m.body.as_deref().is_some_and(defines_fn_is),
        Item::Extern(b) => b
            .items
            .iter()
            .any(|i| matches!(i, crate::ast::ExternItem::Fn(p) if p.name == "is")),
        _ => false,
    })
}

/// The variant named by the second argument of `is(e, V)`: a name or a
/// module path (`m::E_V`).
fn variant_arg(e: &Expr) -> Option<String> {
    match e {
        Expr::Ident { name, .. } => Some(name.clone()),
        _ => None,
    }
}

/// A `match` over `opt` / `res` patterns (already checked by the parser)
/// as the equivalent `if let` (RFC 0011): the positive variant (`some` /
/// `ok`) is the then branch when it has an arm; otherwise the arm of the
/// negative one (`none` / `err`) is, with `_` as the else.
fn tag_match_to_if_let(scrutinee: Expr, arms: Vec<crate::ast::MatchArm>, span: Span) -> Stmt {
    use crate::ast::{LetPattern, PatternKind, Tag};
    let mut pos = None;
    let mut neg = None;
    let mut wild = None;
    for arm in arms {
        match &arm.pattern.kind {
            PatternKind::Tag { tag, binder } => {
                let b = binder.clone();
                if tag.is_positive() {
                    pos = Some((*tag, b, arm.body));
                } else {
                    neg = Some((*tag, b, arm.body));
                }
            }
            _ => wild = Some(arm.body),
        }
    }
    let underscore = || "_".to_string();
    match (pos, neg) {
        (Some((tag, binder, then_block)), neg) => {
            let (else_name, else_block) = match neg {
                Some((Tag::Err, b, body)) => (b.filter(|n| n != "_"), Some(body)),
                Some((_, _, body)) => (None, Some(body)),
                None => (None, wild),
            };
            Stmt::IfLet {
                pattern: if tag == Tag::Some {
                    LetPattern::Some
                } else {
                    LetPattern::Ok
                },
                name: binder.unwrap_or_else(underscore),
                expr: scrutinee,
                then_block,
                else_name,
                else_block,
                span,
            }
        }
        (None, Some((Tag::Err, binder, then_block))) => Stmt::IfLet {
            pattern: LetPattern::Err,
            name: binder.unwrap_or_else(underscore),
            expr: scrutinee,
            then_block,
            else_name: None,
            else_block: wild,
            span,
        },
        // `none => A, _ => B`: `if let some(_) = e { B } else { A }`.
        (None, neg) => Stmt::IfLet {
            pattern: LetPattern::Some,
            name: underscore(),
            expr: scrutinee,
            then_block: wild.unwrap_or(Block {
                stmts: Vec::new(),
                span: span.clone(),
            }),
            else_name: None,
            else_block: neg.map(|(_, _, b)| b),
            span,
        },
    }
}

/// Is `ty` the type `lit` has on its own (or left out)?
fn literal_has_type(lit: &Expr, ty: &TypeExpr) -> bool {
    use crate::ast::PrimitiveType as P;
    let own = match lit {
        Expr::IntLit { .. } => P::I32,
        Expr::FloatLit { .. } => P::F64,
        Expr::BoolLit { .. } => P::Bool,
        Expr::Unary { operand, .. } | Expr::Paren { inner: operand, .. } => {
            return literal_has_type(operand, ty);
        }
        _ => return false,
    };
    matches!(ty, TypeExpr::Infer) || *ty == TypeExpr::Primitive(own)
}

/// The root local a place expression writes through: `x` for `x`,
/// `x.f`, `at(x, i)`; `None` for a place behind a pointer (`deref(p)`).
fn place_root(e: &Expr) -> Option<&str> {
    match e {
        Expr::Ident { name, .. } => Some(name),
        Expr::Field { base, .. } | Expr::At { base, .. } => place_root(base),
        Expr::Paren { inner, .. } => place_root(inner),
        _ => None,
    }
}

/// Every name [`ClosureLifter::mutated`] holds for `block`.
fn collect_mutated_block(block: &Block, out: &mut std::collections::HashSet<String>) {
    for s in &block.stmts {
        collect_mutated_stmt(s, out);
    }
}

fn collect_mutated_stmt(s: &Stmt, out: &mut std::collections::HashSet<String>) {
    let assign = |lhs: &Expr, out: &mut std::collections::HashSet<String>| {
        if let Some(root) = place_root(lhs) {
            out.insert(root.to_string());
        }
    };
    match s {
        Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => collect_mutated_expr(init, out),
        Stmt::Assign { lhs, rhs, .. } => {
            assign(lhs, out);
            collect_mutated_expr(lhs, out);
            collect_mutated_expr(rhs, out);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            collect_mutated_expr(cond, out);
            collect_mutated_block(then_block, out);
            match else_block {
                Some(crate::ast::ElseBranch::ElseIf(inner)) => collect_mutated_stmt(inner, out),
                Some(crate::ast::ElseBranch::Else(b)) => collect_mutated_block(b, out),
                None => {}
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            ..
        } => {
            collect_mutated_expr(expr, out);
            collect_mutated_block(then_block, out);
            if let Some(b) = else_block {
                collect_mutated_block(b, out);
            }
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_mutated_expr(scrutinee, out);
            for arm in arms {
                collect_mutated_block(&arm.body, out);
            }
        }
        Stmt::While {
            cond,
            body,
            invariants,
            decreases,
            ..
        } => {
            collect_mutated_expr(cond, out);
            invariants.iter().for_each(|e| collect_mutated_expr(e, out));
            decreases
                .iter()
                .flat_map(|d| &d.exprs)
                .for_each(|e| collect_mutated_expr(e, out));
            collect_mutated_block(body, out);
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
                Some(ForInit::Let { init, .. }) => collect_mutated_expr(init, out),
                Some(ForInit::Assign { lhs, rhs }) => {
                    assign(lhs, out);
                    collect_mutated_expr(lhs, out);
                    collect_mutated_expr(rhs, out);
                }
                Some(ForInit::Call(e)) => collect_mutated_expr(e, out),
                None => {}
            }
            if let Some(c) = cond {
                collect_mutated_expr(c, out);
            }
            match step {
                Some(ForStep::Assign { lhs, rhs }) => {
                    assign(lhs, out);
                    collect_mutated_expr(lhs, out);
                    collect_mutated_expr(rhs, out);
                }
                Some(ForStep::Call(e)) => collect_mutated_expr(e, out),
                None => {}
            }
            invariants.iter().for_each(|e| collect_mutated_expr(e, out));
            decreases
                .iter()
                .flat_map(|d| &d.exprs)
                .for_each(|e| collect_mutated_expr(e, out));
            collect_mutated_block(body, out);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            ..
        } => {
            collect_mutated_expr(expr, out);
            for c in cases {
                c.stmts.iter().for_each(|s| collect_mutated_stmt(s, out));
            }
            for s in default.iter().flatten() {
                collect_mutated_stmt(s, out);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_mutated_expr(v, out);
            }
        }
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
            collect_mutated_block(body, out)
        }
        Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } | Stmt::Assert { cond: expr, .. } => {
            collect_mutated_expr(expr, out)
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn collect_mutated_expr(e: &Expr, out: &mut std::collections::HashSet<String>) {
    match e {
        Expr::AddrM { operand, .. } => {
            if let Some(root) = place_root(operand) {
                out.insert(root.to_string());
            }
            collect_mutated_expr(operand, out);
        }
        Expr::Binary { lhs, rhs, .. } => {
            collect_mutated_expr(lhs, out);
            collect_mutated_expr(rhs, out);
        }
        Expr::At { base, index, .. } => {
            collect_mutated_expr(base, out);
            collect_mutated_expr(index, out);
        }
        Expr::UnwrapOr { value, default, .. } => {
            collect_mutated_expr(value, out);
            collect_mutated_expr(default, out);
        }
        Expr::IntFn { args, .. } => args.iter().for_each(|a| collect_mutated_expr(a, out)),
        Expr::Call { callee, args, .. } => {
            collect_mutated_expr(callee, out);
            args.iter().for_each(|a| collect_mutated_expr(a, out));
        }
        Expr::Unary { operand, .. } | Expr::Addr { operand, .. } | Expr::Deref { operand, .. } => {
            collect_mutated_expr(operand, out)
        }
        Expr::Paren { inner, .. } => collect_mutated_expr(inner, out),
        Expr::Field { base, .. } => collect_mutated_expr(base, out),
        Expr::Cast { expr, .. } => collect_mutated_expr(expr, out),
        Expr::Some { value, .. }
        | Expr::Ok { value, .. }
        | Expr::Err { value, .. }
        | Expr::Is { value, .. }
        | Expr::IsVariant { value, .. }
        | Expr::FloatFn { value, .. } => collect_mutated_expr(value, out),
        Expr::StructLit { fields, .. } => fields
            .iter()
            .for_each(|f| collect_mutated_expr(&f.value, out)),
        Expr::Closure { body, .. } => collect_mutated_block(body, out),
        Expr::ArrayLit { elems, .. } => {
            for x in elems {
                collect_mutated_expr(x, out);
            }
        }
        Expr::SubSlice { base, lo, hi, .. } => {
            // A sub-slice of an array can be written through, like `addrm`.
            if let Some(root) = place_root(base) {
                out.insert(root.to_string());
            }
            collect_mutated_expr(base, out);
            collect_mutated_expr(lo, out);
            collect_mutated_expr(hi, out);
        }
        Expr::Quant { lo, hi, body, .. } => {
            collect_mutated_expr(lo, out);
            collect_mutated_expr(hi, out);
            collect_mutated_expr(body, out);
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

impl ClosureLifter {
    fn new() -> Self {
        Self {
            counter: 0,
            lifted: Vec::new(),
            constant_scopes: Vec::new(),
            mutated: std::collections::HashSet::new(),
            in_test: false,
            user_is: false,
        }
    }

    fn into_lifted(self) -> Vec<FnDecl> {
        self.lifted
    }

    fn fresh_name(&mut self) -> String {
        let n = self.counter;
        self.counter += 1;
        format!("{}{}", crate::ast::LAMBDA_PREFIX, n)
    }

    /// N4: classify a `Stmt::Let`'s init expression as a "literal
    /// constant" suitable for capture inlining. Returns the literal
    /// expression to substitute (`Some(lit)`) or `None` for non-
    /// literal bindings.
    fn classify_literal_init(&self, e: &Expr) -> Option<Expr> {
        match e {
            Expr::IntLit { .. } | Expr::BoolLit { .. } | Expr::FloatLit { .. } => Some(e.clone()),
            Expr::Unary {
                op: crate::ast::UnaryOp::Neg,
                operand,
                ..
            } => {
                if matches!(
                    operand.as_ref(),
                    Expr::IntLit { .. } | Expr::FloatLit { .. }
                ) {
                    Some(e.clone())
                } else {
                    None
                }
            }
            Expr::Paren { inner, .. } => self.classify_literal_init(inner),
            _ => None,
        }
    }

    /// Run `f` in a new constant scope where `names` (bound by an
    /// `if let`, a `for` initialiser or closure parameters) shadow any
    /// outer constant of the same name.
    fn shadowed<'n, T>(
        &mut self,
        names: impl IntoIterator<Item = &'n String>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.constant_scopes
            .push(names.into_iter().map(|n| (n.clone(), None)).collect());
        let out = f(self);
        self.constant_scopes.pop();
        out
    }

    /// N4: look up `name` in the current scope stack and return its
    /// literal value if any frame holds it. Inner shadowing wins.
    fn lookup_constant(&self, name: &str) -> Option<Expr> {
        for scope in self.constant_scopes.iter().rev() {
            if let Some(e) = scope.get(name) {
                return e.clone();
            }
        }
        None
    }

    /// N4: walk a closure body and substitute every captured-
    /// constant ident with its literal value. The closure's own
    /// params are EXCLUDED from substitution (they're not captures
    /// — they're real parameters whose runtime value flows in via
    /// the call site).
    fn inline_captures_in_block(
        &self,
        body: &Block,
        closure_params: &[crate::ast::Param],
    ) -> Block {
        let param_names: std::collections::HashSet<String> =
            closure_params.iter().map(|p| p.name.clone()).collect();
        Block {
            stmts: self.inline_captures_in_stmts(&body.stmts, &param_names),
            span: body.span.clone(),
        }
    }

    /// The statements of one block, in order. A `let` in the block
    /// shadows an outer constant of the same name from the next
    /// statement on, so later references are left alone.
    fn inline_captures_in_stmts(
        &self,
        stmts: &[Stmt],
        skip: &std::collections::HashSet<String>,
    ) -> Vec<Stmt> {
        let mut skip = skip.clone();
        stmts
            .iter()
            .map(|s| {
                let out = self.inline_captures_in_stmt(s, &skip);
                if let Stmt::Let { name, .. } | Stmt::GhostLet { name, .. } = s {
                    skip.insert(name.clone());
                }
                out
            })
            .collect()
    }

    fn inline_captures_in_stmt(&self, s: &Stmt, skip: &std::collections::HashSet<String>) -> Stmt {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => Stmt::Let {
                name: name.clone(),
                ty: ty.clone(),
                init: self.inline_captures_in_expr(init, skip),
                span: span.clone(),
            },
            Stmt::Return { value, span, tail } => Stmt::Return {
                value: value
                    .as_ref()
                    .map(|e| self.inline_captures_in_expr(e, skip)),
                span: span.clone(),
                tail: *tail,
            },
            Stmt::Expr { expr, span } => Stmt::Expr {
                expr: self.inline_captures_in_expr(expr, skip),
                span: span.clone(),
            },
            Stmt::Discard { expr, span } => Stmt::Discard {
                expr: self.inline_captures_in_expr(expr, skip),
                span: span.clone(),
            },
            Stmt::Assign { lhs, rhs, span } => Stmt::Assign {
                lhs: self.inline_captures_in_expr(lhs, skip),
                rhs: self.inline_captures_in_expr(rhs, skip),
                span: span.clone(),
            },
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => Stmt::If {
                cond: self.inline_captures_in_expr(cond, skip),
                then_block: Block {
                    stmts: self.inline_captures_in_stmts(&then_block.stmts, skip),
                    span: then_block.span.clone(),
                },
                else_block: else_block.as_ref().map(|eb| match eb {
                    crate::ast::ElseBranch::Else(b) => crate::ast::ElseBranch::Else(Block {
                        stmts: self.inline_captures_in_stmts(&b.stmts, skip),
                        span: b.span.clone(),
                    }),
                    crate::ast::ElseBranch::ElseIf(inner) => crate::ast::ElseBranch::ElseIf(
                        Box::new(self.inline_captures_in_stmt(inner, skip)),
                    ),
                }),
                span: span.clone(),
            },
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => Stmt::While {
                cond: self.inline_captures_in_expr(cond, skip),
                invariants: invariants
                    .iter()
                    .map(|e| self.inline_captures_in_expr(e, skip))
                    .collect(),
                decreases: decreases
                    .as_ref()
                    .map(|d| d.map_exprs(|e| self.inline_captures_in_expr(e, skip))),
                body: Block {
                    stmts: self.inline_captures_in_stmts(&body.stmts, skip),
                    span: body.span.clone(),
                },
                span: span.clone(),
            },
            Stmt::Block(b) => Stmt::Block(Block {
                stmts: self.inline_captures_in_stmts(&b.stmts, skip),
                span: b.span.clone(),
            }),
            Stmt::Unsafe { body, span } => Stmt::Unsafe {
                body: Block {
                    stmts: self.inline_captures_in_stmts(&body.stmts, skip),
                    span: body.span.clone(),
                },
                span: span.clone(),
            },
            Stmt::Assert { cond, span } => Stmt::Assert {
                cond: self.inline_captures_in_expr(cond, skip),
                span: span.clone(),
            },
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => Stmt::GhostLet {
                name: name.clone(),
                ty: ty.clone(),
                init: self.inline_captures_in_expr(init, skip),
                span: span.clone(),
            },
            other => other.clone(),
        }
    }

    fn inline_captures_in_expr(&self, e: &Expr, skip: &std::collections::HashSet<String>) -> Expr {
        match e {
            Expr::Ident { name, .. } => {
                if skip.contains(name.as_str()) {
                    return e.clone();
                }
                if let Some(lit) = self.lookup_constant(name) {
                    return lit;
                }
                e.clone()
            }
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op: *op,
                lhs: Box::new(self.inline_captures_in_expr(lhs, skip)),
                rhs: Box::new(self.inline_captures_in_expr(rhs, skip)),
                span: span.clone(),
            },
            Expr::Unary { op, operand, span } => Expr::Unary {
                op: *op,
                operand: Box::new(self.inline_captures_in_expr(operand, skip)),
                span: span.clone(),
            },
            Expr::Paren { inner, span } => Expr::Paren {
                inner: Box::new(self.inline_captures_in_expr(inner, skip)),
                span: span.clone(),
            },
            Expr::Call { callee, args, span } => Expr::Call {
                callee: Box::new(self.inline_captures_in_expr(callee, skip)),
                args: args
                    .iter()
                    .map(|a| self.inline_captures_in_expr(a, skip))
                    .collect(),
                span: span.clone(),
            },
            _ => e.clone(),
        }
    }

    fn rewrite_fn(&mut self, f: &FnDecl) -> FnDecl {
        let mut mutated = std::collections::HashSet::new();
        collect_mutated_block(&f.body, &mut mutated);
        let outer = std::mem::replace(&mut self.mutated, mutated);
        let outer_test = std::mem::replace(&mut self.in_test, f.is_test);
        let out = self.rewrite_fn_body(f);
        self.mutated = outer;
        self.in_test = outer_test;
        out
    }

    fn rewrite_fn_body(&mut self, f: &FnDecl) -> FnDecl {
        FnDecl {
            is_pub: f.is_pub,
            is_unsafe: f.is_unsafe,
            name: f.name.clone(),
            generics: f.generics.clone(),
            doc_comments: f.doc_comments.clone(),
            annotations: f.annotations.clone(),
            requires: f.requires.iter().map(|e| self.rewrite_expr(e)).collect(),
            ensures: f.ensures.iter().map(|e| self.rewrite_expr(e)).collect(),
            params: f.params.clone(),
            return_type: f.return_type.clone(),
            body: self.rewrite_block(&f.body),
            span: f.span.clone(),
            mem: f.mem.clone(),
            panics: f.panics.clone(),
            purity: f.purity.clone(),
            complexity: f.complexity.clone(),
            is_test: f.is_test,
            test_name: f.test_name.clone(),
            test_domains: f.test_domains.clone(),
            verify: f.verify,
            implements: f.implements.clone(),
            examples: f.examples.clone(),
            decreases: f
                .decreases
                .as_ref()
                .map(|d| d.map_exprs(|e| self.rewrite_expr(e))),
        }
    }

    /// The impl block (kept for the trait-impl table) followed by each of
    /// its methods lifted to a free `Target_method` function.
    fn lift_impl(&mut self, block: &ImplBlock) -> Vec<Item> {
        let new_methods: Vec<FnDecl> = block.methods.iter().map(|m| self.rewrite_fn(m)).collect();
        let new_block = ImplBlock {
            target: block.target.clone(),
            trait_name: block.trait_name.clone(),
            methods: new_methods.clone(),
            span: block.span.clone(),
            doc_comments: block.doc_comments.clone(),
        };
        let mut items = vec![Item::Impl(new_block.clone())];
        for method in &new_methods {
            items.push(Item::Fn(lift_method(&new_block, method)));
        }
        items
    }

    fn rewrite_mod(&mut self, m: &crate::ast::ModDecl) -> crate::ast::ModDecl {
        crate::ast::ModDecl {
            is_pub: m.is_pub,
            name: m.name.clone(),
            body: m.body.as_ref().map(|items| {
                items
                    .iter()
                    .flat_map(|it| match it {
                        Item::Fn(f) => vec![Item::Fn(self.rewrite_fn(f))],
                        Item::Mod(inner) => vec![Item::Mod(self.rewrite_mod(inner))],
                        // A module's impl methods are lifted into the
                        // module, next to the type (issue #125).
                        Item::Impl(block) => self.lift_impl(block),
                        other => vec![other.clone()],
                    })
                    .collect()
            }),
            span: m.span.clone(),
            header: m.header.clone(),
            inline: m.inline,
        }
    }

    fn rewrite_block(&mut self, b: &Block) -> Block {
        // N4: open a new constant scope on block entry; inner
        // `let x = <literal>;` bindings get recorded here and
        // closures inside the block can substitute them. Popped
        // on exit so siblings don't see this block's bindings.
        self.constant_scopes.push(std::collections::HashMap::new());
        let stmts: Vec<Stmt> = b.stmts.iter().map(|s| self.rewrite_stmt(s)).collect();
        self.constant_scopes.pop();
        Block {
            stmts,
            span: b.span.clone(),
        }
    }

    fn rewrite_stmt(&mut self, s: &Stmt) -> Stmt {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => {
                let rewritten_init = self.rewrite_expr(init);
                // N4: register the binding in the current scope when
                // its init reduces to a literal. Closures lifted from
                // statements later in this block (or any nested block)
                // can substitute the literal in for the bare ident.
                // A binding that is ever assigned (or mutably borrowed)
                // is not a constant, and shadows any outer one of the
                // same name, so a closure referring to it is rejected
                // by the resolver rather than given a stale value (#192).
                // Only a literal of its own type (`let n: i32 = 5;`, or
                // `let n = 5;`): `let n: u64 = 5;` (RFC 0010) is the long
                // form `cast(u64, 5)`, which is not a constant here.
                let lit = self
                    .classify_literal_init(&rewritten_init)
                    .filter(|_| !self.mutated.contains(name))
                    .filter(|lit| literal_has_type(lit, ty));
                if let Some(scope) = self.constant_scopes.last_mut() {
                    scope.insert(name.clone(), lit);
                }
                Stmt::Let {
                    name: name.clone(),
                    ty: ty.clone(),
                    init: rewritten_init,
                    span: span.clone(),
                }
            }
            Stmt::Assign { lhs, rhs, span } => Stmt::Assign {
                lhs: self.rewrite_expr(lhs),
                rhs: self.rewrite_expr(rhs),
                span: span.clone(),
            },
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => Stmt::If {
                cond: self.rewrite_expr(cond),
                then_block: self.rewrite_block(then_block),
                else_block: else_block.as_ref().map(|e| self.rewrite_else(e)),
                span: span.clone(),
            },
            Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span,
            } => Stmt::IfLet {
                pattern: *pattern,
                name: name.clone(),
                else_name: else_name.clone(),
                expr: self.rewrite_expr(expr),
                then_block: self.shadowed([name], |this| this.rewrite_block(then_block)),
                else_block: else_block
                    .as_ref()
                    .map(|b| self.shadowed(else_name.iter(), |this| this.rewrite_block(b))),
                span: span.clone(),
            },
            Stmt::Match {
                scrutinee,
                arms,
                if_let,
                span,
            } => {
                let scrutinee = self.rewrite_expr(scrutinee);
                let arms: Vec<crate::ast::MatchArm> = arms
                    .iter()
                    .map(|arm| {
                        let bound: Vec<String> = arm
                            .pattern
                            .kind
                            .bound_names()
                            .into_iter()
                            .map(String::from)
                            .collect();
                        crate::ast::MatchArm {
                            pattern: arm.pattern.clone(),
                            body: self.shadowed(bound.iter(), |this| this.rewrite_block(&arm.body)),
                            span: arm.span.clone(),
                        }
                    })
                    .collect();
                let over_tags = arms
                    .iter()
                    .any(|a| matches!(a.pattern.kind, crate::ast::PatternKind::Tag { .. }));
                if over_tags {
                    tag_match_to_if_let(scrutinee, arms, span.clone())
                } else {
                    Stmt::Match {
                        scrutinee,
                        arms,
                        if_let: *if_let,
                        span: span.clone(),
                    }
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => Stmt::While {
                cond: self.rewrite_expr(cond),
                body: self.rewrite_block(body),
                invariants: invariants.iter().map(|e| self.rewrite_expr(e)).collect(),
                decreases: decreases
                    .as_ref()
                    .map(|d| d.map_exprs(|e| self.rewrite_expr(e))),
                span: span.clone(),
            },
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                span,
            } => {
                let bound = match init {
                    Some(ForInit::Let { name, .. }) => Some(name),
                    _ => None,
                };
                self.shadowed(bound, |this| Stmt::For {
                    init: init.as_ref().map(|i| this.rewrite_for_init(i)),
                    cond: cond.as_ref().map(|c| this.rewrite_expr(c)),
                    step: step.as_ref().map(|s| this.rewrite_for_step(s)),
                    body: this.rewrite_block(body),
                    invariants: invariants.iter().map(|e| this.rewrite_expr(e)).collect(),
                    decreases: decreases
                        .as_ref()
                        .map(|d| d.map_exprs(|e| this.rewrite_expr(e))),
                    span: span.clone(),
                })
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                span,
            } => Stmt::Switch {
                expr: self.rewrite_expr(expr),
                cases: cases
                    .iter()
                    .map(|c| crate::ast::Case {
                        value: c.value.clone(),
                        stmts: c.stmts.iter().map(|s| self.rewrite_stmt(s)).collect(),
                        span: c.span.clone(),
                    })
                    .collect(),
                default: default
                    .as_ref()
                    .map(|d| d.iter().map(|s| self.rewrite_stmt(s)).collect()),
                span: span.clone(),
            },
            Stmt::Return { value, span, tail } => Stmt::Return {
                value: value.as_ref().map(|e| self.rewrite_expr(e)),
                span: span.clone(),
                tail: *tail,
            },
            Stmt::Defer { body, span } => Stmt::Defer {
                body: self.rewrite_block(body),
                span: span.clone(),
            },
            Stmt::Unsafe { body, span } => Stmt::Unsafe {
                body: self.rewrite_block(body),
                span: span.clone(),
            },
            Stmt::Block(b) => Stmt::Block(self.rewrite_block(b)),
            Stmt::Expr { expr, span } => Stmt::Expr {
                expr: self.rewrite_expr(expr),
                span: span.clone(),
            },
            Stmt::Discard { expr, span } => Stmt::Discard {
                expr: self.rewrite_expr(expr),
                span: span.clone(),
            },
            Stmt::Assert { cond, span } => Stmt::Assert {
                cond: self.rewrite_expr(cond),
                span: span.clone(),
            },
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => Stmt::GhostLet {
                name: name.clone(),
                ty: ty.clone(),
                init: self.rewrite_expr(init),
                span: span.clone(),
            },
            Stmt::Break { .. } | Stmt::Continue { .. } => s.clone(),
        }
    }

    fn rewrite_else(&mut self, e: &crate::ast::ElseBranch) -> crate::ast::ElseBranch {
        match e {
            crate::ast::ElseBranch::ElseIf(s) => {
                crate::ast::ElseBranch::ElseIf(Box::new(self.rewrite_stmt(s)))
            }
            crate::ast::ElseBranch::Else(b) => crate::ast::ElseBranch::Else(self.rewrite_block(b)),
        }
    }

    fn rewrite_for_init(&mut self, fi: &ForInit) -> ForInit {
        match fi {
            ForInit::Let { name, ty, init } => ForInit::Let {
                name: name.clone(),
                ty: ty.clone(),
                init: self.rewrite_expr(init),
            },
            ForInit::Assign { lhs, rhs } => ForInit::Assign {
                lhs: self.rewrite_expr(lhs),
                rhs: self.rewrite_expr(rhs),
            },
            ForInit::Call(e) => ForInit::Call(self.rewrite_expr(e)),
        }
    }

    fn rewrite_for_step(&mut self, fs: &ForStep) -> ForStep {
        match fs {
            ForStep::Assign { lhs, rhs } => ForStep::Assign {
                lhs: self.rewrite_expr(lhs),
                rhs: self.rewrite_expr(rhs),
            },
            ForStep::Call(e) => ForStep::Call(self.rewrite_expr(e)),
        }
    }

    fn rewrite_expr(&mut self, e: &Expr) -> Expr {
        match e {
            // The interesting case: lift to a synthetic top-level fn
            // and replace this expression with a reference by name.
            //
            // N4: closure captures-by-value via literal-constant
            // inlining. Before lifting, walk the closure body and
            // substitute every reference to a `let x = <literal>`
            // ident in the enclosing scopes with the literal value
            // itself. The lifted fn becomes self-contained; the
            // resolver accepts it without a closure-aware error.
            //
            // Non-literal captures (function results, struct
            // fields, etc.) are still rejected — they need an env
            // struct + a different fn-ptr shape, which is the
            // larger v2.0 closure work.
            Expr::Closure {
                params,
                ret,
                body,
                span,
            } => {
                let name = self.fresh_name();
                let inlined_body = self.inline_captures_in_block(body, params);
                let new_body = self.shadowed(params.iter().map(|p| &p.name), |this| {
                    this.rewrite_block(&inlined_body)
                });
                self.lifted.push(FnDecl {
                    is_pub: true,
                    is_unsafe: false,
                    name: name.clone(),
                    generics: Vec::new(),
                    doc_comments: Vec::new(),
                    annotations: Vec::new(),
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    params: params.clone(),
                    return_type: ret.clone(),
                    body: new_body,
                    span: span.clone(),
                    mem: None,
                    panics: None,
                    purity: None,
                    complexity: None,
                    is_test: self.in_test,
                    test_name: None,
                    test_domains: Vec::new(),
                    verify: None,
                    implements: None,
                    examples: Vec::new(),
                    decreases: None,
                });
                Expr::Ident {
                    name,
                    span: span.clone(),
                }
            }
            // `is(e, E_V)` (RFC 0011), unless the program has its own `is`.
            Expr::Call { callee, args, span }
                if !self.user_is
                    && matches!(callee.as_ref(), Expr::Ident { name, .. } if name == "is")
                    && args.len() == 2
                    && variant_arg(&args[1]).is_some() =>
            {
                Expr::IsVariant {
                    value: Box::new(self.rewrite_expr(&args[0])),
                    variant: variant_arg(&args[1]).unwrap_or_default(),
                    span: span.clone(),
                }
            }
            Expr::Call { callee, args, span } => Expr::Call {
                callee: Box::new(self.rewrite_expr(callee)),
                args: args.iter().map(|a| self.rewrite_expr(a)).collect(),
                span: span.clone(),
            },
            Expr::IsVariant {
                value,
                variant,
                span,
            } => Expr::IsVariant {
                value: Box::new(self.rewrite_expr(value)),
                variant: variant.clone(),
                span: span.clone(),
            },
            Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
                op: *op,
                lhs: Box::new(self.rewrite_expr(lhs)),
                rhs: Box::new(self.rewrite_expr(rhs)),
                span: span.clone(),
            },
            Expr::Unary { op, operand, span } => Expr::Unary {
                op: *op,
                operand: Box::new(self.rewrite_expr(operand)),
                span: span.clone(),
            },
            Expr::Paren { inner, span } => Expr::Paren {
                inner: Box::new(self.rewrite_expr(inner)),
                span: span.clone(),
            },
            Expr::Field { base, field, span } => Expr::Field {
                base: Box::new(self.rewrite_expr(base)),
                field: field.clone(),
                span: span.clone(),
            },
            Expr::Addr { operand, span } => Expr::Addr {
                operand: Box::new(self.rewrite_expr(operand)),
                span: span.clone(),
            },
            Expr::AddrM { operand, span } => Expr::AddrM {
                operand: Box::new(self.rewrite_expr(operand)),
                span: span.clone(),
            },
            Expr::Deref { operand, span } => Expr::Deref {
                operand: Box::new(self.rewrite_expr(operand)),
                span: span.clone(),
            },
            Expr::At { base, index, span } => Expr::At {
                base: Box::new(self.rewrite_expr(base)),
                index: Box::new(self.rewrite_expr(index)),
                span: span.clone(),
            },
            Expr::Cast {
                ty,
                expr: inner,
                span,
            } => Expr::Cast {
                ty: ty.clone(),
                expr: Box::new(self.rewrite_expr(inner)),
                span: span.clone(),
            },
            Expr::SizeOf { ty, span } => Expr::SizeOf {
                ty: ty.clone(),
                span: span.clone(),
            },
            Expr::Some { value, span } => Expr::Some {
                value: Box::new(self.rewrite_expr(value)),
                span: span.clone(),
            },
            Expr::Ok { value, span } => Expr::Ok {
                value: Box::new(self.rewrite_expr(value)),
                span: span.clone(),
            },
            Expr::Err { value, span } => Expr::Err {
                value: Box::new(self.rewrite_expr(value)),
                span: span.clone(),
            },
            Expr::Is { tag, value, span } => Expr::Is {
                tag: *tag,
                value: Box::new(self.rewrite_expr(value)),
                span: span.clone(),
            },
            Expr::FloatFn { op, value, span } => Expr::FloatFn {
                op: op.clone(),
                value: Box::new(self.rewrite_expr(value)),
                span: span.clone(),
            },
            Expr::UnwrapOr {
                value,
                default,
                span,
            } => Expr::UnwrapOr {
                value: Box::new(self.rewrite_expr(value)),
                default: Box::new(self.rewrite_expr(default)),
                span: span.clone(),
            },
            Expr::IntFn { op, args, span } => Expr::IntFn {
                op: op.clone(),
                args: args.iter().map(|a| self.rewrite_expr(a)).collect(),
                span: span.clone(),
            },
            Expr::StructLit { name, fields, span } => Expr::StructLit {
                name: name.clone(),
                fields: fields
                    .iter()
                    .map(|f| FieldInit {
                        name: f.name.clone(),
                        value: self.rewrite_expr(&f.value),
                        span: f.span.clone(),
                    })
                    .collect(),
                span: span.clone(),
            },
            q @ Expr::Quant { .. } => q.map_quant(|x| self.rewrite_expr(x)).expect("a quantifier"),
            e @ (Expr::ArrayLit { .. } | Expr::SubSlice { .. }) => {
                e.map_children(|x| self.rewrite_expr(x))
            }
            Expr::Ident { .. }
            | Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. } => e.clone(),
        }
    }
}

/// Specialize a method definition into a free function:
///
/// * Name becomes `Target_method`.
/// * `Self` in parameter types, return type, and body type annotations
///   becomes `Named(Target)`.
/// * Span is preserved so diagnostics still point at the original source.
fn lift_method(block: &ImplBlock, method: &FnDecl) -> FnDecl {
    FnDecl {
        // Method visibility is not checked: a method is callable
        // wherever its type is.
        is_pub: true,
        is_unsafe: method.is_unsafe,
        name: format!("{}_{}", block.target, method.name),
        generics: method.generics.clone(),
        doc_comments: method.doc_comments.clone(),
        annotations: method.annotations.clone(),
        requires: method.requires.clone(),
        ensures: method.ensures.clone(),
        params: method
            .params
            .iter()
            .map(|p| Param {
                name: p.name.clone(),
                ty: subst_self(&p.ty, &block.target),
                span: p.span.clone(),
            })
            .collect(),
        return_type: subst_self(&method.return_type, &block.target),
        body: subst_self_in_block(&method.body, &block.target),
        span: method.span.clone(),
        mem: method.mem.clone(),
        panics: method.panics.clone(),
        purity: method.purity.clone(),
        complexity: method.complexity.clone(),
        is_test: method.is_test,
        test_name: method.test_name.clone(),
        test_domains: method.test_domains.clone(),
        verify: method.verify,
        implements: method.implements.clone(),
        examples: method.examples.clone(),
        decreases: method.decreases.clone(),
    }
}

/// Resolve an impl target name to a concrete `TypeExpr`. Names matching a
/// built-in primitive ("i32", "f64", "bool", …) become `TypeExpr::Primitive`;
/// everything else stays a `Named(target)`.
fn target_to_type(target: &str) -> TypeExpr {
    use crate::ast::PrimitiveType;
    let prim = match target {
        "i8" => Some(PrimitiveType::I8),
        "i16" => Some(PrimitiveType::I16),
        "i32" => Some(PrimitiveType::I32),
        "i64" => Some(PrimitiveType::I64),
        "u8" => Some(PrimitiveType::U8),
        "u16" => Some(PrimitiveType::U16),
        "u32" => Some(PrimitiveType::U32),
        "u64" => Some(PrimitiveType::U64),
        "f32" => Some(PrimitiveType::F32),
        "f64" => Some(PrimitiveType::F64),
        "f32ieee" => Some(PrimitiveType::F32Ieee),
        "f64ieee" => Some(PrimitiveType::F64Ieee),
        "bool" => Some(PrimitiveType::Bool),
        "usize" => Some(PrimitiveType::Usize),
        "isize" => Some(PrimitiveType::Isize),
        _ => None,
    };
    match prim {
        Some(p) => TypeExpr::Primitive(p),
        None => TypeExpr::Named(target.to_string()),
    }
}

/// Substitute every occurrence of the type `Self` with `Named(target)`
/// (or `Primitive(...)` when target names a built-in primitive type — see
/// `target_to_type`).
fn subst_self(ty: &TypeExpr, target: &str) -> TypeExpr {
    match ty {
        TypeExpr::Named(n) if n == "Self" => target_to_type(target),
        TypeExpr::NamedGeneric(n, args) => {
            let new_name = if n == "Self" {
                target.to_string()
            } else {
                n.clone()
            };
            TypeExpr::NamedGeneric(
                new_name,
                args.iter().map(|a| subst_self(a, target)).collect(),
            )
        }
        TypeExpr::Ref(t) => TypeExpr::Ref(Box::new(subst_self(t, target))),
        TypeExpr::Mref(t) => TypeExpr::Mref(Box::new(subst_self(t, target))),
        TypeExpr::Raw(t) => TypeExpr::Raw(Box::new(subst_self(t, target))),
        TypeExpr::Rawm(t) => TypeExpr::Rawm(Box::new(subst_self(t, target))),
        TypeExpr::Own(t) => TypeExpr::Own(Box::new(subst_self(t, target))),
        TypeExpr::Slice(t) => TypeExpr::Slice(Box::new(subst_self(t, target))),
        TypeExpr::Arr(t, n) => TypeExpr::Arr(Box::new(subst_self(t, target)), n.clone()),
        TypeExpr::Opt(t) => TypeExpr::Opt(Box::new(subst_self(t, target))),
        TypeExpr::Untrusted(t) => TypeExpr::Untrusted(Box::new(subst_self(t, target))),
        TypeExpr::Res(t, e) => TypeExpr::Res(
            Box::new(subst_self(t, target)),
            Box::new(subst_self(e, target)),
        ),
        TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => TypeExpr::Fn {
            is_unsafe: *is_unsafe,
            params: params.iter().map(|p| subst_self(p, target)).collect(),
            ret: Box::new(subst_self(ret, target)),
        },
        TypeExpr::Named(_) | TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => {
            ty.clone()
        }
    }
}

// === Body walkers ===
//
// Self appears in body type annotations on `let x: Self = ...`, in casts,
// in `none(Self)` etc. Walk every type annotation and rewrite.

fn subst_self_in_block(block: &Block, target: &str) -> Block {
    Block {
        stmts: block
            .stmts
            .iter()
            .map(|s| subst_self_in_stmt(s, target))
            .collect(),
        span: block.span.clone(),
    }
}

fn subst_self_in_stmt(stmt: &Stmt, target: &str) -> Stmt {
    match stmt {
        Stmt::Let {
            name,
            ty,
            init,
            span,
        } => Stmt::Let {
            name: name.clone(),
            ty: subst_self(ty, target),
            init: subst_self_in_expr(init, target),
            span: span.clone(),
        },
        Stmt::Assign { lhs, rhs, span } => Stmt::Assign {
            lhs: subst_self_in_expr(lhs, target),
            rhs: subst_self_in_expr(rhs, target),
            span: span.clone(),
        },
        Stmt::If {
            cond,
            then_block,
            else_block,
            span,
        } => Stmt::If {
            cond: subst_self_in_expr(cond, target),
            then_block: subst_self_in_block(then_block, target),
            else_block: else_block.as_ref().map(|e| subst_self_in_else(e, target)),
            span: span.clone(),
        },
        Stmt::IfLet {
            pattern,
            name,
            expr,
            then_block,
            else_name,
            else_block,
            span,
        } => Stmt::IfLet {
            pattern: *pattern,
            name: name.clone(),
            else_name: else_name.clone(),
            expr: subst_self_in_expr(expr, target),
            then_block: subst_self_in_block(then_block, target),
            else_block: else_block.as_ref().map(|b| subst_self_in_block(b, target)),
            span: span.clone(),
        },
        Stmt::Match {
            scrutinee,
            arms,
            if_let,
            span,
        } => Stmt::Match {
            scrutinee: subst_self_in_expr(scrutinee, target),
            arms: arms
                .iter()
                .map(|arm| crate::ast::MatchArm {
                    pattern: arm.pattern.clone(),
                    body: subst_self_in_block(&arm.body, target),
                    span: arm.span.clone(),
                })
                .collect(),
            if_let: *if_let,
            span: span.clone(),
        },
        Stmt::While {
            cond,
            body,
            invariants,
            decreases,
            span,
        } => Stmt::While {
            cond: subst_self_in_expr(cond, target),
            body: subst_self_in_block(body, target),
            invariants: invariants
                .iter()
                .map(|e| subst_self_in_expr(e, target))
                .collect(),
            decreases: decreases
                .as_ref()
                .map(|d| d.map_exprs(|e| subst_self_in_expr(e, target))),
            span: span.clone(),
        },
        Stmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            decreases,
            span,
        } => Stmt::For {
            init: init.as_ref().map(|i| subst_self_in_for_init(i, target)),
            cond: cond.as_ref().map(|c| subst_self_in_expr(c, target)),
            step: step.as_ref().map(|s| subst_self_in_for_step(s, target)),
            body: subst_self_in_block(body, target),
            invariants: invariants
                .iter()
                .map(|e| subst_self_in_expr(e, target))
                .collect(),
            decreases: decreases
                .as_ref()
                .map(|d| d.map_exprs(|e| subst_self_in_expr(e, target))),
            span: span.clone(),
        },
        Stmt::Switch {
            expr,
            cases,
            default,
            span,
        } => Stmt::Switch {
            expr: subst_self_in_expr(expr, target),
            cases: cases
                .iter()
                .map(|c| crate::ast::Case {
                    value: c.value.clone(),
                    stmts: c
                        .stmts
                        .iter()
                        .map(|s| subst_self_in_stmt(s, target))
                        .collect(),
                    span: c.span.clone(),
                })
                .collect(),
            default: default.as_ref().map(|stmts| {
                stmts
                    .iter()
                    .map(|s| subst_self_in_stmt(s, target))
                    .collect()
            }),
            span: span.clone(),
        },
        Stmt::Return { value, span, tail } => Stmt::Return {
            value: value.as_ref().map(|e| subst_self_in_expr(e, target)),
            span: span.clone(),
            tail: *tail,
        },
        Stmt::Defer { body, span } => Stmt::Defer {
            body: subst_self_in_block(body, target),
            span: span.clone(),
        },
        Stmt::Unsafe { body, span } => Stmt::Unsafe {
            body: subst_self_in_block(body, target),
            span: span.clone(),
        },
        Stmt::Block(b) => Stmt::Block(subst_self_in_block(b, target)),
        Stmt::Expr { expr, span } => Stmt::Expr {
            expr: subst_self_in_expr(expr, target),
            span: span.clone(),
        },
        Stmt::Discard { expr, span } => Stmt::Discard {
            expr: subst_self_in_expr(expr, target),
            span: span.clone(),
        },
        Stmt::Assert { cond, span } => Stmt::Assert {
            cond: subst_self_in_expr(cond, target),
            span: span.clone(),
        },
        Stmt::GhostLet {
            name,
            ty,
            init,
            span,
        } => Stmt::GhostLet {
            name: name.clone(),
            ty: subst_self(ty, target),
            init: subst_self_in_expr(init, target),
            span: span.clone(),
        },
        Stmt::Break { .. } | Stmt::Continue { .. } => stmt.clone(),
    }
}

fn subst_self_in_else(br: &crate::ast::ElseBranch, target: &str) -> crate::ast::ElseBranch {
    match br {
        crate::ast::ElseBranch::ElseIf(s) => {
            crate::ast::ElseBranch::ElseIf(Box::new(subst_self_in_stmt(s, target)))
        }
        crate::ast::ElseBranch::Else(b) => {
            crate::ast::ElseBranch::Else(subst_self_in_block(b, target))
        }
    }
}

fn subst_self_in_for_init(fi: &ForInit, target: &str) -> ForInit {
    match fi {
        ForInit::Let { name, ty, init } => ForInit::Let {
            name: name.clone(),
            ty: subst_self(ty, target),
            init: subst_self_in_expr(init, target),
        },
        ForInit::Assign { lhs, rhs } => ForInit::Assign {
            lhs: subst_self_in_expr(lhs, target),
            rhs: subst_self_in_expr(rhs, target),
        },
        ForInit::Call(e) => ForInit::Call(subst_self_in_expr(e, target)),
    }
}

fn subst_self_in_for_step(fs: &ForStep, target: &str) -> ForStep {
    match fs {
        ForStep::Assign { lhs, rhs } => ForStep::Assign {
            lhs: subst_self_in_expr(lhs, target),
            rhs: subst_self_in_expr(rhs, target),
        },
        ForStep::Call(e) => ForStep::Call(subst_self_in_expr(e, target)),
    }
}

fn subst_self_in_expr(expr: &Expr, target: &str) -> Expr {
    match expr {
        Expr::Cast { ty, expr: e, span } => Expr::Cast {
            ty: subst_self(ty, target),
            expr: Box::new(subst_self_in_expr(e, target)),
            span: span.clone(),
        },
        Expr::SizeOf { ty, span } => Expr::SizeOf {
            ty: subst_self(ty, target),
            span: span.clone(),
        },
        Expr::None { ty, span } => Expr::None {
            ty: subst_self(ty, target),
            span: span.clone(),
        },
        Expr::Null { ty, span } => Expr::Null {
            ty: subst_self(ty, target),
            span: span.clone(),
        },
        Expr::Call { callee, args, span } => Expr::Call {
            callee: Box::new(subst_self_in_expr(callee, target)),
            args: args.iter().map(|a| subst_self_in_expr(a, target)).collect(),
            span: span.clone(),
        },
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op: *op,
            lhs: Box::new(subst_self_in_expr(lhs, target)),
            rhs: Box::new(subst_self_in_expr(rhs, target)),
            span: span.clone(),
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op: *op,
            operand: Box::new(subst_self_in_expr(operand, target)),
            span: span.clone(),
        },
        Expr::Paren { inner, span } => Expr::Paren {
            inner: Box::new(subst_self_in_expr(inner, target)),
            span: span.clone(),
        },
        Expr::Field { base, field, span } => Expr::Field {
            base: Box::new(subst_self_in_expr(base, target)),
            field: field.clone(),
            span: span.clone(),
        },
        Expr::Addr { operand, span } => Expr::Addr {
            operand: Box::new(subst_self_in_expr(operand, target)),
            span: span.clone(),
        },
        Expr::AddrM { operand, span } => Expr::AddrM {
            operand: Box::new(subst_self_in_expr(operand, target)),
            span: span.clone(),
        },
        Expr::Deref { operand, span } => Expr::Deref {
            operand: Box::new(subst_self_in_expr(operand, target)),
            span: span.clone(),
        },
        Expr::At { base, index, span } => Expr::At {
            base: Box::new(subst_self_in_expr(base, target)),
            index: Box::new(subst_self_in_expr(index, target)),
            span: span.clone(),
        },
        Expr::Some { value, span } => Expr::Some {
            value: Box::new(subst_self_in_expr(value, target)),
            span: span.clone(),
        },
        Expr::Ok { value, span } => Expr::Ok {
            value: Box::new(subst_self_in_expr(value, target)),
            span: span.clone(),
        },
        Expr::Err { value, span } => Expr::Err {
            value: Box::new(subst_self_in_expr(value, target)),
            span: span.clone(),
        },
        Expr::Is { tag, value, span } => Expr::Is {
            tag: *tag,
            value: Box::new(subst_self_in_expr(value, target)),
            span: span.clone(),
        },
        Expr::IsVariant {
            value,
            variant,
            span,
        } => Expr::IsVariant {
            value: Box::new(subst_self_in_expr(value, target)),
            variant: variant.clone(),
            span: span.clone(),
        },
        Expr::FloatFn { op, value, span } => Expr::FloatFn {
            op: op.clone(),
            value: Box::new(subst_self_in_expr(value, target)),
            span: span.clone(),
        },
        Expr::UnwrapOr {
            value,
            default,
            span,
        } => Expr::UnwrapOr {
            value: Box::new(subst_self_in_expr(value, target)),
            default: Box::new(subst_self_in_expr(default, target)),
            span: span.clone(),
        },
        Expr::IntFn { op, args, span } => Expr::IntFn {
            op: op.clone(),
            args: args.iter().map(|a| subst_self_in_expr(a, target)).collect(),
            span: span.clone(),
        },
        Expr::StructLit { name, fields, span } => {
            let new_name = if name == "Self" {
                target.to_string()
            } else {
                name.clone()
            };
            Expr::StructLit {
                name: new_name,
                fields: fields
                    .iter()
                    .map(|f| FieldInit {
                        name: f.name.clone(),
                        value: subst_self_in_expr(&f.value, target),
                        span: f.span.clone(),
                    })
                    .collect(),
                span: span.clone(),
            }
        }
        Expr::Ident { .. }
        | Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. }
        | Expr::CStr { .. }
        | Expr::Bytes { .. } => expr.clone(),
        // `Self`-substitution only walks impl-method bodies; closures
        // there are already lifted by ClosureLifter before this pass
        // runs over the original Impl items. We never see one.
        Expr::Closure { .. } => unreachable!("Closure should have been lifted by ClosureLifter"),
        q @ Expr::Quant { .. } => q
            .map_quant(|x| subst_self_in_expr(x, target))
            .expect("a quantifier"),
        e @ (Expr::ArrayLit { .. } | Expr::SubSlice { .. }) => {
            e.map_children(|x| subst_self_in_expr(x, target))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Span;

    fn mk_span() -> Span {
        0..0
    }

    #[test]
    fn lifts_method_to_freestanding_fn() {
        let block = ImplBlock {
            target: "Point".to_string(),
            trait_name: None,
            methods: vec![FnDecl {
                is_pub: false,
                is_unsafe: false,
                name: "x_value".to_string(),
                generics: vec![],
                doc_comments: vec![],
                annotations: vec![],
                requires: vec![],
                ensures: vec![],
                params: vec![Param {
                    name: "self".to_string(),
                    ty: TypeExpr::Ref(Box::new(TypeExpr::Named("Self".to_string()))),
                    span: mk_span(),
                }],
                return_type: TypeExpr::Primitive(crate::ast::PrimitiveType::I32),
                body: Block {
                    stmts: vec![],
                    span: mk_span(),
                },
                span: mk_span(),
                mem: None,
                panics: None,
                purity: None,
                complexity: None,
                is_test: false,
                test_name: None,
                test_domains: Vec::new(),
                verify: None,
                implements: None,
                examples: Vec::new(),
                decreases: None,
            }],
            span: mk_span(),
            doc_comments: vec![],
        };
        let file = File {
            items: vec![Item::Impl(block)],
        };
        let out = desugar(&file);
        // Impl block survives + one lifted free fn.
        assert_eq!(out.items.len(), 2);
        // The lifted fn comes after the impl block.
        match &out.items[1] {
            Item::Fn(f) => {
                assert_eq!(f.name, "Point_x_value");
                match &f.params[0].ty {
                    TypeExpr::Ref(inner) => assert_eq!(**inner, TypeExpr::Named("Point".into())),
                    other => panic!("unexpected param type: {:?}", other),
                }
            }
            other => panic!("expected Item::Fn, got {:?}", other),
        }
        // Impl block itself preserved for the trait-impl table.
        assert!(matches!(&out.items[0], Item::Impl(_)));
    }

    #[test]
    fn passes_through_non_impl_items() {
        let file = File {
            items: vec![Item::Fn(FnDecl {
                is_pub: false,
                is_unsafe: false,
                name: "untouched".to_string(),
                generics: vec![],
                doc_comments: vec![],
                annotations: vec![],
                requires: vec![],
                ensures: vec![],
                params: vec![],
                return_type: TypeExpr::Void,
                body: Block {
                    stmts: vec![],
                    span: mk_span(),
                },
                span: mk_span(),
                mem: None,
                panics: None,
                purity: None,
                complexity: None,
                is_test: false,
                test_name: None,
                test_domains: Vec::new(),
                verify: None,
                implements: None,
                examples: Vec::new(),
                decreases: None,
            })],
        };
        let out = desugar(&file);
        assert_eq!(out.items.len(), 1);
        if let Item::Fn(f) = &out.items[0] {
            assert_eq!(f.name, "untouched");
        } else {
            panic!("expected Item::Fn");
        }
    }
}
