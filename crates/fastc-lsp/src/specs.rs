//! Spec files (`specs/*.fcs`) and `@implements` (#164).
//!
//! * A spec file's diagnostics: its parse and validation errors (what
//!   `fastc spec check` reports), a warning on every `spec fn` no
//!   function implements, and, as information, where each item stands
//!   against `specs.lock` (`approved`, `new`, `changed`, `weakened`,
//!   `removed`, `unlocked`), as `fastc::specgate` decides it.
//! * Hover on a spec lists its implementations and how each fares in the
//!   last background proofs; hover on an implementation shows the spec's
//!   clauses, marked as coming from the spec file.
//! * Go-to-definition from `@implements(...)` to the spec, and
//!   references / implementations from the spec to the functions that
//!   implement it.
//!
//! All of this is read-only: the server never writes `specs.lock` or a
//! spec file, and offers no code action on either (approving a spec
//! change is `fastc spec approve`, a step for a person).

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use fastc::ast::{FnDecl, Span};
use fastc::specfile::{SPEC_DIR, SPEC_EXT, SpecFile, SpecSet};
use fastc::specgate::{GateMode, GateReport, Lock, SpecsConfig, State};
use tower_lsp::lsp_types::{
    Diagnostic, DiagnosticSeverity, Location, NumberOrString, Position, Range, Url,
};

use crate::diagnostics::{byte_to_position, compile_error_to_diagnostics};
use crate::hover::{byte_to_utf16, collect_fns};

/// Is this a spec file?
pub fn is_spec_file(uri: &Url) -> bool {
    uri.path().ends_with(".fcs")
}

/// The project (the directory holding `fastc.toml`) a document belongs to.
pub fn project_root(uri: &Url) -> Option<PathBuf> {
    let path = uri.to_file_path().ok()?;
    let manifest = fastc::deps::Manifest::find(path.parent()?)?;
    manifest.parent().map(Path::to_path_buf)
}

/// The text of the project's files as the editor sees them: the buffer of
/// an open document, else the file on disk. A snapshot, so it can be
/// moved to a blocking task.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub open: HashMap<PathBuf, String>,
}

impl Sources {
    pub fn text(&self, path: &Path) -> Option<String> {
        match self.open.get(path) {
            Some(t) => Some(t.clone()),
            None => std::fs::read_to_string(path).ok(),
        }
    }

    /// Open documents under `dir` with extension `ext`.
    fn open_under(&self, dir: &Path, ext: &str) -> Vec<PathBuf> {
        self.open
            .keys()
            .filter(|p| p.starts_with(dir) && p.extension().is_some_and(|e| e == ext))
            .cloned()
            .collect()
    }
}

/// The path of a spec file relative to the project root
/// (`specs/math.fcs`), which names its spec module; for a spec file
/// outside a project's `specs/`, its file name.
pub fn spec_rel(root: Option<&Path>, path: &Path) -> String {
    match root {
        Some(root) if path.starts_with(root.join(SPEC_DIR)) => {
            fastc::specfile::relative(root, path)
        }
        _ => path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    }
}

/// The range of `name` after `keyword` (`fn`, `type`) inside `span` of
/// `content`; the start of the span when it is not found.
pub fn name_range(content: &str, span: &Span, keyword: &str, name: &str) -> Range {
    let from = span.start.min(content.len());
    let end = span.end.clamp(from, content.len());
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    if let Some(hay) = content.get(from..end) {
        let mut search = 0;
        while let Some(i) = hay[search..].find(keyword) {
            let at = search + i;
            let after = &hay[at + keyword.len()..];
            let trimmed = after.trim_start();
            let before_ok = !hay[..at].ends_with(ident);
            if before_ok
                && after.starts_with(char::is_whitespace)
                && trimmed.starts_with(name)
                && !trimmed[name.len()..].starts_with(ident)
            {
                let start = from + at + keyword.len() + (after.len() - trimmed.len());
                return range_of(content, start, start + name.len());
            }
            search = at + keyword.len();
        }
    }
    let p = position_of(content, from);
    Range::new(p, p)
}

