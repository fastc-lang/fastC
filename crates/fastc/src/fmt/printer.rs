//! Pretty printer for FastC AST
//!
//! The printer must reproduce every construct the parser accepts. Most of
//! that lives in the AST; the rest (free comments, attribute order, `pub`
//! on non-`mod` items, `test { }` grouping) comes from [`Layout`], which is
//! recovered from the token stream. See `tests/fmt_roundtrip.rs` for the
//! round-trip guarantees.

use super::layout::{AttrClause, AttrKind, Layout, LitValue};
use crate::ast::{
    BigO, BinOp, Block, Case, ConstDecl, ConstExpr, Decreases, ElseBranch, EnumDecl, Expr,
    ExternBlock, ExternItem, Field, FieldInit, File, FnDecl, FnProto, ForInit, ForStep, ImplBlock,
    Item, LetPattern, ModDecl, OpaqueDecl, PanicsAnnot, Param, PrimitiveType, PurityLevel, Repr,
    Span, Stmt, StructDecl, TraitDecl, TypeAliasDecl, TypeExpr, TypeParam, UnaryOp, UseDecl,
    UseItems, Variant,
};

/// Formatter for FastC source code
pub struct Formatter {
    output: String,
    indent: usize,
    /// Source text the AST was parsed from (empty for [`Formatter::new`]).
    source: String,
    layout: Layout,
    /// Index of the next free comment in `layout.comments` to emit.
    next_comment: usize,
    /// Printing the functions of a `test { }` block: their `is_test` is
    /// implied by the block and must not be re-emitted as `@test`.
    in_test_block: bool,
    /// Printing impl methods, where `unsafe` precedes the attributes.
    in_impl: bool,
    /// Printing a spec file (#24): functions are `spec fn` declarations
    /// with no body.
    spec_mode: bool,
    /// Span of the innermost item / statement / field being printed;
    /// where to look up literal spellings for span-less constant
    /// expressions.
    scope: Span,
    /// Printing a tree parsed with its surface form kept
    /// ([`crate::parser::Parser::keep_surface`]): each body shorthand of
    /// RFC 0010 is printed as written. Without it (a tree built or
    /// rewritten by the compiler) the long form is printed.
    surface: bool,
    /// `fastc fmt --compact`: print the compact form of RFC 0010 wherever
    /// it means the same (see [`super::compact`]).
    compact: bool,
    /// Where the next literal of a constant expression is looked for: the
    /// offset just past the last one printed. Constant expressions carry
    /// no spans, and an array of them can hold one value spelled two ways
    /// (`[97, 'a']`), so their literals are matched in source order.
    const_lit_cursor: usize,
}

impl Formatter {
    const INDENT_WIDTH: usize = 4;

    /// The line width `fastc fmt` keeps to (since 1.6, RFC 0022): a
    /// parameter list, an argument list, a struct literal or an array
    /// literal that would end past it is written one element per line,
    /// each followed by a comma. Fixed, so there is one canonical form.
    pub const LINE_WIDTH: usize = 100;

    /// Create a formatter that prints an AST without source layout
    /// information (no comments; attributes in canonical order).
    pub fn new() -> Self {
        Self::with_layout(String::new(), Layout::default())
    }

    /// Create a formatter for an AST parsed from `source`. Comments,
    /// attribute order, `pub` modifiers and `test { }` blocks are
    /// recovered from the source and preserved.
    pub fn for_source(source: &str) -> Self {
        let mut f = Self::with_layout(source.to_string(), Layout::scan(source));
        f.surface = true;
        f
    }

    /// Print the compact form of RFC 0010 (`fastc fmt --compact`): no
    /// `-> void`, conditions without parentheses. The tree is expected to
    /// have been through [`super::compact::rewrite`].
    pub fn set_compact(&mut self, on: bool) {
        self.compact = on;
    }

    fn with_layout(source: String, layout: Layout) -> Self {
        Self {
            output: String::new(),
            indent: 0,
            source,
            layout,
            next_comment: 0,
            in_test_block: false,
            in_impl: false,
            spec_mode: false,
            scope: 0..0,
            surface: false,
            compact: false,
            const_lit_cursor: 0,
        }
    }

    /// Print functions as `spec fn` declarations, for spec files (#24).
    pub fn set_spec_mode(&mut self, on: bool) {
        self.spec_mode = on;
    }

    /// Finish formatting and return the output
    pub fn finish(self) -> String {
        self.output
    }

    /// Write a string to the output
    fn write(&mut self, s: &str) {
        self.output.push_str(s);
    }

    /// Write indentation
    fn write_indent(&mut self) {
        for _ in 0..self.indent * Self::INDENT_WIDTH {
            self.output.push(' ');
        }
    }

    /// Write a newline followed by indentation
    fn newline(&mut self) {
        self.output.push('\n');
    }

    /// Write a line with indentation
    fn line(&mut self, s: &str) {
        self.write_indent();
        self.write(s);
        self.newline();
    }

    /// Write a comment (preserving original format)
    pub fn write_comment(&mut self, comment: &str) {
        self.write(comment);
        self.newline();
    }

    /// Emit a blank line unless the output is empty or already ends in one.
    fn blank_line(&mut self) {
        if !self.output.is_empty() && !self.output.ends_with("\n\n") {
            self.newline();
        }
    }

    // ---- comments -------------------------------------------------------

    fn has_comment_before(&self, pos: usize) -> bool {
        self.layout
            .comments
            .get(self.next_comment)
            .is_some_and(|c| c.span.start < pos)
    }

    /// Does the source have a blank line between `pos` and the next
    /// non-whitespace character?
    fn blank_line_after(&self, pos: usize) -> bool {
        let rest = self.source.get(pos..).unwrap_or("");
        let gap = &rest[..rest.len() - rest.trim_start().len()];
        gap.len() < rest.len() && gap.matches('\n').count() >= 2
    }

    /// Emit, one per line, every pending comment that starts before
    /// `pos`. With `keep_blank`, a blank line that followed a comment in
    /// the source is kept (used before items and statements, not before a
    /// closing brace).
    fn flush_comments(&mut self, pos: usize, keep_blank: bool) {
        while self.has_comment_before(pos) {
            let c = self.layout.comments[self.next_comment].clone();
            self.next_comment += 1;
            self.write_indent();
            self.write(&c.text);
            self.newline();
            if keep_blank && self.blank_line_after(c.span.end) {
                self.blank_line();
            }
        }
    }

    /// Comments before the node starting at `pos`.
    fn flush_before(&mut self, pos: usize) {
        self.flush_comments(pos, true);
    }

    /// Comments before a closing brace at the end of `span`.
    fn flush_before_close(&mut self, span: &Span) {
        self.flush_comments(span.end, false);
    }

    /// After a node ending at `end` has been printed (output ends with a
    /// newline): if the next comment sits on the same source line, move
    /// it onto the end of the printed line.
    fn trailing_comment(&mut self, end: usize) {
        let Some(c) = self.layout.comments.get(self.next_comment) else {
            return;
        };
        if c.span.start < end || !self.output.ends_with('\n') {
            return;
        }
        let gap = self.source.get(end..c.span.start).unwrap_or("\n");
        // A closing brace on the same line belongs to an enclosing
        // statement. Let that statement attach its own trailing comment.
        if gap.contains(['\n', '}']) {
            return;
        }
        let text = c.text.clone();
        self.next_comment += 1;
        self.output.pop();
        self.write(" ");
        self.write(&text);
        self.newline();
    }

    // ---- items ----------------------------------------------------------

    /// Format a complete file
    pub fn format_file(&mut self, file: &File) {
        self.format_items(&file.items, true);
        if self.has_comment_before(usize::MAX) {
            self.blank_line();
            self.flush_comments(usize::MAX, true);
        }
        // Never end on a blank line.
        while self.output.ends_with("\n\n") {
            self.output.pop();
        }
    }

    /// Format a sequence of items separated by blank lines (consecutive
    /// `use` declarations stay together). At the top level, functions
    /// from a `test { }` block are regrouped into that block.
    fn format_items(&mut self, items: &[Item], top_level: bool) {
        let mut i = 0;
        let mut prev: Option<&Item> = None;
        while i < items.len() {
            let item = &items[i];
            if let Some(p) = prev
                && (!same_simple_kind(p, item) || self.blank_line_between(p, item))
            {
                self.blank_line();
            }
            let block = match item {
                Item::Fn(f) if top_level => self.layout.test_block_at(f.span.start),
                _ => None,
            };
            if let Some(block) = block {
                let mut j = i;
                while let Some(Item::Fn(f)) = items.get(j) {
                    if !block.contains(&f.span.start) {
                        break;
                    }
                    j += 1;
                }
                self.format_test_block(&items[i..j], &block);
                prev = Some(&items[j - 1]);
                i = j;
                continue;
            }
            self.format_item(item);
            prev = Some(item);
            i += 1;
        }
    }

