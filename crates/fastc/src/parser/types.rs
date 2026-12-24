//! Type parsing

use crate::ast::{ConstExpr, PrimitiveType, TypeExpr};
use crate::diag::CompileError;
use crate::lexer::Token;

use super::Parser;

impl Parser<'_> {
    /// Parse a type expression
    pub fn parse_type(&mut self) -> Result<TypeExpr, CompileError> {
        match self.current().clone() {
            // Primitive types
            Token::I8 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::I8))
            }
            Token::I16 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::I16))
            }
            Token::I32 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::I32))
            }
            Token::I64 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::I64))
            }
            Token::U8 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::U8))
            }
            Token::U16 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::U16))
            }
            Token::U32 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::U32))
            }
            Token::U64 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::U64))
            }
            Token::F32 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::F32))
            }
            Token::F64 => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::F64))
            }
            Token::F32Ieee => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::F32Ieee))
            }
            Token::F64Ieee => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::F64Ieee))
            }
            Token::Bool => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::Bool))
            }
            Token::Usize => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::Usize))
            }
            Token::Isize => {
                self.advance();
                Ok(TypeExpr::Primitive(PrimitiveType::Isize))
            }
            Token::Void => {
                self.advance();
                Ok(TypeExpr::Void)
            }

            // Type constructors
            Token::Ref => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'ref'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(TypeExpr::Ref(Box::new(inner)))
            }
            Token::Mref => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'mref'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(TypeExpr::Mref(Box::new(inner)))
            }
            Token::Raw => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'raw'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(TypeExpr::Raw(Box::new(inner)))
            }
            Token::Rawm => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'rawm'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(TypeExpr::Rawm(Box::new(inner)))
            }
            // `own(T)` is reserved (#174): no expression creates an owned
            // pointer, so a type that no value can have is rejected here
            // rather than surfacing later as a type mismatch.
            Token::Own => Err(CompileError::parse_with_hint(
                "`own(T)` is a reserved type: no expression creates an `own(T)` value yet",
                self.current_span(),
                self.source,
                "use `rawm(T)` (released explicitly, e.g. `mem::free_bytes`) or an owning \
                 prelude type such as `Vec[T]` / `Str`",
            )),
            Token::Slice => {
                let start = self.current_span().start;
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'slice'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                if matches!(inner, TypeExpr::Void) {
                    return Err(self.void_payload_error(
                        start,
                        "slice(void) is not a valid type: slice elements must have a size",
                        "use `slice(u8)` for untyped bytes",
                    ));
                }
                Ok(TypeExpr::Slice(Box::new(inner)))
            }
            Token::Arr => {
                let start = self.current_span().start;
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'arr'")?;
                let elem_type = self.parse_type()?;
                self.consume(&Token::Comma, "expected ',' in arr type")?;
                let size = self.parse_const_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                if matches!(elem_type, TypeExpr::Void) {
                    return Err(self.void_payload_error(
                        start,
                        "arr(void, N) is not a valid type: array elements must have a size",
                        "use `arr(u8, N)` for raw bytes",
                    ));
                }
                Ok(TypeExpr::Arr(Box::new(elem_type), Box::new(size)))
            }
            Token::Opt => {
                let start = self.current_span().start;
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'opt'")?;
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                if matches!(inner, TypeExpr::Void) {
                    return Err(self.void_payload_error(
                        start,
                        "opt(void) is not a valid type: an optional must hold a value",
                        "use `bool` to signal presence, or `opt(T)` with a concrete T",
                    ));
                }
                Ok(TypeExpr::Opt(Box::new(inner)))
            }
            Token::Res => {
                let start = self.current_span().start;
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'res'")?;
                let ok_type = self.parse_type()?;
                self.consume(&Token::Comma, "expected ',' in res type")?;
                let err_type = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')'")?;
                if matches!(ok_type, TypeExpr::Void) {
                    return Err(self.void_payload_error(
                        start,
                        "res(void, E) is not a valid type: the success side must hold a value",
                        "return the error code directly (e.g. `-> E` or `-> opt(E)`), \
                         or use a placeholder success type such as `res(bool, E)`",
                    ));
                }
                if matches!(err_type, TypeExpr::Void) {
                    return Err(self.void_payload_error(
                        start,
                        "res(T, void) is not a valid type: the error side must hold a value",
                        "use `opt(T)` when failure carries no information",
                    ));
                }
                Ok(TypeExpr::Res(Box::new(ok_type), Box::new(err_type)))
            }

            // Function type
            Token::Fn | Token::Unsafe => {
                let is_unsafe = if self.check(&Token::Unsafe) {
                    self.advance();
                    true
                } else {
                    false
                };
                self.consume(&Token::Fn, "expected 'fn'")?;
                self.consume(&Token::LParen, "expected '(' in function type")?;

                let mut params = Vec::new();
                if !self.check(&Token::RParen) {
                    params.push(self.parse_type()?);
                    while self.check(&Token::Comma) {
                        self.advance();
                        if self.check(&Token::RParen) {
                            break;
                        }
                        params.push(self.parse_type()?);
                    }
                }
                self.consume(&Token::RParen, "expected ')'")?;
                self.consume(&Token::Arrow, "expected '->' in function type")?;
                let ret = self.parse_type()?;

                Ok(TypeExpr::Fn {
                    is_unsafe,
                    params,
                    ret: Box::new(ret),
                })
            }

            Token::Untrusted if self.peek_at(1) == &Token::LParen => {
                let start = self.current_span().start;
                self.advance();
                self.advance();
                let inner = self.parse_type()?;
                self.consume(&Token::RParen, "expected ')' to close 'untrusted('")?;
                match inner {
                    TypeExpr::Void => Err(self.void_payload_error(
                        start,
                        "untrusted(void) is not a valid type: there is no data to distrust",
                        "write the type of the data a peer sent, e.g. `untrusted(slice(u8))`",
                    )),
                    // `untrusted(untrusted(T))` says nothing more.
                    TypeExpr::Untrusted(t) => Ok(TypeExpr::Untrusted(t)),
                    t => Ok(TypeExpr::Untrusted(Box::new(t))),
                }
            }

            // Named type, optionally with type arguments: `Foo` or `Pair[i32, f64]`
            Token::Ident(name) => {
                self.advance();
                if self.check(&Token::LBracket) {
                    self.advance(); // consume '['
                    let mut args = Vec::new();
                    if !self.check(&Token::RBracket) {
                        loop {
                            args.push(self.parse_type()?);
                            if !self.check(&Token::Comma) {
                                break;
                            }
                            self.advance();
                            // A trailing comma (since 1.6, RFC 0022).
                            if self.check(&Token::RBracket) {
                                break;
                            }
                        }
                    }
                    self.consume(&Token::RBracket, "expected ']' in type arguments")?;
                    Ok(TypeExpr::NamedGeneric(name, args))
                } else {
                    Ok(TypeExpr::Named(name))
                }
            }

            Token::LBracket
                if matches!(self.peek_at(2), Token::Semi)
                    && matches!(self.peek_at(4), Token::RBracket) =>
            {
                Err(CompileError::parse_with_hint(
                    "expected type",
                    self.current_span(),
                    self.source,
                    format!(
                        "write the array type as `arr({}, {})`",
                        self.peek_at(1),
                        self.peek_at(3)
                    ),
                ))
            }
            _ => Err(self.error("expected type")),
        }
    }

    /// Type error for a type constructor whose payload is `void`
    /// (`opt(void)`, `res(void, E)`, `slice(void)`, ...). These have
    /// no valid C lowering, a struct field of type `void` is ill-formed,
    /// so fastC rejects them up front instead of emitting broken C.
    fn void_payload_error(&self, start: usize, message: &str, hint: &str) -> CompileError {
        let end = self.previous_span().end.max(start);
        CompileError::type_error_with_hint(message, start..end, self.source, hint)
    }

    /// Parse a constant expression
    pub fn parse_const_expr(&mut self) -> Result<ConstExpr, CompileError> {
        self.parse_const_binary()
    }

    fn parse_const_binary(&mut self) -> Result<ConstExpr, CompileError> {
        let left = self.parse_const_unary()?;

        // Check for binary operator
        if let Some(op) = self.try_parse_binop() {
            let right = self.parse_const_unary()?;

            // Check for chained binary operator (not allowed)
            if self.current().is_binary_op() {
                return Err(self.error("chained binary operators require parentheses"));
            }

            Ok(ConstExpr::Binary {
                op,
                lhs: Box::new(left),
                rhs: Box::new(right),
            })
        } else {
            Ok(left)
        }
    }

    fn parse_const_unary(&mut self) -> Result<ConstExpr, CompileError> {
        use crate::ast::UnaryOp;

        match self.current() {
            Token::Minus => {
                self.advance();
                let operand = self.parse_const_unary()?;
                Ok(ConstExpr::Unary {
                    op: UnaryOp::Neg,
                    operand: Box::new(operand),
                })
            }
            Token::Not => {
                self.advance();
                let operand = self.parse_const_unary()?;
                Ok(ConstExpr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                })
            }
            Token::Tilde => {
                self.advance();
                let operand = self.parse_const_unary()?;
                Ok(ConstExpr::Unary {
                    op: UnaryOp::BitNot,
                    operand: Box::new(operand),
                })
            }
            _ => self.parse_const_primary(),
        }
    }

    fn parse_const_primary(&mut self) -> Result<ConstExpr, CompileError> {
        match self.current().clone() {
            Token::IntLit(n) | Token::HexLit(n) | Token::BinLit(n) | Token::OctLit(n) => {
                self.advance();
                Ok(ConstExpr::IntLit(n))
            }
            // `'a'` is the integer literal 97 (RFC 0022).
            Token::CharLit(c) => {
                self.advance();
                Ok(ConstExpr::IntLit(i128::from(c)))
            }
            // A constant table (RFC 0022): `[a, b, c]` or `[v; N]`.
            Token::LBracket => {
                let start = self.current_span().start;
                self.advance();
                if self.check(&Token::RBracket) {
                    return Err(CompileError::parse_with_hint(
                        "an array literal needs at least one element",
                        start..self.current_span().end,
                        self.source,
                        "an `arr(T, N)` has `N >= 1` elements",
                    ));
                }
                let first = self.parse_const_expr()?;
                if self.check(&Token::Semi) {
                    self.advance();
                    let count = self.parse_const_expr()?;
                    self.consume(&Token::RBracket, "expected ']' after the array length")?;
                    return Ok(ConstExpr::Array {
                        elems: vec![first],
                        count: Some(Box::new(count)),
                    });
                }
                let mut elems = vec![first];
                while self.check(&Token::Comma) {
                    self.advance();
                    if self.check(&Token::RBracket) {
                        break;
                    }
                    elems.push(self.parse_const_expr()?);
                }
                self.consume(&Token::RBracket, "expected ',' or ']' in an array literal")?;
                Ok(ConstExpr::Array { elems, count: None })
            }
            Token::FloatLit(n) => {
                self.advance();
                Ok(ConstExpr::FloatLit(n))
            }
            Token::True => {
                self.advance();
                Ok(ConstExpr::BoolLit(true))
            }
            Token::False => {
                self.advance();
                Ok(ConstExpr::BoolLit(false))
            }
            // `embed("name")` (RFC 0026). A contextual keyword: a constant
            // expression could not call anything before, so `embed(` is new.
            Token::Ident(name) if name == "embed" && self.peek_at(1) == &Token::LParen => {
                self.advance();
                self.advance();
                let name = match self.current().clone() {
                    Token::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => {
                        return Err(CompileError::parse_with_hint(
                            "expected the name of an embedded data file",
                            self.current_span(),
                            self.source,
                            "write `embed(\"name\")`, where `name` is a key of `[embed]` in \
                             fastc.toml: `[embed] name = \"data/table.bin\"`",
                        ));
                    }
                };
                self.consume(&Token::RParen, "expected ')' to close 'embed('")?;
                Ok(ConstExpr::Embed(crate::ast::EmbedRef { name, data: None }))
            }
            Token::Ident(name) => {
                self.advance();
                Ok(ConstExpr::Ident(name))
            }
            Token::LParen => {
                self.advance();
                let inner = self.parse_const_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(ConstExpr::Paren(Box::new(inner)))
            }
            Token::Cast => {
                self.advance();
                self.consume(&Token::LParen, "expected '(' after 'cast'")?;
                let ty = self.parse_type()?;
                self.consume(&Token::Comma, "expected ',' in cast")?;
                let expr = self.parse_const_expr()?;
                self.consume(&Token::RParen, "expected ')'")?;
                Ok(ConstExpr::Cast {
                    ty,
                    expr: Box::new(expr),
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
                Ok(ConstExpr::CStr(s))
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
                Ok(ConstExpr::Bytes(s))
            }
            _ => Err(self.error("expected constant expression")),
        }
    }
}
