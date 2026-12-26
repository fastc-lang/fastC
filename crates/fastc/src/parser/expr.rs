//! Expression parsing with single-binary-operator rule

use crate::ast::{
    BinOp, Expr, FieldInit, FloatFn, IntFn, Param, QuantKind, Tag, TypeExpr, UnaryOp,
};
use crate::diag::CompileError;
use crate::lexer::Token;

use super::Parser;

impl Parser<'_> {
    /// Parse an expression
    pub fn parse_expr(&mut self) -> Result<Expr, CompileError> {
        // Every nested `parse_expr` is inside a delimiter (parentheses,
        // call arguments, a struct literal's braces), where a struct
        // literal is unambiguous again.
        let outer = std::mem::replace(&mut self.no_struct_lit, false);
        let e = if self.spec_expr || self.pred_expr {
            self.parse_implication(0)
        } else {
            self.parse_binary()
        };
        self.no_struct_lit = outer;
        e
    }

    /// Parse an expression that is followed by a block: an `if let`
    /// scrutinee. `name {` there is the name and the block, not a struct
    /// literal; write `(Name { .. })` for one.
    pub fn parse_expr_before_block(&mut self) -> Result<Expr, CompileError> {
        let outer = std::mem::replace(&mut self.no_struct_lit, true);
        let e = self.parse_binary();
        self.no_struct_lit = outer;
        e
    }

    /// Parse a spec-layer expression (a contract clause, `@assert`,
    /// `@invariant`, `@example`, a refinement predicate). The body
    /// shorthand of RFC 0010 is not accepted there: contracts are what a
    /// reviewer reads, so each operator keeps its explicit grouping.
    pub fn parse_spec_expr(&mut self) -> Result<Expr, CompileError> {
        let outer = std::mem::replace(&mut self.spec_expr, true);
        let e = self.parse_expr();
        self.spec_expr = outer;
        e
    }

    /// Parse the condition of `if`, `while` or `switch`: a bare
    /// expression before the block (since 1.6, RFC 0010), or the
    /// parenthesised form. A struct literal is not allowed at the top
    /// level of a bare condition (`if p == P { .. }` reads `P` as a name
    /// and `{` as the block), as in Rust; write `(P { .. })`.
    ///
    /// `if (c)` and `if c` give the same tree: the parentheses around the
    /// whole condition are dropped, unless the parser keeps the surface
    /// form for the formatter.
    pub fn parse_condition(&mut self) -> Result<Expr, CompileError> {
        if self.check(&Token::LBrace) {
            return Err(CompileError::parse_with_hint(
                "expected a condition",
                self.current_span(),
                self.source,
                "write the condition before the block: `if x > 0 { ... }`",
            ));
        }
        let e = self.parse_expr_before_block()?;
        // `if p == P { x: 1 } { .. }`: a block cannot start with `name:`,
        // so this is a struct literal the bare condition cut short.
        if self.check(&Token::LBrace)
            && matches!(self.previous(), Token::Ident(_))
            && matches!(self.peek_at(1), Token::Ident(_))
            && matches!(self.peek_at(2), Token::Colon)
        {
            return Err(CompileError::parse_with_hint(
                "a struct literal in a condition needs parentheses",
                self.current_span(),
                self.source,
                "without them its `{` opens the block: parenthesise the condition, \
                 `if (p == P { x: 1 }) { ... }`, or the literal",
            ));
        }
        if !self.surface
            && let Expr::Paren { inner, span } = &e
            && *span != inner.span()
        {
            return Ok(*inner.clone());
        }
        Ok(e)
    }

    // Keep the lexer unchanged: only contiguous `==` and `>` inside a
    // contract are an implication. A spaced pair remains a syntax error.
    fn at_implication(&self) -> bool {
        (self.spec_expr || self.pred_expr)
            && self.check(&Token::EqEq)
            && self.peek_at(1) == &Token::Gt
            && self.tokens[self.pos + 1].span.start == self.current_span().end
    }

    /// Lowest precedence, right associative. Lower once to the ordinary
    /// short-circuit AST, including grouping for printing a standalone
    /// expression in reports and canonical spec definitions.
    fn parse_implication(&mut self, depth: usize) -> Result<Expr, CompileError> {
        let left = if matches!(self.current(), Token::Ident(_))
            && matches!(self.peek_at(1), Token::Ident(w) if w == "in")
        {
            self.parse_membership()?
        } else {
            self.parse_binary()?
        };
        if !self.at_implication() {
            return Ok(left);
        }
        if depth >= 32 {
            return Err(self.error("at most 32 implications in one chain"));
        }
        self.advance();
        self.advance();
        let right = self.parse_implication(depth + 1)?;
        let span = left.span().start..right.span().end;
        let group = |expr: Expr| Expr::Paren {
            span: expr.span(),
            inner: Box::new(expr),
        };
        let negated = Expr::Unary {
            op: UnaryOp::Not,
            span: left.span(),
            operand: Box::new(group(left)),
        };
        Ok(Expr::Binary {
            op: BinOp::Or,
            lhs: Box::new(negated),
            rhs: Box::new(group(right)),
            span,
        })
    }

    // Repeating an identifier is safe. Never duplicate a call or projection.
    // The explicit groups also make the lowered form legal in contracts.
    fn parse_membership(&mut self) -> Result<Expr, CompileError> {
        let subject = self.parse_primary()?;
        if !matches!(subject, Expr::Ident { .. }) {
            return Err(self.error("membership requires an identifier"));
        }
        self.consume(&Token::Ident("in".into()), "expected 'in'")?;
        let set = self.check(&Token::LBrace);
        if set {
            self.advance();
        }
        let start = subject.span().start;
        let mut inclusive = false;
        let mut result = None;
        for index in 0..32 {
            if !matches!(
                self.current(),
                Token::IntLit(_) | Token::HexLit(_) | Token::BinLit(_) | Token::OctLit(_)
            ) {
                return Err(self.error("expected an integer literal in membership"));
            }
            let value = self.parse_primary()?;
            let end = value.span().end;
            let test = Expr::Binary {
                op: if set {
                    BinOp::Eq
                } else if index == 0 {
                    BinOp::Ge
                } else if inclusive {
                    BinOp::Le
                } else {
                    BinOp::Lt
                },
                lhs: Box::new(subject.clone()),
                rhs: Box::new(value),
                span: start..end,
            };
            let group = |e: Expr| Expr::Paren {
                span: start..e.span().end,
                inner: Box::new(e),
            };
            let mut combined = match result.take() {
                None => test,
                Some(prev) => Expr::Binary {
                    op: if set { BinOp::Or } else { BinOp::And },
                    lhs: Box::new(group(prev)),
                    rhs: Box::new(group(test)),
                    span: start..end,
                },
            };
            if !set && index == 0 {
                self.consume(&Token::DotDot, "expected '..' or '..=' in range")?;
                if self.check(&Token::Eq) {
                    if self.previous_span().end != self.current_span().start {
                        return Err(self.error("write '..=' without spaces"));
                    }
                    self.advance();
                    inclusive = true;
                }
            } else if set && self.check(&Token::Comma) {
                self.advance();
            } else {
                if set {
                    self.consume(&Token::RBrace, "expected '}' after membership set")?;
                    if let Expr::Binary { span, .. } = &mut combined {
                        span.end = self.previous_span().end;
                    }
                }
                return Ok(combined);
            }
            result = Some(combined);
        }
        Err(self.error("at most 32 membership literals"))
    }

    /// Parse binary expression with single-operator rule. Since 1.6 (RFC
    /// 0010) a chain of one associative operator (`a + b + c`,
    /// `a && b && c`) groups left to right, outside spec-layer
    /// expressions: `a + b + c` is `(a + b) + c`, with the inner pair in
    /// a synthetic `Expr::Paren` whose span equals its contents' span.
    /// Mixed operators still need parentheses.
    fn parse_binary(&mut self) -> Result<Expr, CompileError> {
        let start = self.current_span().start;
        let left = self.parse_unary()?;

        // Check for binary operator
        if self.at_implication() {
            return Ok(left);
        }
        if let Some(op) = self.try_parse_binop() {
            let mut right_start = self.current_span().start;
            let right = self.parse_unary()?;
            let mut end = self.previous_span().end;
            let mut expr = Expr::Binary {
                op,
                lhs: Box::new(left),
                rhs: Box::new(right),
                span: start..end,
            };

            // Check for chained binary operator (not allowed without parens)
            while self.current().is_binary_op() && !self.at_implication() {
                let next = binop_of(self.current());
                if next == Some(op) && chainable(op) && !self.spec_expr {
                    self.advance();
                    right_start = self.current_span().start;
                    let right = self.parse_unary()?;
                    end = self.previous_span().end;
                    let inner_span = expr.span();
                    expr = Expr::Binary {
                        op,
                        lhs: Box::new(Expr::Paren {
                            inner: Box::new(expr),
                            span: inner_span,
                        }),
                        rhs: Box::new(right),
                        span: start..end,
                    };
                    continue;
                }
                // Reduce the first pair that binds at least as tightly as
                // both neighbours. Rechecking handles the rest of the chain.
                let error_span = self.current_span();
                let left_first = next.is_some_and(|n| c_precedence(op) >= c_precedence(n));
                let note = if next == Some(op) && chainable(op) {
                    " Inside a contract each operator keeps its own parentheses."
                } else if next == Some(op) {
                    " Only `+ * && || & | ^` chain without parentheses (`a + b + c`)."
                } else {
                    " Only a chain of one operator from `+ * && || & | ^` needs none \
                     (`a + b + c`)."
                };
                let hint = if left_first {
                    let grouped = self.text(&(start..end)).unwrap_or("a + b");
                    crate::fixit::registry::push(crate::fixit::Fixit::new(
                        start..start,
                        "(",
                        "parenthesise chained binary operators",
                    ));
                    crate::fixit::registry::push(crate::fixit::Fixit::new(
                        end..end,
                        ")",
                        "parenthesise chained binary operators",
                    ));
                    format!(
                        "fastC requires explicit grouping instead of operator precedence: \
                         write `({}) {} ...` (`fastc fix` inserts these).{}",
                        grouped,
                        self.current(),
                        note
                    )
                } else {
                    let mut pair_start = right_start;
                    while let Some(operator) = self.try_parse_binop() {
                        let operand_start = self.current_span().start;
                        if self.parse_unary().is_err() {
                            break;
                        }
                        if binop_of(self.current())
                            .is_none_or(|after| c_precedence(operator) >= c_precedence(after))
                        {
                            for (pos, text) in [(pair_start, "("), (self.previous_span().end, ")")]
                            {
                                crate::fixit::registry::push(crate::fixit::Fixit::new(
                                    pos..pos,
                                    text,
                                    "parenthesise chained binary operators",
                                ));
                            }
                            break;
                        }
                        pair_start = operand_start;
                    }
                    format!(
                        "fastC requires explicit grouping instead of operator precedence: \
                         parenthesise each pair, e.g. `a + (b * c)`.{}",
                        note
                    )
                };
                return Err(CompileError::parse_with_hint(
                    "chained binary operators require parentheses",
                    error_span,
                    self.source,
                    hint,
                ));
            }

            Ok(expr)
        } else {
            Ok(left)
        }
    }

    /// Try to parse a binary operator, returning None if not found
    pub fn try_parse_binop(&mut self) -> Option<BinOp> {
        let op = binop_of(self.current());

        if op.is_some() {
            self.advance();
        }
        op
    }

    /// Parse unary expression
    fn parse_unary(&mut self) -> Result<Expr, CompileError> {
        let start = self.current_span().start;

        match self.current() {
            Token::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                let end = self.previous_span().end;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            Token::Not => {
                self.advance();
                let operand = self.parse_unary()?;
                let end = self.previous_span().end;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            Token::Tilde => {
                self.advance();
                let operand = self.parse_unary()?;
                let end = self.previous_span().end;
                Ok(Expr::Unary {
                    op: UnaryOp::BitNot,
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    /// Parse postfix expressions (calls, field access)
    fn parse_postfix(&mut self) -> Result<Expr, CompileError> {
        let mut expr = self.parse_primary()?;

        loop {
            if self.check(&Token::LParen) {
                expr = self.parse_call(expr)?;
            } else if self.check(&Token::Dot) {
                expr = self.parse_field_access(expr)?;
            } else {
                break;
            }
        }

        Ok(expr)
    }

    /// Parse a function call
    fn parse_call(&mut self, callee: Expr) -> Result<Expr, CompileError> {
        let start = callee.span().start;
        self.consume(&Token::LParen, "expected '('")?;

        let mut args = Vec::new();
        if !self.check(&Token::RParen) {
            args.push(self.parse_expr()?);
            while self.check(&Token::Comma) {
                self.advance();
                if self.check(&Token::RParen) {
                    break;
                }
                args.push(self.parse_expr()?);
            }
        }

        self.consume(&Token::RParen, "expected ')'")?;
        let end = self.previous_span().end;

        Ok(Expr::Call {
            callee: Box::new(callee),
            args,
            span: start..end,
        })
    }

    /// Parse field access
    fn parse_field_access(&mut self, base: Expr) -> Result<Expr, CompileError> {
        let start = base.span().start;
        self.consume(&Token::Dot, "expected '.'")?;
        let field = self.expect_ident()?;
        let end = self.previous_span().end;

        Ok(Expr::Field {
            base: Box::new(base),
            field,
            span: start..end,
        })
    }

    /// At `null ( <type keyword>`: the start of `null(T)`.
    fn starts_null_type(&self) -> bool {
        self.peek_at(1) == &Token::LParen && is_type_keyword(self.peek_at(2))
    }

    /// At a type keyword where an expression was expected, right after
    /// `name(`: `name` was meant to be one of the builtins that take a
    /// type (a misspelt `bit_cast`, C's `sizeof` spelt otherwise, ...).
    fn type_argument_hint(&self) -> Option<String> {
        if !is_type_keyword(self.current()) || self.pos < 2 {
            return None;
        }
        let Token::Ident(name) = &self.tokens[self.pos - 2].node else {
            return None;
        };
        if self.tokens[self.pos - 1].node != Token::LParen {
            return None;
        }
        const BUILTINS: [(&str, &str); 5] = [
            ("cast", "cast(T, x)"),
            ("bit_cast", "bit_cast(T, x)"),
            ("sizeof", "sizeof(T)"),
            ("none", "none(T)"),
            ("null", "null(raw(T))"),
        ];
        let closest = BUILTINS
            .iter()
            .map(|(b, form)| {
                let squashed = name.replace('_', "").to_lowercase();
                let d = crate::resolve::Resolver::edit_distance(&squashed, &b.replace('_', ""));
                (d, *form)
            })
            .filter(|(d, _)| *d <= 2)
            .min();
        let all = BUILTINS.map(|(_, form)| format!("`{form}`")).join(", ");
        Some(match closest {
            Some((_, form)) => format!(
                "`{name}` is not a builtin and a call's argument can't be a type: did you mean `{form}`? (the builtins that take a type: {all})"
            ),
            None => {
                format!("a call's argument can't be a type; the builtins that take one are {all}")
            }
        })
    }
}

/// A token that can only start a type.
fn is_type_keyword(tok: &Token) -> bool {
    matches!(
        tok,
        Token::Raw
            | Token::Rawm
            | Token::Ref
            | Token::Mref
            | Token::Own
            | Token::Untrusted
            | Token::Slice
            | Token::Arr
            | Token::Opt
            | Token::Res
            | Token::Void
            | Token::Bool
            | Token::I8
            | Token::I16
            | Token::I32
            | Token::I64
            | Token::U8
            | Token::U16
            | Token::U32
            | Token::U64
            | Token::F32
            | Token::F64
            | Token::F32Ieee
            | Token::F64Ieee
            | Token::Usize
            | Token::Isize
    )
}

impl Parser<'_> {
    /// Parse primary expression
    fn parse_primary(&mut self) -> Result<Expr, CompileError> {
        let start = self.current_span().start;

        match self.current().clone() {
            // Literals
            Token::IntLit(n) | Token::HexLit(n) | Token::BinLit(n) | Token::OctLit(n) => {
                self.advance();
                let end = self.previous_span().end;
                Ok(Expr::IntLit {
                    value: n,
                    span: start..end,
                })
            }
            // `'a'` is the integer literal 97 (RFC 0022).
            Token::CharLit(c) => {
                self.advance();
                let end = self.previous_span().end;
                Ok(Expr::IntLit {
                    value: i128::from(c),
                    span: start..end,
                })
            }
            // `[a, b, c]` / `[v; N]`: an array literal (RFC 0022).
            Token::LBracket => self.parse_array_literal(start),
            Token::FloatLit(n) => {
                let raw = self.tokens[self.pos].span.clone();
                let raw_str = self.text(&raw).unwrap_or_default().to_string();
                self.advance();
                let end = self.previous_span().end;
                Ok(Expr::FloatLit {
                    value: n,
                    raw: raw_str,
                    span: start..end,
                })
            }
            Token::True => {
                self.advance();
                let end = self.previous_span().end;
                Ok(Expr::BoolLit {
                    value: true,
                    span: start..end,
                })
            }
            // Closure: `|name: Type, ...| -> Ret { body }`. `|` at
            // primary position can only mean closure-start — bit-or
            // is an infix operator and never appears at primary.
            Token::Or | Token::OrOr => self.parse_closure(start),
            Token::False => {
                self.advance();
                let end = self.previous_span().end;
                Ok(Expr::BoolLit {
                    value: false,
                    span: start..end,
                })
            }

            // Parenthesized expression
            Token::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Paren {
                    inner: Box::new(inner),
                    span: start..end,
                })
            }

            // Builtins
            Token::Addr => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'addr'")?;
                let operand = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Addr {
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            Token::AddrM => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'addrm'")?;
                let operand = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::AddrM {
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            Token::Deref => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'deref'")?;
                let operand = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Deref {
                    operand: Box::new(operand),
                    span: start..end,
                })
            }
            Token::At => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'at'")?;
                let base = self.parse_expr()?;
                self.consume(&Token::Comma, "expected ',' in 'at'")?;
                if self.check(&Token::DotDot) {
                    return Err(CompileError::parse_with_hint(
                        "a sub-slice range needs its start",
                        self.current_span(),
                        self.source,
                        "write both ends: `at(s, 0..n)`",
                    ));
                }
                let index = self.parse_expr()?;
                // `at(s, lo..hi)`: a sub-slice (RFC 0022).
                if self.check(&Token::DotDot) {
                    self.advance();
                    if self.check(&Token::RParen) {
                        return Err(CompileError::parse_with_hint(
                            "a sub-slice range needs its end",
                            self.current_span(),
                            self.source,
                            "write both ends: `at(s, i..s.len)`",
                        ));
                    }
                    let hi = self.parse_expr()?;
                    self.consume(&Token::RParen, "expected ')'")?;
                    let end = self.previous_span().end;
                    return Ok(Expr::SubSlice {
                        base: Box::new(base),
                        lo: Box::new(index),
                        hi: Box::new(hi),
                        span: start..end,
                    });
                }
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::At {
                    base: Box::new(base),
                    index: Box::new(index),
                    span: start..end,
                })
            }
            Token::Cast => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'cast'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::Comma, "expected ',' in 'cast'")?;
                let expr = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Cast {
                    ty,
                    expr: Box::new(expr),
                    span: start..end,
                })
            }
            Token::SizeOf => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'sizeof'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::SizeOf {
                    ty,
                    span: start..end,
                })
            }
            Token::Cstr => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'cstr'")?;
                let s = match self.current().clone() {
                    Token::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => return Err(self.error("expected string literal")),
                };
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::CStr {
                    value: s,
                    span: start..end,
                })
            }
            Token::Bytes => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'bytes'")?;
                let s = match self.current().clone() {
                    Token::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => return Err(self.error("expected string literal")),
                };
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Bytes {
                    value: s,
                    span: start..end,
                })
            }
            Token::None => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'none'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::None {
                    ty,
                    span: start..end,
                })
            }
            Token::Some => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'some'")?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Some {
                    value: Box::new(value),
                    span: start..end,
                })
            }
            Token::Ok_ => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'ok'")?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Ok {
                    value: Box::new(value),
                    span: start..end,
                })
            }
            Token::Err_ => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'err'")?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Err {
                    value: Box::new(value),
                    span: start..end,
                })
            }

            Token::IsSome | Token::IsNone | Token::IsOk | Token::IsErr => {
                let (tag, kw) = match self.current() {
                    Token::IsSome => (Tag::Some, "is_some"),
                    Token::IsNone => (Tag::None, "is_none"),
                    Token::IsOk => (Tag::Ok, "is_ok"),
                    _ => (Tag::Err, "is_err"),
                };
                self.advance();
                self.consume(&Token::LParen, &format!("expected '(' after '{}'", kw))?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Is {
                    tag,
                    value: Box::new(value),
                    span: start..end,
                })
            }
            // The float builtins of RFC 0020.
            Token::IsNan | Token::IsFinite | Token::Signbit => {
                let op = match self.current() {
                    Token::IsNan => FloatFn::IsNan,
                    Token::IsFinite => FloatFn::IsFinite,
                    _ => FloatFn::Signbit,
                };
                self.advance();
                self.consume(
                    &Token::LParen,
                    &format!("expected '(' after '{}'", op.keyword()),
                )?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::FloatFn {
                    op,
                    value: Box::new(value),
                    span: start..end,
                })
            }
            // The integer builtins of RFC 0024; `bit_cast` is also the float
            // builtin of RFC 0020 (the type checker tells them apart).
            Token::BitCast => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'bit_cast'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::Comma, "expected ',' in bit_cast(T, value)")?;
                let value = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::IntFn {
                    op: IntFn::BitCast(ty),
                    args: vec![value],
                    span: start..end,
                })
            }
            Token::MulHi => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'mul_hi'")?;
                let a = self.parse_expr()?;
                self.consume(&Token::Comma, "expected ',' in mul_hi(a, b)")?;
                let b = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::IntFn {
                    op: IntFn::MulHi,
                    args: vec![a, b],
                    span: start..end,
                })
            }
            Token::UnwrapOr => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'unwrap_or'")?;
                let value = self.parse_expr()?;
                self.consume(&Token::Comma, "expected ',' in unwrap_or(value, default)")?;
                let default = self.parse_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::UnwrapOr {
                    value: Box::new(value),
                    default: Box::new(default),
                    span: start..end,
                })
            }

            // `null(T)`: a null raw pointer (#176, RFC 0004). `null` is not
            // a keyword: it means this only when the argument starts with a
            // type keyword, which no expression does, so a function or
            // variable named `null` keeps working.
            Token::Ident(name) if name == "null" && self.starts_null_type() => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'null'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                let end = self.previous_span().end;
                Ok(Expr::Null {
                    ty,
                    span: start..end,
                })
            }

            // `forall(i in lo..hi, p)` / `exists(i in lo..hi, p)`: a bounded
            // quantifier (since 1.6, RFC 0012). Neither word is a keyword:
            // this form needs `name in` right after the `(`, which no call
            // argument list starts with, so a function named `exists`
            // (`fs::exists`) keeps working.
            Token::Ident(name) if self.starts_quantifier(&name) => self.parse_quantifier(start),

            // Identifier (possibly struct literal or qualified path)
            Token::Ident(name) => {
                self.advance();

                // Check for qualified path: `vec::len`, `hashmap::put`,
                // etc. After parsing the first segment we collect any
                // `::` continuations and join with `::` into a single
                // identifier name. The rest of the pipeline treats a
                // `::`-containing name as the fully-qualified form;
                // lower replaces `::` with `__` to produce a valid C
                // identifier.
                let name = if self.check(&Token::ColonColon) {
                    let mut segments = vec![name];
                    while self.check(&Token::ColonColon) {
                        self.advance();
                        let next = self.expect_ident()?;
                        segments.push(next);
                    }
                    segments.join("::")
                } else {
                    name
                };

                // Check for struct literal
                if self.check(&Token::LBrace) && !self.no_struct_lit {
                    self.advance();
                    let mut fields = Vec::new();

                    if !self.check(&Token::RBrace) {
                        loop {
                            let field_start = self.current_span().start;
                            let field_name = self.expect_ident()?;
                            self.consume(&Token::Colon, "expected ':' in struct literal")?;
                            let value = self.parse_expr()?;
                            let field_end = self.previous_span().end;

                            fields.push(FieldInit {
                                name: field_name,
                                value,
                                span: field_start..field_end,
                            });

                            if !self.check(&Token::Comma) {
                                break;
                            }
                            self.advance();
                            if self.check(&Token::RBrace) {
                                break;
                            }
                        }
                    }

                    self.consume(&Token::RBrace, "expected '}'")?;
                    let end = self.previous_span().end;

                    Ok(Expr::StructLit {
                        name,
                        fields,
                        span: start..end,
                    })
                } else {
                    let end = self.previous_span().end;
                    Ok(Expr::Ident {
                        name,
                        span: start..end,
                    })
                }
            }

            Token::StringLit(s) => Err(CompileError::parse_with_hint(
                "a bare string literal is not an expression",
                self.current_span(),
                self.source,
                format!(
                    "wrap it: `cstr(\"{}\")` gives a NUL-terminated C string (`raw(u8)`), \
                     `bytes(\"{}\")` a byte slice",
                    s.escape_debug(),
                    s.escape_debug()
                ),
            )),
            tok => match reserved_builtin_hint(&tok) {
                Some(hint) => Err(CompileError::parse_with_hint(
                    format!("`{}` is a reserved word and has no expression syntax", tok),
                    self.current_span(),
                    self.source,
                    hint,
                )),
                None => match self.type_argument_hint() {
                    Some(hint) => Err(CompileError::parse_with_hint(
                        "expected expression",
                        self.current_span(),
                        self.source,
                        hint,
                    )),
                    None => Err(self.error("expected expression")),
                },
            },
        }
    }

    /// An array literal at `[` (RFC 0022): `[a, b, c]` (a trailing comma
    /// allowed) or `[v; N]` with `N` a constant expression.
    fn parse_array_literal(&mut self, start: usize) -> Result<Expr, CompileError> {
        self.advance(); // `[`
        if self.check(&Token::RBracket) {
            return Err(CompileError::parse_with_hint(
                "an array literal needs at least one element",
                start..self.current_span().end,
                self.source,
                "an `arr(T, N)` has `N >= 1` elements: write them, `[0, 0]`, or `[0; N]`",
            ));
        }
        let first = self.parse_expr()?;
        if self.check(&Token::Semi) {
            self.advance();
            let count = self.parse_const_expr()?;
            self.consume(&Token::RBracket, "expected ']' after the array length")?;
            let end = self.previous_span().end;
            return Ok(Expr::ArrayLit {
                elems: vec![first],
                count: Some(Box::new(count)),
                span: start..end,
            });
        }
        let mut elems = vec![first];
        while self.check(&Token::Comma) {
            self.advance();
            if self.check(&Token::RBracket) {
                break;
            }
            elems.push(self.parse_expr()?);
        }
        self.consume(&Token::RBracket, "expected ',' or ']' in an array literal")?;
        let end = self.previous_span().end;
        Ok(Expr::ArrayLit {
            elems,
            count: None,
            span: start..end,
        })
    }

    /// At `forall ( name in` or `exists ( name in`: a bounded quantifier.
    fn starts_quantifier(&self, word: &str) -> bool {
        matches!(word, "forall" | "exists")
            && self.peek_at(1) == &Token::LParen
            && matches!(self.peek_at(2), Token::Ident(_))
            && matches!(self.peek_at(3), Token::Ident(w) if w == "in")
    }

    /// `forall(i in lo..hi, body)` / `exists(i in lo..hi, body)` (RFC
    /// 0012); the parser is at the keyword.
    fn parse_quantifier(&mut self, start: usize) -> Result<Expr, CompileError> {
        let kind = match self.current() {
            Token::Ident(w) if w == "exists" => QuantKind::Exists,
            _ => QuantKind::Forall,
        };
        self.advance();
        self.consume(&Token::LParen, "expected '('")?;
        let var_start = self.current_span().start;
        let var = self.expect_ident()?;
        let var_span = var_start..self.previous_span().end;
        // `in` (checked by `starts_quantifier`).
        self.advance();
        let lo = self.parse_expr()?;
        if !self.check(&Token::DotDot) {
            return Err(CompileError::parse_with_hint(
                "expected `..` in the range of a quantifier",
                self.current_span(),
                self.source,
                format!(
                    "a quantifier ranges over a half-open range: `{}({} in lo..hi, ...)` \
                     takes every `{}` with `lo <= {} < hi`",
                    kind.keyword(),
                    var,
                    var,
                    var
                ),
            ));
        }
        self.advance();
        let hi = self.parse_expr()?;
        self.consume(
            &Token::Comma,
            "expected ',' between a quantifier's range and its condition",
        )?;
        let body = self.parse_expr()?;
        self.consume(&Token::RParen, "expected ')'")?;
        let end = self.previous_span().end;
        Ok(Expr::Quant {
            kind,
            var,
            var_span,
            lo: Box::new(lo),
            hi: Box::new(hi),
            body: Box::new(body),
            span: start..end,
        })
    }

    /// Parse a closure expression:
    ///   - zero args:   `|| -> Ret { body }`     (start tok: OrOr)
    ///   - non-zero:    `|x: T, y: U| -> Ret { body }`  (start tok: Or)
    ///
    /// `start` is the byte offset of the leading `|` (or `||`) — the
    /// caller has just consumed nothing yet; this method advances past
    /// the introducer itself. Return type is mandatory in v1 because
    /// type inference is too restricted to recover it from the body.
    fn parse_closure(&mut self, start: usize) -> Result<Expr, CompileError> {
        self.closures += 1;
        // Empty-param shortcut: `||` is the single-token form.
        if matches!(self.current(), crate::lexer::Token::OrOr) {
            self.advance();
            let ret = self.parse_closure_return()?;
            let body = self.parse_block()?;
            let end = self.previous_span().end;
            return Ok(Expr::Closure {
                params: Vec::new(),
                ret,
                body,
                span: start..end,
            });
        }

        // Otherwise `|` ... `|`.
        self.consume(
            &crate::lexer::Token::Or,
            "expected '|' to start closure parameters",
        )?;
        let mut params: Vec<Param> = Vec::new();
        if !self.check(&crate::lexer::Token::Or) {
            loop {
                let p_start = self.current_span().start;
                let name = self.expect_ident()?;
                self.consume(
                    &crate::lexer::Token::Colon,
                    "expected ':' after closure parameter name (type annotations are required in v1)",
                )?;
                let ty = self.parse_type()?;
                let p_end = self.previous_span().end;
                params.push(Param {
                    name,
                    ty,
                    span: p_start..p_end,
                });
                if !self.check(&crate::lexer::Token::Comma) {
                    break;
                }
                self.advance();
                // A trailing comma (since 1.6, RFC 0022).
                if self.check(&crate::lexer::Token::Or) {
                    break;
                }
            }
        }
        self.consume(
            &crate::lexer::Token::Or,
            "expected '|' to close closure parameters",
        )?;
        let ret = self.parse_closure_return()?;
        let body = self.parse_block()?;
        let end = self.previous_span().end;
        Ok(Expr::Closure {
            params,
            ret,
            body,
            span: start..end,
        })
    }

    /// Closure return type: `-> Type`, or nothing before the body for a
    /// closure returning `void` (since 1.6, RFC 0010).
    fn parse_closure_return(&mut self) -> Result<TypeExpr, CompileError> {
        if self.check(&crate::lexer::Token::LBrace) {
            return Ok(TypeExpr::Void);
        }
        self.consume(
            &crate::lexer::Token::Arrow,
            "expected '->' before closure return type",
        )?;
        self.parse_type()
    }
}