    /// Did the source separate these two adjacent items by a blank line?
    fn blank_line_between(&self, prev: &Item, next: &Item) -> bool {
        let (from, to) = (item_span(prev).end, item_span(next).start);
        let gap = self.source.get(from..to).unwrap_or("");
        let mut lines = gap.split('\n');
        lines.next(); // rest of `prev`'s last line
        let mut lines: Vec<&str> = lines.collect();
        lines.pop(); // start of `next`'s first line
        lines.iter().any(|l| l.trim().is_empty())
    }

    /// Format the functions of one `test { }` block.
    fn format_test_block(&mut self, fns: &[Item], block: &Span) {
        self.flush_before(block.start);
        self.line("test {");
        self.indent += 1;
        self.in_test_block = true;
        for (k, item) in fns.iter().enumerate() {
            if k > 0 {
                self.blank_line();
            }
            self.format_item(item);
        }
        self.in_test_block = false;
        self.flush_before_close(block);
        self.indent -= 1;
        self.line("}");
        self.trailing_comment(block.end);
    }

    /// Format a top-level item
    fn format_item(&mut self, item: &Item) {
        let span = item_span(item);
        let header_start = match item {
            Item::Fn(decl) => self
                .layout
                .attrs_for(decl.span.start)
                .first()
                .map_or(decl.span.start, |c| c.span.start.min(decl.span.start)),
            _ => span.start,
        };
        self.flush_before(header_start);
        let outer = std::mem::replace(&mut self.scope, span.clone());
        match item {
            Item::Fn(decl) => self.format_fn(decl),
            Item::Struct(decl) => self.format_struct(decl),
            Item::Enum(decl) => self.format_enum(decl),
            Item::Const(decl) => self.format_const(decl),
            Item::Opaque(decl) => self.format_opaque(decl),
            Item::Extern(block) => self.format_extern(block),
            Item::Use(decl) => self.format_use(decl),
            Item::Mod(decl) => self.format_mod(decl),
            Item::Impl(block) => self.format_impl(block),
            Item::Trait(decl) => self.format_trait(decl),
            Item::TypeAlias(decl) => self.format_type_alias(decl),
        }
        self.scope = outer;
        self.trailing_comment(span.end);
    }

    /// `pub ` if the item keyword at `keyword_start` was preceded by `pub`.
    fn write_pub(&mut self, keyword_start: usize) {
        if self.layout.pub_items.contains(&keyword_start) {
            self.write("pub ");
        }
    }

    fn format_doc_comments(&mut self, docs: &[String]) {
        for line in docs {
            self.write_indent();
            if line.is_empty() {
                self.write("///");
            } else {
                self.write("/// ");
                self.write(line);
            }
            self.newline();
        }
    }

