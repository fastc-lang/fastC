//! Structured fix-it suggestions.
//!
//! A `Fixit` carries the metadata needed to mechanically apply a
//! diagnostic's suggested fix: where in the source to edit (span),
//! what text to substitute (replacement), and a human-readable
//! label. The `fastc fix` subcommand collects fixits from a check
//! run and applies them in reverse-span order so earlier edits
//! don't shift later spans.
//!
//! ## How emitters register fixits
//!
//! Diagnostic emitters opt in via `registry::push(Fixit::new(...))`
//! alongside the existing `.with_help(...)` text. The registry is a
//! thread-local accumulator drained by `fastc fix` after the check
//! pipeline runs. This sidesteps an enum-wide refactor of
//! `CompileError`: the variants don't carry fixits as a field;
//! instead, the registry is the side-channel.
//!
//! ## How `fastc fix` consumes them
//!
//! 1. `registry::clear()` at the start of the run.
//! 2. Run `fastc check`.
//! 3. `registry::drain()` returns every Fixit pushed during the run.
//! 4. `apply_all` writes the rewritten source back to disk (or
//!    prints a unified diff under `--dry-run`).

use crate::lexer::Span;

/// A mechanical source-text edit that resolves a diagnostic.
#[derive(Debug, Clone)]
pub struct Fixit {
    /// Byte span in the source to replace.
    pub span: Span,
    /// The replacement text. May be empty (deletion).
    pub replacement: String,
    /// One-line label shown to the user in editor / CLI contexts.
    pub label: String,
}

impl Fixit {
    pub fn new(span: Span, replacement: impl Into<String>, label: impl Into<String>) -> Self {
        Fixit {
            span,
            replacement: replacement.into(),
            label: label.into(),
        }
    }
}

/// The keywords `fastc fix` renames identifiers away from, one file at a
/// time: `untrusted` (a keyword since 1.6, RFC 0025) and the words 2.0
/// reserves for 2.1 (RFC 0031).
pub const RENAMED_KEYWORDS: &[&str] = &["untrusted", "capture", "dyn", "frozen", "view"];

/// The keyword a token is, if `fastc fix` renames identifiers spelled
/// like it.
fn renamed_keyword(token: &crate::lexer::Token) -> Option<&'static str> {
    use crate::lexer::Token;
    match token {
        Token::Untrusted => Some("untrusted"),
        other => other.reserved_keyword().map(|(word, _)| word),
    }
}

