//! Type aliases and refinement types (#22), and the ghost-code rules (#23).
//!
//! `type Port = u16 where self > 0;` declares a *refined* alias: a `u16`
//! that is never zero. Aliases are transparent: [`prepare`] runs right
//! after desugar and replaces every use of an alias by its base type, so
//! resolve, typecheck, mono and lowering only ever see base types. What it
//! records along the way is the [`Refinements`] table, which the later
//! passes consult:
//!
//! - **Flows.** Every place a value flows into a refined type is a *flow
//!   point*: a `let` (or `for` init) of a refined type, an assignment to
//!   such a local or parameter, a `return` from a function with a refined
//!   return type, a struct-literal field of a refined type, an assignment
//!   to such a field (recorded by the typechecker, which knows the struct),
//!   and an argument passed for a refined parameter (found at each direct
//!   call by lowering and discharge). Each flow point is an obligation;
//!   lowering checks the predicate there at runtime unless discharge proved
//!   it.
//! - **Assumptions.** Because every flow is checked or proven, a refined
//!   parameter, local or call result satisfies its predicate wherever it
//!   is read, and VIR assumes so. Struct fields are not modelled by VIR,
//!   so nothing is assumed about them.
//!
//! The invariant "a value of a refined type satisfies its predicate" must
//! not leak, so a refined alias may only be the type of a parameter, a
//! return value, a local variable or a non-generic struct field. It can't
//! appear inside another type (`ref(Port)`, `opt(Port)`, `fn(Port)`), in a
//! cast, a `const`, an `extern` signature, a trait method or a generic
//! function, and a refined variable can't be borrowed mutably. Writes
//! through pointers, casts and `unsafe` code would otherwise bypass the
//! check. A refined parameter is checked by the caller at each direct
//! call. A function that can be reached any other way (its name is used
//! as a value, it is `main`, or a C header is emitted for it) also checks
//! its refined parameters on entry; see `crate::lower`. To keep "direct
//! call" unambiguous, a function that calls a function with refined
//! parameters by name can't also declare a local of that name.
//!
//! Ghost code (`ghost let`) is verification-only: only `@assert`,
//! `@invariant` and other ghost initializers may read a ghost variable, it
//! can't be assigned, and its initializer is a side-effect-free expression
//! over literals, variables, operators and casts.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::ast::{
    BinOp, Block, ConstExpr, ElseBranch, Expr, ExternItem, File, FnDecl, ForInit, ForStep, Item,
    PrimitiveType, Span, Stmt, TypeAliasDecl, TypeExpr, UnaryOp,
};
use crate::diag::CompileError;

/// Prefix of the type-table entry holding the types of an alias's
/// predicate: `type#net::Port`.
pub const PRED_TABLE_PREFIX: &str = "type#";

/// Qualified source paths distinguish `net::Port` from `net__Port`.
pub fn pred_table_key(qualified: &str) -> String {
    format!("{}{}", PRED_TABLE_PREFIX, qualified)
}

/// A refined alias (one whose chain of aliases carries at least one
/// `where` predicate).
#[derive(Debug, Clone)]
pub struct RefineDef {
    /// Qualified identity, `net::Port`.
    pub name: String,
    /// Source path, `net::Port`.
    pub display: String,
    /// The fully expanded base type (an integer or `bool`).
    pub base: TypeExpr,
    /// The aliases whose own `where` predicates apply, innermost first:
    /// for `type Small = Port where self < 100;` it is `[Port, Small]`.
    pub chain: Vec<String>,
    /// `(owner alias, predicate over self)`, one per `chain` entry. Filled
    /// by [`Refinements::attach`] from the module-qualified AST.
    pub preds: Vec<(String, Expr)>,
    /// Does the predicate syntactically rule out zero? Then a division by
    /// a value of this type needs no zero check.
    pub nonzero: bool,
    pub span: Span,
}

/// The refinements in one function's signature.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FnRefine {
    /// Per parameter, the qualified refined alias it has, if any.
    pub params: Vec<Option<String>>,
    /// The refined alias of the return type, if any.
    pub ret: Option<String>,
}

/// How a value reaches a refined type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowKind {
    /// `let x: Port = e;` (and a `for` init)
    Let,
    /// `x = e;` for a refined local or parameter
    Assign,
    /// `return e;` from a function returning a refined type
    Return,
    /// `S { f: e }` or `s.f = e;` for a refined field
    Field,
    /// An argument for a refined parameter
    Arg,
}

impl FlowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FlowKind::Let => "let",
            FlowKind::Assign => "assign",
            FlowKind::Return => "return",
            FlowKind::Field => "field",
            FlowKind::Arg => "argument",
        }
    }
}

/// One flow point: the value expression at a span flows into a refined
/// alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    /// The qualified refined alias.
    pub refinement: String,
    pub kind: FlowKind,
    /// Inside a `defer` body, which lowering emits at each exit of its
    /// scope (possibly none, if no exit follows it).
    pub in_defer: bool,
}

/// Everything later passes need to know about aliases and refinements.
#[derive(Debug, Clone, Default)]
pub struct Refinements {
    /// Refined aliases by qualified source path.
    pub defs: BTreeMap<String, RefineDef>,
    /// Functions with a refined parameter or return type, by mangled name.
    pub fns: HashMap<String, FnRefine>,
    /// `(qualified struct path, field)` -> refined alias.
    pub fields: HashMap<(String, String), String>,
    /// `(function, value span)` -> flow. Arguments are not in here: they
    /// are found at each call from the callee's [`FnRefine`].
    pub flows: HashMap<(String, Span), Flow>,
    /// `(function, span of a `/` or `%`)` whose divisor is a refined
    /// variable whose predicate rules out zero.
    pub nonzero_divisions: HashSet<(String, Span)>,
    /// Last `::` segment of every name used as a value (not as a callee)
    /// that is not a local: a function with refined parameters named here
    /// may be called through a pointer, so it also checks them on entry.
    pub value_names: HashSet<String>,
}

impl Refinements {
    /// No refined alias anywhere: nothing downstream has work to do.
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The flow at `span` in function `function`, if it is one.
    pub fn flow(&self, function: &str, span: &Span) -> Option<&Flow> {
        self.flows.get(&(function.to_string(), span.clone()))
    }

    /// Refinements of a function's signature.
    pub fn signature(&self, function: &str) -> Option<&FnRefine> {
        self.fns.get(function)
    }

    /// Add flows the typechecker found (field assignments).
    pub fn add_flows(&mut self, flows: Vec<((String, Span), Flow)>) {
        self.flows.extend(flows);
    }

