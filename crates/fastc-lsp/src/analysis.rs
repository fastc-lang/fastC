//! The two analyses the server runs on a document, both blocking and
//! meant for `spawn_blocking`:
//!
//! * [`check`]: `fastc check`, plus the fix-its the compiler registered
//!   while checking (what `fastc fix` applies). Fast; runs on every edit.
//! * [`prove`]: `fastc prove` with the project's level and deterministic
//!   solver budget, through the on-disk proof caches. Slow on a cold
//!   cache; the server debounces it and runs one at a time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fastc::diag::files::MODULE_BASE;
use fastc::discharge::{ContractObligation, DischargeReport, ObligationKind, Status};
use fastc::fixit::Fixit;
use fastc::prove::ProveRequest;
use fastc::verify::VerifyLevel;
use tower_lsp::lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString, Range};

use crate::diagnostics::{byte_span_to_range, compile_error_to_diagnostics};

/// Consecutive fix-its with the same label: one logical fix (moving an
/// annotation is an insertion plus deletions, parenthesising is two
/// insertions), offered as one code action.
#[derive(Debug, Clone)]
pub struct FixGroup {
    pub label: String,
    pub edits: Vec<Fixit>,
}

/// The result of checking one version of a document.
#[derive(Debug, Clone, Default)]
pub struct CheckOutcome {
    /// Compile errors, as LSP diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// Fix-its whose edits all fall inside the document.
    pub fixes: Vec<FixGroup>,
    /// The file checked cleanly, so proving it makes sense.
    pub ok: bool,
    /// The document is a module file of a project, checked through the
    /// project's entry file (#253).
    pub project: Option<InProject>,
}

/// A module file checked through its project's entry file (#253).
#[derive(Debug, Clone)]
pub struct InProject {
    /// The project's entry file.
    pub entry: PathBuf,
    /// Where the document's spans start in the program's (see
    /// [`fastc::diag::files`]).
    pub base: usize,
}

/// The result of proving one version of a document.
#[derive(Debug, Clone)]
pub struct ProofOutcome {
    pub report: DischargeReport,
    /// The level the project builds at (`[verification] default`, V2
    /// outside a project).
    pub level: VerifyLevel,
    pub allow_unknown: bool,
    /// The whole policy (`allow_unknown`, `allow_runtime_checks`).
    pub policy: fastc::verify::VerifyPolicy,
    /// Z3 was on PATH, so the SMT tier ran.
    pub z3: bool,
    /// Clauses Z3 confirmed unblock V3 (#285), when the file is checked at
    /// V3 and fails; offsets refer to the proven content.
    pub suggestions: Vec<fastc::adopt::Suggestion>,
}

/// The path the compiler should see for a document: its file path when
/// it has one (so `mod` loading and `fastc.toml` lookup work), else the
/// URI path.
pub fn filename_for(uri: &tower_lsp::lsp_types::Url) -> String {
    uri.to_file_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| uri.path().to_string())
}

/// Is this a fastC source file? Spec files (`.fcs`) are handled by
/// [`crate::specs`]; anything else an editor sends is left alone.
pub fn is_fastc_source(uri: &tower_lsp::lsp_types::Url) -> bool {
    uri.path().ends_with(".fc")
}

/// Check `content` and collect the fix-its the compiler registered. A
/// module file of a project is checked through the project's entry file,
/// with `open` (the open documents' text) read instead of the disk, so
/// its references to other modules resolve (#253).
pub fn check(content: &str, filename: &str, open: &HashMap<PathBuf, String>) -> CheckOutcome {
    if let Some(outcome) = check_in_project(content, filename, open) {
        return outcome;
    }
    // The registry is thread-local: clear, check and drain on this thread.
    fastc::fixit::registry::clear();
    let result = fastc::check(content, filename);
    let fixits = fastc::fixit::registry::drain();
    let diagnostics = match &result {
        Ok(()) => Vec::new(),
        Err(e) => compile_error_to_diagnostics(e, content),
    };
    CheckOutcome {
        diagnostics,
        fixes: group_fixits(fixits, content),
        ok: result.is_ok(),
        project: None,
    }
}

