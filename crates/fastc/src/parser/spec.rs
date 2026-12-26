//! Spec files (`specs/*.fcs`, #24).
//!
//! A spec file holds specifications only: `spec fn` declarations (a
//! signature and its contracts, no body), type aliases, which may be
//! refined, and (since 1.6, RFC 0023) constants and named predicates
//! that its clauses use. It cannot import anything (`use`, `mod`), so a spec never
//! depends on the code that implements it:
//!
//! ```text
//! /// Clamp `x` into `[lo, hi]`.
//! @requires(lo <= hi)
//! @ensures((result >= lo) && (result <= hi))
//! @example(clamp(5, 0, 3) == 3)
//! spec fn clamp(x: i32, lo: i32, hi: i32) -> i32;
//! ```
//!
//! A `spec fn` is represented as a [`FnDecl`] with an empty body.

use crate::ast::{Block, File, FnDecl, Item, PanicsAnnot};
use crate::diag::CompileError;
use crate::lexer::Token;

use super::Parser;
use super::decl::attach_doc_comments;

/// What a spec file may contain, for error hints.
const SPEC_ITEMS: &str = "a spec file holds `spec fn` declarations (contracts and a signature, \
                          no body), `type` aliases and opaque types (`type Store;`), `const` \
                          declarations and predicates (`pred name(x: T) = e;`); it cannot \
                          import or define code";

