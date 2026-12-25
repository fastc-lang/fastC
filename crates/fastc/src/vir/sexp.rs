//! VIR as S-expressions, for the formal semantics (#234).
//!
//! `formal/` defines VIR's semantics in Rocq and extracts an executable
//! evaluator from it (`formal/theories/Exec.v`), proven sound for that
//! semantics. Its driver (`formal/driver/main.ml`) reads a program in the
//! form written here; the differential test
//! `formal_evaluator_agrees_with_vir_eval` runs it next to
//! [`super::eval`] on generated programs. The format mirrors
//! `formal/theories/Syntax.v`, one form per constructor:
//!
//! ```text
//! program := (program fn*)
//! fn      := (fn NAME (params (NAME INDEX TY)*) (result NAME|none)
//!             (requires CLAUSE*) (ensures CLAUSE*) (body (STMT*)|none)
//!             (returns_value BOOL) (facts EXPR*))
//! CLAUSE  := EXPR | none                      (none: not lowered)
//! TY      := bool | ITY      ITY := usize | (i N) | (u N)
//! EXPR    := (bool B) | (int K ITY) | (var NAME TY) | (not E) | (neg E ITY)
//!          | (arith add|sub|mul|div|rem E E ITY) | (wrap add|sub|mul E E ITY)
//!          | (cmp eq|ne|lt|le|gt|ge E E)
//!          | (and E E) | (or E E) | (cast E ITY ITY)
//!          | (bit and|or|xor|shl|shr E E ITY) | (bitnot E ITY)
//! STMT    := (assign NAME E) | (call NAME (ARG*) none|(NAME TY)) | (eval E)
//!          | (if E (STMT*) (STMT*)) | (return) | (return E) | (assume E)
//!          | (assert KIND E) | (ghost NAME E)
//!          | (loop (invs CLAUSE*) (havoc NAME*) E (STMT*) (STMT*))
//!          | (check KIND op|unproven|(in_range E E)) | (break) | (continue)
//! ARG     := EXPR | opaque
//! ```
//!
//! Names are quoted strings. A callee is written by the name the reference
//! evaluator looks it up by (`::` replaced by `__`); spans, source names and
//! the reasons a part isn't lowered are left out: the semantics doesn't
//! read them.
//!
//! The formal semantics has no slice elements, no quantifiers (RFC 0012),
//! no floats (RFC 0020) and no calls inlined into contracts (RFC 0023)
//! yet, and doesn't relate an enum's tag (RFC 0011, a `u32` in VIR) to
//! the enum. (It has wrapping operations, RFC 0033: `EWrap`.) A function
//! that reads or writes elements, has a quantifier, a float or an
//! inlined call in a clause, models a tag (`match`, `is`, a constructor,
//! a value of an enum with payloads), or calls such a function, is in
//! [`beyond_the_semantics`]
//! and written with no clauses, body or facts: it must not be run. In the
//! other functions the elements are invisible (never read), so their
//! parameters, copies and havocs are left out.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{ArithOp, BitOp, CheckGoal, CmpOp, Expr, Function, IntTy, SiteKind, Stmt, Ty};

/// `fns` as one `(program ...)` form.
pub fn program(fns: &[Function]) -> String {
    let beyond = beyond_the_semantics(fns);
    let mut out = String::from("(program");
    for f in fns {
        out.push('\n');
        if beyond.contains(&f.name) {
            outline(&mut out, f);
        } else {
            function(&mut out, f);
        }
    }
    out.push_str(")\n");
    out
}

