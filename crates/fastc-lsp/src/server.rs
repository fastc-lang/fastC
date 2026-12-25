//! FastC Language Server implementation

use crate::actions::{ActionInput, code_actions, fix_all_kind};
use crate::analysis::{
    CheckOutcome, ProofOutcome, filename_for, is_fastc_source, obligation_diagnostics,
};
use crate::hover::{ProofView, WordAt};
use crate::specs::{ImplStatus, Implementation, Sources, SpecAnalysis, is_spec_file};
use crate::workspace::Workspace;
use dashmap::DashMap;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::notification::Notification;
use tower_lsp::lsp_types::*;
use tower_lsp::{Client, LanguageServer};

/// Document state stored by the server
pub struct DocumentState {
    pub content: String,
    pub version: i32,
}

/// The last check of a document, for the version it ran on.
struct Checked {
    version: i32,
    outcome: Arc<CheckOutcome>,
}

/// The last proof of a document, for the version it ran on.
struct Proved {
    version: i32,
    outcome: Arc<ProofOutcome>,
}

/// The last check of a spec file, for the version it ran on.
struct SpecChecked {
    version: i32,
    analysis: Arc<SpecAnalysis>,
    /// Warnings for specs nothing implements; recomputed when a `.fc`
    /// document changes.
    unimplemented: Vec<Diagnostic>,
}

/// Settings from `initializationOptions`.
#[derive(Debug, Clone)]
struct Config {
    /// Run `fastc prove` in the background after a clean check.
    prove: bool,
    /// Wait this long after the last edit before proving.
    debounce_ms: u64,
    /// The client applies versioned `documentChanges`.
    document_changes: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            prove: true,
            debounce_ms: 500,
            document_changes: false,
        }
    }
}

/// `fastc/proved`: sent when a background proof of a document version
/// finishes, with its obligation counts. Editors can show it in a
/// status bar; tests wait for it.
pub enum ProvedNotification {}

impl Notification for ProvedNotification {
    type Params = serde_json::Value;
    const METHOD: &'static str = "fastc/proved";
}

/// FastC Language Server
pub struct FastcLanguageServer {
    inner: Arc<Inner>,
}

/// The server's state, shared with background proof tasks.
pub struct Inner {
    client: Client,
    documents: DashMap<Url, DocumentState>,
    checked: DashMap<Url, Checked>,
    proved: DashMap<Url, Proved>,
    spec_checked: DashMap<Url, SpecChecked>,
    workspace: Workspace,
    workspace_root: RwLock<Option<PathBuf>>,
    config: RwLock<Config>,
    /// One proof at a time: Z3 is CPU-bound, and a queue of stale
    /// proofs would only delay the current one.
    prove_gate: tokio::sync::Semaphore,
}

impl Deref for FastcLanguageServer {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl FastcLanguageServer {
    pub fn new(client: Client) -> Self {
        Self {
            inner: Arc::new(Inner {
                client,
                documents: DashMap::new(),
                checked: DashMap::new(),
                proved: DashMap::new(),
                spec_checked: DashMap::new(),
                workspace: Workspace::new(),
                workspace_root: RwLock::new(None),
                config: RwLock::new(Config::default()),
                prove_gate: tokio::sync::Semaphore::new(1),
            }),
        }
    }
}

impl Inner {
    fn version_of(&self, uri: &Url) -> Option<i32> {
        self.documents.get(uri).map(|d| d.version)
    }

    fn proof_for(&self, uri: &Url, version: i32) -> Option<Arc<ProofOutcome>> {
        self.proved
            .get(uri)
            .filter(|p| p.version == version)
            .map(|p| p.outcome.clone())
    }

    fn check_for(&self, uri: &Url, version: i32) -> Option<Arc<CheckOutcome>> {
        self.checked
            .get(uri)
            .filter(|c| c.version == version)
            .map(|c| c.outcome.clone())
    }

    /// Publish the check's diagnostics, plus the proof's when it is for
    /// the same version.
    async fn publish(&self, uri: &Url, version: i32) {
        let Some(content) = self
            .documents
            .get(uri)
            .filter(|d| d.version == version)
            .map(|d| d.content.clone())
        else {
            return;
        };
        let Some(check) = self.check_for(uri, version) else {
            return;
        };
        let mut diagnostics = check.diagnostics.clone();
        if let Some(proof) = self.proof_for(uri, version) {
            let sites = crate::specs::implementing_sites(&content, &filename_for(uri));
            diagnostics.extend(obligation_diagnostics(&proof, &content, &sites));
        }
        self.client
            .publish_diagnostics(uri.clone(), diagnostics, Some(version))
            .await;
    }

    /// Check a document, publish its diagnostics, and schedule a proof.
    async fn validate_document(self: &Arc<Self>, uri: &Url) {
        let Some((content, version)) = self
            .documents
            .get(uri)
            .map(|d| (d.content.clone(), d.version))
        else {
            return;
        };
        let filename = filename_for(uri);
        let open = self.sources().open;
        let outcome = {
            let (content, filename) = (content.clone(), filename.clone());
            tokio::task::spawn_blocking(move || crate::analysis::check(&content, &filename, &open))
                .await
        };
        let Ok(outcome) = outcome else {
            return;
        };
        if self.version_of(uri) != Some(version) {
            return; // edited meanwhile; the newer check publishes
        }
        let ok = outcome.ok;
        self.checked.insert(
            uri.clone(),
            Checked {
                version,
                outcome: Arc::new(outcome),
            },
        );
        self.publish(uri, version).await;
        let config = self.config.read().unwrap().clone();
        if ok && config.prove {
            let this = self.clone();
            let uri = uri.clone();
            tokio::spawn(
                async move { this.prove_document(uri, version, config.debounce_ms).await },
            );
        }
    }

