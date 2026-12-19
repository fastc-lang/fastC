//! Source code formatter for FastC
//!
//! Parses source to AST and pretty-prints back to canonical format.
//! Comments are preserved by using the trivia-aware lexer.

mod printer;

pub use printer::Formatter;

use crate::diag::CompileError;
use crate::lexer::{Lexer, TriviaLexer, strip_comments};
use crate::parser::Parser;

/// Render one expression as canonical fastC source, with no spans or
/// trivia. Used for stable obligation IDs and for human-readable goals.
pub fn expr_to_source(expr: &crate::ast::Expr) -> String {
    let mut f = Formatter::new();
    f.format_expr(expr);
    f.finish().trim().to_string()
}

/// Render one function (signature and body) as canonical fastC source,
/// without doc comments. Contracts and attributes are not part of the
/// output; callers that need them render the clauses separately.
pub fn fn_to_source(decl: &crate::ast::FnDecl) -> String {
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

/// Format FastC source code to canonical format
///
/// Returns the formatted source code. Comments are preserved.
pub fn format(source: &str, filename: &str) -> Result<String, CompileError> {
    // Get trivia tokens for comment preservation
    let trivia_tokens: Vec<_> = TriviaLexer::new(source).collect();

    // Parse source to AST (using stripped tokens)
    let lexer = Lexer::new(source);
    let tokens = strip_comments(lexer.collect());
    let mut parser = Parser::new(&tokens, source, filename);
    let ast = parser.parse_file()?;

    // Format AST back to source with comments
    let mut formatter = Formatter::new();

    // Output leading comments (comments before first item)
    if !trivia_tokens.is_empty() {
        for comment in &trivia_tokens[0].leading_comments {
            formatter.write_comment(&comment.text);
        }
    }

    formatter.format_file(&ast);
    Ok(formatter.finish())
}

/// Check if source is already canonically formatted
///
/// Returns `Ok(true)` if formatted, `Ok(false)` if not, or an error on parse failure.
pub fn check_formatted(source: &str, filename: &str) -> Result<bool, CompileError> {
    let formatted = format(source, filename)?;
    Ok(source == formatted)
}
