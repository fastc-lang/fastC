//! Hover content for functions, refined types and standard library
//! functions (#82).
//!
//! A function hover shows what its signature promises: the signature,
//! the capabilities it takes, its doc comment, and each `@requires` /
//! `@ensures` with the verification status of its obligations, read
//! from the last background proof run. A hover never runs the prover.

use std::fmt::Write as _;
use std::sync::OnceLock;

use fastc::ast::{FnDecl, Item, TypeAliasDecl, TypeExpr};
use fastc::discharge::{ContractObligation, ObligationKind, Status};
use tower_lsp::lsp_types::Position;

use crate::analysis::ProofOutcome;
use crate::specs::SpecOrigin;

/// The identifier under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordAt {
    /// The bare identifier (`read_bytes`).
    pub word: String,
    /// The identifier with any `a::b::` qualifier before it
    /// (`fs::read_bytes`).
    pub qualified: String,
    /// Byte offsets of the identifier in its line.
    pub start: usize,
    pub end: usize,
    /// The identifier is followed by `(` (a call or a declaration).
    pub called: bool,
    /// Byte offset of the identifier in the whole document.
    pub offset: usize,
}

/// Byte offset in `line` of the UTF-16 column `col` (LSP positions count
/// UTF-16 code units), clamped to the line.
pub fn utf16_to_byte(line: &str, col: u32) -> usize {
    let mut units = 0u32;
    for (i, ch) in line.char_indices() {
        if units >= col {
            return i;
        }
        units += ch.len_utf16() as u32;
    }
    line.len()
}

/// UTF-16 column of byte offset `byte` in `line`.
pub fn byte_to_utf16(line: &str, byte: usize) -> u32 {
    line[..byte.min(line.len())]
        .chars()
        .map(|c| c.len_utf16() as u32)
        .sum()
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier at `pos` in `content`, if any.
pub fn word_at(content: &str, pos: Position) -> Option<WordAt> {
    let line = content.lines().nth(pos.line as usize)?;
    let col = utf16_to_byte(line, pos.character);
    let start = line[..col]
        .char_indices()
        .rev()
        .find(|(_, c)| !is_ident(*c))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let end = line[col..]
        .char_indices()
        .find(|(_, c)| !is_ident(*c))
        .map(|(i, _)| col + i)
        .unwrap_or(line.len());
    if start >= end {
        return None;
    }
    let word = &line[start..end];
    // Extend left over `ident::` qualifiers.
    let mut qstart = start;
    while line[..qstart].ends_with("::") {
        let before = &line[..qstart - 2];
        let seg = before
            .char_indices()
            .rev()
            .find(|(_, c)| !is_ident(*c))
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        if seg == before.len() {
            break;
        }
        qstart = seg;
    }
    let line_offset: usize = content
        .split_inclusive('\n')
        .take(pos.line as usize)
        .map(str::len)
        .sum();
    Some(WordAt {
        word: word.to_string(),
        qualified: line[qstart..end].to_string(),
        start,
        end,
        called: line[end..].trim_start().starts_with('('),
        offset: line_offset + start,
    })
}

/// Parse a document for hover and code actions (doc comments kept).
pub fn parse(content: &str, filename: &str) -> Option<fastc::ast::File> {
    let tokens = fastc::lexer::strip_comments(fastc::lexer::Lexer::new(content).collect());
    fastc::parser::Parser::new(&tokens, content, filename)
        .parse_file()
        .ok()
}

/// Hover for a local bound by `let x = e;` without a type (since 1.6, RFC
/// 0010): the type the compiler inferred. `w` must be inside the function
/// that declares the binding, after it.
pub fn render_inferred_let(
    content: &str,
    filename: &str,
    file: &fastc::ast::File,
    w: &WordAt,
) -> Option<String> {
    let site = collect_fns(&file.items)
        .into_iter()
        .find(|s| s.decl.span.start <= w.offset && w.offset < s.decl.span.end)?;
    let span = site.decl.span.clone();
    let lets = fastc::inferred_lets(content, filename).ok()?;
    let (name, _, ty) = lets
        .iter()
        .filter(|(n, at, _)| {
            // A use after the binding, or the name in `let name = ...`.
            let declares = content
                .get(w.offset..at.start)
                .is_some_and(|t| t.trim_start_matches(w.word.as_str()).trim() == "=");
            *n == w.word && span.start <= at.start && (at.start <= w.offset || declares)
        })
        .max_by_key(|(_, at, _)| at.start)?;
    Some(format!(
        "```fastc\nlet {name}: {ty}\n```\n\nThe type of `{name}` is inferred from its initializer \
         (`let {name} = ...;`, since 1.6)."
    ))
}

/// A function declared in a file, with where it lives.
pub struct FnSite<'a> {
    pub decl: &'a FnDecl,
    /// Enclosing inline modules, outermost first.
    pub modules: Vec<String>,
    /// `Some(Type)` for a method in `impl Type`.
    pub impl_target: Option<String>,
}

