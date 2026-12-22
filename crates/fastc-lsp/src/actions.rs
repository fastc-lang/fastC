//! Code actions (#83): the compiler's fix-its (what `fastc fix` applies)
//! and Z3-verified `@requires` repairs for disproved obligations, as
//! workspace edits pinned to the document version they were computed
//! against.
//!
//! Three rules hold for every action: it never deletes or changes an
//! existing `@ensures` (a fix-it that moves one re-inserts it verbatim),
//! it only edits `.fc` sources (never a spec file or `specs.lock`), and
//! it never adds a `@requires` to a function that implements a spec.

use std::collections::HashMap;

use fastc::discharge::Status;
use tower_lsp::lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, Diagnostic, DocumentChanges, OneOf,
    OptionalVersionedTextDocumentIdentifier, Position, Range, TextDocumentEdit, TextEdit, Url,
    WorkspaceEdit,
};

use crate::analysis::{CheckOutcome, FixGroup, ProofOutcome, in_document};
use crate::diagnostics::{byte_span_to_range, byte_to_position};
use crate::hover::collect_fns;

/// The kind of the "apply every fix-it" action.
pub fn fix_all_kind() -> CodeActionKind {
    CodeActionKind::new("source.fixAll.fastc")
}

/// What the actions are computed from.
pub struct ActionInput<'a> {
    pub uri: &'a Url,
    /// The document version the analyses below belong to.
    pub version: i32,
    pub content: &'a str,
    pub check: &'a CheckOutcome,
    pub proof: Option<&'a ProofOutcome>,
    /// The request's range and its diagnostics.
    pub range: Range,
    pub diagnostics: &'a [Diagnostic],
    /// `context.only`, if the client filtered by kind.
    pub only: Option<&'a [CodeActionKind]>,
    /// The client accepts versioned `documentChanges`.
    pub document_changes: bool,
}

fn wanted(only: Option<&[CodeActionKind]>, kind: &CodeActionKind) -> bool {
    only.is_none_or(|list| {
        list.iter().any(|k| {
            kind.as_str() == k.as_str() || kind.as_str().starts_with(&format!("{}.", k.as_str()))
        })
    })
}

fn lines_overlap(a: &Range, b: &Range) -> bool {
    a.start.line <= b.end.line && b.start.line <= a.end.line
}

/// The `@ensures(...)` clauses in `text`, as written.
fn ensures_clauses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("@ensures") {
        let tail = &rest[i..];
        let mut depth = 0usize;
        let mut end = tail.len();
        for (j, c) in tail.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = j + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        out.push(tail[..end].split_whitespace().collect::<Vec<_>>().join(" "));
        rest = &tail[end.max(1)..];
    }
    out
}

/// Does applying `group` keep every `@ensures` it touches? Each clause
/// it deletes or overwrites must be re-inserted, unchanged.
fn keeps_ensures(group: &FixGroup, content: &str) -> bool {
    let removed: Vec<String> = group
        .edits
        .iter()
        .flat_map(|f| ensures_clauses(&content[f.span.start..f.span.end]))
        .collect();
    let mut inserted: Vec<String> = group
        .edits
        .iter()
        .flat_map(|f| ensures_clauses(&f.replacement))
        .collect();
    removed
        .iter()
        .all(|r| match inserted.iter().position(|i| i == r) {
            Some(p) => {
                inserted.remove(p);
                true
            }
            None => false,
        })
}

fn edit(input: &ActionInput<'_>, edits: Vec<TextEdit>) -> WorkspaceEdit {
    if input.document_changes {
        WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier {
                    uri: input.uri.clone(),
                    version: Some(input.version),
                },
                edits: edits.into_iter().map(OneOf::Left).collect(),
            }])),
            ..Default::default()
        }
    } else {
        WorkspaceEdit {
            changes: Some(HashMap::from([(input.uri.clone(), edits)])),
            ..Default::default()
        }
    }
}

fn text_edits(group_edits: &[fastc::fixit::Fixit], content: &str) -> Vec<TextEdit> {
    group_edits
        .iter()
        .map(|f| TextEdit {
            range: byte_span_to_range(content, f.span.start, f.span.end),
            new_text: f.replacement.clone(),
        })
        .collect()
}

/// The range a fix-it group touches, widened by a line each way, since
/// the diagnostic it answers may sit on the next token.
fn group_range(group: &FixGroup, content: &str) -> Range {
    let start = group.edits.iter().map(|f| f.span.start).min().unwrap_or(0);
    let end = group.edits.iter().map(|f| f.span.end).max().unwrap_or(0);
    let r = byte_span_to_range(content, start, end);
    Range::new(
        Position::new(r.start.line.saturating_sub(1), 0),
        Position::new(r.end.line + 1, 0),
    )
}

