//! Statement parsing

use crate::ast::{BinOp, Block, Case, ElseBranch, Expr, ForInit, ForStep, LetPattern, Stmt};
use crate::diag::CompileError;
use crate::lexer::Token;

use super::Parser;

impl Parser<'_> {
    /// Parse a statement
    pub fn parse_stmt(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;

        match self.current() {
            Token::Let => self.parse_let_stmt(),
            Token::If => self.parse_if_stmt(),
            Token::While => self.parse_while_stmt(),
            Token::For => self.parse_for_stmt(),
            Token::Switch => self.parse_switch_stmt(),
            Token::Return => self.parse_return_stmt(),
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
            Token::AtInvariant => self.parse_invariant_loop(),
            // `ghost` is a contextual keyword: only `ghost let` starts a
            // ghost binding, so `ghost` stays usable as a name.
            Token::Ident(word) if word == "ghost" && matches!(self.peek_at(1), Token::Let) => {
                self.parse_ghost_let_stmt()
            }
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

    /// One or more `@invariant(e)` clauses followed by the `while` or
    /// `for` loop they belong to. The loop's span starts at the first
    /// clause.
    fn parse_invariant_loop(&mut self) -> Result<Stmt, CompileError> {
        let start = self.current_span().start;
        let mut invariants = Vec::new();
        while self.check(&Token::AtInvariant) {
            self.advance();
            self.consume(&Token::LParen, "expected '(' after '@invariant'")?;
            invariants.push(self.parse_spec_expr()?);
            self.consume(&Token::RParen, "expected ')'")?;
        }
        let mut stmt = match self.current() {
            Token::While => self.parse_while_stmt()?,
            Token::For => self.parse_for_stmt()?,
            _ => {
                return Err(CompileError::parse_with_hint(
                    "expected `while` or `for` after `@invariant(...)`",
                    self.current_span(),
                    self.source,
                    "a loop invariant is written right before its loop: \
                     `@invariant(i <= n) while (i < n) { ... }`",
                ));
            }
        };
        match &mut stmt {
            Stmt::While {
                invariants: inv,
                span,
                ..
            }
            | Stmt::For {
                invariants: inv,
                span,
                ..
            } => {
                *inv = invariants;
                span.start = start;
            }
            _ => unreachable!("parsed a loop"),
        }
        Ok(stmt)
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

        Ok(Stmt::Return {
            value,
            span: start..end,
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
            | Token::AtNoalloc
            | Token::AtNodiverg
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
