//! The Pancake backend (since 1.6, #234 milestone M0).
//!
//! fastC's verified core is compiled to [Pancake], whose compiler is the
//! lower half of the CakeML compiler, proven correct in HOL4 down to
//! machine code for x86-64, AArch64, RISC-V64 and ARMv7. For a program in
//! the fragment, gcc and clang leave the trusted base: what remains is
//! this lowering (tested differentially against the C backend, to be
//! proven in M2), the Pancake routines for division and 16-bit access
//! ([`routines`]), the C stubs of the FFI boundary, and the Pancake
//! compiler's own trusted base.
//!
//! The backend lowers from VIR, not the AST, so the formal semantics
//! (`docs/vir.md`, `formal/`) and the backend share one IR. A function is
//! compiled only when it is inside the fragment ([`fragment`]) *and* VIR
//! models it exactly: no abstracted condition, no unknown value, no check
//! VIR can't state. Otherwise the build fails with an [`Unsupported`]
//! naming the construct.
//!
//! Semantics: every function runs with the checks fastC's C has at `V1`
//! (every overflow, division, shift and contract check kept). Checks the
//! C removes at `V2`/`V3` are proven never to fire, so the observable
//! behaviour is the same at every level except `V0`, where the C checks
//! no contracts; a `V0` function with contracts is refused.
//!
//! [Pancake]: https://github.com/CakeML/cakeml/tree/master/pancake

pub mod fragment;
pub mod proven;
pub mod routines;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use crate::ast::{FnDecl, Span, TypeExpr};
use crate::verify::VerifyLevel;
use crate::vir::{
    ArithOp, BitOp, CheckGoal, CmpOp, Expr, Function, IntTy, Loop, SiteKind, Stmt, Ty, Var,
};

/// Why a program is not in the fragment the Pancake backend compiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    /// The function (mangled name, `mod__fn`).
    pub function: String,
    /// The construct, as a phrase: "a slice parameter `s`", "`switch`".
    pub construct: String,
    /// Where it is, when known.
    pub span: Option<Span>,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the Pancake backend does not support {} (in `{}`)",
            self.construct,
            self.function.replace("__", "::")
        )
    }
}

/// A function of the program, as the backend sees it.
pub struct Input<'a> {
    pub decl: &'a FnDecl,
    pub vir: &'a Function,
    /// The function's verification level (the build's, raised by
    /// `@verify`).
    pub level: VerifyLevel,
}

/// The backend's output for one program.
#[derive(Debug, Clone)]
pub struct Output {
    /// The Pancake source (`.pnk`), for the `pancake` compiler.
    pub pancake: String,
    /// The C side of the FFI boundary: stubs and the entry point. It
    /// includes `fastc_runtime.h`.
    pub ffi_c: String,
    /// The fastC functions compiled (mangled), in source order.
    pub functions: Vec<String>,
    /// Those inside the translation proven in HOL4 (`formal-hol4/pancake`,
    /// #234 M2b, calls between them included; see [`proven`]).
    pub proven: Vec<String>,
}

/// An FFI call the fragment's I/O builtins lower to: the prelude
/// function (mangled), the FFI name, and whether it reads a word back.
const BUILTINS: &[(&str, &str, bool)] = &[
    ("io__print_int", "fc_print_i32", false),
    ("io__print_i64", "fc_print_i64", false),
    ("io__put_char", "fc_putchar", false),
    ("io__read_int", "fc_read_i32", true),
    ("io__read_i64", "fc_read_i64", true),
];

fn builtin(callee: &str) -> Option<(&'static str, bool)> {
    BUILTINS
        .iter()
        .find(|(n, _, _)| *n == callee)
        .map(|(_, ffi, reads)| (*ffi, *reads))
}

/// The mangled key of a VIR callee (`io::print_int` -> `io__print_int`).
fn key(callee: &str) -> String {
    callee.replace("::", "__")
}

