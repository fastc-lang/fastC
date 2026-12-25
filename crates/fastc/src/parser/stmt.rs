//! Statement parsing

use crate::ast::{
    BinOp, Block, Case, ElseBranch, Expr, ForInit, ForStep, LetPattern, MatchArm, Pattern,
    PatternKind, Stmt, Tag,
};
use crate::diag::CompileError;
use crate::lexer::Token;

use super::Parser;

impl Parser<'_> {
    /// Parse a statement
    pub fn parse_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;

        match self.current() {
            Token::Ident(word)
                if word == "int"
                    && matches!(self.peek_at(1), Token::Ident(_))
                    && matches!(self.peek_at(2), Token::Eq) =>
            {
                let initializer = self.tokens[self.pos + 3..]
                    .iter()
                    .take_while(|t| !matches!(t.node, Token::Semi | Token::RBrace | Token::Eof))
                    .last()
                    .and_then(|last| {
                        self.text(&(self.tokens[self.pos + 3].span.start..last.span.end))
                    })
                    .unwrap_or("...");
                Err(CompileError::parse_with_hint(
                    "C-style variable declaration",
                    self.current_span(),
                    self.source,
                    format!(
                        "declare variables with `let {}: i32 = {};`",
                        self.peek_at(1),
                        initializer
                    ),
                ))
            }
            Token::Let => self.parse_let_stmt(),
            Token::If => self.parse_if_stmt(),
            Token::While => self.parse_while_stmt(),
            Token::For => self.parse_for_stmt(),
            Token::Switch => self.parse_switch_stmt(),
            Token::Return => self.parse_return_stmt(),
            Token::Become => self.parse_become_stmt(),
            Token::Break => {
                self.advance();
                self.consume(&Token::Semi, "expected ';' after 'break'")?;
                let end = self.previous_span().end;
                Ok(Stmt::Break { span: start..end })
            }
            Token::Continue => {
                self.advance();
                self.consume(&Token::Semi, "expected ';' after 'continue'")?;
                let end = self.previous_span().end;
                Ok(Stmt::Continue { span: start..end })
            }
            Token::Defer => self.parse_defer_stmt(),
            Token::Unsafe => self.parse_unsafe_block(),
            Token::Discard => self.parse_discard_stmt(),
            Token::LBrace => {
                let block = self.parse_block()?;
                Ok(Stmt::Block(block))
            }
            Token::AtAssert => self.parse_assert_stmt(),
            Token::AtInvariant | Token::AtDecreases => self.parse_invariant_loop(),
            // `ghost` is a contextual keyword: only `ghost let` starts a
            // ghost binding, so `ghost` stays usable as a name.
            Token::Ident(word) if word == "ghost" && matches!(self.peek_at(1), Token::Let) => {
                self.parse_ghost_let_stmt()
            }
            // `match` is contextual (RFC 0011): `match e {` starts a match
            // statement; anywhere else `match` is an ordinary name.
            Token::Ident(word) if word == "match" => match self.try_parse_match_stmt()? {
                Some(stmt) => Ok(stmt),
                None => self.parse_expr_or_assign_stmt(),
            },
            _ => self.parse_expr_or_assign_stmt(),
        }
    }

    /// `@assert(cond);`
    fn parse_assert_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::AtAssert, "expected '@assert'")?;
        self.consume(&Token::LParen, "expected '(' after '@assert'")?;
        let cond = self.parse_spec_expr()?;
        self.consume(&Token::RParen, "expected ')'")?;
        self.consume(&Token::Semi, "expected ';' after '@assert(...)'")?;
        let end = self.previous_span().end;
        Ok(Stmt::Assert {
            cond,
            span: start..end,
        })
    }

    /// One or more `@invariant(e)` clauses, and at most one
    /// `@decreases(e, ...)` (#294), in any order, followed by the `while`
    /// or `for` loop they belong to. The loop's span starts at the first
    /// clause.
    fn parse_invariant_loop(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        let mut invariants = Vec::new();
        let mut decreases: Option<crate::ast::Decreases> = None;
        loop {
            if self.check(&Token::AtInvariant) {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after '@invariant'")?;
                invariants.push(self.parse_spec_expr()?);
                self.consume(&Token::RParen, "expected ')'")?;
            } else if self.check(&Token::AtDecreases) {
                let clause_start = self.current_span().start;
                let d = self.parse_decreases()?;
                if decreases.is_some() {
                    return Err(CompileError::parse_with_hint(
                        "duplicate `@decreases` on a loop",
                        clause_start..self.previous_span().end,
                        self.source,
                        "a loop has one measure; for a lexicographic order list its \
                         components in one clause: `@decreases(a, b)`",
                    ));
                }
                decreases = Some(d);
            } else {
                break;
            }
        }
        let mut stmt = match self.current() {
            Token::While => self.parse_while_stmt()?,
            Token::For => self.parse_for_stmt()?,
            _ => {
                return Err(CompileError::parse_with_hint(
                    "expected `while` or `for` after a loop annotation",
                    self.current_span(),
                    self.source,
                    "`@invariant` and `@decreases` are written right before their loop: \
                     `@invariant(i <= n) @decreases(n - i) while (i < n) { ... }`",
                ));
            }
        };
        match &mut stmt {
            Stmt::While {
                invariants: inv,
                decreases: dec,
                span,
                ..
            }
            | Stmt::For {
                invariants: inv,
                decreases: dec,
                span,
                ..
            } => {
                *inv = invariants;
                *dec = decreases;
                span.start = start;
            }
            _ => unreachable!("parsed a loop"),
        }
        Ok(stmt)
    }

    /// `@decreases(e1, e2, ...)` (#294, RFC 0018): one or more integer
    /// expressions, compared lexicographically.
    pub(super) fn parse_decreases(&mut self) -> Result<crate::ast::Decreases, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::AtDecreases, "expected '@decreases'")?;
        self.consume(&Token::LParen, "expected '(' after '@decreases'")?;
        if self.check(&Token::RParen) {
            return Err(CompileError::parse_with_hint(
                "`@decreases` needs a measure",
                start..self.current_span().end,
                self.source,
                "write an integer expression that gets smaller every iteration or \
                 recursive call, such as `@decreases(n - i)`",
            ));
        }
        let mut exprs = vec![self.parse_spec_expr()?];
        while self.check(&Token::Comma) {
            self.advance();
            exprs.push(self.parse_spec_expr()?);
        }
        self.consume(&Token::RParen, "expected ')' to close '@decreases'")?;
        Ok(crate::ast::Decreases {
            exprs,
            span: start..self.previous_span().end,
        })
    }

    /// `ghost let name: Type = init;`
    fn parse_ghost_let_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.advance(); // `ghost`
        match self.parse_let_stmt()? {
            Stmt::Let { name, ty, init, .. } => {
                if ty == crate::ast::TypeExpr::Infer {
                    return Err(CompileError::parse_with_hint(
                        "a `ghost let` needs a type",
                        start..self.previous_span().end,
                        self.source,
                        format!(
                            "ghost code is verification code, so its bindings stay explicit: \
                             `ghost let {}: T = ...;`",
                            name
                        ),
                    ));
                }
                let end = self.previous_span().end;
                Ok(Stmt::GhostLet {
                    name,
                    ty,
                    init,
                    span: start..end,
                })
            }
            _ => unreachable!("parse_let_stmt returns a let"),
        }
    }

    /// Parse a let statement
    fn parse_let_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Let, "expected 'let'")?;
        let name = self.expect_ident()?;
        if name == "mut" && matches!(self.current(), Token::Ident(_)) {
            return Err(CompileError::parse_with_hint(
                "fastC has no `mut` keyword",
                self.previous_span(),
                self.source,
                "every `let` binding can be reassigned; write `let name: Type = value;`",
            ));
        }
        // `let x = e;` (since 1.6, RFC 0010): the type is the
        // initializer's, filled in by the type checker.
        let ty = if self.check(&Token::Eq) {
            crate::ast::TypeExpr::Infer
        } else if self.check(&Token::Colon) {
            self.advance();
            self.parse_type()?
        } else {
            let hint = format!(
                "write `let {0} = value;` (the type is the value's) or \
                 `let {0}: Type = value;`",
                name
            );
            return Err(CompileError::parse_with_hint(
                "expected ':' or '=' after variable name",
                self.current_span(),
                self.source,
                hint,
            ));
        };
        self.consume(&Token::Eq, "expected '=' in let statement")?;
        let init = self.parse_expr()?;
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        Ok(Stmt::Let {
            name,
            ty,
            init,
            span: start..end,
        })
    }

    /// Parse an if statement
    fn parse_if_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::If, "expected 'if'")?;

        // Check for if-let
        if self.check(&Token::Let) {
            self.advance();
            // `if let E_V(x, y) = e` / `if let E_W = e` (RFC 0011): a
            // variant pattern. `if let x = unwrap_checked(e)` keeps its
            // meaning.
            if let Token::Ident(_) = self.current() {
                let variant = match self.peek_at(1) {
                    Token::LParen | Token::ColonColon => true,
                    Token::Eq => !matches!(self.peek_at(2), Token::UnwrapChecked),
                    _ => false,
                };
                if variant {
                    return self.parse_if_let_variant(start);
                }
            }
            // `if let some(x) = e`, `if let ok(x) = e`, `if let err(x) = e`
            // (#137), or the original `if let x = unwrap_checked(e)`.
            let pattern = match self.current() {
                Token::Some => Some(LetPattern::Some),
                Token::Ok_ => Some(LetPattern::Ok),
                Token::Err_ => Some(LetPattern::Err),
                _ => None,
            };
            let (pattern, name, expr) = if let Some(pattern) = pattern {
                self.advance();
                self.consume(&Token::LParen, "expected '(' in if-let pattern")?;
                let name = self.expect_ident()?;
                self.consume(&Token::RParen, "expected ')' in if-let pattern")?;
                self.consume(&Token::Eq, "expected '=' in if-let")?;
                (pattern, name, self.parse_expr_before_block()?)
            } else {
                let name = self.expect_ident()?;
                self.consume(&Token::Eq, "expected '=' in if-let")?;
                self.consume(
                    &Token::UnwrapChecked,
                    "expected 'unwrap_checked' in if-let (or write `if let some(x) = e`, \
                     `if let ok(x) = e`, `if let err(e) = r`)",
                )?;
                self.consume(&Token::LParen, "expected '(' after 'unwrap_checked'")?;
                let expr = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                (LetPattern::UnwrapChecked, name, expr)
            };

            let then_block = self.parse_block()?;

            let mut else_name = None;
            let else_block = if self.check(&Token::Else) {
                self.advance();
                // `else err(e) { }` after `if let ok(v)`, `else ok(v) { }`
                // after `if let err(e)`: bind the other side.
                let other = match pattern {
                    LetPattern::Ok => Some((Token::Err_, "err")),
                    LetPattern::Err => Some((Token::Ok_, "ok")),
                    _ => None,
                };
                if self.check(&Token::Ok_) || self.check(&Token::Err_) {
                    match other {
                        Some((tok, _)) if self.check(&tok) => {
                            self.advance();
                            self.consume(&Token::LParen, "expected '(' in else pattern")?;
                            else_name = Some(self.expect_ident()?);
                            self.consume(&Token::RParen, "expected ')' in else pattern")?;
                        }
                        Some((_, kw)) => {
                            return Err(self.error(&format!(
                                "the else branch of this if-let can only bind `{}(name)`",
                                kw
                            )));
                        }
                        None => {
                            return Err(self.error(
                                "only `if let ok(v) = r` and `if let err(e) = r` can bind a \
                                 name in their else branch",
                            ));
                        }
                    }
                }
                Some(self.parse_block()?)
            } else {
                None
            };

            let end = self.previous_span().end;
            return Ok(Stmt::IfLet {
                pattern,
                name,
                expr,
                then_block,
                else_name,
                else_block,
                span: start..end,
            });
        }

        let cond = self.parse_condition()?;

        let then_block = self.parse_block()?;

        let else_block = if self.check(&Token::Else) {
            self.advance();
            if self.check(&Token::If) {
                Some(ElseBranch::ElseIf(Box::new(self.parse_if_stmt()?)))
            } else {
                Some(ElseBranch::Else(self.parse_block()?))
            }
        } else {
            None
        };

        let end = self.previous_span().end;
        Ok(Stmt::If {
            cond,
            then_block,
            else_block,
            span: start..end,
        })
    }

    /// `if let PATTERN = e { } [else { }]` with an enum-variant pattern
    /// (RFC 0011), after `if let`: a [`Stmt::Match`] with `if_let` set,
    /// whose else block is a final `_` arm.
    fn parse_if_let_variant(&mut self, start: usize) -> Result<Stmt, CompileError> {
        let pattern = self.parse_pattern()?;
        if let PatternKind::Wildcard = pattern.kind {
            return Err(CompileError::parse_with_hint(
                "`if let _ = e` tests nothing",
                pattern.span.clone(),
                self.source,
                "name a variant: `if let E_V(x) = e { ... }`",
            ));
        }
        self.consume(&Token::Eq, "expected '=' in if-let")?;
        let scrutinee = self.parse_expr_before_block()?;
        let then_block = self.parse_block()?;
        let mut arms = vec![MatchArm {
            span: pattern.span.start..then_block.span.end,
            pattern,
            body: then_block,
        }];
        if self.check(&Token::Else) {
            let else_start = self.current_span().start;
            self.advance();
            if self.check(&Token::If) {
                return Err(CompileError::parse_with_hint(
                    "an `if let` with a variant pattern can't be followed by `else if`",
                    self.current_span(),
                    self.source,
                    "use `match e { ... }` with one arm per variant, or nest the `if` in the \
                     else block",
                ));
            }
            let body = self.parse_block()?;
            arms.push(MatchArm {
                pattern: Pattern {
                    kind: PatternKind::Wildcard,
                    span: else_start..else_start,
                },
                span: else_start..body.span.end,
                body,
            });
        }
        let end = self.previous_span().end;
        Ok(Stmt::Match {
            scrutinee,
            arms,
            if_let: true,
            span: start..end,
        })
    }

    /// At `match` (an identifier) at the start of a statement: parse a
    /// match statement if `match` is followed by an expression and `{`,
    /// else leave the position unchanged and return `None` (`match` is an
    /// ordinary name there: `match = 1;`, `match(x);`).
    fn try_parse_match_stmt(&mut self) -> Result<Option<Stmt>, CompileError> {
        let saved = self.pos;
        let start = self.current_span().start;
        self.advance(); // `match`
        if matches!(
            self.current(),
            Token::Eq | Token::Semi | Token::Dot | Token::ColonColon | Token::LBrace
        ) {
            self.pos = saved;
            return Ok(None);
        }
        // A scrutinee is a bare condition (RFC 0010): no struct literal at
        // its top level, and `match (e) {` is `match e {`.
        let after_keyword = self.pos;
        match self.parse_expr_before_block() {
            Ok(_) if self.check(&Token::LBrace) => {}
            _ => {
                self.pos = saved;
                return Ok(None);
            }
        }
        self.pos = after_keyword;
        let scrutinee = self.parse_condition()?;
        self.consume(&Token::LBrace, "expected '{' to open the match")?;
        let mut arms = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            let pattern = self.parse_pattern()?;
            if !self.check(&Token::FatArrow) {
                return Err(CompileError::parse_with_hint(
                    "expected `=>` after the pattern of a match arm",
                    self.current_span(),
                    self.source,
                    "a match arm is `PATTERN => { ... }`",
                ));
            }
            self.advance();
            if !self.check(&Token::LBrace) {
                return Err(CompileError::parse_with_hint(
                    "the body of a match arm must be a block",
                    self.current_span(),
                    self.source,
                    "write `PATTERN => { ... }`; `match` is a statement, so to compute a \
                     value assign it (or `return` it) in each arm",
                ));
            }
            let body = self.parse_block()?;
            if self.check(&Token::Comma) {
                self.advance();
            }
            arms.push(MatchArm {
                span: pattern.span.start..body.span.end,
                pattern,
                body,
            });
        }
        self.consume(&Token::RBrace, "expected '}' to close the match")?;
        let end = self.previous_span().end;
        if arms.is_empty() {
            return Err(CompileError::parse_with_hint(
                "a match needs at least one arm",
                start..end,
                self.source,
                "add one arm per variant: `E_V(x) => { ... }`",
            ));
        }
        self.check_tag_arms(&arms)?;
        Ok(Some(Stmt::Match {
            scrutinee,
            arms,
            if_let: false,
            span: start..end,
        }))
    }

    /// A pattern (RFC 0011): `_`, a variant `E_V(x, _)` / `E_W` (a path),
    /// or `some(x)` / `none` / `ok(v)` / `err(e)`.
    fn parse_pattern(&mut self) -> Result<Pattern, CompileError> {
        let start = self.current_span().start;
        let kind = match self.current().clone() {
            Token::Some | Token::Ok_ | Token::Err_ => {
                let tag = match self.current() {
                    Token::Some => Tag::Some,
                    Token::Ok_ => Tag::Ok,
                    _ => Tag::Err,
                };
                self.advance();
                if !self.check(&Token::LParen) {
                    return Err(CompileError::parse_with_hint(
                        format!("`{}` holds a value: bind it", tag.keyword()),
                        self.current_span(),
                        self.source,
                        format!(
                            "write `{}(name)`, or `{}(_)` to ignore it",
                            tag.keyword(),
                            tag.keyword()
                        ),
                    ));
                }
                self.advance();
                let binder = self.parse_binder()?;
                self.consume(&Token::RParen, "expected ')' after the binder")?;
                PatternKind::Tag {
                    tag,
                    binder: Some(binder),
                }
            }
            Token::None => {
                self.advance();
                if self.check(&Token::LParen) {
                    return Err(CompileError::parse_with_hint(
                        "`none` holds no value",
                        self.current_span(),
                        self.source,
                        "write the pattern as `none`",
                    ));
                }
                PatternKind::Tag {
                    tag: Tag::None,
                    binder: None,
                }
            }
            Token::Ident(first) => {
                self.advance();
                if first == "_" && !self.check(&Token::ColonColon) {
                    PatternKind::Wildcard
                } else {
                    let mut name = first;
                    while self.check(&Token::ColonColon) {
                        self.advance();
                        name.push_str("::");
                        name.push_str(&self.expect_ident()?);
                    }
                    let binders = if self.check(&Token::LParen) {
                        self.advance();
                        if self.check(&Token::RParen) {
                            return Err(CompileError::parse_with_hint(
                                format!("`{}()` binds nothing", name),
                                self.current_span(),
                                self.source,
                                format!(
                                    "a variant without data is written `{}`, without parentheses",
                                    name
                                ),
                            ));
                        }
                        let mut binders = vec![self.parse_binder()?];
                        while self.check(&Token::Comma) {
                            self.advance();
                            if self.check(&Token::RParen) {
                                break;
                            }
                            binders.push(self.parse_binder()?);
                        }
                        self.consume(&Token::RParen, "expected ')' after the pattern's binders")?;
                        Some(binders)
                    } else {
                        None
                    };
                    PatternKind::Variant { name, binders }
                }
            }
            _ => {
                return Err(CompileError::parse_with_hint(
                    "expected a pattern",
                    self.current_span(),
                    self.source,
                    "a pattern is a variant (`E_V(x, _)`, `E_W`), `_`, `some(x)`, `none`, \
                     `ok(v)` or `err(e)`; integers are matched with `switch`",
                ));
            }
        };
        let end = self.previous_span().end;
        Ok(Pattern {
            kind,
            span: start..end,
        })
    }

    /// A binder in a pattern: a name, or `_`. Patterns are one level deep.
    fn parse_binder(&mut self) -> Result<String, CompileError> {
        match self.current().clone() {
            Token::Ident(name) => {
                self.advance();
                if self.check(&Token::LParen) || self.check(&Token::ColonColon) {
                    return Err(CompileError::parse_with_hint(
                        "patterns can't be nested",
                        self.current_span(),
                        self.source,
                        "bind the payload to a name, and match on that name inside the arm",
                    ));
                }
                Ok(name)
            }
            Token::Untrusted => self.expect_ident(),
            _ => Err(CompileError::parse_with_hint(
                "expected a name or `_` to bind the payload to",
                self.current_span(),
                self.source,
                "patterns bind payloads to names (`E_V(x)`) or ignore them (`E_V(_)`); \
                 they can't contain literals or nested patterns: test those inside the arm",
            )),
        }
    }

    /// A match over `opt` / `res` patterns (`some(x)`, `none`, `ok(v)`,
    /// `err(e)`) is checked here, from the patterns alone, since desugar
    /// rewrites it to an `if let` before type checking: one family, each
    /// variant at most once, `_` last and only if something is left, and
    /// both variants covered.
    fn check_tag_arms(&self, arms: &[MatchArm]) -> Result<(), CompileError> {
        let tags: Vec<(Tag, &Pattern)> = arms
            .iter()
            .filter_map(|a| match &a.pattern.kind {
                PatternKind::Tag { tag, .. } => Some((*tag, &a.pattern)),
                _ => None,
            })
            .collect();
        if tags.is_empty() {
            return Ok(());
        }
        let err = |msg: String, span: &crate::lexer::Span, hint: &str| {
            Err(CompileError::parse_with_hint(
                msg,
                span.clone(),
                self.source,
                hint.to_string(),
            ))
        };
        let is_opt = tags[0].0.is_opt();
        let (pos, neg) = if is_opt {
            (Tag::Some, Tag::None)
        } else {
            (Tag::Ok, Tag::Err)
        };
        let mut seen: Vec<Tag> = Vec::new();
        let mut wildcard = false;
        for arm in arms {
            if wildcard {
                return err(
                    "this arm is unreachable: the `_` arm before it matches everything".into(),
                    &arm.pattern.span,
                    "put `_` last, or remove it",
                );
            }
            match &arm.pattern.kind {
                PatternKind::Wildcard => wildcard = true,
                PatternKind::Variant { name, .. } => {
                    return err(
                        format!(
                            "`{}` is not a variant of `{}`",
                            name,
                            if is_opt { "opt" } else { "res" }
                        ),
                        &arm.pattern.span,
                        if is_opt {
                            "an `opt` is matched with `some(x)` and `none`"
                        } else {
                            "a `res` is matched with `ok(v)` and `err(e)`"
                        },
                    );
                }
                PatternKind::Tag { tag, .. } => {
                    if tag.is_opt() != is_opt {
                        return err(
                            format!(
                                "`{}` and `{}` patterns can't be mixed in one match",
                                tags[0].0.keyword(),
                                tag.keyword()
                            ),
                            &arm.pattern.span,
                            "an `opt` is matched with `some(x)` and `none`, a `res` with \
                             `ok(v)` and `err(e)`",
                        );
                    }
                    if seen.contains(tag) {
                        return err(
                            format!("`{}` is matched twice", tag.keyword()),
                            &arm.pattern.span,
                            "remove one of the two arms",
                        );
                    }
                    seen.push(*tag);
                }
            }
        }
        let covered = seen.contains(&pos) && seen.contains(&neg);
        let last = &arms[arms.len() - 1].pattern;
        if wildcard && covered {
            return err(
                format!(
                    "this `_` arm is unreachable: `{}` and `{}` both have an arm",
                    pos.keyword(),
                    neg.keyword()
                ),
                &last.span,
                "remove the `_` arm",
            );
        }
        if !wildcard && !covered {
            let missing = if seen.contains(&pos) { neg } else { pos };
            let arm = match missing {
                Tag::None => "none => { ... }".to_string(),
                t => format!("{}(_) => {{ ... }}", t.keyword()),
            };
            return err(
                format!(
                    "non-exhaustive match on {}: no arm for `{}`",
                    if is_opt { "an `opt`" } else { "a `res`" },
                    missing.keyword()
                ),
                &tags[0].1.span,
                &format!("add the arm `{}`, or a final `_ => {{ ... }}`", arm),
            );
        }
        Ok(())
    }

    /// Parse a while statement
    fn parse_while_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::While, "expected 'while'")?;
        let cond = self.parse_condition()?;
        let body = self.parse_block()?;
        let end = self.previous_span().end;

        Ok(Stmt::While {
            cond,
            body,
            invariants: Vec::new(),
            decreases: None,
            span: start..end,
        })
    }

    /// Parse a for statement
    fn parse_for_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::For, "expected 'for'")?;
        self.consume(&Token::LParen, "expected '(' after 'for'")?;

        // Parse init (optional)
        let init = if self.check(&Token::Semi) {
            None
        } else if self.check(&Token::Let) {
            self.advance();
            let name = self.expect_ident()?;
            let ty = if self.check(&Token::Eq) {
                crate::ast::TypeExpr::Infer
            } else {
                self.consume(&Token::Colon, "expected ':' or '='")?;
                self.parse_type()?
            };
            self.consume(&Token::Eq, "expected '='")?;
            let init_expr = self.parse_expr()?;
            Some(ForInit::Let {
                name,
                ty,
                init: init_expr,
            })
        } else {
            let expr = self.parse_expr()?;
            if self.check(&Token::Eq) {
                self.advance();
                let rhs = self.parse_expr()?;
                Some(ForInit::Assign { lhs: expr, rhs })
            } else if let Some(op) = super::expr::compound_op(self.current()) {
                let rhs = self.parse_compound_rhs(&expr, op)?;
                Some(ForInit::Assign { lhs: expr, rhs })
            } else {
                Some(ForInit::Call(expr))
            }
        };
        self.consume(&Token::Semi, "expected ';' after for init")?;

        // Parse condition (optional)
        let cond = if self.check(&Token::Semi) {
            None
        } else {
            Some(self.parse_expr()?)
        };
        self.consume(&Token::Semi, "expected ';' after for condition")?;

        // Parse step (optional)
        let step = if self.check(&Token::RParen) {
            None
        } else {
            let expr = self.parse_expr()?;
            if self.check(&Token::Eq) {
                self.advance();
                let rhs = self.parse_expr()?;
                Some(ForStep::Assign { lhs: expr, rhs })
            } else if let Some(op) = super::expr::compound_op(self.current()) {
                let rhs = self.parse_compound_rhs(&expr, op)?;
                Some(ForStep::Assign { lhs: expr, rhs })
            } else {
                Some(ForStep::Call(expr))
            }
        };
        self.consume(&Token::RParen, "expected ')'")?;

        let body = self.parse_block()?;
        let end = self.previous_span().end;

        Ok(Stmt::For {
            init,
            cond,
            step,
            body,
            invariants: Vec::new(),
            decreases: None,
            span: start..end,
        })
    }

    /// Parse a switch statement
    fn parse_switch_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Switch, "expected 'switch'")?;
        let expr = self.parse_condition()?;
        self.consume(&Token::LBrace, "expected '{'")?;

        let mut cases = Vec::new();
        let mut default = None;

        while !self.check(&Token::RBrace) && !self.is_at_end() {
            if self.check(&Token::Case) {
                let case_start = self.current_span().start;
                self.advance();
                let value = self.parse_const_expr()?;
                self.consume(&Token::Colon, "expected ':' after case value")?;

                let mut stmts = Vec::new();
                while !self.check(&Token::Case)
                    && !self.check(&Token::Default)
                    && !self.check(&Token::RBrace)
                {
                    stmts.push(self.parse_stmt()?);
                }

                // fastC cases never fall through, so `case 2: case 3: {..}`
                // would run nothing for 2 (#308). An empty case is
                // rejected; `case 2: {}` says "do nothing" on purpose.
                if stmts.is_empty() {
                    let label = case_start..self.previous_span().end;
                    return Err(CompileError::parse_with_hint(
                        "empty `case`: fastC cases do not fall through, so a case with no \
                         statements would do nothing",
                        label,
                        self.source,
                        "give each case its own body (move shared code into a function), or \
                         write `{}` after the label for a case that does nothing on purpose",
                    ));
                }

                let case_end = self.previous_span().end;
                cases.push(Case {
                    value,
                    stmts,
                    span: case_start..case_end,
                });
            } else if self.check(&Token::Default) {
                self.advance();
                self.consume(&Token::Colon, "expected ':' after 'default'")?;

                let mut stmts = Vec::new();
                while !self.check(&Token::Case)
                    && !self.check(&Token::Default)
                    && !self.check(&Token::RBrace)
                {
                    stmts.push(self.parse_stmt()?);
                }

                default = Some(stmts);
            } else {
                return Err(self.error("expected 'case' or 'default'"));
            }
        }

        self.consume(&Token::RBrace, "expected '}'")?;
        let end = self.previous_span().end;

        Ok(Stmt::Switch {
            expr,
            cases,
            default,
            span: start..end,
        })
    }

    /// Parse a return statement
    fn parse_return_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Return, "expected 'return'")?;

        let value = if self.check(&Token::Semi) {
            None
        } else {
            Some(self.parse_expr()?)
        };

        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;
        Self::return_stmt(value, start, end)
    }

    /// `return value;` spanning `start..end`: a `return` statement, and
    /// the body of a predicate (RFC 0023), built in one place.
    pub(super) fn return_stmt(
        value: Option<Expr>,
        start: usize,
        end: usize,
    ) -> Result<Stmt, CompileError> {
        Ok(Stmt::Return {
            value,
            span: start..end,
            tail: false,
        })
    }

    /// `become f(args);` (RFC 0024): a guaranteed tail call. Whether the
    /// value is a direct call the compiler can make a tail call is checked
    /// by the type checker, which knows the callee.
    fn parse_become_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Become, "expected 'become'")?;
        if self.check(&Token::Semi) {
            return Err(CompileError::parse_with_hint(
                "expected a call after 'become'",
                self.current_span(),
                self.source,
                "`become f(args);` returns the result of the call `f(args)` without growing the \
                 stack; a plain `return;` ends a void function",
            ));
        }
        let value = self.parse_expr()?;
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;
        Ok(Stmt::Return {
            value: Some(value),
            span: start..end,
            tail: true,
        })
    }

    /// Parse a defer statement
    fn parse_defer_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Defer, "expected 'defer'")?;
        let body = self.parse_block()?;
        let end = self.previous_span().end;

        Ok(Stmt::Defer {
            body,
            span: start..end,
        })
    }

    /// Parse an unsafe block
    fn parse_unsafe_block(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Unsafe, "expected 'unsafe'")?;
        let body = self.parse_block()?;
        let end = self.previous_span().end;

        Ok(Stmt::Unsafe {
            body,
            span: start..end,
        })
    }

    /// Parse a discard statement
    fn parse_discard_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Discard, "expected 'discard'")?;
        self.consume(&Token::LParen, "expected '(' after 'discard'")?;
        let expr = self.parse_expr()?;
        self.consume(&Token::RParen, "expected ')'")?;
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        Ok(Stmt::Discard {
            expr,
            span: start..end,
        })
    }

    /// Parse expression statement or assignment
    fn parse_expr_or_assign_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        let expr = self.parse_expr()?;

        if self.check(&Token::Eq) {
            self.advance();
            let rhs = self.parse_expr()?;
            self.consume(&Token::Semi, "expected ';'")?;
            let end = self.previous_span().end;

            Ok(Stmt::Assign {
                lhs: expr,
                rhs,
                span: start..end,
            })
        } else if let Some(op) = super::expr::compound_op(self.current()) {
            let rhs = self.parse_compound_rhs(&expr, op)?;
            self.consume(&Token::Semi, "expected ';'")?;
            let end = self.previous_span().end;
            Ok(Stmt::Assign {
                lhs: expr,
                rhs,
                span: start..end,
            })
        } else {
            self.consume(&Token::Semi, "expected ';'")?;
            let end = self.previous_span().end;

            Ok(Stmt::Expr {
                expr,
                span: start..end,
            })
        }
    }

    /// The right-hand side of `lhs op= e` (since 1.6, RFC 0010; the parser
    /// is at the `op=` token): the tree of the long form
    /// `lhs = (lhs op e)`, with `e` parenthesised when it is itself a
    /// binary expression. Both parentheses are synthetic (an
    /// `Expr::Paren` whose span equals its contents'), and the copy of
    /// `lhs` keeps `lhs`'s spans, which is how the formatter recognises the
    /// short form. `lhs` is evaluated twice, as in the long form, so it
    /// may not contain a call.
    fn parse_compound_rhs(&mut self, lhs: &Expr, op: BinOp) -> Result<Expr, CompileError> {
        let op_span = self.current_span();
        let op_text = self.current().to_string();
        if let Some(call) = first_call(lhs) {
            return Err(CompileError::parse_with_hint(
                format!("the target of `{}` contains a call", op_text),
                call,
                self.source,
                format!(
                    "`x {0} e` is `x = (x {1} e)`, which evaluates `x` twice; bind the \
                     call's result to a local first (`let i = f(); at(a, i) {0} e;`)",
                    op_text,
                    &op_text[..op_text.len() - 1]
                ),
            ));
        }
        self.advance();
        if self.check(&Token::Semi) || self.check(&Token::RParen) {
            return Err(CompileError::parse_with_hint(
                format!("expected an expression after `{}`", op_text),
                op_span,
                self.source,
                format!("write `x {} value;`", op_text),
            ));
        }
        let value = self.parse_expr()?;
        let value_span = value.span();
        let value = if matches!(value, Expr::Binary { .. }) {
            Expr::Paren {
                inner: Box::new(value),
                span: value_span.clone(),
            }
        } else {
            value
        };
        let span = lhs.span().start..value_span.end;
        Ok(Expr::Paren {
            inner: Box::new(Expr::Binary {
                op,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(value),
                span: span.clone(),
            }),
            span,
        })
    }

    /// Parse a block
    pub fn parse_block(&mut self) -> Result<Block, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::LBrace, "expected '{'")?;

        let mut stmts = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            if self.fn_line_start.is_some() && is_declaration_annotation(self.current()) {
                self.misplaced_contract()?;
                continue;
            }
            stmts.push(self.parse_stmt()?);
        }

        self.consume(&Token::RBrace, "expected '}'")?;
        let end = self.previous_span().end;

        Ok(Block {
            stmts,
            span: start..end,
        })
    }
}

