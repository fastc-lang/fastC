//! Power of 10 Rule 4: Function Size Limit
//!
//! "No function should be longer than what can be printed on a single sheet
//! of paper in a standard format with one line per statement and one line
//! per declaration. Typically, this means no more than about 60 lines of
//! code per function."
//!
//! Rationale: Each function should be a logical unit in the code that is
//! understandable and verifiable as a unit. It is much harder to understand
//! a logical unit that spans multiple pages. Excessively long functions are
//! often a sign of poorly structured code.

use super::{P10Config, P10Rule, P10Violation};
use crate::ast::FnDecl;
use crate::p10::config::SafetyLevel;

/// Rule 4: Function size limit
pub struct FunctionSizeRule;

impl FunctionSizeRule {
    /// Count the number of lines in a function body
    fn count_lines(&self, func: &FnDecl, source: &str) -> usize {
        let start = func.body.span.start;
        let end = func.body.span.end;

        if end <= start {
            return 0;
        }

        // Span endpoints land on byte offsets, which may sit mid-codepoint
        // when the body contains multi-byte UTF-8 (em-dashes, smart quotes,
        // unicode identifiers). `text_of` returns None on non-boundary
        // indices instead of panicking, and we fall back to counting zero
        // lines — which trips no rule. A function in a module file is
        // read from that file (#42).
        let Some(body_text) = crate::diag::files::text_of(source, &(start..end)) else {
            return 0;
        };

        // Count non-empty, non-comment-only lines
        body_text
            .lines()
            .filter(|line| {
                let trimmed = line.trim();
                !trimmed.is_empty()
                    && !trimmed.starts_with("//")
                    && trimmed != "{"
                    && trimmed != "}"
            })
            .count()
    }
}

impl P10Rule for FunctionSizeRule {
    fn rule_number(&self) -> u8 {
        4
    }

    fn name(&self) -> &'static str {
        "function-size"
    }

    fn description(&self) -> &'static str {
        "Functions must not exceed 60 lines (fit on one printed page)"
    }

    fn is_enabled(&self, config: &P10Config) -> bool {
        // Enabled by default in Standard and SafetyCritical modes
        config.level != SafetyLevel::Relaxed
    }

    fn check_function(&self, func: &FnDecl, config: &P10Config, source: &str) -> Vec<P10Violation> {
        let line_count = self.count_lines(func, source);

        if line_count > config.max_function_lines {
            let over = line_count - config.max_function_lines;
            // A `test "name" { }` block is a function with a generated name:
            // call it what the source calls it.
            let (what, split) = match &func.test_name {
                Some(t) if func.is_test_block() => (
                    format!("test \"{}\"", t),
                    "split it into two `test` blocks (each builds its own values)".to_string(),
                ),
                _ => (
                    format!("function '{}'", func.name),
                    format!(
                        "move at least {} lines into a helper fn (a loop body, one branch, or \
                         a parsing step that returns a value or -1), and call it",
                        over
                    ),
                ),
            };
            vec![
                P10Violation::new(
                    4,
                    format!(
                        "{} has {} lines, exceeds {} line limit",
                        what, line_count, config.max_function_lines
                    ),
                    func.span.clone(),
                )
                .with_help(format!(
                    "{} (Power of 10 Rule 4: the limit is {} body lines; blank lines, \
                     comments and lone braces don't count)",
                    split, config.max_function_lines
                ))
                .with_note("Consider breaking this function into smaller, focused functions"),
            ]
        } else {
            vec![]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Block, TypeExpr};
    use crate::lexer::Span;

    fn make_func(name: &str, body_span: Span) -> FnDecl {
        FnDecl {
            is_pub: false,
            is_unsafe: false,
            name: name.to_string(),
            generics: vec![],
            doc_comments: vec![],
            annotations: vec![],
            requires: vec![],
            ensures: vec![],
            params: vec![],
            return_type: TypeExpr::Void,
            body: Block {
                stmts: vec![],
                span: body_span,
            },
            span: 0..100,
            mem: None,
            panics: None,
            purity: None,
            complexity: None,
            is_test: false,
            test_name: None,
            test_domains: Vec::new(),
            verify: None,
            implements: None,
            examples: Vec::new(),
            decreases: None,
        }
    }

    #[test]
    fn test_short_function_passes() {
        let source = r#"fn foo() -> void {
    let x: i32 = 1;
    let y: i32 = 2;
    return;
}"#;
        let func = make_func("foo", 17..source.len());
        let config = P10Config::safety_critical();
        let rule = FunctionSizeRule;

        let violations = rule.check_function(&func, &config, source);
        assert!(violations.is_empty());
    }

    #[test]
    fn test_long_function_fails() {
        // Create a source with more than 60 lines
        let mut lines = vec!["fn foo() -> void {".to_string()];
        for i in 0..70 {
            lines.push(format!("    let x{}: i32 = {};", i, i));
        }
        lines.push("}".to_string());
        let source = lines.join("\n");

        let func = make_func("foo", 17..source.len());
        let config = P10Config::safety_critical();
        let rule = FunctionSizeRule;

        let violations = rule.check_function(&func, &config, source.as_str());
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].rule, 4);
        assert!(violations[0].message.contains("foo"));
        assert!(violations[0].message.contains("70"));
    }
}
