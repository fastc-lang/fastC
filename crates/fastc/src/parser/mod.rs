//! Parser for FastC

mod decl;
mod expr;

pub(crate) use expr::chainable;
mod spec;
mod stmt;
mod types;

use crate::ast::File;
use crate::diag::CompileError;
use crate::lexer::{Span, Spanned, Token};

/// Parser state
pub struct Parser<'a> {
    tokens: &'a [Spanned<Token>],
    pos: usize,
    source: &'a str,
    _filename: &'a str,
    /// Offset of `source` in the token spans (see
    /// [`crate::diag::files`]); 0 for the entry file.
    base: usize,
    /// Start of the line holding the `fn` keyword of the function whose
    /// body is being parsed, where a misplaced contract is moved to
    /// (#96).
    fn_line_start: Option<usize>,
    /// `(span to delete, clause text)` of each declaration annotation
    /// found inside the current function's body, in source order.
    misplaced: Vec<(Span, String)>,
    /// Errors that do not stop parsing (misplaced contracts), reported
    /// when the file has been parsed.
    deferred: Vec<CompileError>,
    /// Parsing an `if let` scrutinee outside any delimiter, where `{`
    /// opens the then block rather than a struct literal (#137).
    no_struct_lit: bool,
    /// `test "name" { }` blocks parsed so far, numbering their functions.
    test_blocks: usize,
    /// Parsing a contract or other spec-layer expression (`@requires`,
    /// `@ensures`, `@assert`, `@invariant`, `@example`, `where`): the
    /// body shorthand of RFC 0010 (operator chains) is not accepted there.
    spec_expr: bool,
    /// Predicates allow implication and retain ordinary operator chains.
    pred_expr: bool,
    /// Keep the surface form of the source for the formatter: a
    /// parenthesised condition keeps its `Expr::Paren`. Without it (every
    /// other caller), `if (c)` and `if c` parse to the same tree.
    surface: bool,
    /// Closures parsed so far. Desugaring numbers the functions it lifts
    /// them to across the whole program, so a module file holding one
    /// is never checked from its interface alone (RFC 0015 phase 1).
    closures: usize,
}

impl<'a> Parser<'a> {
    /// Create a new parser
    pub fn new(tokens: &'a [Spanned<Token>], source: &'a str, filename: &'a str) -> Self {
        Self {
            tokens,
            pos: 0,
            source,
            _filename: filename,
            base: 0,
            fn_line_start: None,
            misplaced: Vec::new(),
            deferred: Vec::new(),
            no_struct_lit: false,
            test_blocks: 0,
            spec_expr: false,
            pred_expr: false,
            surface: false,
            closures: 0,
        }
    }

    /// The number of closures parsed so far.
    pub fn closures(&self) -> usize {
        self.closures
    }

    /// Keep the surface form of the source (for `fastc fmt`): `if (c)`
    /// keeps the parentheses around `c` as an `Expr::Paren`, so the
    /// formatter can print the form that was written (RFC 0010).
    pub fn keep_surface(mut self) -> Self {
        self.surface = true;
        self
    }

    /// A parser for tokens whose spans were shifted by `base`
    /// ([`crate::diag::files::shift_tokens`]).
    pub fn with_base(mut self, base: usize) -> Self {
        self.base = base;
        self
    }