fn sentence(label: &str) -> String {
    let mut c = label.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Every code action for the request.
pub fn code_actions(input: &ActionInput<'_>) -> Vec<CodeActionOrCommand> {
    let mut out = Vec::new();
    let content = input.content;
    let quickfix = CodeActionKind::QUICKFIX;
    let safe: Vec<&FixGroup> = input
        .check
        .fixes
        .iter()
        .filter(|g| keeps_ensures(g, content))
        .collect();

    if wanted(input.only, &quickfix) {
        for group in &safe {
            let area = group_range(group, content);
            let diags: Vec<Diagnostic> = input
                .diagnostics
                .iter()
                .filter(|d| d.source.as_deref() == Some("fastc") && lines_overlap(&d.range, &area))
                .cloned()
                .collect();
            if !lines_overlap(&input.range, &area) && diags.is_empty() {
                continue;
            }
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: format!("fastc fix: {}", sentence(&group.label)),
                kind: Some(quickfix.clone()),
                diagnostics: (!diags.is_empty()).then_some(diags),
                edit: Some(edit(input, text_edits(&group.edits, content))),
                is_preferred: Some(true),
                ..Default::default()
            }));
        }
        if let Some(proof) = input.proof {
            out.extend(repairs(input, proof));
            out.extend(v3_suggestions(input, proof));
        }
    }

    let fix_all = fix_all_kind();
    // Only on explicit request (fix-all on save, or a `source` menu), or
    // when there is more than one fix in the file.
    let asked = input.only.is_some_and(|_| wanted(input.only, &fix_all));
    if !safe.is_empty() && (asked || (input.only.is_none() && safe.len() > 1)) {
        // `fastc fix`'s rule: apply from the back, skip overlaps.
        let mut all: Vec<&fastc::fixit::Fixit> = safe.iter().flat_map(|g| &g.edits).collect();
        all.sort_by(|a, b| {
            b.span
                .end
                .cmp(&a.span.end)
                .then(a.span.start.cmp(&b.span.start))
        });
        let mut last_start = usize::MAX;
        let mut kept = Vec::new();
        for f in all {
            if f.span.end > last_start {
                continue;
            }
            last_start = f.span.start;
            kept.push(f.clone());
        }
        kept.reverse();
        out.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: "fastc fix: apply all fix-its".to_string(),
            kind: Some(fix_all),
            edit: Some(edit(input, text_edits(&kept, content))),
            ..Default::default()
        }));
    }
    out
}

/// "Add @invariant(..)" / "@ensures" / "@requires" for each clause Z3
/// confirmed unblocks V3 (#285, `fastc fix --v3`), offered on the lines it
/// goes before, on the diagnostics of what it unblocks, and on the
/// function it annotates. Never changes an existing clause; a `@requires`
/// only ever goes to a function with no contract.
fn v3_suggestions(input: &ActionInput<'_>, proof: &ProofOutcome) -> Vec<CodeActionOrCommand> {
    let content = input.content;
    let mut out = Vec::new();
    for s in &proof.suggestions {
        if s.offset > content.len() || !content.is_char_boundary(s.offset) {
            continue;
        }
        let at = byte_to_position(content, s.offset);
        let diags: Vec<Diagnostic> = input
            .diagnostics
            .iter()
            .filter(|d| {
                d.data
                    .as_ref()
                    .and_then(|v| v.get("obligation"))
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| s.unblocks.iter().any(|u| u == id))
            })
            .cloned()
            .collect();
        let near = Range::new(
            Position::new(at.line.saturating_sub(1), 0),
            Position::new(at.line + 1, 0),
        );
        if !lines_overlap(&input.range, &near) && diags.is_empty() {
            continue;
        }
        let clauses: Vec<String> = s
            .clauses
            .iter()
            .map(|c| format!("@{}({})", s.kind.as_str(), c))
            .collect();
        out.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: format!(
                "Add {} to `{}` (Z3-verified: unblocks {} at V3)",
                clauses.join(" "),
                fastc::prove::display_name(&s.function),
                s.unblocks.join(", ")
            ),
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: (!diags.is_empty()).then_some(diags),
            edit: Some(edit(
                input,
                vec![TextEdit {
                    range: Range::new(at, at),
                    new_text: s.text(),
                }],
            )),
            ..Default::default()
        }));
    }
    out
}

