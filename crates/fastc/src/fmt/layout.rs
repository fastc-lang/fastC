//! Source-layout facts the formatter needs but the AST does not carry.
//!
//! The parser keeps everything that affects meaning, but a few things a
//! formatter must reproduce verbatim never reach the AST:
//!
//! * free comments (`//`, `/* */`, and `//!` / `///` lines the parser
//!   does not attach to anything),
//! * the order in which a function's attribute clauses were written
//!   (`@ensures` before `@requires`, flags interleaved with contracts),
//! * the `pub` modifier on items other than `mod`,
//! * which functions were written inside an inline `test { }` block
//!   (the parser flattens them into ordinary `is_test` functions).
//!
//! [`Layout::scan`] recovers these from the token stream in one pass so
//! the printer can emit them without changing the AST every compiler
//! pass consumes. Everything is keyed by byte offsets that match the
//! spans the parser records.

use std::collections::{HashMap, HashSet};

use crate::lexer::{Lexer, Span, Spanned, Token, is_doc_comment, is_inner_doc};

/// A comment the AST does not represent, which the printer must emit.
#[derive(Debug, Clone)]
pub(super) struct FreeComment {
    pub text: String,
    pub span: Span,
}

/// One attribute clause written before a function, in source order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AttrKind {
    /// `@noalloc` / `@nodiverg` / `@pure` / `@terminates` (the flag name,
    /// without `@`).
    Flag(&'static str),
    Requires,
    Ensures,
    Mem,
    Stack,
    Panics,
    Purity,
    Complexity,
    Test,
    Verify,
    Implements,
    /// `@example(f(args) == value)` (#180).
    Example,
    /// `@alloc(none)` / `@alloc(bounded)` (#295).
    Alloc,
    /// `@decreases(e, ...)` on a function (#294).
    Decreases,
}