    /// Offset (in token-span terms) of the start of the line holding
    /// `offset`.
    fn line_start(&self, offset: usize) -> usize {
        let rel = offset.saturating_sub(self.base).min(self.source.len());
        self.base + self.source[..rel].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Offset of the `\n` ending the line holding `offset` (or the end of
    /// the source).
    fn line_end(&self, offset: usize) -> usize {
        let rel = offset.saturating_sub(self.base).min(self.source.len());
        self.base
            + self.source[rel..]
                .find('\n')
                .map_or(self.source.len(), |i| rel + i)
    }

    /// Length of the source text.
    fn source_len(&self) -> usize {
        self.source.len()
    }

    /// The source text of a (shifted) token span.
    fn text(&self, span: &Span) -> Option<&'a str> {
        let start = span.start.checked_sub(self.base)?;
        let end = span.end.checked_sub(self.base)?;
        self.source.get(start..end)
    }

    fn domain_bound(&mut self) -> Result<i32, CompileError> {
        let negative = self.check(&Token::Minus);
        if negative {
            self.advance();
        }
        let Token::IntLit(n) = *self.current() else {
            return Err(self.error("expected an i32 literal for a test domain"));
        };
        let value = i32::try_from(if negative { -n } else { n })
            .map_err(|_| self.error("test domain bound outside i32"))?;
        self.advance();
        Ok(value)
    }

    /// A named test, optionally with a Cartesian product of i32 ranges.
    fn parse_test_block(
        &mut self,
        name: String,
        start: usize,
    ) -> Result<crate::ast::FnDecl, CompileError> {
        let mut params = Vec::new();
        let mut test_domains = Vec::new();
        if self.check(&Token::LParen) {
            self.advance();
            let mut count = 1_u64;
            loop {
                let span = self.current_span();
                let name = self.expect_ident()?;
                if params.iter().any(|p: &crate::ast::Param| p.name == name) {
                    return Err(self.error("duplicate test domain parameter"));
                }
                if !matches!(self.current(), Token::Ident(s) if s == "in") {
                    return Err(self.error("expected 'in' before test domain"));
                }
                self.advance();
                let lo = self.domain_bound()?;
                self.consume(&Token::DotDot, "expected '..' in test domain")?;
                let hi = self.domain_bound()?;
                if lo >= hi {
                    return Err(self.error("empty test domain"));
                }
                count *= u64::from(hi.abs_diff(lo));
                if count > 65536 {
                    return Err(self.error("exhaustive test exceeds 65536 combinations"));
                }
                if params.len() == 16 {
                    return Err(self.error("at most 16 test domains are allowed"));
                }
                params.push(crate::ast::Param {
                    name,
                    span,
                    ty: crate::ast::TypeExpr::Primitive(crate::ast::PrimitiveType::I32),
                });
                test_domains.push(lo..hi);
                if !self.check(&Token::Comma) {
                    break;
                }
                self.advance();
            }
            self.consume(&Token::RParen, "expected ')' after test domains")?;
        }
        let fn_line = self.line_start(start);
        let outer_fn = self.fn_line_start.replace(fn_line);
        let outer_misplaced = std::mem::take(&mut self.misplaced);
        let body = self.parse_block();
        self.move_misplaced_contracts(fn_line);
        self.fn_line_start = outer_fn;
        self.misplaced = outer_misplaced;
        let body = body?;
        let end = self.previous_span().end;
        let n = self.test_blocks;
        self.test_blocks += 1;
        Ok(crate::ast::FnDecl {
            is_pub: false,
            is_unsafe: false,
            name: format!("{}{}", crate::ast::TEST_BLOCK_PREFIX, n),
            generics: Vec::new(),
            params,
            test_domains,
            return_type: crate::ast::TypeExpr::Void,
            body,
            span: start..end,
            doc_comments: Vec::new(),
            annotations: Vec::new(),
            requires: Vec::new(),
            ensures: Vec::new(),
            mem: None,
            panics: None,
            purity: None,
            complexity: None,
            is_test: true,
            test_name: Some(name),
            verify: None,
            implements: None,
            examples: Vec::new(),
            decreases: None,
        })
    }

    fn check_entry_size(&self) -> Result<(), CompileError> {
        if self.base == 0 && self.source.len() >= crate::diag::files::MODULE_BASE {
            return Err(CompileError::parse(
                "entry source must be smaller than 256 MiB to keep module spans separate",
                0..0,
                "",
            ));
        }
        Ok(())
    }

    /// Parse a complete file
    pub fn parse_file(&mut self) -> Result<File, CompileError> {
        self.check_entry_size()?;
        // A string literal with an unsupported escape (#246).
        if let Some(t) = self
            .tokens
            .iter()
            .find(|t| matches!(t.node, crate::lexer::Token::InvalidString(_)))
            && let crate::lexer::Token::InvalidString(message) = &t.node
        {
            return Err(CompileError::parse_with_hint(
                message.clone(),
                t.span.clone(),
                self.source,
                format!(
                    "fastC string literals support the escapes {}; for any other byte \
                     write its value instead (for example `cast(u8, 255)` pushed onto a \
                     `Vec[u8]`)",
                    crate::lexer::token::STRING_ESCAPES
                ),
            ));
        }
        // A character literal that spells no code point (RFC 0022).
        if let Some(t) = self
            .tokens
            .iter()
            .find(|t| matches!(t.node, crate::lexer::Token::InvalidChar(_)))
            && let crate::lexer::Token::InvalidChar(message) = &t.node
        {
            return Err(CompileError::parse_with_hint(
                message.clone(),
                t.span.clone(),
                self.source,
                format!(
                    "a character literal is one character or one escape ({}) between single \
                     quotes, such as `'a'` or `'\\n'`; a surrogate or any other value is \
                     written as an integer (`0xD800`)",
                    crate::lexer::token::CHAR_ESCAPES
                ),
            ));
        }
        self.reserved_for_later()?;
        let mut items = Vec::new();

        while !self.is_at_end() {
            // B3 contextual keyword: `test { fn ... fn ... }` flattens
            // into individual top-level fns each marked `is_test=true`.
            // We hijack `Ident("test") {` before falling through to
            // parse_item so user-defined `fn test() { ... }` still
            // parses correctly (parse_item handles the fn case).
            if matches!(self.current(), crate::lexer::Token::Ident(s) if s == "test") {
                let saved = self.pos;
                let start = self.current_span().start;
                self.advance();
                if let crate::lexer::Token::StringLit(name) = self.current().clone()
                    && matches!(
                        self.tokens.get(self.pos + 1).map(|t| &t.node),
                        Some(Token::LBrace | Token::LParen)
                    )
                {
                    // Since 1.5 (#190): `test "name" { statements }`, a
                    // test function with a display name.
                    self.advance();
                    items.push(crate::ast::Item::Fn(self.parse_test_block(name, start)?));
                    continue;
                }
                if self.check(&crate::lexer::Token::LBrace) {
                    self.advance();
                    while !self.check(&crate::lexer::Token::RBrace) && !self.is_at_end() {
                        let it = self.parse_item()?;
                        match it {
                            crate::ast::Item::Fn(mut f) => {
                                f.is_test = true;
                                items.push(crate::ast::Item::Fn(f));
                            }
                            _ => {
                                return Err(self.error(
                                    "only `fn` declarations are allowed inside a `test { }` block",
                                ));
                            }
                        }
                    }
                    self.consume(
                        &crate::lexer::Token::RBrace,
                        "expected '}' to close test block",
                    )?;
                    continue;
                } else {
                    self.pos = saved;
                }
            }
            match self.parse_item() {
                Ok(item) => items.push(item),
                Err(e) if !self.deferred.is_empty() => {
                    let mut errors = std::mem::take(&mut self.deferred);
                    errors.push(e);
                    return Err(CompileError::multiple(errors));
                }
                Err(e) => return Err(e),
            }
        }

        if !self.deferred.is_empty() {
            return Err(CompileError::multiple(std::mem::take(&mut self.deferred)));
        }
        Ok(File { items })
    }

    // Token access helpers

    fn current(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .map(|t| &t.node)
            .unwrap_or(&Token::Eof)
    }

    /// The token `n` positions after the current one (`Eof` past the end).
    fn peek_at(&self, n: usize) -> &Token {
        self.tokens
            .get(self.pos + n)
            .map(|t| &t.node)
            .unwrap_or(&Token::Eof)
    }

    fn current_span(&self) -> Span {
        self.tokens
            .get(self.pos)
            .map(|t| t.span.clone())
            .unwrap_or(self.base + self.source.len()..self.base + self.source.len())
    }

    fn advance(&mut self) -> &Token {
        if !self.is_at_end() {
            self.pos += 1;
        }
        self.previous()
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.pos.saturating_sub(1)].node
    }