/// Lower the program whose functions are `fns` (by mangled name; `order`
/// is source order) to Pancake. Only the functions `main` reaches are
/// compiled, and each must be in the fragment.
pub fn lower(fns: &HashMap<String, Input<'_>>, order: &[String]) -> Result<Output, Unsupported> {
    let main = fns.get("main").ok_or_else(|| Unsupported {
        function: "main".into(),
        construct: "a program without `main`".into(),
        span: None,
    })?;
    if !main.decl.params.is_empty() {
        return Err(Unsupported {
            function: "main".into(),
            construct: "`main` with parameters".into(),
            span: Some(main.decl.span.clone()),
        });
    }
    let main_void = main.decl.return_type == TypeExpr::Void;
    if !main_void && main.decl.return_type != TypeExpr::Primitive(crate::ast::PrimitiveType::I32) {
        return Err(Unsupported {
            function: "main".into(),
            construct: "a `main` that returns neither `i32` nor `void`".into(),
            span: Some(main.decl.span.clone()),
        });
    }

    // The functions `main` reaches, each checked.
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut work = vec!["main".to_string()];
    while let Some(name) = work.pop() {
        if !reached.insert(name.clone()) {
            continue;
        }
        let input = &fns[&name];
        check(&name, input)?;
        let body = input.vir.body.as_ref().expect("checked");
        let mut calls = Vec::new();
        callees(body, &mut calls);
        for (callee, span) in calls {
            let k = key(&callee);
            if fns.contains_key(&k) {
                work.push(k);
            } else if builtin(&k).is_none() {
                return Err(Unsupported {
                    function: name.clone(),
                    construct: format!(
                        "a call to `{}` (only fastC functions in the fragment and \
                         io::print_int, io::print_i64, io::put_char, io::read_int and \
                         io::read_i64 are)",
                        callee
                    ),
                    span: Some(span),
                });
            }
        }
    }

    let mut prog = Prog::default();
    let mut functions = Vec::new();
    let mut proven = Vec::new();
    let mut text = String::new();
    let cover = proven::covered_all(
        &reached
            .iter()
            .map(|n| (n.clone(), fns[n].vir))
            .collect::<HashMap<_, _>>(),
    );
    for name in order.iter().filter(|n| reached.contains(*n)) {
        let input = &fns[name];
        let covered = &cover[name];
        let _ = match covered {
            Ok(()) => writeln!(
                text,
                "// Proven translation (formal-hol4/pancake, compile_fun_correct): yes"
            ),
            Err(why) => writeln!(
                text,
                "// Proven translation (formal-hol4/pancake): no, {}",
                why
            ),
        };
        if covered.is_ok() {
            proven.push(name.clone());
        }
        text.push_str(&FnEmit::new(&mut prog, name, input).emit());
        text.push('\n');
        functions.push(name.clone());
    }

    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by fastc {} (Pancake backend). The fastC to Pancake lowering is\n\
         // tested. For the functions marked below, a HOL4 transcription of it is\n\
         // proven to keep VIR's meaning, traps and calls between them included\n\
         // (#234 M2b); the entry point and the rest are not proven yet. See\n\
         // docs/backends.md.\n",
        crate::VERSION
    );
    // The entry point: run `main`, then exit with its value.
    out.push_str("fun main() {\n  st @base, 0;\n  var 1 r = 0;\n");
    if main_void {
        out.push_str("  f_main();\n");
    } else {
        out.push_str("  r = f_main();\n");
    }
    out.push_str("  st @base, r;\n  @fc_exit(0, 0, @base, 8);\n  return 0;\n}\n\n");
    out.push_str(&text);
    for r in &prog.routines {
        out.push_str(match r {
            Routine::UDivMod => routines::UDIVMOD,
            Routine::SDivMod => routines::SDIVMOD,
            Routine::SMul64 => routines::SMUL64,
        });
        out.push('\n');
    }
    Ok(Output {
        pancake: out,
        ffi_c: routines::ffi_c(&prog.contracts),
        functions,
        proven,
    })
}

/// Every call in `body`, with its site.
fn callees(body: &[Stmt], out: &mut Vec<(String, Span)>) {
    for s in body {
        match s {
            Stmt::Call { callee, site, .. } => out.push((callee.clone(), site.clone())),
            Stmt::If { then_, else_, .. } => {
                callees(then_, out);
                callees(else_, out);
            }
            Stmt::Loop(l) => {
                callees(&l.body, out);
                callees(&l.step, out);
            }
            _ => {}
        }
    }
}

/// Is `f` (whose VIR is `input.vir`) one the backend compiles exactly?
fn check(name: &str, input: &Input<'_>) -> Result<(), Unsupported> {
    fragment::check_fn(input.decl, name)?;
    let f = input.vir;
    let fail = |construct: String, span: Option<Span>| Unsupported {
        function: name.to_string(),
        construct,
        span,
    };
    let body = f.body.as_ref().map_err(|why| {
        fail(
            format!("a body the verification IR does not model ({})", why),
            Some(input.decl.span.clone()),
        )
    })?;
    if let Some(why) = &f.abstracted {
        return Err(fail(
            format!("a branch condition the verification IR abstracts ({})", why),
            Some(input.decl.span.clone()),
        ));
    }
    if f.params.len() != input.decl.params.len() {
        return Err(fail(
            "a parameter the verification IR does not model".into(),
            Some(input.decl.span.clone()),
        ));
    }
    for (kind, clauses) in [("@requires", &f.requires), ("@ensures", &f.ensures)] {
        for c in clauses.iter() {
            if let Err(why) = c {
                return Err(fail(
                    format!(
                        "a {} clause the verification IR does not model ({})",
                        kind, why
                    ),
                    Some(input.decl.span.clone()),
                ));
            }
        }
    }
    let contracts = !f.requires.is_empty() || !f.ensures.is_empty() || has_specs(body);
    if !input.level.checks_contracts() && contracts {
        return Err(fail(
            "contracts in a V0 function (the backend checks every contract, as V1 does)".into(),
            Some(input.decl.span.clone()),
        ));
    }
    check_stmts(body, &fail)
}

/// Does `body` have an `@assert`, a refinement flow or an `@invariant`?
fn has_specs(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Assert { .. } => true,
        Stmt::If { then_, else_, .. } => has_specs(then_) || has_specs(else_),
        Stmt::Loop(l) => !l.invariants.is_empty() || has_specs(&l.body) || has_specs(&l.step),
        _ => false,
    })
}