/// A numeric literal as written (`0xFF`, `1_000`, `1e-7`). The AST keeps
/// only the value; the printer reuses the spelling.
#[derive(Debug, Clone)]
pub(super) struct Literal {
    pub start: usize,
    pub value: LitValue,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LitValue {
    Int(i128),
    Float(f64),
}

#[derive(Debug, Clone)]
pub(super) struct AttrClause {
    pub kind: AttrKind,
    pub span: Span,
}

/// Layout facts for one source file. See the module docs.
#[derive(Debug, Default)]
pub(super) struct Layout {
    /// Free comments, sorted by position.
    pub comments: Vec<FreeComment>,
    /// Attribute clauses of each function, keyed by both the offset of
    /// its `fn` keyword and the offset of its first clause (top-level
    /// functions record their span from `fn`, impl methods from the
    /// first clause).
    pub fn_attrs: HashMap<usize, Vec<AttrClause>>,
    /// Offsets of item keywords (`fn`, `struct`, `const`, ...) that were
    /// preceded by `pub`.
    pub pub_items: HashSet<usize>,
    /// Spans of top-level `test { ... }` blocks.
    pub test_blocks: Vec<Span>,
    /// Numeric literals, sorted by position.
    pub literals: Vec<Literal>,
}

fn is_comment(tok: &Token) -> bool {
    matches!(tok, Token::LineComment(_) | Token::BlockComment(_))
}

/// A comment the parser never sees (stripped before parsing).
fn is_plain_comment(tok: &Token) -> bool {
    match tok {
        Token::BlockComment(_) => true,
        Token::LineComment(t) => !is_doc_comment(t) && !is_inner_doc(t),
        _ => false,
    }
}

fn attr_kind(tok: &Token) -> Option<AttrKind> {
    Some(match tok {
        Token::AtNoalloc => AttrKind::Flag("noalloc"),
        Token::AtNodiverg => AttrKind::Flag("nodiverg"),
        Token::AtAlloc => AttrKind::Alloc,
        Token::AtTerminates => AttrKind::Flag("terminates"),
        Token::AtDecreases => AttrKind::Decreases,
        Token::AtValidator => AttrKind::Flag("validator"),
        Token::AtExportChecked => AttrKind::Flag("export_checked"),
        Token::AtOverflow => AttrKind::Flag("overflow(wrap)"),
        Token::AtPure => AttrKind::Flag("pure"),
        Token::AtStub => AttrKind::Flag("stub"),
        Token::AtRequires => AttrKind::Requires,
        Token::AtEnsures => AttrKind::Ensures,
        Token::AtMem => AttrKind::Mem,
        Token::AtStack => AttrKind::Stack,
        Token::AtPanics => AttrKind::Panics,
        Token::AtPurity => AttrKind::Purity,
        Token::AtComplexity => AttrKind::Complexity,
        Token::AtTest => AttrKind::Test,
        Token::AtVerify => AttrKind::Verify,
        Token::AtImplements => AttrKind::Implements,
        Token::AtExample => AttrKind::Example,
        _ => return None,
    })
}

impl Layout {
    /// Scan `source`. Lexing never fails hard; any token the lexer cannot
    /// classify simply does not match the patterns below.
    pub fn scan(source: &str) -> Self {
        let all: Vec<Spanned<Token>> = Lexer::new(source)
            .take_while(|t| !matches!(t.node, Token::Eof))
            .collect();
        // Indices of tokens the parser sees: everything except plain
        // comments. `///` and `//!` lines stay, as in `strip_comments`.
        let parsed: Vec<usize> = (0..all.len())
            .filter(|&i| !is_plain_comment(&all[i].node))
            .collect();
        // Indices of code tokens (no comments of any kind).
        let code: Vec<usize> = (0..all.len())
            .filter(|&i| !is_comment(&all[i].node))
            .collect();

        let mut owned: HashSet<usize> = HashSet::new();
        Self::own_module_headers(&all, &parsed, &mut owned);
        Self::own_doc_comments(&all, &parsed, &mut owned);

        let comments = all
            .iter()
            .enumerate()
            .filter(|(i, t)| is_comment(&t.node) && !owned.contains(i))
            .map(|(_, t)| FreeComment {
                text: match &t.node {
                    Token::LineComment(s) => s.trim_end().to_string(),
                    Token::BlockComment(s) => s.clone(),
                    _ => unreachable!(),
                },
                span: t.span.clone(),
            })
            .collect();

        let literals = all
            .iter()
            .filter_map(|t| {
                let value = match t.node {
                    Token::IntLit(n) | Token::HexLit(n) | Token::BinLit(n) | Token::OctLit(n) => {
                        LitValue::Int(n)
                    }
                    Token::FloatLit(f) => LitValue::Float(f),
                    // A character literal is an integer literal spelled as
                    // a character (RFC 0022): its spelling is kept too.
                    Token::CharLit(c) => LitValue::Int(i128::from(c)),
                    _ => return None,
                };
                Some(Literal {
                    start: t.span.start,
                    value,
                    text: source.get(t.span.clone())?.to_string(),
                })
            })
            .collect();

        let code_toks: Vec<&Spanned<Token>> = code.iter().map(|&i| &all[i]).collect();
        let mut layout = Layout {
            comments,
            literals,
            ..Layout::default()
        };
        layout.scan_code(&code_toks);
        layout
    }

    /// `mod name {` followed by `//!` lines: those lines are parsed into
    /// `ModDecl::header` and printed from there.
    fn own_module_headers(all: &[Spanned<Token>], parsed: &[usize], owned: &mut HashSet<usize>) {
        for w in 0..parsed.len().saturating_sub(2) {
            let (a, b, c) = (parsed[w], parsed[w + 1], parsed[w + 2]);
            if !(matches!(all[a].node, Token::Mod)
                && matches!(all[b].node, Token::Ident(_))
                && matches!(all[c].node, Token::LBrace))
            {
                continue;
            }
            for &i in &parsed[w + 3..] {
                match &all[i].node {
                    Token::LineComment(t) if is_inner_doc(t) => {
                        owned.insert(i);
                    }
                    _ => break,
                }
            }
        }
    }