/// The canonical form of a path, for comparing the loader's paths.
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The project `filename` is a module file of: its entry file, the entry
/// file's text, and the texts to read instead of the disk (the open
/// documents and this one).
fn project_of(
    content: &str,
    filename: &str,
    open: &HashMap<PathBuf, String>,
) -> Option<(PathBuf, String, HashMap<PathBuf, String>)> {
    let path = PathBuf::from(filename);
    let entry = fastc::project_entry_for(&path)?;
    let entry_text = open
        .iter()
        .find(|(p, _)| canonical(p) == canonical(&entry))
        .map(|(_, t)| t.clone())
        .or_else(|| std::fs::read_to_string(&entry).ok())?;
    let mut overlay = open.clone();
    overlay.insert(path, content.to_string());
    Some((entry, entry_text, overlay))
}

/// [`check`] of a module file through its project's entry file. `None`
/// when the document is not in a project, is its entry file, or is not
/// loaded by it.
fn check_in_project(
    content: &str,
    filename: &str,
    open: &HashMap<PathBuf, String>,
) -> Option<CheckOutcome> {
    let (entry, entry_text, overlay) = project_of(content, filename, open)?;
    let entry_name = entry.display().to_string();
    fastc::fixit::registry::clear();
    let (result, files) = fastc::deps::with_overlay(overlay, || {
        fastc::check_with_files(&entry_text, &entry_name, fastc::P10Config::standard())
    });
    let fixits = fastc::fixit::registry::drain();
    let doc = canonical(Path::new(filename));
    let base = match &files {
        Some(files) => Some(
            files
                .iter()
                .find(|f| canonical(Path::new(&f.path)) == doc)?
                .base,
        ),
        // Loading failed: the document is a module file if the error is
        // in it; otherwise the error is the project's.
        None => None,
    };
    // Errors in the document point into it; the others name their file,
    // the entry file's too.
    let in_doc = |f: &str| canonical(Path::new(f)) == doc;
    let rename = |f: Option<&str>| match f {
        None => Some(entry_name.clone()),
        Some(f) if in_doc(f) => None,
        Some(f) => Some(f.to_string()),
    };
    let ok = result.is_ok();
    let diagnostics = match result {
        Ok(()) => Vec::new(),
        Err(e) => compile_error_to_diagnostics(&e.map_files(&rename), content),
    };
    let fixits: Vec<Fixit> = match base {
        Some(base) => fixits
            .into_iter()
            .filter(|f| f.span.start >= base && f.span.end <= base + content.len())
            .map(|mut f| {
                f.span = f.span.start - base..f.span.end - base;
                f
            })
            .collect(),
        None => Vec::new(),
    };
    Some(CheckOutcome {
        diagnostics,
        fixes: group_fixits(fixits, content),
        ok,
        project: base.map(|base| InProject { entry, base }),
    })
}

fn group_fixits(fixits: Vec<Fixit>, content: &str) -> Vec<FixGroup> {
    let mut groups: Vec<FixGroup> = Vec::new();
    for fix in fixits {
        match groups.last_mut() {
            Some(g) if g.label == fix.label => g.edits.push(fix),
            _ => groups.push(FixGroup {
                label: fix.label.clone(),
                edits: vec![fix],
            }),
        }
    }
    // A fix-it in a module file has a span past this document.
    groups.retain(|g| {
        g.edits.iter().all(|f| {
            f.span.start <= f.span.end
                && f.span.end <= content.len()
                && content.is_char_boundary(f.span.start)
                && content.is_char_boundary(f.span.end)
        })
    });
    groups
}

/// Is Z3 on PATH?
pub fn z3_available() -> bool {
    fastc::discharge::SmtBackend::detect().is_available()
}

/// Candidate clauses proven per background proof that fails V3 (#285).
const SUGGESTION_TRIALS: usize = 8;

