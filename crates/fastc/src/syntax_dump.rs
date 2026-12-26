//! Stable text dumps of the token stream and the syntax tree, for the
//! self-hosted front end's differential test (#233, RFC 0034).
//!
//! `selfhost/` holds a lexer and parser for fastC written in fastC. Its
//! output is compared byte for byte with these dumps of the Rust lexer
//! and parser, so the format is deliberately simple and fixed: it is the
//! contract between the two implementations, not a user-facing format.
//! `fastc dump-syntax` (hidden) prints it for a file.
//!
//! - Tokens: one line per token, `<kind> <start> <end>` (byte offsets).
//!   The kind is the token's text for keywords, annotations and
//!   punctuation, else one of `ident`, `int`, `hex`, `bin`, `oct`,
//!   `float`, `string`, `char`, `line_comment`, `block_comment`,
//!   `invalid_string`, `invalid_char`; the last line is `eof`.
//! - Syntax tree: one line per item and per statement, indented two
//!   spaces per level, each an S-expression whose head carries the node's
//!   span as `@start:end` where the tree has one. Expressions, types and
//!   constant expressions are printed inline. A file that does not parse
//!   dumps as the single line `error`.
//!
//! The format is specified by this file; `selfhost/src/dump.fc` mirrors
//! it.

use crate::ast::*;
use crate::lexer::{Lexer, Span, Token, strip_comments};
use crate::parser::Parser;

/// The token dump of `source` (comments included).
pub fn dump_tokens(source: &str) -> String {
    let mut out = String::new();
    for t in Lexer::new(source) {
        let kind = match &t.node {
            Token::Ident(_) => "ident".to_string(),
            Token::IntLit(_) => "int".to_string(),
            Token::HexLit(_) => "hex".to_string(),
            Token::BinLit(_) => "bin".to_string(),
            Token::OctLit(_) => "oct".to_string(),
            Token::FloatLit(_) => "float".to_string(),
            Token::StringLit(_) => "string".to_string(),
            Token::CharLit(_) => "char".to_string(),
            Token::LineComment(_) => "line_comment".to_string(),
            Token::BlockComment(_) => "block_comment".to_string(),
            Token::InvalidString(_) => "invalid_string".to_string(),
            Token::InvalidChar(_) => "invalid_char".to_string(),
            Token::Eof => "eof".to_string(),
            other => other.to_string(),
        };
        out.push_str(&format!("{} {} {}\n", kind, t.span.start, t.span.end));
    }
    out
}

/// The syntax-tree dump of `source`, parsed as a `.fc` file the way the
/// driver parses it (comments stripped, no surface form). With `spans`
/// false the `@start:end` suffixes are left out, so two sources that
/// differ only in layout dump the same.
pub fn dump_ast(source: &str, spans: bool) -> String {
    dump_tree(source, spans, false)
}

/// Dump a specification with the same spans and error convention as `dump_ast`.
pub fn dump_spec_ast(source: &str, spans: bool) -> String {
    dump_tree(source, spans, true)
}

fn dump_tree(source: &str, spans: bool, spec: bool) -> String {
    let tokens = strip_comments(Lexer::new(source).collect());
    // Parsing registers fix-its in a thread-local registry; the dump
    // must not leave any behind.
    let mut parser = Parser::new(&tokens, source, "<dump>");
    let parsed = if spec {
        parser.parse_spec_file()
    } else {
        parser.parse_file()
    };
    crate::fixit::registry::clear();
    match parsed {
        Ok(file) => dump_file(&file, spans),
        Err(_) => "error\n".to_string(),
    }
}

/// Also used after module expansion, when an AST spans multiple sources.
pub fn dump_file(file: &File, spans: bool) -> String {
    let mut d = Dumper {
        out: String::new(),
        spans,
    };
    for item in &file.items {
        d.item(item, 0);
        d.out.push('\n');
    }
    d.out
}

struct Dumper {
    out: String,
    spans: bool,
}

/// A string in the dump: quoted, with `\\ \" \n \r \t \0` escaped and
/// every other byte as it is.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn binop(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

fn unop(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "-",
        UnaryOp::Not => "!",
        UnaryOp::BitNot => "~",
    }
}