/// "Add @requires(..)" for each disproved obligation with a Z3-confirmed
/// suggestion, inserted just above the owning function's `fn` line.
fn repairs(input: &ActionInput<'_>, proof: &ProofOutcome) -> Vec<CodeActionOrCommand> {
    let content = input.content;
    let Some(file) = crate::hover::parse(content, &crate::analysis::filename_for(input.uri)) else {
        return Vec::new();
    };
    let fns = collect_fns(&file.items);
    let mut seen: Vec<(usize, String)> = Vec::new();
    let mut out = Vec::new();
    for ob in &proof.report.obligations {
        let (Some(sugg), Status::Disproved { .. }) = (&ob.suggestion, &ob.status) else {
            continue;
        };
        if !in_document(ob, content) {
            continue;
        }
        let owner = fastc::verify::owner(ob).replace("::", "__");
        // The function whose clause this is: the one containing the
        // clause, else the next one of that name after it.
        let Some(site) = fns
            .iter()
            .filter(|f| owner == f.mangled(&[]))
            .find(|f| f.decl.span.start <= ob.span.start && ob.span.end <= f.decl.span.end)
            .or_else(|| {
                fns.iter()
                    .filter(|f| owner == f.mangled(&[]) && f.decl.span.start >= ob.span.end)
                    .min_by_key(|f| f.decl.span.start)
            })
        else {
            continue;
        };
        // A function that implements a spec cannot add a @requires its
        // spec does not imply (binding rejects it), and the spec is
        // changed only by its owner: no repair for it.
        if site.decl.implements.is_some() {
            continue;
        }
        let clause = fastc::fmt::expr_to_source(sugg);
        if site
            .decl
            .requires
            .iter()
            .any(|r| fastc::fmt::expr_to_source(r) == clause)
        {
            continue;
        }
        let Some(fn_line) = fn_line_start(content, site.decl) else {
            continue;
        };
        if seen.contains(&(fn_line, clause.clone())) {
            continue;
        }
        seen.push((fn_line, clause.clone()));
        let fn_range = byte_span_to_range(content, site.decl.span.start, site.decl.span.end);
        let ob_range = byte_span_to_range(content, ob.span.start, ob.span.end);
        let diags: Vec<Diagnostic> = input
            .diagnostics
            .iter()
            .filter(|d| {
                d.data
                    .as_ref()
                    .and_then(|v| v.get("obligation"))
                    .and_then(|v| v.as_str())
                    == Some(ob.id.as_str())
            })
            .cloned()
            .collect();
        if !lines_overlap(&input.range, &fn_range)
            && !lines_overlap(&input.range, &ob_range)
            && diags.is_empty()
        {
            continue;
        }
        let indent: String = content[fn_line..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let at = byte_to_position(content, fn_line);
        out.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: format!(
                "Add @requires({}) to `{}` (Z3-verified for {})",
                clause,
                site.path(),
                ob.id
            ),
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: (!diags.is_empty()).then_some(diags),
            edit: Some(edit(
                input,
                vec![TextEdit {
                    range: Range::new(at, at),
                    new_text: format!("{}@requires({})\n", indent, clause),
                }],
            )),
            is_preferred: Some(true),
            ..Default::default()
        }));
    }
    out
}

/// Byte offset of the start of the line holding `decl`'s `fn` keyword.
fn fn_line_start(content: &str, decl: &fastc::ast::FnDecl) -> Option<usize> {
    let from = decl.span.start.min(content.len());
    let end = decl.span.end.min(content.len());
    let hay = content.get(from..end)?;
    let mut search = 0;
    while let Some(i) = hay[search..].find("fn") {
        let at = search + i;
        let before_ok = at == 0 || !hay[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let after = hay[at + 2..].trim_start();
        let after_ok = hay[at + 2..].starts_with(char::is_whitespace)
            && after.starts_with(decl.name.as_str())
            && !after[decl.name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_');
        if before_ok && after_ok {
            let abs = from + at;
            return Some(content[..abs].rfind('\n').map(|n| n + 1).unwrap_or(0));
        }
        search = at + 2;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use fastc::fixit::Fixit;

    #[test]
    fn a_move_keeps_ensures_but_a_deletion_does_not() {
        let src = "fn f() -> i32 {\n    @ensures(result > 0)\n    return 1;\n}\n";
        let start = src.find("    @ensures").unwrap();
        let end = src.find("    return").unwrap();
        let moved = FixGroup {
            label: "move".into(),
            edits: vec![
                Fixit::new(0..0, "@ensures(result > 0)\n", "move"),
                Fixit::new(start..end, "", "move"),
            ],
        };
        assert!(keeps_ensures(&moved, src));
        let deleted = FixGroup {
            label: "drop".into(),
            edits: vec![Fixit::new(start..end, "", "drop")],
        };
        assert!(!keeps_ensures(&deleted, src));
    }

    #[test]
    fn finds_the_fn_line_after_annotations() {
        let src = "@requires(x > 0)\npub fn fnord(x: i32) -> i32 { return x; }\n";
        let file = crate::hover::parse(src, "t.fc").unwrap();
        let fns = collect_fns(&file.items);
        assert_eq!(fn_line_start(src, fns[0].decl), Some(17));
    }
}