/// Prove `content` as `fastc prove` would: the project's level and
/// solver budget, Z3 when it is on PATH, and the project's proof caches
/// (or the user cache directory outside a project). `None` when the
/// file doesn't compile.
///
/// A module file checked through its project (`project`, from its
/// [`CheckOutcome`]) is proven the same way: the project is proven, and
/// the report's spans are moved into the document (those outside it
/// point nowhere in it).
pub fn prove(
    content: &str,
    filename: &str,
    open: &HashMap<PathBuf, String>,
    project: Option<&InProject>,
) -> Option<ProofOutcome> {
    let z3 = z3_available();
    let req = ProveRequest {
        smt: z3,
        cache_root: fastc::prove::cache_root_for(&PathBuf::from(filename)),
        ..ProveRequest::default()
    };
    let report = match project {
        None => fastc::prove::prove_source(content, filename, &req).ok()?,
        Some(p) => {
            let (entry, entry_text, overlay) = project_of(content, filename, open)?;
            if canonical(&entry) != canonical(&p.entry) {
                return None;
            }
            let entry_name = entry.display().to_string();
            let report = fastc::deps::with_overlay(overlay, || {
                fastc::prove::prove_source(&entry_text, &entry_name, &req)
            })
            .ok()?;
            into_document(report, p.base, content.len())
        }
    };
    let policy = fastc::prove::policy_for(filename, None);
    // Suggestions re-prove the document alone with each candidate clause,
    // so only a file proven on its own gets them, not a module file
    // proven through its project.
    let suggestions = if z3 && project.is_none() {
        fastc::prove::suggestions(content, filename, &req, &report, SUGGESTION_TRIALS)
    } else {
        Vec::new()
    };
    Some(ProofOutcome {
        report,
        level: policy.level,
        allow_unknown: policy.allow_unknown,
        policy,
        z3,
        suggestions,
    })
}

/// Move the spans of a project's report into the module file whose
/// spans start at `base` (and are `len` long): the file's spans become
/// relative to it, every other span points past any document.
fn into_document(mut report: DischargeReport, base: usize, len: usize) -> DischargeReport {
    let shift = |span: &mut std::ops::Range<usize>| {
        if span.start >= base && span.end <= base + len && span.start <= span.end {
            *span = span.start - base..span.end - base;
        } else {
            *span = MODULE_BASE..MODULE_BASE;
        }
    };
    for ob in report
        .obligations
        .iter_mut()
        .chain(report.checks.iter_mut())
    {
        shift(&mut ob.span);
    }
    for l in report.lints.iter_mut() {
        shift(&mut l.span);
    }
    for e in report.examples.iter_mut() {
        shift(&mut e.span);
    }
    for v in report.panics.iter_mut() {
        for b in v.blocking.iter_mut() {
            shift(&mut b.span);
        }
    }
    for r in report.residual.iter_mut() {
        shift(&mut r.span);
    }
    for s in report.stubs.values_mut() {
        shift(&mut s.span);
    }
    report
}

/// Is this obligation's span in the document itself (not a module file
/// or the prelude), and inside its text?
pub fn in_document(ob: &ContractObligation, content: &str) -> bool {
    ob.span.end < MODULE_BASE && ob.span.start <= ob.span.end && ob.span.end <= content.len()
}