    /// Format `[T: A + B, U]`; nothing for an empty list.
    fn format_generics(&mut self, generics: &[TypeParam]) {
        if generics.is_empty() {
            return;
        }
        self.write("[");
        for (i, g) in generics.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.write(&g.name);
            if !g.bounds.is_empty() {
                self.write(": ");
                self.write(&g.bounds.join(" + "));
            }
        }
        self.write("]");
    }

    /// Format a trait declaration.
    fn format_trait(&mut self, decl: &TraitDecl) {
        self.format_doc_comments(&decl.doc_comments);
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("trait ");
        self.write(&decl.name);
        self.write(" {");
        self.newline();
        self.indent += 1;
        for proto in &decl.methods {
            self.flush_before(proto.span.start);
            self.format_fn_proto(proto);
            self.trailing_comment(proto.span.end);
        }
        self.flush_before_close(&decl.span);
        self.indent -= 1;
        self.line("}");
    }

    /// Format an inherent or trait impl block.
    fn format_impl(&mut self, block: &ImplBlock) {
        self.format_doc_comments(&block.doc_comments);
        self.write_indent();
        self.write_pub(block.span.start);
        self.write("impl ");
        if let Some(trait_name) = &block.trait_name {
            self.write(trait_name);
            self.write(" for ");
        }
        self.write(&block.target);
        self.write(" {");
        self.newline();
        self.indent += 1;
        self.in_impl = true;
        for (i, method) in block.methods.iter().enumerate() {
            if i > 0 {
                self.blank_line();
            }
            self.format_item_fn(method);
        }
        self.in_impl = false;
        self.flush_before_close(&block.span);
        self.indent -= 1;
        self.line("}");
    }

    /// A function that is not wrapped in `Item` (impl method): same
    /// comment handling as `format_item`.
    fn format_item_fn(&mut self, decl: &FnDecl) {
        let start = self
            .layout
            .attrs_for(decl.span.start)
            .first()
            .map_or(decl.span.start, |c| c.span.start.min(decl.span.start));
        self.flush_before(start);
        self.format_fn(decl);
        self.trailing_comment(decl.span.end);
    }

    /// Format a function declaration
    fn format_fn(&mut self, decl: &FnDecl) {
        self.format_doc_comments(&decl.doc_comments);
        if let (true, Some(name)) = (decl.is_test_block(), &decl.test_name) {
            self.write_indent();
            self.write("test \"");
            self.write(&escape_string(name));
            self.write("\"");
            if !decl.test_domains.is_empty() {
                self.write("(");
                for (i, (p, r)) in decl.params.iter().zip(&decl.test_domains).enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.write(&format!("{} in {}..{}", p.name, r.start, r.end));
                }
                self.write(")");
            }
            self.write(" ");
            self.format_block(&decl.body);
            self.newline();
            return;
        }
        // `pred name(args) = e;` (RFC 0023).
        if let Some(value) = decl.pred_body() {
            self.write_indent();
            if !self.spec_mode {
                self.write_pub(decl.span.start);
            }
            self.write("pred ");
            self.write(&decl.name);
            // `format_params` writes the parentheses (RFC 0022 layout).
            self.format_params(&decl.params, false, 3);
            self.write(" = ");
            self.format_expr(value);
            self.write(";");
            self.newline();
            return;
        }
        let clauses = self.layout.attrs_for(decl.span.start).to_vec();
        // Inside an impl block `unsafe` must precede the attributes.
        let unsafe_first = self.in_impl && decl.is_unsafe;
        let wrote_attrs = self.format_fn_attrs(decl, &clauses, unsafe_first);
        // A comment after the last attribute still precedes the
        // declaration. Do not move it inside the function body.
        self.flush_before(decl.span.start);
        self.write_indent();
        if self.spec_mode {
            self.write("spec fn ");
            self.write(&decl.name);
            self.format_generics(&decl.generics);
            let ret = self.render(|f| {
                f.write(" -> ");
                f.format_type(&decl.return_type);
                f.write(";");
            });
            self.format_params(&decl.params, false, ret.chars().count());
            self.write(&ret);
            self.newline();
            return;
        }
        self.write_pub(decl.span.start);
        if decl.is_unsafe && !(unsafe_first && wrote_attrs) {
            self.write("unsafe ");
        }
        self.write("fn ");
        self.write(&decl.name);
        self.format_generics(&decl.generics);
        let ret = self.render(|f| {
            f.format_return(&decl.return_type, decl.span.start..decl.body.span.start);
            f.write(" {");
        });
        self.format_params(&decl.params, false, ret.chars().count());
        self.write(&ret[..ret.len() - 2]);
        self.write(" ");
        self.format_block(&decl.body);
        self.newline();
    }

    /// ` -> T` after a parameter list. `-> void` may be left out (RFC
    /// 0010): in the surface form it is printed when `header` (the source
    /// from the declaration's start to its body or `;`) wrote it, in the
    /// compact form never, and otherwise always.
    fn format_return(&mut self, ret: &TypeExpr, header: Span) {
        if *ret == TypeExpr::Void && self.omit_void(header) {
            return;
        }
        self.write(" -> ");
        self.format_type(ret);
    }

    fn omit_void(&self, header: Span) -> bool {
        if self.compact {
            return true;
        }
        if !self.surface {
            return false;
        }
        let text = self.source.get(header).unwrap_or("");
        let text = text.trim_end().trim_end_matches(';').trim_end();
        !text.ends_with("void")
    }

    /// Whether `e` is a parenthesis the parser made up (RFC 0010): the
    /// grouping of `a + b + c`, or of `x += e`. Its span is its contents'.
    fn synthetic_paren(&self, e: &Expr) -> bool {
        match e {
            Expr::Paren { inner, span } => {
                (self.surface || self.compact) && span.start < span.end && *span == inner.span()
            }
            _ => false,
        }
    }

    /// `lhs = rhs` printed as `lhs op= e` when the parser built it from
    /// that form (RFC 0010): `rhs` is a synthetic `(lhs op e)` whose
    /// left operand is `lhs` itself (same span).
    fn format_assign(&mut self, lhs: &Expr, rhs: &Expr) {
        if let Some((op, value)) = self.compound_parts(lhs, rhs) {
            self.format_expr(lhs);
            self.write(" ");
            self.write(binop_str(op));
            self.write("= ");
            self.format_expr(value);
            return;
        }
        self.format_expr(lhs);
        self.write(" = ");
        self.format_expr(rhs);
    }

    fn compound_parts<'e>(&self, lhs: &Expr, rhs: &'e Expr) -> Option<(BinOp, &'e Expr)> {
        if !self.synthetic_paren(rhs) {
            return None;
        }
        let Expr::Paren { inner, .. } = rhs else {
            return None;
        };
        let Expr::Binary {
            op,
            lhs: target,
            rhs: value,
            ..
        } = inner.as_ref()
        else {
            return None;
        };
        let span = lhs.span();
        (span.start < span.end && target.span() == span && compound_op(*op))
            .then_some((*op, value.as_ref()))
    }

    /// `if`, `while` and `switch` conditions. The surface form prints the
    /// condition as written (a parenthesised one is an `Expr::Paren`); the
    /// compact form drops the parentheses; the long form adds them.
    fn format_condition(&mut self, keyword: &str, cond: &Expr) {
        self.write(keyword);
        if self.compact {
            self.write(" ");
            // Strip every redundant outer pair in one pass. Keep the
            // last one if a struct literal could be read as the block.
            let mut bare = cond;
            while let Expr::Paren { inner, .. } = bare {
                if super::compact::needs_parens(inner) {
                    break;
                }
                bare = inner;
            }
            self.format_expr(bare);
            self.write(" ");
        } else if self.surface {
            self.write(" ");
            self.format_expr(cond);
            self.write(" ");
        } else {
            self.write(" (");
            self.format_expr(cond);
            self.write(") ");
        }
    }

    /// Emit every attribute clause of `decl`: first in the order recorded
    /// in `clauses` (source order), then anything the AST holds that
    /// `clauses` did not mention, in canonical order. Returns whether any
    /// clause was written.
    fn format_fn_attrs(
        &mut self,
        decl: &FnDecl,
        clauses: &[AttrClause],
        unsafe_first: bool,
    ) -> bool {
        let mut st = AttrState::default();
        let mut wrote = false;
        for clause in clauses {
            if !self.attr_available(decl, &st, &clause.kind) {
                continue;
            }
            self.flush_before(clause.span.start);
            self.write_attr_line(decl, &mut st, &clause.kind, unsafe_first && !wrote);
            wrote = true;
            self.trailing_comment(clause.span.end);
        }
        let mut rest: Vec<AttrKind> = vec![AttrKind::Implements];
        rest.extend(
            decl.annotations
                .iter()
                .filter_map(|a| flag_name(a).map(AttrKind::Flag)),
        );
        rest.extend(decl.requires.iter().map(|_| AttrKind::Requires));
        rest.extend(decl.ensures.iter().map(|_| AttrKind::Ensures));
        rest.push(AttrKind::Decreases);
        rest.extend(decl.examples.iter().map(|_| AttrKind::Example));
        rest.push(AttrKind::Alloc);
        rest.extend([
            AttrKind::Mem,
            AttrKind::Stack,
            AttrKind::Panics,
            AttrKind::Purity,
            AttrKind::Complexity,
            AttrKind::Verify,
        ]);
        if !self.in_test_block {
            rest.push(AttrKind::Test);
        }
        for kind in rest {
            if self.attr_available(decl, &st, &kind) {
                self.write_attr_line(decl, &mut st, &kind, unsafe_first && !wrote);
                wrote = true;
            }
        }
        wrote
    }

    /// Does `decl` still have an unprinted clause of this kind?
    fn attr_available(&self, decl: &FnDecl, st: &AttrState, kind: &AttrKind) -> bool {
        match kind {
            AttrKind::Flag(name) => {
                decl.annotations.iter().any(|a| a == name) && !st.flags.contains(name)
            }
            AttrKind::Requires => st.requires < decl.requires.len(),
            AttrKind::Ensures => st.ensures < decl.ensures.len(),
            AttrKind::Mem => decl.mem.is_some() && !st.mem,
            AttrKind::Stack => decl.stack_annotation().is_some() && !st.stack,
            AttrKind::Panics => decl.panics.is_some() && !st.panics,
            AttrKind::Purity => decl.purity.is_some() && !st.purity,
            AttrKind::Complexity => decl.complexity.is_some() && !st.complexity,
            AttrKind::Test => decl.is_test && !st.test,
            AttrKind::Verify => decl.verify.is_some() && !st.verify,
            AttrKind::Implements => decl.implements.is_some() && !st.implements,
            AttrKind::Example => st.examples < decl.examples.len(),
            AttrKind::Alloc => {
                decl.annotations.iter().any(|a| a.starts_with("alloc(")) && !st.alloc
            }
            AttrKind::Decreases => decl.decreases.is_some() && !st.decreases,
        }
    }

    /// Print one attribute clause on its own line. Caller checked
    /// `attr_available`.
    fn write_attr_line(
        &mut self,
        decl: &FnDecl,
        st: &mut AttrState,
        kind: &AttrKind,
        unsafe_prefix: bool,
    ) {
        self.write_indent();
        if unsafe_prefix {
            self.write("unsafe ");
        }
        match kind {
            AttrKind::Flag(name) => {
                st.flags.push(name);
                self.write("@");
                self.write(name);
            }
            AttrKind::Requires => {
                self.write("@requires(");
                self.format_expr(&decl.requires[st.requires]);
                self.write(")");
                st.requires += 1;
            }
            AttrKind::Ensures => {
                self.write("@ensures(");
                self.format_expr(&decl.ensures[st.ensures]);
                self.write(")");
                st.ensures += 1;
            }
            AttrKind::Mem => {
                st.mem = true;
                if let Some(m) = &decl.mem {
                    self.write("@mem(arena = ");
                    self.write(&m.arena);
                    self.write(")");
                }
            }
            AttrKind::Stack => {
                st.stack = true;
                self.write("@");
                self.write(decl.stack_annotation().unwrap());
            }
            AttrKind::Panics => {
                st.panics = true;
                match &decl.panics {
                    Some(PanicsAnnot::Never) => self.write("@panics(never)"),
                    Some(PanicsAnnot::NoExplicit) => self.write("@panics(no_explicit)"),
                    Some(PanicsAnnot::Always) => self.write("@panics(always)"),
                    Some(PanicsAnnot::On(cond)) => {
                        self.write("@panics(on = ");
                        self.format_expr(cond);
                        self.write(")");
                    }
                    None => {}
                }
            }
            AttrKind::Purity => {
                st.purity = true;
                self.write(match decl.purity {
                    Some(PurityLevel::Pure) => "@purity(pure)",
                    Some(PurityLevel::Effect) => "@purity(effect)",
                    Some(PurityLevel::Io) => "@purity(io)",
                    None => "",
                });
            }
            AttrKind::Complexity => {
                st.complexity = true;
                if let Some(c) = &decl.complexity {
                    self.write("@complexity(O(");
                    self.write(&bigo_str(c));
                    self.write("))");
                }
            }
            AttrKind::Test => {
                st.test = true;
                self.write("@test");
            }
            AttrKind::Verify => {
                st.verify = true;
                if let Some(v) = decl.verify {
                    self.write("@verify(");
                    self.write(&v.to_string());
                    self.write(")");
                }
            }
            AttrKind::Implements => {
                st.implements = true;
                if let Some(i) = &decl.implements {
                    self.write("@implements(");
                    self.write(&i.display());
                    self.write(")");
                }
            }
            AttrKind::Example => {
                self.write("@example(");
                self.format_expr(&decl.examples[st.examples]);
                self.write(")");
                st.examples += 1;
            }
            AttrKind::Alloc => {
                st.alloc = true;
                if let Some(a) = decl.annotations.iter().find(|a| a.starts_with("alloc(")) {
                    self.write("@");
                    self.write(a);
                }
            }
            AttrKind::Decreases => {
                st.decreases = true;
                if let Some(d) = &decl.decreases {
                    self.format_decreases(d);
                }
            }
        }
        self.newline();
    }

    /// Format a parenthesised parameter list (and `...` for a variadic
    /// extern), one parameter per line when it would end past the line
    /// width with `reserve` more columns after it.
    fn format_params(&mut self, params: &[Param], variadic: bool, reserve: usize) {
        let mut items: Vec<Option<&Param>> = params.iter().map(Some).collect();
        if variadic {
            items.push(None);
        }
        self.format_delimited(
            ("(", "("),
            &items,
            (")", ")"),
            !variadic,
            reserve,
            |f, p| match p {
                Some(param) => {
                    f.write(&param.name);
                    f.write(": ");
                    f.format_type(&param.ty);
                }
                None => f.write("..."),
            },
        );
    }

    /// `items` separated by `, ` on one line.
    fn format_list<T>(&mut self, items: &[T], mut item: impl FnMut(&mut Self, &T)) {
        for (i, it) in items.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            item(self, it);
        }
    }

    /// `open` `items` `close` on one line (`open.0`, `close.0`), or, when
    /// that line would end past [`Self::LINE_WIDTH`] with `reserve` more
    /// columns after it, one item per line, indented, each followed by a
    /// comma (the last one only with `trailing_comma`), between `open.1`
    /// and `close.1` (RFC 0022). The choice depends only on the tree, so
    /// formatting stays idempotent.
    fn format_delimited<T>(
        &mut self,
        open: (&str, &str),
        items: &[T],
        close: (&str, &str),
        trailing_comma: bool,
        reserve: usize,
        mut item: impl FnMut(&mut Self, &T),
    ) {
        let mark = self.output.len();
        let cursor = self.const_lit_cursor;
        let next_comment = self.next_comment;
        self.write(open.0);
        self.format_list(items, &mut item);
        self.write(close.0);
        if items.is_empty() || self.first_line_fits(mark, reserve) {
            return;
        }
        self.output.truncate(mark);
        self.const_lit_cursor = cursor;
        self.next_comment = next_comment;
        self.write(open.1);
        self.newline();
        self.indent += 1;
        for (i, it) in items.iter().enumerate() {
            self.write_indent();
            item(self, it);
            if trailing_comma || i + 1 < items.len() {
                self.write(",");
            }
            self.newline();
        }
        self.indent -= 1;
        self.write_indent();
        self.write(close.1);
    }

    /// An array literal of literals and names (`[1, 2, 3]`, a constant
    /// table): on one line when it fits, else as many elements per line as
    /// fit, each followed by a comma (RFC 0022).
    fn format_array_fill<T>(
        &mut self,
        elems: &[T],
        reserve: usize,
        mut item: impl FnMut(&mut Self, &T),
    ) {
        let mark = self.output.len();
        let cursor = self.const_lit_cursor;
        self.write("[");
        self.format_list(elems, &mut item);
        self.write("]");
        if self.first_line_fits(mark, reserve) {
            return;
        }
        self.output.truncate(mark);
        self.const_lit_cursor = cursor;
        let texts: Vec<String> = elems
            .iter()
            .map(|e| {
                let saved = std::mem::take(&mut self.output);
                item(self, e);
                std::mem::replace(&mut self.output, saved)
            })
            .collect();
        self.write("[");
        self.newline();
        self.indent += 1;
        self.write_indent();
        let start = self.indent * Self::INDENT_WIDTH;
        let mut col = start;
        for (i, t) in texts.iter().enumerate() {
            let w = t.chars().count() + 1;
            if col > start && col + 1 + w > Self::LINE_WIDTH {
                self.newline();
                self.write_indent();
                col = start;
            } else if i > 0 {
                self.write(" ");
                col += 1;
            }
            self.write(t);
            self.write(",");
            col += w;
        }
        self.newline();
        self.indent -= 1;
        self.write_indent();
        self.write("]");
    }

    /// Does the line holding output offset `mark` fit in the line width,
    /// up to the first line break written since `mark` (with `reserve`
    /// more columns when there is none)?
    fn first_line_fits(&self, mark: usize, reserve: usize) -> bool {
        let line_start = self.output[..mark].rfind('\n').map_or(0, |i| i + 1);
        let rest = &self.output[line_start..];
        let (line, more) = match rest.find('\n') {
            Some(i) => (&rest[..i], 0),
            None => (rest, reserve),
        };
        line.chars().count() + more <= Self::LINE_WIDTH
    }

    /// What `f` writes, without writing it (the literal cursor is left
    /// unchanged).
    fn render(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let saved = std::mem::take(&mut self.output);
        let cursor = self.const_lit_cursor;
        f(self);
        self.const_lit_cursor = cursor;
        std::mem::replace(&mut self.output, saved)
    }

    /// Format a struct declaration
    fn format_struct(&mut self, decl: &StructDecl) {
        self.format_doc_comments(&decl.doc_comments);
        if let Some(repr) = &decl.repr {
            self.format_repr(repr);
        }
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("struct ");
        self.write(&decl.name);
        self.format_generics(&decl.generics);
        self.write(" {");
        self.newline();

        self.indent += 1;
        for field in &decl.fields {
            self.flush_before(field.span.start);
            let outer = std::mem::replace(&mut self.scope, field.span.clone());
            self.format_field(field);
            self.scope = outer;
            self.trailing_comment(field.span.end);
        }
        self.flush_before_close(&decl.span);
        self.indent -= 1;

        self.line("}");
    }

    /// Format a struct field
    fn format_field(&mut self, field: &Field) {
        self.format_doc_comments(&field.doc_comments);
        self.write_indent();
        self.write(&field.name);
        self.write(": ");
        self.format_type(&field.ty);
        self.write(",");
        self.newline();
    }

    /// Format an enum declaration
    fn format_enum(&mut self, decl: &EnumDecl) {
        self.format_doc_comments(&decl.doc_comments);
        if let Some(repr) = &decl.repr {
            self.format_repr(repr);
        }
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("enum ");
        self.write(&decl.name);
        self.format_generics(&decl.generics);
        self.write(" {");
        self.newline();

        self.indent += 1;
        for variant in &decl.variants {
            self.flush_before(variant.span.start);
            let outer = std::mem::replace(&mut self.scope, variant.span.clone());
            self.format_variant(variant);
            self.scope = outer;
            self.trailing_comment(variant.span.end);
        }
        self.flush_before_close(&decl.span);
        self.indent -= 1;

        self.line("}");
    }

    /// Format an enum variant
    fn format_variant(&mut self, variant: &Variant) {
        self.format_doc_comments(&variant.doc_comments);
        self.write_indent();
        self.write(&variant.name);
        if let Some(fields) = &variant.fields {
            self.write("(");
            for (i, ty) in fields.iter().enumerate() {
                if i > 0 {
                    self.write(", ");
                }
                self.format_type(ty);
            }
            self.write(")");
        }
        self.write(",");
        self.newline();
    }

    /// Format a constant declaration
    fn format_const(&mut self, decl: &ConstDecl) {
        self.format_doc_comments(&decl.doc_comments);
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("const ");
        self.write(&decl.name);
        self.write(": ");
        self.format_type(&decl.ty);
        self.write(" = ");
        self.format_const_expr(&decl.value);
        self.write(";");
        self.newline();
    }

    /// `type Name = Type;` / `type Name = Type where pred;`
    fn format_type_alias(&mut self, decl: &TypeAliasDecl) {
        self.format_doc_comments(&decl.doc_comments);
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("type ");
        self.write(&decl.name);
        // An opaque type of a spec file (RFC 0017): `type Store;`.
        if decl.is_opaque() {
            self.write(";");
            self.newline();
            return;
        }
        self.write(" = ");
        self.format_type(&decl.ty);
        if let Some(pred) = &decl.refinement {
            self.write(" where ");
            self.format_expr(pred);
        }
        self.write(";");
        self.newline();
    }

    /// One `@invariant(e)` line per clause, then the `@decreases(...)`
    /// line (#294), before a loop.
    fn format_invariants(&mut self, invariants: &[Expr], decreases: Option<&Decreases>) {
        for inv in invariants {
            self.write_indent();
            self.write("@invariant(");
            self.format_expr(inv);
            self.write(")");
            self.newline();
        }
        if let Some(d) = decreases {
            self.write_indent();
            self.format_decreases(d);
            self.newline();
        }
    }

    /// `@decreases(a, b)` (#294).
    fn format_decreases(&mut self, d: &Decreases) {
        self.write("@decreases(");
        for (i, e) in d.exprs.iter().enumerate() {
            if i > 0 {
                self.write(", ");
            }
            self.format_expr(e);
        }
        self.write(")");
    }

    /// Format an opaque type declaration
    fn format_opaque(&mut self, decl: &OpaqueDecl) {
        self.format_doc_comments(&decl.doc_comments);
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("opaque ");
        self.write(&decl.name);
        self.write(";");
        self.newline();
    }

    /// Format an extern block
    fn format_extern(&mut self, block: &ExternBlock) {
        self.write_indent();
        self.write_pub(block.span.start);
        self.write("extern \"");
        self.write(&escape_string(&block.abi));
        self.write("\" {");
        self.newline();

        self.indent += 1;
        for item in &block.items {
            let span = match item {
                ExternItem::Fn(p) => p.span.clone(),
                ExternItem::Struct(d) => d.span.clone(),
                ExternItem::Enum(d) => d.span.clone(),
                ExternItem::Opaque(d) => d.span.clone(),
            };
            self.flush_before(span.start);
            self.format_extern_item(item);
            self.trailing_comment(span.end);
        }
        self.flush_before_close(&block.span);
        self.indent -= 1;

        self.line("}");
    }

    /// Format an extern item
    fn format_extern_item(&mut self, item: &ExternItem) {
        match item {
            ExternItem::Fn(proto) => self.format_fn_proto(proto),
            ExternItem::Struct(decl) => self.format_struct(decl),
            ExternItem::Enum(decl) => self.format_enum(decl),
            ExternItem::Opaque(decl) => self.format_opaque(decl),
        }
    }

    /// Format a use declaration
    fn format_use(&mut self, decl: &UseDecl) {
        self.write_indent();
        self.write_pub(decl.span.start);
        self.write("use ");

        // Write the path
        for (i, segment) in decl.path.iter().enumerate() {
            if i > 0 {
                self.write("::");
            }
            self.write(segment);
        }

        // Write the items
        match &decl.items {
            UseItems::Single(item) => {
                if !decl.path.is_empty() {
                    self.write("::");
                }
                self.write(item);
            }
            UseItems::Multiple(items) => {
                self.write("::{");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.write(item);
                }
                self.write("}");
            }
            UseItems::Glob => {
                self.write("::*");
            }
            UseItems::Module => {
                // Just the path, nothing extra
            }
        }

        self.write(";");
        self.newline();
    }

    /// Format a mod declaration
    fn format_mod(&mut self, decl: &ModDecl) {
        self.write_indent();
        if decl.is_pub {
            self.write("pub ");
        }
        self.write("mod ");
        self.write(&decl.name);

        match &decl.body {
            Some(items) => {
                self.write(" {");
                self.newline();
                self.indent += 1;
                if let Some(header) = &decl.header {
                    for raw in &header.raw_lines {
                        self.write_indent();
                        if raw.is_empty() {
                            self.write("//!");
                        } else {
                            self.write("//! ");
                            self.write(raw);
                        }
                        self.newline();
                    }
                    if !items.is_empty() {
                        self.blank_line();
                    }
                }
                self.format_items(items, false);
                self.flush_before_close(&decl.span);
                self.indent -= 1;
                self.line("}");
            }
            None => {
                self.write(";");
                self.newline();
            }
        }
    }

    /// Format a function prototype
    fn format_fn_proto(&mut self, proto: &FnProto) {
        self.format_doc_comments(&proto.doc_comments);
        self.write_indent();
        if proto.is_unsafe {
            self.write("unsafe ");
        }
        self.write("fn ");
        self.write(&proto.name);
        self.format_generics(&proto.generics);
        let ret = self.render(|f| {
            f.format_return(&proto.return_type, proto.span.clone());
            f.write(";");
        });
        self.format_params(&proto.params, proto.variadic, ret.chars().count());
        self.write(&ret);
        self.newline();
    }

    /// Format a repr attribute
    fn format_repr(&mut self, repr: &Repr) {
        self.write_indent();
        self.write("@repr(");
        self.write(match repr {
            Repr::C => "C",
            Repr::I8 => "i8",
            Repr::U8 => "u8",
            Repr::I16 => "i16",
            Repr::U16 => "u16",
            Repr::I32 => "i32",
            Repr::U32 => "u32",
            Repr::I64 => "i64",
            Repr::U64 => "u64",
        });
        self.write(")");
        self.newline();
    }

    /// Format a type expression
    fn format_type(&mut self, ty: &TypeExpr) {
        match ty {
            TypeExpr::Primitive(p) => self.write(primitive_name(*p)),
            TypeExpr::Named(name) => self.write(name),
            TypeExpr::NamedGeneric(name, args) => {
                self.write(name);
                self.write("[");
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.format_type(arg);
                }
                self.write("]");
            }
            TypeExpr::Ref(inner) => {
                self.write("ref(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Mref(inner) => {
                self.write("mref(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Untrusted(inner) => {
                self.write("untrusted(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Raw(inner) => {
                self.write("raw(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Rawm(inner) => {
                self.write("rawm(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Own(inner) => {
                self.write("own(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Slice(inner) => {
                self.write("slice(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Arr(inner, len) => {
                self.write("arr(");
                self.format_type(inner);
                self.write(", ");
                self.format_const_expr(len);
                self.write(")");
            }
            TypeExpr::Opt(inner) => {
                self.write("opt(");
                self.format_type(inner);
                self.write(")");
            }
            TypeExpr::Res(ok, err) => {
                self.write("res(");
                self.format_type(ok);
                self.write(", ");
                self.format_type(err);
                self.write(")");
            }
            TypeExpr::Fn {
                is_unsafe,
                params,
                ret,
            } => {
                if *is_unsafe {
                    self.write("unsafe ");
                }
                self.write("fn(");
                for (i, param) in params.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.format_type(param);
                }
                self.write(")");
                self.write(" -> ");
                self.format_type(ret);
            }
            TypeExpr::Void => self.write("void"),
            TypeExpr::Infer => self.write("_"),
        }
    }

    /// Format a block
    fn format_block(&mut self, block: &Block) {
        self.write("{");
        if block.stmts.is_empty() && !self.has_comment_before(block.span.end) {
            self.write("}");
            return;
        }
        self.newline();

        self.indent += 1;
        for stmt in &block.stmts {
            self.format_stmt(stmt);
        }
        self.flush_before_close(&block.span);
        self.indent -= 1;

        self.write_indent();
        self.write("}");
    }

    /// Format a statement on its own line(s), with the comments around it.
    ///
    /// Comments inside the statement's header (everything before its
    /// first nested block) move above it; comments inside nested blocks
    /// are placed by those blocks; a comment on the statement's last
    /// line stays there.
    fn format_stmt(&mut self, stmt: &Stmt) {
        let span = stmt_span(stmt);
        self.flush_before(span.start);
        if self.has_comment_before(span.end) {
            self.flush_before(stmt_header_end(stmt));
        }
        let outer = std::mem::replace(&mut self.scope, span.clone());
        self.format_stmt_body(stmt);
        self.scope = outer;
        self.trailing_comment(span.end);
    }

    /// Format a statement without comment handling.
    fn format_stmt_body(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let { name, ty, init, .. } => {
                self.write_indent();
                self.write("let ");
                self.write(name);
                if *ty != TypeExpr::Infer {
                    self.write(": ");
                    self.format_type(ty);
                }
                self.write(" = ");
                self.format_expr(init);
                self.write(";");
                self.newline();
            }
            Stmt::Assign { lhs, rhs, .. } => {
                self.write_indent();
                self.format_assign(lhs, rhs);
                self.write(";");
                self.newline();
            }
            Stmt::Assert { cond, .. } => {
                self.write_indent();
                self.write("@assert(");
                self.format_expr(cond);
                self.write(");");
                self.newline();
            }
            Stmt::GhostLet { name, ty, init, .. } => {
                self.write_indent();
                self.write("ghost let ");
                self.write(name);
                self.write(": ");
                self.format_type(ty);
                self.write(" = ");
                self.format_expr(init);
                self.write(";");
                self.newline();
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.write_indent();
                self.format_condition("if", cond);
                self.format_block(then_block);
                if let Some(else_branch) = else_block {
                    self.write(" else ");
                    match else_branch {
                        ElseBranch::ElseIf(stmt) => {
                            self.format_stmt_inline(stmt);
                        }
                        ElseBranch::Else(block) => {
                            self.format_block(block);
                        }
                    }
                }
                self.newline();
            }
            Stmt::IfLet { .. } => {
                self.write_indent();
                self.format_if_let(stmt);
                self.newline();
            }
            Stmt::Match {
                scrutinee,
                arms,
                if_let: true,
                ..
            } => {
                self.write_indent();
                self.write("if let ");
                if let Some(first) = arms.first() {
                    self.format_pattern(&first.pattern);
                    self.write(" = ");
                    self.format_expr(scrutinee);
                    self.write(" ");
                    self.format_block(&first.body);
                }
                if let Some(other) = arms.get(1) {
                    self.write(" else ");
                    self.format_block(&other.body);
                }
                self.newline();
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
                ..
            } => {
                self.write_indent();
                self.write("match ");
                // As written: `match e {` and `match (e) {` are the same.
                self.format_expr(scrutinee);
                self.write(" {");
                self.newline();
                self.indent += 1;
                for arm in arms {
                    self.flush_before(arm.span.start);
                    // Comments between the pattern and the block move above
                    // the arm.
                    self.flush_before(arm.body.span.start);
                    self.write_indent();
                    self.format_pattern(&arm.pattern);
                    self.write(" => ");
                    self.format_block(&arm.body);
                    self.newline();
                    self.trailing_comment(arm.span.end);
                }
                self.flush_before_close(span);
                self.indent -= 1;
                self.line("}");
            }
            Stmt::While {
                cond,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.format_invariants(invariants, decreases.as_ref());
                self.write_indent();
                self.format_condition("while", cond);
                self.format_block(body);
                self.newline();
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
                invariants,
                decreases,
                ..
            } => {
                self.format_invariants(invariants, decreases.as_ref());
                self.write_indent();
                self.write("for (");
                if let Some(init) = init {
                    self.format_for_init(init);
                }
                self.write("; ");
                if let Some(cond) = cond {
                    self.format_expr(cond);
                }
                self.write("; ");
                if let Some(step) = step {
                    self.format_for_step(step);
                }
                self.write(") ");
                self.format_block(body);
                self.newline();
            }
            Stmt::Switch {
                expr,
                cases,
                default,
                ..
            } => {
                self.write_indent();
                self.format_condition("switch", expr);
                self.write("{");
                self.newline();

                self.indent += 1;
                for case in cases {
                    self.format_case(case);
                }
                if let Some(stmts) = default {
                    self.write_indent();
                    self.write("default:");
                    self.newline();
                    self.indent += 1;
                    for stmt in stmts {
                        self.format_stmt(stmt);
                    }
                    self.indent -= 1;
                }
                self.indent -= 1;

                self.line("}");
            }
            Stmt::Return { value, tail, .. } => {
                self.write_indent();
                self.write(if *tail { "become" } else { "return" });
                if let Some(val) = value {
                    self.write(" ");
                    self.format_expr(val);
                }
                self.write(";");
                self.newline();
            }
            Stmt::Break { .. } => {
                self.line("break;");
            }
            Stmt::Continue { .. } => {
                self.line("continue;");
            }
            Stmt::Defer { body, .. } => {
                self.write_indent();
                self.write("defer ");
                self.format_block(body);
                self.newline();
            }
            Stmt::Expr { expr, .. } => {
                self.write_indent();
                self.format_expr(expr);
                self.write(";");
                self.newline();
            }
            Stmt::Discard { expr, .. } => {
                self.write_indent();
                self.write("discard(");
                self.format_expr(expr);
                self.write(");");
                self.newline();
            }
            Stmt::Unsafe { body, .. } => {
                self.write_indent();
                self.write("unsafe ");
                self.format_block(body);
                self.newline();
            }
            Stmt::Block(block) => {
                self.write_indent();
                self.format_block(block);
                self.newline();
            }
        }
    }

    /// `if let ...` with its block and `else`, without indent or newline:
    /// a statement of its own, or the tail of an `else if let` chain.
    /// A `match` / `if let` pattern (RFC 0011).
    fn format_pattern(&mut self, pattern: &crate::ast::Pattern) {
        use crate::ast::PatternKind;
        match &pattern.kind {
            PatternKind::Wildcard => self.write("_"),
            PatternKind::Variant { name, binders } => {
                self.write(name);
                if let Some(b) = binders {
                    self.write("(");
                    self.write(&b.join(", "));
                    self.write(")");
                }
            }
            PatternKind::Tag { tag, binder } => {
                self.write(tag.keyword());
                if let Some(b) = binder {
                    self.write("(");
                    self.write(b);
                    self.write(")");
                }
            }
        }
    }

    fn format_if_let(&mut self, stmt: &Stmt) {
        let Stmt::IfLet {
            pattern,
            name,
            expr,
            then_block,
            else_name,
            else_block,
            ..
        } = stmt
        else {
            return;
        };
        self.write("if let ");
        let keyword = match pattern {
            LetPattern::UnwrapChecked => None,
            LetPattern::Some => Some("some"),
            LetPattern::Ok => Some("ok"),
            LetPattern::Err => Some("err"),
        };
        match keyword {
            None => {
                self.write(name);
                self.write(" = unwrap_checked(");
                self.format_expr(expr);
                self.write(") ");
            }
            Some(kw) => {
                self.write(kw);
                self.write("(");
                self.write(name);
                self.write(") = ");
                self.format_expr(expr);
                self.write(" ");
            }
        }
        self.format_block(then_block);
        if let Some(else_blk) = else_block {
            self.write(" else ");
            if let Some(n) = else_name {
                self.write(if *pattern == LetPattern::Err {
                    "ok("
                } else {
                    "err("
                });
                self.write(n);
                self.write(") ");
            }
            self.format_block(else_blk);
        }
    }

    /// Format a statement inline (for else-if chains)
    fn format_stmt_inline(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::If {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.format_condition("if", cond);
                self.format_block(then_block);
                if let Some(else_branch) = else_block {
                    self.write(" else ");
                    match else_branch {
                        ElseBranch::ElseIf(stmt) => {
                            self.format_stmt_inline(stmt);
                        }
                        ElseBranch::Else(block) => {
                            self.format_block(block);
                        }
                    }
                }
            }
            Stmt::IfLet { .. } => self.format_if_let(stmt),
            _ => self.format_stmt_body(stmt),
        }
    }

    /// Format a for loop initializer
    fn format_for_init(&mut self, init: &ForInit) {
        match init {
            ForInit::Let { name, ty, init } => {
                self.write("let ");
                self.write(name);
                if *ty != TypeExpr::Infer {
                    self.write(": ");
                    self.format_type(ty);
                }
                self.write(" = ");
                self.format_expr(init);
            }
            ForInit::Assign { lhs, rhs } => self.format_assign(lhs, rhs),
            ForInit::Call(expr) => {
                self.format_expr(expr);
            }
        }
    }

    /// Format a for loop step
    fn format_for_step(&mut self, step: &ForStep) {
        match step {
            ForStep::Assign { lhs, rhs } => self.format_assign(lhs, rhs),
            ForStep::Call(expr) => {
                self.format_expr(expr);
            }
        }
    }

    /// Format a switch case
    fn format_case(&mut self, case: &Case) {
        self.flush_before(case.span.start);
        // Scope literal lookup to the `case <value>:` label itself.
        let label_end = case
            .stmts
            .first()
            .map_or(case.span.end, |s| stmt_span(s).start);
        let outer = std::mem::replace(&mut self.scope, case.span.start..label_end);
        self.write_indent();
        self.write("case ");
        self.format_const_expr(&case.value);
        self.write(":");
        self.newline();
        self.scope = outer;

        self.indent += 1;
        for stmt in &case.stmts {
            self.format_stmt(stmt);
        }
        self.indent -= 1;
    }

    // Membership lowering repeats the same identifier span in every test.
    // A singleton's equality span includes the closing brace.
    fn membership(&mut self, expr: &Expr) -> bool {
        let Expr::Binary { op, lhs, rhs, span } = expr else {
            return false;
        };
        let range = *op == BinOp::And;
        if *op == BinOp::Eq
            && span.end > rhs.span().end
            && self
                .source
                .get(span.clone())
                .is_some_and(|s| s.ends_with('}'))
        {
            self.format_expr(lhs);
            self.write(" in {");
            self.format_expr(rhs);
            self.write("}");
            return true;
        }
        if !matches!(op, BinOp::And | BinOp::Or)
            || lhs.span().start != rhs.span().start
            || !self.synthetic_paren(lhs)
            || !self.synthetic_paren(rhs)
        {
            return false;
        }
        let mut values = Vec::new();
        let mut node = expr;
        while let Expr::Binary {
            op: bin, lhs, rhs, ..
        } = node
            && bin == op
        {
            let (Expr::Paren { inner: prev, .. }, Expr::Paren { inner: test, .. }) =
                (&**lhs, &**rhs)
            else {
                return false;
            };
            let Expr::Binary {
                op: comparison,
                rhs: value,
                ..
            } = &**test
            else {
                return false;
            };
            values.push((comparison, value));
            node = prev;
        }
        let Expr::Binary {
            lhs: subject,
            rhs: first,
            ..
        } = node
        else {
            return false;
        };
        self.format_expr(subject);
        self.write(if range { " in " } else { " in {" });
        self.format_expr(first);
        for (comparison, v) in values.into_iter().rev() {
            self.write(if !range {
                ", "
            } else if *comparison == BinOp::Lt {
                ".."
            } else {
                "..="
            });
            self.format_expr(v);
        }
        if !range {
            self.write("}");
        }
        true
    }

    /// Format an expression
    fn format_expr(&mut self, expr: &Expr) {
        if (self.surface || self.compact) && self.membership(expr) {
            return;
        }
        match expr {
            Expr::IntLit { value, span } => {
                let text = self
                    .layout
                    .literal_at(span.start, LitValue::Int(*value))
                    .map_or_else(|| value.to_string(), str::to_string);
                self.write(&text);
            }
            Expr::FloatLit { raw, .. } => {
                self.write(raw);
            }
            Expr::BoolLit { value, .. } => {
                self.write(if *value { "true" } else { "false" });
            }
            Expr::Ident { name, .. } => {
                self.write(name);
            }
            Expr::Binary {
                op: BinOp::Or,
                lhs,
                rhs,
                ..
            } if (self.surface || self.compact)
                && matches!(&**lhs, Expr::Unary { op: UnaryOp::Not, operand, span }
                        if *span == operand.span() && self.synthetic_paren(operand))
                && self.synthetic_paren(rhs) =>
            {
                if let Expr::Unary { operand, .. } = &**lhs {
                    self.format_expr(operand);
                    self.write(" ==> ");
                    self.format_expr(rhs);
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                self.format_expr(lhs);
                self.write(" ");
                self.write(binop_str(*op));
                self.write(" ");
                self.format_expr(rhs);
            }
            Expr::Unary { op, operand, .. } => {
                self.write(unaryop_str(*op));
                self.format_expr(operand);
            }
            Expr::Paren { inner, .. } => {
                if self.synthetic_paren(expr) {
                    self.format_expr(inner);
                } else {
                    self.write("(");
                    self.format_expr(inner);
                    self.write(")");
                }
            }
            Expr::Call { callee, args, .. } => {
                self.format_expr(callee);
                self.format_delimited(("(", "("), args, (")", ")"), true, 1, |f, a| {
                    f.format_expr(a)
                });
            }
            Expr::Field { base, field, .. } => {
                self.format_expr(base);
                self.write(".");
                self.write(field);
            }
            Expr::AddrM { operand, .. } => {
                self.write("addrm(");
                self.format_expr(operand);
                self.write(")");
            }
            Expr::Addr { operand, .. } => {
                self.write("addr(");
                self.format_expr(operand);
                self.write(")");
            }
            Expr::Deref { operand, .. } => {
                self.write("deref(");
                self.format_expr(operand);
                self.write(")");
            }
            Expr::At { base, index, .. } => {
                self.write("at(");
                self.format_expr(base);
                self.write(", ");
                self.format_expr(index);
                self.write(")");
            }
            Expr::SubSlice { base, lo, hi, .. } => {
                self.write("at(");
                self.format_expr(base);
                self.write(", ");
                self.format_expr(lo);
                self.write("..");
                self.format_expr(hi);
                self.write(")");
            }
            Expr::ArrayLit { elems, count, .. } => match count {
                Some(n) => {
                    self.write("[");
                    if let Some(v) = elems.first() {
                        self.format_expr(v);
                    }
                    self.write("; ");
                    self.format_const_expr(n);
                    self.write("]");
                }
                None => {
                    if elems.iter().all(simple_element) {
                        self.format_array_fill(elems, 1, |f, e| f.format_expr(e));
                    } else {
                        self.format_delimited(("[", "["), elems, ("]", "]"), true, 1, |f, e| {
                            f.format_expr(e)
                        });
                    }
                }
            },
            Expr::Quant {
                kind,
                var,
                lo,
                hi,
                body,
                ..
            } => {
                self.write(kind.keyword());
                self.write("(");
                self.write(var);
                self.write(" in ");
                self.format_expr(lo);
                self.write("..");
                self.format_expr(hi);
                self.write(", ");
                self.format_expr(body);
                self.write(")");
            }
            Expr::Cast { ty, expr, .. } => {
                self.write("cast(");
                self.format_type(ty);
                self.write(", ");
                self.format_expr(expr);
                self.write(")");
            }
            Expr::SizeOf { ty, .. } => {
                self.write("sizeof(");
                self.format_type(ty);
                self.write(")");
            }
            Expr::CStr { value, .. } => {
                self.write("cstr(\"");
                self.write(&escape_string(value));
                self.write("\")");
            }
            Expr::Bytes { value, .. } => {
                self.write("bytes(\"");
                self.write(&escape_string(value));
                self.write("\")");
            }
            Expr::None { ty, .. } => {
                self.write("none(");
                self.format_type(ty);
                self.write(")");
            }
            Expr::Null { ty, .. } => {
                self.write("null(");
                self.format_type(ty);
                self.write(")");
            }
            Expr::Some { value, .. } => {
                self.write("some(");
                self.format_expr(value);
                self.write(")");
            }
            Expr::Ok { value, .. } => {
                self.write("ok(");
                self.format_expr(value);
                self.write(")");
            }
            Expr::Err { value, .. } => {
                self.write("err(");
                self.format_expr(value);
                self.write(")");
            }
            Expr::IsVariant { value, variant, .. } => {
                self.write("is(");
                self.format_expr(value);
                self.write(", ");
                self.write(variant);
                self.write(")");
            }
            Expr::Is { tag, value, .. } => {
                self.write("is_");
                self.write(tag.keyword());
                self.write("(");
                self.format_expr(value);
                self.write(")");
            }
            Expr::FloatFn { op, value, .. } => {
                self.write(op.keyword());
                self.write("(");
                self.format_expr(value);
                self.write(")");
            }
            Expr::UnwrapOr { value, default, .. } => {
                self.write("unwrap_or(");
                self.format_expr(value);
                self.write(", ");
                self.format_expr(default);
                self.write(")");
            }
            Expr::IntFn { op, args, .. } => {
                self.write(op.keyword());
                self.write("(");
                if let crate::ast::IntFn::BitCast(ty) = op {
                    self.format_type(ty);
                    self.write(", ");
                }
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.write(", ");
                    }
                    self.format_expr(a);
                }
                self.write(")");
            }
            Expr::StructLit { name, fields, .. } => {
                self.write(name);
                if fields.is_empty() {
                    self.write(" {  }");
                } else {
                    self.format_delimited((" { ", " {"), fields, (" }", "}"), true, 1, |f, fi| {
                        f.format_field_init(fi)
                    });
                }
            }
            Expr::Closure {
                params,
                ret,
                body,
                span,
            } => {
                self.write("|");
                self.format_list(params, |f, p| {
                    f.write(&p.name);
                    f.write(": ");
                    f.format_type(&p.ty);
                });
                self.write("|");
                self.format_return(ret, span.start..body.span.start);
                self.write(" ");
                self.format_block(body);
            }
        }
    }

    /// Format a field initializer
    fn format_field_init(&mut self, field: &FieldInit) {
        self.write(&field.name);
        self.write(": ");
        self.format_expr(&field.value);
    }

    /// Format a constant expression
    fn format_const_expr(&mut self, expr: &ConstExpr) {
        match expr {
            ConstExpr::IntLit(value) => {
                let text = self
                    .const_literal(LitValue::Int(*value))
                    .unwrap_or_else(|| value.to_string());
                self.write(&text);
            }
            ConstExpr::FloatLit(value) => {
                let text = match self.const_literal(LitValue::Float(*value)) {
                    Some(t) => t.to_string(),
                    None => {
                        // `Display` drops the fraction of whole numbers
                        // (`1.0` -> `1`), which would re-lex as an integer.
                        let mut t = value.to_string();
                        if !t.contains(['.', 'e', 'E']) {
                            t.push_str(".0");
                        }
                        t
                    }
                };
                self.write(&text);
            }
            ConstExpr::BoolLit(value) => {
                self.write(if *value { "true" } else { "false" });
            }
            ConstExpr::Ident(name) => {
                self.write(name);
            }
            ConstExpr::Binary { op, lhs, rhs } => {
                self.format_const_expr(lhs);
                self.write(" ");
                self.write(binop_str(*op));
                self.write(" ");
                self.format_const_expr(rhs);
            }
            ConstExpr::Unary { op, operand } => {
                self.write(unaryop_str(*op));
                self.format_const_expr(operand);
            }
            ConstExpr::Paren(inner) => {
                self.write("(");
                self.format_const_expr(inner);
                self.write(")");
            }
            ConstExpr::Cast { ty, expr } => {
                self.write("cast(");
                self.format_type(ty);
                self.write(", ");
                self.format_const_expr(expr);
                self.write(")");
            }
            ConstExpr::CStr(value) => {
                self.write("cstr(\"");
                self.write(&escape_string(value));
                self.write("\")");
            }
            ConstExpr::Bytes(value) => {
                self.write("bytes(\"");
                self.write(&escape_string(value));
                self.write("\")");
            }
            ConstExpr::Array { elems, count } => {
                self.write("[");
                match count {
                    Some(n) => {
                        if let Some(v) = elems.first() {
                            self.format_const_expr(v);
                        }
                        self.write("; ");
                        self.format_const_expr(n);
                    }
                    None => {
                        // `[` and `]` are written by the fill.
                        self.output.pop();
                        self.format_array_fill(elems, 1, |f, e| f.format_const_expr(e));
                        return;
                    }
                }
                self.write("]");
            }
            ConstExpr::Embed(e) => {
                self.write("embed(\"");
                self.write(&escape_string(&e.name));
                self.write("\")");
            }
        }
    }

    /// The spelling of the next literal with `value` in the current scope
    /// (see [`Self::const_lit_cursor`]), or else of every literal with
    /// that value there, if they share one.
    fn const_literal(&mut self, value: LitValue) -> Option<String> {
        if !(self.scope.start..=self.scope.end).contains(&self.const_lit_cursor) {
            self.const_lit_cursor = self.scope.start;
        }
        if let Some((start, text)) =
            self.layout
                .literal_from(&self.scope, self.const_lit_cursor, value)
        {
            let text = text.to_string();
            self.const_lit_cursor = start + 1;
            return Some(text);
        }
        self.layout
            .literal_in(&self.scope, value)
            .map(str::to_string)
    }
}

/// An element an array literal packs several to a line: a literal or a
/// name, possibly negated or cast.
fn simple_element(e: &Expr) -> bool {
    match e {
        Expr::IntLit { .. } | Expr::FloatLit { .. } | Expr::BoolLit { .. } | Expr::Ident { .. } => {
            true
        }
        Expr::Unary { operand, .. } => simple_element(operand),
        _ => false,
    }
}

/// Which attribute clauses of a function have been printed so far.
#[derive(Default)]
struct AttrState {
    flags: Vec<&'static str>,
    requires: usize,
    ensures: usize,
    mem: bool,
    stack: bool,
    panics: bool,
    purity: bool,
    complexity: bool,
    test: bool,
    verify: bool,
    implements: bool,
    examples: usize,
    alloc: bool,
    decreases: bool,
}

/// The canonical spelling of a flag annotation stored in
/// `FnDecl::annotations`.
fn flag_name(name: &str) -> Option<&'static str> {
    match name {
        "noalloc" => Some("noalloc"),
        "nodiverg" => Some("nodiverg"),
        "terminates" => Some("terminates"),
        "pure" => Some("pure"),
        "stub" => Some("stub"),
        "validator" => Some("validator"),
        "export_checked" => Some("export_checked"),
        "overflow(wrap)" => Some("overflow(wrap)"),
        _ => None,
    }
}