    /// Copy each alias's (module-qualified) predicate from `file`, which
    /// must be the AST after `Qualifications::apply`, so constants in a
    /// predicate carry their canonical path wherever the alias is used.
    pub fn attach(&mut self, file: &File) {
        fn walk(items: &[Item], path: &mut Vec<String>, out: &mut HashMap<String, Expr>) {
            for item in items {
                match item {
                    Item::TypeAlias(a) => {
                        if let Some(p) = &a.refinement {
                            out.insert(display(path, &a.name), p.clone());
                        }
                    }
                    Item::Mod(m) => {
                        if let Some(body) = &m.body {
                            path.push(m.name.clone());
                            walk(body, path, out);
                            path.pop();
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut own = HashMap::new();
        walk(&file.items, &mut Vec::new(), &mut own);
        for def in self.defs.values_mut() {
            def.preds = def
                .chain
                .iter()
                .filter_map(|owner| own.get(owner).map(|p| (owner.clone(), p.clone())))
                .collect();
        }
    }

    /// The predicate of `alias` with `self` replaced by `value`, as source
    /// AST: what a flow obligation states. For reports only.
    pub fn goal_for(&self, alias: &str, value: &Expr) -> Option<Expr> {
        let def = self.defs.get(alias)?;
        let mut out: Option<Expr> = None;
        for (_, p) in &def.preds {
            let inst = substitute_self(p, value);
            out = Some(match out {
                None => inst,
                Some(acc) => Expr::Binary {
                    op: BinOp::And,
                    span: acc.span().start..inst.span().end,
                    lhs: Box::new(acc),
                    rhs: Box::new(inst),
                },
            });
        }
        out
    }

    /// The conjoined predicate of `alias` over `self`.
    pub fn predicate(&self, alias: &str) -> Option<Expr> {
        let this = Expr::Ident {
            name: "self".to_string(),
            span: 0..0,
        };
        self.goal_for(alias, &this)
    }

    /// Canonical text of the refinements a function depends on: its own
    /// signature, the aliases of its flows, and the aliases in the
    /// signatures of `callees` (mangled names). Part of the proof-cache
    /// key, so editing a predicate re-proves every function that uses it.
    pub fn fingerprint(&self, function: &str, callees: &[String]) -> String {
        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut s = String::new();
        for name in std::iter::once(function).chain(callees.iter().map(String::as_str)) {
            if let Some(f) = self.fns.get(name) {
                s.push_str(&format!("{}:{:?}->{:?};", name, f.params, f.ret));
                used.extend(f.params.iter().flatten().cloned());
                used.extend(f.ret.iter().cloned());
            }
        }
        let mut flows: Vec<String> = self
            .flows
            .iter()
            .filter(|((f, _), _)| f == function)
            .map(|((_, span), flow)| {
                used.insert(flow.refinement.clone());
                format!(
                    "{}..{}:{}:{}",
                    span.start,
                    span.end,
                    flow.refinement,
                    flow.kind.as_str()
                )
            })
            .collect();
        flows.sort();
        s.push_str(&flows.join(","));
        for name in &used {
            let Some(d) = self.defs.get(name) else {
                continue;
            };
            s.push_str(&format!("\u{1}{}={:?}", d.name, d.base));
            for (owner, p) in &d.preds {
                s.push_str(&format!(
                    " where[{}] {}",
                    owner,
                    crate::fmt::expr_to_source(p)
                ));
            }
        }
        s
    }
}

/// `p` with every `self` replaced by `value`, wherever it occurs.
pub fn substitute_self(p: &Expr, value: &Expr) -> Expr {
    let go = |e: &Expr| Box::new(substitute_self(e, value));
    match p {
        Expr::Ident { name, .. } if name == "self" => value.clone(),
        Expr::Binary { op, lhs, rhs, span } => Expr::Binary {
            op: *op,
            lhs: go(lhs),
            rhs: go(rhs),
            span: span.clone(),
        },
        Expr::Unary { op, operand, span } => Expr::Unary {
            op: *op,
            operand: go(operand),
            span: span.clone(),
        },
        Expr::Paren { inner, span } => Expr::Paren {
            inner: go(inner),
            span: span.clone(),
        },
        Expr::Cast { ty, expr, span } => Expr::Cast {
            ty: ty.clone(),
            expr: go(expr),
            span: span.clone(),
        },
        Expr::Call { callee, args, span } => Expr::Call {
            callee: go(callee),
            args: args.iter().map(|a| substitute_self(a, value)).collect(),
            span: span.clone(),
        },
        Expr::Field { base, field, span } => Expr::Field {
            base: go(base),
            field: field.clone(),
            span: span.clone(),
        },
        Expr::Addr { operand, span } => Expr::Addr {
            operand: go(operand),
            span: span.clone(),
        },
        Expr::AddrM { operand, span } => Expr::AddrM {
            operand: go(operand),
            span: span.clone(),
        },
        Expr::Deref { operand, span } => Expr::Deref {
            operand: go(operand),
            span: span.clone(),
        },
        Expr::At { base, index, span } => Expr::At {
            base: go(base),
            index: go(index),
            span: span.clone(),
        },
        Expr::Some { value: v, span } => Expr::Some {
            value: go(v),
            span: span.clone(),
        },
        Expr::Ok { value: v, span } => Expr::Ok {
            value: go(v),
            span: span.clone(),
        },
        Expr::Err { value: v, span } => Expr::Err {
            value: go(v),
            span: span.clone(),
        },
        Expr::Is {
            tag,
            value: v,
            span,
        } => Expr::Is {
            tag: *tag,
            value: go(v),
            span: span.clone(),
        },
        Expr::IsVariant {
            value: v,
            variant,
            span,
        } => Expr::IsVariant {
            value: go(v),
            variant: variant.clone(),
            span: span.clone(),
        },
        Expr::UnwrapOr {
            value: v,
            default,
            span,
        } => Expr::UnwrapOr {
            value: go(v),
            default: go(default),
            span: span.clone(),
        },
        Expr::IntFn { op, args, span } => Expr::IntFn {
            op: op.clone(),
            args: args.iter().map(|a| substitute_self(a, value)).collect(),
            span: span.clone(),
        },
        Expr::StructLit { name, fields, span } => Expr::StructLit {
            name: name.clone(),
            fields: fields
                .iter()
                .map(|f| crate::ast::FieldInit {
                    name: f.name.clone(),
                    value: substitute_self(&f.value, value),
                    span: f.span.clone(),
                })
                .collect(),
            span: span.clone(),
        },
        // Its variable is never named `self` (the resolver refuses).
        q @ Expr::Quant { .. } => q
            .map_quant(|x| substitute_self(x, value))
            .expect("a quantifier"),
        other => other.clone(),
    }
}

fn mangle(path: &[String], name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{}__{}", path.join("__"), name)
    }
}

pub(crate) fn display(path: &[String], name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{}::{}", path.join("::"), name)
    }
}

/// The last `::` segment of a name.
fn bare(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn strip_parens(e: &Expr) -> &Expr {
    match e {
        Expr::Paren { inner, .. } => strip_parens(inner),
        other => other,
    }
}

/// Does `pred` (over `self`) rule out `self == 0`? A small syntactic
/// check, deliberately independent of the solver, so the code lowering
/// emits never depends on Z3: a conjunction with one conjunct of the form
/// `self != 0`, `self > c` (c >= 0), `self >= c` (c >= 1), `self < c`
/// (c <= 0), `self <= c` (c <= -1) or `self == c` (c != 0), either way
/// round.
pub fn implies_nonzero(pred: &Expr) -> bool {
    let e = strip_parens(pred);
    let Expr::Binary { op, lhs, rhs, .. } = e else {
        return false;
    };
    if *op == BinOp::And {
        return implies_nonzero(lhs) || implies_nonzero(rhs);
    }
    let is_self = |x: &Expr| matches!(strip_parens(x), Expr::Ident { name, .. } if name == "self");
    // Normalise to `self op c`.
    let (op, c) = if is_self(lhs) {
        match crate::typecheck::literal_value(rhs) {
            Some(c) => (*op, c),
            None => return false,
        }
    } else if is_self(rhs) {
        let flipped = match op {
            BinOp::Lt => BinOp::Gt,
            BinOp::Le => BinOp::Ge,
            BinOp::Gt => BinOp::Lt,
            BinOp::Ge => BinOp::Le,
            other => *other,
        };
        match crate::typecheck::literal_value(lhs) {
            Some(c) => (flipped, c),
            None => return false,
        }
    } else {
        return false;
    };
    match op {
        BinOp::Ne => c == 0,
        BinOp::Eq => c != 0,
        BinOp::Gt => c >= 0,
        BinOp::Ge => c >= 1 || (c == 0 && crate::fault::active("refine-nonneg-is-nonzero")),
        BinOp::Lt => c <= 0,
        BinOp::Le => c <= -1,
        _ => false,
    }
}

/// A declared alias before resolution.
#[derive(Debug, Clone)]
struct AliasDecl {
    display: String,
    module: Vec<String>,
    decl: TypeAliasDecl,
}

/// Expand aliases, check where refined types may appear, and record the
/// flow points. Runs after desugar and before resolve. See the module
/// docs.
pub fn prepare(mut file: File, source: &str) -> Result<(File, Refinements), CompileError> {
    let mut p = Prep {
        source,
        aliases: HashMap::new(),
        unique: HashMap::new(),
        resolver: None,
        scope: Vec::new(),
        resolved: HashMap::new(),
        out: Refinements::default(),
        errors: Vec::new(),
        refined_param_fns: HashSet::new(),
        type_params: HashSet::new(),
        defer_depth: 0,
        fn_values: None,
    };
    let mut decls = Vec::new();
    let mut nominal = HashMap::new();
    collect(&file.items, &mut Vec::new(), &mut decls, &mut nominal);
    if decls.is_empty() && !has_spec_code(&file.items) {
        return Ok((file, p.out));
    }
    for d in decls {
        let b = bare(&d.decl.name).to_string();
        if nominal
            .get(&d.module)
            .is_some_and(|names| names.contains(&b))
        {
            p.error(
                format!(
                    "type alias `{}` has the same name as another type",
                    d.display
                ),
                d.decl.span.clone(),
                "rename one of the types declared in this module",
            );
            continue;
        }
        if let Some(prev) = p.aliases.get(&d.display) {
            let msg = format!(
                "type alias `{}` is declared twice (also as `{}`)",
                d.display, prev.display
            );
            p.error(
                msg,
                d.decl.span.clone(),
                "rename one of the aliases declared in this module",
            );
            continue;
        }
        // Preserve bare references to unique aliases in existing programs.
        let unique = !nominal.values().any(|names| names.contains(&b));
        p.unique
            .entry(b)
            .and_modify(|v| *v = None)
            .or_insert_with(|| unique.then(|| d.display.clone()));
        p.aliases.insert(d.display.clone(), d);
    }
    if p.unique.values().any(Option::is_none) {
        p.resolver = Some(crate::resolve::Resolver::alias_scopes(source, &file));
    }
    let names: Vec<String> = p.aliases.keys().cloned().collect();
    for b in names {
        p.resolve_alias(&b, &mut Vec::new());
    }
    // Signatures and struct fields first: bodies need them.
    p.signatures(&file.items, &mut Vec::new());
    // A literal's struct can be local, inherited or imported. Resolve it
    // with the same declaration and import tables as the ordinary pass.
    if !p.out.fields.is_empty() && p.resolver.is_none() {
        p.resolver = Some(crate::resolve::Resolver::alias_scopes(source, &file));
    }
    p.items(&mut file.items, &mut Vec::new());
    if p.errors.is_empty() {
        Ok((file, p.out))
    } else {
        Err(CompileError::multiple(p.errors))
    }
}

/// Is there any `@assert`, `@invariant` or `ghost let`? Without one and
/// without aliases, [`prepare`] has nothing to do.
fn has_spec_code(items: &[Item]) -> bool {
    fn block(b: &Block) -> bool {
        b.stmts.iter().any(stmt)
    }
    fn stmt(s: &Stmt) -> bool {
        match s {
            Stmt::Assert { .. } | Stmt::GhostLet { .. } => true,
            Stmt::While {
                invariants,
                decreases,
                body,
                ..
            }
            | Stmt::For {
                invariants,
                decreases,
                body,
                ..
            } => !invariants.is_empty() || decreases.is_some() || block(body),
            Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                block(then_block)
                    || match else_block {
                        Some(ElseBranch::Else(b)) => block(b),
                        Some(ElseBranch::ElseIf(s)) => stmt(s),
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
                cases.iter().any(|c| c.stmts.iter().any(stmt)) || default.iter().flatten().any(stmt)
            }
            Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => block(body),
            _ => false,
        }
    }
    items.iter().any(|i| match i {
        Item::Fn(f) => block(&f.body),
        Item::Mod(m) => m.body.as_deref().is_some_and(has_spec_code),
        _ => false,
    })
}

fn collect(
    items: &[Item],
    path: &mut Vec<String>,
    out: &mut Vec<AliasDecl>,
    type_names: &mut HashMap<Vec<String>, HashSet<String>>,
) {
    let mut local = HashSet::new();
    for item in items {
        match item {
            Item::TypeAlias(a) => out.push(AliasDecl {
                display: display(path, &a.name),
                module: path.clone(),
                decl: a.clone(),
            }),
            Item::Struct(s) => {
                local.insert(s.name.clone());
            }
            Item::Enum(e) => {
                local.insert(e.name.clone());
            }
            Item::Opaque(o) => {
                local.insert(o.name.clone());
            }
            Item::Trait(t) => {
                local.insert(t.name.clone());
            }
            Item::Extern(b) => {
                for ext in &b.items {
                    match ext {
                        ExternItem::Struct(s) => {
                            local.insert(s.name.clone());
                        }
                        ExternItem::Enum(e) => {
                            local.insert(e.name.clone());
                        }
                        ExternItem::Opaque(o) => {
                            local.insert(o.name.clone());
                        }
                        ExternItem::Fn(_) => {}
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    path.push(m.name.clone());
                    collect(body, path, out, type_names);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    if !local.is_empty() {
        type_names.entry(path.clone()).or_default().extend(local);
    }
}

/// A local binding during the body walk.
#[derive(Debug, Clone)]
struct Binding {
    refined: Option<String>,
    ghost: bool,
}

/// Where an expression sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    /// Executable code.
    Exec,
    /// `@assert`, `@invariant` or a ghost initializer.
    Ghost,
}

struct Prep<'s> {
    source: &'s str,
    /// Declared aliases by qualified name.
    aliases: HashMap<String, AliasDecl>,
    /// None means a bare reference requires module lookup.
    unique: HashMap<String, Option<String>>,
    resolver: Option<crate::resolve::Resolver<'s>>,
    scope: Vec<String>,
    /// Qualified alias name -> (expanded base type, refinement chain).
    resolved: HashMap<String, (TypeExpr, Vec<String>)>,
    out: Refinements,
    errors: Vec<CompileError>,
    /// Bare names of functions with a refined parameter.
    refined_param_fns: HashSet<String>,
    /// Type parameters in scope (`T` in `fn id[T]`, `Self`): a type name
    /// that is one of these is never an alias.
    type_params: HashSet<String>,
    /// Nesting depth of `defer` bodies around the statement being walked.
    defer_depth: usize,
    /// The names the body being walked uses as values, when a build
    /// records them with its C (RFC 0015, #231).
    fn_values: Option<Vec<String>>,
}

impl Prep<'_> {
    /// `name` is used as a value (a function named so may be entered
    /// other than by a direct call).
    fn value_name(&mut self, name: String) {
        if let Some(v) = self.fn_values.as_mut() {
            v.push(name.clone());
        }
        self.out.value_names.insert(name);
    }

    fn error(&mut self, message: String, span: Span, hint: &str) {
        let span = crate::diag::files::clamp_span(&span, self.source);
        self.errors.push(CompileError::type_error_with_hint(
            message,
            span,
            self.source,
            hint,
        ));
    }

    /// Select the declaration before replacing a type with its base.
    fn alias_of(&self, name: &str) -> Option<&AliasDecl> {
        if self.type_params.contains(name) {
            return None;
        }
        if name.contains("::") {
            return self.aliases.get(name);
        }
        let key = match self.unique.get(name)? {
            Some(key) => key.as_str(),
            None => self.resolver.as_ref()?.visible_type(&self.scope, name)?,
        };
        self.aliases.get(key)
    }

    /// Resolve the alias with qualified name `b`: its base type and chain.
    fn resolve_alias(
        &mut self,
        b: &str,
        stack: &mut Vec<String>,
    ) -> Option<(TypeExpr, Vec<String>)> {
        if let Some(r) = self.resolved.get(b) {
            return Some(r.clone());
        }
        let a = self.aliases.get(b)?.clone();
        if stack.iter().any(|s| s == b) {
            self.error(
                format!("type alias `{}` refers to itself", a.display),
                a.decl.span.clone(),
                "an alias must eventually name a concrete type",
            );
            return None;
        }
        stack.push(b.to_string());
        let previous = std::mem::replace(&mut self.scope, a.module.clone());
        let result = match &a.decl.ty {
            TypeExpr::Named(n) if self.alias_of(n).is_some() => {
                let inner = self.alias_of(n)?.display.clone();
                self.resolve_alias(&inner, stack)
            }
            other => {
                let mut t = other.clone();
                self.expand_nested(&mut t, &a.decl.span);
                Some((t, Vec::new()))
            }
        };
        stack.pop();
        self.scope = previous;
        let (base, mut chain) = result?;
        if a.decl.refinement.is_some() {
            chain.push(a.display.clone());
        }
        if !chain.is_empty() {
            let ok = matches!(
                base,
                TypeExpr::Primitive(
                    PrimitiveType::I8
                        | PrimitiveType::I16
                        | PrimitiveType::I32
                        | PrimitiveType::I64
                        | PrimitiveType::U8
                        | PrimitiveType::U16
                        | PrimitiveType::U32
                        | PrimitiveType::U64
                        | PrimitiveType::Usize
                        | PrimitiveType::Isize
                        | PrimitiveType::Bool
                )
            );
            if !ok {
                self.error(
                    format!(
                        "refined type `{}` must refine an integer or bool type, not `{}`",
                        a.display,
                        crate::fmt::type_to_source(&base)
                    ),
                    a.decl.span.clone(),
                    "write `type Name = u16 where self > 0;` over an integer or bool base type",
                );
                return None;
            }
            let nonzero = chain.iter().any(|owner| {
                self.aliases
                    .get(owner)
                    .and_then(|d| d.decl.refinement.as_ref())
                    .is_some_and(implies_nonzero)
            });
            self.out.defs.insert(
                a.display.clone(),
                RefineDef {
                    name: a.display.clone(),
                    display: a.display.clone(),
                    base: base.clone(),
                    chain: chain.clone(),
                    preds: Vec::new(),
                    nonzero,
                    span: a.decl.span.clone(),
                },
            );
        }
        self.resolved
            .insert(b.to_string(), (base.clone(), chain.clone()));
        Some((base, chain))
    }

    /// Expand aliases inside a type where a refined alias is not allowed
    /// (reported against `span`).
    fn expand_nested(&mut self, ty: &mut TypeExpr, span: &Span) {
        if self.expand(ty, false, span).is_some() {
            unreachable!("refined aliases are rejected in nested positions")
        }
    }

    /// Replace aliases in `ty` by their base types. Returns the refined
    /// alias (qualified) when `ty` itself is one and `top_ok`; a refined
    /// alias anywhere else is an error.
    fn expand(&mut self, ty: &mut TypeExpr, top_ok: bool, span: &Span) -> Option<String> {
        match ty {
            TypeExpr::Named(n) => {
                let a = self.alias_of(n)?.clone();
                let (base, chain) = self.resolved.get(&a.display).cloned()?;
                *ty = base;
                if chain.is_empty() {
                    return None;
                }
                if top_ok {
                    return Some(a.display);
                }
                self.error(
                    format!(
                        "the refined type `{}` can only be the type of a parameter, a return \
                         value, a local variable or a struct field",
                        a.display
                    ),
                    span.clone(),
                    "use its base type here; binding a value of the base type to a variable \
                     of the refined type checks the refinement",
                );
                None
            }
            TypeExpr::NamedGeneric(_, args) => {
                for a in args {
                    self.expand(a, false, span);
                }
                None
            }
            TypeExpr::Ref(inner)
            | TypeExpr::Mref(inner)
            | TypeExpr::Raw(inner)
            | TypeExpr::Rawm(inner)
            | TypeExpr::Own(inner)
            | TypeExpr::Slice(inner)
            | TypeExpr::Opt(inner)
            | TypeExpr::Untrusted(inner)
            | TypeExpr::Arr(inner, _) => {
                self.expand(inner, false, span);
                None
            }
            TypeExpr::Res(a, b) => {
                self.expand(a, false, span);
                self.expand(b, false, span);
                None
            }
            TypeExpr::Fn { params, ret, .. } => {
                for p in params {
                    self.expand(p, false, span);
                }
                self.expand(ret, false, span);
                None
            }
            TypeExpr::Primitive(_) | TypeExpr::Void | TypeExpr::Infer => None,
        }
    }

    /// The refined alias a type names, without rewriting or reporting.
    fn refined_name(&self, ty: &TypeExpr) -> Option<String> {
        let TypeExpr::Named(n) = ty else {
            return None;
        };
        let a = self.alias_of(n)?;
        let (_, chain) = self.resolved.get(&a.display)?;
        (!chain.is_empty()).then(|| a.display.clone())
    }

    /// Function signatures and struct fields with refinements.
    fn signatures(&mut self, items: &[Item], path: &mut Vec<String>) {
        self.scope.clone_from(path);
        for item in items {
            match item {
                Item::Fn(f) if f.generics.is_empty() => {
                    let params: Vec<Option<String>> =
                        f.params.iter().map(|p| self.refined_name(&p.ty)).collect();
                    let ret = self.refined_name(&f.return_type);
                    if params.iter().any(Option::is_some) {
                        self.refined_param_fns.insert(f.name.clone());
                    }
                    if params.iter().any(Option::is_some) || ret.is_some() {
                        self.out
                            .fns
                            .insert(mangle(path, &f.name), FnRefine { params, ret });
                    }
                }
                Item::Struct(s) if s.generics.is_empty() => {
                    for field in &s.fields {
                        if let Some(r) = self.refined_name(&field.ty) {
                            self.out
                                .fields
                                .insert((display(path, &s.name), field.name.clone()), r);
                        }
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        self.signatures(body, path);
                        path.pop();
                        self.scope.clone_from(path);
                    }
                }
                _ => {}
            }
        }
    }

    fn items(&mut self, items: &mut [Item], path: &mut Vec<String>) {
        self.scope.clone_from(path);
        for item in items {
            self.type_params = match item {
                Item::Fn(f) => f.generics.iter().map(|g| g.name.clone()).collect(),
                Item::Struct(s) => s.generics.iter().map(|g| g.name.clone()).collect(),
                Item::Enum(e) => e.generics.iter().map(|g| g.name.clone()).collect(),
                Item::Impl(b) => b
                    .methods
                    .iter()
                    .flat_map(|m| m.generics.iter().map(|g| g.name.clone()))
                    .chain(std::iter::once("Self".to_string()))
                    .collect(),
                Item::Trait(t) => t
                    .methods
                    .iter()
                    .flat_map(|m| m.generics.iter().map(|g| g.name.clone()))
                    .chain(std::iter::once("Self".to_string()))
                    .collect(),
                _ => HashSet::new(),
            };
            match item {
                Item::Fn(f) => self.function(f, path),
                Item::Struct(s) => {
                    let generic = !s.generics.is_empty();
                    for field in &mut s.fields {
                        if self.expand(&mut field.ty, true, &field.span).is_some() && generic {
                            self.error(
                                format!(
                                    "refined field `{}` in generic struct `{}` is not supported",
                                    field.name, s.name
                                ),
                                field.span.clone(),
                                "give the field its base type",
                            );
                        }
                    }
                }
                Item::Enum(e) => {
                    let span = e.span.clone();
                    for v in &mut e.variants {
                        for t in v.fields.iter_mut().flatten() {
                            self.expand(t, false, &span);
                        }
                    }
                }
                Item::Const(c) => {
                    let span = c.span.clone();
                    self.expand(&mut c.ty, false, &span);
                    self.const_expr(&mut c.value, &span);
                }
                Item::Extern(b) => {
                    let span = b.span.clone();
                    for ext in &mut b.items {
                        match ext {
                            ExternItem::Fn(p) => {
                                for prm in &mut p.params {
                                    self.expand(&mut prm.ty, false, &span);
                                }
                                self.expand(&mut p.return_type, false, &span);
                            }
                            ExternItem::Struct(s) => {
                                for field in &mut s.fields {
                                    self.expand(&mut field.ty, false, &span);
                                }
                            }
                            ExternItem::Enum(_) | ExternItem::Opaque(_) => {}
                        }
                    }
                }
                Item::Impl(block) => {
                    // The lifted `Type_method` functions are what is
                    // compiled and checked; the block itself only feeds
                    // trait tables, so its types are just expanded.
                    for m in &mut block.methods {
                        types_only_fn(self, m);
                    }
                }
                Item::Trait(t) => {
                    let span = t.span.clone();
                    for proto in &mut t.methods {
                        for prm in &mut proto.params {
                            self.expand(&mut prm.ty, false, &span);
                        }
                        self.expand(&mut proto.return_type, false, &span);
                    }
                }
                Item::TypeAlias(a) => {
                    let b = display(path, &a.name);
                    if let Some((base, _)) = self.resolved.get(&b) {
                        a.ty = base.clone();
                    }
                    if let Some(pred) = &mut a.refinement {
                        let span = a.span.clone();
                        expr_types(self, pred, &span);
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &mut m.body {
                        path.push(m.name.clone());
                        self.items(body, path);
                        path.pop();
                        self.scope.clone_from(path);
                    }
                }
                Item::Opaque(_) | Item::Use(_) => {}
            }
        }
    }

    fn const_expr(&mut self, e: &mut ConstExpr, span: &Span) {
        match e {
            ConstExpr::Cast { ty, expr } => {
                self.expand(ty, false, span);
                self.const_expr(expr, span);
            }
            ConstExpr::Binary { lhs, rhs, .. } => {
                self.const_expr(lhs, span);
                self.const_expr(rhs, span);
            }
            ConstExpr::Unary { operand, .. } => self.const_expr(operand, span),
            ConstExpr::Paren(inner) => self.const_expr(inner, span),
            _ => {}
        }
    }

    fn function(&mut self, f: &mut FnDecl, path: &[String]) {
        let generic = !f.generics.is_empty();
        let name = mangle(path, &f.name);
        let mut w = FnWalk {
            fn_name: name,
            generic,
            ret: None,
            scopes: vec![HashMap::new()],
            locals: HashSet::new(),
            calls: Vec::new(),
        };
        for p in &mut f.params {
            let r = self.expand(&mut p.ty, true, &p.span);
            w.locals.insert(p.name.clone());
            w.scopes[0].insert(
                p.name.clone(),
                Binding {
                    refined: r,
                    ghost: false,
                },
            );
        }
        let span = f.span.clone();
        w.ret = self.expand(&mut f.return_type, true, &span);
        if generic && (w.ret.is_some() || w.scopes[0].values().any(|b| b.refined.is_some())) {
            self.error(
                format!(
                    "refined types in the signature of generic function `{}` are not supported",
                    f.name
                ),
                span.clone(),
                "use the base type, or make the function non-generic",
            );
        }
        for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
            expr_types(self, c, &span);
        }
        for c in f.decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
            expr_types(self, c, &span);
        }
        // A build that replays an elided body's C (RFC 0015) takes the
        // names it uses as values from its record, and records them for
        // the bodies it lowers.
        let elision = crate::db::units::elision();
        let start = f.span.start;
        if let Some(l) = elision.as_ref().and_then(|e| e.lowered(start)) {
            self.out.value_names.extend(l.values.iter().cloned());
        }
        let noting = elision.filter(|e| e.collects_lowering(start));
        if noting.is_some() {
            self.fn_values = Some(Vec::new());
        }
        w.block(self, &mut f.body);
        if let Some(e) = noting {
            let mut values = self.fn_values.take().unwrap_or_default();
            values.sort();
            values.dedup();
            e.note_values(start, values);
        }
        // A function that calls a function with refined parameters by its
        // bare name can't also have a local of that name: the call must be
        // unambiguously direct, so its arguments are checked there.
        for (callee, span) in std::mem::take(&mut w.calls) {
            // A method call `x.m(...)` becomes a call to `Type_m`.
            let clash = match callee.strip_prefix('.') {
                Some(method) => {
                    let suffix = format!("_{}", method);
                    w.locals
                        .iter()
                        .find(|l| l.ends_with(&suffix) && self.refined_param_fns.contains(*l))
                        .cloned()
                }
                None => (self.refined_param_fns.contains(&callee) && w.locals.contains(&callee))
                    .then(|| callee.clone()),
            };
            if let Some(callee) = clash {
                self.error(
                    format!(
                        "`{}` names both a local of this function and the function with \
                         refined parameters it calls",
                        callee
                    ),
                    span,
                    "rename the local",
                );
            }
        }
    }

    fn record(&mut self, function: &str, value: &Expr, refinement: String, kind: FlowKind) {
        let span = value.span();
        if span.start >= span.end {
            self.error(
                "internal: a value flows into a refined type at a synthetic position".to_string(),
                0..0,
                "please report this",
            );
            return;
        }
        let key = (function.to_string(), span.clone());
        let flow = Flow {
            refinement,
            kind,
            in_defer: self.defer_depth > 0,
        };
        if let Some(prev) = self.out.flows.get(&key)
            && prev != &flow
        {
            self.error(
                "internal: two flows into refined types share a position".to_string(),
                span,
                "please report this",
            );
            return;
        }
        self.out.flows.insert(key, flow);
    }
}

/// Expand alias types inside an expression (casts, `sizeof`, `none`).
fn expr_types(p: &mut Prep<'_>, e: &mut Expr, span: &Span) {
    match e {
        Expr::Cast { ty, expr, .. } => {
            p.expand(ty, false, span);
            expr_types(p, expr, span);
        }
        Expr::SizeOf { ty, .. } | Expr::None { ty, .. } | Expr::Null { ty, .. } => {
            p.expand(ty, false, span);
        }
        Expr::Binary { lhs, rhs, .. }
        | Expr::At {
            base: lhs,
            index: rhs,
            ..
        } => {
            expr_types(p, lhs, span);
            expr_types(p, rhs, span);
        }
        Expr::Unary { operand, .. }
        | Expr::Paren { inner: operand, .. }
        | Expr::Addr { operand, .. }
        | Expr::AddrM { operand, .. }
        | Expr::Deref { operand, .. }
        | Expr::Some { value: operand, .. }
        | Expr::Ok { value: operand, .. }
        | Expr::Err { value: operand, .. }
        | Expr::Is { value: operand, .. }
        | Expr::IsVariant { value: operand, .. }
        | Expr::FloatFn { value: operand, .. }
        | Expr::Field { base: operand, .. } => expr_types(p, operand, span),
        Expr::UnwrapOr { value, default, .. } => {
            expr_types(p, value, span);
            expr_types(p, default, span);
        }
        Expr::IntFn { args, .. } => {
            for a in args {
                expr_types(p, a, span);
            }
        }
        Expr::Call { callee, args, .. } => {
            expr_types(p, callee, span);
            for a in args {
                expr_types(p, a, span);
            }
        }
        Expr::StructLit { fields, .. } => {
            for f in fields {
                expr_types(p, &mut f.value, span);
            }
        }
        Expr::Closure {
            params, ret, body, ..
        } => {
            for prm in params {
                p.expand(&mut prm.ty, false, span);
            }
            p.expand(ret, false, span);
            block_types(p, body);
        }
        Expr::ArrayLit { elems, .. } => {
            for x in elems {
                expr_types(p, x, span);
            }
        }
        Expr::SubSlice { base, lo, hi, .. } => {
            expr_types(p, base, span);
            expr_types(p, lo, span);
            expr_types(p, hi, span);
        }
        Expr::Quant { lo, hi, body, .. } => {
            expr_types(p, lo, span);
            expr_types(p, hi, span);
            expr_types(p, body, span);
        }
        Expr::IntLit { .. }
        | Expr::FloatLit { .. }
        | Expr::BoolLit { .. }
        | Expr::Ident { .. }
        | Expr::CStr { .. }
        | Expr::Bytes { .. } => {}
    }
}

/// Expand alias types in a function that is not checked itself (an impl
/// method kept only for the trait tables).
fn types_only_fn(p: &mut Prep<'_>, f: &mut FnDecl) {
    let span = f.span.clone();
    for prm in &mut f.params {
        p.expand(&mut prm.ty, true, &span);
    }
    p.expand(&mut f.return_type, true, &span);
    for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
        expr_types(p, c, &span);
    }
    for c in f.decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
        expr_types(p, c, &span);
    }
    block_types(p, &mut f.body);
}

fn block_types(p: &mut Prep<'_>, b: &mut Block) {
    for s in &mut b.stmts {
        stmt_types(p, s);
    }
}

fn stmt_types(p: &mut Prep<'_>, s: &mut Stmt) {
    match s {
        Stmt::Let { ty, init, span, .. } | Stmt::GhostLet { ty, init, span, .. } => {
            p.expand(ty, true, span);
            expr_types(p, init, span);
        }
        Stmt::Assign { lhs, rhs, span } => {
            expr_types(p, lhs, span);
            expr_types(p, rhs, span);
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            span,
        } => {
            expr_types(p, cond, span);
            block_types(p, then_block);
            match else_block {
                Some(ElseBranch::Else(b)) => block_types(p, b),
                Some(ElseBranch::ElseIf(s)) => stmt_types(p, s),
                None => {}
            }
        }
        Stmt::Match {
            scrutinee,
            arms,
            span,
            ..
        } => {
            expr_types(p, scrutinee, span);
            for arm in arms {
                block_types(p, &mut arm.body);
            }
        }
        Stmt::IfLet {
            expr,
            then_block,
            else_block,
            span,
            ..
        } => {
            expr_types(p, expr, span);
            block_types(p, then_block);
            if let Some(b) = else_block {
                block_types(p, b);
            }
        }
        Stmt::While {
            cond,
            body,
            invariants,
            decreases,
            span,
        } => {
            expr_types(p, cond, span);
            for e in invariants {
                expr_types(p, e, span);
            }
            for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                expr_types(p, e, span);
            }
            block_types(p, body);
        }
        Stmt::For {
            init,
            cond,
            step,
            body,
            invariants,
            decreases,
            span,
        } => {
            match init {
                Some(ForInit::Let { ty, init, .. }) => {
                    p.expand(ty, true, span);
                    expr_types(p, init, span);
                }
                Some(ForInit::Assign { lhs, rhs }) => {
                    expr_types(p, lhs, span);
                    expr_types(p, rhs, span);
                }
                Some(ForInit::Call(e)) => expr_types(p, e, span),
                None => {}
            }
            if let Some(c) = cond {
                expr_types(p, c, span);
            }
            match step {
                Some(ForStep::Assign { lhs, rhs }) => {
                    expr_types(p, lhs, span);
                    expr_types(p, rhs, span);
                }
                Some(ForStep::Call(e)) => expr_types(p, e, span),
                None => {}
            }
            for e in invariants {
                expr_types(p, e, span);
            }
            for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                expr_types(p, e, span);
            }
            block_types(p, body);
        }
        Stmt::Switch {
            expr,
            cases,
            default,
            span,
        } => {
            expr_types(p, expr, span);
            for c in cases {
                for s in &mut c.stmts {
                    stmt_types(p, s);
                }
            }
            for s in default.iter_mut().flatten() {
                stmt_types(p, s);
            }
        }
        Stmt::Return { value, span, .. } => {
            if let Some(v) = value {
                expr_types(p, v, span);
            }
        }
        Stmt::Expr { expr, span } | Stmt::Discard { expr, span } => expr_types(p, expr, span),
        Stmt::Assert { cond, span } => expr_types(p, cond, span),
        Stmt::Defer { body, .. } | Stmt::Unsafe { body, .. } | Stmt::Block(body) => {
            block_types(p, body)
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

/// The scoped walk over one function body.
struct FnWalk {
    fn_name: String,
    generic: bool,
    /// The function's refined return type.
    ret: Option<String>,
    scopes: Vec<HashMap<String, Binding>>,
    /// Every local and parameter name declared in the function.
    locals: HashSet<String>,
    /// Every bare callee name, with the call's span.
    calls: Vec<(String, Span)>,
}

impl FnWalk {
    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn bind(&mut self, name: &str, b: Binding) {
        self.scopes
            .last_mut()
            .expect("a scope")
            .insert(name.to_string(), b);
    }

    fn block(&mut self, p: &mut Prep<'_>, b: &mut Block) {
        self.scopes.push(HashMap::new());
        for s in &mut b.stmts {
            self.stmt(p, s);
        }
        self.scopes.pop();
    }

    /// A refined type in a generic function's body is not supported:
    /// mono copies the body under new names.
    fn refined_here(&self, p: &mut Prep<'_>, r: Option<String>, span: &Span) -> Option<String> {
        if r.is_some() && self.generic {
            p.error(
                "refined types inside a generic function are not supported".to_string(),
                span.clone(),
                "use the base type, or move the code into a non-generic function",
            );
            return None;
        }
        r
    }

    /// `let name: ty = init` (also a `for` init).
    fn let_binding(
        &mut self,
        p: &mut Prep<'_>,
        name: &str,
        ty: &mut TypeExpr,
        init: &mut Expr,
        span: &Span,
    ) {
        self.expr(p, init, Ctx::Exec, span);
        let r = p.expand(ty, true, span);
        let r = self.refined_here(p, r, span);
        self.locals.insert(name.to_string());
        if let Some(r) = &r {
            p.record(&self.fn_name, init, r.clone(), FlowKind::Let);
        }
        self.bind(
            name,
            Binding {
                refined: r,
                ghost: false,
            },
        );
    }

    /// `lhs = rhs` (also a `for` init or step).
    fn assign(&mut self, p: &mut Prep<'_>, lhs: &mut Expr, rhs: &mut Expr, span: &Span) {
        if let Expr::Ident { name, .. } = lhs
            && let Some(b) = self.lookup(name)
        {
            if b.ghost {
                p.error(
                    format!("ghost variable `{}` can't be assigned", name),
                    span.clone(),
                    "a ghost variable is fixed by its `ghost let`; declare a new one instead",
                );
            }
            if let Some(r) = b.refined.clone() {
                p.record(&self.fn_name, rhs, r, FlowKind::Assign);
            }
        }
        self.expr(p, lhs, Ctx::Exec, span);
        self.expr(p, rhs, Ctx::Exec, span);
    }

    fn stmt(&mut self, p: &mut Prep<'_>, s: &mut Stmt) {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => {
                let span = span.clone();
                self.let_binding(p, name, ty, init, &span);
            }
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => {
                let span = span.clone();
                ghost_init_ok(p, init);
                self.expr(p, init, Ctx::Ghost, &span);
                p.expand(ty, false, &span);
                let modelled = matches!(
                    ty,
                    TypeExpr::Primitive(
                        PrimitiveType::I8
                            | PrimitiveType::I16
                            | PrimitiveType::I32
                            | PrimitiveType::I64
                            | PrimitiveType::U8
                            | PrimitiveType::U16
                            | PrimitiveType::U32
                            | PrimitiveType::U64
                            | PrimitiveType::Usize
                            | PrimitiveType::Isize
                            | PrimitiveType::Bool
                    )
                );
                if !modelled {
                    p.error(
                        format!(
                            "ghost variable `{}` must have an integer or bool type",
                            name
                        ),
                        span.clone(),
                        "ghost code records values for proofs: integers and bools",
                    );
                }
                self.locals.insert(name.to_string());
                self.bind(
                    name,
                    Binding {
                        refined: None,
                        ghost: true,
                    },
                );
            }
            Stmt::Assign { lhs, rhs, span } => {
                let span = span.clone();
                self.assign(p, lhs, rhs, &span);
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => {
                let span = span.clone();
                self.expr(p, cond, Ctx::Exec, &span);
                self.block(p, then_block);
                match else_block {
                    Some(ElseBranch::Else(b)) => self.block(p, b),
                    Some(ElseBranch::ElseIf(s)) => {
                        self.scopes.push(HashMap::new());
                        self.stmt(p, s);
                        self.scopes.pop();
                    }
                    None => {}
                }
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
                ..
            } => {
                let span = span.clone();
                self.expr(p, scrutinee, Ctx::Exec, &span);
                for arm in arms {
                    self.scopes.push(HashMap::new());
                    for n in arm.pattern.kind.bound_names() {
                        self.locals.insert(n.to_string());
                        self.bind(
                            n,
                            Binding {
                                refined: None,
                                ghost: false,
                            },
                        );
                    }
                    self.block(p, &mut arm.body);
                    self.scopes.pop();
                }
            }
            Stmt::IfLet {
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span,
                ..
            } => {
                let span = span.clone();
                self.expr(p, expr, Ctx::Exec, &span);
                let branches = [
                    (Some(&**name), Some(then_block)),
                    (else_name.as_deref(), else_block.as_mut()),
                ];
                for (bound, block) in branches {
                    let Some(block) = block else { continue };
                    self.scopes.push(HashMap::new());
                    if let Some(n) = bound {
                        self.locals.insert(n.to_string());
                        self.bind(
                            n,
                            Binding {
                                refined: None,
                                ghost: false,
                            },
                        );
                    }
                    self.block(p, block);
                    self.scopes.pop();
                }
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => {
                let span = span.clone();
                self.expr(p, cond, Ctx::Exec, &span);
                for e in invariants {
                    self.expr(p, e, Ctx::Ghost, &span);
                }
                for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                    self.expr(p, e, Ctx::Ghost, &span);
                }
                self.block(p, body);
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                span,
            } => {
                let span = span.clone();
                self.scopes.push(HashMap::new());
                match init {
                    Some(ForInit::Let { name, ty, init }) => {
                        self.let_binding(p, name, ty, init, &span);
                    }
                    Some(ForInit::Assign { lhs, rhs }) => self.assign(p, lhs, rhs, &span),
                    Some(ForInit::Call(e)) => self.expr(p, e, Ctx::Exec, &span),
                    None => {}
                }
                if let Some(c) = cond {
                    self.expr(p, c, Ctx::Exec, &span);
                }
                match step {
                    Some(ForStep::Assign { lhs, rhs }) => self.assign(p, lhs, rhs, &span),
                    Some(ForStep::Call(e)) => self.expr(p, e, Ctx::Exec, &span),
                    None => {}
                }
                for e in invariants {
                    self.expr(p, e, Ctx::Ghost, &span);
                }
                for e in decreases.iter_mut().flat_map(|d| d.exprs.iter_mut()) {
                    self.expr(p, e, Ctx::Ghost, &span);
                }
                self.block(p, body);
                self.scopes.pop();
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                span,
            } => {
                let span = span.clone();
                self.expr(p, expr, Ctx::Exec, &span);
                for c in cases {
                    self.scopes.push(HashMap::new());
                    for s in &mut c.stmts {
                        self.stmt(p, s);
                    }
                    self.scopes.pop();
                }
                if let Some(d) = default {
                    self.scopes.push(HashMap::new());
                    for s in d {
                        self.stmt(p, s);
                    }
                    self.scopes.pop();
                }
            }
            Stmt::Return { value, span, .. } => {
                let span = span.clone();
                if let Some(v) = value {
                    self.expr(p, v, Ctx::Exec, &span);
                    if let Some(r) = self.ret.clone() {
                        p.record(&self.fn_name, v, r, FlowKind::Return);
                    }
                }
            }
            Stmt::Expr { expr, span } | Stmt::Discard { expr, span } => {
                let span = span.clone();
                self.expr(p, expr, Ctx::Exec, &span);
            }
            Stmt::Assert { cond, span } => {
                let span = span.clone();
                self.expr(p, cond, Ctx::Ghost, &span);
            }
            Stmt::Defer { body, .. } => {
                p.defer_depth += 1;
                self.block(p, body);
                p.defer_depth -= 1;
            }
            Stmt::Unsafe { body, .. } | Stmt::Block(body) => self.block(p, body),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn expr(&mut self, p: &mut Prep<'_>, e: &mut Expr, ctx: Ctx, span: &Span) {
        match e {
            Expr::Ident { name, span: at } => {
                if self.lookup(name).is_none() {
                    p.value_name(bare(name).to_string());
                }
                if ctx == Ctx::Exec && self.lookup(name).is_some_and(|b| b.ghost) {
                    p.error(
                        format!("ghost variable `{}` can't be used in executable code", name),
                        at.clone(),
                        "ghost variables may only be read by @assert, @invariant and other \
                         ghost initializers",
                    );
                }
            }
            Expr::Binary {
                op,
                lhs,
                rhs,
                span: at,
            } => {
                if matches!(op, BinOp::Div | BinOp::Rem)
                    && ctx == Ctx::Exec
                    && let Expr::Ident { name, .. } = strip_parens(rhs)
                    && let Some(r) = self.lookup(name).and_then(|b| b.refined.clone())
                    && p.out.defs.get(&r).is_some_and(|d| d.nonzero)
                {
                    p.out
                        .nonzero_divisions
                        .insert((self.fn_name.clone(), at.clone()));
                }
                self.expr(p, lhs, ctx, span);
                self.expr(p, rhs, ctx, span);
            }
            Expr::AddrM { operand, .. } => {
                if let Expr::Ident { name, span: at } = strip_parens(operand)
                    && self.lookup(name).is_some_and(|b| b.refined.is_some())
                {
                    p.error(
                        format!(
                            "can't take a mutable reference to `{}`, which has a refined type",
                            name
                        ),
                        at.clone(),
                        "a write through the reference would bypass the refinement check; \
                         copy the value into a variable of the base type first",
                    );
                }
                self.expr(p, operand, ctx, span);
            }
            Expr::Cast { ty, expr, .. } => {
                p.expand(ty, false, span);
                self.expr(p, expr, ctx, span);
            }
            Expr::SizeOf { ty, .. } | Expr::None { ty, .. } | Expr::Null { ty, .. } => {
                p.expand(ty, false, span);
            }
            Expr::StructLit { name, fields, .. } => {
                let owner = if name.contains("::") {
                    name.clone()
                } else {
                    p.resolver
                        .as_ref()
                        .and_then(|r| r.visible_type(&p.scope, name))
                        .unwrap_or(name)
                        .to_string()
                };
                for f in fields {
                    if ctx == Ctx::Exec
                        && let Some(r) = p.out.fields.get(&(owner.clone(), f.name.clone())).cloned()
                    {
                        p.record(&self.fn_name, &f.value, r, FlowKind::Field);
                    }
                    self.expr(p, &mut f.value, ctx, span);
                }
            }
            Expr::At { base, index, .. } => {
                self.expr(p, base, ctx, span);
                self.expr(p, index, ctx, span);
            }
            Expr::Field { base, field, .. } => {
                // `m.f` could name a function; count it, conservatively.
                p.value_name(field.clone());
                self.expr(p, base, ctx, span);
            }
            Expr::Unary { operand, .. }
            | Expr::Paren { inner: operand, .. }
            | Expr::Addr { operand, .. }
            | Expr::Deref { operand, .. }
            | Expr::Some { value: operand, .. }
            | Expr::Ok { value: operand, .. }
            | Expr::Err { value: operand, .. }
            | Expr::Is { value: operand, .. }
            | Expr::IsVariant { value: operand, .. }
            | Expr::FloatFn { value: operand, .. } => self.expr(p, operand, ctx, span),
            Expr::UnwrapOr { value, default, .. } => {
                self.expr(p, value, ctx, span);
                self.expr(p, default, ctx, span);
            }
            Expr::IntFn { args, .. } => {
                for a in args {
                    self.expr(p, a, ctx, span);
                }
            }
            Expr::Call {
                callee,
                args,
                span: at,
            } => {
                match callee.as_ref() {
                    Expr::Ident { name, .. } => {
                        if !name.contains("::") && self.lookup(name).is_none() {
                            self.calls.push((name.clone(), at.clone()));
                        }
                    }
                    Expr::Field { field, .. } => {
                        self.calls.push((format!(".{}", field), at.clone()))
                    }
                    _ => {}
                }
                if !matches!(callee.as_ref(), Expr::Ident { .. }) {
                    self.expr(p, callee, ctx, span);
                }
                for a in args {
                    self.expr(p, a, ctx, span);
                }
            }
            Expr::Closure {
                params, ret, body, ..
            } => {
                for prm in params {
                    p.expand(&mut prm.ty, false, span);
                }
                p.expand(ret, false, span);
                block_types(p, body);
            }
            // The bound variable is a plain local of the body (RFC 0012).
            Expr::Quant {
                var, lo, hi, body, ..
            } => {
                self.expr(p, lo, ctx, span);
                self.expr(p, hi, ctx, span);
                self.scopes.push(HashMap::new());
                self.bind(
                    var,
                    Binding {
                        refined: None,
                        ghost: false,
                    },
                );
                self.expr(p, body, ctx, span);
                self.scopes.pop();
            }
            Expr::ArrayLit { elems, .. } => {
                for x in elems {
                    self.expr(p, x, ctx, span);
                }
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.expr(p, base, ctx, span);
                self.expr(p, lo, ctx, span);
                self.expr(p, hi, ctx, span);
            }
            Expr::IntLit { .. }
            | Expr::FloatLit { .. }
            | Expr::BoolLit { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. } => {}
        }
    }
}

/// A ghost initializer may only use literals, variables, operators,
/// parentheses and casts: nothing that could have an effect, read memory,
/// or call anything.
fn ghost_init_ok(p: &mut Prep<'_>, e: &Expr) {
    let ok = match e {
        Expr::IntLit { .. } | Expr::BoolLit { .. } | Expr::Ident { .. } => true,
        Expr::Unary { op, operand, .. } => {
            ghost_init_ok(p, operand);
            matches!(op, UnaryOp::Neg | UnaryOp::Not | UnaryOp::BitNot)
        }
        Expr::Binary { lhs, rhs, .. } => {
            ghost_init_ok(p, lhs);
            ghost_init_ok(p, rhs);
            true
        }
        Expr::Paren { inner, .. } | Expr::Cast { expr: inner, .. } => {
            ghost_init_ok(p, inner);
            true
        }
        _ => false,
    };
    if !ok {
        p.error(
            "a ghost initializer may only use literals, variables, operators and casts".to_string(),
            e.span(),
            "ghost code is erased from the C program, so it can't call functions or read memory",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pred(src: &str) -> Expr {
        let tokens = crate::lexer::strip_comments(crate::lexer::Lexer::new(src).collect());
        crate::parser::Parser::new(&tokens, src, "t")
            .parse_expr()
            .unwrap()
    }

    #[test]
    fn nonzero_recognises_the_usual_shapes() {
        for yes in [
            "self != 0",
            "0 != self",
            "self > 0",
            "self >= 1",
            "self < 0",
            "self <= -1",
            "0 < self",
            "self == 7",
            "(self > 0) && (self < 100)",
            "(self < 100) && (self > 2)",
        ] {
            assert!(implies_nonzero(&pred(yes)), "{}", yes);
        }
        for no in [
            "self >= 0",
            "self < 1",
            "self <= 0",
            "self != 1",
            "self > -1",
            "(self > 0) || (self < 0)",
            "self == 0",
            "self < 100",
        ] {
            assert!(!implies_nonzero(&pred(no)), "{}", no);
        }
    }
}