/// Diagnostics for a proof report: every obligation that would fail the
/// build at the project's level (a V3 blocker) is an error, every other
/// disproved obligation a warning. Messages carry the obligation ID, the
/// counterexample and what to do about it; `data` carries the ID.
///
/// A clause a function got from its spec (`@implements`) is written in
/// the spec file, so its obligation is reported on the function's
/// `@implements(...)`. `spec_sites` lists those functions: (name in the
/// proof, range of `@implements(...)`, spec file), see
/// [`crate::specs::implementing_sites`].
pub fn obligation_diagnostics(
    proof: &ProofOutcome,
    content: &str,
    spec_sites: &[(String, Range, String)],
) -> Vec<Diagnostic> {
    let blocking: Vec<&ContractObligation> =
        fastc::verify::blocking_at(&proof.report, proof.level, &proof.policy);
    let mut out = Vec::new();
    for ob in &proof.report.obligations {
        let (range, from) = if in_document(ob, content) {
            (
                byte_span_to_range(content, ob.span.start, ob.span.end),
                None,
            )
        } else if ob.kind != ObligationKind::CallSite
            && let Some((_, range, file)) = spec_sites
                .iter()
                .find(|(name, _, _)| *name == fastc::verify::owner(ob))
        {
            (*range, Some(file))
        } else {
            continue;
        };
        let blocks = blocking.iter().any(|b| std::ptr::eq(*b, ob));
        let (severity, code, prefix) = if blocks {
            (
                DiagnosticSeverity::ERROR,
                "fastc::verify::v3",
                "not proven at V3: ",
            )
        } else if matches!(ob.status, Status::Disproved { .. }) {
            (DiagnosticSeverity::WARNING, "fastc::verify::disproved", "")
        } else {
            continue;
        };
        let owner = fastc::verify::owner(ob);
        let help = match spec_sites.iter().find(|(name, _, _)| *name == owner) {
            // Adding a @requires the spec does not imply fails binding,
            // and the spec belongs to a person: the fix is in the body.
            Some((_, _, file)) if matches!(ob.status, Status::Disproved { .. }) => format!(
                "`{}` implements a spec in {}: fix its body. An implementation cannot add a \
                 `@requires` its spec does not imply, and only the spec's owner changes the spec",
                owner, file
            ),
            Some(_) => fastc::verify::suggestion(ob, proof.z3, true),
            None => fastc::verify::suggestion(
                ob,
                proof.z3,
                fastc::verify::is_spec_bound(&proof.report, ob),
            ),
        };
        let spec = from
            .map(|f| format!("(spec clause from {}) ", f))
            .unwrap_or_default();
        out.push(Diagnostic {
            range,
            severity: Some(severity),
            code: Some(NumberOrString::String(code.to_string())),
            source: Some("fastc".to_string()),
            message: format!(
                "{}{}{}\nhelp: {}",
                prefix,
                spec,
                fastc::verify::describe(ob),
                help
            ),
            data: Some(serde_json::json!({ "obligation": ob.id })),
            ..Default::default()
        });
    }
    // `@panics(never)` (#179) and `@example` (#180) fail a build at every
    // level: each blocking trap site and failing example is an error.
    let here = |span: &std::ops::Range<usize>| {
        span.end < MODULE_BASE && span.start <= span.end && span.end <= content.len()
    };
    for v in proof.report.panics.iter().filter(|v| !v.proven) {
        for b in v.blocking.iter().filter(|b| here(&b.span)) {
            out.push(Diagnostic {
                range: byte_span_to_range(content, b.span.start, b.span.end),
                severity: Some(DiagnosticSeverity::ERROR),
                code: Some(NumberOrString::String("fastc::panics".to_string())),
                source: Some("fastc".to_string()),
                message: format!(
                    "`{}` is @panics(never), but a trap may be reachable: {}",
                    fastc::prove::display_name(&v.function),
                    b.describe()
                ),
                data: b
                    .id
                    .as_ref()
                    .map(|id| serde_json::json!({ "obligation": id })),
                ..Default::default()
            });
        }
    }
    for e in fastc::verify::failing_examples(&proof.report, proof.allow_unknown)
        .into_iter()
        .filter(|e| here(&e.span))
    {
        out.push(Diagnostic {
            range: byte_span_to_range(content, e.span.start, e.span.end),
            severity: Some(DiagnosticSeverity::ERROR),
            code: Some(NumberOrString::String("fastc::example".to_string())),
            source: Some("fastc".to_string()),
            message: format!("{}\nhelp: {}", e.describe(), e.hint()),
            ..Default::default()
        });
    }
    out
}