/// The text inside `O(...)` that parses back to `c`.
fn bigo_str(c: &BigO) -> String {
    match c {
        BigO::Const => "1".to_string(),
        BigO::N => "n".to_string(),
        BigO::Log => "log n".to_string(),
        BigO::NLogN => "n log n".to_string(),
        BigO::NPow(k) => format!("n^{k}"),
        BigO::Exp => "2^n".to_string(),
        BigO::Other(s) => s.clone(),
    }
}

/// Short items that may be grouped without blank lines between them
/// (`use`, `const`, `opaque`, `type`, `pred`), as long as the source
/// grouped them.
fn same_simple_kind(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Fn(f), Item::Fn(g)) => f.is_pred() && g.is_pred(),
        _ => matches!(
            (a, b),
            (Item::Use(_), Item::Use(_))
                | (Item::Const(_), Item::Const(_))
                | (Item::Opaque(_), Item::Opaque(_))
                | (Item::TypeAlias(_), Item::TypeAlias(_))
        ),
    }
}

fn item_span(item: &Item) -> Span {
    match item {
        Item::Fn(d) => d.span.clone(),
        Item::Struct(d) => d.span.clone(),
        Item::Enum(d) => d.span.clone(),
        Item::Const(d) => d.span.clone(),
        Item::Opaque(d) => d.span.clone(),
        Item::Extern(d) => d.span.clone(),
        Item::Use(d) => d.span.clone(),
        Item::Mod(d) => d.span.clone(),
        Item::Impl(d) => d.span.clone(),
        Item::Trait(d) => d.span.clone(),
        Item::TypeAlias(d) => d.span.clone(),
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::If { span, .. }
        | Stmt::IfLet { span, .. }
        | Stmt::Match { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Switch { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Defer { span, .. }
        | Stmt::Expr { span, .. }
        | Stmt::Discard { span, .. }
        | Stmt::Assert { span, .. }
        | Stmt::GhostLet { span, .. }
        | Stmt::Unsafe { span, .. } => span.clone(),
        Stmt::Block(block) => block.span.clone(),
    }
}

/// Where a statement's header ends: the start of its first nested block,
/// or its end if it has none.
fn stmt_header_end(stmt: &Stmt) -> usize {
    fn first_closure(expr: &Expr) -> Option<usize> {
        match expr {
            Expr::Closure { body, .. } => Some(body.span.start),
            _ => expr.children().into_iter().filter_map(first_closure).min(),
        }
    }
    match stmt {
        Stmt::Let { init, span, .. }
        | Stmt::GhostLet { init, span, .. }
        | Stmt::Assign {
            rhs: init, span, ..
        }
        | Stmt::Expr { expr: init, span }
        | Stmt::Discard { expr: init, span }
        | Stmt::Return {
            value: Some(init),
            span,
            ..
        } => first_closure(init).unwrap_or(span.end),
        Stmt::If { then_block, .. } | Stmt::IfLet { then_block, .. } => then_block.span.start,
        Stmt::While { body, .. }
        | Stmt::For { body, .. }
        | Stmt::Defer { body, .. }
        | Stmt::Unsafe { body, .. } => body.span.start,
        Stmt::Switch { cases, span, .. } => cases.first().map_or(span.start, |c| c.span.start),
        Stmt::Match {
            arms, if_let, span, ..
        } => match arms.first() {
            Some(arm) if *if_let => arm.body.span.start,
            Some(arm) => arm.span.start,
            None => span.start,
        },
        Stmt::Block(block) => block.span.start,
        other => stmt_span(other).end,
    }
}

impl Default for Formatter {
    fn default() -> Self {
        Self::new()
    }
}

/// Get the string representation of a binary operator
/// Operators with a compound assignment form (`+=`, ..., `>>=`).
fn compound_op(op: BinOp) -> bool {
    !matches!(
        op,
        BinOp::Eq
            | BinOp::Ne
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge
            | BinOp::And
            | BinOp::Or
    )
}

pub(crate) fn binop_str(op: BinOp) -> &'static str {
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

/// Get the string representation of a unary operator
pub(crate) fn unaryop_str(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "-",
        UnaryOp::Not => "!",
        UnaryOp::BitNot => "~",
    }
}

/// Get the string representation of a primitive type
fn primitive_name(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::I8 => "i8",
        PrimitiveType::I16 => "i16",
        PrimitiveType::I32 => "i32",
        PrimitiveType::I64 => "i64",
        PrimitiveType::U8 => "u8",
        PrimitiveType::U16 => "u16",
        PrimitiveType::U32 => "u32",
        PrimitiveType::U64 => "u64",
        PrimitiveType::F32 => "f32",
        PrimitiveType::F64 => "f64",
        PrimitiveType::F32Ieee => "f32ieee",
        PrimitiveType::F64Ieee => "f64ieee",
        PrimitiveType::Bool => "bool",
        PrimitiveType::Usize => "usize",
        PrimitiveType::Isize => "isize",
    }
}

/// Escape special characters in a string
fn escape_string(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        match c {
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\\' => result.push_str("\\\\"),
            '"' => result.push_str("\\\""),
            '\0' => result.push_str("\\0"),
            c => result.push(c),
        }
    }
    result
}

/// Render one expression as canonical fastC source, with no spans or
/// trivia (for messages such as a failed contract clause).
pub(crate) fn expr_to_source(expr: &Expr) -> String {
    let mut f = Formatter::new();
    f.format_expr(expr);
    f.finish().trim().to_string()
}

/// Render a type as fastC source, with no spans or trivia.
pub(crate) fn type_to_source(ty: &TypeExpr) -> String {
    let mut f = Formatter::new();
    f.format_type(ty);
    f.finish().trim().to_string()
}

/// Render a function as canonical source with no layout (see
/// [`super::fn_to_source`]).
pub(crate) fn fn_to_source(decl: &FnDecl) -> String {
    let mut f = Formatter::new();
    if decl.doc_comments.is_empty() {
        f.format_fn(decl);
    } else {
        let mut bare = decl.clone();
        bare.doc_comments.clear();
        f.format_fn(&bare);
    }
    f.finish()
}