impl FnSite<'_> {
    /// `a::b::f`, or `Type::method`.
    pub fn path(&self) -> String {
        let mut segs = self.modules.clone();
        if let Some(t) = &self.impl_target {
            segs.push(t.clone());
        }
        segs.push(self.decl.name.clone());
        segs.join("::")
    }

    /// The name the proof report uses: `a__b__f`, or `Type_method`
    /// (prefixed by `prefix`, the module a file is loaded as).
    pub fn mangled(&self, prefix: &[String]) -> String {
        let mut segs: Vec<String> = prefix.to_vec();
        segs.extend(self.modules.iter().cloned());
        let name = match &self.impl_target {
            Some(t) => format!("{}_{}", t, self.decl.name),
            None => self.decl.name.clone(),
        };
        segs.push(name);
        segs.join("__")
    }
}

/// Every function in `items`, inline modules and impl blocks included.
pub fn collect_fns(items: &[Item]) -> Vec<FnSite<'_>> {
    fn walk<'a>(items: &'a [Item], modules: &mut Vec<String>, out: &mut Vec<FnSite<'a>>) {
        for item in items {
            match item {
                Item::Fn(decl) => out.push(FnSite {
                    decl,
                    modules: modules.clone(),
                    impl_target: None,
                }),
                Item::Impl(block) => {
                    for decl in &block.methods {
                        out.push(FnSite {
                            decl,
                            modules: modules.clone(),
                            impl_target: Some(block.target.clone()),
                        });
                    }
                }
                Item::Mod(m) => {
                    if let Some(body) = &m.body {
                        modules.push(m.name.clone());
                        walk(body, modules, out);
                        modules.pop();
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(items, &mut Vec::new(), &mut out);
    out
}

/// Every type alias in `items`, inline modules included.
pub fn collect_aliases(items: &[Item]) -> Vec<&TypeAliasDecl> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Item::TypeAlias(t) => out.push(t),
            Item::Mod(m) => {
                if let Some(body) = &m.body {
                    out.extend(collect_aliases(body));
                }
            }
            _ => {}
        }
    }
    out
}

/// The function `w` names among `fns`: an exact path match for a
/// qualified name, else the first function of that name, preferring
/// top-level ones.
pub fn find_fn<'a, 'b>(fns: &'b [FnSite<'a>], w: &WordAt) -> Option<&'b FnSite<'a>> {
    if w.qualified != w.word
        && let Some(f) = fns.iter().find(|f| f.path() == w.qualified)
    {
        return Some(f);
    }
    if w.qualified != w.word {
        // `m::f` where `m` is a module file: match on the last segment.
        return fns
            .iter()
            .find(|f| f.decl.name == w.word && f.modules.is_empty() && f.impl_target.is_none());
    }
    fns.iter()
        .filter(|f| f.decl.name == w.word)
        .min_by_key(|f| (f.impl_target.is_some(), f.modules.len()))
}

/// `Cap*` capability types a function takes, in parameter order.
pub fn capabilities(decl: &FnDecl) -> Vec<String> {
    fn cap_in(ty: &TypeExpr) -> Option<String> {
        match ty {
            TypeExpr::Named(n) => {
                let base = n.rsplit("::").next().unwrap_or(n);
                base.starts_with("Cap").then(|| base.to_string())
            }
            TypeExpr::Ref(t)
            | TypeExpr::Mref(t)
            | TypeExpr::Raw(t)
            | TypeExpr::Rawm(t)
            | TypeExpr::Own(t)
            | TypeExpr::Opt(t) => cap_in(t),
            _ => None,
        }
    }
    let mut caps = Vec::new();
    for p in &decl.params {
        if let Some(c) = cap_in(&p.ty)
            && !caps.contains(&c)
        {
            caps.push(c);
        }
    }
    caps
}

