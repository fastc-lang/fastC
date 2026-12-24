//! Where a program leaves the guarantees: `extern` (FFI) functions, the
//! fastC functions that call them (directly or through other functions),
//! and `unsafe` blocks (#178).
//!
//! The threat model lists FFI as the largest escape hatch: a foreign
//! function has no contract and no capability check, so a fastC function
//! that calls `fopen` can read files without taking `CapFsRead`. Reading
//! signatures and contracts alone, a reviewer can't see that. This module
//! computes, from the parsed file (before name resolution), what
//! `fastc explain`, `fastc review` and `caps.json` show about it:
//!
//! - every `extern` function the file declares, with its ABI and
//!   signature;
//! - per fastC function: its `unsafe` blocks, the extern functions it
//!   uses directly (a call, or its name taken as a value), and those it
//!   reaches through other fastC functions of the file.
//!
//! A name is resolved as `resolve` does for a path written inside module
//! `m::n`: `m::n::p`, then `m::p`, then `p`. A name that resolves to
//! nothing but whose last segment is the name of an extern function is
//! counted as a use of it: over-reporting an FFI use is the safe error.
//! The prelude is part of the trusted computing base and is not walked,
//! so calls into it count as calls to fastC code.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{Block, ElseBranch, Expr, File, FnDecl, ForInit, ForStep, Item, Stmt};

/// One `extern` function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternFn {
    /// `fopen`, or `m::fopen` inside a module.
    pub name: String,
    /// `"C"`.
    pub abi: String,
    /// `unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE)`.
    pub signature: String,
}

/// What one fastC function does outside the guarantees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FnTrust {
    /// Declared `unsafe fn`.
    pub is_unsafe: bool,
    /// Number of `unsafe { ... }` blocks in its body.
    pub unsafe_blocks: usize,
    /// Extern functions it calls (or takes as a value) itself, sorted.
    pub calls_extern: Vec<String>,
    /// Extern functions it reaches, directly or through other fastC
    /// functions of the file, sorted. A superset of `calls_extern`.
    pub reaches_extern: Vec<String>,
    /// fastC functions of the file with `unsafe` blocks that it reaches
    /// through calls (not itself), sorted.
    pub reaches_unsafe: Vec<String>,
    /// fastC functions of the file it calls (or names) directly, sorted.
    /// Not in the JSON outputs; the assumptions ledger (#183) reads it.
    pub calls: Vec<String>,
    /// Its `@verify(..)` level, if it declares one.
    pub verify: Option<crate::verify::VerifyLevel>,
    /// A `test` function (#190), which a build removes.
    pub is_test: bool,
    /// Calls to `peer::assume_valid` (RFC 0025): untrusted data used as
    /// trusted without a validator.
    pub assumed_valid: usize,
    /// Where untrusted data enters the function (RFC 0025), sorted: the
    /// prelude's `*_untrusted` readers and the extern functions declared
    /// to return `untrusted(T)` that it calls.
    pub untrusted_sources: Vec<String>,
}

impl FnTrust {
    /// Does the function leave safe fastC itself or through its callees?
    pub fn is_trusted_code(&self) -> bool {
        self.is_unsafe
            || self.unsafe_blocks > 0
            || !self.reaches_extern.is_empty()
            || !self.reaches_unsafe.is_empty()
    }
}

/// The whole file's surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustSurface {
    /// Every extern function, sorted by name.
    pub externs: Vec<ExternFn>,
    /// Every fastC function (`m::f`), including impl methods
    /// (`m::Type::method`).
    pub functions: BTreeMap<String, FnTrust>,
    /// Only collected for builds, before desugaring and prelude insertion.
    pub(crate) definitions: crate::provenance::Inventory,
}

impl TrustSurface {
    /// Compute the surface of a parsed file.
    pub fn from_file(file: &File) -> Self {
        Self::collect(file, false)
    }

