//! Source code formatter for FastC
//!
//! Parses source to AST and pretty-prints back to canonical format.
//!
//! Formatting never changes meaning: everything the parser accepts is
//! reproduced, including function attributes and contracts, module
//! headers, doc comments, `test { }` blocks, `pub` modifiers and every
//! comment. Constructs that are not in the AST are recovered from the
//! token stream (see `layout`). `fastc fmt`, `fastc fmt --check`,
//! `fastc fix` and the playground all go through [`format()`].

mod layout;
mod printer;

pub use printer::Formatter;

use crate::diag::CompileError;
use crate::lexer::{Lexer, strip_comments};
use crate::parser::Parser;

/// Format FastC source code to canonical format
///
/// Returns the formatted source code. Comments are preserved.
pub fn format(source: &str, filename: &str) -> Result<String, CompileError> {
    // Parse source to AST (using stripped tokens)
    let lexer = Lexer::new(source);
    let tokens = strip_comments(lexer.collect());
    let mut parser = Parser::new(&tokens, source, filename);
    let ast = parser.parse_file()?;

    // Format AST back to source with comments and layout
    let mut formatter = Formatter::for_source(source);
    formatter.format_file(&ast);
    let mut out = formatter.finish();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// Check if source is already canonically formatted
///
/// Returns `Ok(true)` if formatted, `Ok(false)` if not, or an error on parse failure.
pub fn check_formatted(source: &str, filename: &str) -> Result<bool, CompileError> {
    let formatted = format(source, filename)?;
    Ok(source == formatted)
}

/// Render one expression as canonical fastC source, with no spans or
/// trivia. Used for the runtime message of a failed contract clause.
pub fn expr_to_source(expr: &crate::ast::Expr) -> String {
    printer::expr_to_source(expr)
}

/// Render a type as fastC source (`i32`, `ref(Point)`), for diagnostics.
pub fn type_to_source(ty: &crate::ast::TypeExpr) -> String {
    printer::type_to_source(ty)
}

/// Render one function as canonical fastC source, without doc comments,
/// comments, `pub` or source layout: attributes and contracts in
/// canonical order, then the signature and body. Span-free, so it keys
/// the function-level proof cache.
pub fn fn_to_source(decl: &crate::ast::FnDecl) -> String {
    printer::fn_to_source(decl)
}