/// What is known about proofs when a hover is rendered.
pub enum ProofView {
    /// Proof reports to read, the hovered document's first.
    Ready(Vec<std::sync::Arc<ProofOutcome>>),
    /// The background proof of this version has not finished yet.
    Pending,
    /// No proof: the file has errors, or proving is switched off.
    Unavailable(&'static str),
}

fn norm(name: &str) -> String {
    name.replace("::", "__")
}

/// The callee of a call-site obligation (`caller::call3->callee`).
fn callee_of(ob: &ContractObligation) -> Option<String> {
    (ob.kind == ObligationKind::CallSite)
        .then(|| ob.function.rsplit("->").next().map(norm))
        .flatten()
}

fn owns(ob: &ContractObligation, mangled: &str) -> bool {
    norm(&ob.function) == mangled || callee_of(ob).as_deref() == Some(mangled)
}

/// `proven (smt)`, `disproved: counterexample ...`, ...
fn status_text(ob: &ContractObligation) -> String {
    match &ob.status {
        Status::Proven { tier } => format!("proven ({})", tier.as_str()),
        Status::Runtime { reason } => format!("runtime check ({})", reason),
        Status::Unknown {
            timed_out: true, ..
        } => "unknown (the wall-clock safety net fired: machine load?)".to_string(),
        Status::Unknown { .. } => "unknown (Z3 spent its resource limit)".to_string(),
        Status::Disproved { model, .. } if model.is_empty() => {
            "**disproved** (fails on every execution that reaches it)".to_string()
        }
        Status::Disproved { model, .. } => {
            let cx: Vec<String> = model.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            format!("**disproved**, counterexample `{}`", cx.join(" "))
        }
    }
}

/// Hover markdown for a user function. `mangled` is its name in proof
/// reports. For a function with `@implements`, `spec` says which of its
/// (merged) clauses are the spec's, and where the spec is.
pub fn render_fn(
    site: &FnSite<'_>,
    mangled: &str,
    proofs: &ProofView,
    spec: Option<&SpecOrigin>,
) -> String {
    let decl = site.decl;
    let mut s = String::new();
    // A named predicate (RFC 0023) shows as written.
    let mut sig = match decl.pred_body() {
        Some(value) => format!(
            "pred {}({}) = {}",
            decl.name,
            decl.params
                .iter()
                .map(|p| format!("{}: {}", p.name, fastc::fmt::type_to_source(&p.ty)))
                .collect::<Vec<_>>()
                .join(", "),
            fastc::fmt::expr_to_source(value)
        ),
        None => fastc::review::signature(decl),
    };
    if decl.is_unsafe {
        sig = format!("unsafe {}", sig);
    }
    if decl.is_pub {
        sig = format!("pub {}", sig);
    }
    let path = site.path();
    let _ = writeln!(s, "```fastc\n{}\n```", sig);
    if path != decl.name {
        let _ = writeln!(s, "in `{}`\n", path);
    }
    if !decl.doc_comments.is_empty() {
        let _ = writeln!(s, "{}\n", decl.doc_comments.join("\n"));
    }
    let caps = capabilities(decl);
    let _ = writeln!(
        s,
        "**capabilities:** {}",
        if caps.is_empty() {
            "none".to_string()
        } else {
            caps.iter()
                .map(|c| format!("`{}`", c))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    if let Some(level) = decl.verify {
        let _ = writeln!(s, "\n**verification level:** `@verify({})`", level.as_str());
    }
    let anns: Vec<String> = decl
        .annotations
        .iter()
        .filter(|a| a.as_str() != fastc::ast::PRED_ANNOTATION)
        .map(|a| format!("`@{}`", a))
        .collect();
    if !anns.is_empty() {
        let _ = writeln!(s, "\n**annotations:** {}", anns.join(", "));
        if decl.is_export_checked() {
            let _ = writeln!(
                s,
                "\n**checked entry point:** every `@requires` is checked on entry at every \
                 level, even where callers prove it, so a host calling from C or Rust can't \
                 violate one silently (RFC 0024)"
            );
        }
    }
    if let Some(imp) = &decl.implements {
        match spec {
            Some(o) => {
                let _ = writeln!(
                    s,
                    "\n**implements:** `{}` (`{}:{}`), whose clauses are added to its own",
                    o.name, o.file, o.line
                );
            }
            None => {
                let _ = writeln!(
                    s,
                    "\n**implements:** `{}`, not found in `{}`",
                    imp.display(),
                    crate::specs::spec_file_of(&imp.path)
                );
            }
        }
    }
    // `@panics(never)` (#179) and `@example` (#180): their verdicts.
    let ready = match proofs {
        ProofView::Ready(list) => Some(list),
        _ => None,
    };
    if matches!(decl.panics, Some(fastc::ast::PanicsAnnot::Never)) {
        let verdict = ready.and_then(|list| {
            list.iter().find_map(|p| {
                p.report
                    .panics
                    .iter()
                    .find(|v| norm(&v.function) == mangled)
            })
        });
        let text = match (verdict, proofs) {
            (Some(v), _) if v.proven => "never (proven: no reachable trap)".to_string(),
            (Some(v), _) => format!(
                "never, **not proven**: {}",
                v.blocking
                    .iter()
                    .map(|b| b.describe())
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            (None, ProofView::Unavailable(why)) => format!("never (not checked: {})", why),
            (None, _) => "never (not proven yet)".to_string(),
        };
        let _ = writeln!(s, "\n**panics:** {}", text);
    }
    // `@alloc(..)` (#295): whether the claim holds.
    if fastc::alloc_check::claim_of(decl).is_some() {
        let verdict = ready.and_then(|list| {
            list.iter()
                .find_map(|p| p.report.alloc.iter().find(|v| norm(&v.function) == mangled))
        });
        let text = match (verdict, proofs) {
            (Some(v), _) => v.summary(),
            (None, ProofView::Unavailable(why)) => format!("not checked: {}", why),
            (None, _) => "not checked yet".to_string(),
        };
        let _ = writeln!(s, "\n**alloc:** {}", text);
    }
    // Termination (#294): proven, or why not, for a function with a loop,
    // recursion, a `@decreases` or a `@terminates` claim.
    let verdict = ready.and_then(|list| {
        list.iter().find_map(|p| {
            p.report
                .terminates
                .iter()
                .find(|v| norm(&v.function) == mangled)
        })
    });
    let relevant = decl.claims_termination()
        || decl.decreases.is_some()
        || verdict.is_some_and(|v| v.has_own_obligations());
    if relevant {
        let claim = if decl.claims_termination() {
            "@terminates: "
        } else {
            ""
        };
        let text = match (verdict, proofs) {
            (Some(v), _) => v.summary(),
            (None, ProofView::Unavailable(why)) => format!("not checked: {}", why),
            (None, _) => "not proven yet".to_string(),
        };
        let _ = writeln!(s, "\n**termination:** {}{}", claim, text);
    }
    if !decl.examples.is_empty() {
        let _ = writeln!(s, "\n**examples:**\n");
        for ex in &decl.examples {
            let text = fastc::fmt::expr_to_source(ex);
            let result = ready.and_then(|list| {
                list.iter().find_map(|p| {
                    p.report
                        .examples
                        .iter()
                        .find(|e| norm(&e.function) == mangled && e.span == ex.span())
                })
            });
            match result {
                Some(r) => {
                    let _ = writeln!(s, "- {}", r.describe());
                }
                None => {
                    let _ = writeln!(s, "- `@example({})`", text);
                }
            }
        }
    }
    // #183: what the function's verdicts rest on, beyond its own clauses.
    if let Some(list) = ready {
        let found = list.iter().find_map(|p| {
            let name = p
                .report
                .trust
                .functions
                .keys()
                .find(|k| **k == path || norm(k) == mangled)?
                .clone();
            Some((p, name))
        });
        if let Some((p, name)) = found {
            let mine: Vec<String> = fastc::assumptions::ledger(&p.report, p.level, &p.policy)
                .into_iter()
                .filter(|a| a.function.as_deref() == Some(name.as_str()))
                // Obligations left to runtime are shown with their
                // clauses below.
                .filter(|a| {
                    !matches!(
                        a.kind,
                        fastc::assumptions::Kind::RuntimeCheck
                            | fastc::assumptions::Kind::Unchecked
                    )
                })
                .map(|a| {
                    let mut t = format!("`{}` {}", a.kind.as_str(), a.subject);
                    if let Some(via) = &a.via {
                        t.push_str(&format!(" ({})", via));
                    }
                    t
                })
                .collect();
            if !mine.is_empty() {
                let _ = writeln!(s, "\n**assumes:** {}", mine.join("; "));
            }
        }
    }
    let from_spec = |n: usize, i: usize| match spec {
        Some(o) if i < n => format!(" from `{}`", o.file),
        _ => String::new(),
    };
    if decl.requires.is_empty() && decl.ensures.is_empty() {
        return s.trim_end().to_string();
    }

    let report = match proofs {
        ProofView::Ready(list) => list
            .iter()
            .find(|p| p.report.obligations.iter().any(|o| owns(o, mangled))),
        _ => None,
    };
    let _ = writeln!(s, "\n**contracts:**\n");
    for (i, clause) in decl.requires.iter().enumerate() {
        let _ = write!(
            s,
            "- `@requires({})`{}",
            fastc::fmt::expr_to_source(clause),
            from_spec(spec.map_or(0, |o| o.requires), i)
        );
        if let Some(p) = report {
            let entry = p.report.obligations.iter().find(|o| {
                o.kind == ObligationKind::Requires && o.index == i && norm(&o.function) == mangled
            });
            if let Some(ob) = entry {
                let text = match &ob.status {
                    Status::Proven { tier } => format!("proven ({})", tier.as_str()),
                    _ if p.report.entry_check_removed(&ob.function, i) => {
                        "entry check removed: proven at every call site".to_string()
                    }
                    Status::Runtime { .. } => "checked at runtime on entry".to_string(),
                    _ => status_text(ob),
                };
                let _ = write!(s, " `{}` {}", ob.id, text);
            }
            let mut counts: Vec<(&str, usize)> = Vec::new();
            for ob in p
                .report
                .obligations
                .iter()
                .filter(|o| o.index == i && callee_of(o).as_deref() == Some(mangled))
            {
                let word = fastc::verify::status_word(&ob.status);
                match counts.iter_mut().find(|(w, _)| *w == word) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((word, 1)),
                }
            }
            if !counts.is_empty() {
                let parts: Vec<String> =
                    counts.iter().map(|(w, n)| format!("{} {}", n, w)).collect();
                let _ = write!(s, "; call sites: {}", parts.join(", "));
            }
        }
        s.push('\n');
    }
    for (i, clause) in decl.ensures.iter().enumerate() {
        let _ = write!(
            s,
            "- `@ensures({})`{}",
            fastc::fmt::expr_to_source(clause),
            from_spec(spec.map_or(0, |o| o.ensures), i)
        );
        if let Some(p) = report
            && let Some(ob) = p.report.obligations.iter().find(|o| {
                o.kind == ObligationKind::Ensures && o.index == i && norm(&o.function) == mangled
            })
        {
            let _ = write!(s, " `{}` {}", ob.id, status_text(ob));
            // No repair for an implementation: it cannot add a
            // @requires its spec does not imply.
            if let Some(sugg) = ob.suggestion.as_ref().filter(|_| decl.implements.is_none()) {
                let _ = write!(
                    s,
                    "; Z3-verified repair: `@requires({})` (Quick Fix)",
                    fastc::fmt::expr_to_source(sugg)
                );
            }
        }
        s.push('\n');
    }
    match (proofs, report) {
        (_, Some(p)) if !p.z3 => {
            let _ = writeln!(
                s,
                "\n_Z3 is not on PATH: only the syntactic and interval tiers ran._"
            );
        }
        (ProofView::Pending, _) => {
            let _ = writeln!(s, "\n_Proving in the background..._");
        }
        (ProofView::Unavailable(why), _) => {
            let _ = writeln!(s, "\n_Obligation status unavailable: {}._", why);
        }
        (ProofView::Ready(_), None) => {
            let _ = writeln!(
                s,
                "\n_Obligation status unavailable: no open file's proof covers this function._"
            );
        }
        _ => {}
    }
    s.trim_end().to_string()
}

/// Hover markdown for a type alias, showing a refinement's predicate.
pub fn render_alias(decl: &TypeAliasDecl) -> String {
    let mut s = String::new();
    let ty = fastc::fmt::type_to_source(&decl.ty);
    match &decl.refinement {
        Some(pred) => {
            let _ = writeln!(
                s,
                "```fastc\ntype {} = {} where {}\n```",
                decl.name,
                ty,
                fastc::fmt::expr_to_source(pred)
            );
            if !decl.doc_comments.is_empty() {
                let _ = writeln!(s, "{}\n", decl.doc_comments.join("\n"));
            }
            let _ = writeln!(
                s,
                "Refined type: every value flowing into `{}` must satisfy `{}` \
                 (with `self` the value). Each flow is a `refinement` obligation: \
                 proven statically, or checked at runtime.",
                decl.name,
                fastc::fmt::expr_to_source(pred)
            );
        }
        None => {
            let _ = writeln!(s, "```fastc\ntype {} = {}\n```", decl.name, ty);
            if !decl.doc_comments.is_empty() {
                let _ = writeln!(s, "{}", decl.doc_comments.join("\n"));
            }
        }
    }
    s.trim_end().to_string()
}

/// Hover markdown for a struct field or an enum variant declared in
/// `items` (since 1.6, with its `///` doc comment, RFC 0022): `w` names
/// a variant `E_V`, or a field, read after a `.` or written in its
/// struct's declaration.
pub fn render_member(items: &[Item], content: &str, w: &WordAt) -> Option<String> {
    fn walk<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
        for item in items {
            match item {
                Item::Mod(m) => walk(m.body.as_deref().unwrap_or(&[]), out),
                other => out.push(other),
            }
        }
    }
    let mut all = Vec::new();
    walk(items, &mut all);
    let mut structs = Vec::new();
    let mut enums = Vec::new();
    for item in all {
        match item {
            Item::Struct(s) => structs.push(s),
            Item::Enum(e) => enums.push(e),
            Item::Extern(b) => {
                for x in &b.items {
                    match x {
                        fastc::ast::ExternItem::Struct(s) => structs.push(s),
                        fastc::ast::ExternItem::Enum(e) => enums.push(e),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let docs = |s: &mut String, d: &[String]| {
        if !d.is_empty() {
            let _ = write!(s, "\n\n{}", d.join("\n"));
        }
    };
    for e in &enums {
        for v in &e.variants {
            if w.word == format!("{}_{}", e.name, v.name)
                || (w.word == v.name && (v.span.start..v.span.end).contains(&w.offset))
            {
                // A generic enum shows its parameters (`enum Opt2[T] { Some2(T) }`).
                let params = if e.generics.is_empty() {
                    String::new()
                } else {
                    let names: Vec<&str> = e.generics.iter().map(|p| p.name.as_str()).collect();
                    format!("[{}]", names.join(", "))
                };
                let mut s = format!("```fastc\nenum {}{} {{ {}", e.name, params, v.name);
                if let Some(fields) = &v.fields {
                    let tys: Vec<String> = fields.iter().map(fastc::fmt::type_to_source).collect();
                    let _ = write!(s, "({})", tys.join(", "));
                }
                s.push_str(" }\n```");
                docs(&mut s, &v.doc_comments);
                return Some(s);
            }
        }
    }
    let after_dot = content[..w.offset.min(content.len())].ends_with('.');
    for st in &structs {
        let in_decl = (st.span.start..st.span.end).contains(&w.offset);
        if !(after_dot || in_decl) {
            continue;
        }
        if let Some(f) = st.fields.iter().find(|f| f.name == w.word) {
            let mut s = format!(
                "```fastc\nstruct {} {{ {}: {} }}\n```",
                st.name,
                f.name,
                fastc::fmt::type_to_source(&f.ty)
            );
            docs(&mut s, &f.doc_comments);
            return Some(s);
        }
    }
    None
}

fn stdlib() -> &'static fastc::stdlib_doc::Stdlib {
    static LIB: OnceLock<fastc::stdlib_doc::Stdlib> = OnceLock::new();
    LIB.get_or_init(fastc::stdlib_doc::stdlib)
}

/// `fastc doc` for a standard library function, type or module named by
/// `query`. `None` when it names nothing in the standard library.
pub fn render_stdlib(query: &str) -> Option<String> {
    use fastc::stdlib_doc::Found;
    let found = stdlib().find(Some(query)).ok()?;
    match found {
        Found::Overview(_) => None,
        f => Some(fastc::stdlib_doc::to_markdown(&f).trim_end().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_at_reads_qualified_names_and_utf16_columns() {
        let src = "let s = \"é\"; fs::read_bytes(c, p);";
        let col = src.find("read").unwrap();
        // `é` is two bytes but one UTF-16 unit.
        let w = word_at(src, Position::new(0, (col - 1) as u32 + 2)).unwrap();
        assert_eq!(w.word, "read_bytes");
        assert_eq!(w.qualified, "fs::read_bytes");
        assert!(w.called);
        assert!(word_at(src, Position::new(3, 0)).is_none());
    }

    /// RFC 0022: a field's and a variant's `///` comment on hover.
    #[test]
    fn hover_shows_the_doc_comment_of_a_field_and_a_variant() {
        let src = "/// A token.\nstruct Token {\n    /// Byte offset of its first byte.\n    start: usize,\n}\n\nenum Kind {\n    /// A run of letters.\n    Word,\n}\n\nfn f(t: Token) -> usize {\n    let k = Kind_Word;\n    return t.start;\n}\n";
        let file = parse(src, "t.fc").expect("parses");
        // `t.start` in the body.
        let line = 13;
        let col = src.lines().nth(line).unwrap().find("start").unwrap() as u32;
        let w = word_at(src, Position::new(line as u32, col)).unwrap();
        let text = render_member(&file.items, src, &w).expect("a field hover");
        assert!(text.contains("struct Token { start: usize }"), "{}", text);
        assert!(text.contains("Byte offset of its first byte."), "{}", text);
        // `Kind_Word`.
        let line = 12;
        let col = src.lines().nth(line).unwrap().find("Kind_Word").unwrap() as u32;
        let w = word_at(src, Position::new(line as u32, col + 2)).unwrap();
        let text = render_member(&file.items, src, &w).expect("a variant hover");
        assert!(text.contains("enum Kind { Word }"), "{}", text);
        assert!(text.contains("A run of letters."), "{}", text);
        // A local named like a field is not a field.
        let src2 =
            "struct P {\n    x: i32,\n}\n\nfn g() -> i32 {\n    let x = 1;\n    return x;\n}\n";
        let file2 = parse(src2, "t.fc").unwrap();
        let w = word_at(src2, Position::new(6, 11)).unwrap();
        assert!(render_member(&file2.items, src2, &w).is_none());
    }

    /// RFC 0011 (1.6): a generic enum's variant shows the parameters its
    /// payload names.
    #[test]
    fn hover_on_a_generic_enum_variant_shows_its_type_parameters() {
        let src = "enum Opt2[T] {\n    None2,\n    Some2(T),\n}\n\nfn f() -> Opt2[i32] {\n    return Opt2_Some2(1);\n}\n";
        let file = parse(src, "t.fc").expect("parses");
        let line = 6;
        let col = src.lines().nth(line).unwrap().find("Opt2_Some2").unwrap() as u32;
        let w = word_at(src, Position::new(line as u32, col + 2)).unwrap();
        let text = render_member(&file.items, src, &w).expect("a variant hover");
        assert!(text.contains("enum Opt2[T] { Some2(T) }"), "{}", text);
    }

    #[test]
    fn hover_shows_the_inferred_type_of_a_let() {
        let src = "fn f(v: ref(Vec[i32])) -> usize {\n    let n = vec::len(v);\n    let k = cast(u8, 1);\n    return n;\n}\n";
        let file = parse(src, "t.fc").unwrap();
        let at = |line: u32, col: u32| word_at(src, Position::new(line, col)).unwrap();
        let shown = render_inferred_let(src, "t.fc", &file, &at(3, 12)).unwrap();
        assert!(shown.contains("let n: usize"), "{shown}");
        let shown = render_inferred_let(src, "t.fc", &file, &at(2, 8)).unwrap();
        assert!(shown.contains("let k: u8"), "{shown}");
        // `v` is a parameter, not an inferred binding.
        assert!(render_inferred_let(src, "t.fc", &file, &at(1, 22)).is_none());
    }

    #[test]
    fn hover_shows_a_predicate_as_written() {
        // RFC 0023: `pred` is shown as declared, not as the function it is.
        let src = "/// In range.\npub pred in_range(x: u32, lo: u32) = x >= lo;\n";
        let file = parse(src, "t.fc").unwrap();
        let fns = collect_fns(&file.items);
        let site = fns.iter().find(|s| s.decl.name == "in_range").unwrap();
        let shown = render_fn(site, "in_range", &ProofView::Unavailable("off"), None);
        assert!(
            shown.contains("pub pred in_range(x: u32, lo: u32) = x >= lo"),
            "{shown}"
        );
        assert!(shown.contains("In range."), "{shown}");
        assert!(!shown.contains("@pred"), "{shown}");
    }
}