impl Parser<'_> {
    /// Parse a spec file: `spec fn` declarations and type aliases.
    pub fn parse_spec_file(&mut self) -> Result<File, CompileError> {
        self.check_entry_size()?;
        self.reserved_for_later()?;
        let mut items = Vec::new();
        while !self.is_at_end() {
            let docs = self.collect_doc_comments();
            if self.is_at_end() {
                break;
            }
            let attrs_start = self.current_span();
            let attrs = self.parse_fn_attrs()?;
            let item = match self.current() {
                Token::Ident(word) if word == "spec" && matches!(self.peek_at(1), Token::Fn) => {
                    let start = self.current_span().start;
                    self.advance(); // `spec`
                    self.advance(); // `fn`
                    let name = self.expect_ident()?;
                    let generics = self.parse_optional_type_params()?;
                    if !generics.is_empty() {
                        return Err(CompileError::parse_with_hint(
                            "a spec fn cannot be generic",
                            generics[0].span.clone(),
                            self.source,
                            "generic spec functions are not supported yet; \
                             write one spec per concrete type",
                        ));
                    }
                    self.consume(&Token::LParen, "expected '('")?;
                    let params = self.parse_param_list()?;
                    self.consume(&Token::RParen, "expected ')'")?;
                    if !self.check(&Token::Arrow) {
                        return Err(CompileError::parse_with_hint(
                            "expected '->'",
                            self.current_span(),
                            self.source,
                            "a spec fn names its return type, `-> void` included: \
                             specs stay explicit",
                        ));
                    }
                    self.advance();
                    let return_type = self.parse_type()?;
                    if self.check(&Token::LBrace) {
                        return Err(CompileError::parse_with_hint(
                            "a spec fn has no body",
                            self.current_span(),
                            self.source,
                            "end the declaration with `;` and implement it in src/ \
                             with `@implements(<spec module>::<name>)`",
                        ));
                    }
                    self.consume(&Token::Semi, "expected ';' after a spec fn signature")?;
                    let end = self.previous_span().end;
                    if let Some(i) = &attrs.implements {
                        return Err(CompileError::parse_with_hint(
                            "'@implements' is not allowed on a spec fn",
                            i.span.clone(),
                            self.source,
                            "`@implements` goes on the function in src/ that implements \
                             this spec",
                        ));
                    }
                    // `@panics(never)` is a promise every implementation
                    // must keep (#179); the other `@panics` forms are
                    // documentation of one implementation.
                    let panics_ok = matches!(attrs.panics, None | Some(PanicsAnnot::Never));
                    // `@validator` (RFC 0025): every implementation
                    // validates untrusted input, and the spec's `@ensures`
                    // is what valid means.
                    let validator = attrs
                        .annotations
                        .iter()
                        .any(|a| a == crate::untrusted::VALIDATOR);
                    if attrs
                        .annotations
                        .iter()
                        .any(|a| a != crate::untrusted::VALIDATOR)
                        || attrs.mem.is_some()
                        || !panics_ok
                        || attrs.purity.is_some()
                        || attrs.complexity.is_some()
                        || attrs.is_test
                    {
                        return Err(CompileError::parse_with_hint(
                            "only '@requires', '@ensures', '@example', '@panics(never)', \
                             '@validator' and '@verify' may annotate a spec fn",
                            attrs_start,
                            self.source,
                            "put other annotations on the implementation",
                        ));
                    }
                    Item::Fn(FnDecl {
                        is_pub: true,
                        is_unsafe: false,
                        name,
                        generics,
                        params,
                        return_type,
                        body: Block {
                            stmts: Vec::new(),
                            span: end..end,
                        },
                        span: start..end,
                        doc_comments: Vec::new(),
                        annotations: if validator {
                            vec![crate::untrusted::VALIDATOR.to_string()]
                        } else {
                            Vec::new()
                        },
                        requires: attrs.requires,
                        ensures: attrs.ensures,
                        mem: None,
                        panics: attrs.panics,
                        purity: None,
                        complexity: None,
                        is_test: false,
                        test_name: None,
                        test_domains: Vec::new(),
                        verify: attrs.verify,
                        implements: None,
                        examples: attrs.examples,
                        decreases: attrs.decreases,
                    })
                }
                // An opaque type (RFC 0017, since 1.6): `type Store;`, a
                // type an implementation defines in src/.
                Token::Ident(word)
                    if word == "type"
                        && matches!(self.peek_at(1), Token::Ident(_))
                        && matches!(self.peek_at(2), Token::Semi) =>
                {
                    if !attrs.is_empty() {
                        return Err(CompileError::parse_with_hint(
                            "annotations must be followed by `spec fn`",
                            attrs_start,
                            self.source,
                            SPEC_ITEMS,
                        ));
                    }
                    let start = self.current_span().start;
                    self.advance();
                    let name = self.expect_ident()?;
                    self.advance(); // `;`
                    let end = self.previous_span().end;
                    Item::TypeAlias(crate::ast::TypeAliasDecl {
                        name,
                        ty: crate::ast::TypeExpr::Infer,
                        refinement: None,
                        span: start..end,
                        doc_comments: Vec::new(),
                    })
                }
                Token::Ident(word)
                    if word == "type"
                        && matches!(self.peek_at(1), Token::Ident(_) | Token::Untrusted)
                        && matches!(self.peek_at(2), Token::Eq) =>
                {
                    if !attrs.is_empty() {
                        return Err(CompileError::parse_with_hint(
                            "annotations must be followed by `spec fn`",
                            attrs_start,
                            self.source,
                            SPEC_ITEMS,
                        ));
                    }
                    Item::TypeAlias(self.parse_type_alias()?)
                }
                // Constants and named predicates for the clauses (RFC 0023).
                Token::Const | Token::Ident(_)
                    if matches!(self.current(), Token::Const) || self.at_pred() =>
                {
                    if !attrs.is_empty() {
                        return Err(CompileError::parse_with_hint(
                            "annotations must be followed by `spec fn`",
                            attrs_start,
                            self.source,
                            SPEC_ITEMS,
                        ));
                    }
                    if matches!(self.current(), Token::Const) {
                        Item::Const(self.parse_const_decl()?)
                    } else {
                        let mut p = self.parse_pred()?;
                        p.is_pub = true;
                        Item::Fn(p)
                    }
                }
                Token::Use | Token::Mod => {
                    return Err(CompileError::parse_with_hint(
                        "spec files cannot import",
                        self.current_span(),
                        self.source,
                        "a spec must not depend on the code that implements it: \
                         declare the types it needs in the spec file itself",
                    ));
                }
                Token::Fn | Token::Pub | Token::Unsafe => {
                    return Err(CompileError::parse_with_hint(
                        "expected `spec fn` in a spec file",
                        self.current_span(),
                        self.source,
                        "declare `spec fn name(params) -> T;` with no body; \
                         the implementation lives in src/",
                    ));
                }
                _ => {
                    return Err(CompileError::parse_with_hint(
                        "expected `spec fn`, `type`, `const` or `pred` in a spec file",
                        self.current_span(),
                        self.source,
                        SPEC_ITEMS,
                    ));
                }
            };
            items.push(attach_doc_comments(item, docs));
        }
        Ok(File { items })
    }
}