    /// `///` lines directly before an item that stores doc comments
    /// (fn, struct, enum, const, trait, impl, opaque, and since 1.6 a
    /// struct field, an enum variant, a method or an extern item, which
    /// start with a name or one of those keywords) are printed from the
    /// AST.
    /// Before any other item the parser discards them, so they stay free
    /// comments and are printed verbatim.
    fn own_doc_comments(all: &[Spanned<Token>], parsed: &[usize], owned: &mut HashSet<usize>) {
        let mut w = 0;
        while w < parsed.len() {
            let i = parsed[w];
            let is_line = |i: usize| matches!(all[i].node, Token::LineComment(_));
            if !is_line(i) || owned.contains(&i) {
                w += 1;
                continue;
            }
            // Maximal run of doc / inner-doc lines (collect_doc_comments).
            let run_start = w;
            while w < parsed.len() && is_line(parsed[w]) && !owned.contains(&parsed[w]) {
                w += 1;
            }
            // Skip attribute clauses and modifiers to find the keyword.
            let mut k = w;
            while let Some(&j) = parsed.get(k) {
                let tok = &all[j].node;
                if attr_kind(tok).is_some() || matches!(tok, Token::AtRepr) {
                    k += 1;
                    if matches!(parsed.get(k).map(|&j| &all[j].node), Some(Token::LParen)) {
                        let mut depth = 0usize;
                        while let Some(&j) = parsed.get(k) {
                            match all[j].node {
                                Token::LParen => depth += 1,
                                Token::RParen => {
                                    depth -= 1;
                                    if depth == 0 {
                                        k += 1;
                                        break;
                                    }
                                }
                                _ => {}
                            }
                            k += 1;
                        }
                    }
                } else if matches!(tok, Token::Pub | Token::Unsafe) {
                    k += 1;
                } else {
                    break;
                }
            }
            let carries_docs = match parsed.get(k).map(|&j| &all[j].node) {
                Some(
                    Token::Fn
                    | Token::Struct
                    | Token::Enum
                    | Token::Const
                    | Token::Trait
                    | Token::Impl
                    | Token::Opaque,
                ) => true,
                // `type Name = ...;`, `pred name(...) = e;` (RFC 0023) and,
                // in a spec file, `spec fn` (contextual keywords); a struct
                // field or an enum variant (RFC 0022). The parser accepts
                // `///` before a name nowhere else.
                Some(Token::Ident(_)) => true,
                _ => false,
            };
            if carries_docs {
                for &j in &parsed[run_start..w] {
                    if let Token::LineComment(t) = &all[j].node
                        && is_doc_comment(t)
                    {
                        owned.insert(j);
                    }
                }
            }
        }
    }

    /// Attribute order, `pub` modifiers and test blocks, from code tokens.
    fn scan_code(&mut self, toks: &[&Spanned<Token>]) {
        let mut depth = 0usize;
        let mut i = 0;
        while i < toks.len() {
            let tok = &toks[i].node;
            match tok {
                Token::LBrace => depth += 1,
                Token::RBrace => depth = depth.saturating_sub(1),
                Token::Pub => {
                    let mut k = i + 1;
                    while matches!(toks.get(k).map(|t| &t.node), Some(Token::Unsafe)) {
                        k += 1;
                    }
                    if let Some(t) = toks.get(k) {
                        self.pub_items.insert(t.span.start);
                    }
                }
                Token::Ident(name)
                    if depth == 0
                        && name == "test"
                        && matches!(toks.get(i + 1).map(|t| &t.node), Some(Token::LBrace)) =>
                {
                    if let Some(end) = matching_brace(toks, i + 1) {
                        self.test_blocks
                            .push(toks[i].span.start..toks[end].span.end);
                    }
                }
                _ => {}
            }
            let starts_run = attr_kind(tok).is_some() || matches!(tok, Token::AtRepr);
            if starts_run {
                let run_start = toks[i].span.start;
                let mut clauses = Vec::new();
                let mut k = i;
                while let Some(t) = toks.get(k) {
                    let kind = attr_kind(&t.node);
                    if kind.is_none() && !matches!(t.node, Token::AtRepr) {
                        break;
                    }
                    let start = t.span.start;
                    let mut end = t.span.end;
                    k += 1;
                    if matches!(toks.get(k).map(|t| &t.node), Some(Token::LParen))
                        && let Some(close) = matching_paren(toks, k)
                    {
                        end = toks[close].span.end;
                        k = close + 1;
                    }
                    if let Some(kind) = kind {
                        clauses.push(AttrClause {
                            kind,
                            span: start..end,
                        });
                    }
                }
                let mut f = k;
                while matches!(
                    toks.get(f).map(|t| &t.node),
                    Some(Token::Pub | Token::Unsafe)
                ) {
                    f += 1;
                }
                // `spec fn` in a spec file (#24): the declaration starts at
                // `spec`.
                let is_spec = matches!(toks.get(f).map(|t| &t.node), Some(Token::Ident(w)) if w == "spec")
                    && matches!(toks.get(f + 1).map(|t| &t.node), Some(Token::Fn));
                if is_spec || matches!(toks.get(f).map(|t| &t.node), Some(Token::Fn)) {
                    self.fn_attrs.insert(toks[f].span.start, clauses.clone());
                    self.fn_attrs.insert(run_start, clauses);
                }
                // Brace depth is unaffected by attribute clauses.
                i = k;
                continue;
            }
            i += 1;
        }
    }