/// The functions of `fns` the formal semantics can't run (see the module
/// documentation): they use slice elements, a quantifier or an enum tag
/// (RFC 0011), or call one that does. Their runs are not compared.
pub fn beyond_the_semantics(fns: &[Function]) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = fns
        .iter()
        .filter(|f| uses_elements(f) || f.tags)
        .map(|f| f.name.clone())
        .collect();
    loop {
        let before = out.len();
        for f in fns {
            if !out.contains(&f.name)
                && let Ok(b) = &f.body
                && calls_any(b, &out)
            {
                out.insert(f.name.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// An element read or write, a quantifier, a float (RFC 0020) or a call
/// inlined into a contract (RFC 0023), in `e`: something the formal
/// semantics doesn't have.
fn has_elements(e: &Expr) -> bool {
    let mut found = false;
    super::walk(e, &mut |x| {
        found |= matches!(
            x,
            Expr::Select { .. }
                | Expr::Store { .. }
                | Expr::Quant { .. }
                | Expr::FCast(..)
                | Expr::FTest(..)
                | Expr::Bits(..)
                | Expr::Let { .. }
                | Expr::Ite { .. }
                | Expr::Guard { .. }
        ) || matches!(x.ty(), Ty::Elems(_) | Ty::Float(_));
    });
    found
}

fn uses_elements(f: &Function) -> bool {
    let clause = |c: &Result<Expr, String>| c.as_ref().is_ok_and(has_elements);
    let float = |t: Ty| matches!(t, Ty::Float(_));
    f.params.iter().any(|p| float(p.var.ty))
        || f.result.as_ref().is_some_and(|r| float(r.ty))
        || f.requires.iter().any(clause)
        || f.ensures.iter().any(clause)
        || f.param_facts.iter().any(has_elements)
        || f.body.as_ref().is_ok_and(|b| block_uses_elements(b))
}

/// A statement that only moves elements around without reading them:
/// left out of the program (see [`invisible`]).
fn invisible(s: &Stmt) -> bool {
    match s {
        Stmt::Assign { var, value } | Stmt::Ghost { var, value } => {
            matches!(var.ty, Ty::Elems(_)) && matches!(value, Expr::Var(_))
        }
        Stmt::Call {
            callee, args, dest, ..
        } => {
            callee == "<unknown value>"
                && args.is_empty()
                && dest.as_ref().is_some_and(|d| matches!(d.ty, Ty::Elems(_)))
        }
        _ => false,
    }
}

fn block_uses_elements(b: &[Stmt]) -> bool {
    b.iter().any(|s| !invisible(s) && stmt_uses_elements(s))
}

fn stmt_uses_elements(s: &Stmt) -> bool {
    match s {
        Stmt::Assign { var, value } | Stmt::Ghost { var, value } => {
            matches!(var.ty, Ty::Elems(_)) || has_elements(value)
        }
        Stmt::Call { args, dest, .. } => {
            args.iter().flatten().any(has_elements)
                || dest
                    .as_ref()
                    .is_some_and(|d| matches!(d.ty, Ty::Elems(_) | Ty::Float(_)))
        }
        Stmt::Eval(e) | Stmt::Return(Some(e)) | Stmt::Assume(e) => has_elements(e),
        Stmt::Assert { cond, .. } => has_elements(cond),
        Stmt::If { cond, then_, else_ } => {
            has_elements(cond) || block_uses_elements(then_) || block_uses_elements(else_)
        }
        Stmt::Loop(l) => {
            l.invariants
                .iter()
                .any(|(_, c)| c.as_ref().is_ok_and(has_elements))
                || has_elements(&l.cond)
                || block_uses_elements(&l.body)
                || block_uses_elements(&l.step)
        }
        Stmt::Check { goal, .. } => match goal {
            CheckGoal::InRange { index, len, .. } => has_elements(index) || has_elements(len),
            CheckGoal::SubRange { lo, hi, len, .. } => {
                has_elements(lo) || has_elements(hi) || has_elements(len)
            }
            CheckGoal::Op(_) | CheckGoal::Unproven(_) => false,
        },
        Stmt::Return(None) | Stmt::Break | Stmt::Continue => false,
    }
}

fn calls_any(b: &[Stmt], names: &BTreeSet<String>) -> bool {
    b.iter().any(|s| match s {
        Stmt::Call { callee, .. } => names.contains(&callee.replace("::", "__")),
        Stmt::If { then_, else_, .. } => calls_any(then_, names) || calls_any(else_, names),
        Stmt::Loop(l) => calls_any(&l.body, names) || calls_any(&l.step, names),
        _ => false,
    })
}

/// A function the formal semantics can't run: its parameters and
/// result only, so calls to it still parse.
fn outline(out: &mut String, f: &Function) {
    out.push_str("(fn ");
    quote(out, &f.name);
    params(out, f);
    out.push_str(") (result ");
    match &f.result {
        Some(r) => quote(out, &r.name),
        None => out.push_str("none"),
    }
    let _ = write!(
        out,
        ") (requires) (ensures) (body none) (returns_value {}) (facts))",
        f.returns_value
    );
}

fn params(out: &mut String, f: &Function) {
    out.push_str(" (params");
    for p in f
        .params
        .iter()
        .filter(|p| !matches!(p.var.ty, Ty::Elems(_)))
    {
        out.push_str(" (");
        quote(out, &p.var.name);
        let _ = write!(out, " {} ", p.index);
        ty(out, p.var.ty);
        out.push(')');
    }
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

fn int_ty(out: &mut String, t: IntTy) {
    if t.size {
        out.push_str("usize");
    } else {
        let _ = write!(out, "({} {})", if t.signed { "i" } else { "u" }, t.bits);
    }
}

fn ty(out: &mut String, t: Ty) {
    match t {
        Ty::Bool => out.push_str("bool"),
        Ty::Int(t) => int_ty(out, t),
        // Never written: elements are left out (see the module
        // documentation), and the driver would reject this form.
        Ty::Elems(t) => {
            out.push_str("(elems ");
            int_ty(out, t);
            out.push(')');
        }
        // Never written either: a function with a float is outlined.
        Ty::Float(t) => {
            let _ = write!(out, "(float {})", t.bits);
        }
    }
}

fn clause(out: &mut String, c: &Result<Expr, String>) {
    match c {
        Ok(e) => expr(out, e),
        Err(_) => out.push_str("none"),
    }
}

fn function(out: &mut String, f: &Function) {
    out.push_str("(fn ");
    quote(out, &f.name);
    params(out, f);
    out.push_str(") (result ");
    match &f.result {
        Some(r) => quote(out, &r.name),
        None => out.push_str("none"),
    }
    out.push_str(") (requires");
    for c in &f.requires {
        out.push(' ');
        clause(out, c);
    }
    out.push_str(") (ensures");
    for c in &f.ensures {
        out.push(' ');
        clause(out, c);
    }
    out.push_str(") (body ");
    match &f.body {
        Ok(b) => block(out, b),
        Err(_) => out.push_str("none"),
    }
    let _ = write!(out, ") (returns_value {}) (facts", f.returns_value);
    for e in &f.param_facts {
        out.push(' ');
        expr(out, e);
    }
    out.push_str("))");
}

fn block(out: &mut String, b: &[Stmt]) {
    out.push('(');
    for (i, s) in b.iter().filter(|s| !invisible(s)).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        stmt(out, s);
    }
    out.push(')');
}

fn site_kind(k: SiteKind) -> &'static str {
    match k {
        SiteKind::Assert => "assert",
        SiteKind::Flow => "flow",
        SiteKind::Overflow => "overflow",
        SiteKind::DivZero => "div_zero",
        SiteKind::Bounds => "bounds",
        SiteKind::Shift => "shift",
        SiteKind::Opaque => "opaque",
    }
}

fn stmt(out: &mut String, s: &Stmt) {
    match s {
        Stmt::Assign { var, value } => {
            out.push_str("(assign ");
            quote(out, &var.name);
            out.push(' ');
            expr(out, value);
            out.push(')');
        }
        Stmt::Call {
            callee, args, dest, ..
        } => {
            out.push_str("(call ");
            quote(out, &callee.replace("::", "__"));
            out.push_str(" (");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                match a {
                    Some(e) => expr(out, e),
                    None => out.push_str("opaque"),
                }
            }
            out.push_str(") ");
            match dest {
                Some(d) => {
                    out.push('(');
                    quote(out, &d.name);
                    out.push(' ');
                    ty(out, d.ty);
                    out.push(')');
                }
                None => out.push_str("none"),
            }
            out.push(')');
        }
        Stmt::Eval(e) => {
            out.push_str("(eval ");
            expr(out, e);
            out.push(')');
        }
        Stmt::If { cond, then_, else_ } => {
            out.push_str("(if ");
            expr(out, cond);
            out.push(' ');
            block(out, then_);
            out.push(' ');
            block(out, else_);
            out.push(')');
        }
        Stmt::Return(None) => out.push_str("(return)"),
        Stmt::Return(Some(e)) => {
            out.push_str("(return ");
            expr(out, e);
            out.push(')');
        }
        Stmt::Assume(e) => {
            out.push_str("(assume ");
            expr(out, e);
            out.push(')');
        }
        Stmt::Assert { site, cond } => {
            let _ = write!(out, "(assert {} ", site_kind(site.kind));
            expr(out, cond);
            out.push(')');
        }
        Stmt::Ghost { var, value } => {
            out.push_str("(ghost ");
            quote(out, &var.name);
            out.push(' ');
            expr(out, value);
            out.push(')');
        }
        Stmt::Loop(l) => {
            out.push_str("(loop (invs");
            for (_, inv) in &l.invariants {
                out.push(' ');
                clause(out, inv);
            }
            out.push_str(") (havoc");
            for (v, _) in l
                .havoc
                .iter()
                .filter(|(v, _)| !matches!(v.ty, Ty::Elems(_)))
            {
                out.push(' ');
                quote(out, &v.name);
            }
            out.push_str(") ");
            expr(out, &l.cond);
            out.push(' ');
            block(out, &l.body);
            out.push(' ');
            block(out, &l.step);
            out.push(')');
        }
        Stmt::Check { site, goal } => {
            let _ = write!(out, "(check {} ", site_kind(site.kind));
            match goal {
                CheckGoal::Op(_) => out.push_str("op"),
                CheckGoal::Unproven(_) => out.push_str("unproven"),
                CheckGoal::InRange { index, len, .. } => {
                    out.push_str("(in_range ");
                    expr(out, index);
                    out.push(' ');
                    expr(out, len);
                    out.push(')');
                }
                CheckGoal::SubRange { lo, hi, len, .. } => {
                    out.push_str("(sub_range ");
                    expr(out, lo);
                    out.push(' ');
                    expr(out, hi);
                    out.push(' ');
                    expr(out, len);
                    out.push(')');
                }
            }
            out.push(')');
        }
        Stmt::Break => out.push_str("(break)"),
        Stmt::Continue => out.push_str("(continue)"),
    }
}

fn expr(out: &mut String, e: &Expr) {
    match e {
        Expr::Bool(b) => {
            let _ = write!(out, "(bool {})", b);
        }
        Expr::Int(k, t) => {
            let _ = write!(out, "(int {} ", k);
            int_ty(out, *t);
            out.push(')');
        }
        Expr::Var(v) => {
            out.push_str("(var ");
            quote(out, &v.name);
            out.push(' ');
            ty(out, v.ty);
            out.push(')');
        }
        Expr::Not(a) => {
            out.push_str("(not ");
            expr(out, a);
            out.push(')');
        }
        Expr::Neg(a, t) => {
            out.push_str("(neg ");
            expr(out, a);
            out.push(' ');
            int_ty(out, *t);
            out.push(')');
        }
        Expr::Arith(op, a, b, t) | Expr::Wrap(op, a, b, t) => {
            let form = if matches!(e, Expr::Wrap(..)) {
                "wrap"
            } else {
                "arith"
            };
            let op = match op {
                ArithOp::Add => "add",
                ArithOp::Sub => "sub",
                ArithOp::Mul => "mul",
                ArithOp::Div => "div",
                ArithOp::Rem => "rem",
            };
            let _ = write!(out, "({} {} ", form, op);
            expr(out, a);
            out.push(' ');
            expr(out, b);
            out.push(' ');
            int_ty(out, *t);
            out.push(')');
        }
        Expr::Cmp(op, a, b) => {
            let op = match op {
                CmpOp::Eq => "eq",
                CmpOp::Ne => "ne",
                CmpOp::Lt => "lt",
                CmpOp::Le => "le",
                CmpOp::Gt => "gt",
                CmpOp::Ge => "ge",
            };
            let _ = write!(out, "(cmp {} ", op);
            expr(out, a);
            out.push(' ');
            expr(out, b);
            out.push(')');
        }
        Expr::And(a, b) | Expr::Or(a, b) => {
            out.push_str(if matches!(e, Expr::And(..)) {
                "(and "
            } else {
                "(or "
            });
            expr(out, a);
            out.push(' ');
            expr(out, b);
            out.push(')');
        }
        // A `bit_cast` is the semantics' cast: it wraps to `to`.
        Expr::Cast(a, from, to) | Expr::BitCast(a, from, to) => {
            out.push_str("(cast ");
            expr(out, a);
            out.push(' ');
            int_ty(out, *from);
            out.push(' ');
            int_ty(out, *to);
            out.push(')');
        }
        Expr::Bit(op, a, b, t) => {
            let op = match op {
                BitOp::And => "and",
                BitOp::Or => "or",
                BitOp::Xor => "xor",
                BitOp::Shl => "shl",
                BitOp::Shr => "shr",
            };
            let _ = write!(out, "(bit {} ", op);
            expr(out, a);
            out.push(' ');
            expr(out, b);
            out.push(' ');
            int_ty(out, *t);
            out.push(')');
        }
        Expr::BitNot(a, t) => {
            out.push_str("(bitnot ");
            expr(out, a);
            out.push(' ');
            int_ty(out, *t);
            out.push(')');
        }
        // Never written: a function with one is only outlined.
        Expr::Select { .. } | Expr::Store { .. } | Expr::Quant { .. } => out.push_str("(elements)"),
        // Outlined functions only (see the module documentation).
        Expr::Float(..)
        | Expr::FNeg(..)
        | Expr::FArith(..)
        | Expr::FCast(..)
        | Expr::FTest(..)
        | Expr::Bits(..)
        | Expr::FromBits(..) => out.push_str("(float)"),
        Expr::Let { .. } | Expr::Ite { .. } | Expr::Guard { .. } => out.push_str("(inlined)"),
    }
}

#[cfg(test)]
mod tests {
    use crate::verify::VerifyLevel;

    #[test]
    fn writes_every_form_the_formal_driver_reads() {
        let src = "type Pos = i32 where self > 0;\n\
                   @requires(n >= 0)\n@ensures(result >= 0)\n\
                   fn f(n: i32, p: Pos, s: arr(u8, 4)) -> i32 {\n\
                     let t: i32 = 0;\n\
                     for (let i: i32 = 0; i < n; i = i + 1) { if (i > 100) { break; } t = t + (i << 1); }\n\
                     let b: u8 = at(s, cast(usize, 0));\n\
                     discard(b);\n\
                     @assert(t >= 0);\n\
                     return t;\n\
                   }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "sexp.fc", VerifyLevel::V1).expect("compiles");
        let s = super::program(&fns);
        for form in [
            "(program",
            "(fn \"f\"",
            "(params",
            "(loop (invs",
            "(havoc",
            "(bit shl",
            "(arith add",
            "(assert assert",
            "(check bounds (in_range",
            "(cmp ge (var \"ret.result\" (i 32)) (int 0 (i 32)))",
            "(break)",
            "(returns_value true)",
            "(facts (cmp gt",
        ] {
            assert!(s.contains(form), "missing `{}` in\n{}", form, s);
        }
        // Balanced, and every string closed.
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        for c in s.chars() {
            match (in_str, esc, c) {
                (true, true, _) => esc = false,
                (true, false, '\\') => esc = true,
                (true, false, '"') => in_str = false,
                (true, false, _) => {}
                (false, _, '"') => in_str = true,
                (false, _, '(') => depth += 1,
                (false, _, ')') => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert_eq!((depth, in_str), (0, false));
    }

    /// Wrapping arithmetic (RFC 0033) is in the formal semantics (`EWrap`):
    /// an `@overflow(wrap)` function is written in full and run, its
    /// unsigned `+ - *` as `wrap` forms and its signed ones as `arith`.
    #[test]
    fn wrapping_arithmetic_is_written_and_run() {
        let src = "@overflow(wrap)\n@ensures(result == ((x * y) + 1))\n\
                   fn h(x: u32, y: u32, z: i32) -> u32 {\n\
                     let d: u32 = x - y;\n\
                     discard(d);\n\
                     let s: i32 = z + 1;\n\
                     discard(s);\n\
                     return (x * y) + 1;\n\
                   }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "sexp.fc", VerifyLevel::V1).expect("compiles");
        let beyond = super::beyond_the_semantics(&fns);
        assert!(!beyond.contains("h"), "{:?}", beyond);
        let s = super::program(&fns);
        for form in ["(wrap sub", "(wrap mul", "(wrap add", "(arith add"] {
            assert!(s.contains(form), "missing `{}` in\n{}", form, s);
        }
        assert!(!s.contains("(wrap (arith"), "{}", s);
    }

    /// Slice elements and quantifiers (RFC 0012) aren't in the formal
    /// semantics: a function using them, and its callers, are outlined;
    /// elsewhere the elements are left out.
    #[test]
    fn functions_with_elements_are_outlined() {
        let src = "@ensures(forall(k in 0..s.len, at(s, k) == v))\n\
                   fn fill(s: slice(u8), v: u8) -> i32 {\n\
                     let i: usize = cast(usize, 0);\n\
                     @invariant(i <= s.len)\n\
                     @invariant(forall(k in 0..i, at(s, k) == v))\n\
                     while (i < s.len) { at(s, i) = v; i = i + cast(usize, 1); }\n\
                     return 0;\n\
                   }\n\
                   fn twice(s: slice(u8)) -> i32 { return fill(s, cast(u8, 2)); }\n\
                   fn len(s: slice(u8), n: i32) -> usize {\n\
                     let t: slice(u8) = s;\n\
                     for (let i: i32 = 0; i < n; i = i + 1) { t = s; }\n\
                     return t.len;\n\
                   }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "sexp.fc", VerifyLevel::V1).expect("compiles");
        let beyond = super::beyond_the_semantics(&fns);
        assert!(
            beyond.contains("fill") && beyond.contains("twice"),
            "{:?}",
            beyond
        );
        assert!(
            !beyond.contains("len") && !beyond.contains("main"),
            "{:?}",
            beyond
        );
        let s = super::program(&fns);
        assert!(s.contains("(body none)"), "{}", s);
        for gone in ["elems", "(elements)", "select", "forall"] {
            assert!(!s.contains(gone), "`{}` in\n{}", gone, s);
        }
        assert!(
            s.contains("(fn \"len\" (params (\"p.s/len\" 0 usize) (\"p.n\" 1 (i 32)))"),
            "{}",
            s
        );
    }

    /// An enum's tag (RFC 0011) is a `u32` in VIR, but the formal
    /// semantics doesn't relate it to the enum yet: a function that models
    /// one (`match`, `is`, a constructor, a value of such an enum), and
    /// its callers, are outlined.
    #[test]
    fn functions_with_enum_tags_are_outlined() {
        let src = "enum T { N(i32), E, }\n\
                   fn kind(t: T) -> i32 { match t { T_N(n) => { return n; } T_E => { return 0; } } }\n\
                   fn make() -> i32 { return kind(T_N(3)); }\n\
                   @ensures(is(result, T_E))\n\
                   fn end() -> T { return T_E; }\n\
                   fn plain(x: i32) -> i32 { return x; }\n\
                   fn main() -> i32 { return 0; }\n";
        let fns = crate::vir_program(src, "sexp.fc", VerifyLevel::V1).expect("compiles");
        let beyond = super::beyond_the_semantics(&fns);
        for f in ["kind", "make", "end"] {
            assert!(beyond.contains(f), "{f}: {beyond:?}");
        }
        assert!(
            !beyond.contains("plain") && !beyond.contains("main"),
            "{beyond:?}"
        );
    }
}