    pub(crate) fn collect(file: &File, definitions: bool) -> Self {
        let mut c = Collect {
            definitions: definitions.then(crate::provenance::Inventory::new),
            ..Default::default()
        };
        c.items(&file.items, &mut Vec::new());
        let fn_names: BTreeSet<&str> = c.fns.iter().map(|f| f.name.as_str()).collect();
        let extern_names: BTreeSet<&str> = c.externs.iter().map(|e| e.name.as_str()).collect();
        let extern_last: BTreeMap<&str, Vec<&str>> =
            c.externs.iter().fold(BTreeMap::new(), |mut m, e| {
                m.entry(last(&e.name)).or_default().push(e.name.as_str());
                m
            });

        // Direct uses, resolved.
        let mut direct_ext: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut assumed: BTreeMap<String, usize> = BTreeMap::new();
        let mut sources: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for f in &c.fns {
            let ext = direct_ext.entry(f.name.clone()).or_default();
            let callees = calls.entry(f.name.clone()).or_default();
            for path in &f.uses {
                match resolve(&f.module, path, &fn_names, &extern_names) {
                    Some(Target::Fn(n)) => {
                        callees.insert(n);
                    }
                    Some(Target::Extern(n)) => {
                        if c.untrusted_externs.contains(&n) {
                            sources.entry(f.name.clone()).or_default().insert(n.clone());
                        }
                        ext.insert(n);
                    }
                    None => {
                        if let Some(names) = extern_last.get(last(path)) {
                            ext.extend(names.iter().map(|n| n.to_string()));
                        }
                        if last(path).ends_with("_untrusted") {
                            sources
                                .entry(f.name.clone())
                                .or_default()
                                .insert(path.clone());
                        }
                        // The prelude's escape hatch, however it is named
                        // (`peer::assume_valid`, or imported): counting a
                        // look-alike is the safe error.
                        if last(path) == "assume_valid" {
                            *assumed.entry(f.name.clone()).or_default() += 1;
                        }
                    }
                }
            }
        }

        // Transitive closure over the call graph (a fixpoint; recursion
        // terminates because the sets only grow).
        let unsafe_fns: BTreeSet<String> = c
            .fns
            .iter()
            .filter(|f| f.unsafe_blocks > 0 || f.is_unsafe)
            .map(|f| f.name.clone())
            .collect();
        let mut reach_ext = direct_ext.clone();
        let mut reach_unsafe: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        loop {
            let mut changed = false;
            for f in &c.fns {
                let mut ext = reach_ext[&f.name].clone();
                let mut uns = reach_unsafe.get(&f.name).cloned().unwrap_or_default();
                for g in &calls[&f.name] {
                    ext.extend(reach_ext[g].iter().cloned());
                    if unsafe_fns.contains(g) && *g != f.name {
                        uns.insert(g.clone());
                    }
                    if let Some(u) = reach_unsafe.get(g) {
                        uns.extend(u.iter().filter(|n| **n != f.name).cloned());
                    }
                }
                if ext != reach_ext[&f.name] {
                    reach_ext.insert(f.name.clone(), ext);
                    changed = true;
                }
                if Some(&uns) != reach_unsafe.get(&f.name) {
                    reach_unsafe.insert(f.name.clone(), uns);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let functions = c
            .fns
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    FnTrust {
                        is_unsafe: f.is_unsafe,
                        unsafe_blocks: f.unsafe_blocks,
                        calls_extern: direct_ext[&f.name].iter().cloned().collect(),
                        reaches_extern: reach_ext[&f.name].iter().cloned().collect(),
                        reaches_unsafe: reach_unsafe
                            .get(&f.name)
                            .map(|s| s.iter().cloned().collect())
                            .unwrap_or_default(),
                        calls: calls[&f.name]
                            .iter()
                            .filter(|g| **g != f.name)
                            .cloned()
                            .collect(),
                        verify: f.verify,
                        is_test: f.is_test,
                        assumed_valid: assumed.get(&f.name).copied().unwrap_or(0),
                        untrusted_sources: sources
                            .get(&f.name)
                            .map(|s| s.iter().cloned().collect())
                            .unwrap_or_default(),
                    },
                )
            })
            .collect();
        let mut externs = c.externs;
        externs.sort_by(|a, b| a.name.cmp(&b.name));
        externs.dedup_by(|a, b| a.name == b.name);
        TrustSurface {
            externs,
            functions,
            definitions: c.definitions.unwrap_or_default(),
        }
    }