    /// Prove a document version in the background, after `debounce_ms`
    /// without edits, then publish the obligation diagnostics.
    async fn prove_document(self: Arc<Self>, uri: Url, version: i32, debounce_ms: u64) {
        if debounce_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(debounce_ms)).await;
        }
        if self.version_of(&uri) != Some(version) {
            return;
        }
        let Ok(_permit) = self.prove_gate.acquire().await else {
            return;
        };
        let Some(content) = self
            .documents
            .get(&uri)
            .filter(|d| d.version == version)
            .map(|d| d.content.clone())
        else {
            return;
        };
        let filename = filename_for(&uri);
        let open = self.sources().open;
        let project = self
            .check_for(&uri, version)
            .and_then(|c| c.project.clone());
        let outcome = tokio::task::spawn_blocking(move || {
            crate::analysis::prove(&content, &filename, &open, project.as_ref())
        })
        .await;
        let Ok(Some(outcome)) = outcome else {
            return;
        };
        if self.version_of(&uri) != Some(version) {
            return;
        }
        let r = &outcome.report;
        let blocking = fastc::verify::blocking_at(r, outcome.level, &outcome.policy).len();
        let summary = serde_json::json!({
            "uri": uri,
            "version": version,
            "level": outcome.level.as_str(),
            "z3": outcome.z3,
            "proven": r.proven_count(),
            "runtime": r.runtime_count(),
            "unknown": r.unknown_count(),
            "disproved": r.disproved_count(),
            "blocking": blocking,
        });
        self.proved.insert(
            uri.clone(),
            Proved {
                version,
                outcome: Arc::new(outcome),
            },
        );
        self.publish(&uri, version).await;
        self.client
            .send_notification::<ProvedNotification>(summary)
            .await;
    }

    /// The open documents' text, for reading the project's other files.
    fn sources(&self) -> Sources {
        Sources {
            open: self
                .documents
                .iter()
                .filter_map(|d| Some((d.key().to_file_path().ok()?, d.content.clone())))
                .collect(),
        }
    }

    /// Check a spec file and publish its diagnostics: errors, specs
    /// nothing implements, and the approval gate's view (read-only).
    async fn validate_spec(self: &Arc<Self>, uri: &Url) {
        let Some((content, version)) = self
            .documents
            .get(uri)
            .map(|d| (d.content.clone(), d.version))
        else {
            return;
        };
        let sources = self.sources();
        let u = uri.clone();
        let result = tokio::task::spawn_blocking(move || {
            let analysis =
                crate::specs::analyse(&u, &content, &sources, crate::analysis::z3_available());
            let impls = crate::specs::project_root(&u)
                .map(|root| crate::specs::implementations(&root, &sources))
                .unwrap_or_default();
            let unimplemented = crate::specs::unimplemented(&analysis, &content, &impls);
            (analysis, unimplemented)
        })
        .await;
        let Ok((analysis, unimplemented)) = result else {
            return;
        };
        if self.version_of(uri) != Some(version) {
            return;
        }
        self.spec_checked.insert(
            uri.clone(),
            SpecChecked {
                version,
                analysis: Arc::new(analysis),
                unimplemented,
            },
        );
        self.publish_spec(uri, version).await;
    }

    async fn publish_spec(&self, uri: &Url, version: i32) {
        let Some(diagnostics) = self
            .spec_checked
            .get(uri)
            .filter(|c| c.version == version)
            .map(|c| {
                let mut d = c.analysis.errors.clone();
                d.extend(c.unimplemented.iter().cloned());
                d.extend(c.analysis.gate.iter().cloned());
                d
            })
        else {
            return;
        };
        self.client
            .publish_diagnostics(uri.clone(), diagnostics, Some(version))
            .await;
    }

    /// A `.fc` document of the project at `root` changed: recompute which
    /// specs the open spec files leave unimplemented.
    async fn refresh_unimplemented(&self, root: &std::path::Path) {
        let open: Vec<(Url, i32, String, Arc<SpecAnalysis>)> = self
            .spec_checked
            .iter()
            .filter(|c| crate::specs::project_root(c.key()).as_deref() == Some(root))
            .filter_map(|c| {
                let d = self.documents.get(c.key())?;
                (d.version == c.version).then(|| {
                    (
                        c.key().clone(),
                        c.version,
                        d.content.clone(),
                        c.analysis.clone(),
                    )
                })
            })
            .collect();
        if open.is_empty() {
            return;
        }
        let sources = self.sources();
        let root = root.to_path_buf();
        let Ok(impls) =
            tokio::task::spawn_blocking(move || crate::specs::implementations(&root, &sources))
                .await
        else {
            return;
        };
        for (uri, version, content, analysis) in open {
            let fresh = crate::specs::unimplemented(&analysis, &content, &impls);
            let changed = match self.spec_checked.get_mut(&uri) {
                Some(mut c) if c.version == version && c.unimplemented != fresh => {
                    c.unimplemented = fresh;
                    true
                }
                _ => false,
            };
            if changed {
                self.publish_spec(&uri, version).await;
            }
        }
    }

    /// How an implementation fares in the last proofs: its own file's
    /// first, then any file that loads it as a module.
    fn impl_status(&self, imp: &Implementation) -> ImplStatus {
        let mut proofs: Vec<(Url, Arc<ProofOutcome>)> = self
            .proved
            .iter()
            .map(|e| (e.key().clone(), e.outcome.clone()))
            .collect();
        proofs.sort_by_key(|(u, _)| u != &imp.uri);
        for (u, p) in proofs {
            let name = if u == imp.uri {
                &imp.mangled_local
            } else {
                &imp.mangled_module
            };
            if p.report
                .obligations
                .iter()
                .any(|o| fastc::verify::owner(o) == *name)
            {
                return ImplStatus::Proved(fastc::specgate::impl_check(
                    &p.report,
                    name,
                    p.level,
                    p.allow_unknown,
                ));
            }
        }
        match self.version_of(&imp.uri) {
            None => ImplStatus::Unknown("not proven yet: open its file to prove it"),
            Some(v) => match self.check_for(&imp.uri, v) {
                Some(c) if !c.ok => ImplStatus::Unknown("status unavailable: the file has errors"),
                _ if !self.config.read().unwrap().prove => {
                    ImplStatus::Unknown("status unavailable: background proving is off")
                }
                _ => ImplStatus::Unknown("proving in the background..."),
            },
        }
    }

    /// Hover content for the identifier `w` in the spec file `uri`.
    fn hover_spec_markdown(&self, uri: &Url, content: &str, w: &WordAt) -> Option<String> {
        let root = crate::specs::project_root(uri);
        let path = uri.to_file_path().ok()?;
        let rel = crate::specs::spec_rel(root.as_deref(), &path);
        let analysis = self.spec_checked.get(uri).map(|c| c.analysis.clone());
        if let Ok(sf) = fastc::specfile::check_source(content, &rel) {
            if let Some(f) = sf.functions().find(|f| f.name == w.word) {
                let name = sf.qualify(&f.name);
                let impls: Vec<(Implementation, ImplStatus)> = match &root {
                    Some(root) if path.starts_with(root.join(fastc::specfile::SPEC_DIR)) => {
                        crate::specs::implementations(root, &self.sources())
                            .into_iter()
                            .filter(|i| i.spec == name)
                            .map(|i| {
                                let st = self.impl_status(&i);
                                (i, st)
                            })
                            .collect()
                    }
                    _ => Vec::new(),
                };
                return Some(crate::specs::render_spec(
                    &sf,
                    f,
                    &impls,
                    root.as_deref(),
                    analysis.as_deref(),
                ));
            }
            if let Some(alias) = sf.aliases().find(|a| a.name == w.word) {
                return Some(crate::hover::render_alias(alias));
            }
        }
        keyword_hover(&w.word).map(str::to_string)
    }

    /// The implementations of the spec named under the cursor: a `spec
    /// fn`'s name in a spec file, or the path in `@implements(...)`.
    fn spec_at(&self, uri: &Url, content: &str, pos: Position) -> Option<(String, Location)> {
        let root = crate::specs::project_root(uri)?;
        let sources = self.sources();
        let path: Vec<String> = if is_spec_file(uri) {
            let w = crate::hover::word_at(content, pos)?;
            let file = uri.to_file_path().ok()?;
            if !file.starts_with(root.join(fastc::specfile::SPEC_DIR)) {
                return None;
            }
            let rel = crate::specs::spec_rel(Some(&root), &file);
            let sf = fastc::specfile::check_source(content, &rel).ok()?;
            sf.functions().find(|f| f.name == w.word)?;
            let mut p = sf.module.clone();
            p.push(w.word);
            p
        } else {
            crate::specs::implements_at(content, pos)?
        };
        let spec = crate::specs::resolve(&root, &sources, &path)?;
        Some((
            path.join("::"),
            Location {
                uri: spec.uri.clone(),
                range: spec.range(),
            },
        ))
    }

    /// The functions implementing the spec `name`.
    fn implementations_of(&self, uri: &Url, name: &str) -> Vec<Location> {
        let Some(root) = crate::specs::project_root(uri) else {
            return Vec::new();
        };
        crate::specs::implementations(&root, &self.sources())
            .into_iter()
            .filter(|i| i.spec == name)
            .map(|i| i.location())
            .collect()
    }

    /// Render a function's hover; for one with `@implements`, with its
    /// spec's clauses merged in and marked, as binding merges them.
    fn render_site(
        &self,
        site: &crate::hover::FnSite<'_>,
        mangled: &str,
        view: &ProofView,
        file_uri: &Url,
    ) -> String {
        if site.decl.implements.is_some()
            && let Some(root) = crate::specs::project_root(file_uri)
            && let Some((merged, origin)) =
                crate::specs::bind_for_hover(site.decl, &root, &self.sources())
        {
            let bound = crate::hover::FnSite {
                decl: &merged,
                modules: site.modules.clone(),
                impl_target: site.impl_target.clone(),
            };
            return crate::hover::render_fn(&bound, mangled, view, Some(&origin));
        }
        crate::hover::render_fn(site, mangled, view, None)
    }

    /// Hover content for the identifier `w` in the document `uri`.
    fn hover_markdown(&self, uri: &Url, content: &str, version: i32, w: &WordAt) -> Option<String> {
        let filename = filename_for(uri);
        let view = || {
            if let Some(p) = self.proof_for(uri, version) {
                let mut list = vec![p];
                for entry in self.proved.iter() {
                    if entry.key() != uri {
                        list.push(entry.outcome.clone());
                    }
                }
                return ProofView::Ready(list);
            }
            match self.check_for(uri, version) {
                Some(c) if !c.ok => ProofView::Unavailable("the file has errors"),
                _ if !self.config.read().unwrap().prove => {
                    ProofView::Unavailable("background proving is off")
                }
                _ => ProofView::Pending,
            }
        };

        // A function or type declared in this document.
        if let Some(file) = crate::hover::parse(content, &filename) {
            if !w.called
                && w.qualified == w.word
                && let Some(text) = crate::hover::render_inferred_let(content, &filename, &file, w)
            {
                return Some(text);
            }
            let fns = crate::hover::collect_fns(&file.items);
            if let Some(site) = crate::hover::find_fn(&fns, w) {
                return Some(self.render_site(site, &site.mangled(&[]), &view(), uri));
            }
            if let Some(alias) = crate::hover::collect_aliases(&file.items)
                .into_iter()
                .find(|a| a.name == w.word)
            {
                return Some(crate::hover::render_alias(alias));
            }
            // A struct field or an enum variant, with its doc comment.
            if let Some(text) = crate::hover::render_member(&file.items, content, w) {
                return Some(text);
            }
        }

        // One declared in another file of the workspace (a module).
        for loc in self.workspace.find_all_definitions(&w.word) {
            if &loc.uri == uri || !is_fastc_source(&loc.uri) {
                continue;
            }
            let text = match self.documents.get(&loc.uri) {
                Some(d) => d.content.clone(),
                None => match loc.uri.to_file_path().map(std::fs::read_to_string) {
                    Ok(Ok(t)) => t,
                    _ => continue,
                },
            };
            let Some(file) = crate::hover::parse(&text, &filename_for(&loc.uri)) else {
                continue;
            };
            // A module file `src/util.fc` is loaded as `mod util;`.
            let prefix: Vec<String> = loc
                .uri
                .to_file_path()
                .ok()
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
                .filter(|stem| stem != "main" && stem != "lib")
                .into_iter()
                .collect();
            let fns = crate::hover::collect_fns(&file.items);
            let bare = WordAt {
                qualified: w.word.clone(),
                ..w.clone()
            };
            if let Some(site) = crate::hover::find_fn(&fns, &bare) {
                return Some(self.render_site(site, &site.mangled(&prefix), &view(), &loc.uri));
            }
            if let Some(alias) = crate::hover::collect_aliases(&file.items)
                .into_iter()
                .find(|a| a.name == w.word)
            {
                return Some(crate::hover::render_alias(alias));
            }
        }

        if let Some(text) = keyword_hover(&w.word) {
            return Some(text.to_string());
        }

        // The standard library, as `fastc doc` shows it: a qualified
        // name, or a bare name used as a call.
        if w.qualified != w.word || w.called {
            return crate::hover::render_stdlib(&w.qualified)
                .or_else(|| crate::hover::render_stdlib(&w.word));
        }
        None
    }
}