/// The binary operator a token spells, if any.
fn binop_of(token: &Token) -> Option<BinOp> {
    match token {
        Token::Plus => Some(BinOp::Add),
        Token::Minus => Some(BinOp::Sub),
        Token::Star => Some(BinOp::Mul),
        Token::Slash => Some(BinOp::Div),
        Token::Percent => Some(BinOp::Rem),
        Token::EqEq => Some(BinOp::Eq),
        Token::NotEq => Some(BinOp::Ne),
        Token::Lt => Some(BinOp::Lt),
        Token::LtEq => Some(BinOp::Le),
        Token::Gt => Some(BinOp::Gt),
        Token::GtEq => Some(BinOp::Ge),
        Token::AndAnd => Some(BinOp::And),
        Token::OrOr => Some(BinOp::Or),
        Token::And => Some(BinOp::BitAnd),
        Token::Or => Some(BinOp::BitOr),
        Token::Caret => Some(BinOp::BitXor),
        Token::Shl => Some(BinOp::Shl),
        Token::Shr => Some(BinOp::Shr),
        _ => None,
    }
}

/// Operators that chain without parentheses (RFC 0010, C3): associative,
/// so left-to-right grouping is the only reading. `-`, `/`, `%`, shifts
/// and comparisons keep their parentheses.
pub(crate) fn chainable(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Add
            | BinOp::Mul
            | BinOp::And
            | BinOp::Or
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor
    )
}