    /// The entry for `name` (`m::f`), or an empty one.
    pub fn get(&self, name: &str) -> FnTrust {
        self.functions.get(name).cloned().unwrap_or_default()
    }

    /// The `externs` array of the JSON outputs.
    pub fn externs_json(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.externs
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "name": e.name,
                        "abi": e.abi,
                        "signature": e.signature,
                    })
                })
                .collect(),
        )
    }
}

impl FnTrust {
    /// The per-function JSON fields (`unsafe_blocks`, `calls_extern`,
    /// `reaches_extern`, `reaches_unsafe`).
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "unsafe_blocks": self.unsafe_blocks,
            "calls_extern": self.calls_extern,
            "reaches_extern": self.reaches_extern,
            "reaches_unsafe": self.reaches_unsafe,
        })
    }
}

enum Target {
    Fn(String),
    Extern(String),
}

fn last(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// Resolve `path`, written inside `module`, to a function or an extern.
fn resolve(
    module: &[String],
    path: &str,
    fns: &BTreeSet<&str>,
    externs: &BTreeSet<&str>,
) -> Option<Target> {
    for k in (0..=module.len()).rev() {
        let cand = if k == 0 {
            path.to_string()
        } else {
            format!("{}::{}", module[..k].join("::"), path)
        };
        if externs.contains(cand.as_str()) {
            return Some(Target::Extern(cand));
        }
        if fns.contains(cand.as_str()) {
            return Some(Target::Fn(cand));
        }
    }
    None
}

struct FnInfo {
    name: String,
    module: Vec<String>,
    is_unsafe: bool,
    unsafe_blocks: usize,
    /// Every path the body names (callees and values).
    uses: Vec<String>,
    verify: Option<crate::verify::VerifyLevel>,
    is_test: bool,
}

#[derive(Default)]
struct Collect {
    definitions: Option<crate::provenance::Inventory>,
    fns: Vec<FnInfo>,
    externs: Vec<ExternFn>,
    /// Extern functions declared to return `untrusted(T)` (RFC 0025).
    untrusted_externs: BTreeSet<String>,
}

impl Collect {
    fn items(&mut self, items: &[Item], path: &mut Vec<String>) {
        let q = |path: &[String], name: &str| {
            if path.is_empty() {
                name.to_string()
            } else {
                format!("{}::{}", path.join("::"), name)
            }
        };
        for item in items {
            match item {
                Item::Fn(f) => self.function(q(path, &f.name), path, f),
                Item::Impl(b) => {
                    for m in &b.methods {
                        self.function(q(path, &format!("{}::{}", b.target, m.name)), path, m);
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        self.items(body, path);
                        path.pop();
                    }
                }
                Item::Extern(e) => {
                    for it in &e.items {
                        if let crate::ast::ExternItem::Fn(p) = it {
                            let mut params: Vec<String> = p
                                .params
                                .iter()
                                .map(|x| {
                                    format!("{}: {}", x.name, crate::fmt::type_to_source(&x.ty))
                                })
                                .collect();
                            // A variadic C function (#181) keeps its `...`.
                            if p.variadic {
                                params.push("...".to_string());
                            }
                            let ret = match &p.return_type {
                                crate::ast::TypeExpr::Void => String::new(),
                                t => format!(" -> {}", crate::fmt::type_to_source(t)),
                            };
                            if crate::untrusted::contains(&p.return_type) {
                                self.untrusted_externs.insert(q(path, &p.name));
                            }
                            self.externs.push(ExternFn {
                                name: q(path, &p.name),
                                abi: e.abi.clone(),
                                signature: format!(
                                    "{}fn {}({}){}",
                                    if p.is_unsafe { "unsafe " } else { "" },
                                    p.name,
                                    params.join(", "),
                                    ret
                                ),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn function(&mut self, name: String, module: &[String], f: &FnDecl) {
        if let Some(defs) = &mut self.definitions
            && !f.is_test
        {
            defs.insert(name.clone(), crate::provenance::Definition::of(f));
        }
        let mut w = Walk::default();
        // A proof that elides unchanged modules (RFC 0015 phase 2): an
        // elided body's `unsafe` blocks and uses come from its record.
        let elision = crate::db::units::elision().filter(|e| e.proving());
        match elision
            .as_ref()
            .and_then(|e| e.get(f.span.start))
            .and_then(|e| e.prove.as_ref())
        {
            Some(p) => {
                w.unsafe_blocks = p.unsafe_blocks;
                w.uses = p.uses.clone();
            }
            None => {
                w.block(&f.body);
                if let Some(e) = &elision {
                    e.note_trust(f.span.start, w.unsafe_blocks, &w.uses);
                }
            }
        }
        self.fns.push(FnInfo {
            name,
            module: module.to_vec(),
            is_unsafe: f.is_unsafe,
            unsafe_blocks: w.unsafe_blocks,
            uses: w.uses,
            verify: f.verify,
            is_test: f.is_test,
        });
    }
}

/// Every statement and expression of a body (no `_` arms, so a new form
/// is a compile error rather than a missed FFI call).
#[derive(Default)]
struct Walk {
    unsafe_blocks: usize,
    uses: Vec<String>,
}

impl Walk {
    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { init, .. } | Stmt::GhostLet { init, .. } => self.expr(init),
            Stmt::Assign { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Stmt::Expr { expr, .. } | Stmt::Discard { expr, .. } => self.expr(expr),
            Stmt::Assert { cond, .. } => self.expr(cond),
            Stmt::Unsafe { body, .. } => {
                self.unsafe_blocks += 1;
                self.block(body);
            }
            Stmt::Block(b) | Stmt::Defer { body: b, .. } => self.block(b),
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                invariants.iter().for_each(|e| self.expr(e));
                decreases
                    .iter()
                    .flat_map(|d| d.exprs.iter())
                    .for_each(|e| self.expr(e));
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
                match init {
                    Some(ForInit::Let { init, .. }) => self.expr(init),
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.expr(lhs);
                        self.expr(rhs);
                    }
                    Some(ForInit::Call(e)) => self.expr(e),
                    None => {}
                }
                invariants.iter().for_each(|e| self.expr(e));
                decreases
                    .iter()
                    .flat_map(|d| d.exprs.iter())
                    .for_each(|e| self.expr(e));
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
                    c.stmts.iter().for_each(|s| self.stmt(s));
                }
                default.iter().flatten().for_each(|s| self.stmt(s));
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
                    Some(ElseBranch::ElseIf(s)) => self.stmt(s),
                    None => {}
                }
            }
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
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Ident { name, .. } => self.uses.push(name.clone()),
            Expr::Field { base, field, .. } => {
                // `m::f` can be a field chain over idents.
                if let Some(p) = path_of(base) {
                    self.uses.push(format!("{}::{}", p, field));
                }
                self.expr(base);
            }
            Expr::Call { callee, args, .. } => {
                self.expr(callee);
                args.iter().for_each(|a| self.expr(a));
            }
            Expr::IntFn { args, .. } => args.iter().for_each(|a| self.expr(a)),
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
            | Expr::Err { value: operand, .. } => self.expr(operand),
            Expr::StructLit { fields, .. } => fields.iter().for_each(|f| self.expr(&f.value)),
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
            | Expr::SizeOf { .. }
            | Expr::CStr { .. }
            | Expr::Bytes { .. }
            | Expr::None { .. }
            | Expr::Null { .. } => {}
        }
    }
}

fn path_of(e: &Expr) -> Option<String> {
    match e {
        Expr::Ident { name, .. } => Some(name.clone()),
        Expr::Field { base, field, .. } => path_of(base).map(|p| format!("{}::{}", p, field)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRAPPER: &str = r#"
opaque FILE;

mod cfile {
    extern "C" {
        unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE);
        unsafe fn fclose(f: rawm(FILE)) -> i32;
    }

    pub fn probe(_c: ref(CapFsRead)) -> i32 {
        unsafe {
            return fclose(fopen(cstr("/etc/hostname"), cstr("rb")));
        }
    }

    pub fn sneaky() -> i32 {
        return probe2();
    }

    fn probe2() -> i32 {
        unsafe {
            return fclose(fopen(cstr("/etc/hostname"), cstr("rb")));
        }
    }
}

fn pure_fn(x: i32) -> i32 {
    return x;
}

fn main() -> i32 {
    return cfile::sneaky();
}
"#;

    #[test]
    fn externs_and_their_callers_direct_and_transitive() {
        let file = crate::parse(WRAPPER, "w.fc").unwrap();
        let s = TrustSurface::from_file(&file);
        let names: Vec<&str> = s.externs.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["cfile::fclose", "cfile::fopen"]);
        assert_eq!(
            s.externs[1].signature,
            "unsafe fn fopen(path: raw(u8), mode: raw(u8)) -> rawm(FILE)"
        );
        let probe = s.get("cfile::probe");
        assert_eq!(probe.unsafe_blocks, 1);
        assert_eq!(probe.calls_extern, ["cfile::fclose", "cfile::fopen"]);
        // `sneaky` takes no capability and has no unsafe block, but it
        // reaches `fopen` through `probe2`.
        let sneaky = s.get("cfile::sneaky");
        assert_eq!(sneaky.unsafe_blocks, 0);
        assert!(sneaky.calls_extern.is_empty());
        assert_eq!(sneaky.reaches_extern, ["cfile::fclose", "cfile::fopen"]);
        assert_eq!(sneaky.reaches_unsafe, ["cfile::probe2"]);
        assert!(s.get("main").is_trusted_code());
        assert!(!s.get("pure_fn").is_trusted_code());
    }

    #[test]
    fn a_variadic_extern_keeps_its_dots() {
        let src = "extern \"C\" { fn printf(fmt: raw(u8), ...) -> i32; }\n\
                   fn hello() -> i32 { unsafe { return printf(cstr(\"hi\\n\")); } }\n";
        let file = crate::parse(src, "v.fc").unwrap();
        let s = TrustSurface::from_file(&file);
        assert_eq!(
            s.externs[0].signature,
            "fn printf(fmt: raw(u8), ...) -> i32"
        );
        assert_eq!(s.get("hello").calls_extern, ["printf"]);
    }

    #[test]
    fn an_extern_taken_as_a_value_counts() {
        let src = "extern \"C\" { fn getpid() -> i32; }\n\
                   fn f() -> fn() -> i32 { return getpid; }\n";
        let file = crate::parse(src, "v.fc").unwrap();
        let s = TrustSurface::from_file(&file);
        assert_eq!(s.get("f").calls_extern, ["getpid"]);
    }

    #[test]
    fn recursion_terminates() {
        let src = "extern \"C\" { fn getpid() -> i32; }\n\
                   fn a(n: i32) -> i32 { if (n > 0) { return b(n - 1); } return 0; }\n\
                   fn b(n: i32) -> i32 { if (n > 0) { return a(n - 1); } unsafe { return getpid(); } }\n";
        let file = crate::parse(src, "r.fc").unwrap();
        let s = TrustSurface::from_file(&file);
        assert_eq!(s.get("a").reaches_extern, ["getpid"]);
        assert_eq!(s.get("a").reaches_unsafe, ["b"]);
        assert!(s.get("b").reaches_unsafe.is_empty());
    }
}