fn check_stmts(
    body: &[Stmt],
    fail: &dyn Fn(String, Option<Span>) -> Unsupported,
) -> Result<(), Unsupported> {
    for s in body {
        match s {
            Stmt::Check { site, goal } => match goal {
                CheckGoal::Op(_) => {}
                CheckGoal::InRange { .. } => {
                    return Err(fail("an index".into(), Some(site.span.clone())));
                }
                CheckGoal::SubRange { .. } => {
                    return Err(fail("a sub-slice".into(), Some(site.span.clone())));
                }
                CheckGoal::Unproven(why) => {
                    let what = match site.kind {
                        SiteKind::Opaque => "code the verification IR leaves out",
                        SiteKind::Assert => "an @assert the verification IR can't state",
                        SiteKind::Flow => "a refinement the verification IR can't state",
                        _ => "a check the verification IR can't state",
                    };
                    return Err(fail(format!("{} ({})", what, why), Some(site.span.clone())));
                }
            },
            Stmt::Call {
                callee, args, site, ..
            } => {
                if callee.starts_with('<') {
                    return Err(fail(
                        format!("a value the verification IR leaves unknown ({})", callee),
                        Some(site.clone()),
                    ));
                }
                if args.iter().any(Option::is_none) {
                    return Err(fail(
                        "a call argument the verification IR does not model".into(),
                        Some(site.clone()),
                    ));
                }
            }
            Stmt::If { then_, else_, .. } => {
                check_stmts(then_, fail)?;
                check_stmts(else_, fail)?;
            }
            Stmt::Loop(l) => {
                for (span, inv) in &l.invariants {
                    if let Err(why) = inv {
                        return Err(fail(
                            format!("an @invariant the verification IR does not model ({})", why),
                            Some(span.clone()),
                        ));
                    }
                }
                check_stmts(&l.body, fail)?;
                check_stmts(&l.step, fail)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// A Pancake routine the program needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Routine {
    UDivMod,
    SDivMod,
    SMul64,
}

/// Program-wide state: routines used, and contract messages.
#[derive(Default)]
struct Prog {
    routines: BTreeSet<Routine>,
    contracts: Vec<String>,
}

/// How `break` / `continue` leave the loop being lowered.
#[derive(Clone)]
enum LoopMode {
    /// Pancake's own `break` / `continue`.
    Direct,
    /// The body runs inside an inner `while (1) { ...; break; }`, so that
    /// `continue` (an inner `break`) reaches the step: `break` sets the
    /// flag first.
    Wrapped { flag: String },
}

/// Lowering state for one function.
struct FnEmit<'a, 'p> {
    prog: &'p mut Prog,
    name: &'a str,
    f: &'a Function,
    checks_contracts: bool,
    /// Ghost code the C keeps (when a check reads a ghost variable).
    keep_ghosts: bool,
    lines: Vec<(usize, String)>,
    depth: usize,
    /// VIR variable -> Pancake name.
    vars: HashMap<String, String>,
    used: HashSet<String>,
    /// Locals and temporaries to declare at the top: name, shape.
    decls: Vec<(String, &'static str)>,
    next: usize,
    loops: Vec<LoopMode>,
}

/// A Pancake name for VIR symbol `s`: `[A-Za-z0-9_]` only.
fn ident(prefix: &str, s: &str) -> String {
    let mut out = String::from(prefix);
    for c in s.chars() {
        out.push(if c.is_ascii_alphanumeric() { c } else { '_' });
    }
    out
}

impl<'a, 'p> FnEmit<'a, 'p> {
    fn new(prog: &'p mut Prog, name: &'a str, input: &'a Input<'a>) -> Self {
        let f = input.vir;
        let body = f.body.as_ref().expect("checked");
        let mut ghosts = HashSet::new();
        ghost_vars(body, &mut ghosts);
        let keep_ghosts = !ghosts.is_empty() && specs_read(body, &ghosts);
        FnEmit {
            prog,
            name,
            f,
            checks_contracts: input.level.checks_contracts(),
            keep_ghosts,
            lines: Vec::new(),
            depth: 1,
            vars: HashMap::new(),
            used: HashSet::new(),
            decls: Vec::new(),
            next: 0,
            loops: Vec::new(),
        }
    }

    fn line(&mut self, s: impl Into<String>) {
        self.lines.push((self.depth, s.into()));
    }

    /// A fresh name, unique in the function.
    fn unique(&mut self, base: String) -> String {
        let mut n = base.clone();
        let mut k = 1;
        while self.used.contains(&n) {
            n = format!("{}_{}", base, k);
            k += 1;
        }
        self.used.insert(n.clone());
        n
    }

    /// A new word temporary.
    fn temp(&mut self) -> String {
        self.next += 1;
        let n = self.unique(format!("t{}", self.next));
        self.decls.push((n.clone(), "1"));
        n
    }

    /// A new `{1,1}` temporary (a division's quotient and remainder).
    fn pair(&mut self) -> String {
        self.next += 1;
        let n = self.unique(format!("d{}", self.next));
        self.decls.push((n.clone(), "{1,1}"));
        n
    }

    /// The Pancake name of VIR variable `v`, declared on first use.
    fn var(&mut self, v: &Var) -> String {
        if let Some(n) = self.vars.get(&v.name) {
            return n.clone();
        }
        let n = self.unique(ident("v_", &v.name));
        self.decls.push((n.clone(), "1"));
        self.vars.insert(v.name.clone(), n.clone());
        n
    }

    fn emit(mut self) -> String {
        let f = self.f;
        let mut params = Vec::new();
        for p in &f.params {
            let n = self.unique(ident("v_", &p.var.name));
            self.vars.insert(p.var.name.clone(), n.clone());
            params.push(format!("1 {}", n));
        }
        // `@requires`, checked on entry in order (the body's leading
        // `Assume`s restate them).
        if self.checks_contracts {
            for (i, r) in f.requires.iter().enumerate() {
                let r = r.as_ref().expect("checked");
                let msg = format!("@requires[{}] in {}", i, self.display_name());
                self.contract(r, msg);
            }
        }
        let body = f.body.as_ref().expect("checked");
        self.stmts(body);
        if !ends_in_return(body) {
            if f.returns_value {
                // Falling off the end of a function that returns a value
                // is not a valid execution; the checker forbids it.
                self.trap();
            }
            self.line("return 0;");
        }

        let mut out = String::new();
        let _ = writeln!(
            out,
            "// fastC `{}`\nfun 1 f_{}({}) {{",
            self.display_name(),
            self.name,
            params.join(", ")
        );
        for (n, shape) in &self.decls {
            let init = if *shape == "1" { "0" } else { "<0, 0>" };
            let _ = writeln!(out, "  var {} {} = {};", shape, n, init);
        }
        for (d, l) in &self.lines {
            let _ = writeln!(out, "{}{}", "  ".repeat(*d), l);
        }
        out.push_str("}\n");
        out
    }

    fn display_name(&self) -> String {
        self.name.replace("__", "::")
    }

    fn trap(&mut self) {
        self.line("@fc_trap(0, 0, 0, 0);");
    }

    /// `if (cond) { trap }`.
    fn trap_if(&mut self, cond: String) {
        self.line(format!("if {} {{", cond));
        self.depth += 1;
        self.trap();
        self.depth -= 1;
        self.line("}");
    }

    /// Check contract `e` (fail with `msg` unless it holds).
    fn contract(&mut self, e: &Expr, msg: String) {
        let c = self.expr(e);
        let k = self.prog.contracts.len();
        self.prog
            .contracts
            .push(format!("{} (Pancake backend)", msg));
        self.line(format!("if ({} == 0) {{", c));
        self.depth += 1;
        self.line(format!("st @base, {};", k));
        self.line("@fc_contract(0, 0, @base, 8);");
        self.depth -= 1;
        self.line("}");
    }

    fn stmts(&mut self, body: &[Stmt]) {
        for s in body {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Assign { var, value } => {
                let v = self.expr(value);
                let n = self.var(var);
                self.line(format!("{} = {};", n, v));
            }
            Stmt::Ghost { var, value } => {
                if self.keep_ghosts {
                    let v = self.expr(value);
                    let n = self.var(var);
                    self.line(format!("{} = {};", n, v));
                }
            }
            Stmt::Eval(e) => {
                let _ = self.expr(e);
            }
            // Facts: a `@requires` (checked on entry), a refined
            // parameter (checked by the caller), a callee's `@ensures`
            // (checked at its `return`).
            Stmt::Assume(_) => {}
            Stmt::Assert { site, cond } => {
                let what = match site.kind {
                    SiteKind::Assert => "@assert",
                    _ => "refinement",
                };
                let msg = format!("{} at byte {}", what, site.span.start);
                self.contract(cond, msg);
            }
            // The operation after it checks itself.
            Stmt::Check { .. } => {}
            Stmt::If { cond, then_, else_ } => {
                let c = self.expr(cond);
                self.line(format!("if {} {{", paren(&c)));
                self.depth += 1;
                self.stmts(then_);
                self.depth -= 1;
                if else_.is_empty() {
                    self.line("}");
                } else {
                    self.line("} else {");
                    self.depth += 1;
                    self.stmts(else_);
                    self.depth -= 1;
                    self.line("}");
                }
            }
            Stmt::Call {
                callee, args, dest, ..
            } => self.call(callee, args, dest.as_ref()),
            Stmt::Return(v) => self.ret(v.as_ref()),
            Stmt::Loop(l) => self.lp(l),
            Stmt::Break => match self.loops.last().cloned() {
                Some(LoopMode::Wrapped { flag }) => {
                    self.line(format!("{} = 1;", flag));
                    self.line("break;");
                }
                _ => self.line("break;"),
            },
            Stmt::Continue => match self.loops.last() {
                Some(LoopMode::Wrapped { .. }) => self.line("break;"),
                _ => self.line("continue;"),
            },
        }
    }

    fn call(&mut self, callee: &str, args: &[Option<Expr>], dest: Option<&Var>) {
        let vals: Vec<String> = args
            .iter()
            .map(|a| {
                let e = self.expr(a.as_ref().expect("checked"));
                self.atom(e)
            })
            .collect();
        let k = key(callee);
        if let Some((ffi, reads)) = builtin(&k) {
            if let Some(v) = vals.first() {
                self.line(format!("st @base, {};", v));
            }
            self.line(format!("@{}(0, 0, @base, 8);", ffi));
            if reads && let Some(d) = dest {
                let n = self.var(d);
                self.line(format!("{} = lds 1 @base;", n));
            }
            return;
        }
        let call = format!("f_{}({})", k, vals.join(", "));
        match dest {
            Some(d) => {
                let n = self.var(d);
                self.line(format!("{} = {};", n, call));
            }
            None => self.line(format!("{};", call)),
        }
    }

    fn ret(&mut self, v: Option<&Expr>) {
        let value = v.map(|e| {
            let x = self.expr(e);
            self.atom(x)
        });
        if self.checks_contracts && !self.f.ensures.is_empty() {
            if let (Some(r), Some(x)) = (&self.f.result, &value) {
                // `result` in the clauses is the value being returned.
                let n = self.var(r);
                self.line(format!("{} = {};", n, x));
            }
            for (i, ens) in self.f.ensures.iter().enumerate() {
                let ens = ens.as_ref().expect("checked");
                let msg = format!("@ensures[{}] in {}", i, self.display_name());
                self.contract(ens, msg);
            }
        }
        self.line(format!("return {};", value.unwrap_or_else(|| "0".into())));
    }

    fn lp(&mut self, l: &Loop) {
        let wrapped = !l.step.is_empty() && continues(&l.body);
        let mode = if wrapped {
            LoopMode::Wrapped { flag: self.temp() }
        } else {
            LoopMode::Direct
        };
        self.line("while (1) {");
        self.depth += 1;
        // At the head of every iteration: the invariants (in order), then
        // the condition.
        if self.checks_contracts {
            for (span, inv) in &l.invariants {
                let inv = inv.as_ref().expect("checked");
                self.contract(inv, format!("@invariant at byte {}", span.start));
            }
        }
        let c = self.expr(&l.cond);
        self.line(format!("if ({} == 0) {{", c));
        self.line_in("break;");
        self.line("}");
        self.loops.push(mode.clone());
        match &mode {
            LoopMode::Direct => self.stmts(&l.body),
            LoopMode::Wrapped { flag } => {
                self.line(format!("{} = 0;", flag));
                self.line("while (1) {");
                self.depth += 1;
                self.stmts(&l.body);
                self.line("break;");
                self.depth -= 1;
                self.line("}");
                self.line(format!("if ({} == 1) {{", flag));
                self.line_in("break;");
                self.line("}");
            }
        }
        self.loops.pop();
        // The step runs in the loop's own context: a `continue` or `break`
        // there is not the body's (VIR's steps have neither).
        self.loops.push(LoopMode::Direct);
        self.stmts(&l.step);
        self.loops.pop();
        self.depth -= 1;
        self.line("}");
    }

    /// One line, one level deeper.
    fn line_in(&mut self, s: &str) {
        self.depth += 1;
        self.line(s);
        self.depth -= 1;
    }

    /// `e` as something cheap to repeat: a name or a literal, else a
    /// temporary holding it.
    fn atom(&mut self, e: String) -> String {
        if is_atom(&e) {
            return e;
        }
        let t = self.temp();
        self.line(format!("{} = {};", t, e));
        t
    }

    /// Lower `e`: emit the statements its checks need, and return a
    /// Pancake expression for its value that can't fail.
    fn expr(&mut self, e: &Expr) -> String {
        match e {
            // Element reads/writes and quantifiers come from slices, arrays
            // and contract quantifiers, which `fragment::check` refuses before
            // lowering (non-scalar types; an unsupported expression kind).
            // So do calls inlined into a contract (RFC 0023): the fragment
            // refuses a call in a clause.
            Expr::Select { .. }
            | Expr::Store { .. }
            | Expr::Quant { .. }
            | Expr::Let { .. }
            | Expr::Ite { .. }
            | Expr::Guard { .. } => unreachable!(
                "pancake: slice elements, quantifiers and calls in contracts are outside \
                 the verified core and are rejected by fragment::check"
            ),
            // Floats (RFC 0020) are outside the verified core: Pancake has
            // no floating-point operations, and `fragment::check` refuses
            // float types, literals and builtins before lowering.
            Expr::Float(..)
            | Expr::FNeg(..)
            | Expr::FArith(..)
            | Expr::FCast(..)
            | Expr::FTest(..)
            | Expr::Bits(..)
            | Expr::FromBits(..) => unreachable!(
                "pancake: floats are outside the verified core and are rejected by \
                 fragment::check"
            ),
            Expr::Bool(b) => (if *b { "1" } else { "0" }).into(),
            Expr::Int(v, _) => v.to_string(),
            Expr::Var(v) => self.var(v),
            Expr::Not(a) => {
                let a = self.expr(a);
                format!("({} ^ 1)", a)
            }
            Expr::Neg(a, t) => {
                let a = self.expr(a);
                let a = self.atom(a);
                if t.signed {
                    self.trap_if(format!("({} == {})", a, t.min()));
                    format!("(0 - {})", a)
                } else {
                    // `0 - x` traps unless `x` is 0 (RFC 0033).
                    self.trap_if(format!("({} != 0)", a));
                    "0".into()
                }
            }
            Expr::Arith(op, a, b, t) => self.arith(*op, a, b, *t),
            // Wrapping unsigned `+ - *` (RFC 0033): the word operation,
            // masked to the type's width, on atoms a pure expression
            // (`compile_pure` of `EWrap`, formal-hol4/pancake).
            Expr::Wrap(op, a, b, t) => {
                let x = self.expr(a);
                let x = self.atom(x);
                let y = self.expr(b);
                let y = self.atom(y);
                let o = match op {
                    ArithOp::Add => "+",
                    ArithOp::Sub => "-",
                    _ => "*",
                };
                mask(format!("({} {} {})", x, o, y), *t)
            }
            Expr::Cmp(op, a, b) => {
                let signed = matches!(a.ty(), Ty::Int(t) if t.signed);
                let x = self.expr(a);
                let y = self.expr(b);
                let o = match (op, signed) {
                    (CmpOp::Eq, _) => "==",
                    (CmpOp::Ne, _) => "!=",
                    (CmpOp::Lt, true) => "<",
                    (CmpOp::Le, true) => "<=",
                    (CmpOp::Gt, true) => ">",
                    (CmpOp::Ge, true) => ">=",
                    (CmpOp::Lt, false) => "<+",
                    (CmpOp::Le, false) => "<=+",
                    (CmpOp::Gt, false) => ">+",
                    (CmpOp::Ge, false) => ">=+",
                };
                format!("({} {} {})", x, o, y)
            }
            Expr::And(a, b) => self.short(a, b, true),
            Expr::Or(a, b) => self.short(a, b, false),
            // `bit_cast` between one width: the canonical word of the same
            // bits, which is what `cast` makes of it.
            Expr::Cast(a, from, to) | Expr::BitCast(a, from, to) => {
                let x = self.expr(a);
                cast(x, *from, *to)
            }
            Expr::Bit(op, a, b, t) => self.bit(*op, a, b, *t),
            Expr::BitNot(a, t) => {
                let x = self.expr(a);
                if t.signed || t.bits == 64 {
                    format!("({} ^ -1)", x)
                } else {
                    format!("({} ^ {})", x, t.max())
                }
            }
        }
    }

    /// `a && b` (`and`) or `a || b`: `b` runs only when `a` doesn't
    /// decide, so its checks go under an `if`.
    fn short(&mut self, a: &Expr, b: &Expr, and: bool) -> String {
        let x = self.expr(a);
        let mark = self.lines.len();
        let y = self.expr(b);
        if self.lines.len() == mark {
            // `b` can't fail: evaluate both.
            return format!("({} {} {})", x, if and { "&" } else { "|" }, y);
        }
        let b_lines = self.lines.split_off(mark);
        let t = self.temp();
        self.line(format!("{} = {};", t, if and { 0 } else { 1 }));
        self.line(format!("if ({} == {}) {{", x, if and { 1 } else { 0 }));
        for (d, l) in b_lines {
            self.lines.push((d + 1, l));
        }
        self.line_in(&format!("{} = {};", t, y));
        self.line("}");
        t
    }

    fn arith(&mut self, op: ArithOp, a: &Expr, b: &Expr, t: IntTy) -> String {
        let x = self.expr(a);
        let x = self.atom(x);
        let y = self.expr(b);
        let y = self.atom(y);
        match op {
            // Unsigned `+ - *` trap when the exact result doesn't fit
            // (RFC 0033). Below 64 bits the sum or product of two
            // operands is exact in a word (an unsigned product of two
            // 32-bit values is below 2^64): compare it, unsigned, with the
            // maximum. At 64 bits a sum carries out iff it is below an
            // operand, and a product overflows iff dividing it back by a
            // nonzero operand doesn't give the other.
            ArithOp::Sub if !t.signed => {
                self.trap_if(format!("({} <+ {})", x, y));
                format!("({} - {})", x, y)
            }
            ArithOp::Add | ArithOp::Mul if !t.signed => {
                let o = if op == ArithOp::Add { "+" } else { "*" };
                let r = self.temp();
                self.line(format!("{} = ({} {} {});", r, x, o, y));
                if t.bits < 64 {
                    self.trap_if(format!("({} >+ {})", r, t.max()));
                } else if op == ArithOp::Add {
                    self.trap_if(format!("({} <+ {})", r, x));
                } else {
                    self.prog.routines.insert(Routine::UDivMod);
                    let d = self.pair();
                    self.line(format!("if ({} != 0) {{", x));
                    self.depth += 1;
                    self.line(format!("{} = fc_udivmod({}, {});", d, r, x));
                    self.trap_if(format!("({}.0 != {})", d, y));
                    self.depth -= 1;
                    self.line("}");
                }
                r
            }
            ArithOp::Add | ArithOp::Sub => {
                let o = if op == ArithOp::Add { "+" } else { "-" };
                let r = self.temp();
                self.line(format!("{} = ({} {} {});", r, x, o, y));
                if t.bits < 64 {
                    // Exact in 64 bits: compare with the type's range.
                    self.range_trap(&r, t);
                } else if op == ArithOp::Add {
                    // Overflow iff both operands' signs differ from the
                    // result's.
                    self.trap_if(format!("((({} ^ {}) & ({} ^ {})) < 0)", x, r, y, r));
                } else {
                    self.trap_if(format!("((({} ^ {}) & ({} ^ {})) < 0)", x, y, x, r));
                }
                r
            }
            ArithOp::Mul => {
                let r = self.temp();
                if t.bits <= 32 {
                    self.line(format!("{} = ({} * {});", r, x, y));
                    self.range_trap(&r, t);
                } else {
                    self.prog.routines.insert(Routine::SMul64);
                    self.line(format!("{} = fc_smul64({}, {});", r, x, y));
                }
                r
            }
            ArithOp::Div | ArithOp::Rem => {
                if let Some(k) = const_value(b).and_then(power_of_two) {
                    return div_pow2(op, &x, k, t);
                }
                self.trap_if(format!("({} == 0)", y));
                let d = self.pair();
                if t.signed {
                    self.trap_if(format!("(({} == {}) & ({} == -1))", x, t.min(), y));
                    self.prog.routines.insert(Routine::SDivMod);
                    self.prog.routines.insert(Routine::UDivMod);
                    self.line(format!("{} = fc_sdivmod({}, {});", d, x, y));
                } else {
                    self.prog.routines.insert(Routine::UDivMod);
                    self.line(format!("{} = fc_udivmod({}, {});", d, x, y));
                }
                format!("{}.{}", d, if op == ArithOp::Div { 0 } else { 1 })
            }
        }
    }

    /// Trap unless `r` (a word holding an exact result) fits `t`.
    fn range_trap(&mut self, r: &str, t: IntTy) {
        self.trap_if(format!("(({} < {}) | ({} > {}))", r, t.min(), r, t.max()));
    }

    fn bit(&mut self, op: BitOp, a: &Expr, b: &Expr, t: IntTy) -> String {
        let x = self.expr(a);
        let y = self.expr(b);
        match op {
            BitOp::And => format!("({} & {})", x, y),
            BitOp::Or => format!("({} | {})", x, y),
            BitOp::Xor => format!("({} ^ {})", x, y),
            BitOp::Shl | BitOp::Shr => {
                let x = self.atom(x);
                let y = self.atom(y);
                // The count, unsigned: a negative one is huge.
                self.trap_if(format!("({} >=+ {})", y, t.bits));
                match (op, t.signed) {
                    (BitOp::Shr, true) => format!("({} >> {})", x, y),
                    (BitOp::Shr, false) => format!("({} >>> {})", x, y),
                    (_, false) => mask(format!("({} << {})", x, y), t),
                    (_, true) => {
                        // `x * 2^y` fits iff `x` is within `MAX >> y`.
                        let m = self.temp();
                        self.line(format!("{} = ({} >> {});", m, t.max(), y));
                        self.trap_if(format!("(({} > {}) | ({} < ((0 - {}) - 1)))", x, m, x, m));
                        format!("({} << {})", x, y)
                    }
                }
            }
        }
    }
}

/// The value of `e` when it is a constant (a literal, or a cast of one).
fn const_value(e: &Expr) -> Option<i128> {
    match e {
        Expr::Int(v, _) => Some(*v),
        Expr::Cast(a, _, to) | Expr::BitCast(a, _, to) => {
            let v = const_value(a)?;
            let m = 1i128 << to.bits;
            let r = v.rem_euclid(m);
            Some(if to.signed && r > to.max() { r - m } else { r })
        }
        _ => None,
    }
}

/// `k` when `v` is `2^k` (and positive).
fn power_of_two(v: i128) -> Option<u32> {
    (v > 0 && v & (v - 1) == 0).then(|| v.trailing_zeros())
}

/// `x / 2^k` or `x % 2^k`, truncating as C does, without the division
/// routine: the divisor is a nonzero constant, and not `-1`, so nothing
/// can trap. For a signed `x`, a negative dividend is biased by
/// `2^k - 1` before the arithmetic shift, which rounds toward zero.
fn div_pow2(op: ArithOp, x: &str, k: u32, t: IntTy) -> String {
    if k == 0 {
        return if op == ArithOp::Div {
            x.to_string()
        } else {
            "0".into()
        };
    }
    if !t.signed {
        return if op == ArithOp::Div {
            format!("({} >>> {})", x, k)
        } else {
            format!("({} & {})", x, (1u128 << k) - 1)
        };
    }
    let q = format!("(({} + (({} >> 63) >>> {})) >> {})", x, x, 64 - k, k);
    if op == ArithOp::Div {
        q
    } else {
        format!("({} - ({} << {}))", x, q, k)
    }
}

/// `e` reduced to unsigned type `t`'s width.
fn mask(e: String, t: IntTy) -> String {
    if t.bits >= 64 {
        e
    } else {
        format!("({} & {})", e, t.max())
    }
}

/// A conversion between canonical forms.
fn cast(x: String, from: IntTy, to: IntTy) -> String {
    let same = from.bits == to.bits && from.signed == to.signed;
    let widening = from.bits < to.bits && (to.signed || !from.signed);
    if same || widening || to.bits >= 64 {
        // The canonical word is already the value's (for 64 bits: its
        // two's-complement pattern, which is the canonical form).
        return x;
    }
    if !to.signed {
        return mask(x, to);
    }
    let k = 64 - to.bits;
    format!("(({} << {}) >> {})", x, k, k)
}

/// A name or a literal.
fn is_atom(e: &str) -> bool {
    !e.is_empty()
        && (e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || (e.starts_with('-') && e[1..].chars().all(|c| c.is_ascii_digit())))
}

/// `e` in parentheses, unless it already is (or is an atom).
fn paren(e: &str) -> String {
    if is_atom(e) || (e.starts_with('(') && e.ends_with(')')) {
        e.to_string()
    } else {
        format!("({})", e)
    }
}

/// Does every path through `body` end in a `return`, syntactically?
fn ends_in_return(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(_)) => true,
        Some(Stmt::If { then_, else_, .. }) => ends_in_return(then_) && ends_in_return(else_),
        _ => false,
    }
}

/// Does `body` `continue` its own loop (not a nested one)?
fn continues(body: &[Stmt]) -> bool {
    body.iter().any(|s| match s {
        Stmt::Continue => true,
        Stmt::If { then_, else_, .. } => continues(then_) || continues(else_),
        _ => false,
    })
}

/// The variables `ghost let`s assign.
fn ghost_vars(body: &[Stmt], out: &mut HashSet<String>) {
    for s in body {
        match s {
            Stmt::Ghost { var, .. } => {
                out.insert(var.name.clone());
            }
            Stmt::If { then_, else_, .. } => {
                ghost_vars(then_, out);
                ghost_vars(else_, out);
            }
            Stmt::Loop(l) => {
                ghost_vars(&l.body, out);
                ghost_vars(&l.step, out);
            }
            _ => {}
        }
    }
}

/// Does an `@assert` or `@invariant` in `body` read one of `ghosts`? The
/// C keeps ghost code exactly then (at V1, where every check stays).
fn specs_read(body: &[Stmt], ghosts: &HashSet<String>) -> bool {
    body.iter().any(|s| match s {
        Stmt::Assert { site, cond } => site.kind == SiteKind::Assert && reads(cond, ghosts),
        Stmt::If { then_, else_, .. } => specs_read(then_, ghosts) || specs_read(else_, ghosts),
        Stmt::Loop(l) => {
            l.invariants
                .iter()
                .any(|(_, i)| i.as_ref().is_ok_and(|e| reads(e, ghosts)))
                || specs_read(&l.body, ghosts)
                || specs_read(&l.step, ghosts)
        }
        _ => false,
    })
}

fn reads(e: &Expr, names: &HashSet<String>) -> bool {
    match e {
        Expr::Var(v) => names.contains(&v.name),
        Expr::Bool(_) | Expr::Int(..) => false,
        Expr::Not(a)
        | Expr::Neg(a, _)
        | Expr::Cast(a, _, _)
        | Expr::BitCast(a, _, _)
        | Expr::BitNot(a, _) => reads(a, names),
        Expr::Arith(_, a, b, _)
        | Expr::Wrap(_, a, b, _)
        | Expr::Cmp(_, a, b)
        | Expr::And(a, b)
        | Expr::Or(a, b)
        | Expr::Bit(_, a, b, _) => reads(a, names) || reads(b, names),
        // Outside the verified core (refused by `fragment::check`); answer
        // conservatively if one is ever asked about.
        Expr::Select { .. }
        | Expr::Store { .. }
        | Expr::Quant { .. }
        | Expr::Float(..)
        | Expr::FNeg(..)
        | Expr::FArith(..)
        | Expr::FCast(..)
        | Expr::FTest(..)
        | Expr::Bits(..)
        | Expr::FromBits(..)
        | Expr::Let { .. }
        | Expr::Ite { .. }
        | Expr::Guard { .. } => true,
    }
}

/// The mangled names of `items`' functions, with their declarations, in
/// source order (inline `mod` bodies included), as VIR names them.
pub fn fn_decls(items: &[crate::ast::Item]) -> Vec<(String, &FnDecl)> {
    fn go<'a>(
        items: &'a [crate::ast::Item],
        path: &mut Vec<String>,
        out: &mut Vec<(String, &'a FnDecl)>,
    ) {
        for item in items {
            match item {
                crate::ast::Item::Fn(f) => {
                    let mut p = path.clone();
                    p.push(f.name.clone());
                    out.push((p.join("__"), f));
                }
                crate::ast::Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        path.push(m.name.clone());
                        go(body, path, out);
                        path.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    go(items, &mut Vec::new(), &mut out);
    out
}

/// Where to find the `pancake` compiler: `FASTC_PANCAKE`, else
/// `pancake` on `PATH`.
pub fn compiler_path() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("FASTC_PANCAKE") {
        let p = std::path::PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("pancake"))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts_between_canonical_forms() {
        let i8_ = IntTy::new(8, true);
        let u8_ = IntTy::new(8, false);
        let i64_ = IntTy::new(64, true);
        let u16_ = IntTy::new(16, false);
        assert_eq!(cast("x".into(), u8_, i64_), "x");
        assert_eq!(cast("x".into(), i8_, u16_), "(x & 65535)");
        assert_eq!(cast("x".into(), i64_, i8_), "((x << 56) >> 56)");
        assert_eq!(cast("x".into(), u8_, IntTy::new(16, true)), "x");
    }

    #[test]
    fn atoms() {
        assert!(is_atom("v_p_x"));
        assert!(is_atom("-128"));
        assert!(!is_atom("(a + b)"));
        assert!(!is_atom("d1.0"));
    }

    #[test]
    fn builtins_map_to_ffi_calls() {
        assert_eq!(builtin("io__print_int"), Some(("fc_print_i32", false)));
        assert_eq!(builtin("io__read_i64"), Some(("fc_read_i64", true)));
        assert_eq!(builtin("io__println"), None);
        assert_eq!(key("io::print_int"), "io__print_int");
    }

    #[test]
    fn the_ffi_glue_escapes_messages() {
        let c = routines::ffi_c(&["a \"quoted\" \\ msg".into()]);
        assert!(c.contains(r#""a \"quoted\" \\ msg","#));
        assert!(c.contains("fc_pnk_contract_count = 1;"));
    }
}