impl FastcLanguageServer {
    /// A source changed: the specs its project's open spec files leave
    /// unimplemented may have changed too.
    async fn refresh_after_source_change(&self, uri: &Url) {
        if self.spec_checked.is_empty() {
            return;
        }
        if let Some(root) = crate::specs::project_root(uri) {
            self.inner.refresh_unimplemented(&root).await;
        }
    }

    /// Get completions for keywords and builtins
    fn get_keyword_completions(&self) -> Vec<CompletionItem> {
        let keywords = [
            (
                "fn",
                "Function declaration",
                "fn ${1:name}(${2:params}) -> ${3:ReturnType} {\n    $0\n}",
            ),
            (
                "let",
                "Variable declaration",
                "let ${1:name}: ${2:Type} = ${3:value};",
            ),
            ("if", "If statement", "if (${1:condition}) {\n    $0\n}"),
            ("else", "Else branch", "else {\n    $0\n}"),
            ("while", "While loop", "while (${1:condition}) {\n    $0\n}"),
            (
                "for",
                "For loop",
                "for (${1:init}; ${2:cond}; ${3:step}) {\n    $0\n}",
            ),
            ("return", "Return statement", "return ${1:value};"),
            (
                "become",
                "Guaranteed tail call",
                "become ${1:f}(${2:args});",
            ),
            (
                "struct",
                "Struct declaration",
                "struct ${1:Name} {\n    $0\n}",
            ),
            ("enum", "Enum declaration", "enum ${1:Name} {\n    $0\n}"),
            (
                "const",
                "Constant declaration",
                "const ${1:NAME}: ${2:Type} = ${3:value};",
            ),
            ("unsafe", "Unsafe block", "unsafe {\n    $0\n}"),
            ("extern", "Extern block", "extern \"C\" {\n    $0\n}"),
            (
                "switch",
                "Switch statement",
                "switch (${1:expr}) {\n    case ${2:value}:\n        $0\n        break;\n}",
            ),
            (
                "match",
                "Match statement (exhaustive, since 1.6)",
                "match ${1:value} {\n    ${2:Enum_Variant}(${3:x}) => {\n        $0\n    }\n}",
            ),
            ("break", "Break statement", "break;"),
            ("continue", "Continue statement", "continue;"),
            ("defer", "Defer statement", "defer {\n    $0\n}"),
            ("true", "Boolean true", "true"),
            ("false", "Boolean false", "false"),
        ];

        keywords
            .iter()
            .map(|(label, detail, snippet)| CompletionItem {
                label: label.to_string(),
                kind: Some(CompletionItemKind::KEYWORD),
                detail: Some(detail.to_string()),
                insert_text: Some(snippet.to_string()),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            })
            .collect()
    }