/// The operator of a compound assignment token (`+=` is `+`), RFC 0010.
pub(crate) fn compound_op(token: &Token) -> Option<BinOp> {
    Some(match token {
        Token::PlusEq => BinOp::Add,
        Token::MinusEq => BinOp::Sub,
        Token::StarEq => BinOp::Mul,
        Token::SlashEq => BinOp::Div,
        Token::PercentEq => BinOp::Rem,
        Token::AndEq => BinOp::BitAnd,
        Token::OrEq => BinOp::BitOr,
        Token::CaretEq => BinOp::BitXor,
        Token::ShlEq => BinOp::Shl,
        Token::ShrEq => BinOp::Shr,
        _ => return None,
    })
}

/// C operator precedence (higher binds tighter). Used only to decide
/// whether a suggested grouping preserves what a C reader expects.
fn c_precedence(op: BinOp) -> u8 {
    match op {
        BinOp::Mul | BinOp::Div | BinOp::Rem => 10,
        BinOp::Add | BinOp::Sub => 9,
        BinOp::Shl | BinOp::Shr => 8,
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 7,
        BinOp::Eq | BinOp::Ne => 6,
        BinOp::BitAnd => 5,
        BinOp::BitXor => 4,
        BinOp::BitOr => 3,
        BinOp::And => 2,
        BinOp::Or => 1,
    }
}

