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

pub mod compact;
mod layout;
pub(crate) mod printer;

pub use printer::Formatter;

use crate::diag::CompileError;
use crate::lexer::{Lexer, strip_comments};
use crate::parser::Parser;

/// Format FastC source code to canonical format
///
/// Returns the formatted source code. Comments are preserved.
///
/// Line endings are not part of the canonical form (issue #122): a file
/// whose first line ends in CRLF (as git checks files out on Windows) is
/// formatted with CRLF throughout, any other file with LF. So
/// [`check_formatted`] treats a CRLF file exactly like its LF twin, and
/// writing the result back keeps the file's line-ending style.
///
/// Each body shorthand of RFC 0010 (`let x = e;`, `x += 1`, `if x > 0`,
/// `a + b + c`, `-> void` left out) is kept as written, and so is the long
/// form: in 1.x the formatter never chooses between them. [`format_compact`]
/// rewrites into the compact form.
pub fn format(source: &str, filename: &str) -> Result<String, CompileError> {
    format_with(source, filename, false)
}

/// [`format()`], then rewrite function bodies into the compact form of
/// RFC 0010 wherever it means the same program (`fastc fmt --compact`; see
/// [`compact`]). Contracts and signatures other than `-> void` are not
/// changed.
pub fn format_compact(source: &str, filename: &str) -> Result<String, CompileError> {
    format_with(source, filename, true)
}

fn format_with(source: &str, filename: &str, compact: bool) -> Result<String, CompileError> {
    let crlf = uses_crlf(source);
    let normalized;
    let source = if source.contains('\r') {
        normalized = source.replace("\r\n", "\n");
        normalized.as_str()
    } else {
        source
    };

    // Parse source to AST (using stripped tokens)
    let lexer = Lexer::new(source);
    let tokens = strip_comments(lexer.collect());
    let mut parser = Parser::new(&tokens, source, filename).keep_surface();
    let mut ast = parser.parse_file()?;
    if compact {
        compact::rewrite(&mut ast);
    }

    // Format AST back to source with comments and layout
    let mut formatter = Formatter::for_source(source);
    formatter.set_compact(compact);
    formatter.format_file(&ast);
    let mut out = formatter.finish();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if crlf {
        out = out.replace('\n', "\r\n");
    }
    Ok(out)
}

/// True when the first line break in `source` is CRLF.
fn uses_crlf(source: &str) -> bool {
    source
        .find('\n')
        .is_some_and(|i| source[..i].ends_with('\r'))
}

/// Format a spec file (`specs/*.fcs`, #24) to canonical format. Same
/// guarantees as [`format()`].
pub fn format_spec(source: &str, filename: &str) -> Result<String, CompileError> {
    let crlf = uses_crlf(source);
    let normalized;
    let source = if source.contains('\r') {
        normalized = source.replace("\r\n", "\n");
        normalized.as_str()
    } else {
        source
    };
    let ast = crate::specfile::parse(source, filename)?;
    let mut formatter = Formatter::for_source(source);
    formatter.set_spec_mode(true);
    formatter.format_file(&ast);
    let mut out = formatter.finish();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if crlf {
        out = out.replace('\n', "\r\n");
    }
    Ok(out)
}

/// Format `source` as a spec file when `filename` ends in `.fcs`, else as
/// ordinary fastC source.
pub fn format_path(source: &str, filename: &str) -> Result<String, CompileError> {
    if is_spec_path(filename) {
        format_spec(source, filename)
    } else {
        format(source, filename)
    }
}

/// [`format_path`], with `compact` choosing [`format_compact`] for ordinary
/// source. Spec files have no bodies and are formatted as usual.
pub fn format_path_with(
    source: &str,
    filename: &str,
    compact: bool,
) -> Result<String, CompileError> {
    if compact && !is_spec_path(filename) {
        format_compact(source, filename)
    } else {
        format_path(source, filename)
    }
}

/// Does `filename` name a spec file (`.fcs`)?
pub fn is_spec_path(filename: &str) -> bool {
    std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        == Some(crate::specfile::SPEC_EXT)
}

/// Check if source is already canonically formatted
///
/// Returns `Ok(true)` if formatted, `Ok(false)` if not, or an error on parse failure.
pub fn check_formatted(source: &str, filename: &str) -> Result<bool, CompileError> {
    let formatted = format_path(source, filename)?;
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