    /// Get completions for primitive types
    fn get_type_completions(&self) -> Vec<CompletionItem> {
        let types = [
            ("i8", "8-bit signed integer"),
            ("i16", "16-bit signed integer"),
            ("i32", "32-bit signed integer"),
            ("i64", "64-bit signed integer"),
            ("u8", "8-bit unsigned integer"),
            ("u16", "16-bit unsigned integer"),
            ("u32", "32-bit unsigned integer"),
            ("u64", "64-bit unsigned integer"),
            ("f32", "32-bit floating point"),
            ("f64", "64-bit floating point"),
            ("bool", "Boolean type"),
            ("usize", "Pointer-sized unsigned integer"),
            ("isize", "Pointer-sized signed integer"),
        ];

        let type_constructors = [
            ("ref", "Non-null immutable reference", "ref(${1:T})"),
            ("mref", "Non-null mutable reference", "mref(${1:T})"),
            ("raw", "Nullable raw pointer (immutable)", "raw(${1:T})"),
            ("rawm", "Nullable raw pointer (mutable)", "rawm(${1:T})"),
            (
                "untrusted",
                "Data controlled by a peer",
                "untrusted(${1:T})",
            ),
            ("slice", "View over contiguous elements", "slice(${1:T})"),
            ("arr", "Fixed-size array", "arr(${1:T}, ${2:N})"),
            ("opt", "Optional value", "opt(${1:T})"),
            ("res", "Result type", "res(${1:T}, ${2:E})"),
        ];

        let mut items: Vec<_> = types
            .iter()
            .map(|(label, detail)| CompletionItem {
                label: label.to_string(),
                kind: Some(CompletionItemKind::TYPE_PARAMETER),
                detail: Some(detail.to_string()),
                ..Default::default()
            })
            .collect();

        items.extend(
            type_constructors
                .iter()
                .map(|(label, detail, snippet)| CompletionItem {
                    label: label.to_string(),
                    kind: Some(CompletionItemKind::TYPE_PARAMETER),
                    detail: Some(detail.to_string()),
                    insert_text: Some(snippet.to_string()),
                    insert_text_format: Some(InsertTextFormat::SNIPPET),
                    ..Default::default()
                }),
        );

        items
    }