/// LSP position (UTF-16 columns) of byte offset `at` in `content`.
pub fn position_of(content: &str, at: usize) -> Position {
    let at = at.min(content.len());
    let line_start = content[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = content[..line_start].matches('\n').count() as u32;
    Position::new(line, byte_to_utf16(&content[line_start..], at - line_start))
}

fn range_of(content: &str, start: usize, end: usize) -> Range {
    Range::new(position_of(content, start), position_of(content, end))
}

/// Every spec file of the project, open buffers in place of the files on
/// disk. Files that do not parse or check are left out.
pub fn load_specs(root: &Path, sources: &Sources) -> SpecSet {
    let mut paths: BTreeSet<PathBuf> = fastc::specfile::spec_paths(root).into_iter().collect();
    paths.extend(sources.open_under(&root.join(SPEC_DIR), SPEC_EXT));
    let files = paths
        .iter()
        .filter_map(|p| {
            let text = sources.text(p)?;
            fastc::specfile::check_source(&text, &fastc::specfile::relative(root, p)).ok()
        })
        .collect();
    SpecSet { files }
}

/// The spec `path` names (`a::b::name`): its file, checked, and where it is.
pub struct ResolvedSpec {
    pub uri: Url,
    pub file: SpecFile,
    pub name: String,
}

impl ResolvedSpec {
    pub fn decl(&self) -> Option<&FnDecl> {
        self.file.functions().find(|f| f.name == self.name)
    }

    /// The range of the spec's name in its file.
    pub fn range(&self) -> Range {
        match self.decl() {
            Some(d) => name_range(&self.file.text, &d.span, "fn", &d.name),
            None => Range::default(),
        }
    }

    /// 1-based line of the spec's name.
    pub fn line(&self) -> u32 {
        self.range().start.line + 1
    }
}

/// Find the spec `path` (`a::b::name`) in the project at `root`.
pub fn resolve(root: &Path, sources: &Sources, path: &[String]) -> Option<ResolvedSpec> {
    let (name, module) = path.split_last()?;
    if module.is_empty() {
        return None;
    }
    let rel = format!("{}/{}.{}", SPEC_DIR, module.join("/"), SPEC_EXT);
    let file_path = root.join(&rel);
    let text = sources.text(&file_path)?;
    let file = fastc::specfile::check_source(&text, &rel).ok()?;
    let found = ResolvedSpec {
        uri: Url::from_file_path(&file_path).ok()?,
        file,
        name: name.clone(),
    };
    found.decl()?;
    Some(found)
}

/// The spec file a spec path (`a::b::name`) points into, `specs/a/b.fcs`.
pub fn spec_file_of(path: &[String]) -> String {
    let module = &path[..path.len().saturating_sub(1)];
    format!("{}/{}.{}", SPEC_DIR, module.join("/"), SPEC_EXT)
}

/// A function with `@implements(...)` in a `.fc` file of the project.
#[derive(Debug, Clone)]
pub struct Implementation {
    /// The spec, as written: `math::clamp`.
    pub spec: String,
    /// The function in its file: `f`, or `m::f` in an inline module.
    pub function: String,
    pub uri: Url,
    /// The function's name.
    pub range: Range,
    /// Its name in a proof of its own file (`m__f`) ...
    pub mangled_local: String,
    /// ... and in a proof of a file that loads it as a module
    /// (`util__m__f` for `src/util.fc`).
    pub mangled_module: String,
}

impl Implementation {
    pub fn location(&self) -> Location {
        Location {
            uri: self.uri.clone(),
            range: self.range,
        }
    }

    /// `src/main.fc`, relative to `root`.
    pub fn file(&self, root: &Path) -> String {
        self.uri
            .to_file_path()
            .map(|p| fastc::specfile::relative(root, &p))
            .unwrap_or_else(|_| self.uri.path().to_string())
    }
}

/// The module a file `src/util.fc` is loaded as (`mod util;`); none for
/// an entry file.
pub fn module_prefix(uri: &Url) -> Vec<String> {
    uri.to_file_path()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .filter(|stem| stem != "main" && stem != "lib")
        .into_iter()
        .collect()
}

/// The functions with `@implements` in one `.fc` document.
pub fn implementations_in(uri: &Url, content: &str) -> Vec<Implementation> {
    let filename = crate::analysis::filename_for(uri);
    let Some(file) = crate::hover::parse(content, &filename) else {
        return Vec::new();
    };
    let prefix = module_prefix(uri);
    collect_fns(&file.items)
        .iter()
        .filter_map(|site| {
            let imp = site.decl.implements.as_ref()?;
            Some(Implementation {
                spec: imp.display(),
                function: site.path(),
                uri: uri.clone(),
                range: name_range(content, &site.decl.span, "fn", &site.decl.name),
                mangled_local: site.mangled(&[]),
                mangled_module: site.mangled(&prefix),
            })
        })
        .collect()
}

/// Every function with `@implements` in the `.fc` files of the project
/// (hidden directories and `target/` skipped), open buffers in place of
/// the files on disk.
pub fn implementations(root: &Path, sources: &Sources) -> Vec<Implementation> {
    let mut paths: BTreeSet<PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0 || {
                let name = e.file_name().to_string_lossy();
                !name.starts_with('.') && name != "target"
            }
        })
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "fc"))
        .map(|e| e.into_path())
        .collect();
    paths.extend(sources.open_under(root, "fc"));
    let mut out = Vec::new();
    for p in &paths {
        let (Some(text), Ok(uri)) = (sources.text(p), Url::from_file_path(p)) else {
            continue;
        };
        if text.contains("@implements") {
            out.extend(implementations_in(&uri, &text));
        }
    }
    out
}