    /// Clauses recorded for the function whose span starts at `start`.
    pub fn attrs_for(&self, start: usize) -> &[AttrClause] {
        self.fn_attrs.get(&start).map_or(&[], Vec::as_slice)
    }

    /// The spelling of the literal with `value` starting exactly at `start`.
    pub fn literal_at(&self, start: usize, value: LitValue) -> Option<&str> {
        let i = self
            .literals
            .binary_search_by_key(&start, |l| l.start)
            .ok()?;
        let lit = &self.literals[i];
        (lit.value == value).then_some(lit.text.as_str())
    }

    /// The first literal with `value` in `scope` at or after `from`: its
    /// index in source order and its spelling. Constant expressions are
    /// printed in source order, so the printer walks them with this.
    pub fn literal_from(
        &self,
        scope: &Span,
        from: usize,
        value: LitValue,
    ) -> Option<(usize, &str)> {
        let first = self
            .literals
            .partition_point(|l| l.start < scope.start.max(from));
        self.literals[first..]
            .iter()
            .take_while(|l| l.start < scope.end)
            .find(|l| l.value == value)
            .map(|l| (l.start, l.text.as_str()))
    }

    /// The spelling of literals with `value` inside `scope`, if they all
    /// share one spelling. Used for constant expressions, which carry no
    /// spans of their own.
    pub fn literal_in(&self, scope: &Span, value: LitValue) -> Option<&str> {
        let from = self.literals.partition_point(|l| l.start < scope.start);
        let mut found: Option<&str> = None;
        for lit in self.literals[from..]
            .iter()
            .take_while(|l| l.start < scope.end)
            .filter(|l| l.value == value)
        {
            match found {
                Some(t) if t != lit.text => return None,
                _ => found = Some(&lit.text),
            }
        }
        found
    }

    /// The `test { }` block containing `pos`, if any.
    pub fn test_block_at(&self, pos: usize) -> Option<Span> {
        self.test_blocks
            .iter()
            .find(|s| s.start <= pos && pos < s.end)
            .cloned()
    }
}

fn matching_brace(toks: &[&Spanned<Token>], open: usize) -> Option<usize> {
    matching(
        toks,
        open,
        |t| matches!(t, Token::LBrace),
        |t| matches!(t, Token::RBrace),
    )
}

fn matching_paren(toks: &[&Spanned<Token>], open: usize) -> Option<usize> {
    matching(
        toks,
        open,
        |t| matches!(t, Token::LParen),
        |t| matches!(t, Token::RParen),
    )
}

fn matching(
    toks: &[&Spanned<Token>],
    open: usize,
    is_open: impl Fn(&Token) -> bool,
    is_close: impl Fn(&Token) -> bool,
) -> Option<usize> {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        if is_open(&t.node) {
            depth += 1;
        } else if is_close(&t.node) {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}