    /// Get completions for builtin functions
    fn get_builtin_completions(&self) -> Vec<CompletionItem> {
        let builtins = [
            ("addr", "Take address of value", "addr(${1:value})"),
            ("deref", "Dereference pointer", "deref(${1:ptr})"),
            ("at", "Array/slice indexing", "at(${1:arr}, ${2:index})"),
            ("cast", "Type cast", "cast(${1:Type}, ${2:value})"),
            ("cstr", "C string literal", "cstr(\"${1:string}\")"),
            ("bytes", "Byte slice literal", "bytes(\"${1:string}\")"),
            ("none", "Empty optional", "none(${1:Type})"),
            ("some", "Wrap in optional", "some(${1:value})"),
            ("ok", "Success result", "ok(${1:value})"),
            ("err", "Error result", "err(${1:value})"),
            ("discard", "Discard value", "discard(${1:value});"),
        ];

        builtins
            .iter()
            .map(|(label, detail, snippet)| CompletionItem {
                label: label.to_string(),
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some(detail.to_string()),
                insert_text: Some(snippet.to_string()),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            })
            .collect()
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for FastcLanguageServer {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        // Extract workspace root for indexing
        if let Some(root_uri) = params.root_uri
            && let Ok(path) = root_uri.to_file_path()
        {
            *self.workspace_root.write().unwrap() = Some(path);
        }
        {
            let mut config = self.config.write().unwrap();
            config.document_changes = params
                .capabilities
                .workspace
                .as_ref()
                .and_then(|w| w.workspace_edit.as_ref())
                .and_then(|e| e.document_changes)
                .unwrap_or(false);
            if let Some(opts) = &params.initialization_options {
                if let Some(b) = opts.get("prove").and_then(|v| v.as_bool()) {
                    config.prove = b;
                }
                if let Some(ms) = opts.get("proveDebounceMs").and_then(|v| v.as_u64()) {
                    config.debounce_ms = ms;
                }
            }
        }

        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                // Saves matter: a `.fc` file's check reads the spec files
                // on disk, so saving a spec re-checks open sources.
                text_document_sync: Some(TextDocumentSyncCapability::Options(
                    TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::FULL),
                        save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                        ..Default::default()
                    },
                )),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![".".to_string(), ":".to_string()]),
                    ..Default::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                definition_provider: Some(OneOf::Left(true)),
                // `fastc fmt` for `.fc` and `.fcs` files.
                document_formatting_provider: Some(OneOf::Left(true)),
                // From a `spec fn` (or `@implements(...)`) to the
                // functions implementing it (#164).
                references_provider: Some(OneOf::Left(true)),
                implementation_provider: Some(ImplementationProviderCapability::Simple(true)),
                // Compiler fix-its and Z3-verified `@requires` repairs
                // as Quick Fixes, plus "apply all fix-its" (#83).
                code_action_provider: Some(CodeActionProviderCapability::Options(
                    CodeActionOptions {
                        code_action_kinds: Some(vec![CodeActionKind::QUICKFIX, fix_all_kind()]),
                        ..Default::default()
                    },
                )),
                // Semantic tokens emit fastC-specific highlighting for
                // pure / io / cap-using / annotated fns beyond plain
                // syntactic tokens.
                semantic_tokens_provider: Some(
                    SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            legend: SemanticTokensLegend {
                                token_types: vec![
                                    SemanticTokenType::FUNCTION,
                                    SemanticTokenType::KEYWORD,
                                    SemanticTokenType::TYPE,
                                    SemanticTokenType::PROPERTY,
                                    SemanticTokenType::COMMENT,
                                ],
                                token_modifiers: vec![
                                    SemanticTokenModifier::DECLARATION,
                                    SemanticTokenModifier::DEFAULT_LIBRARY,
                                    SemanticTokenModifier::READONLY,
                                ],
                            },
                            full: Some(SemanticTokensFullOptions::Bool(true)),
                            range: Some(false),
                            ..Default::default()
                        },
                    ),
                ),
                // Workspace-wide symbol rename. Walks the resolver's
                // symbol table to find every reference.
                rename_provider: Some(OneOf::Left(true)),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: "fastc-lsp".to_string(),
                version: Some(fastc::VERSION.to_string()),
            }),
        })
    }

    /// Compiler fix-its and Z3-verified `@requires` repairs (#83),
    /// computed from the analyses of the document's current version.
    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        let uri = params.text_document.uri;
        // Nothing for spec files: approving a spec change (writing
        // specs.lock) or editing a spec's clauses is a person's decision,
        // never an editor action.
        if !is_fastc_source(&uri) {
            return Ok(None);
        }
        let Some((content, version)) = self
            .documents
            .get(&uri)
            .map(|d| (d.content.clone(), d.version))
        else {
            return Ok(None);
        };
        // Nothing for a version that hasn't been checked yet: edits
        // computed against older text would be stale.
        let Some(check) = self.check_for(&uri, version) else {
            return Ok(Some(vec![]));
        };
        let proof = self.proof_for(&uri, version);
        let document_changes = self.config.read().unwrap().document_changes;
        let input = ActionInput {
            uri: &uri,
            version,
            content: &content,
            check: &check,
            proof: proof.as_deref(),
            range: params.range,
            diagnostics: &params.context.diagnostics,
            only: params.context.only.as_deref(),
            document_changes,
        };
        Ok(Some(code_actions(&input)))
    }

    /// B6: semantic tokens for fastC-specific highlighting.
    async fn semantic_tokens_full(
        &self,
        _params: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        // v1.x ships the capability surface. A real token producer
        // walks the AST emitting fn / type / annotation tokens in
        // (delta_line, delta_start, length, type, modifiers) format.
        Ok(Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: None,
            data: vec![],
        })))
    }

    /// B6: workspace-wide symbol rename.
    async fn rename(&self, _params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        // v1.x ships the capability surface so editor rename UIs
        // light up. The real rename walks the resolver's symbol
        // table to gather every reference site.
        Ok(None)
    }

    async fn initialized(&self, _: InitializedParams) {
        // Index workspace files
        let workspace_root = self.workspace_root.read().unwrap().clone();
        if let Some(root) = workspace_root {
            self.workspace.index_workspace(&root);
            self.client
                .log_message(
                    MessageType::INFO,
                    format!(
                        "FastC language server initialized. Indexed workspace at: {}",
                        root.display()
                    ),
                )
                .await;
        } else {
            self.client
                .log_message(MessageType::INFO, "FastC language server initialized")
                .await;
        }
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let content = params.text_document.text;
        let version = params.text_document.version;

        if is_spec_file(&uri) {
            self.documents
                .insert(uri.clone(), DocumentState { content, version });
            self.inner.validate_spec(&uri).await;
            return;
        }
        if !is_fastc_source(&uri) {
            return;
        }
        // Index file in workspace for cross-file features
        self.workspace.index_file(&uri, &content);

        self.documents
            .insert(uri.clone(), DocumentState { content, version });

        self.inner.validate_document(&uri).await;
        self.refresh_after_source_change(&uri).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        if is_spec_file(&uri) {
            if let Some(change) = params.content_changes.into_iter().next() {
                self.documents.insert(
                    uri.clone(),
                    DocumentState {
                        content: change.text,
                        version: params.text_document.version,
                    },
                );
            }
            self.inner.validate_spec(&uri).await;
            return;
        }
        if !is_fastc_source(&uri) {
            return;
        }

        // We use full sync, so there's only one change with the full content
        if let Some(change) = params.content_changes.into_iter().next() {
            let content = change.text;

            // Re-index file in workspace for cross-file features
            self.workspace.index_file(&uri, &content);

            self.documents.insert(
                uri.clone(),
                DocumentState {
                    content,
                    version: params.text_document.version,
                },
            );
        }

        self.inner.validate_document(&uri).await;
        self.refresh_after_source_change(&uri).await;
    }

    /// Saving a spec file changes what the open sources of its project
    /// bind to (their check reads spec files from disk): re-check them,
    /// and the other open spec files (the gate compares all of them).
    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        let uri = params.text_document.uri;
        if !is_spec_file(&uri) {
            return;
        }
        let Some(root) = crate::specs::project_root(&uri) else {
            return;
        };
        let open: Vec<Url> = self
            .documents
            .iter()
            .map(|d| d.key().clone())
            .filter(|u| u != &uri && crate::specs::project_root(u).as_deref() == Some(&*root))
            .collect();
        for u in open {
            if is_spec_file(&u) {
                self.inner.validate_spec(&u).await;
            } else if is_fastc_source(&u) {
                self.inner.validate_document(&u).await;
            }
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        self.documents.remove(&params.text_document.uri);
        self.checked.remove(&params.text_document.uri);
        self.proved.remove(&params.text_document.uri);
        self.spec_checked.remove(&params.text_document.uri);
        // Clear diagnostics for closed document
        self.client
            .publish_diagnostics(params.text_document.uri, vec![], None)
            .await;
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;

        let Some(content) = self.documents.get(&uri).map(|d| d.content.clone()) else {
            return Ok(None);
        };

        // `@implements(math::clamp)` to the spec; a spec to the
        // functions implementing it.
        if let Some((name, spec)) = self.spec_at(&uri, &content, position) {
            if !is_spec_file(&uri) {
                return Ok(Some(GotoDefinitionResponse::Scalar(spec)));
            }
            let impls = self.implementations_of(&uri, &name);
            return Ok((!impls.is_empty()).then_some(GotoDefinitionResponse::Array(impls)));
        }

        let Some(w) = crate::hover::word_at(&content, position) else {
            return Ok(None);
        };
        let word = w.word.as_str();
        if is_spec_file(&uri) {
            // A type alias of the spec file.
            let rel = crate::specs::spec_rel(
                crate::specs::project_root(&uri).as_deref(),
                &uri.to_file_path().unwrap_or_default(),
            );
            let found = fastc::specfile::check_source(&content, &rel)
                .ok()
                .and_then(|sf| {
                    sf.aliases()
                        .find(|a| a.name == word)
                        .map(|a| crate::specs::name_range(&content, &a.span, "type", &a.name))
                });
            return Ok(found.map(|range| {
                GotoDefinitionResponse::Scalar(Location {
                    uri: uri.clone(),
                    range,
                })
            }));
        }

        // Look up in workspace index
        if let Some(location) = self.workspace.find_definition(word) {
            return Ok(Some(GotoDefinitionResponse::Scalar(location)));
        }

        Ok(None)
    }

    /// From a `spec fn` (or the path in `@implements(...)`) to every
    /// function implementing it, and the spec itself when the client
    /// asks for declarations.
    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let Some(content) = self.documents.get(&uri).map(|d| d.content.clone()) else {
            return Ok(None);
        };
        let Some((name, spec)) = self.spec_at(&uri, &content, position) else {
            return Ok(None);
        };
        let mut out = Vec::new();
        if params.context.include_declaration {
            out.push(spec);
        }
        out.extend(self.implementations_of(&uri, &name));
        Ok(Some(out))
    }

    /// The functions implementing the spec under the cursor.
    async fn goto_implementation(
        &self,
        params: request::GotoImplementationParams,
    ) -> Result<Option<request::GotoImplementationResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let Some(content) = self.documents.get(&uri).map(|d| d.content.clone()) else {
            return Ok(None);
        };
        let Some((name, _)) = self.spec_at(&uri, &content, position) else {
            return Ok(None);
        };
        let impls = self.implementations_of(&uri, &name);
        Ok((!impls.is_empty()).then_some(GotoDefinitionResponse::Array(impls)))
    }

    /// `fastc fmt`: `fastc::fmt::format_spec` for a spec file,
    /// `fastc::fmt::format` for a source. Nothing when it doesn't parse.
    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri;
        let Some(content) = self.documents.get(&uri).map(|d| d.content.clone()) else {
            return Ok(None);
        };
        let filename = filename_for(&uri);
        let formatted = if is_spec_file(&uri) {
            fastc::fmt::format_spec(&content, &filename)
        } else if is_fastc_source(&uri) {
            fastc::fmt::format(&content, &filename)
        } else {
            return Ok(None);
        };
        let Ok(formatted) = formatted else {
            return Ok(None);
        };
        if formatted == content {
            return Ok(Some(Vec::new()));
        }
        Ok(Some(vec![TextEdit {
            range: Range::new(Position::new(0, 0), crate::specs::end_position(&content)),
            new_text: formatted,
        }]))
    }

    async fn completion(&self, _params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let mut items = self.get_keyword_completions();
        items.extend(self.get_type_completions());
        items.extend(self.get_builtin_completions());

        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        if !is_fastc_source(&uri) && !is_spec_file(&uri) {
            return Ok(None);
        }
        let Some((content, version)) = self
            .documents
            .get(&uri)
            .map(|d| (d.content.clone(), d.version))
        else {
            return Ok(None);
        };
        let Some(w) = crate::hover::word_at(&content, position) else {
            return Ok(None);
        };
        // Reads the last check and proof only; never runs the prover.
        let text = if is_spec_file(&uri) {
            self.hover_spec_markdown(&uri, &content, &w)
        } else {
            self.hover_markdown(&uri, &content, version, &w)
        };
        let Some(text) = text else {
            return Ok(None);
        };
        let line = content.lines().nth(position.line as usize).unwrap_or("");
        Ok(Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: text,
            }),
            range: Some(Range::new(
                Position::new(position.line, crate::hover::byte_to_utf16(line, w.start)),
                Position::new(position.line, crate::hover::byte_to_utf16(line, w.end)),
            )),
        }))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        let uri = params.text_document.uri;

        let Some(doc) = self.documents.get(&uri) else {
            return Ok(None);
        };

        let content = doc.content.clone();
        let filename = uri.path().to_string();
        drop(doc);

        // Parse the file to extract symbols
        let parsed = if is_spec_file(&uri) {
            fastc::specfile::parse(&content, &filename)
        } else {
            let lexer = fastc::lexer::Lexer::new(&content);
            let tokens: Vec<_> = lexer.collect();
            fastc::parser::Parser::new(&tokens, &content, &filename).parse_file()
        };
        let ast = match parsed {
            Ok(ast) => ast,
            Err(_) => return Ok(None),
        };

        let mut symbols = Vec::new();

        for item in &ast.items {
            match item {
                fastc::ast::Item::Fn(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: Some(format_fn_signature(decl)),
                        kind: SymbolKind::FUNCTION,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Struct(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );

                    let children: Vec<_> = decl
                        .fields
                        .iter()
                        .map(|field| {
                            let field_range = Range::new(
                                crate::diagnostics::byte_to_position(&content, field.span.start),
                                crate::diagnostics::byte_to_position(&content, field.span.end),
                            );
                            #[allow(deprecated)]
                            DocumentSymbol {
                                name: field.name.clone(),
                                detail: Some(format_type(&field.ty)),
                                kind: SymbolKind::FIELD,
                                tags: None,
                                deprecated: None,
                                range: field_range,
                                selection_range: field_range,
                                children: None,
                            }
                        })
                        .collect();

                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: None,
                        kind: SymbolKind::STRUCT,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: if children.is_empty() {
                            None
                        } else {
                            Some(children)
                        },
                    });
                }
                fastc::ast::Item::Enum(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );

                    let children: Vec<_> = decl
                        .variants
                        .iter()
                        .map(|variant| {
                            let variant_range = Range::new(
                                crate::diagnostics::byte_to_position(&content, variant.span.start),
                                crate::diagnostics::byte_to_position(&content, variant.span.end),
                            );
                            // Payload types, as declared (RFC 0011).
                            let detail = variant.fields.as_ref().map(|f| {
                                format!(
                                    "({})",
                                    f.iter()
                                        .map(|t| t.to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            });
                            #[allow(deprecated)]
                            DocumentSymbol {
                                name: variant.name.clone(),
                                detail,
                                kind: SymbolKind::ENUM_MEMBER,
                                tags: None,
                                deprecated: None,
                                range: variant_range,
                                selection_range: variant_range,
                                children: None,
                            }
                        })
                        .collect();

                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: None,
                        kind: SymbolKind::ENUM,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: if children.is_empty() {
                            None
                        } else {
                            Some(children)
                        },
                    });
                }
                fastc::ast::Item::Const(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: Some(format_type(&decl.ty)),
                        kind: SymbolKind::CONSTANT,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::TypeAlias(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: Some(if decl.refinement.is_some() {
                            "refined type".to_string()
                        } else {
                            "type alias".to_string()
                        }),
                        kind: SymbolKind::TYPE_PARAMETER,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Opaque(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: Some("opaque".to_string()),
                        kind: SymbolKind::TYPE_PARAMETER,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Extern(block) => {
                    for extern_item in &block.items {
                        match extern_item {
                            fastc::ast::ExternItem::Fn(proto) => {
                                let range = Range::new(
                                    crate::diagnostics::byte_to_position(
                                        &content,
                                        proto.span.start,
                                    ),
                                    crate::diagnostics::byte_to_position(&content, proto.span.end),
                                );
                                #[allow(deprecated)]
                                symbols.push(DocumentSymbol {
                                    name: proto.name.clone(),
                                    detail: Some(format_fn_proto_signature(proto)),
                                    kind: SymbolKind::FUNCTION,
                                    tags: None,
                                    deprecated: None,
                                    range,
                                    selection_range: range,
                                    children: None,
                                });
                            }
                            fastc::ast::ExternItem::Struct(decl) => {
                                let range = Range::new(
                                    crate::diagnostics::byte_to_position(&content, decl.span.start),
                                    crate::diagnostics::byte_to_position(&content, decl.span.end),
                                );
                                #[allow(deprecated)]
                                symbols.push(DocumentSymbol {
                                    name: decl.name.clone(),
                                    detail: Some("extern struct".to_string()),
                                    kind: SymbolKind::STRUCT,
                                    tags: None,
                                    deprecated: None,
                                    range,
                                    selection_range: range,
                                    children: None,
                                });
                            }
                            fastc::ast::ExternItem::Enum(decl) => {
                                let range = Range::new(
                                    crate::diagnostics::byte_to_position(&content, decl.span.start),
                                    crate::diagnostics::byte_to_position(&content, decl.span.end),
                                );
                                #[allow(deprecated)]
                                symbols.push(DocumentSymbol {
                                    name: decl.name.clone(),
                                    detail: Some("extern enum".to_string()),
                                    kind: SymbolKind::ENUM,
                                    tags: None,
                                    deprecated: None,
                                    range,
                                    selection_range: range,
                                    children: None,
                                });
                            }
                            fastc::ast::ExternItem::Opaque(decl) => {
                                let range = Range::new(
                                    crate::diagnostics::byte_to_position(&content, decl.span.start),
                                    crate::diagnostics::byte_to_position(&content, decl.span.end),
                                );
                                #[allow(deprecated)]
                                symbols.push(DocumentSymbol {
                                    name: decl.name.clone(),
                                    detail: Some("extern opaque".to_string()),
                                    kind: SymbolKind::TYPE_PARAMETER,
                                    tags: None,
                                    deprecated: None,
                                    range,
                                    selection_range: range,
                                    children: None,
                                });
                            }
                        }
                    }
                }
                fastc::ast::Item::Use(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    let name = match &decl.items {
                        fastc::ast::UseItems::Single(item) => {
                            format!("{}::{}", decl.path.join("::"), item)
                        }
                        fastc::ast::UseItems::Multiple(_items) => {
                            format!("{}::{{...}}", decl.path.join("::"))
                        }
                        fastc::ast::UseItems::Glob => {
                            format!("{}::*", decl.path.join("::"))
                        }
                        fastc::ast::UseItems::Module => decl.path.join("::"),
                    };
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name,
                        detail: Some("use".to_string()),
                        kind: SymbolKind::NAMESPACE,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Mod(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: decl.name.clone(),
                        detail: Some(if decl.is_pub { "pub mod" } else { "mod" }.to_string()),
                        kind: SymbolKind::MODULE,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Impl(block) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, block.span.start),
                        crate::diagnostics::byte_to_position(&content, block.span.end),
                    );
                    let label = match &block.trait_name {
                        Some(t) => format!("impl {} for {}", t, block.target),
                        None => format!("impl {}", block.target),
                    };
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: label,
                        detail: Some(format!("{} method(s)", block.methods.len())),
                        kind: SymbolKind::CLASS,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
                fastc::ast::Item::Trait(decl) => {
                    let range = Range::new(
                        crate::diagnostics::byte_to_position(&content, decl.span.start),
                        crate::diagnostics::byte_to_position(&content, decl.span.end),
                    );
                    #[allow(deprecated)]
                    symbols.push(DocumentSymbol {
                        name: format!("trait {}", decl.name),
                        detail: Some(format!("{} method(s)", decl.methods.len())),
                        kind: SymbolKind::INTERFACE,
                        tags: None,
                        deprecated: None,
                        range,
                        selection_range: range,
                        children: None,
                    });
                }
            }
        }

        Ok(Some(DocumentSymbolResponse::Nested(symbols)))
    }
}