/// The spec path of the `@implements(...)` the cursor is in, if any.
pub fn implements_at(content: &str, pos: Position) -> Option<Vec<String>> {
    let line = content.lines().nth(pos.line as usize)?;
    let col = crate::hover::utf16_to_byte(line, pos.character);
    let mut search = 0;
    while let Some(i) = line[search..].find("@implements") {
        let start = search + i;
        let open = start + line[start..].find('(')?;
        let close = open + line[open..].find(')')?;
        if (start..=close).contains(&col) {
            let path: Vec<String> = line[open + 1..close]
                .split("::")
                .map(|s| s.trim().to_string())
                .collect();
            return (path.len() >= 2 && path.iter().all(|s| !s.is_empty())).then_some(path);
        }
        search = close;
    }
    None
}

/// What the server knows about one version of a spec file.
#[derive(Debug, Clone, Default)]
pub struct SpecAnalysis {
    /// Parse and validation errors.
    pub errors: Vec<Diagnostic>,
    /// The approval gate's view of the file's items, as information.
    pub gate: Vec<Diagnostic>,
    /// The parsed file, when it checks.
    pub file: Option<SpecFile>,
    /// The file is in a project's `specs/`, so implementations bind to it.
    pub in_project: bool,
    /// The gate report, when the file is in a project.
    pub report: Option<GateReport>,
    pub config: SpecsConfig,
}

fn diag(range: Range, severity: DiagnosticSeverity, code: &str, message: String) -> Diagnostic {
    Diagnostic {
        range,
        severity: Some(severity),
        code: Some(NumberOrString::String(code.to_string())),
        source: Some("fastc".to_string()),
        message,
        ..Default::default()
    }
}

/// What an unapproved item does to `fastc build`.
fn consequence(mode: GateMode, state: State) -> String {
    let key = if state.is_weakening() {
        "weakened"
    } else {
        "changed"
    };
    match mode {
        GateMode::Deny => {
            "`fastc build` fails until a person approves it (`fastc spec approve`)".to_string()
        }
        GateMode::Warn => format!(
            "`fastc build` warns (`[specs] {} = \"warn\"`) until a person approves it",
            key
        ),
    }
}

/// Check the spec file `uri` (text `content`): its errors and, in a
/// project, where its items stand against `specs.lock`. `smt` lets Z3
/// decide whether a change is a weakening.
pub fn analyse(uri: &Url, content: &str, sources: &Sources, smt: bool) -> SpecAnalysis {
    let root = project_root(uri);
    let path = uri
        .to_file_path()
        .unwrap_or_else(|_| PathBuf::from(uri.path()));
    let rel = spec_rel(root.as_deref(), &path);
    let sf = match fastc::specfile::check_source(content, &rel) {
        Ok(sf) => sf,
        Err(e) => {
            return SpecAnalysis {
                errors: compile_error_to_diagnostics(&e, content),
                ..SpecAnalysis::default()
            };
        }
    };
    let Some(root) = root.filter(|r| path.starts_with(r.join(SPEC_DIR))) else {
        return SpecAnalysis {
            file: Some(sf),
            ..SpecAnalysis::default()
        };
    };
    let config = fastc::deps::Manifest::load(&root.join("fastc.toml"))
        .map(|m| m.specs)
        .unwrap_or_default();
    let mut out = SpecAnalysis {
        in_project: true,
        config,
        ..SpecAnalysis::default()
    };
    let lock = match Lock::read(&root) {
        Ok(lock) => lock,
        Err(why) => {
            out.gate.push(diag(
                Range::default(),
                DiagnosticSeverity::INFORMATION,
                "fastc::spec::gate",
                format!("{}: {}", fastc::specgate::LOCK_FILE, why),
            ));
            out.file = Some(sf);
            return out;
        }
    };
    let mut set = load_specs(&root, sources);
    set.files.retain(|f| f.path != rel);
    set.files.push(sf.clone());
    set.files.sort_by(|a, b| a.path.cmp(&b.path));
    let report = fastc::specgate::compare(lock.as_ref(), &set, smt);
    for item in report.items.iter().filter(|i| i.file == rel) {
        let short = item.name.rsplit("::").next().unwrap_or(&item.name);
        let range = sf
            .file
            .items
            .iter()
            .find_map(|it| match it {
                fastc::ast::Item::Fn(f) if f.name == short => {
                    Some(name_range(content, &f.span, "fn", short))
                }
                fastc::ast::Item::TypeAlias(a) if a.name == short => {
                    Some(name_range(content, &a.span, "type", short))
                }
                _ => None,
            })
            .unwrap_or_default();
        let mut message = item.summary();
        if item.state != State::Approved {
            message.push_str(&format!(
                "; {}",
                consequence(GateReport::mode(item, &out.config), item.state)
            ));
        }
        let mut d = diag(
            range,
            DiagnosticSeverity::INFORMATION,
            "fastc::spec::gate",
            message,
        );
        d.data = Some(serde_json::json!({ "spec": item.name, "state": item.state.as_str() }));
        out.gate.push(d);
    }
    if let Some(lock) = &lock {
        for name in &report.tampered {
            if lock.get(name).is_some_and(|e| e.file == rel) {
                out.gate.push(diag(
                    Range::default(),
                    DiagnosticSeverity::INFORMATION,
                    "fastc::spec::gate",
                    format!(
                        "{}: the entry for `{}` does not match its recorded hash (edited by \
                         hand), so it approves nothing; `fastc build` fails until a person \
                         approves the spec again (`fastc spec approve`)",
                        fastc::specgate::LOCK_FILE,
                        name
                    ),
                ));
            }
        }
    }
    out.file = Some(sf);
    out.report = Some(report);
    out
}