    fn previous_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span.clone()
    }

    fn is_at_end(&self) -> bool {
        matches!(self.current(), Token::Eof)
    }

    fn check(&self, token: &Token) -> bool {
        std::mem::discriminant(self.current()) == std::mem::discriminant(token)
    }

    fn consume(&mut self, expected: &Token, message: &str) -> Result<(), CompileError> {
        if self.check(expected) {
            self.advance();
            Ok(())
        } else {
            // C-phase fix-it backfill: when the parser was expecting
            // a semicolon and didn't find one, register a structured
            // Fixit that inserts `;` at the end of the previous
            // token's span. `fastc fix` will apply this mechanically.
            // The missing-`;` case is the single highest-frequency
            // parser diagnostic in agent-loop usage; a one-keystroke
            // mechanical fix is the wedge here.
            if matches!(expected, Token::Semi) {
                let prev = self.previous_span();
                crate::fixit::registry::push(crate::fixit::Fixit::new(
                    prev.end..prev.end,
                    ";",
                    "insert missing ';'",
                ));
            }
            Err(self.error(message))
        }
    }

    /// Consume any consecutive `///` doc-comment tokens at the current
    /// position. Returns the doc text (with `///` and one optional leading
    /// space stripped) for each line, in source order.
    fn collect_doc_comments(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Token::LineComment(text) = self.current().clone() {
            if crate::lexer::is_doc_comment(&text) {
                out.push(crate::lexer::doc_comment_text(&text));
                self.advance();
            } else {
                // Should not occur — non-doc line comments are filtered out
                // before the parser sees them.
                self.advance();
            }
        }
        out
    }

    /// `///` lines collected before something that can't carry them (the
    /// closing `}` of a struct, an enum or a block): an error, since 1.6
    /// (RFC 0022) the parser keeps every doc comment it accepts.
    fn dangling_docs(&self, docs: &[String], what: &str) -> Result<(), CompileError> {
        if docs.is_empty() || !self.check(&Token::RBrace) {
            return Ok(());
        }
        Err(CompileError::parse_with_hint(
            format!("a `///` doc comment documents the next {what}, but none follows"),
            self.current_span(),
            self.source,
            "write `//` for a comment that documents nothing",
        ))
    }

    fn error(&self, message: &str) -> CompileError {
        // `untrusted` (RFC 0025) is a keyword since 1.6 and was a name
        // before: whatever the parser expected there, say so, like the
        // float keywords in `expect_ident`.
        if matches!(self.current(), Token::Untrusted) {
            return CompileError::parse_with_hint(
                message,
                self.current_span(),
                self.source,
                "`untrusted` is a keyword since 1.6 (RFC 0025: untrusted data); rename it, \
                 `fastc fix` can do it",
            );
        }
        CompileError::parse(message, self.current_span(), self.source)
    }

    /// The name a declaration binds in the type namespace (a struct,
    /// enum, opaque type, alias, trait or type parameter). The type names
    /// a later release adds to the prelude are reserved (RFC 0031).
    fn expect_type_binding(&mut self) -> Result<String, CompileError> {
        let span = self.current_span();
        let name = self.expect_ident()?;
        if let Some((_, feature)) = crate::lexer::token::RESERVED_TYPE_NAMES
            .iter()
            .find(|(reserved, _)| *reserved == name)
        {
            return Err(CompileError::parse_with_hint(
                format!(
                    "`{name}` is reserved for a later release ({feature}): a program can't \
                     define a type with this name"
                ),
                span,
                self.source,
                format!("rename it, for example to `{name}_2`, and its uses with it"),
            ));
        }
        Ok(name)
    }

    /// RFC 0031: a keyword or annotation that 2.0 reserves for a later
    /// release, wherever it is. No production accepts one, so the first
    /// is the error, before any parse error it would cause.
    fn reserved_for_later(&self) -> Result<(), CompileError> {
        for t in self.tokens {
            if let Some((word, feature)) = t.node.reserved_keyword() {
                return Err(CompileError::parse_with_hint(
                    format!(
                        "`{word}` is reserved for 2.1 ({feature}); rename it \u{2014} `fastc fix` can"
                    ),
                    t.span.clone(),
                    self.source,
                    format!(
                        "`fastc fix` renames each `{word}` in the file to `{word}_2` (or the \
                         next free suffix); rename a public name in the files that use it too"
                    ),
                ));
            }
            if let Token::AtReserved(name) = &t.node {
                let feature = crate::lexer::token::RESERVED_ANNOTATIONS
                    .iter()
                    .find(|(reserved, _)| reserved == name)
                    .map_or("a later feature", |(_, feature)| feature);
                return Err(CompileError::parse_with_hint(
                    format!("`@{name}` is reserved for a later release ({feature})"),
                    t.span.clone(),
                    self.source,
                    format!("remove it: fastC does not implement `@{name}` yet"),
                ));
            }
        }
        Ok(())
    }

    fn expect_ident(&mut self) -> Result<String, CompileError> {
        match self.current().clone() {
            Token::Ident(name) => {
                self.advance();
                Ok(name)
            }
            // The float keywords of RFC 0020 (since 1.6) were names before.
            tok @ (Token::IsNan
            | Token::IsFinite
            | Token::Signbit
            | Token::BitCast
            | Token::F32Ieee
            | Token::F64Ieee) => Err(CompileError::parse_with_hint(
                "expected identifier",
                self.current_span(),
                self.source,
                format!(
                    "`{}` is a keyword since 1.6 (RFC 0020: IEEE floats); pick another name",
                    tok
                ),
            )),
            _ => Err(self.error("expected identifier")),
        }
    }

    /// Like `expect_ident` but also accepts primitive type keywords, useful
    /// for positions where either a user-named type or a built-in primitive
    /// is valid (e.g. the target of `impl Trait for ___`).
    fn expect_type_name(&mut self) -> Result<String, CompileError> {
        let name = match self.current() {
            Token::Ident(name) => name.clone(),
            Token::I8 => "i8".to_string(),
            Token::I16 => "i16".to_string(),
            Token::I32 => "i32".to_string(),
            Token::I64 => "i64".to_string(),
            Token::U8 => "u8".to_string(),
            Token::U16 => "u16".to_string(),
            Token::U32 => "u32".to_string(),
            Token::U64 => "u64".to_string(),
            Token::F32 => "f32".to_string(),
            Token::F64 => "f64".to_string(),
            Token::F32Ieee => "f32ieee".to_string(),
            Token::F64Ieee => "f64ieee".to_string(),
            Token::Bool => "bool".to_string(),
            Token::Usize => "usize".to_string(),
            Token::Isize => "isize".to_string(),
            _ => return Err(self.error("expected type name")),
        };
        self.advance();
        Ok(name)
    }
}