/// Format a function signature for display
fn format_fn_signature(decl: &fastc::ast::FnDecl) -> String {
    let mut sig = String::new();
    if decl.is_unsafe {
        sig.push_str("unsafe ");
    }
    sig.push_str("fn(");
    for (i, param) in decl.params.iter().enumerate() {
        if i > 0 {
            sig.push_str(", ");
        }
        sig.push_str(&param.name);
        sig.push_str(": ");
        sig.push_str(&format_type(&param.ty));
    }
    sig.push(')');
    if !matches!(decl.return_type, fastc::ast::TypeExpr::Void) {
        sig.push_str(" -> ");
        sig.push_str(&format_type(&decl.return_type));
    }
    sig
}

/// Format a function prototype signature for display
fn format_fn_proto_signature(proto: &fastc::ast::FnProto) -> String {
    let mut sig = String::new();
    if proto.is_unsafe {
        sig.push_str("unsafe ");
    }
    sig.push_str("fn(");
    for (i, param) in proto.params.iter().enumerate() {
        if i > 0 {
            sig.push_str(", ");
        }
        sig.push_str(&param.name);
        sig.push_str(": ");
        sig.push_str(&format_type(&param.ty));
    }
    sig.push(')');
    if !matches!(proto.return_type, fastc::ast::TypeExpr::Void) {
        sig.push_str(" -> ");
        sig.push_str(&format_type(&proto.return_type));
    }
    sig
}