/// A warning on every `spec fn` of `analysis` that no function in
/// `impls` implements.
pub fn unimplemented(
    analysis: &SpecAnalysis,
    content: &str,
    impls: &[Implementation],
) -> Vec<Diagnostic> {
    let Some(sf) = analysis.file.as_ref().filter(|_| analysis.in_project) else {
        return Vec::new();
    };
    sf.functions()
        .filter_map(|f| {
            let name = sf.qualify(&f.name);
            if impls.iter().any(|i| i.spec == name) {
                return None;
            }
            Some(diag(
                name_range(content, &f.span, "fn", &f.name),
                DiagnosticSeverity::WARNING,
                "fastc::spec::unimplemented",
                format!(
                    "spec `{}` has no implementation: no function in the project has \
                     `@implements({})`, so `fastc spec check` fails",
                    name, name
                ),
            ))
        })
        .collect()
}

/// How one implementation fares in the last proofs.
pub enum ImplStatus {
    /// From a proof report: `proven`, `runtime` or `failing`, the level,
    /// and the blocking `@ensures` (ID, clause, status).
    Proved(fastc::specgate::ImplCheck),
    /// No proof covers it; why.
    Unknown(&'static str),
}

/// Hover markdown for the `spec fn` `f` of `sf`, with its
/// implementations and their status, and its approval state.
pub fn render_spec(
    sf: &SpecFile,
    f: &FnDecl,
    impls: &[(Implementation, ImplStatus)],
    root: Option<&Path>,
    analysis: Option<&SpecAnalysis>,
) -> String {
    let mut s = String::new();
    let name = sf.qualify(&f.name);
    let _ = writeln!(s, "```fastc\nspec {}\n```", fastc::review::signature(f));
    let _ = writeln!(s, "`{}` in `{}`\n", name, sf.path);
    if !f.doc_comments.is_empty() {
        let _ = writeln!(s, "{}\n", f.doc_comments.join("\n"));
    }
    if let Some(level) = f.verify {
        let _ = writeln!(
            s,
            "**verification level:** `@verify({})`, for every implementation\n",
            level.as_str()
        );
    }
    if let Ok(exp) = fastc::specfile::expand(sf, f) {
        let refined_params = exp.requires.len().saturating_sub(f.requires.len());
        if !exp.requires.is_empty() || !exp.ensures.is_empty() {
            let _ = writeln!(s, "**contract:**\n");
        }
        for (i, c) in exp.requires.iter().enumerate() {
            let _ = write!(s, "- `@requires({})`", fastc::fmt::expr_to_source(c));
            if i < refined_params {
                s.push_str(" (from a refined parameter type)");
            }
            s.push('\n');
        }
        for (i, c) in exp.ensures.iter().enumerate() {
            let _ = write!(s, "- `@ensures({})`", fastc::fmt::expr_to_source(c));
            if i >= f.ensures.len() {
                s.push_str(" (from the refined return type)");
            }
            s.push('\n');
        }
        if !exp.requires.is_empty() || !exp.ensures.is_empty() {
            s.push('\n');
        }
    }
    if let Some(item) = analysis
        .and_then(|a| a.report.as_ref())
        .and_then(|r| r.items.iter().find(|i| i.name == name))
    {
        let _ = writeln!(
            s,
            "**approval (`{}`):** {}\n",
            fastc::specgate::LOCK_FILE,
            item.explanation()
        );
    }
    if impls.is_empty() {
        let _ = writeln!(
            s,
            "**implementations:** none. `fastc spec check` fails until a function has \
             `@implements({})`.",
            name
        );
        return s.trim_end().to_string();
    }
    let _ = writeln!(s, "**implementations:**\n");
    for (imp, status) in impls {
        let file = match root {
            Some(r) => imp.file(r),
            None => imp.uri.path().to_string(),
        };
        let _ = write!(s, "- `{}` in `{}`: ", imp.function, file);
        match status {
            ImplStatus::Proved(c) if c.status == "failing" => {
                let _ = write!(s, "**failing** at {}", c.level.as_str());
                for (id, clause, st) in &c.blocking {
                    let _ = write!(s, "; `{}` `@ensures({})` {}", id, clause, st);
                }
            }
            ImplStatus::Proved(c) => {
                let _ = write!(s, "{} at {}", c.status, c.level.as_str());
            }
            ImplStatus::Unknown(why) => {
                let _ = write!(s, "_{}_", why);
            }
        }
        s.push('\n');
    }
    s.trim_end().to_string()
}

/// What `render_fn` needs to mark a bound function's clauses as its
/// spec's.
#[derive(Debug, Clone)]
pub struct SpecOrigin {
    /// `math::clamp`.
    pub name: String,
    /// `specs/math.fcs`.
    pub file: String,
    /// 1-based line of the spec in its file (0: not found).
    pub line: u32,
    /// The first `requires` / `ensures` of the merged contract are the
    /// spec's.
    pub requires: usize,
    pub ensures: usize,
}

/// `decl` with its spec's contract merged in, as binding does, and where
/// the spec's clauses come from. `None` when the spec can't be found or
/// expanded.
pub fn bind_for_hover(
    decl: &FnDecl,
    root: &Path,
    sources: &Sources,
) -> Option<(FnDecl, SpecOrigin)> {
    let imp = decl.implements.as_ref()?;
    let spec = resolve(root, sources, &imp.path)?;
    let exp = fastc::specfile::expand(&spec.file, spec.decl()?).ok()?;
    let (requires, ensures) = fastc::specfile::merge_clauses(&exp, &decl.requires, &decl.ensures);
    let mut merged = decl.clone();
    merged.requires = requires;
    merged.ensures = ensures;
    if let Some(level) = exp.verify {
        merged.verify = Some(merged.verify.map_or(level, |v| v.max(level)));
    }
    let origin = SpecOrigin {
        name: imp.display(),
        file: spec.file.path.clone(),
        line: spec.line(),
        requires: exp.requires.len(),
        ensures: exp.ensures.len(),
    };
    Some((merged, origin))
}

/// The position (UTF-16) just past the end of `content`.
pub fn end_position(content: &str) -> Position {
    position_of(content, content.len())
}

/// For obligation diagnostics: each function of a `.fc` document that
/// implements a spec, by the name proofs give it, with the range of its
/// `@implements(...)` and the spec file.
pub fn implementing_sites(content: &str, filename: &str) -> Vec<(String, Range, String)> {
    let Some(file) = crate::hover::parse(content, filename) else {
        return Vec::new();
    };
    collect_fns(&file.items)
        .iter()
        .filter_map(|site| {
            let imp = site.decl.implements.as_ref()?;
            let range = Range::new(
                byte_to_position(content, imp.span.start),
                byte_to_position(content, imp.span.end),
            );
            Some((site.mangled(&[]), range, spec_file_of(&imp.path)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_implements_path_under_the_cursor() {
        let src = "@implements(net::port::open)\nfn f() {}\n";
        let path = implements_at(src, Position::new(0, 17)).unwrap();
        assert_eq!(path, vec!["net", "port", "open"]);
        assert!(implements_at(src, Position::new(1, 3)).is_none());
        assert!(implements_at("@implements(x)", Position::new(0, 12)).is_none());
    }

    #[test]
    fn name_range_skips_longer_names() {
        let src = "spec fn clamped(x: i32) -> i32;\nspec fn clamp(x: i32) -> i32;\n";
        let span = 0..src.len();
        let r = name_range(src, &span, "fn", "clamp");
        assert_eq!(r.start, Position::new(1, 8));
        assert_eq!(r.end, Position::new(1, 13));
    }
}