/// Annotations that belong above a `fn` line, never in a body. `@assert`
/// and `@invariant` are statement-level and not in this list.
fn is_declaration_annotation(t: &Token) -> bool {
    matches!(
        t,
        Token::AtRequires
            | Token::AtEnsures
            | Token::AtMem
            | Token::AtPanics
            | Token::AtPurity
            | Token::AtComplexity
            | Token::AtVerify
            | Token::AtImplements
            | Token::AtExample
            | Token::AtStack
            | Token::AtNoalloc
            | Token::AtNodiverg
            | Token::AtAlloc
            | Token::AtTerminates
            | Token::AtValidator
            | Token::AtExportChecked
            | Token::AtOverflow
            | Token::AtPure
            | Token::AtStub
            | Token::AtTest
            | Token::AtRepr
    )
}

impl Parser<'_> {
    /// A declaration annotation (`@requires(...)`, `@ensures(...)`, ...)
    /// in a function body (#96). It is skipped, with its parenthesised
    /// argument and an optional `;`, and reported once the function is
    /// parsed, with a fix-it that moves it above the `fn` line.
    fn misplaced_contract(&mut self) -> Result<(), CompileError> {
        let at = self.current_span();
        let name = self.current().to_string();
        self.advance();
        if self.check(&Token::LParen) {
            let mut depth = 0usize;
            loop {
                match self.current() {
                    Token::LParen => depth += 1,
                    Token::RParen => depth -= 1,
                    Token::Eof => return Err(self.error("unclosed '(' in annotation")),
                    _ => {}
                }
                self.advance();
                if depth == 0 {
                    break;
                }
            }
        }
        let clause_end = self.previous_span().end;
        let text = self
            .text(&(at.start..clause_end))
            .unwrap_or_default()
            .to_string();
        if self.check(&Token::Semi) {
            self.advance();
        }
        let mut delete = at.start..self.previous_span().end;
        // A clause alone on its line takes the whole line with it.
        let line_start = self.line_start(delete.start);
        let before = self.text(&(line_start..delete.start)).unwrap_or("x");
        let rest_end = self.line_end(delete.end);
        let after = self.text(&(delete.end..rest_end)).unwrap_or("x");
        if before.trim().is_empty() && after.trim().is_empty() {
            delete = line_start..(rest_end + 1).min(self.base + self.source_len());
        } else {
            // Take the blanks before it too: `x; @requires(c)` -> `x;`.
            let blanks = before.len() - before.trim_end_matches([' ', '\t']).len();
            delete.start -= blanks;
        }
        self.deferred.push(CompileError::parse_with_hint(
            format!("`{name}` must come before the function signature, not inside the body"),
            at.start..clause_end,
            self.source,
            format!(
                "move `{text}` above the `fn` line; contracts and other function \
                 annotations describe the signature (`fastc fix` moves it)"
            ),
        ));
        self.misplaced.push((delete, text));
        Ok(())
    }

    /// Register the fix-it for the misplaced annotations of the function
    /// whose `fn` line starts at `fn_line`: delete each one and insert
    /// them all, in their original order, above that line.
    pub(super) fn move_misplaced_contracts(&mut self, fn_line: usize) {
        let moved = std::mem::take(&mut self.misplaced);
        if moved.is_empty() {
            return;
        }
        let indent: String = self
            .text(&(fn_line..self.line_end(fn_line)))
            .unwrap_or("")
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let insert: String = moved
            .iter()
            .map(|(_, text)| format!("{indent}{text}\n"))
            .collect();
        crate::fixit::registry::push(crate::fixit::Fixit::new(
            fn_line..fn_line,
            insert,
            "move the annotation above the `fn` line",
        ));
        for (delete, _) in moved {
            crate::fixit::registry::push(crate::fixit::Fixit::new(
                delete,
                "",
                "move the annotation above the `fn` line",
            ));
        }
    }
}

/// The span of the first call (or closure) in `e`, if any.
fn first_call(e: &Expr) -> Option<crate::ast::Span> {
    if matches!(e, Expr::Call { .. } | Expr::Closure { .. }) {
        return Some(e.span());
    }
    e.children().into_iter().find_map(first_call)
}