/// For a reserved builtin with no expression form (#174), what to write
/// instead. These words stay reserved (RFC 0001 leaves `unwrap` and
/// `unwrap_err` for a later RFC), so using one gets a pointer to the
/// working spelling rather than a bare "expected expression".
fn reserved_builtin_hint(tok: &Token) -> Option<&'static str> {
    Some(match tok {
        Token::Unwrap => {
            "fastC has no trapping unwrap: use `if let some(x) = e { ... } else { ... }` \
             (or `if let ok(x) = e`), or `unwrap_or(e, default)`"
        }
        Token::UnwrapErr => {
            "use `if let err(e) = r { ... }`, or `if let ok(v) = r { ... } else err(e) { ... }`"
        }
        Token::UnwrapChecked => {
            "`unwrap_checked` is only valid in `if let x = unwrap_checked(e) { ... }`; \
             or write `if let some(x) = e { ... }`"
        }
        Token::ToRaw | Token::ToRawm => {
            "convert a reference to a raw pointer with `cast`: `cast(raw(T), addr(x))` or \
             `cast(rawm(T), addrm(x))`"
        }
        Token::FromRaw | Token::FromRawm | Token::FromRawUnchecked | Token::FromRawmUnchecked => {
            "there is no raw-pointer-to-reference conversion yet; read or write through the \
             pointer with `deref(p)` or `at(p, i)` inside `unsafe`"
        }
        _ => return None,
    })
}