/// Format a type expression for display
fn format_type(ty: &fastc::ast::TypeExpr) -> String {
    match ty {
        fastc::ast::TypeExpr::Primitive(p) => match p {
            fastc::ast::PrimitiveType::I8 => "i8",
            fastc::ast::PrimitiveType::I16 => "i16",
            fastc::ast::PrimitiveType::I32 => "i32",
            fastc::ast::PrimitiveType::I64 => "i64",
            fastc::ast::PrimitiveType::U8 => "u8",
            fastc::ast::PrimitiveType::U16 => "u16",
            fastc::ast::PrimitiveType::U32 => "u32",
            fastc::ast::PrimitiveType::U64 => "u64",
            fastc::ast::PrimitiveType::F32 => "f32",
            fastc::ast::PrimitiveType::F64 => "f64",
            fastc::ast::PrimitiveType::F32Ieee => "f32ieee",
            fastc::ast::PrimitiveType::F64Ieee => "f64ieee",
            fastc::ast::PrimitiveType::Bool => "bool",
            fastc::ast::PrimitiveType::Usize => "usize",
            fastc::ast::PrimitiveType::Isize => "isize",
        }
        .to_string(),
        fastc::ast::TypeExpr::Named(name) => name.clone(),
        fastc::ast::TypeExpr::NamedGeneric(name, args) => {
            let inner: Vec<String> = args.iter().map(format_type).collect();
            format!("{}[{}]", name, inner.join(", "))
        }
        fastc::ast::TypeExpr::Ref(inner) => format!("ref({})", format_type(inner)),
        fastc::ast::TypeExpr::Mref(inner) => format!("mref({})", format_type(inner)),
        fastc::ast::TypeExpr::Raw(inner) => format!("raw({})", format_type(inner)),
        fastc::ast::TypeExpr::Rawm(inner) => format!("rawm({})", format_type(inner)),
        fastc::ast::TypeExpr::Own(inner) => format!("own({})", format_type(inner)),
        fastc::ast::TypeExpr::Slice(inner) => format!("slice({})", format_type(inner)),
        fastc::ast::TypeExpr::Arr(inner, _) => format!("arr({}, N)", format_type(inner)),
        fastc::ast::TypeExpr::Opt(inner) => format!("opt({})", format_type(inner)),
        fastc::ast::TypeExpr::Untrusted(inner) => format!("untrusted({})", format_type(inner)),
        fastc::ast::TypeExpr::Res(ok, err) => {
            format!("res({}, {})", format_type(ok), format_type(err))
        }
        fastc::ast::TypeExpr::Fn {
            is_unsafe,
            params,
            ret,
        } => {
            let mut sig = String::new();
            if *is_unsafe {
                sig.push_str("unsafe ");
            }
            sig.push_str("fn(");
            for (i, param) in params.iter().enumerate() {
                if i > 0 {
                    sig.push_str(", ");
                }
                sig.push_str(&format_type(param));
            }
            sig.push(')');
            if !matches!(ret.as_ref(), fastc::ast::TypeExpr::Void) {
                sig.push_str(" -> ");
                sig.push_str(&format_type(ret));
            }
            sig
        }
        fastc::ast::TypeExpr::Void => "void".to_string(),
        fastc::ast::TypeExpr::Infer => "_".to_string(),
    }
}

