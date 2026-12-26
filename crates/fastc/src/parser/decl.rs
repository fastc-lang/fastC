//! Declaration parsing

use crate::ast::{
    BigO, ConstDecl, EnumDecl, ExternBlock, ExternItem, Field, FnDecl, FnProto, ImplBlock,
    ImplementsAnnot, Item, MemAnnot, ModDecl, ModuleHeader, OpaqueDecl, PanicsAnnot, Param,
    PurityLevel, Repr, Span, StructDecl, TraitDecl, TypeAliasDecl, TypeParam, UseDecl, UseItems,
    Variant,
};
use crate::diag::CompileError;
use crate::lexer::Token;
use crate::verify::VerifyLevel;

use super::Parser;

impl Parser<'_> {
    /// Parse a top-level item
    pub fn parse_item(&mut self) -> Result<Item, CompileError> {
        // Doc comments (`///`) attach to the next item. Collected here at
        // parse_item entry so every item kind benefits.
        let docs = self.collect_doc_comments();

        // Check for attributes
        let repr = if self.check(&Token::AtRepr) {
            Some(self.parse_repr_attr()?)
        } else {
            None
        };

        // Function-level annotations (`@noalloc` / `@nodiverg` /
        // `@pure`) precede `fn` and accumulate into a Vec attached
        // to the FnDecl. Collected here so they survive a `pub`
        // modifier or a leading `unsafe`. Same treatment for the
        // `@requires(...)` / `@ensures(...)` contract syntax. v1.3
        // adds four more structured annotations (`@mem` / `@panics`
        // / `@purity` / `@complexity`) plus `@test`; each can appear
        // at most once and they all join the same accumulator loop
        // so the order they appear in doesn't matter.
        let attrs = self.parse_fn_attrs()?;

        // Check for visibility modifier
        let is_pub = if self.check(&Token::Pub) {
            self.advance();
            true
        } else {
            false
        };

        if attrs.annotations.iter().any(|a| a.starts_with("stack("))
            && !matches!(self.current(), Token::Fn | Token::Unsafe)
        {
            return Err(self.error("@stack requires a function"));
        }
        let item = match self.current() {
            Token::Fn => {
                let mut f = self.parse_fn_decl(false)?;
                f.is_pub = is_pub;
                self.merge_outer_attrs(&mut f, attrs)?;
                Item::Fn(f)
            }
            Token::Unsafe => {
                self.advance();
                if self.check(&Token::Fn) {
                    let mut f = self.parse_fn_decl(true)?;
                    f.is_pub = is_pub;
                    self.merge_outer_attrs(&mut f, attrs)?;
                    Item::Fn(f)
                } else {
                    return Err(self.error("expected 'fn' after 'unsafe'"));
                }
            }
            Token::Struct => Item::Struct(self.parse_struct_decl(repr)?),
            Token::Enum => Item::Enum(self.parse_enum_decl(repr)?),
            Token::Const => Item::Const(self.parse_const_decl()?),
            Token::Opaque => Item::Opaque(self.parse_opaque_decl()?),
            Token::Extern => Item::Extern(self.parse_extern_block()?),
            Token::Use => Item::Use(self.parse_use_decl()?),
            Token::Mod => Item::Mod(self.parse_mod_decl(is_pub)?),
            Token::Impl => Item::Impl(self.parse_impl_block()?),
            Token::Trait => Item::Trait(self.parse_trait_decl()?),
            Token::Ident(word)
                if word == "pred"
                    && matches!(self.peek_at(2), Token::LParen)
                    && !matches!(self.peek_at(1), Token::Ident(_)) =>
            {
                let at = self.current_span();
                return Err(CompileError::parse_with_hint(
                    format!(
                        "`{}` can't name a predicate: it is a keyword",
                        self.peek_at(1)
                    ),
                    at,
                    self.source,
                    "give the predicate a name of its own, such as `is_valid`",
                ));
            }
            // `pred` is a contextual keyword (RFC 0023): `pred name(` at
            // item position, so `pred` stays usable as a name elsewhere.
            Token::Ident(word) if word == "pred" && self.at_pred() => {
                if !attrs.is_empty() {
                    return Err(CompileError::parse_with_hint(
                        "a predicate takes no annotations",
                        self.current_span(),
                        self.source,
                        "`pred name(args) = e;` is pure and checked like a contract clause; \
                         write a `@purity(pure) fn` for anything that needs annotations",
                    ));
                }
                let mut f = self.parse_pred()?;
                f.is_pub = is_pub;
                Item::Fn(f)
            }
            // `type` is a contextual keyword: `type Name = ...;` at item
            // position, so `type` stays usable as a name elsewhere.
            Token::Ident(word)
                if word == "type"
                    && matches!(self.peek_at(1), Token::Ident(_) | Token::Untrusted)
                    && matches!(self.peek_at(2), Token::Eq) =>
            {
                Item::TypeAlias(self.parse_type_alias()?)
            }
            Token::Ident(word)
                if matches!(
                    word.as_str(),
                    "int" | "void" | "char" | "long" | "static" | "unsigned" | "double" | "float"
                ) =>
            {
                return Err(CompileError::parse_with_hint(
                    "expected top-level item",
                    self.current_span(),
                    self.source,
                    "this looks like C. fastC functions are written \
                     `fn name(x: i32) -> i32 { ... }`",
                ));
            }
            Token::Ident(word) if word == "function" || word == "def" || word == "func" => {
                return Err(CompileError::parse_with_hint(
                    "expected top-level item",
                    self.current_span(),
                    self.source,
                    "fastC functions are written `fn name(x: i32) -> i32 { ... }`",
                ));
            }
            _ => {
                return Err(CompileError::parse_with_hint(
                    "expected top-level item",
                    self.current_span(),
                    self.source,
                    "top-level items are `fn`, `struct`, `enum`, `const`, `type`, `use`, \
                     `mod`, `impl`, `trait`, `extern` and `opaque`",
                ));
            }
        };

        Ok(attach_doc_comments(item, docs))
    }

    /// Parse `impl Type { ... }` (inherent) or `impl Trait for Type { ... }`
    /// (trait impl). The two are distinguished by the `for` keyword after
    /// the first identifier.
    fn parse_impl_block(&mut self) -> Result<ImplBlock, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Impl, "expected 'impl'")?;
        // The first name may be a trait (Ident) or, for inherent impls of
        // a primitive type (`impl i32 { ... }`, although unusual), a
        // primitive keyword. Accept both.
        let first = self.expect_type_name()?;
        let (trait_name, target) = if self.check(&Token::For) {
            self.advance();
            // The target after `for` is a type — primitive keywords are
            // valid here (`impl Eq for i32`).
            let target = self.expect_type_name()?;
            (Some(first), target)
        } else {
            (None, first)
        };
        self.consume(&Token::LBrace, "expected '{' after impl target")?;

        let mut methods = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            let is_unsafe = if self.check(&Token::Unsafe) {
                self.advance();
                true
            } else {
                false
            };
            // K1: an impl method may carry `@requires(...)` / `@ensures(...)`
            // / `@pure` / `@noalloc` / `@nodiverg` annotations before the
            // `fn` keyword — the same set top-level fns accept. We hand
            // off to `parse_fn_decl`, which absorbs the annotations
            // itself and then requires `fn`. The legacy hard check on
            // `Token::Fn` rejected impl methods that had contracts on
            // them and forced users to declare every method's
            // precondition externally.
            // `///` lines document the method (since 1.6, RFC 0022).
            let docs = if is_unsafe {
                Vec::new()
            } else {
                self.collect_doc_comments()
            };
            self.dangling_docs(&docs, "method")?;
            let is_unsafe = if !docs.is_empty() && self.check(&Token::Unsafe) {
                self.advance();
                true
            } else {
                is_unsafe
            };
            if !is_impl_method_start(self.current()) {
                return Err(self.error("expected 'fn' (or contract annotation) inside impl block"));
            }
            let mut method = self.parse_fn_decl(is_unsafe)?;
            method.doc_comments = docs;
            methods.push(method);
        }

        self.consume(&Token::RBrace, "expected '}' to close impl block")?;
        let end = self.previous_span().end;
        Ok(ImplBlock {
            target,
            trait_name,
            methods,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse `trait Foo { fn method(...) -> T; ... }`. Bodies are not
    /// permitted on trait method prototypes in v1 (no default methods).
    fn parse_trait_decl(&mut self) -> Result<TraitDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Trait, "expected 'trait'")?;
        let name = self.expect_type_binding()?;
        self.consume(&Token::LBrace, "expected '{' after trait name")?;

        let mut methods = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            // `///` lines document the method (since 1.6, RFC 0022).
            let docs = self.collect_doc_comments();
            self.dangling_docs(&docs, "method")?;
            let is_unsafe = if self.check(&Token::Unsafe) {
                self.advance();
                true
            } else {
                false
            };
            if !self.check(&Token::Fn) {
                return Err(self.error("expected 'fn' inside trait declaration"));
            }
            let mut proto = self.parse_fn_proto(is_unsafe, false)?;
            proto.doc_comments = docs;
            methods.push(proto);
        }

        self.consume(&Token::RBrace, "expected '}' to close trait declaration")?;
        let end = self.previous_span().end;
        Ok(TraitDecl {
            name,
            methods,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse @repr attribute
    fn parse_repr_attr(&mut self) -> Result<Repr, CompileError> {
        self.consume(&Token::AtRepr, "expected '@repr'")?;
        self.consume(&Token::LParen, "expected '(' after '@repr'")?;

        let repr = match self.current() {
            Token::Ident(s) if s == "C" => {
                self.advance();
                Repr::C
            }
            Token::I8 => {
                self.advance();
                Repr::I8
            }
            Token::U8 => {
                self.advance();
                Repr::U8
            }
            Token::I16 => {
                self.advance();
                Repr::I16
            }
            Token::U16 => {
                self.advance();
                Repr::U16
            }
            Token::I32 => {
                self.advance();
                Repr::I32
            }
            Token::U32 => {
                self.advance();
                Repr::U32
            }
            Token::I64 => {
                self.advance();
                Repr::I64
            }
            Token::U64 => {
                self.advance();
                Repr::U64
            }
            _ => return Err(self.error("expected repr kind (C, i8, u8, etc.)")),
        };

        self.consume(&Token::RParen, "expected ')'")?;
        Ok(repr)
    }

    /// At `pred name(` (RFC 0023)?
    pub(super) fn at_pred(&self) -> bool {
        matches!(self.current(), Token::Ident(w) if w == "pred")
            && matches!(self.peek_at(1), Token::Ident(_))
            && matches!(self.peek_at(2), Token::LParen | Token::LBracket)
    }

    /// Parse a named predicate, `pred name(params) = e;` (RFC 0023): a
    /// `@purity(pure)` function returning `bool` whose body is `return e;`,
    /// marked with [`crate::ast::PRED_ANNOTATION`].
    pub(super) fn parse_pred(&mut self) -> Result<FnDecl, CompileError> {
        let start = self.current_span().start;
        self.advance(); // `pred`
        let name = self.expect_ident()?;
        if self.check(&Token::LBracket) {
            return Err(CompileError::parse_with_hint(
                "a predicate cannot be generic",
                self.current_span(),
                self.source,
                "write one predicate per concrete type",
            ));
        }
        self.consume(&Token::LParen, "expected '('")?;
        let params = self.parse_param_list()?;
        self.consume(&Token::RParen, "expected ')'")?;
        if self.check(&Token::Arrow) || self.check(&Token::LBrace) {
            return Err(CompileError::parse_with_hint(
                "a predicate has no return type and no body",
                self.current_span(),
                self.source,
                "write `pred name(x: T) = <bool expression>;`; a predicate is always a bool",
            ));
        }
        self.consume(
            &Token::Eq,
            "expected '=' after the parameters of a predicate",
        )?;
        let outer = std::mem::replace(&mut self.pred_expr, true);
        let value = self.parse_expr();
        self.pred_expr = outer;
        let value = value?;
        self.consume(&Token::Semi, "expected ';' after a predicate")?;
        let end = self.previous_span().end;
        let vspan = value.span();
        Ok(FnDecl {
            is_pub: false,
            is_unsafe: false,
            name,
            generics: Vec::new(),
            params,
            return_type: crate::ast::TypeExpr::Primitive(crate::ast::PrimitiveType::Bool),
            body: crate::ast::Block {
                stmts: vec![Self::return_stmt(Some(value), vspan.start, vspan.end)?],
                span: vspan,
            },
            span: start..end,
            doc_comments: Vec::new(),
            annotations: vec![crate::ast::PRED_ANNOTATION.to_string()],
            requires: Vec::new(),
            ensures: Vec::new(),
            mem: None,
            panics: None,
            purity: Some(PurityLevel::Pure),
            complexity: None,
            is_test: false,
            test_name: None,
            test_domains: Vec::new(),
            verify: None,
            implements: None,
            examples: Vec::new(),
            decreases: None,
        })
    }

    /// Parse function declaration
    fn parse_fn_decl(&mut self, is_unsafe: bool) -> Result<FnDecl, CompileError> {
        let start = self.current_span().start;
        // Collect any annotation block (the boolean flags, contracts,
        // and v1.3 structured annotations) — every annotation kind may
        // appear at most once except `@requires` / `@ensures` which
        // accumulate. Permutation loop handles any token order.
        let attrs = self.parse_fn_attrs()?;
        let fn_line = self.line_start(self.current_span().start);
        self.consume(&Token::Fn, "expected 'fn'")?;
        let name = self.expect_ident()?;
        let generics = self.parse_optional_type_params()?;
        self.consume(&Token::LParen, "expected '('")?;

        let params = self.parse_param_list()?;

        self.consume(&Token::RParen, "expected ')'")?;
        // `-> void` may be left out (since 1.6, RFC 0010).
        let return_type = if self.check(&Token::LBrace) {
            crate::ast::TypeExpr::Void
        } else {
            self.consume(&Token::Arrow, "expected '->' or '{'")?;
            self.parse_type()?
        };
        let outer_fn = self.fn_line_start.replace(fn_line);
        let outer_misplaced = std::mem::take(&mut self.misplaced);
        let body = self.parse_block();
        self.move_misplaced_contracts(fn_line);
        self.fn_line_start = outer_fn;
        self.misplaced = outer_misplaced;
        let body = body?;
        let end = self.previous_span().end;

        Ok(FnDecl {
            is_pub: false,
            is_unsafe,
            name,
            generics,
            params,
            return_type,
            body,
            span: start..end,
            doc_comments: Vec::new(),
            annotations: attrs.annotations,
            requires: attrs.requires,
            ensures: attrs.ensures,
            mem: attrs.mem,
            panics: attrs.panics,
            purity: attrs.purity,
            complexity: attrs.complexity,
            is_test: attrs.is_test,
            test_name: None,
            test_domains: Vec::new(),
            verify: attrs.verify,
            implements: attrs.implements,
            examples: attrs.examples,
            decreases: attrs.decreases,
        })
    }

    /// Parse a function's annotation block: any number of attribute
    /// clauses in any order. `@requires` / `@ensures` accumulate; the
    /// others may appear at most once.
    pub(super) fn parse_fn_attrs(&mut self) -> Result<FnAttrs, CompileError> {
        let mut a = FnAttrs::default();
        loop {
            if self.check(&Token::AtStack) {
                if a.annotations.iter().any(|s| s.starts_with("stack(")) {
                    return Err(self.error("duplicate '@stack' on function"));
                }
                self.advance();
                self.consume(&Token::LParen, "expected '(' after '@stack'")?;
                self.consume(&Token::LtEq, "expected '<=' in '@stack'")?;
                let Token::IntLit(value) = self.current() else {
                    return Err(self.error("expected byte limit in '@stack'"));
                };
                let bytes =
                    u64::try_from(*value).map_err(|_| self.error("invalid '@stack' byte limit"))?;
                self.advance();
                self.consume(&Token::RParen, "expected ')' after byte limit")?;
                a.annotations.push(format!("stack(<= {bytes})"));
                continue;
            }
            let more_ann = self.parse_fn_annotations();
            let more_req = self.parse_fn_requires()?;
            let more_ens = self.parse_fn_ensures()?;
            let more_mem = self.parse_fn_mem()?;
            let more_panics = self.parse_fn_panics()?;
            let more_purity = self.parse_fn_purity()?;
            let more_complexity = self.parse_fn_complexity()?;
            let more_test = self.parse_fn_is_test();
            let more_verify = self.parse_fn_verify()?;
            let more_implements = self.parse_fn_implements()?;
            let more_examples = self.parse_fn_examples()?;
            let more_decreases = if self.check(&Token::AtDecreases) {
                Some(self.parse_decreases()?)
            } else {
                None
            };
            if more_ann.is_empty()
                && more_req.is_empty()
                && more_ens.is_empty()
                && more_mem.is_none()
                && more_panics.is_none()
                && more_purity.is_none()
                && more_complexity.is_none()
                && !more_test
                && more_verify.is_none()
                && more_implements.is_none()
                && more_examples.is_empty()
                && more_decreases.is_none()
            {
                if self.check(&Token::AtAlloc) {
                    return Err(CompileError::parse_with_hint(
                        "expected `@alloc(none)` or `@alloc(bounded)`",
                        self.current_span(),
                        self.source,
                        "`@alloc(none)`: the function never allocates; `@alloc(bounded)`: it allocates \
                         only pre-sized containers, outside loops, and never grows them",
                    ));
                }
                if self.check(&Token::AtOverflow) {
                    return Err(CompileError::parse_with_hint(
                        "expected `@overflow(wrap)`",
                        self.current_span(),
                        self.source,
                        "`@overflow(wrap)` makes unsigned `+ - *` in this function wrap modulo \
                         2^N instead of trapping (RFC 0033); checked arithmetic is the default \
                         and has no annotation",
                    ));
                }
                break;
            }
            if let Some(d) = more_decreases {
                if a.decreases.is_some() {
                    return Err(self.error(
                        "duplicate '@decreases' on function: list a lexicographic measure's \
                         components in one clause, `@decreases(a, b)`",
                    ));
                }
                a.decreases = Some(d);
            }
            a.examples.extend(more_examples);
            a.annotations.extend(more_ann);
            a.requires.extend(more_req);
            a.ensures.extend(more_ens);
            if let Some(m) = more_mem {
                if a.mem.is_some() {
                    return Err(self.error("duplicate '@mem' on function"));
                }
                a.mem = Some(m);
            }
            if let Some(p) = more_panics {
                if a.panics.is_some() {
                    return Err(self.error("duplicate '@panics' on function"));
                }
                a.panics = Some(p);
            }
            if let Some(p) = more_purity {
                if a.purity.is_some() {
                    return Err(self.error("duplicate '@purity' on function"));
                }
                a.purity = Some(p);
            }
            if let Some(c) = more_complexity {
                if a.complexity.is_some() {
                    return Err(self.error("duplicate '@complexity' on function"));
                }
                a.complexity = Some(c);
            }
            if more_test {
                a.is_test = true;
            }
            if let Some(v) = more_verify {
                if a.verify.is_some() {
                    return Err(self.error("duplicate '@verify' on function"));
                }
                a.verify = Some(v);
            }
            if let Some(i) = more_implements {
                if a.implements.is_some() {
                    return Err(self.error(
                        "duplicate '@implements' on function: a function implements one spec",
                    ));
                }
                a.implements = Some(i);
            }
        }
        Ok(a)
    }

    /// Attach the annotations written before `pub` (or `unsafe`) to a
    /// decl whose own annotation block was parsed by `parse_fn_decl`.
    fn merge_outer_attrs(&self, f: &mut FnDecl, outer: FnAttrs) -> Result<(), CompileError> {
        f.annotations = merge_annotations(&outer.annotations, &f.annotations);
        let mut rs = outer.requires;
        rs.append(&mut f.requires);
        f.requires = rs;
        let mut es = outer.ensures;
        es.append(&mut f.ensures);
        f.ensures = es;
        merge_v13_annotations(
            f,
            &outer.mem,
            &outer.panics,
            &outer.purity,
            &outer.complexity,
            outer.is_test,
        );
        self.merge_verify(f, outer.verify)?;
        let mut xs = outer.examples;
        xs.append(&mut f.examples);
        f.examples = xs;
        if let Some(d) = outer.decreases {
            if f.decreases.is_some() {
                return Err(self.error("duplicate '@decreases' on function"));
            }
            f.decreases = Some(d);
        }
        if let Some(i) = outer.implements {
            if f.implements.is_some() {
                return Err(self
                    .error("duplicate '@implements' on function: a function implements one spec"));
            }
            f.implements = Some(i);
        }
        Ok(())
    }

    /// Parse every `@example(expr)` at this position (#180). The clause is
    /// kept as written; its shape (`name(args) == value`) is checked by
    /// `crate::examples`, which can say what is wrong with it.
    fn parse_fn_examples(&mut self) -> Result<Vec<crate::ast::Expr>, CompileError> {
        let mut out = Vec::new();
        while matches!(self.current(), Token::AtExample) {
            self.advance();
            self.consume(&Token::LParen, "expected '(' after '@example'")?;
            out.push(self.parse_spec_expr()?);
            self.consume(&Token::RParen, "expected ')' to close '@example'")?;
        }
        Ok(out)
    }

    /// Parse `@implements(a::b::name)` if present (#24).
    fn parse_fn_implements(&mut self) -> Result<Option<ImplementsAnnot>, CompileError> {
        if !matches!(self.current(), Token::AtImplements) {
            return Ok(None);
        }
        let start = self.current_span().start;
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@implements'")?;
        let hint = "write the spec's path: `@implements(math::clamp)` binds to \
                    `spec fn clamp` in specs/math.fcs";
        let mut path = Vec::new();
        loop {
            match self.current() {
                Token::Ident(name) => {
                    path.push(name.clone());
                    self.advance();
                }
                _ => {
                    return Err(CompileError::parse_with_hint(
                        "expected a spec path inside '@implements(...)'",
                        self.current_span(),
                        self.source,
                        hint,
                    ));
                }
            }
            if self.check(&Token::ColonColon) {
                self.advance();
            } else {
                break;
            }
        }
        if path.len() < 2 {
            return Err(CompileError::parse_with_hint(
                "'@implements' needs the spec file's module and the spec's name",
                start..self.current_span().end,
                self.source,
                hint,
            ));
        }
        self.consume(&Token::RParen, "expected ')' to close '@implements'")?;
        let end = self.previous_span().end;
        Ok(Some(ImplementsAnnot {
            path,
            span: start..end,
        }))
    }

    /// Parse `@verify(V0|V1|V2|V3)` if present: the function's own
    /// verification level, which can only raise the build's.
    fn parse_fn_verify(&mut self) -> Result<Option<VerifyLevel>, CompileError> {
        if !matches!(self.current(), Token::AtVerify) {
            return Ok(None);
        }
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@verify'")?;
        let level = match self.current() {
            Token::Ident(name) => name.parse::<VerifyLevel>().ok(),
            _ => None,
        };
        let Some(level) = level else {
            return Err(self.error("expected 'V0', 'V1', 'V2' or 'V3' inside '@verify(...)'"));
        };
        self.advance();
        self.consume(&Token::RParen, "expected ')' to close '@verify'")?;
        Ok(Some(level))
    }

    /// Attach an outer `@verify(..)` (written before `pub`) to a decl
    /// whose own annotation block may also have declared one.
    fn merge_verify(&self, f: &mut FnDecl, outer: Option<VerifyLevel>) -> Result<(), CompileError> {
        if let Some(level) = outer {
            if f.verify.is_some() {
                return Err(self.error("duplicate '@verify' on function"));
            }
            f.verify = Some(level);
        }
        Ok(())
    }

    /// Parse zero-or-more `@requires(<expr>)` clauses. Each clause's
    /// expression is the boolean condition the caller must satisfy.
    /// Lower turns each into `if (!cond) fc_trap();` at body entry.
    fn parse_fn_requires(&mut self) -> Result<Vec<crate::ast::Expr>, CompileError> {
        let mut out = Vec::new();
        while matches!(self.current(), Token::AtRequires) {
            self.advance();
            self.consume(&Token::LParen, "expected '(' after '@requires'")?;
            let cond = self.parse_spec_expr()?;
            self.consume(&Token::RParen, "expected ')' to close '@requires'")?;
            out.push(cond);
        }
        Ok(out)
    }

    /// Parse zero-or-more `@ensures(<expr>)` postcondition clauses.
    /// Inside the expression, the identifier `result` is reserved
    /// for the value the function returns; the lower pass binds it
    /// at every `return EXPR;` site. v1 checks at runtime via
    /// `if (!cond) fc_trap();`; v2.1 SMT-discharges what it can.
    fn parse_fn_ensures(&mut self) -> Result<Vec<crate::ast::Expr>, CompileError> {
        let mut out = Vec::new();
        while matches!(self.current(), Token::AtEnsures) {
            self.advance();
            self.consume(&Token::LParen, "expected '(' after '@ensures'")?;
            let cond = self.parse_spec_expr()?;
            self.consume(&Token::RParen, "expected ')' to close '@ensures'")?;
            out.push(cond);
        }
        Ok(out)
    }

    /// Parse zero-or-more `@flag` attributes that precede a fn decl.
    /// Each well-known flag becomes a string in the returned vec;
    /// unknown attributes are caller-rejected at the lexer level
    /// because they show up as `Token::At` followed by something
    /// the parser doesn't recognize here.
    fn parse_fn_annotations(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            match self.current() {
                Token::AtNoalloc => {
                    self.advance();
                    out.push("noalloc".to_string());
                }
                Token::AtNodiverg => {
                    self.advance();
                    out.push("nodiverg".to_string());
                }
                Token::AtTerminates => {
                    self.advance();
                    out.push(crate::ast::TERMINATES.to_string());
                }
                Token::AtPure => {
                    self.advance();
                    out.push("pure".to_string());
                }
                Token::AtStub => {
                    self.advance();
                    out.push(crate::ast::STUB.to_string());
                }
                // `@alloc(none)` / `@alloc(bounded)` (#295, RFC 0019).
                // `none` lexes as the keyword of `none(T)`.
                Token::AtAlloc
                    if matches!(self.peek_at(1), Token::LParen)
                        && matches!(self.peek_at(3), Token::RParen)
                        && matches!(self.peek_at(2), Token::None | Token::Ident(_)) =>
                {
                    let word = match self.peek_at(2) {
                        Token::None => "none".to_string(),
                        Token::Ident(w) if w == "bounded" => w.clone(),
                        _ => break,
                    };
                    for _ in 0..4 {
                        self.advance();
                    }
                    out.push(format!("alloc({})", word));
                }
                // RFC 0025: the function validates `untrusted(T)` input.
                Token::AtValidator => {
                    self.advance();
                    out.push("validator".to_string());
                }
                // `@overflow(wrap)` (RFC 0033): unsigned `+ - *` wrap.
                // `wrap` is the only mode; checked is the default.
                Token::AtOverflow
                    if matches!(self.peek_at(1), Token::LParen)
                        && matches!(self.peek_at(2), Token::Ident(w) if w == "wrap")
                        && matches!(self.peek_at(3), Token::RParen) =>
                {
                    for _ in 0..4 {
                        self.advance();
                    }
                    if !out.iter().any(|a| a == crate::ast::OVERFLOW_WRAP) {
                        out.push(crate::ast::OVERFLOW_WRAP.to_string());
                    }
                }
                // RFC 0024: keep every `@requires` entry check.
                Token::AtExportChecked => {
                    self.advance();
                    out.push(crate::ast::EXPORT_CHECKED.to_string());
                }
                _ => break,
            }
        }
        out
    }

    /// Parse `@test` if present. Returns true on consumption.
    /// `@test`-marked free fns are gated by `--test` at the build driver
    /// (B3); inline `test { }` blocks set this implicitly on every fn
    /// inside the block.
    fn parse_fn_is_test(&mut self) -> bool {
        if matches!(self.current(), Token::AtTest) {
            self.advance();
            true
        } else {
            false
        }
    }

    /// Parse `@mem(arena = <ident>)` if present.
    fn parse_fn_mem(&mut self) -> Result<Option<MemAnnot>, CompileError> {
        if !matches!(self.current(), Token::AtMem) {
            return Ok(None);
        }
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@mem'")?;
        let key = self.expect_ident()?;
        if key != "arena" {
            return Err(self.error("expected 'arena' inside '@mem(...)'"));
        }
        self.consume(&Token::Eq, "expected '=' after 'arena'")?;
        let arena = self.expect_ident()?;
        self.consume(&Token::RParen, "expected ')' to close '@mem'")?;
        Ok(Some(MemAnnot { arena }))
    }

    /// Parse `@panics(never | no_explicit | always | on = <expr>)` if present.
    fn parse_fn_panics(&mut self) -> Result<Option<PanicsAnnot>, CompileError> {
        if !matches!(self.current(), Token::AtPanics) {
            return Ok(None);
        }
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@panics'")?;
        let kind = self.expect_ident()?;
        let annot = match kind.as_str() {
            "never" => PanicsAnnot::Never,
            "no_explicit" => PanicsAnnot::NoExplicit,
            "always" => PanicsAnnot::Always,
            "on" => {
                self.consume(&Token::Eq, "expected '=' after 'on'")?;
                let cond = self.parse_spec_expr()?;
                PanicsAnnot::On(cond)
            }
            _ => {
                return Err(self.error(
                    "expected 'never', 'no_explicit', 'always', or 'on' inside '@panics(...)'",
                ));
            }
        };
        self.consume(&Token::RParen, "expected ')' to close '@panics'")?;
        Ok(Some(annot))
    }

    /// Parse `@purity(pure | effect | io)` if present.
    fn parse_fn_purity(&mut self) -> Result<Option<PurityLevel>, CompileError> {
        if !matches!(self.current(), Token::AtPurity) {
            return Ok(None);
        }
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@purity'")?;
        let kind = self.expect_ident()?;
        let level = match kind.as_str() {
            "pure" => PurityLevel::Pure,
            "effect" => PurityLevel::Effect,
            "io" => PurityLevel::Io,
            _ => return Err(self.error("expected 'pure', 'effect', or 'io' inside '@purity(...)'")),
        };
        self.consume(&Token::RParen, "expected ')' to close '@purity'")?;
        Ok(Some(level))
    }

    /// Parse `@complexity(O(<shape>))` if present.
    /// Recognized shapes: `1`, `n`, `log n`, `n log n`, `n^k`, `2^n`.
    fn parse_fn_complexity(&mut self) -> Result<Option<BigO>, CompileError> {
        if !matches!(self.current(), Token::AtComplexity) {
            return Ok(None);
        }
        self.advance();
        self.consume(&Token::LParen, "expected '(' after '@complexity'")?;
        let head = self.expect_ident()?;
        if head != "O" {
            return Err(self.error("expected 'O' inside '@complexity(...)'"));
        }
        self.consume(&Token::LParen, "expected '(' after 'O'")?;
        let bigo = self.parse_bigo_inner()?;
        self.consume(&Token::RParen, "expected ')' to close 'O(...)'")?;
        self.consume(&Token::RParen, "expected ')' to close '@complexity'")?;
        Ok(Some(bigo))
    }

    /// Parse the shape inside `O(...)`. Accepts a small DSL:
    /// `1` → Const; `n` → N; `log n` → Log; `n log n` → NLogN;
    /// `n^k` → NPow(k); `2^n` → Exp. Anything else falls back to
    /// `BigO::Other` capturing the original text.
    fn parse_bigo_inner(&mut self) -> Result<BigO, CompileError> {
        // Try `1`
        if let Token::IntLit(1) = self.current() {
            self.advance();
            return Ok(BigO::Const);
        }
        // Try `2^n` (exponential)
        if let Token::IntLit(2) = self.current() {
            self.advance();
            if self.check(&Token::Caret) {
                self.advance();
                if matches!(self.current(), Token::Ident(s) if s == "n") {
                    self.advance();
                    return Ok(BigO::Exp);
                }
                return Err(self.error("expected 'n' after '2^' inside O(...)"));
            }
            return Ok(BigO::Other("2".to_string()));
        }
        // Try ident-led shapes (log, n, ...)
        let first = match self.current() {
            Token::Ident(s) => s.clone(),
            _ => return Err(self.error("expected shape (1, n, log n, n log n, n^k, 2^n)")),
        };
        self.advance();
        match first.as_str() {
            "log" => {
                if matches!(self.current(), Token::Ident(s) if s == "n") {
                    self.advance();
                    Ok(BigO::Log)
                } else {
                    Err(self.error("expected 'n' after 'log' inside O(...)"))
                }
            }
            "n" => {
                if matches!(self.current(), Token::Ident(s) if s == "log") {
                    self.advance();
                    if matches!(self.current(), Token::Ident(s) if s == "n") {
                        self.advance();
                        return Ok(BigO::NLogN);
                    }
                    return Err(self.error("expected 'n' after 'n log' inside O(...)"));
                }
                if self.check(&Token::Caret) {
                    self.advance();
                    if let Token::IntLit(k) = self.current() {
                        let k_val = *k;
                        self.advance();
                        if !(2..=32).contains(&k_val) {
                            return Err(self.error("'n^k' inside O(...) requires 2 ≤ k ≤ 32"));
                        }
                        return Ok(BigO::NPow(k_val as u32));
                    }
                    return Err(self.error("expected integer after 'n^' inside O(...)"));
                }
                Ok(BigO::N)
            }
            other => Ok(BigO::Other(other.to_string())),
        }
    }

    /// Parse function prototype (no body)
    /// Parse a prototype. `allow_variadic` is true for extern blocks
    /// only; a trait method can't end in `...`.
    fn parse_fn_proto(
        &mut self,
        is_unsafe: bool,
        allow_variadic: bool,
    ) -> Result<FnProto, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Fn, "expected 'fn'")?;
        let name = self.expect_ident()?;
        let generics = self.parse_optional_type_params()?;
        self.consume(&Token::LParen, "expected '('")?;

        let (params, variadic) = if allow_variadic {
            let (params, ellipsis) = self.parse_param_list_variadic()?;
            (params, ellipsis.is_some())
        } else {
            (self.parse_param_list()?, false)
        };

        self.consume(&Token::RParen, "expected ')'")?;
        // `-> void` may be left out (since 1.6, RFC 0010).
        let return_type = if self.check(&Token::Semi) {
            crate::ast::TypeExpr::Void
        } else {
            self.consume(&Token::Arrow, "expected '->' or ';'")?;
            self.parse_type()?
        };
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        Ok(FnProto {
            is_unsafe,
            name,
            generics,
            params,
            variadic,
            return_type,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse `[T, U, V]` after a function name, returning an empty vec if no
    /// type parameter list is present. Each parameter may carry trait
    /// bounds: `T: Bound1 + Bound2`.
    pub(super) fn parse_optional_type_params(&mut self) -> Result<Vec<TypeParam>, CompileError> {
        if !self.check(&Token::LBracket) {
            return Ok(Vec::new());
        }
        self.advance(); // consume '['

        let mut params = Vec::new();
        if !self.check(&Token::RBracket) {
            loop {
                let start = self.current_span().start;
                let name = self.expect_type_binding()?;
                let mut bounds = Vec::new();
                if self.check(&Token::Colon) {
                    self.advance();
                    loop {
                        bounds.push(self.expect_ident()?);
                        if !self.check(&Token::Plus) {
                            break;
                        }
                        self.advance();
                    }
                }
                let end = self.previous_span().end;
                params.push(TypeParam {
                    name,
                    bounds,
                    span: start..end,
                });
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
        self.consume(&Token::RBracket, "expected ']'")?;
        Ok(params)
    }

    /// Parse a parameter list that may not end in `...`: a fastC
    /// function, a trait method or a spec fn. Only extern prototypes can
    /// be variadic (#181, RFC 0004).
    pub(super) fn parse_param_list(&mut self) -> Result<Vec<Param>, CompileError> {
        let (params, ellipsis) = self.parse_param_list_variadic()?;
        if let Some(span) = ellipsis {
            return Err(CompileError::parse_with_hint(
                "variadic parameters (`...`) are only allowed on C functions declared in an \
                 `extern` block",
                span,
                self.source,
                "fastC functions can't be variadic: take a slice or a fixed parameter list. \
                 To call a variadic C function, declare it in `extern \"C\" { ... }`",
            ));
        }
        Ok(params)
    }

    /// Parse a parameter list, allowing a trailing `...` after at least
    /// one named parameter (C11 has no `f(...)`). Returns the span of the
    /// `...`, if any.
    fn parse_param_list_variadic(&mut self) -> Result<(Vec<Param>, Option<Span>), CompileError> {
        let mut params = Vec::new();

        if self.check(&Token::Ellipsis) {
            return Err(CompileError::parse_with_hint(
                "a variadic function needs at least one named parameter before `...`",
                self.current_span(),
                self.source,
                "C11 requires a named parameter before `...`, as in \
                 `fn printf(fmt: raw(u8), ...) -> i32;`",
            ));
        }
        if !self.check(&Token::RParen) {
            loop {
                if self.check(&Token::Ellipsis) {
                    let span = self.current_span();
                    self.advance();
                    if !self.check(&Token::RParen) {
                        return Err(CompileError::parse_with_hint(
                            "`...` must be the last parameter",
                            span,
                            self.source,
                            "write the named parameters first: `fn f(a: i32, ...) -> i32;`",
                        ));
                    }
                    return Ok((params, Some(span)));
                }
                let param_start = self.current_span().start;
                let name = self.expect_ident()?;
                self.consume(&Token::Colon, "expected ':'")?;
                let ty = self.parse_type()?;
                let param_end = self.previous_span().end;

                params.push(Param {
                    name,
                    ty,
                    span: param_start..param_end,
                });

                if !self.check(&Token::Comma) {
                    break;
                }
                self.advance();
                // A trailing comma (since 1.6, RFC 0022).
                if self.check(&Token::RParen) {
                    break;
                }
            }
        }

        Ok((params, None))
    }

    /// Parse struct declaration
    fn parse_struct_decl(&mut self, repr: Option<Repr>) -> Result<StructDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Struct, "expected 'struct'")?;
        let name = self.expect_type_binding()?;
        let generics = self.parse_optional_type_params()?;
        self.consume(&Token::LBrace, "expected '{'")?;

        let mut fields = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            // `///` lines document the field (since 1.6, RFC 0022).
            let doc_comments = self.collect_doc_comments();
            self.dangling_docs(&doc_comments, "field")?;
            let field_start = self.current_span().start;
            let field_name = self.expect_ident()?;
            self.consume(&Token::Colon, "expected ':'")?;
            let ty = self.parse_type()?;
            let field_end = self.previous_span().end;

            fields.push(Field {
                name: field_name,
                ty,
                span: field_start..field_end,
                doc_comments,
            });

            if self.check(&Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        self.consume(&Token::RBrace, "expected '}'")?;
        let end = self.previous_span().end;

        Ok(StructDecl {
            repr,
            name,
            generics,
            fields,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse enum declaration
    fn parse_enum_decl(&mut self, repr: Option<Repr>) -> Result<EnumDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Enum, "expected 'enum'")?;
        let name = self.expect_type_binding()?;
        let generics = self.parse_optional_type_params()?;
        self.consume(&Token::LBrace, "expected '{'")?;

        let mut variants = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            // `///` lines document the variant (since 1.6, RFC 0022).
            let doc_comments = self.collect_doc_comments();
            self.dangling_docs(&doc_comments, "variant")?;
            let var_start = self.current_span().start;
            let var_name = self.expect_ident()?;

            let fields = if self.check(&Token::LParen) {
                self.advance();
                let mut types = Vec::new();
                if !self.check(&Token::RParen) {
                    types.push(self.parse_type()?);
                    while self.check(&Token::Comma) {
                        self.advance();
                        if self.check(&Token::RParen) {
                            break;
                        }
                        types.push(self.parse_type()?);
                    }
                }
                self.consume(&Token::RParen, "expected ')'")?;
                Some(types)
            } else {
                None
            };

            let var_end = self.previous_span().end;
            variants.push(Variant {
                name: var_name,
                fields,
                span: var_start..var_end,
                doc_comments,
            });

            if self.check(&Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        self.consume(&Token::RBrace, "expected '}'")?;
        let end = self.previous_span().end;

        Ok(EnumDecl {
            repr,
            name,
            generics,
            variants,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// `type Name = Type;` or `type Name = Type where pred;` (#22).
    pub(super) fn parse_type_alias(&mut self) -> Result<TypeAliasDecl, CompileError> {
        let start = self.current_span().start;
        self.advance(); // `type`
        let name = self.expect_type_binding()?;
        self.consume(&Token::Eq, "expected '=' in type alias")?;
        let ty = self.parse_type()?;
        let refinement = if matches!(self.current(), Token::Ident(w) if w == "where") {
            self.advance();
            Some(self.parse_spec_expr()?)
        } else {
            None
        };
        if !self.check(&Token::Semi) {
            return Err(CompileError::parse_with_hint(
                "expected ';' after type alias",
                self.current_span(),
                self.source,
                "a type alias is `type Name = Type;`, or with a refinement \
                 `type Port = u16 where self > 0;`",
            ));
        }
        self.advance();
        let end = self.previous_span().end;
        Ok(TypeAliasDecl {
            name,
            ty,
            refinement,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse const declaration
    pub(super) fn parse_const_decl(&mut self) -> Result<ConstDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Const, "expected 'const'")?;
        let name = self.expect_ident()?;
        self.consume(&Token::Colon, "expected ':'")?;
        let ty = self.parse_type()?;
        self.consume(&Token::Eq, "expected '='")?;
        let value = self.parse_const_expr()?;
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        Ok(ConstDecl {
            name,
            ty,
            value,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse opaque declaration
    fn parse_opaque_decl(&mut self) -> Result<OpaqueDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Opaque, "expected 'opaque'")?;
        let name = self.expect_type_binding()?;
        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        Ok(OpaqueDecl {
            name,
            span: start..end,
            doc_comments: Vec::new(),
        })
    }

    /// Parse extern block
    fn parse_extern_block(&mut self) -> Result<ExternBlock, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Extern, "expected 'extern'")?;

        let abi = match self.current().clone() {
            Token::StringLit(s) => {
                self.advance();
                s
            }
            _ => return Err(self.error("expected ABI string (e.g., \"C\")")),
        };

        self.consume(&Token::LBrace, "expected '{'")?;

        let mut items = Vec::new();
        while !self.check(&Token::RBrace) && !self.is_at_end() {
            // `///` lines document the item (since 1.6, RFC 0022; before,
            // they were a parse error here, #308).
            let docs = self.collect_doc_comments();
            self.dangling_docs(&docs, "item")?;
            // Check for attributes
            let repr = if self.check(&Token::AtRepr) {
                Some(self.parse_repr_attr()?)
            } else {
                None
            };

            let item = match self.current() {
                Token::Fn => {
                    let mut p = self.parse_fn_proto(false, true)?;
                    p.doc_comments = docs;
                    ExternItem::Fn(p)
                }
                Token::Unsafe => {
                    self.advance();
                    let mut p = self.parse_fn_proto(true, true)?;
                    p.doc_comments = docs;
                    ExternItem::Fn(p)
                }
                Token::Struct => {
                    let mut d = self.parse_struct_decl(repr)?;
                    d.doc_comments = docs;
                    ExternItem::Struct(d)
                }
                Token::Enum => {
                    let mut d = self.parse_enum_decl(repr)?;
                    d.doc_comments = docs;
                    ExternItem::Enum(d)
                }
                Token::Opaque => {
                    let mut d = self.parse_opaque_decl()?;
                    d.doc_comments = docs;
                    ExternItem::Opaque(d)
                }
                _ => return Err(self.error("expected extern item")),
            };
            items.push(item);
        }

        self.consume(&Token::RBrace, "expected '}'")?;
        let end = self.previous_span().end;

        Ok(ExternBlock {
            abi,
            items,
            span: start..end,
        })
    }

    /// Parse use declaration
    /// Syntax: use path::to::item;
    ///         use path::to::{item1, item2};
    ///         use path::to::*;
    ///         use module;
    fn parse_use_decl(&mut self) -> Result<UseDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Use, "expected 'use'")?;

        // Parse the path
        let mut path = Vec::new();
        path.push(self.expect_ident()?);

        // Check for :: path continuation or ;
        while self.check(&Token::ColonColon) {
            self.advance();

            // Check for special endings
            if self.check(&Token::Star) {
                // use path::*;
                self.advance();
                self.consume(&Token::Semi, "expected ';'")?;
                let end = self.previous_span().end;
                return Ok(UseDecl {
                    path,
                    items: UseItems::Glob,
                    span: start..end,
                });
            }

            if self.check(&Token::LBrace) {
                // use path::{item1, item2};
                self.advance();
                let mut items = Vec::new();

                if !self.check(&Token::RBrace) {
                    items.push(self.expect_ident()?);
                    while self.check(&Token::Comma) {
                        self.advance();
                        if self.check(&Token::RBrace) {
                            break;
                        }
                        items.push(self.expect_ident()?);
                    }
                }

                self.consume(&Token::RBrace, "expected '}'")?;
                self.consume(&Token::Semi, "expected ';'")?;
                let end = self.previous_span().end;
                return Ok(UseDecl {
                    path,
                    items: UseItems::Multiple(items),
                    span: start..end,
                });
            }

            // Regular path segment
            path.push(self.expect_ident()?);
        }

        self.consume(&Token::Semi, "expected ';'")?;
        let end = self.previous_span().end;

        // If path has only one element, it's a module import
        // Otherwise, the last element is the item being imported
        let (path, items) = if path.len() == 1 {
            (path, UseItems::Module)
        } else {
            let item = path.pop().unwrap();
            (path, UseItems::Single(item))
        };

        Ok(UseDecl {
            path,
            items,
            span: start..end,
        })
    }

    /// Parse module declaration
    /// Syntax: mod name;           (load from file)
    ///         mod name { ... }    (inline module)
    fn parse_mod_decl(&mut self, is_pub: bool) -> Result<ModDecl, CompileError> {
        let start = self.current_span().start;
        self.consume(&Token::Mod, "expected 'mod'")?;
        let name = self.expect_ident()?;

        // Check for inline module body or external file reference
        let (body, header) = if self.check(&Token::LBrace) {
            self.advance();
            // v1.3 module-level headers: `//! @key = "value"` lines at
            // the top of the body, before any item. The collector
            // consumes only consecutive `//!` LineComments; if there
            // are none, header stays None and the module is a legacy
            // header-less module (compiles fine when not in strict
            // mode).
            let hdr = self.collect_module_header()?;
            let mut items = Vec::new();
            while !self.check(&Token::RBrace) && !self.is_at_end() {
                items.push(self.parse_item()?);
            }
            self.consume(&Token::RBrace, "expected '}'")?;
            (Some(items), hdr)
        } else {
            self.consume(&Token::Semi, "expected ';' or '{'")?;
            (None, None)
        };

        let end = self.previous_span().end;
        let inline = body.is_some();

        Ok(ModDecl {
            is_pub,
            name,
            body,
            span: start..end,
            inline,
            header,
        })
    }

    /// Consume any `//!` inner-doc lines at the current position and
    /// parse them as `@key = "value"` pairs into a `ModuleHeader`.
    /// Returns `Ok(None)` if no `//!` lines were present (legacy
    /// module). Validates only at the per-line level here; cross-
    /// module checks (uniqueness, exhaustiveness) happen in
    /// `module_graph::validate`.
    fn collect_module_header(&mut self) -> Result<Option<ModuleHeader>, CompileError> {
        // Quick check: are we looking at any `//!` line?
        if !matches!(self.current(), Token::LineComment(t) if crate::lexer::is_inner_doc(t)) {
            return Ok(None);
        }
        let mut header = ModuleHeader::default();
        while let Token::LineComment(text) = self.current().clone() {
            if !crate::lexer::is_inner_doc(&text) {
                break;
            }
            let body = crate::lexer::inner_doc_text(&text);
            header.raw_lines.push(body.clone());
            let line_span = self.current_span();
            self.advance();
            // Empty `//!` lines and `//! free-text` lines are accepted
            // but only the `@key = "..."` form populates fields.
            let trimmed = body.trim();
            if trimmed.is_empty() || !trimmed.starts_with('@') {
                continue;
            }
            parse_header_kv(
                &header.raw_lines.last().cloned().unwrap_or_default(),
                &mut header,
            )
            .map_err(|m| CompileError::parse(m, line_span, self.source))?;
        }
        Ok(Some(header))
    }
}

/// Parse one `@key = "value"` line into the header struct.
fn parse_header_kv(line: &str, header: &mut ModuleHeader) -> Result<(), String> {
    let trimmed = line.trim();
    let after_at = match trimmed.strip_prefix('@') {
        Some(s) => s,
        None => return Ok(()),
    };
    let eq_pos = match after_at.find('=') {
        Some(p) => p,
        None => return Err(format!("module header '{}' missing '='", trimmed)),
    };
    let key = after_at[..eq_pos].trim();
    let rest = after_at[eq_pos + 1..].trim();
    // The value is exactly one quoted string. Text after the closing
    // quote (a trailing `// comment`, a second string) is rejected
    // rather than kept: keeping it silently changed the value and let
    // `@owns` / `@arch` checks pass that should fail (#170).
    let Some(inner) = rest.strip_prefix('"') else {
        return Err(format!(
            "module header '@{}' value must be a quoted string, e.g. @{} = \"...\"",
            key, key
        ));
    };
    let Some(close) = inner.find('"') else {
        return Err(format!(
            "module header '@{}' value is missing its closing quote",
            key
        ));
    };
    let trailing = inner[close + 1..].trim();
    if !trailing.is_empty() {
        return Err(format!(
            "unexpected text `{}` after the value of module header '@{}'; \
             put comments on their own `//` line",
            trailing, key
        ));
    }
    let value = inner[..close].to_string();
    match key {
        "module" => header.module_name = Some(value),
        "owns" => header.owns = split_csv(&value),
        "arch" => header.arch = Some(value),
        "depends" => header.depends = split_csv(&value),
        "threading" => header.threading = Some(value),
        "invariants" => header.invariants.push(value),
        _ => return Err(format!("unknown module-header key: '@{}'", key)),
    }
    Ok(())
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// Attach a `Vec<String>` of doc-comment lines to whichever item variant
/// supports them. Items that don't carry docs (Use, Extern, Mod) drop
/// the docs silently — they predate the doc-comment feature and have no
/// natural home for them yet.
pub(super) fn attach_doc_comments(item: Item, docs: Vec<String>) -> Item {
    if docs.is_empty() {
        return item;
    }
    match item {
        Item::Fn(mut d) => {
            d.doc_comments = docs;
            Item::Fn(d)
        }
        Item::Struct(mut d) => {
            d.doc_comments = docs;
            Item::Struct(d)
        }
        Item::Enum(mut d) => {
            d.doc_comments = docs;
            Item::Enum(d)
        }
        Item::Const(mut d) => {
            d.doc_comments = docs;
            Item::Const(d)
        }
        Item::Trait(mut d) => {
            d.doc_comments = docs;
            Item::Trait(d)
        }
        Item::Impl(mut d) => {
            d.doc_comments = docs;
            Item::Impl(d)
        }
        Item::TypeAlias(mut d) => {
            d.doc_comments = docs;
            Item::TypeAlias(d)
        }
        Item::Opaque(mut d) => {
            d.doc_comments = docs;
            Item::Opaque(d)
        }
        // Use/Extern/Mod don't carry docs.
        other => other,
    }
}

/// K1: the legal start tokens for a method declaration inside an
/// `impl Type { … }` block. `Fn` is the historical case; the four
/// annotation tokens cover `@requires` / `@ensures` / `@pure` /
/// `@noalloc` / `@nodiverg` interleaved before the `fn` keyword.
/// `parse_fn_decl` consumes the annotations itself; this helper
/// only needs to recognize their token shape so the impl-block
/// loop doesn't bail out before the handoff.
fn is_impl_method_start(tok: &crate::lexer::Token) -> bool {
    use crate::lexer::Token;
    matches!(
        tok,
        Token::Fn
            | Token::AtRequires
            | Token::AtEnsures
            | Token::AtPure
            | Token::AtStub
            | Token::AtStack
            | Token::AtNoalloc
            | Token::AtNodiverg
            | Token::AtAlloc
            | Token::AtTerminates
            | Token::AtDecreases
            | Token::AtValidator
            | Token::AtExportChecked
            | Token::AtOverflow
            | Token::AtMem
            | Token::AtPanics
            | Token::AtPurity
            | Token::AtComplexity
            | Token::AtTest
            | Token::AtVerify
            | Token::AtImplements
            | Token::AtExample
    )
}

/// Merge two annotation vectors, keeping order and deduplicating
/// case-sensitively. Used so `@pure` written before `pub fn` and
/// `@noalloc` written between `pub` and `fn` both end up on the
/// final FnDecl.annotations.
fn merge_annotations(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    for x in a.iter().chain(b.iter()) {
        if !out.iter().any(|s| s == x) {
            out.push(x.clone());
        }
    }
    out
}

/// Merge v1.3 structured annotations collected at the outer `parse_item`
/// level onto the FnDecl `parse_fn_decl` has already populated. The
/// inner-level decl already rejected duplicates within its own block;
/// here we only need to OR in the outer-collected values. If a field
/// is set in both, the outer (earlier-parsed) value wins.
fn merge_v13_annotations(
    f: &mut FnDecl,
    mem: &Option<MemAnnot>,
    panics: &Option<PanicsAnnot>,
    purity: &Option<PurityLevel>,
    complexity: &Option<BigO>,
    is_test: bool,
) {
    if let Some(m) = mem
        && f.mem.is_none()
    {
        f.mem = Some(m.clone());
    }
    if let Some(p) = panics
        && f.panics.is_none()
    {
        f.panics = Some(p.clone());
    }
    if let Some(p) = purity
        && f.purity.is_none()
    {
        f.purity = Some(p.clone());
    }
    if let Some(c) = complexity
        && f.complexity.is_none()
    {
        f.complexity = Some(c.clone());
    }
    if is_test {
        f.is_test = true;
    }
}

/// A function's annotation block, as parsed by `parse_fn_attrs`.
#[derive(Default)]
pub(super) struct FnAttrs {
    pub annotations: Vec<String>,
    pub requires: Vec<crate::ast::Expr>,
    pub ensures: Vec<crate::ast::Expr>,
    pub mem: Option<MemAnnot>,
    pub panics: Option<PanicsAnnot>,
    pub purity: Option<PurityLevel>,
    pub complexity: Option<BigO>,
    pub is_test: bool,
    pub verify: Option<VerifyLevel>,
    pub implements: Option<ImplementsAnnot>,
    pub examples: Vec<crate::ast::Expr>,
    pub decreases: Option<crate::ast::Decreases>,
}

impl FnAttrs {
    /// True when no clause was written.
    pub fn is_empty(&self) -> bool {
        self.annotations.is_empty()
            && self.requires.is_empty()
            && self.ensures.is_empty()
            && self.mem.is_none()
            && self.panics.is_none()
            && self.purity.is_none()
            && self.complexity.is_none()
            && !self.is_test
            && self.verify.is_none()
            && self.implements.is_none()
            && self.examples.is_empty()
            && self.decreases.is_none()
    }
}