/// Migrate identifiers spelled like a keyword in one file: `untrusted`
/// becomes `untrusted_2`, `view` becomes `view_2` (the first suffix no
/// identifier in the file uses). The 2.1 words have no production, so
/// every one is renamed; for `untrusted` the parser distinguishes calls
/// like `untrusted(x)` from type constructors, even when nested. Only
/// offer the edits together, once the entire file parses.
pub fn rename_keywords(source: &str, filename: &str) -> Vec<Fixit> {
    use crate::diag::CompileError;
    use crate::lexer::{Lexer, Token, strip_comments};
    use crate::parser::Parser;

    let mut tokens = strip_comments(Lexer::tokenize(source));
    if !tokens.iter().any(|t| renamed_keyword(&t.node).is_some()) {
        return Vec::new();
    }
    let taken: std::collections::HashSet<String> = tokens
        .iter()
        .filter_map(|t| match &t.node {
            Token::Ident(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
    let fresh = |word: &str| {
        (2..)
            .map(|suffix| format!("{word}_{suffix}"))
            .find(|name| !taken.contains(name))
            .unwrap_or_default()
    };
    let rename = |token: &mut crate::lexer::Spanned<Token>, word: &str, edits: &mut Vec<Fixit>| {
        let name = fresh(word);
        token.node = Token::Ident(name.clone());
        edits.push(Fixit::new(
            token.span.clone(),
            &name,
            format!("rename `{word}` to `{name}`"),
        ));
    };
    let mut edits = Vec::new();
    for token in tokens.iter_mut() {
        if let Some((word, _)) = token.node.reserved_keyword() {
            rename(token, word, &mut edits);
        }
    }
    loop {
        let mut parser = Parser::new(&tokens, source, filename);
        let parsed = if filename.ends_with(".fcs") {
            parser.parse_spec_file()
        } else {
            parser.parse_file()
        };
        let span = match parsed {
            Ok(_) => return edits,
            Err(CompileError::Parse { span, .. }) => span,
            Err(_) => return Vec::new(),
        };
        let Some(token) = tokens
            .iter_mut()
            .find(|t| t.span == span && t.node == Token::Untrusted)
        else {
            return Vec::new();
        };
        rename(token, "untrusted", &mut edits);
    }
}

/// The fixits `fastc fix` applies to `source`, and the source after them.
///
/// A file with identifiers spelled like a keyword (`untrusted` since 1.6,
/// the 2.1 reservations since 2.0) gets only that migration (the rest of
/// the file is checked again once it parses). Otherwise the check runs
/// again after each round of edits, because a parse stops at its first
/// error: every round groups an operator, ends a statement or moves a
/// call or annotation already in the file, and the rounds are bounded for
/// a fix that does not converge.
pub fn collect(source: &str, filename: &str) -> (String, Vec<Fixit>) {
    if RENAMED_KEYWORDS.iter().any(|word| source.contains(word)) {
        let migration = rename_keywords(source, filename);
        // Discard incidental suggestions from migration parse attempts.
        registry::clear();
        if !migration.is_empty() {
            return (apply_all(source, migration.clone()), migration);
        }
    }
    let mut fixed = source.to_string();
    let mut fixits = Vec::new();
    for _ in 0..=source.len() {
        registry::clear();
        let _ = crate::check(&fixed, filename);
        let pass = registry::drain();
        if pass.is_empty() {
            break;
        }
        let next = apply_all(&fixed, pass.clone());
        if next == fixed {
            break;
        }
        fixed = next;
        fixits.extend(pass);
    }
    (fixed, fixits)
}

/// RFC 0031: replace just the binder and wrapper tokens. Keep all comments,
/// whitespace and both branches. Never infer a pattern from the spelling
/// of the expression, which might be a call returning either opt or res.
pub fn migrate_unwrap_checked(
    source: &str,
    filename: &str,
) -> Result<(String, Vec<Fixit>), crate::diag::CompileError> {
    use crate::lexer::{Lexer, Token, strip_comments};
    let tokens = strip_comments(Lexer::tokenize(source));
    if !tokens.iter().any(|t| t.node == Token::UnwrapChecked) {
        return Ok((source.to_owned(), Vec::new()));
    }
    let patterns = crate::driver::unwrap_patterns(source, filename)?;
    let mut edits = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.node != Token::UnwrapChecked {
            continue;
        }
        // The source parser accepts this token only in `if let x = unwrap_checked(e)`.
        let tag = i
            .checked_sub(4)
            .and_then(|start| patterns.get(&tokens[start].span.start))
            .ok_or_else(|| {
                crate::diag::CompileError::parse_with_hint(
                    "cannot determine the payload pattern for `unwrap_checked`",
                    t.span.clone(),
                    source,
                    "give the expression an explicit opt or res type",
                )
            })?;
        let binder = &tokens[i - 2].span;
        edits.push(Fixit::new(
            binder.clone(),
            format!("{tag}({})", &source[binder.clone()]),
            format!("bind the `{tag}` payload"),
        ));
        edits.push(Fixit::new(t.span.clone(), "", "remove unwrap_checked"));
        let mut depth = 0;
        let mut needs_group = false;
        for token in &tokens[i + 1..] {
            match token.node {
                Token::LParen => depth += 1,
                // The new expression is immediately before a block. A
                // struct literal there needs the old wrapper's grouping.
                Token::LBrace if depth == 1 => needs_group = true,
                Token::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        if needs_group {
                            break;
                        }
                        edits.push(Fixit::new(
                            tokens[i + 1].span.clone(),
                            "",
                            "remove opening delimiter",
                        ));
                        edits.push(Fixit::new(
                            token.span.clone(),
                            "",
                            "remove closing delimiter",
                        ));
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    edits.sort_by_key(|e| e.span.start);
    let migrated = apply_all(source, edits.clone());
    crate::driver::unwrap_patterns(&migrated, filename)?;
    Ok((migrated, edits))
}

/// Apply a batch of fixits to source text. Sorts by span end in
/// descending order so applying an earlier edit doesn't shift the
/// indices of a later one. Returns the new source.
///
/// Overlapping fixits: the first wins (post-sort, that's the one
/// with the larger end). Callers should de-duplicate before
/// invoking if they want different semantics.
pub fn apply_all(source: &str, mut fixits: Vec<Fixit>) -> String {
    // Sort by end DESC, then start ASC. The end-DESC order means we
    // edit from the back of the source forward, so earlier edits
    // don't shift later spans. The start-ASC tiebreak means that
    // when two fixits share an end, the one covering the larger
    // span wins (smaller start = larger span = more inclusive fix).
    fixits.sort_by(|a, b| {
        b.span
            .end
            .cmp(&a.span.end)
            .then(a.span.start.cmp(&b.span.start))
    });
    let mut out = source.to_string();
    let mut last_start = usize::MAX;
    for fix in fixits {
        if fix.span.end > last_start {
            // Overlapping with a fix we already applied — skip.
            continue;
        }
        if fix.span.end > out.len() {
            continue;
        }
        out.replace_range(fix.span.start..fix.span.end, &fix.replacement);
        last_start = fix.span.start;
    }
    out
}

/// Thread-local fix-it registry.
///
/// Diagnostic emitters call `push()` to record a structured fix
/// alongside their text hint. `fastc fix` drains the registry after
/// the check pipeline and applies via `apply_all`. The registry is
/// per-thread because the compile pipeline is single-threaded per
/// file; multiple compile invocations on different threads each
/// have their own accumulator.
pub mod registry {
    use super::Fixit;
    use std::cell::RefCell;

    thread_local! {
        static FIXITS: RefCell<Vec<Fixit>> = const { RefCell::new(Vec::new()) };
    }

    /// Record a fix-it for the current compile pipeline.
    pub fn push(fix: Fixit) {
        FIXITS.with(|cell| cell.borrow_mut().push(fix));
    }

    /// Drain every recorded fix-it. The registry is empty after.
    pub fn drain() -> Vec<Fixit> {
        FIXITS.with(|cell| std::mem::take(&mut *cell.borrow_mut()))
    }

    /// Clear the registry without returning the values. Call at the
    /// start of a fresh compile.
    pub fn clear() {
        FIXITS.with(|cell| cell.borrow_mut().clear());
    }

    /// Read the registry without consuming it. Used by tests and
    /// diagnostic introspection.
    pub fn len() -> usize {
        FIXITS.with(|cell| cell.borrow().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_single_fixit() {
        let src = "fn foo() { return 0 }";
        let fix = Fixit::new(19..19, ";", "missing semicolon");
        let out = apply_all(src, vec![fix]);
        assert_eq!(out, "fn foo() { return 0; }");
    }

    #[test]
    fn applies_multiple_in_reverse_order() {
        let src = "fn a() { } fn b() { }";
        let fixes = vec![
            Fixit::new(0..2, "pub fn", "add pub"),
            Fixit::new(11..13, "pub fn", "add pub"),
        ];
        let out = apply_all(src, fixes);
        assert_eq!(out, "pub fn a() { } pub fn b() { }");
    }

    #[test]
    fn skips_overlapping_fixits() {
        let src = "let x: i32 = 5;";
        let fixes = vec![
            Fixit::new(4..10, "y: i64", "rename"),
            Fixit::new(7..10, "u32", "retype"), // overlaps with the first
        ];
        let out = apply_all(src, fixes);
        // First fix (larger span at same end) wins; overlap skipped.
        assert_eq!(out, "let y: i64 = 5;");
    }
}