/// Hover text for keywords, primitive types and builtins.
fn keyword_hover(word: &str) -> Option<&'static str> {
    match word {
        // Types
        "i8" => Some("**i8**\n\n8-bit signed integer (-128 to 127)"),
        "i16" => Some("**i16**\n\n16-bit signed integer (-32,768 to 32,767)"),
        "i32" => Some("**i32**\n\n32-bit signed integer (-2,147,483,648 to 2,147,483,647)"),
        "i64" => Some("**i64**\n\n64-bit signed integer"),
        "u8" => Some("**u8**\n\n8-bit unsigned integer (0 to 255)"),
        "u16" => Some("**u16**\n\n16-bit unsigned integer (0 to 65,535)"),
        "u32" => Some("**u32**\n\n32-bit unsigned integer (0 to 4,294,967,295)"),
        "u64" => Some("**u64**\n\n64-bit unsigned integer"),
        "f32" => Some("**f32**\n\n32-bit IEEE 754 floating point"),
        "f64" => Some("**f64**\n\n64-bit IEEE 754 floating point"),
        "bool" => Some("**bool**\n\nBoolean type (true or false)"),
        "usize" => Some("**usize**\n\nPointer-sized unsigned integer"),
        "isize" => Some("**isize**\n\nPointer-sized signed integer"),

        // Type constructors
        "ref" => Some("**ref(T)**\n\nNon-null immutable reference to T"),
        "mref" => Some("**mref(T)**\n\nNon-null mutable reference to T"),
        "raw" => Some("**raw(T)**\n\nNullable raw pointer (immutable) to T"),
        "rawm" => Some("**rawm(T)**\n\nNullable raw pointer (mutable) to T"),
        "own" => Some("**own**\n\nReserved word: `own(T)` has no constructor yet and is rejected"),
        "untrusted" => Some(
            "**untrusted(T)**\n\nData controlled by a peer. Validate it with an `@validator` before using it to make decisions.",
        ),
        "slice" => Some("**slice(T)**\n\nView over contiguous elements of type T"),
        "arr" => Some("**arr(T, N)**\n\nFixed-size array of N elements of type T"),
        "opt" => Some("**opt(T)**\n\nOptional value of type T"),
        "res" => Some("**res(T, E)**\n\nResult type: success T or error E"),

        // Keywords
        "fn" => Some("**fn**\n\nFunction declaration keyword"),
        "let" => Some("**let**\n\nVariable declaration keyword"),
        "const" => Some("**const**\n\nConstant declaration keyword"),
        "struct" => Some("**struct**\n\nStruct type declaration keyword"),
        "enum" => Some("**enum**\n\nEnum type declaration keyword"),
        "if" => Some("**if**\n\nConditional statement"),
        "else" => Some("**else**\n\nAlternative branch for if statement"),
        "while" => Some("**while**\n\nWhile loop"),
        "for" => Some("**for**\n\nFor loop"),
        "switch" => Some("**switch**\n\nSwitch statement on an integer or a unit enum"),
        "match" => Some(
            "**match**\n\nExhaustive match on an enum, `opt` or `res` (since 1.6): \
             `match e { E_V(x, _) => { ... } E_W => { ... } }`. Every variant needs an arm, \
             or a final `_`; binders are by value",
        ),
        "is" => Some(
            "**is(e, E_V)**\n\nDoes the enum value `e` hold variant `E_V`? A `bool`, usable in \
             contracts (since 1.6)",
        ),
        "case" => Some("**case**\n\nCase label in switch statement"),
        "default" => Some("**default**\n\nDefault case in switch statement"),
        "return" => Some("**return**\n\nReturn from function"),
        "become" => Some(
            "**become f(args);**\n\nGuaranteed tail call (RFC 0024): returns `f(args)` \
             without growing the stack",
        ),
        // Reserved since 2.0 for 2.1 (RFC 0031): no production yet.
        "capture" => Some(
            "**capture**\n\nReserved word (2.1: capturing closures, `capture[n] |x| ...`); \
             it can't be a name, `fastc fix` renames one",
        ),
        "dyn" => Some(
            "**dyn**\n\nReserved word (2.1: trait objects, `dyn Trait`); it can't be a name, \
             `fastc fix` renames one",
        ),
        "frozen" => Some(
            "**frozen**\n\nReserved word (2.1: frozen values, `frozen(T)` and `frozen::`); \
             it can't be a name, `fastc fix` renames one",
        ),
        "view" => Some(
            "**view**\n\nReserved word (2.1: views and iteration, `view(T)` and `view::`); \
             it can't be a name, `fastc fix` renames one",
        ),
        "break" => Some("**break**\n\nBreak out of loop"),
        "continue" => Some("**continue**\n\nContinue to next loop iteration"),
        "defer" => Some("**defer**\n\nDefer execution until scope exit"),
        "unsafe" => Some("**unsafe**\n\nUnsafe block or function marker"),
        "extern" => Some("**extern**\n\nExternal function declaration block"),

        // Builtins
        "addr" => Some("**addr(x)**\n\nTake the address of x"),
        "deref" => Some("**deref(p)**\n\nDereference pointer p"),
        "at" => Some(
            "**at(arr, i)**\n\nIndex into array or slice with bounds checking\n\n\
             **at(s, lo..hi)**\n\nThe elements `lo` to `hi - 1` as a slice (since 1.6); \
             checked `lo <= hi <= len`",
        ),
        "cast" => Some("**cast(T, x)**\n\nCast x to type T"),
        "bit_cast" => Some(
            "**bit_cast(T, x)**\n\nThe bits of the integer x read as the integer type T of \
             the same width (RFC 0024)",
        ),
        "mul_hi" => Some(
            "**mul_hi(a, b)**\n\nHigh half of the exact double-width product of two \
             unsigned integers; `a * b` is the low half (RFC 0024)",
        ),
        "cstr" => Some("**cstr(\"...\")**\n\nC string literal (null-terminated)"),
        "bytes" => Some("**bytes(\"...\")**\n\nByte slice literal"),
        "none" => Some("**none(T)**\n\nEmpty optional of type T"),
        "some" => Some("**some(x)**\n\nWrap value in optional"),
        "ok" => Some("**ok(x)**\n\nSuccess result with value x"),
        "err" => Some("**err(e)**\n\nError result with error e"),
        "discard" => Some("**discard(x)**\n\nExplicitly discard a value"),
        "true" => Some("**true**\n\nBoolean literal true"),
        "false" => Some("**false**\n\nBoolean literal false"),

        _ => None,
    }
}