fn repr(r: &Repr) -> &'static str {
    match r {
        Repr::C => "C",
        Repr::I8 => "i8",
        Repr::U8 => "u8",
        Repr::I16 => "i16",
        Repr::U16 => "u16",
        Repr::I32 => "i32",
        Repr::U32 => "u32",
        Repr::I64 => "i64",
        Repr::U64 => "u64",
    }
}

impl Dumper {
    fn push(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// `(head@start:end`
    fn open(&mut self, head: &str, span: &Span) {
        self.out.push('(');
        self.out.push_str(head);
        self.span(span);
    }

    fn span(&mut self, span: &Span) {
        if self.spans {
            self.out.push_str(&format!("@{}:{}", span.start, span.end));
        }
    }

    /// A new line at `indent` levels.
    fn line(&mut self, indent: usize) {
        self.out.push('\n');
        for _ in 0..indent {
            self.out.push_str("  ");
        }
    }

    fn ty(&mut self, t: &TypeExpr) {
        match t {
            TypeExpr::Primitive(p) => self.push(p.name()),
            TypeExpr::Named(n) => self.push(n),
            TypeExpr::NamedGeneric(n, args) => {
                self.push(n);
                self.push("[");
                self.ty_list(args);
                self.push("]");
            }
            TypeExpr::Ref(t) => self.ty_ctor("ref", t),
            TypeExpr::Mref(t) => self.ty_ctor("mref", t),
            TypeExpr::Raw(t) => self.ty_ctor("raw", t),
            TypeExpr::Rawm(t) => self.ty_ctor("rawm", t),
            TypeExpr::Own(t) => self.ty_ctor("own", t),
            TypeExpr::Slice(t) => self.ty_ctor("slice", t),
            TypeExpr::Opt(t) => self.ty_ctor("opt", t),
            TypeExpr::Untrusted(t) => self.ty_ctor("untrusted", t),
            TypeExpr::Arr(t, n) => {
                self.push("arr(");
                self.ty(t);
                self.push(", ");
                self.cexpr(n);
                self.push(")");
            }
            TypeExpr::Res(a, b) => {
                self.push("res(");
                self.ty(a);
                self.push(", ");
                self.ty(b);
                self.push(")");
            }
            TypeExpr::Fn {
                is_unsafe,
                params,
                ret,
            } => {
                if *is_unsafe {
                    self.push("unsafe ");
                }
                self.push("fn(");
                self.ty_list(params);
                self.push(") -> ");
                self.ty(ret);
            }
            TypeExpr::Void => self.push("void"),
            TypeExpr::Infer => self.push("_"),
        }
    }

    fn ty_ctor(&mut self, name: &str, t: &TypeExpr) {
        self.push(name);
        self.push("(");
        self.ty(t);
        self.push(")");
    }

    fn ty_list(&mut self, ts: &[TypeExpr]) {
        for (i, t) in ts.iter().enumerate() {
            if i > 0 {
                self.push(", ");
            }
            self.ty(t);
        }
    }

    fn cexpr(&mut self, c: &ConstExpr) {
        match c {
            ConstExpr::IntLit(v) => self.push(&v.to_string()),
            // A constant float keeps no spelling: its value is not dumped.
            ConstExpr::FloatLit(_) => self.push("(float)"),
            ConstExpr::BoolLit(b) => self.push(if *b { "true" } else { "false" }),
            ConstExpr::Ident(n) => self.push(n),
            ConstExpr::Binary { op, lhs, rhs } => {
                self.push("(");
                self.push(binop(*op));
                self.push(" ");
                self.cexpr(lhs);
                self.push(" ");
                self.cexpr(rhs);
                self.push(")");
            }
            ConstExpr::Unary { op, operand } => {
                self.push("(");
                self.push(unop(*op));
                self.push(" ");
                self.cexpr(operand);
                self.push(")");
            }
            ConstExpr::Paren(inner) => {
                self.push("(paren ");
                self.cexpr(inner);
                self.push(")");
            }
            ConstExpr::Cast { ty, expr } => {
                self.push("(cast ");
                self.ty(ty);
                self.push(" ");
                self.cexpr(expr);
                self.push(")");
            }
            ConstExpr::CStr(s) => {
                self.push("(cstr ");
                self.push(&quote(s));
                self.push(")");
            }
            ConstExpr::Bytes(s) => {
                self.push("(bytes ");
                self.push(&quote(s));
                self.push(")");
            }
            ConstExpr::Array { elems, count } => {
                self.push("[");
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.push(", ");
                    }
                    self.cexpr(e);
                }
                if let Some(n) = count {
                    self.push("; ");
                    self.cexpr(n);
                }
                self.push("]");
            }
            ConstExpr::Embed(r) => {
                self.push("(embed ");
                self.push(&quote(&r.name));
                self.push(")");
            }
        }
    }

    /// An expression, inline. `indent` is the level of the statement it
    /// is in, for the blocks of closures.
    fn expr(&mut self, e: &Expr, indent: usize) {
        match e {
            Expr::IntLit { value, span } => {
                self.open("int", span);
                self.push(&format!(" {})", value));
            }
            Expr::FloatLit { raw, span, .. } => {
                self.open("float", span);
                self.push(&format!(" {})", raw));
            }
            Expr::BoolLit { value, span } => {
                self.open("bool", span);
                self.push(if *value { " true)" } else { " false)" });
            }
            Expr::Ident { name, span } => {
                self.open("ident", span);
                self.push(&format!(" {})", name));
            }
            Expr::Binary { op, lhs, rhs, span } => {
                self.open("bin", span);
                self.push(" ");
                self.push(binop(*op));
                self.args(&[lhs, rhs], indent);
            }
            Expr::Unary { op, operand, span } => {
                self.open("un", span);
                self.push(" ");
                self.push(unop(*op));
                self.args(&[operand], indent);
            }
            Expr::Paren { inner, span } => self.node("paren", span, &[inner], indent),
            Expr::Call { callee, args, span } => {
                self.open("call", span);
                self.operands(&[callee], indent);
                for a in args {
                    self.push(" ");
                    self.expr(a, indent);
                }
                self.push(")");
            }
            Expr::Field { base, field, span } => {
                self.open("field", span);
                self.operands(&[base], indent);
                self.push(&format!(" {})", field));
            }
            Expr::Addr { operand, span } => self.node("addr", span, &[operand], indent),
            Expr::AddrM { operand, span } => self.node("addrm", span, &[operand], indent),
            Expr::Deref { operand, span } => self.node("deref", span, &[operand], indent),
            Expr::At { base, index, span } => self.node("at", span, &[base, index], indent),
            Expr::SubSlice { base, lo, hi, span } => {
                self.node("subslice", span, &[base, lo, hi], indent)
            }
            Expr::Cast { ty, expr, span } => {
                self.open("cast", span);
                self.push(" ");
                self.ty(ty);
                self.args(&[expr], indent);
            }
            Expr::SizeOf { ty, span } => self.typed("sizeof", span, ty),
            Expr::None { ty, span } => self.typed("none", span, ty),
            Expr::Null { ty, span } => self.typed("null", span, ty),
            Expr::CStr { value, span } => {
                self.open("cstr", span);
                self.push(&format!(" {})", quote(value)));
            }
            Expr::Bytes { value, span } => {
                self.open("bytes", span);
                self.push(&format!(" {})", quote(value)));
            }
            Expr::Some { value, span } => self.node("some", span, &[value], indent),
            Expr::Ok { value, span } => self.node("ok", span, &[value], indent),
            Expr::Err { value, span } => self.node("err", span, &[value], indent),
            Expr::Is { tag, value, span } => {
                let head = format!("is_{}", tag.keyword());
                self.node(&head, span, &[value], indent)
            }
            Expr::IsVariant {
                value,
                variant,
                span,
            } => {
                self.open("is", span);
                self.operands(&[value], indent);
                self.push(&format!(" {})", variant));
            }
            Expr::UnwrapOr {
                value,
                default,
                span,
            } => self.node("unwrap_or", span, &[value, default], indent),
            Expr::FloatFn { op, value, span } => self.node(op.keyword(), span, &[value], indent),
            Expr::IntFn { op, args, span } => {
                self.open(op.keyword(), span);
                if let IntFn::BitCast(ty) = op {
                    self.push(" ");
                    self.ty(ty);
                }
                for a in args {
                    self.push(" ");
                    self.expr(a, indent);
                }
                self.push(")");
            }
            Expr::StructLit { name, fields, span } => {
                self.open("struct", span);
                self.push(" ");
                self.push(name);
                for f in fields {
                    self.push(" ");
                    self.open(&f.name, &f.span);
                    self.push(" ");
                    self.expr(&f.value, indent);
                    self.push(")");
                }
                self.push(")");
            }
            Expr::ArrayLit { elems, count, span } => {
                self.open("array", span);
                for e in elems {
                    self.push(" ");
                    self.expr(e, indent);
                }
                if let Some(n) = count {
                    self.push(" ; ");
                    self.cexpr(n);
                }
                self.push(")");
            }
            Expr::Quant {
                kind,
                var,
                var_span,
                lo,
                hi,
                body,
                span,
            } => {
                self.open(kind.keyword(), span);
                self.push(" ");
                self.push(var);
                self.span(var_span);
                self.args(&[lo, hi, body], indent);
            }
            Expr::Closure {
                params,
                ret,
                body,
                span,
            } => {
                self.open("closure", span);
                self.push(" (");
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        self.push(" ");
                    }
                    self.param(p);
                }
                self.push(") ");
                self.ty(ret);
                self.push(" ");
                self.block(body, indent);
                self.push(")");
            }
        }
    }

    /// ` a b c`: the operands of a node.
    fn operands(&mut self, es: &[&Expr], indent: usize) {
        for e in es {
            self.push(" ");
            self.expr(e, indent);
        }
    }

    /// ` a b c)`: the operands of a node, then the closing parenthesis.
    fn args(&mut self, es: &[&Expr], indent: usize) {
        self.operands(es, indent);
        self.push(")");
    }

    fn node(&mut self, head: &str, span: &Span, es: &[&Expr], indent: usize) {
        self.open(head, span);
        self.args(es, indent);
    }

    fn typed(&mut self, head: &str, span: &Span, ty: &TypeExpr) {
        self.open(head, span);
        self.push(" ");
        self.ty(ty);
        self.push(")");
    }

    fn param(&mut self, p: &Param) {
        self.open("param", &p.span);
        self.push(" ");
        self.push(&p.name);
        self.push(" ");
        self.ty(&p.ty);
        self.push(")");
    }

    /// `(block@s:e` and its statements, one per line at `indent + 1`.
    fn block(&mut self, b: &Block, indent: usize) {
        self.open("block", &b.span);
        for s in &b.stmts {
            self.line(indent + 1);
            self.stmt(s, indent + 1);
        }
        self.push(")");
    }

    fn decreases(&mut self, d: &Decreases, indent: usize) {
        self.open("decreases", &d.span);
        for e in &d.exprs {
            self.push(" ");
            self.expr(e, indent);
        }
        self.push(")");
    }

    fn loop_specs(&mut self, invariants: &[Expr], decreases: &Option<Decreases>, indent: usize) {
        for inv in invariants {
            self.push(" (invariant ");
            self.expr(inv, indent);
            self.push(")");
        }
        if let Some(d) = decreases {
            self.push(" ");
            self.decreases(d, indent);
        }
    }

    fn pattern(&mut self, p: &Pattern) {
        match &p.kind {
            PatternKind::Wildcard => {
                self.open("_", &p.span);
                self.push(")");
            }
            PatternKind::Variant { name, binders } => {
                self.open("variant", &p.span);
                self.push(" ");
                self.push(name);
                if let Some(bs) = binders {
                    self.push(" (");
                    self.push(&bs.join(" "));
                    self.push(")");
                }
                self.push(")");
            }
            PatternKind::Tag { tag, binder } => {
                self.open("tag", &p.span);
                self.push(" ");
                self.push(tag.keyword());
                if let Some(b) = binder {
                    self.push(" ");
                    self.push(b);
                }
                self.push(")");
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, indent: usize) {
        match s {
            Stmt::Let {
                name,
                ty,
                init,
                span,
            } => self.let_stmt("let", name, ty, init, span, indent),
            Stmt::GhostLet {
                name,
                ty,
                init,
                span,
            } => self.let_stmt("ghost_let", name, ty, init, span, indent),
            Stmt::Assign { lhs, rhs, span } => {
                self.open("assign", span);
                self.push(" ");
                self.expr(lhs, indent);
                self.push(" ");
                self.expr(rhs, indent);
                self.push(")");
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                span,
            } => {
                self.open("if", span);
                self.push(" ");
                self.expr(cond, indent);
                self.push(" ");
                self.block(then_block, indent);
                match else_block {
                    None => {}
                    Some(ElseBranch::Else(b)) => {
                        self.push(" else ");
                        self.block(b, indent);
                    }
                    Some(ElseBranch::ElseIf(s)) => {
                        self.push(" elseif ");
                        self.stmt(s, indent);
                    }
                }
                self.push(")");
            }
            Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span,
            } => {
                self.open("if_let", span);
                let pat = match pattern {
                    LetPattern::UnwrapChecked => "unwrap_checked",
                    LetPattern::Some => "some",
                    LetPattern::Ok => "ok",
                    LetPattern::Err => "err",
                };
                self.push(&format!(" {} {} ", pat, name));
                self.expr(expr, indent);
                self.push(" ");
                self.block(then_block, indent);
                if let Some(n) = else_name {
                    self.push(&format!(" else_name {}", n));
                }
                if let Some(b) = else_block {
                    self.push(" else ");
                    self.block(b, indent);
                }
                self.push(")");
            }
            Stmt::Match {
                scrutinee,
                arms,
                if_let,
                span,
            } => {
                self.open("match", span);
                if *if_let {
                    self.push(" if_let");
                }
                self.push(" ");
                self.expr(scrutinee, indent);
                for arm in arms {
                    self.line(indent + 1);
                    self.open("arm", &arm.span);
                    self.push(" ");
                    self.pattern(&arm.pattern);
                    self.push(" ");
                    self.block(&arm.body, indent + 1);
                    self.push(")");
                }
                self.push(")");
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                span,
            } => {
                self.open("while", span);
                self.push(" ");
                self.expr(cond, indent);
                self.loop_specs(invariants, decreases, indent);
                self.push(" ");
                self.block(body, indent);
                self.push(")");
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
                self.open("for", span);
                match init {
                    None => self.push(" -"),
                    Some(ForInit::Let { name, ty, init }) => {
                        self.push(&format!(" (let {} ", name));
                        self.ty(ty);
                        self.push(" ");
                        self.expr(init, indent);
                        self.push(")");
                    }
                    Some(ForInit::Assign { lhs, rhs }) => {
                        self.push(" (assign ");
                        self.expr(lhs, indent);
                        self.push(" ");
                        self.expr(rhs, indent);
                        self.push(")");
                    }
                    Some(ForInit::Call(e)) => {
                        self.push(" (call ");
                        self.expr(e, indent);
                        self.push(")");
                    }
                }
                match cond {
                    None => self.push(" -"),
                    Some(c) => {
                        self.push(" ");
                        self.expr(c, indent);
                    }
                }
                match step {
                    None => self.push(" -"),
                    Some(ForStep::Assign { lhs, rhs }) => {
                        self.push(" (assign ");
                        self.expr(lhs, indent);
                        self.push(" ");
                        self.expr(rhs, indent);
                        self.push(")");
                    }
                    Some(ForStep::Call(e)) => {
                        self.push(" (call ");
                        self.expr(e, indent);
                        self.push(")");
                    }
                }
                self.loop_specs(invariants, decreases, indent);
                self.push(" ");
                self.block(body, indent);
                self.push(")");
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                span,
            } => {
                self.open("switch", span);
                self.push(" ");
                self.expr(expr, indent);
                for c in cases {
                    self.line(indent + 1);
                    self.open("case", &c.span);
                    self.push(" ");
                    self.cexpr(&c.value);
                    for s in &c.stmts {
                        self.line(indent + 2);
                        self.stmt(s, indent + 2);
                    }
                    self.push(")");
                }
                if let Some(stmts) = default {
                    self.line(indent + 1);
                    self.push("(default");
                    for s in stmts {
                        self.line(indent + 2);
                        self.stmt(s, indent + 2);
                    }
                    self.push(")");
                }
                self.push(")");
            }
            Stmt::Return { value, span, tail } => {
                self.open(if *tail { "become" } else { "return" }, span);
                if let Some(v) = value {
                    self.push(" ");
                    self.expr(v, indent);
                }
                self.push(")");
            }
            Stmt::Break { span } => {
                self.open("break", span);
                self.push(")");
            }
            Stmt::Continue { span } => {
                self.open("continue", span);
                self.push(")");
            }
            Stmt::Defer { body, span } => self.block_stmt("defer", body, span, indent),
            Stmt::Unsafe { body, span } => self.block_stmt("unsafe", body, span, indent),
            Stmt::Expr { expr, span } => {
                self.open("expr", span);
                self.push(" ");
                self.expr(expr, indent);
                self.push(")");
            }
            Stmt::Discard { expr, span } => {
                self.open("discard", span);
                self.push(" ");
                self.expr(expr, indent);
                self.push(")");
            }
            Stmt::Block(b) => self.block(b, indent),
            Stmt::Assert { cond, span } => {
                self.open("assert", span);
                self.push(" ");
                self.expr(cond, indent);
                self.push(")");
            }
        }
    }

    fn let_stmt(
        &mut self,
        head: &str,
        name: &str,
        ty: &TypeExpr,
        init: &Expr,
        span: &Span,
        indent: usize,
    ) {
        self.open(head, span);
        self.push(" ");
        self.push(name);
        self.push(" ");
        self.ty(ty);
        self.push(" ");
        self.expr(init, indent);
        self.push(")");
    }

    fn block_stmt(&mut self, head: &str, body: &Block, span: &Span, indent: usize) {
        self.open(head, span);
        self.push(" ");
        self.block(body, indent);
        self.push(")");
    }

    fn docs(&mut self, docs: &[String], indent: usize) {
        for d in docs {
            self.line(indent);
            self.push("(doc ");
            self.push(&quote(d));
            self.push(")");
        }
    }

    fn generics(&mut self, gs: &[TypeParam], indent: usize) {
        if gs.is_empty() {
            return;
        }
        self.line(indent);
        self.push("(generics");
        for g in gs {
            self.push(" ");
            self.open(&g.name, &g.span);
            for b in &g.bounds {
                self.push(" ");
                self.push(b);
            }
            self.push(")");
        }
        self.push(")");
    }

    fn params(&mut self, ps: &[Param], indent: usize) {
        for p in ps {
            self.line(indent);
            self.param(p);
        }
    }

    fn item(&mut self, item: &Item, indent: usize) {
        match item {
            Item::Fn(f) => self.fn_decl(f, indent),
            Item::Struct(s) => self.struct_decl(s, indent),
            Item::Enum(e) => self.enum_decl(e, indent),
            Item::Const(c) => {
                self.open("const", &c.span);
                self.push(&format!(" {} ", c.name));
                self.ty(&c.ty);
                self.push(" ");
                self.cexpr(&c.value);
                self.docs(&c.doc_comments, indent + 1);
                self.push(")");
            }
            Item::Opaque(o) => self.opaque(o, indent),
            Item::Extern(x) => {
                self.open("extern", &x.span);
                self.push(" ");
                self.push(&quote(&x.abi));
                for it in &x.items {
                    self.line(indent + 1);
                    match it {
                        ExternItem::Fn(p) => self.proto(p, indent + 1),
                        ExternItem::Struct(s) => self.struct_decl(s, indent + 1),
                        ExternItem::Enum(e) => self.enum_decl(e, indent + 1),
                        ExternItem::Opaque(o) => self.opaque(o, indent + 1),
                    }
                }
                self.push(")");
            }
            Item::Use(u) => {
                self.open("use", &u.span);
                self.push(" ");
                self.push(&u.path.join("::"));
                match &u.items {
                    UseItems::Single(n) => self.push(&format!(" single {}", n)),
                    UseItems::Multiple(ns) => self.push(&format!(" multiple ({})", ns.join(" "))),
                    UseItems::Glob => self.push(" glob"),
                    UseItems::Module => self.push(" module"),
                }
                self.push(")");
            }
            Item::Mod(m) => {
                self.open("mod", &m.span);
                self.push(" ");
                self.push(&m.name);
                if m.is_pub {
                    self.push(" pub");
                }
                if m.inline {
                    self.push(" inline");
                }
                if let Some(h) = &m.header {
                    self.line(indent + 1);
                    self.push("(header");
                    for l in &h.raw_lines {
                        self.push(" ");
                        self.push(&quote(l));
                    }
                    if let Some(v) = &h.module_name {
                        self.push(&format!(" (module {})", quote(v)));
                    }
                    for v in &h.owns {
                        self.push(&format!(" (owns {})", quote(v)));
                    }
                    if let Some(v) = &h.arch {
                        self.push(&format!(" (arch {})", quote(v)));
                    }
                    for v in &h.depends {
                        self.push(&format!(" (depends {})", quote(v)));
                    }
                    if let Some(v) = &h.threading {
                        self.push(&format!(" (threading {})", quote(v)));
                    }
                    for v in &h.invariants {
                        self.push(&format!(" (invariants {})", quote(v)));
                    }
                    self.push(")");
                }
                if let Some(items) = &m.body {
                    for it in items {
                        self.line(indent + 1);
                        self.item(it, indent + 1);
                    }
                }
                self.push(")");
            }
            Item::Impl(b) => {
                self.open("impl", &b.span);
                self.push(" ");
                self.push(&b.target);
                if let Some(t) = &b.trait_name {
                    self.push(&format!(" for {}", t));
                }
                self.docs(&b.doc_comments, indent + 1);
                for m in &b.methods {
                    self.line(indent + 1);
                    self.fn_decl(m, indent + 1);
                }
                self.push(")");
            }
            Item::Trait(t) => {
                self.open("trait", &t.span);
                self.push(" ");
                self.push(&t.name);
                self.docs(&t.doc_comments, indent + 1);
                for m in &t.methods {
                    self.line(indent + 1);
                    self.proto(m, indent + 1);
                }
                self.push(")");
            }
            Item::TypeAlias(a) => {
                self.open("type", &a.span);
                self.push(&format!(" {} ", a.name));
                self.ty(&a.ty);
                if let Some(r) = &a.refinement {
                    self.push(" where ");
                    self.expr(r, indent);
                }
                self.docs(&a.doc_comments, indent + 1);
                self.push(")");
            }
        }
    }

    fn opaque(&mut self, o: &OpaqueDecl, indent: usize) {
        self.open("opaque", &o.span);
        self.push(" ");
        self.push(&o.name);
        self.docs(&o.doc_comments, indent + 1);
        self.push(")");
    }

    fn struct_decl(&mut self, s: &StructDecl, indent: usize) {
        self.open("struct", &s.span);
        self.push(" ");
        self.push(&s.name);
        if let Some(r) = &s.repr {
            self.push(&format!(" (repr {})", repr(r)));
        }
        self.docs(&s.doc_comments, indent + 1);
        self.generics(&s.generics, indent + 1);
        for f in &s.fields {
            self.line(indent + 1);
            self.open("field", &f.span);
            self.push(&format!(" {} ", f.name));
            self.ty(&f.ty);
            self.docs(&f.doc_comments, indent + 2);
            self.push(")");
        }
        self.push(")");
    }

    fn enum_decl(&mut self, e: &EnumDecl, indent: usize) {
        self.open("enum", &e.span);
        self.push(" ");
        self.push(&e.name);
        if let Some(r) = &e.repr {
            self.push(&format!(" (repr {})", repr(r)));
        }
        self.docs(&e.doc_comments, indent + 1);
        self.generics(&e.generics, indent + 1);
        for v in &e.variants {
            self.line(indent + 1);
            self.open("variant", &v.span);
            self.push(" ");
            self.push(&v.name);
            if let Some(fs) = &v.fields {
                self.push(" (");
                self.ty_list(fs);
                self.push(")");
            }
            self.docs(&v.doc_comments, indent + 2);
            self.push(")");
        }
        self.push(")");
    }

    fn proto(&mut self, p: &FnProto, indent: usize) {
        self.open("proto", &p.span);
        self.push(" ");
        self.push(&p.name);
        if p.is_unsafe {
            self.push(" unsafe");
        }
        if p.variadic {
            self.push(" variadic");
        }
        self.docs(&p.doc_comments, indent + 1);
        self.generics(&p.generics, indent + 1);
        self.params(&p.params, indent + 1);
        self.line(indent + 1);
        self.push("(ret ");
        self.ty(&p.return_type);
        self.push("))");
    }

    fn fn_decl(&mut self, f: &FnDecl, indent: usize) {
        let i = indent + 1;
        self.open("fn", &f.span);
        self.push(" ");
        self.push(&f.name);
        if f.is_pub {
            self.push(" pub");
        }
        if f.is_unsafe {
            self.push(" unsafe");
        }
        if f.is_test {
            self.push(" test");
        }
        self.docs(&f.doc_comments, i);
        self.generics(&f.generics, i);
        self.params(&f.params, i);
        self.line(i);
        self.push("(ret ");
        self.ty(&f.return_type);
        self.push(")");
        for a in &f.annotations {
            self.line(i);
            self.push(&format!("(annotation {})", a));
        }
        for e in &f.requires {
            self.line(i);
            self.push("(requires ");
            self.expr(e, i);
            self.push(")");
        }
        for e in &f.ensures {
            self.line(i);
            self.push("(ensures ");
            self.expr(e, i);
            self.push(")");
        }
        if let Some(m) = &f.mem {
            self.line(i);
            self.push(&format!("(mem {})", m.arena));
        }
        if let Some(p) = &f.panics {
            self.line(i);
            match p {
                PanicsAnnot::Never => self.push("(panics never)"),
                PanicsAnnot::NoExplicit => self.push("(panics no_explicit)"),
                PanicsAnnot::Always => self.push("(panics always)"),
                PanicsAnnot::On(e) => {
                    self.push("(panics on ");
                    self.expr(e, i);
                    self.push(")");
                }
            }
        }
        if let Some(p) = &f.purity {
            self.line(i);
            self.push(match p {
                PurityLevel::Pure => "(purity pure)",
                PurityLevel::Effect => "(purity effect)",
                PurityLevel::Io => "(purity io)",
            });
        }
        if let Some(c) = &f.complexity {
            self.line(i);
            let shape = match c {
                BigO::Const => "1".to_string(),
                BigO::N => "n".to_string(),
                BigO::Log => "log n".to_string(),
                BigO::NLogN => "n log n".to_string(),
                BigO::NPow(k) => format!("n^{}", k),
                BigO::Exp => "2^n".to_string(),
                BigO::Other(s) => format!("other {}", s),
            };
            self.push(&format!("(complexity {})", shape));
        }
        if let Some(n) = &f.test_name {
            self.line(i);
            self.push(&format!("(test_name {})", quote(n)));
        }
        for d in &f.test_domains {
            self.line(i);
            self.push(&format!("(test_domain {} {})", d.start, d.end));
        }
        if let Some(v) = &f.verify {
            self.line(i);
            self.push(&format!("(verify {})", v));
        }
        if let Some(imp) = &f.implements {
            self.line(i);
            self.open("implements", &imp.span);
            self.push(&format!(" {})", imp.display()));
        }
        for e in &f.examples {
            self.line(i);
            self.push("(example ");
            self.expr(e, i);
            self.push(")");
        }
        if let Some(d) = &f.decreases {
            self.line(i);
            self.decreases(d, i);
        }
        self.line(i);
        self.block(&f.body, i);
        self.push(")");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_and_tree() {
        let src = "/// one\nfn f(x: i32) -> i32 {\n    return x + 1 + 2;\n}\n";
        let toks = dump_tokens(src);
        assert!(toks.starts_with("line_comment 0 7\nfn 8 10\nident 11 12\n"));
        assert!(toks.ends_with("eof 54 54\n"));
        let tree = dump_ast(src, true);
        assert!(tree.starts_with("(fn@8:53 f\n  (doc \"one\")\n  (param@13:19 x i32)\n"));
        assert!(tree.contains("(return@34:51 (bin@41:50 + (paren@41:46 (bin@41:46 + "));
        assert_eq!(dump_ast("fn (", true), "error\n");
        let bare = dump_ast("fn f() {}", false);
        assert_eq!(bare, "(fn f\n  (ret void)\n  (block))\n");
    }
}
